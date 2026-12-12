#!/usr/bin/env python3
"""Run ONLY 50k/250k H2 pilots sequentially; never launch the proposed full dump."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import struct
import subprocess
import time
import urllib.request

JAR_URL = 'https://repo.maven.apache.org/maven2/com/h2database/h2/2.3.232/h2-2.3.232.jar'
JAR_SHA = '8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3'
GIB = 1024**3
FLAGS = ['-Xms512m', '-Xmx20g', '-XX:+UseG1GC', '-XX:+UseCompressedOops',
         '-XX:+UseCompressedClassPointers', '-XX:+CompactStrings', '-XX:-UseStringDeduplication']


def digest(path):
    value = hashlib.sha256()
    with path.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            value.update(block)
    return value.hexdigest()


def memory():
    values = {}
    for line in Path('/proc/meminfo').read_text().splitlines():
        key, value = line.split(':', 1)
        values[key] = int(value.split()[0]) * 1024
    return {'available_bytes': values['MemAvailable'],
            'swap_used_bytes': values['SwapTotal'] - values['SwapFree']}


def guard(root):
    free = shutil.disk_usage(root).free
    mem = memory()
    if free < 80 * GIB:
        raise RuntimeError('disk guard: require >=80 GiB free')
    if mem['available_bytes'] < 26 * GIB:
        raise RuntimeError('RAM guard: require >=26 GiB MemAvailable before generation')
    return {'disk_free_bytes': free, **mem}


def java_memory(wrapper_pid):
    try:
        children = Path(f'/proc/{wrapper_pid}/task/{wrapper_pid}/children').read_text().split()
        for pid in children:
            status = Path(f'/proc/{pid}/status').read_text()
            if status.splitlines()[0].split()[-1] != 'java':
                continue
            values = {'pid': int(pid)}
            for line in status.splitlines():
                if line.startswith(('VmRSS:', 'VmHWM:')):
                    key, n, _ = line.split()
                    values[key[:-1] + '_bytes'] = int(n) * 1024
            return values
    except FileNotFoundError:
        pass
    return {}


def stop(process):
    if process.poll() is not None:
        return
    os.killpg(process.pid, signal.SIGTERM)
    try:
        process.wait(timeout=8)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()


def jar(root):
    path = root / 'h2-2.3.232.jar'
    if not path.exists():
        part = path.with_suffix('.jar.partial')
        request = urllib.request.Request(JAR_URL, headers={'User-Agent': 'heapdump-controlled-H2-pilot'})
        total = 0
        with urllib.request.urlopen(request, timeout=30) as response, part.open('xb') as output:
            while block := response.read(64 * 1024):
                total += len(block)
                if total > 5 * 1024 * 1024:
                    raise RuntimeError('H2 jar download exceeds 5 MiB guard')
                output.write(block)
        if digest(part) != JAR_SHA:
            raise RuntimeError('H2 jar SHA-256 mismatch; partial preserved')
        part.rename(path)
    if digest(path) != JAR_SHA:
        raise RuntimeError('cached H2 jar SHA-256 mismatch')
    return path


def capture(root, classes, dependency, rows, deadline, directory_name=None):
    resources = guard(root)
    out = root / (directory_name or f'pilot-{rows}')
    out.mkdir()  # Refuse reusing or overwriting an existing pilot.
    argv = ['java', *FLAGS, f'-Xlog:gc*:file={out}/gc.log:time,uptime,level,tags',
            '-cp', os.pathsep.join([str(classes), str(dependency)]),
            'H2LargeLoad', str(rows), str(out)]
    command = ['/usr/bin/time', '-v', '-o', str(out / 'workload.time.txt'), *argv]
    result = {'rows': rows, 'command': command, 'resources_before': resources,
              'generator_source_sha256': digest(Path(__file__).with_name('H2LargeLoad.java')),
              'h2_jar_url': JAR_URL, 'h2_jar_sha256': JAR_SHA, 'h2_jar_bytes': dependency.stat().st_size}
    started = time.monotonic()
    with (out / 'stdout.json').open('w') as stdout, (out / 'stderr.log').open('w') as stderr, (out / 'memory.csv').open('w') as csv_file:
        writer = csv.DictWriter(csv_file, fieldnames=['elapsed_seconds', 'available_bytes', 'swap_used_bytes', 'pid', 'VmRSS_bytes', 'VmHWM_bytes'])
        writer.writeheader()
        process = subprocess.Popen(command, stdout=stdout, stderr=stderr, start_new_session=True)
        try:
            while process.poll() is None:
                mem = memory()
                proc = java_memory(process.pid)
                writer.writerow({'elapsed_seconds': round(time.monotonic() - started, 3), **mem, **proc})
                csv_file.flush()
                if time.monotonic() > deadline:
                    raise RuntimeError('combined pilots deadline reached')
                if mem['available_bytes'] < 6 * GIB or proc.get('VmRSS_bytes', 0) > 26 * GIB:
                    raise RuntimeError('running RAM guard reached')
                if mem['swap_used_bytes'] > resources['swap_used_bytes'] + 2 * GIB:
                    raise RuntimeError('swap growth >2 GiB guard reached')
                if shutil.disk_usage(root).free < 80 * GIB:
                    raise RuntimeError('running disk guard reached')
                time.sleep(0.5)
            result['exit_code'] = process.returncode
            if process.returncode != 0:
                raise RuntimeError(f'Java generator failed: exit {process.returncode}')
        except BaseException as error:
            stop(process)
            result['failure'] = str(error)
            result['wall_seconds'] = time.monotonic() - started
            (out / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
            raise
    capture_json = json.loads((out / 'capture.json').read_text())
    oracle = capture_json['sql_oracle']
    nulls = (rows + 63) // 64
    expected_characters = (rows - nulls) * 4096
    if oracle['row_count'] != rows or oracle['null_payload_rows'] != nulls or oracle['payload_ascii_characters'] != expected_characters:
        raise RuntimeError('manifest SQL oracle mismatch')
    if oracle['min_amount'] != '-9223372036854775808' or oracle['max_amount'] != '9223372036854775807':
        raise RuntimeError('manifest exact extrema mismatch')
    if int(oracle['sum_amount']) != rows * (rows - 1) // 2 - 2:
        raise RuntimeError('manifest exact amount sum mismatch')
    dump = out / 'heap.hprof'
    with dump.open('rb') as source:
        prefix = source.read(64)
    end = prefix.index(b'\0')
    if prefix[:end] != b'JAVA PROFILE 1.0.2' or struct.unpack_from('>I', prefix, end + 1)[0] not in (4, 8):
        raise RuntimeError('uncompressed HPROF header mismatch')
    if dump.stat().st_size < expected_characters:
        raise RuntimeError('dump smaller than committed unique ASCII payload; refuse lost-data workload')
    result.update({'wall_seconds': time.monotonic() - started, 'capture': capture_json,
                   'dump_bytes': dump.stat().st_size, 'dump_sha256': digest(dump),
                   'hprof_header_hex': prefix[:32].hex(), 'resources_after': memory(),
                   'gate': 'SQL exact counts/extrema/sum + HPROF prefix/size + SHA; no MAT/native analysis yet'})
    (out / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
    hashes = {p.name: digest(p) for p in out.iterdir() if p.is_file()}
    (out / 'sha256.json').write_text(json.dumps(hashes, indent=2) + '\n')
    print(json.dumps({'rows': rows, 'dump_bytes': result['dump_bytes'], 'sha256': result['dump_sha256'], 'sql_oracle': oracle}), flush=True)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, required=True)
    args = parser.parse_args()
    root = args.root.resolve()
    root.mkdir(parents=True, exist_ok=True)
    initial = guard(root)
    started = time.monotonic()
    deadline = started + 900
    dependency = jar(root)
    classes = root / 'classes'
    classes.mkdir(exist_ok=True)
    source = Path(__file__).with_name('H2LargeLoad.java')
    subprocess.run(['javac', '--release', '17', '-d', str(classes), str(source)], check=True, timeout=60)
    subprocess.run(['java', '-cp', str(classes), 'H2LargeLoad', '--self-test'], check=True, timeout=30)
    version = subprocess.run(['java', '-version'], capture_output=True, text=True, check=True).stderr
    results = [capture(root, classes, dependency, n, deadline) for n in (50_000, 250_000)]
    first, second = results
    per_row = (second['dump_bytes'] - first['dump_bytes']) / 200_000
    if per_row <= 0:
        raise RuntimeError('non-positive pilot size slope')
    intercept = first['dump_bytes'] - per_row * 50_000
    proposed = max(10_000, int((10_000_000_000 - intercept) / per_row) // 10_000 * 10_000)
    heap_first = first['capture']['after_dump_memory']['heap_used_bytes']
    heap_second = second['capture']['after_dump_memory']['heap_used_bytes']
    heap_per_row = (heap_second - heap_first) / 200_000
    heap_projected = heap_first + (proposed - 50_000) * heap_per_row
    report = {'label': 'controlled H2 database workload with generated data, not production dump',
              'java_version': version, 'resources_before': initial, 'pilot_rows': [50_000, 250_000],
              'pilot_dump_bytes': [first['dump_bytes'], second['dump_bytes']],
              'size_fit_bytes_per_row': per_row, 'size_fit_intercept_bytes': intercept,
              'proposed_full_rows': proposed, 'proposed_payload_chars': 4096,
              'target_decimal_bytes': 10_000_000_000, 'estimated_full_dump_bytes': intercept + proposed * per_row,
              'post_live_dump_heap_slope_bytes_per_row': heap_per_row,
              'estimated_full_post_gc_heap_bytes': heap_projected,
              'full_generation_started': False, 'full_generation_requires_root_approval': True,
              'limitations': 'Two-point empirical extrapolation only. GC/page/index/HPROF overhead is not guaranteed linear; full phase must repeat all gates and resource guards.',
              'combined_wall_seconds': time.monotonic() - started}
    (root / 'pilot-summary.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps(report, indent=2), flush=True)


if __name__ == '__main__':
    main()
