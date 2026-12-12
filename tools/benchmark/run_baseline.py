#!/usr/bin/env python3
"""Measure real MAT headless processing and optional Rust CLI on the same dump.

Requires Python/JDK/GNU time ONLY for development benchmarks, never for heapdump runtime.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import statistics
import subprocess
import time

TIME_FORMAT = '{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M,"exit_code":%x}'


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')


def measured(command, prefix, timeout, environment):
    timer_path = prefix.with_suffix('.time.json')
    with prefix.with_suffix('.stdout.log').open('wb') as out, prefix.with_suffix('.stderr.log').open('wb') as err:
        before = time.perf_counter()
        process = subprocess.Popen(['/usr/bin/time', '-f', TIME_FORMAT, '-o', str(timer_path), *map(str, command)],
                                   stdout=out, stderr=err, env=environment, start_new_session=True)
        try:
            process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
            raise RuntimeError(f'command exceeded {timeout}s; process group terminated') from None
        elapsed = time.perf_counter() - before
    metrics = json.loads(timer_path.read_text().strip().splitlines()[-1])
    metrics.update({'command': list(map(str, command)), 'observed_wall_seconds': elapsed,
                    'stdout': str(prefix.with_suffix('.stdout.log')), 'stderr': str(prefix.with_suffix('.stderr.log'))})
    write_json(timer_path, metrics)
    if process.returncode:
        raise RuntimeError(f'command exited {process.returncode}; see {prefix}.stderr.log')
    return metrics


def parse_histogram(text):
    rows = []
    for line in text.splitlines():
        columns = line.split('|')
        if len(columns) != 3 or columns[0].strip().startswith('Total:'):
            continue
        name, count, shallow = (x.strip() for x in columns)
        try:
            count = int(count.replace(',', '').replace(' ', ''))
            shallow = int(shallow.replace(',', '').replace(' ', ''))
        except ValueError:
            continue
        rows.append({'class_name': name, 'count': str(count), 'shallow_size': str(shallow)})
    return rows


def percentile95(values):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, (95 * len(ordered) + 99) // 100 - 1)]


def summary(samples):
    times = [s['observed_wall_seconds'] for s in samples]
    return {'runs': len(samples), 'wall_p50_seconds': statistics.median(times),
            'wall_p95_seconds': percentile95(times), 'peak_rss_max_kib': max(s['peak_rss_kib'] for s in samples)}


def cli_rows(payload):
    data = payload.get('data', payload) if isinstance(payload, dict) else payload
    if isinstance(data, list):
        return data
    if isinstance(data, dict):
        return data.get('items', data.get('histogram', []))
    return []


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--dump', type=Path, required=True)
    parser.add_argument('--mat-home', type=Path, default=os.environ.get('MAT_HOME'))
    parser.add_argument('--heapdump-bin', type=Path, default=os.environ.get('HEAPDUMP_BIN'))
    parser.add_argument('--output', type=Path, required=True, help='new directory, never overwritten')
    parser.add_argument('--repetitions', type=int, default=3)
    parser.add_argument('--xmx', default='1024m')
    parser.add_argument('--mat-cpus', type=int, default=2)
    parser.add_argument('--timeout', type=int, default=300)
    parser.add_argument('--class-prefix', default='DumpFixture', help='class subset for comparable histogram counts')
    args = parser.parse_args()
    if args.mat_home is None:
        parser.error('--mat-home or MAT_HOME is required')
    if args.repetitions < 1 or args.mat_cpus < 1 or args.timeout < 1:
        parser.error('repetitions, mat-cpus and timeout must be positive')
    dump = args.dump.resolve(strict=True)
    mat_home = args.mat_home.resolve(strict=True)
    launcher = mat_home / 'ParseHeapDump.sh'
    if not launcher.is_file():
        parser.error('MAT_HOME must contain ParseHeapDump.sh')
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    # A new private copy guarantees no existing MAT index is accidentally reused.
    mat_dir = output / 'mat'
    mat_dir.mkdir()
    source = mat_dir / 'fixture.hprof'
    shutil.copyfile(dump, source)
    environment = dict(os.environ, LC_ALL='C', LANG='C', TZ='UTC')
    for key in ['JAVA_TOOL_OPTIONS', 'JDK_JAVA_OPTIONS', '_JAVA_OPTIONS']:
        environment.pop(key, None)
    command = [launcher, '-data', output/'mat-workspace', source, '-keep_unreachable_objects', f'-command=histogram {re.escape(args.class_prefix)}.*', '-format=txt', '-unzip',
               '-limit=100000', 'org.eclipse.mat.api:query', '-vmargs', f'-Xmx{args.xmx}',
               f'-XX:ActiveProcessorCount={args.mat_cpus}', '-Djava.awt.headless=true',
               '-Duser.language=en', '-Duser.country=US']
    environment_info = {
        'runner_sha256': hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        'created_at_utc': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()),
        'platform': platform.platform(), 'cpu_count': os.cpu_count(),
        'dump': str(dump), 'dump_bytes': dump.stat().st_size,
        'dump_sha256': hashlib.file_digest(dump.open('rb'), 'sha256').hexdigest(),
        'mat_home': str(mat_home), 'mat_plugin_files': [p.name for p in (mat_home/'plugins').glob('org.eclipse.mat.api_*.jar')],
        'java': subprocess.run(['java','-version'],env=environment,capture_output=True,text=True,check=True).stderr.strip(),
        'mat_xmx': args.xmx, 'mat_active_processor_count': args.mat_cpus,
        'os_page_cache_flushed': False, 'first_copy_not_timed': True,
        'metrics': 'GNU time per child process plus high-resolution Python observed wall; process startup and report rendering included',
        'comparison_scope': 'prefix-filtered histogram retaining unreachable objects; retained root policies/size models must be reconciled separately',
    }
    write_json(output/'environment.json',environment_info)
    first = measured(command,output/'mat-first',args.timeout,environment)
    if 'Calculating Dominator Tree' not in (output/'mat-first.stdout.log').read_text(errors='replace'):
        raise RuntimeError('MAT first-run log does not prove dominator calculation; inspect log')
    reopens = []
    for number in range(args.repetitions):
        metrics = measured(command,output/f'mat-reopen-{number}',args.timeout,environment)
        log = (output/f'mat-reopen-{number}.stdout.log').read_text(errors='replace')
        if 'Reopening parsed heap dump' not in log:
            raise RuntimeError('MAT reopen log does not prove parsed-index reuse; inspect log')
        reopens.append(metrics)
    reports = list(mat_dir.glob('*_Query/pages/*.txt'))
    if len(reports) != 1:
        raise RuntimeError(f'expected one histogram text report, got {reports}')
    text = reports[0].read_text()
    (output/'mat-histogram.txt').write_text(text)
    rows = parse_histogram(text)
    if not rows:
        raise RuntimeError('MAT histogram text contained no parsed rows')
    selected = [r for r in rows if r['class_name'].startswith(args.class_prefix)]
    write_json(output/'mat-selected-classes.json',selected)
    indices = [p for p in mat_dir.iterdir() if p.name.endswith('.index') or p.name.endswith('.threads')]
    result = {'mat_first':first, 'mat_reopen':summary(reopens),
              'mat_reopen_samples':reopens, 'mat_histogram_rows':len(rows),
              'mat_index_bytes':sum(p.stat().st_size for p in indices),
              'mat_source_plus_index_bytes':source.stat().st_size+sum(p.stat().st_size for p in indices),
              'selected_classes':selected,
              'performance_gate':'not_evaluated',
              'limitations':['small single dump is pipeline validation, not production performance proof',
                  'MAT adds report rendering; Rust output differs',
                  'keep_unreachable_objects may change synthetic-root retained semantics',
                  'shallow layouts may differ; counts, not byte totals, are compared',
                  'no cold-cache control or complete query suite']}
    if args.heapdump_bin is not None:
        binary = args.heapdump_bin.resolve(strict=True)
        rust = output/'rust'
        rust.mkdir()
        database = rust/'fixture.duckdb'
        base = [binary, '--catalog-dir', rust/'catalog', '--format', 'json']
        imported = measured([*base,'import',dump,'--output',database,'--name','benchmark'],output/'rust-import',args.timeout,environment)
        rust_runs = []
        for number in range(args.repetitions):
            rust_runs.append(measured([*base,'histogram',database,'--search',args.class_prefix,'--limit','1000'],output/f'rust-histogram-{number}',args.timeout,environment))
        actual = cli_rows(json.loads((output/'rust-histogram-0.stdout.log').read_text()))
        expected_counts = {r['class_name']:r['count'] for r in selected if int(r['count']) > 0}
        actual_counts = {r['class_name']:str(r['count']) for r in actual if r['class_name'].startswith(args.class_prefix) and int(r['count']) > 0}
        if not expected_counts:
            raise RuntimeError('class-prefix selected no MAT rows; cannot claim a count comparison')
        if actual_counts != expected_counts:
            raise RuntimeError(f'class count mismatch: MAT={expected_counts}, Rust={actual_counts}')
        result.update({'rust_import':imported,'rust_histogram':summary(rust_runs), 'rust_histogram_samples':rust_runs,
                       'rust_database_bytes':database.stat().st_size,'class_count_comparison':'pass',
                       'performance_gate':'not_evaluated_due_to_semantic_and_output_differences'})
    write_json(output/'summary.json',result)
    print(json.dumps({'output':str(output),'mat_first':first['observed_wall_seconds'],
                      'mat_reopen':result['mat_reopen'],'selected_classes':selected,
                      'rust_measured':args.heapdump_bin is not None,'performance_gate':result['performance_gate']},ensure_ascii=False,indent=2))


if __name__ == '__main__':
    main()
