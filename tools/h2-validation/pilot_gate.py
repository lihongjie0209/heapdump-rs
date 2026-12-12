#!/usr/bin/env python3
"""Remote-only independent H2 50k functional pilot; diagnostic times, not benchmark."""
import argparse,hashlib,json,os,shutil,signal,subprocess,time,re
from pathlib import Path
BASE=Path('/root/heapdump-rs-validation/20261212')
SOURCE=BASE/'large-generation/pilot-50000/heap.hprof'
SHA='a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b'
BINARY=BASE/'bin/heapdump-fe26294'
MAT=BASE/'mat/mat-1.17.0/mat/ParseHeapDump.sh'

def digest(path):
    h=hashlib.sha256()
    with path.open('rb') as f:
        for b in iter(lambda:f.read(1024*1024),b''):h.update(b)
    return h.hexdigest()
def memory():
    values={}
    for line in Path('/proc/meminfo').read_text().splitlines():
        k,v=line.split(':',1);values[k]=int(v.split()[0])*1024
    return values

def main():
    ap=argparse.ArgumentParser();ap.add_argument('--output',type=Path,required=True);a=ap.parse_args();out=a.output
    out.mkdir(parents=True,exist_ok=False);(out/'reports').mkdir();runs=[];checks=[]
    env=dict(os.environ,LC_ALL='C',LANG='C',TZ='UTC')
    for key in ['JAVA_TOOL_OPTIONS','JDK_JAVA_OPTIONS','_JAVA_OPTIONS']:env.pop(key,None)
    cpus=sorted(os.sched_getaffinity(0))[:2];pin=['taskset','-c',','.join(map(str,cpus))]
    def write(name,value):(out/name).write_text(json.dumps(value,indent=2)+'\n')
    def check(name,valid,detail=None):
        checks.append({'name':name,'pass':bool(valid),'detail':detail});write('checks.json',checks)
        if not valid:raise RuntimeError(name)
    def run(tag,argv):
        cmd=['/usr/bin/time','-v','-o',str(out/(tag+'.time.txt')),*pin,*map(str,argv)]
        start=time.monotonic();code=None;timed=False
        with (out/(tag+'.stdout.txt')).open('w') as stdout,(out/(tag+'.stderr.txt')).open('w') as stderr:
            p=subprocess.Popen(cmd,stdout=stdout,stderr=stderr,env=env,start_new_session=True)
            try:code=p.wait(timeout=300)
            except subprocess.TimeoutExpired:timed=True;os.killpg(p.pid,signal.SIGKILL);code=p.wait()
        record={'tag':tag,'argv':cmd,'exit':code,'timeout':timed,'diagnostic_elapsed_seconds':time.monotonic()-start};runs.append(record);write('commands.json',runs)
        if code or timed:raise RuntimeError(f'{tag}: exit {code}, timeout={timed}')
        return (out/(tag+'.stdout.txt')).read_text(errors='replace')
    def native(tag,*args):
        text=run(tag,[BINARY,'--catalog-dir',out/'catalog','--quiet','--format','json',*args]);value=json.loads(text)
        check(tag+'_success',value.get('code')=='OK',value.get('message'));return value['data']
    def query_all(tag,db,q):
        combined=[];offset=0;columns=None
        for page in range(250):
            data=native(tag+f'-page{page}', 'query',db,'--oql',q,'--limit','1000','--offset',str(offset))
            combined.extend(data['items']);columns=data.get('columns')
            if not data.get('truncated',False):return {'columns':columns,'items':combined,'truncated':False}
            cursor=data.get('next_offset',data.get('next_cursor'))
            if cursor is None or int(cursor)<=offset:raise RuntimeError('query cursor did not advance')
            offset=int(cursor)
        raise RuntimeError('functional query exceeds 250-page budget')
    matdir=out/'mat';matdir.mkdir();matsource=matdir/'heap.hprof';native_source=out/'native-input.hprof';os.link(SOURCE,matsource);os.link(SOURCE,native_source)
    def mat(tag,command):
        run(tag,[MAT,'-data',out/'mat-workspace',matsource,'-keep_unreachable_objects','-command='+command,'-format=txt','-unzip','-limit=1000000','org.eclipse.mat.api:query','-vmargs','-Xmx4g','-XX:ActiveProcessorCount=2','-Djava.awt.headless=true','-Duser.language=en','-Duser.country=US'])
        reports=list(matdir.glob('*_Query'))
        check(tag+'_one_report',len(reports)==1,[str(p)for p in reports]);destination=out/'reports'/tag;reports[0].rename(destination)
        for z in matdir.glob('*_Query.zip'):z.rename(out/'reports'/(tag+'.zip'))
        pages=sorted((destination/'pages').glob('*.txt'));check(tag+'_text_pages',bool(pages))
        return '\n'.join(p.read_text(errors='replace')for p in pages)
    try:
        mem=memory();free=shutil.disk_usage(out).free;write('host-preflight.json',{'hostname':os.uname().nodename,'meminfo':mem,'disk_free_bytes':free,'affinity':cpus,'source':str(SOURCE),'source_bytes':SOURCE.stat().st_size,'source_sha256':digest(SOURCE),'binary_sha256':digest(BINARY),'generator_sha256':digest(BASE/'large-generation/source/H2LargeLoad.java')})
        check('memory_guard',mem['MemAvailable']>=16*1024**3);check('disk_guard',free>=30*1024**3);check('source_identity',digest(SOURCE)==SHA)
        capture=json.loads((BASE/'large-generation/pilot-50000/capture.json').read_text());write('capture.json',capture);oracle=capture['sql_oracle'];check('jdbc_row_oracle',oracle['row_count']==50000 and oracle['null_payload_rows']==782 and oracle['payload_ascii_characters']==201596928 and oracle['sum_amount']=='1249974998' and oracle['min_amount']=='-9223372036854775808' and oracle['max_amount']=='9223372036854775807');check('live_capture',capture['live'] is True)
        db=out/'heap.native';native('native-import','import',native_source,'--output',db,'--name','h2-50000')
        hist=native('native-histogram','histogram',db,'--search','org.h2.','--limit','1000');check('native_hist_not_truncated',not hist.get('truncated',False))
        nh={r['class_name']:int(r['count'])for r in hist['items']if r['class_name'].startswith('org.h2.') and not r['class_name'].endswith('[]')}
        check('native_no_h2_loader_collisions',len(nh)==len([r for r in hist['items']if r['class_name'].startswith('org.h2.') and not r['class_name'].endswith('[]')]))
        text=mat('mat-first-histogram','histogram org.h2.*');mh={}
        for line in text.splitlines():
            cols=[x.strip()for x in line.split('|')]
            if len(cols)==3 and cols[0].startswith('org.h2.') and not cols[0].endswith('[]'):
                try:count=int(cols[1].replace(',','').replace(' ',''))
                except ValueError:continue
                if cols[0]in mh:raise RuntimeError('MAT duplicate H2 class name needs loader-aware gate')
                mh[cols[0]]=count
        write('histograms.json',{'native':nh,'mat':mh});check('mat_fresh_analysis','Calculating Dominator Tree' in (out/'mat-first-histogram.stdout.txt').read_text());check('h2_histogram_exact',bool(mh)and nh==mh,{'native_classes':len(nh),'mat_classes':len(mh),'differences':{k:[nh.get(k),mh.get(k)]for k in nh.keys()|mh.keys()if nh.get(k)!=mh.get(k)}})
        queries={
            'created4':'SELECT v.@objectAddress AS address, v.value AS value FROM org.h2.value.ValueBigint v WHERE v.value >= 1700000025000L AND v.value < 1700000025004L',
            'extrema':'SELECT v.@objectAddress AS address, v.value AS value FROM org.h2.value.ValueBigint v WHERE v.value = 9223372036854775807L OR v.value = -9223372036854775808L',
            'java-null':'SELECT v.@objectAddress AS address FROM org.h2.value.ValueVarchar v WHERE v.type = null',
        }
        results={}
        for tag,q in queries.items():
            n=query_all('native-'+tag,db,q);check(tag+'_native_not_truncated',not n.get('truncated',False))
            m=mat('mat-'+tag,'oql "'+q+'"');write(tag+'-raw.json',{'native':n,'mat_text':m,'query':q});results[tag]={'native':n,'mat_text':m}
        write('query-results.json',results)
        native_source.rename(out/'source-hidden.hprof')
        after=query_all('native-source-hidden-created4',db,queries['created4']);check('source_independent_numeric',after==results['created4']['native'])
        write('summary.json',{'status':'basic-outputs-collected-query-comparison-pending','checks':checks,'queries':queries,'limits':['functional pilot, command times are diagnostic only','query text result needs exact normalization','payload full SHA and graph equivalence not yet verified']})
    except Exception as e:
        write('failure.json',{'error':str(e),'checks':checks,'commands':runs});raise
if __name__=='__main__':main()
