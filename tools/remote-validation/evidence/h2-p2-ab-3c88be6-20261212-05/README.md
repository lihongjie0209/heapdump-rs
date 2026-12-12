# Completed frozen V2/P2 A/B

Root window root-h2-p2-ab-20261212-05, three pairs PASS, no failures/retries/outlier
omissions. CPU released after runner exit0 and process-table check. Controller
root-owned session29636 used explicit80GiB floor/planned115GiB, initial195GiB;
actual initial D free214868774912B. All guest resource/lease guards remained valid.
No MAT/profile concurrency or source copies/deletions of old data.

Baseline V2 e0726bd SHA38e74d1ac698f2cf0eee960698047b12ae1bcddf493725dd6b5afadb2159ca27;
candidate P2 3c88be6 SHA73b80ab6268f524fd863abad41321c34cd8adc34248f6d9a4b7b23668db32399.
Same frozen controlled H2 input9974245298B/b25 SHA as preceding experiments; not a
public production capture. Source private paths hardlink canonical, both RHEAP002.

| Pair | V2 import s | P2 import s | V2 MAX s | P2 MAX s |
| --- | ---: | ---: | ---: | ---: |
| 0 A/B | 73.84 | 67.54 | 6.00 | 6.01 |
| 1 B/A | 67.50 | 61.54 | 10.97 | 10.02 |
| 2 A/B | 69.32 | 63.94 | 10.38 | 8.58 |
| Median | 69.32 | 63.94 | 10.38 | 8.58 |

Import median reduction7.76%, speed ratio1.084x; all three paired ratios
1.093/1.097/1.084x. User CPU median47.97->43.24s, supporting reduced duplicate
parser work. System medians20.67->19.24s also vary with I/O. Peak import RSS
medians6212416->6212356KiB, effectively unchanged; database bytes identical
16946302855 in all six outputs. Query user medians5.04->5.00s are effectively
unchanged. Its wall variation tracks system/cache effects; do not claim P2's
import-only change makes queries1.21x faster merely from their wall medians.

Each engine's adjacent timed query preceded histogram/info/reopen/hash work.
All three pairs passed complete ordinary136 H2 class maps, exact MAX address/value
multiset, N32336395/E77838532/shallow metadata and source-private unlink + DB MOVE
independent reopening with empty PATH/catalog. First pair additionally required
ENTIRE FILE BYTE IDENTITY including class index, warnings, header, TOC, raw payload
and analysis: both16946302855 bytes, SHA
87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa.
Bounded class-index bucket/member checks also passed. Full original semantic
payload/ref/path comparison is not newly claimed; this is same-format persisted
byte equality against frozen baseline.

129 small raw evidence files412865B copied back and individually verified against
manifest.json. Exact commands/env, time/RSS/memory logs, all samples and proof
remain in raw/. summary.json contains all individual metrics and computed ratios.
Large snapshots retained at remote runs/h2-p2-ab-3c88be6-20261212-05; no10GB payload
was copied back. Root controller log remains separately owned at
/tmp/heap-host-guards/root-h2-p2-ab-20261212-05.jsonl; not claimed included here.
No pooling with old V1/V2 or interrupted MAT samples. No universal performance
claim follows from one generated workload and three pairs.
