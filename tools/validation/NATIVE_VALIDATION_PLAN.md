# Native fixed-page snapshot: independent acceptance plan

Status: **preparation only; runner syntax checked, no native imports, frozen queries or heavy commands executed**. Root must provide the native candidate absolute path, SHA-256, exact source revision, release build/configuration description, supported output filename/format and an explicit CPU window before execution. Only new files under `tools/validation/` belong to this work. The original MAT report, frozen artifacts and previous regression evidence remain unchanged.

The proposed product moves storage to Rust implementations of MAT-style specialized snapshot/index logic. This validation evaluates the actual CLI artifact and its fixed-width-page format, not an isolated storage harness. Compression and external spilling are **not implemented in v1**; that is a scope limitation, not a reason to suppress large output or resource regressions. No further DuckDB optimization is planned or performed.

## Frozen inputs and semantic reference

| Scale | Original real JVM dump | HPROF bytes | Exact Node count | Exact NULL payload count | SHA-256 |
| --- | --- | ---: | ---: | ---: | --- |
| small | `/tmp/heap-independent-validation-20261212/small.hprof` | 5,773,512 | 3 | 1 | `f702c456a32d2b5734931ff9e9ecfccea0eed031fb1d81270c7ec3eb43bdf8d5` |
| medium | `/tmp/heap-independent-validation-20261212/medium.hprof` | 18,337,347 | 200,000 | 196,875 | `24c1a55a5332593cd6cdf6efd0bc5dad564c320e57c98ff22c9bb2ac1cf0bbfd` |
| large | `/tmp/heap-independent-validation-20261212/large.hprof` | 71,374,818 | 1,000,000 | 984,375 | `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273` |

The real JVM fixtures are unchanged: small `DumpFixture`, medium/large original `ScaleFixture` with long extrema, a rooted ring/chain, high fan-in shared edges and primitive arrays. No dump regeneration. Verify full input hashes before the experiment and each private import copy before its timed run.

Reference executable remains `/root/code/heapdump-rs/var/frozen-e2f079e/heapdump`, source `e2f079e4f7c0144ea134013d92fa9462718c7d46`, SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`. Use that exact executable to collect semantic reference values from each original `<scale>/rust/fixture.duckdb`, verifying DB `info.source_sha256` before using it. **No old import or MAT workload is rerun.** These fresh reference queries establish correctness values only, not contemporaneous performance baselines.

## Native measurements

- Fixed allowed CPUs **0,1**, same host, sequential only, no concurrent builds/profiling. Record native build/configuration supplied by root rather than assuming DuckDB thread/memory settings transfer to a different engine. Native thread limits/options must be documented by root; do not guess new CLI switches.
- Predeclared order: small once, medium once, then large **three times minimum**. Small/medium single observations are pipeline checks; large provides three complete CLI observations. Keep first-run and every later run, including slow/high-RSS/large-file results. No adaptive outlier deletion, best-of selection or silent reruns.
- Every native import uses a **new private byte-identical source copy, DB/snapshot path and catalog**, without force/reuse. Assert `code=OK` and `reused=false`. The prepared runner assumes the existing CLI envelope/commands remain supported; root confirms any contract/output filename changes before execution. Do not silently substitute a reduced query or approximate a missing native interpreter operation.
- Time the real native CLI through process exit: parsing, compact graph, dense LT, persisted fields/arrays/refs, dedicated indexes, page writing and publication all remain included. Do not substitute stages or exclude fixed-page index creation. The parser/analyzer/store may all differ from the old release; attribution to one subsystem requires separate evidence.
- GNU time records **wall/user/sys, peak RSS KiB**, plus external observed wall. Record closed canonical snapshot bytes, first 64 header bytes, all sibling file sizes and unexpected companion files. Exclude input copies, correctness relocation copies and discovery catalogs from deployment artifact size; list them separately. A standalone-file query test below prevents hiding required sidecar data.
- Explicit warm-input protocol: SHA scan of input/copy and executable before each import, excluded from timing; no cache drop. This is **not cold-cache testing**. Record order, timestamps, host memory, exact commands, stdout/stderr, driver/timer hashes and final binary hashes. Maximum 300 seconds per heavy command; terminate its process group on timeout. Failure/partial evidence is retained.
- At least three large native samples: publish each observation and median/min/max for wall/user/sys/RSS/snapshot bytes. Three samples cannot establish a reliable p95, production tail or statistical significance. Do not infer scalability beyond the tested ~71 MB HPROF or assume compression/spilling benefits not yet implemented.

## Source-independent correctness after every native import

Delete **that import's private HPROF** after the import process exits. Keep original reference inputs untouched for reproducibility. Copy **only the native snapshot file** into a fresh empty directory, change cwd there, and query the relocated absolute path using a new empty catalog. All native imports and subsequent queries run with `PATH=/nonexistent`, invalid `JAVA_HOME` and empty `LD_LIBRARY_PATH`. Thus success must not depend on interpreter executables, the import catalog, original snapshot neighbors or the deleted source pathname. The retained original reference HPROFs are not passed to any query.

Collect complete JSON and compare normalized semantic signatures with the exact frozen implementation:

1. DB source hash; summary object/class/root/reachable/unreachable counts and estimated shallow bytes; reachable+unreachable must equal total. Size estimates are compared to the same old Rust layout, **not declared equivalent to MAT's physical size model**.
2. Histogram: exact full Node class name, count and original class ID; preserve the separately matching Node[] row rather than repeating the earlier substring-assertion mistake. No truncated histogram is accepted.
3. OQL Node and NULL-payload aggregate counts; exact signed long extrema predicates/projections, with string-valued JSON encoding. No f64 conversion, rounded long, partial aggregate or rewritten NULL semantics is accepted.
4. Exact four named fields for ScaleFixture (three for small), declared class/original-address references and values. Field row order may differ; semantic field objects must match.
5. Complete primitive long array from small's minimum-valued Node or scale's maximum-valued Node. Expected values include min/max long and **9007199254740993** for medium/large; compare exact values/types/indexes/length and no truncation.
6. All outgoing refs (normalized row order), exact incoming total via SQL, and valid incoming page/truncation status. Large target's known incoming count is 58,826; the freshly collected frozen value is authoritative. Tied incoming page selection may differ; do not mistake a page-order difference for missing edges.
7. A **found, complete** root path with `--max-visited 2000000`, original target address, valid root/node/edge chain, and every returned edge confirmed in persisted refs via SQL. Compare shortest length/status/endpoint with frozen; valid equally short roots/paths may differ. The old default 100k failure is not accepted as a successful path reference.
8. First 20 dominator rows ordered by original object_id, with parent and retained values exactly matching frozen. This is a representative semantic check, not an exhaustive million-object dominator proof. A difference is reported, not rationalized away as a storage-format optimization.

Native interpreter unsupported operations, mismatched semantics, missing source data or runtime dependencies block acceptance. Stop on a critical failure, report promptly to root and retain every already-completed import/signature plus failure status; do not burn the remaining reserved CPU on an invalid candidate without root direction. No publication approval or product fixes are part of this agent's role.

## Runtime and provenance gate

Record candidate SHA/source/build description before work and hashes at end. Save `ldd`; accept only resolved normal Linux dependencies (or a fully static executable), no dynamic DuckDB/C++/JVM/Python/Node library. Actual import/query execution with empty PATH is the executable-level check; ldd alone cannot rule out spawning an external runtime. No claim of fully static libc or portability to other OS/architectures. Build-to-source mapping is supplied by root, not independently proven by bit-for-bit reproducible builds.

The new source includes compact parser, dense LT, native snapshot/index implementation and a new IR interpreter. Any observed end-to-end improvement/regression belongs to that complete candidate artifact; this comparison cannot uniquely attribute it to the file format, a particular index or the dominator implementation. Query correctness is not a controlled latency benchmark, and frozen queries here do not refresh old import numbers.

## Evidence and reporting

Write a new run-specific evidence directory and a separate native result report under `tools/validation/`; **do not overwrite old reports/evidence**. Include all commands/timing samples, independent query JSON/signatures, exact identities, source-deletion/relocation proof, canonical/sibling file sizes, dependency evidence, failures and limitations. Native results and [historical Rust/MAT measurements](../../docs/COMPARISON_REPORT.md) must appear in clearly separated sections, with their different artifacts/protocols/root policies/output extent/cache conditions stated. Do not pool old and new samples, invent statistical confidence, or declare superiority from one native run.

Prepared executable driver: [native_validation.py](native_validation.py). Only Python syntax has been checked; no candidate exists in this validation context yet. Root must confirm the old CLI contract and native output filename/format before this template is filled and run in the authorized window:

```sh
python3 tools/validation/native_validation.py \
  --native /absolute/path/from/root/native-heapdump \
  --native-sha256 NATIVE_SHA256 \
  --native-revision NATIVE_SOURCE_REVISION \
  --native-build-description 'root-confirmed release flags and native runtime configuration' \
  --output-name heap.snapshot \
  --work-dir /tmp/heap-native-validation-UNIQUE \
  --evidence-dir /root/code/heapdump-rs-worktrees/cli-validation/tools/validation/native-UNIQUE
```

No execution until root supplies the identities and explicit CPU window. Report progress/critical failures through HERDR, release CPU immediately after timed/correctness workloads, commit only new owned files, report final SHA and wait.
