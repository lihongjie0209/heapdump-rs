# M1 → Q4 reader caller-buffer：三对独立查询

2026-12-12，home-ubuntu独占窗口 `root-h2-reader-q4-ab-20261212-09`。6/6新进程查询、7/7全DB SHA通过；无重试/保护触发，确认无runner/M1/Q4残留后已立即释放CPU。没有import、DBcopy、MAT、perf或额外查询预跑。只取回小证据，17GBDB留远端。

A=M1 source9f261a5，SHA `b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc`；B=Q4 source0b163cb，SHA `a0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75`。实际部署父main已冻结常量的runner，SHA见 [identity](raw/identity.json)。Q4候选改变caller-buffer读取与MRU-first查找；缓存容量/淘汰/边界/格式保持。M1的writer变更不参与本次打开已有DB的查询。

同一现有P2pair0 source-independent RHEAP002，16,946,302,855 bytes，SHA `87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`。CPU0,1、AB/BA/AB、每次独立空catalog、PATH/JAVA_HOME不可用、固定locale。每query前完整SHA预热并验证，六项后再校验一次，7次SHA均不进入GNU time；没有冷缓存控制。外部hostD lease80GiB/plannedwrite0与共享guest/内存/swap/900s guard全程有效。

| 对 | 顺序 | M1 wall秒 | Q4 wall秒 | 用时下降 |
|---|---|---:|---:|---:|
|0|AB|5.48|4.99|8.94%|
|1|BA|5.19|4.93|5.01%|
|2|AB|5.21|4.81|7.68%|
|中位数|—|5.21|4.93|5.37%|

原始数组按pair0/1/2：user M1[4.21,4.14,4.25]、Q4[3.96,3.89,3.75]；sys M1[0.94,1.04,0.96]、Q4[1.02,1.04,1.05]；RSS KiB M1[11572,11460,11568]、Q4[11488,11444,11388]。

user中位4.21→3.89秒（下降7.60%），sys0.96→1.04秒（未降低）；RSS11568→11444KiB（-124KiB，基本不变）。三对wall/user均改善；n=3没有统计显著性/p95证明。不同窗口不能与Q3或其它结果相乘，不能声称新的MAT倍数，也未测导入收益。

完整query为 `SELECT v.@objectAddress AS address, v.value AS value FROM org.h2.value.ValueBigint v WHERE v.value = 9223372036854775807L`，limit1000/offset0。六项均scanned_rows6266176、truncated=false、next_cursor/next_offset显式null、items仅精确address12885736432与MAX字符串9223372036854775807；六项完整data一致。这个结果不替代跨页/短读/越界/缓存淘汰/其它scalar/取消等产品单元与故障测试。

[raw](raw/)保留全部命令/环境/时间/RSS/stdout/stderr/哈希/gate/status；[summary](summary.json)为派生统计，[SHA清单](sha256.json)核验小证据。远端同名run/evidence全部保留。协议见 [READER_BUFFER_AB_PLAN](../../READER_BUFFER_AB_PLAN.md)。
