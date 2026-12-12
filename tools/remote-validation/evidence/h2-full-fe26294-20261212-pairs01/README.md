# Incomplete H2 full-size run

The authorized three-pair run stopped during pair 1 native import when the remote
filesystem returned `OSError: [Errno 30] Read-only file system`. Pair 0 passed its
136-class histogram and exact address/long-value multiset gate. Pair 1 MAT finished;
pair 1 native and pair 2 did not complete. No retry or replacement sample was run.

`local-observation.json` records only values actually read through SSH before the
failure. It is not the full raw-evidence archive. Remote raw logs, CSVs, reports,
private sources and databases remain under:

- `/root/heapdump-rs-validation/20261212/evidence/h2-full-fe26294-20261212-pairs01`
- `/root/heapdump-rs-validation/20261212/runs/h2-full-fe26294-20261212-pairs01`

The runner's finally block reached process-group termination/reap; independent
remote process verification failed because SSH subsequently returned a banner
exchange error. CPU ownership was released to root with this limitation. No
filesystem repair, remount, restart or artifact cleanup was attempted. Filesystem
failure cause is unknown; it is not evidence of native OOM or a resource-guard hit.

This is a real 9,974,245,298-byte controlled H2-generated capture, not a public
production dump. One complete pair does not support a three-pair median or a
general performance claim. Full payload/graph semantic checks remain unverified.
