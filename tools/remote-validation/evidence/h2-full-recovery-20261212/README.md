# Read-only recovery after host restoration

Root relayed user restoration approval before this recovery. No workload was
restarted, no 10GB input/database hash was computed, and no artifacts were removed.

Recovered `raw/` contains 120 small evidence files, 262,679 bytes. Every file was
verified against the remote SHA-256 values recorded in `recovery.json`. No large
HPROF/database/index was copied. The remote frozen binary SHA matches the approved
`5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`;
the runner SHA is `b15882e4a6167b4eb43d13a60e5cd5af9ea74201a1f80bddec004d4574bbc8ed`.

`pair0-gate.json` confirms 136-class/exact longmax pass. `samples.json` contains
exactly three completed engine samples: native pair0, MAT pair0, MAT pair1.
`commands.json` is valid JSON with ten commands; the last native pair1 command has
no completed record. Its `.time.json` is empty. `status.json` does not exist,
consistent with the read-only-filesystem error preventing failure persistence.
Do not interpret recovered files as a completed second pair or silently resume it.

Remote stat-only inventory totals (including private sources and incidental files):

| Workspace | Bytes | State |
| --- | ---: | --- |
| 00-native | 16,816,913,374 | Completed independent database, source removed |
| 00-mat | 11,923,924,603 | Completed source plus indexes |
| 01-mat | 11,923,924,602 | Completed source plus indexes |
| 01-native | 15,888,213,938 | Source plus incomplete import |

The incomplete import `.partial` is 5,913,968,640 bytes; its source remains
9,974,245,298 bytes. Nothing was repaired, published or deleted. See recovery.json
for each file. Guest free bytes were 720,486,674,432. Root mount was reported rw.
No owned runner/native/MAT process was present in the recovery process table.
This observation establishes readiness for root's next explicitly authorized
window, not permission to start it and not proof of filesystem failure cause.

The earlier first-pair numbers remain one pair only. Full payload/array/reference/
path/dominator equivalence remains unverified. The next planned work is frozen
baseline H2 profiling followed by V2 A/B, under separate root authorization;
this incomplete three-pair attempt must not be pooled or retried as if complete.
