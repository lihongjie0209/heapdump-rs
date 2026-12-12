# Q1 / W3 / P1 independent incremental protocol

Root explicitly opened the CPU window only after all candidates/build tests completed. No fresh MAT, large-dump download, profile sampling or extrapolation to a 10 GB heap is authorized in this window. Only new `tools/validation/` files are owned; existing reports/data are preserved.

## Space and storage feasibility

Initial read-only checks: root `/dev/sdd` ext4 had 3,415,371,776 bytes available; cache `/dev/sde` ext4 mounted at `/mnt/wsl-cache` had 69,663,731,712 bytes available (about 64.9 GiB). Twelve new W3/P1 canonical files at the accepted 370,559,654-byte reference size total 4,446,715,848 bytes, about 4.14 GiB. A 6 GiB planning allowance covers those files, one active ~71 MB private source, metadata and headroom. No old file is deleted to make space.

Q1 reads the **same immutable existing native DB on original root ext4** with both executables. Its scratch/catalog may be on cache; the query data file is not moved/copied/rebuilt. New W3/P1 imports use private scratch under `/mnt/wsl-cache/heapdump-rs/benchmarks`, with **both arms' private HPROF copies, catalogs, outputs and unique-file MOVE destinations on that same cache filesystem within each stage**. Input copying/hash scans are outside timed imports. Recheck disk before every import, reserve remaining artifacts/current source/512 MiB headroom, stop on insufficiency and retain all data.

This is a storage change from previous root-ext4 import measurements. Therefore **do not causally compare absolute import wall across filesystems**, pool old data, or label a storage-induced difference a product speedup/regression. Each paired stage provides an internal same-filesystem comparator; report the new environment and shared load. A later fresh MAT comparison would need its own explicit window on matching storage; no old MAT ratio is refreshed here.

## Frozen artifacts and exact stage boundaries

| Stage | Baseline | Candidate |
| --- | --- | --- |
| Q1 queries | W2 `f1b738976ea51a6726952121a50698bb34673686`, SHA `975b7158f074d3a89a02cc7c44e780fe1f544666c3e4fffb6f99c7c5c1cb50b7` | Q1 `e67df6ee54e15faa7f79719f89186c6f5bdc38f1`, SHA `370b32e61ba59e684435b3309ff65e712cff305505392b0961bee64e235aef26` |
| W3 imports | Same frozen Q1 | W3 `6dabc780c0bf2e8f5113b2d9248821ca5451b886`, SHA `701046f62e381bb75c6e68535146930d002c6b4b985e59c7f17d748787395ac7` |
| P1 imports | Same frozen W3 | P1 `fe262941c83b7c7ddc2764d321804d9950d40312`, SHA `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a` |

Binaries are root-frozen in `/root/code/heapdump-rs/var/perf-{stage}-{shortsha}/heapdump`; root supplied 112 passing workspace tests, fmt and all-target clippy. These quality suites are not rerun during measurement. W3's accompanying docs-only `841474a` has no product difference per root; it is not substituted for the provided product source/SHA. Build/source correspondence is supplied by root, while actual binary hashes are checked before and after execution.

Original real input remains `/tmp/heap-independent-validation-20261212/large.hprof`, 71,374,818 bytes, SHA `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`. No fixture regeneration. Q1 database remains `/tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/independent-cwd/heap.heap`; whole-file SHA must stay unchanged.

## Measurements and gates

Use the inspected [optimization_ab.py](optimization_ab.py), with explicit stage baseline path/SHA/source; no changes to the accepted expected values. Fixed CPUs0,1; sequential alternating A/B, B/A, A/B; warm SHA scans, no cache flush; new process per invocation; 300-second process-group timeout. Record GNU and observed wall/user/sys/peak RSS and all individual samples, medians/ranges and paired ratios. Shared unrelated load remains uncontrolled. Keep all slower outcomes; n=3 is not stable p95 or statistical significance.

Q1 (`--mode p0`): NULL and full-class long-max query, each binary three paired samples on the identical existing snapshot, exact untruncated output strings `984375` and `9223372036854775807`. No OBJECTS/address shortcut. This is a query-stage increment, not an import or fresh MAT proof.

W3/P1 (`--mode w1`): six fresh complete CLI imports per stage, new private input/catalog/file, `reused=false`, record closed file bytes and RHEAP001. Delete private source, MOVE the unique snapshot into an empty independent directory, query through its absolute path/new empty catalog/empty PATH. Retain **all twelve final files**. Measure complete import/analysis/index/embedded-source publication, not a stage-only harness.

Exact core comparisons use the established accepted reference: source SHA, global counts/estimated sizes, million-Node and Node[] histogram; complete max-Node/adjacent min-Node fields; long array with min/max and 9007199254740993; qualified outgoing refs/incoming total58,826/page; found contiguous raised-budget path at original address and accepted shortest length; ordered first20 dominator parent/retained rows. No ref-label normalization, no field-value rounding. Full slow OQL aggregate scans are Q1's separately timed gate rather than silently pooled with each import. Stop/report critical mismatches; preserve failed/partial evidence.

## Reporting

Three separate run-specific directories and tables; **never pool candidate SHAs or stage samples**, even when a previous candidate becomes the next baseline. Identify root-vs-cache storage, same-device checks for every import artifact, disk before each run, runtime flags, exact output/core status and final hashes. Preserve all original reports and prior rejected observations. Goals remain absolute around3s/300MiB and a separately measured query2x target; report observations without promising them or using historical MAT as a current control. No prediction for a proposed public ~10GB source is justified by this ~71MB generated JVM dump.

Send each stage's first available pair and completion promptly to root. Root/other heap agents are paused until CPU release; no downloads during the window. After Q1,W3,P1 finish (or a critical blocker stops them), release CPU before report/Git work, then provide owned commit SHA and wait.
