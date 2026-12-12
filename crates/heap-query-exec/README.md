# Native query executor adapter contract

`execute(&impl QuerySource, &heap_query::Query, &QueryContext) -> Result<serde_json::Value, ExecutionError>`.
No DuckDB/Java dependency. Root owns the native adapter, this crate owns evaluation.

`QuerySource::scan(&Source) -> Result<RowStream<'_>, ExecutionError>` streams
`Result<QueryRow, ExecutionError>`; `QueryRow` contains a cheap BTreeMap of logical
columns plus optional u64 object_address and source_context. The latter is an
adapter-defined opaque token: the interpreter only carries it with the row, never
treats it as a logical column or serializes it. Its default is None. An adapter
may therefore keep scan identity out of the allocated column map. `property(&row, &[String])` lazily resolves
root metadata / 1..16 ordinary fields. `wildcard(&row)` defaults to columns.
`to_string(&row, Option<&Scalar>)` must return complete decoded display or error;
None means current source object. Explicit NULL propagates before adapter dispatch.

Scalar: Null, Boolean(bool), Signed(i64), Unsigned(u64), Integer(BigInt),
Decimal(exact String), Text(String), Float32(f32), Float64(f64), Reference(u64).
Zero Reference is SQL NULL. Integer values never convert through f64. Mixed float
and exact arithmetic is rejected rather than rounded implicitly.

Context: limit (page size, default50), cursor (relative position in Query LIMIT
window, default0), max_scanned_rows, max_buffered_rows, max_memory_bytes,
max_output_bytes, optional Arc<AtomicBool> cancellation. Snapshot/reference policy
is bound in the adapter. LIMIT/OFFSET on Query defines the total window. Pagination
must not escape it. Adapter scan order must be deterministic.

Output: `{items:[{column:value}], next_cursor: decimal-string-or-null,
next_offset: same-as-next_cursor, truncated:bool, scanned_rows:decimal-string}`. Integer/decimal/reference values are
JSON strings; bool/null/text retain JSON types. Nonfinite typed float representation
is explicit. Budget exhaustion is an error, never an incomplete successful query.
Names of scalar projections: explicit alias, property path joined by '.', or
`column_N` (1 based). Duplicate output names are rejected to avoid silently losing
columns. SELECT * returns adapter wildcard fields.

## Execution and memory behavior

- Ordinary filters use SQL three-valued logic; only TRUE retains a row. AND/OR
  short-circuit and preserve UNKNOWN. OQL's frontend NULL comparison lowering is
  respected; native execution does not reinterpret SQL `= NULL` as IS NULL.
- COUNT/SUM/AVG/MIN/MAX consume the iterator incrementally. Global aggregation
  keeps only its accumulator set, even if millions of input rows are visited.
  GROUP BY keeps one key/accumulator set per group, bounded by row and retained
  memory budgets; it never keeps all member rows. Nested aggregates and ungrouped
  projected properties are errors.
- ORDER BY retains at most `Query.offset + context.cursor + page_size + probe`
  entries in a bounded top-K heap (probe is at most one row). K beyond configured
  memory/row budgets errors. OFFSET can therefore increase required memory;
  unbounded full sorting is not attempted. Scan order is the stable tie breaker.
- Sorted non-DISTINCT rows retain only lightweight QueryRows plus sort keys.
  Projection, including wildcard/instance fields, is evaluated only for the final
  output page; the 1,000-row / 3-row-window regression calls wildcard exactly 3
  times. Unsorted non-DISTINCT offset rows do not materialize projection fields.
- DISTINCT uses bounded canonical exact numeric keys. A DISTINCT query ordered
  by a hidden nonprojected expression is explicitly unsupported. Group/distinct
  keys retain typed exact-versus-IEEE distinctions; no implicit exact/float cast.
- ASC **and DESC default to NULLS LAST**, matching the existing DuckDB contract.
  Order aliases and positive projection ordinals are supported; wildcard ordinal
  ordering requires a schema-column-order contract and is explicitly unsupported.
- `max_scanned_rows` counts yielded source rows, not adapter-internal visited
  indexes. Default 1m is a library guard; root CLI can explicitly set 50m for large
  snapshots/refs. Adapters should also honor cancellation during long internal
  filtering before yielding a row. The engine checks cancellation between rows,
  expression evaluations, aggregate results and serialization of output rows.
- Retained ordered rows include `size_of::<QueryRow>()`, covering the opaque
  context field even when None. Retained memory is conservatively accounted (collection/node overhead and
  payloads); it is not an OS allocator/RSS hard limit. One source row and temporary
  expressions are evaluated at a time. Adapters remain responsible for bounded
  individual row/value construction. Each compiled pattern reserves 2 MiB of
  accounted memory covering 1 MiB NFA + 1 MiB DFA limits. Output has an additional
  serialized byte budget. Budget exhaustion returns ExecutionErrorKind::Budget,
  never a successful approximate/truncated aggregate.

## Numeric and regex limits (explicit, no approximate fallback)

Signed/unsigned/reference comparisons use BigInt/BigRational, including values
above 2^53 and full u64 boundaries. Zero references compare as NULL. Exact integer
arithmetic can promote beyond i64/u64 to BigInt; decimal arithmetic is rational and
returns finite exact decimal text. Reference arithmetic is rejected. Exact division
and AVG that require an infinite decimal (e.g. 1/3 or AVG(1,2,2)) return Unsupported
until a precision/rounding protocol is agreed; finite results such as 1/8 and 1.5
are exact. Numeric literal text/scale is bounded at 4096, with a conservative
intermediate BigInt bit bound. Decimal is validated when evaluated/serialized.

Float32/Float64 values keep their widths internally. Same-width arithmetic follows
IEEE operations; mixed Float32/Float64 promotes Float32 losslessly. Mixing exact
integers/decimals with IEEE operands is Unsupported, not a cast through f64.
NaN follows IEEE equality/relational comparisons but grouping, DISTINCT, ORDER BY
and MIN/MAX over NaN are Unsupported pending an explicit policy. IEEE AVG rejects
counts outside the exact representation range of its denominator. Finite floats
are JSON numbers; NaN/infinities are explicit `{type:"float32"|"float64",value:...}`
objects. Integers/decimals/references remain JSON strings, never JSON numbers.

SQL LIKE is a whole-string wildcard match: % is any sequence and _ one Unicode
scalar, including line breaks. RegexMatch uses explicit whole-string anchors;
Java default ASCII predefined classes and Java default dot line terminators are
preserved for the supported subset. MAT smartFix(false) array-name [] and interior
$ literal behavior is supported. No automatic surrounding .* is added. Lookaround,
backreferences, inline flags/special groups, class intersections/nesting, possessive
quantifiers and unsupported Java escapes are rejected. It does not silently use
Rust Unicode shorthand semantics for Java's default ASCII classes. Pattern text is
bounded and compiled patterns are cached per execution. Source class selection and
class-regex semantics remain adapter-owned.

The MAT syntax/specification reference and exact EPL-2.0 upstream revision are
recorded in ../../docs/QUERY.md. Only behavior was consulted; no Java source was
copied and no JVM is required. regex/num-bigint/num-rational are Rust dependencies.
No MAT execution differential or performance superiority is claimed by these tests.

## Validation

Run `CARGO_TARGET_DIR=/root/code/heapdump-rs/target/query ./check.sh` in this crate.
The script builds a temporary two-crate workspace to avoid changing parent-owned
Cargo files/lock or pulling DuckDB into checks. It runs only this crate's tests and
all-target clippy with two jobs, then rustfmt. Root owns final workspace membership,
lock integration and native-adapter/CLI regression execution.

13 interpreter regressions currently cover exact address/numeric boundaries,
SQL/OQL shared execution, three-valued NULL/membership logic, regex/full-match/LIKE
separation, relative total-window pagination, streaming aggregates with a one-row
buffer limit, grouped/distinct ordered output, bounded top-K and lazy wildcard,
NULLS LAST in both directions, delegated field chains, incomplete display rejection,
scan/memory/output/group/row budgets, cancellation and unsupported numeric policies.

Numeric literals are converted lazily and retained only inside one execution.
Integer and Decimal caches use separate original-text keys and preserve exact
values/types. Entries, text and scalar storage are conservatively charged to
max_memory_bytes; a small budget may reject earlier due to this retained state.
Untaken short-circuit branches are not parsed; cancellation remains checked.
This is not general constant folding or cross-query/object-field caching.
