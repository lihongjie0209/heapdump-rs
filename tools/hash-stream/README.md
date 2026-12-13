# Controlled-source import experiment

`heapdump import dump.hprof` stages the original bytes inside the
same private native container that will become the finished database. It computes
SHA-256 during that copy, flushes, parses only the bounded embedded HPROF region,
and appends indexes. The RHEAP002 layout and `source_sha256` meaning do not change.
This is the default pipeline in current source after v0.1.0. The published
v0.1.0 binary is unchanged. `--copy-first` explicitly selects this default;
`--parallel-import` selects the separate hash-first overlap experiment and
conflicts with an explicit `--copy-first`.
`--parse-threads` selects parser workers and defaults to one.

## Read and safety contracts

- With no catalog entry of the same byte size, staging needs one sequential
  original-source read for copy plus SHA-256. Parsing reads the controlled copy;
  no independent pre-copy or post-analysis source SHA scan runs.
- A same-size catalog candidate retains hash-first content deduplication. Reuse
  hashes once without copying. A nonmatching candidate or forced rebuild copies
  and hashes again, comparing the staged digest against the first digest.
- Source size, mtime, and Unix device/inode/ctime are checked around copying, for
  both the open descriptor and its path. These checks detect ordinary concurrent
  writes/replacements; they are not a filesystem snapshot or a defense against
  a privileged writer deliberately restoring metadata. Parsing and stored raw
  bytes always refer to the same accepted controlled copy.
- After successful staging and boundary checks, the controlled copy is canonical.
  The original may change or disappear during subsequent parsing/indexing; this
  differs deliberately from the default pipeline's final source-hash policy.
- The private raw file is stamped after flush. Before appending any indexes,
  finish checks both its open descriptor and path against that stamp, rejecting
  accidental modification or replacement without a further full hash pass.
- Initial original-source size is a deduplication hint; recorded source size
  always comes from the completed, verified controlled copy.
- The private sibling uses exclusive creation and Unix mode 0600. Drop, typed
  errors, and cancellation remove unfinished files. Index construction appends
  after raw bytes, then rewrites only the fixed header. Publication and catalog
  rollback keep their existing atomic rules.
- If concurrent catalog changes select another destination parent after staging,
  the operation fails safely and requests a retry rather than copying a second
  full source between filesystems. A force rebuild already known to the catalog
  stages beside that existing database, including external output paths.

## Validation

Use an isolated cache and bounded build concurrency:

```sh
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/hash-stream cargo test -p heap-snapshot -j2 --locked
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/hash-stream cargo test -p heap-cli --lib -j2 --locked
CARGO_TARGET_DIR=/mnt/wsl-cache/heapdump-rs/hash-stream cargo clippy -p heap-cli -p heap-snapshot --all-targets -j2 --locked -- -D warnings
```

Tests compare complete native bytes with the legacy pipeline, exact SHA-256/raw
bytes, source-deleted reopen, private permissions, cancellation/error cleanup,
reuse, and forced external-destination identity. Existing native golden-format,
malformed-file, graph, and cancellation tests remain in the snapshot suite.
No real-dump release benchmark or MAT comparison has been run for this change;
removing passes is not itself a measured end-to-end speedup claim.
