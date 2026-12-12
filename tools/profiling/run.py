#!/usr/bin/env python3
"""Run a stage harness and extract probe timings; no product changes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess


def extract_probes(text):
    probes=[]
    for line in text.splitlines():
        if not line.startswith('HEAP_PROFILE_STAGE\t'):continue
        _,label,seconds,*memory=line.split('\t')
        metrics={'stage':label,'elapsed_seconds':float(seconds)}
        for key,value in re.findall(r'(VmRSS|VmHWM):\s*(\d+)\s+kB', '\t'.join(memory)):
            metrics[key+'_kib']=int(value)
        probes.append(metrics)
    return probes


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary',type=Path,required=True)
    p.add_argument('--dump',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    p.add_argument('--experiment',choices=['baseline','skip-object-field-json','defer-secondary-indexes'],default='baseline')
    p.add_argument('--summarize-only', action='store_true')
    p.add_argument('--analysis-first',action='store_true')
    p.add_argument('--parse-only',action='store_true')
    p.add_argument('--trim-diagnostic',action='store_true')
    args=p.parse_args()
    out=args.output.resolve()
    out.parent.mkdir(parents=True,exist_ok=True)
    env=dict(os.environ)
    env.pop('HEAP_PROFILE_SKIP_OBJECT_FIELDS_JSON',None)
    env.pop('HEAP_PROFILE_DEFER_SECONDARY_INDEXES',None)
    if args.experiment=='skip-object-field-json':env['HEAP_PROFILE_SKIP_OBJECT_FIELDS_JSON']='1'
    if args.experiment=='defer-secondary-indexes':env['HEAP_PROFILE_DEFER_SECONDARY_INDEXES']='1'
    command=[str(args.binary.resolve()),str(args.dump.resolve()),str(out)]
    for name in ['analysis-first','parse-only','trim-diagnostic']:
        if getattr(args,name.replace('-','_')):command+=['--'+name]
    timing=out.with_suffix('.time.json')
    if not args.summarize_only:
        with out.with_suffix('.stdout.log').open('w') as stdout,out.with_suffix('.stderr.log').open('w') as stderr:
            subprocess.run(['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M,"exit_code":%x}','-o',str(timing),*command],env=env,stdout=stdout,stderr=stderr,check=True)
    probes=extract_probes(out.with_suffix('.stderr.log').read_text())
    report={'binary':str(args.binary.resolve()),'binary_sha256':hashlib.file_digest(args.binary.open('rb'),'sha256').hexdigest(),
            'experiment':args.experiment,'command':command,'timing':json.loads(timing.read_text()),
            'probes':probes,'events':json.loads((out/'events.json').read_text()),'database_bytes':(out/'profile.duckdb').stat().st_size if (out/'profile.duckdb').exists() else None}
    (out/'stage-summary.json').write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps({'output':str(out),'timing':report['timing'],'probes':probes},indent=2))


if __name__=='__main__':main()
