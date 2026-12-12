#!/usr/bin/env python3
"""Reject raw memory captures and recognizable credentials without printing secrets."""
import argparse
import fnmatch
import re
import subprocess

PATTERNS = [
    ('private-key', re.compile(rb'-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----')),
    ('github-token', re.compile(rb'(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{50,})')),
    ('aws-key', re.compile(rb'AKIA[0-9A-Z]{16}')),
    ('slack-token', re.compile(rb'xox[baprs]-[A-Za-z0-9-]{30,}')),
]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ref', default='HEAD')
    args = parser.parse_args()
    commit = subprocess.check_output(['git', 'rev-parse', '--verify', args.ref+'^{commit}'], text=True).strip()
    lines = subprocess.check_output(['git', 'rev-list', '--objects', commit], text=True).splitlines()
    objects = dict(line.split(' ', 1) if ' ' in line else (line, '') for line in lines)
    process = subprocess.Popen(['git', 'cat-file', '--batch'], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    failures = []; count = 0
    for oid, path in objects.items():
        process.stdin.write((oid+'\n').encode()); process.stdin.flush()
        header = process.stdout.readline().split()
        if len(header) != 3:
            raise RuntimeError('invalid git object response')
        size = int(header[2]); data = process.stdout.read(size); process.stdout.read(1)
        if header[1] != b'blob':
            continue
        count += 1
        if any(fnmatch.fnmatch(path, pattern) for pattern in ['*/perf.data', '*/perf.data.*', '*.perf.data', '*.perf.data.*']) or data[:8] in [b'PERFILE2', b'2ELIFREP']:
            failures.append((path, 'raw-memory-capture'))
        for category, pattern in PATTERNS:
            if pattern.search(data): failures.append((path, category))
    process.stdin.close()
    if process.wait(): raise RuntimeError('git object scan failed')
    if failures:
        for path, category in failures: print(f'PUBLICATION BLOCKED: {category}: {path}')
        raise SystemExit(1)
    print(f'Public history check passed: {count} blobs; no raw perf captures or recognized credentials')

if __name__ == '__main__':
    main()
