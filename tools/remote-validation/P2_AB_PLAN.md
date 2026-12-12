# Prepared V2 versus P2 native A/B

Status: LOCAL ONLY, no remote upload/hash/build/import/test during preparation.
Root must freeze P2 binary/source/SHA, review capacity/contract and open a new
window. Candidate SHA is deliberately a required argument, not guessed.

Baseline is isolated-class-index V2 e0726bd, binary SHA
38e74d1ac698f2cf0eee960698047b12ae1bcddf493725dd6b5afadb2159ca27.
Candidate P2 additionally completes parser dangling-target diagnostics in writer
address mapping; default parser entrypoint remains complete. Both arms emit
RHEAP002 with the same source_name heap.hprof. Source is frozen9974245298B H2 b25
capture from V2_AB_PLAN.md. User format compatibility is outside this experiment;
neither binary opens the other's format version.

Independent `p2_ab.py` preserves old v2_ab.py and all old evidence. Three fresh
pairs baseline/candidate, candidate/baseline, baseline/candidate; source-private
HARDLINK, no extra10GB copies. Each fresh import(reused=false) is immediately
followed by complete exact address/long MAX query. Histogram/info, private-source
unlink/DB MOVE/empty-catalog+cwd+PATH reopen and all hashes happen after timed
queries. All prior lease/resource/900s/CPU01/no-outlier-drop rules remain.

First pair gate: complete136 ordinary H2 histogram comparison (actual map, not
assumed SQL count), MAX exact multiset, actual N/E/shallow and independent reopen;
then lease-aware full-file SHA+size comparison of both finished immutable DBs.
Require WHOLE FILE BYTE IDENTITY, including header, TOC, class index and warnings,
not only old graph-section identity. Any mismatch stops/preserves before pair1.
Wholefile equality relies on using the same private basename and deterministic
format; do not normalize away a failed comparison. Additional bounded class-index
bucket/member samples remain; both format2 directory/footer checks apply.

Use new explicit80GiB budgeted lease contract in LEASE_CONTRACT_V2.md, requiring
controller initial190GiB and planned110GiB. Default controllers/consumers stay160.
Guest >=120GiB/30GiB start,6GiB runtime/swapgrowth1GiB. Keep controller logs locally
and all remote outputs, partials and old snapshots. No old sample pooling and no
rerunning outliers. At reported200.1GiB D free nominal sixDB output94.7GiB leaves
105.4GiB; a full20% extra write budget113.6GiB leaves86.5GiB, so actual guard can
stop near capacity. Do not replace these arithmetic limits with a promise.

Future command AFTER approval/deployment and valid same-window lease:

```text
python3 /root/heapdump-rs-validation/20261212/tools/remote-validation/p2_ab.py --window NEW-WINDOW --baseline /root/heapdump-rs-validation/20261212/bin/heapdump-v2-e0726bd --baseline-sha256 38e74d1ac698f2cf0eee960698047b12ae1bcddf493725dd6b5afadb2159ca27 --baseline-source e0726bd --candidate ROOT-FROZEN-P2-PATH --candidate-sha256 ROOT-FROZEN-P2-SHA --candidate-source ROOT-FROZEN-P2-COMMIT --dump /root/heapdump-rs-validation/20261212/large-generation/full-2120000/heap.hprof --work-dir NEW-WORK --evidence-dir NEW-EVIDENCE --min-free-gib 80 --planned-write-gib 110
```

All paths absolute/new owned; new window lowercase unique; reviewed sibling
fresh_h2_large.py/lease_receiver.py required. Report all per-command time/RSS,
paired ratios/medians/spread, storage and byte identity evidence; full payload/ref/
path semantic equivalence remains outside scope. This plan contains zero P2
real-world timing samples. Local test_p2_ab.py checks complete-file byte changes
and guarded hash cancellation/truncation; existing synthetic format tests and
new budget tests pass. No light remote test is claimed without another root window.
