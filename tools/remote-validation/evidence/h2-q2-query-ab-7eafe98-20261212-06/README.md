# Completed Q2 immutable-file query-only A/B

Root window root-h2-q2-query-ab-20261212-06; six queries/three pairs and seven whole
file SHA checks PASS, no failure/retry/outlier removal. CPU released after runner
exit0 and process-table check confirmed no P2/Q2 query processes. Root controller
session98359 supplied explicit80GiB/planned0 lease; initial D free113198845952B.
No imports, DB copies, MAT, graph analysis, old-file deletion or profiling occurred.

Baseline P2 source3c88be6 SHA73b80ab6268f524fd863abad41321c34cd8adc34248f6d9a4b7b23668db32399;
Q2 source7eafe98 SHA93732103052fe5b97cfd59bdd29c17c2df7c5a7abdcd8073ad0b72902433dc14.
Same existing immutable16946302855B P2 pair0 DB, SHA
87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa.
Every query had a complete full-file SHA warmup outside timing; final seventh hash
also unchanged. No query warmup/cache flush. Each query was a new process, CPU01,
empty PATH/JAVA_HOME/LD_LIBRARY_PATH and fresh empty cwd/catalog. This intentionally
SHA-warmed protocol is separate from earlier import-adjacent samples, never pooled.

| Pair | Order | P2 wall s | Q2 wall s | P2 user s | Q2 user s |
| --- | --- | ---: | ---: | ---: | ---: |
| 0 | A/B | 5.89 | 5.44 | 4.85 | 4.38 |
| 1 | B/A | 5.88 | 5.43 | 4.95 | 4.36 |
| 2 | A/B | 6.02 | 5.32 | 4.97 | 4.33 |
| Median | | 5.89 | 5.43 | 4.95 | 4.36 |

Wall median reduction7.81%, ratio1.085x; paired ratios1.083/1.083/1.132x.
User CPU median reduction11.92%, system medians1.01->0.98s. RSS medians10860->11544KiB
(+684KiB, approximately0.67MiB). This measures the frozen read-handle-cache change
on one full-class predicate scan and one controlled H2 capture; not all queries,
not general Rust/MAT superiority, and no new import-performance conclusion.

All complete data matched the first baseline exactly: address12885736432,
value9223372036854775807, scanned_rows6266176, null next_cursor AND next_offset,
truncatedfalse. The golden1 object is an actual frozen heap result, not SQL row
count assumption.6266176 class candidates differ from32336395 total heap objects.
No precision conversion or partial-page comparison was used. Database source had
already been deleted/moved in the P2 protocol; queries use only its independent DB.

32 small raw files22379B copied back, individually SHA verified against manifest.
Exact command/environment/time/RSS/memory/result and all seven pre/post file hash
logs remain in raw/. summary.json gives all individual measurements. No database
payload was copied back. Root controller JSONL is separately owned at
/tmp/heap-host-guards/root-h2-q2-query-ab-20261212-06.jsonl, not claimed included.
The full original payload/ref/path semantic limitations from prior reports remain.
