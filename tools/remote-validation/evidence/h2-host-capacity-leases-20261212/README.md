# Root-owned physical host disk lease logs

Original controller JSONL for H2 profiling02, V1/V2 imports03, V2/P2 imports05 and read-only Q2 queries06. These are host D-volume observations and lease-delivery results, not process timing or query correctness evidence. Import windows used explicit planned write budgets; query06 used planned0 and an80GiB floor. Startup/controller fields retain each actual threshold. All controllers ended after child CPU release; no log edited or samples removed. Local done sentinels are control signals, not benchmark evidence. manifest.json records exact archive hashes and sizes. Existing child reports and raw evidence remain unchanged.

Additional complete logs07(Q3 query),08(M1 small imports),09(Q4 query),10(M1 n1 large diagnostic) are now archived. They used planned0/5/0/20GiB respectively, all with80GiB runtime floors; import startup reserves required85GiB and100GiB. Each controller exited normally only after the owning runner explicitly released CPU. status=stop/free_bytes=0 final records are shutdown sentinels, not physical disk observations; use status=ok records for actual capacity. Old archived logs and child evidence are unchanged.

Complete dual-agent optimization logs11(integer query),12(read-only parser-stage),13(opaque row query),14(full pilot import) are added without editing old logs. Budgets0/0/0/5GiB, runtime80GiB. All controllers stopped normally after successful child completion. No MAT or concurrent engine heavy workload. Final shutdown free0 sentinels are not disk observations.

Continued windows15(typed fields, planned0) and16(writer columns, planned3) are archived complete. Window16 startup83GiB/runtime80GiB; measured six known415906944B files plus small logs below3GiB. No previous log was edited and no old snapshot deleted. Controllers62511/31229 ended normally after runner16101/81357 exit0. Stop/free0 final records remain shutdown sentinels.

Windows17/18/19 archive inline trial, baseline CPU profile and numeric-literal A/B. Planned-write0/read-only DB; same80GiB physical floor. Each controller exited after done sentinel; final stop/free_bytes0 is a shutdown marker, not a measured disk-full event. All earlier logs/hashes unchanged.

Windows20/21/22:20was prepared query-page trial only, no workload executed before import-priority steering;21one instrumented pilot import (planned1GiB/start81);22four actual fresh pilot imports AB/BA (planned2GiB/start82). Runtime physical floor stays80GiB. All end after cleanup/done sentinel; terminal stop/free0 is shutdown marker. Existing files unchanged.

Window23 retained one final guarded candidate snapshot under explicit512MiB budget (0.5GiB), start80.5/runtime80 unchanged; last measured free 80.42464065551758GiB. Single slow1.59s retained separately, no new A/B or final-default claim.
