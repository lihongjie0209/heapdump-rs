# Opaque native row identity: independent real-H2 query A/B

All6 new-process queries and7 complete DB SHA checks passed, without retry,
failure, omitted sample, MAT/import/data-copy/cache flush or extra timing run.
Root window root-h2-row-context-ab-20261212-13. Baseline packed+integer source508ce2c,
SHA17d9a90cddc1113fa9066b7c690772fbc38fe03e4203721e76469c4c36ba53e7;
candidate source1eb2c03,
SHA7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf.
Only this additional row-context change is isolated; do not combine times with
previous integer-only or Q4 windows. CPU0/1, complete6266176 ValueBigint class
scan and exactMAX address/value projection, both cursorsnull/truncatedfalse.
Same16946302855B file, SHA87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa.
Each timed command is preceded by full-file SHA warming OUTSIDE timing. Every
query is a new process with empty cwd/catalog/PATH, no query warmup.

| Pair/order | Old wall s | Opaque wall s | Old user s | Opaque user s |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 4.79 | 3.91 | 3.73 | 2.93 |
| 2 BA | 4.81 | 4.02 | 3.84 | 2.96 |
| 3 AB | 4.99 | 3.99 | 3.81 | 3.04 |

Medians4.81->3.99s (17.05% wall reduction), user3.81->2.96s (-22.31%). All3paired
wall/user times improved. System0.97->1.02s and RSS11436->11524KiB are effectively
unchanged/slightly higher; no RSS/system-time improvement is claimed. Native
object rows now use an adapter-owned optional token instead of two String keys
and a populated BTreeMap. The interpreter only preserves the token, never exposes
it as a user column, and includes QueryRow size in retained-row accounting.
Public full-u64 object addresses, source kind, fields/chains/wildcards/fallback,
NULL/exact numbers and row budgets remain tested. No IR/predicate shortcut.

All complete result data matched first baseline exactly; no precision truncation,
COUNT/OBJECTS substitute or sampled-only result. raw/ retains every GNU/observed
wall/user/sys/RSS/result/command and memory/hash record, verified against remote
manifest.json on SCP. Root runner92180 exited0 before controller87688 ended;
physical-volume logs are separately archived by root. n=3, SHA-warmed shared WSL2
host and one generated H2 workload limits remain; this is not a MAT comparison,
cold-cache result, reliablep95 or universal query-speed guarantee.
