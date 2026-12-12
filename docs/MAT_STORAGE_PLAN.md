# Rust 重实现 MAT 快照与索引架构

2026-12-12：按用户最新方向，主存储从 DuckDB 关系表转向参考 MAT 的专用快照索引。既有 DuckDB 文件、冻结二进制、对比报告与原始实验全部保留；正在执行的索引时机 A/B 仅作为历史验证完成，不继续扩大 DuckDB 调优工作。

实施状态：R0–R5 首个闭环与字段标签修复已集成，源码 `6ef8d8a`；105项工作区测试及Clippy通过。解析为compact facts、稠密LT、原生容器、按需字段/数组、直接索引反向BFS、独立IR解释执行和CLI已接通。R6代表性五次导入及精确语义差分通过；通用字段查询退化，整体性能目标未通过，见[新版报告](NATIVE_PERFORMANCE_REPORT.md)。当前R1为固定宽记录/分页缓存，压缩与外排明确未完成。

用户进一步明确“不需要兼容”：新版本没有DuckDB reader、迁移器或兼容构建选项；旧crate已退出工作区，旧源码及实验仅保留作历史参考。

## 设计依据

固定参考：Eclipse MAT `61b76295aecbb137dbdd4d635c5b3f8c43db8274`。

- [IndexManager.java](https://github.com/eclipse-mat/mat/blob/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.parser/src/org/eclipse/mat/parser/index/IndexManager.java)：对象地址、所属类、入/出引用、支配关系和 retained size 的专用索引。
- [IndexReader.java](https://github.com/eclipse-mat/mat/blob/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.parser/src/org/eclipse/mat/parser/index/IndexReader.java) 与 [IndexWriter.java](https://github.com/eclipse-mat/mat/blob/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.parser/src/org/eclipse/mat/parser/index/IndexWriter.java)：分页整数数组、压缩页及一对多索引的读写路径。
- [HprofHeapObjectReader.java](https://github.com/eclipse-mat/mat/blob/61b76295aecbb137dbdd4d635c5b3f8c43db8274/plugins/org.eclipse.mat.hprof/src/org/eclipse/mat/hprof/HprofHeapObjectReader.java)：通过对象位置索引回到 dump，按需读取对象与数组。

MAT 不是可直接嵌入 Rust 的通用数据库库。这里重实现它的数据布局与访问思想，不以兼容其磁盘文件格式为目标，也不逐行翻译 Java。参考源码为 EPL-2.0；不直接复制其实现，沿用项目参考来源与许可证记录要求。

性能依据见 [PERFORMANCE_ANALYSIS.md](PERFORMANCE_ANALYSIS.md)：数据库打开前富对象图已占约1.55GiB；LT 核心仅0.12–0.19秒。换掉数据库但仍保留全量对象/字段字符串模型，无法解决这部分内存。因此迁移包含解析后的表示与构建流水线，不只是更换 heap-store 的数据库调用。

## 保留和调整

保留 HPROF 格式校验、现有独立算法 oracle、已验证 LT、CLI/catalog 工作流和 SQL/OQL→逻辑 IR 前端。图算法改接紧凑索引访问接口；IR 增加独立执行器，不能继续依赖生成 DuckDB SQL。SQL 仅支持已声明的子集，不承诺重新实现完整关系数据库。

保留每 dump 一个文件、解析一次、移走原 dump 仍可查。MAT 的 HPROF 读取器依赖原始 dump，这一点不能直接照搬：新容器必须包含查询需要的对象/数组原始数据及类 schema。第一阶段可评估内嵌原 HPROF 字节区，借助 offset 定位按需解码；后续再评估专用 payload 布局。两者均须计入磁盘基准，不借用未计费的外部源文件。

## 模块与任务

下表是任务拆分；新 crate 名称、文件格式及 Rust trait 需协调者审查冻结，当前未添加到 Cargo workspace。

| 任务 | 所有者 | 交付与边界 | 验收 |
| --- | --- | --- | --- |
| R0 源码/契约 | root；store/analyzer 只读审查 | 固定 MAT 源码映射、快照访问 trait、文件布局版本、地址与稠密ID区别、内存预算 | 所有权与错误/NULL/缺失语义冻结后实施 |
| R1 分页索引 | store Agent | heap-index 候选：地址↔稠密ID、o2class、入/出引用、idom/retained；分页压缩整数与有界缓存 | 随机访问/跨页/空页/大整数、坏offset/截断/校验、关闭重开、容量预算 |
| R2 快照构建 | parser Agent；root 协调 model | 多遍或分块构建，字段schema按类共享，typed值不文本化，全量富Snapshot退出主导入路径；原始对象/数组按需解码 | 所有现有格式回归，继承/静态/隐藏字段、NaN/Long/null、无外部dump可读、百万规模峰值 |
| R3 图分析接入 | analyzer Agent | 图接口使用稠密ID与邻接索引；复用LT、引用策略、路径预算语义；保留必要边类型与标识 | 随机图oracle、长链、共享/环/弱引用、路径截断、与旧版结果对照 |
| R4 查询执行 | query Agent；root 冻结IR | SQL/OQL共同IR→索引扫描/过滤/投影/聚合/遍历，不通过SQL文本执行；所有支持子集明确 | 与旧版及MAT差分；大整数、NULL、LIKE全匹配、字段链、排序分页与预算 |
| R5 CLI/容器 | root | 单文件header/section目录、版本、检查、临时构建与原子发布；catalog登记原生文件并拒绝非原生格式 | 坏文件、取消、发布失败保旧文件、跨进程无源重开、独立单二进制 |
| R6 独立验收 | validation Agent | 原三规模输入、固定版本同语义对比；新旧存储与MAT导入/内存/磁盘/查询 | 完整报告保留全部胜负；不以解析器单测代替产品验收 |

实施顺序：R0 → R1/R2并行 → R3/R4 → R5整合 → R6。先完成“导入—关闭—重开—对象/直方图/引用/路径”纵向闭环，再扩大查询能力；避免先做一个通用数据库再接堆分析。

## 兼容和发布门槛

旧版 DuckDB 文件不是新版本的输入，不实现兼容读取或迁移。使用原始 HPROF 重新导入生成 `.heap`；新格式验证失败时不覆盖原文件。历史二进制/结果保存作独立对照，不进入新版本运行依赖。

新存储必须通过已支持的字段/数组/快照隔离/引用策略/查询语义回归，且分别记录 parse/build/analysis/发布、重开查询、峰值RSS和包含payload的总磁盘大小。参考 MAT 不能替代实际性能验证，也不承诺未经测量的提升倍数。
