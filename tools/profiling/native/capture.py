#!/usr/bin/env python3
"""Capture a bounded native CLI CPU profile without rebuilding the product."""
import argparse
import hashlib
import json
import os
import signal
from pathlib import Path
import subprocess
import time


def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--dump', type=Path, required=True)
    p.add_argument('--database', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    p.add_argument('--label', default='native', help='Artifact version label, not a performance claim')
    p.add_argument('--source-commit', help='Source commit of the supplied frozen binary')
    p.add_argument('--expect-binary-sha256', help='Refuse to profile a different binary')
    p.add_argument('--mode', choices=['import', 'null-count', 'long-max'], required=True)
    p.add_argument('--stat', action='store_true', help='Also count faults and selected syscalls for this workload')
    p.add_argument('--event', choices=['cpu-clock:u', 'cpu-clock'], default='cpu-clock:u')
    p.add_argument('--perf', default='/usr/lib/linux-tools/6.8.0-155-generic/perf')
    a = p.parse_args()
    binary_sha = sha(a.binary)
    if a.expect_binary_sha256 and binary_sha != a.expect_binary_sha256.lower():
        raise SystemExit('frozen binary SHA-256 mismatch')
    out = a.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    catalog = out / 'catalog'
    argv = [str(a.binary.resolve()), '--quiet', '--format', 'json', '--catalog-dir', str(catalog)]
    if a.mode == 'import':
        if a.database.exists():
            raise SystemExit('refuse to overwrite existing import DB')
        a.database.parent.mkdir(parents=True, exist_ok=True)
        argv += ['import', str(a.dump.resolve()), '--output', str(a.database.resolve()), '--name', 'profile']
    else:
        predicate = 'n.payload = null' if a.mode == 'null-count' else 'n.number = 9223372036854775807'
        projection = 'count(*)' if a.mode == 'null-count' else 'n.number'
        argv += ['query', str(a.database.resolve()), '--oql', f'SELECT {projection} AS value FROM ScaleFixture$Node n WHERE {predicate}']
    counters = [
        'page-faults', 'minor-faults', 'major-faults', 'context-switches', 'cpu-migrations',
        *['syscalls:sys_enter_' + name for name in [
            'read', 'write', 'lseek', 'pread64', 'pwrite64', 'fsync', 'fdatasync',
            'mmap', 'munmap', 'brk', 'ftruncate', 'fallocate', 'openat', 'close'
        ]]
    ]
    workload = argv
    if a.stat:
        workload = [a.perf, 'stat', '-x,', '-o', str(out / 'perf-stat.csv'), '-e', ','.join(counters), '--', *argv]
    command = [a.perf, 'record', '-F', '199', '-e', a.event, '--call-graph', 'dwarf,8192', '-m', '256', '-o', str(out / 'perf.data'), '--', 'taskset', '-c', '0,1', '/usr/bin/time', '-v', '-o', str(out / 'workload.time.txt'), *workload]
    manifest = {
        'mode': a.mode, 'label': a.label, 'source_commit': a.source_commit,
        'binary': str(a.binary.resolve()), 'binary_sha256': binary_sha,
        'dump': str(a.dump.resolve()), 'dump_sha256': sha(a.dump), 'dump_bytes': a.dump.stat().st_size,
        'database': str(a.database.resolve()), 'argv': command, 'timeout_seconds': 170, 'termination_grace_seconds': 8,
        'perf_version': subprocess.check_output([a.perf, '--version'], text=True).strip(),
        'uname': list(os.uname()), 'recording_started_utc': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()),
        'perf_stat_counters': counters if a.stat else [],
        'frequency_hz': 199, 'event': a.event, 'callgraph': 'dwarf,8192', 'cpu_affinity': '0,1',
        'notes': 'Instrumented wall/RSS only; CPU samples are not wall-time attribution; event modifiers determine kernel coverage. Warm OS cache; shared WSL machine.'
    }
    start = time.monotonic()
    with (out / 'stdout.json').open('w') as stdout, (out / 'perf.stderr.txt').open('w') as stderr:
        process = subprocess.Popen(command, stdout=stdout, stderr=stderr, start_new_session=True)
        try:
            manifest['exit_code'] = process.wait(timeout=170)
        except subprocess.TimeoutExpired:
            manifest['timed_out'] = True
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
            manifest['exit_code'] = 124
    manifest['record_wall_seconds'] = time.monotonic() - start
    if a.database.exists():
        manifest['database_bytes'] = a.database.stat().st_size
    if (out / 'perf.data').exists():
        manifest['perf_data_bytes'] = (out / 'perf.data').stat().st_size
    (out / 'capture.json').write_text(json.dumps(manifest, indent=2) + '\n')
    print(json.dumps(manifest, indent=2))
    return manifest['exit_code']


if __name__ == '__main__':
    raise SystemExit(main())
