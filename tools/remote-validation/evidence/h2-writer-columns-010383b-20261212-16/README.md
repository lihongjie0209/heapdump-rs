# Deferred graph columns: complete H2 pilot import A/B

All6 fresh imports, complete functional gates,6whole-file checks and7original
source SHA checks passed. No failure/retry/omitted sample, MAT or old-data removal.
Root window root-h2-writer-columns-ab-20261212-16, CPU0/1,242407538B H2 pilot
SHAa7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b.
Baseline typed-field36f029c
SHA63e0328aea892d5185c2e8307a9ed9d7c8a15eb7078fbe1dedd6956c5862a53f;
candidate010383b
SHAbaeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da.
Both include the same typed query path; only writer lifecycle/readback differs.

| Pair/order | Old import s | Deferred import s | Old peak KiB | Deferred peak KiB |
| --- | ---: | ---: | ---: | ---: |
| 1 AB | 1.25 | 1.27 | 123448 | 111324 |
| 2 BA | 1.30 | 1.26 | 123520 | 111436 |
| 3 AB | 1.26 | 1.27 | 123636 | 111524 |

Peak medians123520->111436KiB (120.625->108.824MiB),9.78%lower; every paired
RSS improved. Import wall medians1.26->1.27s (+0.79%, effectively flat/slightly
slower), user0.62->0.62 unchanged, sys0.51->0.52s. Do NOT call this import speedup.
The implementation is retained for a clear measured memory reduction with small
observed timing cost on this pilot, while recording the additional-read tradeoff.

It removes concurrent16*N graph-address/shallow storage alongside64*N object
facts: object/class-index encoding order remains unchanged, then facts/staging
are dropped and BufWriter flushed. A separately opened descriptor reads only
fixed-width object records in at most256KiB heap blocks, explicitLE offsets0/48,
without touching the writer cursor. Bounds/count/width/filelength/address-order
and cancellation checks remain; read failure cleans up unpublished output.
No CSR cursor/cache/index format or source-fingerprint/fsync policy change.
Logical extra reading is64*N bytes; for this775540-object pilot47.34MiB, for
32m-object fullH2 about1.93GiB (estimate, NOT a measured full-import cost). Full10GB
writer peak/time has not been benchmarked and cannot be inferred from this pilot.

All6files exactly415906944B, pinned knownSHA
44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a,
including embedded raw/object/edge/class/CSR/strong analysis/warnings/metadata.
Every private source hardlink was removed; only DB MOVED into empty directory,
then outside emptycatalog/TMPDIR/nonexistentPATH reopens succeeded. Complete
summary/hist136classes/MAX1/MIN2/scanned100202/nullcursors matched raw baseline
data. Info paths checked against each actual DB, not normalized into heap data.
Following functional command times are retained but are not query benchmarks.

Before each timed import sourceSHA warmup was outside timing. All snapshots and
old artifacts remain. Explicit3GiB new-output budget covers6*415906944B≈2.324GiB
plus logs, checked by allocated inode bytes; startup host>=83GiB and runtime>=80GiB
floor unchanged, not an approval to fill disk. Guest/RAM/swap/900s/owned group
checks passed. Root runner81357 exit0 preceded controller31229 normal exit.

raw/ contains all command/env/stdout/stderr/time/memory/hashes/inventories; each
file matched the remote manifest on SCP. summary.json retains every sample and
computed median. n=3, generated application workload, SHA-warmed sharedWSL2 host
limits apply. No MAT or causal cross-window multiplier is claimed.
