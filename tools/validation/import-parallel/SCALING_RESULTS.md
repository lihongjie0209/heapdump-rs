# Parser multi-thread verification — 2026-12-13

## Environment and protocol

Latest integrated parser:source2d8196b, release probe SHA-256`6950e90034a0cebbbf2398cbe8295833d4bfd5b0d8ca564faa1433d1420b12a4`.
Current source differs only in documentation/development tools; parser code is unchanged.
Source H2 HPROF9,974,245,298bytes, SHA-256`b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
home-ubuntu WSL2, AMD Ryzen7 5700X guest topology8cores/16logical CPUs.
All arms use the **same eight distinct guest-reported physical cores**:CPU0,2,4,6,8,10,12,14.
Only worker budget varies:1/2/4/8. The guest topology does not eliminate host/hypervisor scheduling variability.
Source SHA scan before every timed new process and after all; warmed source/cache, no cache eviction.
Order:1,2,4,8 / 8,4,2,1 / 2,8,1,4. All twelve samples retained, no retries/outlier removal.
Read-only existing source; no new snapshot or import. Active host-D80GiB free-floor lease; bounded logs/processes.

**Scope:parser/resolution/sorting only**, not full import, index generation, dominators or MAT.
Workers1 uses serial decoding/MSD; workers>1 uses bounded parallel decoding and budgeted Rayon sorting
on this32million-record table. This tests the product thread-selection policy, not one isolated algorithm.

## All parse times

| Worker budget | Round1 seconds | Round2 seconds | Round3 seconds | Median seconds | Speedup vs1 |
|---|---:|---:|---:|---:|---:|
| 1 | 7.107009 | 7.046477 | 6.875478 | 7.046477 | 1.000× |
| 2 | 5.844192 | 5.871227 | 5.787800 | 5.844192 | 1.206× |
| 4 | 5.778393 | 5.453178 | 5.370280 | 5.453178 | 1.292× |
| 8 | 5.838592 | 5.663349 | 5.479294 | 5.663349 | 1.244× |

Fastest measured median:**4workers,5.453s**, 22.61% less parser time than1worker.
Three observations per worker budget do not establish significance for small differences.
Several arms trend downward across rounds; host/cache variation remains visible and no sample was discarded.
The report preserves close results and any regressions instead of asserting linear scalability.

## Whole-probe process metrics

GNU metrics include post-parse canonical SHA verification, startup and teardown.
User+system times are not parser-only CPU times. Process peak RSS includes all phases.

| Workers | Median GNU wall s | Median user s | Median system s | Median peak RSS MiB |
|---|---:|---:|---:|---:|
| 1 | 10.38 | 6.48 | 4.01 | 3766.75 |
| 2 | 9.16 | 7.04 | 3.93 | 3769.81 |
| 4 | 8.88 | 7.71 | 4.10 | 3773.11 |
| 8 | 8.98 | 9.00 | 4.44 | 3779.41 |

## Correctness and topology finding

All twelve results match the full canonical ordered metadata/object/edge signature,
32,336,395 objects and77,838,532 edges, including every retained field/offset/reference.
Known signature:`6caee261efe61b2171343df37279e12d57cc3e4e96a23bb8dddcb8c8e21a59a6`.
Final source and executable SHA checks passed. Driver topology/schedule and semantic
checks pass seven Python unit tests; no production files changed for this experiment.

Earlier experiments fixed logicalCPU0,1. The newly recorded topology identifies those
as SMT siblings of guest core0, **not two distinct physical cores**. Their observations
remain valid for that constrained setting, including the earlier Rayon integration loss.
They cannot establish multi-physical-core scaling and are not pooled with this experiment.

## Interpretation

Use `heapdump import app.hprof --parse-threads 4` as a starting point on this environment/input.
Do not assume8 is faster than4 or transfer these exact seconds to cold storage, other
dumps or complete import. Default workers remain1; no default change is authorized here.
Memory remains dominated by full object/edge facts; increasing threads does not remove
that storage. To explain saturation, separately profile serial framing, page allocation,
memory bandwidth, decoding and sorting; this scaling experiment alone does not attribute causes.

[Raw samples](scaling-20261213-f/samples.json) · [Topology and identities](scaling-20261213-f/identity.json) · [Source SHA gates](scaling-20261213-f/source-hashes.json) · [Final status](scaling-20261213-f/status.json).
Remote evidence hashes are independently verified after download; normal final lease-stop
is a controller shutdown marker, not a disk-full event. No prior artifacts were deleted.
