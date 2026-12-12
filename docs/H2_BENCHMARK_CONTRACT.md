# H2 heap benchmark: capture, functional gate and query contract

Status: H2 2.3.232 / 50k basic functional pilot passed; the exact 50k source
is frozen below. 250k and full-size analysis have not been run by this gate. This is a controlled mature database workload with generated data,
not a production incident dump. It does not equate relational row counts with
heap object counts. Functional verification precedes timing and full-size approval.

## Identity and relational oracle

Pin the H2 jar SHA-256
`8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3`,
JDK/version/arguments, generator SHA, seed, schema, secondary index SQL, row count,
capture phase and final HPROF bytes/SHA. Generator source inspected here is
`H2LargeLoad.java`, SHA `dc88cf43a7b55ca4555a39212f957128e8a02e6f8a9a293519f50bc0613b1718`;
regenerate this fingerprint if the source changes. The retained JDBC connection
keeps a committed in-memory `BENCH_ORDERS` table live; loader statements/batches
are closed before the SQL oracle and `dumpHeap(..., true)` capture.

For `R>=2` inserted rows, the authoritative JDBC aggregate must verify:

- `COUNT(*)=R`, ID range `0..R-1` and unique primary key.
- Null payload count `ceil(R/64)` (IDs divisible by 64).
- Non-null payload character sum `4096*(R-ceil(R/64))`.
- AMOUNT extrema are signed-long minimum/maximum; exact sum is `R*(R-1)/2-2`.
- CREATED_MILLIS values are `1700000000000+i`; the actual primary and secondary
  index definitions and capture phase match the recorded schema.

For 50k rows this means 782 null payloads, 201596928 payload characters and
amount sum 1249974998. For 250k: 3907, 1007996928 and 31249874998, respectively.
These are **SQL facts**, not expected counts of ValueBigint, ValueNull, rows,
strings, pages, indexes or arrays in the heap. H2 caches values, shares objects,
uses internal/index rows and may serialize or retain additional cached values.

## Source-checked heap fields

H2 pinned source establishes useful typed fields:

| Class | Field / role | Comparison rule |
| --- | --- | --- |
| `org.h2.value.ValueBigint` | private long `value`; 0..99 static cache and general value cache | Exact signed integer, never binary64 |
| `org.h2.value.ValueVarchar` | inherited `ValueStringBase.value`, a Java String reference | Resolve actual referenced String; no arbitrary Java toString |
| `org.h2.value.ValueVarchar` | inherited nullable `ValueStringBase.type` | Java reference-null predicate; expected heap count comes from MAT |
| `org.h2.result.DefaultRow` | `data`, a Value array; inherited SearchRow `key` long | Sample after pilot proves concrete retained row layout |
| `org.h2.value.ValueNull` | static `INSTANCE` singleton | SQL NULL is represented by this object, not a null Java reference |

Sources: [ValueBigint](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/value/ValueBigint.java),
[ValueStringBase](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/value/ValueStringBase.java),
[ValueVarchar](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/value/ValueVarchar.java),
[ValueNull](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/value/ValueNull.java),
[DefaultRow](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/result/DefaultRow.java),
[SearchRow](https://raw.githubusercontent.com/h2database/h2database/version-2.3.232/h2/src/main/org/h2/result/SearchRow.java).
Only field metadata/behavior is consulted; no upstream Java implementation is copied.

## Cross-tool mandatory gate

Use precisely the same HPROF SHA, frozen native executable and pinned MAT release.
Preserve raw outputs, command argv/environment, return code, elapsed/resource logs
and failures. MAT keeps unreachable objects for the object-query/histogram gate;
record any discard, pseudo-object or frame-as-object options. Disable concurrent
workloads; enforce host RAM/disk guards and per-command 300-second timeout. All
addresses are original HPROF addresses, normalized to unsigned decimal strings;
MAT dense object IDs are not comparable identifiers.

1. Fresh native import and fresh MAT parse/index, with separate new workspaces.
   Neither may reuse existing indexes under the label fresh. Verify input hash.
2. Exact per-class instance counts for ordinary `org.h2.*` application classes,
   retaining class-loader identity when names collide. Compare complete maps,
   not only one favorable class. Separately record JVM/global counts and any
   parser-added classes rather than assuming a global count policy equivalence.
3. Freeze the following native/MAT scalar query outputs as sorted multisets of
   `(raw address, exact value)`; do not discard duplicate objects sharing values:

   ```sql
   SELECT v.@objectAddress, v.value
   FROM org.h2.value.ValueBigint v
   WHERE v.value >= K AND v.value < K_PLUS_4
   ```

   Set `K=1700000000000+floor(R/2)` and `K_PLUS_4=K+4`, materialize long literals
   for each capture before running either tool. For 50k, K=1700000025000.
   This scans a genuine full H2 class with a typed field predicate and small
   projection. The pilot must establish a nonempty, bounded result covering the
   intended created-millis values; its **object multiplicities** are MAT-derived,
   never assumed equal to four SQL rows. No native-only LIMIT/ORDER extension is
   inserted into the portable MAT query. Native pagination must be exhausted
   without truncation; use a bounded output budget and fail on exceeded budget.
4. Signed-long extrema query over `ValueBigint.value`, using exact compatible
   signed-long literals; compare full address/value multisets. Record whether
   each value is present and do not assume exactly one instance of each.
5. Java-reference NULL query, separately from SQL NULL:
   `SELECT v.@objectAddress FROM org.h2.value.ValueVarchar v WHERE v.type = null`.
   Compare address sets, plus non-null complement/class count where affordable.
   An empty result is legitimate but is not evidence of positive NULL coverage;
   choose/freeze another source-checked nullable field if both pilots lack it.
6. Hide/move the source HPROF only for native reopen checks in a private location;
   restore it for MAT, whose indexes may need the original source. Re-run numeric,
   selected field/array/ref queries and require unchanged exact native results.

MAT aggregation syntax need not match the tool's extensions: compare ordinary
MAT OQL projections or API iteration with the equivalent complete native results.
A parser accepting a query is not a functional pass; execution and all pages count.

## Payload, row, references and graph checks

Select deterministic business row samples such as IDs 0, 1, 42, 63, 64, 65,
`floor(R/2)` and `R-1`; freeze actual heap addresses using MAT after inspecting
real retained H2 structures. Do not create a synthetic application Node array.
JDBC/sample generator values are the business oracle; the heap route/multiplicity
comes from MAT. Record row/array class and declared field names before comparison.

For selected row/value/String objects compare field name **and declaring class**,
primitive type/value, raw reference addresses and array length. For non-null
payload samples, reconstruct all 4096 ASCII characters/bytes and SHA-256 them.
Compare first, middle and tail pages as well as the full digest. The deterministic
payload starts with `p` followed by 16 hex digits of the business row ID, but a
matching prefix alone is not a full-content check. For SQL-null samples inspect
actual Value-array slots/ValueNull identity; Java zero references are distinct.

**MAT preview warning:** pinned MAT source revision
`61b76295aecbb137dbdd4d635c5b3f8c43db8274` routes OQL `toString(IObject)` through
its class-specific name resolver; the String resolver calls PrettyPrinter with
limit 1024. A 4096-character payload preview is therefore not a complete string
oracle. Use MAT `IPrimitiveArray` pages or an explicit full PrettyPrinter limit,
not normal OQL toString, for the complete SHA check. Native emits complete known
String layouts or an explicit unsupported/null result; do not normalize away
truncated suffixes. Short `customer-*` strings may be checked with toString.
A full String scan that decodes 4096 bytes natively but only 1024 in MAT is not an
equal-work query timing. If full-payload API work is deferred, mark it untested;
never infer full payload correctness from the basic numeric/class gate.

For selected object refs compare raw endpoints and field labels, including
hidden declaring-class names and array indices. Native retains parallel/weak/
dangling edges; MAT adjacency may deduplicate targets. Compare a documented
structural projection on both sides and independently check native multiplicity,
not silently normalize the raw edge-count result into a false exact match.

Paths/dominators need an explicitly matched root/edge policy. Native default
excludes Reference.referent-style weak edges and unreachable markers; MAT
keep-unreachable may add artificial rooting. Multiple shortest paths are valid:
verify edges/root and length under a matched graph rather than identical tie order.
Otherwise record incomparable, not pass/fail. Idom equality is meaningful only
under the same complete graph/root set. Shallow/retained **byte** equality is not
required while native uses an estimated layout; compressed-oop/header/alignment
flags and the difference must be reported. Do not reject or bless analysis by
mixing size models. Budget-limited/cancelled paths are explicitly incomplete.

## Timing and readiness

First run 50k functional pilot, then 250k only under root's window. Do not launch
the full approximately-10GB generation/import without approval and resource
checks. SQL oracle failure, ordinary H2 class-count mismatch, numeric projection
mismatch, truncated output, malformed-source behavior or unreported budget error
blocks readiness. Incomparable size/root policy and untested optional payload API
checks remain explicit limitations, not fabricated equivalence.

After functional pass, freeze executable/JAR/source/HPROF and query fingerprints.
Time fresh complete import plus matched report work separately from reopen/query
work; preserve startup, output rendering and scope differences. Repeated pairs
and uncertainty are required before claiming a speed ratio. A one-shot functional
pilot's command times are diagnostics, not a performance benchmark or a claim
that a larger dump will scale linearly. Full-size generation is not a public
production-dump provenance claim.

## Frozen 50k basic pilot result

The 242407538-byte source has SHA-256
`a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b`.
Native executable SHA-256 is
`5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`.
The ordinary H2 histogram maps agree exactly across 136 classes. Selected counts
are ValueBigint 100202, ValueVarchar 100186, ValueNull 1 and DefaultRow 50007.
Created-millis range projection has four exact address/value rows. Long extrema
have three objects (one MAX and two MIN), all exact. The nullable Java `type`
field yields 50968 addresses, exactly equal after exhausting native's 51 pages;
this is unrelated to the SQL count of 782 null payload rows. Numeric results
remain identical after moving the native source pathname.

These expectations apply only to this source SHA. Complete 4096-character
payload digests, selected array/ref content and cross-tool path/dominator policy
matching remain untested/incomparable at this stage. Evidence and harness failure
disclosures are in `tools/h2-validation/REPORT.md`. One functional pilot does not
establish a performance ratio or full-size scaling guarantee.
