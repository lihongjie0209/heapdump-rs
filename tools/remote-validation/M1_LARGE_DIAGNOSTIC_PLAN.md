# Prepared M1 full-H2 n=1 diagnostic — window10 only

LOCAL PREPARATION ONLY. No SSH, deployment, host-volume check, source hash, import
or native query was run while preparing these files. Root must explicitly open
window10 and deliver its host-volume lease after window09 closes. This is one
candidate diagnostic, not a paired experiment, performance ratio or MAT claim.

Frozen candidate **M1 only**: source9f261a5, binary SHA
`b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc`.
Not Q4 or another later query candidate. Canonical H2 source is9974245298 bytes,
SHA `b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
Existing immutable P2 reference is16946302855 bytes, SHA
`87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`.
All three paths are explicit arguments; none is silently substituted.

## Capacity and lease

Only **one** fresh snapshot is allowed. Nominal output16946302855 bytes is about
15.8GiB; source is hardlinked, not copied. Planned20GiB covers output plus small
logs/catalogs. Starting near103.2GiB physical D free would nominally leave about
87.4GiB; this estimate never substitutes for measured guards. No six-output
schedule, cleanup, old-output deletion, retry or lowered floor is authorized.

Require explicit `--min-free-gib 80 --planned-write-gib 20`. Root owns the reviewed
host_guard.py planned20 support. Its controller must initially require>=100GiB
physical D free, then maintain80GiB runtime. Driver validates the same window's
current80GiB lease and startup host>=100GiB, guest>=100GiB and MemAvailable>=30GiB.
The100GiB startup reserve is checked once at run start, not before post-import
reopen children. Subsequent checks retain80GiB host floor, runtime MemAvailable
>=6GiB and swap growth<=1GiB. Runtime new owned allocations are also capped at
20GiB, deduplicating hardlinks and excluding the canonical source inode.

All hash loops check lease/deadline. Every child is a newly owned process group,
CPU0,1, with900-second timeout and guard polling every0.5seconds. Lost/expired/stop
lease, signals, memory/swap/budget violation or command failure stops that owned
group only, TERM then KILL. No unrelated PIDs or previous artifacts are signaled.
If guards fail, preserve partial/log files and fail closed; do not wait/revive or
recover space by deleting data. Controller logs remain authoritative if a failed
remote lease/filesystem prevents a final failure record.

## Single-sample sequence

1. Verify source/candidate and **entire existing reference** byte/SHA identities
   outside timing using reviewed p2_ab.digest_range. Read reference directory,
   require format2 and frozen object32336395/edge77838532 counts; derive its full
   ordinary H2 histogram map, requiring136 unique non-array class names.
2. Create new distinct work/evidence trees. Use only one import-stage location,
   canonical private hardlink named exactly `heap.hprof` and a new output
   `heap.native`. Verify source inode/device identity; do not use a copy fallback.
   Matching source_name is required for the complete persistent SHA comparison.
3. Run M1 **one time** in a new CPU01 process. GNU time measures the complete
   import (hash/parse/index/analysis/serialization/write/startup included), recording
   wall/user/sys/peak RSS and observed-controller time. Require `reused=false`.
   Only this command is the n=1 import sample. Hashes and functional checks are
   outside import timing; no unmeasured pre-import query warmup is added.
4. Unlink only the newly created private source link, MOVE the completed DB to
   `work/only-file/heap.native`. No duplicate DB copy is created. The directory
   must contain exactly that file; logs, catalog, temp and evidence stay outside.
   All reopen children use the ONLY-file directory as cwd, direct DB path, separate
   outside catalog and PATH/JAVA_HOME=/nonexistent, LD_LIBRARY_PATH empty.
5. Check info exactsource name/SHA/size/schema2/snapshot1; full MAX query exact
   `(12885736432,9223372036854775807)`, scanned_rows6266176, truncated=false and
   both next_cursor/next_offset present and null via reviewed validate_result.
   Compare all136 ordinary H2 histogram counts to the reference, with no loader
   collision or truncated histogram accepted.
6. Compare candidate/reference N/E, metadata and analysis warning signatures.
   Run reviewed bounded class-directory/member sampling. Hash the **entire final
   candidate DB** and require exact byte count and SHA equal the existing P2
   reference. This covers all source bytes, fields/graph, roots, class index,
   warnings and derived results without normalization or sampling substitutions.
7. Take final ONLY-file inventory (exactly the DB), verify private source remains
   absent and canonical input inode still exists. Preserve candidate, all raw
   command/time/memory/failure logs, identities and helper SHA fingerprints.

The import sample is not pooled with old windows. No fresh baseline or MAT is
run. Functional reopen command durations are logged only as diagnostics; they
are not a query timing benchmark. Even if M1 time is below an old reported value,
this single different window cannot support a causal import multiplier, MAT
speedup, distribution-wide benefit or large-dump confidence interval.

## Prepared command (root supplies paths/window and performs deployment)

```text
python3 tools/remote-validation/m1_large_diagnostic.py --candidate FROZEN_M1 --dump EXISTING_CANONICAL_HPROF --reference-db EXISTING_P2_DB --work-dir NEW_WORK --evidence-dir NEW_LOGS --window ROOT_APPROVED_WINDOW10 --min-free-gib 80 --planned-write-gib 20
```

Flags shown compactly above must be passed as separate normal argv, e.g.
`--min-free-gib 80 --planned-write-gib 20`. Deploy the main-reviewed sibling
fresh_h2_large.py, p2_ab.py, query_handle_ab.py and lease_receiver.py; driver records
each actual helper SHA. Local tests mock no real process/host connection: they
cover exact100GiB boundary, missing/wrong budget modes, frozen candidate identities,
ONLY-file contamination/symlink rejection, source-link budget exclusion, frozen
N/E/hist shape and complete MAX result/cursors.
