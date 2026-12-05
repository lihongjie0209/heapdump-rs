# JVM Heap Explorer 开发计划与任务拆分

更新时间：2026-12-06。状态：已批准架构，开始并行实现。本文记录任务负责人、依赖、验收结果；没有通过验收的能力不得标记完成。

## 目标与约束

实现 Rust HPROF 解析器、独立分析器、DuckDB 持久化、Web 后端及 React + TypeScript + shadcn UI。保留现有数据库选型实验。第一条可用链路为：真实 HPROF 上传 → 后台解析/分析 → 类直方图 → 类实例 → 对象字段/引用 → GC Root 路径和支配树。

所有业务接口 POST；请求 JSON，文件分块上传作为唯一例外使用 multipart/form-data。所有响应统一 `{code,message,data}`，包括非 POST、未知路径、JSON/multipart 提取失败和后台任务错误。进度使用 POST 轮询。64 位标识和计数通过字符串传输。详见 [API.md](API.md)。

本轮实现可运行的端到端版本，并通过真实 JDK dump、确定性二进制 fixtures、图算法 oracle 和浏览器流程验收。“完整解析器”以支持矩阵定义，不得把只解析对象数量或跳过未知 heap 子记录称为完整支持。超大 dump 的内存优化另列规模验收，不能根据此前合成数据库实验声称 Rust 全链路已验证百万对象。

## 架构与目录

```text
React UI → POST API → Task/Upload service → heap-parser → heap-model
                                 └──────→ heap-analyzer → heap-store (DuckDB)

crates/heap-model       共享领域类型（协调者维护）
crates/heap-parser      格式解码、类继承字段、按页读取数组/字符串
crates/heap-analyzer    引用策略、可达性、支配树、retained size、Root 路径
crates/heap-store       DuckDB 导入、查询、重开、派生结果持久化
crates/heap-server      HTTP、multipart、文件生命周期、任务、统一响应
web/                   React/Vite/TypeScript/shadcn 页面和测试
tests/fixtures/        自建、可分发的 HPROF fixture 或生成脚本
references/            忽略提交的上游参考源码
docs/                  计划、API、格式支持、参考来源、验收记录
```

解析器和分析器不得依赖 HTTP、Tokio Web 框架或前端 DTO。分析器输入 Snapshot、AnalysisOptions，输出 AnalysisResult；存储和接口分别适配领域模型。

## 角色与独立工作区

协调者负责契约、共享模型、Git 合并、代码审批、端到端测试和状态记录。用户已授权并行开发；子任务在 HERDR 创建的独立 worktree 上提交，父工作区保留原始实验。

受当前四个并发槽限制，按波次派发，最多同时运行三个子 Agent。前端至少两个独立任务，后端按引擎、HTTP/存储分工；第二波再将解析与分析的补充验证分别派发，避免共享文件争用。

| 编号 | 负责人/工作区 | 任务 | 依赖 | 验收 | 状态 |
| --- | --- | --- | --- | --- | --- |
| CO-01 | 协调者/父工作区 | 项目初始化、共享类型、API 契约、开发计划 | 无 | 契约可被前后端独立实现 | 实施中 |
| BE-01 | engine / backend-engine | Rust HPROF parser；Java 参考实现；二进制/真实 dump 测试 | CO-01 | 4/8 字节 ID、所有标准 heap 子记录、继承字段、数组、分段快照、损坏文件处理 | 待派发 |
| BE-02 | engine / backend-engine | 独立 analyzer crate；强弱引用、可达性、支配树、retained、Root 路径 | heap-model；无需等待 HTTP | 多根、环、共享、孤立对象、弱捷径；删除对象 oracle | 待派发 |
| BE-03 | api / backend-api | Axum 服务、上传续传、任务、统一错误、DuckDB 存储与查询 | CO-01；先按引擎函数签名开发 | 所有接口 POST；multipart 特例；跨重启查询；API 集成测试 | 待派发 |
| FE-01 | frontend-foundation | Vite/React/shadcn、应用壳、POST 客户端、类型、上传/文件/任务页面 | API 契约 | 真正上传、恢复、错误与进度；精度测试；build/typecheck | 待派发 |
| FE-02 | frontend-workbench（第二波） | 概览、类、实例、对象、数组、引用、支配树、Roots、线程页面 | FE-01 共享客户端/组件 | 不使用生产假数据；URL 可定位；加载/空/失败/截断状态 | 待派发 |
| QA-01 | 协调者，必要时委派 | 真实 Java dump、Java 对照、跨模块和浏览器 E2E | BE/FE 合并 | 上传到 Root 路径全链路；所有错误响应封装 | 待执行 |
| CO-02 | 协调者 | 审批合并、测试报告、启动说明、未完成项清单 | 各任务完成 | fmt/clippy/tests/frontend build/E2E，证据可复跑 | 待执行 |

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

## 测试分层与审批门槛

- Parser 单元：每类记录/primitive 类型、边界 ID、空数组、继承/隐藏字段、Unicode、非法长度、未知 heap tag、截断、分段/多快照。
- Analyzer 单元：多根菱形共享、环、自环、平行边、弱边、不可达；idom 与 retained 通过独立删除可达性 oracle；路径状态区分 unreachable/depth_limit/budget/cancelled。
- Store 集成：批量持久化、按类和对象查询、双向引用、派生结果、关闭重开、64 位 ID、排序/游标边界。
- API 集成：multipart 分块/重传/乱序/完整性、取消/重试、解析错误、非法 JSON、非 POST、404/405、统一 envelope、分页和结果未就绪。
- Frontend：POST 客户端封装、请求失败、BigInt 精度、上传恢复与轮询、分析页面交互；浏览器连接真实后端完成核心链路。
- 工程：cargo fmt --check；cargo clippy --workspace --all-targets --locked -- -D warnings；cargo test --workspace --locked；前端 lint/typecheck/test/build；记录实际命令和结果。

发现不满足约束的提交由协调者退回具体缺陷，修复后复审。合并不等于验收完成；最终状态必须来自父工作区复测。

## 后续里程碑

P1：先通过本轮端到端及语义验收。P2：真实大型 dump 的流式/内存预算、查询基准、崩溃恢复和后台任务调度。P3：自动泄漏嫌疑、跨快照类级对比、报表/收藏、自定义查询。跨快照不可用对象地址直接匹配身份。

## 调度与验收记录

由协调者在派发、退回、合并和验证后追加实际记录。
