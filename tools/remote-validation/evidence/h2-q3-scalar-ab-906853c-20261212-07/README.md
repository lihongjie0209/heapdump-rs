# Q2 → Q3 单字段按 ordinal 读取：三对独立查询

2026-12-12，home-ubuntu，独占授权窗口 `root-h2-scalar-q3-ab-20261212-07`。6/6新进程完整查询和7/7全数据库SHA校验通过；没有import、DBcopy、MAT、perf或额外query warmup。完成后确认无runner/Q2/Q3残留，立即向父调度释放CPU。所有样本保留，没有重试。

A=Q2 source7eafe98，SHA `93732103052fe5b97cfd59bdd29c17c2df7c5a7abdcd8073ad0b72902433dc14`。
B=Q3 source906853c，SHA `07399311a7b1687af18c48bd058f9abb2a897dc0d74cbc1a4fb18371bd01859c`。
实际部署父main冻结runner，SHA见 [identity](raw/identity.json)，未部署旧准备态None常量。共用同一已有P2pair0 source-independent数据库，16,946,302,855字节，SHA `87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`。

CPU0,1、AB/BA/AB、每次独立空catalog，PATH/JAVA_HOME不可用。每项查询前全库SHA预热并校验，六次后另一次最终SHA；全部哈希不计入GNU time。没有冷缓存控制，不能与其它窗口中位数拼接或与MAT作新速度比。父外部hostD lease阈值80GiB/plannedwrite0，runner沿共享Guard检查，guest120GiB/30GiB启动与6GiB运行、swap增量/900s约束；无失败或guard触发。

| 对 | 顺序 | Q2 wall秒 | Q3 wall秒 | 用时下降 |
|---|---|---:|---:|---:|
|0|AB|5.40|5.31|1.67%|
|1|BA|5.30|5.30|0.00%|
|2|AB|5.44|5.26|3.31%|
|中位数|—|5.40|5.30|1.85%|

中位user4.44→4.27秒（-3.83%）、sys0.95→0.99秒；峰值RSS11044→11576KiB（+532KiB，约0.52MiB）。这份样本收益小、一对wall持平，n=3不能证明统计显著性或可靠p95；没有明显倍数优势。

完整查询：`SELECT v.@objectAddress AS address, v.value AS value FROM org.h2.value.ValueBigint v WHERE v.value = 9223372036854775807L`，limit1000/offset0。六项均完整6266176 scanned_rows、truncated=false、next_cursor/next_offset显式null、items仅精确address12885736432与MAX字符串9223372036854775807；六项data完全一致。此测试只证明该H2 MAX查询的门禁，不替代Q3完整layout/header边界、其它字段类型、fallback和取消单测。

原始小证据 [raw](raw/)；[派生摘要](summary.json)；[SHA清单](sha256.json)。远端run/evidence同名保留，17GBDB不下载；原数据和其它benchmark产物未改。协议见 [SCALAR_FIELD_AB_PLAN](../../SCALAR_FIELD_AB_PLAN.md)。
