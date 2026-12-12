# 约10GB真实HPROF对照计划

目标：在同一份约8–12GB未压缩HPROF上，对比当前Rust工具与固定版本Eclipse MAT的完整导入、峰值RSS、落盘体积、重新打开和代表性查询。此阶段不沿用百万Node fixture的性能结论，也不承诺线性外推。

## 数据来源与选择

优先公开可下载的真实Java应用dump，记录原始发布页、精确URL、应用/JDK/采集方式、压缩与展开字节数、发布方校验信息、本地SHA256及使用条件。具体来源核查另记LARGE_DUMP_SOURCES.md。搜索不到合适来源时明确记录，不能将HeapFiller或单一巨大byte[]标为真实应用。

约10GB是测试规模，不是Java应用最大堆；MAT官方配置文档记录过159GB文件、约20.4亿对象。文件大小还必须与对象数、引用数、数组载荷和类数量一起报告。

来源： https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/tasks/configure_mat.html

## 当前资源与准入

2026-12-12只读检查：WSL可见约15GiB RAM、available约9.6GiB，4GiB swap已用约3.7GiB；Windows物理内存约31.7GiB，查询时空闲约2.9GiB。缓存磁盘/mnt/wsl-cache约65GiB可用；系统盘空间紧张。状态会变化，正式下载和执行前重新记录。

下载目录使用/mnt/wsl-cache/heapdump-rs/datasets，独立结果使用/mnt/wsl-cache/heapdump-rs/benchmarks。不得删除旧结果腾空间。下载可断点续传到.part，校验后改名；压缩文件与展开文件大小分别记账。先只下载一份规范源数据，工具运行顺序执行。

下载前检查服务端大小与可用空间；解压前检查展开体积。导入前根据数据集对象/边规模核算本工具facts、映射、CSR与分析数组峰值，同时参考MAT对象数内存估算。若不能在现有资源内完成，记录资源阻塞，提供所需内存/空间与可复现命令，不触发系统OOM或大量swap后把结果当正常性能。不得以discard、缩小数据或跳过分析代替完整对照。

## 执行协议

1. 冻结Rust二进制SHA/源码、MAT/JDK版本与完整参数；记录CPU、内存、磁盘、负载、swap、缓存策略。完成现有Q1/W3/P1窗口后执行，不与构建、下载或采样重叠。
2. 新数据先各执行一次完整导入与语义门槛。GNU time记录wall/user/sys/maxRSS，另记完整落盘文件清单、字节数、退出状态、stderr和失败。首轮不做中位数声明。
3. 通过门槛且空间足够后，交错重复至少三次。每次新建数据库/索引，保留所有慢样本和失败。原始输入可复用，测量前后核对SHA。两侧均使用相同存储卷、CPU集合和约定缓存状态。
4. 基于实际dump选主要应用类，核对类计数、字段与数组、引用、根路径、支配关系。根/布局策略差异显式列出；不能比较的语义单列，不能把差异归一化掩盖。
5. 查询覆盖直方图、对象/字段、incoming/outgoing、完整类字段过滤与投影、根路径、dominator。小结果与完整扫描分别统计；MAT与Rust均使用已有索引的新进程。匹配返回内容，不用COUNT替代字段投影。
6. Rust额外做源数据移除、仅快照迁移到空目录/空catalog/空PATH验证。源文件通过隔离可恢复方式移走，保留规范原件。
7. 大规模瓶颈另开perf采样轮次，火焰图的诊断耗时不混入无采样计时。最终报告同时展示绝对耗时、RSS、空间、语义覆盖与资源限制。

## 代码规模预审发现

当前解析器会保留所有snapshot的对象与引用facts，不是外存图构建。已测ABI为ObjectFact 80字节、EdgeFact 40字节；仅facts的长度口径下界为80ΣN+40ΣE，实际Vec容量、元数据、映射和后续分析还会增加峰值。primitive array载荷跳过读取，不按载荷整体分配；object array的每个非null元素会产生一条引用。

例如N=4000万、E=1.6亿，仅facts长度已约8.94GiB，尚未计容量与writer阶段。若保持现有Node样本密度扩大到十进制10GB，facts长度约32.4GiB。这是密度条件下的容量估算，不是10GB实测，也不是所有10GB文件的必要内存。当前没有统一N/E/总字节预预算，不能把writer后置u32检查当作OOM保护。

因此需要先取得可信样本的N/E元数据，或执行不建立facts的流式规模普查，再选择足够内存的机器。测试应记录输入的对象/引用密度，避免只用大primitive array撑到10GB而夸大图分析能力。

当前状态：尚未核实可下载的8–12GB真实HPROF；未下载10GB文件，未执行10GB导入，尚无大规模对照结论。来源报告与解析器/存储规模审查将单独留档。

## home-ubuntu 远端验证

用户随后指定在SSH别名`home-ubuntu`测试。已连接核查：主机DESKTOP-BMFJLPF，AMD Ryzen 7 5700X（16逻辑CPU），WSL2 Linux6.18.33.2；内存约47GiB、available43GiB，swap12GiB已用111MiB；Linux根ext4约408GiB空闲。Java为Ubuntu OpenJDK21.0.13.1。此为独立机器快照，不与原本地环境混算。

远端专用目录`/root/heapdump-rs-validation/20261212`，初始资源JSON已保存。固定MAT1.17.0.20260601官方99,411,310-byte归档已在远端直接下载，并核对SHA256 `e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`。Rust使用已冻结二进制和原始输入SHA，先做已有样本的迁移验证；所有远端测试独立存证。当前未找到公开约10GB真实HPROF，正在向用户确认真实应用负载生成或合成基准作为后备的选择。

远端原百万Node迁移对照已完成，见[HOME_UBUNTU_VALIDATION.md](HOME_UBUNTU_VALIDATION.md)，与约10GB实验分开。后备H2受控负载已采集50k（242,407,538B）与250k（1,182,518,305B）两个live快照，均通过提交后JDBC oracle；当前由独立Agent执行50k的MAT/native语义门槛。2,120,000行预计约9.97GB，仅是两点体积拟合，实际完整采集与大规模分析尚未开始。来源核查见[LARGE_DUMP_SOURCES.md](LARGE_DUMP_SOURCES.md)，资源限制见[PARSER_SCALE_LIMITS.md](PARSER_SCALE_LIMITS.md)与[SNAPSHOT_SCALE_LIMITS.md](SNAPSHOT_SCALE_LIMITS.md)。
