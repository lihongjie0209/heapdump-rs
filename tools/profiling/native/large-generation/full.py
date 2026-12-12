#!/usr/bin/env python3
"""Explicit full H2 capture entry; invoke only in a root-authorized CPU window."""
import argparse
import json
from pathlib import Path
import subprocess
import time

import pilots


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--rows', type=int, choices=[2_120_000], required=True)
    args = parser.parse_args()
    root = args.root.resolve()
    pilots.guard(root)
    summary = json.loads((root / 'pilot-summary.json').read_text())
    if summary['pilot_rows'] != [50_000, 250_000] or summary['proposed_full_rows'] != args.rows:
        raise RuntimeError('approved row count differs from recorded pilot fit')
    current_source = pilots.digest(Path(__file__).with_name('H2LargeLoad.java'))
    for rows in [50_000, 250_000]:
        result = json.loads((root / f'pilot-{rows}/result.json').read_text())
        if result['generator_source_sha256'] != current_source or result['h2_jar_sha256'] != pilots.JAR_SHA:
            raise RuntimeError('full input differs from successful pilots')
    dependency = pilots.jar(root)
    classes = root / 'full-classes'
    classes.mkdir(exist_ok=True)
    deadline = time.monotonic() + 900
    subprocess.run(['javac', '--release', '17', '-d', str(classes),
                    str(Path(__file__).with_name('H2LargeLoad.java'))], check=True, timeout=60)
    subprocess.run(['java', '-cp', str(classes), 'H2LargeLoad', '--self-test'], check=True, timeout=30)
    result = pilots.capture(root, classes, dependency, args.rows, deadline,
                            directory_name=f'full-{args.rows}')
    if not 8_000_000_000 <= result['dump_bytes'] <= 12_000_000_000:
        raise RuntimeError('full HPROF outside 8–12 decimal GB; retain it, do not silently relabel/retry')
    print(json.dumps({'full_size_gate_pass': True, 'rows': args.rows,
                      'dump_bytes': result['dump_bytes'], 'dump_sha256': result['dump_sha256'],
                      'next_step': 'Generation only; MAT/native correctness and benchmarks remain separate'}, indent=2))


if __name__ == '__main__':
    main()
