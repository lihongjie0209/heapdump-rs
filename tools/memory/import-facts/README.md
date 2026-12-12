# Compact import facts — memory candidate

This candidate changes only heap-sized import facts. It does not change the public
reader `ObjectFact`/`EdgeFact` representation, query values, or RHEAP002 encoding.
There is no `repr(packed)`, unsafe access, new dependency, or whole-array expansion.
The writer reconstructs one public fact at a time at its existing encoding boundary.

`ImportObjectFact` stores the same seven u64 values plus presence bits for its two
optional u64 fields. `None`, `Some(0)` and `Some(u64::MAX)` remain distinct. All
addresses, offsets, lengths and shallow sizes retain their complete u64 domain.
Class updates change only the class-presence bit. Public fact serialization is
used for serde conversions, preserving the old external shape.

`ImportEdgeFact` stores both complete u64 addresses, a u32 ordinal, a private
site-kind and strength. Its private site-kind carries Reserved's u8 value directly;
all other variants have exhaustive conversions, with no unknown-tag fallback.
Actual HPROF array counts are u32, so array indices fit this representation.
Converting a general public `ReferenceSite::ArrayElement` greater than u32::MAX
returns `ImportFactError`; it never truncates the index. Public ReferenceSite and
reader edges still support their existing u64 array-ordinal interface.

## Contract changes

`CompactSnapshot.objects` is now `Vec<ImportObjectFact>` and `.edges` is
`Vec<ImportEdgeFact>`. Both expose `.to_fact()` for bounded item-wise consumers.
Object facts additionally expose `.class_address()`, `.set_class_address(...)`
and `.array_len()`. Import edges expose `.site()`; source, target and strength are
still scalar fields. Parser collection and resolution use these vectors directly.
Standalone lazy reads continue to take public ObjectFact, so tests/examples expand
only the individual object they read. Artificial CLI path-test construction uses
`.into()`/`.try_into()`; no CLI query or SnapshotFile reader implementation changed.

## Local verification

- `cargo test --workspace --all-targets --locked -j2`: 131 passed, one existing
  release address-map microbenchmark intentionally ignored by the normal suite.
- `cargo clippy --workspace --all-targets --locked -j2 -- -D warnings`: passed.
- workspace fmt check and source diff check: passed.
- Four new model tests cover all presence combinations, full-u64 values, every
  reference-site kind, both strengths, typed u32-ordinal overflow, exact public
  serde shape, and the compact ABI bound.
- Existing V2 golden, warning byte-equivalence, corrupt input, source-free field/
  array/reference/path/dominator, randomized graph and cross-process CLI tests pass.

All build artifacts are in `/mnt/wsl-cache/heapdump-rs/perf-memory`. Raw local test
output and Clippy output remain there as `tests.log` and `clippy2.log`. The initial
Clippy run found only an obsolete test `.clone()` on the newly Copy import type;
that expression was corrected, then all-target Clippy passed. Earlier compile
attempts were test/fixture API adaptations, not discarded performance samples.

## ABI evidence and limits

`layout.json` comes from compiling layout.rs against the candidate heap-model
rlib; the exact invocation/toolchain is in provenance.json. It confirms public
facts remain80/40 bytes and import facts are64/24 bytes on this target. For the
frozen H2 counts, capacity-estimate.json computes only vector LENGTH times type
size: about5.31GiB before and3.67GiB afterward, a difference of about1.64GiB.
It excludes spare capacity, metadata, allocator behavior and later graph arrays.
It is not measured RSS, a full import bound, a speedup claim, or a MAT comparison.

Root owns independent parse-stage and full-pipeline A/B measurements. No remote
connection, large dump download, new large database or performance measurement was
run by this agent. The narrower ordinal check affects only artificial public facts
outside the HPROF import domain; old snapshots and readers are unchanged. Extra
per-item conversion CPU cost and the actual peak phase still require independent
measurements before declaring this a full-pipeline memory improvement.
