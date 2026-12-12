#!/usr/bin/env python3
"""Lease-guarded frozen V1 H2 profiling. No SSH/PowerShell, install, or sysctl actions."""
import argparse
import hashlib
import json
import importlib.util
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys

sys.dont_write_bytecode = True
import time
import uuid

GIB = 1024**3
MIB = 1024**2
BIN_SHA = '5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a'
SOURCE_SHA = 'b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
SOURCE_BYTES = 9_974_245_298
BINARY = '/root/heapdump-rs-validation/20261212/bin/heapdump-fe26294'
SOURCE = '/root/heapdump-rs-validation/20261212/large-generation/full-2120000/heap.hprof'
PERF = '/usr/lib/linux-tools/6.8.0-155-generic/perf'
SOURCE_COMMIT = 'fe262941c83b7c7ddc2764d321804d9950d40312'


class GuardError(RuntimeError):
    pass


def read_json(path):
    return json.loads(Path(path).read_text())


def atomic_json(path, value):
    path = Path(path)
    temporary = path.with_name(path.name + '.tmp')
    temporary.write_text(json.dumps(value, indent=2) + '\n')
    temporary.replace(path)


LEASE_MODULE = '/root/heapdump-rs-validation/20261212/tools/remote-validation/lease_receiver.py'
_LEASE_MODULES = {}


def validate_lease(value, window, now=None, module_path=LEASE_MODULE):
    """Use the reviewed shared predicate, including guest boot identity."""
    key = str(Path(module_path).resolve())
    if key not in _LEASE_MODULES:
        spec = importlib.util.spec_from_file_location('heap_profile_shared_lease', key)
        if spec is None or spec.loader is None:
            raise GuardError('cannot load shared lease predicate')
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _LEASE_MODULES[key] = module
    if not _LEASE_MODULES[key].valid_lease(value, window, now):
        raise GuardError('shared host lease predicate rejected state')
    return {k: value[k] for k in ('window', 'status', 'free_bytes', 'threshold',
                                'observed_utc', 'received_monotonic', 'boot_id')}


def proc(pid):
    data = Path(f'/proc/{pid}/stat').read_text()
    fields = data.rsplit(')', 1)[1].split()
    return {'pid': int(pid), 'pgid': int(fields[2]), 'start_ticks': int(fields[19])}


def verify_owner(owner):
    actual = proc(owner['pid'])
    if actual != {k: owner[k] for k in ('pid', 'pgid', 'start_ticks')}:
        raise GuardError('owned process identity changed; refuse signal')
    if actual['pgid'] != actual['pid'] or actual['pgid'] == os.getpgrp():
        raise GuardError('refuse signaling a non-private process group')
    if Path(f'/proc/{owner["pid"]}').stat().st_uid != os.getuid():
        raise GuardError('process UID differs; refuse signal')
    return actual


def signal_owner(owner, sig):
    try:
        verify_owner(owner)
    except FileNotFoundError:
        # A live descendant with exact start time and private group proves ownership
        # even when the perf group leader has already been reaped.
        for member in owner.get('members', []):
            try:
                if (proc(member['pid']) == member and member['pgid'] == owner['pgid']
                        and member['pgid'] != os.getpgrp()
                        and Path(f'/proc/{member["pid"]}').stat().st_uid == os.getuid()):
                    os.killpg(owner['pgid'], sig)
                    return True
            except (FileNotFoundError, ProcessLookupError):
                pass
        return False
    os.killpg(owner['pgid'], sig)
    return True


def cancel_status(status_path, reason):
    status_path = Path(status_path)
    state = read_json(status_path)
    if not state.get('run_token'):
        raise GuardError('missing run token')
    request = {'run_token': state['run_token'], 'reason': reason, 'requested_unix': time.time()}
    try:
        atomic_json(status_path.with_name('cancel.json'), request)
    finally:
        owner = state.get('active_owner')
        if owner:
            signal_owner(owner, signal.SIGTERM)
    return request


def machine_memory():
    values = {}
    for line in Path('/proc/meminfo').read_text().splitlines():
        key, value = line.split(':', 1)
        values[key] = int(value.split()[0]) * 1024
    return {'available_bytes': values['MemAvailable'], 'swap_used_bytes': values['SwapTotal'] - values['SwapFree']}


def descendants(pid):
    found = []
    todo = [int(pid)]
    while todo:
        current = todo.pop()
        try:
            children = Path(f'/proc/{current}/task/{current}/children').read_text().split()
            for child in children:
                found.append(int(child))
                todo.append(int(child))
        except FileNotFoundError:
            continue
    return found


class Capture:
    def __init__(self, args):
        self.args = args
        self.root = Path(args.run_dir).resolve()
        self.token = uuid.uuid4().hex
        self.active = None
        self.native_pids = set()
        self.environment = {key: os.environ[key] for key in ('HOME', 'USER', 'LOGNAME', 'TMPDIR')
                            if key in os.environ}
        self.environment.update(PATH='/usr/local/bin:/usr/bin:/bin', LC_ALL='C', LANG='C', TZ='UTC')
        self.state = {'run_token': self.token, 'authorization_window': args.authorization_window,
                      'phase': 'prepared', 'active_owner': None, 'complete': False,
                      'binary': BINARY, 'binary_sha256_expected': BIN_SHA,
                      'source': SOURCE, 'source_sha256_expected': SOURCE_SHA,
                      'source_commit': SOURCE_COMMIT, 'source_bytes_expected': SOURCE_BYTES,
                      'label': 'H2 controlled database workload; V1 frozen; diagnostic only'}
        if args.prior_raw_bytes < 70_293_584:
            raise GuardError('prior raw trace total below the existing known inventory')
        self.guard(starting=True, mutation_parent=self.root.parent)
        self.root.mkdir(parents=True, exist_ok=False)
        self.publish()

    def publish(self):
        self.state['updated_unix'] = time.time()
        self.state['active_owner'] = self.active
        atomic_json(self.root / 'status.json', self.state)

    def raw_bytes(self):
        return self.args.prior_raw_bytes + sum(p.stat().st_size for p in self.root.rglob('perf.data*') if p.is_file())

    def guard(self, starting=False, mutation_parent=None):
        lease = validate_lease(read_json(self.args.host_lease_path), self.args.authorization_window, module_path=self.args.lease_module)
        mem = machine_memory()
        disk_path = mutation_parent or self.root
        while not disk_path.exists():
            disk_path = disk_path.parent
        free = shutil.disk_usage(disk_path).free
        if free < 120 * GIB:
            raise GuardError('guest disk free below120GiB')
        if mem['available_bytes'] < (30 if starting else 6) * GIB:
            raise GuardError('guest MemAvailable below startup/runtime threshold')
        if self.root.exists():
            if self.raw_bytes() >= 190 * MIB:
                raise GuardError('combined raw trace approaching200MiB; preserve partial')
            cancel = self.root / 'cancel.json'
            if cancel.exists():
                request = read_json(cancel)
                if request.get('run_token') == self.token:
                    raise GuardError('external cancellation: ' + request.get('reason', 'unspecified'))
        return {'host_lease': lease, 'guest_disk_free_bytes': free, **mem}

    def checked_hash(self, path):
        value = hashlib.sha256()
        last = 0.0
        with Path(path).open('rb') as source:
            while block := source.read(MIB):
                value.update(block)
                if time.monotonic() - last >= 0.5:
                    self.state['last_resources'] = self.guard()
                    self.publish()
                    last = time.monotonic()
        self.guard()
        return value.hexdigest()

    def terminate(self, process):
        owner = self.active
        if not owner:
            if process.poll() is None:
                # Popen created this fresh group; identity publication failed before tracking.
                self.active = proc(process.pid)
                owner = self.active
            else:
                return
        try:
            signal_owner(owner, signal.SIGTERM)
            process.wait(timeout=5)
            # A reaped leader cannot prove that all descendants exited.
            # Recorded live members below permit safe group cleanup without PID guesses.
            for member in owner.get('members', []):
                try:
                    if proc(member['pid']) == member:
                        os.killpg(owner['pgid'], signal.SIGKILL)
                        break
                except (FileNotFoundError, ProcessLookupError):
                    pass
        except subprocess.TimeoutExpired:
            signal_owner(owner, signal.SIGKILL)
            process.wait(timeout=2)
        except FileNotFoundError:
            process.wait(timeout=2)

    def run_process(self, name, argv, trace_cap=None):
        self.guard(starting=True)
        out = self.root / name
        out.mkdir()
        self.state['phase'] = name
        self.publish()
        started = time.monotonic()
        known_native = {}
        result = {'command': argv, 'timeout_including_stop_seconds': 900,
                  'controlled_environment': self.environment,
                  'started_unix': time.time(), 'event': 'cpu-clock' if trace_cap else None,
                  'frequency_hz': (49 if name == 'import' else 99) if trace_cap else None,
                  'stack_bytes': 8192, 'trace_cap_bytes': trace_cap}
        try:
            with (out / 'stdout.json').open('w') as stdout, (out / 'stderr.log').open('w') as stderr, (out / 'resources.jsonl').open('w') as resources:
                self.guard()
                process = subprocess.Popen(argv, stdout=stdout, stderr=stderr,
                                           env=self.environment, start_new_session=True)
                try:
                    self.active = proc(process.pid)
                    self.active['command_sha256'] = hashlib.sha256(json.dumps(argv).encode()).hexdigest()
                    self.publish()
                    last_guard = last_progress = 0.0
                    while process.poll() is None:
                        now = time.monotonic()
                        if trace_cap and (out / 'perf.data').exists() and (out / 'perf.data').stat().st_size >= trace_cap:
                            raise GuardError('per-capture raw trace cap reached; partial')
                        if self.raw_bytes() >= 190 * MIB:
                            raise GuardError('combined raw trace cap reached; partial')
                        if now - started >= 890:
                            raise GuardError('workload deadline reached; partial')
                        if now - last_guard >= 0.5:
                            current = self.guard()
                            self.active['members'] = []
                            for pid in descendants(process.pid):
                                try:
                                    member = proc(pid)
                                    if member['pgid'] == self.active['pgid']:
                                        self.active['members'].append(member)
                                    if os.readlink(f'/proc/{pid}/exe') == BINARY:
                                        item = proc(pid)
                                        status = Path(f'/proc/{pid}/status').read_text()
                                        for line in status.splitlines():
                                            if line.startswith(('VmRSS:', 'VmHWM:')):
                                                key, size, _ = line.split()
                                                item[key.rstrip(':') + '_bytes'] = int(size) * 1024
                                        known_native[pid] = item
                                except (FileNotFoundError, PermissionError, ProcessLookupError):
                                    pass
                            current['elapsed_seconds'] = now - started
                            current['native_processes'] = list(known_native.values())
                            resources.write(json.dumps(current) + '\n')
                            resources.flush()
                            self.state['last_resources'] = current
                            self.publish()
                            last_guard = now
                        if now - last_progress >= 30:
                            print(json.dumps({'phase': name, 'elapsed_seconds': round(now-started, 2),
                                              'trace_bytes': (out/'perf.data').stat().st_size if (out/'perf.data').exists() else 0,
                                              'active_owner': self.active}), flush=True)
                            last_progress = now
                        time.sleep(0.1)
                    result['exit_code'] = process.returncode
                    # Do not leave a verified descendant alive after its wrapper exits.
                    self.terminate(process)
                except BaseException:
                    self.terminate(process)
                    raise
                finally:
                    result['native_processes'] = list(known_native.values())
        except BaseException as error:
            result['failure'] = str(error)
            result['partial'] = True
            raise
        finally:
            result['observed_wall_seconds'] = time.monotonic() - started
            result['trace_bytes'] = (out/'perf.data').stat().st_size if (out/'perf.data').exists() else 0
            atomic_json(out/'capture.json', result)
            self.active = None
            self.publish()
        if result.get('exit_code') != 0:
            raise GuardError(f'{name} exit {result.get("exit_code")}; no retry')
        return result

    def workload(self, name, native_args, stat_events):
        directory = self.root/name
        native = ['/usr/bin/env', 'PATH=/nonexistent', 'JAVA_HOME=/nonexistent', 'LD_LIBRARY_PATH=',
                  BINARY, '--quiet', '--format', 'json', '--catalog-dir', str(self.root/'catalog'), *native_args]
        measured = ['/usr/bin/time', '-v', '-o', str(directory/'time.txt'), *native]
        if stat_events:
            measured = [PERF, 'stat', '-x,', '-o', str(directory/'counters.csv'), '-e', ','.join(stat_events), '--', *measured]
        return [PERF, 'record', '-F', '49' if name=='import' else '99', '-e', 'cpu-clock',
                '--call-graph', 'dwarf,8192', '-m', '256', '-o', str(directory/'perf.data'), '--',
                '/usr/bin/taskset', '-c', '0,1', *measured]

    def run(self):
        try:
            self.state['phase'] = 'preflight-fingerprints'
            self.publish()
            if self.checked_hash(BINARY) != BIN_SHA:
                raise GuardError('frozen V1 binary fingerprint differs')
            if Path(SOURCE).stat().st_size != SOURCE_BYTES or self.checked_hash(SOURCE) != SOURCE_SHA:
                raise GuardError('canonical H2 source fingerprint differs')
            golden = read_json(self.args.golden)
            if golden.get('code') != 'OK' or golden.get('data', {}).get('truncated') is not False:
                raise GuardError('paired golden query must be complete/codeOK')
            self.state['query'] = self.args.query
            self.state['golden_sha256'] = self.checked_hash(self.args.golden)
            self.publish()
            counters = ['page-faults', 'minor-faults', 'major-faults', 'context-switches', 'cpu-migrations',
                        *['syscalls:sys_enter_'+n for n in ['read','write','lseek','pread64','pwrite64','fsync','fdatasync','mmap','munmap','brk','openat','close']]]
            # Probe with true only; do not retry a native workload or change permissions.
            try:
                self.run_process('counter-probe', [PERF, 'stat', '-x,', '-e', ','.join(counters), '--', '/usr/bin/true'])
            except GuardError as error:
                if 'counter-probe exit' not in str(error):
                    raise
                counters = []
                self.state['counter_probe_unavailable'] = str(error)
                self.publish()
            self.guard()
            private_input = self.root/'input.hprof'
            os.link(SOURCE, private_input)
            self.state.update({'private_input_strategy': 'same-filesystem hardlink; SHA-warmed; no cold-cache control',
                               'private_input': str(private_input), 'private_input_inode': private_input.stat().st_ino})
            self.publish()
            self.state['counter_scope'] = 'perf stat measures time/env/native descendants; full trace also has wrappers, exclude via native TGID'
            imported = self.run_process('import', self.workload('import', ['import', str(private_input), '--output', str(self.root/'native.heap'), '--name', 'h2-profile'], counters), 80*MIB)
            output = read_json(self.root/'import/stdout.json')
            if output.get('code') != 'OK' or output.get('data', {}).get('reused') is not False or not (self.root/'native.heap').exists():
                raise GuardError('fresh import completion gate failed')
            self.guard()
            private_input.unlink()
            self.state['private_input_unlinked_after_import'] = True
            self.publish()
            queried = self.run_process('query-max', self.workload('query-max', ['query', str(self.root/'native.heap'), '--oql', self.args.query, '--limit', str(self.args.limit)], counters), 40*MIB)
            output = read_json(self.root/'query-max/stdout.json')
            actual, expected = output.get('data', {}), golden['data']
            if output.get('code') != 'OK' or actual.get('truncated') is not False or actual.get('items') != expected.get('items'):
                raise GuardError('query exact result/complete gate failed')
            if 'scanned_rows' in expected and actual.get('scanned_rows') != expected['scanned_rows']:
                raise GuardError('query full scan count differs from paired golden')
            self.state['phase'] = 'postflight-fingerprints'
            self.publish()
            if self.checked_hash(BINARY) != BIN_SHA or self.checked_hash(SOURCE) != SOURCE_SHA:
                raise GuardError('postflight fingerprint differs')
            if self.raw_bytes() >= 200*MIB:
                raise GuardError('combined raw budget exceeded')
            self.state.update({'phase': 'complete', 'complete': True, 'raw_total_bytes': self.raw_bytes(),
                               'import_complete': True, 'query_complete': True,
                               'native_processes': imported['native_processes'] + queried['native_processes'],
                               'note': 'CPU window can be released now; export is separate. No analysis speedup claim.'})
            self.publish()
        except BaseException as error:
            self.state.update({'phase': 'stopped', 'complete': False, 'failure': str(error)})
            try:
                self.publish()
            except OSError:
                pass  # Read-only filesystem must not hide the original stop reason.
            raise
        finally:
            print(json.dumps(self.state), flush=True)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='action', required=True)
    run = sub.add_parser('run')
    run.add_argument('--run-dir', required=True)
    run.add_argument('--host-lease-path', required=True)
    run.add_argument('--authorization-window', required=True)
    run.add_argument('--lease-module', default=LEASE_MODULE)
    run.add_argument('--prior-raw-bytes', type=int, default=70_293_584)
    run.add_argument('--golden', required=True, help='Exact paired query stdout JSON envelope')
    run.add_argument('--query', required=True, help='Exact paired OQL, not a narrower object lookup')
    run.add_argument('--limit', type=int, default=50)
    cancel = sub.add_parser('cancel')
    cancel.add_argument('--status', required=True)
    cancel.add_argument('--reason', required=True)
    return parser.parse_args()


if __name__ == '__main__':
    args = arguments()
    def interrupted(signum, frame):
        raise GuardError(f'coordinator interrupted by signal {signum}')
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    if args.action == 'cancel':
        print(json.dumps(cancel_status(args.status, args.reason)))
    else:
        Capture(args).run()
