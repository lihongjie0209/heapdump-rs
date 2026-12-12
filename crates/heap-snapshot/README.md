# Native snapshot container, V2

This crate implements immutable heap indexes in Rust. It does not contain a SQL
engine and does not copy MAT implementation code. A container embeds the complete
original HPROF, so fields and arrays remain available after removing the source.

Public addresses are original u64 HPROF addresses. Dense u32 IDs are positions in
an address-sorted object section, scoped to one snapshot. Unknown Java class
identity is `None`, independently of the object's physical record kind.

The file has a checked 64-byte versioned header, embedded HPROF, fixed-width
object/edge sections, per-class dense-ID membership and two reference CSR indexes of edge ordinals, persisted strong-policy
analysis, a JSON directory and a completion footer. The directory has a SHA-256
checksum. Section sizes, bounds and overlap are checked on open. Payload readers
are bounded to the embedded source section. Index records are validated on access;
opening does not scan or checksum all object/edge/HPROF bytes.

Objects occupy 64 bytes, raw-address edges 32 bytes, CSR body entries 8 bytes per
direction, offsets 8 bytes per object per direction, and analysis 16 bytes per
object. Class membership adds 4 bytes per object with a known class address,
plus a small per-class directory. Raw edge addresses deliberately preserve dangling references. Parallel
edges, reference origins, strength and input order within adjacency are retained.
Graph analysis excludes dangling edges and unreachable root markers, and records
warnings. Strong analysis is persisted; including weak edges recomputes analysis
read-only. `graph_with_control` and `analysis_with_control` check cancellation
at entry and every 4,096 records during graph construction or analysis page reads,
and pass the same control into dense analysis. Existing wrappers use an always
false control. The source fingerprint is verified while copying.

Opening loads only the bounded directory, including class/root/thread metadata,
histogram and warnings. Object/edge/payload reads use at most 32 cached 16-KiB
pages (512 KiB) per file. Public record pages are limited to 65,536 entries and
larger requests fail explicitly. Payload prefetch is capped to 16 KiB and the
current object's payload end, avoiding the scanner's 1-MiB buffer fetching
unrelated object records for each small field query. Graph/analysis methods return full dense arrays
and therefore allocate memory proportional to the requested graph. All-policy reference pagination seeks directly into the CSR body in O(page size).
Strong-only reference pagination currently scans preceding adjacency entries to
count policy-filtered offsets. There is no unbounded decoded-object cache.

`SnapshotFile::create` consumes `CompactDump`; callers transfer ownership rather
than retain an extra copy. Within each snapshot, objects are sorted in place,
encoded, counted for the histogram and reduced to dense scalar columns, then the
object facts are released before allocating the address map. Raw edges are
encoded in original order and mapped once per endpoint into a construction-only
buffer of at most 12 bytes per edge. Raw edge facts and the address map are
released before building CSR. The same mapped endpoints build raw reference
indexes and the strong graph; raw CSR staging is released before the strong CSR,
and mapped endpoints/cursors are released before dominator analysis. Class-level
metadata is moved into the directory. Before releasing object facts, existing
histogram counts seed per-class offsets and one temporary u32 member vector.
Members are written in deterministic address/dense-ID order and this staging is
released before address-map/graph/LT construction; peak live staging adds at most
4 bytes per known-class object plus O(class count), not a second object map. Persisted section order and encoding are
versioned as V2 (`RHEAP002`, schema 2); V1 files are rejected with no migration
or compatibility reader. A new V2 golden explicitly covers the changed bytes.

Creation uses compact in-memory facts, dense maps and CSR construction buffers;
external sorting and bit packing are not implemented. This in-memory builder
does not claim MAT performance parity. The JSON directory is limited to 256 MiB.
Object capacity is below u32::MAX. Files are never modified after publication.
Construction uses a same-directory temporary, cancellation checks, fsync and
atomic no-overwrite hard-link publication; failed/cancelled attempts remove the
temporary. A filesystem supporting hard links is required. Catalog discovery belongs to
the CLI, not this crate.

Tests cover source removal and exact paged fields/arrays, large addresses,
parallel/weak/dangling references, policy results, snapshot isolation, no-overwrite,
cancellation cleanup, malformed imports, truncated footer, version, directory
checksum and forged section bounds.

`class_object_count(address)` returns zero for absent or empty classes.
`class_objects(address,start,limit)` reads a direct bounded page of sorted dense
IDs, with the existing 65,536-record cap. Start equal to count is empty; a start
above count is an error. Unknown Java class identity (`None`) is not assigned a
fictional class; class objects with a known metaclass belong to that real class.
Opening validates the class directory/section bounds and complete disjoint bucket
coverage. Reads reject out-of-range or unsorted IDs (including page-boundary
neighbors) and incorrect class membership. No full class vector is restored on
open. Callers handle cancellation between bounded pages.

A compact import may defer its missing-target warning to the writer. The runtime
marker supplies the insertion position in metadata warnings; it is never stored.
The writer reuses the existing mapped target result across all raw edges,
including weak/parallel references, preserves the checked parser's exact warning
text/order and validates the insertion position. Missing sources alone do not
count as missing targets. Default checked imports and deferred imports with the
same diagnostic produce identical V2 bytes.

`object_handle(id)` returns an opaque file/snapshot-bound `ObjectHandle` with one
validated `ObjectFact`. `fact()` borrows immutable metadata and `field_values()`
reuses that metadata without another object-index decode. It still invokes the
same raw field reader: HPROF tag/address/class/payload length/bounds/type checks
and page errors remain in force. The handle has no public constructor or mutable
fact access, accepts no caller-supplied facts, and borrows the file rather than a
temporary view. The ordinary view method uses the same private payload helper.
This read-only API changes neither serialized bytes nor graph/field semantics.
