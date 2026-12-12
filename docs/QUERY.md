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
