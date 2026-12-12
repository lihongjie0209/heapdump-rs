#!/usr/bin/env python3
"""PREPARED n=1 M1 import diagnostic. Never SSHs; needs root's explicit window lease."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import time

from fresh_h2_large import GIB, QUERY, memory, require
from p2_ab import Guard, digest_range, directory, validate_class_index
from query_handle_ab import validate_result
from lease_receiver import ROOT as GUARD_ROOT, valid_lease

SOURCE_SHA='b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597'
SOURCE_BYTES=9974245298
CANDIDATE_SOURCE='9f261a5'
CANDIDATE_SHA='b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc'
DB_SHA='87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa'
DB_BYTES=16946302855
OBJECTS=32336395
EDGES=77838532
PLANNED_GIB=20


def startup_budget(host_free,guest_free,available):
    require(type(host_free)is int and host_free>=100*GIB,'startup host D free below100GiB (80+planned20)')
    require(type(guest_free)is int and guest_free>=100*GIB,'startup guest free below100GiB')
    require(type(available)is int and available>=30*GIB,'startup MemAvailable below30GiB')


def allocated_bytes(paths,source_inode):
    """Count only newly owned output/log allocations, not canonical source links."""
    seen={source_inode};total=0
    for root in paths:
        for directory_path,_,names in os.walk(root,followlinks=False):
            for name in names:
                path=Path(directory_path)/name
                require(not path.is_symlink(),'unexpected symlink in owned output tree')
                info=path.stat();identity=(info.st_dev,info.st_ino)
                if identity not in seen:seen.add(identity);total+=info.st_blocks*512
    return total


class DiagnosticGuard(Guard):
    def preflight(self):
        mem=self.check();state=json.loads((GUARD_ROOT/self.window/'state.json').read_text())
        require(valid_lease(state,self.window,expected_threshold=80*GIB),'invalid startup80GiB lease')
        startup_budget(state['free_bytes'],shutil.disk_usage(self.disk_path).free,mem['MemAvailable'])
        self.swap=mem['SwapTotal']-mem['SwapFree']


def only_file_inventory(path):
    entries=list(path.iterdir())
    require(len(entries)==1 and entries[0].name=='heap.native' and entries[0].is_file() and not entries[0].is_symlink(),'ONLY-file directory contains unexpected entry')
    info=entries[0].stat()
    return [dict(name=entries[0].name,bytes=info.st_size,device=info.st_dev,inode=info.st_ino)]


def snapshot_signature(toc):
    require(len(toc['snapshots'])==1,'expected exactly one snapshot')
    snapshot=toc['snapshots'][0]
    require(snapshot['objects']['count']==OBJECTS and snapshot['edges']['count']==EDGES,'frozen N/E mismatch')
    rows=[row for row in snapshot['histogram']if row['class_name'].startswith('org.h2.') and not row['class_name'].endswith('[]')]
    counts={row['class_name']:int(row['count'])for row in rows}
    require(len(counts)==len(rows)==136,'expected complete136 ordinary H2 classes/no loader collisions')
    return dict(objects=OBJECTS,edges=EDGES,h2_counts=counts,metadata=snapshot['metadata'],analysis_warnings=snapshot['analysis_warnings'])


def parser():
    result=argparse.ArgumentParser(description=__doc__)
    for name in ['candidate','dump','reference-db','work-dir','evidence-dir']:result.add_argument('--'+name,type=Path,required=True)
    result.add_argument('--window',required=True)
    result.add_argument('--min-free-gib',type=int,choices=[80],required=True)
    result.add_argument('--planned-write-gib',type=int,choices=[20],required=True)
    return result


def main():
    args=parser().parse_args();require(re.fullmatch(r'[a-z0-9][a-z0-9-]{0,95}',args.window),'invalid window')
    source=args.dump.resolve(strict=True);reference=args.reference_db.resolve(strict=True);binary=args.candidate.resolve(strict=True)
    work,evidence=args.work_dir.resolve(),args.evidence_dir.resolve()
    require(not work.exists()and not evidence.exists()and work!=evidence and work not in evidence.parents and evidence not in work.parents,'fresh distinct directories required')
    require(all(root not in value.parents and root!=value for root in [work,evidence]for value in [source,reference,binary]),'owned output trees overlap an immutable input')
    guard=DiagnosticGuard(args.window,source.parent,80*GIB)
    def stop(_signal,_frame):guard.stopped=True
    signal.signal(signal.SIGTERM,stop);signal.signal(signal.SIGINT,stop)
    guard.preflight();require({0,1}.issubset(os.sched_getaffinity(0)),'CPU0,1 unavailable')
    require(digest_range(binary,0,binary.stat().st_size,guard.check)==CANDIDATE_SHA,'M1 candidate SHA mismatch')
    require(source.stat().st_size==SOURCE_BYTES and digest_range(source,0,SOURCE_BYTES,guard.check)==SOURCE_SHA,'canonical source identity mismatch')
    require(reference.stat().st_size==DB_BYTES and digest_range(reference,0,DB_BYTES,guard.check)==DB_SHA,'existing immutable P2 reference SHA mismatch')
    version,reference_toc=directory(reference,guard.check);require(version==2,'reference is not RHEAP002');expected=snapshot_signature(reference_toc)
    # The100GiB startup budget is checked once; later checks keep80GiB runtime.
    guard.check();work.mkdir(parents=True);guard.check();evidence.mkdir(parents=True)
    stage=work/'import-stage';only=work/'only-file';catalog=work/'catalog';query_catalog=work/'query-catalog';tmp=work/'tmp'
    for path in [stage,only,catalog,query_catalog,tmp]:guard.check();path.mkdir()
    source_stat=source.stat();source_inode=(source_stat.st_dev,source_stat.st_ino)
    private=stage/'heap.hprof';guard.check();os.link(source,private)
    require((private.stat().st_dev,private.stat().st_ino)==source_inode,'private source is not canonical hardlink')
    env={key:os.environ[key]for key in ['HOME','USER','LOGNAME']if key in os.environ}
    env.update(PATH='/nonexistent',JAVA_HOME='/nonexistent',LD_LIBRARY_PATH='',LC_ALL='C',LANG='C',TZ='UTC',TMPDIR=str(tmp))
    commands=[]
    def check():
        mem=guard.check();require(allocated_bytes([work,evidence],source_inode)<=PLANNED_GIB*GIB,'new owned allocations exceed planned20GiB');return mem
    def write(name,value):check();(evidence/name).write_text(json.dumps(value,indent=2)+'\n')
    def run(tag,arguments,cwd,registry):
        check();prefix=evidence/tag
        argv=[str(binary),'--catalog-dir',str(registry),'--format','json','--quiet',*map(str,arguments)]
        command=['/usr/bin/time','-f','{"wall_seconds":%e,"user_seconds":%U,"system_seconds":%S,"peak_rss_kib":%M}','-o',str(prefix)+'.time.json','/usr/bin/taskset','-c','0,1',*argv]
        record=dict(tag=tag,argv=command,cwd=str(cwd),environment=env,utc_start=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime()),metric_scope='import diagnostic'if tag=='candidate-import'else'functional-only diagnostic, not query timing benchmark')
        commands.append(record);write('commands.json',commands);started=time.monotonic();check()
        with open(str(prefix)+'.stdout.json','w')as stdout,open(str(prefix)+'.stderr.txt','w')as stderr,open(str(prefix)+'.memory.jsonl','w')as memlog:
            child=subprocess.Popen(command,cwd=cwd,env=env,stdout=stdout,stderr=stderr,start_new_session=True)
            try:
                while True:
                    mem=check();memlog.write(json.dumps(dict(monotonic=time.monotonic(),available_bytes=mem['MemAvailable'],swap_used=mem['SwapTotal']-mem['SwapFree']))+'\n');memlog.flush()
                    require(time.monotonic()-started<=900,'900s command deadline')
                    if child.poll()is not None:break
                    time.sleep(0.5)
            finally:
                try:os.killpg(child.pid,signal.SIGTERM)
                except ProcessLookupError:pass
                try:child.wait(timeout=5)
                except subprocess.TimeoutExpired:pass
                try:os.killpg(child.pid,signal.SIGKILL)
                except ProcessLookupError:pass
                child.wait();record.update(exit_code=child.returncode,observed_wall_seconds=time.monotonic()-started)
                try:write('commands.json',commands)
                except Exception:pass  # expired lease/controller logs remain authoritative
        require(child.returncode==0,'native command failed');check()
        metrics=json.loads(Path(str(prefix)+'.time.json').read_text());record['metrics']=metrics;write('commands.json',commands)
        response=json.loads(Path(str(prefix)+'.stdout.json').read_text());require(response.get('code')=='OK','native response failure');return response['data'],metrics
    helpers={}
    for name in ['fresh_h2_large.py','p2_ab.py','query_handle_ab.py','lease_receiver.py']:
        path=Path(__file__).with_name(name);require(path.is_file(),'reviewed sibling helper missing: '+name);helpers[name]=digest_range(path,0,path.stat().st_size,check)
    write('identity.json',dict(window=args.window,scope='n=1 candidate-only import diagnostic; no causal speedup/MAT/query-timing claim',candidate=str(binary),candidate_source=CANDIDATE_SOURCE,candidate_sha256=CANDIDATE_SHA,source=str(source),source_sha256=SOURCE_SHA,source_bytes=SOURCE_BYTES,reference_database=str(reference),reference_sha256=DB_SHA,reference_bytes=DB_BYTES,helper_sha256=helpers,runner_sha256=digest_range(Path(__file__),0,Path(__file__).stat().st_size,check),min_free_gib=80,planned_write_gib=20,startup_required_free_gib=100,cpus=[0,1],environment=env,cache='source/reference SHA read before timing, OS state otherwise unspecified; no cold-cache claim',startup_meminfo=memory(),host_kernel=list(os.uname())))
    db=stage/'heap.native'
    try:
        imported,timing=run('candidate-import',['import',private,'--output',db,'--name','m1-large-diagnostic'],stage,catalog)
        require(imported.get('reused')is False,'import reused');require(db.stat().st_size==DB_BYTES,'candidate database bytes mismatch')
        check();require((private.stat().st_dev,private.stat().st_ino)==source_inode,'private source identity changed');private.unlink()
        moved=only/'heap.native';check();db.rename(moved);write('only-file-before.json',only_file_inventory(only))
        require(not private.exists(),'private source pathname still exists')
        info,_=run('candidate-info',['info',moved],only,query_catalog)
        require(info['source_name']=='heap.hprof'and info['source_sha256']==SOURCE_SHA and int(info['source_size'])==SOURCE_BYTES and info['schema_version']==2 and info['snapshot_count']==1,'source/format metadata mismatch')
        values,_=run('candidate-max',['query',moved,'--oql',QUERY,'--limit','1000','--offset','0'],only,query_catalog);validate_result(values)
        hist,_=run('candidate-histogram',['histogram',moved,'--search','org.h2.','--limit','1000'],only,query_catalog)
        require(hist.get('truncated')is False,'H2 histogram truncated');rows=[r for r in hist['items']if r['class_name'].startswith('org.h2.')and not r['class_name'].endswith('[]')];counts={r['class_name']:int(r['count'])for r in rows};require(len(rows)==len(counts)==136 and counts==expected['h2_counts'],'complete136 class histogram mismatch')
        version,toc=directory(moved,check);require(version==2 and snapshot_signature(toc)==expected,'N/E/metadata/analysis-warning signature mismatch');write('class-index-samples.json',validate_class_index(moved,toc,check))
        # Strongest persisted gate: no new graph/class-index normalization permitted.
        require(moved.stat().st_size==DB_BYTES,'database size changed');whole=digest_range(moved,0,DB_BYTES,check);require(whole==DB_SHA,'candidate wholefile SHA differs from frozen P2 including complete class index')
        inventory=only_file_inventory(only);write('only-file-after.json',inventory);require(not private.exists(),'source pathname reappeared');require(source.exists()and(source.stat().st_dev,source.stat().st_ino)==source_inode,'canonical input changed/missing')
        write('samples.json',[dict(sample=1,kind='candidate-only fresh import',metrics=timing,database=str(moved),database_bytes=DB_BYTES,database_sha256=whole)])
        write('gate.json',dict(pass_gate=True,objects=OBJECTS,edges=EDGES,h2_classes=136,max_result=values,source_private_unlinked=True,source_independent_only_file=True,wholefile_sha256=whole))
        write('status.json',dict(status='single-candidate-diagnostic-pass',samples=1,no_causal_ratio=True,no_mat_comparison=True,no_query_timing_claim=True,old_artifacts_deleted=False))
        print('M1 n=1 diagnostic and full functional/wholefile gate PASS; no comparative performance claim',flush=True)
    except BaseException as error:
        try:write('failure.json',dict(status='failed-preserved',error=str(error),no_retry=True,no_cleanup_or_deletion=True))
        except Exception:pass
        raise

if __name__=='__main__':main()
