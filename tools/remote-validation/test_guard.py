#!/usr/bin/env python3
"""Cheap lease validation and exclusively owned sleep-group cancellation tests."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import time
from lease_receiver import ROOT, THRESHOLD, validate, valid_lease


def local_tests():
    payload = dict(window='guard-local-test', status='ok', drive='D', free_bytes=THRESHOLD,
                   threshold=THRESHOLD, observed_utc='2026-12-12T00:00:00Z')
    state = validate(payload, payload['window'])
    assert valid_lease(state, payload['window'])
    assert not valid_lease(state, 'wrong-window')
    assert not valid_lease(state, payload['window'], state['received_monotonic'] + 30.01)
    assert not valid_lease(state, payload['window'], state['received_monotonic'] - 1)
    for change in [dict(status='bad'), dict(free_bytes=True), dict(threshold=1), dict(drive='C'), dict(extra='bad')]:
        try:
            validate(dict(payload, **change), payload['window'])
        except ValueError:
            pass
        else:
            raise AssertionError(change)
    print('local pure validation PASS')


def remote_tests(window):
    receiver = Path(__file__).with_name('lease_receiver.py')
    results = []
    for scenario in ['expired', 'lowdisk']:
        name = window + '-' + scenario
        directory = ROOT / name
        if directory.exists():
            raise RuntimeError('fresh window required')
        payload = dict(window=name, status='ok', drive='D', free_bytes=THRESHOLD + 1,
                       threshold=THRESHOLD, observed_utc=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
        subprocess.run(['/usr/bin/python3', str(receiver), '--window', name], input=json.dumps(payload), text=True, check=True)
        child = subprocess.Popen(['/usr/bin/sleep', '120'], start_new_session=True)
        started = time.monotonic()
        try:
            if scenario == 'lowdisk':
                payload.update(status='stop', free_bytes=THRESHOLD - 1)
                subprocess.run(['/usr/bin/python3', str(receiver), '--window', name], input=json.dumps(payload), text=True, check=True)
            while valid_lease(json.loads((directory / 'state.json').read_text()), name):
                if time.monotonic() - started > 35:
                    raise RuntimeError('lease failed to expire')
                time.sleep(0.5)
        finally:
            os.killpg(child.pid, signal.SIGTERM)
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait()
        result = dict(scenario=scenario, pid=child.pid, pgid=child.pid, exit_code=child.returncode,
                      elapsed_seconds=time.monotonic() - started, state=json.loads((directory / 'state.json').read_text()),
                      pass_test=child.returncode == -signal.SIGTERM)
        results.append(result)
        (directory / 'test-result.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(results, indent=2))


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--remote-window')
    args = parser.parse_args()
    local_tests()
    if args.remote_window:
        remote_tests(args.remote_window)
