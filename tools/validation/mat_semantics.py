#!/usr/bin/env python3
from common import *
d=WORK/'small'
queries={
'regex_substring':"SELECT n.number FROM DumpFixture$Node n WHERE n.@clazz.name LIKE \"Node\"",
'regex_full':"SELECT n.number FROM DumpFixture$Node n WHERE n.@clazz.name LIKE \"DumpFixture.*\"",
'long_max':"SELECT n.number FROM DumpFixture$Node n WHERE n.number = 9223372036854775807L",
'null':"SELECT n.number FROM DumpFixture$Node n WHERE n.payload = null",
'fields':"SELECT n.number, n.next, n.payload FROM DumpFixture$Node n"}
for name,q in queries.items():
    escaped=q.replace('\\','\\\\').replace('"','\\"')
    cmd=[MAT/'ParseHeapDump.sh','-data',d/'mat-workspace',d/'mat/fixture.hprof','-keep_unreachable_objects',f'-command=oql "{escaped}"','-format=txt','-unzip','-limit=1000','org.eclipse.mat.api:query','-vmargs','-Xmx2g','-XX:ActiveProcessorCount=2','-Djava.awt.headless=true','-Duser.language=en','-Duser.country=US']
    try:b.measured(cmd,E/f'mat-semantic-{name}',300,env)
    except Exception as e:print(name,e,flush=True)
    for j,f in enumerate((d/'mat').glob('*_Query/pages/*.txt')):shutil.copyfile(f,E/f'mat-semantic-{name}-report-{j}.txt')
