# CLI 验证状态（2026-12-12）

最新方向已调整为 [Rust 重实现 MAT 快照索引](MAT_STORAGE_PLAN.md)。本文记录已完成的 DuckDB 原型验证，不能当作新存储的验收结果。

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

实际六轮交错性能和数据一致性复验正在执行，协议见 [INDEX_AB_PLAN.md](../tools/validation/INDEX_AB_PLAN.md)。尚未据此批准性能收益，也没有宣称快于 MAT。

## 已知边界

基线的 LIKE 子串误匹配已在候选源码改为全匹配并通过回归，但完整 MAT 语法与方法库不在当前实现范围。默认大图路径预算可能截断，必须显式报告；大小模型仍是有文档的估计，不能声称所有 retained 字节与 MAT 等价。字段链验证发现：缺少 `java.lang.Class` 的合成 dump 使用解析器的类身份回退时，类源可能误纳类对象；本轮未改变该模型边界，也未用过滤掉所有类对象的方式掩盖它。

发布/删除对普通目录 I/O 失败有补偿；突然断电、崩溃恢复、磁盘耗尽、Windows rename 和同一 DB 跨进程并发访问仍未完整验证。
