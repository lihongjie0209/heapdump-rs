# Packed import facts: full-H2 read-only parser-stage A/B

All six new-process parses and seven original-source SHA checks PASS. This is
**parser+resolve only**, not complete import, persisted indexes or dominators.
Root window root-h2-parser-memory-ab-20261212-12; CPU0/1, source9974245298B,
SHAb25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597.
Each run was preceded by a complete source SHA outside timing; no cache flush.
No MAT, new DB, data copies, deletions, retries or discarded samples.

Same tools/memory/parse-probe source and lock; old model/parser source620849b
(productQ4), probe SHA bd0d93a62a1773548916c4f76457558d17a4dd1e84b9a967f16b8135606d0fa2;
packed parser source508ce2c, featurepacked-import, probe SHA
 e6dcb371d8a46fe41584cb938d2f88347db8ba03acf1b3eaa18f0bb8253cd0a1.
Private integer-compare code is not linked into the parser diagnostic.

| Pair/order | Old scan s | Packed scan s | Old scan HWM KiB | Packed scan HWM KiB |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 10.458717 | 8.672566 | 5578304 | 3856800 |
| 2 BA | 10.525396 | 8.313309 | 5578424 | 3856836 |
| 3 AB | 10.055991 | 8.785328 | 5578180 | 3856868 |

Primary stage medians: scan10.458717->8.672566s (-17.08%); scan HWM5578304->3856836KiB
(about5.320->3.678GiB, -30.86%, about1.642GiB lower). All three paired stages
improved. The internal scan timer and /proc/self/status HWM are captured BEFORE
canonical semantic hashing. GNU process wall13.65->11.69s and peak5580348->3858784KiB
include scan+hash+output, not only parsing; all raw user/sys/RSS values are retained.
Type sizes80/40 versus64/24 were checked for each run. Vec capacities and data
lengths are separately recorded; reserved capacity bytes are not RSS.

All32336395 objects and77838532 edges were canonically hashed in order, including
full addresses, offsets, option presence, kind/type, reference site/ordinal and
strength, plus complete metadata/header/deferred-warning slot. Every digest and
count matched first frozen baseline. No subset sampling, expanded whole fact
array, normalization of field values or integer truncation. The two identical
canonical hashing loops use only a bounded1MiB batch, and measure their own time.
Public reader facts and native V2 disk representation are unchanged; complete
writer/query behavior still requires the separate full-pipeline tests.

This proves a substantial parser-stage memory improvement on this controlled
H2 capture. It does not show full10GB import RSS is3.678GiB or import is17% faster;
writer/graph/index/serialization stages were deliberately not run. There is no
MAT comparison or universal workload claim. Generated application data, shared
WSL2 host, SHA-warmed input and n=3 limitations remain.

raw/ preserves commands, all stdout/stderr/GNUtime/memory and source hash records;
files individually matched remote manifest.json after SCP. summary.json contains
all rounds, medians and percentage calculations. Root host controller43804 exited
normally after runner39863 exit0; its full physical-volume lease log is archived
separately. No new large file was created.
