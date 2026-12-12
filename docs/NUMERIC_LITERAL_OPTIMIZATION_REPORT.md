# 数字常量缓存：火焰图驱动的查询优化

日期2026-12-13。最终产品代码837c78d，二进制SHA487e90686cee7101389d12b35504c66c6e2470bd28e5b8f8db97598940295868。基线010383b/SHAbaeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da。本轮只优化查询，不改变快照格式、索引、扫描范围或精度。

## 独立三对A/B

在home-ubuntu、CPU0/1，同一16946302855字节不可变数据库，来自约9.974GB生成H2堆。每次新进程，计时前全库SHA预热；六次前与最终共七次SHA，均为87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa。

查询完整扫描6266176条ValueBigint，筛选并投影MAX值与地址，没有COUNT/OBJECTS捷径。所有输出精确为address=12885736432/value=9223372036854775807，双nullcursor/truncatedfalse，完整data逐次相同。

| 配对 | 顺序 | 基线wall秒 | 候选wall秒 | 基线user秒 | 候选user秒 |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | AB | 3.58 | 3.01 | 2.6 | 2.11 |
| 2 | BA | 3.63 | 2.98 | 2.48 | 1.98 |
| 3 | AB | 3.59 | 2.99 | 2.65 | 1.98 |

中位wall **3.59→2.99秒，耗时降低16.71%**；user **2.60→1.98秒，降低23.85%**。每一对wall/user均改善。system0.97→1.00秒，峰值RSS11040→11484KiB（约增加0.43MiB）；不是内存优化，不声称所有查询有同等收益。[全部原始测量](../tools/remote-validation/evidence/h2-numeric-literal-837c78d-20261213-19/README.md)。

## 火焰图发现与实现

先对冻结基线010383b做一次99Hz cpu-clock/DWARF采样，370样本、lost0。SnapshotFile::read_at_into调用链约43.78%，数字from_str_radix调用链约10.54%；这些是包含子调用的采样比例，会重叠，不是wall比例。两个数字文本转换函数自身合计约5.40%，另见BigInt除法。源码确认：Engine::eval每行重新parse BigInt并构造精确有理数，再转换成Scalar。

[交互火焰图](../tools/profiling/native/evidence/reader-010383b-20261213-18/raw/flamegraph.svg)、[采样、折叠栈与报告](../tools/profiling/native/evidence/reader-010383b-20261213-18/README.md)。这里只采了优化前基线，未把采样百分比当提速预测，也未做优化后火焰图结论。

新实现按执行实例缓存Integer/Decimal字面量，两个独立BTreeMap按原始文本键控；首次实际求值才解析，保留错误与短路求值行为，不预执行未走分支。Signed/Unsigned/BigInt与Decimal原文本及精确边界政策不变。缓存项/key/value保守计入max_memory_bytes，超预算报Budget；每次执行独立，取消检查保留。没有缓存对象字段或跨查询结果，也不折叠一般表达式。

本例Integer常量可直接复用机器值，避免数百万次转换。Decimal后续算术/比较仍可能解析，不把Long代表工作负载的收益推广到全部数值表达式。新保留缓存会消耗预算，极小预算下可能更早拒绝。

## 被撤回的候选也保留

此前先尝试≤128字节记录的栈缓冲，候选11929d2/SHA38fc6589efe2a63ce91c1ed5c03a5fadaa329b78e1cf92bd1738b3c497946ec6。完整三对A/B、六次结果与七次全库SHA通过，但wall中位3.60→3.59秒，仅0.28%；RSS10980→11524KiB略高，首两对wall还更慢。没有确认净收益，因此b2987f6撤回Reader生产代码，原候选二进制、源码提交和所有样本保留。[失败候选证据](../tools/remote-validation/evidence/h2-inline-buffer-11929d2-20261212-17/README.md)。未筛选慢样本或与后一实验混合。

## 验证与限制

最终152项workspace测试、fmt、all-targetClippy-Dwarnings、release构建、无PATH独立启动及9项CLI故障检查通过。新增回归覆盖完整i64/u64与更大BigInt、同文本Integer/Decimal类型隔离、重复求值不重复计费、未求值非法常量、预算与执行隔离。[原始工程记录](../tools/qa/evidence/numeric-literal-20261213/README.md)。

- 这是约10GB来源的同库查询结果；没有新10GB完整导入、导入内存、压缩率或MAT对照。旧数据不追记成当前版本成绩，不跨窗口相乘收益。
- 三对样本、SHA预热与共享WSL2主机仅支持本工作负载，不报告可靠p95或通用倍率。全部慢样本/旧文件保留，没有清缓存或删除数据。
- host D物理空间lease/runtime80GiB、guest磁盘/RAM/swap/900秒/owned-process guard均通过。三个窗口17/18/19均已结束，无后台重任务。
- 下一优先级是快照页缓存的读入/分配/拷贝。源码页失配仍新建并清零Vec，火焰图中读取链占比大；可验证复用被淘汰页缓冲，并评估元数据与raw页争用。这里只列后续方向，未将其算作已实现收益。
