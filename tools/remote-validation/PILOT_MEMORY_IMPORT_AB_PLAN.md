# H2 50k complete-import memory A/B — prepared only

No SSH, input hash, import or remote native operation has been performed by this
preparation. Root must review the exact script and open the exclusive window
`root-h2-pilot-memory-ab-20261212-14` before execution. Window12 is the separate
large parse-stage experiment; window13 is reserved for query-row-context speed.
Nothing in this protocol is a MAT comparison or a 10GB end-to-end result.

## Fixed data and binary identities

- Canonical input `/root/heapdump-rs-validation/20261212/large-generation/pilot-50000/heap.hprof`.
- Bytes242407538, SHA
  `a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b`.
- Baseline old facts + integer fast path, source6690aed, SHA
  `767033f7254d24662bf93abe3870490a6d5b3500ea47b41720fefa3023f6ac1b`.
- Candidate compact facts + same integer fast path, source508ce2c, SHA
  `17d9a90cddc1113fa9066b7c690772fbc38fe03e4203721e76469c4c36ba53e7`.

Binary paths are required arguments, but hashes/source revisions cannot be changed
by CLI arguments. Six fresh imports in AB/BA/AB order; fixed CPUs0,1, release
executables, each command a new process. SHA each source before each timed import
and once after all six; these seven warmup/integrity reads are outside import GNU
time. Check both frozen binary hashes before and after the full run. OS cache is
not flushed; no cold-cache or confidence/p95 claim follows from three pairs.

## Complete import and unchanged persisted semantics

Each import uses its own directory/catalog, an explicit output path and canonical
hardlink with the SAME basename `heap.hprof`. `reused=false` is mandatory. Import
GNU wall/user/sys/peakRSS is the paired performance measurement: startup, parser,
writer, default strong graph analysis, snapshot completion and publication are
included. No SQL COUNT/OBJECTS shortcut or parser-only substitution is used.

Only then unlink that newly created private source link, MOVE the sole database to
an independent ONLY-file directory, and invoke every functional command from that
cwd with PATH/JAVA_HOME=/nonexistent, empty LD_LIBRARY_PATH, an outside empty query
catalog and outside TMPDIR. Keep all logs/catalogs outside ONLY-file. Its inventory
must contain exactly `heap.native` before and after functional work, unchanged
inode/device/bytes. The canonical input and all old/new snapshots remain intact.

Functional gates per arm:

1. Info: exact actual moved path plus `heap.hprof` name/source SHA/size/schema2 and
   snapshot_count1. Preserve its raw data. Info's run-specific database_path is
   validated directly, not normalized into a pretend common value.
2. Summary: correct snapshot0/strong policy/native format, positive counts and
   exact reachable+unreachable=objects arithmetic, diagnostics preserved.
3. Histogram with `--search org.h2. --limit1000 --offset0`: no truncation, null
   next_offset, all136 ordinary H2 classes and no duplicate class-name/loader
   ambiguity. ValueBigint100202/ValueVarchar100186/DefaultRow50007 are fixed heap
   counts for this SHA, not the JDBC row count.
4. Two genuine complete ValueBigint field scans, projecting address/value. MAX
   exactly `(12885684032,9223372036854775807)`; MIN exactly two ordered rows at
   addresses12885684056 and12888746600 with value-9223372036854775808. These are
   independently recorded MAT/native pilot facts in tools/h2-validation/REPORT.md
   and native-extrema-page0.stdout.txt, not newly inferred SQL multiplicities.
   Both return scanned_rows100202, truncated=false, explicit null next_cursor AND
   next_offset. OQL uses the L suffix; precision/multiplicity/order are exact.

The first baseline's COMPLETE raw summary/histogram/MAX/MIN data is golden; every
other arm's complete data must be directly equal. No dropping fields, sorting or
normalizing away differences. All six files must have RHEAP002 magic and exactly
the first baseline's byte count and entire SHA. This covers all raw payload, graph,
analysis, warnings and class indexes without inventing sampled graph equivalence.
Mismatch stops and preserves everything; there are no discarded/replaced samples.
This is old/new native equivalence, not a claim that every graph policy matches MAT.

All functional command stdout/stderr/GNU time is retained as diagnostic evidence,
explicitly outside the import comparison. Do not advertise those times as a query
benchmark. Samples contain Info separately from the path-free raw heap-data golden.

## Budget, guard and cancellation

Explicit `--min-free-gib 80 --planned-write-gib 5`; read-only planned0 is rejected.
Startup host D must have >=85GiB, guest>=120GiB, MemAvailable>=30GiB. Only the initial
startup applies85GiB; ongoing host floor stays80GiB so later imports may consume
the approved reserve. Shared lease verifies window/status/boot/monotonic age<=30s.
Runtime requires MemAvailable>=6GiB and swap growth<=1GiB. Each native child/hash
has a900-second deadline. Guard runs before mutations, per hash chunk and every
0.5s while a child is active. Signals trigger only owned start_new_session process
group cleanup (TERM,5seconds,KILL/reap); no unrelated PID is signalled.

Six native snapshots are estimated around6*0.4GB=2.4GB, below5GiB. This is a budget
estimate, not a known result. The script calls reviewed allocated_bytes across ALL
new work and evidence trees, excludes the canonical source inode/hardlinks and
deduplicates temporary output hardlinks. Actual newly allocated bytes must remain
<=5GiB throughout. If reserve or actual budget is insufficient, stop; do not delete
old data or lower the floor. Every fresh snapshot is retained via MOVE, not copied.

Shared helpers: fresh_h2_large.py, p2_ab.py (Guard/digest_range),
m1_large_diagnostic.py (only allocated_bytes/only_file_inventory),
query_handle_ab.py and lease_receiver.py. Exact deployed helper hashes are logged.
The M1 helper's hardcoded full-H2 source/N/E/query validators are NOT reused for this
pilot. Root owns the controller and keeps its log separate from child measurements.

## Prepared invocation

```text
python3 pilot_memory_import_ab.py --baseline APPROVED_OLD_FACTS_BINARY
  --candidate APPROVED_COMPACT_FACTS_BINARY
  --source /root/heapdump-rs-validation/20261212/large-generation/pilot-50000/heap.hprof
  --work-dir NEW_WORK --evidence-dir NEW_EVIDENCE
  --window root-h2-pilot-memory-ab-20261212-14
  --min-free-gib 80 --planned-write-gib 5
```

CPU release must be reported before evidence download/report generation. Ten pure local tests check
freeze identities, budget boundaries, CLI refusal, exact extrema/full-work cursors,
136-class completeness, summary arithmetic, actual Info path, wholefile identity,
finite GNU metrics, and shared ONLY-file/allocated-inode behavior. Syntax/--help
checks pass without accessing the canonical input or launching an engine.
