# heap-analyzer

纯 Rust、无 CLI/HTTP/JVM 依赖的领域分析库。公开入口固定为 `analyze` / `analyze_with_control` 和 `shortest_root_path` / `shortest_root_path_with_control`，输入、输出使用 heap-model。

## 结果语义

- Histogram 包含 snapshot 中全部对象，包括不可达对象。类身份使用 class_id，不合并同名 class loader 下的类；按 class_id 稳定排序。不将各实例的 retained size 相加作为类 retained size。
- 默认仅遍历 `strength == "strong"` 的引用；`include_weak=true` 接纳所有输入引用，包括 weak/soft/phantom 等。引用强度由 parser 解释，本库不根据字段名再次猜测。重复边、自环保留其图语义。
- snapshot.roots 中实际存在的对象组成虚拟根的子节点，但 kind="unreachable" 是格式标记，在所有策略下都排除。重复 root 原因不产生重复图顶点；输入 root 记录保持不变。不存在对象的 root/edge 会忽略并在分析 warnings 中汇总数量，缺失类使用显式 unknown-class 名称。
- reachable、immediate_dominators、retained_sizes **只包含可达对象**；缺失 retained 项表示不可用，不是 0。直接受虚拟根支配的对象 idom 为 None，虚拟根本身不暴露为对象 ID。
- Retained size 是该 dominator 子树所有已知 shallow_size 的和。大小准确性取决于 parser 的对象布局模型；溢出返回 typed error，不截断或饱和。
- 原始对象 ID 保留全部 u64 位；紧凑编号仅在算法内部使用。

## 算法与内存

构造 dense ID 映射及正向/反向 CSR 邻接表，使用非递归 DFS + Lengauer–Tarjan dominator 算法。eval/path compression 使用可复用的显式栈，bucket 使用数组链表，避免每个对象一个 Vec 头部。Retained 从逆 DFS 顺序向 idom 累加。没有逐对象完整 dominator 集合，也没有递归图/支配树遍历。

图的附加存储是 O(V+E)，输出仍遵循共享模型中的 BTreeMap/Vec。结果组织中的有序 map 操作有 O(log V) 成本；整个输入 Snapshot 仍在内存中，不能据此宣称已达到超大 dump 的内存预算。路径查询当前单独构建反向 CSR，重开每次查询的建图成本 O(V+E)，后续可由持久化层复用图或用专门数据库路径执行器。

### 原生导入的工作内存

原生写入器完成地址映射后释放地址列，按方向分别写入引用索引。构建强引用图时复用偏移数组充当游标，填充后将行尾还原为行首。强引用图仍常驻内存，每个对象需要约 24 字节的浅大小和双向偏移，每条有效强引用需要 8 字节的双向端点。

支配树使用 32 位内部编号，保留 0 和虚拟根编号 1，最多接受 4,294,967,294 个对象。原始 HPROF 地址、浅大小和保留大小仍使用 64 位。节点出桶时复用链表指针槽保存临时支配者。全可达图上，八个主要编号数组的有效元素合计约 32 字节/对象。这个估算不含数组多余容量、根标记、显式栈、图和其他导入数据。写入器按对象编号依次消费分析结果，避免再构造三列全量结果。

## 路径预算

反向 BFS 找到一条最短 root→目标路径，保留每条引用的 label、strength 和原始端点。多条等长路径按输入边顺序选择一条；有多个 root 原因时返回该对象的第一条输入 root 记录。

- max_depth 以边计数；目标本身是 root 时深度 0 即可返回。
- max_visited 包含起点；0 预算返回 visit_limit，访问数 0。
- 只有搜索空间耗尽才返回 unreachable；在深度边界仍存在未探索前驱时返回 depth_limit；准备访问新节点而预算已满时返回 visit_limit。
- 精确达到深度/访问预算后如果已完整探索所有可达前驱，不会仅因计数等于上限就报告截断。
- cancelled、depth_limit、visit_limit 的 truncated=true；found、unreachable 的 truncated=false。Cancellation during graph construction is visited_count=0; during BFS it reports the visited count accumulated so far.
- max_visited 限制图搜索访问量，不限制建立完整反向索引所需的图大小。

分析入口取消返回 AnalysisError::Cancelled；路径入口取消作为明确的 query outcome。循环通常每 1024 次工作检查一次 callback，BFS 也在每个出队节点检查。调用方负责将取消结果映射为 CLI 退出码。

## 验证

`CARGO_TARGET_DIR=/root/code/heapdump-rs/target/analyzer cargo test -p heap-analyzer -j 2`：18 个外部 API 集成测试通过，包括：

- 多根、菱形共享、环、自环、平行边、弱边、不可达；以“删除对象后失去哪些可达对象”的独立定义比较 idom 和 retained。
- 240 个固定种子小随机图 × 强引用/全部引用两种策略，逐对象比较独立 oracle。
- 100,000 对象长链的完整分析和完整 root 路径，无递归栈溢出。
- 64 位最大对象 ID、零 root、空图、缺失对象/类/root、非法 identity 和大小溢出。
- 路径长度/访问预算、弱捷径、零跳 root、无法到 root 的循环、取消。

`cargo clippy -p heap-analyzer --all-targets -j 2 -- -D warnings` 通过；代码使用 rustfmt。尚未进行百万对象实测或与 MAT 的性能对照，本库不宣称已经满足整体性能发布门槛。
