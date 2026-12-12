#!/usr/bin/env python3
"""Full-pipeline H2 pilot writer-staging A/B. No SSH; needs root-approved window16."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import time

from fresh_h2_large import GIB, require
from lease_receiver import ROOT as GUARD_ROOT, valid_lease
from m1_large_diagnostic import allocated_bytes, only_file_inventory
from p2_ab import Guard, digest_range

WINDOW = 'root-h2-import-profile-20261213-21'
SOURCE = Path('/root/heapdump-rs-validation/20261212/large-generation/pilot-50000/heap.hprof')
SOURCE_BYTES = 242407538
SOURCE_SHA = 'a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b'
PLANNED_GIB = 1
CLASS_COUNTS = {'org.h2.value.ValueBigint': 100202, 'org.h2.value.ValueVarchar': 100186,
                'org.h2.result.DefaultRow': 50007}
MAX_VALUE = '9223372036854775807'
MIN_VALUE = '-9223372036854775808'
PROJECTION = 'SELECT v.@objectAddress AS address, v.value AS value FROM org.h2.value.ValueBigint v WHERE v.value = '
QUERIES = {'max': PROJECTION + MAX_VALUE + 'L', 'min': PROJECTION + MIN_VALUE + 'L'}
EXPECTED_ITEMS = {
    'max': [{'address': '12885684032', 'value': MAX_VALUE}],
    'min': [{'address': '12885684056', 'value': MIN_VALUE},
            {'address': '12888746600', 'value': MIN_VALUE}],
}


def unsigned(value, label):
    require(type(value) is int or isinstance(value, str) and re.fullmatch(r'[0-9]+', value), label + ' is not an exact unsigned integer')
    number = int(value)
    require(0 <= number <= 2**64-1, label + ' is outside u64')
    return number


def startup_budget(host_free, guest_free, available):
    require(type(host_free) is int and host_free >= 81*GIB, 'startup host D free below81GiB (80+planned1)')
    require(type(guest_free) is int and guest_free >= 120*GIB, 'startup guest free below120GiB')
    require(type(available) is int and available >= 30*GIB, 'startup MemAvailable below30GiB')


def check_allocated_budget(total):
    require(type(total) is int and 0 <= total <= PLANNED_GIB*GIB, 'new owned allocations exceed planned1GiB')


def validate_metrics(metrics):
    for key in ['wall_seconds', 'user_seconds', 'system_seconds']:
        value = metrics.get(key)
        require(type(value) in (int, float) and math.isfinite(value) and value >= 0, 'invalid GNU time metric ' + key)
    require(type(metrics.get('peak_rss_kib')) is int and metrics['peak_rss_kib'] > 0, 'invalid GNU peak RSS')
    return metrics


def validate_info(data, database):
    require(data.get('database_path') == str(database), 'info returned a different database path')
    require(data.get('source_name') == 'heap.hprof' and data.get('source_sha256') == SOURCE_SHA and unsigned(data.get('source_size'), 'source_size') == SOURCE_BYTES, 'info source identity mismatch')
    require(type(data.get('schema_version')) is int and data['schema_version'] == 2 and type(data.get('snapshot_count')) is int and data['snapshot_count'] == 1, 'wrong snapshot format/count')
    return data


def validate_summary(data):
    require(type(data.get('snapshot_index')) is int and data['snapshot_index'] == 0 and data.get('include_weak') is False, 'wrong summary snapshot/policy')
    require(data.get('storage_format') == 'native_snapshot', 'wrong summary storage')
    numbers = {key: unsigned(data.get(key), key) for key in ['object_count', 'class_count', 'root_count', 'reachable_count', 'unreachable_count', 'shallow_size']}
    require(numbers['object_count'] > 0 and numbers['class_count'] >= 136 and numbers['root_count'] > 0, 'incomplete summary')
    require(numbers['reachable_count'] + numbers['unreachable_count'] == numbers['object_count'], 'summary reachability arithmetic mismatch')
    require(isinstance(data.get('warnings'), list) and all(isinstance(x, str) for x in data['warnings']), 'missing summary diagnostics')
    return data


def validate_histogram(data):
    require(data.get('truncated') is False and 'next_offset' in data and data['next_offset'] is None, 'incomplete H2 histogram')
    if 'next_cursor' in data:
        require(data['next_cursor'] is None, 'histogram cursor is not null')
    rows = data.get('items')
    require(isinstance(rows, list), 'missing histogram items')
    ordinary = {}
    for row in rows:
        name = row.get('class_name')
        require(isinstance(name, str) and name.startswith('org.h2.'), 'unexpected histogram class')
        count = unsigned(row.get('count'), 'histogram count')
        if not name.endswith('[]'):
            require(name not in ordinary, 'duplicate class-name/loader ambiguity')
            ordinary[name] = count
    require(len(ordinary) == 136, 'expected complete136 ordinary H2 classes')
    require(all(ordinary.get(name) == count for name, count in CLASS_COUNTS.items()), 'frozen H2 pilot class counts mismatch')
    return data


def validate_query(data, label):
    require(label in EXPECTED_ITEMS, 'unknown extrema query')
    require(data.get('truncated') is False, 'extrema query incomplete')
    require(all(key in data and data[key] is None for key in ['next_cursor', 'next_offset']), 'query cursors must both be explicitly null')
    require(unsigned(data.get('scanned_rows'), 'scanned_rows') == 100202, 'not a complete ValueBigint scan')
    require(data.get('items') == EXPECTED_ITEMS[label], 'exact address/value/multiplicity/order mismatch')
    return data


def validate_file_identity(expected, actual):
    require(type(actual.get('bytes')) is int and actual['bytes'] > 0 and re.fullmatch(r'[0-9a-f]{64}', actual.get('sha256', '')), 'invalid wholefile identity')
    require(expected is None or actual == expected, 'wholefile bytes/SHA differ from first baseline; no normalization allowed')
    return actual


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    for name in ['baseline', 'candidate', 'source', 'work-dir', 'evidence-dir']:
        result.add_argument('--'+name, type=Path, required=True)
    result.add_argument('--window', required=True)
    for name in ['baseline-sha256','candidate-sha256','baseline-source','candidate-source']:
        result.add_argument('--'+name, required=True)
    result.add_argument('--min-free-gib', type=int, choices=[80], required=True)
    result.add_argument('--planned-write-gib', type=int, choices=[1], required=True)
    return result


def main():
    args = parser().parse_args()
    for value in [args.baseline_sha256,args.candidate_sha256]:
        require(re.fullmatch(r'[0-9a-f]{64}',value), 'unfrozen binary identity')
    require(args.window == WINDOW, 'wrong authorization window')
    source = args.source.resolve(strict=True)
    require(source == SOURCE, 'wrong canonical pilot source path')
    binaries = {'a': args.baseline.resolve(strict=True), 'b': args.candidate.resolve(strict=True)}
    pins = {'a': args.baseline_sha256, 'b': args.candidate_sha256}
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence and work not in evidence.parents and evidence not in work.parents, 'fresh distinct directories required')
    require(all(root != value and root not in value.parents for root in [work, evidence] for value in [source, *binaries.values()]), 'owned output tree overlaps immutable input')
    guard = Guard(args.window, source.parent, 80*GIB)
    def stop(_signal, _frame): guard.stopped = True
    signal.signal(signal.SIGTERM, stop); signal.signal(signal.SIGINT, stop)
    guard.preflight()
    state = json.loads((GUARD_ROOT/args.window/'state.json').read_text())
    require(valid_lease(state, args.window, expected_threshold=80*GIB), 'invalid startup80GiB lease')
    startup_budget(state['free_bytes'], shutil.disk_usage(source.parent).free, guard.check()['MemAvailable'])
    require({0, 1}.issubset(os.sched_getaffinity(0)), 'CPU01 unavailable')
    for arm, binary in binaries.items():
        require(digest_range(binary, 0, binary.stat().st_size, guard.check) == pins[arm], 'frozen binary SHA mismatch')
    require(source.stat().st_size == SOURCE_BYTES, 'source bytes mismatch')
    source_stat = source.stat(); source_inode = (source_stat.st_dev, source_stat.st_ino)
    guard.check(); work.mkdir(parents=True); guard.check(); evidence.mkdir(parents=True)
    hashes, commands, samples = [], [], []
    def check():
        mem = guard.check(); check_allocated_budget(allocated_bytes([work, evidence], source_inode)); return mem
    def write(name, value): check(); (evidence/name).write_text(json.dumps(value, indent=2)+'\n')
    def warm(tag):
        check(); require(source.stat().st_size == SOURCE_BYTES and (source.stat().st_dev, source.stat().st_ino) == source_inode, 'canonical source identity changed')
        started = time.monotonic(); sha = digest_range(source, 0, SOURCE_BYTES, check)
        hashes.append(dict(tag=tag, sha256=sha, bytes=SOURCE_BYTES, elapsed_seconds=time.monotonic()-started)); write('source-hashes.json', hashes)
        require(sha == SOURCE_SHA, 'canonical source SHA mismatch')
    def run(arm, tag, arguments, cwd, catalog, tmp):
        check(); prefix = evidence/tag
        env = {key: os.environ[key] for key in ['HOME', 'USER', 'LOGNAME'] if key in os.environ}
        env.update(PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='', LC_ALL='C', LANG='C', TZ='UTC', TMPDIR=str(tmp))
        command = ['/usr/bin/time', '-f', '{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}', '-o', str(prefix)+'.time.json', '/usr/bin/taskset', '-c', '0,1', str(binaries[arm]), '--catalog-dir', str(catalog), '--format', 'json', '--quiet', *map(str, arguments)]
        if tag.endswith('-import'):
            insert = command.index(str(binaries[arm]))
            command[insert:insert] = ['/usr/lib/linux-tools/6.8.0-155-generic/perf', 'record', '-F', '499', '-e', 'cpu-clock', '--call-graph', 'dwarf,8192', '-m', '256', '-o', str(prefix)+'.perf.data', '--']
        record = dict(tag=tag, argv=command, cwd=str(cwd), environment=env, utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()), metric_scope='complete import' if tag.endswith('-import') else 'functional-only; not a query benchmark')
        commands.append(record); write('commands.json', commands); started = time.monotonic(); check()
        with open(str(prefix)+'.stdout.json', 'w') as stdout, open(str(prefix)+'.stderr.txt', 'w') as stderr, open(str(prefix)+'.memory.jsonl', 'w') as memlog:
            child = subprocess.Popen(command, cwd=cwd, env=env, stdout=stdout, stderr=stderr, start_new_session=True)
            try:
                while True:
                    mem = check(); memlog.write(json.dumps(dict(monotonic=time.monotonic(), available_bytes=mem['MemAvailable'], swap_used=mem['SwapTotal']-mem['SwapFree']))+'\n'); memlog.flush()
                    require(time.monotonic()-started <= 900, '900s command deadline')
                    if child.poll() is not None: break
                    time.sleep(0.5)
            finally:
                try: os.killpg(child.pid, signal.SIGTERM)
                except ProcessLookupError: pass
                try: child.wait(timeout=5)
                except subprocess.TimeoutExpired: pass
                try: os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError: pass
                child.wait(); record.update(exit_code=child.returncode, observed_wall_seconds=time.monotonic()-started)
                try: write('commands.json', commands)
                except Exception: pass  # Controller log is authoritative after lease failure.
        require(child.returncode == 0, 'native command failed'); check()
        metrics = validate_metrics(json.loads(Path(str(prefix)+'.time.json').read_text())); record['metrics'] = metrics; write('commands.json', commands)
        response = json.loads(Path(str(prefix)+'.stdout.json').read_text()); require(response.get('code') == 'OK', 'native response error')
        return response['data'], metrics
    helper_names = ['fresh_h2_large.py', 'p2_ab.py', 'm1_large_diagnostic.py', 'query_handle_ab.py', 'lease_receiver.py']
    helper_sha = {}
    for name in helper_names:
        path = Path(__file__).with_name(name); require(path.is_file(), 'missing reviewed helper '+name)
        helper_sha[name] = digest_range(path, 0, path.stat().st_size, check)
    write('identity.json', dict(window=args.window, baseline=str(binaries['a']), baseline_source=args.baseline_source, baseline_sha256=args.baseline_sha256, candidate=str(binaries['b']), candidate_source=args.candidate_source, candidate_sha256=args.candidate_sha256, source=str(source), source_bytes=SOURCE_BYTES, source_sha256=SOURCE_SHA, runner_sha256=digest_range(Path(__file__), 0, Path(__file__).stat().st_size, check), helper_sha256=helper_sha, cpus=[0, 1], min_free_gib=80, planned_write_gib=1, startup_required_host_gib=81, scope='fresh complete import; subsequent functional commands are not query benchmarks', policy='one instrumented baseline; not a speed benchmark; same canonical hardlink basename; pre-source SHA outside import timer; only DB MOVE/source-free reopen; all files retained; no previous-sample pooling', estimated_new_output='one approximately0.4GB snapshot plus perf/logs, total less than1GiB; actual allocated-byte guard enforced'))
    golden_data = None; golden_file = dict(bytes=415906944,sha256='44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a')
    try:
        for pair in range(1):
            for arm in ['a']:
                guard.preflight(); tag = f'{pair:02d}-{arm}'; location = work/tag; check(); location.mkdir()
                stage, only, catalog, query_catalog, tmp = [location/name for name in ['import-stage', 'only-file', 'import-catalog', 'query-catalog', 'tmp']]
                for path in [stage, only, catalog, query_catalog, tmp]: check(); path.mkdir()
                warm(tag+'-before-import')
                private = stage/'heap.hprof'; check(); os.link(source, private)
                require((private.stat().st_dev, private.stat().st_ino) == source_inode, 'not a canonical hardlink')
                database = stage/'heap.native'
                imported, metrics = run(arm, tag+'-import', ['import', private, '--output', database, '--name', tag], stage, catalog, tmp)
                require(imported.get('reused') is False, 'import reused')
                require((private.stat().st_dev, private.stat().st_ino) == source_inode, 'private source changed')
                check(); private.unlink(); moved = only/'heap.native'; check(); database.rename(moved)
                before_inventory = only_file_inventory(only); write(tag+'-only-file-before.json', before_inventory)
                require(not private.exists(), 'private source still present')
                info, _ = run(arm, tag+'-info', ['info', moved], only, query_catalog, tmp); validate_info(info, moved)
                summary, _ = run(arm, tag+'-summary', ['summary', moved], only, query_catalog, tmp); validate_summary(summary)
                histogram, _ = run(arm, tag+'-histogram', ['histogram', moved, '--search', 'org.h2.', '--limit', '1000', '--offset', '0'], only, query_catalog, tmp); validate_histogram(histogram)
                queries = {}
                for label, text in QUERIES.items():
                    result, _ = run(arm, tag+'-'+label, ['query', moved, '--oql', text, '--limit', '1000', '--offset', '0'], only, query_catalog, tmp)
                    queries[label] = validate_query(result, label)
                data = dict(summary=summary, histogram=histogram, queries=queries)
                if golden_data is None: golden_data = data
                require(data == golden_data, 'complete functional data differs from first baseline; no normalization allowed')
                check()
                with moved.open('rb') as snapshot: require(snapshot.read(8) == b'RHEAP002', 'wrong native format')
                identity = dict(bytes=moved.stat().st_size, sha256=digest_range(moved, 0, moved.stat().st_size, check))
                validate_file_identity(golden_file, identity)
                if golden_file is None: golden_file = identity
                after_inventory = only_file_inventory(only); write(tag+'-only-file-after.json', after_inventory)
                require(before_inventory == after_inventory and not private.exists(), 'source-free file inventory changed')
                samples.append(dict(pair=pair, arm=arm, import_metrics=metrics, database=str(moved), file_identity=identity, info_data=info, functional_data=data, source_private_unlinked=True, source_independent_only_file=True))
                write('samples.json', samples); print(f'{tag}: fresh import/full H2 pilot data/wholefile/ONLY-file PASS', flush=True)
            write(f'pair{pair}-gate.json', dict(pass_gate=True))
        warm('after-all-imports')
        for arm, binary in binaries.items(): require(digest_range(binary, 0, binary.stat().st_size, check) == pins[arm], 'frozen binary changed')
        write('status.json', dict(status='single-profile-import-pass', complete_import_samples=1, wholefile_checks=1, source_hash_checks=2, no_mat_claim=True, no_query_timing_claim=True, old_artifacts_deleted=False))
    except BaseException as error:
        try: write('failure.json', dict(status='failed-preserved', error=str(error), no_retry=True))
        except Exception: pass
        raise


if __name__ == '__main__': main()
