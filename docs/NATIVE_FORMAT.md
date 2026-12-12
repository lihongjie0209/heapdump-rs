# 原生快照当前格式：V2

当前开发候选使用RHEAP002 / version2。V1 RHEAP001及更早实验数据库不再读取或迁移；冻结基线及历史数据继续保留用于对照。

每个dump一个自包含文件：64字节header、原始HPROF、每snapshot对象记录/原始引用/双向CSR/strong分析/类成员索引、有界JSON目录和64字节footer。原始HPROF只嵌入一次；u64原始地址与原始引用顺序、强弱、并行及dangling边保留。按需字段和数组从内嵌源读取。

V2新增class_objects section：u32 dense ID，按类地址分组，组内按原对象地址升序。目录包含按class_address排序的{class_address,offset,count}，offset是该section的ordinal。ObjectFact.class_address=None不伪造归属；Some按真实class处理，包括数组和metaclass。

读取API为class_object_count(class_address)和class_objects(class_address,start,limit)。缺失/空类count为0，start等于count返回空，超出报错，单页最多65536。open校验目录排序、连续offset、总数和section边界；读取页校验dense ID范围、跨页升序与实际class。它不是对恶意缺失索引的全表重建审计。

CLI单一匹配类通过128项小页扫描索引，取消检查在每行执行；多类仍采用原全表扫描，维持全局原地址顺序。查询IR、原始值和引用语义没有改变。

构建额外只用4*N_known字节的成员staging加O(C)目录/cursor，在仍拥有对象facts时填充，写完即释放，再进入graph映射与LT。落盘额外约4*N_known字节加小目录；不宣称压缩或无成本。新候选的导入时间与查询收益尚待真实A/B。

本地冻结候选：源码e0726bd，二进制SHA256 `38e74d1ac698f2cf0eee960698047b12ae1bcddf493725dd6b5afadb2159ca27`；115项workspace测试、fmt、clippy与standalone release检查通过。远端性能验证等待用户恢复机器后通知，当前没有V2跑分。
