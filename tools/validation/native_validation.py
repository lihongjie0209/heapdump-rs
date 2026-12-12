#!/usr/bin/env python3
"""Prepared native acceptance runner; execute only in root's reserved CPU window."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
FROZEN_SHA = 'ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7'
INPUTS = {
    'small': ('f702c456a32d2b5734931ff9e9ecfccea0eed031fb1d81270c7ec3eb43bdf8d5', 3, 1, 'DumpFixture$Node'),
    'medium': ('24c1a55a5332593cd6cdf6efd0bc5dad564c320e57c98ff22c9bb2ac1cf0bbfd', 200000, 196875, 'ScaleFixture$Node'),
    'large': ('f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273', 1000000, 984375, 'ScaleFixture$Node'),
}
spec = importlib.util.spec_from_file_location('timer', ROOT / 'tools/benchmark/run_baseline.py')
timer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(timer)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def canonical(items):
    return sorted(items, key=lambda row: json.dumps(row, sort_keys=True))


def semantics(query, database, label):
    expected_sha, count, nulls, klass = INPUTS[label]
    info = query('info', 'info', database)
    require(info['source_sha256'] == expected_sha, 'DB source identity mismatch')
    summary = query('summary', 'summary', database)
    signature = {'summary': {k: summary[k] for k in ['object_count', 'class_count', 'root_count', 'reachable_count', 'unreachable_count', 'shallow_size']}}
    require(int(summary['reachable_count']) + int(summary['unreachable_count']) == int(summary['object_count']), 'reachability totals mismatch')
    histogram = query('histogram', 'histogram', database, '--search', klass, '--limit', '1000')
    rows = [r for r in histogram['items'] if r['class_name'] == klass]
    require(len(rows) == 1 and rows[0]['count'] == str(count) and not histogram['truncated'], 'exact Node histogram mismatch')
    signature['histogram'] = canonical([{k: r[k] for k in ['class_id', 'class_name', 'count', 'shallow_size']} for r in histogram['items']])
    scalar = {
        'node-count': (f'SELECT count(*) AS value FROM {klass} n', str(count)),
        'null-count': (f'SELECT count(*) AS value FROM {klass} n WHERE n.payload = null', str(nulls)),
        'long-max': (f'SELECT n.number AS value FROM {klass} n WHERE n.number = 9223372036854775807', '9223372036854775807'),
        'long-min': (f'SELECT n.number AS value FROM {klass} n WHERE n.number = -9223372036854775808', '-9223372036854775808'),
    }
    for tag, (text, value) in scalar.items():
        data = query(tag, 'query', database, '--oql', text)
        require(data['items'] == [{'value': value}] and not data['truncated'], f'{tag}: exact numeric/NULL encoding mismatch')
        signature[tag] = data['items']
    address_data = query('target', 'query', database, '--oql', f'SELECT n.@objectAddress AS address FROM {klass} n WHERE n.number = 9223372036854775807')
    require(len(address_data['items']) == 1 and not address_data['truncated'], 'target address lookup incomplete')
    address = address_data['items'][0]['address']
    fields = query('fields', 'fields', database, '--id', address)
    expected_fields = {'number', 'next', 'payload'} | ({'shared'} if label != 'small' else set())
    require(len(fields['items']) == len(expected_fields) and {r['name'] for r in fields['items']} == expected_fields and not fields['truncated'], 'exact declared instance fields mismatch')
    signature['fields'] = canonical(fields['items'])
    array_fields = fields
    if label == 'small':
        minimum = query('array-owner', 'query', database, '--oql', f'SELECT n.@objectAddress AS address FROM {klass} n WHERE n.number = -9223372036854775808')
        array_fields = query('array-owner-fields', 'fields', database, '--id', minimum['items'][0]['address'])
    payload = next(r['value']['value'] for r in array_fields['items'] if r['name'] == 'payload')
    array = query('array', 'array', database, '--id', payload, '--start', '0', '--limit', '20')
    expected_array = ['-9223372036854775808', '0', '9223372036854775807'] if label == 'small' else ['-9223372036854775808', '9007199254740993', '9223372036854775807', '0']
    require([r['value'] for r in array['items']] == expected_array and array['total'] == str(len(expected_array)) and not array['truncated'], 'primitive long-array precision/paging mismatch')
    signature['array'] = array['items']
    incoming = query('incoming-total', 'query', database, '--sql', f'SELECT count(*) AS value FROM refs WHERE target = {address}')
    signature['incoming-total'] = incoming['items']
    outbound = query('refs-out', 'refs', database, '--id', address, '--direction', 'out', '--limit', '1000')
    require(not outbound['truncated'], 'outbound reference comparison incomplete')
    signature['refs-out'] = canonical(outbound['items'])
    inbound = query('refs-in', 'refs', database, '--id', address, '--direction', 'in', '--limit', '20')
    require(all(row['target'] == address for row in inbound['items']), 'inbound reference target mismatch')
    signature['refs-in-page'] = {'count': len(inbound['items']), 'truncated': inbound['truncated']}
    path = query('path-raised', 'path', database, '--id', address, '--max-visited', '2000000')
    require(path['status'] == 'found' and not path['truncated'] and path['nodes'][-1]['id'] == address, 'root path must complete at original target address')
    nodes = path['nodes']
    require(path['root']['object_id'] == nodes[0]['id'] and len(path['edges']) + 1 == len(nodes), 'root path structure mismatch')
    for i, edge in enumerate(path['edges']):
        require(edge['source'] == nodes[i]['id'] and edge['target'] == nodes[i + 1]['id'], 'noncontiguous root path')
        persisted = query(f'path-edge-{i}', 'query', database, '--sql', f"SELECT count(*) AS value FROM refs WHERE source = {edge['source']} AND target = {edge['target']}")
        require(int(persisted['items'][0]['value']) > 0, 'returned path edge absent from persisted graph')
    # Equal shortest lengths and endpoint/status; valid tied roots/paths may differ.
    signature['path'] = {'status': path['status'], 'target': address, 'length': len(path['edges'])}
    dominators = query('dominators', 'query', database, '--sql', 'SELECT object_id, parent_id, retained_size FROM dominators ORDER BY object_id LIMIT 20')
    signature['dominators'] = dominators['items']
    return signature


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--native', type=Path, required=True)
    parser.add_argument('--native-sha256', required=True)
    parser.add_argument('--native-revision', required=True)
    parser.add_argument('--native-build-description', required=True)
    parser.add_argument('--frozen', type=Path, default=Path('/root/code/heapdump-rs/var/frozen-e2f079e/heapdump'))
    parser.add_argument('--input-root', type=Path, default=Path('/tmp/heap-independent-validation-20261212'))
    parser.add_argument('--reference-root', type=Path, default=Path('/tmp/heap-independent-validation-20261212'))
    parser.add_argument('--work-dir', type=Path, required=True)
    parser.add_argument('--evidence-dir', type=Path, required=True)
    parser.add_argument('--large-runs', type=int, default=3)
    parser.add_argument('--output-name', default='heap.snapshot', help='root-confirmed native single-file output name')
    args = parser.parse_args()
    require(args.large_runs >= 3, 'at least three native large imports required')
    require({0, 1}.issubset(os.sched_getaffinity(0)), 'CPUs 0 and 1 must both be allowed')
    require(Path(args.output_name).name == args.output_name and args.output_name not in {'', '.', '..'}, 'output name must be one filename')
    native, frozen = args.native.resolve(strict=True), args.frozen.resolve(strict=True)
    require(digest(native) == args.native_sha256.lower(), 'native binary SHA mismatch')
    require(digest(frozen) == FROZEN_SHA, 'frozen binary SHA mismatch')
    inputs = {label: (args.input_root / f'{label}.hprof').resolve(strict=True) for label in INPUTS}
    references = {label: (args.reference_root / label / 'rust/fixture.duckdb').resolve(strict=True) for label in INPUTS}
    for label, source in inputs.items():
        require(digest(source) == INPUTS[label][0], f'{label}: original input SHA mismatch')
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence and work not in evidence.parents and evidence not in work.parents, 'use distinct, nonnested, new output directories')
    work.mkdir(parents=True)
    evidence.mkdir(parents=True)
    os.sched_setaffinity(0, {0, 1})
    env = dict(os.environ, LC_ALL='C', LANG='C', TZ='UTC', PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='')
    env.pop('LD_PRELOAD', None)
    ldd = subprocess.run(['/usr/bin/ldd', str(native)], capture_output=True, text=True, timeout=30)
    (evidence / 'native-ldd.txt').write_text(ldd.stdout + ldd.stderr)
    require(ldd.returncode == 0 or 'not a dynamic executable' in ldd.stdout + ldd.stderr, 'ldd could not inspect binary')
    require(not any(s in ldd.stdout + ldd.stderr for s in ['not found', 'libduckdb', 'libstdc++', 'libjvm', 'libpython', 'libnode']), 'unexpected native runtime dependency')
    order = [('small', 0), ('medium', 0)] + [('large', i) for i in range(args.large_runs)]
    timer.write_json(evidence / 'identity.json', dict(native_path=str(native), native_sha256=args.native_sha256.lower(), native_revision=args.native_revision,
        native_build_description_supplied_by_root=args.native_build_description, frozen_path=str(frozen), frozen_sha256=FROZEN_SHA,
        frozen_revision='e2f079e4f7c0144ea134013d92fa9462718c7d46', inputs={label: dict(path=str(path), sha256=INPUTS[label][0], bytes=path.stat().st_size) for label, path in inputs.items()},
        order=order, cpus=[0, 1], protocol='sequential; fresh source copy/DB/catalog; warm SHA scan before import; no cache drop; PATH empty for all CLI invocations',
        os_page_cache_flushed=False, runner_sha256=digest(Path(__file__)), timer_sha256=digest(ROOT / 'tools/benchmark/run_baseline.py'),
        uname=subprocess.check_output(['/usr/bin/uname', '-a'], text=True), meminfo=Path('/proc/meminfo').read_text(),
        historical_performance='old Rust and MAT timing remains historical in docs/COMPARISON_REPORT.md and separate prior evidence; no fresh old/MAT import comparison'))

    def make_query(binary, catalog, prefix):
        def query(tag, *arguments):
            target = evidence / f'{prefix}-{tag}'
            # The parent changes cwd per run to an empty directory; all paths below are absolute.
            timer.measured([binary, '--catalog-dir', catalog, '--format', 'json', '--quiet', *arguments], target, 300, env)
            payload = json.loads(target.with_suffix('.stdout.log').read_text())
            require(payload['code'] == 'OK', f'{prefix}-{tag}: unsuccessful query envelope')
            return payload['data']
        return query

    status = {'phase': 'reference correctness', 'completed_imports': 0}
    samples = []
    try:
        expected = {}
        for label in INPUTS:
            location = work / f'reference-{label}'
            location.mkdir()
            os.chdir(location)
            query = make_query(frozen, location / 'empty-catalog', f'reference-{label}')
            expected[label] = semantics(query, references[label], label)
            timer.write_json(evidence / f'reference-{label}-signature.json', expected[label])
        for sequence, (label, repetition) in enumerate(order):
            status.update(phase='native import', sequence=sequence, scale=label, repetition=repetition)
            require(digest(native) == args.native_sha256.lower(), 'native executable changed mid-run')
            require(digest(inputs[label]) == INPUTS[label][0], 'input changed mid-run')
            location = work / f'{sequence:02d}-{label}-{repetition}'
            location.mkdir()
            source = location / 'private-source.hprof'
            shutil.copyfile(inputs[label], source)
            require(digest(source) == INPUTS[label][0], 'private source copy mismatch')
            database = location / args.output_name
            prefix = f'{sequence:02d}-{label}-{repetition}'
            independent = location / 'independent-cwd'
            independent.mkdir()
            os.chdir(independent)
            timed = evidence / f'{prefix}-import'
            command = [native, '--catalog-dir', location / 'import-catalog', '--format', 'json', '--quiet', 'import', source, '--output', database, '--name', 'native-validation']
            metrics = timer.measured(command, timed, 300, env)
            imported = json.loads(timed.with_suffix('.stdout.log').read_text())
            require(imported['code'] == 'OK' and imported['data'].get('reused') is False, 'expected actual import without reuse')
            require(database.is_file(), 'root-confirmed single-file snapshot artifact missing')
            sample = dict(sequence=sequence, scale=label, repetition=repetition, metrics=metrics, snapshot_bytes=database.stat().st_size,
                file_inventory={p.name: p.stat().st_size for p in location.iterdir() if p.is_file()}, source_copy=str(source), source_deleted=False, correctness='pending')
            with database.open('rb') as artifact:
                sample['snapshot_header_first64_hex'] = artifact.read(64).hex()
            samples.append(sample)
            timer.write_json(evidence / 'imports.json', samples)
            source.unlink()
            require(not source.exists(), 'imported source copy was not deleted')
            sample['source_deleted'] = True
            status['phase'] = 'native source-independent correctness'
            relocated = independent / args.output_name
            shutil.copyfile(database, relocated)
            require(relocated.stat().st_size == sample['snapshot_bytes'], 'relocated standalone snapshot size mismatch')
            sample['relocated_snapshot'] = str(relocated)
            query = make_query(native, independent / 'empty-query-catalog', prefix)
            actual = semantics(query, relocated, label)
            timer.write_json(evidence / f'{prefix}-signature.json', actual)
            require(actual == expected[label], f'{label}/{repetition}: native semantics differ from frozen; inspect signatures')
            sample['correctness'] = 'pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH'
            status['completed_imports'] += 1
            timer.write_json(evidence / 'imports.json', samples)
            print(f'{sequence + 1}/{len(order)} {label}/{repetition}: complete import and independent correctness PASS', flush=True)
        final_hashes = dict(native=digest(native), frozen=digest(frozen))
        require(final_hashes == dict(native=args.native_sha256.lower(), frozen=FROZEN_SHA), 'final binary identity changed')
        distributions = {}
        for label in INPUTS:
            subset = [s for s in samples if s['scale'] == label]
            distributions[label] = {key: dict(samples=len(values), median=statistics.median(values), minimum=min(values), maximum=max(values))
                for key, values in {**{key: [s['metrics'][key] for s in subset] for key in ['wall_seconds', 'observed_wall_seconds', 'user_seconds', 'system_seconds', 'peak_rss_kib']},
                                    'snapshot_bytes': [s['snapshot_bytes'] for s in subset]}.items()}
        timer.write_json(evidence / 'summary.json', dict(samples=samples, distributions=distributions, final_binary_sha256=final_hashes,
            correctness='every native run matches freshly collected frozen semantics after imported source deletion',
            historical_comparison='not recomputed or pooled; old Rust and MAT remain historical evidence with separate semantics/cache/timing caveats',
            format_scope='native fixed-width pages v1; no compression/external spilling assumed; preserve observed resource improvements or regressions without universal superiority claim'))
        status['phase'] = 'complete'
    except Exception as error:
        status.update(phase_at_failure=status['phase'], phase='failed', error=str(error))
        timer.write_json(evidence / 'imports.json', samples)
        raise
    finally:
        status['recorded_at_utc'] = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())
        timer.write_json(evidence / 'status.json', status)


if __name__ == '__main__':
    main()
