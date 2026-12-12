#!/usr/bin/env python3
"""Filter default perf-script by captured native TGID, preserving period weights.
Run offline after the CPU window. Input must include TGID/TID via perf script
-F comm,pid,tid,time,period,event,ip,sym,dso. Never infer identity from comm.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re

HEADER = re.compile(r'^\s*(.+?)\s+(\d+)/(\d+)\s+[\d.]+:\s+(\d+)\s+cpu-clock:')
FRAME = re.compile(r'\s*[0-9a-f]+\s+(.+?)\s+\((.+)\)\s*$')


def partition(frames):
    if not frames or frames[0][1] in ('[unknown]', 'unknown'):
        return 'unknown_leaf'
    if not frames[0][1].startswith('[kernel'):
        return 'user_leaf'
    symbols = {s.split('+0x')[0] for s, _ in frames}
    for names, label in [({'__x64_sys_read', '__x64_sys_pread64'}, 'kernel_read'),
                         ({'__x64_sys_write', '__x64_sys_pwrite64'}, 'kernel_write'),
                         ({'__x64_sys_fsync', '__x64_sys_fdatasync'}, 'kernel_fsync'),
                         ({'do_user_addr_fault'}, 'kernel_user_fault'),
                         ({'do_syscall_64'}, 'kernel_other_syscall')]:
        if symbols & names:
            return label
    return 'kernel_other'


def filter_script(source, full, user, native_pids):
    counts, periods = Counter(), Counter()
    def accept(lines):
        if not lines:
            return
        header = HEADER.match(lines[0])
        if not header:
            counts['non_sample_blocks'] += 1
            return
        counts['all_samples'] += 1
        if int(header[2]) not in native_pids:
            counts['excluded_helper_samples'] += 1
            return
        frames = [(m[1], m[2]) for line in lines[1:] if (m := FRAME.match(line))]
        group = partition(frames)
        counts[group] += 1
        periods[group] += int(header[4])
        text = ''.join(lines).rstrip() + '\n\n'
        full.write(text)
        if group == 'user_leaf':
            user.write(text)
    lines = []
    for line in source:
        if line.strip():
            lines.append(line)
        else:
            accept(lines)
            lines = []
    accept(lines)
    return {'sample_counts': dict(counts), 'exclusive_period_ns': dict(periods),
            'native_period_ns': sum(periods.values()),
            'native_tgids': sorted(native_pids),
            'method': 'Full CPU native TGIDs only. Derived user includes user-leaf samples, not kernel samples with frames deleted. Exclusive CPU periods are not wall-time shares. Non-sample blocks include lost-event notices; inspect perf header/stderr separately.'}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('capture', type=Path)
    p.add_argument('script', type=Path)
    a = p.parse_args()
    evidence = json.loads((a.capture/'capture.json').read_text())
    pids = {v['pid'] for v in evidence['native_processes']}
    if not pids:
        raise SystemExit('missing observed native identity; refuse comm fallback')
    with a.script.open() as source, (a.capture/'native-full.script').open('x') as full, (a.capture/'native-user.script').open('x') as user:
        result = filter_script(source, full, user, pids)
    (a.capture/'native-partition.json').write_text(json.dumps(result, indent=2)+'\n')
    print(json.dumps(result))


if __name__ == '__main__':
    main()
