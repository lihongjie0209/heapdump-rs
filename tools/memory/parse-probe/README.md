# Read-only parser-stage memory probe

This diagnostic runs scan_file_for_native_storage_with_control only. It does not
create a snapshot, build CSR/dominators or measure complete import. scan_seconds
and rss_after_scan.VmHWM_kib capture the parser+resolve stage before semantic
hashing; GNU process metrics cover scan+hash+output and must be labelled separately.
Vec len/cap/type sizes are allocation facts, not RSS attribution.

The same source is compiled without features for the old ObjectFact80/EdgeFact40
vectors and with --features packed-import for ImportObjectFact64/ImportEdgeFact24.
The candidate calls .to_fact() for one item at a time, never creates an unpacked
array. Both hash identical canonical bytes: object80 includes seven little-endian
u64 words, explicit optional-value presence bits, kind/type and zero padding;
edge32 retains source, target, full-u64 site ordinal, kind and strength. Metadata
uses the unchanged public serde representation. Complete fact and metadata hashes
must match across all runs. These are semantic hashes, not a native file checksum.
Two unit tests retain full addresses/ordinal and distinguish optional extremes.

This tool has its own workspace/lock; root Cargo files are unchanged. Build target
must be on /mnt/wsl-cache. root froze the baseline before merging packed facts:
parser/model source620849b (product Q4), binary SHA
bd0d93a62a1773548916c4f76457558d17a4dd1e84b9a967f16b8135606d0fa2,
local var/perf-parse-q4-baseline/heap-parse-probe. Release sample32405objects/88243
edges passed; baseline stdout is retained in that directory. New candidate must
use this exact tool source+lock, packed-import feature and frozen changed parser.

Remote driver memory_parse_ab.py requires pinned binaries/source and root's live
80GiB/planned0 lease, CPU0/1, new processes AB/BA/AB, full immutable source SHA before
each probe and at end, complete counts and canonical hashes. No new DB/MAT files,
cache drop, trial omission or historical sample pooling. maxRSS/scan-stage timing
results cannot be presented as end-to-end import or a MAT comparison.
