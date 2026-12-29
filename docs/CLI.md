# CLI V1 契约

二进制名 heapdump。默认创建引用本地 HPROF 的快速索引，也支持独立快照。

```sh
heapdump preview app.hprof --limit 20
heapdump import app.hprof --name prod-20261212
heapdump list
heapdump info prod-20261212
heapdump summary prod-20261212
heapdump histogram prod-20261212 --search java.lang --limit 30
heapdump instances prod-20261212 --class-id 123
heapdump object prod-20261212 --id 0x1234
heapdump fields prod-20261212 --id 0x1234
heapdump refs prod-20261212 --id 0x1234 --direction in
heapdump array prod-20261212 --id 0x1234 --start 100 --limit 20
heapdump path prod-20261212 --id 0x1234 --max-depth 256
heapdump dominators prod-20261212 --limit 20
heapdump roots prod-20261212
heapdump threads prod-20261212
heapdump report prod-20261212 --format json
heapdump query prod-20261212 --sql 'SELECT * FROM histogram LIMIT 10'
heapdump query prod-20261212 --oql 'SELECT * FROM java.lang.String s'
heapdump query --explain-ir --oql 'SELECT * FROM java.lang.String s'
heapdump register ./app.heap --name restored
heapdump remove restored
```

`preview` 直接扫描原始 HPROF，可选 `--snapshot`、`--search`、`--limit`、`--offset`。输出沿用 `histogram` 的类名、加载器、计数和浅大小估值。它不会创建快照或登记目录。每次预览都重新扫描，反复查询建议完整导入。预览跳过字段值、重复普通对象 ID、引用目标与未选择快照的堆记录检查，不能代替完整导入校验。请使用已经写完且不会变化的文件。

全局 --catalog-dir PATH 覆盖默认 `$XDG_DATA_HOME/heapdump` 或 `$HOME/.local/share/heapdump`，--format table/json，--quiet。查询接受 dump ID/唯一名称或数据库路径；不依赖当前工作目录。--snapshot N（从0开始，默认0），多 snapshot 必须在结果元数据明确显示所选值。--include-weak 选择包含非强引用的图策略；从已存索引重算，不触发原始 dump 再解析。

使用 `import --output PATH` 指定索引路径，默认为 `catalog-dir/dumps/<UUID>.heap`。重复导入相同来源时验证索引后返回 `reused=true`。--force 创建新临时数据库成功后替换目标，不先删除旧结果。--name 必须唯一，不用有歧义的名称静默选择。register 验证格式和版本并登记已有 DB；list 标明缺失 DB。remove 默认只取消登记，--delete-database 才删除该 DB，任何情况都不删除原始 dump。

默认导入直接解析原文件，写入 V6 索引。**不要删除、移动或修改 HPROF**，包括导入和查询正在运行时。每次采样最多读取 1 MiB，均匀分布在首尾及中间位置，结合规范路径和文件元数据计算 XXH64。它用于快速检测变化，无法证明所有字节一致。相同内容的不同路径分别建立索引。打开时重新验证，源文件不可用或校验失败会报错。原路径内容更新后运行 `heapdump import app.hprof --force` 重建。只打开可信索引，索引中记录了本地绝对路径。

需要删除原文件时，请先用 `heapdump import app.hprof --standalone --name portable` 生成独立的 V5 快照并确认可读。`--copy-first` 与 `--standalone` 等价，复制时计算完整 SHA-256。实验选项 `--parallel-import` 保留原有哈希优先的独立快照流程，与前两项互斥。

大文件导入自动分块。每个快照的对象列和引用列分别超过 1,048,576 条时转入带块校验的 LZ4 压缩临时文件，对象按地址归并。最后一轮归并直接写入 索引。对象、引用、大型 u32 索引和支配树结果使用独立 LZ4 块。V4 快照可直接读取。更早版本的快照请保留并使用原版本打开，或将原始 HPROF 重新导入到新路径。默认流程使用输出目录所在磁盘。实验选项 `--parallel-import` 在并行哈希和解析时还会使用系统临时目录，可用 `TMPDIR` 在 Linux 上指定该位置。归并过程中多份中间数据可能同时存在，请为临时文件和最终快照预留空间。成功、取消和正常报错退出时自动释放临时文件。索引和支配树仍需要随对象数和引用数增长的内存。

`--parse-threads N` 接受1–32，默认1，可与上述任一导入方式组合。例如 `heapdump import app.hprof --parse-threads 2`。记录边界、类元数据和继承布局先串行处理，再以有界批次并行解码实例字段及引用；结果保持原始顺序。溢写批次优先合并已有升序段。需要完整排序的分块达到100万条且N>1时，随后使用受同一线程预算限制的Rayon并行地址排序；单线程和小表使用原地MSD。Rayon排序前后检查取消，排序本身结束后才返回取消，且不会发布取消后的结果。它不代表整个导入流水线均已并行，也不保证线程越多越快。默认值需经真实数据测量后再考虑调整。此前接入测量固定在同核的两个超线程；新增8物理核环境下的1/2/4/8线程验证，本次4线程解析中位数最快。具体环境与限制见 [线程扩展验证](../tools/validation/import-parallel/SCALING_RESULTS.md)，不据此自动调整默认值。

catalog.json 使用原子写和进程锁。快速索引记录 external.path、external.stamp 和 external.fingerprint。独立快照记录 source_sha256。用 `info` 查看 storage_mode，分别为 quick-index 和 standalone。两种模式均可直接按索引路径查询。

## 默认强引用查询的读取范围

`object` 直接定位对应的分析记录，`instances` 从类成员索引取当前页。SQL 和 OQL 对单个对象的保留大小、直接支配者查询也按需读取。查询单个对象时只校验访问的分析记录。

`summary`、`dominators` 和 `report` 按 1 MiB 分块扫描分析区。`dominators` 最多保留 offset + limit + 1 个候选，深分页仍会增加内存占用。`report` 只保留 limit 个候选。保留大小相同时按对象地址升序排列。`--include-weak` 需要按另一种引用策略重新建图，仍会使用完整分析数组。

## 输出与退出

JSON 单个完整文档 `{code,message,data}`；64位ID/计数/偏移/字节用字符串。日志/进度只写 stderr，--quiet 关闭非错误日志；--format json 不输出 ANSI。表格模式对对象地址使用0x表示可读，但传入支持十进制和0x。内置命令结果 data 可以是对象或 `{items,next_offset,truncated}`；limit 默认50，最大1000，offset/start不得溢出；截断不得冒充完整结果。

退出：0成功（包括正常的“完整搜索后不可达”）；2参数/输入无效；1I/O/解析/存储/算法失败；3搜索预算/深度限制产生不完整结果；130用户取消。错误也有统一 JSON envelope（JSON模式写stdout），纯文本诊断走stderr。路径区分 found/unreachable/depth_limit/visit_limit/cancelled。CLI 帮助/版本按常规 stdout。

## 原生 Rust 边界

主路径：`heap-cli → heap-parser::compact → heap-snapshot`；图计算使用 `heap-analyzer::dense`，查询使用 `heap-query → heap-query-exec → 原生适配器`。当前工作区不依赖DuckDB，不读取或迁移旧实验文件。

`compact::scan_file_with_control`输出类级schema和紧凑ObjectFact/EdgeFact，不构造每实例字段字符串。`SnapshotFile::create/open`构建/重开单文件；`snapshot(index)`提供有界对象、边、字段和数组分页。实际类型/API见 `crates/heap-model/src/compact.rs`、`crates/heap-snapshot/src/reader.rs` 和 [原生容器说明](../crates/heap-snapshot/README.md)。旧完整Snapshot解析/分析API只保留作开发oracle，不进入CLI导入。

所有原始地址仍为u64，内部稠密u32只在同一snapshot内有效。缺少真实类身份时不把类对象伪装成自身实例，也不伪造Java类地址；未知类型以None/sentinel及warnings说明。大小仍使用解析器已声明的布局估计。

默认强引用分析在import计算并持久化；include-weak从原生索引只读重算，打开快速索引时仍须验证原始 HPROF，重算不写额外缓存文件。path直接对入引用分页反向BFS，不恢复全量旧Snapshot；达到预算时明确返回不完整状态。

## 独立查询层

`heap-query::parse_oql/parse_sql`返回逻辑IR，不含原始SQL执行出口。`heap-query-exec::execute`通过QuerySource trait访问原生快照，snapshot与引用策略由适配器绑定。

支持的只读来源是objects、classes、refs、roots、histogram、dominators，以及OQL类名/正则/INSTANCEOF与FROM OBJECTS地址。支持标量投影、布尔/NULL、SQL IN/BETWEEN、完整匹配的OQL LIKE、1–16段字段链、聚合/分组/排序/DISTINCT及分页。具体支持和明确拒绝项见 [QUERY.md](QUERY.md) 与 [执行器说明](../crates/heap-query-exec/README.md)。

查询limit默认50、最大1000；--offset相对查询自身LIMIT/OFFSET总窗口。结果同时给next_offset和next_cursor。执行扫描预算5000万行，缓冲上限10万行/64MiB、输出上限8MiB；预算不足显式报错，不把部分结果当成完整成功。普通聚合使用增量状态，有序非DISTINCT使用有界top-K。字段/数组按需读取，已知String布局完整解码后才能用于toString；非法UTF16不做有损替换后比较。

classof/类对象结果协议、数组表达式、子查询和F/D字面量尚未实现；exact与IEEE混合数值语义、重复小数结果及NaN排序/分组等未冻结行为显式Unsupported。不是MAT全部OQL/插件或完整SQL数据库的兼容实现。
