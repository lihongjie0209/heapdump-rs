# Direct typed primitive fields: independent full-H2 query A/B

Window root-h2-typed-field-ab-20261212-15 completed six queries/three pairs and
seven entire DB SHA checks; no failure/retry/omitted sample, import/MAT/copy/cache
flush. Frozen previous product1eb2c03
SHA7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf
versus typed-field36f029c
SHA63e0328aea892d5185c2e8307a9ed9d7c8a15eb7078fbe1dedd6956c5862a53f.
CPU0/1, new processes, same16946302855B immutable existing database
SHA87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa;
full SHA before every query and at end, outside timer. This is SHA-warmed input,
not cold-cache or historical sample pooling.

| Pair/order | Old wall s | Typed wall s | Old user s | Typed user s |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 3.89 | 3.56 | 2.95 | 2.63 |
| 2 BA | 3.85 | 3.50 | 2.88 | 2.60 |
| 3 AB | 3.94 | 3.52 | 2.92 | 2.43 |

Medians wall3.89->3.52s (-9.51%), user2.92->2.60s (-10.96%); all paired wall/user
measurements improved. System medians0.98->0.98 unchanged; peak11036->11148KiB
not lower. Complete6266176-row ValueBigint scan, exactMAX address/value projection,
truncatedfalse and both null cursors match across all6outputs. No COUNT/OBJECTS,
precision truncation, predicate shortcut, cache-size or class-page change.

The candidate returns machine values from the same complete validated field
path, avoiding HeapValue type/value String formatting then parsing for instance
primitives. Static Stored metadata, legacy HeapValue formatting, Char numericText,
IEEE negative-zero/inf/NaN query policy, ordinals and all raw/layout/bounds checks
are preserved by regression tests. Parser typed values preserve original NaN bits;
query mapping retains prior string-roundtrip NaN canonicalization. This workload
is Long fields; it is not a benchmark for every primitive type or arbitrary query.

All raw GNU+observed wall/user/sys/RSS/commands/env/result/hash/memory logs are in
raw/, individually matched against the remote manifest on SCP. summary.json
records all samples. Root runner16101 exit0 preceded controller62511 normal exit;
capacity lease log separately archived. Previous15 windows/results are untouched.
No new snapshot was written. Generated H2 input, sharedWSL2 host and n=3 limits
apply; no freshMAT comparison, causal cross-window multiplier or p95 claim.
