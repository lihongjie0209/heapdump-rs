# 百万 Node 导入性能归因：先优化存储使用方式和对象表示，不重写 LT

日期：2026-12-12。调查对象是冻结基线 `e2f079e` 的 release 二进制，SHA-256 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7`。**本任务只做归因、临时副本诊断和 A/B，不修改产品实现。后续优化是否有效，应由新的真实 CLI 对照验证。**

## 结论和 Top 3

当前证据不支持“DuckDB 这个引擎天生不行”，也不支持“支配树算法选错了”。主要问题是：**我们先构造了非常昂贵、全量常驻的 Rust 富对象图，再通过逐行 Appender 把重复表示写入带索引的数据库；数据库事务和图数据在内存里重叠。** LT 的计算核心占比很小。

| 顺序 | 可操作项 | 实际证据与影响量 | 下一步验收 |
| --- | --- | --- | --- |
| 1 | 批量导入/索引/事务执行路径 | 一轮低扰动诊断：表追加14.96s、派生结果追加1.43s、COMMIT7.57s；除内部分析外，存储24.26s，占该轮33.77s的71.8%。冻结二进制 perf 中 ART 索引追加链 inclusive约22.8%。临时延后5个secondary索引的实验：storage-only中位数24.26→17.60s，**观察到**约27.5%下降，DB大小不变、RSS基本不降。 | 首先只改索引构建时机，保留PK、schema、语义。对两个独立release二进制交错测真实CLI，核对查询/约束、DB表计数和多个规模；不能直接用harness观察值当发布收益。之后再评估减少每行参数Vec/逐列FFI和事务写入方式。 |
| 2 | 全量富对象与大量小字符串常驻 | 打开数据库前，parse后的RSS已达1,626,016KiB（约1588MiB），超过MAT整个处理的648.9MiB约2.45倍。1,048,099个对象、4,120,466条引用、4,078,745份字段值，拥有21,566,137个String。仅字段Vec 311MiB、引用Vec 256MiB、String buffer容量196MiB，尚不含对象BTreeMap槽和小块分配头/对齐。 | 紧凑 typed value、class级字段schema/字符串共享、引用强度enum/位置ID、顺序分块导入，减少全图与DB共存时间。每次修改分别验证逐字段/NaN/Long/继承/弱引用语义，记录parse后RSS和整个导入峰值，不能只在退出前trim。 |
| 3 | 重复的字段JSON序列化与存储 | `heap_objects.fields`包含408,707,574个JSON字符，同时`heap_fields`有4,075,983行结构化字段。临时移除前者后，其他表计数、索引名不变，DB613,167,104→527,708,160字节，稳定少85,458,944字节（81.5MiB、13.94%）；两轮峰值约低88–106MiB。storage-only观察中位数约低14.5%，但全时波动明显。 | 设计唯一权威字段表示，再让原JSON读取路径从结构化字段重建；保留static/declaring class/ordinal规则。实验写空JSON会破坏现有JSON读取路径，**不能直接发布**。验收所有字段、替代引用策略和对象详情查询后，再测导入/DB大小。 |

第一项和第三项的实验针对**当前存储使用方式**，没有更换DuckDB，也没有改LT。第二项已经由数据库尚未打开时的RSS直接证明，不能归咎为DuckDB buffer pool。

## 原始问题与同一份真实样本

独立验收的原始结果见 [COMPARISON_REPORT.md](COMPARISON_REPORT.md)：

- 真实JDK dump：`/tmp/heap-independent-validation-20261212/large.hprof`，71,374,818字节。
- dump SHA-256：`f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`。
- MAT筛选到`ScaleFixture$Node` 1,000,000个实例，另有1个Node[]。
- 冻结Rust CLI：25.432s，峰值RSS2,323,572KiB（2269.1MiB），DB约584.76MiB。
- MAT：7.339s，峰值RSS664,456KiB（648.9MiB），原始dump+索引约130.11MiB。

这是明确的性能落后，不能因为命令行查询某些项目快就宣称性能门槛通过。MAT的引用/不可达对象、大小模型和报告渲染与本工具有差别，差别需要保留说明，但不应被用作忽略当前资源膨胀的理由。

## 工具、冻结和观测方法

- `/usr/bin/perf`只是WSL内核匹配包装器，直接调用会报缺工具；已找到并实际成功使用`/usr/lib/linux-tools/6.8.0-155-generic/perf`，无须安装/更改kernel设置。
- `perf record -e cpu-clock:u -F 99 -g --call-graph dwarf,8192`对**冻结二进制**完成一次百万样本导入，4,282个样本、0 lost samples，生成35.5MB左右trace。软件CPU采样是用户态，不能覆盖kernel/I/O耗时；采样自身有扰动，不拿该次运行时间当原始基线。
- heaptrack 1.5.0、heaptrack_print可用；valgrind、strace不可用。没有运行大型heaptrack trace，避免数千万次分配回溯造成长时间/大文件扰动；本文没有把未运行的工具当证据。
- `heap-stage-profile`是独立开发harness，链接选定版本的parser/analyzer/store。细分计时使用`git archive e2f079e`出的**临时源码副本**，只加入计时和诊断开关；原产品源文件和冻结二进制不变。
- 默认运行：hash一次→parse→只读容量盘点→`Database::create`→drop DB→drop域对象；`Database::create`内部本来就会调用**一次**analyze。主表没有在它前面额外调用analyze，不能把store_create误称为纯存储。
- 显式`--analysis-first`才增加独立分析一次，工具会标记extra work；本文没有使用它构造主数据。
- 当前RSS/HWM、RssAnon/RssFile、smaps_rollup、glibc mallinfo2只在阶段边界采集。最初尝试100ms详细采样造成system时间40s、总时109.65s，该轮**已剔除时间结论**；现默认不启动采样线程，不能把重观测的109s当产品性能。
- 主机共享，其他项目存在CPU负载，OS页缓存未清空。所有诊断轮实际全时均保留，不把33.77s回填为原始25.432s，不从两个不同全时直接推导同一轮占比。

## 分段时间：同一低扰动诊断轮

这轮实际全时33.77s，user30.57s、sys3.48s、峰值RSS2,315,416KiB，DB613,167,104字节。它是独立诊断轮，不是原始冻结CLI的25.432s。

| 阶段 | 秒 | 解释 |
| --- | ---: | --- |
| harness hash（一次） | 0.119 | 原CLI为了导入前后源稳定性做两次hash，harness此处只测一次；不能完整替代CLI全时 |
| parser扫描记录 | 0.429 | 原始记录/offset/元数据扫描 |
| parser物化快照总计 | 3.905 | 包含下面的字段解码及字符串预览，不能与子项相加 |
| └ 实例字段、值文本化和引用构造 | 3.259 | per-instance字段Vec、字段名/类型/值String及边label |
| └ 字符串预览 | 0.090 | 不是主要项 |
| parse全部 | 4.342 | 只解析，不打开DuckDB |
| 容量盘点（开发诊断额外工作） | 0.532 | 不属于原CLI |
| DB schema/config | 约0.191 | 空表及索引定义 |
| DB追加对象 | 5.222 | 包括字段JSON序列化、Appender和flush |
| DB追加结构化字段 | 5.486 | 4,075,983行，已与上面对象JSON重复表示 |
| DB追加引用 | 4.056 | 4,120,466行 |
| DB追加所有表总计 | 14.965 | 包含对象、字段、引用、roots、payload等，不能与子项重复相加 |
| └ 原始数组payload读写 | 0.180 | 10,813,970字节payload、27,697个chunk；当前不是最大项 |
| analyzer直方图 | 0.063 | 包含全对象统计 |
| analyzer dense ID/CSR构建 | 2.165 | HashMap查找、多次边扫描、双向CSR |
| analyzer DFS | 0.061 | 显式栈，不递归 |
| analyzer LT semi/idom核心 | 0.190 | **不是当前耗时主因** |
| analyzer retained累加 | 0.236 | 包含按对象取shallow size |
| analyzer结果BTreeMap物化 | 0.308 | 输出有序map成本 |
| analyzer完整调用 | 3.036 | 含以上阶段及构造/析构，不能与子项重复相加 |
| DB追加派生结果 | 1.425 | dominators/retained写入 |
| COMMIT | 7.572 | 包含事务flush/索引/列压缩/落盘；不是一个纯fsync数字 |
| CHECKPOINT | 0.001 | 本轮主要工作已在COMMIT完成，不应错误地把写盘都归给checkpoint |
| Store create全部 | 27.293 | **含完整内部分析3.036s** |
| drop DB / drop域对象 | 0.055 / 1.247 | 后者要释放数千万小分配 |

所以该轮纯存储相关时间估计为`27.293 - 3.036 = 24.257s`。LT核心0.190s只占33.77s的0.56%，即便把它变成零，也不可能弥补25.432→7.339s的差距。dense图构造比LT核心约大11倍；如果之后优化分析器，先看表示/映射构造，而不是重新挑支配树算法。

## CPU采样：存储和接口成本确实存在

冻结二进制flat self CPU主要条目（用户态样本）：

| 符号/类别 | self CPU |
| --- | ---: |
| heap_analyzer::analyze_with_control（含被内联部分） | 6.28% |
| pthread_mutex_lock / unlock | 5.42% / 5.28% |
| DuckDB DictFSST CompressInternal | 5.00% |
| duckdb-rs Appender bind_parameter_values | 3.36% |
| malloc | 2.78% |
| Vec::from_iter（泛型，不能全归某一模块） | 2.62% |
| duckdb-rs Appender prepare_owned_containers | 2.48% |
| FSST compressBulk内部 | 2.34% |

ART `LocalTableStorage::AppendToIndexes`调用链inclusive约22.82%。它与mutex、上层import/commit共享样本，**inclusive percentages不能相加**，也不能直接乘原始25.432s作为wall秒数。

Appender是有内部buffer的批量写入接口，**不是每行单独SQL或单独事务**。但本项目调用的是逐行`append_row(params![...])`：duckdb-rs 1.20001.0的`src/appender/mod.rs:149..212`每行收集参数Vec、ToSqlOutput Vec和container Vec，再逐列FFI。`&String`/`str`的ToSql是Borrowed，**不能声称Rust每个字符串cell都clone一次**。字段JSON本身确实由项目显式`serde_json::to_string`新建；native引擎接收/存储数据的成本也仍存在。

## 内存清单：打开DB之前就有约1.55GiB

同一份dump parse后的精确领域计数：

| 项目 | 值 |
| --- | ---: |
| objects / classes | 1,048,099 / 850 |
| references | 4,120,466 |
| fields（包含class static副本） | 4,078,745 |
| owned String值 | 21,566,137 |
| sizeof HeapObject / FieldValue / HeapValue / Reference | 144 / 80 / 48 / 64字节 |
| 对象字段Vec backing capacity | 326,078,640字节（311.0MiB） |
| 引用Vec backing capacity | 268,435,456字节（256MiB） |
| 所有String有效内容 / capacity | 169,840,082 / 205,925,484字节 |
| 对象map已占用key+value槽字节 | 159,311,048字节 |

上述Vec是capacity乘元素size的实际布局容量，不是RSS；String只统计拥有的buffer。String的24字节头已经包含在FieldValue、Reference等结构内，**不能再乘String数加一次，避免双算**。

BTreeMap内部节点没有公开实际分配计数。工具按分支因子6、非根节点5..11占用槽、节点header/pointer假设给对象map约160.8..374.0MB范围；这**仅是节点存储估算**，不是实测。其余小map、allocator headers、size-class舍入、parser临时对象不在该capacity清单内。

关键是大量很小但独立拥有的String：4,078,745份字段分别拥有name/type/value，4,120,466条引用分别拥有label/strength，连constant kind/strong都逐条分配。这些buffer的平均容量很小，glibc小块最小chunk/对齐开销不可忽略。不能只看字符串内容约162MiB，就以为它们实际只消耗这些内存。

### 活跃数据、C++分配与allocator高水位要分开

| 阶段 | RSS KiB | 解释 |
| --- | ---: | --- |
| parse后、数据库未打开 | 1,626,016 | 大部分是活跃Rust域对象；glibc uordblks约1.388GB，另有268.4MB大块mmap |
| Store create返回，域对象仍活着 | 2,266,132 | 在域图上叠加DB事务/引擎临时分配等 |
| drop DB | 1,663,420 | 释放约603MiB DB生命周期相关驻留；不是Rust Snapshot已经释放 |
| drop域对象 | 1,405,888 | glibc uordblks已降到约2.15MB，但空闲arena页仍驻留 |
| 仅开发诊断malloc_trim之后 | 46,332 | 证明约1.3GiB是释放后allocator驻留；不是此时仍有同量活对象 |

峰值时的匿名RSS占主体，文件RSS只有约34MiB，不能把2.3GiB解释成“只是数据库文件映射/OS页缓存”。另一方面，glibc mallinfo2不涵盖所有引擎allocator/直接mmap：静态DuckDB库含`duckdb_je_malloc/mallctl`符号，但本文没有取其jemalloc实时stats，**不能把glibc差值精确命名为全部C++缓存**。DB drop差值只是生命周期归因，不能再与其它时间点差值相加当总内存。

`malloc_trim`只是本harness在数据已释放后帮助归因的诊断动作，**没有进入产品，也不是解决live peak的方案**。真正需要减少全量富模型和DB共存及小分配，而不是靠退出前trim掩盖峰值。

## 两个临时A/B实验

对相同dump、相同instrumented binary，使用环境开关，只改`/tmp`副本：

- `HEAP_PROFILE_SKIP_OBJECT_FIELDS_JSON=1`：对象表字段JSON写空字符串，仍保存结构化heap_fields。此DB供诊断，现有JSON字段读取路径会坏，绝不可当发布成品。
- `HEAP_PROFILE_DEFER_SECONDARY_INDEXES=1`：最初只建表/保留所有PK；5个`CREATE INDEX`移到导入/分析之后、COMMIT之前。与原schema的最终索引名/表计数相同。

执行顺序：基线→去JSON→延后索引，然后追加交错基线→去JSON→基线→延后索引。原始全部轮次保留，不只挑最快轮。

| 方案 | 实际全时s（全部轮次） | storage-only中位数s | append中位数s | COMMIT中位数s | 峰值RSS中位数KiB | DB字节 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 原样 | 33.77 / 35.56 / 31.54 | 24.257 | 14.965 | 8.600 | 2,312,332 | 613,167,104 |
| 去重复对象字段JSON | 24.98 / 34.93 | 20.750 | 10.955 | 8.472 | 2,215,872 | 527,708,160 |
| 延后5个secondary索引 | 23.56 / 25.74 | 17.595 | 9.945 | 6.583 | 2,312,954 | 613,167,104 |

storage-only是**每轮**`store_create - internal_analyze`后再取中位数；各列独立中位数不应相加。去JSON观察到约14.5%的storage-only下降；延后索引约27.5%。这些是有混杂的少量诊断观察，不是统计显著或原CLI的保证收益：未改的parse阶段也在2.56..4.67s波动，共享主机调度/缓存/allocator状态影响明显。正式验收要用冻结old/new CLI交错重复。

延后索引时`CREATE INDEX`计时仅约4ms，不代表整个索引构造只要4ms：事务内有大量尚未commit的本地数据，重工作仍在COMMIT。判断应看追加+commit整体，不应只看DDL阶段。该实验没有降低RSS或DB文件大小，因此它主要是时间候选，不能当内存问题已经解决。

三方案都保留1,048,099个对象、850类、4,075,983结构化字段、4,120,466引用、811 roots、1,042,436派生dominator行和27,697数组chunk，最终5个secondary索引名字相同。计数一致只是实验保真检查，不替代全语义测试；去JSON本来就不满足完整功能。

## 源码定位（冻结 e2f079e）

- [parser实例物化与字段/引用String构造](../crates/heap-parser/src/lib.rs#L638)：缓存layout之后，仍为每个实例构造FieldValue/HeapValue和label；[数值文本化](../crates/heap-parser/src/lib.rs#L971)。
- [共享领域布局](../crates/heap-model/src/lib.rs#L66)：HeapValue的type_name/value都是String；FieldValue拥有name；Reference拥有label/strength。
- [analyzer的图构建、LT和结果物化边界](../crates/heap-analyzer/src/lib.rs#L50)：CSR构建与LT是不同阶段，不能将整个analyze耗时命名为LT。
- [Store导入与内部analyze调用](../crates/heap-store/src/lib.rs#L215)：表导入之后再分析并保存；[对象JSON和结构化字段双写](../crates/heap-store/src/lib.rs#L280)；[导入前创建索引的schema](../crates/heap-store/src/lib.rs#L471)。
- [JSON读取依赖](../crates/heap-store/src/queries.rs#L467)：object_row直接解析heap_objects.fields，fields命令及load_snapshot/替代引用策略重分析依赖它；去重复列必须同步迁移读取者，不能只改写入端。
- [CLI前后hash和域对象生命周期](../crates/heap-cli/src/app.rs#L227)：源文件完整性检查有理由保留，当前约0.1s量级的hash不是最优先项。

行号是冻结版本的定位提示；后续优化会移动代码，精确版本见证据provenance中的commit。

## 可复跑工具与证据

工具在 [tools/profiling](../tools/profiling/)：

```sh
# 只构建独立harness，不覆盖heapdump。借用已存在的匹配静态DuckDB发行版。
python3 tools/profiling/build.py --source-root /path/to/heapdump-rs \
  --source-ref e2f079e --instrument-stages

python3 tools/profiling/run.py \
  --binary tools/profiling/heap-stage-profile-instrumented \
  --dump /path/to/large.hprof --output /tmp/new-profile \
  --trim-diagnostic

# 两个开发诊断实验，必须使用全新输出目录。
# --experiment skip-object-field-json
# --experiment defer-secondary-indexes

python3 -m unittest discover -s tools/profiling -p 'test_*.py'
```

脚本生成临时独立Cargo workspace，用`git archive`固定源码，原始crate不改；store default-features=false并链接同一静态DuckDB。默认无高频采样；`--sample`是可选、明显扰动的排查模式，不用于时间对照。Rust allocation tracking也是可选开发功能，本次未使用它形成“精确Rust活跃字节”的结论。

[证据目录](../tools/profiling/evidence/20261212/)保存固定输入/二进制指纹、全轮次统计、单轮细分/内存状态、domain容量、DB计数与CPU符号摘要。35.5MB perf.data、各实验600MB左右的数据库及原始trace位于`/tmp/heap-performance-analysis-20261212`，不提交进仓库。工具Python与GNU time仅是开发依赖，不改变产品的单二进制运行要求。

## 优化顺序和拒绝条件

1. 首先只改导入索引/事务路径；实际CLI而非临时harness，检查默认与include-weak、OQL/SQL IN/Long/LIKE、字段继承、源文件删除后查询、冻结诊断时的84项回归及大样本计数（后续候选当前88项由协调者另记VALIDATION.md，本文不代替当前验收记录）。若速度变化落在噪声内或查询/约束回归，不宣称成功。
2. 再独立改富模型表示和生命周期。目标是**parse后RSS与整体峰值**同时下降，并保持领域值精度/对象关系。不要把glibc trim后RSS当live footprint，也不要只测小fixture。
3. 再消除重复JSON表示，迁移所有读取者并测试一致性，确认81.5MiB空间收益可保留；单独测导入、字段查询、替代策略和完整DB自包含能力。

当前没有理由先换掉已通过独立oracle的LT，或仅凭上述结果切换数据库。待这些可量化的用法问题修复、同语义基准仍落后时，再用同一schema/工作量评估引擎替换，不能把实现问题直接归因于Rust或DuckDB的语言标签。
