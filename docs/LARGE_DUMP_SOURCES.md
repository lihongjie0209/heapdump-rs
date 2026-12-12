# 约 10 GB 真实 HPROF：公开来源核查

核查日期：2026-12-12。**本轮没有确认一个同时满足“公开可下载、展开后 8–12 GB、真实应用、许可/出处可追溯”的 HPROF。** 不能据此开始下载一个来历不明的大文件，也不能把合成生成器的 10 GiB 结果写成真实生产 dump 的对照结果。这是“尚未找到符合条件的输入”，不是证明互联网上不存在。

本轮只查网页/源代码元数据、HEAD 和最多 32 字节的文件 Range；未下载大文件、生成 dump、运行解析或计时。MAT fixture 的 SHA 来自之前已经存在的固定源码 checkout，不是本轮重新下载整份 dump。

## 最有希望但未通过的真实应用线索

| 线索 | 原始出处与体积口径 | 下载/许可状态 | 判断 |
|---|---|---|---|
| Minecraft + C2ME-fabric #159 | [作者主动分享的故障报告](https://github.com/RelativityMC/C2ME-fabric/issues/159)：Minecraft 1.19、Spark 抓取；先用 16 GB heap，后重现改为 8 GB heap，作者称 7zip 下载约 1 GB | 两个 Drive 链接实际请求均 404；无精确压缩/展开 bytes、SHA、dump 独立许可或脱敏声明 | 真实应用且主动分享，但目前不可下载；8 GB heap 限制也不等于 HPROF 文件大小 |
| Hive metastore HIVE-13749 | [Apache Jira](https://issues.apache.org/jira/browse/HIVE-13749) 描述分析过 10 GB dump | 可见附件是导出的 Top Consumers HTML，不是 raw HPROF；没有核实到原始下载 URL/指纹 | 有真实事件记录，不能将分析报告当原始数据 |
| MAT importCamelInOxygen | 父调度在 [mat-dev msg00584](https://www.eclipse.org/lists/mat-dev/msg00584.html) 看到 6,719,753,673-byte / 110,991,221-object 的案例 | 本轮未核实原始 dump URL、许可或 SHA；且约 6.26 GiB，不在 8–12 GB 范围 | 性能文章/讨论线索，不是已取得数据 |

C2ME 两个**精确的原分享链接**：

- 原版：`https://drive.google.com/file/d/1ezZbEOXom5WnAq9X2GaB5hPuB2hg6-U7/view`
- 作者改用 8 GB heap 后的压缩版：`https://drive.google.com/file/d/1KAtEKs0KpNBKxrTTkNDElTKMNJ-eUA80/view`

本轮对两页做有界 metadata GET，均收到 HTTP 404；没有继续尝试下载、更换权限或联系作者。作者公开给维护者调试是明确的分享背景，但页面没有给通用数据再分发许可或“已脱敏/不含敏感数据”保证。

## MAT 上游：可以取得，但不是约 10 GB 真实应用数据

检查了已经存在的 MAT 固定提交 `61b76295aecbb137dbdd4d635c5b3f8c43db8274` 的 `plugins/org.eclipse.mat.tests/dumps/` 和 `TestSnapshots.java`。目录含小型 HPROF/gzip fixture，以及 IBM PHD/core；后两者不是我们当前解析器支持的 HPROF，不能混作输入。`download.eclipse.org/mat/snapshots/` 是 MAT 软件构建目录，不能因目录叫 snapshots 就当作 heap 数据仓库。[测试目录](https://github.com/eclipse-mat/mat/tree/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.tests/dumps)、[软件目录](https://download.eclipse.org/mat/)。

### 已验证可访问的 HPROF fixture

| 文件 | 压缩文件实际 bytes | 本地既有 gzip footer ISIZE | 访问检查 |
|---|---:|---:|---|
| `java_pid1884.0001.hprof.gz` | 935,006 | 522,836,448（约 498.62 MiB） | HEAD 200、Content-Length 935006 |
| `openjdk_jdk11_04_x64.hprof.gz` | 3,018,672 | 14,080,024（约 13.43 MiB） | HEAD 200；Range 0–31 返回 206、Content-Range `bytes 0-31/3018672` |

ISIZE 是 gzip footer 中**模 2^32** 的未压缩长度，不足以独立证明大型文件完整展开尺寸；多成员 gzip 也不能只由最后一个 footer 推导总长。本轮没有全量展开或 hash uncompressed stream。已有文件分别按需解压前 32 字节，均显示 `JAVA PROFILE 1.0.2` 与 8-byte IDs；远端第二文件 Range 返回 gzip magic `1f8b`。因此这些是可访问的小型回归候选，**不声称为生产应用 dump，也不冒充 10 GB 测试**。

稳定 raw URL：

```text
https://raw.githubusercontent.com/eclipse-mat/mat/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.tests/dumps/java_pid1884.0001.hprof.gz
https://raw.githubusercontent.com/eclipse-mat/mat/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.tests/dumps/openjdk_jdk11_04_x64.hprof.gz
```

本地既有**压缩文件 SHA-256**（不是解压后的 SHA）：

```text
ba7f14e41eba51492ba7f63e5521815f108b7fceb1fcf7402cf57c2429a10f60  java_pid1884.0001.hprof.gz
72dc850eb42a43a791de7d72b3c8457e7822a9eca0f67a6181902731e06e0c91  openjdk_jdk11_04_x64.hprof.gz
```

出处为 MAT 测试仓库，TestSnapshots 将第一文件标识为 AdoptOpenJDK HotSpot 11.0.4+11、第二为 OpenJDK 11.0.4；没有进一步确认生成它们的具体应用或工作负载。仓库 [LICENSE](https://github.com/eclipse-mat/mat/blob/61b76295aecbb137dbdd4d635c5b3f8c43db8274/LICENSE) 为 EPL-2.0 范围说明；本轮未看到 fixture 单独的数据许可或脱敏声明，不据仓库开源就推导其所有数据均已脱敏。

## 大小接近但不能当真实应用样本的来源

- [hprof-slurp](https://agourlay.github.io/hprof-slurp/) 展示 10.17 GiB / 232 million objects，表内是 `HeapFiller$Order` 等生成对象；未核实公开大 dump 下载 URL、文件 SHA 或独立数据许可。工具代码 Apache-2.0，不等于未发布 dump 的许可。
- [parttimenerd/hprof-analyzer README](https://github.com/parttimenerd/hprof-analyzer) 的 11 GiB 对应 HeapothesYs 16g，20 GiB 对应 HeapothesYs 28g，是 GC/heap 基准生成的负载；34 GiB 行标作 real-world，但在所查 README 没有原始文件 URL/校验和/数据分享声明。不能把这个 34 GiB 性能表当可下载 corpus，也不能把代码 MIT 许可当数据许可。
- [JOL 教程](https://mastertheboss.com/java/how-to-parse-large-java-heap-dumps/) 展示 `10386852301`-byte HPROF，描述大量 CustomPOJO cache；没有核实 raw dump 下载链接、校验和或许可。文中大小是作者展示，不是我们 HEAD 验证的资产大小。
- OpenJDK 的 [string density 工作目录](https://cr.openjdk.org/~shade/density/) 可访问，所查目录提供报告、补丁与 benchmark 程序，没有发现可直接下载的该规模 HPROF。研究中提到的客户堆 corpus 不能自动视为公开数据。

GitHub 公共 REST metadata 在本机返回 HTTP 403 rate limit；没有改用用户凭据、扫公开暴露的 actuator 服务或私有客户数据。公开文章里“能下载你自己的 dump”的说明也不是发布测试数据的授权。

## 生成备选：真实应用受控负载，而非伪造生产来源

首选备选是**固定版本 DaCapo 的 H2/Cassandra/Spring 等真实应用负载**，或 Renaissance 的真实框架/算法负载，使用标准 HotSpot 抓取。标签应为“真实应用/benchmark workload 的受控运行时快照”，不是“下载的生产故障 dump”，也不是继续把百万 Node fixture 扩大。

- [DaCapo 官方](https://www.dacapobench.org/) 明确以开源真实应用和非平凡内存负载为目标。[23.11-MR2-chopin release](https://github.com/dacapobench/dacapobench/releases/tag/v23.11-MR2-chopin) 给出 `https://download.dacapobench.org/chopin/dacapo-23.11-MR2-chopin.zip`；本轮 HEAD 返回 403，**未取得大小/SHA、不声称此入口当前可下载**。需由父调度决定使用上游明确提供的其他镜像或改选项目。
- [Renaissance](https://renaissance.dev/) 有各种 JVM 框架/应用负载；[下载页](https://renaissance.dev/download) 区分 MIT 与 GPL3 distribution。`https://github.com/renaissance-benchmarks/renaissance/releases/download/v0.16.2/renaissance-gpl-0.16.2.jar` 本轮 HEAD 成功重定向到 release-assets，HTTP 200，Content-Length **438,850,178**。这是**GPL3 benchmark JAR 的下载大小，绝不是 dump 大小**；未下载 JAR，未核实 SHA。稳定发布 URL 可以保留，不能保存临时签名重定向 URL 当长期来源。
- [HeapDL](https://github.com/plast-lab/HeapDL) 提供运行真实 Java 程序时抓取快照的参考方法；它不是现成的 10 GB dataset。其示例可能使用 Epsilon/累计保留对象，若采用会改变 GC 与可达性，不能默认为生产等价。开发工具 GPL-2.0 范围与我们 Rust 产品实现分开。

可复现方案的固定项与执行顺序（**本轮未执行**）：

1. 先固定 suite release/source commit、JAR SHA-256、其依赖/data license、JDK 完整版本和 JVM flags；确认所选 workload 的输入规模参数，不猜不存在的参数名。
2. 选可扩展的数据加载型工作负载，在阶段边界抓取，例如数据库加载完成且保持对象存活的时刻。记录数据 seed/输入 hash、迭代次数、抓取阶段；不能只在一个随意 sleep 后抓取后便称可复现。
3. 从较小真实 workload 验证抓取和 parser 支持，再调整数据规模。`-Xmx10g` 不是“生成 10 GB HPROF”的指令；实际文件可能更小、更大，或在抓取前 OOM。达到 8–12 GB 后才记录确切文件 bytes 和 SHA。
4. 使用 `jcmd <pid> GC.heap_dump <absolute-output.hprof>` 等标准方式，记录 live/all 与 GC 影响；[MAT 官方 acquiring 文档](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/tasks/acquiringheapdump.html) 列出抓取方式。先停应用并让系统回到稳定状态，再分别跑 MAT 和 Rust，避免与 10 GB 目标 JVM 同时争用内存。
5. 两边使用同一未压缩 SHA、同 reachable/weak/discard 策略、同分析工作和查询输出。先核对 histogram、代表对象字段/链路、retained，再测量。失败/OOM/预算终止也作为结果记录，不静默缩小样本或开启丢弃后继续比较。

这是可实施的路线，但尚未验证哪个配置恰好生成 8–12 GB，也不预估其 MAT/Rust 结果。若最终只有生成负载可用，应先向用户明确这一来源替换，再由父调度安排资源和实测。

## 本机只读资源快照与当前交付

本轮 df/free：rootfs 约 **5.6 GiB** free，cache 盘 `/mnt/wsl-cache` 约 **65 GiB** free；WSL RAM 15 GiB、available 约 9.6 GiB，swap 4 GiB 已使用约 3.7 GiB。它们是当时快照，不是资源预留。生成/下载/解压、两个分析器索引和原子发布临时文件可能同时占盘；不能只按 raw HPROF 10 GB 判断空间足够。更完整的执行与资源审批由 [父计划](LARGE_DUMP_BENCHMARK_PLAN.md) 管理。

交付状态：无合格 8–12 GB 下载输入，无大文件下载，无应用生成，无 MAT/Rust 大样本实测。已有明确失败原因、两个可访问的小回归 fixture，以及一个 HEAD 可达的真实 workload JAR 来源，供父调度选择下一步；不生成虚构基准数字。
