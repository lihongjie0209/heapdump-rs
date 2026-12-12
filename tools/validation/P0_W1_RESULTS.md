# Independent P0 / W1 results

**P0 materially improves the tested field queries; W1 reduces import RSS but has no clear import speed gain.** P0 median NULL wall improves **7.95×** and long-max **8.81×** versus frozen 6ef. W1 versus its correct incremental P0 baseline changes median wall **-0.37%** and median peak RSS **-27.15%**. All exact query outputs and import core signatures pass. No sample, including the slower W1 pair, was dropped.

## Goals versus observations

| Goal | Current observation | Status |
| --- | --- | --- |
| Million-Node complete import around 3 seconds | W1 median 5.35 s, range 5.28–5.80 s | Not achieved by this candidate |
| Import peak RSS around 300 MiB | W1 median 401.5 MiB | Reduced, target not achieved |
| Fresh MAT/native ratio >=2×, ideally >=3× | MAT was **not run** in this CPU window | Unmeasured; historical MAT cannot establish it |
| Slightly larger disk acceptable | All W1/P0 fresh snapshots 370,559,647 bytes (353.39 MiB) | Numeric tolerance unspecified; no automatic acceptance |

Query wall near 3 seconds is **not** a 3-second import result. Approximate goal tolerances remain user/root decisions. W2 owned-consumption work is a future separate artifact/experiment; no outcome is inferred for it.

## Artifacts, input and protocol

| Role | Source | Binary SHA-256 |
| --- | --- | --- |
| 6ef baseline for P0 queries | `6ef8d8a424f7c46be7a15bfa7b22b37fe7eaba8c` | `d059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41` |
| P0 buffer-only / W1 import baseline | `54e0f53f29222205bb585ae6d48053dcc0357449` | `feb8d5618a7e80ccd6a95c8de6e353fe5f3e71158694dcde5115b5f6ef23df1c` |
| W1=P0+import staging/get reuse | `b684ff4805eee49c96f2b6219138ef8f167282fe` | `8b189ba292104ccc7789c584bda9d58889a5aedb465377f388b6f5b3ab0a8f6f` |

Root supplied same `tools/build/release.sh` release/no-default-features configuration with no schema, policy or thread change. Build/source correspondence is supplied by root, not independently proven by reproducible builds. Root reported P0 106 tests, W1 107 tests and fmt/clippy; these suites were not rerun in the measurement window.

Original real million-Node input `/tmp/heap-independent-validation-20261212/large.hprof`, **71,374,818 bytes**, SHA-256 `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`. Same dump, no Java generation. Existing native 6ef snapshot is shared byte-for-byte between P0 query binaries and source-SHA-validated; its whole-file hash is unchanged at completion. W1 uses fresh catalogs, private source copies and six new outputs, `reused=false`.

Fixed CPUs **0,1**, sequential commands, order A B / B A / A B. P0 applies that order to each query in each pair; W1 applies it to imports. SHA scans warm input/snapshot/binary pages outside timing; no OS cache drop or cold-cache claim. Empty PATH, invalid JAVA_HOME and empty LD_LIBRARY_PATH for actual product commands. Commands time out at 300 seconds with process-group termination. GNU time wall/user/sys/RSS and external observed wall retained. Three samples give median/range, not stable p95 or statistical significance. Shared unrelated compilation and host activity remain uncontrolled; no unrelated process was killed or paused.

**Environment event retained:** root freed 305 verified old project-local DuckDB `*.o` compilation objects, 2,589,661,792 bytes in 0.08 seconds, during P0. Root states no archive/source/dump/DB/trace/evidence/unrelated-project data was touched. The event is recorded and no sample was removed. W1 checked disk before every import with a reservation for remaining snapshot files, current private source and 512 MiB headroom; every guard passed.

## P0: same existing snapshot, exact outputs

Commands are the identical NULL aggregate and long-max filter from the native report, including alias `AS value`:

```text
SELECT count(*) AS value FROM ScaleFixture$Node n WHERE n.payload = null
SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807
```

Every new process must yield exactly `984375` or `9223372036854775807` as JSON strings, `code=OK`, and no truncation. All **12/12** commands pass. No P0 import or additional long-min experiment was run.

| Pair | Query | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | null-count | 6ef | 34.37 | 34.404 | 34.09 | 0.24 | 9,328 |
| 1 | null-count | P0 | 3.20 | 3.229 | 3.12 | 0.07 | 7,532 |
| 1 | long-max | 6ef | 29.73 | 29.764 | 29.51 | 0.19 | 9,580 |
| 1 | long-max | P0 | 3.13 | 3.178 | 3.04 | 0.08 | 7,640 |
| 2 | null-count | P0 | 2.80 | 2.833 | 2.77 | 0.03 | 7,372 |
| 2 | null-count | 6ef | 22.27 | 22.322 | 22.16 | 0.10 | 9,280 |
| 2 | long-max | P0 | 2.66 | 2.679 | 2.60 | 0.06 | 7,552 |
| 2 | long-max | 6ef | 23.43 | 23.453 | 23.32 | 0.10 | 9,632 |
| 3 | null-count | 6ef | 21.36 | 21.397 | 21.25 | 0.11 | 9,444 |
| 3 | null-count | P0 | 2.04 | 2.072 | 2.00 | 0.04 | 7,032 |
| 3 | long-max | 6ef | 20.13 | 20.143 | 20.00 | 0.11 | 9,488 |
| 3 | long-max | P0 | 2.14 | 2.172 | 2.11 | 0.03 | 7,656 |

All cells below are median [min,max], n=3 per query/version.

| Query | Version | GNU wall s | User s | Sys s | Peak RSS KiB |
| --- | --- | ---: | ---: | ---: | ---: |
| null-count | 6ef | 22.270 [21.360, 34.370] | 22.160 [21.250, 34.090] | 0.110 [0.100, 0.240] | 9328.000 [9280.000, 9444.000] |
| null-count | P0 | 2.800 [2.040, 3.200] | 2.770 [2.000, 3.120] | 0.040 [0.030, 0.070] | 7372.000 [7032.000, 7532.000] |
| long-max | 6ef | 23.430 [20.130, 29.730] | 23.320 [20.000, 29.510] | 0.110 [0.100, 0.190] | 9580.000 [9488.000, 9632.000] |
| long-max | P0 | 2.660 [2.140, 3.130] | 2.600 [2.110, 3.040] | 0.060 [0.030, 0.080] | 7640.000 [7552.000, 7656.000] |

| Operation | Pair | 6ef/P0 wall ratio |
| --- | --- | ---: |
| long-max | 1 | 9.498× |
| long-max | 2 | 8.808× |
| long-max | 3 | 9.407× |
| null-count | 1 | 10.741× |
| null-count | 2 | 7.954× |
| null-count | 3 | 10.471× |

The supplied flamegraph's memset explanation is consistent with the measured user-CPU reduction, but validation did not resample a flamegraph or independently establish the supplied 88.34%/4.48% attribution. This A/B demonstrates the versioned candidate's effect on these two operations/input, not every query or the import pipeline.

## W1: complete fresh imports versus P0

**P0 is the correct W1 baseline.** W1 includes P0 plus staging changes; comparing it to 6ef would combine changes. Actual order P0,W1,W1,P0,P0,W1. Every row is a fresh true CLI import through publication/process exit. Snapshot bytes include embedded source and required indexes; they are logical file length, not filesystem allocation/compression measurements.

| Pair | Version | GNU wall s | Observed wall s | User s | Sys s | Peak RSS KiB | Snapshot bytes |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | P0 | 5.37 | 5.385 | 3.72 | 1.60 | 564,316 | 370,559,647 |
| 1 | W1 | 5.35 | 5.357 | 3.79 | 1.48 | 411,120 | 370,559,647 |
| 2 | W1 | 5.80 | 5.838 | 3.73 | 1.95 | 411,164 | 370,559,647 |
| 2 | P0 | 5.63 | 5.643 | 3.89 | 1.65 | 564,432 | 370,559,647 |
| 3 | P0 | 5.28 | 5.285 | 3.33 | 1.84 | 564,548 | 370,559,647 |
| 3 | W1 | 5.28 | 5.300 | 3.67 | 1.50 | 411,164 | 370,559,647 |

Median [min,max], n=3 per binary:

| Version | GNU wall s | User s | Sys s | Peak RSS MiB | Snapshot MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| P0 | 5.370 [5.280, 5.630] | 3.720 [3.330, 3.890] | 1.650 [1.600, 1.840] | 551.203 [551.090, 551.316] | 353.393 [353.393, 353.393] |
| W1 | 5.350 [5.280, 5.800] | 3.730 [3.670, 3.790] | 1.500 [1.480, 1.950] | 401.527 [401.484, 401.527] | 353.393 [353.393, 353.393] |

| Pair | P0/W1 wall ratio | W1 wall change |
| --- | ---: | ---: |
| 1 | 1.004× | -0.37% |
| 2 | 0.971× | +3.02% |
| 3 | 1.000× | +0.00% |

Median peak RSS drops **149.7 MiB (27.15%)**, while median wall is essentially unchanged. Pair 2 regresses and pair 3 ties at GNU time's resolution; neither is hidden. This is evidence for memory improvement, not a demonstrated import speedup or attainment of the 3-second/300-MiB target.

Post-timing validation uses root-approved **MOVE** of the unique canonical snapshot after deleting its private source, instead of copying an extra artifact. All six final files remain in their independent directories. This saves test disk space without changing timed import work or required single-file data. The abandoned import catalog is not used for correctness queries; new empty catalogs/cwd/PATH and absolute relocated paths are used.

All **6/6** core signatures pass: input/source SHA; object/class/root/reachability/estimated-size summary; exact million-Node histogram and Node[]; complete max-Node and adjacent min-Node fields; exact long extrema/primitive array including 9007199254740993; qualified outgoing refs, incoming total 58,826 and inbound page status; a complete/contiguous raised-budget path at the original target and accepted shortest length; ordered first 20 dominator parent/retained rows. No label normalization. The adjacent min fields also match a fresh P0 preflight on the accepted native database.

The W1 lightweight core intentionally avoids repeating the slow full OQL NULL/max scans six times; those operators are tested in P0, while W1 checks persisted import data via fast counts/direct fields/arrays/refs. It is not a full new query-language or crash/cancellation qualification. Ordered rows and path metadata do not prove every object in a production heap. File bytes are identical within this experiment; the private input basename differs from the prior native harness, so a seven-byte difference from the historical native file is not treated as compression or schema improvement.

## Fresh MAT target check remains pending

No MAT command was executed here. [Prepared final-MAT protocol](P0_W1_MAT_ACCEPTANCE_PLAN.md) specifies three fresh MAT parses/indexes/dominator/filtered-histogram workflows and three new final-native import/histogram workflows, paired on the same dump/CPUs/storage and fixed flags, with all ratios and failures reported. The final artifact may include future W2 only after separate acceptance and freeze.

The historical MAT first-run time from [the original comparison](../../docs/COMPARISON_REPORT.md) is **not a current control** and cannot establish the requested 2–3× target. Future workflow comparisons still need root/unreachable/layout/output caveats and exact application count checks. Disk must compare MAT source+all indexes to the self-contained native artifact. No Java fixture regeneration is needed. The current CPU window does not authorize this MAT phase.

## Evidence and reproducibility

- [Runner](optimization_ab.py), [P0 identity](p0-ab-54e0f53-20261212/identity.json), [P0 raw samples/distributions/final hashes](p0-ab-54e0f53-20261212/summary.json), [P0 disk-cleanup event](p0-ab-54e0f53-20261212/root-disk-cleanup-during-p0.json).
- [W1 identity](w1-ab-b684ff4-20261212/identity.json), [W1 raw samples/distributions/final hashes](w1-ab-b684ff4-20261212/summary.json), [W1 baseline core](w1-ab-b684ff4-20261212/baseline-core-signature.json). Every import has its own disk-before record, core signature and exact query logs/timings.
- Each stage saves its **runner-at-start.py** so the P0 code fingerprint remains reproducible after the approved W1 disk/MOVE instrumentation change. All binary hashes match their declared frozen values at completion; the shared existing DB hash is unchanged.

Original reports, rejected/native/old-DuckDB observations and their samples are untouched. Small compact JSON/logs are committed; all six W1 files remain host-local under `/tmp/heap-w1-ab-b684ff4-20261212`. Shared host/compiler load, the disclosed root disk cleanup and n=3 limit attribution/statistical claims. CPU window was released immediately after both stages; no further heavy experiment or product modification was performed.
