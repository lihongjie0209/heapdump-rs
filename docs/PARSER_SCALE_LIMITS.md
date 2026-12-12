# Compact parser：约 10GB 输入前的规模审查

日期：2026-12-12。性质：**只读源码审查**，没有产品修改、构建、基准或 10GB 实测。这里的内存公式是现有结构的长度/容量核算，不是 RSS 预测或性能结论。当前资源由协调者另行记录；本文不将可变的 available RAM 当作固定容量承诺。

## 结论

文件大小不能直接推导 parser 所需内存：大型 primitive payload 可以按位置跳过，但大量小对象或高引用密度会放大完整 facts 的内存。当前 parser 仍返回全量 `CompactDump`，没有外排、按 snapshot 交付或内存预算。对公开约 10GB dump，应先取得对象/引用密度及布局信息，按资源上限制定试验，再运行比较；不能从百万 Node 的结果外推为“任意 10GB 可运行”。本轮不实现预检。

## 当前扫描与内存生命周期

代码位置：[compact.rs](../crates/heap-parser/src/compact.rs) 的 `scan_file_with_control`、`RawSnapshot`、`scan_heap`、`resolve_snapshot`；[compact.rs 共享类型](../crates/heap-model/src/compact.rs) 的 `CompactDump`、`ObjectFact`、`EdgeFact`。

1. 顺序 scan reader 为 1MiB，独立 metadata symbol reader 为 8KiB。小 lazy page buffer 的优化属于查询，不会消除完整 import facts 的内存。
2. 首遍把各个 heap dump/分段快照积累进 `Vec<RawSnapshot>`：所有对象位置、object-array 的非空引用、类/roots metadata 均保留。
3. 读到文件尾后才遍历 raw snapshots 做 `resolve_snapshot`。解析实例 schema、补实例/类引用后，将已完成的 compact snapshot 移入输出 Vec。对象/边 Vec 通过移动转移，没有刻意克隆一整份；但已完成输出、尚未处理 raw snapshots 和当前 metadata 仍同时存活。
4. 因此 parser 返回前的最终 facts 按 **所有 snapshot 的 N/E 总和** 常驻，而不是按最大的一个 snapshot。多个 HPROF segment 是同一 snapshot 的切片，不是释放内存的批次。
5. metadata 也不全为常数：UTF8 地址索引、类/展开 layout、roots、frames、trace frame IDs、thread metadata 全部有内存成本。大多数实际类级数据较小，但没有总量限制。

### Facts 内存口径

现有独立 ABI 检查记录在 [NATIVE_FLAMEGRAPH.md](NATIVE_FLAMEGRAPH.md) 及其链接的 layout.json：64 位被测构建 `size_of::<ObjectFact>() = 80`，`size_of::<EdgeFact>() = 40` bytes。磁盘 object/edge 固定记录大小不是这个内存大小。

令 `CN = Σ objects.capacity()`，`CE = Σ edges.capacity()`，则仅 backing allocations 为：

```text
M_facts_capacity = 80 * CN + 40 * CE bytes
M_facts_length   = 80 * N  + 40 * E  bytes   （长度口径下限，非实际 capacity）
```

不含 Vec/metadata 结构本身、allocator 管理/对齐、暂时 realloc 双份、writer 的地址映射/CSR/LT/其他 staging。Vec growth 的实际 capacity 必须记录，不能把 `len` 当作 `capacity`；常见增长策略可有接近倍增的余量，但这不是 Rust API 保证的硬上界。

| 示例（全部 snapshot 合计） | 仅 facts 的长度口径 |
| --- | ---: |
| N=20,000,000，E=80,000,000 | 4,800,000,000 bytes，约 4.47GiB |
| N=40,000,000，E=160,000,000 | 9,600,000,000 bytes，约 8.94GiB |

已记录百万 Node 输入为 71,374,818 bytes、1,048,099 个总对象、4,120,466 条引用。它的 facts 长度口径为 248,666,560 bytes，约为输入的 3.48 倍。**若仅作相同密度的线性算术示例**，decimal 10GB 输入对应约 34.8GB（32.4GiB）的 facts，未计容量余量及后续阶段；这不是对任何具体公开 dump 的估计。primitive-heavy 输入可能与此相差很大。

协调者记录的当前 WSL available 约 9.6GiB、swap 接近用满，只能作为当时的资源背景；上述第二行甚至不含 writer 就已接近该空间。不得据此无上限启动。

## Primitive 与 object arrays 的区别

代码位置：`scan_heap` 的 0x22/0x23 分支；[reader.rs](../crates/heap-parser/src/reader.rs) 的 `require_elements` / `skip` / `seek`。

- **Primitive array**：检查 `length * element_width` 和当前 record 边界后，seek 跳过 payload；scanner 不建立同长度 value Vec 或字符串数组。因此一个很大的 byte[] 不等于同大小 parser payload allocation。其位置/长度/type 保存在一个 ObjectFact 中。
- **Object array**：必须逐槽读取 4/8-byte ID；空槽不存 EdgeFact，非空槽每个生成一条边，平行边保留。即使全为空，扫描时间仍是 O(array_length)，但边内存接近零；若非空密集，则 E 与槽数同步增长。
- 实例引用还包含字段引用和隐式 class 引用；Class 的 static/loader/super/其他元数据引用也计入 E，不能只数 Java 业务字段。
- 原生容器仍复制完整 HPROF 并验证 hash，CLI 也有 fingerprint 阶段。因此 primitive payload 的 parser seek 快，不代表完整 import 可以不读取/保存这些 bytes；比较必须包含完整流程及内嵌原始内容的磁盘空间。

## 格式范围：总 10GB 与单个 u32 record 不同

代码位置：`scan_file_with_control` 中 `u32` length 转 `u64`、checked end，`scan_heap` 的元素计数/record limit；Reader 的 `ensure`。

- 文件位置、对象位置和 payload 长度使用 u64；文件超过 4GiB 本身不触发 32 位 offset 截断，10GB 在这些位置类型范围内。
- 顶层 HPROF record length 是格式本身的 u32；大型 HPROF 应由多个合法 record/HEAP_DUMP_SEGMENT 组成。
- 本实现不允许一个 heap 子记录越过所属顶层 record。声明数组 payload 大于该 record 剩余长度会严格拒绝，不能把“总文件 10GB”误解为单 record 可以声明 10GB。若某个 JVM/工具对超大单数组采用不同扩展，应单独取得格式样本与支持声明。
- Java 数组元素数量和引用宽度不由文件总大小决定。未知无长度 heap tag 仍报 UnsupportedHeapTag；格式不支持与资源不足应分开记录。

## 复杂度与潜在慢路径

通常对象/引用扫描不具有按 N/E 的固有 O(N²) 算法，但存在以下放大项：

| 路径 | 当前工作量 | 大规模含义 |
| --- | --- | --- |
| 对象排序 | `sort_unstable_by_key(address)`，一般 O(N log N) | 原地，不额外复制全图；仍有搬动较大 ObjectFact 的时间 |
| dangling 检查 | 每条 edge 在排序 objects 中 binary_search，O(E log N) | 重复查同一 target 也重复执行；是很大 E 的时间项 |
| 实例 layout | 每实例一次 payload 长度 fold，再逐字段读取/跳过 | O(总实例字段数量)，类字段很多时常数增加 |
| 类展开 | 每个 class 重新遍历全部 ancestors，并复制展开字段 schema | 极深 C 类链可退化到 O(C²) ancestor 访问/布局增长；cycle 会报错，但没有深度预算 |
| metadata 符号 | BTreeMap lookup + 独立 8KiB reader 的随机读取 | P1 已减少过读，不等于无限量 metadata 无成本 |

类/继承展开放大在恶意或异常生成类图中尤需留意，不能把百万实例同一简单类的结果推广到百万不同类。

## Resource fail-fast 与取消缺口

1. 对象、边、roots 和 trace Vec 使用普通 push，没有 parser 全局 N/E/内存字节预算；大分配失败可能走 allocator abort 或 OS OOM kill，而不是可恢复 ParseError。`Reader::bytes` 单次分配使用 try_reserve，不等于全部集合都可恢复。
2. 虽然 UTF8 文本不全部常驻，单个 UTF8 record 仍由 `Reader::bytes(len)` 一次分配/读取 payload；没有独立 symbol/record 字节上限。metadata resolution 解码大名称时还可同时有 byte buffer 和 String。顶层合法 u32 length 的上限很大，实际 JVM 常见短符号不能代替资源防线。
3. Snapshot 的 dense-u32 容量限制由后续 writer 检查；parser 在此之前已可能构造庞大 facts，不能将它视作内存 fail-fast。
4. scanner 在每 1024 heap record、每 4096 object-array 槽、每 1024 resolved object、class 边界及顶层 record 检查取消。std 对象排序、全 E dangling filter、大 UTF8 read_exact、单 class 深链/字段展开内没有等价周期检查，极大或异常输入可能出现长取消延迟。
5. 普通段尾截断/元素长度越界会在读取/seek 前检测，不会按声明的 primitive 长度直接分配同大小数组。这是格式防护，不能替代事实集合的内存预算。

## 对具体 10GB 比较计划的建议

- 先确认公开数据许可、实际解压大小、格式与 snapshot 数量；如果只知道压缩包大小，不据此估算。
- 取得或安排**不建立 facts 的计数预检**，至少记录 N、非空引用/上界、object/primitive array 分布、class/layout/roots 数量及最大 record；本次没有该预检实现。
- 根据真实 capacity/阶段结构预留 OS 与 writer 分析空间，配置独立进程/cgroup 的 memory/swap/time/disk 上限，先明确超限终止与保留证据策略。不要为了获得“成功”而耗尽宿主内存/swap。
- 若数据超出当前全量 facts 预算，诚实记录当前原生路径 resource-limited；下一步应 snapshot 流式交付、外排/紧凑 spool 或预算化构建，而不是依赖偶然的 primitive-heavy 输入证明全面扩展性。
- 正式比较记录完整 import、后续 query、原 dump+所有索引/容器磁盘、peak RSS 和引用/大小/不可达策略；无法完成的一方也保留限制/退出证据，不改称性能胜出。

本文没有实现预检、外排、资源开关或新的格式支持，也没有运行 10GB dump。已有百万规模数据和性能结论仍以独立报告为准。
