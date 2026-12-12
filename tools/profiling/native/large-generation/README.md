# Controlled H2 heap workload

Development-only Java/Python tooling. The Rust product still has no Java runtime
dependency. This is a mature H2 database workload with generated test data, not a
production dump. Protocol, pinned sources, pilot results and resource estimates:
[large_generation_plan.md](../large_generation_plan.md).

H2 2.3.232 is fetched from Maven Central, bounded to 5 MiB and checked against:

```text
https://repo.maven.apache.org/maven2/com/h2database/h2/2.3.232/h2-2.3.232.jar
8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3
```

H2 source tag commit: `2e46a1c9680089098d756435ae94193ee72c1334`.
Dependency license information: https://h2database.com/html/license.html and the
release's notices. No H2 implementation code is copied into this generator.

`H2LargeLoad.java` creates real SQL rows, a primary key and a secondary index,
commits batches, verifies exact SQL aggregates, then captures a live HPROF using
HotSpotDiagnosticMXBean after the loader returned. Unique fixed-length VARCHAR
values exercise actual String/Value/row/index graphs; the application does not
keep a parallel list of filler objects. It records GC phase, JVM flags and memory.

The following commands are **instructions**, not background automation. Run only
in the CPU window assigned by the parent coordinator. Do not overlap generator
and either analyzer. Keep all artifacts; never overwrite an existing run.

Pilots (50k then 250k only; already completed on home-ubuntu):

```sh
python3 -u /root/heapdump-rs-validation/20261212/large-generation/source/pilots.py \
  --root /root/heapdump-rs-validation/20261212/large-generation
```

This refuses existing `pilot-50000`/`pilot-250000` directories. Use a new run root
for a deliberate repeat; do not delete the existing evidence.

Full capture was completed once after parent approval and the pilot semantic gate;
its actual file is 9,974,245,298 bytes, SHA-256
`b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`.
Do not rerun or overwrite it. For a deliberately authorized reproduction, upload current
`H2LargeLoad.java`, `pilots.py`, `full.py` into remote `source/`; after both the
native/MAT pilot semantic gate and the parent's new CPU window:

```sh
python3 -u /root/heapdump-rs-validation/20261212/large-generation/source/full.py \
  --root /root/heapdump-rs-validation/20261212/large-generation --rows 2120000
```

Result path is `full-2120000/heap.hprof` with the same schema/seed/phase. The
20 GiB Java heap cap and 15-minute generation deadline apply. Disk guard is
80 GiB; RAM guards check MemAvailable and process RSS. Actual size must be
8–12 decimal GB. It never starts MAT or the native analyzer and never claims
linear estimates as analysis measurements.

Local lightweight checks (no H2 JAR required):

```sh
javac --release 17 -d /tmp/h2-generator-self-test H2LargeLoad.java
java -cp /tmp/h2-generator-self-test H2LargeLoad --self-test
python3 -m py_compile pilots.py full.py
```

The archived `evidence/home-ubuntu-20261212/source/pilots.py` is the exact version
that ran the two pilots. The current driver adds an optional directory name for
the separate full entry; Java source is unchanged. Local metadata omits the raw
HPROF/JAR/class files; full originals and their hashes remain on home-ubuntu.

Full generation evidence is in `evidence/home-ubuntu-full-20261212/` (metadata
only). It records successful SQL/header/SHA/8–12 GB gates and the generator's
resource high water. MAT/native full-file correctness and benchmark results are
separate work; generation times are not analyzer timings.
