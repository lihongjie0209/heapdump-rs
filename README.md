# Rust JVM Heap Analyzer

从 0.2.0 起，默认创建快速索引。每份 dump 对应一个 .heap 文件，**请保留原始 HPROF，保持内容和路径不变**。要获得可单独迁移的快照，使用 `heapdump import app.hprof --standalone`。纯 Rust 二进制，无需 Java、Python、Node 或 DuckDB。
**从 0.1.x 升级** 旧版 RHEAP002 快照请保留对应版本的程序打开。若仍有原始 HPROF，可使用 `heapdump --catalog-dir ./catalog-v2 import app.hprof --name app` 在新目录重建。详见 [0.2.0 发布说明](https://github.com/lihongjie0209/heapdump-rs/releases/tag/v0.2.0)。

预编译程序：[GitHub Releases](https://github.com/lihongjie0209/heapdump-rs/releases)。当前版本为 0.2.0，提供Linux x86_64/ARM64、macOS Apple Silicon及Windows x86_64。下载对应压缩包并核对SHA256SUMS，解压后直接运行heapdump（Windows为heapdump.exe）。

[CI](https://github.com/lihongjie0209/heapdump-rs/actions/workflows/ci.yml) · [自动发布](https://github.com/lihongjie0209/heapdump-rs/actions/workflows/release.yml) · [公开证据说明](docs/PUBLICATION.md) · [Apache-2.0许可](LICENSE)

```sh
cargo build -p heap-cli --release --locked
target/release/heapdump preview app.hprof --limit 20
target/release/heapdump import app.hprof --name app
target/release/heapdump list
target/release/heapdump histogram app --limit 20
target/release/heapdump object app --id 0x1234
target/release/heapdump path app --id 0x1234 --max-visited 2000000
target/release/heapdump query app --oql 'SELECT * FROM java.lang.String LIMIT 10'
target/release/heapdump query app --sql 'SELECT * FROM histogram ORDER BY shallow_size DESC LIMIT 10'
```

运行单元/集成测试：`cargo test --workspace --locked`；发布和动态依赖检查：`tools/build/release.sh`（打印实际输出位置，遵循Cargo target-dir配置，见[构建缓存](docs/BUILD_CACHE.md)）。上面示例路径适用于没有自定义target-dir的环境。

- [开发计划与任务拆分](docs/DEVELOPMENT_PLAN.md)
- [CLI 命令和数据契约](docs/CLI.md)
- [原生快照设计与任务状态](docs/MAT_STORAGE_PLAN.md)
- [当前 V5 文件格式与类索引](docs/NATIVE_FORMAT.md)
- [最新性能报告及大样本状态](docs/LATEST_PERFORMANCE_REPORT.md)
- [验证状态](docs/VALIDATION.md)
- [性能瓶颈 Top 3](docs/PERFORMANCE_ANALYSIS.md)
- [初始原生版本冻结性能报告](docs/NATIVE_PERFORMANCE_REPORT.md)
- [实际火焰图与热点归因](docs/NATIVE_FLAMEGRAPH.md)

当前开发版 V5 支持直接预览 HPROF 直方图、自然有序段归并、紧凑引用索引和单前驱链收缩。V5 对大索引和支配树结果分块压缩，可直接读取 V4 快照。更早的快照需要原版本读取，或从 HPROF 重新导入。V2已有真实H2堆验证，报告中已测版本与候选严格分开。现有查询是明确的 SQL/OQL 子集，不宣称 MAT 全功能兼容。原型性能报告与新版本测量分别保留。

下面保留早期存储选型实验；它不代表 Rust 全链路或对 MAT 的性能已经达标。

# JVM Heap 存储引擎验证

使用合成对象图比较 DuckDB 和 LadybugDB，先验证存储、查询与分析结果落盘，不实现 HPROF 解析器，也不实现自定义存储引擎。

- [数据建模和测试方法](MODEL.md)
- [实测结果](results/SUMMARY.md)
- [语义校验结果](results/semantic-validation.json)

## 本轮结论

已测试 1 万、10 万、100 万、300 万对象，最大约 632 万条引用。两引擎都能承载模型、查询引用关系、过滤弱引用，以及持久化分析结果，不需要先自研存储引擎。

当前建议首版使用 DuckDB：在本轮模型和查询下，它的高入度对象分页、128 跳路径和全图强引用可达性表现更好，SQL 也能直接承载类统计。LadybugDB 在最大规模占用更小（约 235 MiB 对比 342 MiB），4 跳原生查询略快，保留为候选。这个判断不代表所有真实 heap 图上的性能排名。

两个引擎的逐层应用 BFS 都在较大的不可达循环上耗尽 10 秒预算；应改用引擎原生遍历，或批量导出后运行应用算法。不能把每个对象的邻接查询当作完整图算法的执行方式。

支配树和 retained size 只完成小图语义与结果落盘校验，未验证大图计算性能。所有性能数据来自合成图，尚未验证真实 HPROF、Rust 绑定或超内存规模。

## 复跑

```bash
python3 -m venv .venv
.venv/bin/pip install -r requirements.txt
.venv/bin/python validate.py
.venv/bin/python bench.py --rebuild --sizes 10000 100000 1000000 3000000
.venv/bin/python report.py
```

`--rebuild` 只替换 `data/<size>/<engine>/` 中本工具生成的数据库；不修改其他路径。生成的 CSV 和数据库保留在 data/，已被 .gitignore 忽略。结果和日志在 results/。没有 `--rebuild` 时，已有数据库不会被覆盖，重复建表会报错。

单独在已有数据库上复跑查询：

```bash
.venv/bin/python bench.py --worker --engine duckdb --phase query --n 1000000
.venv/bin/python bench.py --worker --engine ladybug --phase query --n 1000000
```

两个驱动调用的是各引擎原生执行器。使用 Python 是为了隔离存储选型，当前没有验证 Rust 绑定的构建或 ABI 集成。大规模测试中的图路径执行在数据库内或通过批量邻接查询完成，两种方式分别记录。validate.py 的支配关系/retained size 计算只针对 12 对象小图。

测试通过与性能预算分开：语义错误标为 fail 并产生非零退出码；超过查询/BFS 预算标为 timeout，保留在结果中，不算 pass。不要只看进程退出码判断性能是否满足需求。
