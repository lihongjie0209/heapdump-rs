#!/usr/bin/env python3
"""Independent sequential validation driver. Large dumps/DBs stay in /tmp."""
import sys,os,json,subprocess,hashlib,importlib.util,shutil
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('baseline',ROOT/'tools/benchmark/run_baseline.py')
b=importlib.util.module_from_spec(spec);spec.loader.exec_module(b)
BIN=Path(os.environ.get('HEAPDUMP_BIN','/root/code/heapdump-rs/target/static/release/heapdump'))
MAT=Path(os.environ.get('MAT_HOME','/root/code/heapdump-rs-worktrees/cli-analyzer/references/mat-1.17.0/mat'))
WORK=Path(os.environ.get('VALIDATION_WORK','/tmp/heap-independent-validation-20261212'));WORK.mkdir(exist_ok=True)
E=ROOT/'tools/validation/evidence';E.mkdir(exist_ok=True)
CPUS=sorted(os.sched_getaffinity(0))[:2];os.sched_setaffinity(0,CPUS)
env=dict(os.environ,LC_ALL='C',LANG='C',TZ='UTC')
if not (E/'identity.json').exists():
    b.write_json(E/'identity.json',dict(binary=str(BIN),binary_sha256=hashlib.sha256(BIN.read_bytes()).hexdigest(),source_revision=subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip(),cpus=CPUS,uname=subprocess.check_output(['uname','-a'],text=True),meminfo=Path('/proc/meminfo').read_text(),ldd=subprocess.run(['ldd',BIN],capture_output=True,text=True).stdout))
