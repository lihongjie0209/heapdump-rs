#!/usr/bin/env python3
"""Typed primitive field query-only new-process A/B on one immutable SHA-warmed snapshot."""
import argparse
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import time

from fresh_h2_large import GIB, QUERY, require
from p2_ab import Guard, digest_range

BASELINE_SHA='baeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da'
WINDOW='root-h2-reader-profile-20261213-18'
DB_SHA='87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa'
DB_BYTES=16946302855
GOLDEN_ITEM={'address':'12885736432','value':'9223372036854775807'}


def validate_result(data):
    require(data.get('truncated') is False, 'query incomplete')
    require('next_cursor'in data and data['next_cursor']is None and 'next_offset'in data and data['next_offset']is None,'query cursor not complete/null')
    scanned=data.get('scanned_rows')
    require(type(scanned)in(int,str) and re.fullmatch(r'\d+',str(scanned)) and int(scanned)==6266176,'full class scanned_rows mismatch')
    require(data.get('items')==[GOLDEN_ITEM],'frozen complete address/exact-long projection mismatch')
    return data


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['baseline','candidate','database','work-dir','evidence-dir']:
        parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--window',required=True)
    parser.add_argument('--candidate-sha256',required=True)
    parser.add_argument('--candidate-source',required=True)
    parser.add_argument('--min-free-gib',type=int,choices=[80],required=True)
    parser.add_argument('--planned-write-gib',type=int,choices=[0],required=True)
    args=parser.parse_args()
    candidate_sha=args.candidate_sha256
    candidate_source=args.candidate_source
    require(args.window==WINDOW,'wrong authorization window')
    require(type(candidate_sha)is str and re.fullmatch(r'[0-9a-f]{64}',candidate_sha),'candidate not frozen; refuse run')
    require(type(candidate_source)is str and re.fullmatch(r'[0-9a-f]{7,40}',candidate_source),'candidate source not frozen; refuse run')
    database=args.database.resolve(strict=True)
    guard=Guard(args.window,database.parent,args.min_free_gib*GIB)
    def stop(_signum,_frame):guard.stopped=True
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGINT,stop)
    guard.preflight()
    require({0,1}.issubset(os.sched_getaffinity(0)),'CPU0,1 unavailable')
    binaries={'a':args.baseline.resolve(strict=True),'b':args.candidate.resolve(strict=True)}
    for arm,sha in [('a',BASELINE_SHA),('b',candidate_sha)]:
        require(digest_range(binaries[arm],0,binaries[arm].stat().st_size,guard.check)==sha,'frozen binary SHA mismatch')
    require(database.stat().st_size==DB_BYTES,'database bytes mismatch')
    work,evidence=args.work_dir.resolve(),args.evidence_dir.resolve()
    require(not work.exists()and not evidence.exists()and work!=evidence and work not in evidence.parents and evidence not in work.parents,'fresh distinct directories required')
    guard.check();work.mkdir(parents=True)
    guard.check();evidence.mkdir(parents=True)
    env={key:os.environ[key]for key in ['HOME','USER','LOGNAME','TMPDIR']if key in os.environ}
    env.update(PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH='',LC_ALL='C',LANG='C',TZ='UTC')
    samples,commands,hashes=[],[],[]
    def write(name,value):
        guard.check();(evidence/name).write_text(json.dumps(value,indent=2)+'\n')
    def warm(tag):
        guard.check();started=time.monotonic()
        require(database.stat().st_size==DB_BYTES,'database size changed')
        value=digest_range(database,0,DB_BYTES,guard.check)
        hashes.append(dict(tag=tag,sha256=value,bytes=DB_BYTES,elapsed_seconds=time.monotonic()-started))
        write('database-hashes.json',hashes)
        require(value==DB_SHA,'database immutable wholefile SHA mismatch')
    write('identity.json',dict(window=args.window,baseline=str(binaries['a']),baseline_sha256=BASELINE_SHA,baseline_source='010383b',candidate=str(binaries['b']),candidate_sha256=candidate_sha,candidate_source=candidate_source,database=str(database),database_bytes=DB_BYTES,database_sha256=DB_SHA,min_free_gib=80,planned_write_gib=0,query=QUERY,cpus=[0,1],runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,guard.check),policy='AB/BA/AB new processes, same immutable existing DB; full DB SHA-warm before EACH timed query; no imports/copies/graph analysis/cache flush/query warmup; no prior-sample pooling'))
    golden=None
    try:
        for pair in range(1):
            for arm in ['a']:
                guard.preflight()
                tag=f'{pair:02d}-{arm}';location=work/tag;guard.check();location.mkdir()
                warm(tag+'-before-query')
                prefix=evidence/tag
                argv=[binaries[arm],'--catalog-dir',location/'empty-catalog','--format','json','--quiet','query',database,'--oql',QUERY,'--limit','1000','--offset','0']
                command=['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}','-o',str(prefix)+'.time.json','/usr/bin/taskset','-c','0,1','/usr/lib/linux-tools/6.8.0-155-generic/perf','record','-F','99','-e','cpu-clock','--call-graph','dwarf,8192','-m','256','-o',str(prefix)+'.perf.data','--',*map(str,argv)]
                record=dict(tag=tag,argv=command,cwd=str(location),environment=env,utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime()))
                commands.append(record);write('commands.json',commands)
                started=time.monotonic();guard.check()
                with open(str(prefix)+'.stdout.json','w')as stdout,open(str(prefix)+'.stderr.txt','w')as stderr,open(str(prefix)+'.memory.jsonl','w')as memlog:
                    child=subprocess.Popen(command,cwd=location,env=env,stdout=stdout,stderr=stderr,start_new_session=True)
                    try:
                        while True:
                            mem=guard.check()
                            memlog.write(json.dumps(dict(monotonic=time.monotonic(),available_bytes=mem['MemAvailable'],swap_used=mem['SwapTotal']-mem['SwapFree']))+'\n');memlog.flush()
                            require(time.monotonic()-started<=900,'900s query deadline')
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
                require(child.returncode==0,'query failed')
                payload=json.loads(Path(str(prefix)+'.stdout.json').read_text())
                require(payload.get('code')=='OK','query response failed')
                data=validate_result(payload['data'])
                if golden is None:golden=data
                require(data==golden,'query result differs from first frozen baseline')
                metrics=json.loads(Path(str(prefix)+'.time.json').read_text());record['metrics']=metrics;write('commands.json',commands)
                samples.append(dict(pair=pair,arm=arm,metrics=metrics,result=data));write('samples.json',samples)
                print(f'{tag}: complete6266176 scanned rows/exact projection PASS',flush=True)
            write(f'pair{pair}-gate.json',dict(pass_gate=True))
        warm('after-all-queries')
        write('status.json',dict(status='single-profile-pass',scope='SHA-warmed same immutable DB; typed primitive field value only; no MAT claim'))
    except BaseException as error:
        try:write('failure.json',dict(error=str(error),status='failed-preserved'))
        except Exception:pass
        raise


if __name__=='__main__':main()
