#!/usr/bin/env python3
"""Export existing perf.data as auditable stacks, reports, and interactive SVG."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess


def command(argv, path):
    with path.open('w') as output:
        subprocess.run(argv, stdout=output, check=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('capture', type=Path)
    p.add_argument('--flamegraph', type=Path, required=True)
    p.add_argument('--perf', default='/usr/lib/linux-tools/6.8.0-155-generic/perf')
    a = p.parse_args()
    base = a.capture.resolve()
    capture = json.loads((base / 'capture.json').read_text())
    label = capture.get('label', 'Native 6ef8d8a')
    event = capture.get('event', 'cpu-clock:u')
    units = 'sampled CPU ns' if event == 'cpu-clock' else 'sampled user CPU ns'
    data = str(base / 'perf.data')
    command([a.perf, 'script', '-i', data], base / 'perf.script')
    command(['perl', str(a.flamegraph / 'stackcollapse-perf.pl'), '--addrs', str(base / 'perf.script')], base / 'stacks.folded')
    command(['perl', str(a.flamegraph / 'flamegraph.pl'), '--title', f'{label}: {base.name} ({event})', '--countname', units, '--width', '1600', str(base / 'stacks.folded')], base / 'flamegraph.svg')
    for kind, flag in [('self', '--no-children'), ('inclusive', '--children')]:
        command([a.perf, 'report', '-i', data, '--stdio', flag, '--percent-limit', '0', '--call-graph', 'none'], base / f'perf-{kind}.txt')
    command([a.perf, 'report', '-i', data, '--header-only', '--stdio'], base / 'perf-header.txt')
    self_counts, inclusive, total = Counter(), Counter(), 0
    for line in (base / 'stacks.folded').read_text().splitlines():
        frames, count = line.rsplit(' ', 1)
        count = int(count)
        stack = frames.split(';')
        total += count
        self_counts[stack[-1]] += count
        for frame in set(stack):
            inclusive[frame] += count
    def top(counts):
        return [{'symbol': name, 'sampled_period_ns': count, 'sample_percent': round(count / total * 100, 3)} for name, count in counts.most_common(25)]
    stderr = (base / 'perf.stderr.txt').read_text()
    text = (base / 'perf-self.txt').read_text()
    lost = re.search(r'Total Lost Samples:\s*(\d+)', text)
    manifest = {
        'folded_total_sampled_period_ns': total,
        'raw_sample_records': len(re.findall(r'^\S+\s+\d+\s+[\d.]+:', (base / 'perf.script').read_text(), re.M)),
        'lost_samples_perf_report': int(lost.group(1)) if lost else None,
        'top_self_period_weighted': top(self_counts),
        'top_inclusive_period_weighted': top(inclusive),
        'notes': 'CPU-clock folded weights are sampled period nanoseconds, not event counts. Each stack counts once per frame for inclusive; never sum inclusive percentages. Not wall-time shares.',
        'flamegraph_repository': 'https://github.com/brendangregg/FlameGraph',
        'flamegraph_commit': subprocess.check_output(['git', '-C', str(a.flamegraph), 'rev-parse', 'HEAD'], text=True).strip(),
        'flamegraph_script_license': 'CDDL-1.0 (script headers; docs/cddl1.txt)',
        'perf_capture_log': stderr,
    }
    (base / 'summary.json').write_text(json.dumps(manifest, indent=2) + '\n')
    evidence = {}
    for path in base.iterdir():
        if path.is_file() and path.name != 'sha256.json':
            evidence[path.name] = hashlib.sha256(path.read_bytes()).hexdigest()
    (base / 'sha256.json').write_text(json.dumps(evidence, indent=2) + '\n')
    print(json.dumps({'capture': str(base), 'sampled_period_ns': total, 'lost': manifest['lost_samples_perf_report'], 'svg': str(base / 'flamegraph.svg')}))


if __name__ == '__main__':
    main()
