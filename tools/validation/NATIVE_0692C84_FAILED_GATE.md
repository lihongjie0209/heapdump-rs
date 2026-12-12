# Native 0692c84: preserved failed-gate observation

**This candidate fails independent semantic acceptance and was stopped after the small input.** Root identified missing declaring-class qualification in reference labels as a product defect; normalization is explicitly prohibited because hidden same-name fields could be confused. No medium or large native import was executed. This single observation must not be pooled with a replacement binary or used to declare a performance win.

Candidate source `0692c849e4e313f481de038082f765692b9ecf83`; executable `/root/code/heapdump-rs/var/native-0692c84/heapdump`; SHA-256 `dd9619aa5cd057e4add27a879d225e226df6167e15c716cce06dc4423c1f25f2`; **8,234,016 bytes**. Root supplied `tools/build/release.sh`, release `--no-default-features --locked -j2`, pure Rust without DuckDB build environment. Validation independently verified artifact/input hashes and ldd; it did not reproduce the release build or rerun root's reported 104 tests/clippy/fmt/9 fault checks.

Original real small dump: 5,773,512 bytes, SHA-256 `f702c456a32d2b5734931ff9e9ecfccea0eed031fb1d81270c7ec3eb43bdf8d5`. CPUs 0,1, sequential work, SHA-warmed input and binary, no OS cache flush. **Unrelated projects were compiling on this shared WSL host**, so affinity was not host isolation; no unrelated process was killed or paused. [Recorded shared host resources](native-0692c84-20261212/shared-host-start.json).

## Actual small native import: one observation

| Samples | GNU wall s | User s | Sys s | External observed wall s | Peak RSS KiB | Snapshot bytes |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1.60 | 0.19 | 1.03 | 1.621 | 23,016 | 13,894,317 |

Full real CLI import includes compact parsing, graph/analysis, native indexes, embedded source, fixed-width pages and publication through process exit. The file begins **RHEAP001**. Compression/external spilling are absent in this first format; measured bytes are not compressed-format projections. The input copy and the relocation test copy are excluded from canonical snapshot size. Import returned `reused=false` and exited 0.

After import, its private HPROF was deleted. **Only the snapshot file** was copied into an empty directory, queried with an empty catalog and `PATH=/nonexistent`/invalid JAVA_HOME/empty LD_LIBRARY_PATH. Those commands succeeded. `ldd` independently lists only libgcc_s/libm/libc/loader; no DuckDB/C++/JVM/Python/Node dynamic library. This proves tested source-independent execution, not full portability or fully static libc.

## New-process native queries: single observations, not medians

These times are extracted directly from the already recorded `time.json`; no queries were rerun to populate this table. They include executable startup, snapshot open, query/output and exit. Each has **n=1** on the small input. GNU wall has 0.01 s granularity; external observed wall includes Python polling/wait overhead and shared-host scheduling. These functional query observations do not establish stable tail latency or a general query-engine benchmark.

| Query | GNU wall s | User s | Sys s | External observed wall s | Peak RSS KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Node histogram | 0.02 | 0.00 | 0.00 | 0.036 | 7,088 |
| Target fields | 0.02 | 0.01 | 0.00 | 0.042 | 7,608 |
| OQL Node count | 0.04 | 0.01 | 0.00 | 0.078 | 7,204 |
| OQL NULL count | 0.05 | 0.01 | 0.00 | 0.073 | 8,036 |
| SQL incoming ref count | 0.21 | 0.13 | 0.03 | 0.224 | 8,508 |
| Root path, budget 2,000,000 | 0.03 | 0.00 | 0.01 | 0.072 | 7,056 |
| Ordered first 20 dominators | 0.08 | 0.05 | 0.00 | 0.130 | 9,260 |
| Primitive long array | 0.02 | 0.01 | 0.01 | 0.046 | 7,512 |

**No large native query samples exist for this SHA**, so no large-query median or claim is available. The replacement-candidate report must include its own small/medium single observations and large >=3-run query medians/ranges, instead of reporting only import/RSS/bytes.

## Exact gate failure and passing scope

Frozen source `e2f079e4f7c0144ea134013d92fa9462718c7d46`, binary SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`, was independently invoked against the existing original DBs to collect semantic values for all three scales. These reference queries do not refresh old import performance. For the small target:

| Edge | Frozen label | Native label | Other edge values |
| --- | --- | --- | --- |
| next Node | `DumpFixture$Node.next` | `next` | same original endpoints, strength, class/kind/shallow |
| payload String | `DumpFixture$Node.payload` | `payload` | same original endpoints, strength, class/kind/shallow |
| implicit class | `<class>` | `<class>` | same |

All other collected small semantic signatures match: global counts/estimated sizes; exactly 3 Nodes and 1 NULL payload; exact signed long extrema; three instance fields; exact long-array values; incoming total and page status; a found complete raised-budget path with every edge confirmed in persisted refs; ordered dominator rows. That passing scope **does not override the reference-label failure**. Reference labels must retain declaring-class identity; expected data and raw responses remain unchanged. Root is correcting instance/static labels with hidden/static tests before providing a new frozen artifact.

## Separate historical context

The [original Rust/MAT comparison](../../docs/COMPARISON_REPORT.md) and [six-run deferred-index regression](INDEX_AB_RESULT_D4DF122.md) remain historical observations of different binaries and conditions. They are not pooled with this native sample, and MAT was not rerun. Size/root policies, output scope, cache state, sample count and host load differ. No native superiority claim is made from this stopped run.

## Evidence, preservation and next action

[Identity](native-0692c84-20261212/identity.json), [ldd](native-0692c84-20261212/native-ldd.txt), [import sample](native-0692c84-20261212/imports.json), [failed status](native-0692c84-20261212/status.json), [raw semantic diff](native-0692c84-20261212/small-semantic-diff.json), [root gate adjudication](native-0692c84-20261212/gate-adjudication.json), [frozen small signature](native-0692c84-20261212/reference-small-signature.json), [native small signature](native-0692c84-20261212/00-small-0-signature.json). All exact query commands/stdout/stderr/timings are retained in the same new evidence directory. No expected values or measured samples were removed or normalized.

Host-local import/relocated artifacts remain at `/tmp/heap-native-validation-0692c84-20261212`. CPU window returned to root for tests/build; validation will wait for a new absolute path/SHA/source and explicit CPU window, then use new directories and restart the small gate before medium/large. Old baseline reports/evidence are untouched. No new experiment or product modification was performed.
