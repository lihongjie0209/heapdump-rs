#!/usr/bin/env python3
"""Root-scheduled read-only sort experiment, bounded by physical-volume lease."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'remote-validation'))
from p2_ab import Guard, digest_range
from fresh_h2_large import GIB, require
SOURCE_BYTES = 9974245298
SOURCE_SHA = 'b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
ALGORITHMS = {'std','msd','radsort','radsort-cached','rayon2','rdst-indirect2'}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ['binary','source','evidence-dir']:
        p.add_argument('--'+name,type=Path,required=True)
    for name in ['binary-sha256','source-revision','window']:
        p.add_argument('--'+name,required=True)
    a=p.parse_args()
    source=a.source.resolve(strict=True);binary=a.binary.resolve(strict=True)
    guard=Guard(a.window,source.parent,80*GIB)
    for sig in [signal.SIGTERM,signal.SIGINT]:
        signal.signal(sig,lambda _sig,_frame:setattr(guard,'stopped',True))
    guard.preflight()
    require(digest_range(binary,0,binary.stat().st_size,guard.check)==a.binary_sha256,'binary mismatch')
    out=a.evidence_dir.resolve();require(not out.exists(),'fresh evidence required');out.mkdir(parents=True)
    identity=dict(binary_sha256=a.binary_sha256,source_revision=a.source_revision,source_sha256=SOURCE_SHA,
                  source_bytes=SOURCE_BYTES,cpus=[0,1],threads=2,scope='warm in-process sort only; no import/MAT claim',
                  runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,guard.check))
    (out/'identity.json').write_text(json.dumps(identity,indent=2)+'\n')
    def check():
        guard.check()
        require(sum(f.stat().st_blocks*512 for f in out.iterdir() if f.is_file())<32*1024**2,'32MiB log limit')
    tasks=[('synthetic', '1000000',d) for d in ['random','aligned','sorted','reversed','equal','runs']]+[('real',str(source),'all')]
    records=[]
    for mode,input_arg,parameter in tasks:
        guard.preflight()
        if mode=='real':
            require(source.stat().st_size==SOURCE_BYTES,'source length changed')
            require(digest_range(source,0,SOURCE_BYTES,check)==SOURCE_SHA,'source mismatch')
        tag=parameter if mode=='synthetic' else 'h2-real'
        command=['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}',
                 '-o',str(out/(tag+'.time.json')),'/usr/bin/taskset','-c','0,1',str(binary),mode,input_arg,parameter]
        started=time.monotonic();check()
        with (out/(tag+'.stdout.jsonl')).open('w') as stdout,(out/(tag+'.stderr.txt')).open('w') as stderr:
            child=subprocess.Popen(command,cwd=out,env=dict(PATH='/nonexistent',LC_ALL='C',LANG='C',TZ='UTC'),
                                   stdout=stdout,stderr=stderr,start_new_session=True)
            try:
                while child.poll() is None:
                    check();require(time.monotonic()-started<900,'900s command limit');time.sleep(0.5)
            finally:
                if child.poll() is None:
                    os.killpg(child.pid,signal.SIGTERM)
                    try:child.wait(timeout=5)
                    except subprocess.TimeoutExpired:os.killpg(child.pid,signal.SIGKILL)
                child.wait()
            require(child.returncode==0,'sort workload failed')
        lines=[json.loads(l) for l in (out/(tag+'.stdout.jsonl')).read_text().splitlines()]
        require(len(lines)==19 and lines[0]['kind']=='identity' and lines[0]['record_bytes']==64,'output inventory mismatch')
        require(lines[0]['count']==(32336395 if mode=='real' else 1000000),'record count mismatch')
        require({(r['algorithm'],r['round']) for r in lines[1:]}=={(alg,n) for alg in ALGORITHMS for n in range(3)},'sample matrix mismatch')
        require(all(r['exact'] is True for r in lines[1:]),'full record verification failed')
        records.append(dict(tag=tag,argv=command,exit_code=child.returncode,observed_seconds=time.monotonic()-started))
        (out/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
        print(tag+': all18 complete-record checks PASS',flush=True)
    require(digest_range(source,0,SOURCE_BYTES,check)==SOURCE_SHA,'final source changed')
    require(digest_range(binary,0,binary.stat().st_size,check)==a.binary_sha256,'final binary changed')
    (out/'status.json').write_text(json.dumps(dict(status='pass',samples=126,full_record_exact=True))+'\n')


if __name__=='__main__':main()
