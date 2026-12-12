#!/usr/bin/env python3
"""Five new processes per object/path query; uses already indexed benchmark DBs."""
from common import *
results={}
for label in ['small','medium','large']:
    d=WORK/label; db=d/'rust/fixture.duckdb';source=d/'mat/fixture.hprof'
    klass='DumpFixture$Node' if label=='small' else 'ScaleFixture$Node'
    base=[BIN,'--format','json','--catalog-dir',d/'rust/catalog']
    p=subprocess.run([*map(str,base),'query',str(db),'--oql',f'SELECT n.@objectAddress AS address FROM {klass} n WHERE n.number = 9223372036854775807'],capture_output=True,text=True,check=True)
    payload=json.loads(p.stdout);oid=next(iter(payload['data']['items'][0].values()));addr=hex(int(oid))
    results[label]={'object_id':oid}
    for kind in ['object','path']:
        results[label][kind]={}
        for engine in ['rust','mat']:
            samples=[]
            cmd=[*base,kind,db,'--id',oid] if engine=='rust' else [MAT/'ParseHeapDump.sh','-data',d/'mat-workspace',source,'-keep_unreachable_objects',f'-command=list_objects {addr}' if kind=='object' else f'-command=path2gc {addr} -numberOfPaths 1','-format=txt','-unzip','-limit=1000','org.eclipse.mat.api:query','-vmargs','-Xmx2g','-XX:ActiveProcessorCount=2','-Djava.awt.headless=true','-Duser.language=en','-Duser.country=US']
            for i in range(5):
                prefix=E/f'{label}-{engine}-{kind}-{i}'

                metrics=prefix.with_suffix('.time.json')
                if metrics.exists(): sample=json.loads(metrics.read_text())
                else:
                    try: sample=b.measured(cmd,prefix,300,env)
                    except RuntimeError: sample=json.loads(metrics.read_text())
                samples.append(sample)
                if engine=='mat':
                    reports=list((d/'mat').glob('*_Query/pages/*.txt'))
                    for j,f in enumerate(reports):shutil.copyfile(f,E/f'{label}-{engine}-{kind}-{i}-report-{j}.txt')
            results[label][kind][engine]={'summary':b.summary(samples),'samples':samples}
    print(label,'object/path done',flush=True)
b.write_json(E/'query-performance.json',results)
