# Exact integer comparison: independent real-H2 query A/B

All six new-process full-class queries and seven whole-file SHA checks passed.
Root window root-h2-integer-speed-ab-20261212-11; no failure, retry, omitted sample,
MAT/import/cache flush or extra query experiment. Frozen Q4 source0b163cb
SHAa0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75
versus integer compare source6690aed
SHA767033f7254d24662bf93abe3870490a6d5b3500ea47b41720fefa3023f6ac1b.
Same existing16946302855B DB, SHA87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa.
Every timed query preceded a full DB hash outside timing. CPU0/1, new isolated
cwd/catalog/PATH-nonexistent processes, complete MAX address/value projection,
6266176 scanned_rows, null next_cursor/next_offset, truncatedfalse.

| Pair/order | Q4 wall s | Integer wall s | Q4 user s | Integer user s |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 4.99 | 4.62 | 3.99 | 3.57 |
| 2 BA | 4.83 | 4.78 | 3.81 | 3.81 |
| 3 AB | 4.88 | 4.82 | 3.82 | 3.95 |

Wall medians4.88->4.78s (2.05% reduction); user3.82->3.81s essentially unchanged,
last-pair CPU regressed3.82->3.95s. System medians0.97->0.98s; RSS11176->11380KiB.
This is a weak, small wall improvement; do not call it a strong query gain or
an allocation benefit. The local generated-stream micro result was larger but
is a different workload; its allocation counts were equal. All slower samples
remain. No cross-window or MAT ratio follows from this experiment.

raw/ contains complete commands/env/results/timing/memory/status and all seven
DB hashes, individually verified against manifest.json after SCP. summary.json
records medians and all samples. Root host controller11021 exited normally after
runner86904 exit0; its complete capacity lease log is separately archived by root.
No snapshot/source or previous evidence was copied, modified or deleted.
