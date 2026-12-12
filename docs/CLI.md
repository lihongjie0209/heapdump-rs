# CLI V1 契约

二进制名 heapdump。以下是实现契约，不是已完成声明。

```sh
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
heapdump register ./app.duckdb --name restored
heapdump remove restored
```

全局 --catalog-dir PATH 覆盖默认 `$XDG_DATA_HOME/heapdump` 或 `$HOME/.local/share/heapdump`，--format table/json，--quiet。查询接受 dump ID/唯一名称或数据库路径；不依赖当前工作目录。--snapshot N（从0开始，默认0），多 snapshot 必须在结果元数据明确显示所选值。--include-weak 选择独立缓存策略；不触发原始 dump 再解析。

import --output PATH 可指定 DB 路径；默认 catalog-dir/dumps/<UUID>.duckdb。对相同内容 SHA-256 已完成且兼容的导入复用 DB，返回 reused=true；hash 文件扫描不是格式解析。--force 创建新临时数据库成功后替换目标，不先删除旧结果。--name 必须唯一，不用有歧义的名称静默选择。register 验证格式和版本并登记已有 DB；list 标明缺失 DB。remove 默认只取消登记，--delete-database 才删除该 DB，任何情况都不删除原始 dump。

catalog.json 使用原子写和进程锁，记录 dump_id、name、database_path、source_name、source_sha256、source_size、created_at。多个进程写目录不能丢条目。数据库内部保存元数据、所有 snapshots、对象/类/字段/边/roots/线程以及 primitive payload 和派生结果；关闭后查询无需源文件。临时/WAL/lock 文件不算另一个 dump DB，但完成关闭后交付数据必须汇聚在单个数据库文件内。

## 输出与退出

JSON 单个完整文档 `{code,message,data}`；64位ID/计数/偏移/字节用字符串。日志/进度只写 stderr，--quiet 关闭非错误日志；--format json 不输出 ANSI。表格模式对对象地址使用0x表示可读，但传入支持十进制和0x。内置命令结果 data 可以是对象或 `{items,next_offset,truncated}`；limit 默认50，最大1000，offset/start不得溢出；截断不得冒充完整结果。

退出：0成功（包括正常的“完整搜索后不可达”）；2参数/输入无效；1I/O/解析/存储/算法失败；3搜索预算/深度限制产生不完整结果；130用户取消。错误也有统一 JSON envelope（JSON模式写stdout），纯文本诊断走stderr。路径区分 found/unreachable/depth_limit/visit_limit/cancelled。CLI 帮助/版本按常规 stdout。

## 冻结 Rust 边界

共享领域类型在 heap-model，不随 CLI 输出形状变化。解析器：

```rust
pub fn parse_file(path: &Path) -> Result<HeapDump, ParseError>;
pub fn parse_file_with_control(path: &Path, cancelled: &dyn Fn() -> bool)
    -> Result<HeapDump, ParseError>;
pub fn read_array_elements(path: &Path, header: &Header, object: &HeapObject,
    start: u64, limit: usize) -> Result<Vec<HeapValue>, ParseError>;
```

file_offset 是 heap 子记录 tag 的位置。原始数组按页函数只用于导入/开发；运行期持久化查询不能依赖源文件。解析器必须暴露可取消包装。分析器：

```rust
pub fn analyze(snapshot: &Snapshot, options: &AnalysisOptions)
    -> Result<AnalysisResult, AnalysisError>;
pub fn analyze_with_control(snapshot: &Snapshot, options: &AnalysisOptions,
    cancelled: &dyn Fn() -> bool) -> Result<AnalysisResult, AnalysisError>;
pub fn shortest_root_path(snapshot: &Snapshot, options: &AnalysisOptions,
    object_id: u64, max_depth: usize, max_visited: usize)
    -> Result<RootPathResult, AnalysisError>;
pub fn shortest_root_path_with_control(snapshot: &Snapshot, options: &AnalysisOptions,
    object_id: u64, max_depth: usize, max_visited: usize, cancelled: &dyn Fn() -> bool)
    -> Result<RootPathResult, AnalysisError>;
```

heap-store 对 CLI 暴露下述稳定门面（可额外提供 typed 内部 API）：

```rust
pub struct DatabaseMetadata {
    pub schema_version: u32,
    pub source_name: String,
    pub source_sha256: String,
    pub source_size: u64,
    pub snapshot_count: usize,
}
pub struct Database { /* private */ }
impl Database {
    pub fn create(path: &Path, source: &Path, source_sha256: &str,
        dump: &HeapDump, cancelled: &dyn Fn() -> bool) -> Result<Self, StoreError>;
    pub fn open(path: &Path) -> Result<Self, StoreError>;
    pub fn metadata(&self) -> Result<DatabaseMetadata, StoreError>;
    pub fn query(&self, name: &str, params: &serde_json::Value)
        -> Result<serde_json::Value, StoreError>;
}
```

query name 为 summary/histogram/classes/instances/object/fields/array/refs/roots/threads/thread/dominators/path/report/sql。params 字段 snapshot_index(usize,默认0)、include_weak(bool默认false)、limit(usize默认50)、offset(u64默认0)、object_id(十进制字符串)、class_id(十进制字符串)、search、direction(in/out)、start(u64)、parent_id(字符串/省略虚拟根)、max_depth(默认256)、max_visited(默认100000)、thread_serial(u32)、sql。Store 校验参数和未知 name；返回 JSON 已处理所有大整数精度。page items,next_offset,truncated；array 也包含 total 字符串；summary 含 object_count/class_count/root_count/reachable_count/unreachable_count/shallow_size/warnings；path 含 status,truncated,reason,nodes,edges,root,visited_count。

默认策略的 dominators/retained 在 import 时计算并持久化；更换策略可从 DB 重算并缓存，不读源文件。SQL/OQL 都必须通过 heap-query 解析/语义校验 → Query IR → Store 执行器，不能把原始 SQL 直接传 DuckDB。首版 SQL 只读、单语句；公开稳定视图 histogram、objects、classes、refs、roots、dominators，内部 schema 在 STORAGE.md 明确。遇到存储版本不兼容明确报错，不能自动清空重建。

## 独立查询层

heap-query 的 ir.rs 定义 Query/Source/Expr 等逻辑表示，不依赖 DuckDB、HPROF 或 Java。查询 Agent 拥有前端 lexer/parser/验证及测试，Store 拥有 IR 的物理编译执行。公共函数 `parse_oql(&str)->Result<Query,QueryError>`、`parse_sql(&str)->Result<Query,QueryError>`；错误给出明确种类、位置和原因。不支持的语法/函数/节点不能静默降级。查询文本和 IR 均不嵌入 snapshot 隔离键，该值由执行上下文绑定。

Store 增加 `Database::execute_ir(&heap_query::Query, &serde_json::Value) -> Result<serde_json::Value, StoreError>`，第二参数为 snapshot_index/include_weak/limit/offset 等执行上下文；分页/上下文限制必须实际应用。保留 query 门面供内置分析命令，但原始 SQL name 不得绕过 IR。

OQL 初期：SELECT、DISTINCT、类名/类正则/INSTANCEOF、FROM OBJECTS 地址、别名、字段/特殊属性、WHERE比较和布尔/NULL、白名单函数。完整 MAT OQL 兼容是支持矩阵，不是初期承诺；任意 Java 方法、复杂子查询、集合展开暂不实现。SQL 可复用 Rust sqlparser 解析 AST，但只映射明确支持的只读单查询到相同 IR。
