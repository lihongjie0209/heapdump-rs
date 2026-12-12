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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--window', required=True)
    parser.add_argument('--log', type=Path, required=True)
    parser.add_argument('--done-file', type=Path, required=True, help='Local controller file created only after workload cleanup')
    args = parser.parse_args()
    if not re.fullmatch(r'[a-z0-9][a-z0-9-]{0,95}', args.window):
        raise ValueError('unsupported window')
    args.log.parent.mkdir(parents=True, exist_ok=True)
    stopping = False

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
            payload = dict(window=args.window, status='stop', drive='D', free_bytes=0, threshold=THRESHOLD,
                           observed_utc=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
            error = None
            if not stopping and not args.done_file.exists():
                try:
                    result = subprocess.run([*ssh, 'home-windows', WINDOWS_COMMAND], capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=8, check=True)
                    observed = json.loads(result.stdout.lstrip('\ufeff').strip())
                    if observed['drive'] != 'D' or type(observed['free_bytes']) is not int or observed['free_bytes'] < 0:
                        raise ValueError('unexpected volume response')
                    payload['free_bytes'] = observed['free_bytes']
                    if payload['free_bytes'] >= THRESHOLD:
                        payload['status'] = 'ok'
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
                                      controller_monotonic=time.monotonic())) + '\n')
            log.flush()
            if payload['status'] != 'ok' or delivery is None:
                break  # no recovery/revival of the same window; remote expiry remains authoritative
            while not stopping and not args.done_file.exists() and time.monotonic() - started < 10:
                time.sleep(0.2)


if __name__ == '__main__':
    main()
