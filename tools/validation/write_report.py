#!/usr/bin/env python3
"""Render measured tables from immutable baseline evidence; no workloads."""
import json,hashlib
from pathlib import Path
R=Path(__file__).resolve().parents[2]; E=R/'tools/validation/evidence'
load=lambda name:json.loads((E/name).read_text())
S={label:load(f'{label}-summary.json') for label in ['small','medium','large']}
Q=load('query-performance.json');raised=load('raised-path-summary.json')['summary']
functional=load('functional.json');extra=load('extra-checks.json')
report='''# Independent CLI V1 comparison with Eclipse MAT

2026-12-12. **Baseline performance superiority is not established; the OQL compatibility gate fails.** Rust offers much lower new-process histogram/object-query latency and a portable self-contained database. On the medium/large graphs it imports slower, uses more peak memory, and consumes substantially more disk than MAT's source plus indexes. Large successful root-path lookup is also slower; its default budget does not complete. These are independent measurements, not the parent's earlier exploratory results.

## Frozen scope and provenance

- Source checkout: `e2f079e4f7c0144ea134013d92fa9462718c7d46` (`main` baseline; validation branch `cli-validation`). Product code was not edited. The reported binary was supplied as this baseline's release artifact; its source mapping was not independently proven by a reproducible release rebuild. Workspace tests were independently compiled from the checked-out revision.
- Tested executable: `/root/code/heapdump-rs/target/static/release/heapdump`; SHA-256 **`ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`**, independently checked before and after measurements. Later fixes/profiling binaries are outside this report.
- MAT official Linux standalone **1.17.0.20260601**; API plugin `org.eclipse.mat.api_1.17.0.202606011933.jar`. Distribution archive SHA-256 independently recomputed: **`e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`**. [Official archive](https://download.eclipse.org/mat/1.17.0/rcp/MemoryAnalyzer-1.17.0.20260601-linux.gtk.x86_64.zip). Installed at `/root/code/heapdump-rs-worktrees/cli-analyzer/references/mat-1.17.0/mat`. Archive hash pins the actual reference distribution; a separate reviewed MAT source SHA is not substituted for that distribution's identity.
- Authority read: [CLI](CLI.md), [query support](QUERY.md), [parser support](PARSER_SUPPORT.md), [storage](STORAGE.md), [MAT baseline](MAT_BASELINE.md), `AGENTS.md`, and all scripts/tests in `tools/benchmark`. This work adds independent black-box cases and reuses the inspected development timer/report parser as instrumentation.
- [Machine/binary evidence](../tools/validation/evidence/identity.json), [small environment](../tools/validation/evidence/small-environment.json), [medium environment](../tools/validation/evidence/medium-environment.json), [large environment](../tools/validation/evidence/large-environment.json). Original generators/drivers and compact command/output logs are committed; large HPROFs/DBs remain in `/tmp/heap-independent-validation-20261212` on this host.

## Protocol and equivalence limits

Linux WSL2, 18 logical CPUs, about 15.5 GiB RAM, Temurin JDK 21.0.11. All timed workloads ran sequentially with inherited affinity to **allowed CPUs 0 and 1**; Rust DB connections set `threads=2` and `memory_limit=1GB`; MAT used `-XX:ActiveProcessorCount=2 -Xmx2g`. Java generation also used `-Xmx2g`. The 1 GB Rust setting governs DuckDB, not the entire Rust parser/graph process; measured RSS can exceed it. Parent was asked to avoid heavy builds during timing. This is a shared WSL host, not a dedicated benchmark machine; unrelated host activity and cache effects remain uncontrolled.

First-run MAT copied each identical HPROF into a fresh directory without indexes and used a private `-data` workspace. Logs prove dominator calculation; subsequent new processes explicitly reopen parsed indexes. Rust imported once into a new self-contained DB, including its default strong-policy analysis. Input generation/copy is excluded from timing. First-run results are **fresh-index, warm/unspecified OS cache**, not cold-cache results: OS page cache was never dropped, and generation/copies warm it. First-run values have one sample each; no import p95 or variance claim is possible.

Each query has **five new-process samples**, with stored indexes/DB and warm/unspecified OS cache. Time includes process startup, DB/index open, query, output and process exit. Tables use external observed wall seconds (GNU time values also stored); Python process-wait polling adds small quantization/observation overhead, particularly visible in ~0.064 s Rust commands. This overstates very short commands and prevents precise engine-microsecond claims. p95 is nearest-rank: for five samples it is simply the maximum, **not a stable production tail estimate**. Memory is GNU time peak RSS; query RSS tables use maximum across five samples.

MAT retains unreachable objects via `-keep_unreachable_objects`; both tools' application instance counts can therefore be compared. Their synthetic roots/reference exclusions and retained-size policies differ. Rust shallow bytes assume 12-byte headers, 4-byte references and 8-byte alignment; physical shallow/retained equality is not asserted. MAT also processes threads and its full dominator/retained pipeline; Rust stores primitive payload/structured fields and computes its own graph policy. Neither first-import timing nor path timing is an equal-algorithm comparison. MAT TXT report rendering and Rust JSON differ. This is a CLI end-to-end workflow comparison, not an in-process MAT UI or query-engine benchmark.

Histogram scope is the application prefix (`DumpFixture.*`/`ScaleFixture.*`, Rust search prefix), not a full arbitrary heap inspection. Object lookup uses the **same original address** of the Node with `number=Long.MAX_VALUE`: Rust `object --id`, MAT `list_objects 0x...`. MAT's command returns an object-list row with shallow/retained bytes, whereas Rust returns structured metadata and fields; this is a representative lookup, not identical serialization. Path uses that address: Rust shortest path versus MAT `path2gc -numberOfPaths 1` (with its default exclusions). MAT output may share a tree representation. Exact root/edge equality is only descriptive, not an acceptance condition.

## Real JVM inputs and correctness scope

Small reuses the supplied real HotSpot fixture, with three Nodes, a weak reference, a cycle, Unicode string and all eight primitive array kinds. Medium/large are **new original real JVM dumps**, not hand-encoded performance files: [ScaleFixture.java](../tools/validation/ScaleFixture.java) creates 200,000 / 1,000,000 Nodes, a strongly rooted Node array, a full ring, shared edges to 17 nodes, one long-array payload per 64 Nodes, and separate primitive arrays. Node fields are `number`, `next`, `shared`, `payload`; large fan-in stresses reverse path search. These deliberately regular generated heaps are not representative production application traces.

| Input | HPROF bytes | Node instances in Rust / MAT | SHA-256 |
| --- | ---: | ---: | --- |
'''
for label in S:
 env=load(f'{label}-environment.json');count={'small':3,'medium':200000,'large':1000000}[label]
 report+=f"| {label} | {env['dump_bytes']:,} | {count:,} / {count:,} | `{env['dump_sha256']}` |\n"
report+='''
The selected nonzero application-class histogram maps match exactly for all three inputs. This is **not a claim of exact whole-heap class-object accounting**. Small's three declared fields and values/references were read in both tools. Scale samples' four named fields exist in both and Rust returns exactly four; MAT projections for all four at the same address agree with the generator's values/reference addresses. Rust OQL count and NULL-payload aggregates match known 200,000/1,000,000 counts and 196,875/984,375 NULL payloads. We did not compare every field of every million objects. [Scale checks](../tools/validation/evidence/extra-checks.json), [MAT medium fields](../tools/validation/evidence/medium-mat-four-fields-report-0.txt), [MAT large fields](../tools/validation/evidence/large-mat-four-fields-report-0.txt), [small MAT fields](../tools/validation/evidence/mat-semantic-fields-report-0.txt).

## First import / full default analysis and disk

| Input | Rust wall s | MAT wall s | Rust / MAT time | Rust peak MiB | MAT peak MiB | Rust DB MiB | MAT source + indexes MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
'''
for label,d in S.items():
 r=d['rust_import'];m=d['mat_first'];report+=f"| {label} | {r['observed_wall_seconds']:.3f} | {m['observed_wall_seconds']:.3f} | {r['observed_wall_seconds']/m['observed_wall_seconds']:.2f}× | {r['peak_rss_kib']/1024:.1f} | {m['peak_rss_kib']/1024:.1f} | {d['rust_database_bytes']/2**20:.2f} | {d['mat_source_plus_index_bytes']/2**20:.2f} |\n"
report+='''
MiB = 1,048,576 bytes. Rust disk includes its entire closed self-contained DB, not a payload-free index; source is no longer required. MAT includes **HPROF + all `.index` and `.threads` files**, not just indexes; query reports/ZIP/Eclipse workspace and installed binaries are excluded on both sides. Rust catalog is discovery metadata and is also excluded. No `-discard` policy was used. DB sidecars are not part of the closed deliverable. This accounting favors neither a source-dependent index alone nor a retained extra Rust source copy.

Rust's small first import is faster and lower-RSS; medium/large reverse this. Large Rust uses **3.47× time, 3.50× RSS and 4.49× disk** versus MAT's full source+index footprint. Medium disk is 4.40× and small disk 2.87×. Self-contained payload preservation is useful but does not excuse omitting the storage disadvantage. These measurements do not isolate stage causes: the documented in-memory graph and extra structured payload storage are plausible contributors, **not profiling proof**. Independent stage profiling is separate work; do not attribute all cost to DuckDB or the analyzer from these totals.

Raw summaries: [small](../tools/validation/evidence/small-summary.json), [medium](../tools/validation/evidence/medium-summary.json), [large](../tools/validation/evidence/large-summary.json). Each includes exact commands, GNU time, individual query samples and disk byte totals. First-run logs contain `Calculating Dominator Tree`; reopen logs contain `Reopening parsed heap dump`.

## New-process histogram, lookup and root path

Each cell is **median / sample p95 seconds**; five samples per tool/operation/input.

| Input | Operation | Rust | MAT | Result qualification |
| --- | --- | ---: | ---: | --- |
'''
fmt=lambda x:f"{x['wall_p50_seconds']:.3f} / {x['wall_p95_seconds']:.3f}"
for label,d in S.items():
 report+=f"| {label} | filtered histogram | {fmt(d['rust_histogram'])} | {fmt(d['mat_reopen'])} | selected instance counts equal |\n"
 for kind in ['object','path']:
  q=Q[label][kind];qual='same original address; output extent differs' if kind=='object' else ('**all 5 Rust runs incomplete: exit 3, visit_limit**' if label=='large' else 'both return paths; root policy differs')
  report+=f"| {label} | {kind} | {fmt(q['rust']['summary'])} | {fmt(q['mat']['summary'])} | {qual} |\n"
report+=f"| large | path, Rust max-visited=2,000,000 | {fmt(raised)} | {fmt(Q['large']['path']['mat']['summary'])} | both successful; Rust is slower |\n"
report+='''
Rust's fast histogram/object commands are a real advantage for repeated shell use, but much of the MAT end-to-end cost is JVM/Eclipse startup and report handling. This does not establish a proportionate advantage over queries inside an already-running MAT application.

Large default Rust path visits 100,000 nodes and returns **no path**, with explicit `QUERY_TRUNCATED`, `status=visit_limit`, `truncated=true`, exit 3. Its 1.84 s median must not be counted as faster successful analysis. Raising `--max-visited` to 2,000,000 succeeds in 2.69 s median, slower than MAT's 2.44 s. The target has extreme incoming shared fan-in despite a short rooted path. Small MAT path includes an `Unreachable` synthetic-root branch while Rust reaches a real `sticky_class`; large both expose the application root array and LauncherHelper path. These are evidence for the root-policy caveat, not a retained-correctness verdict.

| Input | Histogram Rust / MAT peak MiB | Object Rust / MAT peak MiB | Default path Rust / MAT peak MiB |
| --- | ---: | ---: | ---: |
'''
for label,d in S.items():
 report+=f"| {label} | {d['rust_histogram']['peak_rss_max_kib']/1024:.1f} / {d['mat_reopen']['peak_rss_max_kib']/1024:.1f} | {Q[label]['object']['rust']['summary']['peak_rss_max_kib']/1024:.1f} / {Q[label]['object']['mat']['summary']['peak_rss_max_kib']/1024:.1f} | {Q[label]['path']['rust']['summary']['peak_rss_max_kib']/1024:.1f} / {Q[label]['path']['mat']['summary']['peak_rss_max_kib']/1024:.1f} |\n"
report+=f"\nLarge successful raised-budget Rust path maximum RSS: {raised['peak_rss_max_kib']/1024:.1f} MiB. Default large Rust path RSS above belongs to an incomplete search. [All object/path commands and samples](../tools/validation/evidence/query-performance.json), [raised-budget samples](../tools/validation/evidence/raised-path-summary.json), [large MAT path](../tools/validation/evidence/large-mat-path-0-report-0.txt), [large Rust default failure](../tools/validation/evidence/large-rust-path-0.stdout.log), [large Rust successful path](../tools/validation/evidence/large-rust-path-raised-0.stdout.log).\n"
report+='''
## Independent functional and safety matrix

| Area | Result and exact scope |
| --- | --- |
| import/list/reuse/info | PASS: real input imported, listed, metadata read; same-content second import reports `reused=true`. Conflicting explicit reuse options fail rather than silently ignore them (supplementary fault harness). |
| fields/arrays/refs | PASS: small Node fields, incoming/outgoing edges; exact signed long min/max payload page after source removal. Fixture includes other primitive kinds; independent assertions do not exhaustively validate every special float/NaN encoding (workspace tests add coverage). |
| path/dominators/report/roots/threads | PASS on small real input. Depth budget zero returns explicit depth_limit/exit 3. Large default path is incomplete; raised-budget path succeeds. No exact whole-heap retained-size equality claim. |
| self-contained direct DB | PASS: independently copied source is deleted; new processes read object, fields, refs, arrays, path by DB path. Catalog is discovery, not mandatory data. Source still retained in the separate MAT benchmark copy. |
| register/remove | PASS: unregister leaves DB; register works after source deletion; explicit delete removes only registered DB and preserves original source. Supplementary corrupt-catalog direct DB open succeeds. |
| SQL exact/NULL | PASS: `9007199254740993` literal remains exact; SQL `id = NULL` yields no rows; SQL mutation/multi-statement rejected. Supplementary object ID above 2^53 remains exact. This is a bounded language subset, not general SQL compliance. |
| OQL exact/NULL | PASS: long extrema filter/projection exact; `payload = null` returns Node 17; scale NULL aggregates exact. MAT independently agrees on long max and NULL query. MAT requires `L` suffix in the tested long predicate; Rust does not accept Java suffixes. |
| OQL regex | **FAIL: full-string LIKE behavior differs from MAT**, detailed below. Regex matching all of `DumpFixture.*` passes; Java lookaround is explicitly rejected. Not full Java regex compatibility. |
| malformed/truncated force | PASS: invalid header and a real HPROF truncated by 100 bytes fail; existing DB hash is unchanged under `--force`. |
| multiple snapshots | PASS: real file's heap records appended as a second snapshot; import succeeds; both snapshot 0/1 return Node count 3; snapshot 2 rejected. This manipulated functional file is excluded from performance samples. |
| SIGINT / publication faults | PASS: cancel during hashing of a 512 MiB sparse input exits 130 and old DB hash is unchanged. Supplementary LD_PRELOAD rename faults preserve old DB/catalog on publication failure and failed unregister. Independent black-box cancellation does not cover every parser/store stage or SIGKILL/power loss. |
| runtime independence | PASS: actual small import (forced rebuild in the final evidence) and summary succeed with `PATH=/nonexistent`, invalid JAVA_HOME and empty LD_LIBRARY_PATH. `ldd` lists libc, libm, libgcc_s and Linux loader only: no libduckdb.so, libstdc++.so, Java, Python or Node dependency. This is a standalone **Linux binary**, not a fully static libc or cross-platform portability proof. |
| workspace/fault suites | Independently rebuilt baseline: **74 workspace tests pass**, 3 benchmark harness tests pass, **9 existing CLI fault review checks pass**. These supplement rather than replace the black-box MAT differential. |

'''
report+=f"Independent functional matrix: {sum(c['pass_'] for c in functional['checks'])}/{len(functional['checks'])} pass, one preserved regex failure. Additional scale/runtime/deletion/depth checks: {sum(c['pass_'] for c in extra)}/{len(extra)} pass. [Functional commands/results](../tools/validation/evidence/functional.json), [additional checks](../tools/validation/evidence/extra-checks.json), [workspace stdout](../tools/validation/evidence/workspace-tests.stdout.log), [workspace build/test stderr](../tools/validation/evidence/workspace-tests.stderr.log), [fault results](../tools/validation/evidence/fault-review.stdout.log), [runtime import](../tools/validation/evidence/no-runtime-import.time.json).\n"
report+='''
## Confirmed compatibility defect and limitations

**Critical: OQL LIKE matches substrings in this frozen Rust release.** On the same small input:

```text
Rust: SELECT n.number FROM DumpFixture$Node n WHERE n.@class.name LIKE 'Node'
      -> 9223372036854775807, -9223372036854775808, 17
MAT:  SELECT n.number FROM DumpFixture$Node n WHERE n.@clazz.name LIKE "Node"
      -> no result
```

The tools spell the class pseudo-property differently, so each query uses its supported class-name attribute. Both filter the same class-name values. Rust's result violates the documented MAT-style full-string match requirement. MAT's `DumpFixture.*` positive control returns all three, and exact long/NULL predicates are also exercised, avoiding reliance on only an empty result. Inspection shows baseline store `BinaryOp::RegexMatch` compiled as `~`, while class-source regex separately uses `regexp_full_match`; the observed behavior is consistent with a backend operator mismatch. [MAT negative result](../tools/validation/evidence/mat-semantic-regex_substring-report-0.txt), [MAT positive result](../tools/validation/evidence/mat-semantic-regex_full-report-0.txt), [full Rust result and failed assertion](../tools/validation/evidence/functional.json). Root was notified; subsequent fixes are deliberately excluded here.

A separate usability issue: `SELECT n.number` without an alias produces JSON keys containing a full generated SQL subquery. Numeric values are exact, but consumers should not need internal SQL-shaped column names; use `AS number` as a workaround. It is visible in the same functional evidence.

MAT has a substantially broader diagnostic/query surface, including Java method calls, retained sets, richer traversal/subqueries and collections tooling; the frozen Rust [support matrix](QUERY.md) explicitly rejects many such operations. This report has not benchmarked MAT collection inspections, leak suspects, retained sets, general heap GUI navigation, or full MAT reports against Rust's `report`: no equivalence is asserted. MAT's mature UI and in-process workflow are outside the CLI timing protocol. Rust's local catalog, JSON SQL subset, explicit search budgets and source-independent DB are useful different product choices; MAT `register/remove` catalog operations have no directly comparable batch operation here.

Further limits: no production dumps, no multi-GiB dump/import, no cold-cache runs, only one JDK/layout/OS, no reliable p95 population, no precise retained/layout parity, no complete cross-tool root/reference-policy harmonization, and no concurrent same-DB query scaling measurement. Baseline storage opens read/write and documents potential cross-process DuckDB locking; passing the separate catalog concurrency test does not demonstrate concurrent DB readers. Alternate weak-policy recomputation is not independently performance-tested. None of these gaps should be converted into claimed wins.

## Prioritized remaining work

1. **Correctness gate:** fix OQL full-match lowering and add an executed MAT differential for LIKE/NOT LIKE, anchors, empty patterns, class `$`/array preprocessing, NULL and explicitly rejected Java regex constructs. Keep tests against this frozen release separate from patched binaries.
2. **Large-heap import cost:** stage-profile parse/graph/analysis/payload persistence/checkpoint and peak allocation lifetimes on these exact dumps; optimize only after attribution. Recheck medium/large end-to-end time/RSS and disk with the same inputs. Current totals alone do not identify the bottleneck.
3. **Path usability:** avoid expanding huge predecessor fan-in before finding obvious roots if correctness permits; make budgets discoverable and preserve explicit incomplete statuses. Recheck the same 1m target at default and raised budgets.
4. **Disk and SQL output:** assess redundant persisted metadata/indexes and payload representation without losing source independence; provide stable projected column labels rather than exposing generated SQL.
5. **Release evidence:** add real production heaps, larger sizes, repeated imports, explicit cold/warm protocols, equivalent size/root/reference policies, deeper correctness checks, concurrent read behavior and more query samples. Reassess superiority per workload, not as a single universal claim.

## Reproduction and evidence integrity

[Validation README](../tools/validation/README.md) documents all drivers, path overrides and fresh-directory requirements. [benchmark.py](../tools/validation/benchmark.py) generates the two scale heaps and independently replays the existing timer on new directories; [functional.py](../tools/validation/functional.py) contains the original black-box matrix; [query_benchmark.py](../tools/validation/query_benchmark.py) measures representative object/path commands; [raised_path.py](../tools/validation/raised_path.py) records the successful large search separately. [Script fingerprints](../tools/validation/evidence/script-hashes.json) identify final committed validation scripts and inspected supplementary harnesses.

```sh
# In a fresh validation checkout/evidence directory; do not overwrite prior evidence.
python3 tools/validation/benchmark.py
python3 tools/validation/query_benchmark.py
python3 tools/validation/raised_path.py
python3 tools/validation/mat_semantics.py
python3 tools/validation/functional.py
python3 tools/validation/extra_checks.py
python3 tools/validation/supplementary.py

# Equivalent explicit examples; use CPU affinity and a new MAT directory as in drivers.
taskset -c 0,1 java -Xmx2g -XX:ActiveProcessorCount=2 -cp /tmp/generator \\
  ScaleFixture 1000000 /tmp/new-large.hprof
HEAPDUMP=/path/to/frozen/heapdump
taskset -c 0,1 "$HEAPDUMP" --format json --catalog-dir /tmp/new-catalog \\
  import /tmp/new-large.hprof --output /tmp/new-large.duckdb
taskset -c 0,1 "$HEAPDUMP" --format json path /tmp/new-large.duckdb \\
  --id ORIGINAL_ADDRESS --max-visited 2000000
```

Exact MAT commands and arguments are recorded per sample in JSON; use the recorded source address for that dump, never assume JVM addresses survive regeneration. `functional.py` deliberately records failures and continues, so inspect `pass_` values rather than trusting its process exit. Large default path nonzero results are intentionally retained. Reproduction requires local Python/JDK and reference MAT solely as development tools; deployment requires the frozen executable and its DB. No web/frontend work or product modifications were performed.
'''
(R/'docs/COMPARISON_REPORT.md').write_text(report)
