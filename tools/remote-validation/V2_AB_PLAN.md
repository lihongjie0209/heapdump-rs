# Prepared native V1/V2 A/B protocol

LOCAL PREPARATION ONLY. No upload, SSH, 10GB hash, build or import was performed.
Root must approve a separate CPU window after frozen-baseline flamegraph collection.
The controller/consumer lease integration must be reviewed before launch.

Inputs: V1 fe262941c83b7c7ddc2764d321804d9950d40312 binary SHA
`5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`;
V2 e0726bd binary SHA
`38e74d1ac698f2cf0eee960698047b12ae1bcddf493725dd6b5afadb2159ca27`.
Candidate currently local at `/root/code/heapdump-rs/var/perf-v2-e0726bd/heapdump`;
its future approved remote path is an explicit --v2 argument, not assumed uploaded.
Canonical H2 input bytes9974245298, SHA
`b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
These identities are hardcoded and checked with lease-aware chunked hashes before
mutation. Full generated H2 SQL/capture provenance remains in root's frozen
metadata; this run does not regenerate the workload or reinterpret SQL counts.

Use fresh unique work/evidence directories. Three paired fresh imports A/B, B/A,
A/B; A is frozen V1, B is frozen V2. Each private source is a HARDLINK to the same
immutable canonical file on the same guest ext4 device. Validate inode/device;
never copy 10GB or modify a linked source. No source hash warm-up before each arm;
one guarded canonical check precedes all arms. Source hardlinks have no additional
payload allocation; delete private link only, never canonical. This protocol
DIFFERS from the interrupted MAT copy-based run and is never pooled with it.

For each arm: lease/guest startup preflight; create fresh directory/link/catalog;
time import (reused=false), then IMMEDIATELY time full ValueBigint MAX projection
with raw address/value aliases and exact signed integers. No hist/info/hash/query
warm-up intervenes. Exhaust all native pages, sum page wall/user/sys; RSS is max.
Retain exact argv/env/cwd/stdout/stderr/time/RSS/memory logs. No assumed MAX count.
Only import and adjacent query enter A/B distributions. Report rendering/startup
is included; OS-cache state is unspecified. CPU affinity0,1; empty native PATH,
JAVA_HOME and LD_LIBRARY_PATH; no concurrent profiling/workloads.

After each timed query: complete ordinary org.h2.* histogram (fail on >1000 output
cap or class-loader collisions), unlink private source, MOVE DB to independent
folder, rerun exact MAX with empty cwd/catalog/PATH and inspect info metadata.
Require source SHA/bytes and expected RHEAP001(V1)/RHEAP002(V2), record actual N/E,
estimated shallow bytes and file size. Neither arm is asked to open the other's
format; legacy format compatibility is not a requirement.

After BOTH pair0 timed queries and independent checks: compare complete H2 counts,
MAX address/value multisets and N/E/shallow. Then hash each DB's embedded raw
section and each snapshot objects, edges, out_offsets, out_edges, in_offsets,
in_edges and analysis sections. Compare section count/width/SHA, not physical file
offsets; require each raw SHA equal canonical. Compare parsed header and snapshot
metadata/histogram/analysis warnings as canonical JSON structures. Exclude file
schema/version/source filename and V2-only class-index sections from equality.
This proves persisted graph/analysis/raw byte equality for this input without
pretending the new class index is byte-comparable. Checks are outside timers and
lease-checked per1MiB chunk, with900s maximum per section hash.

V2 class index: consumer's existing native open/query validates directory shapes;
the prepared driver also checks bucket ordering/coverage/count and first/middle/
last dense object membership of each bucket. That is bounded sample validation,
NOT proof of every V2 class-index membership. Persist sample addresses/IDs.
Any mismatch stops before pair1. Remaining pairs require count/numeric/metadata
agreement; no dropped outliers/replaced failures. Preserve all outputs including
partial imports. Optional full payload/ref/path/dom semantic equivalence remains
unverified; graph section byte equality is narrower and explicitly scoped.

Host physical D-volume160GiB lease is MANDATORY: launch approved host_guard.py
first under same unique window. Consumer reads fixed guest guards/WINDOW/state.json
and valid_lease predicate before mutations, every hash chunk, every loop and every
0.5s while owned subprocess runs; invalid/missing/old/stop lease cancels only its
start_new_session process group TERM5s/KILL/reap. SIGTERM/INT stop flag does the
same. Startup guest disk>=120GiB, MemAvailable>=30GiB; runtime memory>=6GiB and
swap growth<=1GiB per arm. Each command capped900s. Controller remains local and
publishes stop on failure; consumer never revives a stopped window automatically.
Failure reason write is best effort only with a still-valid lease; controller
JSONL remains available if lease/disk failure prevents remote logging.

Budget: six snapshots about6*16.8GB=100.9GB (94GiB), V2 class IDs add about0.39GB
across3 files, retained baseline profile approximately17GB; no six extra canonical
copies. Starting host D free308GiB leaves roughly198GiB before uncertainty, above
160GiB floor by about38GiB. These are allocation estimates, NOT permission to
ignore physical disk/VHD overhead. Existing artifacts remain; guest free space
cannot establish physical host headroom. Recheck actual controller readings before
the approved window. No deletions, repairs, reboots or cache/system tuning.

Prepared launch AFTER approval and exact scripts/binaries deployment:

```text
python3 tools/remote-validation/host_guard.py --window NEW-WINDOW --log /local/NEW-WINDOW.jsonl --done-file /local/NEW-WINDOW.done
python3 /root/heapdump-rs-validation/20261212/tools/remote-validation/v2_ab.py --window NEW-WINDOW --v1 /root/heapdump-rs-validation/20261212/bin/heapdump-fe26294 --v2 APPROVED-REMOTE-V2 --dump /root/heapdump-rs-validation/20261212/large-generation/full-2120000/heap.hprof --work-dir NEW-WORK --evidence-dir NEW-EVIDENCE
```

Use a valid lowercase slug in place of NEW-WINDOW. The driver imports sibling
fresh_h2_large.py and lease_receiver.py; deploy exact reviewed versions together.
Controller done-file is local and created only after process cleanup and CPU
release. Publish individual import/query samples and paired ratios/medians/spread
only after three complete pairs. This preparation records zero V2 real timings.

Local verification: `python3 tools/remote-validation/test_v2_ab.py` (four pure
synthetic tests: version/offset-independent graph comparison, graph change visible,
bad class member rejected, corrupt/truncated format and lease cancellation). Also
py_compile and --help passed. No real input used in tests.
