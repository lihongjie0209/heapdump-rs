#!/usr/bin/env python3
"""Partition sampled CPU periods by disjoint leaf-mode/ancestor categories."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('script', type=Path)
p.add_argument('output', type=Path)
a = p.parse_args()
counts = Counter()
commands = Counter()
heapdump_total = 0
for block in a.script.read_text().strip().split('\n\n'):
    lines = block.splitlines()
    if not lines:
        continue
    header = re.match(r'^(\S+)\s+\d+(?:/\d+)?\s+[\d.]+:\s+(\d+)\s+cpu-clock:', lines[0])
    if not header:
        continue
    comm, period = header[1], int(header[2])
    commands[comm] += period
    if comm != 'heapdump':
        continue
    heapdump_total += period
    frames = []
    for line in lines[1:]:
        frame = re.match(r'\s*[0-9a-f]+\s+(.+?)\s+\((.+)\)\s*$', line)
        if frame:
            frames.append((re.sub(r'\+0x[0-9a-f]+$', '', frame[1]), frame[2]))
    symbols = {symbol for symbol, _ in frames}
    if not frames:
        group = 'unknown'
    elif frames[0][1] != '[kernel.kallsyms]':
        group = 'user_leaf'
    elif '__x64_sys_read' in symbols:
        group = 'kernel_read'
    elif '__x64_sys_write' in symbols:
        group = 'kernel_write'
    elif '__x64_sys_fsync' in symbols or '__x64_sys_fdatasync' in symbols:
        group = 'kernel_fsync'
    elif 'do_user_addr_fault' in symbols:
        group = 'kernel_user_page_fault'
    elif 'do_syscall_64' in symbols:
        group = 'kernel_other_syscall'
    else:
        group = 'kernel_other_irq_or_unknown'
    counts[group] += period
result = {
    'scope': 'heapdump comm only; perf/time/taskset wrappers excluded',
    'method': 'Each CPU sample counted once: user leaf, else read/write/fsync syscall, else user page fault, else other syscall/IRQ. Categories are exclusive; sampled periods, not wall time.',
    'heapdump_sampled_period_ns': heapdump_total,
    'all_commands_sampled_period_ns': dict(commands),
    'partition': [{'category': name, 'sampled_period_ns': value, 'percent_heapdump_cpu_samples': round(value / heapdump_total * 100, 3)} for name, value in counts.most_common()],
}
a.output.write_text(json.dumps(result, indent=2) + '\n')
print(json.dumps(result, indent=2))
