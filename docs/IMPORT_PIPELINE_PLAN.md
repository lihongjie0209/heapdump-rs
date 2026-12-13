# Import pipeline and parser parallelism

2026-12-13, based on public main f2a52fc / published v0.1.0. The existing native
RHEAP002 single-file design in DEVELOPMENT_PLAN.md and CLI.md is authoritative;
this work does not reintroduce the historical DuckDB prototype. Existing evidence,
private captures and stopped worktrees stay intact. v0.1.0 is not moved/replaced.

## Independent ownership

- hash_stream: HERDR wCK, perf-import-hash-stream. CLI orchestration/backend and
  heap-snapshot staged builder, tools/hash-stream. First keep SHA-256 and wire
  format unchanged; reduce complete input passes before changing hash algorithms.
- parser_parallel: HERDR wCM, perf-import-parser-parallel. heap-parser and its
  targeted differential tests/tools. No shared model, CLI or root Cargo changes.
- root: contracts, CLI arguments, dependencies if needed, integration and budgets.

## Approved boundary

SnapshotBuilder::stage(path,source,cancel) creates an exclusive private same-FS
partial file (Unix0600), copies raw HPROF once while computing SHA-256, checks
source identity/size/timestamps around the copy, and flushes. Accessors expose
raw_path/raw_offset/source_size/source_sha256. finish(self,dump,cancel) appends
indexes/analysis, fsyncs and atomically publishes. Raw bytes are sealed before
parsing; parser readers use independent opens, not cloned OS offsets. Original
source changes after a successful sealed copy do not change the snapshot parsed.
Existing SnapshotFile::create continues to enforce its expected-SHA contract.

Parser addition:
scan_native_window_with_control(path,offset,length,workers,&(Fn()->bool+Sync))
returns CompactDump with HPROF-relative offsets. The window validates arithmetic,
physical bounds and virtual EOF. Independent handles serve framing, symbol reads
and workers. Old path/non-Sync callback APIs remain serial. First integrate window
support with workers1, then add true per-instance parallel decoding.

## Parser work distribution

Keep framing, metadata and inheritance layouts serial initially. Existing object
facts provide legal boundaries. Parallelize instance payload validation/reference
extraction only after immutable class layouts are ready, including forward
metadata. Preserve original object/field/edge order, weak-reference policy,
snapshot isolation and earliest source-order error. Always join all workers.

Use persistent workers and bounded channels. Proposed batches are at most16K
facts and64K possible additional edges; a single inherited layout exceeding that
bound is processed serially directly into the main edge vector after earlier
batches drain. Never copy a full graph/edge vector per worker or split arbitrary
file bytes. Separate worker readers avoid a global seek mutex.

## CLI experiments and acceptance

Root adds --copy-first (conflicts with old --parallel-import) and --parse-threads
1..32/default1. Keep the old hash/parse overlap flag's meaning unchanged. Compare
hash-only, parser-only and combined changes independently; do not multiply wins.

Same-size catalog candidates retain hash-first verified reuse; new sizes may copy
and hash once. Preserve id/name/output/force/concurrent registration and atomic
failure cleanup, including external destination filesystems. For staged parsing,
the controlled copied bytes are canonical, not a later read of the original path.

Required tests: serial/window/parallel exact facts and entire native bytes;
4/8-byte IDs, multiple snapshots/segments, late class metadata, inheritance and
hidden fields, weak referents, large arrays, corruption/booleans/bounds, source
replacement during copy, cancellation and worker failure/ordered errors.

No uncoordinated remote workload. Current home-ubuntu D: reserve floor80GiB and
remaining approximately80.4GiB prevent new large retained-output experiments.
No old result deletion or floor change is authorized here. Start with targeted
local tests at -j2 and separate cache paths, root schedules full/release checks.
Performance claims require matched pinned inputs/binaries, all samples and exact
semantic gates. Parser-stage results are not complete-import or MAT wins.

## Integrated implementation and local verification

Implemented bounded-window parsing, ordered worker batches, staged copy+SHA-256,
source/private-raw identity checks and all CLI combinations. Default remains
serial and opt-in flags are documented in CLI.md. Root verification:172 workspace
tests passed, one existing ignored; all-target clippy -D warnings and release
build passed. Seven import modes produce byte-identical native files and reopen
after source deletion. The unchanged nine fault checks also pass under four
worker/copy combinations (36/36). Standalone probes add four parser-signature,
three hash and four driver tests; their independent workspaces do not alter
production dependencies.

A read-only same-binary workers1/2 comparison on the original9,974,245,298-byte
H2 dump completed with fixedCPU0,1 and AB/BA/AB. Full-source SHA preceded each
sample; canonical metadata/objects/edges must match exactly. No new native
container is generated because the host physical-volume80GiB floor leaves
insufficient space for retained full-import outputs. The dedicated results
report records parser-stage results only, never a complete-import or MAT claim.

Six complete canonical signatures passed. Parser medians8.108s (one worker) and
7.408s (two workers),8.63% less time; third pair only1.84% less. Keep default1.
All samples, memory and limitations: [results](../tools/validation/import-parallel/RESULTS.md).

## Default enabled by user request

Copy+SHA staging is now the default import path; no flag is required.
`--copy-first` is retained as an explicit selection, while `--parallel-import`
selects the prior hash-first experiment. Parser workers remain1 by default.
The mode integration test verifies default staging progress and byte equality
with explicit staging and hash-first imports, including source-deleted reopen.

Default-change verification:31 heap-cli library/integration tests and28 fault
checks passed; heap-cli all-target clippy with warnings denied and fmt passed.

## Rayon adoption (explicit user approval)

Rayon1.11.0 now sorts tables≥1million records when workers>1 using a private
pool capped at the requested parser budget. Small/default single-worker paths
retain MSD. Cancellation before/after sorting suppresses success/publication;
Rayon itself cannot be interrupted mid-sort. Decoder threads join before sorting.

Fresh two-worker same-input AB/BA/AB passes all six canonical gates but parser
medians5.861s→6.022s (+2.74% time), mixed pair directions. This is not evidence of
integrated speedup; the opt-in path remains experimental and default workers1
stays unchanged. [Complete results](../tools/validation/import-parallel/RAYON_RESULTS.md).
175 workspace tests (one existing ignored),28 CLI fault checks, clippy/release and
standalone checks pass. No published version/tag/assets were changed.

## Physical-core scaling verification

Topology audit shows priorCPU0,1 are SMT siblings of one guest physical core.
Those experiments remain preserved but do not establish multi-physical-core
scaling. A new experiment uses the same eight distinct guest-reported physical
cores CPU0,2,4,6,8,10,12,14 for every1/2/4/8worker arm, three interleaved fresh
processes each. All12 canonical signatures, source/binary SHA gates pass.
Parser medians7.046/5.844/5.453/5.663s; four workers are fastest here,22.61% less
time than one. Eight uses more process CPU without additional speed. Process
peak RSS medians3766.75/3769.81/3773.11/3779.41MiB include verification.
These are parse-only warm-source results, not complete import or MAT. No timing
from earlier windows is pooled. Default workers1 unchanged.
[All samples and topology](../tools/validation/import-parallel/SCALING_RESULTS.md).
