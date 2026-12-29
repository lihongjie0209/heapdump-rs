# Rust JVM Heap Analyzer V1 开发计划

开发版更新（2026-12-29） 默认使用 V6 快速索引和分段指纹，保留原始 HPROF。V5 独立快照改用 `--standalone` 显式创建。当前契约见 [CLI](CLI.md) 和 [文件格式](NATIVE_FORMAT.md)，下文保留各阶段设计记录。

更新时间：2026-12-12。当前目标：**对标 Eclipse MAT 的核心堆分析能力，命令行优先，单二进制，无 Java 运行时依赖，逐 dump 持久化数据库。** 用户已重新授权按本计划并行实现。此前 Web/HTTP/React 工作暂停保留，不属于 V1 交付。

**最新架构调整：用户要求用 Rust 重实现 MAT 相关快照与专用索引逻辑，替代 DuckDB 主存储。实施拆分见 [MAT_STORAGE_PLAN.md](MAT_STORAGE_PLAN.md)。下文 DuckDB 架构和实现状态保留为已经完成的第一轮原型记录；不是新存储方案的最终选型。现有测试、数据文件、冻结二进制和实验报告全部保留。**

原生实现闭环及标签修复已在 `6ef8d8a` 集成，105项工作区测试通过，五次独立真实规模导入/精确签名验收完成。导入和内存改善、通用字段查询退化，见[NATIVE_PERFORMANCE_REPORT.md](NATIVE_PERFORMANCE_REPORT.md)。按用户最新要求不做旧格式兼容；DuckDB已退出当前工作区、依赖与CI。

## 追加任务：摘要单遍复制与解析并行（进行中）

用户授权独立Agent优化大文件摘要，并要求评估/实现解析并行。已创建HERDR工作区hash_stream/wCK与parser_parallel/wCM；root协调独立文件所有权和虚拟raw段/分阶段builder契约。首步保持SHA256和RHEAP002格式，通过受控副本减少重复扫描；解析先并行类布局完成后的实例payload，不任意切字节块。详见[IMPORT_PIPELINE_PLAN.md](IMPORT_PIPELINE_PLAN.md)。未运行新远端性能实验，不把进行中实现算作收益；v0.1.0标签保持不动。

## 最新导入实验：实现完成，稳定提速尚未验收（2026-12-13）

早期并行候选9e9cc1e两对1.215→1.120秒，但补充源身份检查后393a9e5单次1.59秒，全部记录保留。909e8c1保持默认串行，以`--parallel-import`保留实验路径；156测试/9QA通过，新增64MiB CLI逐字节/源独立集成测试。四个早期和一个补充完整文件均严格等于参考SHA；最后单次不并入早期候选。当前磁盘余量不够再保留平衡对照或10GB新库，未删除旧数据/降低80GiB底线，默认启用门槛仍未达到。详见[IMPORT_OVERLAP_PERFORMANCE_REPORT.md](IMPORT_OVERLAP_PERFORMANCE_REPORT.md)。

## 最新查询优化已完成（2026-12-13）

837c78d按执行实例惰性缓存精确数字常量，缓存计入内存预算，短路/错误/取消及精确整数语义保留。基线010383b火焰图发现重复文本解析；同库三对完整类查询3.59→2.99秒、user2.60→1.98，六次data/七次whole-SHA通过。无收益的栈缓冲11929d2已撤回，负面实验保留。152测试/9QA通过，无新MAT或10GB完整导入测量。见[NUMERIC_LITERAL_OPTIMIZATION_REPORT.md](NUMERIC_LITERAL_OPTIMIZATION_REPORT.md)。

## 追加优化已完成

用户继续授权后，在新HERDR perf-memory-next/wCE与perf-speed-next/wCF分别实现writer图列延迟构建和typed字段直接读取。最终组合010383b，150测试/9QA通过；查询单项3.89→3.52秒，242MB完整导入RSS120.625→108.824MiB，导入wall1.26→1.27秒未提速。所有新旧样本保留，10GB完整导入及新版MAT对照仍未测。完整计划和证据见[CONTINUED_OPTIMIZATION_PLAN.md](CONTINUED_OPTIMIZATION_PLAN.md)与[CONTINUED_OPTIMIZATION_REPORT.md](CONTINUED_OPTIMIZATION_REPORT.md)。以下为前轮历史。

## 新一轮双Agent优化（已完成并独立验证）

用户已明确要求内存/速度两个独立Agent。HERDR新工作区perf-memory（wCC）与perf-speed（wCD）均从main620849b建立，保留旧工作区及未提交内容。内存线导入事实压缩契约、速度线私有整数compare单项已经root批准；root负责独立测试和整合。具体边界与只读大样本/小样本完整pipeline验证见[PARALLEL_PERFORMANCE_PLAN.md](PARALLEL_PERFORMANCE_PLAN.md)。新增导入事实64/24字节与opaque行身份已集成；最终139项workspace测试和9项故障检查通过。10GB解析RSS降低30.86%，242MB完整导入RSS降低25.58%，10GB同库查询用时降低17.05%。10GB完整导入仍未复测，不用阶段结果替代。完整结果见[PARALLEL_PERFORMANCE_REPORT.md](PARALLEL_PERFORMANCE_REPORT.md)。以下保留上一轮已完成基线与测量。

## 上一轮性能迭代状态（历史）

该轮代码Q4（`0b163cb`）共127项工作区测试、fmt、all-target clippy、release独立运行及9项故障检查通过。当前格式RHEAP002，采用专用对象/边/CSR/类索引，内嵌原始HPROF；无需Java或DuckDB，不读取旧V1文件。用户允许调整布局与增加索引，不要求旧格式兼容。下文原型相关DuckDB段落仅作为历史。

- 已完成：约9.97GB受控H2实际火焰图，V1/V2类索引、V2/P2去重复校验、Q2句柄复用、Q3单字段读取各三对A/B。Q3在单字段H2类仅小幅1.85%变化，不包装成显著收益。
- 已完成：M1删除按对象增长的地址HashMap，改用最大约256KiB目录+既有地址列；百万Node导入三对中位1.40→1.19秒，整体RSS不变；六次core与首对全文件SHA通过。离群地址可能导致lookup退化为大桶二分，局部负面样本保留。
- 已完成：Q4调用方缓冲区与MRU优先缓存搜索三对查询，中位5.21→4.93秒。M1的10GB单次诊断51.57秒/5.924GiB，整个输出与P2参考SHA相同；n=1不替代三对基准，不从历史窗口构造因果倍率。
- 后续优先级：先用阶段容量/RSS标记验证峰值。当时80字节ObjectFact和40字节EdgeFact按10GB样本N/E仅数组长度就约5.31GiB，应优先压缩临时事实表示、减少事实与构建数组并存；地址目录的极端分布可另做最小改动与独立验证；保留精确结果、取消、原子落盘和完整指纹门槛。查询语言新增特性暂停，静态差异见QUERY.md。
- 远端由用户恢复后已恢复测试。所有重任务持续检查宿主VHD所在D盘物理容量lease与guest资源；禁止仅依赖guest虚拟空余。保留故障和慢样本，不删除已有数据释放空间。

最新结果与限制见[LATEST_PERFORMANCE_REPORT.md](LATEST_PERFORMANCE_REPORT.md)。约3秒/300MiB及MAT 2–3倍目标只在已验收的小样本成立，不能外推10GB负载。

## 产品闭环

```text
heapdump import app.hprof  → 每个 dump 一个独立 DuckDB 文件
heapdump list             → 浏览已导入 dump 的本地目录
heapdump summary <dump>   → 复用数据库，不再次解析 HPROF
heapdump histogram / object / refs / path / dominators / query ...
```

<dump> 可以是目录中的唯一 ID/别名，或独立数据库路径。本地 catalog 只保存 ID、别名、数据库路径和发现所需摘要，不保存堆对象。数据库保存完整查询内容，包括 primitive array payload；导入完成后即使原始 dump 移动/删除，既有分析、字段、数组、引用和路径查询仍应可用。多 snapshot 在同一个 dump 数据库内区分，不能混合对象图。

单二进制是运行时要求：用户不安装 Java、Python、Node 或 DuckDB 服务/共享库；构建与参考差分测试可以使用 JDK/MAT。DuckDB 必须静态嵌入，release 验收检查动态依赖，不把预编译 .so + binary 叫作单文件交付。

## V1 能力与阶段

| 阶段 | 交付 | 验收 |
| --- | --- | --- |
| M1 | HPROF parser、独立 analyzer、DuckDB 文件、CLI import/list/info | 真实 JDK dump 导入；关闭进程重开；复用导入；一 dump 一 DB；多 snapshot |
| M2 | summary/histogram/classes/instances/object/fields/array/refs/roots/threads | 精确 ID、Unicode、继承/静态字段、平行边；移走源文件仍可查询 |
| M3 | dominators/retained/path/report、只读 SQL query | 多根/共享/环/弱引用语义；有界查询明确截断；报告有证据而非宣称一定泄漏 |
| M4 | 真实数据差分、性能基线、release 单二进制检查 | 同语义对照 MAT；记录实际结果/限制；全工作区测试和可复跑脚本 |

第一版对齐 MAT 常用分析工作流，不宣称兼容 MAT 的全部插件、OQL 语法、DTFJ/PHD 等格式。优先 HotSpot HPROF；Android 扩展按支持矩阵声明。SQL 查询使用本工具已记录的只读数据视图；不是 OQL 的兼容实现。Web、上传、服务端任务、React/shadcn 延后，旧 HTTP POST/JSON/envelope 约定作为后续设计保留。

## 架构

```text
heap-cli → heap-parser → heap-model
        → heap-analyzer (可独立测试/复用)
        → heap-query (OQL/SQL → 逻辑 IR，无存储依赖)
        → heap-store (IR 编译执行，静态嵌入 DuckDB，持久化所有查询所需数据)
        → 本地 catalog.json (发现、选择、注册已有 DB)
```

crates/heap-cli 是入口及目录/进程/输出；heap-parser 只解码格式及按页读取原始数组；heap-analyzer 只做图语义和算法；heap-store 拥有数据库版本、导入、对象和关系查询、数组 payload、派生结果。领域层不依赖 CLI、HTTP 或 Web 框架。

每个数据库记录 source SHA-256、原始名称/大小、header、schema/parser/analyzer 版本、snapshot、分析策略和完成状态。复用看指纹与兼容性，不凭文件名判断；允许为确认相同内容顺序计算 hash，这不是再次解析。更换引用策略只重算受影响派生结果，不重新解析对象。异常导入写临时文件，成功后原子发布，不把半成品登记为 ready；强制重建不先毁掉旧数据库。

## 当前并行任务与审批

所有任务使用 HERDR 独立 worktree，父工作区负责契约、CLI、集成和最终审批。用户额外授权 HERDR 管理更多 Agent，不受内置协作槽位数量限制；资源密集构建仍需限并发。旧 frontend worktree 保留不改，不恢复 Web。

| 编号 | 角色 | 所有权 | 验收 | 状态 |
| --- | --- | --- | --- | --- |
| P-01 | parser Agent | crates/heap-parser、tools/parser、docs/PARSER_SUPPORT.md、docs/REFERENCES.md | 标准 HPROF、损坏输入、真实 dump、Java 参考来源 | 已集成；真实 JDK 差分通过，支持边界见 PARSER_SUPPORT.md |
| A-01 | analyzer Agent | crates/heap-analyzer、tools/analyzer、docs/ANALYZER.md | idom/retained/path、删除可达性独立 oracle、大链不栈溢出 | 已集成；当前执行性能归因，尚未优化 |
| S-01 | store Agent | crates/heap-store、tools/store、docs/STORAGE.md | 真 DuckDB、静态链接、结构化索引、payload、重开/无源查询 | 已集成；新增字段链待组合回归 |
| L-01 | 独立 HERDR query Agent | crates/heap-query 前端、docs/QUERY.md | MAT 源码/现有 Rust 评估；OQL/SQL→共享IR；无 Java/存储依赖 | 已集成基础子集；新增语法及字段链待组合回归 |
| C-01 | 协调者 | heap-cli、heap-model、Cargo/lock、catalog、docs/CLI.md、CI | import/list/query 闭环、幂等/原子/退出码/JSON | 基线已验证；后续变更等待性能采样结束后统一测试 |
| Q-01 | 独立 validation Agent；协调者审批 | tools/validation、docs/COMPARISON_REPORT.md | 通过测试再合并；性能不达标明确记录 | 三规模独立报告已集成；百万对象导入时间、内存和磁盘均落后 MAT，性能验收未通过 |

冻结验证基线为源码 `e2f079e`、二进制 SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`。后续修复和功能变更不能追记为该基线的测试结果。完整测量见 [COMPARISON_REPORT.md](COMPARISON_REPORT.md)；查询协议后续安排见 [QUERY_EVOLUTION.md](QUERY_EVOLUTION.md)。当前先用阶段计时、CPU 采样和诊断对照实验确定性能 Top 3，再逐项优化、逐项复测；不能仅凭总耗时归咎于数据库或语言。

每个子 Agent 先实现冻结边界，周期汇报阶段/阻塞，完成提交后等待审批；不得悄悄停止。新计划取代旧前后端分工。

## 解析引擎范围

1. HPROF 1.0.1/1.0.2/1.0.3 头部和 4/8 字节 ID；记录长度、偏移、溢出和截断边界检查。
2. UTF8、LOAD/UNLOAD_CLASS、STACK_FRAME、STACK_TRACE、START/END_THREAD、HEAP_DUMP、HEAP_DUMP_SEGMENT、HEAP_DUMP_END；其他顶层性能记录可以根据声明长度安全跳过并记录支持范围。
3. CLASS_DUMP、INSTANCE_DUMP、OBJECT_ARRAY_DUMP、PRIMITIVE_ARRAY_DUMP 和标准 ROOT 类型；支持 Android 扩展时逐项声明，未知 heap 子标签无长度时必须报错，不得猜测跳过。
4. 类继承字段顺序、静态字段、引用多重边、类/类加载器关系、数组元素；primitive payload 按页读取。
5. 字符串考虑 char[] 与 compact byte[]，不足以判定编码时返回原始字段/预览不可用，避免误解码。
6. 大小模型必须说明对象头、引用宽度、对齐假设；不能把 ID 宽度直接当作堆引用宽度，或把 payload 长度等同 shallow size。
7. 栈帧和线程按 dump 实际提供内容展示；保持分段快照边界，不混合多个 snapshot。

## Java 参考与对照

克隆至少两个成熟 Java 相关项目作为只读参考，优先 Eclipse MAT、NetBeans profiler/lib.profiler.heap 或 OpenJDK 的 HPROF 读写实现。记录 URL、提交 SHA、许可证及参考文件。先读实现再写 Rust，不将 GPL/EPL 等代码直接复制进本项目。

单纯“克隆/阅读”与“执行差分测试”分别记录。优先从参考项目建立可运行的 Java 对照器，用同一真实 HPROF 比较特定测试类实例数、字段值、数组和对象关系；若某个参考项目无法构建，必须说明，不能把人工读源码算作对照测试通过。

## CLI 与数据契约

命令和 Rust 存储边界见 [CLI.md](CLI.md)。表格输出默认可读；--format json 使用 {code,message,data}，64 位地址和计数为字符串。进度和日志走 stderr，stdout 可供脚本消费。SIGINT 协作取消，查询预算用尽不得表示为不可达。

## 性能验收：必须比 MAT 更高效

目标是更低峰值内存、更短首次导入/分析时间、更低后续查询延迟。Rust 或数据库选型不是已达标证据。

- 同一批真实 dump：小/中/大，包含长链、高入度、大数组、大量字符串、多 class loader；记录 VM 版本及对象布局假设。
- 同一机器/资源限制、版本、引用/不可达策略、shallow size 定义、分析结果和输出范围；不同语义项不可直接比较速度。
- 分开测：格式扫描、索引落盘、支配树计算、完整首次处理、进程重开、热查询、冷缓存查询及导出。
- 指标：wall/user/sys 时间、峰值 RSS、数据库/索引磁盘大小、查询 p50/p95、返回条数、正确性。release 构建，重复运行，报告分布；缓存与重复导入的 hash 时间单列。
- MAT 基线通过其正式 batch/query 接口执行；本工具重开同样进程重开，首次分析与后续查询不能混测。MAT 需要 JDK 仅用于基准/对照，本工具运行不得依赖它。
- 发布目标必须在对应指标上实测优于 MAT，提升大于噪声。先建立基线后锁定具体阈值；未跑 MAT 或未达到性能目标时，只能标记功能预览，不能宣布性能验收通过。
- 内部实现以紧凑 ID、批量写入、按需 payload、迭代图算法、持久化派生结果为方向；当前共享模型 BTreeMap/Vec 是初期领域边界，不意味着已解决超大 dump 内存约束。

## 测试与审批门槛

Parser 覆盖 4/8 字节 ID、全部标准 heap 子记录、继承/隐藏字段、静态、数组、UTF8、非法长度/截断/未知标签、分段多快照。Analyzer 覆盖多根菱形共享、循环/自环/平行边、强弱引用、不可达、长链和独立 oracle。Store 覆盖大整数、全部 primitive payload、结构化查询、事务/重开、源文件移除后查询。CLI 集成必须启动新进程，覆盖 import/list/alias/DB 路径/过滤/分页/JSON/坏参数/取消/重建/失败不破坏旧结果。

工程验收：cargo fmt --check；cargo clippy --workspace --all-targets --locked -- -D warnings；cargo test --workspace --locked；release build；真实 dump CLI 冒烟；ldd/目标平台依赖检查。检查 binary 实际没有 Java/Python/Node/动态 DuckDB 依赖。所有结果写 docs/VALIDATION.md，未做项明确列出。

## 状态与历史

2026-12-06 曾初始化 Web 计划、共享模型和独立 worktree，后经用户要求停止，未完成端到端验收。2026-12-12 改为 CLI 优先，并重新授权并行实现。原始数据库实验、旧 Web 代码/契约、已有未提交内容均保留；原实验不是本次 Rust 实现或 MAT 基准的验收记录。

MAT 官方资料：[Batch mode](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/tasks/batch.html)、[Query Report（含 histogram、OQL、文本输出）](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/reference/inspections/query_report.html)。MAT 支持无 GUI 批处理/查询；本工具的本地目录与独立数据库工作流是自己的产品设计，不假称 MAT 使用同一存储布局。
