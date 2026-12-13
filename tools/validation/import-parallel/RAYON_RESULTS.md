# Budgeted Rayon integration — 2026-12-13

## Implementation

User approved using the independently benchmarked Rayon implementation.
Native parsing now selects parallel address sorting for at least1,000,000 objects
when explicit parser workers>1. A private pool caps sorting at that same budget;
decoder threads have already joined. Default workers1 and small tables keep MSD.
No source/storage format or catalog changes. Rayon1.11.0 is statically linked Rust code.
All six new/transitive registry crates have license texts available to the release packager.

Cancellation is checked before creating the pool, before sorting and after joining.
Rayon exposes no cooperative interruption during the sort; pending requests return
Cancelled after sorting, suppressing facts/publication. This latency limitation is
covered by a million-record test in addition to full-record permutation checks.

## Fresh complete-parser comparison

Original9,974,245,298-byte H2 dump; fixedCPU0,1; both arms have two decoder workers.
AB/BA/AB, three fresh processes each, source SHA-warmed and verified before each
and after all; all samples retained. **Not a whole-import or MAT measurement.**

Baselinef7f906e probeSHA`7e7a661784b4a20c7d18520b8d6b2b193078cd56c3bc7fedd4cc307fd189076b`.
Candidate2d8196b probeSHA`6950e90034a0cebbbf2398cbe8295833d4bfd5b0d8ca564faa1433d1420b12a4`.
Source SHA`b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
All six full canonical signatures match32,336,395 objects and77,838,532 edges.

| Pair | Order | MSD parser seconds | Rayon parser seconds | Candidate time change |
|---|---|---:|---:|---:|
| 1 | A→B | 6.369796 | 6.139289 | -3.62% |
| 2 | B→A | 5.845210 | 5.939770 | +1.62% |
| 3 | A→B | 5.861119 | 6.021734 | +2.74% |

Parser medians **5.861119s → 6.021734s**, +2.74% candidate time.
Mixed pair directions and three samples do not establish a robust regression magnitude,
but they **do not demonstrate an integrated speed gain**. This loss is retained.

| Arm | Whole-probe GNU wall seconds | Median peak RSS KiB |
|---|---|---:|
| MSD | 9.61, 9.2, 9.18 | 3860536 |
| Rayon | 9.42, 9.28, 9.35 | 3860640 |

Whole-probe wall/RSS include post-parse canonical verification; parser intervals exclude it.
[All raw metrics](rayon-20261213-e/samples.json) · [Identity](rayon-20261213-e/identity.json) · [Final gates](rayon-20261213-e/status.json).
Remote files were independently SHA-256 verified after download. The controller stop
lease at shutdown is a normal completion marker, not a disk-full observation.

## Decision and limits

Keep default parser workers1. The approved Rayon path is available with
`heapdump import app.hprof --parse-threads 2`, but remains experimental for
integrated performance. Do not promote it or advertise a parser/import speedup.
The earlier isolated sort benchmark used a warmed reused pool and prefaulted cloned
records. Integrated parsing creates a private pool inside the measured interval and
uses the parser-produced table. Full execution also includes framing, decoding,
page faults, allocation and sorting. These differences limit transfer of sort-only
ratios; this experiment does not isolate their individual causal contributions.
Further stage profiling is required before changing defaults or claiming gains.

## Verification

175 workspace tests passed (one existing ignored),28 fault checks passed; workspace
all-target clippy-Dwarnings, CLI targeted final clippy, standalone benchmark clippy,
release CLI/probe builds passed. Four standalone sort-tool tests passed.
The parser thread cap, full-record content, pending cancellation and source-deleted
native reopening retain their coverage. No published tag or asset was replaced.

## Later topology verification

A subsequent audit identifies the originalCPU0,1 as SMT siblings of guest core0.
The loss above remains a valid observation for that constrained setting; it is
not a two-physical-core scaling result. A separate same-binary1/2/4/8worker
experiment across eight distinct guest-reported cores is in
[SCALING_RESULTS](SCALING_RESULTS.md). Samples are not pooled.
