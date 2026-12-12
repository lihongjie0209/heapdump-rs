#!/usr/bin/env python3
"""Controller-side D: physical-volume lease; no remote PID signaling."""
import argparse
import base64
import json
from pathlib import Path
import re
import shlex
import signal
import subprocess
import time

THRESHOLD = 160 * 1024**3
RECEIVER = '/root/heapdump-rs-validation/20261212/tools/remote-validation/lease_receiver.py'
WINDOWS_SCRIPT = ("$ErrorActionPreference='Stop'; $v=Get-Volume -DriveLetter D -ErrorAction Stop; "
                  "[pscustomobject]@{drive=[string]$v.DriveLetter;free_bytes=[long]$v.SizeRemaining} | ConvertTo-Json -Compress")
# EncodedCommand prevents the remote default shell expanding PowerShell $variables.
WINDOWS_COMMAND = ('powershell.exe -NoProfile -NonInteractive -EncodedCommand '
                   + base64.b64encode(WINDOWS_SCRIPT.encode('utf-16le')).decode('ascii'))


def budget_allows(free_bytes, min_free_gib, planned_write_gib, first_ok):
    if min_free_gib not in (80, 160) or (min_free_gib == 80 and planned_write_gib not in (0, 0.5, 1, 2, 3, 5, 20, 115)):
        raise ValueError('80GiB mode requires explicit planned-write-gib0 (read-only),0.5/1/2/3/5 (small imports),20 (one diagnostic),or115')
    required = min_free_gib + (planned_write_gib if min_free_gib == 80 and first_ok else 0)
    return type(free_bytes) is int and free_bytes >= required * 1024**3


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--window', required=True)
    parser.add_argument('--log', type=Path, required=True)
    parser.add_argument('--done-file', type=Path, required=True, help='Local controller file created only after workload cleanup')
    parser.add_argument('--min-free-gib', type=int, choices=[80,160], default=160)
    parser.add_argument('--planned-write-gib', type=float, choices=[0,0.5,1,2,3,5,20,115])
    args = parser.parse_args()
    budget_allows(0, args.min_free_gib, args.planned_write_gib, True)
    if not re.fullmatch(r'[a-z0-9][a-z0-9-]{0,95}', args.window):
        raise ValueError('unsupported window')
    args.log.parent.mkdir(parents=True, exist_ok=True)
    stopping = False
    first_ok = True

    def stop(_signum, _frame):
        nonlocal stopping
        stopping = True

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    ssh = ['/usr/bin/ssh', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=4', '-o', 'ServerAliveInterval=3', '-o', 'ServerAliveCountMax=1']
    receiver = 'python3 ' + shlex.quote(RECEIVER) + ' --window ' + shlex.quote(args.window)
    with args.log.open('x') as log:
        while True:
            started = time.monotonic()
            payload = dict(window=args.window, status='stop', drive='D', free_bytes=0, threshold=args.min_free_gib * 1024**3,
                           observed_utc=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
            error = None
            if not stopping and not args.done_file.exists():
                try:
                    result = subprocess.run([*ssh, 'home-windows', WINDOWS_COMMAND], capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=8, check=True)
                    observed = json.loads(result.stdout.lstrip('\ufeff').strip())
                    if observed['drive'] != 'D' or type(observed['free_bytes']) is not int or observed['free_bytes'] < 0:
                        raise ValueError('unexpected volume response')
                    payload['free_bytes'] = observed['free_bytes']
                    if budget_allows(payload['free_bytes'], args.min_free_gib, args.planned_write_gib, first_ok):
                        payload['status'] = 'ok'
                    else:
                        error = 'initial_budget_failed' if first_ok and args.min_free_gib == 80 else 'free_space_below_floor'
                except (subprocess.SubprocessError, ValueError, KeyError) as exc:
                    error = type(exc).__name__
            if stopping:
                payload['status'] = 'stop'
            delivery = None
            try:
                delivered = subprocess.run([*ssh, 'home-ubuntu', receiver], input=json.dumps(payload),
                                           capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=8, check=True)
                delivery = json.loads(delivered.stdout)
            except (subprocess.SubprocessError, ValueError) as exc:
                error = (error or '') + ';delivery:' + type(exc).__name__
            log.write(json.dumps(dict(payload=payload, error=error, delivery=delivery,
                                      controller_monotonic=time.monotonic(), min_free_gib=args.min_free_gib, planned_write_gib=args.planned_write_gib, initial_budget_check=first_ok)) + '\n')
            log.flush()
            if payload['status'] == 'ok' and delivery is not None:
                first_ok = False
            if payload['status'] != 'ok' or delivery is None:
                break  # no recovery/revival of the same window; remote expiry remains authoritative
            while not stopping and not args.done_file.exists() and time.monotonic() - started < 10:
                time.sleep(0.2)


if __name__ == '__main__':
    main()
