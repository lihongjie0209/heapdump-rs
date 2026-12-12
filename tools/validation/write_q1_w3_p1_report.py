#!/usr/bin/env python3
"""Offline report renderer for the finished, separate local microstages."""
import json
from pathlib import Path
import statistics

R=Path(__file__).resolve().parents[2]
labels=[('Q1','q1-ab-e67df6e-20261212','W2','Q1'),('W3','w3-ab-6dabc78-20261212','Q1','W3'),('P1','p1-ab-fe26294-20261212','W3','P1')]
data={name:json.loads((R/'tools/validation'/directory/'summary.json').read_text()) for name,directory,_,_ in labels}
text='''# Local Q1 / W3 / P1 incremental results

**All authorized local measurements passed:** Q1's12 exact query outputs, W3's6 fresh import cores and P1's6 fresh import cores. No sample was dropped. Local P1 finished at2026-12-12 10:17:04UTC; CPU was released before report/Git work. No further local heavy task, MAT run or dataset download was started.

## Interpretation before numbers

- Q1 versus W2 uses the **same unchanged existing native DB on root ext4**, three paired samples per NULL/full-class long-max command.
- W3 versus Q1 and P1 versus W3 use **new source/catalog/output/MOVE directories on cache ext4 for BOTH arms within each stage**. This changes storage from historical root-ext4 imports. **No causal comparison of absolute times across filesystems** is valid; no stage or SHA is pooled.
- P1 timings are noisy: two pairs improve wall by only0.33/0.42s, one by5.43s. The ratio-of-medians looks much stronger than the median paired ratio. Report both; do not present the former as stable causal performance gain.
- Absolute3-second import is not achieved in this cache environment. RSS remains about264MiB, below300. No new MAT comparison was authorized; query2× versus MAT is not established by a comparison against W2. No10GB input was verified/tested here and no scalability extrapolation is justified.

## Identity and environment

| Artifact | Exact source | SHA-256 |
| --- | --- | --- |
| W2 | `f1b738976ea51a6726952121a50698bb34673686` | `975b7158f074d3a89a02cc7c44e780fe1f544666c3e4fffb6f99c7c5c1cb50b7` |
| Q1 | `e67df6ee54e15faa7f79719f89186c6f5bdc38f1` | `370b32e61ba59e684435b3309ff65e712cff305505392b0961bee64e235aef26` |
| W3 | `6dabc780c0bf2e8f5113b2d9248821ca5451b886` | `701046f62e381bb75c6e68535146930d002c6b4b985e59c7f17d748787395ac7` |
| P1 | `fe262941c83b7c7ddc2764d321804d9950d40312` | `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a` |

W3 docs-only841474a is root-described as no product difference and is not substituted for the provided product identity. Root reported final112 workspace tests/fmt/all-target clippy; these were not rerun in this timing window. Binary hashes are independently checked before/after measurements; build/source mapping is supplied by root rather than reproduced bit-for-bit.

Original real million-Node HPROF71,374,818bytes, SHA `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`. Existing Q1-query DB `/tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/independent-cwd/heap.heap` stays byte-identical. No fixture regeneration.

Fixed CPUs0,1, sequential A/B,B/A,A/B; P0-mode reused only as the generic query runner for Q1, W1-mode as generic import runner for W3/P1. Explicit baseline source/SHA overrides prevent testing against old default6ef by mistake. Every command starts a fresh process,300s timeout/process-group termination, empty PATH/invalid JAVA_HOME/empty LD_LIBRARY_PATH. SHA scans warm inputs outside timing; no cache drop. Shared unrelated load remains uncontrolled; root/heap agents paused heavy work. GNU wall/user/sys/RSS and observed wall retained; n=3 is not reliable p95 or statistical significance.

Space precheck: root `/dev/sdd` ext4 available3,415,371,776bytes; cache `/dev/sde` ext4 available69,663,731,712bytes (~64.9GiB). Twelve retained canonical snapshots need about4.14GiB;6GiB planning allowance covers source/headroom. All per-import disk guards passed. Private source copying root→cache is excluded from timing; actual timed import source/output is cache-local for both arms. No old file deleted.
'''
for name,directory,base,candidate in labels:
 s=data[name]
 text+=f'\n## {name}: {base} versus {candidate}\n\n'
 if name=='Q1':
  text+='Each exact untruncated output is the string984375 (NULL count) or9223372036854775807 (long-max projection). Same class-wide commands as prior protocol, no OBJECTS shortcut.\n\n'
 else:
  text+='Six true complete imports, new private source/catalog/output, reused=false, RHEAP001. Delete private source then MOVE unique file into empty independent directory; direct-path queries/new empty catalog/cwd/PATH; all six final files retained. No duplicate test copies. Every snapshot is370,559,647bytes (logical file length, not filesystem allocation).\n\n'
 text+='| Pair | Operation | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB |\n| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |\n'
 for x in s['samples']:
  m=x['metrics'];text+=f"| {x['pair']+1} | {x['operation']} | {base if x['version']=='baseline' else candidate} | {m['wall_seconds']:.2f} | {m['observed_wall_seconds']:.3f} | {m['user_seconds']:.2f} | {m['system_seconds']:.2f} | {m['peak_rss_kib']:,} |\n"
 text+='\nMedians [min,max], n=3 per operation/arm. MiB=1,048,576bytes.\n\n| Operation | Version | GNU wall s | User s | Sys s | Peak RSS MiB |\n| --- | --- | ---: | ---: | ---: | ---: |\n'
 for version in ['baseline','candidate']:
  for op,d in s['distributions'][version].items():
   def cell(k,f=1):
    v=d[k];return f"{v['median']/f:.3f} [{v['minimum']/f:.3f}, {v['maximum']/f:.3f}]"
   text+=f"| {op} | {base if version=='baseline' else candidate} | {cell('wall_seconds')} | {cell('user_seconds')} | {cell('system_seconds')} | {cell('peak_rss_kib',1024)} |\n"
 text+='\n| Operation | Pair | Baseline/candidate GNU wall ratio |\n| --- | --- | ---: |\n'
 for x in s['paired_ratios']:text+=f"| {x['operation']} | {x['pair']+1} | {x['baseline_over_candidate_wall']:.3f}× |\n"
 for op in s['distributions']['baseline']:
  old=s['distributions']['baseline'][op]['wall_seconds']['median'];new=s['distributions']['candidate'][op]['wall_seconds']['median'];rat=[x['baseline_over_candidate_wall'] for x in s['paired_ratios'] if x['operation']==op]
  text+=f"\n{op}: ratio of medians **{old/new:.3f}×**, median paired ratio **{statistics.median(rat):.3f}×**. Neither statistic is substituted for the other to select a stronger claim.\n"
 text+=f"\n[Identity]({directory}/identity.json), [complete samples/distributions/final hashes]({directory}/summary.json), [completion status]({directory}/status.json).\n"
text+='''
## Functional scope and preservation

Import cores match the accepted native reference and each stage's fast frozen-baseline preflight: source SHA; global object/class/root/reachable/unreachable counts/estimated sizes; exact million-Node and Node[] histogram; complete max/min-Node fields and array min/max/9007199254740993; fully qualified outgoing refs/incoming58,826/page; found contiguous raised-budget path at original target and accepted shortest length; ordered first20 dominator parent/retained values. No ref-label normalization or value rounding. This is core data/analysis acceptance, not exhaustive all-object, all-language or crash-fault requalification. Slow full OQL aggregate scans are measured in Q1, not secretly included/replaced in the import comparisons.

All12 new files are under `/mnt/wsl-cache/heapdump-rs/benchmarks/{w3-ab-6dabc78-20261212,p1-ab-fe26294-20261212}`. The previous root-ext4 snapshots/reports remain intact. Device checks distinguish `/dev/sde` cache from `/dev/sdd` root. All stage binaries and shared DB hash are unchanged at completion. No MAT sample or earlier-stage baseline observation is reused as a current control.

## Move to home-ubuntu

Local work is complete and local CPU released; no further local heavy measurement. Root transferred the frozen final binary/input/dependencies and explicitly assigned the remote experiment to the parser agent under tools/remote-validation and docs/HOME_UBUNTU_VALIDATION.md. This validation agent did not execute SSH or a remote workload and will not duplicate that owner. Uncommitted migration drafts were withdrawn, not included as a second implementation. Remote measurements require independent host/storage/build/runtime identities and new result directories; no local/remote pooling or causal cross-machine timing claim.

Root reports no verified public8–12GB source and no10GB download/generation in this local task. More RAM or a proposed object-dense memory estimate is not evidence of10GB success. No extrapolation from this71MB corpus is made.
'''
(R/'tools/validation/Q1_W3_P1_RESULTS.md').write_text(text)
