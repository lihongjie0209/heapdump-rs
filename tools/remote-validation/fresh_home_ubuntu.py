#!/usr/bin/env python3
"""HOME-UBUNTU: independent fresh MAT/native workflows on the original million-Node dump.

Portable copy of the frozen local runner; upstream scripts/evidence are never overwritten.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import time
import platform
import sys

# Reuse the unchanged helper/timer copied beside this repository layout.
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "validation"))
from optimization_ab import ROOT, DUMP_SHA, digest, require, timer, core_signature

MAT_SHA = 'e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767'
COUNTS = {'ScaleFixture$Node': '1000000', 'ScaleFixture$Node[]': '1'}
LONG = '9223372036854775807'


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--native', type=Path, required=True)
    p.add_argument('--native-sha256', required=True)
    p.add_argument('--native-source', required=True)
    p.add_argument('--mat-home', type=Path, default=ROOT/'mat/mat-1.17.0/mat')
    p.add_argument('--dump', type=Path, default=ROOT/'datasets/large.hprof')
    p.add_argument('--accepted-signature', type=Path, default=ROOT/'tools/validation/native-6ef8d8a-20261212/02-large-0-signature.json')
    p.add_argument('--work-dir', type=Path, required=True)
    p.add_argument('--evidence-dir', type=Path, required=True)
    args = p.parse_args()
    require({0, 1}.issubset(os.sched_getaffinity(0)), 'CPUs0,1 unavailable')
    binary, source, mat = args.native.resolve(strict=True), args.dump.resolve(strict=True), args.mat_home.resolve(strict=True)
    require(digest(binary) == args.native_sha256.lower() and digest(source) == DUMP_SHA, 'binary/input identity mismatch')
    archive = mat.parent.parent/'MemoryAnalyzer-1.17.0.20260601-linux.gtk.x86_64.zip'
    require(digest(archive) == MAT_SHA, 'official MAT archive mismatch')
    require((mat/'plugins/org.eclipse.mat.api_1.17.0.202606011933.jar').is_file(), 'pinned MAT API plugin absent')
    accepted = json.loads(args.accepted_signature.read_text())
    work, evidence = args.work_dir.resolve(), args.evidence_dir.resolve()
    require(not work.exists() and not evidence.exists() and work != evidence and work not in evidence.parents and evidence not in work.parents, 'fresh distinct nonnested output directories required')
    work.mkdir(parents=True)
    evidence.mkdir(parents=True)
    original_affinity = sorted(os.sched_getaffinity(0))
    os.sched_setaffinity(0, {0, 1})
    env = dict(os.environ, LC_ALL='C', LANG='C', TZ='UTC')
    for key in ['JAVA_TOOL_OPTIONS', 'JDK_JAVA_OPTIONS', '_JAVA_OPTIONS', 'LD_PRELOAD']:
        env.pop(key, None)
    native_env = dict(env, PATH='/nonexistent', JAVA_HOME='/nonexistent', LD_LIBRARY_PATH='')
    timer.write_json(evidence/'identity.json', dict(native=str(binary), native_sha256=args.native_sha256.lower(), native_source=args.native_source,
        mat_home=str(mat), mat_archive_sha256=MAT_SHA, mat_api_plugin_sha256=digest(mat/'plugins/org.eclipse.mat.api_1.17.0.202606011933.jar'),
        java=subprocess.run(['java','-version'], capture_output=True, text=True, env=env, check=True).stderr, source=str(source), source_sha256=DUMP_SHA,
        source_bytes=source.stat().st_size, cpus=[0,1], order='native/MAT;MAT/native;native/MAT, separately for workflow and query',
        mat_flags='keep_unreachable_objects;histogram ScaleFixture.*;format=txt;unzip;limit100000;Xmx2g;ActiveProcessorCount2;headless;en_US',
        cache='SHA-warmed source before every fresh workflow; no cache drop; query reopens newly built indexes/snapshots, no query warmup',
        runner_sha256=digest(Path(__file__)), helper_sha256=digest(ROOT/'tools/validation/optimization_ab.py'), meminfo=Path('/proc/meminfo').read_text(),
        loadavg=Path('/proc/loadavg').read_text(), storage='HOME-UBUNTU owned /root/heapdump-rs-validation/20261212 paths on remote root ext4; all source/index/database artifacts retained remotely; no local-host or historical sample pooling'))
    host = {'host_label': 'home-ubuntu', 'recorded_at_utc': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()),
        'platform': platform.platform(), 'kernel': platform.release(), 'logical_cpus': os.cpu_count(),
        'original_affinity_before_pin': original_affinity, 'timing_affinity': [0,1],
        'work_dir': str(work), 'evidence_dir': str(evidence), 'disk_before': shutil.disk_usage(work)._asdict(),
        'meminfo_before': Path('/proc/meminfo').read_text(), 'swap_status': Path('/proc/swaps').read_text(),
        'loadavg_before': Path('/proc/loadavg').read_text(),
        'protocol': 'Fresh independent remote run; no perf during timing; no sysctl/package/tuning changes; individual process groups capped at300s',
        'original_runner_sha256': digest(ROOT/'tools/validation/fresh_mat_native.py'),
        'accepted_signature_sha256': digest(args.accepted_signature),
        'timer_sha256': digest(ROOT/'tools/benchmark/run_baseline.py')}
    for key, command in [('lscpu',['lscpu','-J']), ('storage',['findmnt','--json','--target',str(work)]),
                         ('os_release',['cat','/etc/os-release']), ('ldd',['ldd',str(binary)])]:
        result=subprocess.run(command,capture_output=True,text=True,env=env,timeout=30)
        host[key]={'exit_code':result.returncode,'stdout':result.stdout,'stderr':result.stderr}
    timer.write_json(evidence/'host-environment.json',host)
    workflows, queries, state, status = [], [], {}, {'phase':'workflows'}

    def mat_command(pair, command):
        location = state[(pair,'mat')]['location']
        return [mat/'ParseHeapDump.sh','-data',location/'eclipse-workspace',location/'fixture.hprof','-keep_unreachable_objects',f'-command={command}',
            '-format=txt','-unzip','-limit=100000','org.eclipse.mat.api:query','-vmargs','-Xmx2g','-XX:ActiveProcessorCount=2',
            '-Djava.awt.headless=true','-Duser.language=en','-Duser.country=US']

    def mat_text(pair, prefix):
        pages = list(state[(pair,'mat')]['location'].glob('*_Query/pages/*.txt'))
        for i, page in enumerate(pages):
            shutil.copyfile(page,evidence/f'{prefix}-report-{i}.txt')
        require(len(pages)==1, 'MAT output extent is not one comparable table')
        return pages[0].read_text()

    def counts(rows):
        return {r['class_name']:str(r['count']) for r in rows if r['class_name'].startswith('ScaleFixture') and int(r['count'])>0}

    try:
        for pair in range(3):
            for engine in (['native','mat'] if pair%2==0 else ['mat','native']):
                status.update(phase='workflow',pair=pair,engine=engine)
                timer.write_json(evidence/'status.json',status)
                require(digest(binary)==args.native_sha256.lower() and digest(source)==DUMP_SHA,'immutable identity changed')
                require(shutil.disk_usage(work).free>=2*1024**3,'insufficient disk: pause, no data cleanup')
                location = work/f'{pair:02d}-{engine}'
                location.mkdir()
                private = location/'fixture.hprof'
                shutil.copyfile(source,private)
                require(digest(private)==DUMP_SHA,'copy mismatch')
                state[(pair,engine)] = dict(location=location)
                prefix = f'{pair:02d}-{engine}'
                os.chdir(location)
                if engine=='native':
                    database = location/'heap.heap'
                    base = [binary,'--catalog-dir',location/'catalog','--format','json','--quiet']
                    imported = timer.measured([*base,'import',private,'--output',database,'--name','fresh-mat-pair'],evidence/f'{prefix}-import',300,native_env)
                    payload = json.loads((evidence/f'{prefix}-import.stdout.log').read_text())
                    require(payload['code']=='OK' and payload['data'].get('reused') is False,'native import not fresh')
                    histogram = timer.measured([*base,'histogram',database,'--search','ScaleFixture','--limit','1000'],evidence/f'{prefix}-histogram',300,native_env)
                    payload = json.loads((evidence/f'{prefix}-histogram.stdout.log').read_text())
                    require(payload['code']=='OK' and not payload['data']['truncated'] and counts(payload['data']['items'])==COUNTS,'native application counts mismatch')
                    metrics = {key: imported[key]+histogram[key] for key in ['wall_seconds','observed_wall_seconds','user_seconds','system_seconds']}
                    metrics['peak_rss_kib'] = max(imported['peak_rss_kib'],histogram['peak_rss_kib'])
                    row = dict(pair=pair,engine=engine,metrics=metrics,import_metrics=imported,histogram_metrics=histogram,snapshot_bytes=database.stat().st_size,counts=COUNTS,correctness='pending')
                    workflows.append(row)
                    timer.write_json(evidence/'workflows.json',workflows)
                    private.unlink()
                    independent = location/'independent'
                    independent.mkdir()
                    relocated = independent/'heap.heap'
                    database.rename(relocated)
                    state[(pair,engine)]['database']=relocated
                    os.chdir(independent)
                    def query(tag,*arguments):
                        qprefix=evidence/f'{prefix}-core-{tag}'
                        timer.measured([binary,'--catalog-dir',independent/'empty-catalog','--format','json','--quiet',*arguments],qprefix,300,native_env)
                        result=json.loads(qprefix.with_suffix('.stdout.log').read_text())
                        require(result['code']=='OK','native core query failed')
                        return result['data']
                    signature=core_signature(query,relocated,accepted)
                    timer.write_json(evidence/f'{prefix}-core-signature.json',signature)
                    row['correctness']='pass; private source deleted, unique file moved, exact core; empty cwd/catalog/PATH'
                else:
                    require(not list(location.glob('*.index')),'MAT indices preexist')
                    measured=timer.measured(mat_command(pair,'histogram ScaleFixture.*'),evidence/f'{prefix}-first',300,env)
                    require('Calculating Dominator Tree' in (evidence/f'{prefix}-first.stdout.log').read_text(errors='replace'),'MAT first run missing dominator evidence')
                    require(counts(timer.parse_histogram(mat_text(pair,f'{prefix}-first')))==COUNTS,'MAT application counts mismatch')
                    indices=[f for f in location.iterdir() if f.is_file() and (f.name.endswith('.index') or f.name.endswith('.threads'))]
                    row=dict(pair=pair,engine=engine,metrics=measured,source_bytes=private.stat().st_size,index_bytes=sum(f.stat().st_size for f in indices),
                        source_plus_index_bytes=private.stat().st_size+sum(f.stat().st_size for f in indices),index_inventory={f.name:f.stat().st_size for f in indices},counts=COUNTS,correctness='pass; fresh full analysis and exact application counts')
                    workflows.append(row)
                timer.write_json(evidence/'workflows.json',workflows)
                print(f'workflow {pair+1}/3 {engine}: PASS',flush=True)
        for pair in range(3):
            for engine in (['native','mat'] if pair%2==0 else ['mat','native']):
                status.update(phase='representative query',pair=pair,engine=engine)
                timer.write_json(evidence/'status.json',status)
                prefix=f'{pair:02d}-{engine}-long-max'
                if engine=='native':
                    location=state[(pair,engine)]['location']/'independent'
                    os.chdir(location)
                    text=f'SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = {LONG}'
                    metrics=timer.measured([binary,'--catalog-dir',location/'empty-catalog','--format','json','--quiet','query',state[(pair,engine)]['database'],'--oql',text],evidence/prefix,300,native_env)
                    payload=json.loads((evidence/f'{prefix}.stdout.log').read_text())
                    require(payload['code']=='OK' and payload['data']['items']==[{'value':LONG}] and not payload['data']['truncated'],'native representative exact value mismatch')
                else:
                    text=f'SELECT n.number FROM ScaleFixture$Node n WHERE n.number = {LONG}L'
                    escaped=text.replace('\\','\\\\').replace('"','\\"')
                    metrics=timer.measured(mat_command(pair,f'oql "{escaped}"'),evidence/prefix,300,env)
                    require('Reopening parsed heap dump' in (evidence/f'{prefix}.stdout.log').read_text(errors='replace'),'MAT representative query reparsed instead of reuse')
                    report=mat_text(pair,prefix)
                    values=[re.sub(r'[,\s]','',line) for line in report.splitlines() if re.fullmatch(r'\s*[+-]?[0-9][0-9, ]*\s*',line)]
                    require(values==[LONG],'MAT OQL syntax/output unsupported or not one exact comparable long; do not substitute a shortcut')
                queries.append(dict(pair=pair,engine=engine,metrics=metrics,query=text,exact_value=LONG))
                timer.write_json(evidence/'queries.json',queries)
                print(f'query {pair+1}/3 {engine}: exact value PASS',flush=True)
        require(digest(binary)==args.native_sha256.lower(),'final native SHA changed')
        distributions={}
        for phase,samples in [('workflow',workflows),('query',queries)]:
            distributions[phase]={engine:{key:dict(n=len(group),median=statistics.median(s['metrics'][key] for s in group),minimum=min(s['metrics'][key] for s in group),maximum=max(s['metrics'][key] for s in group))
                for key in ['wall_seconds','observed_wall_seconds','user_seconds','system_seconds','peak_rss_kib']}
                for engine in ['native','mat'] for group in [[s for s in samples if s['engine']==engine]]}
        ratios={phase:[next(s['metrics']['wall_seconds'] for s in rows if s['pair']==i and s['engine']=='mat')/next(s['metrics']['wall_seconds'] for s in rows if s['pair']==i and s['engine']=='native') for i in range(3)] for phase,rows in [('workflow',workflows),('query',queries)]}
        timer.write_json(evidence/'summary.json',dict(workflows=workflows,queries=queries,distributions=distributions,paired_mat_over_native_wall=ratios,final_native_sha256=digest(binary),
            scope='Fresh CLI workflows and one full-class long-max query only; root/layout/unreachable/JSON-vs-TXT/JVM startup differ; no pure-algorithm or universal query claim'))
        status['phase']='complete'
        timer.write_json(evidence/'host-after.json',{'meminfo':Path('/proc/meminfo').read_text(),'loadavg':Path('/proc/loadavg').read_text(),'disk':shutil.disk_usage(work)._asdict()})
    except Exception as error:
        status.update(failed_phase=status['phase'],phase='failed or incomparable',error=str(error))
        timer.write_json(evidence/'workflows.json',workflows)
        timer.write_json(evidence/'queries.json',queries)
        raise
    finally:
        status['recorded_at_utc']=time.strftime('%Y-%m-%dT%H:%M:%SZ',time.gmtime())
        timer.write_json(evidence/'status.json',status)


if __name__=='__main__':
    main()
