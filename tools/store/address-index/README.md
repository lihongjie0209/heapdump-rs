# Compact address directory: local microbenchmark

This is an independently measurable writer-only candidate. It replaces the
per-object HashMap with a directory borrowing the existing sorted address column.
Bucket bits are `min(16,bit_length(N))`; empty snapshots allocate no directory.
Range-relative high bits select a bucket, then binary search returns the exact
snapshot-local dense ID. Range checks precede subtraction, including full u64
and high-address cases. Directory allocation is at most 65537 u32 values
(262148 bytes), independent of N above the small-snapshot threshold. This is not
an address copy or another persistent index, and changes no file bytes/API.

Run against the integrated workspace:

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/address-micro cargo test -p heap-snapshot --release --lib -j2 address_mapping_release_microbenchmark -- --ignored --nocapture
```

The recorded run used an isolated equivalent manifest to avoid changes to root
Cargo files; the exact command/toolchain and dependency lock are preserved in
provenance.json and harness-Cargo.lock. It was local, never SSH/remote/full-dump.
Every HashMap uses the standard randomized RandomState. All query results are
compared individually before timing; the timing checksum is not the correctness
oracle. Build timing is separate from lookup timing. The address data are already
sorted for both maps, as in the writer. Build order was hash then radix once;
lookup order alternated for three rounds over the same mixed hit/miss sequence.
These are in-process diagnostic rounds, not three independent dump benchmarks.

| Distribution | Hash build ms | Radix build ms | Hash lookup median ms | Radix lookup median ms |
| --- | ---: | ---: | ---: | ---: |
| Dense | 38.05 | 1.65 | 93.56 | 33.57 |
| Uniform high addresses | 24.48 | 1.15 | 87.11 | 13.03 |
| H2-like object groups / payload gaps | 14.02 | 0.84 | 51.82 | 13.65 |
| H2-like groups plus one huge outlier | 15.49 | 1.58 | 44.49 | 61.68 |
| Full-u64 random addresses/queries | 12.50 | 2.49 | 47.41 | 14.69 |
| Adversarial concentrated range | 11.95 | 1.26 | 73.77 | 72.55 |

Each case has about 262k stored addresses and 524288 lookups per round. Directory
allocation is 262148 bytes; the reference HashMap reports capacity458752 entries.
This is not a measured HashMap allocation/RSS byte count. Raw per-round results
are retained; timings show visible jitter. No CPU isolation or cold-cache claim
is made, and no speed ratio is extrapolated to a real dump.

**Known regression:** a distant outlier can collapse most addresses into one
bucket. Lookup remains O(log N), not a linear scan, but the H2-like outlier case
was about 1.39 times slower in the observed lookup median. No fallback/new hasher
or larger cache was silently added. Import behavior depends on address shape,
lookup count, construction cost and all other phases; faster build or a slower
lookup alone is not an end-to-end conclusion. The object-sized mapping allocation
is removed, but total RSS peak still depends on fact/CSR/parser phases and allocator
high-water behavior. Real balanced A/B import and resource measurements remain
required before claiming a benefit or deciding whether this should be the default.
