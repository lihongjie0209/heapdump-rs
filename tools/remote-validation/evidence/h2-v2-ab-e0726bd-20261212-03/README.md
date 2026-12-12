# Completed frozen V1/V2 H2 A/B

All three fresh pairs passed; no retries, omitted samples or guard failures.
Root window `root-h2-v2-ab-20261212-03`; CPU was released after exit0 and native
process-table cleanup check. Canonical controlled H2 input9974245298 bytes,
SHA b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597.
This is not a public production capture. Frozen source/binary identities and
exact controlled environments are in raw/identity.json and raw/commands.json.

Protocol: V1/V2, V2/V1, V1/V2; source-private HARDLINK, fresh imports, each query
immediately after its own import; independent source unlink/DB move/reopen follows
query. Host physical disk lease and guest resource guards active. No MAT/profile
concurrency, no cache dropping. Cache is unspecified; hardlink protocol differs
from old copy-based MAT samples and results are not pooled with those.

| Pair | V1 import s | V2 import s | V1 MAX s | V2 MAX s |
| --- | ---: | ---: | ---: | ---: |
| 0 | 72.67 | 73.49 | 7.19 | 6.14 |
| 1 | 67.89 | 67.47 | 10.83 | 10.15 |
| 2 | 67.29 | 67.34 | 11.08 | 9.88 |
| Median | 67.89 | 67.47 | 10.83 | 9.88 |

MAX median speed ratio1.096x, wall reduction8.77%; paired ratios1.171/1.067/1.121x.
Query user-CPU medians6.10->5.12s. OS/system-time variation remains material;
three samples establish this workload's measured benefit, not general superiority.
Import median ratio1.006x is effectively unchanged at this sample scale.
Import RSS medians6086084->6212556KiB (+123.5MiB,2.08%); DB bytes
16816912926->16946302855 (+129389929,0.77%). Query RSS medians11036->11180KiB.
The persisted index trades a small import-memory/storage increase for this query
speedup. Matched ValueBigint class population6266176 differs from total objects
32336395; no SQL-row/object-count conflation.

Every pair passed136 ordinary H2 class counts, complete MAX address/exact-long
multiset and metadata N/E/shallow comparison, and source-free independent reopening.
Pair0 additionally proved byte-identical objects, edges, outbound/inbound CSR and
analysis sections (seven sections), embedded raw SHA equal canonical in each DB,
and parsed header/snapshot metadata/histogram/analysis warnings equal. Offsets,
format version and V2-only class index are deliberately outside cross-format
byte identity. V2 class index bucket structure and first/middle/last membership
samples passed; this is bounded sampling, not exhaustive index-membership proof.
Full payload/ref/path semantic comparison remains outside this experiment.

Raw small evidence130 files was copied and every SHA checked against manifest.json;
all databases remain remotely under runs/h2-v2-ab-e0726bd-20261212-03. No10GB file
was copied back. summary.json contains individual metrics and ratios; raw original
stdout/time/commands/memory/proof files remain intact. Controller JSONL is owned
by root at /tmp/heap-host-guards/root-h2-v2-ab-20261212-03.jsonl and is not silently
claimed copied here. No later product changes affect these frozen measurements.
