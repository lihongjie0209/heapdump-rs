# Streaming hash probe (development only)

Isolated workspace: it does not change the product dependency graph, snapshot
format, or `source_sha256`. Dependencies are exactly pinned and Cargo.lock records
all transitive versions/checksums. No Rayon feature or worker pool is enabled.

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/hash-stream cargo test --manifest-path tools/hash-stream/hash-probe/Cargo.toml --locked -j2
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/hash-stream cargo clippy --manifest-path tools/hash-stream/hash-probe/Cargo.toml --locked --all-targets -j2 -- -D warnings
```

Build release and run large inputs only in the root-coordinated CPU window.
Invocation after that build: `hash-probe sha256 INPUT` or `hash-probe blake3 INPUT`.
Each invocation opens the source once, checks regular-file status, then hashes
all bytes with sequential reads into the same fixed 1 MiB buffer. Digest
finalization and buffer allocation are inside the `elapsed` timer; open and
metadata checks are outside it. File descriptor size/mtime are checked before
and after, and actual bytes must match the initial size. This detects ordinary
changes, not adversarial metadata restoration or a filesystem snapshot.

Success stdout is a single JSON object with only `algorithm`, `elapsed` (seconds),
`digest` (full 32-byte digest in hexadecimal), and `bytes`. Failure emits only a
fixed generic stderr message and a nonzero exit code; no successful partial
measurement is emitted. Paths, source contents, and environment are not printed.
The process writes no snapshot or input copy.

For comparisons, use the same immutable input and fixed CPUs, alternate run
order, preserve all samples, and report filesystem/cache/CPU differences. Each
algorithm still reads **every byte**. Faster digest computation does not reduce
I/O volume and does not establish faster complete imports or superiority to MAT.
Digests from different algorithms are not expected to match.

Tests cover empty/short official vectors, complete byte counting, short reads
across BLAKE3 chunk and SHA block boundaries, Interrupted retry, one-shot versus
streaming equivalence, and typed read failure. BLAKE3 vectors use the first 32 bytes
of the upstream extended output (inputs repeating 0..250):
https://github.com/BLAKE3-team/BLAKE3/blob/master/test_vectors/test_vectors.json
SHA-256 empty and `abc` are standard published SHA-256 known-answer vectors.

Direct dependency licenses (metadata from the pinned crates):

| Crate | Version | SPDX expression |
| --- | --- | --- |
| sha2 | 0.10.9 | MIT OR Apache-2.0 |
| blake3 | 1.8.7 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception |

These crates are used only by this development probe. No upstream implementation
code is copied into the product. An explicit two-thread `update_rayon` variant
would require the BLAKE3 `rayon` feature and a dedicated fixed-size pool; it is
intentionally deferred until the single-thread comparison warrants that test.
