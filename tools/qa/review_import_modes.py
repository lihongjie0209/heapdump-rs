#!/usr/bin/env python3
"""Run existing CLI fault/invariant checks across opt-in import modes."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--fault-publication', action='store_true')
    args = parser.parse_args()
    binary = str(args.binary.resolve(strict=True))
    results = {}
    for label, flags in [
        ('standard-workers1', []),
        ('standard-workers2', ['--parse-threads', '2']),
        ('copy-first-workers1', ['--copy-first']),
        ('copy-first-workers2', ['--copy-first', '--parse-threads', '2']),
    ]:
        with tempfile.TemporaryDirectory(prefix='heap-import-mode-') as directory:
            wrapper = Path(directory)/'heapdump-mode'
            wrapper.write_text(f'''#!{sys.executable}
import os,sys
args=sys.argv[1:]
index=0
while index<len(args):
    if args[index] in ('--catalog-dir','--format'): index+=2
    elif args[index]=='--quiet': index+=1
    else: break
if index<len(args) and args[index]=='import': args[index+1:index+1]={flags!r}
os.execv({binary!r},[{binary!r},*args])
''')
            wrapper.chmod(0o755)
            command = [sys.executable, str(Path(__file__).with_name('review_cli.py')), '--binary', str(wrapper)]
            if args.fault_publication: command.append('--fault-publication')
            process = subprocess.run(command, text=True, capture_output=True, timeout=180)
            if process.returncode:
                raise RuntimeError(f'{label}: {process.stdout} {process.stderr}')
            result = json.loads(process.stdout)
            if not all(check['pass'] for check in result['checks'].values()):
                raise RuntimeError(f'{label}: failed check')
            results[label] = result
    print(json.dumps({'status':'pass','modes':results}, indent=2))

if __name__ == '__main__':
    main()
