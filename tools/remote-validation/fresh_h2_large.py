#!/usr/bin/env python3
"""PREPARED ONLY: root-authorized fresh H2 pairs; no implicit remote execution."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import time

GIB = 1024**3
MAT_SHA = 'e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767'
API_SHA = '931ee74426b71efa24d66c53a5a117add7294e72b0f62d9f2250e7c0809a71e9'
MAX = '9223372036854775807'
QUERY = ('SELECT v.@objectAddress AS address, v.value AS value FROM '
         'org.h2.value.ValueBigint v WHERE v.value = ' + MAX + 'L')


def require(valid, message):
    if not valid:
        raise RuntimeError(message)


def sha(path):
    result = hashlib.sha256()
    with path.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            result.update(block)
    return result.hexdigest()


def memory():
    return {line.split(':')[0]: int(line.split()[1]) * 1024
            for line in Path('/proc/meminfo').read_text().splitlines()}


def canonical(rows):
    return sorted((int(row['address']), int(row['value'])) for row in rows)


def mat_rows(text):
    rows = []
    for line in text.splitlines():
        parts = [part.strip().replace(',', '').replace(' ', '') for part in line.split('|')]
        if len(parts) == 2 and all(re.fullmatch(r'-?\d+', part) for part in parts):
            rows.append(tuple(map(int, parts)))
    totals = re.findall(r'Total:\s*([\d,]+)\s+entr(?:y|ies)', text)
    require(bool(totals) and int(totals[-1].replace(',', '')) == len(rows),
            'MAT projection missing total or truncated')
    return sorted(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['native', 'dump', 'capture', 'mat-home', 'mat-archive', 'work-dir', 'evidence-dir']:
        parser.add_argument('--' + name, type=Path, required=True)
    for name in ['native-sha256', 'native-source', 'dump-sha256', 'capture-sha256', 'authorization-window']:
        parser.add_argument('--' + name, required=True)
    parser.add_argument('--dump-bytes', type=int, required=True)
    parser.add_argument('--rows', type=int, default=2120000)
    args = parser.parse_args()
    require(args.authorization_window.strip(), 'explicit root window identifier required')
    binary, source = args.native.resolve(strict=True), args.dump.resolve(strict=True)
    mat = args.mat_home.resolve(strict=True)
    capture = json.loads(args.capture.read_text())
    r = args.rows
    oracle = capture['sql_oracle']
    require(capture['live'] is True and oracle['row_count'] == r
            and oracle['null_payload_rows'] == (r + 63) // 64
            and oracle['payload_ascii_characters'] == 4096 * (r - (r + 63) // 64)
            and str(oracle['sum_amount']) == str(r * (r - 1) // 2 - 2)
            and str(oracle['min_amount']) == '-9223372036854775808'
            and str(oracle['max_amount']) == MAX, 'SQL/live oracle mismatch')
    require(sha(args.capture) == args.capture_sha256, 'capture SHA mismatch')
    require(sha(binary) == args.native_sha256 and sha(source) == args.dump_sha256
            and source.stat().st_size == args.dump_bytes, 'binary/source identity mismatch')
    require(sha(args.mat_archive) == MAT_SHA
            and sha(mat / 'plugins/org.eclipse.mat.api_1.17.0.202606011933.jar') == API_SHA,
            'MAT pin mismatch')
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence
            and work not in evidence.parents and evidence not in work.parents,
            'fresh distinct nonnested directories required')
    work.mkdir(parents=True)
    evidence.mkdir(parents=True)
    require({0, 1}.issubset(os.sched_getaffinity(0)), 'CPU0,1 unavailable')
    # Deliberately do not inherit or serialize arbitrary credentials/environment.
    env = {key: os.environ[key] for key in ['HOME', 'USER', 'LOGNAME', 'TMPDIR']
           if key in os.environ}
    env.update(PATH='/usr/local/bin:/usr/bin:/bin', LC_ALL='C', LANG='C', TZ='UTC')
    native_env = dict(env, PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='')
    commands, samples = [], []

    def write(name, value):
        (evidence / name).write_text(json.dumps(value, indent=2) + '\n')

    def guard():
        mem = memory()
        require(shutil.disk_usage(work).free >= 120 * GIB, 'disk preflight <120GiB')
        require(mem['MemAvailable'] >= 30 * GIB, 'memory preflight <30GiB')
        return mem['SwapTotal'] - mem['SwapFree']

    def run(tag, argv, cwd, execution_env, baseline):
        prefix = evidence / tag
        timefile = str(prefix) + '.time.json'
        command = ['/usr/bin/time', '-f', '{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}',
                   '-o', timefile, '/usr/bin/taskset', '-c', '0,1', *map(str, argv)]
        record = dict(tag=tag, argv=command, cwd=str(cwd), environment=execution_env,
                      utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()),
                      monotonic_start=time.monotonic(), swap_baseline_bytes=baseline)
        commands.append(record)
        write('commands.json', commands)
        reason = None
        with open(str(prefix) + '.stdout.txt', 'w') as stdout, open(str(prefix) + '.stderr.txt', 'w') as stderr, open(str(prefix) + '.memory.csv', 'w') as memlog:
            writer = csv.writer(memlog)
            writer.writerow(['monotonic', 'available_bytes', 'swap_used_bytes'])
            proc = subprocess.Popen(command, cwd=cwd, env=execution_env, stdout=stdout,
                                    stderr=stderr, start_new_session=True)
            try:
                while True:
                    mem = memory()
                    swap = mem['SwapTotal'] - mem['SwapFree']
                    writer.writerow([time.monotonic(), mem['MemAvailable'], swap])
                    memlog.flush()
                    if mem['MemAvailable'] < 6 * GIB or swap - baseline > GIB:
                        reason = 'resource_failure'
                    elif time.monotonic() - record['monotonic_start'] > 900:
                        reason = 'timeout'
                    if reason or proc.poll() is not None:
                        break
                    time.sleep(1)
            finally:
                # Also clean descendants after wrapper exit; no process may survive a sample.
                try:
                    os.killpg(proc.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
                record.update(exit_code=proc.returncode, failure=reason,
                              observed_wall_seconds=time.monotonic() - record['monotonic_start'],
                              utc_end=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
                write('commands.json', commands)
        require(not reason and proc.returncode == 0, f'{tag}: {reason or proc.returncode}')
        record['metrics'] = json.loads(Path(timefile).read_text())
        write('commands.json', commands)
        return Path(str(prefix) + '.stdout.txt').read_text(), record['metrics']

    def native(tag, arguments, location, baseline, catalog=None):
        text, metrics = run(tag, [binary, '--catalog-dir', catalog or location / 'catalog',
                                 '--format', 'json', '--quiet', *arguments], location, native_env, baseline)
        result = json.loads(text)
        require(result.get('code') == 'OK', f'{tag}: native response failure')
        return result['data'], metrics

    def projection(tag, db, location, baseline, catalog=None):
        rows, metrics, offset = [], [], 0
        for page in range(100):
            data, timing = native(f'{tag}-page{page}', ['query', db, '--oql', QUERY,
                                  '--limit', '1000', '--offset', str(offset)], location, baseline, catalog)
            rows.extend(data['items'])
            metrics.append(timing)
            if not data.get('truncated', False):
                return canonical(rows), metrics
            cursor = data.get('next_offset', data.get('next_cursor'))
            require(cursor is not None and int(cursor) > offset, 'projection cursor stuck')
            offset = int(cursor)
        raise RuntimeError('projection budget exceeded')

    def mat_run(tag, command, location, baseline):
        text, metrics = run(tag, [mat / 'ParseHeapDump.sh', '-data', location / 'eclipse-workspace',
                    location / 'heap.hprof', '-keep_unreachable_objects', '-command=' + command,
                    '-format=txt', '-unzip', '-limit=1000000', 'org.eclipse.mat.api:query',
                    '-vmargs', '-Xmx24g', '-XX:ActiveProcessorCount=2', '-Djava.awt.headless=true',
                    '-Duser.language=en', '-Duser.country=US'], location, env, baseline)
        reports = list(location.glob('*_Query'))
        require(len(reports) == 1, 'MAT report extent ambiguous')
        destination = evidence / (tag + '-report')
        reports[0].rename(destination)
        for archive in location.glob('*_Query.zip'):
            archive.rename(evidence / (tag + '.zip'))
        pages = sorted((destination / 'pages').glob('*.txt'))
        require(len(pages) == 1, 'MAT comparable report must have one complete table')
        return pages[0].read_text(), metrics, text

    write('identity.json', dict(arguments={key: str(value) for key, value in vars(args).items()},
          runner_sha256=sha(Path(__file__)), mat_archive_sha256=MAT_SHA, mat_api_sha256=API_SHA,
          capture=capture, kernel=os.uname()._asdict() if hasattr(os.uname(), '_asdict') else list(os.uname()),
          meminfo=memory(), disk=shutil.disk_usage(work)._asdict(), cpus=[0, 1],
          cache_policy='Each query immediately follows own fresh workflow; OS cache unspecified; no warmup/cache dropping',
          limitations=['basic class/numeric gate only; full payload/array/ref/path/dom equivalence unverified']))
    for tag, argv in [('java-version', ['java', '-version']), ('cpu', ['lscpu', '-J']),
                      ('filesystem', ['findmnt', '--json', '--target', str(work)])]:
        result = subprocess.run(argv, capture_output=True, text=True, env=env, timeout=30)
        write(tag + '.json', dict(argv=argv, exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr))
    try:
        for pair in range(3):
            current = {}
            for engine in (['native', 'mat'] if pair % 2 == 0 else ['mat', 'native']):
                baseline = guard()
                require(sha(binary) == args.native_sha256 and sha(source) == args.dump_sha256, 'immutable identity changed')
                location = work / f'{pair:02d}-{engine}'
                location.mkdir()
                private = location / 'heap.hprof'
                shutil.copyfile(source, private)
                require(sha(private) == args.dump_sha256, 'private copy SHA mismatch')
                # Recheck start guards after expensive copy/hash; original swap baseline retained.
                guard()
                tag = f'{pair:02d}-{engine}'
                if engine == 'native':
                    db = location / 'heap.native'
                    data, imported = native(tag + '-import', ['import', private, '--output', db, '--name', tag], location, baseline)
                    require(data.get('reused') is False, 'native import reused')
                    histogram, hm = native(tag + '-histogram', ['histogram', db, '--search', 'org.h2.', '--limit', '1000'], location, baseline)
                    require(not histogram.get('truncated', False), 'H2 histogram truncated; fail rather than compare partial map')
                    rows = [row for row in histogram['items'] if row['class_name'].startswith('org.h2.') and not row['class_name'].endswith('[]')]
                    counts = {row['class_name']: int(row['count']) for row in rows}
                    require(len(counts) == len(rows), 'loader collisions require loader-aware helper')
                    values, qm = projection(tag + '-longmax', db, location, baseline)
                    workflow = [imported, hm]
                    private.unlink()
                    independent = location / 'independent'
                    independent.mkdir()
                    relocated = independent / db.name
                    db.rename(relocated)
                    after, _ = projection(tag + '-source-removed', relocated, independent, baseline, independent / 'empty-catalog')
                    require(after == values and not private.exists(), 'source-independent projection mismatch')
                    info, _ = native(tag + '-independent-info', ['info', relocated], independent,
                                     baseline, independent / 'empty-catalog')
                    require(info['source_sha256'] == args.dump_sha256
                            and int(info['source_size']) == args.dump_bytes, 'embedded source metadata mismatch')
                    # Read only fixed header and bounded metadata directory, not 10GB raw section.
                    with relocated.open('rb') as stored:
                        head = stored.read(64)
                        require(len(head) == 64 and head[:8] == b'RHEAP001', 'native magic mismatch')
                        offset = int.from_bytes(head[16:24], 'little')
                        size = int.from_bytes(head[24:32], 'little')
                        require(size <= 256 * 1024**2 and offset + size == relocated.stat().st_size - 64,
                                'native directory bounds mismatch')
                        stored.seek(offset)
                        directory = json.loads(stored.read(size))
                    require(directory['metadata']['source_sha256'] == args.dump_sha256
                            and int(directory['raw']['count']) == args.dump_bytes,
                            'directory embedded source mismatch')
                    write(tag + '-independent-metadata.json', dict(info=info,
                          magic=head[:8].decode('ascii'), file_bytes=relocated.stat().st_size,
                          source_embedded_bytes=int.from_bytes(head[40:48], 'little'),
                          snapshots=[dict(object_count=snapshot['objects']['count'],
                                          edge_count=snapshot['edges']['count'],
                                          shallow_size=sum(int(row['shallow_size']) for row in snapshot['histogram']),
                                          warnings=snapshot['metadata']['warnings'],
                                          size_accuracy='estimated compressed-oops layout; parser assumptions')
                                     for snapshot in directory['snapshots']]))
                else:
                    report, measured, log = mat_run(tag + '-workflow', 'histogram org.h2.*', location, baseline)
                    require('Calculating Dominator Tree' in log, 'MAT fresh dominator evidence missing')
                    counts = {}
                    for line in report.splitlines():
                        cols = [part.strip() for part in line.split('|')]
                        if len(cols) == 3 and cols[0].startswith('org.h2.') and not cols[0].endswith('[]'):
                            require(cols[0] not in counts, 'MAT loader collision')
                            counts[cols[0]] = int(cols[1].replace(',', '').replace(' ', ''))
                    totals = re.findall(r'Total:\s*([\d,]+)\s+entr(?:y|ies)', report)
                    require(bool(totals) and int(totals[-1].replace(',', '')) < 1000000, 'MAT histogram missing total or output cap reached')
                    report, qt, log = mat_run(tag + '-longmax', 'oql "' + QUERY + '"', location, baseline)
                    require('Reopening parsed heap dump' in log, 'MAT query reparsed')
                    values, qm, workflow = mat_rows(report), [qt], [measured]
                require(bool(counts) and bool(values) and all(v == int(MAX) for _, v in values), 'empty/malformed H2 results')
                item = dict(pair=pair, engine=engine, workflow_commands=workflow, query_commands=qm,
                            counts=counts, longmax=values,
                            artifacts={str(p.relative_to(location)): p.stat().st_size for p in location.rglob('*') if p.is_file()})
                samples.append(item)
                current[engine] = item
                write('samples.json', samples)
                print(f'{tag}: workflow + adjacent query + reopen PASS', flush=True)
            require(current['native']['counts'] == current['mat']['counts'], 'H2 class map mismatch')
            require(current['native']['longmax'] == current['mat']['longmax'], 'exact address/value multiset mismatch')
            write(f'pair{pair}-gate.json', dict(pass_gate=True, pair=pair, classes=len(current['native']['counts']), longmax=current['native']['longmax']))
            print(f'pair {pair}: PASS; next pair permitted', flush=True)
        require(sha(source) == args.dump_sha256 and sha(binary) == args.native_sha256, 'final identity changed')
        write('status.json', dict(status='three-pair-basic-pass', optional_payload_graph='not verified'))
    except BaseException as error:
        write('status.json', dict(status='failed-preserved', error=str(error)))
        raise


if __name__ == '__main__':
    main()
