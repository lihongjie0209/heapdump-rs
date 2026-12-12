# Independent full-CLI import A/B: deferred secondary indexes

This is a separate follow-up to [the frozen MAT comparison](../../docs/COMPARISON_REPORT.md). It compares two Rust binaries on the same original million-Node dump; **it does not rerun MAT, establish superiority over MAT, or evaluate a future MAT-style dedicated storage backend**. It preserves every measured import, including regressions. No product code was changed by validation, and no further DuckDB tuning is proposed here.

## Identities and protocol

- Frozen source `e2f079e4f7c0144ea134013d92fa9462718c7d46`, binary `/root/code/heapdump-rs/var/frozen-e2f079e/heapdump`, SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`.
- Candidate source `d4df1227cf770cc369f477f551ac6b6685f60fae`, binary `/root/code/heapdump-rs/var/candidate-d4df122/heapdump`, SHA-256 `5dec719a3c03f454a381150221608efd5592ea4ee57d9ed7d85706f905c94a25`.
- Identical real JVM dump `/tmp/heap-independent-validation-20261212/large.hprof`, **71,374,818 bytes**, SHA-256 `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`; original `ScaleFixture.java` graph with 1,000,000 Nodes, cyclic/chain/shared references and primitive arrays. No input regeneration.
- Fixed CPUs **0,1** for both binaries; store threads=2 and memory_limit=1GB unchanged. Root supplied both static release `--no-default-features` build identities/configuration; validation independently checked actual binary/input hashes, not reproducible-build source correspondence. Parent reserved this CPU window without other builds/profiling; the WSL host remains shared and host activity is not controlled.
- Order: **frozen, candidate, candidate, frozen, frozen, candidate**; three alternating-order pairs. Every import uses a separate new DB and catalog, no force, and must return `reused=false`. All six DBs remain under `/tmp/heap-index-ab-d4df122-20261212` for review.
- Warm-input/binary protocol: full SHA scans before every timed import, excluded from timing. No cache drop; no cold-cache claim. Same-source scans warm file pages for both versions. Untimed correctness processes run after each import. Import timing includes all parse/graph/analysis/payload/index/checkpoint/publication work, through process exit; no deferred work is omitted merely because it moved to the end of the transaction.
- GNU time wall/user/sys and peak RSS, plus observed external wall. DB bytes are measured after import process exit and before correctness queries. Each command has a 300 s timeout with process-group termination. No timeouts, failed imports or reuse occurred. Three samples per binary are insufficient for stable p95 or statistical significance; report medians and full ranges instead.

The prepared runner initially had an instrumentation assertion error: substring histogram search `ScaleFixture$Node` correctly returned both Node and Node[]. The assertion incorrectly demanded a single row. It was corrected to select the exact class name. **The first successful frozen import was retained unchanged**, not discarded or remeasured. Only its untimed correctness queries were repeated; original attempted query logs remain committed. Execution resumed explicitly, validating preserved identity/command/DB before reusing that completed import. This introduced a pause after the first import, disclosed rather than hidden. [Correction record](index-ab-d4df122-20261212/instrumentation-correction.json), [original runner identity](index-ab-d4df122-20261212/identity.json), [resumed runner identity](index-ab-d4df122-20261212/resume-identity.json).

## Every real CLI import

GNU wall/user/sys are seconds; RSS uses MiB=1,048,576 bytes. All commands exited 0 with `reused=false` and no closed-DB sidecars.

| Run | Pair | Binary | Wall s | User s | Sys s | Observed wall s | Peak RSS MiB | DB bytes |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | frozen | 25.42 | 21.96 | 2.55 | 25.435 | 2243.5 | 613,167,104 |
| 2 | 1 | candidate | 32.48 | 28.31 | 3.02 | 32.505 | 2256.5 | 613,167,104 |
| 3 | 2 | candidate | 28.41 | 24.01 | 2.81 | 28.441 | 2281.1 | 613,167,104 |
| 4 | 2 | frozen | 28.26 | 24.51 | 2.73 | 28.294 | 2245.3 | 613,167,104 |
| 5 | 3 | frozen | 27.29 | 23.81 | 3.25 | 27.343 | 2252.0 | 613,167,104 |
| 6 | 3 | candidate | 43.26 | 35.42 | 6.02 | 43.298 | 2272.8 | 613,167,104 |

## Medians, ranges and paired results

Each cell is median [minimum, maximum]. These are observations on this input/host, not population confidence intervals.

| Binary | Wall s | User s | Sys s | Peak RSS MiB | DB MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| frozen | 27.290 [25.420, 28.260] | 23.810 [21.960, 24.510] | 2.730 [2.550, 3.250] | 2245.312 [2243.461, 2252.012] | 584.762 [584.762, 584.762] |
| candidate | 32.480 [28.410, 43.260] | 28.310 [24.010, 35.420] | 3.020 [2.810, 6.020] | 2272.777 [2256.465, 2281.113] | 584.762 [584.762, 584.762] |

| Pair | Order | Frozen wall s | Candidate wall s | Candidate wall change | Frozen/candidate speed ratio |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | frozen → candidate | 25.42 | 32.48 | +27.77% | 0.783× |
| 2 | candidate → frozen | 28.26 | 28.41 | +0.53% | 0.995× |
| 3 | frozen → candidate | 27.29 | 43.26 | +58.52% | 0.631× |

Candidate median wall changes **+19.02%** and median RSS **+1.22%** relative to frozen. Closed DB size is identical across all six runs: **613,167,104 bytes (584.76 MiB)**. Pair ratios below 1 mean the candidate is slower, not faster. The result does not support accepting this candidate as a demonstrated full-import performance improvement on this graph. A different graph or host may behave differently; this small sample cannot establish universal regression or identify a stage cause.

## Independent correctness acceptance

**All six imports and all six per-run normalized correctness signatures pass and agree.** This is a functional pass on the tested surface even if the performance objective fails. Checks run in fresh CLI processes against each run's direct DB path:

- Identical summary: 1,048,099 objects, 850 classes, 811 root records, 1,042,436 reachable and 5,663 unreachable objects; 39,622,872 estimated shallow bytes.
- Exactly 1,000,000 `ScaleFixture$Node` instances; the separately returned Node[] histogram row is correctly preserved.
- Exact OQL aggregate counts: 1,000,000 Nodes, 984,375 NULL payloads. Exact signed long maximum/minimum predicates and aliased projections.
- The same long-max object address and exactly four named instance fields (`number`, `next`, `shared`, `payload`), with identical values.
- Identical four-element long-array payload (`-9223372036854775808`, `9007199254740993`, `9223372036854775807`, `0`); normalized outbound reference rows; exact SQL total incoming reference count **58,826**. Inbound page item count/truncation passes; tied inbound page ordering is intentionally not required to match.
- A **successful complete root path** with `--max-visited 2000000`, ending at the target. This deliberately avoids treating the frozen default 100k incomplete search as success. Equally valid path-choice ties are not considered failures.
- The first 20 dominator rows ordered by object_id, with matching parent and retained values.

Raw responses and normalized signatures are retained for every run; equality is not inferred from process exit alone. Queries are functional verification, **not a separately controlled query-latency benchmark**. The original frozen LIKE incompatibility, exhaustive reference-policy parity, power-loss recovery, index catalog enumeration, full million-object field equality and future storage backend correctness are outside this A/B acceptance scope. Root reported candidate 88 workspace tests/fmt/clippy/9 fault checks and standalone ldd before authorization; this run did not independently rerun those suites during the reserved measurement window.

## Attribution and scope limits

Source inspection finds the production import-path change in `heap-store/src/lib.rs` moves five secondary indexes (`fields_object`, `refs_source`, `refs_target`, `objects_class`, `array_object`) from schema creation to after all snapshot/analysis appends, before `ready` in the same transaction, with cancellation checks. The primary-key constraints remain live. The persisted lookup indexes were not intentionally removed to obtain faster results or smaller DBs.

However, candidate versus frozen **is not an index-only source build**: it also contains query frontend/lowering, nested-field and regex compatibility changes. [Full crate diff summary](index-ab-d4df122-20261212/source-diff-stat.txt), [store import diff including tests](index-ab-d4df122-20261212/import-source-diff.patch). Those query changes are outside the measured import execution path by source review, but linked-binary/layout/build differences mean this A/B does not uniquely prove a causal contribution for each source change. No stage-only harness result is substituted for full CLI wall/RSS, and totals alone do not explain allocator/index behavior.

Architecture work toward Rust implementations of MAT-style dedicated indexes/snapshots is separate from this already-started DuckDB experiment. All six planned results remain valid observations of these frozen artifacts; the new direction neither invalidates losses nor creates a performance claim for an unmeasured replacement. No additional DuckDB tuning or MAT rerun was performed.

## Evidence and reproduction

[Approved plan](INDEX_AB_PLAN.md), [runner](index_ab.py), [all import samples](index-ab-d4df122-20261212/imports.json), [summary and final binary hashes](index-ab-d4df122-20261212/summary.json), [environment/configuration](index-ab-d4df122-20261212/environment-start.json). Original baseline report/evidence were not overwritten. All six large DBs remain host-local; only compact logs/JSON/source evidence are committed.

```sh
# Fresh output directories; requires an exclusive CPU window, identical files and identities.
python3 tools/validation/index_ab.py \
  --candidate /root/code/heapdump-rs/var/candidate-d4df122/heapdump \
  --candidate-sha256 5dec719a3c03f454a381150221608efd5592ea4ee57d9ed7d85706f905c94a25 \
  --candidate-revision d4df1227cf770cc369f477f551ac6b6685f60fae \
  --work-dir /tmp/heap-index-ab-NEW \
  --evidence-dir /absolute/path/to/NEW-evidence
```

The published run used `/tmp/heap-index-ab-d4df122-20261212` and `tools/validation/index-ab-d4df122-20261212`, with the explicitly recorded resume after the validation-assertion correction. New runs should use the corrected runner and fresh directories. Do not overwrite/reuse the published sample databases as new observations.
