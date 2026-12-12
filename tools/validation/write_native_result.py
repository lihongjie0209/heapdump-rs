#!/usr/bin/env python3
"""Generate the new native performance report solely from recorded evidence."""
import argparse
import json
from pathlib import Path
import statistics

ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--evidence-dir', type=Path, default=ROOT / 'tools/validation/native-6ef8d8a-20261212')
parser.add_argument('--report', type=Path, default=ROOT / 'tools/validation/NATIVE_PERFORMANCE_REPORT.md')
args = parser.parse_args()
E = args.evidence_dir.resolve()
identity = json.loads((E / 'identity.json').read_text())
samples = json.loads((E / 'imports.json').read_text())
status = json.loads((E / 'status.json').read_text())
complete = status['phase'] == 'complete'
rel = E.name
load = lambda p: json.loads(p.read_text())
scales = ['small', 'medium', 'large']
queries = [('histogram', 'Node histogram'), ('fields', 'Object fields'), ('node-count', 'OQL Node count'), ('null-count', 'OQL NULL payload count'), ('long-max', 'OQL long-max filter'), ('long-min', 'OQL long-min filter'), ('target', 'Address by long-max filter'), ('incoming-total', 'SQL incoming ref count'), ('path-raised', 'Raised-budget root path'), ('dominators', 'Ordered 20 dominators'), ('array', 'Primitive long array')]


def cell(values, divisor=1):
    if not values:
        return 'not measured'
    v = [x / divisor for x in values]
    if len(v) == 1:
        return f'{v[0]:.3f} (n=1)'
    return f'{statistics.median(v):.3f} [{min(v):.3f}, {max(v):.3f}] (n={len(v)})'


text = '# Native CLI performance and independent functional acceptance\n\n'
text += ('**The frozen native artifact passes this independent functional matrix.** ' if complete else '**Acceptance stopped; this run is incomplete.** ')
text += '''This report includes complete-import wall/CPU/RSS/file bytes **and new-process query costs**, preserving every sample. It is an empirical evaluation of the first native fixed-width-page implementation, not a blanket claim of superiority over MAT or production-scale performance. The old native failed-gate artifact and previous DuckDB experiments remain separate evidence.\n\n'''
if complete:
    accepted_large = [s for s in samples if s['scale'] == 'large']
    if len(accepted_large) >= 3:
        large_import = statistics.median(s['metrics']['wall_seconds'] for s in accepted_large)
        large_rss = statistics.median(s['metrics']['peak_rss_kib'] for s in accepted_large) / 1024
        large_bytes = statistics.median(s['snapshot_bytes'] for s in accepted_large) / 2**20
        null_times = [load(E / f"{s['sequence']:02d}-large-{s['repetition']}-null-count.time.json")['wall_seconds'] for s in accepted_large]
        path_times = [load(E / f"{s['sequence']:02d}-large-{s['repetition']}-path-raised.time.json")['wall_seconds'] for s in accepted_large]
        text += f'Large input (three native samples): import median **{large_import:.2f} s**, peak RSS median **{large_rss:.1f} MiB**, snapshot **{large_bytes:.2f} MiB**. New-process root path median is **{statistics.median(path_times):.2f} s**; the NULL-field aggregate costs **{statistics.median(null_times):.2f} s**. General field-query latency is a major measured weakness alongside fast indexed commands.\n\n'
text += '## Frozen artifacts and environment\n\n'
host_info = load(E / 'shared-host-start.json')
text += f"- Independently observed native executable length: **{host_info['binary_bytes']:,} bytes**.\n"
text += f"- Native source **`{identity['native_revision']}`**, binary `{identity['native_path']}`, SHA-256 **`{identity['native_sha256']}`**; supplied build: `{identity['native_build_description_supplied_by_root']}`.\n"
text += f"- Semantic reference source `{identity['frozen_revision']}`, separate executable `{identity['frozen_path']}`, SHA-256 `{identity['frozen_sha256']}`. Old DBs are opened only by this frozen reference executable; **native has no legacy reader requirement**.\n"
text += '''- Same three original real JVM dumps; no generation/replacement. Small has 3 Nodes; medium/large have 200,000/1,000,000 Nodes with rooted ring/chain, shared fan-in, primitive arrays and signed long extrema. Full hashes below. Exact binary/input SHA checks run before measurements; final hashes recorded. Build-to-source correspondence is supplied by root, not independently proven by a bit-for-bit rebuild.
- Fixed affinity **CPUs 0,1**, sequential imports and correctness queries. Root/heap agents paused heavy work. **Other projects were compiling on the shared WSL host**; CPU affinity does not isolate memory, I/O, scheduling or other host activity. No unrelated process was modified or killed. Resource/host snapshots are recorded, so changes from historical figures cannot be uniquely attributed to code.
- Warm/unspecified OS cache: input/copy and binary SHA scans precede each import, excluded from timing. No OS cache drop. Every import uses fresh private source, snapshot path and catalog with `reused=false`, and completes page/index/embedded-source publication through process exit. Copy/hash work is excluded from import wall.
- Actual import/query environment has `PATH=/nonexistent`, invalid JAVA_HOME and empty LD_LIBRARY_PATH. Save ldd separately. The candidate is a standalone Linux executable using ordinary system libraries, not a proof of fully static libc or cross-platform operation. Root-reported **105 workspace tests**, fmt/all-target clippy and **9 fault QA checks** were **not** rerun as part of this measurement window.
- First format is **RHEAP001**, fixed-width pages with embedded source; compression/external spilling are **not implemented**. Snapshot logical file length includes embedded source and required native index data, excludes disposable test source/copy/catalog; it is not a measurement of filesystem compression or allocation. A relocated-single-file query gate tests that required data is not hidden in companions.
- Each command has a 300 s process-group timeout. GNU time provides wall/user/sys and peak RSS; external observed wall also retained. GNU time wall has 0.01 s resolution; external Python process-wait overhead inflates short commands. No sample/outlier is discarded. Small/medium n=1 are individual observations; large n=3 gives median/range, **not reliable p95, confidence intervals or production tails**.

| Input | HPROF bytes | SHA-256 |
| --- | ---: | --- |
'''
for label, info in identity['inputs'].items():
    text += f"| {label} | {info['bytes']:,} | `{info['sha256']}` |\n"
text += '\n## Complete real CLI imports: every sample\n\n| Scale/run | GNU wall s | User s | Sys s | Observed wall s | Peak RSS MiB | Snapshot bytes | Correctness |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |\n'
for s in samples:
    m = s['metrics']
    text += f"| {s['scale']}/{s['repetition']+1} | {m['wall_seconds']:.2f} | {m['user_seconds']:.2f} | {m['system_seconds']:.2f} | {m['observed_wall_seconds']:.3f} | {m['peak_rss_kib']/1024:.2f} | {s['snapshot_bytes']:,} | {s['correctness']} |\n"
text += '\nMiB = 1,048,576 bytes. Canonical artifact bytes are measured after import exits, before correctness queries. Source relocation copies are test overhead and not counted as deliverable storage.\n\n| Scale | GNU wall s | User s | Sys s | Peak RSS MiB | Snapshot MiB |\n| --- | ---: | ---: | ---: | ---: | ---: |\n'
for label in scales:
    group = [s for s in samples if s['scale'] == label]
    text += f"| {label} | {cell([s['metrics']['wall_seconds'] for s in group])} | {cell([s['metrics']['user_seconds'] for s in group])} | {cell([s['metrics']['system_seconds'] for s in group])} | {cell([s['metrics']['peak_rss_kib'] for s in group],1024)} | {cell([s['snapshot_bytes'] for s in group],2**20)} |\n"
text += '''
## New-process native query wall: functional calls are included

Extracted from **existing time.json for each measured import**, without new query experiments. Each command starts a new process, opens the relocated snapshot from an empty directory/catalog, executes, renders JSON and exits. These queries run sequentially in a fixed functional order, so cache/order effects remain; this is an end-to-end functional-call timing set, not an isolated engine microbenchmark. They are separate from import time. Each cell is GNU wall seconds; large cells give median [minimum, maximum], with all individual observations next.

| Query | Small | Medium | Large |
| --- | ---: | ---: | ---: |
'''
query_data = {}
for tag, title in queries:
    query_data[tag] = {}
    text += f'| {title} '
    for label in scales:
        timed = []
        for s in samples:
            p = E / f"{s['sequence']:02d}-{label}-{s['repetition']}-{tag}.time.json"
            if s['scale'] == label and p.exists():
                timed.append(load(p))
        query_data[tag][label] = timed
        text += f"| {cell([m['wall_seconds'] for m in timed])} "
    text += '|\n'
text += '\nExternal observed wall seconds (includes process-wait observation overhead); 0.00 GNU wall above means timer resolution, not an instantaneous process.\n\n| Query | Small observed wall s | Medium observed wall s | Large observed wall s |\n| --- | ---: | ---: | ---: |\n'
for tag, title in queries:
    text += '| ' + title + ' | ' + ' | '.join(cell([m['observed_wall_seconds'] for m in query_data[tag][label]]) for label in scales) + ' |\n'
text += '\n| Query | Large individual GNU wall s | Large user s | Large sys s | Large peak RSS MiB |\n| --- | --- | --- | --- | --- |\n'
for tag, title in queries:
    timed = query_data[tag]['large']
    text += f"| {title} | {', '.join(str(m['wall_seconds']) for m in timed) or 'not measured'} | {cell([m['user_seconds'] for m in timed])} | {cell([m['system_seconds'] for m in timed])} | {cell([m['peak_rss_kib'] for m in timed],1024)} |\n"
text += '\n### Complete native query-call timing inventory\n\nEvery recorded non-import native command is included below, including helper lookups and path-edge validation. A dash means the command is not part of the functional path for that scale. These are GNU wall seconds; repeated large calls show median/range, not p95.\n\n| Command tag | Small | Medium | Large |\n| --- | ---: | ---: | ---: |\n'
all_calls = {}
for sample in samples:
    prefix = f"{sample['sequence']:02d}-{sample['scale']}-{sample['repetition']}-"
    for path in E.glob(prefix + '*.time.json'):
        tag = path.name[len(prefix):-len('.time.json')]
        if tag != 'import':
            all_calls.setdefault(tag, {}).setdefault(sample['scale'], []).append(load(path))
for tag, by_scale in sorted(all_calls.items()):
    text += '| ' + tag + ' | ' + ' | '.join(cell([m['wall_seconds'] for m in by_scale.get(label, [])]) if by_scale.get(label) else '—' for label in scales) + ' |\n'

text += '''
Do not infer that fast import guarantees fast general queries. The histogram/field/path commands and general OQL/SQL interpreter exercise different work. Any slow Node/NULL/incoming-count/dominator call above is retained alongside fast commands. Root path uses `--max-visited 2000000` and must actually finish; an incomplete default-budget search is never counted as success.

## Current frozen-reference query observations: separate n=1 context

These old-binary queries were recorded while collecting exact semantic expectations, **not** while rerunning old imports. They are listed so potential native query regressions are visible. Each is one new process per scale, executed before native imports with different DB/cache representation and order. Do not pool them with native n=3 or treat them as a balanced interleaved A/B.

| Query | Frozen small GNU wall s | Frozen medium GNU wall s | Frozen large GNU wall s |
| --- | ---: | ---: | ---: |
'''
for tag, title in queries:
    text += f'| {title} '
    for label in scales:
        p = E / f'reference-{label}-{tag}.time.json'
        text += f"| {load(p)['wall_seconds']:.2f} (n=1) " if p.exists() else '| not measured '
    text += '|\n'
large_samples = [s for s in samples if s['scale'] == 'large']
if complete and len(large_samples) >= 3:
    li = statistics.median(s['metrics']['wall_seconds'] for s in large_samples)
    lr = statistics.median(s['metrics']['peak_rss_kib'] for s in large_samples) / 1024
    lb = statistics.median(s['snapshot_bytes'] for s in large_samples) / 2**20
    nq = statistics.median(m['wall_seconds'] for m in query_data['null-count']['large'])
    pq = statistics.median(m['wall_seconds'] for m in query_data['path-raised']['large'])
    iq = statistics.median(m['wall_seconds'] for m in query_data['incoming-total']['large'])
    frozen_null = load(E / 'reference-large-null-count.time.json')['wall_seconds']
    frozen_path = load(E / 'reference-large-path-raised.time.json')['wall_seconds']
    text += f'\nThe measured tradeoff is concrete: large native import median **{li:.2f} s**, RSS **{lr:.1f} MiB**, file **{lb:.2f} MiB**; raised path median **{pq:.2f} s**, but NULL field-count median **{nq:.2f} s** and generic SQL incoming-count median **{iq:.2f} s**. The frozen-reference single observations were NULL **{frozen_null:.2f} s** and raised path **{frozen_path:.2f} s**. This unbalanced context shows both query benefits and regressions worth preserving, rather than a uniform engine speedup. It does not isolate a cause or establish statistically significant ratios.\n'
text += '''
## Functional acceptance and source independence

Every native import's private HPROF is deleted. **Only its snapshot file** is copied into a fresh empty directory; a new process then queries its absolute path with an empty catalog and empty PATH. Native DB `info` must match the original source SHA. Raw JSON, commands and exact normalized signatures are saved for each run. No reference-label normalization is permitted.

The exact gate covers: global object/class/root/reachable/unreachable counts and estimated shallow bytes; full application histogram counts/original class IDs; Node and NULL aggregates; exact signed long extrema and JSON string encoding; three/four complete named fields with declaring-class/original-address values; exact long array including **9007199254740993** for scale fixtures; outbound references with **declaring-class-qualified labels**; total incoming refs and page status; complete raised-budget shortest root path with root/node/edge continuity and each edge confirmed in persisted refs; and the first 20 dominator rows ordered by original object ID with exact parent/retained values. Field/ref row order and valid equally short root ties may differ, but semantic values and shortest length must match. This is representative correctness, not an exhaustive all-object or full-MAT-compatibility proof.

Shallow/retained bytes are compared to the **same old Rust estimated layout**, not asserted equal to MAT's physical sizes/reference policies. Hidden/static label tests reported by root are supplementary; these real fixtures directly test the observed instance-label regression. Static/hidden exhaustive independent coverage is not claimed. Native plain field-chain/IN/LIKE/Long query-language breadth is not requalified beyond this specific matrix.

'''
text += f"Recorded status: **`{status['phase']}`**; accepted native runs: **{status.get('completed_imports',0)}**. "
if not complete:
    text += f"Failure: `{status.get('error','see status.json')}`. Remaining samples are unmeasured, not assumed to pass.\n\n"
else:
    text += 'All planned imports, source-independent queries and frozen semantic signatures pass. Final artifact hashes remain unchanged.\n\n'
text += '''## Historical import/storage context: not current A/B samples

The following numbers come **only from the previous independent Rust/MAT report**, on the same HPROF bytes but earlier binaries, host state, output/root policies and cache context. MAT retains unreachable objects; Rust layout/reference policies differ, MAT renders TXT whereas Rust emits JSON. These are labeled historical values, not simultaneous controls or an equal-algorithm comparison. No new MAT workload was run. Do not pool these with native samples or derive a universal performance-superiority claim.

| Input | Historical old Rust import s / RSS MiB / DB MiB | Historical MAT first-run s / RSS MiB / source+indexes MiB |
| --- | ---: | ---: |
'''
for label in scales:
    h = load(ROOT / f'tools/validation/evidence/{label}-summary.json')
    r, m = h['rust_import'], h['mat_first']
    text += f"| {label} | {r['observed_wall_seconds']:.3f} / {r['peak_rss_kib']/1024:.1f} / {h['rust_database_bytes']/2**20:.2f} | {m['observed_wall_seconds']:.3f} / {m['peak_rss_kib']/1024:.1f} / {h['mat_source_plus_index_bytes']/2**20:.2f} |\n"
text += '''
[Original report and full caveats](../../docs/COMPARISON_REPORT.md). [Prior deferred-secondary-index A/B regression](INDEX_AB_RESULT_D4DF122.md) and [old native 0692c84 failed gate](NATIVE_0692C84_FAILED_GATE.md) are separate artifacts; their samples are not reused as new native successes.

## Limits, interpretation and evidence

This is the first native full-artifact result: parser compact representation, dense LT, native file/index layout, direct inbound BFS and independent IR interpreter all changed. End-to-end totals cannot uniquely attribute a change to one subsystem. Fixed-width format v1 lacks compression and external spilling. No production trace/multi-GiB dump, cold-cache replication, reliable tail distribution, cross-platform test, full weak-policy performance test, native cancellation/crash-fault rerun or concurrency throughput experiment is included. General SQL/OQL query costs must be assessed separately from built-in indexed commands using the recorded tables; unsupported operations must not be silently approximated.

'''
text += f"[Runner](native_validation.py), [identity]({rel}/identity.json), [all native import samples]({rel}/imports.json), [acceptance status]({rel}/status.json), [ldd]({rel}/native-ldd.txt), [shared-host start]({rel}/shared-host-start.json). "
if (E / 'summary.json').exists():
    text += f"[Complete summary/final hashes]({rel}/summary.json). "
text += f"All individual commands, stdout/stderr/time.json and reference/native signatures reside in `{rel}/`; DB/source-copy test artifacts remain under `/tmp/heap-native-validation-6ef8d8a-20261212`. Original reports/evidence were not modified. No new experiment was added to obtain this report: query tables reuse already-collected functional timings.\n"
args.report.write_text(text)
