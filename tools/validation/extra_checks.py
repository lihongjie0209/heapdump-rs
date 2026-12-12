#!/usr/bin/env python3
"""Scale-field and deployed-environment checks, separate from timed queries."""
from common import *
checks=[]
def check(name,ok,details):checks.append(dict(name=name,pass_=ok,details=details));print(name,ok,flush=True)
def rust(db,*args):
    p=subprocess.run([str(BIN),'--format','json',*map(str,args[:1]),str(db),*map(str,args[1:])],capture_output=True,text=True,timeout=300)
    return p.returncode,json.loads(p.stdout)
q=json.loads((E/'query-performance.json').read_text())
for label,n in [('medium',200000),('large',1000000)]:
    db=WORK/label/'rust/fixture.duckdb';oid=q[label]['object_id']
    c,d=rust(db,'fields','--id',oid)
    check(label+'_four_fields',c==0 and {f['name'] for f in d['data']['items']}=={'number','next','shared','payload'},d)
    for tag,text,expected in [('nodes','SELECT count(*) AS n FROM ScaleFixture$Node n',n),('null_payload','SELECT count(*) AS n FROM ScaleFixture$Node n WHERE n.payload = null',n-(n+63)//64)]:
        c,d=rust(db,'query','--oql',text);check(label+'_'+tag,c==0 and int(d['data']['items'][0]['n'])==expected,d)
# Actual import/rebuild with no interpreter search path.
off=WORK/'offline';off.mkdir(exist_ok=True)
cmd=[str(BIN),'--format','json','--catalog-dir',str(off/'catalog'),'import','/tmp/heap-parser-java.tCqqIO/fixture.hprof','--output',str(off/'heap.duckdb')]
metric=b.measured(cmd+['--force'],E/'no-runtime-import',300,dict(env,PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH=''))
check('no_runtime_actual_import',metric['exit_code']==0,metric)
# Independent successful explicit deletion and source preservation.
to_delete=off/'delete.duckdb';shutil.copyfile(off/'heap.duckdb',to_delete)
c,d=rust(to_delete,'register','--catalog-dir',off/'catalog','--name','delete-copy')
c,d=rust('delete-copy','remove','--catalog-dir',off/'catalog','--delete-database')
check('explicit_delete_preserves_source',c==0 and not to_delete.exists() and Path('/tmp/heap-parser-java.tCqqIO/fixture.hprof').exists(),d)
c,d=rust(WORK/'small/rust/fixture.duckdb','path','--id',q['small']['object_id'],'--max-depth','0')
check('depth_limit_explicit',c==3 and d['data']['status']=='depth_limit',d)
for label in ['medium','large']:
    oid=q[label]['object_id'];addr=hex(int(oid));d=WORK/label
    query=f'SELECT n.number, n.next, n.shared, n.payload FROM OBJECTS {addr} n'
    cmd=[MAT/'ParseHeapDump.sh','-data',d/'mat-workspace',d/'mat/fixture.hprof','-keep_unreachable_objects',f'-command=oql "{query}"','-format=txt','-unzip','-limit=1000','org.eclipse.mat.api:query','-vmargs','-Xmx2g','-XX:ActiveProcessorCount=2','-Djava.awt.headless=true','-Duser.language=en','-Duser.country=US']
    b.measured(cmd,E/f'{label}-mat-four-fields',300,env)
    reports=list((d/'mat').glob('*_Query/pages/*.txt'))
    for j,f in enumerate(reports):shutil.copyfile(f,E/f'{label}-mat-four-fields-report-{j}.txt')
b.write_json(E/'extra-checks.json',checks)
