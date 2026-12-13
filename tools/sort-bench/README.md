# Heap object sorting experiment

Isolated development workspace. Production Cargo/lock/dependencies are unchanged.
The benchmark uses the actual64-byte ImportObjectFact and includes the production
MSD implementation by source path. No upstream source is copied into production.

## Research consulted

- [Engineering In-place (Shared-memory) Sorting Algorithms](https://arxiv.org/abs/2009.13569v2), Axtmann et al.,2021. Block distribution, locality and robust handling of skew matter; paper speed ratios are not our results.
- [IPS4o source](https://github.com/ips4o/ips4o), BSD-2-Clause, C++ implementation. Reviewed as a future blockwise/parallel direction, not implemented or timed here.
- [Regions Sort](https://jshun.csail.mit.edu/RegionsSort.pdf), Obeya et al.,SPAA2019. Models dependent swaps to parallelize in-place radix sorting. Reviewed, not implemented/timed here.
- [radsort](https://github.com/JakubValtar/radsort), pinned0.1.1, MIT OR Apache-2.0. LSD radix, skips invariant bytes. Direct sorting allocates full-size scratch; cached-key sorting reduces record movement using key/index pairs.
- [rdst](https://github.com/Nessex/rdst), pinned0.20.14, MIT OR Apache-2.0. Configurable single/parallel radix algorithms and low-memory tuner. We test low-memory parallel sorting of key/index pairs plus measured in-place record permutation.
- [Rayon](https://github.com/rayon-rs/rayon), pinned1.11.0, MIT OR Apache-2.0. Parallel comparison sort, fixed two-thread global pool shared with rdst.

These projects make workload-dependent claims. The test does not assume a paper
winner will win on HPROF records, and does not label Rayon/rdst as IPS4o/Regions.

## Method

`heap-sort-bench synthetic COUNT DISTRIBUTION` or `heap-sort-bench real SOURCE all`.
Synthetic distributions: random full-u64, aligned/compressed addresses, sorted,
reverse, all equal, local sorted runs. Maximum synthetic count40million.

Real mode parses the source read-only, keeps actual complete records, drops graph
edges/metadata, then restores input order by unique original HPROF record offsets.
No source copy/snapshot is written. This reproduces pre-address-sort record order
for a single snapshot (all object kinds carry their source record offsets).

Each of six algorithms runs three times. Round1 is forward, round2 reverse,
round3 rotated; no samples discarded. Each timed invocation includes all sorting
allocations/key extraction/permutation and parallel task overhead, but excludes
input cloning, source parsing, input-order restoration and full SHA verification.
Two-thread pool startup is excluded and reused. These are warm in-process sorting
measurements, not fresh-process parse/import or cold-cache timing.

After every timed sort, verify address ordering, normalize equal-address ties
outside the timer, then SHA-256 every field of every complete record against the
standard `(address,record_offset)` reference. Values are not printed. Duplicate
keys are a stress input; production parser still rejects duplicate object IDs.

Temporary-memory tradeoffs are described from algorithms, not inferred from the
process maximum RSS (which includes parser/setup and all algorithms). radsort
direct needs O(N*64) scratch; cached-key/indirect paths need O(N) key/index arrays;
current MSD uses fixed bucket cursors and no second full table. Benchmark and
syntax/unit checks are not full end-to-end validation of a replacement.

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/sort-bench-target cargo test --locked --manifest-path tools/sort-bench/Cargo.toml -j2
CARGO_TARGET_DIR=/mnt/wsl-cache/sort-bench-target cargo build --release --locked --manifest-path tools/sort-bench/Cargo.toml -j2
```

Remote runs require the existing root-controlled80GiB physical-volume lease,
fixedCPU0,1, source/binary SHA gates, bounded owned process group and logs. All
artifact files must be fresh and retained. No other project files are deleted.
