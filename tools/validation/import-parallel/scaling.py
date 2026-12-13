#!/usr/bin/env python3
"""Read-only parser scaling on eight distinct physical cores; live root lease required."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import signal
import subprocess
import time
import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "remote-validation"))

from fresh_h2_large import GIB, require
from p2_ab import Guard, digest_range

SOURCE_SHA='b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
SOURCE_BYTES=9974245298
OBJECTS=32336395
EDGES=77838532


def semantic(result):
    require(result.get('schema') == 1, 'wrong probe schema')
    signature = result.get('signature', {})
    require(type(signature.get('snapshots')) is int and signature['snapshots'] == 1, 'wrong snapshot count')
    require(type(signature.get('objects')) is int and signature['objects'] == OBJECTS, 'wrong object count')
    require(type(signature.get('edges')) is int and signature['edges'] == EDGES, 'wrong edge count')
    require(isinstance(signature.get('sha256'), str) and re.fullmatch('[0-9a-f]{64}', signature['sha256']), 'invalid canonical digest')
    require(type(result.get('source_bytes')) is int and result['source_bytes'] == SOURCE_BYTES, 'wrong source size')
    return signature


def validate_measurement(result):
    for key in ['phase_seconds', 'signature_seconds']:
        value = result.get(key)
        require(type(value) in (int, float) and math.isfinite(value) and value >= 0, 'invalid probe time')


def validate_process_metrics(metrics):
    for key in ['wall_seconds', 'user_seconds', 'system_seconds']:
        value = metrics.get(key)
        require(type(value) in (int, float) and math.isfinite(value) and value >= 0, 'invalid GNU process time')
    require(type(metrics.get('peak_rss_kib')) is int and metrics['peak_rss_kib'] > 0, 'invalid GNU process RSS')


def allocated_bytes(*roots):
    total = 0
    for root in roots:
        for current, directories, files in os.walk(root, followlinks=False):
            for name in directories + files:
                item = Path(current) / name
                require(not item.is_symlink(), 'unexpected evidence symlink')
                total += item.stat().st_blocks * 512
    return total


def validate_log_budget(work, evidence):
    require(allocated_bytes(work, evidence) <= 64 * 1024**2, '64MiB allocated-log budget exceeded')


def schedule():
    return [(round_index, workers) for round_index, order in enumerate(
        [(1, 2, 4, 8), (8, 4, 2, 1), (2, 8, 1, 4)]) for workers in order]


def physical_cpus():
    rows = json.loads(subprocess.check_output(
        ['/usr/bin/lscpu', '-J', '-e=CPU,CORE,SOCKET,ONLINE'], text=True))['cpus']
    available = os.sched_getaffinity(0)
    selected, seen = [], set()
    for row in sorted(rows, key=lambda row: int(row['cpu'])):
        cpu = int(row['cpu'])
        key = (str(row['socket']), str(row['core']))
        if cpu in available and row['online'] in (True, 'yes', 'true') and key not in seen:
            selected.append(cpu)
            seen.add(key)
    require(len(selected) >= 8, 'eight distinct guest-reported physical cores required')
    return selected[:8], rows


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['probe','source','work-dir','evidence-dir']:parser.add_argument('--'+name,type=Path,required=True)
    for name in ['probe-sha256','probe-source','window']:parser.add_argument('--'+name,required=True)
    args=parser.parse_args()
    require(re.fullmatch('[a-z0-9][a-z0-9-]{0,95}',args.window),'invalid window')
    require(re.fullmatch('[0-9a-f]{64}',args.probe_sha256),'unfrozen binary identity')
    source=args.source.resolve(strict=True);probe=args.probe.resolve(strict=True)
    guard=Guard(args.window,source.parent,80*GIB)
    def stop(_sig,_frame):guard.stopped=True
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGINT,stop)
    guard.preflight()
    cpus,topology=physical_cpus()
    affinity=','.join(map(str,cpus))
    require(digest_range(probe,0,probe.stat().st_size,guard.check)==args.probe_sha256,'binary identity mismatch')
    work,evidence=args.work_dir.resolve(),args.evidence_dir.resolve()
    require(not work.exists()and not evidence.exists()and work!=evidence and work not in evidence.parents and evidence not in work.parents,'fresh distinct directories required')
    guard.check();work.mkdir(parents=True);guard.check();evidence.mkdir(parents=True)
    env=dict(PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH='',LC_ALL='C',LANG='C',TZ='UTC')
    hashes,commands,samples=[],[],[]
    def write(name,value):
        guard.check();text=json.dumps(value,indent=2)+'\n'
        require(len(text.encode())<=1024**2,'1MiB evidence JSON limit')
        (evidence/name).write_text(text);validate_log_budget(work,evidence)
    def warm(tag):
        started=time.monotonic();require(source.stat().st_size==SOURCE_BYTES,'source size changed')
        sha=digest_range(source,0,SOURCE_BYTES,guard.check)
        hashes.append(dict(tag=tag,bytes=SOURCE_BYTES,sha256=sha,elapsed_seconds=time.monotonic()-started));write('source-hashes.json',hashes)
        require(sha==SOURCE_SHA,'source identity changed')
    write('identity.json',dict(window=args.window,probe=str(probe),probe_sha256=args.probe_sha256,probe_source=args.probe_source,
        source=str(source),source_bytes=SOURCE_BYTES,source_sha256=SOURCE_SHA,runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,guard.check),
        scope='parser+resolve only; no writer/indexes/dominators/import',cpus=cpus,topology=topology,planned_source_write_gib=0,
        schedule=schedule(),policy='same eight distinct guest-reported physical cores for all arms, 1/2/4/8workers three fresh processes each; source SHA before each and after all; all samples retained; no historical pooling'))
    golden=None
    try:
        for round_index,workers in schedule():
            guard.preflight();tag=f'{round_index:02d}-w{workers}';location=work/tag;guard.check();location.mkdir()
            warm(tag+'-before-probe');prefix=evidence/tag
            command=['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}',
                '-o',str(prefix)+'.time.json','/usr/bin/taskset','-c',affinity,str(probe),str(source),str(workers)]
            record=dict(tag=tag,argv=command,cwd=str(location),environment=env,utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime()))
            commands.append(record);write('commands.json',commands);started=time.monotonic();guard.check()
            with open(str(prefix)+'.stdout.json','w')as stdout,open(str(prefix)+'.stderr.txt','w')as stderr,open(str(prefix)+'.memory.jsonl','w')as memlog:
                child=subprocess.Popen(command,cwd=location,env=env,stdout=stdout,stderr=stderr,start_new_session=True)
                try:
                    while True:
                        mem=guard.check();validate_log_budget(work,evidence)
                        memlog.write(json.dumps(dict(monotonic=time.monotonic(),available_bytes=mem['MemAvailable'],swap_used=mem['SwapTotal']-mem['SwapFree']))+'\n');memlog.flush()
                        require(time.monotonic()-started<=900,'900s probe deadline')
                        if child.poll()is not None:break
                        time.sleep(0.5)
                finally:
                    try:os.killpg(child.pid,signal.SIGTERM)
                    except ProcessLookupError:pass
                    try:child.wait(timeout=5)
                    except subprocess.TimeoutExpired:pass
                    try:os.killpg(child.pid,signal.SIGKILL)
                    except ProcessLookupError:pass
                    child.wait();record.update(exit_code=child.returncode,observed_wall_seconds=time.monotonic()-started)
            write('commands.json',commands);require(child.returncode==0,'probe failed')
            result=json.loads(Path(str(prefix)+'.stdout.json').read_text());signature=semantic(result);validate_measurement(result)
            require(type(result.get('workers')) is int and result['workers']==workers,'wrong worker count')
            require(signature['sha256']=='6caee261efe61b2171343df37279e12d57cc3e4e96a23bb8dddcb8c8e21a59a6','known canonical semantic mismatch')
            if golden is None:golden=signature
            require(signature==golden,'complete canonical semantic mismatch')
            metrics=json.loads(Path(str(prefix)+'.time.json').read_text());validate_process_metrics(metrics);record['metrics']=metrics;write('commands.json',commands)
            samples.append(dict(round=round_index,workers=workers,metrics_scope='whole process including signature',phase_scope='parser+resolve only',metrics=metrics,probe=result));write('samples.json',samples)
            print(f'{tag}: parse{result["phase_seconds"]:.3f}s exact complete signature PASS',flush=True)
        warm('after-all-probes')
        require(digest_range(probe,0,probe.stat().st_size,guard.check)==args.probe_sha256,'binary changed')
        write('status.json',dict(status='four-thread-counts-three-rounds-pass',samples=12,no_complete_import_claim=True,no_mat_claim=True,all_samples_retained=True))
    except BaseException as error:
        try:write('failure.json',dict(status='failed-preserved',error=str(error)))
        except Exception:pass
        raise

if __name__=='__main__':main()
