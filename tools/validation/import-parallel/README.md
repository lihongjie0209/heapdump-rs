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
