# Native W3: feasibility of a roughly 10 GiB HPROF

This is a read-only capacity audit, not a benchmark or a claim of MAT parity.
The formulas describe the owned W3 writer (`5613209`) and the current compact
parser/dense analyzer. No large input was downloaded, built or timed for this audit.
All example input sizes below use **10 GiB** (10.74 decimal GB).

A dump's byte size does not determine its object or reference counts. A large
primitive array is skipped while parsing and copied into the container in bounded
chunks. An equally large object array with non-null slots emits a fact for every
reference, including duplicate references to the same target.

## Symbols and allocation accounting

- `D`: original HPROF bytes, embedded once per container.
- `N`, `E`: objects and non-null raw references in one snapshot. `E` includes
  synthetic class/superclass/loader references, weak edges and duplicates.
- `U`, `V`: raw edges with a known source / known target, respectively.
- `S`: strong edges with both endpoints present, retaining duplicates.
- `R`: valid root entries, including duplicate roots.
- `A_max`: maximum non-null reference slots in any one object array; each
  contributes an edge even if every slot points to the same target.
- `C_X`: actual capacity, not length, of vector `X`.
- `H(N)`: address-map allocation, including buckets/control bytes and load-factor
  slack. Its internal Rust representation is not an on-disk contract.
- `T`: metadata, class layouts, roots/strings, parser bookkeeping and buffers.

For the current x86_64 Rust layout, planning estimates are 80 bytes per
`ObjectFact`, 40 per `EdgeFact`, 12 per private `MappedEdge`, 8 per `usize/u64`
and 4 per `u32`. No new `size_of` executable was run during this audit; the
existing mapped-edge unit test checks that it stays at most 12 bytes. Other Rust
layout estimates are not a stable ABI. Exact accounting should use
`size_of::<T>() * Vec::capacity()` from the tested build.

`Vec::push` capacity slack can be substantial: use actual capacity rather than
multiplying only logical counts. Reallocation can briefly hold old and new
allocations together. Freed buffers can also remain in allocator arenas; an
explicit `drop` reduces live allocations, not necessarily observed RSS at once.
The formulas do not include that allocator high-water effect or OS page cache.

## Live allocation phases

The following is for one snapshot; add pending snapshots as described below.
A vector created with `vec![0; count]` or `with_capacity(count)` normally has the
requested capacity on this target, but the capacity expression is authoritative.
Small constant headers, the 1 MiB writer buffer and cancellation bookkeeping are
omitted from the shorthand.

1. **Compact parser / facts ready:**
   `80*C_objects + 40*C_edges + T`.
   The parser grows object/edge vectors; it does not external-sort or spill them.
   Class-level raw metadata and finalized layouts can overlap during finishing.
2. **Write objects, histogram, dense scalar columns:**
   `80*C_objects + 40*C_edges + 16*N + T`.
   Objects are sorted in place. Their original vector is released before building
   the address map.
3. **Write/map raw edges:**
   `40*C_edges + 12*E + 16*N + H(N) + T`.
   Source caching only avoids repeated hash probes; it does not eliminate edge
   facts. Raw edges and the address map are freed before allocating raw CSR.
4. **Raw CSR fill/write:**
   approximately `48*N + 12*E + 8*(U+V) + 4*C_roots + T`.
   The three per-object pairs are scalar columns, offsets and fill cursors.
   Original edge order and dangling endpoints remain represented in the file.
5. **Strong CSR fill:**
   approximately `48*N + 12*E + 8*S + 4*C_roots + T`.
   Raw bodies/cursors have been freed; offsets are cleared and reused.
   Mapped endpoints and strong fill cursors are freed before LT analysis.
6. **Dominator analysis:** graph storage is
   `32*N + 8*S + 4*C_roots + T`, plus analyzer scratch below.

For exact cursor/offset accounting, replace each pair's `16*N` with
`8*(C_out + C_in)`; each offsets vector has length `N+1`.

For LT, let `L = reachable_objects + 2`, `C_vertex` be DFS vertex capacity,
`C_DFS` the stack capacity and `C_compression` the compression-stack capacity.
With current `usize` arrays, the LT phase additionally holds approximately:

```
16*N + 8*C_vertex + 16*C_DFS + 48*L + 8*C_compression + N
```

The final `N` is the root-membership byte vector. The emptied DFS stack still
retains its capacity until LT returns. DFS depth and union-find compression shape
matter, not just reference count. A capacity illustration with all objects
reachable and these three capacities near `N` gives about `97*N` scratch bytes;
this is not a universal bound. Dense result construction has its own overlap:
`number`, `vertex`, `idom`, retained sums, plus `8*N` optional u32 dominators,
`16*N` optional u64 retained sizes and `N` reachable bytes. The maximum of the
phases, not the sum of all phases, is the live-buffer peak.

## File size and disk headroom

For `K` snapshots and directory JSON size `J`, the exact section-size formula is:

```
F = D + sum_k(96*N_k + 32*E_k + 8*(U_k+V_k) + 16) + J + 128
```

When all endpoints are present, this simplifies to
`D + sum_k(96*N_k + 48*E_k + 16) + J + 128`.
`J` is limited to 256 MiB, checked after JSON serialization. Payload-heavy dumps
are not compressed: their entire original payload is retained in `D`.

The source and new container coexist, so native import alone needs approximately
`D + F` total occupied disk space. The same-directory `.partial` becomes the
published file via a hard link; publication does not copy `F` a second time.
Add download archives, MAT indexes/reports, retained candidates and other runs.
Fresh-index comparisons should reuse the same immutable source where possible;
copying a 10 GiB source into every run directory multiplies storage independently
of the indexing algorithms. MAT scratch/index requirements need separate checks.

## Illustrative 10 GiB cases

These are assumed counts, not counts inferred from a download's advertised size.

| Assumed composition | Counts | Structural memory illustration | Native file |
| --- | --- | --- | --- |
| Mostly primitive payload, modest object graph | `N=1m`, `E=3m`, all endpoints valid | Assuming capacities `C_objects=2^20`, `C_edges=2^22`, raw facts occupy 240 MiB. The object/scalar phase is about 255 MiB plus metadata/allocator overhead. This shape is plausible on this machine, but is not an RSS guarantee. | About 10.22 GiB plus directory |
| Many small objects and references | `N=50m`, `E=150m`, all endpoints valid | Facts' length-only storage is 9.31 GiB. Illustrative doubling capacities `2^26` / `2^28` require 15 GiB for facts alone, and about 15.75 GiB with scalar columns. Not feasible with current available memory. | About 21.18 GiB plus directory |
| Almost all bytes are non-null 8-byte reference slots | Aggregate `E≈D/8≈1.34b`, possibly few target objects because duplicates count | Raw EdgeFact lengths alone approach 50 GiB; illustrative edge capacity `2^31` is 80 GiB. Parser would fail before owned writer savings can help. | About 70 GiB before object/metadata overhead; source plus container about 80 GiB |

An array with `A` non-null slots adds approximately `A` raw references plus its
class reference. At minimum, those slots alone require `40*A` bytes of raw fact
length storage during parsing; allocation-capacity slack may make this larger.
Subsequent separate phases add `12*A` mapped bytes, up to `16*A` raw CSR body
bytes, or `8*A` strong graph neighbor bytes. These costs occur in different
phases and should not simply be summed. A single large `A_max` can dominate the
entire import even with very few distinct target objects. W3's last-source cache
reduces hash probes for such a run of edges, not their storage or graph traversal.

The reference-heavy example can consist of multiple arrays/heap segments. A single
array must still fit its framed HPROF heap record. A mostly-null object array is
very different: null slots are not emitted as reference facts, even though all
slots remain in the embedded source.

## Limits, guards and failure behavior

- Dense IDs reserve `u32::MAX` for unknown endpoints. Writer accepts fewer than
  `u32::MAX` objects per snapshot; this is checked **after** compact parsing has
  allocated its facts. It is not a practical memory budget.
- Raw edge counts, file offsets and CSR edge ordinals are u64. This avoids a u32
  edge-count ceiling but does not make billion-edge vectors fit in RAM.
- HPROF array lengths and record payload lengths originate as u32. Bounds and
  checked byte products prevent reading beyond the enclosing/source record.
  Non-null slot count can still be huge within a valid file. Maximum array degree
  affects both fact count and per-node adjacency, even when target objects repeat.
- Primitive/object array payloads are not copied into an in-memory payload vector.
  UTF8 metadata records are different: the current parser allocates the complete
  record's byte string to validate/decode it, so a very large symbol record adds
  a potentially large temporary allocation. Class layouts/metadata are not bounded
  by the per-object page limit.
- No memory-budget preflight, `try_reserve` allocation-error path, disk-space
  preflight, or external construction spill currently protects import. `Vec`
  allocation failure can abort, or the OS can kill the process under pressure;
  these do not necessarily become a typed `SnapshotError`.
- Disk write errors propagate as I/O failures. Normal errors/cancellation remove
  the temporary; process abort, SIGKILL or OOM kill do not run Drop cleanup and may
  leave a large `.partial`. The completion footer and atomic publication prevent
  an incomplete file from appearing as a completed snapshot.
- Writer directory-size failure is late, after facts/index work. Reading loads
  directory bytes and deserialized metadata concurrently; the 256 MiB JSON cap is
  not a 256 MiB process-memory cap. Object/edge/payload page cache itself is bounded
  to 512 KiB, but graph/analysis methods explicitly return full dense arrays.
- Parsing returns all snapshots before writing begins. Its fact peak is the sum
  over all snapshots. While writing snapshot `k`, not-yet-written snapshots' facts
  remain alive; completed directories/metadata also accumulate. Owned consumption
  only releases the current snapshot's facts as each phase completes.

## Current machine and comparison decision

At this audit's read-only check, WSL reported 15 GiB RAM, about 9.8 GiB available,
4.0/4.0 GiB swap occupied (only about 5.6 MiB free), and about 64 GiB free on
`/mnt/wsl-cache`. Availability is transient and shared with other tasks. Swap
should not be treated as spare capacity in this state.

A 10 GiB **payload-heavy, modest-N/E** sample is a reasonable comparison candidate
if the source, native output and MAT workspace fit together and memory is
monitored. A 10 GiB **object/reference-heavy** sample is not established as feasible
on this machine. Obtain or count `N/E`, snapshot count and array non-null density
before promising completion; input bytes alone cannot provide that assurance.
Resource-limit termination must be reported separately from a correctness or
performance comparison, and no huge run should silently rely on exhausted swap.

Relevant implementation: `heap-parser/src/compact.rs` and `reader.rs`,
`heap-snapshot/src/writer.rs`, `format.rs` and `reader.rs`, and
`heap-analyzer/src/dense.rs` plus the shared LT implementation in `lib.rs`.
