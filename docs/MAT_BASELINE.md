# Eclipse MAT 实际命令行基线

日期：2026-12-12。状态：**MAT 官方发行版已实际运行；当前只完成小型真实 HPROF 的基线流水线验证。Rust CLI 尚未在这份基线中测量，性能发布门槛未通过。**

## 发行版与来源

- 官方 [下载页](https://eclipse.dev/mat/download/) 当前发行版：MAT 1.17.0.20260601，Linux GTK x86_64 standalone。
- 直接下载 URL：`https://download.eclipse.org/mat/1.17.0/rcp/MemoryAnalyzer-1.17.0.20260601-linux.gtk.x86_64.zip`。
- 实际下载归档 SHA-256：`e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`。
- 实际 API plugin：`org.eclipse.mat.api_1.17.0.202606011933.jar`。
- 只在忽略提交的 references/ 中解压运行，不把 MAT 或 Java 代码链接进 Rust 产品。MAT 依赖 JDK 仅用于开发对照。
- [官方 batch 文档](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/tasks/batch.html)与 [Query Report 文档](https://help.eclipse.org/latest/topic/org.eclipse.mat.ui.help/reference/inspections/query_report.html)确认 headless query、文本输出及复用已解析快照的方式。

## 实际样本和命令

样本来自 parser Agent 生成的 JDK21 HotSpot dump：`/tmp/heap-parser-java.tCqqIO/fixture.hprof`，5,773,512 字节，SHA-256 `f702c456a32d2b5734931ff9e9ecfccea0eed031fb1d81270c7ec3eb43bdf8d5`。fixture 的生成源为 `tools/parser/DumpFixture.java`，带循环、弱引用、中文字符串及各 primitive 数组。它是 JVM 的真实 dump，不是自制二进制 fixture。

测量使用 Linux WSL2、18 个逻辑 CPU 的共享机器；MAT `-XX:ActiveProcessorCount=2`、`-Xmx1024m`，Temurin 21.0.11。没有清空 OS 页缓存。输入拷贝不计时，Java/Eclipse 新进程启动、索引打开、查询和 TXT 报告渲染/写盘计时。

```sh
MAT_HOME/ParseHeapDump.sh -data /path/to/private-workspace fixture.hprof \
  -keep_unreachable_objects '-command=histogram DumpFixture.*' \
  -format=txt -unzip -limit=100000 org.eclipse.mat.api:query \
  -vmargs -Xmx1024m -XX:ActiveProcessorCount=2 \
  -Djava.awt.headless=true -Duser.language=en -Duser.country=US
```

每套测量使用独立 Eclipse workspace（-data），避免写入源码工作目录。首次在全新目录拷贝 dump，确认不存在 `.index` 后执行；日志实际包含扫描、建立索引、支配树和 retained size 计算。随后每次启动新的 MAT 进程，用同一索引执行同一条类过滤 histogram；日志实际包含 `Reopening parsed heap dump`，没有把重新解析混入后续查询。

## 实测数字

| 操作 | GNU time wall | peak RSS |
| --- | ---: | ---: |
| 首次解析 + 索引 + dominator/retained + 过滤 histogram | 6.44 s | 267,004 KiB |
| 新进程重开同一索引查询，第1轮 | 2.94 s | 156,544 KiB |
| 新进程重开同一索引查询，第2轮 | 2.91 s | 154,408 KiB |
| 新进程重开同一索引查询，第3轮 | 2.52 s | 157,148 KiB |

脚本另记录高精度外部 wall（包含 GNU time 包装开销）：重开 p50 2.936 s、三样本 nearest-rank p95 2.981 s。三次不足以建立可靠尾延迟分布，不能据此声称生产 p95。

MAT 索引（含 threads）共 1,998,993 字节。源 HPROF + 索引共 7,772,505 字节，不包含报告目录/zip。Rust 数据库计划自包含 payload，因此空间比较必须同时报告 MAT 的源文件，不能只拿 MAT 索引大小和完整 DB 比。

实际文本查询结果只有 `DumpFixture$Node`：**3 个实例、96 字节 shallow**。该计数与 fixture 的三个 Node 构造对应。此文件尚未包含 Rust CLI 查询对照结果；后续脚本会自动比对同名前缀的非零实例数，失败会非零退出，不把仅运行命令算作一致性通过。

原始摘要、完整命令、Java 版本、发行版指纹、原始 MAT 日志和文本结果保存在 [证据目录](../tools/benchmark/evidence/mat-fixture-20261212/summary.json)。最早探索性运行的全类 histogram（8.19 s）未用作上表，以免混淆不同查询范围。

## 可复跑脚本

```sh
# 开发机安装参考发行版；下载并校验固定 SHA，不需要 GUI。
MAT_HOME=$(python3 tools/benchmark/fetch_mat.py)

# 只跑 MAT：每次输出目录必须全新，避免意外复用旧解析结果。
python3 tools/benchmark/run_baseline.py \
  --dump /path/to/fixture.hprof --mat-home "$MAT_HOME" \
  --class-prefix DumpFixture --repetitions 3 \
  --output references/baseline-new

# Rust CLI 发布构建就绪后，同一个脚本再测它的 import/过滤 histogram。
HEAPDUMP_BIN=/path/to/heapdump python3 tools/benchmark/run_baseline.py \
  --dump /path/to/fixture.hprof --mat-home "$MAT_HOME" \
  --class-prefix DumpFixture --repetitions 3 \
  --output references/baseline-comparison-new

python3 -m unittest discover -s tools/benchmark -p 'test_*.py'
```

脚本只用开发环境 Python 标准库、GNU `/usr/bin/time` 和 MAT 的 Java 环境。`HEAPDUMP_BIN` 可改用 `--heapdump-bin`。原始命令、wall/user/sys、峰值 RSS、source hash、输出行、索引/数据库空间均落盘；超时终止整个子进程组，避免遗留 Java 进程。

## 尚不能声明等价/性能达标的事项

1. 只有一个约5.5 MiB dump；JVM/Eclipse 启动时间占比很高，不能推断大型堆处理或长期查询性能。尚未验证中大型真实 dump、冷缓存、稳定 p95 或完整查询族。
2. MAT 使用 `-keep_unreachable_objects` 保留对象，才能与 Rust 的“保留全部对象”histogram 比较。但 MAT 对这些对象的根/支配树处理可能不同，Rust 又只对真实 GC roots 可达对象提供 retained；不能直接把完整 import pipeline 时间解释为完全同语义算法速度。
3. MAT 日志自动检测 compressed references。Rust 的 shallow size 根据显式布局假设计算；除非逐项对齐，先比较实例数而非全局 shallow/retained 数字。
4. 两边过滤查询返回同一类的实例汇总，但 MAT 写 TXT 报告、Rust 写 JSON，属于用户端到端命令体验比较，不是无输出的引擎微基准。当前 MAT限定2CPU，Rust线程上限也须记录/对齐。
5. Rust import 会额外保存全部 payload，MAT 依赖外部 HPROF；需要单列原始数据复制、解析、索引、dominator、查询及源数据/数据库空间，而不能选择性省略工作量。
6. benchmark summary 的 performance_gate 保持 `not_evaluated` 或 `not_evaluated_due_to_semantic_and_output_differences`。父协调者完成更广泛、同语义 release 测试后才能决定门槛，不由脚本根据一次比值自动宣称优于 MAT。
