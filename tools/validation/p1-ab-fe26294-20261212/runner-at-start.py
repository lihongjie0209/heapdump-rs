#!/usr/bin/env python3
"""P0 query / W1 import A/B preparation. Execute only in root's CPU window."""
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
BASE_SHA = 'd059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41'
BASE_SOURCE = '6ef8d8a424f7c46be7a15bfa7b22b37fe7eaba8c'
DUMP_SHA = 'f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273'
QUERIES = {
    'null-count': ('SELECT count(*) AS value FROM ScaleFixture$Node n WHERE n.payload = null', '984375'),
    'long-max': ('SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807', '9223372036854775807'),
    'long-min': ('SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = -9223372036854775808', '-9223372036854775808'),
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


def canonical(rows):
    return sorted(rows, key=lambda r: json.dumps(r, sort_keys=True))


def core_signature(query, database, accepted):
    """Fast W1 core, deliberately excluding repeated full OQL field scans."""
    metadata = query('info', 'info', database)
    require(metadata['source_sha256'] == DUMP_SHA, 'source SHA mismatch')
    summary = query('summary', 'summary', database)
    signature = {'summary': {k: summary[k] for k in accepted['summary']}}
    histogram = query('histogram', 'histogram', database, '--search', 'ScaleFixture$Node', '--limit', '1000')
    require(not histogram['truncated'], 'histogram truncated')
    signature['histogram'] = canonical([{k: r[k] for k in ['class_id', 'class_name', 'count', 'shallow_size']} for r in histogram['items']])
    require(any(r['class_name'] == 'ScaleFixture$Node' and r['count'] == '1000000' for r in signature['histogram']), 'Node count mismatch')
    address = accepted['path']['target']
    fields = query('fields', 'fields', database, '--id', address)
    require(not fields['truncated'], 'fields incomplete')
    signature['fields'] = canonical(fields['items'])
    field_map = {r['name']: r for r in fields['items']}
    require(field_map['number']['value']['value'] == '9223372036854775807', 'max long precision mismatch')
    minimum = query('minimum-fields', 'fields', database, '--id', field_map['next']['value']['value'])
    require(not minimum['truncated'], 'minimum fields incomplete')
    signature['minimum-fields'] = canonical(minimum['items'])
    require(next(r['value']['value'] for r in minimum['items'] if r['name'] == 'number') == '-9223372036854775808', 'min long precision mismatch')
    array = query('array', 'array', database, '--id', field_map['payload']['value']['value'], '--limit', '20')
    require(not array['truncated'], 'array incomplete')
    signature['array'] = array['items']
    require([r['value'] for r in array['items']] == ['-9223372036854775808', '9007199254740993', '9223372036854775807', '0'], 'array precision mismatch')
    incoming = query('incoming-total', 'query', database, '--sql', f'SELECT count(*) AS value FROM refs WHERE target = {address}')
    require(incoming['items'] == [{'value': '58826'}] and not incoming['truncated'], 'incoming total mismatch')
    signature['incoming-total'] = incoming['items']
    outbound = query('refs-out', 'refs', database, '--id', address, '--direction', 'out', '--limit', '1000')
    require(not outbound['truncated'], 'outbound refs incomplete')
    signature['refs-out'] = canonical(outbound['items'])
    inbound = query('refs-in', 'refs', database, '--id', address, '--direction', 'in', '--limit', '20')
    require(all(r['target'] == address for r in inbound['items']), 'incoming target mismatch')
    signature['refs-in-page'] = {'count': len(inbound['items']), 'truncated': inbound['truncated']}
    path = query('path-raised', 'path', database, '--id', address, '--max-visited', '2000000')
    require(path['status'] == 'found' and not path['truncated'] and path['nodes'][-1]['id'] == address, 'complete root path required')
    require(path['root']['object_id'] == path['nodes'][0]['id'] and len(path['edges']) + 1 == len(path['nodes']), 'invalid root path')
    for i, edge in enumerate(path['edges']):
        require(edge['source'] == path['nodes'][i]['id'] and edge['target'] == path['nodes'][i+1]['id'], 'noncontiguous path')
    signature['path'] = {'status': path['status'], 'target': address, 'length': len(path['edges'])}
    signature['dominators'] = query('dominators', 'query', database, '--sql', 'SELECT object_id, parent_id, retained_size FROM dominators ORDER BY object_id LIMIT 20')['items']
    for key in signature:
        if key != 'minimum-fields':
            require(signature[key] == accepted[key], f'{key}: differs from accepted 6ef semantic reference')
    return signature


def distribution(samples):
    result = {}
    for version in ['baseline', 'candidate']:
        result[version] = {}
        for tag in sorted({s['operation'] for s in samples}):
            group = [s for s in samples if s['version'] == version and s['operation'] == tag]
            if not group:
                continue
            result[version][tag] = {key: {'n': len(values), 'median': statistics.median(values), 'minimum': min(values), 'maximum': max(values)}
                for key, values in {**{key: [s['metrics'][key] for s in group] for key in ['wall_seconds', 'observed_wall_seconds', 'user_seconds', 'system_seconds', 'peak_rss_kib']},
                                    **({'snapshot_bytes': [s['snapshot_bytes'] for s in group]} if tag == 'import' else {})}.items()}
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--mode', choices=['p0', 'w1'], required=True)
    parser.add_argument('--candidate', type=Path, required=True)
    parser.add_argument('--candidate-sha256', required=True)
    parser.add_argument('--candidate-source', required=True)
    parser.add_argument('--build-and-scope', required=True, help='root-confirmed release flags and isolated change scope')
    parser.add_argument('--baseline', type=Path, default=Path('/root/code/heapdump-rs/var/native-6ef8d8a/heapdump'))
    parser.add_argument('--baseline-sha256', default=BASE_SHA)
    parser.add_argument('--baseline-source', default=BASE_SOURCE)
    parser.add_argument('--query-tags', nargs='+', choices=list(QUERIES), default=['null-count', 'long-max'])
    parser.add_argument('--database', type=Path, default=Path('/tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/independent-cwd/heap.heap'))
    parser.add_argument('--accepted-signature', type=Path, default=ROOT / 'tools/validation/native-6ef8d8a-20261212/02-large-0-signature.json')
    parser.add_argument('--dump', type=Path, default=Path('/tmp/heap-independent-validation-20261212/large.hprof'))
    parser.add_argument('--work-dir', type=Path, required=True)
    parser.add_argument('--evidence-dir', type=Path, required=True)
    parser.add_argument('--pairs', type=int, default=3)
    args = parser.parse_args()
    require(args.pairs >= 3, 'minimum three paired samples per binary per operation')
    require({0, 1}.issubset(os.sched_getaffinity(0)), 'CPUs0,1 must be allowed')
    binaries = {'baseline': args.baseline.resolve(strict=True), 'candidate': args.candidate.resolve(strict=True)}
    expected_sha = {'baseline': args.baseline_sha256.lower(), 'candidate': args.candidate_sha256.lower()}
    for version in binaries:
        require(digest(binaries[version]) == expected_sha[version], f'{version}: SHA mismatch')
    database, source = args.database.resolve(strict=True), args.dump.resolve(strict=True)
    require(digest(source) == DUMP_SHA, 'wrong original million-Node dump')
    accepted = json.loads(args.accepted_signature.read_text())
    require(accepted['null-count'] == [{'value': '984375'}], 'wrong accepted semantic reference')
    database_sha = digest(database)
    with database.open('rb') as stream:
        require(stream.read(8) == b'RHEAP001', 'not an existing native snapshot')
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence and work not in evidence.parents and evidence not in work.parents, 'use distinct, nonnested, fresh output directories')
    work.mkdir(parents=True)
    evidence.mkdir(parents=True)
    os.sched_setaffinity(0, {0, 1})
    env = dict(os.environ, PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='', LC_ALL='C', LANG='C', TZ='UTC')
    env.pop('LD_PRELOAD', None)
    order = [(pair, version) for pair in range(args.pairs) for version in (['baseline', 'candidate'] if pair % 2 == 0 else ['candidate', 'baseline'])]
    timer.write_json(evidence / 'identity.json', dict(mode=args.mode, binary_paths={k: str(v) for k, v in binaries.items()}, expected_sha256=expected_sha,
        baseline_source=args.baseline_source, candidate_source=args.candidate_source, p0_query_tags=args.query_tags, root_supplied_build_scope=args.build_and_scope, cpus=[0, 1], order=order,
        input_path=str(source), input_sha256=DUMP_SHA, database_path=str(database), database_sha256=database_sha, accepted_signature_sha256=digest(args.accepted_signature),
        runner_sha256=digest(Path(__file__)), protocol='SHA-warmed inputs/binaries; sequential; no cache flush; no outlier removal; fresh process per command',
        meminfo=Path('/proc/meminfo').read_text(), loadavg=Path('/proc/loadavg').read_text(), disk=shutil.disk_usage(work)._asdict(),
        goals='Import around3s/RSS around300MiB and future fresh MAT2-3x are targets, not assumed outcomes; P0 tests queries only'))
    samples = []
    status = {'phase': 'preflight', 'completed_samples': 0}

    def query_runner(binary, catalog, prefix):
        def query(tag, *arguments):
            target = evidence / f'{prefix}-{tag}'
            timer.measured([binary, '--catalog-dir', catalog, '--format', 'json', '--quiet', *arguments], target, 300, env)
            payload = json.loads(target.with_suffix('.stdout.log').read_text())
            require(payload['code'] == 'OK', f'{tag}: query failed')
            return payload['data']
        return query

    try:
        preflight = work / 'preflight'
        preflight.mkdir()
        os.chdir(preflight)
        baseline_query = query_runner(binaries['baseline'], preflight / 'empty-catalog', 'preflight-baseline')
        if args.mode == 'p0':
            require(baseline_query('info', 'info', database)['source_sha256'] == DUMP_SHA, 'existing DB source mismatch')
            for pair in range(args.pairs):
                versions = ['baseline', 'candidate'] if pair % 2 == 0 else ['candidate', 'baseline']
                for tag in args.query_tags:
                    text, expected_value = QUERIES[tag]
                    for version in versions:
                        status.update(phase='p0 query', pair=pair, version=version, operation=tag)
                        require(digest(binaries[version]) == expected_sha[version], 'binary changed')
                        require(digest(database) == database_sha, 'read-only database changed')
                        prefix = f'{pair:02d}-{tag}-{version}'
                        metrics = timer.measured([binaries[version], '--catalog-dir', work / f'{prefix}-catalog', '--format', 'json', '--quiet', 'query', database, '--oql', text], evidence / prefix, 300, env)
                        payload = json.loads((evidence / prefix).with_suffix('.stdout.log').read_text())
                        sample = dict(pair=pair, version=version, operation=tag, metrics=metrics, exact_output=False)
                        samples.append(sample)
                        timer.write_json(evidence / 'samples.json', samples)
                        require(payload['code'] == 'OK' and payload['data']['items'] == [{'value': expected_value}] and not payload['data']['truncated'], 'exact query output mismatch')
                        sample['exact_output'] = True
                        status['completed_samples'] += 1
                        timer.write_json(evidence / 'samples.json', samples)
                        print(prefix + ': exact output PASS', flush=True)
        else:
            reference = core_signature(baseline_query, database, accepted)
            timer.write_json(evidence / 'baseline-core-signature.json', reference)
            for sequence, (pair, version) in enumerate(order):
                status.update(phase='w1 disk gate', pair=pair, version=version)
                disk = shutil.disk_usage(work)
                needed = (len(order) - sequence) * (database.stat().st_size + 1024 * 1024) + source.stat().st_size + 512 * 1024 * 1024
                timer.write_json(evidence / f'{sequence:02d}-{version}-disk-before.json', dict(free_bytes=disk.free, reserved_needed_bytes=needed, protocol='MOVE one canonical snapshot; retain all six; reserve remaining files, source and512MiB headroom'))
                require(disk.free >= needed, 'insufficient remaining disk: pause before import; no samples/data deleted')
                status['phase'] = 'w1 import'
                require(digest(binaries[version]) == expected_sha[version] and digest(source) == DUMP_SHA, 'binary/input changed')
                location = work / f'{sequence:02d}-{version}'
                location.mkdir()
                private = location / 'private.hprof'
                shutil.copyfile(source, private)
                require(digest(private) == DUMP_SHA, 'private copy mismatch')
                output = location / 'heap.heap'
                prefix = f'{sequence:02d}-{version}'
                os.chdir(location)
                metrics = timer.measured([binaries[version], '--catalog-dir', location / 'catalog', '--format', 'json', '--quiet', 'import', private, '--output', output, '--name', 'paired'], evidence / f'{prefix}-import', 300, env)
                payload = json.loads((evidence / f'{prefix}-import').with_suffix('.stdout.log').read_text())
                sample = dict(pair=pair, version=version, operation='import', metrics=metrics, snapshot_bytes=output.stat().st_size, correctness='pending')
                samples.append(sample)
                timer.write_json(evidence / 'samples.json', samples)
                require(payload['code'] == 'OK' and payload['data'].get('reused') is False, 'expected real import, not reuse')
                with output.open('rb') as stream:
                    require(stream.read(8) == b'RHEAP001', 'snapshot magic mismatch')
                private.unlink()
                independent = location / 'independent'
                independent.mkdir()
                relocated = independent / 'heap.heap'
                output.rename(relocated)
                os.chdir(independent)
                query = query_runner(binaries[version], independent / 'empty-catalog', prefix)
                actual = core_signature(query, relocated, accepted)
                timer.write_json(evidence / f'{prefix}-core-signature.json', actual)
                require(actual == reference and not private.exists(), 'core semantics or source independence failed')
                sample.update(correctness='pass', source_deleted=True, relocated_file=str(relocated), relocation='MOVE unique snapshot after import; no duplicate artifact copy; all canonical final files retained')
                status['completed_samples'] += 1
                timer.write_json(evidence / 'samples.json', samples)
                print(f'{prefix}: import and source-free exact core PASS', flush=True)
        final = {k: digest(v) for k, v in binaries.items()}
        require(final == expected_sha and digest(database) == database_sha, 'final immutable identity mismatch')
        ratios = []
        for operation in sorted({s['operation'] for s in samples}):
            for pair in range(args.pairs):
                get = lambda version: next(s['metrics']['wall_seconds'] for s in samples if s['pair'] == pair and s['version'] == version and s['operation'] == operation)
                ratios.append(dict(operation=operation, pair=pair, baseline_over_candidate_wall=get('baseline') / get('candidate') if get('candidate') else None))
        timer.write_json(evidence / 'summary.json', dict(samples=samples, distributions=distribution(samples), paired_ratios=ratios, final_binary_sha256=final,
            goals='not automatically passed; approximate import/RSS budgets and fresh MAT ratio require separate interpretation',
            limitations='three samples do not establish stable p95/statistical significance; shared-host/cache/order effects remain; no old historical MAT number is a fresh speedup control'))
        status['phase'] = 'complete'
    except Exception as error:
        status.update(failed_phase=status['phase'], phase='failed', error=str(error))
        timer.write_json(evidence / 'samples.json', samples)
        raise
    finally:
        status['recorded_at_utc'] = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())
        timer.write_json(evidence / 'status.json', status)


if __name__ == '__main__':
    main()
