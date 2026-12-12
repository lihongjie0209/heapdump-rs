# 原生快照当前格式：V2

当前开发候选使用RHEAP002 / version2。V1 RHEAP001及更早实验数据库不再读取或迁移；冻结基线及历史数据继续保留用于对照。

每个dump一个自包含文件：64字节header、原始HPROF、每snapshot对象记录/原始引用/双向CSR/strong分析/类成员索引、有界JSON目录和64字节footer。原始HPROF只嵌入一次；u64原始地址与原始引用顺序、强弱、并行及dangling边保留。按需字段和数组从内嵌源读取。

V2新增class_objects section：u32 dense ID，按类地址分组，组内按原对象地址升序。目录包含按class_address排序的{class_address,offset,count}，offset是该section的ordinal。ObjectFact.class_address=None不伪造归属；Some按真实class处理，包括数组和metaclass。

读取API为class_object_count(class_address)和class_objects(class_address,start,limit)。缺失/空类count为0，start等于count返回空，超出报错，单页最多65536。open校验目录排序、连续offset、总数和section边界；读取页校验dense ID范围、跨页升序与实际class。它不是对恶意缺失索引的全表重建审计。

CLI单一匹配类通过128项小页扫描索引，取消检查在每行执行；多类仍采用原全表扫描，维持全局原地址顺序。查询IR、原始值和引用语义没有改变。

构建额外只用4*N_known字节的成员staging加O(C)目录/cursor，在仍拥有对象facts时填充，写完即释放，再进入graph映射与LT。落盘额外约4*N_known字节加小目录；不宣称压缩或无成本。V1/V2真实A/B已完成：10GB H2查询中位10.83→9.88秒，导入基本不变；完整证据与版本边界见[LATEST_PERFORMANCE_REPORT.md](LATEST_PERFORMANCE_REPORT.md)。

上一轮冻结实现Q4：源码`0b163cb`，二进制SHA256 `a0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75`。127项workspace测试、fmt、clippy与standalone release检查通过。后续M1/Q3/Q4没有改变V2文件字节定义。

构造地址映射改为M1紧凑目录：借用现有排序地址列，以范围高位分桶、桶内二分，最多65537个u32，无对象级HashMap或地址复制；未知地址仍精确返回missing。该目录只用于构建，不落盘。极端离群分布可能使大部分地址落入一个桶，查找仍有O(logN)界限；局部及完整导入A/B均保留负面/慢样本。

查询使用绑定文件与snapshot的ObjectHandle复用已验证事实。`field_value(ordinal)`校验原始记录身份与完整字段布局，只解码目标值；字段名首匹配保持derived-before-base，static取represented class。字段分页和数组接口仍可完整读取。读取底层共享边界校验与32页LRU，对象64字节记录写入栈缓冲区，字段载入调用方缓冲区，不额外构造中间Vec；MRU先搜索，不改变淘汰顺序。原始HPROF、全部CSR及精确分析结果继续保留。

最新内部实现为1eb2c03，最终二进制SHA7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf。V2文件字节定义仍相同；导入暂存改为ImportObjectFact64B/ImportEdgeFact24B（公开读取事实仍80/40B），逐条还原写出，六次小H2整个文件SHA相同。引用ArrayElement导入转换检查u32范围，完整u64地址、Option存在位保留。QueryRow新增可选opaque source_context，仅适配器身份，不是用户列/JSON；普通列与逻辑IR不变。139项workspace测试及9项故障检查通过，新结果见[PARALLEL_PERFORMANCE_REPORT.md](PARALLEL_PERFORMANCE_REPORT.md)。
