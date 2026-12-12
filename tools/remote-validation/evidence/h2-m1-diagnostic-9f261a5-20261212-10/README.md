# Window10: one M1 full-H2 import diagnostic

**PASS**, with exactly one candidate import and no retry. This is an absolute
n=1 diagnostic, not a fresh paired comparison or causal performance claim.
CPU was released before evidence collection; root then confirmed controller4627
exited normally with status0. No native/MAT/process timing was run afterward.

| Metric | Single import result |
| --- | ---: |
| GNU wall | 51.57 seconds |
| User CPU | 27.77 seconds |
| System CPU | 22.21 seconds |
| Peak RSS | 6211964 KiB (6066.37 MiB / 5.924 GiB) |
| Controller observed wall | 51.589405343 seconds |
| Persisted bytes | 16946302855 |

Primary raw values are in raw/candidate-import.time.json. The import includes
startup, source processing, indexing, strong analysis, serialization/write and
completion. Source/reference identity hashes occurred before import timing;
OS cache state was not flushed or claimed cold. Subsequent command/resource times
are retained only as functional diagnostics, not query benchmark samples.

## Frozen identities

- Window: `root-h2-m1-diagnostic-20261212-10`, dedicated CPU0,1.
- Candidate source9f261a5, binary SHA
  `b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc`.
  This is M1, not a later Q4 candidate.
- Input9974245298 bytes, SHA
  `b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
- Existing P2 reference and final candidate both16946302855 bytes, wholefile SHA
  `87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`.
- Exact reviewed runner SHA
  `e8d33c40a582d540d6520120171c3cbb039805279a168f1f612d9a98a85b9c34`.
  Runtime sibling-helper hashes are in raw/identity.json.

The entire existing reference was verified before import; the entire new final
candidate was verified after functional queries. Equal SHA covers all raw payload,
class/graph indexes, roots, fields, warnings, metadata and strong-analysis bytes.
No graph normalization or sampled checksum substitutes for that wholefile proof.

## Functional gates

- Exactly32336395 objects and77838532 edges, one RHEAP002 snapshot.
- Complete136 ordinary H2 class counts match the reference, with no truncation
  or duplicate-name/loader ambiguity accepted.
- Exact MAX item `(12885736432,9223372036854775807)`, scanned_rows6266176,
  truncated=false and both next_cursor/next_offset present and null.
- Source metadata exact: `heap.hprof`, frozen SHA/size, schema2/snapshot_count1.
- Private input was a canonical hardlink. After import, only that private link
  was unlinked, and the new DB was MOVED, not copied, into an independent cwd.
- The final ONLY-file directory contains exactly `heap.native`,16946302855 bytes.
  Logs, catalog and TMPDIR are outside it. Reopen used an outside empty catalog,
  PATH/JAVA_HOME=/nonexistent and empty LD_LIBRARY_PATH. The private source name
  remained absent and canonical input inode remained present.
- Reviewed class-index directory/member samples passed, in addition to the
  strongest complete-file SHA equality. All four native children exited0/OK.

Final remote DB:
`/root/heapdump-rs-validation/20261212/runs/h2-m1-diagnostic-9f261a5-20261212-10/only-file/heap.native`.
All new/old large artifacts remain remote. This archive contains only small raw
command/stdout/stderr/time/memory/identity/gate/inventory logs, not source or DB.
No old data was deleted; only the specifically authorized new private source
hardlink was removed. No baseline import, MAT, generation or extra query benchmark
was run in this window.

## Budget and interpretation

Explicit80GiB host runtime floor / planned20GiB mode was used. Startup required
host and guest>=100GiB and MemAvailable>=30GiB, then runtime enforced the80GiB
lease,>=6GiB available RAM,<=1GiB swap growth,<=20GiB new owned allocated output
and900-second child/hash deadlines. Startup root/controller observation was
110850035712 bytes (about103.2GiB) D free. Ending physical D is not separately
stored by this driver; root's final successful controller observation is the
correct source. A stop payload's default free_bytes0 is not an end-space reading.
No new host query was issued to manufacture a post-window value.

Do not divide this time by historical P2/MAT/other-window measurements or claim
M1's large-dump causal benefit/regression. There is no fresh baseline, repeated
large sample, MAT workflow or query-timing control here. Million-Node balanced
A/B results and address-distribution microbenchmarks are separate evidence and
are not pooled with this diagnostic. Completion and byte equivalence are proved
for this input/artifact, while general speed and distribution claims remain open.
