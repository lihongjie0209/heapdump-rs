# Bounded parallel import decoding

The embedded-source API `scan_native_window_with_control(path, offset, length,
workers, cancelled)` scans only the fixed raw HPROF segment. Its positions, errors,
and object facts are relative to HPROF offset zero. Scan, symbol resolution, and
worker readers independently open the path, never clone a shared OS cursor.
The caller must keep the private source path and raw segment immutable throughout
scanning. Native dangling-target diagnostics remain deferred to the index writer.
Existing file APIs and non-`Sync` cancellation callbacks remain serial.

`workers` must be 1 through 32. One uses the serial resolver. More workers decode
instance fields after serial framing, metadata resolution, and inheritance layout
resolution. Class/object facts and primitive-array class assignments use the same
resolver. Object-array references are already extracted by the framing pass and
remain there. This is not whole-file framing parallelism or parallel hashing.

The persistent scoped pool borrows disjoint slices of existing object facts;
workers share immutable class/layout metadata. No object table, graph, or layout
is cloned per worker. A task contains at most 16,384 object facts and an upper
bound of 65,536 new edges. Each worker has at most one outstanding task and one
1 MiB reader buffer. At 24 bytes per import edge, temporary edge vectors retain
at most 1.5 MiB per worker, plus their readers and small channel/thread overhead.
Canonical output vectors and OS thread stacks are additional memory, and later
native index construction has its own requirements. Class edge bounds are computed
once per layout. Oversized inherited layouts resolve one object directly into
canonical edges after older tasks drain, avoiding an unbounded worker vector.

Results merge in original object and field order. With no external cancellation,
malformed object errors are selected in original object order, independently of
worker completion order. On error or cancellation, both channel ends are dropped
before joining every worker, so unconsumed bounded results cannot deadlock exit.
A worker panic returns `ParseError::WorkerPanicked`; thread creation errors are
I/O errors. Cooperative cancellation is checked by the coordinator and workers.
Cancellation timing is naturally affected by scheduling and is not a deterministic
malformed-record ordering guarantee.

Tests compare full metadata, object facts, and ordered edge facts with serial
resolution for 4/8-byte IDs, weak inherited referents, segmented and multiple
snapshots, reference-dense edge-budget batches, oversized inherited layouts,
repeated malformed records, worker cancellation/panics, and source windows.
`cargo test -p heap-parser --locked -j2` runs these local small fixtures.

No throughput improvement is claimed until comparable release measurements exist.
Framing and symbol/layout preparation remain serial, and additional read streams
can compete for I/O. Measure 1/2/4/8 workers on identical storage and sources,
retaining all samples, peak RSS, CPU time, and exact snapshot/query signatures.

## Address sorting

After decoder workers join, tables of at least1,000,000 objects use Rayon's
`par_sort_unstable_by_key` when workers>1. A private pool explicitly caps threads
at the same requested budget, independent of the global Rayon pool/environment.
Smaller tables and single-worker/non-Sync legacy APIs retain the in-place MSD.
No full object-table scratch buffer is introduced. Thread creation failures
return typed I/O errors. Cancellation is checked before pool creation, before
sorting and after the pool joins; Rayon does not expose cooperative interruption
inside sorting. A pending cancellation suppresses successful facts/publication.
