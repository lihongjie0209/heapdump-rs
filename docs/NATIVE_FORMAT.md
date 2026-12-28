# 原生快照 V4

当前开发版写入 `RHEAP004`，schema 4。旧快照需用原版本读取，或用原始 HPROF 重新导入到新路径。导入器不转换、不覆盖已有快照。

## 文件结构

每个文件包含 64 字节头、完整 HPROF、各个快照的索引和分析结果、带 SHA-256 校验的 JSON 目录和 64 字节文件尾。内嵌源数据只保存一份，删除外部 HPROF 后仍能读取字段和数组。目录上限为 256 MiB，包含类、根、直方图和压缩块结束位置。

- 对象按原始地址排序，密集编号从 0 开始。每个快照的对象数须小于 `u32::MAX`。对象和引用每 512 条独立压缩，最后一块允许不足 512 条。原始逻辑行分别为 64 和 32 字节，按小端 64 位字分列，前三列在块内做回绕差分，对象载荷偏移相对记录起点存储。LZ4 块前保存以文件偏移为种子的 xxHash64，读取时校验。解码缓存最多 32 块。
- 类成员索引按类地址分组，组内保存升序 u32 对象编号。未知类单独统计。引用按输入顺序保留地址、来源、强弱、重复边和悬空边。两种方向分别选择表示，完整引用表依旧支持按原序号扫描。
- 强引用分析每对象 16 字节，包含直接支配者、可达标记和保留大小。显式包含弱引用时从完整引用重新构图。

## 引用索引

- 正向索引在每个来源只出现一个连续区间且引用数可用 u32 表示时设置 `out_runs`。每个对象保存起始序号，空区间用 `u32::MAX`。每条引用占一个边界位，下一处置位或引用表末尾标记区间结束。超长区间需要扫描多页边界位图。
- 反向索引在引用数小于 2³¹ 且多入边对象数不超过单入边对象数时设置 `in_inline`。每个对象用一个 u32 表示无入边、直接引用序号或高位置位的列表指针。列表依次保存长度和引用序号。
- 其余情况回退到 CSR。引用数不超过 `u32::MAX` 时偏移和序号用 4 字节，更大时用 8 字节。引用强度和标签仍由引用表提供。

## 构建和验证

对象、原始引用和映射后的引用在临时文件中按 1,024 条分块，最后一个块允许不足 1,024 条。块内将字段按列拆开，分别存储每个字段相对上一行的差值，第一行相对于零。加减按 64 位回绕，完整保留高位地址。解码器依靠已知行数确定末块长度，每次从头读取时重建解码状态。临时流继续使用带块校验的 LZ4 帧。此结构仅用于构建，最终快照仍按每块 512 条记录写入。

对象溢写后先检测批次中的升序段。每批最多合并 4096 个自然有序段，超过上限回退到完整批次排序。跨文件归并缓存下一竞争地址，按连续段输出，保持地址顺序和重复地址检查。写对象的同时构建临时地址映射、类序号和浅大小列。每个 64 KiB 地址页独立选择表示，至少有 768 个且全部 8 字节对齐的对象用位图和前缀计数，其余用有序 u16 页内偏移。查找未命中不会映射到相邻对象。

大图的强引用分析会收缩只有一个不同强前驱的非根节点。首次投影后，用 DFS 确定可达汇合点的前驱，恢复至少一条抵达每个汇合点的原始路径。这一步避免把实际支配汇合点的对象误删。必要时再投影一次，计算核心图支配树，恢复原编号，最后从叶节点向上累加保留大小。无根且没有外部前驱的环保持不可达。长链可能降低收缩率。

以下检查使用同一输入。第一项删除合成输入后比较两个程序的查询输出，省略 `--large` 可增加小图弱引用检查。第二项只适用于可信的单快照测试产物，要求两版使用同名源文件，且压缩对象块与引用块布局一致。最后一个参数可省略，提供时额外逐行比较预览直方图。

```sh
python3 tools/validation/v3_diff.py --large ./heapdump-v3 ./heapdump-v4
cargo run --release -p heap-snapshot --example verify_v4 -- v3.heap v4.heap app.hprof
```

## 历史 V2 设计与测量

每个dump一个自包含文件：64字节header、原始HPROF、每snapshot对象记录/原始引用/双向CSR/strong分析/类成员索引、有界JSON目录和64字节footer。原始HPROF只嵌入一次；u64原始地址与原始引用顺序、强弱、并行及dangling边保留。按需字段和数组从内嵌源读取。

V2新增class_objects section：u32 dense ID，按类地址分组，组内按原对象地址升序。目录包含按class_address排序的{class_address,offset,count}，offset是该section的ordinal。ObjectFact.class_address=None不伪造归属；Some按真实class处理，包括数组和metaclass。

读取API为class_object_count(class_address)和class_objects(class_address,start,limit)。缺失/空类count为0，start等于count返回空，超出报错，单页最多65536。open校验目录排序、连续offset、总数和section边界；读取页校验dense ID范围、跨页升序与实际class。它不是对恶意缺失索引的全表重建审计。

CLI单一匹配类通过128项小页扫描索引，取消检查在每行执行；多类仍采用原全表扫描，维持全局原地址顺序。查询IR、原始值和引用语义没有改变。

构建额外只用4*N_known字节的成员staging加O(C)目录/cursor，在仍拥有对象facts时填充，写完即释放，再进入graph映射与LT。落盘额外约4*N_known字节加小目录；不宣称压缩或无成本。V1/V2真实A/B已完成：10GB H2查询中位10.83→9.88秒，导入基本不变；完整证据与版本边界见[LATEST_PERFORMANCE_REPORT.md](LATEST_PERFORMANCE_REPORT.md)。

上一轮冻结实现Q4：源码`0b163cb`，二进制SHA256 `a0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75`。127项workspace测试、fmt、clippy与standalone release检查通过。后续M1/Q3/Q4没有改变V2文件字节定义。

构造地址映射改为M1紧凑目录：借用现有排序地址列，以范围高位分桶、桶内二分，最多65537个u32，无对象级HashMap或地址复制；未知地址仍精确返回missing。该目录只用于构建，不落盘。极端离群分布可能使大部分地址落入一个桶，查找仍有O(logN)界限；局部及完整导入A/B均保留负面/慢样本。

查询使用绑定文件与snapshot的ObjectHandle复用已验证事实。`field_value(ordinal)`校验原始记录身份与完整字段布局，只解码目标值；字段名首匹配保持derived-before-base，static取represented class。字段分页和数组接口仍可完整读取。读取底层共享边界校验与32页LRU，对象64字节记录写入栈缓冲区，字段载入调用方缓冲区，不额外构造中间Vec；MRU先搜索，不改变淘汰顺序。原始HPROF、全部CSR及精确分析结果继续保留。

前一轮内部实现为1eb2c03，最终二进制SHA7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf。V2文件字节定义仍相同；导入暂存改为ImportObjectFact64B/ImportEdgeFact24B（公开读取事实仍80/40B），逐条还原写出，六次小H2整个文件SHA相同。引用ArrayElement导入转换检查u32范围，完整u64地址、Option存在位保留。QueryRow新增可选opaque source_context，仅适配器身份，不是用户列/JSON；普通列与逻辑IR不变。139项workspace测试及9项故障检查通过，新结果见[PARALLEL_PERFORMANCE_REPORT.md](PARALLEL_PERFORMANCE_REPORT.md)。

追加组合010383b仍为V2相同字节。FieldScalar/read_field_scalar共享旧记录/布局校验，query直接机器值，legacy HeapValue通过into_heap_value维持字符串；Class static保留Stored元数据。writer在对象/class索引写完并释放facts后flush，再独立回读，通过独立FD/最多256KiB块回读object offset0/48形成图列，增加64N逻辑读取而避免16N列与facts并存。最终150测试/9QA通过，性能收益和读回代价见[CONTINUED_OPTIMIZATION_REPORT.md](CONTINUED_OPTIMIZATION_REPORT.md)。
