# 10GB parser parallelism — 2026-12-13

The implementation is integrated after v0.1.0; the published release is unchanged.
This experiment measures parser/resolution only, not complete import or MAT.

## Frozen experiment

- Source: original H2 HPROF,9,974,245,298 bytes; SHA-256 `b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
- One release probe, source8256808, binary SHA-256 `ad206e2a96a41ba4f14f8628ebecd853d61293e61094b53502f9b1ee7de5909b`.
- home-ubuntu, fixedCPU0,1; same binary workers1/2, AB/BA/AB, three fresh processes per arm.
- Full source SHA before each sample and after all; warm-cache experiment, no cache eviction.
- Read-only existing source, no snapshot/catalog/copy; active physical-D80GiB lease, planned source writes0; controller shutdown stop marker is not a disk failure.
- All six exact canonical metadata/object/edge signatures match:32,336,395 objects,77,838,532 edges. No sample discarded.

## All parser samples

| Pair | Order | One worker seconds | Two workers seconds | Time reduction |
|---|---|---:|---:|---:|
| 1 | 1→2 | 8.861344 | 7.408271 | 16.40% |
| 2 | 2→1 | 8.107656 | 7.088902 | 12.57% |
| 3 | 1→2 | 7.742576 | 7.599947 | 1.84% |

Parser medians: **8.108s → 7.408s**, 8.63% less time, 1.094× throughput ratio.
The third pair is almost equal; decreasing single-worker times indicate warmup/host variation.
These three samples establish a modest benefit on this input, not general linear scaling.

## Whole probe process (includes signature verification)

| Workers | GNU wall seconds, all samples | Median peak RSS MiB |
|---|---|---:|
| 1 | 12.23, 11.64, 11.03 | 3766.53 |
| 2 | 10.74, 10.46, 10.96 | 3770.09 |

The canonical hash runs after the parser interval and scans all retained facts.
Process RSS includes parser facts, verification and allocator state; no per-phase RSS claim.
All user/system/RSS, parse/signature times, commands, memory checks and identities are in
[samples](evidence-20261213-a/samples.json), [identity](evidence-20261213-a/identity.json),
[source gates](evidence-20261213-a/source-hashes.json), and [status](evidence-20261213-a/status.json).
Downloaded files were independently checked against remote SHA-256; the manifest excludes itself and the locally copied controller log.

## Decision and remaining work

Keep `--parse-threads` opt-in/default1. Instance payload decoding uses bounded ordered worker batches;
framing, class metadata/layouts and final sorting remain serial. This experiment does not separately
attribute their costs: profile those stages and worker scheduling before changing concurrency or default.

`--copy-first` separately combines SHA-256 with the required source copy. Local native-byte equality
and failure tests pass; full real-dump import performance remains unmeasured for that change.
The host physical-volume reserve prevents new retained large-container experiments; no existing data
was deleted and the floor was not lowered. SHA-256 remains the product identity; isolated BLAKE3
probe tests pass, but no large-file hash comparison or format change is claimed.

Root verification:172 workspace tests passed (one existing ignored),36 fault-mode checks passed,
four parser-probe tests,three hash-probe tests and four driver tests passed. Workspace and standalone
all-target clippy with warnings denied passed; release CLI/probe builds passed.

Use: `heapdump import app.hprof --copy-first --parse-threads 2`.
