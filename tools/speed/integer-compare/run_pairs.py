#!/usr/bin/env python3
"""Local query-interpreter diagnostic; immutable frozen binaries, no heap/MAT."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import time

BASELINE = 'e04c002de070cd3f9abfd7b7969131fae18b15e44310a1e279ba5106c0138eb1'
CANDIDATE = '7591543a97dafcda9d764b6ee69f1956dee7c6af6871f70bcea2efa8a1883b78'
ROWS = 262144


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', required=True, type=Path)
    parser.add_argument('--candidate', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    args = parser.parse_args()
    binaries = {'a': args.baseline.resolve(strict=True), 'b': args.candidate.resolve(strict=True)}
    if digest(binaries['a']) != BASELINE or digest(binaries['b']) != CANDIDATE:
        raise RuntimeError('frozen binary SHA mismatch')
    if not {0, 1}.issubset(os.sched_getaffinity(0)):
        raise RuntimeError('CPU0/1 unavailable')
    output = args.output.resolve()
    if output.exists():
        raise RuntimeError('fresh output directory required')
    output.mkdir(parents=True)
    samples = []
    for pair in range(3):
        for arm in (['a', 'b'] if pair % 2 == 0 else ['b', 'a']):
            prefix = output / f'{pair:02d}-{arm}'
            command = ['/usr/bin/time', '-f', '{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}', '-o', str(prefix) + '.time.json', '/usr/bin/taskset', '-c', '0,1', str(binaries[arm]), str(ROWS), 'time']
            started = time.monotonic()
            result = subprocess.run(command, capture_output=True, text=True, check=False, timeout=30)
            observed = time.monotonic() - started
            Path(str(prefix) + '.stdout.json').write_text(result.stdout)
            Path(str(prefix) + '.stderr.txt').write_text(result.stderr)
            if result.returncode:
                raise RuntimeError(f'query failed: {arm}, exit{result.returncode}')
            data = json.loads(result.stdout)
            expected = dict(items=[dict(address=str(ROWS), value='9223372036854775807')], next_cursor=None, next_offset=None, scanned_rows=str(ROWS), truncated=False)
            if data['result'] != expected or data['rows'] != ROWS or data['counting_enabled'] is not False:
                raise RuntimeError('complete query result mismatch')
            samples.append(dict(pair=pair, arm=arm, command=command, observed_wall_seconds=observed, metrics=json.loads(Path(str(prefix) + '.time.json').read_text()), diagnostic=data))
            (output / 'samples.json').write_text(json.dumps(samples, indent=2) + '\n')
    if digest(binaries['a']) != BASELINE or digest(binaries['b']) != CANDIDATE:
        raise RuntimeError('binary changed')
    medians = {arm: statistics.median(s['diagnostic']['elapsed_seconds'] for s in samples if s['arm'] == arm) for arm in ['a', 'b']}
    summary = dict(samples=6, rows=ROWS, baseline_sha256=BASELINE, candidate_sha256=CANDIDATE, internal_query_elapsed_medians=medians, wall_ratio=medians['a'] / medians['b'], scope='local generated streaming source; no heap I/O/MAT; allocator wrapper present with counting disabled; shared host not fully isolated')
    (output / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary))


if __name__ == '__main__':
    main()
