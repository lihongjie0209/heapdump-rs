# Heap 存储验证模型

本实验只验证存储和查询，不解析 HPROF，也不实现自定义持久化格式。所有编号在一个快照内有效；每个快照一个数据库，避免把不同 dump 的对象地址当成稳定身份。

| 实体 | 字段 | 说明 |
| --- | --- | --- |
| Class | id, name, loader_id, super_id | 同名类可由不同 class loader 定义，不能以名字作为主键 |
| Object | id, address, class_id, shallow_size, hprof_offset, kind, array_length, text_value | 内部有符号 64 位连续编号；原始地址和文件偏移为无符号 64 位 |
| Ref | src, dst, slot, strength | 有向多重边；同一对象的不同字段或数组槽可以引用同一目标 |
| Root | id, object_id, root_kind | 一对象可有多个 root 原因，保留每条记录 |
| Analysis | id, idom, retained_size | 派生结果，与原始对象独立存储；仅小语义图计算并验证 |

本实验 strength=0 是强引用，strength=1 是弱引用；真实实现还应扩充软引用、虚引用和工具策略。slot 是引用位置标识；实例字段的声明类和名称需由字段元数据解析，本实验不实现字段布局。数组边通过 slot 标识元素，零引用不建边。实验使用有界合法编号，无悬空引用；真实导入器需额外检查损坏或不完整 dump。

shallow_size 是测试输入的已知值，不是用 HPROF payload 长度推断的值。hprof_offset 只是合成定位数据，本实验不验证原文件解码。text_value 是可选的已解码文本缓存；两个 CSV reader 的空字符串/NULL 表示被规范化，本实验不宣称它们区分所有 NULL 语义。

大型 primitive array 和未展开的对象字段仍可留在源文件，本模型不复制完整 payload。因此报告中的数据库体积不包含原始 HPROF，也不能直接用于估计任意真实 dump 的压缩率。

## 物理映射

- DuckDB：Classes、Objects、Refs、Roots 表；Objects.id 等元数据主键；Refs.src、Refs.dst 和 Objects.class_id 建 ART 索引；导入计时包括索引、ANALYZE 和 CHECKPOINT。
- LadybugDB：Class、Object、Root 节点表，Object 到 Object 的 Ref 关系表；节点有主键，引用关系由引擎维护。Class 和 Root 通过对象编号/类编号关联，本实验没有额外复制 INSTANCE_OF 或 ROOT_REF 关系。
- 两者使用相同源 CSV、相同逻辑列和引用语义。节点/关系组织差异是被测方案的一部分。完整 DDL 见 bench.py 的 ingest。

## 测试图

固定随机种子 20261206。约 85% 对象处于强引用可达区域，有二叉树骨架、随机共享引用和循环；每四个对象引向同一 hub，产生高入度。对象 1 是最多 10,000 元素的对象数组。单独的 128 跳链只通过强边逐步可达，另有从 root 到链尾的弱引用捷径。剩余对象组成仅被弱边连到 root 的不可达循环。重复边、自环和重复 root 原因均保留。

大图的两条 Root 记录都指向对象 0。两个不同 root 的行为另外由 validate.py 中的 12 对象语义图覆盖。

大图的期望直方图、对象值、探针邻接表由生成器直接从输入计算。4 跳可达性以带 visited set 的独立集合遍历为基准，不能把路径数量当作对象数量。图导出校验边数及所有边的加权校验和；小图对所有边逐条比对。

## 查询语义和边界

- 对象读取、按类分页、类直方图及类元数据关联。
- 九个探针的完整双向邻接表；包含高入度 hub 和高出度数组，计时包含取回及排序结果。
- hub 入边前 100 条和数组元素前 100 条分页。
- 唯一强引用 4 跳可达对象：原生递归/最短路径与批量 BFS 分别测试。
- 128 跳到 root 的完整强引用路径：弱捷径必须被排除；同时测试应用 BFS 和原生路径查询。
- 不可达循环的反向应用 BFS，整体时间预算 10 秒，超时明确记录，不作为语义通过。
- 全部强引用可达对象：DuckDB 使用带 UNION 去重的递归 CTE，在循环上收敛；LadybugDB 使用 SHORTEST 和经过证明足够覆盖本生成图的 128 跳上限。**后者不是任意深度图的无界可达性验证。**
- 引用全量导出，验证把图交给应用算法处理的通路。
- 小图用“移除对象后少了哪些可达对象”的独立定义计算 dominator/retained size，验证共享子图不被重复计入；计算在 Python 中，数据库只承载输入和派生结果。没有验证百万对象上的支配树算法。
- 小图另验证事务回滚、关闭重开、只读读取、UTF-8/引号/换行和接近 UINT64 最大值的地址。

## 测量方法

每次导入和查询使用独立进程，两个引擎顺序运行；数据生成也单独起进程，防止 Linux 的进程峰值 RSS 被父进程生成数据的内存污染。RSS 来自 worker 的 getrusage，覆盖导入或整个查询阶段，不是单条查询的增量内存。

各引擎使用 4 个执行线程。DuckDB memory_limit=1GB，LadybugDB buffer_pool_size=1GiB；它们不是等价的总进程内存硬上限。导入阶段都对含换行文本的对象 CSV 使用非并行 reader，因为 LadybugDB 的并行 CSV reader 不支持 quoted newline；其他表使用默认 reader。

常规查询执行 5 次，报告首轮和其后 4 次中位数；较重的遍历执行 3 次或 1 次，原始 samples_ms 标明实际次数。一轮内无额外 warm-up。查询阶段从新进程只读重开，但操作系统页缓存未清空，不能称为冷盘测试。Python 驱动、结果物化、查询编译及 DuckDB 超时 timer 的开销包含在计时中，未测试 prepared statement。

每条原生语句有 20 秒超时，到 root 的应用 BFS 另有 10 秒整体预算；4 跳批量 BFS 没有额外整体预算。timeout 与 fail 分开记录；退出码 0 表示没有发现语义断言或执行错误，**不表示所有操作都满足时间预算**。worker 硬限 600 秒。没有验证并发吞吐、断电恢复、损坏文件、真实 dump 分布、超内存规模或 Rust 绑定的编译集成。

文档参考：[LadybugDB 的存储与 CSR 关系索引](https://docs.ladybugdb.com/)、[路径语义](https://docs.ladybugdb.com/cypher/query-clauses/match/)、[DuckDB 递归 CTE](https://duckdb.org/docs/stable/sql/query_syntax/with.html)。最终选型以本机实测为依据。
