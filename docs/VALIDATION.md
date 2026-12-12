# CLI 验证状态（2026-12-12）

最新方向已调整为 [Rust 重实现 MAT 快照索引](MAT_STORAGE_PLAN.md)。本文记录已完成的 DuckDB 原型验证，不能当作新存储的验收结果。

## 原生实现当前状态

最终验收版本更新为 `6ef8d8a`，binary SHA-256 `d059c0ad77c3ab19c2e44a4414e00804cd62849d336329484f09fd12eec56f41`。105项工作区测试、fmt/Clippy及该二进制9项故障QA通过，QA本地证据 `/tmp/heap-cli-review-lqwbujuc`。原生release保存在 `var/native-6ef8d8a/heapdump`，可执行体8,234,808字节。

独立验收5次新导入与单文件搬迁后精确签名全部通过。大样本导入中位5.77秒、RSS551.39MiB、文件353.39MiB；NULL字段统计30.80秒等通用查询严重退化，尚未达到整体性能目标。[新版中文报告](NATIVE_PERFORMANCE_REPORT.md)及[独立原始报告](../tools/validation/NATIVE_PERFORMANCE_REPORT.md)包含全部样本、查询分布和限制。

以下 `0692c84` 是该版本之前的构建回归记录：其原生独立验收在字段标签差异处停止，随后修复并用新版本重新测量，没有混合两个SHA的样本。

产品源码 `0692c84`：DuckDB退出workspace、Cargo依赖、feature与CI；不提供旧文件读取或迁移。原生导入、单文件关闭重开、source移除后的字段/数组、内置分析命令、SQL/OQL共同IR执行已接通。原生页为固定宽记录，压缩/外排未完成。

已通过 `cargo test --workspace --locked -j2` 共104项（analyzer21、CLI单元9、跨进程6、parser24、查询前端22、独立执行器13、snapshot9）；`cargo fmt --all --check` 与 `cargo clippy --workspace --all-targets --locked -j2 -- -D warnings`通过。路径16组随机图、多策略多预算与dense oracle交叉验证；孤立UTF16 surrogate与真实U+FFFD不再错误等同；取消贯通索引/弱分析/执行器。

该旧候选的release及小样本失败证据单独保留；最终三规模结果见上方6ef8d8a报告。原生设计边界见MAT_STORAGE_PLAN.md和crates/heap-snapshot/README.md。

## 已拒绝的索引时机优化

下述d4df122候选在六轮真实CLI交错实测中退化：中位32.48s，冻结27.29s，慢19.02%；文件大小不变，内存略增。产品改动已在 `6de54f3`撤回。完整证据见 [INDEX_AB_RESULT_D4DF122.md](../tools/validation/INDEX_AB_RESULT_D4DF122.md)。以下候选检查作为历史记录保留，不是仍待验收或已接受的优化。

## 冻结对照基线

源码 `e2f079e4f7c0144ea134013d92fa9462718c7d46`，release SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`。完整环境、三个真实规模输入、MAT 对照、功能与失败证据见 [COMPARISON_REPORT.md](COMPARISON_REPORT.md)。基线尚未达到性能目标，后续源代码修复不能改变其原始结果。

## 延后索引候选

源码 `d4df1227cf770cc369f477f551ac6b6685f60fae`，release SHA-256 `5dec719a3c03f454a381150221608efd5592ea4ee57d9ed7d85706f905c94a25`。保存于 `var/candidate-d4df122/heapdump`，冻结版本保存于 `var/frozen-e2f079e/heapdump`；两个本地制品均不提交 Git。

相对基线，导入路径的产品改动为：二级索引在批量数据写入后、事务 ready 前建立；主键/唯一性、schema 版本、数据和查询接口不变。源码同时包含独立的查询兼容修复与扩展，具体见 [QUERY_EVOLUTION.md](QUERY_EVOLUTION.md)。索引优化的实际收益需要完整 CLI 导入对照，不能用阶段搬移或仅建索引语句耗时判断。

已通过：

- `cargo test --workspace --no-default-features --locked -j2`：88 项测试，包括 18 图分析、16 parser、22 查询前端、19 store、8 CLI 单元和5跨进程测试。
- 新增跨进程测试在移走源 dump 后执行字段链、Long 字面量、`@clazz.name` LIKE 全匹配及 SQL IN/BETWEEN/NULL 三值逻辑。
- Store 索引阶段取消和 DDL 错误均回滚，不登记 ready；关闭重开检查全部5个二级索引和主键约束。
- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --no-default-features --locked -j2 -- -D warnings`、源文件 diff-check。
- 静态 DuckDB release 构建；`ldd` 仅列出系统 libc/libm/libgcc_s/loader，无动态 DuckDB 或 libstdc++；`PATH=/nonexistent` 仍可执行 `--version`。
- `python3 tools/qa/review_cli.py --binary /root/code/heapdump-rs/var/candidate-d4df122/heapdump --fault-publication`：9 项通过。本次本地证据目录 `/tmp/heap-cli-review-nzw9ngty`。

Rust 检查和构建使用同一环境：`CARGO_TARGET_DIR=/root/code/heapdump-rs/target/static`、`DUCKDB_LIB_DIR=/root/code/heapdump-rs/target/duckdb-static-v2.0.1`、`DUCKDB_STATIC=1`。官方归档的校验与可复跑构建见 `tools/build/release.sh`。这是 Linux 单二进制运行时验证，不是完全静态 libc 或跨平台发布验证；远程 CI 尚未执行。

历史六轮交错性能和数据一致性复验已经完成并拒绝该优化，协议见 [INDEX_AB_PLAN.md](../tools/validation/INDEX_AB_PLAN.md)。该候选无实测性能收益，也没有宣称快于 MAT。

## 已知边界

基线的 LIKE 子串误匹配已在候选源码改为全匹配并通过回归，但完整 MAT 语法与方法库不在当前实现范围。默认大图路径预算可能截断，必须显式报告；大小模型仍是有文档的估计，不能声称所有 retained 字节与 MAT 等价。字段链验证发现：缺少 `java.lang.Class` 的合成 dump 使用解析器的类身份回退时，类源可能误纳类对象；本轮未改变该模型边界，也未用过滤掉所有类对象的方式掩盖它。

发布/删除对普通目录 I/O 失败有补偿；突然断电、崩溃恢复、磁盘耗尽、Windows rename 和同一 DB 跨进程并发访问仍未完整验证。
