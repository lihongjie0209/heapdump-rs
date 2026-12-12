#!/usr/bin/env python3
from common import *
q=json.loads((E/'query-performance.json').read_text());oid=q['large']['object_id'];samples=[]
for i in range(5):
    samples.append(b.measured([BIN,'--format','json','path',WORK/'large/rust/fixture.duckdb','--id',oid,'--max-visited','2000000'],E/f'large-rust-path-raised-{i}',300,env))
b.write_json(E/'raised-path-summary.json',dict(summary=b.summary(samples),samples=samples))
