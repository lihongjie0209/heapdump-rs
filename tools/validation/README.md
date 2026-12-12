# Independent validation (development only)

Product baseline `e2f079e4f7c0144ea134013d92fa9462718c7d46` and immutable release SHA are recorded in `evidence/identity.json`. See ../../docs/COMPARISON_REPORT.md for conclusions and limitations. Python/JDK/GNU time are test tools, not deployment dependencies.

Run from this worktree root, sequentially, with no competing builds. Defaults use the exact machine paths provided for this task. `HEAPDUMP_BIN`, `MAT_HOME`, `VALIDATION_WORK` override the timed driver's paths. Use a **new** work directory and a separate checkout/evidence directory for a fresh run; existing timing artifacts are intentionally reused by query_benchmark.py and existing imported snapshots by benchmark.py. functional.py uses its own hardcoded `/tmp/heap-independent-functional-20261212` directory; change that constant for a fresh rerun. Raw dumps/databases are deliberately excluded from Git.

```sh
python3 tools/validation/benchmark.py
python3 tools/validation/query_benchmark.py
python3 tools/validation/raised_path.py
python3 tools/validation/mat_semantics.py
python3 tools/validation/functional.py
python3 tools/validation/extra_checks.py
python3 tools/validation/supplementary.py
```

`ScaleFixture.java` is an original generator: a rooted million-element array, ring edges, high fan-in shared references to 17 nodes, every 64th payload a long array, and all primitive kinds. `javac` and `java -Xmx2g -XX:ActiveProcessorCount=2` generate the real dumps. All timed workloads inherit affinity to the first two allowed CPUs. Store connections set threads=2 in the baseline. `common.py` imports the inspected existing benchmark timer/parser, which kills process groups at 300 seconds, records GNU time and observed wall, and creates fresh MAT workspaces. The independent functional assertions invoke only the final executable and inspect JSON; they do not import product code.

A functional failure is preserved in JSON (`pass_: false`) rather than aborting the matrix. `functional.py` currently records the baseline's confirmed regex compatibility defect. query_benchmark.py retains nonzero command metrics; large default path exits 3 and is intentionally recorded as incomplete. Do not interpret that latency as a successful query. raised_path.py measures the successful larger budget separately. Check raw JSON and report contents as well as shell exit status.

Supplementary workspace tests compile the checked-out baseline with the existing official static DuckDB archive and `--locked --no-default-features -j2`. The supplied fault review harness is rerun with LD_PRELOAD test-only rename faults. No new product or test dependencies are installed.
