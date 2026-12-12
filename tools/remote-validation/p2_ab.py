#!/usr/bin/env python3
"""Prepared V2/P2 native A/B. Requires an active root-approved host-volume lease."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import struct
import subprocess
import time

from fresh_h2_large import GIB, QUERY, canonical, memory, require
from lease_receiver import ROOT as GUARD_ROOT, valid_lease

SOURCE_SHA = 'b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
SOURCE_BYTES = 9974245298
GRAPH = ('objects', 'edges', 'out_offsets', 'out_edges', 'in_offsets', 'in_edges', 'analysis')


class Guard:
    def __init__(self, window, disk_path, expected_threshold):
        self.window, self.disk_path = window, disk_path
        self.expected_threshold = expected_threshold
        self.swap = None
        self.stopped = False

    def check(self):
        require(not self.stopped, 'controller signal received')
        state = json.loads((GUARD_ROOT / self.window / 'state.json').read_text())
        require(valid_lease(state, self.window, expected_threshold=self.expected_threshold), 'missing/invalid/expired host-volume lease')
        mem = memory()
        used = mem['SwapTotal'] - mem['SwapFree']
        require(mem['MemAvailable'] >= 6 * GIB, 'runtime MemAvailable below6GiB')
        require(self.swap is None or used - self.swap <= GIB, 'swap growth above1GiB')
        return mem

    def preflight(self):
        mem = self.check()
        import shutil
        require(shutil.disk_usage(self.disk_path).free >= 120 * GIB, 'guest disk below120GiB')
        require(mem['MemAvailable'] >= 30 * GIB, 'startup MemAvailable below30GiB')
        self.swap = mem['SwapTotal'] - mem['SwapFree']


def digest_range(path, offset, length, check):
    result = hashlib.sha256()
    started = time.monotonic()
    with path.open('rb') as source:
        source.seek(offset)
        while length:
            check()
            require(time.monotonic() - started <= 900, '900s hash deadline')
            block = source.read(min(length, 1024 * 1024))
            require(bool(block), 'truncated section')
            result.update(block)
            length -= len(block)
    return result.hexdigest()


def directory(path, check):
    check()
    with path.open('rb') as source:
        head = source.read(64)
        require(len(head) == 64 and head[:8] in (b'RHEAP001', b'RHEAP002'), 'invalid native header')
        version = int.from_bytes(head[8:12], 'little')
        require(head[:8] == (b'RHEAP001' if version == 1 else b'RHEAP002') and version in (1, 2), 'magic/version mismatch')
        offset, length = struct.unpack_from('<QQ', head, 16)
        require(length <= 256 * 1024**2 and offset + length + 64 == path.stat().st_size, 'directory bounds')
        source.seek(offset)
        chunks = []
        left = length
        while left:
            check()
            block = source.read(min(left, 1024 * 1024))
            require(bool(block), 'truncated TOC')
            chunks.append(block)
            left -= len(block)
        raw = b''.join(chunks)
        footer = source.read(64)
    require(footer[:8] == b'RHEAPEND' and footer[16:32] == head[16:32]
            and hashlib.sha256(raw).digest() == footer[32:64], 'directory footer/digest')
    result = json.loads(raw)
    require(int(result['raw']['count']) == SOURCE_BYTES and result['raw']['width'] == 1
            and result['metadata']['source_sha256'] == SOURCE_SHA, 'embedded source identity')
    for section in [result['raw'], *(s[k] for s in result['snapshots'] for k in GRAPH)]:
        require(all(type(section[key]) is int and section[key] >= 0 for key in ['offset', 'count', 'width']), 'invalid section')
        require(64 <= section['offset'] <= offset and section['offset'] + section['count'] * section['width'] <= offset, 'section bounds')
    intervals = [(result['raw']['offset'], result['raw']['offset'] + result['raw']['count'])]
    for snapshot in result['snapshots']:
        for key in (*GRAPH, *(('class_objects',) if version == 2 else ())):
            section = snapshot[key]
            intervals.append((section['offset'], section['offset'] + section['count'] * section['width']))
    previous = 64
    for start, end in sorted(intervals):
        require(previous <= start <= end <= offset, 'overlapping/out-of-bounds section')
        previous = end
    return version, result


def fingerprint(path, check):
    version, toc = directory(path, check)
    result = {'header': toc['header'], 'raw': digest_range(path, toc['raw']['offset'], toc['raw']['count'], check), 'snapshots': []}
    require(result['raw'] == SOURCE_SHA, 'embedded raw content SHA mismatch')
    for snapshot in toc['snapshots']:
        check()
        entry = {key: snapshot[key] for key in ['metadata', 'analysis_warnings', 'histogram']}
        entry['sections'] = {}
        for key in GRAPH:
            section = snapshot[key]
            entry['sections'][key] = dict(count=section['count'], width=section['width'], sha256=digest_range(path, section['offset'], section['count'] * section['width'], check))
        result['snapshots'].append(entry)
    return result


def validate_class_index(path, toc, check):
    """Bounded V2 bucket directory + three member samples per bucket; not full index proof."""
    samples = []
    with path.open('rb') as source:
        for snap in toc['snapshots']:
            sec, objects = snap['class_objects'], snap['objects']
            require(sec['width'] == 4 and sec['count'] <= objects['count'], 'class index shape')
            require(sec['offset'] + sec['count'] * 4 <= path.stat().st_size - 64, 'class index bounds')
            end, previous = 0, -1
            for bucket in snap['class_buckets']:
                check()
                require(bucket['class_address'] > previous and bucket['offset'] == end and bucket['count'] > 0, 'bucket order/coverage')
                end += bucket['count']
                require(end <= sec['count'], 'bucket outside section')
                previous = bucket['class_address']
                ids = []
                for position in sorted({bucket['offset'], bucket['offset'] + bucket['count'] // 2, end - 1}):
                    check()
                    source.seek(sec['offset'] + position * 4)
                    dense = struct.unpack('<I', source.read(4))[0]
                    require(dense < objects['count'], 'class member ID outside objects')
                    source.seek(objects['offset'] + dense * objects['width'] + 8)
                    class_address = struct.unpack('<Q', source.read(8))[0]
                    require(class_address == bucket['class_address'], 'sample class membership mismatch')
                    ids.append(dense)
                samples.append(dict(class_address=previous, count=bucket['count'], sampled_dense_ids=ids))
            require(end == sec['count'], 'class index incomplete bucket coverage')
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ['baseline', 'candidate', 'dump', 'work-dir', 'evidence-dir']:
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--window', required=True)
    for name in ['baseline-sha256', 'candidate-sha256', 'baseline-source', 'candidate-source']:
        parser.add_argument('--' + name, required=True)
    parser.add_argument('--min-free-gib', type=int, choices=[80,160], required=True)
    parser.add_argument('--planned-write-gib', type=int, choices=[110])
    args = parser.parse_args()
    import re
    require(re.fullmatch(r'[a-z0-9][a-z0-9-]{0,95}', args.window), 'invalid window')
    for value in [args.baseline_sha256, args.candidate_sha256]:
        require(re.fullmatch(r'[0-9a-f]{64}', value), 'invalid root-approved binary SHA')
    require(args.min_free_gib != 80 or args.planned_write_gib == 110, '80GiB mode requires planned-write-gib110')
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence
            and work not in evidence.parents and evidence not in work.parents, 'fresh distinct directories required')
    source = args.dump.resolve(strict=True)
    guard = Guard(args.window, source.parent, args.min_free_gib * GIB)
    def stop(_sig, _frame):
        guard.stopped = True
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    guard.preflight()
    require({0,1}.issubset(os.sched_getaffinity(0)), 'CPU0,1 unavailable')
    binaries = {'a': args.baseline.resolve(strict=True), 'b': args.candidate.resolve(strict=True)}
    for arm, expected in [('a', args.baseline_sha256), ('b', args.candidate_sha256)]:
        require(digest_range(binaries[arm], 0, binaries[arm].stat().st_size, guard.check) == expected, 'binary pin mismatch')
    require(source.stat().st_size == SOURCE_BYTES and digest_range(source, 0, SOURCE_BYTES, guard.check) == SOURCE_SHA, 'canonical identity mismatch')
    guard.check(); work.mkdir(parents=True)
    guard.check(); evidence.mkdir(parents=True)
    env = {key: os.environ[key] for key in ['HOME', 'USER', 'LOGNAME', 'TMPDIR'] if key in os.environ}
    env.update(PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='', LC_ALL='C', LANG='C', TZ='UTC')
    commands, samples = [], []

    def write(name, data):
        guard.check()
        (evidence / name).write_text(json.dumps(data, indent=2) + '\n')

    def run(tag, argv, cwd):
        guard.check()
        prefix = evidence / tag
        command = ['/usr/bin/time', '-f', '{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}', '-o', str(prefix) + '.time.json', '/usr/bin/taskset', '-c', '0,1', *map(str, argv)]
        record = dict(tag=tag, argv=command, cwd=str(cwd), environment=env, monotonic_start=time.monotonic(), utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
        commands.append(record); write('commands.json', commands)
        guard.check()
        with open(str(prefix) + '.stdout.json', 'w') as stdout, open(str(prefix) + '.stderr.txt', 'w') as stderr, open(str(prefix) + '.memory.jsonl', 'w') as memlog:
            child = subprocess.Popen(command, cwd=cwd, env=env, stdout=stdout, stderr=stderr, start_new_session=True)
            try:
                while True:
                    mem = guard.check()
                    memlog.write(json.dumps(dict(monotonic=time.monotonic(), mem_available=mem['MemAvailable'], swap_used=mem['SwapTotal']-mem['SwapFree'])) + '\n'); memlog.flush()
                    require(time.monotonic() - record['monotonic_start'] <= 900, '900s command deadline')
                    if child.poll() is not None:
                        break
                    time.sleep(0.5)
            finally:
                try: os.killpg(child.pid, signal.SIGTERM)
                except ProcessLookupError: pass
                try: child.wait(timeout=5)
                except subprocess.TimeoutExpired: pass
                try: os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError: pass
                child.wait()
                record.update(exit_code=child.returncode, observed_wall_seconds=time.monotonic()-record['monotonic_start'])
        require(child.returncode == 0, 'command failed')
        guard.check()
        metrics = json.loads(Path(str(prefix) + '.time.json').read_text())
        record['metrics'] = metrics; write('commands.json', commands)
        result = json.loads(Path(str(prefix) + '.stdout.json').read_text())
        require(result.get('code') == 'OK', 'native response failure')
        return result['data'], metrics

    def native(arm, tag, arguments, cwd, catalog):
        return run(tag, [binaries[arm], '--catalog-dir', catalog, '--format', 'json', '--quiet', *arguments], cwd)

    def query(arm, tag, db, cwd, catalog):
        rows, metrics, offset = [], [], 0
        for page in range(100):
            guard.check()
            data, timing = native(arm, tag + f'-page{page}', ['query', db, '--oql', QUERY, '--limit', '1000', '--offset', str(offset)], cwd, catalog)
            rows.extend(data['items']); metrics.append(timing)
            if not data.get('truncated', False): return canonical(rows), metrics
            cursor = data.get('next_offset', data.get('next_cursor'))
            require(cursor is not None and int(cursor) > offset, 'query cursor stuck')
            offset = int(cursor)
        raise RuntimeError('projection output budget exceeded')

    write('identity.json', dict(window=args.window, baseline=str(binaries['a']), baseline_sha256=args.baseline_sha256, baseline_source=args.baseline_source, candidate=str(binaries['b']), candidate_sha256=args.candidate_sha256, candidate_source=args.candidate_source, min_free_gib=args.min_free_gib, planned_write_gib=args.planned_write_gib, source=str(source), source_sha256=SOURCE_SHA, source_bytes=SOURCE_BYTES, runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,guard.check),
          policy='AB/BA/AB; canonical hardlinked not copied; each immediate query then source-private unlink+DB move/reopen; no pooling prior copy-based samples',
          host_kernel=list(os.uname()), startup_meminfo=memory(), guest_statvfs=list(os.statvfs(work)), cpus=[0,1], cache='OS unspecified, startup hash activity outside timing; no query warmup; pair0 WHOLEFILE hashes only after BOTH timed queries',
          class_index_validation='wholefile byte equality includes complete class index; additional bounded bucket/sample validation'))
    try:
        for pair in range(3):
            paired = {}
            for arm in (['a','b'] if pair % 2 == 0 else ['b','a']):
                guard.preflight()
                location = work / f'{pair:02d}-{arm}'; guard.check(); location.mkdir()
                private = location / 'heap.hprof'; guard.check(); os.link(source, private)
                require(private.stat().st_ino == source.stat().st_ino and private.stat().st_dev == source.stat().st_dev, 'not canonical hardlink')
                db, catalog, tag = location / 'heap.native', location / 'catalog', f'{pair:02d}-{arm}'
                imported, im = native(arm, tag+'-import', ['import',private,'--output',db,'--name',tag], location,catalog)
                require(imported.get('reused') is False, 'import reused')
                values, qm = query(arm,tag+'-longmax',db,location,catalog)
                require(values and all(value == 9223372036854775807 for _,value in values), 'invalid MAX projection')
                # All validation/report work follows the adjacent timed query.
                hist, _ = native(arm,tag+'-histogram',['histogram',db,'--search','org.h2.','--limit','1000'],location,catalog)
                require(not hist.get('truncated',False), 'histogram incomplete')
                rows=[r for r in hist['items']if r['class_name'].startswith('org.h2.')and not r['class_name'].endswith('[]')]
                counts={r['class_name']:int(r['count'])for r in rows}
                require(counts and len(counts)==len(rows), 'H2 class-loader collision')
                guard.check(); private.unlink()
                independent=location/'independent';guard.check();independent.mkdir()
                moved=independent/db.name;guard.check();db.rename(moved)
                after,_=query(arm,tag+'-source-removed',moved,independent,independent/'empty-catalog')
                require(after==values and not private.exists(), 'source independent mismatch')
                info,_=native(arm,tag+'-info',['info',moved],independent,independent/'empty-catalog')
                require(info['source_sha256']==SOURCE_SHA and int(info['source_size'])==SOURCE_BYTES,'source metadata mismatch')
                version,toc=directory(moved,guard.check)
                require(version==2,'both arms must use native format2')
                metadata=[dict(objects=s['objects']['count'],edges=s['edges']['count'],shallow=sum(int(r['shallow_size'])for r in s['histogram']))for s in toc['snapshots']]
                item=dict(pair=pair,arm=arm,import_metrics=im,query_metrics=qm,longmax=values,counts=counts,metadata=metadata,database=str(moved),database_bytes=moved.stat().st_size,source_hardlink=True,source_removed_reopen=True)
                samples.append(item);paired[arm]=item;write('samples.json',samples)
                print(f'{tag}: fresh import + adjacent query + independent reopen PASS',flush=True)
            require(paired['a']['longmax']==paired['b']['longmax'] and paired['a']['counts']==paired['b']['counts'] and paired['a']['metadata']==paired['b']['metadata'],'pair functional mismatch')
            if pair==0:
                proof = {}
                for arm in ['a','b']:
                    guard.check()
                    path = Path(paired[arm]['database'])
                    proof[arm] = dict(bytes=path.stat().st_size,
                                      sha256=digest_range(path, 0, path.stat().st_size, guard.check))
                write('pair0-wholefile-proof.json', proof)
                require(proof['a'] == proof['b'], 'wholefile SHA mismatch including complete class index')
                _,toc=directory(Path(paired['b']['database']),guard.check)
                write('pair0-p2-class-index.json',validate_class_index(Path(paired['b']['database']),toc,guard.check))
            write(f'pair{pair}-gate.json',dict(pass_gate=True,wholefile_proof=pair==0))
            print(f'pair{pair}: gate PASS',flush=True)
        write('status.json',dict(status='three-pair-pass',scope='native V2/P2 hardlink protocol only; no pooling prior V1/V2 or MAT samples'))
    except BaseException as error:
        # Local controller logs remain authoritative if remote state/disk is unusable.
        try:
            guard.check()
            (evidence/'failure.json').write_text(json.dumps(dict(status='failed-preserved',error=str(error)),indent=2)+'\n')
        except Exception:
            pass
        raise


if __name__=='__main__': main()
