#!/usr/bin/env python3
"""Render all retained sort samples, keeping pure-sort and parser results separate."""
import json
from pathlib import Path
import statistics
ROOT=Path(__file__).resolve().parent
EVIDENCE=ROOT/'evidence-20261213-d'
ALGORITHMS=['std','msd','radsort','radsort-cached','rayon2','rdst-indirect2']
NAMES=['Rust standard','Current in-place MSD','radsort direct LSD','radsort cached-key','Rayon comparison2','rdst low-memory indirect2']


def read(tag):
    lines=[json.loads(l) for l in (EVIDENCE/(tag+'.stdout.jsonl')).read_text().splitlines()]
    assert len(lines)==19 and all(x['exact'] for x in lines[1:])
    grouped={a:[x['seconds'] for x in lines[1:] if x['algorithm']==a] for a in ALGORITHMS}
    assert all(len(x)==3 for x in grouped.values())
    return lines[0],grouped


def main():
    real,groups=read('h2-real')
    base=statistics.median(groups['msd'])
    lines=['# Sorting algorithm research and verification — 2026-12-13','','## Result scope','','Six actual Rust implementations/strategies,64-byte complete ImportObjectFact records.','Single frozen release binary, sourcee2c705c, SHA-256`d1168c8aed9d2208df0a0e63d412690342080eeb825650950490fdfa5efa9efc`.','Built with rustc1.96.0(ac68faa20), LLVM22.1.2, x86_64-unknown-linux-gnu, default release flags.','Executed home-ubuntu, CPU0,1, two-thread Rayon pool; all algorithms use the same binary and records.','These are **warm in-process sort timings**, not complete parser/import or MAT results.','Copying inputs, parsing, restoring record order and full-record verification are outside each timer.','All sort allocations, key extraction and record permutation are inside the timer; pool startup is outside.','','## Real H2 records','','Original source9,974,245,298bytes, SHA-256`b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.','Source and binary identities checked before/after; physical-volume80GiB lease retained.','No source copy/native database was generated. Actual records were restored to source offset order.','',f"Objects:{real['count']:,}; record bytes:{real['record_bytes']}. All six algorithms×three rounds pass address ordering and complete-record SHA gates.",'','| Algorithm | All samples seconds (round order) | Median seconds | Current MSD / candidate time |','|---|---|---:|---:|']
    for a,name in zip(ALGORITHMS,NAMES):
        values=groups[a];med=statistics.median(values)
        lines.append(f"| {name} | {', '.join(f'{v:.6f}' for v in values)} | {med:.6f} | {base/med:.3f}× |")
    winner=min(ALGORITHMS,key=lambda a:statistics.median(groups[a]))
    lines+=['',f"Fastest observed strategy:{NAMES[ALGORITHMS.index(winner)]}. This is workload-specific; all samples retained.",'','## One million synthetic records per distribution','','Each cell is the median of three full sort calls in milliseconds.','Round1 forward, round2 reversed, round3 rotated; all126 full-record checks pass across all seven inputs.','','| Distribution | '+' | '.join(ALGORITHMS)+' |','|---|'+'---:|'*len(ALGORITHMS)]
    for tag in ['random','aligned','sorted','reversed','equal','runs']:
        _,g=read(tag)
        lines.append('| '+tag+' | '+' | '.join(f'{statistics.median(g[a])*1000:.3f}' for a in ALGORITHMS)+' |')
    lines+=['','## Decision','','Rayon2 is the best tested strategy on this real input:0.595s vs current MSD0.918s, about35.1% less sort time.','It uses two sorting workers while current MSD is serial; this is not a single-core algorithm victory.','Potential parser savings are limited to the sorting share; no fresh whole-parser Rayon A/B was run.','Keep the existing product MSD for now. A future adaptive policy should respect explicit parser worker','budgets, detect already sorted/reversed cases, then validate cancellation and full-parser measurements.','The reversed synthetic case exposes a current MSD weakness (33.25ms vs standard5.28ms); do not hide it.','No blanket claim is made that radsort/rdst are slower: only these tested APIs/strategies/configurations lost.','','## Memory and integration constraints','','Current MSD uses fixed256-bucket cursor arrays with depth≤8; no full-table scratch.','radsort direct needs full-record-size scratch, about1.93GiB for this object count.','Cached-key/indirect paths need O(N) key/index arrays (and sort/permutation scratch).','Rayon comparison sort avoids a second full object table but uses worker/task stack state.','The GNU RSS file for each process covers parsing/setup and all algorithms; it is **not per-algorithm peak RSS**.','The benchmark retains pristine input and a working clone, unlike the product. Do not compare its peak to product import memory.','','Third-party routines do not have our cooperative cancellation callback. A speed winner requires','further cancellation/memory/whole-parser validation before production adoption. No dependency or','new algorithm from this standalone comparison has been added to the product.','','## Research sources and what was actually tested','','- [IPS4o/IPS2Ra paper](https://arxiv.org/abs/2009.13569v2) and [BSD-2-Clause C++ repository](https://github.com/ips4o/ips4o): blockwise locality and parallel in-place distribution. Reviewed, not implemented or timed here.','- [Regions Sort paper](https://jshun.csail.mit.edu/RegionsSort.pdf): parallel scheduling of dependent in-place radix swaps. Reviewed, not implemented or timed here.','- [radsort0.1.1](https://github.com/JakubValtar/radsort): directly tested LSD and cached-key APIs; MIT OR Apache-2.0.','- [rdst0.20.14](https://github.com/Nessex/rdst): tested low-memory parallel key/index sorting plus our measured record permutation; not every rdst tuner/direct-record configuration. MIT OR Apache-2.0.','- [Rayon1.11.0](https://github.com/rayon-rs/rayon): tested par_sort_unstable_by_key with two workers; MIT OR Apache-2.0.','','[Method and commands](README.md) · [Frozen dependencies](Cargo.lock) · [Raw real samples](evidence-20261213-d/h2-real.stdout.jsonl) · [Final gates](evidence-20261213-d/status.json).','','The preceding flamegraph-driven product change is independently measured in','[RADIX_RESULTS](../validation/import-parallel/RADIX_RESULTS.md): parser median7.331→5.959s at fixed two workers.','That fresh-process parser A/B and this isolated sort experiment are different protocols; ratios are not multiplied.','']
    (ROOT/'RESULTS.md').write_text('\n'.join(lines))


if __name__=='__main__':main()
