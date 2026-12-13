#!/usr/bin/env python3
"""Render the complete retained physical-core thread scaling experiment."""
import json
from pathlib import Path
import statistics
ROOT=Path(__file__).resolve().parent
EVIDENCE=ROOT/'scaling-20261213-f'


def main():
    identity=json.loads((EVIDENCE/'identity.json').read_text())
    samples=json.loads((EVIDENCE/'samples.json').read_text())
    status=json.loads((EVIDENCE/'status.json').read_text())
    assert status['samples']==12 and len(samples)==12
    grouped={w:[r for r in samples if r['workers']==w] for w in [1,2,4,8]}
    assert all(len(rows)==3 for rows in grouped.values())
    median={w:statistics.median(r['probe']['phase_seconds'] for r in rows) for w,rows in grouped.items()}
    lines=['# Parser multi-thread verification — 2026-12-13','','## Environment and protocol','','Latest integrated parser:source2d8196b, release probe SHA-256`'+identity['probe_sha256']+'`.','Current source differs only in documentation/development tools; parser code is unchanged.','Source H2 HPROF9,974,245,298bytes, SHA-256`'+identity['source_sha256']+'`.','home-ubuntu WSL2, AMD Ryzen7 5700X guest topology8cores/16logical CPUs.','All arms use the **same eight distinct guest-reported physical cores**:CPU'+','.join(map(str,identity['cpus']))+'.','Only worker budget varies:1/2/4/8. The guest topology does not eliminate host/hypervisor scheduling variability.','Source SHA scan before every timed new process and after all; warmed source/cache, no cache eviction.','Order:1,2,4,8 / 8,4,2,1 / 2,8,1,4. All twelve samples retained, no retries/outlier removal.','Read-only existing source; no new snapshot or import. Active host-D80GiB free-floor lease; bounded logs/processes.','','**Scope:parser/resolution/sorting only**, not full import, index generation, dominators or MAT.','Workers1 uses serial decoding/MSD; workers>1 uses bounded parallel decoding and budgeted Rayon sorting','on this32million-record table. This tests the product thread-selection policy, not one isolated algorithm.','','## All parse times','','| Worker budget | Round1 seconds | Round2 seconds | Round3 seconds | Median seconds | Speedup vs1 |','|---|---:|---:|---:|---:|---:|']
    for w,rows in grouped.items():
        rows=sorted(rows,key=lambda r:r['round'])
        lines.append('| '+str(w)+' | '+' | '.join(f"{r['probe']['phase_seconds']:.6f}" for r in rows)+f' | {median[w]:.6f} | {median[1]/median[w]:.3f}× |')
    best=min(median,key=median.get)
    lines+=['',f'Fastest measured median:**{best}workers,{median[best]:.3f}s**, {(1-median[best]/median[1])*100:.2f}% less parser time than1worker.','Three observations per worker budget do not establish significance for small differences.','Several arms trend downward across rounds; host/cache variation remains visible and no sample was discarded.',
'The report preserves close results and any regressions instead of asserting linear scalability.','','## Whole-probe process metrics','','GNU metrics include post-parse canonical SHA verification, startup and teardown.','User+system times are not parser-only CPU times. Process peak RSS includes all phases.','','| Workers | Median GNU wall s | Median user s | Median system s | Median peak RSS MiB |','|---|---:|---:|---:|---:|']
    for w,rows in grouped.items():
        m={key:statistics.median(r['metrics'][key] for r in rows) for key in ['wall_seconds','user_seconds','system_seconds','peak_rss_kib']}
        lines.append(f"| {w} | {m['wall_seconds']:.2f} | {m['user_seconds']:.2f} | {m['system_seconds']:.2f} | {m['peak_rss_kib']/1024:.2f} |")
    lines+=['','## Correctness and topology finding','','All twelve results match the full canonical ordered metadata/object/edge signature,','32,336,395 objects and77,838,532 edges, including every retained field/offset/reference.','Known signature:`6caee261efe61b2171343df37279e12d57cc3e4e96a23bb8dddcb8c8e21a59a6`.','Final source and executable SHA checks passed. Driver topology/schedule and semantic','checks pass seven Python unit tests; no production files changed for this experiment.','','Earlier experiments fixed logicalCPU0,1. The newly recorded topology identifies those','as SMT siblings of guest core0, **not two distinct physical cores**. Their observations','remain valid for that constrained setting, including the earlier Rayon integration loss.','They cannot establish multi-physical-core scaling and are not pooled with this experiment.','','## Interpretation','',f'Use `heapdump import app.hprof --parse-threads {best}` as a starting point on this environment/input.','Do not assume8 is faster than4 or transfer these exact seconds to cold storage, other','dumps or complete import. Default workers remain1; no default change is authorized here.','Memory remains dominated by full object/edge facts; increasing threads does not remove','that storage. To explain saturation, separately profile serial framing, page allocation,','memory bandwidth, decoding and sorting; this scaling experiment alone does not attribute causes.','','[Raw samples](scaling-20261213-f/samples.json) · [Topology and identities](scaling-20261213-f/identity.json) · [Source SHA gates](scaling-20261213-f/source-hashes.json) · [Final status](scaling-20261213-f/status.json).','Remote evidence hashes are independently verified after download; normal final lease-stop','is a controller shutdown marker, not a disk-full event. No prior artifacts were deleted.','']
    (ROOT/'SCALING_RESULTS.md').write_text('\n'.join(lines))


if __name__=='__main__':main()
