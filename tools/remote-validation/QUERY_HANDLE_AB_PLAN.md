# Prepared Q2 read-handle query-only A/B

LOCAL PREPARATION ONLY: no SSH, upload, real database hash, build or workload run.
Root must approve the exact driver and open window06 with a real valid80GiB lease.
Controller's new explicit planned-write-gib0 is for this read-only experiment only;
old115 import budget/default160 policies remain unchanged.

Baseline P2 source3c88be6, binary SHA
73b80ab6268f524fd863abad41321c34cd8adc34248f6d9a4b7b23668db32399.
Candidate Q2 source7eafe98, SHA
93732103052fe5b97cfd59bdd29c17c2df7c5a7abdcd8073ad0b72902433dc14,
currently local var/perf-q2-7eafe98/heapdump; upload only after root opens window.
The candidate changes the query read-handle cache. Both binaries read EXACT SAME
immutable existing P2 database:
`/root/heapdump-rs-validation/20261212/runs/h2-p2-ab-3c88be6-20261212-05/00-b/independent/heap.native`.
Bytes16946302855, wholefile SHA
87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa.
No imports, DB copies, graph analysis, private source allocation or old-data removal.

Three pairs AB/BA/AB, every sample a NEW process, CPU0,1, fresh isolated empty cwd
and nonexistent catalog path, empty native PATH/JAVA_HOME/LD_LIBRARY_PATH, same
complete MAX OQL/address/value projection and startup/output scope. BEFORE EACH
query fully hash this same DB in1MiB lease-checked chunks, outside timing. Require
expected SHA and bytes. This is a documented SHA-warmed-file protocol; do not
claim unspecified/cold-cache timing or pool with prior import-adjacent samples.
No query warmup/cacheflush. Database size about15.8GiB fits guest RAM but OS cache
state is still managed by OS; hashing is the explicit equal preconditioning work.

Timed command uses /usr/bin/time wall/user/sys/maxRSS plus monotonic observed wall,
argv/env/cwd and complete stdout/stderr. Only query process is included, never full
SHA preprocessing. Use --limit1000/offset0; known frozen golden output is exactly
one address12885736432/value9223372036854775807, scanned_rows6266176, both next_cursor
and next_offset null, truncatedfalse. Compare the entire result data to FIRST
baseline; no new MAX multiplicity assumption beyond the frozen actual golden.
Do not confuse6266176 matched class candidates with32336395 total heap objects.
Any incomplete/budget/error/precision/truncation mismatch stops with artifacts,
not pagination shortcut or outlier replacement. No MAT comparisons/claims.

After all six queries full DB SHA is checked again; all seven hash records must
match expected file. File-byte/hash failures stop before another query. Report
all individual wall/user/sys/RSS values, within-pair ratios, medians and observed
spread; effect is measured on one generated H2 workload, not general superiority.
The protocol isolates handle-cache code while samefile warm preconditioning
reduces ambiguity from import-time/cache differences. Residual OS variability is
still reported.

Guard: root-owned host controller must supply valid explicit80GiB lease with
planned0 (read-only) before work. Receiver/path/age30s/boot/threshold match required;
startup guest>=120GiB/MemAvailable>=30GiB, runtime>=6GiB/swapgrowth<=1GiB. Check before
every mutation/hash chunk and every0.5s while owned new-session child runs;
900s query/hash deadline, TERM5s/KILL/reap only owned group. SIGTERM/INT stop flag
uses same cleanup. New writes only small logs/catalog state; no large artifacts.
At observed host~105GiB free this stays above80 only if actual lease remains safe;
stop rather than lower floor on resource changes. No failure retry/deletion.

Future approved launch (unique lowercase window and fresh absolute directories):

```text
python3 tools/remote-validation/host_guard.py --window NEW-WINDOW --log /local/NEW-WINDOW.jsonl --done-file /local/NEW-WINDOW.done --min-free-gib 80 --planned-write-gib 0
python3 /root/heapdump-rs-validation/20261212/tools/remote-validation/query_handle_ab.py --window NEW-WINDOW --baseline /root/heapdump-rs-validation/20261212/bin/heapdump-p2-3c88be6 --candidate APPROVED-Q2-REMOTE-BINARY --database /root/heapdump-rs-validation/20261212/runs/h2-p2-ab-3c88be6-20261212-05/00-b/independent/heap.native --work-dir NEW-WORK --evidence-dir NEW-EVIDENCE --min-free-gib 80 --planned-write-gib 0
```

Imports reviewed sibling p2_ab.py (Guard/digest_range), fresh_h2_large.py and
lease_receiver.py; exact reviewed versions must be deployed. Root controller
log remains local. Publish CPU release before collecting/committing small evidence.
Pure tests reject wrong scanned work, float i64, duplicate/empty result, missing
or non-null cursors and incomplete/truncated flags. py_compile/--help pass. No Q2
real timing is contained in this preparation.
