# Budgeted physical-volume lease contract v2

Supersedes v1 only for an explicitly approved NEW budgeted window. The standard
controller/default consumer remains160GiB. No active/old window is lowered, and
old scripts/evidence stay unchanged. Receiver schema, directory, timing, boot ID,
atomic publication and owned-group cancellation remain LEASE_CONTRACT.md rules.

Controller accepts `--min-free-gib {80,160}` default160. In80 mode
`--planned-write-gib 110` is REQUIRED; no other planned value is accepted. Before
its first ok publication the actual D free space must be >=80+110=190GiB. A failed
budget check publishes stop and exits, never waits/retries/revives the window.
After first successfully delivered ok, runtime floor is80GiB. The local JSONL
records floor, planned budget and whether initial budget check applied. Default
160 mode has the original160GiB floor and no additional initial write reserve.

Receiver accepts ONLY80GiB or160GiB threshold integer values; ok requires
free_bytes>=that payload threshold. The shared predicate
`valid_lease(state,window,now=None,*,expected_threshold=160GiB)` STILL DEFAULTS160.
An80 payload fails an old/default consumer. An80 consumer must explicitly call
expected_threshold=80GiB; a160 payload likewise fails that explicit80 consumer.
Both must obey age[0,30], current boot, matching window/D/status, malformed/missing
fail-closed, startup and every0.5s cancellation checks. A valid80 lease is not
blanket permission for arbitrary future workloads.

Prepared controller launch for a root-approved budgeted window:

```text
python3 tools/remote-validation/host_guard.py --window NEW-LOWERCASE-WINDOW --log /local/NEW-LOWERCASE-WINDOW.jsonl --done-file /local/NEW-LOWERCASE-WINDOW.done --min-free-gib 80 --planned-write-gib 110
```

The new `p2_ab.py` REQUIRES explicit --min-free-gib; its80 mode also requires
--planned-write-gib110 and passes explicit expected_threshold80 to its consumer.
Existing profile/v2_ab consumers remain160. Deploy reviewed receiver first under
root's separately authorized window; no remote guard tests were performed during
this preparation. Local tests include initial189GiB stop, boundary190 acceptance,
runtime80 boundary, mandatory planned110, threshold mismatch/default protection,
expiry, low disk and stop, without any network or disk filling.

Capacity for six current-format DBs:6*16946302855B=101677817130B≈94.7GiB. From
reported214868774912B≈200.1GiB host free, nominal remaining≈105.4GiB; no extra source
copy because private sources hardlink canonical. Planned110GiB allows about16%
over nominal persisted output. A full20% extra would instead be≈113.6GiB, leaving
≈86.5GiB; do not falsely label this <110GiB. Runtime80GiB stop remains authoritative;
VHD/filesystem allocation differences may stop an otherwise correct experiment.
No deletion, retry or lower floor is authorized to finish it. All existing artifacts
and previous measurements remain preserved.
