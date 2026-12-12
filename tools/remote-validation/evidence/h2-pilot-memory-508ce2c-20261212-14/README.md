# Packed import facts: H2 pilot complete-import A/B

Six fresh complete imports and7 original-source SHA checks passed, no retry,
failed or dropped sample. Root window root-h2-pilot-memory-ab-20261212-14,
CPU0/1, controlled mature H2 application with50000 SQL rows (not production).
Input242407538B, SHAa7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b.
Old-fact+integer source6690aed
SHA767033f7254d24662bf93abe3870490a6d5b3500ea47b41720fefa3023f6ac1b;
packed-fact+same-integer source508ce2c
SHA17d9a90cddc1113fa9066b7c690772fbc38fe03e4203721e76469c4c36ba53e7.
The later opaque row-context change is not included in this import experiment.

| Pair/order | Old import s | Packed import s | Old peak KiB | Packed peak KiB |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 1.29 | 1.25 | 166312 | 123764 |
| 2 BA | 1.28 | 1.24 | 166324 | 123736 |
| 3 AB | 1.30 | 1.26 | 166208 | 123780 |

Medians: complete import wall1.29->1.25s (-3.10%, small); peak166312->123764KiB
(162.41->120.86MiB, -25.58%). User0.63->0.63s unchanged; sys0.54->0.49s.
All3paired wall/peak values improved, but the wall difference is small. Only
import commands enter these performance samples. Following info/summary/histogram
and complete MAX/MIN commands are functional checks, not query timing benchmarks.
All their raw timing and outputs remain in raw/.

Every import was fresh reusedfalse, from a private canonical source hardlink with
same basenameheap.hprof; before each import original-source SHA warming happened
outside GNU timing. No cold-cache claim, historical pooling or outlier deletion.
After each import the PRIVATE source link was removed, only the DB was MOVED to
an otherwise empty directory, and reopened with an outside empty catalog/TMPDIR
and nonexistentPATH/JAVA_HOME. All6ONLY-file inventories passed, all old data and
six new snapshots remain. 85GiBhost startup/80runtime plus explicit planned5GiB,
actual allocated-byte cap excluding source inode, memory/swap/900s/owned-process
cleanup guards were active and never failed.

All6files are415906944B, whole SHA
44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a.
No hash normalization: embedded raw source, objects, edges, class/CSR indexes,
strong analysis, warnings and metadata are byte-identical. Complete summary/
histogram136 ordinary H2 classes and exact MAX1/MIN2 address/value results with
100202 scanned_rows and null cursors matched first baseline.3class counts also
match frozen independent pilot MAT/native results. Per-run info path is checked
against the actual moved DB (paths naturally differ) and saved unchanged; all
fixed info source/schema identities are checked explicitly.

This establishes complete-import memory improvement for this242MB pilot. It does
not establish full10GB import peak/time: the separate10GB experiment measures
parser+resolve only, with no writer/graph/dominators. No MAT run or ratio is
claimed. n=3 and shared WSL2 host/cache/output/startup limitations remain.
raw/ files individually verified against remote manifest.json; summary.json has
all values and medians. Root runner32714 exited0 before controller76817 ended;
its complete physical-volume log is separately archived. No new large file was
copied to local storage.
