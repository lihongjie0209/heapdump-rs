# Proposed controller guard for host physical disk

Preparation only. Guest ext4 free space is not a substitute for free space on the
Windows volume holding its expanding VHDX. Root identified D:\WSL\Ubuntu-24.04 on
homeWindows D:. Before any future heavy window, root must verify the current VHDX
location and both volume identities. No command in this document has been run.

Use a controller outside the guest workload, connecting directly to the existing
homeWindows SSH alias to run its verified Get-Volume D query. Do not route
powershell.exe through Ubuntu: that route failed with Invalid argument. Do not
copy credentials or change global SSH configuration. Record the actual verified
Windows invocation and normalized integer SizeRemaining, UTC and monotonic time.

Require host D free >=160GiB before launching and poll every ten seconds throughout
copy/import/profile/query. Keep guest startup disk >=120GiB and MemAvailable>=30GiB,
plus existing guest runtime MemAvailable>=6GiB and swap growth<=1GiB. Root may
choose higher thresholds after accounting for retained artifacts. Do not remove
old evidence to satisfy thresholds. Abort on a host poll failure/stale observation
(older than twenty seconds), wrong drive identity or host free<160GiB; failure to
measure is not a safe reading. Controller logs live locally so guest read-only
failure does not erase its reason.

The next approved harness must publish an active-process record before timing:
window UUID, PID, PGID (must equal PID of a new session), Linux /proc/PID/stat
starttime, exact allowed executable/argv fingerprint, and the proc group's cgroup
or window identity. Write it atomically to a unique window path. The controller
must read and verify that record, /proc starttime and PGID before signaling; PID
reuse or missing identity means stop scheduling work and notify root, never broad
pkill. On threshold breach signal only that verified owned group TERM, then after
five seconds KILL if still the same group; reap in the harness. Guest-side SIGTERM
handling must set failure state and clean the active group. Remove the active
record only after child cleanup, not when the parent merely requests cancellation.

A useful additional handshake is a controller heartbeat/lease refreshed with each
successful host check. The harness must refuse new commands and cancel its active
owned group on lease expiry. This covers controller/SSH loss independently of a
successful remote kill. Keep control/observer CPU work small and outside profiled
workload affinity. Never signal unrelated Java/Rust/SSH processes.

This is a required design proposal for root review, not an implemented or tested
safety guarantee. The old runner lacks a controller lease/active PID record; do
not reuse it for future heavy work assuming this guard exists. First validate the
Windows polling command and group/lease cleanup with a cheap, isolated process,
then explicitly approve a new heavy window. Preserve any failed attempt separately.
