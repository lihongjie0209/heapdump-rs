# Native CLI performance and independent functional acceptance

**The frozen native artifact passes this independent functional matrix.** This report includes complete-import wall/CPU/RSS/file bytes **and new-process query costs**, preserving every sample. It is an empirical evaluation of the first native fixed-width-page implementation, not a blanket claim of superiority over MAT or production-scale performance. The old native failed-gate artifact and previous DuckDB experiments remain separate evidence.

Large input (three native samples): import median **5.77 s**, peak RSS median **551.4 MiB**, snapshot **353.39 MiB**. New-process root path median is **0.34 s**; the NULL-field aggregate costs **30.80 s**. General field-query latency is a major measured weakness alongside fast indexed commands.

## Frozen artifacts and environment

- Independently observed native executable length: **8,234,808 bytes**.
- Native source **`6ef8d8a424f7c46be7a15bfa7b22b37fe7eaba8c`**, binary `/root/code/heapdump-rs/var/native-6ef8d8a/heapdump`, SHA-256 **`d059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41`**; supplied build: `tools/build/release.sh; pure Rust release --no-default-features --locked -j2; RHEAP001 heap.heap; reference labels fixed; shared host unrelated compilation remains uncontrolled; root/heap agents paused heavy work`.
- Semantic reference source `e2f079e4f7c0144ea134013d92fa9462718c7d46`, separate executable `/root/code/heapdump-rs/var/frozen-e2f079e/heapdump`, SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`. Old DBs are opened only by this frozen reference executable; **native has no legacy reader requirement**.
- Same three original real JVM dumps; no generation/replacement. Small has 3 Nodes; medium/large have 200,000/1,000,000 Nodes with rooted ring/chain, shared fan-in, primitive arrays and signed long extrema. Full hashes below. Exact binary/input SHA checks run before measurements; final hashes recorded. Build-to-source correspondence is supplied by root, not independently proven by a bit-for-bit rebuild.
- Fixed affinity **CPUs 0,1**, sequential imports and correctness queries. Root/heap agents paused heavy work. **Other projects were compiling on the shared WSL host**; CPU affinity does not isolate memory, I/O, scheduling or other host activity. No unrelated process was modified or killed. Resource/host snapshots are recorded, so changes from historical figures cannot be uniquely attributed to code.
- Warm/unspecified OS cache: input/copy and binary SHA scans precede each import, excluded from timing. No OS cache drop. Every import uses fresh private source, snapshot path and catalog with `reused=false`, and completes page/index/embedded-source publication through process exit. Copy/hash work is excluded from import wall.
- Actual import/query environment has `PATH=/nonexistent`, invalid JAVA_HOME and empty LD_LIBRARY_PATH. Save ldd separately. The candidate is a standalone Linux executable using ordinary system libraries, not a proof of fully static libc or cross-platform operation. Root-reported **105 workspace tests**, fmt/all-target clippy and **9 fault QA checks** were **not** rerun as part of this measurement window.
- First format is **RHEAP001**, fixed-width pages with embedded source; compression/external spilling are **not implemented**. Snapshot logical file length includes embedded source and required native index data, excludes disposable test source/copy/catalog; it is not a measurement of filesystem compression or allocation. A relocated-single-file query gate tests that required data is not hidden in companions.
- Each command has a 300 s process-group timeout. GNU time provides wall/user/sys and peak RSS; external observed wall also retained. GNU time wall has 0.01 s resolution; external Python process-wait overhead inflates short commands. No sample/outlier is discarded. Small/medium n=1 are individual observations; large n=3 gives median/range, **not reliable p95, confidence intervals or production tails**.

| Input | HPROF bytes | SHA-256 |
| --- | ---: | --- |
| small | 5,773,512 | `f702c456a32d2b5734931ff9e9ecfccea0eed031fb1d81270c7ec3eb43bdf8d5` |
| medium | 18,337,347 | `24c1a55a5332593cd6cdf6efd0bc5dad564c320e57c98ff22c9bb2ac1cf0bbfd` |
| large | 71,374,818 | `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273` |

## Complete real CLI imports: every sample

| Scale/run | GNU wall s | User s | Sys s | Observed wall s | Peak RSS MiB | Snapshot bytes | Correctness |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| small/1 | 0.99 | 0.12 | 0.73 | 1.040 | 22.40 | 13,894,317 | pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH |
| medium/1 | 2.53 | 1.21 | 1.18 | 2.559 | 132.95 | 84,796,268 | pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH |
| large/1 | 5.10 | 3.68 | 1.32 | 5.137 | 551.43 | 370,559,654 | pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH |
| large/2 | 6.84 | 4.22 | 1.86 | 6.852 | 551.34 | 370,559,654 | pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH |
| large/3 | 5.77 | 3.68 | 1.91 | 5.800 | 551.39 | 370,559,654 | pass; matches frozen semantics after source deletion with empty catalog/cwd and PATH |

MiB = 1,048,576 bytes. Canonical artifact bytes are measured after import exits, before correctness queries. Source relocation copies are test overhead and not counted as deliverable storage.

| Scale | GNU wall s | User s | Sys s | Peak RSS MiB | Snapshot MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| small | 0.990 (n=1) | 0.120 (n=1) | 0.730 (n=1) | 22.402 (n=1) | 13.251 (n=1) |
| medium | 2.530 (n=1) | 1.210 (n=1) | 1.180 (n=1) | 132.949 (n=1) | 80.868 (n=1) |
| large | 5.770 [5.100, 6.840] (n=3) | 3.680 [3.680, 4.220] (n=3) | 1.860 [1.320, 1.910] (n=3) | 551.391 [551.340, 551.434] (n=3) | 353.393 [353.393, 353.393] (n=3) |

## New-process native query wall: functional calls are included

Extracted from **existing time.json for each measured import**, without new query experiments. Each command starts a new process, opens the relocated snapshot from an empty directory/catalog, executes, renders JSON and exits. These queries run sequentially in a fixed functional order, so cache/order effects remain; this is an end-to-end functional-call timing set, not an isolated engine microbenchmark. They are separate from import time. Each cell is GNU wall seconds; large cells give median [minimum, maximum], with all individual observations next.

| Query | Small | Medium | Large |
| --- | ---: | ---: | ---: |
| Node histogram | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| Object fields | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| OQL Node count | 0.020 (n=1) | 0.170 (n=1) | 0.380 [0.350, 0.390] (n=3) |
| OQL NULL payload count | 0.010 (n=1) | 11.830 (n=1) | 30.800 [26.220, 38.250] (n=3) |
| OQL long-max filter | 0.020 (n=1) | 7.980 (n=1) | 31.320 [25.850, 40.990] (n=3) |
| OQL long-min filter | 0.010 (n=1) | 6.960 (n=1) | 28.950 [27.180, 37.110] (n=3) |
| Address by long-max filter | 0.020 (n=1) | 6.450 (n=1) | 29.810 [21.660, 49.170] (n=3) |
| SQL incoming ref count | 0.130 (n=1) | 0.830 (n=1) | 3.080 [2.810, 4.060] (n=3) |
| Raised-budget root path | 0.010 (n=1) | 0.080 (n=1) | 0.340 [0.310, 0.600] (n=3) |
| Ordered 20 dominators | 0.050 (n=1) | 0.200 (n=1) | 0.940 [0.890, 1.000] (n=3) |
| Primitive long array | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |

External observed wall seconds (includes process-wait observation overhead); 0.00 GNU wall above means timer resolution, not an instantaneous process.

| Query | Small observed wall s | Medium observed wall s | Large observed wall s |
| --- | ---: | ---: | ---: |
| Node histogram | 0.016 (n=1) | 0.018 (n=1) | 0.016 [0.016, 0.016] (n=3) |
| Object fields | 0.022 (n=1) | 0.016 (n=1) | 0.016 [0.016, 0.016] (n=3) |
| OQL Node count | 0.033 (n=1) | 0.225 (n=1) | 0.416 [0.366, 0.416] (n=3) |
| OQL NULL payload count | 0.032 (n=1) | 11.881 (n=1) | 30.854 [26.261, 38.266] (n=3) |
| OQL long-max filter | 0.032 (n=1) | 8.025 (n=1) | 31.325 [25.878, 41.009] (n=3) |
| OQL long-min filter | 0.032 (n=1) | 7.015 (n=1) | 28.990 [27.185, 37.120] (n=3) |
| Address by long-max filter | 0.033 (n=1) | 6.495 (n=1) | 29.867 [21.714, 49.201] (n=3) |
| SQL incoming ref count | 0.165 (n=1) | 0.871 (n=1) | 3.106 [2.825, 4.107] (n=3) |
| Raised-budget root path | 0.036 (n=1) | 0.114 (n=1) | 0.370 [0.366, 0.618] (n=3) |
| Ordered 20 dominators | 0.066 (n=1) | 0.217 (n=1) | 0.968 [0.918, 1.023] (n=3) |
| Primitive long array | 0.019 (n=1) | 0.016 (n=1) | 0.016 [0.016, 0.017] (n=3) |

| Query | Large individual GNU wall s | Large user s | Large sys s | Large peak RSS MiB |
| --- | --- | --- | --- | --- |
| Node histogram | 0.01, 0.0, 0.0 | 0.000 [0.000, 0.000] (n=3) | 0.000 [0.000, 0.000] (n=3) | 6.867 [6.777, 6.871] (n=3) |
| Object fields | 0.0, 0.01, 0.0 | 0.000 [0.000, 0.000] (n=3) | 0.000 [0.000, 0.000] (n=3) | 7.398 [7.262, 7.406] (n=3) |
| OQL Node count | 0.38, 0.39, 0.35 | 0.370 [0.330, 0.380] (n=3) | 0.010 [0.000, 0.010] (n=3) | 7.199 [7.043, 7.453] (n=3) |
| OQL NULL payload count | 30.8, 38.25, 26.22 | 30.310 [25.900, 37.180] (n=3) | 0.390 [0.300, 0.620] (n=3) | 9.004 [8.922, 9.004] (n=3) |
| OQL long-max filter | 40.99, 31.32, 25.85 | 31.020 [25.630, 39.850] (n=3) | 0.270 [0.180, 0.660] (n=3) | 9.273 [9.094, 9.367] (n=3) |
| OQL long-min filter | 37.11, 28.95, 27.18 | 28.710 [27.030, 36.690] (n=3) | 0.200 [0.130, 0.350] (n=3) | 9.137 [9.023, 9.172] (n=3) |
| Address by long-max filter | 49.17, 29.81, 21.66 | 29.510 [21.500, 42.950] (n=3) | 0.210 [0.160, 4.120] (n=3) | 9.223 [9.035, 9.266] (n=3) |
| SQL incoming ref count | 2.81, 4.06, 3.08 | 2.800 [2.680, 3.790] (n=3) | 0.140 [0.130, 0.240] (n=3) | 8.543 [8.461, 8.562] (n=3) |
| Raised-budget root path | 0.34, 0.6, 0.31 | 0.200 [0.190, 0.390] (n=3) | 0.140 [0.100, 0.200] (n=3) | 26.645 [26.562, 26.738] (n=3) |
| Ordered 20 dominators | 0.94, 0.89, 1.0 | 0.850 [0.850, 0.940] (n=3) | 0.060 [0.040, 0.080] (n=3) | 33.461 [33.438, 33.660] (n=3) |
| Primitive long array | 0.0, 0.01, 0.0 | 0.000 [0.000, 0.000] (n=3) | 0.000 [0.000, 0.000] (n=3) | 7.301 [7.250, 7.438] (n=3) |

### Complete native query-call timing inventory

Every recorded non-import native command is included below, including helper lookups and path-edge validation. A dash means the command is not part of the functional path for that scale. These are GNU wall seconds; repeated large calls show median/range, not p95.

| Command tag | Small | Medium | Large |
| --- | ---: | ---: | ---: |
| array | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| array-owner | 0.010 (n=1) | — | — |
| array-owner-fields | 0.010 (n=1) | — | — |
| dominators | 0.050 (n=1) | 0.200 (n=1) | 0.940 [0.890, 1.000] (n=3) |
| fields | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| histogram | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| incoming-total | 0.130 (n=1) | 0.830 (n=1) | 3.080 [2.810, 4.060] (n=3) |
| info | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.000] (n=3) |
| long-max | 0.020 (n=1) | 7.980 (n=1) | 31.320 [25.850, 40.990] (n=3) |
| long-min | 0.010 (n=1) | 6.960 (n=1) | 28.950 [27.180, 37.110] (n=3) |
| node-count | 0.020 (n=1) | 0.170 (n=1) | 0.380 [0.350, 0.390] (n=3) |
| null-count | 0.010 (n=1) | 11.830 (n=1) | 30.800 [26.220, 38.250] (n=3) |
| path-edge-0 | 0.130 (n=1) | 0.890 (n=1) | 3.100 [2.720, 3.880] (n=3) |
| path-edge-1 | 0.120 (n=1) | 0.790 (n=1) | 3.330 [3.250, 3.380] (n=3) |
| path-edge-2 | 0.110 (n=1) | 0.760 (n=1) | 3.320 [3.160, 4.130] (n=3) |
| path-raised | 0.010 (n=1) | 0.080 (n=1) | 0.340 [0.310, 0.600] (n=3) |
| refs-in | 0.010 (n=1) | 0.000 (n=1) | 0.010 [0.000, 0.010] (n=3) |
| refs-out | 0.010 (n=1) | 0.010 (n=1) | 0.000 [0.000, 0.010] (n=3) |
| summary | 0.020 (n=1) | 0.030 (n=1) | 0.030 [0.030, 0.040] (n=3) |
| target | 0.020 (n=1) | 6.450 (n=1) | 29.810 [21.660, 49.170] (n=3) |

Do not infer that fast import guarantees fast general queries. The histogram/field/path commands and general OQL/SQL interpreter exercise different work. Any slow Node/NULL/incoming-count/dominator call above is retained alongside fast commands. Root path uses `--max-visited 2000000` and must actually finish; an incomplete default-budget search is never counted as success.

## Current frozen-reference query observations: separate n=1 context

These old-binary queries were recorded while collecting exact semantic expectations, **not** while rerunning old imports. They are listed so potential native query regressions are visible. Each is one new process per scale, executed before native imports with different DB/cache representation and order. Do not pool them with native n=3 or treat them as a balanced interleaved A/B.

| Query | Frozen small GNU wall s | Frozen medium GNU wall s | Frozen large GNU wall s |
| --- | ---: | ---: | ---: |
| Node histogram | 0.09 (n=1) | 0.09 (n=1) | 0.17 (n=1) |
| Object fields | 0.09 (n=1) | 0.07 (n=1) | 0.11 (n=1) |
| OQL Node count | 0.10 (n=1) | 0.13 (n=1) | 0.69 (n=1) |
| OQL NULL payload count | 0.14 (n=1) | 0.36 (n=1) | 2.06 (n=1) |
| OQL long-max filter | 0.10 (n=1) | 0.37 (n=1) | 1.62 (n=1) |
| OQL long-min filter | 0.13 (n=1) | 0.53 (n=1) | 1.65 (n=1) |
| Address by long-max filter | 0.10 (n=1) | 0.36 (n=1) | 2.38 (n=1) |
| SQL incoming ref count | 0.08 (n=1) | 0.11 (n=1) | 0.15 (n=1) |
| Raised-budget root path | 0.14 (n=1) | 0.92 (n=1) | 9.15 (n=1) |
| Ordered 20 dominators | 0.06 (n=1) | 0.10 (n=1) | 0.11 (n=1) |
| Primitive long array | 0.09 (n=1) | 0.10 (n=1) | 0.11 (n=1) |

The measured tradeoff is concrete: large native import median **5.77 s**, RSS **551.4 MiB**, file **353.39 MiB**; raised path median **0.34 s**, but NULL field-count median **30.80 s** and generic SQL incoming-count median **3.08 s**. The frozen-reference single observations were NULL **2.06 s** and raised path **9.15 s**. This unbalanced context shows both query benefits and regressions worth preserving, rather than a uniform engine speedup. It does not isolate a cause or establish statistically significant ratios.

## Functional acceptance and source independence

Every native import's private HPROF is deleted. **Only its snapshot file** is copied into a fresh empty directory; a new process then queries its absolute path with an empty catalog and empty PATH. Native DB `info` must match the original source SHA. Raw JSON, commands and exact normalized signatures are saved for each run. No reference-label normalization is permitted.

The exact gate covers: global object/class/root/reachable/unreachable counts and estimated shallow bytes; full application histogram counts/original class IDs; Node and NULL aggregates; exact signed long extrema and JSON string encoding; three/four complete named fields with declaring-class/original-address values; exact long array including **9007199254740993** for scale fixtures; outbound references with **declaring-class-qualified labels**; total incoming refs and page status; complete raised-budget shortest root path with root/node/edge continuity and each edge confirmed in persisted refs; and the first 20 dominator rows ordered by original object ID with exact parent/retained values. Field/ref row order and valid equally short root ties may differ, but semantic values and shortest length must match. This is representative correctness, not an exhaustive all-object or full-MAT-compatibility proof.

Shallow/retained bytes are compared to the **same old Rust estimated layout**, not asserted equal to MAT's physical sizes/reference policies. Hidden/static label tests reported by root are supplementary; these real fixtures directly test the observed instance-label regression. Static/hidden exhaustive independent coverage is not claimed. Native plain field-chain/IN/LIKE/Long query-language breadth is not requalified beyond this specific matrix.

Recorded status: **`complete`**; accepted native runs: **5**. All planned imports, source-independent queries and frozen semantic signatures pass. Final artifact hashes remain unchanged.

## Historical import/storage context: not current A/B samples

The following numbers come **only from the previous independent Rust/MAT report**, on the same HPROF bytes but earlier binaries, host state, output/root policies and cache context. MAT retains unreachable objects; Rust layout/reference policies differ, MAT renders TXT whereas Rust emits JSON. These are labeled historical values, not simultaneous controls or an equal-algorithm comparison. No new MAT workload was run. Do not pool these with native samples or derive a universal performance-superiority claim.

| Input | Historical old Rust import s / RSS MiB / DB MiB | Historical MAT first-run s / RSS MiB / source+indexes MiB |
| --- | ---: | ---: |
| small | 0.917 / 153.5 / 21.26 | 2.500 / 265.8 / 7.41 |
| medium | 5.337 / 623.8 / 135.51 | 3.803 / 418.6 / 30.78 |
| large | 25.432 / 2269.1 / 584.76 | 7.339 / 648.9 / 130.11 |

[Original report and full caveats](../../docs/COMPARISON_REPORT.md). [Prior deferred-secondary-index A/B regression](INDEX_AB_RESULT_D4DF122.md) and [old native 0692c84 failed gate](NATIVE_0692C84_FAILED_GATE.md) are separate artifacts; their samples are not reused as new native successes.

## Limits, interpretation and evidence

This is the first native full-artifact result: parser compact representation, dense LT, native file/index layout, direct inbound BFS and independent IR interpreter all changed. End-to-end totals cannot uniquely attribute a change to one subsystem. Fixed-width format v1 lacks compression and external spilling. No production trace/multi-GiB dump, cold-cache replication, reliable tail distribution, cross-platform test, full weak-policy performance test, native cancellation/crash-fault rerun or concurrency throughput experiment is included. General SQL/OQL query costs must be assessed separately from built-in indexed commands using the recorded tables; unsupported operations must not be silently approximated.

[Runner](native_validation.py), [identity](native-6ef8d8a-20261212/identity.json), [all native import samples](native-6ef8d8a-20261212/imports.json), [acceptance status](native-6ef8d8a-20261212/status.json), [ldd](native-6ef8d8a-20261212/native-ldd.txt), [shared-host start](native-6ef8d8a-20261212/shared-host-start.json). [Complete summary/final hashes](native-6ef8d8a-20261212/summary.json). All individual commands, stdout/stderr/time.json and reference/native signatures reside in `native-6ef8d8a-20261212/`; DB/source-copy test artifacts remain under `/tmp/heap-native-validation-6ef8d8a-20261212`. Original reports/evidence were not modified. No new experiment was added to obtain this report: query tables reuse already-collected functional timings.
