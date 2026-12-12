# Local Q1 / W3 / P1 incremental results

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

## Q1: W2 versus Q1

Each exact untruncated output is the string984375 (NULL count) or9223372036854775807 (long-max projection). Same class-wide commands as prior protocol, no OBJECTS shortcut.

| Pair | Operation | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | null-count | W2 | 7.63 | 7.678 | 5.16 | 1.16 | 7,356 |
| 1 | null-count | Q1 | 4.27 | 4.288 | 2.87 | 0.83 | 7,492 |
| 1 | long-max | W2 | 7.61 | 7.624 | 5.87 | 1.02 | 7,568 |
| 1 | long-max | Q1 | 5.94 | 5.967 | 3.39 | 1.16 | 7,868 |
| 2 | null-count | Q1 | 4.40 | 4.439 | 2.69 | 0.92 | 7,432 |
| 2 | null-count | W2 | 7.06 | 7.103 | 5.20 | 1.21 | 7,692 |
| 2 | long-max | Q1 | 4.27 | 4.305 | 3.15 | 0.70 | 7,728 |
| 2 | long-max | W2 | 9.19 | 9.223 | 5.91 | 1.40 | 7,488 |
| 3 | null-count | W2 | 9.17 | 9.208 | 5.43 | 1.77 | 7,408 |
| 3 | null-count | Q1 | 4.66 | 4.669 | 2.98 | 0.97 | 7,396 |
| 3 | long-max | W2 | 7.51 | 7.540 | 5.68 | 1.14 | 7,588 |
| 3 | long-max | Q1 | 4.08 | 4.095 | 3.16 | 0.64 | 7,704 |

Medians [min,max], n=3 per operation/arm. MiB=1,048,576bytes.

| Operation | Version | GNU wall s | User s | Sys s | Peak RSS MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| long-max | W2 | 7.610 [7.510, 9.190] | 5.870 [5.680, 5.910] | 1.140 [1.020, 1.400] | 7.391 [7.312, 7.410] |
| null-count | W2 | 7.630 [7.060, 9.170] | 5.200 [5.160, 5.430] | 1.210 [1.160, 1.770] | 7.234 [7.184, 7.512] |
| long-max | Q1 | 4.270 [4.080, 5.940] | 3.160 [3.150, 3.390] | 0.700 [0.640, 1.160] | 7.547 [7.523, 7.684] |
| null-count | Q1 | 4.400 [4.270, 4.660] | 2.870 [2.690, 2.980] | 0.920 [0.830, 0.970] | 7.258 [7.223, 7.316] |

| Operation | Pair | Baseline/candidate GNU wall ratio |
| --- | --- | ---: |
| long-max | 1 | 1.281× |
| long-max | 2 | 2.152× |
| long-max | 3 | 1.841× |
| null-count | 1 | 1.787× |
| null-count | 2 | 1.605× |
| null-count | 3 | 1.968× |

long-max: ratio of medians **1.782×**, median paired ratio **1.841×**. Neither statistic is substituted for the other to select a stronger claim.

null-count: ratio of medians **1.734×**, median paired ratio **1.787×**. Neither statistic is substituted for the other to select a stronger claim.

[Identity](q1-ab-e67df6e-20261212/identity.json), [complete samples/distributions/final hashes](q1-ab-e67df6e-20261212/summary.json), [completion status](q1-ab-e67df6e-20261212/status.json).

## W3: Q1 versus W3

Six true complete imports, new private source/catalog/output, reused=false, RHEAP001. Delete private source then MOVE unique file into empty independent directory; direct-path queries/new empty catalog/cwd/PATH; all six final files retained. No duplicate test copies. Every snapshot is370,559,647bytes (logical file length, not filesystem allocation).

| Pair | Operation | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | import | Q1 | 12.66 | 12.680 | 3.96 | 5.84 | 270,228 |
| 1 | import | W3 | 10.42 | 10.466 | 3.67 | 5.10 | 270,236 |
| 2 | import | W3 | 9.60 | 9.638 | 3.27 | 5.20 | 270,204 |
| 2 | import | Q1 | 11.10 | 11.167 | 3.53 | 5.68 | 270,296 |
| 3 | import | Q1 | 6.78 | 6.807 | 3.38 | 3.01 | 270,400 |
| 3 | import | W3 | 4.57 | 4.595 | 2.23 | 1.57 | 270,220 |

Medians [min,max], n=3 per operation/arm. MiB=1,048,576bytes.

| Operation | Version | GNU wall s | User s | Sys s | Peak RSS MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| import | Q1 | 11.100 [6.780, 12.660] | 3.530 [3.380, 3.960] | 5.680 [3.010, 5.840] | 263.961 [263.895, 264.062] |
| import | W3 | 9.600 [4.570, 10.420] | 3.270 [2.230, 3.670] | 5.100 [1.570, 5.200] | 263.887 [263.871, 263.902] |

| Operation | Pair | Baseline/candidate GNU wall ratio |
| --- | --- | ---: |
| import | 1 | 1.215× |
| import | 2 | 1.156× |
| import | 3 | 1.484× |

import: ratio of medians **1.156×**, median paired ratio **1.215×**. Neither statistic is substituted for the other to select a stronger claim.

[Identity](w3-ab-6dabc78-20261212/identity.json), [complete samples/distributions/final hashes](w3-ab-6dabc78-20261212/summary.json), [completion status](w3-ab-6dabc78-20261212/status.json).

## P1: W3 versus P1

Six true complete imports, new private source/catalog/output, reused=false, RHEAP001. Delete private source then MOVE unique file into empty independent directory; direct-path queries/new empty catalog/cwd/PATH; all six final files retained. No duplicate test copies. Every snapshot is370,559,647bytes (logical file length, not filesystem allocation).

| Pair | Operation | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | import | W3 | 7.57 | 7.584 | 3.34 | 3.72 | 270,404 |
| 1 | import | P1 | 7.24 | 7.260 | 3.51 | 3.42 | 270,092 |
| 2 | import | P1 | 6.33 | 6.363 | 3.18 | 2.76 | 270,152 |
| 2 | import | W3 | 11.76 | 11.807 | 3.75 | 6.02 | 270,108 |
| 3 | import | W3 | 12.87 | 12.887 | 3.55 | 6.89 | 270,224 |
| 3 | import | P1 | 12.45 | 12.484 | 3.79 | 5.03 | 270,196 |

Medians [min,max], n=3 per operation/arm. MiB=1,048,576bytes.

| Operation | Version | GNU wall s | User s | Sys s | Peak RSS MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| import | W3 | 11.760 [7.570, 12.870] | 3.550 [3.340, 3.750] | 6.020 [3.720, 6.890] | 263.891 [263.777, 264.066] |
| import | P1 | 7.240 [6.330, 12.450] | 3.510 [3.180, 3.790] | 3.420 [2.760, 5.030] | 263.820 [263.762, 263.863] |

| Operation | Pair | Baseline/candidate GNU wall ratio |
| --- | --- | ---: |
| import | 1 | 1.046× |
| import | 2 | 1.858× |
| import | 3 | 1.034× |

import: ratio of medians **1.624×**, median paired ratio **1.046×**. Neither statistic is substituted for the other to select a stronger claim.

[Identity](p1-ab-fe26294-20261212/identity.json), [complete samples/distributions/final hashes](p1-ab-fe26294-20261212/summary.json), [completion status](p1-ab-fe26294-20261212/status.json).

## Functional scope and preservation

Import cores match the accepted native reference and each stage's fast frozen-baseline preflight: source SHA; global object/class/root/reachable/unreachable counts/estimated sizes; exact million-Node and Node[] histogram; complete max/min-Node fields and array min/max/9007199254740993; fully qualified outgoing refs/incoming58,826/page; found contiguous raised-budget path at original target and accepted shortest length; ordered first20 dominator parent/retained values. No ref-label normalization or value rounding. This is core data/analysis acceptance, not exhaustive all-object, all-language or crash-fault requalification. Slow full OQL aggregate scans are measured in Q1, not secretly included/replaced in the import comparisons.

All12 new files are under `/mnt/wsl-cache/heapdump-rs/benchmarks/{w3-ab-6dabc78-20261212,p1-ab-fe26294-20261212}`. The previous root-ext4 snapshots/reports remain intact. Device checks distinguish `/dev/sde` cache from `/dev/sdd` root. All stage binaries and shared DB hash are unchanged at completion. No MAT sample or earlier-stage baseline observation is reused as a current control.

## Move to home-ubuntu

Local work is complete and local CPU released; no further local heavy measurement. Root transferred the frozen final binary/input/dependencies and explicitly assigned the remote experiment to the parser agent under tools/remote-validation and docs/HOME_UBUNTU_VALIDATION.md. This validation agent did not execute SSH or a remote workload and will not duplicate that owner. Uncommitted migration drafts were withdrawn, not included as a second implementation. Remote measurements require independent host/storage/build/runtime identities and new result directories; no local/remote pooling or causal cross-machine timing claim.

Root reports no verified public8–12GB source and no10GB download/generation in this local task. More RAM or a proposed object-dense memory estimate is not evidence of10GB success. No extrapolation from this71MB corpus is made.
