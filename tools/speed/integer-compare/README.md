# Exact-integer comparison: local streaming diagnostic

This candidate changes only private `numeric::compare`: two exact integral
values no longer need conversion to BigRational. Signed i64, unsigned u64 and
nonzero references compare exactly through i128; BigInts retain the existing
bit budget and compare through i128 when representable or borrowed BigInt/sign
otherwise. Reference(0) remains NULL. Decimal, IEEE, mixed-type errors, short
circuit, ordering/group keys, arithmetic, literal parsing, query APIs and storage
are unchanged.

Correctness: three new unit tests compare an extensive full-width integer and
BigInt matrix against the old rational conversion as an independent oracle,
including signed/unsigned boundaries around 2^53, u64::MAX, i128 limits, large
positive/negative values, NULL, budget errors and their ordering, decimals,
NaN, signed-zero and mixed exact/IEEE rejection. All three plus all13 existing
query-exec integration tests pass; all-target Clippy -D warnings and owned fmt
pass. No shared API/IR/root Cargo files changed.

## Actual local diagnostic

A generated source streams262144 cheap rows without heap I/O. The OQL predicate
and address/value projection are the complete MAX query shape; exactly the final
row has i64::MAX. Every run validates all262144 scanned/visited rows, exact address
and value, truncatedfalse and both explicit null cursors. This source does not
model the native adapter's I/O, allocation or class index, so it is not a heap
benchmark and cannot establish a MAT or production-runtime advantage.

Three new-process pairs ran AB/BA/AB on CPUs0,1, with all local build work paused
by parent/peer for the0.53-second measurement window. The shared machine and OS
were not fully isolated; no cold-cache or statistical confidence claim is made.
No slow sample was removed. Each raw process stdout/stderr, GNU wall/user/sys/RSS,
observed subprocess wall and internal query elapsed remains in evidence/pairs.
The internal query elapsed excludes parser setup and process startup. At this
subsecond scale GNU time has coarse0.01s granularity; it is retained rather than
substituted for the higher-resolution diagnostic timer.

| Pair/order | Baseline query seconds | Candidate query seconds |
| --- | ---: | ---: |
| 0 A/B | 0.086777151 | 0.078867090 |
| 1 B/A | 0.085423486 | 0.075896295 |
| 2 A/B | 0.101623685 | 0.076623724 |
| Median | 0.086777151 | 0.076623724 |

The observed local ratio of medians is1.133x (11.70% less elapsed); this is only
an interpreter-focused diagnostic. A frozen release CLI with a real unchanged
snapshot still needs independent A/B validation by root.

## Allocation observation and limits

The diagnostic's System allocator wrapper is outside the product. Separate
count-enabled passes record allocation/reallocation calls and cumulative
requested bytes, not retained memory or RSS. Both arms recorded exactly524318
calls and7081443 requested bytes. **No allocation reduction was measured.**
The installed num-bigint0.4.8 uses inline storage for small digits, so avoiding
machine-integer rational construction saves conversion/comparison work without
necessarily removing allocations. The counted-pass elapsed values are retained
but are not paired timing samples. The wrapper remains installed in timed runs,
with counting disabled; its flag-check overhead is also not product behavior.

## Reproduction and provenance

Both frozen local diagnostic binaries and SHA fingerprints are in
`evidence/provenance.json`; they remain on the cache disk. Baseline numeric code
is from parent620849b, candidate differs only in numeric comparison (tests compile
out of release). The harness Cargo.lock pins its dependency graph; it is separate
from the unchanged root lock. `src/main.rs` contains the diagnostic-only allocator
wrapper, and no Java, unsafe allocator code or counters enter product crates.

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/perf-speed cargo build --release --manifest-path tools/speed/integer-compare/Cargo.toml --offline -j2
python3 tools/speed/integer-compare/run_pairs.py --baseline /mnt/wsl-cache/heapdump-rs/perf-speed-frozen/baseline-query-diagnostic --candidate /mnt/wsl-cache/heapdump-rs/perf-speed-frozen/candidate-query-diagnostic --output NEW-DIRECTORY
```

The runner refuses different binary fingerprints or existing output directories.
Rebuilding current source produces the candidate, not the baseline; reconstruct
baseline from the pinned parent in an independent worktree with this diagnostic
harness. Existing binaries, raw measurements and logs must remain unchanged.
The final harness source has a lint-only `expect` for exact JSON string validation
outside timing; runtime measurement/allocator logic is unchanged from both freezes.
`evidence/manifest.json` covers every archived raw file, including tests/provenance.
No SSH, MAT, heap download/import or remote computation occurred in this task.
