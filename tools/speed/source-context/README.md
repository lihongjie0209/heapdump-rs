# Opaque object scan context: independent speed candidate

Parent approved this second independent item after the exact-integer comparison
candidate. It changes object-row construction, not literals, numeric evaluation,
class-index validation, field reading, graph/storage representation or file format.
No additional performance experiment was run here; parent owns the real unchanged
17GB snapshot query A/B after freezing the integrated candidate.

## Contract and implementation

`QueryRow::source_context: Option<u64>` is an adapter-defined opaque token whose
default is None. The generic executor only carries it with the row. It is not a
logical column, default wildcard entry, projection source or JSON output field.
Other adapters can use any u64 token, including high bits; the executor never
interprets the value. Ordered deferred projections retain the original token.

Native object rows now have an empty BTreeMap and encode their dense u32 ID in
the low32 bits and object-source-vs-SQL-table mode in bit32. Reserved high bits
are rejected by the native adapter. Metadata lookup validates dense ID/address
identity. Missing tokens still resolve the complete u64 object address; a new
reference-function target explicitly has no token, so a source token is never
mistakenly applied to another object. Table rows for roots/refs/histogram/classes
and dominators keep their original columns and None context. The refs ordinal
column remains internal exactly as before.

This removes the two internal String constructions and metadata BTreeMap inserts
from each native object row. It is a structural change, not a measured allocation
or wall-time claim. Actual interpreter/adapter gains require parent validation.
The generic row struct gains inline context storage; ordered retained-row memory
accounting explicitly includes `size_of::<QueryRow>()` in addition to existing
conservative collection/key/column charges. Streaming rows are still not retained.

## Verification actually executed

- All135 workspace tests pass,1 deliberately ignored address-map release micro.
- Full-workspace all-target Clippy -D warnings and owned Rust formatting pass.
- Existing integer diagnostic source receives only the required None initializer
  so it still builds; its old raw results, fingerprints and report are untouched.
  Its all-target Clippy also passes. No old result is reassigned to this candidate.
- Native tests cover the exact0/bit32/u32::MAX encoding, reserved-bit rejection,
  empty internal columns, full-u64 addresses and missing-token fallback contract.
- Generic tests use high-bit tokens to prove opaque propagation through ordered
  deferred wildcard materialization and that context never becomes a column.
- Retained-memory tests choose a budget sufficient except for the new context
  field, and use OFFSET to discard the buffered row before projection. This
  isolates retained-row accounting from the existing additional final-output
  charge; increasing only the context-size allowance permits completion.
- New real CLI tests remove source and compare OQL/SQL wildcard objects, permit
  a user alias literally named source_context, verify reference size-function
  fallback and preserve refs/roots/histogram public columns. Existing multiple
  fields/cycles/metadata/pagination/NULL/precision/cancellation tests still pass.

`evidence/workspace-tests.log` is the complete final workspace run. The initial
version of the new budget test did not account for the executor's independent
final projection charge; it was corrected to isolate the retained row, without
changing production budget enforcement to accommodate the test. No SSH, remote
command, native import, heap download, MAT, local timed micro or API feature was
added in this item. Snapshot/parser memory representation remains the branch's
baseline; root combines memory optimizations independently.
