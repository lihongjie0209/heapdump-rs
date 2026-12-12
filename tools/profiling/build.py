#!/usr/bin/env python3
"""Build an isolated development stage harness against a selected product checkout."""
import argparse
import json
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import io
import tarfile


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--source-root',type=Path,default=Path(__file__).resolve().parents[2])
    p.add_argument('--instrument-stages', action='store_true')
    p.add_argument('--source-ref', default='e2f079e', help='immutable source revision for temporary stage-instrumented copies')
    p.add_argument('--tracked',action='store_true',help='instrument Rust global allocations; timings are perturbed')
    p.add_argument('--target-dir',type=Path)
    args=p.parse_args()
    source=args.source_root.resolve(strict=True)
    original=source
    generated=Path(tempfile.mkdtemp(prefix='heap-stage-profile-build-'))
    if args.instrument_stages:
        copied=Path(tempfile.mkdtemp(prefix='heap-stage-profile-source-'))
        archive=subprocess.run(['git','-C',str(source),'archive',args.source_ref,'Cargo.toml','Cargo.lock','crates'],capture_output=True,check=True).stdout
        with tarfile.open(fileobj=io.BytesIO(archive)) as files:
            files.extractall(copied,filter='data')
        from instrument import instrument
        instrument(copied)
        source=copied
    import shutil
    if (source/'Cargo.lock').exists():shutil.copyfile(source/'Cargo.lock',generated/'Cargo.lock')
    script=Path(__file__).resolve().parent/'main.rs'
    manifest='''[package]
name = "heap-stage-profile"
version = "0.1.0"
edition = "2024"
[workspace]
[features]
track-rust-alloc = []
[[bin]]
name = "heap-stage-profile"
path = MAIN
[dependencies]
serde_json = "1"
sha2 = "0.10"
'''.replace('MAIN',json.dumps(str(script)))
    for crate in ['heap-parser','heap-analyzer','heap-model','heap-store']:
        manifest+=f'{crate} = {{ path = {json.dumps(str(source/"crates"/crate))}, default-features = false }}\n'
    (generated/'Cargo.toml').write_text(manifest)
    env=dict(os.environ,DUCKDB_STATIC='1',DUCKDB_LIB_DIR=str(original/'target/duckdb-static-v2.0.1'),
             CARGO_TARGET_DIR=str((args.target_dir or original/'target/static').resolve()))
    command=['cargo','build','--release','--manifest-path',str(generated/'Cargo.toml'),'-j','2']
    if args.tracked:command+=['--features','track-rust-alloc']
    subprocess.run(command,env=env,check=True)
    binary=Path(env['CARGO_TARGET_DIR'])/'release/heap-stage-profile'
    output=script.parent/('heap-stage-profile-tracked' if args.tracked else ('heap-stage-profile-instrumented' if args.instrument_stages else 'heap-stage-profile'))
    # Keep diagnostic binaries out of Git and do not overwrite frozen heapdump.
    import shutil
    shutil.copyfile(binary,output)
    output.chmod(0o755)
    provenance={'binary':str(output),'binary_sha256':hashlib.sha256(output.read_bytes()).hexdigest(),'manifest':str(generated/'Cargo.toml'),'source_root':str(source),'tracked':args.tracked,'instrument_stages':args.instrument_stages,'source_ref':args.source_ref,
      'tool_source_sha256':{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in script.parent.glob('*.py')},
      'product_source_sha256':{str(p.relative_to(source)):hashlib.sha256(p.read_bytes()).hexdigest() for p in source.glob('crates/*/src/*.rs')}}
    output.with_suffix('.build.json').write_text(json.dumps(provenance,indent=2)+'\n')
    print(json.dumps(provenance))


if __name__=='__main__':main()
