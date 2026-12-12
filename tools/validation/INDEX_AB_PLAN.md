# Deferred-secondary-index candidate: independent paired CLI validation

Status: **prepared only; no candidate imported and no heavy measurements run**. Wait for root's candidate absolute path, SHA-256, source revision and explicit CPU window. Do not overwrite `docs/COMPARISON_REPORT.md` or its frozen evidence. This experiment concerns a Rust store optimization, not a repeat of MAT measurements.

## Fixed inputs and execution

- Frozen executable: `/root/code/heapdump-rs/var/frozen-e2f079e/heapdump`; expected SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`; source `e2f079e4f7c0144ea134013d92fa9462718c7d46`.
- Same original real 1m Node dump: `/tmp/heap-independent-validation-20261212/large.hprof`, 71,374,818 bytes; SHA-256 `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`.
- Both binaries pinned to CPUs **0,1**, sequentially, with baseline store thread setting 2. Candidate must preserve that setting and workload semantics; root supplies its revision and build configuration. No profiling/build workload in this reserved window. No JVM generation or MAT invocation.
- Six full imports, sequence **frozen, candidate, candidate, frozen, frozen, candidate**: three alternating-order pairs. Three samples per binary minimum; preserve every run, including regressions. Do not adaptively discard slow runs. A failure stops the experiment and preserves partial evidence; do not silently replace failed samples.
- Every run gets a new empty directory, DB path and catalog. Same input source; omit `--force`; assert successful envelope and `reused=false`. Import timing includes parse, graph/analysis, payload persistence, secondary indexes and final checkpoint/publication. Do not compare a stage-only harness to real CLI imports.
- Warm-input protocol: compute full input and current executable SHA before **each** timed import, excluded from timing. This fixes identities and gives both tools similarly warm input/binary pages; do not call the results cold-cache. No OS cache drop. Binary SHA rechecked at end. Physical source copies are unnecessary.
- GNU `/usr/bin/time` records wall/user/sys seconds and peak RSS KiB. Also retain external observed wall with the existing polling-overhead caveat. Record closed DB bytes immediately after import, any unexpected sidecars, command, stdout/stderr, pair/run order and environment. Timer timeout **300 seconds**, killing the process group on timeout. Keep all six DBs until review; allow roughly 4 GiB plus headroom.

## Untimed correctness after each import

Use new CLI processes against that run's direct DB path, retaining complete JSON responses:

1. summary: object/class/root/reachable/unreachable counts and shallow bytes equal across all six;
2. Node histogram exactly 1,000,000;
3. OQL exact counts: 1,000,000 Nodes, 984,375 NULL payloads; exact signed long max/min filters;
4. target object address for long-max Node; exactly four fields (`number,next,shared,payload`) and matching values;
5. its long-array payload, outbound references, and SQL count of **all** incoming references; inbound page checked for successful truncation/count rather than identical tied page selection;
6. root path with `--max-visited 2000000` must be complete/found at the target. Default 100k baseline failure is already documented and is not used as a successful correctness reference;
7. ordered dominator rows by object_id, including parent and retained values, equal across binaries.

Compare exact normalized query signatures against the first frozen run. Reference ordering ties and equally valid path choices are not treated as regressions; exact incoming totals and path endpoints/status remain checked. These checks assess index-build reordering regressions, not complete parser/retained correctness or a re-evaluation of the known frozen LIKE bug. Query time is outside import measurements; full query performance benchmarking is not in this first optimization test.

## Reporting and interpretation

Write a **new** evidence directory and a separate follow-up summary under `tools/validation/`; do not amend the original comparison report. Report per-run numbers, median/min/max wall/user/sys/RSS/DB bytes for each binary, each paired frozen/candidate wall ratio and whether every pair improves. Three observations cannot support meaningful population p95 or statistical significance. State RSS/disk regressions even if wall improves; give no universal MAT-superiority claim. Candidate query failures or changed semantics block acceptance. No arbitrary performance threshold is invented in advance; root/user assess the concrete measured tradeoff.

Prepared runner: `tools/validation/index_ab.py`. Syntax is checked only; its workload path has not executed. Root supplies the placeholders and window before this is invoked:

```sh
python3 tools/validation/index_ab.py \
  --candidate /absolute/path/from/root/heapdump \
  --candidate-sha256 CANDIDATE_SHA256 \
  --candidate-revision CANDIDATE_SOURCE_REVISION \
  --work-dir /tmp/heap-index-ab-UNIQUE \
  --evidence-dir /root/code/heapdump-rs-worktrees/cli-validation/tools/validation/index-ab-UNIQUE
```

The runner refuses existing or nested output directories, mismatched frozen/candidate/input hashes, fewer than three pairs, or CPU affinity without both 0 and 1. Evidence goes only to the supplied new directory. Parent receives progress/failures through HERDR and the final owned commit; no product code edits.
