#!/usr/bin/env python3
"""Read-only parser CPU profile; a live root-controlled physical-volume lease is required."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import time
from ab import (Guard, GIB, SOURCE_BYTES, SOURCE_SHA, digest_range, require,
                semantic, validate_log_budget)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ['probe', 'source', 'evidence-dir', 'flamegraph']:
        p.add_argument('--' + name, type=Path, required=True)
    p.add_argument('--probe-sha256', required=True)
    p.add_argument('--window', required=True)
    p.add_argument('--workers', type=int, choices=[1, 2], required=True)
    a = p.parse_args()
    source = a.source.resolve(strict=True)
    guard = Guard(a.window, source.parent, 80 * GIB)
    for sig in [signal.SIGTERM, signal.SIGINT]:
        signal.signal(sig, lambda _sig, _frame: setattr(guard, 'stopped', True))
    guard.preflight()
    require(source.stat().st_size == SOURCE_BYTES, 'source size mismatch')
    require(digest_range(source, 0, SOURCE_BYTES, guard.check) == SOURCE_SHA, 'source SHA mismatch')
    probe = a.probe.resolve(strict=True)
    require(digest_range(probe, 0, probe.stat().st_size, guard.check) == a.probe_sha256, 'probe SHA mismatch')
    out = a.evidence_dir.resolve()
    require(not out.exists(), 'fresh output required')
    out.mkdir(parents=True)
    perf = '/usr/lib/linux-tools/6.8.0-155-generic/perf'
    env = dict(PATH='/usr/bin:/bin', LC_ALL='C', LANG='C', TZ='UTC')
    def run(argv, stdout_name, stderr_name):
        guard.check()
        started = time.monotonic()
        with (out / stdout_name).open('w') as stdout, (out / stderr_name).open('w') as stderr:
            child = subprocess.Popen(list(map(str, argv)), cwd=out, env=env,
                                     stdout=stdout, stderr=stderr, start_new_session=True)
            try:
                while child.poll() is None:
                    guard.check()
                    validate_log_budget(out, out / 'nonexistent')
                    require(time.monotonic() - started < 900, 'profile command deadline')
                    time.sleep(0.5)
            finally:
                if child.poll() is None:
                    os.killpg(child.pid, signal.SIGTERM)
                    try:
                        child.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        os.killpg(child.pid, signal.SIGKILL)
                child.wait()
            require(child.returncode == 0, 'profile command failed')
    argv = [perf, 'record', '-F', '199', '-e', 'cpu-clock', '--call-graph', 'fp',
            '-m', '256', '-o', out / 'perf.data', '--', '/usr/bin/taskset', '-c', '0,1',
            probe, source, str(a.workers)]
    (out / 'identity.json').write_text(json.dumps(dict(argv=list(map(str, argv)),
        probe_sha256=a.probe_sha256, source_sha256=SOURCE_SHA, source_bytes=SOURCE_BYTES,
        scope='whole probe sampled; parser stacks distinguished from signature; frame pointers, no DWARF stack memory'), indent=2)+'\n')
    run(argv, 'stdout.json', 'perf.stderr.txt')
    result = json.loads((out / 'stdout.json').read_text())
    require(semantic(result)['sha256'] == '6caee261efe61b2171343df37279e12d57cc3e4e96a23bb8dddcb8c8e21a59a6', 'canonical mismatch')
    run([perf, 'script', '-i', out / 'perf.data'], 'perf.script', 'script.stderr.txt')
    run(['perl', a.flamegraph / 'stackcollapse-perf.pl', out / 'perf.script'], 'stacks.folded', 'collapse.stderr.txt')
    run(['perl', a.flamegraph / 'flamegraph.pl', '--title', '10GB parser probe (includes post-parse verification)', out / 'stacks.folded'], 'flamegraph.svg', 'render.stderr.txt')
    for name, mode in [('self', '--no-children'), ('inclusive', '--children')]:
        run([perf, 'report', '-i', out / 'perf.data', '--stdio', mode, '--percent-limit', '0.5', '--call-graph', 'none'], 'perf-'+name+'.txt', name+'.stderr.txt')
    require(digest_range(source, 0, SOURCE_BYTES, guard.check) == SOURCE_SHA, 'source changed')
    require(digest_range(probe, 0, probe.stat().st_size, guard.check) == a.probe_sha256, 'probe changed')
    (out / 'status.json').write_text(json.dumps(dict(status='profile-pass', no_import_or_mat_claim=True))+'\n')


if __name__ == '__main__':
    main()
