#!/usr/bin/env python3
"""Execute only after root supplies the candidate identity and benchmark window."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import statistics
import subprocess

ROOT = Path(__file__).resolve().parents[2]
FROZEN_SHA = 'ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7'
INPUT_SHA = 'f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273'
spec = importlib.util.spec_from_file_location('timer', ROOT / 'tools/benchmark/run_baseline.py')
timer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(timer)


def digest(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate', type=Path, required=True)
    parser.add_argument('--candidate-sha256', required=True)
    parser.add_argument('--candidate-revision', required=True)
    parser.add_argument('--frozen', type=Path, default=Path('/root/code/heapdump-rs/var/frozen-e2f079e/heapdump'))
    parser.add_argument('--dump', type=Path, default=Path('/tmp/heap-independent-validation-20261212/large.hprof'))
    parser.add_argument('--work-dir', type=Path, required=True, help='new directory for all six DBs/catalogs')
    parser.add_argument('--evidence-dir', type=Path, required=True, help='new directory; never original baseline evidence')
    parser.add_argument('--pairs', type=int, default=3)
    parser.add_argument('--resume', action='store_true', help='explicitly resume preserved imports after instrumentation correction')
    args = parser.parse_args()
    if args.pairs < 3:
        parser.error('at least three paired imports per binary are required')
    if not {0, 1}.issubset(os.sched_getaffinity(0)):
        parser.error('both fixed CPUs 0 and 1 must be allowed')
    binaries = {'frozen': args.frozen.resolve(strict=True), 'candidate': args.candidate.resolve(strict=True)}
    expected = {'frozen': FROZEN_SHA, 'candidate': args.candidate_sha256.lower()}
    source = args.dump.resolve(strict=True)
    for label, path in binaries.items():
        if digest(path) != expected[label]:
            parser.error(f'{label} binary SHA mismatch')
    if digest(source) != INPUT_SHA:
        parser.error('input does not match the original 1m Node dump')
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    if work == evidence or work in evidence.parents or evidence in work.parents:
        parser.error('work/evidence must be distinct directories, neither nested inside the other')
    if args.resume:
        if not work.is_dir() or not (evidence / 'identity.json').is_file():
            parser.error('resume requires preserved work and identity')
    elif work.exists() or evidence.exists():
        parser.error('work/evidence must be new without --resume')
    else:
        work.mkdir(parents=True)
        evidence.mkdir(parents=True)
    os.sched_setaffinity(0, {0, 1})
    env = dict(os.environ, LC_ALL='C', LANG='C', TZ='UTC')
    order = [(pair, label) for pair in range(args.pairs)
             for label in (['frozen', 'candidate'] if pair % 2 == 0 else ['candidate', 'frozen'])]
    identity = dict(binaries={k: dict(path=str(v), sha256=expected[k]) for k, v in binaries.items()},
                    frozen_revision='e2f079e4f7c0144ea134013d92fa9462718c7d46',
                    candidate_revision=args.candidate_revision, input_sha256=INPUT_SHA,
                    input_bytes=source.stat().st_size, cpus=[0, 1], order=order,
                    protocol='warm input+binary via SHA scan before each import; no cache drop; fresh DB/catalog',
                    runner_sha256=digest(Path(__file__)), uname=subprocess.check_output(['uname', '-a'], text=True))
    if args.resume:
        original = json.loads((evidence / 'identity.json').read_text())
        for key in ['binaries', 'frozen_revision', 'candidate_revision', 'input_sha256', 'input_bytes', 'cpus']:
            if identity[key] != original[key]:
                parser.error(f'resume identity mismatch: {key}')
        if [list(item) for item in order] != original['order']:
            parser.error('resume order mismatch')
        timer.write_json(evidence / 'resume-identity.json', identity)
    else:
        timer.write_json(evidence / 'identity.json', identity)
    samples = []
    reference = None
    for sequence, (pair, label) in enumerate(order):
        binary = binaries[label]
        if digest(binary) != expected[label] or digest(source) != INPUT_SHA:
            raise RuntimeError('binary/input changed during comparison')
        run_dir = work / f'{sequence:02d}-{label}'
        if not run_dir.exists():
            run_dir.mkdir()
        db = run_dir / 'heap.duckdb'
        base = [binary, '--catalog-dir', run_dir / 'catalog', '--format', 'json', '--quiet']
        prefix = evidence / f'{sequence:02d}-{label}-import'
        import_command = [*base, 'import', source, '--output', db, '--name', 'ab']
        if args.resume and prefix.with_suffix('.time.json').exists():
            metrics = json.loads(prefix.with_suffix('.time.json').read_text())
            if metrics['command'] != list(map(str, import_command)) or metrics['exit_code'] != 0 or not db.is_file():
                raise RuntimeError('cannot reuse incomplete or mismatched import evidence')
        else:
            if db.exists():
                raise RuntimeError('refusing to overwrite database without completed import metrics')
            metrics = timer.measured(import_command, prefix, 300, env)
        imported = json.loads(prefix.with_suffix('.stdout.log').read_text())
        if imported['code'] != 'OK' or imported['data'].get('reused') is not False:
            raise RuntimeError('expected an actual successful import without reuse')
        sample = dict(sequence=sequence, pair=pair, binary=label, metrics=metrics,
                      database_bytes=db.stat().st_size, sidecars=[p.name for p in run_dir.iterdir() if p.is_file() and p != db])
        samples.append(sample)
        timer.write_json(evidence / 'imports.json', samples)
        def query(tag, *arguments):
            target = evidence / f'{sequence:02d}-{label}-{tag}'
            timer.measured([*base, *arguments], target, 300, env)
            result = json.loads(target.with_suffix('.stdout.log').read_text())
            if result['code'] != 'OK':
                raise RuntimeError(f'{tag}: unexpected response')
            return result['data']
        signature = {}
        summary = query('summary', 'summary', db)
        signature['summary'] = {k: summary[k] for k in ['object_count', 'class_count', 'root_count', 'reachable_count', 'unreachable_count', 'shallow_size']}
        histogram = query('histogram', 'histogram', db, '--search', 'ScaleFixture$Node')
        node_rows = [row for row in histogram['items'] if row['class_name'] == 'ScaleFixture$Node']
        if len(node_rows) != 1 or node_rows[0]['count'] != '1000000':
            raise RuntimeError('Node count mismatch')
        signature['histogram'] = histogram
        tests = {
            'null-count': ('SELECT count(*) AS n FROM ScaleFixture$Node n WHERE n.payload = null', '984375'),
            'node-count': ('SELECT count(*) AS n FROM ScaleFixture$Node n', '1000000'),
            'max-number': ('SELECT n.number AS n FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807', '9223372036854775807'),
            'min-number': ('SELECT n.number AS n FROM ScaleFixture$Node n WHERE n.number = -9223372036854775808', '-9223372036854775808'),
        }
        for tag, (text, value) in tests.items():
            data = query(tag, 'query', db, '--oql', text)
            if data['items'] != [{'n': value}] or data['truncated']:
                raise RuntimeError(f'{tag}: exact numeric/NULL mismatch')
            signature[tag] = data
        address = query('target', 'query', db, '--oql', 'SELECT n.@objectAddress AS address FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807')['items'][0]['address']
        fields = query('fields', 'fields', db, '--id', address)
        if {x['name'] for x in fields['items']} != {'number', 'next', 'shared', 'payload'}:
            raise RuntimeError('expected exactly four instance fields')
        signature['fields'] = fields
        payload = next(x['value']['value'] for x in fields['items'] if x['name'] == 'payload')
        signature['array'] = query('array', 'array', db, '--id', payload)
        signature['incoming-total'] = query('incoming-total', 'query', db, '--sql', f'SELECT count(*) AS n FROM refs WHERE target = {address}')
        for direction in ['in', 'out']:
            refs = query(f'refs-{direction}', 'refs', db, '--id', address, '--direction', direction, '--limit', '20')
            # Ordering of tied rows can legitimately change with physical index creation.
            signature[f'refs-{direction}'] = dict(items=sorted(refs['items'], key=lambda x: json.dumps(x, sort_keys=True)), truncated=refs['truncated']) if direction == 'out' else dict(truncated=refs['truncated'], item_count=len(refs['items']))
        path = query('path-raised', 'path', db, '--id', address, '--max-visited', '2000000')
        if path['status'] != 'found' or path['truncated'] or path['nodes'][-1]['id'] != address:
            raise RuntimeError('complete root path required')
        signature['path'] = dict(status=path['status'], target=path['nodes'][-1]['id'])
        signature['dominators'] = query('dominators', 'query', db, '--sql', 'SELECT object_id, parent_id, retained_size FROM dominators ORDER BY object_id LIMIT 20')
        timer.write_json(evidence / f'{sequence:02d}-{label}-correctness.json', signature)
        if reference is None:
            reference = signature
        if signature != reference:
            raise RuntimeError('cross-run query signature differs; inspect evidence, do not accept candidate')
        print(f'{sequence + 1}/{len(order)} {label}: import and correctness complete', flush=True)
    result = dict(samples=samples, correctness='all per-run exact checks and cross-binary signatures passed', distributions={})
    for label in binaries:
        subset = [s for s in samples if s['binary'] == label]
        result['distributions'][label] = {
            key: dict(median=statistics.median(values), minimum=min(values), maximum=max(values))
            for key, values in {**{key: [s['metrics'][key] for s in subset] for key in ['wall_seconds', 'user_seconds', 'system_seconds', 'peak_rss_kib']},
                                'database_bytes': [s['database_bytes'] for s in subset]}.items()}
    result['paired_frozen_over_candidate_wall'] = [next(s['metrics']['wall_seconds'] for s in samples if s['pair'] == i and s['binary'] == 'frozen') / next(s['metrics']['wall_seconds'] for s in samples if s['pair'] == i and s['binary'] == 'candidate') for i in range(args.pairs)]
    result['final_binary_sha256'] = {k: digest(v) for k, v in binaries.items()}
    timer.write_json(evidence / 'summary.json', result)


if __name__ == '__main__':
    main()
