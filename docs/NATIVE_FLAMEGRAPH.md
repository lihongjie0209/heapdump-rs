# Native CPU 火焰图：冻结 6ef8d8a

本轮找到两个可操作的 CPU 热点：**字段查询每对象清零 1 MiB 临时读缓冲**，以及**导入反复把地址查成 dense ID**。不需要优先更换 LT。内存方面存在完整导入 facts、原始边索引和过滤后分析图的构建缓冲重叠；应先缩短这些缓冲的生命周期，再考虑更大的流式导入改造。

这是对冻结版本的诊断，没有修改产品或把候选优化结果写成已经兑现的收益。独立验收此前看到大样本导入约 5.10s、RSS 564668 KiB，但 NULL 字段计数约 30.8s，对照旧存储同一验收窗口约 2.06s；查询退化必须和导入改善同时呈现。本轮 perf 查询 19.91s 是另一窗口的诊断数据，不能据此声称优化或恢复了查询性能。

## 可交互火焰图和采样证据

- [导入 SVG](../tools/profiling/native/evidence/20261212/import/flamegraph.svg)、[folded stacks](../tools/profiling/native/evidence/20261212/import/stacks.folded)、[self](../tools/profiling/native/evidence/20261212/import/perf-self.txt)、[inclusive](../tools/profiling/native/evidence/20261212/import/perf-inclusive.txt)。
- [NULL 查询 SVG](../tools/profiling/native/evidence/20261212/null-count/flamegraph.svg)、[folded stacks](../tools/profiling/native/evidence/20261212/null-count/stacks.folded)、[self](../tools/profiling/native/evidence/20261212/null-count/perf-self.txt)、[inclusive](../tools/profiling/native/evidence/20261212/null-count/perf-inclusive.txt)。

在浏览器打开 SVG，鼠标悬停显示栈权重，点击放大，搜索定位函数。图宽表示 `cpu-clock:u` 的**采样 period 权重**，单位 sampled user CPU ns；不是墙钟比例，不是分配字节，不是 I/O 时间。inclusive 包含子调用，不能相加。self 指令范围互不重叠才可求和。

固定输入：

| 项目 | 指纹或位置 |
|---|---|
| 冻结产品 source | `6ef8d8a`；完整 commit 见 [源码片段](../tools/profiling/native/evidence/20261212/frozen-source-excerpts.json) |
| 冻结二进制 | `/root/code/heapdump-rs/var/native-6ef8d8a/heapdump` |
| 二进制 SHA-256 | `d059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41` |
| dump | `/tmp/heap-independent-validation-20261212/large.hprof`，71,374,818 bytes |
| dump SHA-256 | `f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273` |
| NULL 查询 DB | `/tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/heap.heap` |
| 采样器 | `/usr/lib/linux-tools/6.8.0-155-generic/perf`，version 6.8.12；避开 WSL `/usr/bin/perf` wrapper |
| 事件 | `cpu-clock:u`，199 Hz，DWARF 8192 bytes，256 mmap pages；workload 用 taskset 固定 CPU 0,1 |
| FlameGraph | [Brendan Gregg 仓库](https://github.com/brendangregg/FlameGraph)，commit `41fee1f99f9276008b7cd112fca19dc3ea84ac32`；两个 Perl 脚本头声明 CDDL-1.0，license 为 `docs/cddl1.txt` |

原始 perf.data 留在本 worktree 的上述 evidence 子目录，分别约 5.1 MB、33.0 MB，不提交二进制 trace。两次都有 `Total Lost Samples: 0`。具体 argv、系统信息、时间、trace 和 artifact SHA 在各目录 capture.json、workload.time.txt、sha256.json。SVG/folded/report 是实际 perf 数据导出，没有生成示意栈或虚构热点。

| 实际 workload | wall | user | system | peak RSS | 样本数 / lost |
|---|---:|---:|---:|---:|---:|
| fresh import | 4.68s | 3.04s | 1.48s | 564772 KiB / 551.54 MiB | 596 / 0 |
| NULL count | 19.91s | 19.68s | 0.21s | 9320 KiB / 9.10 MiB | 3903 / 0 |

NULL 查询为 `SELECT count(*) AS value FROM ScaleFixture$Node n WHERE n.payload = null`，实际结果 `984375`，scanned_rows `1000000`，没有截断。导入输出 370559645-byte 自包含文件，source SHA 保持一致。文件大小与独立验收略有差异来自目录元数据，不是声明压缩收益。

## Top 3 与逐个 A/B 顺序

### 1. 字段查询：先消除每行 1 MiB 初始化

本次 NULL 查询 **88.34% self 用户态样本**位于 libc `0x1894ca`。它并非 LRU 移动，也不是假定的文件拷贝；[实际反汇编](../tools/profiling/native/evidence/20261212/null-count/libc-hot-address.txt) 是 `rep stos %al,%es:(%rdi)`，属于填充内存的路径。

调用链为：

```text
NativeSource::property
  → all_fields
  → SnapshotView::field_values
  → compact::read_fields
  → Reader::u8
  → BufReader<R>::read
  → libc memset / rep stos
```

[BufReader 反汇编](../tools/profiling/native/evidence/20261212/null-count/bufreader-annotate.txt) 在 `0x5225f2` 读取 buffer capacity 到 r14；`0x522679` 将填充值 esi 清零，`0x52267b` 令 rdx=capacity，`0x52267e` 调用 `memset@GLIBC_2.2.5`，随后才调底层 Read。perf 栈中返回位置 `BufReader::read+0xa3` 正好对应这次 memset。说明是首次读时初始化 buffer，而不是把分配调用误认成 alloc_zeroed。

[read_fields 反汇编](../tools/profiling/native/evidence/20261212/null-count/read-fields-annotate.txt) 在 `0x51773c` 分配 `0x100000` bytes，`0x51778c` 保存 capacity，随后为首个 record tag 调 Reader::u8。冻结源码 [Reader::new](../crates/heap-parser/src/reader.rs) 对每个 lazy read 使用 1 MiB BufReader；[read_fields](../crates/heap-parser/src/compact.rs) 每次创建这个 Reader。源代码行会随优化变化，冻结版片段见前面的 JSON。

百万 Node 一次字段计数因此产生约 `1,000,000 × 1,048,576 = 1,048,576,000,000` bytes、约 **0.954 TiB** 的 buffer 初始化写入。这是调用次数和容量推导出的内存流量，不是硬件带宽计数器实测。SectionReader 仍限制在对象 payload/read_end，并非读了 1 TiB HPROF；查询 RSS 小也不意味着内存写流量小。

`all_fields` inclusive 92.95%、`read_fields` 92.57% 是这条链的嵌套视角，不能再加到 88.34%。仅 4.48% inclusive 落在 `find_object`；因此此前只读推断“先去二分”的顺序需要服从此次测量。

**第一项最小 A/B**：仅 lazy read 使用按对象 payload 有界的小 buffer 或可复用缓冲，scan 的 1 MiB 顺序缓冲保持不变；保留 record/tag/address/length 校验。先保持完整字段解码和 exact Scalar 语义，避免同时修改多项。验收是 NULL/long extrema/字段链/数组/String 结果完全一致，交错至少三轮真实 CLI 测量，重采样确认 memset 大块消失。之后再分别实施首段 `__dense` 复用、按字段 layout offset 解码，不能预支速度收益。

### 2. 导入：复用地址解析，减少重复 HashMap lookup

导入 self 中 `write_snapshot` 49.50%、独立 `HashMap::get` 23.32%、`contains_key` 2.01%、`insert` 1.85%。不能把 writer self 一概叫“序列化”，大量 lookup 已内联其中。

[writer 指令采样](../tools/profiling/native/evidence/20261212/import/writer-annotate.txt) 的前八个热点落在四组重复的 SwissTable control-byte SIMD probe / key 比较循环：`pcmpeqb`、`pmovmskb`、间接 key load 和 `cmp`。这些选定指令合计 238/596 = 39.93% 全部用户态样本；与独立 HashMap::get 的 139/596 = 23.32% self 不重叠，合计 **63.26%**。这是确定指令位置的归因，仍不是“63.26% 墙钟可删除”；hashmap 必须保留某种地址映射，粗粒度 inlining 也限制了源阶段划分。

冻结 [writer](../crates/heap-snapshot/src/writer.rs) :184 起建地址 map，第一遍 counts 对两端 get 后又 contains_key，第二遍填原始 CSR 再 get，两端在强引用图构建中再次 get。应优先把每条边的 source/target dense 解析一次复用，避免重复 probe；再单独比较数值键 hash 策略。保留 dangling 原始边、两种引用策略、平行边和 root 语义，不能以丢失数据换速度。改变 hash 或扩大临时 dense-pair 缓冲都有内存权衡，需与第 3 项一起验收。

**第二项 A/B**：先独立复用第一遍 lookup 返回值、消除同遍重复 contains；再比较跨阶段解析复用，不一次混入 codec、算法或布局改造。验收同一 dump、相同 source hash/对象/边/analysis 结果、单线程 affinity、交错重复，报告 wall/user/system/RSS 和 DB bytes。LT 当前 dominators self 2.01% + eval self 1.34%，inclusive 约 3.52%，没有证据支持优先重写 LT。

### 3. 导入内存：缩短 raw CSR / filtered graph 临时缓冲重叠

实际 peak 为 551.54 MiB，未达到用户约 300 MiB 的目标。下面是**长度乘实际 ABI size 的容量参考**，不是实测 live allocation，也不能直接相加当作某一阶段 RSS。[layout.json](../tools/profiling/native/evidence/20261212/layout.json) 的 size_of 独立小程序测得 ObjectFact 80、EdgeFact 40、Option<u32> 8、Option<u64> 16 bytes；[container-facts.json](../tools/profiling/native/evidence/20261212/container-facts.json) 读取新文件目录得到 1,048,099 objects、4,120,466 edges，其中 703 dangling target 不进入 inbound / analysis。

| 构建数据 | 长度口径 MiB | 生命周期 / 含义 |
|---|---:|---|
| CompactDump ObjectFact | 79.96 | scan 后整体交给 writer，非所有字段对象常驻 |
| CompactDump EdgeFact | 157.18 | scan 后整体保留，Vec capacity 可能更大 |
| 排序 ObjectFact 引用 | 8.00 | writer 另建 Vec<&ObjectFact> |
| 原始 CSR offsets + edge ordinals | 78.86 | 两方向，保存所有参考边；已写盘后可释放/复用 |
| 原始 CSR cursor clone | 15.99 | 只在填充邻接表时需要 |
| dense addresses + sizes | 15.99 | 分析图额外复制两列 |
| strong CSR offsets + cursor clone | 31.99 | 每方向 offset 与填充 cursor |
| strong pair 暂存 | ≤31.44 | 以全部 E 为上界，不是实际 strong 数量/Vec capacity |
| strong CSR bodies | ≤31.44 | u32 两方向，以全部 E 为上界 |
| dense output arrays | 24.99 | Option idom / Option retained / bool reachable |

地址 HashMap bucket/control 容量、Vec spare capacity、LT 临时数组、metadata、allocator padding/驻留与文件读缓存未包括在这张表。HashMap 成本必须单独估计或测量，不能把表中差额称为 HashMap 实测。当前不是 DuckDB/C++ 缓存，也没有证明某个高水位都仍然活跃；这里没有阶段 RSS 时间线或 heaptrack 分配轨迹。

生命周期顺序是：scan 留住 facts → writer 排序/map/原始 CSR → 序列化 raw 索引 → 再建 strong CSR、pairs 和 cursor → LT 与 dense 输出。当前源码没有在 raw 索引写完之后明确释放上述 raw vectors；旧 cursor 被新同名变量 shadow 也不等于显式 drop。应先用限定作用域/显式释放缩短临时数组活跃区间，或复用 scratch；考虑消费 CompactSnapshot 而非整个 dump 长期借用，让已写 facts 不再被迫保留。并不是移除双向图、丢弃弱边或不做 retained 分析。

**第三项 A/B**：只提前释放已落盘且不再使用的 raw CSR/cursors；用实际峰值和阶段 VmRSS 验证，不能直接承诺下降表中所有 MiB。随后考虑按 snapshot 消费、packed EdgeFact 和外排/streaming，属于更大改造。保持回滚、取消、源删除可查、损坏文件报错测试。

## 复跑与限制

工具：[capture.py](../tools/profiling/native/capture.py) 捕获 workload，单命令 timeout 180s、fresh import 拒绝覆盖文件；[render.py](../tools/profiling/native/render.py) 导出实际栈与交互图。该目录仅开发工具，无运行时依赖或产品修改。Python 工具 `py_compile` 通过；布局程序使用已经构建的 model rlib 编译，不构建/替换冻结产品。

```sh
python3 tools/profiling/native/capture.py \
  --binary /root/code/heapdump-rs/var/native-6ef8d8a/heapdump \
  --dump /tmp/heap-independent-validation-20261212/large.hprof \
  --database /tmp/new-profile/import.heap --output /tmp/new-profile/import --mode import

python3 tools/profiling/native/capture.py \
  --binary /root/code/heapdump-rs/var/native-6ef8d8a/heapdump \
  --dump /tmp/heap-independent-validation-20261212/large.hprof \
  --database /tmp/heap-native-validation-6ef8d8a-20261212/02-large-0/heap.heap \
  --output /tmp/new-profile/null-count --mode null-count

# FlameGraph clone 放 ignored references/；核对上表固定 commit 和 license。
python3 tools/profiling/native/render.py /tmp/new-profile/import --flamegraph references/flamegraph
```

- 冻结二进制有符号表，无 .debug_* 源行信息；内联阶段不能全部拆开。导入很多栈在 SnapshotFile::create 上方以 0xffffffffffffffff 截断，SVG 保留未知帧，没有补造调用栈；被采到的 leaf / 指令热点仍可使用。
- `cpu-clock:u` 没有 kernel、off-CPU 和 I/O 等待。本次导入 system 1.48s 很明显，不能用 user 火焰图解释所有 wall；后续应单独调查小 write、缺页和文件复制/flush，禁止直接归因到某一种 syscall。
- 仅一次 import、一次 NULL 的诊断采样；无 cold-cache 控制，没有硬件内存流量计数器、没有同步 phase/RSS allocation trace。性能目标约 3s / 300 MiB 和相对 MAT 2–3× 尚未达成或全面证明；历史 MAT 7.339s 只说明为何约 3s 是目标，不是本轮同时测得的对照。
- SQL refs 已全局边顺序分页，但 QuerySource::scan 不接 WHERE 约束，简单 source/target predicate 仍 O(E) 扫描。后续可下推到 outbound/inbound，并保留全局 edge ordinal 与分页顺序；本轮没有其火焰图，不给耗时占比。
