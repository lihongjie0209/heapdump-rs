#!/usr/bin/env python3
"""Report completed stages without pooling their observations or executing tools."""
import json
from pathlib import Path
import statistics

R=Path(__file__).resolve().parents[2]
A=R/'tools/validation/w2-ab-f1b7389-20261212'
M=R/'tools/validation/fresh-mat-w2-f1b7389-20261212'
a=json.loads((A/'summary.json').read_text());m=json.loads((M/'summary.json').read_text())
base=a['distributions']['baseline']['import'];new=a['distributions']['candidate']['import']
wf=m['distributions']['workflow'];q=m['distributions']['query']
wr=wf['mat']['wall_seconds']['median']/wf['native']['wall_seconds']['median']
qr=q['mat']['wall_seconds']['median']/q['native']['wall_seconds']['median']

def cell(d,k,f=1):
 x=d[k];return f"{x['median']/f:.3f} [{x['minimum']/f:.3f}, {x['maximum']/f:.3f}]"

text=f'''# W2 incremental acceptance and fresh MAT comparison

**W2 reduces import time and peak RSS versus W1, while the 3-second import target remains unmet.** All six incremental import cores, three new native workflow cores, MAT/native application counts and six representative-query exact outputs pass. Fresh CLI workflow ratio-of-medians is **{wr:.2f}×** in native's favor; the full-class long-max query ratio is **{qr:.2f}×**, below the requested 2×. These are limited end-to-end observations, not pure-algorithm or universal query superiority.

## Goals and observed scope

| Goal | Observation | Assessment |
| --- | --- | --- |
| Import around 3 s | W2 incremental-phase median {new['wall_seconds']['median']:.2f} s; fresh-MAT-phase native import median {statistics.median(s['import_metrics']['wall_seconds'] for s in m['workflows'] if s['engine']=='native'):.2f} s | Not achieved; phases not pooled |
| Peak RSS around/below 300 MiB | W2 incremental median {new['peak_rss_kib']['median']/1024:.1f} MiB; fresh-workflow median {wf['native']['peak_rss_kib']['median']/1024:.1f} MiB | All tested W2 runs below 300 MiB |
| Fresh workflow MAT/native >=2×, ideally >=3× | Ratio of medians {wr:.3f}×; individual pairs {', '.join(f'{x:.3f}×' for x in m['paired_mat_over_native_wall']['workflow'])} | >=2× in all three pairs; stable >=3× not established |
| Representative query MAT/native >=2× | Ratio of medians {qr:.3f}×; individual pairs {', '.join(f'{x:.3f}×' for x in m['paired_mat_over_native_wall']['query'])} | Not achieved in any pair |
| Slightly larger disk acceptable | Native 370,559,647 bytes; MAT source+indexes about 136,427,701 bytes | Native about 2.72× larger, a material space cost; no numeric tolerance invented |

## Frozen artifacts and controlled input

- W1 baseline source `b684ff4805eee49c96f2b6219138ef8f167282fe`, `/root/code/heapdump-rs/var/perf-w1-b684ff4/heapdump`, SHA-256 `8b189ba292104ccc7789c584bda9d58889a5aedb465377f388b6f5b3ab0a8f6f`.
- W2 final candidate source `f1b738976ea51a6726952121a50698bb34673686`, `/root/code/heapdump-rs/var/perf-w2-f1b7389/heapdump`, SHA-256 `975b7158f074d3a89a02cc7c44e780fe1f544666c3e4fffb6f99c7c5c1cb50b7`.
- Root supplies the isolated increment: owned CompactDump pipeline, dropping objects/staging before later map/CSR/LT stages, mapping raw-edge endpoints once, same schema/format/policy/full analysis. This A/B compares W2 against **W1**, not P0. Root-reported 109 workspace tests/fmt/all-target clippy/final-binary 9 fault QA were not independently rerun during timing.
- Original million-Node HPROF `/tmp/heap-independent-validation-20261212/large.hprof`, 71,374,818 bytes, SHA-256 `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`; no Java regeneration. Binary/input hashes checked, final frozen hashes unchanged.
- MAT official **1.17.0.20260601**, API `org.eclipse.mat.api_1.17.0.202606011933.jar`; official archive independently rehashed to `e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`. Plugin hash and actual Java version are in fresh identity evidence. Existing installation reused, no version substitution.
- Both stages sequential on **CPUs0,1**, alternating A/B then B/A then A/B, each command <=300 s with process-group timeout. Root/heap agents paused heavy work; unrelated shared-host compilation/scheduling/I/O remain uncontrolled. Build cache moved to `/mnt/wsl-cache/cargo-target` **before** this window; benchmark data stayed on the original `/tmp` root ext4 filesystem.
- No cache flush. SHA scans warm inputs/binaries before imports; code/plugin/JVM caches are not symmetrically reset, and first MAT process may have colder code pages than later ones. Source copies/hash work excluded from import time. No outlier discarded, no query pilot/warmup added. Three samples are observations, not reliable p95 or statistical confidence.

## Stage 1: W2 versus W1 complete fresh imports

Every row uses a new private source/catalog/output with `reused=false`, through process exit/publication. Private source is deleted, then the **unique file MOVED** to empty independent cwd; exact core queried by new processes/direct path/empty catalog and PATH. All six files retained. Disk guards passed; no benchmark data deleted.

| Pair | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB | File bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
'''
for s in a['samples']:
 v=s['metrics'];text+=f"| {s['pair']+1} | {'W1' if s['version']=='baseline' else 'W2'} | {v['wall_seconds']:.2f} | {v['observed_wall_seconds']:.3f} | {v['user_seconds']:.2f} | {v['system_seconds']:.2f} | {v['peak_rss_kib']:,} | {s['snapshot_bytes']:,} |\n"
text+='\nMedian [min,max], n=3 per binary. MiB=1,048,576 bytes.\n\n| Binary | Wall s | User s | Sys s | Peak RSS MiB |\n| --- | ---: | ---: | ---: | ---: |\n'
for name,d in [('W1',base),('W2',new)]:text+=f"| {name} | {cell(d,'wall_seconds')} | {cell(d,'user_seconds')} | {cell(d,'system_seconds')} | {cell(d,'peak_rss_kib',1024)} |\n"
text+=f"\nIncremental median wall changes **{(new['wall_seconds']['median']/base['wall_seconds']['median']-1)*100:+.2f}%**, median RSS **{(new['peak_rss_kib']['median']/base['peak_rss_kib']['median']-1)*100:+.2f}%**. These are this stage's paired artifact observations. The next stage uses the **same W2 SHA** but new samples and another workload; its timings are not pooled to manufacture a larger sample or target pass.\n"
text+='''
Exact core oracle remains the accepted native 6ef dataset: summary object/class/root/reachability/estimated-size counts; million-Node and Node[] histogram; complete max/min-Node fields and primitive long array including 9007199254740993; qualified refs, incoming total 58,826 and valid page; found contiguous raised-budget original-address root path with accepted shortest length; ordered first 20 dominator parent/retained values. No label normalization. This checks meaningful preserved analysis/data, not a proposal to turn analysis off. It is representative, not exhaustive all-object or all-language correctness. No slow NULL aggregate was silently replaced as a query benchmark: that operation belongs to prior P0 evidence, and this phase is explicitly an import-core test.

## Stage 2: three fresh MAT/native workflows

All three MAT parses have private source/index directories and `-data` workspaces, no pre-existing indexes; logs prove dominator calculation. Native has three **new** imports and three new-process filtered histograms. Each yields exactly Node=1,000,000 and Node[]=1; native cores also pass after source deletion/MOVE. MAT flags remain fixed:

```text
-keep_unreachable_objects '-command=histogram ScaleFixture.*'
-format=txt -unzip -limit=100000 org.eclipse.mat.api:query
-vmargs -Xmx2g -XX:ActiveProcessorCount=2 -Djava.awt.headless=true
-Duser.language=en -Duser.country=US
```

Native workflow GNU/observed wall and user/sys are **import + fresh-process histogram sums**; sequential peak RSS is max(import,histogram). MAT covers parse+indexes+dominator/retained+filtered TXT report in one invocation. Native's constituent costs are shown rather than concealing output/process scope differences.

| Pair | Engine | Native import wall s | Native histogram wall s | Workflow GNU wall s | Workflow observed wall s | User s | Sys s | Peak RSS MiB | Required data bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
'''
for s in m['workflows']:
 v=s['metrics'];ni=f"{s['import_metrics']['wall_seconds']:.2f}" if s['engine']=='native' else 'included';nh=f"{s['histogram_metrics']['wall_seconds']:.2f}" if s['engine']=='native' else 'included';size=s.get('snapshot_bytes',s.get('source_plus_index_bytes'))
 text+=f"| {s['pair']+1} | {s['engine']} | {ni} | {nh} | {v['wall_seconds']:.2f} | {v['observed_wall_seconds']:.3f} | {v['user_seconds']:.2f} | {v['system_seconds']:.2f} | {v['peak_rss_kib']/1024:.1f} | {size:,} |\n"
text+='\n| Engine | Workflow wall s | Observed wall s | User s | Sys s | Peak RSS MiB |\n| --- | ---: | ---: | ---: | ---: | ---: |\n'
for name in ['native','mat']:
 d=wf[name];text+=f"| {name} | {cell(d,'wall_seconds')} | {cell(d,'observed_wall_seconds')} | {cell(d,'user_seconds')} | {cell(d,'system_seconds')} | {cell(d,'peak_rss_kib',1024)} |\n"
text+=f"\n**Ratio of workflow medians: {wr:.3f}×.** Paired ratios: {', '.join(f'{x:.3f}×' for x in m['paired_mat_over_native_wall']['workflow'])}. Median paired ratio is {statistics.median(m['paired_mat_over_native_wall']['workflow']):.3f}×, a different statistic; it must not be substituted for the ratio-of-medians to manufacture a >=3× conclusion. One pair is below3×, every pair is above2×. No population/universal guarantee follows.\n"
text+='''
## Stage 3: one semantic-matched representative query

The only authorized extra query is **full-class long-max filtering projecting number**. Reuse each pair's newly generated MAT indexes and native file; three **new processes per engine**, alternating native/MAT then MAT/native then native/MAT. No COUNT substitution, OBJECTS/address shortcut, class subset or single-object lookup. The application class has one million instances and the output is exactly one original numeric value.

```text
MAT:    SELECT n.number FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807L
Native: SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807
```

MAT's tested Java long literal has the `L` suffix; native uses an exact decimal literal and a stable JSON alias. MAT TXT grouped digits are parsed as exact integer text (no float), native must return exact JSON string `9223372036854775807`, no truncation. Every query passes. MAT logs prove reopening parsed heap dumps, so these are subsequent queries, not hidden reimports. Each process still includes JVM/CLI startup, index/file open, whole-class evaluation and TXT/JSON rendering. OS caches are warm/unspecified and no query warmup was added.

| Pair | Engine | GNU wall s | Observed wall s | User s | Sys s | Peak RSS MiB | Exact value |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
'''
for s in m['queries']:
 v=s['metrics'];text+=f"| {s['pair']+1} | {s['engine']} | {v['wall_seconds']:.2f} | {v['observed_wall_seconds']:.3f} | {v['user_seconds']:.2f} | {v['system_seconds']:.2f} | {v['peak_rss_kib']/1024:.2f} | {s['exact_value']} |\n"
text+='\n| Engine | Query wall s | Observed wall s | User s | Sys s | Peak RSS MiB |\n| --- | ---: | ---: | ---: | ---: | ---: |\n'
for name in ['native','mat']:
 d=q[name];text+=f"| {name} | {cell(d,'wall_seconds')} | {cell(d,'observed_wall_seconds')} | {cell(d,'user_seconds')} | {cell(d,'system_seconds')} | {cell(d,'peak_rss_kib',1024)} |\n"
text+=f"\nQuery ratio of medians **{qr:.3f}×**, paired ratios {', '.join(f'{x:.3f}×' for x in m['paired_mat_over_native_wall']['query'])}. Every pair is below2×. Thus the workflow result does **not** establish 2–3× on this representative query, much less all queries.\n"
text+='''
## Comparability and remaining limits

- These are fresh **CLI workflows**, not pure algorithm comparisons. JVM/Eclipse startup/report rendering and native JSON/process counts differ; no subtraction of startup cost is invented. MAT keep-unreachable/root/reference exclusions and Rust's estimated object layout/retained policy differ, while the checked application counts and long field value are exact. Overall physical shallow/retained equality is not claimed.
- Disk includes **MAT source HPROF + every .index/.threads** versus the self-contained native RHEAP001 file, including embedded source and indexes. Excludes report ZIP/TXT/Eclipse workspace/installed binaries/catalog/test copies on both sides. Native is **353.39 MiB** versus MAT about **130.11 MiB**, about **2.72× larger**; this is a clear space disadvantage, not silently called “slight”. These are logical file lengths, not filesystem allocation/compression measurements.
- RSS is the per-process high-water metric, not total machine memory including kernel file cache; no total-RAM or energy claim is made.
- Native first format has no compression/external spilling. Only this real generated ~71 MB HPROF is tested, not production multi-GiB heaps; n=3, shared-host load, code/data cache differences and fixed query order limit generalization/statistics. No W2 flamegraph was sampled during this window; profile-after is a separate analyzer task after CPU release.
- Historical old DuckDB/native/MAT timings and prior P0/W1 results remain separate. Even identical W2 SHAs in the incremental and final-MAT phases are not pooled. Changes in host/cache/disk state can explain inter-phase timing variation; this report does not uniquely attribute all cost to an allocator, LT or a file format.

## Evidence, scripts and preservation

- [W2 incremental runner](optimization_ab.py), [W2 identity](w2-ab-f1b7389-20261212/identity.json), [all W2/W1 samples/ratios/final hashes](w2-ab-f1b7389-20261212/summary.json), [W2 stage status](w2-ab-f1b7389-20261212/status.json).
- [Fresh workflow/query runner](fresh_mat_native.py), [fresh identity/archive/plugin/Java fingerprints](fresh-mat-w2-f1b7389-20261212/identity.json), [fresh workflows](fresh-mat-w2-f1b7389-20261212/workflows.json), [queries](fresh-mat-w2-f1b7389-20261212/queries.json), [fresh summary](fresh-mat-w2-f1b7389-20261212/summary.json), [status](fresh-mat-w2-f1b7389-20261212/status.json). Raw MAT first/reopen logs and exact TXT reports are retained for every command, with native JSON/stdout/stderr/time records.

All nine native files from this window (six incremental plus three fresh workflows), all three new MAT sources/index sets, and all measured results remain host-local under `/tmp/heap-w2-ab-f1b7389-20261212` and `/tmp/heap-fresh-mat-w2-f1b7389-20261212`; compact evidence is committed. CPU window was released immediately after the representative queries, before report/Git work. Original reports/samples and expected values were not edited. No product code, performance threshold, unsupported-query substitution or outlier removal was used to obtain these conclusions.
'''
(R/'tools/validation/W2_FRESH_MAT_REPORT.md').write_text(text)
