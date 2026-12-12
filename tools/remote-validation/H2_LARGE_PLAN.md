# H2 approximately-10GB independent timing protocol

Status: preparation only, 2026-12-12. No full-size timing is authorized by this
file. Root must open an explicit benchmark window after generation, SQL oracle,
and the 50k functional gate pass. The proposed 2,120,000 rows and approximately
9.97GB are estimates from two actual pilots, not an existing measured dump.
This is a generated H2 workload, not a public production incident capture.

## Frozen inputs and readiness

Authority: root `docs/H2_BENCHMARK_CONTRACT.md`; read its current committed version
again before execution and record its commit/hash. This full-size protocol changes
the pilot command deadline from 300 to 900 seconds. It does not relax correctness.
Freeze one canonical HPROF path, actual bytes and SHA-256, SQL oracle output,
generator source/hash, seed, JDK/version/flags, H2 jar/hash, native executable/hash
and source commit, MAT archive/plugin hashes and complete argv/environment.
Never substitute an old million-Node signature or pool its historical timings.
The source candidate remains unchanged during preparation; fill the final
manifest from root-approved artifacts rather than assuming an executable version.

H2 2.3.232 jar SHA-256:
`8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3`.
Pinned MAT 1.17.0 archive SHA-256:
`e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`.
MAT API plugin SHA-256:
`931ee74426b71efa24d66c53a5a117add7294e72b0f62d9f2250e7c0809a71e9`.
The generator fingerprint in the gate contract must be checked against the actual
full-generation source; record any approved update before timing.

Store supplies the proven H2 semantic helper, actual sample addresses and complete
pilot outputs. Require all mandatory class/numeric/null checks plus explicit
payload/reference coverage status. SQL row count is never an expected heap
ValueBigint/ValueVarchar count. Do not extrapolate pilot heap multiplicities.

## Host and resource policy

Use home-ubuntu root ext4, separate new run/evidence directories, CPU affinity
0,1 for both engines, no concurrent generation, builds, benchmarks or profiling.
Record actual hostname, kernel/WSL status, CPU, filesystem/device, mount options,
RAM, swap, disk, Java version and affinity. Prior host inventory was a Ryzen 7
5700X, 16 logical CPUs, approximately 47GiB RAM; remeasure, do not silently reuse.
No installation, cache dropping, system tuning or artifact deletion for space.

Immediately before each fresh engine workflow require at least 120GiB free on
the run filesystem and 30GiB MemAvailable. Insufficient resources pause the run
with evidence; root must explicitly approve changed thresholds. Record swap-used
baseline per workflow. A lightweight observer samples /proc/meminfo at one-second
intervals through workflow and its adjacent query/functional checks. Stop the
active process group if MemAvailable falls below 6GiB or swap-used grows by more
than 1GiB versus that baseline. Mark resource_failure, preserve all evidence, and
stop subsequent pairs. Keep observer readings and termination reason, including
normal completion and any sample gap.

Every timed command has a 900-second wall deadline. Launch a new process group;
on deadline/resource failure send TERM to the group, wait at most five seconds,
then KILL and reap. Check no descendants remain before releasing the CPU window.
A timed-out command is a failed sample, never a completed slow observation.

## Paired sequence and cache policy

| Pair | Engine order |
| --- | --- |
| 0 | native, MAT |
| 1 | MAT, native |
| 2 | native, MAT |

For EACH engine: create private fresh source/workspace; time complete fresh
workflow; immediately time the representative query on that engine's new output;
then run untimed mandatory functional checks before moving to the next engine.
The query precedes native source deletion/move and broad validation scans so those
checks do not add a large asymmetric warm-up. After both engines in pair 0 pass,
compare their full outputs; only an explicit first-pair pass permits pairs 1/2.
Report first-pair progress to root before proceeding.

Each workflow builds new indexes; each query reopens freshly built indexes.
OS page-cache state is unspecified and influenced by copy, verification and the
preceding workflow. No claim of fully hot/cold cache is made. Run the query
adjacent to EACH workflow rather than collecting all six workflows first: RAM
cannot retain the approximately 90GB of planned artifacts. Record copy/hash
activity outside timers and time ordering, including resource checks. Preserve
canonical input and all completed artifacts; do not evict by deleting old pairs.

## Commands and timing scope

The future runner must write literal argv arrays, cwd and environment to JSON
BEFORE launching, not retain only templates below. Wrap commands in
`taskset -c 0,1 /usr/bin/time` with wall/user/system/max-RSS/exit status logs;
record observed monotonic wall time and timeout status independently.
Native environment uses PATH=/nonexistent, JAVA_HOME=/nonexistent and empty
LD_LIBRARY_PATH. All paths below are absolute manifest substitutions, never shell
interpolation of untrusted query text.

Native workflow consists of two separately measured commands:

```text
N --catalog-dir C --format json --quiet import PRIVATE.hprof --output DB --name UNIQUE
N --catalog-dir C --format json --quiet histogram DB --search org.h2. --limit 1000 --offset 0
```

Exhaust histogram pages if truncated; retain every command/output and include all
page times in workflow total. Filter the resulting complete map to class names
starting org.h2.; preserve class-loader identity for collisions. Require import
reused=false and no pre-existing DB/catalog. Workflow wall/user/sys are sums;
workflow max RSS is the maximum command RSS, not the sum. Report import separately.

MAT workflow is ONE timed command encompassing fresh parse, index construction,
dominator calculation AND complete H2 histogram/report rendering:

```text
MAT/ParseHeapDump.sh -data NEW_ECLIPSE_WORKSPACE PRIVATE.hprof
  -keep_unreachable_objects '-command=histogram org.h2.*'
  -format=txt -unzip -limit=100000 org.eclipse.mat.api:query
  -vmargs -Xmx24g -XX:ActiveProcessorCount=2
  -Djava.awt.headless=true -Duser.language=en -Duser.country=US
```

No MAT indexes may pre-exist. Confirm fresh parse/dominator evidence and complete
report extent; no discard options. Preserve launcher ini, Java version and final
VM flags. MAT uses 24GiB maximum heap (NOT the old small-dump 2GiB setting).
There is no imposed equal process-memory limit; compare actual measured RSS.
Record native/MAT size-policy and graph differences rather than claiming byte or
root-policy equivalence from the histogram gate.

The adjacent representative query scans the FULL ValueBigint class and projects
all raw-address/exact-value matches for signed-long maximum:

```sql
-- native
SELECT v.@objectAddress, v.value FROM org.h2.value.ValueBigint v
WHERE v.value = 9223372036854775807
-- MAT
SELECT v.@objectAddress, v.value FROM org.h2.value.ValueBigint v
WHERE v.value = 9223372036854775807L
```

Native: `N --catalog-dir C --format json --quiet query DB --oql QUERY --limit 1000
--offset OFFSET`. MAT: same launcher/workspace/source/VM flags above with
`-command=oql "QUERY"`, reopening existing indexes. Materialize engine-specific
literal queries in the manifest. Exhaust native pages, sum page times, preserve
all rows; fail if either tool reaches a report/output budget. MAT-derived object
multiplicity need not be one. Compare sorted multisets of unsigned-decimal raw
HPROF addresses plus exact signed integers, never floating-point values or MAT
internal IDs. Confirm MAT reopened indexes rather than silently reparsed them.

## Untimed correctness and independent native file

After adjacent query, delete ONLY native's private input copy, move its database
to an independent directory, and reopen with empty cwd/catalog/PATH. Preserve the
canonical HPROF, MAT private copies, native DBs, all reports and logs. Repeat exact
numeric projection and proven field/array/string/reference checks through the
store-supplied semantic helper; require unchanged results after move/source loss.
Record source absence and actual relocated DB path. These operations are outside
all workflow/query timers and are separately logged with resource deadlines.

Compare complete ordinary org.h2.* class-count maps, created-millis range query
and long extrema address/value multisets, Java-reference-null query and applicable
complement. Freeze range literals from actual row count per gate contract. Use
MAT-derived counts rather than SQL row-count assumptions. Verify all native pages.
Payload samples require full 4096-byte/character reconstruction and SHA with
first/middle/tail pages against an actual MAT primitive-array/full-string helper.
MAT's 1024-character OQL preview is not a complete oracle and cannot be compared
to native full decoding as equal-work timing. Mark unavailable optional checks
explicitly untested; mandatory gate failures block the run. Graph/path/size checks
must retain the gate contract's edge/root/estimated-layout qualifications.

## Evidence, stopping and reporting

For every command retain stdout/stderr, exact argv/env/cwd, exit code, wall/user/
sys/maxRSS, start/end monotonic and UTC times, all raw result pages, parser logs,
resource samples and artifact byte sizes. Inventory source, DB, each MAT index,
reports and totals separately; native embeds source while MAT retains a separate
source, so disk totals must state inclusions. Save identity SHA manifests before
and after the run; all small evidence is copied back to a unique owned folder
with its own SHA manifest. Keep large artifacts remotely.

Stop at FIRST mismatch, malformed/truncated output, unexpected reuse/reparse,
nonzero exit, timeout, identity change or resource breach. Preserve partial output
and no further timing samples. Report failure to root and release CPU only after
process cleanup. Do not silently rerun or replace a failed sample.

After three passing pairs publish all individual measurements, within-pair
MAT/native ratios, medians and observed spread for workflow, native import and
adjacent query separately. Keep RSS and storage comparisons separate. No pooling
with previous host/Node/pilot results and no general performance-superiority claim
from one workload. Until full generation and the explicit root window, this
protocol records zero full-size timing results.
