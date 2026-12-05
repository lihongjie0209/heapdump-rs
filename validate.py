#!/usr/bin/env python3
"""Small semantic fixture: independent removal oracle, persistence and rollback."""
import csv
import json
from pathlib import Path
import tempfile

from bench import ROOT, Engine, ingest, write_json


def reachable(edges, roots, removed=None):
    seen = set(roots) - {removed}
    stack = list(seen)
    while stack:
        src = stack.pop()
        for s, d, _, strength in edges:
            if s == src and strength == 0 and d != removed and d not in seen:
                seen.add(d)
                stack.append(d)
    return seen


def main():
    # Two distinct roots, duplicated root reason, diamond, cycle, weak-only
    # component, array duplicate slots and a disconnected self-loop.
    edges = [(0,1,0,0),(0,2,1,0),(1,3,0,0),(2,3,0,0),(10,3,0,0),
             (1,4,1,0),(4,5,0,0),(5,4,0,0),(0,6,2,1),(6,7,0,0),
             (0,8,3,0),(8,9,0,0),(8,9,1,0),(11,11,0,0)]
    roots = {0,10}
    sizes = {i: (i+1)*8 for i in range(12)}
    base = reachable(edges, roots)
    lost = {d: base-reachable(edges,roots,d) for d in base}
    dom = {v: {d for d in base if v in lost[d]} for v in base}
    analysis = []
    for v in sorted(base):
        strict = dom[v]-{v}
        idom = max(strict,key=lambda d:len(dom[d])) if strict else -1
        analysis.append([v,idom,sum(sizes[x] for x in lost[v])])
    assert dict((v,ret) for v,_,ret in analysis)[1] == sizes[1]+sizes[4]+sizes[5]
    assert dict((v,ret) for v,_,ret in analysis)[3] == sizes[3]
    assert base == {0,1,2,3,4,5,8,9,10}
    report = {}
    (ROOT/'data').mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='semantic-',dir=ROOT/'data') as tmp:
        p = Path(tmp)
        files = {
            'classes': (['id','name','loader_id','super_id'], [[0,'example.Node',0,-1]]),
            'objects': (['id','address','class_id','shallow_size','hprof_offset','kind','array_length','text_value'],
                [[i,2**64-1-i,0,sizes[i],2**40+i*100,'object_array' if i==8 else 'instance',
                  2 if i==8 else -1, '中文,"字段"\n🦀' if i==1 else 'value'] for i in range(12)]),
            'refs': (['src','dst','slot','strength'], edges),
            'roots': (['id','object_id','root_kind'], [[0,0,'system_class'],[1,0,'jni_global'],[2,10,'thread']]),
            'analysis': (['id','idom','retained_size'], analysis),
        }
        for file,(header,rows) in files.items():
            with (p/f'{file}.csv').open('w',newline='') as f:
                w=csv.writer(f)
                w.writerow(header)
                w.writerows(rows)
        for engine in ['duckdb','ladybug']:
            dest=p/engine
            dest.mkdir()
            e=Engine(engine,dest)
            ingest(e,p)
            actual=e.query(e.choose('SELECT src,dst,slot,strength FROM Refs',
                'MATCH (s:Object)-[r:Ref]->(d:Object) RETURN s.id,d.id,r.slot,r.strength'))
            assert sorted(map(tuple,actual)) == sorted(edges)
            actual_roots=e.query(e.choose('SELECT object_id FROM Roots',
                'MATCH (r:Root) RETURN r.object_id'))
            assert sorted(r[0] for r in actual_roots)==[0,0,10]
            # Compute from DB output and compare against independent input oracle.
            actual_base=reachable(actual,{r[0] for r in actual_roots})
            assert actual_base==base
            native=e.query(e.choose('''WITH RECURSIVE reachable(id) AS (
                SELECT object_id FROM Roots UNION SELECT r.dst FROM reachable x
                JOIN Refs r ON r.src=x.id WHERE r.strength=0) SELECT id FROM reachable''',
                '''MATCH (root:Root),(s:Object) WHERE root.object_id=s.id
                WITH DISTINCT s MATCH (s)-[:Ref* SHORTEST 1..12 (e,n | WHERE e.strength=0)]->(d:Object)
                RETURN DISTINCT d.id'''))
            assert {r[0] for r in native}|roots==base
            for v,_,ret in analysis:
                assert sum(sizes[x] for x in actual_base-reachable(actual,roots,v))==ret
            e.query(e.choose('CREATE TABLE Analysis(id BIGINT PRIMARY KEY,idom BIGINT,retained_size BIGINT)',
                'CREATE NODE TABLE Analysis(id INT64 PRIMARY KEY,idom INT64,retained_size INT64)'))
            e.query(e.choose(f"COPY Analysis FROM '{p/'analysis.csv'}' (HEADER)",
                f"COPY Analysis FROM '{p/'analysis.csv'}' (HEADER=true)"))
            e.query('BEGIN TRANSACTION')
            e.query(e.choose('UPDATE Objects SET shallow_size=999 WHERE id=1',
                'MATCH (o:Object) WHERE o.id=1 SET o.shallow_size=999'))
            e.query('ROLLBACK')
            e.query('CHECKPOINT')
            e.close()
            e=Engine(engine,dest,readonly=True)
            rows=e.query(e.choose('SELECT * FROM Analysis ORDER BY id',
                'MATCH (a:Analysis) RETURN a.id,a.idom,a.retained_size ORDER BY a.id'))
            assert rows==analysis
            row=e.query(e.choose('SELECT address,shallow_size,text_value FROM Objects WHERE id=1',
                'MATCH (o:Object) WHERE o.id=1 RETURN o.address,o.shallow_size,o.text_value'))
            assert row==[[2**64-2,16,'中文,"字段"\n🦀']]
            top=e.query(e.choose('SELECT id,retained_size FROM Analysis ORDER BY retained_size DESC,id LIMIT 3',
                'MATCH (a:Analysis) RETURN a.id,a.retained_size ORDER BY a.retained_size DESC,a.id LIMIT 3'))
            assert top==sorted([[v,r] for v,_,r in analysis],key=lambda x:(-x[1],x[0]))[:3]
            e.close()
            report[engine]={'status':'pass','objects':12,'edges':len(edges),
                'checks':['unsigned 64-bit addresses','UTF-8, quotes, newline round trip',
                  'duplicate references with distinct slots','duplicate GC root reasons','multiple roots',
                  'strong/weak filtering','cycles and unreachable objects',
                  'shared subgraphs retained-size removal oracle','computed dominators and retained-size persistence',
                  'transaction rollback','close and read-only reopen'],
                'analysis_rows':analysis,'top_retained':top}
    write_json(ROOT/'results'/'semantic-validation.json',report)
    print(json.dumps(report,ensure_ascii=False,indent=2))


if __name__=='__main__':
    main()
