#!/usr/bin/env python3
"""Rerun baseline workspace tests and existing fault harness after benchmarks."""
from common import *
env.update(DUCKDB_STATIC='1',DUCKDB_LIB_DIR='/root/code/heapdump-rs/target/duckdb-static-v2.0.1',CARGO_TARGET_DIR='/root/code/heapdump-rs/target/static')
for name,cmd in [('workspace-tests',['cargo','test','--workspace','--locked','--no-default-features','-j','2']),('benchmark-tests',[sys.executable,'-m','unittest','discover','-s','tools/benchmark','-p','test_*.py']),('fault-review',[sys.executable,'/root/code/heapdump-rs/tools/qa/review_cli.py','--binary',BIN,'--fault-publication'])]:
    try:b.measured(cmd,E/name,300,env)
    except RuntimeError as e:print(name,e,flush=True)
