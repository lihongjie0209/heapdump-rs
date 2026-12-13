# Read-only parser parallel probe

This standalone workspace measures only `scan_native_window_with_control` from a
whole HPROF file, with one frozen executable and configurable 1–32 workers. It
creates no snapshot, catalog or source copy. Root must authorize any release
build, remote execution or large-source run separately.

Small development checks (cache outside the repository):

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/import-validate cargo test --locked --manifest-path tools/validation/import-parallel/Cargo.toml -j2
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/import-validate cargo clippy --locked --manifest-path tools/validation/import-parallel/Cargo.toml --all-targets -j2 -- -D warnings
```

Invocation: `import-parallel-probe SOURCE WORKERS`. JSON stdout contains parser
`phase_seconds`, separate `signature_seconds`, source length, worker count, full
fact counts and a full 256-bit canonical signature. Errors suppress source
content and path details. No heap values are printed.

The parser interval begins immediately before its call and ends immediately
after its return. Signature time is excluded. External GNU wall/user/sys/RSS
include parsing, signature verification and process startup/teardown. These are
parser-stage measurements, never full import or MAT comparisons. The caller
must freeze executable/source SHA-256 and verify source identity independently.

Canonical v1 starts with a version domain, SHA-256 of the complete serialized
header, and little-endian u64 snapshot count. Each ordered snapshot contributes
a domain, SHA-256 of the complete serialized metadata, one warning-presence byte,
u64 warning value, and u64 object/edge counts, then all ordered facts. JSON is
streamed directly through a SHA-256 Write implementation; no metadata-sized
intermediate JSON string/value is allocated. Nested fixed-length SHA-256 framing
prevents ambiguities across metadata/fact boundaries.

Each object is exactly 64 bytes: kind byte (class=0, instance=1, object array=2,
primitive array=3), presence flags (class=1, array length=2, primitive type=4),
primitive type byte, five zero bytes, then seven LE u64 values: address, class
value, record offset, payload offset, payload length, array length, shallow size.
Absent option values encode zero with presence clear. Present zero and maximum
values remain distinct.

Each edge is 32 bytes: source and target LE u64; site kind and strength bytes;
six zeros; LE u64 ordinal. Site kinds 0–9 are instance field, static field,
array element, class, superclass, loader, signers, protection domain, constant
pool, reserved. Strength is strong=0, weak=1. Ordinal is zero for unit variants.

Planned controlled experiment: workers 1/2, CPU 0,1, AB/BA/AB with full-source
SHA-256 warming and identity gate before every sample and after the sequence.
Require all six complete fact signatures to match. Preserve every successful
sample and failure, stop on mismatch. Host/disk/memory lease and owned-process
timeout guard remain required even though the source is read-only. No raw perf
capture is generated or published. No performance experiment has been run by
this tool's initial development tests.

`ab.py` implements the prepared H2 experiment and reuses
`tools/remote-validation/p2_ab.py` Guard/digest functions. It never starts SSH or
creates a lease: root must supply a live approved host-volume lease. Required
flags explicitly fix the physical free floor at 80GiB and planned source/storage
writes at zero. Runtime checks retain existing 120GiB guest startup, 30GiB startup
memory, 6GiB runtime memory and 1GiB swap-growth limits. An additional 64MiB
allocated-log cap is checked at every 0.5s process poll; JSON records are capped
at 1MiB each. The polling cap can overshoot before the next check; it is an abort
threshold rather than a filesystem quota. Only newly created evidence/work
paths are used; symlinks there are rejected. Each child has a 900s deadline;
cleanup targets only the PGID created by that child. Failure is retained without
a retry, and all prior successful samples remain recorded.

The driver intentionally gates the original H2 source size/SHA and historical
32,336,395 object / 77,838,532 edge counts. A discrepancy stops the experiment;
it does not silently revise expectations. All six canonical signatures must
match. GNU process metrics and parser interval are stored in separate fields.
Syntax/help and pure unit tests do not run any source reads, host checks or
benchmark child process:

```sh
python3 -m unittest discover -s tools/validation/import-parallel -p test_ab.py -v
python3 tools/validation/import-parallel/ab.py --help
```

For an implementation A/B, supply `--candidate PATH --candidate-sha256 SHA
--candidate-source REV --workers 2` together. Both arms then use the same worker
count with separate frozen binaries; otherwise the original single-binary1/2
worker comparison remains unchanged. Six fresh processes, source gates, complete
signatures and retained-sample policy are identical.

`profile.py` captures one read-only probe using199Hz cpu-clock and frame-pointer
call graphs. Root builds with release debug1 and force-frame-pointers=yes. It
requires the same physical-volume lease and64MiB evidence threshold, checks the
known complete H2 canonical signature, and renders with the existing development
FlameGraph checkout (CDDL-1.0, see tools/profiling/native/THIRD_PARTY.md). The
profile includes post-parse signature verification; that branch must be excluded
when attributing parser costs. Raw perf.data is private/ignored and not published.

`scaling.py` verifies1/2/4/8worker budgets on the same eight distinct
guest-reported physical cores selected from lscpu topology and process affinity.
It rejects insufficient distinct cores rather than counting SMT siblings twice.
Three interleaved rounds keep all12 samples and verify the known full canonical
signature, source/binary identities and existing host/disk/memory guards.
[Measured scaling and topology correction](SCALING_RESULTS.md).
