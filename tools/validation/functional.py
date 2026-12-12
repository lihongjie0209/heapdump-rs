#!/usr/bin/env python3
"""Independent black-box assertions on copied real JVM input; no product imports."""
import json,os,shutil,hashlib,subprocess,signal,struct,time
from pathlib import Path
B='/root/code/heapdump-rs/target/static/release/heapdump'
W=Path('/tmp/heap-independent-functional-20261212');W.mkdir(exist_ok=True)
E=Path(__file__).resolve().parent/'evidence';checks=[];runs=[]
def run(*args,env=None):
    cmd=[B,'--catalog-dir',str(W/'catalog'),'--format','json','--quiet',*map(str,args)]
    p=subprocess.Popen(cmd,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=env,start_new_session=True)
    try: out,err=p.communicate(timeout=300)
    except subprocess.TimeoutExpired:
        os.killpg(p.pid,signal.SIGKILL);out,err=p.communicate();raise
    try: data=json.loads(out)
    except ValueError: data={'raw':out}
    runs.append(dict(command=cmd,exit=p.returncode,result=data,stderr=err))
    return p.returncode,data.get('data',data)
def check(name,ok,detail=None):
    checks.append(dict(name=name,pass_=bool(ok),detail=detail));print(name,ok,flush=True)
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
src=W/'fixture.hprof';shutil.copyfile('/tmp/heap-parser-java.tCqqIO/fixture.hprof',src)
db=W/'fixture.duckdb'
c,d=run('import',src,'--name','independent','--output',db);check('import_real',c==0)
c,d=run('import',src);check('content_reuse',c==0 and d.get('reused') is True,d)
for command in ['list','info','summary','roots','threads','dominators','report']:
    c,d=run(command,*([] if command=='list' else [db]));check(command,c==0)
c,h=run('histogram',db,'--search','DumpFixture$Node');items=h['items'];cid=items[0]['class_id'];check('node_count',items[0]['count']=='3',items)
c,ins=run('instances',db,'--class-id',cid);oid=ins['items'][0]['id']
for command,opts in [('object',[]),('fields',[]),('refs',['--direction','in']),('refs',['--direction','out']),('path',[])]:
    c,d=run(command,db,'--id',oid,*opts);check(command+str(opts),c==0,d if command=='path' else None)
c,fields=run('fields',db,'--id',oid)
src.unlink()
for command in ['fields','refs','path','object']:
    c,d=run(command,db,'--id',oid);check('source_deleted_'+command,c==0)
c,h=run('histogram',db,'--search','long[]');aid=h['items'][0]['class_id'];c,ins=run('instances',db,'--class-id',aid)
found=False
for item in ins['items']:
    c,a=run('array',db,'--id',item['id'],'--limit','20')
    if '9223372036854775807' in json.dumps(a) and '-9223372036854775808' in json.dumps(a):found=True;break
check('source_deleted_exact_long_array',found)
c,d=run('summary',db,env=dict(os.environ,PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH=''));check('no_runtime_PATH',c==0)
queries=[('sql_exact', '--sql','SELECT 9007199254740993 AS exact FROM objects LIMIT 1',lambda d:'9007199254740993' in json.dumps(d)),
('sql_null_unknown','--sql','SELECT id FROM objects WHERE id = NULL',lambda d:not d['items']),
('oql_long_max','--oql','SELECT n.number FROM DumpFixture$Node n WHERE n.number = 9223372036854775807',lambda d:'9223372036854775807' in json.dumps(d)),
('oql_long_min','--oql','SELECT n.number FROM DumpFixture$Node n WHERE n.number = -9223372036854775808',lambda d:'-9223372036854775808' in json.dumps(d)),
('oql_null','--oql','SELECT n.number FROM DumpFixture$Node n WHERE n.payload = null',lambda d:'17' in json.dumps(d)),
('oql_regex_full','--oql',"SELECT n.number FROM DumpFixture$Node n WHERE n.@class.name LIKE 'DumpFixture.*'",lambda d:len(d['items'])==3),
('oql_regex_no_substring','--oql',"SELECT n.number FROM DumpFixture$Node n WHERE n.@class.name LIKE 'Node'",lambda d:not d['items'])]
for name,lang,q,predicate in queries:
    c,d=run('query',db,lang,q);check(name,c==0 and predicate(d),d)
for name,lang,q in [('reject_regex','--oql',"SELECT * FROM DumpFixture$Node n WHERE n.@class.name LIKE '(?=Dump).*'"),('reject_mutation','--sql','DELETE FROM objects'),('reject_multi','--sql','SELECT * FROM objects; SELECT * FROM roots')]:
    c,d=run('query',db,lang,q);check(name,c!=0,d)
c,d=run('remove','independent');check('remove_keeps_database',c==0 and db.exists())
c,d=run('register',db,'--name','restored');check('register_without_source',c==0)
old=digest(db)
raw=Path('/tmp/heap-parser-java.tCqqIO/fixture.hprof').read_bytes()
for label,data in [('malformed',b'not hprof'),('truncated',raw[:-100])]:
    p=W/f'{label}.hprof';p.write_bytes(data);c,d=run('import',p,'--output',db,'--force');check(label+'_force_safe',c!=0 and digest(db)==old,d)
# Retain all top-level records twice, sharing the global metadata: two genuine snapshots.
end=raw.index(b'\0')+1+12;pos=end;heaps=[]
while pos<len(raw):
    size=struct.unpack('>I',raw[pos+5:pos+9])[0];rec=raw[pos:pos+9+size]
    if raw[pos] in [0x0c,0x1c,0x2c]:heaps.append(rec)
    pos+=9+size
multi=W/'multi.hprof';multi.write_bytes(raw+b''.join(heaps));mdb=W/'multi.duckdb'
c,d=run('import',multi,'--output',mdb,'--name','multi');check('multiple_snapshot_import',c==0,d)
for snap in ['0','1']:
    c,d=run('histogram',mdb,'--snapshot',snap,'--search','DumpFixture$Node');check('snapshot_'+snap,c==0 and d['items'][0]['count']=='3',d)
c,d=run('summary',mdb,'--snapshot','2');check('invalid_snapshot_rejected',c!=0)
big=W/'slow.hprof'
with big.open('wb') as f:f.truncate(512*1024*1024)
p=subprocess.Popen([B,'--catalog-dir',str(W/'catalog'),'--format','json','import',str(big),'--output',str(db),'--force'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,start_new_session=True)
line=p.stderr.readline();p.send_signal(signal.SIGINT)
try: out,err=p.communicate(timeout=30)
except subprocess.TimeoutExpired:os.killpg(p.pid,signal.SIGKILL);out,err=p.communicate()
check('cancel_force_safe',p.returncode==130 and digest(db)==old,dict(exit=p.returncode,stdout=out,progress=line))
(E/'functional.json').write_text(json.dumps(dict(checks=checks,runs=runs),indent=2)+'\n')
