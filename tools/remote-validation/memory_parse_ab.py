#!/usr/bin/env python3
"""Read-only full H2 parser-stage memory A/B; never a complete-import benchmark."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import signal
import subprocess
import time

from fresh_h2_large import GIB, require
from p2_ab import Guard, digest_range

SOURCE_SHA='b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
SOURCE_BYTES=9974245298
OBJECTS=32336395
EDGES=77838532


def semantic(result):
    require(result.get('scope')=='parser+resolve only; no writer/indexes/dominators/import','wrong probe scope')
    snapshots=result.get('snapshots')
    require(isinstance(snapshots,list)and len(snapshots)==1,'wrong snapshot work')
    output=[]
    for item in snapshots:
        require(type(item.get('objects'))is int and item['objects']==OBJECTS,'wrong object count')
        require(type(item.get('edges'))is int and item['edges']==EDGES,'wrong edge count')
        for key in ['object_sha256','edge_sha256','metadata_sha256']:
            require(isinstance(item.get(key),str)and re.fullmatch('[0-9a-f]{64}',item[key]),'invalid semantic digest')
        require('deferred_reference_warning'in item,'missing diagnostic slot')
        output.append({key:item[key]for key in ['objects','edges','object_sha256','edge_sha256','metadata_sha256','deferred_reference_warning']})
    return dict(header=result['header'],snapshots=output)


def validate_measurement(result):
    for key in ['scan_seconds','canonical_hash_seconds']:
        value=result.get(key)
        require(type(value)in(int,float) and math.isfinite(value) and value>=0,'invalid probe time')
    rss=result.get('rss_after_scan',{})
    require(all(type(rss.get(key))is int and rss[key]>0 for key in ['VmRSS_kib','VmHWM_kib']),'invalid probe RSS')
    require(rss['VmHWM_kib']>=rss['VmRSS_kib'],'HWM smaller than current RSS')
    for item in result['snapshots']:
        require(type(item.get('object_capacity'))is int and item['object_capacity']>=item['objects'],'invalid object capacity')
        require(type(item.get('edge_capacity'))is int and item['edge_capacity']>=item['edges'],'invalid edge capacity')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['baseline','candidate','source','work-dir','evidence-dir']:parser.add_argument('--'+name,type=Path,required=True)
    for name in ['baseline-sha256','candidate-sha256','baseline-source','candidate-source','window']:parser.add_argument('--'+name,required=True)
    parser.add_argument('--min-free-gib',type=int,choices=[80],required=True)
    parser.add_argument('--planned-write-gib',type=int,choices=[0],required=True)
    args=parser.parse_args()
    require(re.fullmatch('[a-z0-9][a-z0-9-]{0,95}',args.window),'invalid window')
    for sha in [args.baseline_sha256,args.candidate_sha256]:require(re.fullmatch('[0-9a-f]{64}',sha),'unfrozen binary identity')
    source=args.source.resolve(strict=True)
    guard=Guard(args.window,source.parent,80*GIB)
    def stop(_sig,_frame):guard.stopped=True
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGINT,stop)
    guard.preflight()
    require({0,1}.issubset(os.sched_getaffinity(0)),'CPU01 unavailable')
    work,evidence=args.work_dir.resolve(),args.evidence_dir.resolve()
    require(not work.exists()and not evidence.exists()and work!=evidence and work not in evidence.parents and evidence not in work.parents,'fresh distinct directories required')
    binaries={'a':args.baseline.resolve(strict=True),'b':args.candidate.resolve(strict=True)}
    pins={'a':args.baseline_sha256,'b':args.candidate_sha256}
    for arm,path in binaries.items():require(digest_range(path,0,path.stat().st_size,guard.check)==pins[arm],'binary identity mismatch')
    guard.check();work.mkdir(parents=True);guard.check();evidence.mkdir(parents=True)
    env={key:os.environ[key]for key in ['HOME','USER','LOGNAME']if key in os.environ}
    env.update(PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH='',LC_ALL='C',LANG='C',TZ='UTC')
    hashes,commands,samples=[],[],[]
    def write(name,value):guard.check();(evidence/name).write_text(json.dumps(value,indent=2)+'\n')
    def warm(tag):
        started=time.monotonic();require(source.stat().st_size==SOURCE_BYTES,'source size changed')
        sha=digest_range(source,0,SOURCE_BYTES,guard.check)
        hashes.append(dict(tag=tag,bytes=SOURCE_BYTES,sha256=sha,elapsed_seconds=time.monotonic()-started));write('source-hashes.json',hashes)
        require(sha==SOURCE_SHA,'source identity changed')
    write('identity.json',dict(window=args.window,baseline=str(binaries['a']),baseline_sha256=pins['a'],baseline_source=args.baseline_source,candidate=str(binaries['b']),candidate_sha256=pins['b'],candidate_source=args.candidate_source,source=str(source),source_bytes=SOURCE_BYTES,source_sha256=SOURCE_SHA,runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,guard.check),scope='parser+resolve only; no writer/indexes/dominators/import',cpus=[0,1],planned_write_gib=0,policy='AB/BA/AB; full source SHA before each timed new process and after all; exact canonical fact+metadata hashes; all samples kept; no old sample pooling'))
    golden=None
    try:
        for pair in range(3):
            for arm in (['a','b']if pair%2==0 else ['b','a']):
                guard.preflight();tag=f'{pair:02d}-{arm}';location=work/tag;guard.check();location.mkdir()
                warm(tag+'-before-probe')
                prefix=evidence/tag
                command=['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}','-o',str(prefix)+'.time.json','/usr/bin/taskset','-c','0,1',str(binaries[arm]),str(source)]
                record=dict(tag=tag,argv=command,cwd=str(location),environment=env,utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime()))
                commands.append(record);write('commands.json',commands);started=time.monotonic();guard.check()
                with open(str(prefix)+'.stdout.json','w')as stdout,open(str(prefix)+'.stderr.txt','w')as stderr,open(str(prefix)+'.memory.jsonl','w')as memlog:
                    child=subprocess.Popen(command,cwd=location,env=env,stdout=stdout,stderr=stderr,start_new_session=True)
                    try:
                        while True:
                            mem=guard.check();memlog.write(json.dumps(dict(monotonic=time.monotonic(),available_bytes=mem['MemAvailable'],swap_used=mem['SwapTotal']-mem['SwapFree']))+'\n');memlog.flush()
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
                require(child.returncode==0,'probe failed')
                result=json.loads(Path(str(prefix)+'.stdout.json').read_text());signature=semantic(result);validate_measurement(result)
                require(result.get('packed_import')is(arm=='b'),'wrong probe feature/build')
                expected=(80,40)if arm=='a'else(64,24)
                require([(s['object_type_bytes'],s['edge_type_bytes'])for s in result['snapshots']]==[expected],'wrong fact layout')
                if golden is None:golden=signature
                require(signature==golden,'complete canonical semantic mismatch')
                metrics=json.loads(Path(str(prefix)+'.time.json').read_text());record['metrics']=metrics;write('commands.json',commands)
                samples.append(dict(pair=pair,arm=arm,metrics=metrics,probe=result));write('samples.json',samples)
                print(f'{tag}: full N/E+canonical facts/metadata PASS',flush=True)
            write(f'pair{pair}-gate.json',dict(pass_gate=True))
        warm('after-all-probes')
        for arm,path in binaries.items():require(digest_range(path,0,path.stat().st_size,guard.check)==pins[arm],'binary changed')
        write('status.json',dict(status='three-pair-parser-stage-pass',no_complete_import_claim=True,no_mat_claim=True))
    except BaseException as error:
        try:write('failure.json',dict(status='failed-preserved',error=str(error)))
        except Exception:pass
        raise

if __name__=='__main__':main()
