#!/usr/bin/env python3
"""Receive a single host-volume lease over stdin; never execute payload text."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import sys
import time

ROOT = Path('/root/heapdump-rs-validation/20261212/guards')
THRESHOLD = 160 * 1024**3


def validate(payload, window):
    if not re.fullmatch(r'[a-z0-9][a-z0-9-]{0,95}', window):
        raise ValueError('unsupported window')
    if set(payload) != {'window', 'status', 'drive', 'free_bytes', 'threshold', 'observed_utc'}:
        raise ValueError('unsupported payload fields')
    if payload['window'] != window or payload['status'] not in ('ok', 'stop') or payload['drive'] != 'D':
        raise ValueError('identity/status mismatch')
    if type(payload['free_bytes']) is not int or payload['free_bytes'] < 0:
        raise ValueError('invalid free bytes')
    if type(payload['threshold']) is not int or payload['threshold'] not in (80 * 1024**3, THRESHOLD):
        raise ValueError('unsupported threshold')
    if not isinstance(payload['observed_utc'], str) or not re.fullmatch(r'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ', payload['observed_utc']):
        raise ValueError('invalid observation timestamp')
    if payload['status'] == 'ok' and payload['free_bytes'] < payload['threshold']:
        raise ValueError('unsafe ok lease')
    return dict(payload, received_monotonic=time.monotonic(), boot_id=Path('/proc/sys/kernel/random/boot_id').read_text().strip())


def valid_lease(state, window, now=None, *, expected_threshold=THRESHOLD):
    """Consumer predicate: read errors/malformed/missing state must also fail closed."""
    try:
        age = (time.monotonic() if now is None else now) - state['received_monotonic']
        return (state['window'] == window and state['status'] == 'ok' and state['drive'] == 'D'
                and type(state['free_bytes']) is int and state['free_bytes'] >= expected_threshold
                and expected_threshold in (80 * 1024**3, THRESHOLD)
                and type(state['threshold']) is int and state['threshold'] == expected_threshold and math.isfinite(age) and 0 <= age <= 30
                and state['boot_id'] == Path('/proc/sys/kernel/random/boot_id').read_text().strip())
    except (KeyError, TypeError, ValueError):
        return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--window', required=True)
    args = parser.parse_args()
    raw = sys.stdin.buffer.read(4097)
    if len(raw) > 4096:
        raise ValueError('payload too large')
    state = validate(json.loads(raw), args.window)
    ROOT.mkdir(mode=0o700, parents=True, exist_ok=True)
    directory = ROOT / args.window
    directory.mkdir(mode=0o700, exist_ok=True)
    if ROOT.is_symlink() or directory.is_symlink() or (directory / 'state.json').is_symlink():
        raise ValueError('symlink guard path rejected')
    temporary = directory / f'.state-{os.getpid()}.tmp'
    try:
        with temporary.open('x') as output:
            os.chmod(temporary, 0o600)
            json.dump(state, output)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, directory / 'state.json')
    finally:
        temporary.unlink(missing_ok=True)
    print(json.dumps({'window': args.window, 'status': state['status'], 'received_monotonic': state['received_monotonic']}))


if __name__ == '__main__':
    main()
