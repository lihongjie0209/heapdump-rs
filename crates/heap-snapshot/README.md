# Native snapshot container, R0

This crate implements immutable heap indexes in Rust. It does not contain a SQL
engine and does not copy MAT implementation code. A container embeds the complete
original HPROF, so fields and arrays remain available after removing the source.

Public addresses are original u64 HPROF addresses. Dense u32 IDs are positions in
an address-sorted object section, scoped to one snapshot. Unknown Java class
identity is `None`, independently of the object's physical record kind.

The file has a checked 64-byte versioned header, embedded HPROF, fixed-width
object/edge sections, two CSR indexes of edge ordinals, persisted strong-policy
analysis, a JSON directory and a completion footer. The directory has a SHA-256
checksum. Section sizes, bounds and overlap are checked on open. Payload readers
are bounded to the embedded source section. Index records are validated on access;
opening does not scan or checksum all object/edge/HPROF bytes.

Objects occupy 64 bytes, raw-address edges 32 bytes, CSR body entries 8 bytes per
direction, offsets 8 bytes per object per direction, and analysis 16 bytes per
object. Raw edge addresses deliberately preserve dangling references. Parallel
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

Creation uses compact in-memory facts, dense maps and CSR construction buffers;
external sorting and bit packing are not implemented. This is a vertical R0,
not a claim of MAT performance parity. The JSON directory is limited to 256 MiB.
Object capacity is below u32::MAX. Files are never modified after publication.
Construction uses a same-directory temporary, cancellation checks, fsync and
atomic no-overwrite hard-link publication; failed/cancelled attempts remove the
temporary. A filesystem supporting hard links is required. Catalog discovery belongs to
the CLI, not this crate.

Tests cover source removal and exact paged fields/arrays, large addresses,
parallel/weak/dangling references, policy results, snapshot isolation, no-overwrite,
cancellation cleanup, malformed imports, truncated footer, version, directory
checksum and forged section bounds.
