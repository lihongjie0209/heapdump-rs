# 大 HPROF 生成协议：H2 受控数据库负载

这是**真实 H2 引擎处理确定性生成数据的运行时快照**，不是生产事件 dump，也不是自造 Node/巨型数组 fixture。2026-12-12 已在 home-ubuntu 完成 50k 与 250k pilot；其后在父调度确认 50k 基本 native/MAT 语义门禁并单独授权 CPU 窗口后，已完成约 10 GB full 生成。不能把 pilot 拟合当作性能结论。

## 固定依赖与源码依据

选 H2 `2.3.232`，tag 指向 commit `2e46a1c9680089098d756435ae94193ee72c1334`。Maven Central [JAR](https://repo.maven.apache.org/maven2/com/h2database/h2/2.3.232/h2-2.3.232.jar) HEAD 和远端实际下载大小为 2,651,157 bytes；[公开 SHA-256 sidecar](https://repo.maven.apache.org/maven2/com/h2database/h2/2.3.232/h2-2.3.232.jar.sha256) 与下载计算值均为：

```text
8dae62d22db8982c3dcb3826edb9c727c5d302063a67eef7d63d82de401f07d3
```

许可证/第三方材料按 [H2 license](https://h2database.com/html/license.html) 与固定发布包保留；H2 是开发期生成工具，不进入 Rust 产品。没有下载 438 MB 的 Renaissance JAR。

源码核查：

- [ConnectionInfo](https://github.com/h2database/h2database/blob/2e46a1c9680089098d756435ae94193ee72c1334/h2/src/main/org/h2/engine/ConnectionInfo.java) 的 `mem:` 分支设置非持久模式；[Store](https://github.com/h2database/h2database/blob/2e46a1c9680089098d756435ae94193ee72c1334/h2/src/main/org/h2/mvstore/db/Store.java) 只在有数据库文件路径时配置 fileName。
- [JdbcPreparedStatement.setString](https://github.com/h2database/h2database/blob/2e46a1c9680089098d756435ae94193ee72c1334/h2/src/main/org/h2/jdbc/JdbcPreparedStatement.java) 进入 H2 ValueVarchar/ValueNull，而非应用只持有一份填充数组；[官方 in-memory 说明](https://h2database.com/html/features.html#in_memory_databases) 定义 named memory DB 与 DB_CLOSE_DELAY。
- [DaCapo 固定 H2 配置](https://github.com/dacapobench/dacapobench/blob/v23.11-MR2-chopin/benchmarks/bms/h2/h2.cnf) 的 small/default/large/vlarge 分别 scale 2/16/128/256，含事务次数与 iteration cleanup；但没有直接的“10 GB、加载完成后停住”入口。[Renaissance](https://renaissance.dev/) 也不能仅靠 Xmx 控制 dump 大小。因此选直接 JDBC 加载/commit 屏障，仍使用真实引擎、事务和索引。

## 数据、阶段和精确 oracle

实现：[H2LargeLoad.java](large-generation/H2LargeLoad.java)、[pilots.py](large-generation/pilots.py)。Java 源 SHA（两个 pilot 与 full 候选相同）：

```text
dc88cf43a7b55ca4555a39212f957128e8a02e6f8a9a293519f50bc0613b1718
```

JDBC URL 固定 `jdbc:h2:mem:heapbench;DB_CLOSE_DELAY=-1`，只在同进程嵌入使用，不开 TCP 服务。表：

```sql
CREATE TABLE BENCH_ORDERS (
  ID BIGINT PRIMARY KEY,
  CUSTOMER_ID BIGINT NOT NULL,
  STATUS VARCHAR(8) NOT NULL,
  DISPLAY_NAME VARCHAR(64) NOT NULL,
  AMOUNT BIGINT NOT NULL,
  CREATED_MILLIS BIGINT NOT NULL,
  PAYLOAD VARCHAR(4096)
);
CREATE INDEX ORDERS_CUSTOMER_STATUS
  ON BENCH_ORDERS(CUSTOMER_ID, STATUS);
```

行 ID 为 `[0,N)`，customer=`id%100000`，status 在 NEW/PAID/SHIPPED/DONE 间循环，display_name=`customer-<id>`，created_millis=`1700000000000+id`。第 0/1 行 amount 为 signed long MAX/MIN，其余等于 id。每 64 行的第 0 行 payload 为 NULL，其余为**唯一、固定 4096 字符 ASCII VARCHAR**：前缀包含固定宽度 row ID，剩余由固定 seed `0x5eed20261212` 的整数混合序列产生。完整算法在代码中，避免依赖外部 Random 版本或不稳定数据库随机函数。

PK 与二级索引在 load 前创建、随后真实维护；每 512 行 executeBatch+commit，不保留应用侧 row 列表。没有改 H2 实现、没有用一个大数组伪装引擎存活数据。大部分 bytes 仍是 VARCHAR backing data，之后必须报告对象/边密度；该形状不能代表所有“10 GB”堆。

**捕获阶段固定**：全部 batch 提交 → `load()` 返回，移除 loader-local payload/batch 栈 → 关闭语句与 result set → SQL oracle 成功 → 保留一个 JDBC connection → ready.json → `HotSpotDiagnosticMXBean.dumpHeap(path,true)`。不是任意 sleep 后取样。实际 GC log 记录 `Pause Full (Heap Dump Initiated GC)`；250k pilot 从 1463M 到 1071M。捕获 live=true、正常 G1 GC，不使用 Epsilon/无限保留垃圾、不自动开启 OOM dump。

SQL oracle 的精确值：

- count=N、min_id=0、max_id=N−1；NULL payload 行数为 `ceil(N/64)`。
- ASCII payload 字符和为 `(N-ceil(N/64))*4096`。
- amount min/max 为完整 long extrema；SUM 精确为 `N*(N-1)/2-2`，由 BigInteger 与 H2 decimal 聚合核对。

SQL 行数不等于 HPROF 对象数，不预先假定内部 Value 对象一行只有一个或唯一 extrema 堆对象。后续 MAT/native 要对实际对象/边/类统计核对；当前只完成 SQL 与 HPROF header/size/SHA gates。

## 远端 pilot 已完成

环境：home-ubuntu，OpenJDK/javac `21.0.13.1+2-1-24.04.1-Ubuntu`。只在父调度显式释放 remote CPU 后运行；没有同时 MAT/native。数据与完整日志全部保留于：

```text
/root/heapdump-rs-validation/20261212/large-generation/
  h2-2.3.232.jar
  source/H2LargeLoad.java
  source/pilots.py
  pilot-50000/heap.hprof
  pilot-250000/heap.hprof
  pilot-summary.json
```

各 pilot 的 capture.json 有 oracle、schema、阶段、JDK flags、live、before/after 内存；result.json 有文件与源/JAR SHA；GC/time/memory.csv/sha256.json 保留原始证据。本地只取回约 140 KiB 小型元数据，[evidence](large-generation/evidence/home-ubuntu-20261212/pilot-summary.json) 中没有复制 HPROF 或 JAR；其中 source/ 保存**实际执行版本**，当前 driver 仅另加 full 目录命名支持。

| pilot | HPROF bytes | NULL rows | payload chars | amount SUM | time wall / peak RSS |
|---|---:|---:|---:|---:|---:|
| 50,000 | 242,407,538 | 782 | 201,596,928 | 1,249,974,998 | 1.23s / 757804 KiB |
| 250,000 | 1,182,518,305 | 3907 | 1,007,996,928 | 31,249,874,998 | 6.55s / 2971260 KiB |

这些是**生成与捕获**时间/RSS，不是 MAT 或 Rust 分析时间。两个 extrema、header `JAVA PROFILE 1.0.2`、id width 8、全量文件 SHA gates 均成功；Java self-test 也通过。两个原始 dump SHA：

```text
a7be7684844866b2c4265163ef1b2d0200280bc7c5a3dbb9852e7ced86c2245b  pilot-50000/heap.hprof
00de161983ddf462c34e769a2622c77f2af07e3b3ef7f430e50e3c578e94c2d5  pilot-250000/heap.hprof
```

两 pilot 连同下载/编译/self-test 共 11.80s，执行完即释放远端 CPU。当时全量捕获尚未启动；之后一次 full 的实际结果见本文末尾。

## Full 候选与资源约束

两个实际点得到 slope `4700.553835 bytes/row`、intercept `7379846.25 bytes`。以十进制 10,000,000,000 bytes 为目标，向下取整到 10k 行：

- **N=2,120,000、payload=4096、同 seed/schema/index/捕获阶段**。
- 预计 HPROF `9,972,553,976 bytes`，约 9.97 GB / 9.29 GiB。
- 精确 SQL oracle：NULL 33125，payload chars 8547840000，max_id 2119999，amount SUM `2247198939998`，min/max 完整 long。
- post-live-dump used heap 两点外推约 `9,550,651,923 bytes` / 8.90 GiB。它不是 peak RSS；250k G1 committed heap 约 4 GB、RSS 约 2.83 GiB，不能把任何一种容量直接线性当峰值。

JVM flags 固定：`-Xms512m -Xmx20g -XX:+UseG1GC -XX:+UseCompressedOops -XX:+UseCompressedClassPointers -XX:+CompactStrings -XX:-UseStringDeduplication`，保留 GC 日志。不预触碰完整 20 GB heap。最大 Java heap 是上限，不保证产出大小或峰值 RSS。

driver 在启动前要求 disk≥80 GiB、MemAvailable≥26 GiB；运行每 0.5 秒观察，只约束自己进程组，遇 MemAvailable<6 GiB、Java RSS>26 GiB、swap 相比启动增长>2 GiB、disk<80 GiB 或 900s deadline 则终止并保留全部产物。生成时不运行 MAT/native，生成进程退出且资源恢复后再分析。小样本成功不能排除 full OOM/超时。

full.py 只接受本次拟合的 2120000 行，验证原 pilot、相同 Java 源 SHA 和 JAR SHA，不会由 pilots.py 自动启动。成功后还要求**实际 HPROF 在 8–12 十进制 GB 内**；超范围保留而不静默重新生成/改标签。运行入口见 [README](large-generation/README.md)，执行前父调度已确认 50k 基本语义门禁并单独开放 full CPU 窗口；本任务未绕过该 gate。


## Full 实际生成结果（一次，未重试或 resize）

实际源文件：

```text
/root/heapdump-rs-validation/20261212/large-generation/full-2120000/heap.hprof
9974245298 bytes（约 9.974 GB / 9.29 GiB）
SHA-256 b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597
```

N=2120000、同一 Java 源/JAR/seed、4096 ASCII VARCHAR 与索引，实际大小落在
8–12 十进制 GB 内。SQL count/id-range、NULL=33125、payload chars=8547840000、
long extrema、SUM=2247198939998 全部通过。live HPROF header 为 JAVA PROFILE
1.0.2、8-byte IDs；完整文件 SHA 已计算并记录。仅生成，不与分析器并发。

- load 32.94s、live dump 11.58s；`/usr/bin/time` Java wall 47.86s。
- time peak RSS 15123736 KiB（约 14.42 GiB）；Java 自报 VmHWM
  15124588 KiB，二者相差 852 KiB，原因未单独测量，两个读数均原样保留。
- post-live-GC heap used 9510588656 bytes（约 8.86 GiB），不是 peak RSS。
- 0.5s monitor 观察到最低 MemAvailable 31145377792 bytes（约 29.0 GiB），
  全局 swap 最大约 115 MiB，相比启动增长约 3.1 MiB，未达到保护阈值。
- 结束只读 disk free 快照 422766878720 bytes（约 393.7 GiB）。
  time 的 process Swaps=0；不能把全局 swap 增量断言为本进程换出。

[完整小型元数据](large-generation/evidence/home-ubuntu-full-20261212/full-2120000/result.json)、
[time](large-generation/evidence/home-ubuntu-full-20261212/full-2120000/workload.time.txt)、
[memory.csv](large-generation/evidence/home-ubuntu-full-20261212/full-2120000/memory.csv)、
[资源汇总](large-generation/evidence/home-ubuntu-full-20261212/verified-resources.json)
已归档，本地未复制约 10 GB HPROF。所有 pilot 和 full 产物远端保留，CPU 完成后
立即释放。生成时间不是分析性能，当前工作没有运行 full MAT/native benchmark。
父调度之前的 50k 语义门禁是基本对象/字段验证，不等于 full 的 4096 字符内容、数组、
引用、路径和 dominator 已验证；后续由独立分析窗口继续。
