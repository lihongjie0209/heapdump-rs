#!/usr/bin/env python3
"""Storage-only heap graph experiment. No HPROF parser; no custom storage engine."""
import argparse
import collections
import csv
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import platform
import random
import resource
import shutil
import statistics
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parent
THREADS = 4
MEMORY = 1024**3


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')


def generate(n):
    """Deterministic mixed graph; expected answers computed without either DB."""
    p = ROOT / 'data' / str(n)
    p.mkdir(parents=True, exist_ok=True)
    main = n * 85 // 100
    chain_len = min(128, n // 20)
    chain_end = main + chain_len - 1
    dead = main + chain_len
    rng = random.Random(20261206)
    adj = [[] for _ in range(n)]
    rev = [[] for _ in range(n)]
    hist = collections.defaultdict(lambda: [0, 0])
    objects = []
    strings = ['普通对象', 'hello,"heap"', 'line1\nline2', 'emoji 🦀', '']
    with (p / 'classes.csv').open('w', newline='') as f:
        w = csv.writer(f)
        w.writerow(['id', 'name', 'loader_id', 'super_id'])
        for i in range(64):
            w.writerow([i, f'example.Class{i}', i % 3, -1 if i == 0 else 0])
    with (p / 'objects.csv').open('w', newline='') as f:
        w = csv.writer(f)
        w.writerow(['id', 'address', 'class_id', 'shallow_size', 'hprof_offset', 'kind', 'array_length', 'text_value'])
        for i in range(n):
            size = 80016 if i == 1 else 24 + (i % 8) * 8
            row = [i, 2**63 + i * 16, i % 64, size, 2**32 + i * 80,
                   'object_array' if i == 1 else 'instance', min(10000, main - 3) if i == 1 else -1,
                   strings[(i // 10) % 5] if i % 10 == 0 else '']
            w.writerow(row)
            objects.append(row)
            hist[i % 64][0] += 1
            hist[i % 64][1] += size
    edge_count = 0
    edge_sum = 0
    with (p / 'refs.csv').open('w', newline='') as f:
        w = csv.writer(f)
        w.writerow(['src', 'dst', 'slot', 'strength'])

        def edge(src, dst, slot, strength=0):
            nonlocal edge_count, edge_sum
            w.writerow([src, dst, slot, strength])
            adj[src].append((dst, slot, strength))
            rev[dst].append((src, slot, strength))
            edge_count += 1
            edge_sum += src * 31 + dst * 17 + slot * 7 + strength

        # Rooted binary backbone, shared objects, random cycles and weak links.
        for i in range(1, main):
            edge((i - 1) // 2, i, i % 2)
            edge(i, rng.randrange(main), 2)
            if i % 4 == 0:
                edge(i, 2, 3)
            if i % 20 == 0:
                edge(i, rng.randrange(main), 4, 1)
        # Array elements retain distinct slots, including duplicate targets.
        for j in range(min(10000, main - 3)):
            edge(1, 3 + j, 100 + j)
        edge(0, 2, 90)
        edge(0, 2, 91)
        edge(2, 2, 92)
        # Root -> long chain; weak shortcut must NOT shorten the strong path.
        edge(0, main, 10)
        for i in range(main, chain_end):
            edge(i, i + 1, 0)
        edge(0, chain_end, 11, 1)
        # Disconnected cyclic garbage, only weakly connected to a root.
        for i in range(dead, n):
            edge(i, dead + (i - dead + 1) % (n - dead), 0)
        edge(0, dead, 12, 1)
    roots = [(0, 0, 'system_class'), (1, 0, 'jni_global')]
    with (p / 'roots.csv').open('w', newline='') as f:
        w = csv.writer(f)
        w.writerow(['id', 'object_id', 'root_kind'])
        w.writerows(roots)
    probes = [0, 1, 2, main // 2, main - 1, main, chain_end, dead, n - 1]
    expected = {
        'n': n, 'edges': edge_count, 'edge_checksum': edge_sum,
        'histogram': sorted([[k, *v] for k, v in hist.items()]),
        'probes': probes, 'chain_start': main, 'chain_end': chain_end,
        'chain_distance': chain_len, 'unreachable': n - dead,
        'reachable': dead, 'root_records': 2,
        'objects': {str(i): objects[i] for i in probes},
        'outgoing': {str(i): sorted([list(x) for x in adj[i]]) for i in probes},
        'incoming': {str(i): sorted([list(x) for x in rev[i]]) for i in probes},
    }
    # Bounded forward reachability, unique vertices rather than walk counts.
    seen = {0}
    frontier = {0}
    for _ in range(4):
        frontier = {d for s in frontier for d, _, strength in adj[s] if strength == 0} - seen
        seen.update(frontier)
    expected['reach4'] = len(seen - {0})
    expected['class7'] = [r[0] for r in objects if r[2] == 7][:100]
    expected['input_bytes'] = sum(f.stat().st_size for f in p.glob('*.csv'))
    write_json(p / 'expected.json', expected)
    print(f'generated n={n}, edges={edge_count}', flush=True)


class Engine:
    def __init__(self, name, directory, readonly=False):
        self.name = name
        self.p = directory
        self.path = directory / ('heap.duckdb' if name == 'duckdb' else 'heap.lbug')
        if name == 'duckdb':
            import duckdb
            self.db = duckdb.connect(str(self.path), read_only=readonly)
            self.db.execute(f"SET threads={THREADS}")
            self.db.execute("SET memory_limit='1GB'")
            self.conn = self.db
        else:
            import real_ladybug as lb
            self.db = lb.Database(str(self.path), buffer_pool_size=MEMORY,
                                  max_num_threads=THREADS, read_only=readonly)
            self.conn = lb.Connection(self.db)
            self.conn.set_query_timeout(20000)
            self.conn.execute('CALL var_length_extend_max_depth=256')

    def query(self, query):
        if self.name == 'duckdb':
            timer = threading.Timer(20, self.db.interrupt)
            timer.start()
            try:
                return [list(r) for r in self.conn.execute(query).fetchall()]
            finally:
                timer.cancel()
        return [list(r) for r in self.conn.execute(query).get_all()]

    def close(self):
        if self.name != 'duckdb':
            self.conn.close()
        self.db.close()

    def choose(self, sql, cypher):
        return sql if self.name == 'duckdb' else cypher

    def neighbors(self, ids, reverse=False):
        ids = ','.join(map(str, ids))
        return self.query(self.choose(
            f'SELECT src,dst FROM Refs WHERE {"dst" if reverse else "src"} IN ({ids}) AND strength=0',
            f'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE {"d" if reverse else "s"}.id IN [{ids}] AND r.strength=0 RETURN s.id,d.id'))


def ingest(e, source):
    if e.name == 'duckdb':
        ddl = [
            'CREATE TABLE Classes(id BIGINT PRIMARY KEY,name VARCHAR,loader_id BIGINT,super_id BIGINT)',
            'CREATE TABLE Objects(id BIGINT PRIMARY KEY,address UBIGINT,class_id BIGINT,shallow_size BIGINT,hprof_offset UBIGINT,kind VARCHAR,array_length BIGINT,text_value VARCHAR)',
            'CREATE TABLE Refs(src BIGINT,dst BIGINT,slot BIGINT,strength BIGINT)',
            'CREATE TABLE Roots(id BIGINT PRIMARY KEY,object_id BIGINT,root_kind VARCHAR)',
        ]
        tables = ['Classes', 'Objects', 'Refs', 'Roots']
    else:
        ddl = [
            'CREATE NODE TABLE Class(id INT64 PRIMARY KEY,name STRING,loader_id INT64,super_id INT64)',
            'CREATE NODE TABLE Object(id INT64 PRIMARY KEY,address UINT64,class_id INT64,shallow_size INT64,hprof_offset UINT64,kind STRING,array_length INT64,text_value STRING)',
            'CREATE REL TABLE Ref(FROM Object TO Object,slot INT64,strength INT64)',
            'CREATE NODE TABLE Root(id INT64 PRIMARY KEY,object_id INT64,root_kind STRING)',
        ]
        tables = ['Class', 'Object', 'Ref', 'Root']
    for q in ddl:
        e.query(q)
    for table, file in zip(tables, ['classes', 'objects', 'refs', 'roots']):
        path = source / f'{file}.csv'
        # Ladybug's parallel CSV reader rejects quoted newline fields.
        # Give both engines the same single-reader policy for object strings.
        sql_options = ", PARALLEL false" if file == 'objects' else ''
        graph_options = ", PARALLEL=false" if file == 'objects' else ''
        e.query(e.choose(
            f"COPY {table} FROM '{path}' (HEADER, DELIMITER ','{sql_options})",
            f"COPY {table} FROM '{path}' (HEADER=true{graph_options})"))
    if e.name == 'duckdb':
        for q in ['CREATE INDEX refs_src ON Refs(src)', 'CREATE INDEX refs_dst ON Refs(dst)',
                  'CREATE INDEX objects_class ON Objects(class_id)', 'ANALYZE', 'CHECKPOINT']:
            e.query(q)
    else:
        e.query('CHECKPOINT')


def measure(fn, repetitions=5):
    samples = []
    value = None
    for _ in range(repetitions):
        t = time.perf_counter()
        value = fn()
        samples.append((time.perf_counter() - t) * 1000)
    return {'first_ms': samples[0], 'warm_median_ms': statistics.median(samples[1:] or samples),
            'samples_ms': samples}, value


def run_queries(e, expected, output):
    results = {}
    def test(name, fn, check, reps=5):
        try:
            timing, value = measure(fn, reps)
            check(value)
            results[name] = {'status': 'pass', **timing}
        except Exception as exc:
            timed_out = isinstance(exc, TimeoutError) or 'interrupt' in str(exc).lower()
            results[name] = {'status': 'timeout' if timed_out else 'fail', 'error': str(exc)}
        write_json(output, results)
        print(e.name, expected['n'], name, results[name], flush=True)

    def equal(actual, wanted):
        assert actual == wanted, f'actual={str(actual)[:500]} expected={str(wanted)[:500]}'

    test('counts', lambda: e.query(e.choose(
        'SELECT (SELECT count(*) FROM Objects),(SELECT count(*) FROM Refs),(SELECT count(*) FROM Roots)',
        'MATCH (o:Object) WITH count(o) AS n MATCH ()-[r:Ref]->() WITH n,count(r) AS m MATCH (root:Root) RETURN n,m,count(root)')),
        lambda r: equal(r, [[expected['n'], expected['edges'], 2]]))
    test('histogram', lambda: e.query(e.choose(
        'SELECT class_id,count(*),sum(shallow_size) FROM Objects GROUP BY class_id ORDER BY class_id',
        'MATCH (o:Object) RETURN o.class_id,count(*),sum(o.shallow_size) ORDER BY o.class_id')),
        lambda r: equal(r, expected['histogram']))
    test('histogram_class_join', lambda: e.query(e.choose(
        'SELECT c.id,c.name,count(*),sum(o.shallow_size) FROM Objects o JOIN Classes c ON o.class_id=c.id GROUP BY c.id,c.name ORDER BY c.id',
        'MATCH (o:Object),(c:Class) WHERE o.class_id=c.id RETURN c.id,c.name,count(*),sum(o.shallow_size) ORDER BY c.id')),
        lambda r: equal(r, [[k,f'example.Class{k}',count,size] for k,count,size in expected['histogram']]))

    def lookup():
        return [e.query(e.choose(f'SELECT * FROM Objects WHERE id={i}',
            f'MATCH (o:Object) WHERE o.id={i} RETURN o.id,o.address,o.class_id,o.shallow_size,o.hprof_offset,o.kind,o.array_length,o.text_value'))[0] for i in expected['probes']]
    def check_lookup(rows):
        wanted = [expected['objects'][str(i)] for i in expected['probes']]
        # CSV readers represent empty string as NULL differently; canonicalize only text.
        for r in rows:
            r[-1] = r[-1] or ''
        equal(rows, wanted)
    test('object_lookup_9', lookup, check_lookup)
    test('class_page', lambda: e.query(e.choose(
        'SELECT id FROM Objects WHERE class_id=7 ORDER BY id LIMIT 100',
        'MATCH (o:Object) WHERE o.class_id=7 RETURN o.id ORDER BY o.id LIMIT 100')),
        lambda r: equal(r, [[i] for i in expected['class7']]))
    for reverse in [False, True]:
        def adjacency(reverse=reverse):
            rows = {}
            for i in expected['probes']:
                rows[str(i)] = sorted(e.query(e.choose(
                    f'SELECT {"src" if reverse else "dst"},slot,strength FROM Refs WHERE {"dst" if reverse else "src"}={i}',
                    f'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE {"d" if reverse else "s"}.id={i} RETURN {"s" if reverse else "d"}.id,r.slot,r.strength')))
            return rows
        name = 'incoming' if reverse else 'outgoing'
        test(name + '_9', adjacency, lambda r, name=name: equal(r, expected[name]))
    test('incoming_hub_page100', lambda: e.query(e.choose(
        'SELECT src,slot,strength FROM Refs WHERE dst=2 ORDER BY src,slot,strength LIMIT 100',
        'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE d.id=2 RETURN s.id,r.slot,r.strength ORDER BY s.id,r.slot,r.strength LIMIT 100')),
        lambda r: equal(r,expected['incoming']['2'][:100]))
    test('array_page100', lambda: e.query(e.choose(
        'SELECT dst,slot,strength FROM Refs WHERE src=1 AND slot>=100 ORDER BY slot LIMIT 100',
        'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE s.id=1 AND r.slot>=100 RETURN d.id,r.slot,r.strength ORDER BY r.slot LIMIT 100')),
        lambda r: equal(r,sorted([r for r in expected['outgoing']['1'] if r[1]>=100],key=lambda r:r[1])[:100]))

    def bfs4():
        seen, frontier = {0}, {0}
        for _ in range(4):
            nxt = set()
            batch = sorted(frontier)
            for pos in range(0, len(batch), 2048):
                nxt.update(d for _, d in e.neighbors(batch[pos:pos+2048]))
            frontier = nxt - seen
            seen.update(frontier)
        return len(seen - {0})
    test('reach4_batched_bfs', bfs4, lambda n: equal(n, expected['reach4']), 3)

    # Use UNION(id,depth) to deduplicate same-level walks; NOT path enumeration.
    sql4 = '''WITH RECURSIVE reach(id,depth) AS (
        SELECT 0::BIGINT,0 UNION
        SELECT e.dst,r.depth+1 FROM reach r JOIN Refs e ON e.src=r.id
        WHERE e.strength=0 AND r.depth<4)
        SELECT count(DISTINCT id) FROM reach WHERE id<>0'''
    cypher4 = '''MATCH (s:Object)-[r:Ref* SHORTEST 1..4 (e,n | WHERE e.strength=0)]->(d:Object)
        WHERE s.id=0 AND d.id<>0 RETURN count(DISTINCT d.id)'''
    test('reach4_native', lambda: e.query(e.choose(sql4, cypher4)),
         lambda r: equal(r, [[expected['reach4']]]), 3)

    def root_path(target):
        # Reverse BFS with visited set; duplicate root reasons don't duplicate vertices.
        frontier = {target}
        parent = {target: None}
        started = time.perf_counter()
        for depth in range(expected['n']):
            if time.perf_counter()-started > 10:
                raise TimeoutError('application BFS exceeded 10s budget')
            if 0 in frontier:
                path = [0]
                while parent[path[-1]] is not None:
                    path.append(parent[path[-1]])
                return depth, path
            nxt = set()
            batch = sorted(frontier)
            for pos in range(0, len(batch), 2048):
                for src, dst in e.neighbors(batch[pos:pos+2048], reverse=True):
                    if src not in parent:
                        parent[src] = dst
                        nxt.add(src)
            frontier = nxt
            if not frontier:
                return None, []
        raise AssertionError('BFS did not terminate')
    def check_path(result):
        depth, path = result
        equal(depth, expected['chain_distance'])
        equal(path, [0] + list(range(expected['chain_start'], expected['chain_end'] + 1)))
    test('gc_root_chain_bfs', lambda: root_path(expected['chain_end']), check_path, 3)
    target = expected['chain_end']
    distance = expected['chain_distance']
    sqlpath = f'''WITH RECURSIVE p(id,path) AS (
        SELECT {target}::BIGINT,[{target}::BIGINT] UNION ALL
        SELECT e.src,list_prepend(e.src,p.path) FROM p JOIN Refs e ON e.dst=p.id
        WHERE e.strength=0 AND len(p.path)<={distance} AND NOT list_contains(p.path,e.src))
        SELECT path FROM p WHERE id=0 ORDER BY len(path) LIMIT 1'''
    cypherpath = f'''MATCH p=(s:Object)-[:Ref* SHORTEST 1..{distance} (e,n | WHERE e.strength=0)]->(d:Object)
        WHERE s.id=0 AND d.id={target} RETURN properties(nodes(p),'id')'''
    test('gc_root_chain_native', lambda: e.query(e.choose(sqlpath,cypherpath)),
         lambda r: equal(r, [[[0] + list(range(expected['chain_start'],target+1))]]), 3)
    test('gc_root_unreachable_bfs', lambda: root_path(expected['n'] - 1),
         lambda r: equal(r, (None, [])), 1)

    # Full root reachability must terminate on cycles and exclude weak-only garbage.
    sqlall = '''WITH RECURSIVE reachable(id) AS (
        SELECT DISTINCT object_id FROM Roots UNION
        SELECT e.dst FROM reachable r JOIN Refs e ON e.src=r.id WHERE e.strength=0)
        SELECT count(*) FROM reachable'''
    cypherall = ''
    # The self-loop makes root 0 reachable through a positive-length cycle as well.
    # Explicitly union root for matching zero-length semantics across engines.
    if e.name != 'duckdb':
        cypherall = f'''MATCH (s:Object)-[r:Ref* SHORTEST 1..{expected['chain_distance']} (e,n | WHERE e.strength=0)]->(d:Object)
            WHERE s.id=0 AND d.id<>0 RETURN count(DISTINCT d.id)+1'''
    test('all_strong_reachable_native', lambda: e.query(e.choose(sqlall, cypherall)),
         lambda r: equal(r, [[expected['reachable']]]), 1)

    plans = {}
    for name,query in {
        'outgoing': e.choose('SELECT dst,slot,strength FROM Refs WHERE src=1',
            'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE s.id=1 RETURN d.id,r.slot,r.strength'),
        'incoming': e.choose('SELECT src,slot,strength FROM Refs WHERE dst=2',
            'MATCH (s:Object)-[r:Ref]->(d:Object) WHERE d.id=2 RETURN s.id,r.slot,r.strength'),
        'reach4': e.choose(sql4,cypher4),
    }.items():
        try:
            response = e.conn.execute('EXPLAIN '+query)
            plans[name] = str(response.fetchall() if e.name=='duckdb' else response.get_all())
        except Exception as exc:
            plans[name] = str(exc)
    write_json(output.with_name(output.stem+'-plans.json'),plans)

    # Database-native streaming export; avoids per-edge host-language calls.
    export = e.p / 'edges-export.csv'
    def bulk_export():
        e.query(e.choose(f"COPY (SELECT src,dst,slot,strength FROM Refs) TO '{export}' (HEADER)",
            f"COPY (MATCH (s:Object)-[r:Ref]->(d:Object) RETURN s.id AS src,d.id AS dst,r.slot AS slot,r.strength AS strength) TO '{export}' (HEADER=true)"))
        return export.stat().st_size
    test('graph_export', bulk_export, lambda size: equal(size > 0, True), 1)
    if export.exists():
        t = time.perf_counter()
        count, checksum = 0, 0
        with export.open(newline='') as f:
            for row in csv.DictReader(f):
                s,d,slot,strength = (int(row[k]) for k in ['src','dst','slot','strength'])
                count += 1
                checksum += s*31 + d*17 + slot*7 + strength
        equal(count, expected['edges'])
        equal(checksum, expected['edge_checksum'])
        results['export_validation'] = {'status': 'pass', 'rows': count, 'checksum': checksum,
                                        'validation_s': time.perf_counter()-t}
        export.unlink()
    write_json(output, results)


def worker(args):
    p = ROOT / 'data' / str(args.n)
    dest = p / args.engine
    dest.mkdir(exist_ok=True)
    expected = json.loads((p / 'expected.json').read_text())
    output = ROOT / 'results' / f'{args.n}-{args.engine}-{args.phase}.json'
    start = time.perf_counter()
    e = Engine(args.engine, dest, readonly=args.phase == 'query')
    opened = time.perf_counter() - start
    if args.phase == 'import':
        t = time.perf_counter()
        ingest(e, p)
        elapsed = time.perf_counter()-t
        e.close()
        write_json(output, {'engine': args.engine, 'n': args.n, 'edges': expected['edges'],
            'open_s': opened, 'import_s': elapsed,
            'db_bytes': sum(f.stat().st_size for f in dest.rglob('*') if f.is_file()),
            'peak_rss_bytes': resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * 1024})
    else:
        run_queries(e, expected, output)
        e.close()
        summary = json.loads(output.read_text())
        summary['_process'] = {'open_s': opened, 'peak_rss_bytes': resource.getrusage(resource.RUSAGE_SELF).ru_maxrss*1024}
        write_json(output, summary)
        if any(v.get('status')=='fail' for v in summary.values()):
            raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--worker', action='store_true')
    parser.add_argument('--generate', action='store_true')
    parser.add_argument('--rebuild', action='store_true', help='replace only generated engine databases for selected sizes')
    parser.add_argument('--engine', choices=['duckdb','ladybug'])
    parser.add_argument('--phase', choices=['import','query'])
    parser.add_argument('--n', type=int)
    parser.add_argument('--sizes', type=int, nargs='+', default=[10000,100000,1000000])
    args = parser.parse_args()
    if args.generate:
        generate(args.n)
        return
    if args.worker:
        worker(args)
        return
    import psutil
    write_json(ROOT / 'results' / 'environment.json', {
        'timestamp': time.strftime('%Y-%m-%dT%H:%M:%S%z'), 'platform': platform.platform(),
        'python': sys.version, 'cpu_count': os.cpu_count(),
        'memory_total': psutil.virtual_memory().total, 'memory_available': psutil.virtual_memory().available,
        'threads': THREADS, 'engine_memory_setting_bytes': MEMORY,
        'versions': {p: importlib.metadata.version(p) for p in ['duckdb','real_ladybug','psutil']},
        'method': 'isolated processes, sequential engines, fresh-process reopen, OS cache not flushed, five repetitions except heavy queries',
    })
    runs = []
    failed = False
    for n in args.sizes:
        # Generate outside the controller: Linux child ru_maxrss may inherit the
        # parent's pre-exec high-water mark, distorting DB memory measurements.
        subprocess.run([sys.executable,__file__,'--generate','--n',str(n)],check=True)
        for engine in ['duckdb','ladybug']:
            if args.rebuild:
                dest = ROOT / 'data' / str(n) / engine
                if dest.exists():
                    shutil.rmtree(dest)
            for phase in ['import','query']:
                cmd = [sys.executable, __file__, '--worker', '--engine',engine,'--phase',phase,'--n',str(n)]
                log = ROOT / 'results' / f'{n}-{engine}-{phase}.log'
                with log.open('w') as f:
                    try:
                        proc = subprocess.run(cmd, stdout=f, stderr=subprocess.STDOUT, timeout=600)
                        print(n,engine,phase,'exit',proc.returncode,flush=True)
                        runs.append({'n':n,'engine':engine,'phase':phase,'exit_code':proc.returncode})
                        failed |= proc.returncode != 0
                    except subprocess.TimeoutExpired:
                        print(n,engine,phase,'TIMEOUT 600s',flush=True)
                        runs.append({'n':n,'engine':engine,'phase':phase,'timeout_s':600})
                        failed = True
                write_json(ROOT/'results'/'runs.json',runs)
    if failed:
        raise SystemExit(1)


if __name__ == '__main__':
    main()
