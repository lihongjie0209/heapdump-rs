# 原生版本性能目标与火焰图优化

用户目标（2026-12-12）：同一百万Node真实dump，完整导入约3秒、峰值RSS约300MiB；在语义匹配的支持工作负载上争取比MAT快2–3倍。磁盘空间优先级低于时间和内存，但仍完整计入。

这些是验收目标，不是当前已达到的结果。固定输入71,374,818字节、1,048,099个总对象、4,120,466条引用；冻结原生基线6ef8d8a导入中位5.77秒、峰值551.39MiB、文件353.39MiB。MAT历史导入7.339秒，若实现3秒相当于约2.45倍，但最终倍数需要当前环境的新MAT对照。

## 已确认热点

- 冻结版NULL字段统计：88.34%用户态采样在libc内存填充，调用栈与反汇编确认每对象的1MiB BufReader首次读取初始化；不是每对象1MiB磁盘I/O。
- 导入：重复地址映射查找。独立HashMap::get叶子23.32%self，writer内定位到的probe指令39.93%，两者是不重叠用户态样本；不能换算为63.26%的wall，也不能与inclusive再相加。
- 内存：原始对象/引用facts、原始双向CSR、strong图及其临时cursor同时常驻。向量容量账与RSS分别记录，不用malloc_trim之后的数字冒充导入峰值。

完整调用栈、交互SVG与方法会记录到NATIVE_FLAMEGRAPH.md。

## 修改与独立验证顺序

| 阶段 | 单独修改 | 当前状态 |
| --- | --- | --- |
| P0 | 仅按需字段/数组buffer按记录范围限制，最大8KiB；import扫描仍1MiB | 独立A/B完成：NULL 22.27→2.80秒；longmax 23.43→2.66秒 |
| W1 | 提前释放构建staging、复用offsets、复用端点get | 独立A/B完成：RSS 551.2→401.5MiB，导入5.37→5.35秒，无明确速度收益 |
| W2 | 消费CompactDump所有权；写对象后释放原Vec，再映射一次边端点，释放原edges/map后建立CSR/LT | 独立A/B完成：导入6.21→4.84秒，RSS 401.54→264.16MiB；文件大小不变 |

每步冻结可执行体、源码和输入指纹，交错重复。P0先只比较查询，W1对照P0比较完整导入；W2另做同等验收。采样轮次的耗时不作为无采样发布性能。目标验收记录全部重复值、user/sys、RSS、文件大小及失败；不删除慢样本。

完整导入包含CLI指纹、解析、内嵌原始数据、图分析、文件同步与发布；不把只解析时间称为导入。移除外部dump、只搬一个文件后的精确字段/数组/引用/根路径/idom是硬性门槛。缓存状态、共享WSL上其它项目负载和MAT输出/策略差异必须保留说明。

## W2 当前验收结果

独立新MAT对照见 [W2_FRESH_MAT_REPORT.md](../tools/validation/W2_FRESH_MAT_REPORT.md)。同一阶段原生完整导入中位4.04秒；导入加直方图流程4.05秒，对照MAT 11.89秒，两个中位数之比2.936倍。完整类扫描longmax投影4.71秒，对照MAT 7.31秒，仅1.552倍。不能把流程收益推广到全部查询，也不能用配对倍数的中位数替换两个中位数之比。

300MiB目标已达到；约3秒导入和代表查询2倍目标尚未达到。文件353.39MiB，对照MAT原始dump加索引130.11MiB，约2.72倍。

W2后火焰图与内核归因见 [NATIVE_FLAMEGRAPH.md](NATIVE_FLAMEGRAPH.md)，交互并排页见 [comparison.html](../tools/profiling/native/evidence/20261212-after-w2/comparison.html)。下一轮单独验证：Q1复用扫描时已有dense ID，W3复用连续引用的源端点映射，P1为metadata符号使用独立8KiB reader。它们尚无独立性能结论。保留fsync与原子发布保证。

## HOME-UBUNTU 独立验证

后续Q1/W3/P1版本（源码fe26294、二进制SHA5b1d2d…8da7a）迁移到另一台AMD5700X/47GiB WSL2后，原71MB百万Node样本三轮独立验证全部通过：导入中位1.56秒、RSS263.98MiB；fresh workflow Native1.56秒/MAT5.05秒（3.237倍），完整类long-max查询0.93秒/2.50秒（2.688倍）。在该环境和该样本上达成目标；不能把与本地的绝对差值全部归因于代码，不能外推到10GB。磁盘仍约2.72倍。完整协议、全部样本和限制见[HOME_UBUNTU_VALIDATION.md](HOME_UBUNTU_VALIDATION.md)。
