# Independent H2 functional pilot

Owned validation code; it imports no product Rust implementation. Run only in
root's explicit remote CPU window. `pilot_gate.py` is deliberately pinned to the
50k source SHA and refuses an existing output directory. It creates fresh native
and MAT outputs from hard-linked immutable source bytes, checks RAM/disk guards,
limits each command to 300 seconds and records every argv/status/time/raw output.
No full-size generation or import is launched by these scripts.

```sh
python3 pilot_gate.py --output /root/heapdump-rs-validation/20261212/h2-validation/NEW_DIRECTORY
python3 compare_outputs.py /root/heapdump-rs-validation/20261212/h2-validation/NEW_DIRECTORY
```

The first step collects results; only the second performs the exact scalar
multiset comparison and changes the summary status to `basic-functional-pass`.
Both must succeed. The comparator strips MAT's locale grouping separators and
parses integers directly, including signed-long extrema, never through float.
Class-loader collisions, report truncation, CLI cursor failure and projection
mismatch fail explicitly. Native query pages obey the real CLI 1000-row cap.

Every raw output remains on the remote run path. Local evidence contains small
raw logs, command records, all GNU-time logs, full selected class maps, exact
comparison digests, scalar projections and first/last nullable-field pages. The
4 MB combined query JSON and complete 50968-row MAT NULL report are retained
remotely rather than copied into Git. Empty stderr files are omitted locally.
A new run must not overwrite the preserved attempts or their evidence.

This checks one real H2 capture's basic heap functionality. It does not claim
complete MAT feature compatibility, complete payload SHA coverage, equal size/root
models, performance confidence or approval to run a 10 GB workload. See REPORT.md
and ../../docs/H2_BENCHMARK_CONTRACT.md.
