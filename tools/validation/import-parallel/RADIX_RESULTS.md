# Flamegraph-driven parser sorting optimization

Release-stage test, original9,974,245,298-byte H2 source, CPU0,1, two parser workers in both arms.
Original SHA and canonical signature/count gates are the same as RESULTS.md.
Baseline binary ad206e2a… was originally built at8256808; the runner labels its baseline source7300480,
a later tree with identical parser/probe code. Candidate f7f906e, binary7e7a6617….
No old timing samples were pooled. AB/BA/AB, all six processes and exact signatures passed.

| Pair | Baseline parse seconds | Candidate parse seconds |
|---|---:|---:|
| 1 | 7.443880 | 5.912360 |
| 2 | 7.331122 | 6.096645 |
| 3 | 7.164843 | 5.958610 |

Medians **7.331s → 5.959s**, 18.72% less parser time (1.230×).
Process peak RSS medians 3860468 vs 3860464KiB (includes signature verification).

## Profile evidence

[Before flamegraph](flame-20261213-b/before/flamegraph.svg) · [after flamegraph](flame-20261213-b/after/flamegraph.svg).
Release debug1 with frame pointers;199Hz cpu-clock; full probe includes post-parse signature verification.
Both captures report zero lost samples. Signature SHA is a separate branch and is not parser work.
Before: quicksort self16.33%, inclusive17.43% of whole-probe sampled CPU.
After: radix self5.28% plus sort entry0.67% and small comparison fallback; quicksort self1.06%.
Percentages have different total denominators and are not absolute wall-time shares.
The untimed profile runs are separate from the six ordinary release timing processes.

Largest remaining visible costs: kernel page clearing, file-to-buffer copying, and instance decoding.
They require attribution/measurement before further optimization.

## Implementation and checks

In-place MSD radix distribution over full u64 addresses, skips invariant high bytes,
small buckets use standard comparison sort; at most eight levels of fixed bucket cursors.
No second full object table, no unsafe code, bounded cancellation checks.
Complete-record permutation tests cover random/full-range, compressed aligned addresses,
sorted/reversed/equal/extreme duplicate keys and256 cutoff boundaries. Existing duplicate-ID rejection remains.
174 workspace tests passed (one existing ignored); workspace all-target clippy with warnings denied passed.
28 CLI mode fault checks passed; release CLI build passed. No source/storage format or release-tag change.

This is parser-stage evidence, not whole-import or MAT superiority. Default parser threads remain1;
the measured speed ratio applies to the pinned two-worker experiment.

[Raw timed samples](radix-20261213-c/samples.json) · [source gates](radix-20261213-c/source-hashes.json).
