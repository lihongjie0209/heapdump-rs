# Writer candidate: delay graph-column allocation

This is one isolated construction-lifetime change against base0d32e2c. It does not
change model/parser/query/reader APIs, persisted V2 bytes, reference policy, source
fingerprints, publication/fsync rules, or add a dependency. CSR cursor handling is
unchanged and must be measured separately if optimized later.

Previously the writer built `graph.addresses` and `graph.shallow_sizes` while it
still owned all ImportObjectFact64N and ImportEdgeFact24E values; class-index
staging added4K bytes at the same time, where K is known-class members. The
candidate writes the same object records, histogram and class index in the same
order, drops the object/class staging, then creates those16N graph columns.

To recover the columns without holding a replacement per-object array, it flushes
the BufWriter and opens the unpublished temporary path using File::open. This is
an independent file description; File::try_clone is intentionally NOT used because
it shares an OS cursor and a read seek could disturb buffered writes. The helper
reads at most4096 fixed64-byte records per heap-allocated block (256KiB maximum;
tiny snapshots use a smaller buffer, empty snapshots allocate none). Address and
shallow_size are decoded as persisted u64 little-endian words at byte0 and48.
No whole section is loaded or cast to Rust object layout.

Shape/checked-end/file-length validation precedes the graph allocations. Every
block checks cancellation; invalid address order, truncation and I/O errors return
typed errors. The read descriptor is dropped before edge writing resumes. Failures
use the existing temporary Cleanup and never publish a partial snapshot.

## Capacity tradeoff, not measured RSS

For the frozen full-H2 N32336395/E77838532, the removed graph-column overlap is
16N=517382320 bytes (about0.482GiB). The extra requested sequential read is
64N=2069529280 bytes (about1.927GiB), plus one additional explicit flush and one
independent read-only open per snapshot. Filesystem physical I/O/cache behavior
is not inferred from logical bytes. phase-estimate.json provides length-based
array-volume formulas with K<=N; it explicitly excludes spare capacity, metadata,
allocator retention, later CSR/analysis and page cache. These are not allocation
measurements, RSS phase attribution, or a predicted full-import speedup.

The tradeoff must be judged using root's real independent A/B. This may reduce
the object/class staging peak but another stage may still dominate, and the extra
read/flush can hurt throughput. The candidate should not be promoted merely from
the capacity arithmetic. No real dump, peak RSS or import time was measured here.

## Local correctness evidence

`cargo test --workspace --locked -j2` passes145 tests, with the existing release
address-index microbenchmark ignored normally. All-target Clippy -D warnings and
workspace fmt/source diff checks pass. Build/cache artifacts are under
`/mnt/wsl-cache/heapdump-rs/perf-memory-next`; the final raw test and Clippy logs
remain in sibling perf-memory-next-tests-final.log and perf-memory-next-clippy-final.log.

Six new writer tests cover:

- bounded two-block readback and full-u64 LE address/shallow values;
- invalid shapes/count/checked overflow, truncation and injected I/O failure;
- empty graph and cancellation before/during a block pass;
- null/duplicate address rejection before address-index construction;
- a real independent file description that leaves the writer cursor unchanged;
- an injected readback truncation inside create(), proving partial cleanup,
  no new destination and byte-preservation of an existing result.

The existing V2 golden, source-free exact fields/arrays/refs, multiple snapshots,
strong/weak/dangling/parallel/root behavior, graph oracles, all-checkpoint
cancellation cleanup and cross-process CLI tests remain passing. No old evidence
or report was changed. No SSH, remote process, large data download/copy or deletion
was performed by this agent; root owns release freezing and resource windows.
