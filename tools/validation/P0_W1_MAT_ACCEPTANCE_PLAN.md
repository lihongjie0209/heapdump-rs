# Independent P0 / W1 measurements and later fresh MAT goal check

Only new `tools/validation/` files are owned here. Original reports/evidence, datasets, existing snapshots and frozen binaries are preserved. This protocol was prepared by inspecting `native_validation.py`, `index_ab.py`, `run_baseline.py` and `fetch_mat.py`; it does not add a product optimization or claim a measured outcome in advance.

## Goals are separate from observations

User targets: million-Node complete import around **3 seconds**, peak RSS around **300 MiB**, and a **fresh** measured MAT/native workflow ratio of at least 2×, ideally 3×. Slightly larger disk is acceptable but no numeric disk tolerance was supplied: report full bytes and ratio, do not silently mark an arbitrary increase acceptable. Publish observed medians/ranges and every pair. Approximate import/RSS tolerances remain root/user decisions; no universal speed claim follows from three samples, historical MAT figures or a query-only improvement.

Profiling supplied by the analyzer attributes 88.34% user time in the frozen NULL flamegraph to memset from per-object 1 MiB BufReader, with find_object 4.48% inclusive. These are **supplied profiling findings**, not independently resampled flamegraphs by validation. P0 A/B measures their proposed fix's actual resource/semantic effect; the percentages alone do not prove a speedup. W1 separately tests staging lifetimes/get reuse; W2 owned-consumption work will need its own artifact/baseline and evidence later.

## Immutable anchors and scope

- Existing native 6ef binary: `/root/code/heapdump-rs/var/native-6ef8d8a/heapdump`, source `6ef8d8a424f7c46be7a15bfa7b22b37fe7eaba8c`, SHA-256 `d059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41`.
- P0 buffer-only artifact: `/root/code/heapdump-rs/var/perf-p0-54e0f53/heapdump`, source `54e0f53f29222205bb585ae6d48053dcc0357449`, SHA-256 `feb8d5618a7e80ccd6a95c8de6e353fe5f3e71158694dcde5115b5f6ef23df1c`.
- W1 is **P0 plus staging**, not staging alone: `/root/code/heapdump-rs/var/perf-w1-b684ff4/heapdump`, source `b684ff4805eee49c96f2b6219138ef8f167282fe`, SHA-256 `8b189ba292104ccc7789c584bda9d58889a5aedb465377f388b6f5b3ab0a8f6f`. Therefore W1's correct incremental comparator is **P0**, not 6ef. Root supplies same release/no-default-features build configuration and unchanged schema/policy/thread behavior.
- Original real million-Node dump `/tmp/heap-independent-validation-20261212/large.hprof`, 71,374,818 bytes, SHA-256 `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`; no Java fixture regeneration.
- P0 reads **the exact same existing native file** `/tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/independent-cwd/heap.heap` using both binaries. Whole-file SHA before/during/after proves it remains unchanged; DB info must match input SHA, magic RHEAP001.
- Semantic oracle is the committed successful `native-6ef8d8a-20261212/02-large-0-signature.json`, not the rejected old native labels. Field/ref labels are not normalized.

## Common execution and evidence

Use only root's explicit CPU window; fixed CPUs **0,1**, sequential commands, no heap-agent build/profiling interference. Shared unrelated projects remain uncontrolled; record host load/memory/disk, do not kill/pause them. Every command starts a new process; actual product environment PATH=/nonexistent, invalid JAVA_HOME and empty LD_LIBRARY_PATH. Full SHA scans warm binaries/inputs outside timing; no OS cache drop or cold-cache claim.

Three alternating-order pairs: **A B / B A / A B**. In P0, apply the binary order independently to each selected query in each pair. Record GNU wall/user/sys/peak RSS, external observed wall, exact command/stdout/stderr and individual/pair order. Timeout 300 s terminates the entire child process group. Never remove slow samples, replace a regression with a rerun, pool different binary SHAs or compute a stable p95 from n=3. Preserve partial evidence and stop on an exact-output/identity/core mismatch; report a disk-space stop as a resource blocker.

P0 and W1 have independent directories, identities, summaries and report sections. Results from original 6ef or the old MAT run are historical context, not current control samples. Preflight/core query timings remain separate from the operation being compared.

## P0 query A/B (6ef → buffer-only P0)

Default commands are identical to the already exercised queries (aliases included):

```text
SELECT count(*) AS value FROM ScaleFixture$Node n WHERE n.payload = null
SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807
```

Each operation has **three 6ef and three P0 new-process samples** on the identical snapshot. Expect exactly `[{'value':'984375'}]` and `[{'value':'9223372036854775807'}]`, respectively, successful envelope and `truncated=false`. Do not coerce through float or accept a rounded value. No imports are run in P0, so query results do not establish the 3-second import or 300-MiB import-RSS target. Root requested NULL and long-max; long-min is available as a separate explicitly selected extension but is not silently added to this run.

## W1 full import A/B (P0 → P0+staging)

Six true CLI imports, order P0,W1,W1,P0,P0,W1. New private HPROF copy, output file and catalog for every import; omit force, require `reused=false`. Hash copied input before timing. Include parse/analysis/index/page/embedded-source/checkpoint/publication through process exit. Record canonical closed logical file length and RHEAP001, do not omit file bytes while discussing RSS.

Root explicitly approved the post-timing test relocation: delete the private source, **MOVE the unique snapshot** to an empty independent directory rather than COPY a second artifact. This keeps all six final files and avoids duplicate disk use; it does not change measured import work or source-independent semantics. Use a new empty catalog/cwd and new processes to query the moved absolute path. Reports must disclose the MOVE versus prior COPY test setup.

Disk guard before W1 and before each run: require room for all remaining expected snapshot files (reference size plus 1 MiB/file), one private HPROF and 512 MiB headroom; save observed free/required bytes. Pause on insufficiency. Never delete old data, traces, results, snapshots or unrelated builds. Root alone freed 305 verified project-local old DuckDB `*.o` files (2,589,661,792 bytes, 0.08 s) during P0; record the event as an environment change and retain all P0 samples.

**Lightweight core correctness after every import**, compared to accepted 6ef values and one frozen-P0 fast preflight: source SHA; full summary counts/estimated sizes; exact million-Node histogram plus Node[] row; full max-Node fields and adjacent min-Node fields; signed long extrema and complete four-element long array including 9007199254740993; complete qualified outgoing refs; exact 58,826 incoming total and valid inbound page status; a found/complete/contiguous original-address path under budget 2,000,000; ordered first 20 dominator parent/retained rows. No label normalization. The extra adjacent min fields are compared directly against P0's preflight.

W1 intentionally does **not** repeat the expensive full OQL NULL/max scans for each import: P0 separately tests those exact queries, while W1's import-data checks use histogram and direct field/array/ref values. This is a core import-regression check, not a new exhaustive query-language qualification. No per-path-edge SQL scan is added; verify returned root/node/edge continuity and the accepted shortest length/endpoint. Existing complete native acceptance remains separate.

Prepared runner: [optimization_ab.py](optimization_ab.py), `--mode p0` or `--mode w1`. Explicitly supply P0 as W1's baseline with `--baseline-sha256` and `--baseline-source`. Root supplies candidate paths/source/SHA/config and CPU window; the runner refuses reused output directories and mismatched identities. All outcomes, including regression, remain reportable.

## Later fresh MAT goal check: PREPARED ONLY, NOT RUN NOW

Wait for a separately frozen final native candidate and another explicit CPU window. Existing MAT installation: `/root/code/heapdump-rs-worktrees/cli-analyzer/references/mat-1.17.0/mat`. Reuse the pinned provenance in `tools/benchmark/fetch_mat.py`: version **1.17.0.20260601**, archive SHA-256 `e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`. Verify archive/API plugin fingerprint and record Java version before the run. No download/fixture generation is needed when the supplied installation is intact; do not silently switch versions.

Three **new** full first-run MAT workflows paired with three **new** final-native imports, alternating native/MAT then MAT/native then native/MAT. Every MAT pair uses a fresh private input/index directory and separate `-data` workspace: none of the previous MAT indexes/reopen samples may be reused as first parses. Pin both to CPUs0,1, warm source copies with SHA, keep the same storage filesystem, preserve every sample. Clear JAVA_TOOL_OPTIONS/JDK_JAVA_OPTIONS/_JAVA_OPTIONS for MAT. Fixed reference flags:

```text
MAT_HOME/ParseHeapDump.sh -data PRIVATE_WORKSPACE PRIVATE/fixture.hprof
  -keep_unreachable_objects '-command=histogram ScaleFixture.*'
  -format=txt -unzip -limit=100000 org.eclipse.mat.api:query
  -vmargs -Xmx2g -XX:ActiveProcessorCount=2 -Djava.awt.headless=true
  -Duser.language=en -Duser.country=US
```

Require first-run logs proving analysis/dominator calculation, not just process success. Parse the TXT histogram with the already inspected benchmark parser; exactly compare the selected nonzero application-class counts, especially Node=1,000,000 and Node[]=1. Native uses the same full import plus one fresh-process prefix histogram. Record native import and histogram individually **and their end-to-end workflow sum**, MAT first-parse/analysis/histogram as a whole. Serial native workflow peak RSS is the maximum child RSS; user/sys sum across the two processes. Report native import-only timing separately so output-work differences are visible, rather than concealing the MAT report-rendering extent.

For disk, count **MAT HPROF+all .index/.threads** versus the complete self-contained native file. Exclude report ZIP/TXT/workspace/installed program/catalog on both sides, list them separately where useful. Keep native/MAT application instance counts exact, but do not assert physical shallow/retained/root-policy equivalence: MAT keep-unreachable synthetic-root behavior and Rust's estimated layout differ. JSON versus TXT output and JVM/Eclipse startup are workflow costs, not an in-process algorithm comparison.

Publish every workflow pair's MAT/native ratio, median native import/RSS and median MAT/native workflow ratio, plus min/max and any pair missing the target. Show thresholds **>=2×** and **>=3×** separately as observations, not as a universal speed guarantee. Three samples do not establish significance or stable p95. A goal remains unmet or inconclusive if fresh numbers do not support it; the previous historical MAT 7.34-second large result is never substituted as current proof. This later phase is not authorized by the current P0/W1 CPU window.
