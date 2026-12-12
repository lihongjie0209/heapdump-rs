# Host D-volume lease contract v1

Receiver: `tools/remote-validation/lease_receiver.py`. Controller:
`host_guard.py`. Consumer integration belongs to the workload harness; the old
fresh_h2_large runner is not automatically protected by merely running controller.

A unique lowercase `[a-z0-9][a-z0-9-]{0,95}` window identifies one operation; never
reuse test or stopped windows. Receiver accepts only stdin JSON up to4096 bytes:
`window,status,drive,free_bytes,threshold,observed_utc`. Status is ok/stop, drive D,
threshold exactly171798691840 (160GiB), free_bytes a nonnegative integer, UTC
`YYYY-MM-DDTHH:MM:SSZ`. An ok payload below threshold is rejected. Controller
never serializes arbitrary inherited environment, credentials or SSH stderr.

Remote fixed state path:
`/root/heapdump-rs-validation/20261212/guards/WINDOW/state.json`.
Receiver uses same-directory exclusive temporary file, flush/fsync/atomic replace,
mode0600, directory0700, rejects symlink guard paths. It adds guest
`received_monotonic` and `/proc/sys/kernel/random/boot_id`; remote timestamps,
not controller clocks, govern expiry. No payload-selected output path is accepted.

Consumer MUST fail closed on missing/malformed/unreadable state; require matching
window, drive D, status ok, threshold160GiB, integer free>=threshold, current boot
ID and finite monotonic age in [0,30] seconds. `lease_receiver.valid_lease` is the
shared predicate. Check immediately before mutations/workload launch and at least
every0.5 seconds while work is active, including copy and untimed verification.
On invalid lease stop scheduling, TERM only the process group created by that
consumer with start_new_session=True, wait<=5s, then KILL/reap that same group.
Never pkill Java/Rust or signal an arbitrary PID from lease JSON. Parent process
must clean its owned group on exceptions/SIGTERM as well. Guest RAM/swap/disk
checks remain independent and mandatory.

Controller polls existing home-windows SSH alias directly via fixed PowerShell
EncodedCommand(Get-Volume D); this avoids default-shell expansion of $variables.
It delivers JSON via stdin to fixed receiver through home-ubuntu SSH. Poll every
10 seconds; each SSH operation has8s timeout/connect4s, batch mode, no key copying
or global configuration mutation. A poll/parse error, low disk, delivery failure,
SIGINT/SIGTERM or local done-file causes stop publication/exit; unavailable SSH
leaves remote lease to expire. Failed/stopped windows never resume automatically.
Successful delivery timestamps only the last actual measured observation; no
heartbeat repeats an old free-space value. Controller JSONL is local and records
only controlled payload/result/error class. It never kills remote processes.

Launch from root workspace after uploading exact reviewed receiver:

```text
scp tools/remote-validation/lease_receiver.py home-ubuntu:/root/heapdump-rs-validation/20261212/tools/remote-validation/
python3 tools/remote-validation/host_guard.py --window UNIQUE-WINDOW --log /absolute/local/UNIQUE-WINDOW.jsonl --done-file /absolute/local/UNIQUE-WINDOW.done
```

Replace UNIQUE-WINDOW with a valid lowercase unique slug. Start controller FIRST;
wait for valid guest state, then launch approved lease-aware harness. Create local
done-file only after workload process cleanup; controller publishes stop. A
controller shell/session must remain running throughout work. No heavy work is
authorized by these commands or this contract.

Validation command (fresh unique test slug required):

```text
python3 tools/remote-validation/test_guard.py
ssh home-ubuntu 'python3 /root/heapdump-rs-validation/20261212/tools/remote-validation/test_guard.py --remote-window guard-dummy-20261212-01'
```

Completed isolated tests under that slug: lease expired30.03s -> owned sleep group
TERM exit -15; simulated low disk stop -> owned group TERM exit -15 in0.04s.
Controller test guard-controller-20261212-02 measured331101327360 free bytes,
delivered ok, then SIGTERM delivered stop. Evidence is in
`evidence/guard-tests-20261212-01`. Initial plain-Command shell-expansion failure
was safely published as stop and retained; fixed EncodedCommand passed. No real
benchmark, disk filling, installation, repair or10GB hashing was performed.
