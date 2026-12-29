# Native heap indexes, V6 and V5

The CLI defaults to a V6 quick index. Keep the original HPROF unchanged at its
canonical path. Opening the index verifies the file metadata and sampled
fingerprint before serving field and array reads. Use `import --standalone`
to create a V5 container that embeds the complete HPROF.

Public addresses are original u64 HPROF addresses. Dense u32 IDs are positions in
an address-sorted object section, scoped to one snapshot. Unknown Java class
identity is `None`, independently of the object's physical record kind.

The file has a checked 64-byte versioned header, embedded HPROF, independently compressed
object/edge sections, per-class dense-ID membership and two adaptive reference indexes of edge ordinals, persisted strong-policy
analysis, a JSON directory and a completion footer. The directory has a SHA-256
checksum. Section sizes, bounds and overlap are checked on open. Payload readers
are bounded to the embedded source section. Index records are validated on access;
opening does not scan or checksum all object/edge/HPROF bytes.

Each LZ4 block contains up to 512 records, protected by an offset-seeded
xxHash64 checksum. Decoded objects occupy 64 bytes and edges 32 bytes.
Grouped forward edges use a start ordinal and a run boundary bitmap.
Incoming edges can use inline singleton ordinals and tagged list pointers.
Each direction can independently fall back to CSR with four-byte offsets
and ordinals if the edge count fits u32, otherwise eight bytes. Decoded analysis occupies 16 bytes per object.
Decoded class membership adds 4 bytes per object with a known class address,
plus a small per-class directory. V5 compresses u32 indexes and analysis
sections from 4,096 rows upward. Each block holds 512 analysis rows or up to
1,024 paired u32 values, with a zero-padded last word for odd counts. Raw edge addresses deliberately preserve dangling references. Parallel
edges, reference origins, strength and input order within adjacency are retained.
Graph analysis excludes dangling edges and unreachable root markers, and records
warnings. Strong analysis is persisted; including weak edges recomputes analysis
read-only. `graph_with_control` and `analysis_with_control` check cancellation
at entry and every 4,096 records during graph construction or analysis page reads,
and pass the same control into dense analysis. Existing wrappers use an always
false control. The source fingerprint is verified while copying.

Opening loads only the bounded directory, including class/root/thread metadata,
histogram and warnings. Object/edge/payload reads use at most 32 cached 16-KiB
pages (512 KiB) plus 32 decoded blocks (up to 1 MiB) per file. Public record pages are limited to 65,536 entries and
larger requests fail explicitly. Payload prefetch is capped to 16 KiB and the
current object's payload end, avoiding the scanner's 1-MiB buffer fetching
unrelated object records for each small field query. Graph/analysis methods return full dense arrays
and therefore allocate memory proportional to the requested graph. Grouped forward pagination scans the boundary bitmap to find the end of a run.
Strong-only reference pagination currently scans preceding adjacency entries to
count policy-filtered offsets. There is no unbounded decoded-object cache.

The final external merge streams sorted objects into the block encoder.
An import-only address index selects a bitmap with rank prefixes or sorted
16-bit offsets per 64 KiB page. The same pass collects class ordinals and
shallow sizes. Reference ordinals retain input order in both CSR directions.
Staged strong analysis contracts unique-predecessor forests, restores DFS
witness paths to reachable joins and accumulates retained sizes over the
reconstructed tree. The raw graph remains
available for queries. See [V5 format](../../docs/NATIVE_FORMAT.md).

The writer uses `RHEAP005` and schema 5. The reader also accepts V4. Earlier versions require their
original reader or a fresh import of the HPROF to a new destination.
The JSON directory is limited to 256 MiB.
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
same diagnostic produce identical V5 bytes.

`object_handle(id)` returns an opaque file/snapshot-bound `ObjectHandle` with one
validated `ObjectFact`. `fact()` borrows immutable metadata and `field_values()`
reuses that metadata without another object-index decode. It still invokes the
same raw field reader: HPROF tag/address/class/payload length/bounds/type checks
and page errors remain in force. The handle has no public constructor or mutable
fact access, accepts no caller-supplied facts, and borrows the file rather than a
temporary view. The ordinary view method uses the same private payload helper.
This read-only API changes neither serialized bytes nor graph/field semantics.
