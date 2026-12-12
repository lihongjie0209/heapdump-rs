# Independent query frontends (L-01)

`heap-query` exports `parse_oql(&str) -> Result<Query, QueryError>` and
`parse_sql(&str) -> Result<Query, QueryError>`. Both return the frozen logical IR
in `src/ir.rs`. The crate depends on serde, thiserror and Rust sqlparser; it has
no DuckDB, HPROF, Java, Python or Node dependency. A successful parse is not an
execution result. The native adapter binds snapshot/context separately; heap-query-exec interprets the IR without DuckDB.
There is no raw SQL escape hatch, AST string execution, or fallback parser.

```rust
use heap_query::{parse_oql, parse_sql};
let objects = parse_oql("SELECT s.@objectAddress FROM java.lang.String s WHERE s.@usedHeapSize > 24 LIMIT 10")?;
let histogram = parse_sql("SELECT class_name, count FROM histogram ORDER BY count DESC LIMIT 10")?;
# Ok::<(), heap_query::QueryError>(())
```

## Language support

| Construct | OQL | SQL |
| --- | --- | --- |
| SELECT / DISTINCT / `*` | Yes; expression projections, optional `AS name` | Yes; expression projections, aliases, qualified source wildcard |
| Source | Java class name (including `$` and `[]`), double-quoted class regex, optional INSTANCEOF | Exactly one of objects, classes, refs, roots, histogram, dominators; logical table names case insensitive |
| Explicit objects | `FROM OBJECTS 0x123, 0xffffffffffffffff` | Not a source form; filter objects by address column |
| Source aliases | Bare or AS; removed from property paths in IR | Bare or AS; removed; unresolved qualifiers rejected |
| Instance fields | `s.field`, `field`, or ordinary reference chains of 1–16 field segments after alias resolution | Logical table columns; no implicit join into instance fields |
| Heap attributes | `@objectAddress`, `@usedHeapSize`, `@retainedHeapSize`, `@class.name` (also MAT `@clazz.name`, normalized), with optional source alias | Quoted column identifiers accepted by SQL syntax; execution uses the store's documented table columns |
| Comparisons | `=`, `==`, `!=`, `<>`, `<`, `<=`, `>`, `>=`, regex LIKE / NOT LIKE | `=`, `!=`, `<>`, `<`, `<=`, `>`, `>=`, LIKE / NOT LIKE (no ESCAPE) |
| Boolean / NULL | AND, OR, NOT; `&&`, `||`, `!`; IS NULL / IS NOT NULL; TRUE/FALSE/NULL | AND, OR, NOT; IS NULL / IS NOT NULL; TRUE/FALSE/NULL |
| Membership / range predicates | MAT collection/subquery IN remains unsupported; no SQL list syntax substituted | IN/NOT IN value lists and BETWEEN/NOT BETWEEN; exact lowering preserves SQL UNKNOWN |
| Arithmetic / precedence | `+ - * / %`, unary +/-; parentheses; NOT below comparisons | Same IR operators; mature SQL parser precedence |
| Functions | count, sum, min, max, avg, toString, shallowSize, retainedSize | Same case-insensitive whitelist |
| Group/order/pagination | GROUP BY, ORDER BY ASC/DESC, LIMIT, OFFSET (tool extensions to MAT OQL) | GROUP BY, ORDER BY ASC/DESC, LIMIT, OFFSET |
| Literals | Exact decimal integer/decimal/exponent text; hex u64 normalized to decimal text; quoted strings | Exact integer/decimal/exponent text; standard single-quoted strings |
| Whitespace / comments | Unicode whitespace, `--`, `//`, `/* ... */` | sqlparser GenericDialect whitespace and comments |
| Strings | Single/double quotes; doubled delimiter; `\\`, `\'`, `\"`, `\n`, `\r`, `\t` escapes | SQL single quotes and doubled quote escaping; double quotes identify columns |
| Joins, multiple sources, CTE, nested SELECT, UNION/INTERSECT/EXCEPT | Unsupported | Unsupported |
| Object traversal | Ordinary reference chains through 16 fields; root metadata @class.name / @clazz.name | SQL columns only; no implicit object traversal |
| Array indexing / Java method invocation | Unsupported | Unsupported |
| MAT SELECT OBJECTS, AS RETAINED SET, eval, environment variables, collections, @objectId, decimal OBJECTS IDs, classof | Unsupported | Not supported |
| Mutation, DDL, external files, table functions | Unsupported | Unsupported (including SELECT INTO and locks) |
| HAVING, window functions, DISTINCT ON, aggregate DISTINCT/FILTER/ORDER BY, casts, CASE, parameters, NULLS FIRST/LAST | Unsupported | Unsupported |
| Java numeric suffixes | Decimal L/l through signed i64 (including negative minimum); F/f/D/d explicitly rejected pending typed floating IR | Not part of the mapped subset |
| Octal, character/unicode escape literals | Unsupported; do not assume Java literal compatibility | Not part of the mapped subset |

Function calls require exactly one argument. `count(*)` is supported; sum/min/max/avg
require a scalar. A bare source alias denotes the current object, represented by
`Expr::Wildcard` (also used as the argument in `toString(s)`). The
store must interpret wildcard in this function context as the source object.
`classof` is rejected by both frontends: MAT returns an IClass object, which the
current backend cannot represent faithfully. Use `@class.name` for an OQL class
name projection. `toString` requests actual persisted decoded
display data; it must never silently stringify an object ID as a substitute for a
Java object display. The store may return an explicit unsupported error or NULL
when decoded display is unavailable. Parsing a function does not promise that
all source/value types have an executable implementation.

OQL ordinary field paths contain 1–16 field segments after source alias resolution,
e.g. `o.child.owner.name` lowers to `Property(["child", "owner", "name"])`.
Each nonterminal must be an object-reference field. A zero reference propagates
NULL through the remaining path; a missing field on a live object, a nonzero
dangling reference, or a primitive intermediate field is an explicit execution
error. The final field preserves primitive/reference typing. Repeated field names
and finite cycles are allowed; the 16-segment input limit bounds traversal rather
than treating a cycle as an error. The store preserves first-ordinal hidden-field
selection and snapshot isolation.

Root metadata `@clazz.name` is accepted as a pure metadata alias and canonicalized
to `@class.name`; neither form requests a JVM class object. Nested metadata paths
such as `o.child.@clazz.name`, arbitrary class-object attributes, array indexing,
arbitrary methods, subqueries and classof remain rejected pending their own
contracts. SQL compound columns still do not enable implicit object traversal.

The frontend validates path shape and alias resolution; runtime field/reference
checks belong to the store. Parent integrated field-chain store commit 501658e as
b898e68; combined execution validation is pending its profiling CPU window. Parser
regressions alone do not prove execution behavior. Backends also validate column
names, field types, grouping rules and function/regex compatibility.

OQL class regex strings use double quotes; a literal regex backslash must be
escaped, e.g. `FROM "java\\.lang\\..*"`. Regex text is preserved for the store,
not compiled by the frontend. Ordinary OQL strings can use either quote style.
Keywords/functions are case insensitive; field names and source aliases preserve
case. Output aliases are retained; references to output aliases are not rewritten.

OQL `FROM OBJECTS` requires a `0x` hexadecimal address for every item. Decimal
OBJECTS numbers and `@objectId` are rejected as Unsupported: MAT uses those for
its dense internal object IDs, whereas persisted IDs here are original HPROF
addresses. `Source::Objects.ids` stores the accepted addresses as canonical decimal
u64 strings; this internal representation does not change OQL input semantics.
SQL table ID filters may still use exact decimal values up to and beyond u64 in
literal text. Decimal scalar literals retain their original spelling; pagination
and object source addresses must fit u64. Values never pass through f64.

The [official MAT WHERE syntax](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/reference/oqlsyntaxwhere.html)
uses regex LIKE/NOT LIKE and permits comparisons to null. OQL LIKE lowers to
`BinaryOp::RegexMatch`, with NOT LIKE wrapped in `UnaryOp::Not`; SQL LIKE remains
`BinaryOp::Like` with SQL wildcard semantics. OQL relational operations (including
LIKE) bind more tightly than equality. OQL `x = null` and `x != null` (also with
null on the left) lower to `Expr::IsNull` with the appropriate negation. SQL
`x = NULL` remains a binary equality so the backend preserves SQL UNKNOWN semantics.

The reviewed MAT `Operation.java` uses Java regex compilation and full-string
matching, with MAT pattern preprocessing. The frontend preserves the pattern and
marks the operator; it does not substitute SQL wildcards. The store must either
honor the applicable Java/MAT regex semantics or explicitly reject unsupported
patterns (for example constructs outside its regex engine), never approximate them.

## Diagnostics and resource bounds

`QueryError` exposes stable `kind`, `span: Range<usize>` and `message` fields.
Kinds are Syntax, Unsupported, InvalidLiteral and ResourceLimit. Spans are
half-open UTF-8 byte ranges in the original input; EOF is `len..len`. OQL lexical
and syntax errors point to the offending token; SQL lexical/syntax errors map the
upstream line/column to a character byte span. SQL AST validation and OQL
post-resolution semantic errors currently identify the entire query. Messages
name the rejected construct; callers should branch on kind, not upstream SQL
message wording. SQL parser wording can change with a dependency upgrade.

Both entry points cap input at 64 KiB and 512 non-whitespace tokens. SQL IN list
and BETWEEN lowering is limited to 4096 expression nodes per expanded expression
and per query, checked before cloning repeated operands. IN lists form balanced
OR trees. Expressions use only deterministic whitelisted operations: expansion
does not duplicate volatile functions or external effects. OQL expression
recursion and sqlparser recursion are capped at 64. The token cap also bounds
left-associative IR tree depth and recursive drop/serialization cost. This is an
intentional small-query boundary, not an unbounded general SQL service. Queries
with an unsupported valid AST node return Unsupported; malformed attempts at an
unsupported grammar can return Syntax. No input gets an executable partial IR.

## Upstream evidence and licensing

References were read as specifications/comparison material. No Java EPL/GPL code,
or Rust upstream implementation code, was copied into these frontends.

| Upstream | Exact reviewed revision / license | Inspected files and assessment |
| --- | --- | --- |
| [Eclipse MAT](https://github.com/eclipse-mat/mat) | `61b76295aecbb137dbdd4d635c5b3f8c43db8274`; Eclipse Public License 2.0 (`LICENSE`) | Reused existing ignored checkout at `/root/code/heapdump-rs-worktrees/backend-engine/references/mat`. `plugins/org.eclipse.mat.parser/src/org/eclipse/mat/parser/internal/oql/parser/OQLParser.jj`: SelectStatement/SelectList/SelectItem, FromClause/FromItem/ClassName/ObjectAddress/ObjectId, expression grammar; compiler `Operation.java` null equality and regex LIKE, and `Function.java` classof object semantics. MAT supports more forms than this implementation, notably retained sets, calls, decimal internal IDs, nested selects and unions. |
| [hprof-analyzer](https://github.com/parttimenerd/hprof-analyzer) ([docs.rs query module](https://docs.rs/hprof-analyzer/latest/hprof_analyzer/query/index.html)) | `5b6693e986043ce95b646e5974d8155be48702a6`; MIT (`Cargo.toml`, LICENSE) | Cloned independently to `/tmp/query-hprof-reference`; read `src/query/parse.rs`, `ast.rs`, `plan.rs`. Uses logos/chumsky/ariadne, supports a considerably broader MAT-like surface and tool extensions, with planning tied to scan/carry/graph stages. Its AST, diagnostic and execution contracts differ from the frozen independent IR. MIT permits reuse, but adoption would require substantial extraction/adaptation plus extra parser dependencies; no code/dependency adopted. docs.rs describes a partial supported query surface, not full MAT equivalence. |
| [sqlparser-rs](https://github.com/sqlparser-rs/sqlparser-rs) | crate 0.46.0; upstream git `a86c58b1c93960d50476713ff56e02bf94d41436` from `.cargo_vcs_info.json`; Apache-2.0 | Direct Rust dependency; GenericDialect AST parser with recursion guard. Every query, SELECT, source, expression, function and wildcard modifier field is explicitly accepted or rejected. No backend SQL is emitted. |

Reference reading is **not** a MAT execution differential test. No Java/MAT runtime
was run for L-01; no execution semantics or performance superiority is claimed.

## Validation and integration

Run `CARGO_TARGET_DIR=/root/code/heapdump-rs/target/query tools/query/check.sh`.
It copies this crate to a temporary standalone manifest, runs tests with two jobs,
clippy on all targets with warnings denied, and checks formatting of owned files.
This avoids editing the parent-owned workspace manifest/lockfile or frozen ir.rs.
The parent must regenerate Cargo.lock to include sqlparser 0.46.0 and log before
running workspace `--locked` checks. Temporary-manifest checks validate this crate,
not integration with the store or CLI.

Tests cover equivalent SQL/OQL scalar IR, precedence, exact >2^53 values and u64
edge addresses, patterns/arrays/heap attributes, Unicode/escaping/comments,
malformed input and spans, mutation/multi-statement/external-source rejection,
function arity, MAT regex/null/internal-ID/class-object compatibility regressions,
all six table sources, SQL IN/BETWEEN three-valued NULL truth tables, exact signed
Long boundaries, 1/16/17-segment ordinary chains, alias removal in every clause,
root @clazz.name normalization and nested metadata rejection,
nesting/size/expansion budgets, and 1,000 deterministic
mixed malformed inputs. OQL and SQL equivalence tests substitute the logical
source deliberately: OQL class sources and SQL table sources have different IR
source variants by contract.


## Performance-first compatibility review (static preparation only)

Review snapshot: root main `522018f352bbda505d13964ba866ed5d3f5207c1`;
query worktree `cli-query` HEAD `e7b789980cbea9fefe00da1b35097adee8909b9b`.
All five query-worktree commits are already patch-equivalent to commits on main.
Frontend/executor source and the preserved frozen IR match main; main additionally
contains the native execution status documentation. This review changes only
owned documentation and static cases, not implementation, shared IR, source API,
storage, root Cargo files or benchmark binaries.

The full 10GB benchmark and remote CPU/memory window are reserved for the parser
and root performance work. No SSH, Java/MAT execution, release build or heavy
integration was performed for this review. Existing performance evidence must
continue to identify its measured binary; these candidate compatibility cases
must not be retroactively counted as baseline capabilities or measurements.

### Implemented surface versus MAT equivalence

"Implemented" below describes the current native parsing/evaluation path. It does
not mean that every operand/type/policy combination has passed an actual MAT run.

| Capability | Actual current behavior | MAT compatibility boundary / differential gate |
| --- | --- | --- |
| Class name, INSTANCEOF, class regex sources | Frontend emits Class; native adapter selects classes and matching objects | Compare exact address multisets and class-loader/subclass selection. Native currently scans the object population for class selection; class indexing is root's performance work. |
| Hex OBJECTS sources | Original HPROF addresses normalized to exact u64 decimal strings internally | MAT address form is comparable; decimal MAT object IDs are a different namespace and remain rejected. |
| Direct fields / 1–16 ordinary field segments | Lazy native field access, typed final primitive/ref, zero-reference NULL propagation; invalid live hops error | Compare hidden inherited fields, finite cycles, missing fields and primitive intermediates. Do not infer unlimited traversal or nested metadata support. |
| Root @objectAddress / @usedHeapSize / @retainedHeapSize | Adapter-backed object metadata | Address identity is directly comparable. Heap-size/retained values require matching layout assumptions, reachability and reference policy before comparison. |
| Root @clazz.name / @class.name | Canonical class-name text | @clazz.name is the MAT-facing alias; this is metadata text, not an IClass/classof result. |
| Equality/comparison, AND/OR, parentheses, null literals | Typed native evaluation; OQL literal-null equality lowers to IsNull; SQL keeps UNKNOWN | Core finite exact numeric/text/ref cases are differential candidates. This is not a declaration of all Java type coercion, object equality or null coercion behavior. |
| OQL LIKE / NOT LIKE | RegexMatch is full-string matching; limited Java/MAT regex subset, explicit unsupported features | Compare actual identical query text. Current string lexer changes some backslash-containing patterns before the regex engine sees them; see semantic gaps below. |
| toString | Complete known-layout String decoding via adapter; unsupported/incomplete displays error | Comparable for complete known strings. This is not arbitrary application toString or all MAT name resolvers. |
| Decimal L/l literals | Exact signed i64 text including minimum value | Plain literal/direct comparisons are comparable; later arithmetic does not automatically preserve Java width/overflow rules. |
| SQL views, GROUP/ORDER/LIMIT/OFFSET, COUNT/SUM/MIN/MAX/AVG, SQL IN/BETWEEN | Native tool features, bounded memory/rows and relative result cursor | Do not label these as MAT OQL syntax compatibility. Reference aggregation can be derived from complete MAT rows, but different query forms are not equivalent timing workloads. |
| Exact BigInt/Decimal arithmetic | No integer rounding through f64; finite exact division, nonterminating decimal results Unsupported | This is useful native/SQL behavior, not general MAT Java primitive arithmetic equivalence. |
| IEEE field values | Scalar preserves Float32/Float64; exact/IEEE mixing and unresolved NaN policies error | No approximate cast. Full MAT Java promotion/rounding remains a typed-protocol dependency. |

### Feasible missing features and existing semantic gaps

| Item | Classification | Minimal dependency / action after root resumes compatibility |
| --- | --- | --- |
| `AS "Object address"` | Missing, existing IR sufficient | MAT grammar permits quoted SelectItem labels; Projection.alias already stores text. Parser change/tests only, currently paused. |
| Double-quoted backslash text and regex patterns | Existing accepted semantic gap, existing IR sufficient | Reviewed MAT STRING_LITERAL returns raw interior text with JAVA_UNICODE_ESCAPE=false; current lexer decodes escapes and rejects e.g. raw backslash-d. Define and test MAT raw-string behavior without silently translating query text differently. |
| Single-quoted Character | Existing accepted semantic gap, typed contract required | MAT emits Character; current parser treats quoted contents as String. Native single-quoted string syntax is a tool extension, not typed MAT compatibility. Distinct char/u16 representation and coercion rules need root agreement. |
| Unsuffixed decimal/Float/Double literals | Existing accepted semantic gap plus rejected suffix forms | Reviewed MAT parser chooses Float for floating tokens without D/d, Double for D/d; NumberOperation then promotes Float operands to double arithmetic. Native unsuffixed Decimal is exact and F/D is rejected. Typed bits/field widths plus actual MAT evaluation policy are required; merely applying Java-language f32 arithmetic is also incorrect. |
| int/long width, overflow and division | Existing numeric semantic gap | Native promotes exact integers and allows finite exact division; reviewed MAT uses int/long overflow for +,-,* but converts int/long division to double. Preserve field/literal widths and confirm the exact MAT runtime results before choosing a numeric policy. |
| MAT boolean truthiness | Feasible, currently rejected at execution for non-Boolean predicates | Reviewed booleanValue coerces numbers, strings and objects; native predicates accept Boolean/NULL only. OQL truthiness must be explicit without changing SQL three-valued logic. |
| MAT left-String + concatenation | Feasible, currently numeric-only Add execution rejects it | Reviewed Plus accepts left-String concatenation. Define OQL conversion and null behavior separately from SQL arithmetic; do not invoke arbitrary application methods. |
| Arrays: index/length/slice | Feasible, not implemented | Q2: expression-based Index/Access, typed elements and adapter payload access; freeze null/bounds/completeness/budget semantics first. No JVM is inherently needed. |
| classof / class-object traversal / nested metadata | Feasible, not implemented | Q3: identity-bearing class reference (loader-aware), existing ClassOf function plus access semantics; no class-name-string substitute. |
| Collection IN / SELECT OBJECTS / retained sets | Feasible, not implemented | Typed collection/object-set semantics, graph access and budgets. SQL IN value-list lowering is not a MAT array/list membership implementation. |
| Noncorrelated subquery source/results, set operations | Feasible, not implemented | Q4: query/set result shape, alias scope, snapshot binding, scalar cardinality and budget/cancellation; correlated queries need a separate scope contract. |
| Known snapshot-derived MAT helper methods / environment snapshot metadata | Feasible whitelist work | Evaluate each operation from persisted heap/model data; do not classify MAT wrapper/model methods as requiring the original application JVM. |
| Full Java regex grammar and flags | Feasible, not implemented | Match Java semantics or explicitly reject the feature; do not substitute regex-library defaults. String lexical fidelity precedes this comparison. |
| @objectId / decimal OBJECTS from a particular MAT session | Requires an external ID/address mapping | Native can define its own dense IDs, but HPROF addresses alone do not establish another MAT session's numbering. |
| Java-looking octal/character/unicode syntax and tool escape extensions | Needs source/runtime audit before implementation | Do not assume Java source-language syntax implies the same MAT token/compiler behavior. In particular the reviewed MAT grammar disables Java Unicode escape preprocessing. |

The existing IR is insufficient to preserve all MAT numeric types: both literal
widths and adapter field widths matter. A later Q5 contract must cover typed
f32/f64 bits, i32/i64/char distinctions and actual MAT promotion/overflow/truthiness separately
from SQL exact-decimal rules. An Index/Access protocol must precede array/class
syntax; a source/result scope protocol must precede subquery acceptance. These are
requirements for root's later RFC, **not frozen protocol definitions or permission
to change ir.rs/api.rs during the performance window**.

### JVM/external-state boundary

| Behavior | Decision |
| --- | --- |
| Fields, refs, arrays, static/class metadata, complete known String layouts, supported collection layouts, snapshot graph queries | Offline-data capabilities; feasible, with explicit implementation/testing contracts. They are not skipped merely because MAT happens to implement them in Java. |
| Invoking original application bytecode against live threads, sockets, clocks, services or state absent from the dump | Not generally recoverable from HPROF alone. Skip general execution rather than fabricate results. |
| Arbitrary application toString versus MAT model display/helper methods | Application execution is not generally recoverable; snapshot-defined display/helper behavior may be reimplemented selectively. Keep these categories separate. |
| Arbitrary host JVM reflection/eval/plugins or host environment identity | Outside the standalone read-only native runtime scope; do not present native host values as equivalent original runtime state. |
| Write SQL / external file functions / multi-statement execution | Product exclusion, not a technical impossibility. No compatibility expansion is authorized for these paths. |

### Priority differential cases and evidence

[Static MAT differential manifest](../tools/query/mat-differential-cases.json)
contains a proposed small controlled fixture, exact candidate query text, native
acceptance/gap expectations and typed normalization rules. The fixture has **not**
been generated here and the cases have **not** been executed against MAT/native.
Every expectation is source-audited or implementation-audited, not an observed
pass/fail. Dynamic hex-address placeholders require the shared dump's addresses,
never guessed MAT IDs.

P0 first compares class/address cardinality, INSTANCEOF, >2^53/i64-min direct Long
values, null refs, finite field chains, complete Strings and whole-string LIKE.
It also exposes current raw-backslash, Character, unsuffixed Float, primitive
overflow/division and truthiness mismatches without formatting/type erasure. P1 adds quoted labels,
metadata, address sources, String concatenation and later Q2/Q3/Q4/Q5 contract-dependent cases. Aggregates
use a separately labeled derived-reference case rather than claiming MAT COUNT
syntax. Do not run these cases on the reserved remote benchmark or mutate its
artifact/data during the active timing window.

## Compatibility backlog: reason and implementation path

User authorized continued implementation of feasible gaps, while skipping features
that require a running JVM or unavailable external state. Unsupported is an API
outcome, not a claim of technical impossibility. The parent owns shared IR and
store changes; this frontend worktree does not change that contract unilaterally.

| Capability | Classification | Implementation path / remaining boundary |
| --- | --- | --- |
| SQL IN/NOT IN value lists, BETWEEN/NOT BETWEEN | Implemented frontend lowering | Reuses Eq/Or/And/comparisons/Not; SQL NULL remains UNKNOWN; store must execute existing operators faithfully. |
| Decimal OQL Long L/l | Implemented frontend | Exact signed i64 values including -9223372036854775808L; no f64 conversion. |
| Ordinary object reference chains | Frontend implemented; store integrated, combined execution checks pending | 1–16 fields after alias resolution; object-reference intermediates, NULL propagation, explicit missing/dangling/primitive-intermediate errors, typed final values. |
| Array indexing/slicing/length | Feasible, unimplemented | Extend IR and persistent array access; enforce bounds and budgets. |
| MAT collection IN, SELECT OBJECTS, AS RETAINED SET | Feasible, unimplemented | Typed collection/object-set IR and graph execution; SQL value lists do not replace MAT collection semantics. |
| Subqueries, joins, CTE, set operations | Feasible, unimplemented | Extend relational IR and planner, with cancellation/resource limits. |
| HAVING, window functions, aggregate modifiers, CASE/casts | Feasible, unimplemented | Extend aggregate/scalar IR and define type/NULL behavior; casts must not silently lose precision. |
| classof / class object traversal | Feasible, unimplemented | Represent the actual class object and its properties; no class-name-string substitute. |
| @objectId and decimal OBJECTS | Requires a defined ID mapping | Can expose a documented stable internal ID model, but matching another MAT session's dense IDs requires its mapping/index. HPROF addresses alone do not establish those IDs. |
| Java Float/Double suffixes and arithmetic | Feasible, needs typed numeric semantics | Preserve f32/f64 rounding, promotion, NaN/infinity and arithmetic rules; stripping suffixes into exact Decimal would be incorrect. |
| Character/unicode escapes, additional literal syntax | Feasible, unimplemented | Add lexical/type rules and regressions against actual MAT behavior; character and string values may need distinct IR types. |
| Full Java/MAT regex | Feasible compatibility work | Implement supported Java patterns/preprocessing/full-string matching; unsupported engine features must be rejected. Frontend RegexMatch is already distinct from SQL Like. |
| Known collection helpers and pure snapshot-derived methods | Feasible whitelist work | Implement named offline operations against stored heap facts with typed results and budgets. |
| Arbitrary Java methods / arbitrary application toString | Not generally recoverable from HPROF alone | Dump does not supply a complete JVM execution environment, executable method code or external state. Skip general invocation; explicit decoded display helpers remain possible. |
| Host environment / external mutable state / arbitrary eval | Outside offline execution scope | Do not guess values or invoke arbitrary code to approximate MAT behavior. |
| Write SQL, DDL, file-reading table functions, multi-statement execution | Deliberately excluded product capability | Technically possible, but conflicts with the read-only query boundary. |

No MAT execution differential was added by these frontend changes. The tests prove
IR construction and lowering semantics for the tested subset, not full MAT runtime
compatibility. Shared extensions are coordinated and separately accepted by the
parent workspace; no dependency on a running JVM is introduced here.
# 原生执行器状态

2026-12-12：SQL/OQL 前端与冻结逻辑 IR 继续使用；执行改由纯 Rust `heap-query-exec` 和原生快照适配器完成，不生成 DuckDB SQL。支持来源 objects/classes/refs/roots/histogram/dominators，以及类和对象地址来源；字段链按需读取嵌入数据。CLI默认扫描预算5000万行、保留缓冲10万行/64MiB、输出8MiB；有序非DISTINCT结果采用有界top-K，只物化最终页。预算失败显式报错，不能当作完整结果。

数值比较/聚合保留精确整数与十进制；无限循环小数结果、exact与IEEE混合运算、NaN排序/分组等尚未冻结的语义显式Unsupported。类对象/classof、数组表达式、子查询和F/D字面量仍见后续协议计划。`toString`仅对已知布局且完整可解码的值有效；非法UTF16不会有损替换后用于比较。现有语法支持不代表MAT全部方法或SQL全部语义已实现。
