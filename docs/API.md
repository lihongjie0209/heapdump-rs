> 状态：后续 Web 版本的设计草案，不属于当前 CLI V1 交付。当前计划和接口以 [DEVELOPMENT_PLAN.md](DEVELOPMENT_PLAN.md)、[CLI.md](CLI.md) 为准；下文 HTTP 约定保留供后续参考。

# HTTP 契约 v1

所有业务接口前缀 `/api/v1`，**仅 POST**，参数全部在 JSON body，不使用 query string。仅 `/uploads/part` 使用 multipart/form-data：upload_id、part_no、chunk（二进制文件）。静态 UI 资源的 GET 不属于业务接口。进度通过 POST /tasks/status 轮询。

## 响应、错误和数字

```json
{"code":"OK","message":"success","data":{}}
```

异步接受使用 HTTP 202、code=ACCEPTED、data={task_id}。普通成功 HTTP 200、code=OK。错误按 HTTP 400/404/409/413/415/422/500 等返回相同结构，data=null 或结构化 details。错误码包括 INVALID_REQUEST、NOT_FOUND、METHOD_NOT_ALLOWED、CONFLICT、PAYLOAD_TOO_LARGE、UNSUPPORTED_FORMAT、PARSE_ERROR、NOT_READY、CANCELLED、INTERNAL_ERROR。不得泄露服务器绝对路径或堆字段到日志。

未知路径、非 POST、JSON/multipart 提取失败均封装；服务端不得让框架默认纯文本错误绕过封装。所有 ID 为字符串；64 位地址、字节数、对象/实例数量为十进制字符串。limit、part_no、progress、snapshot_index 等有界控制整数是 JSON number。字段值统一 {type_name,value:string}，保留 long、NaN 和引用地址精度。

Page<T> = {items:T[],next_cursor:string|null}；默认 limit=50，范围 1..200。游标必须绑定 analysis_id、过滤、排序，修改过滤/排序时客户端清空游标。错误游标返回 INVALID_REQUEST，不静默复位。列表顺序确定并带唯一 ID tie-breaker。

## 文件、上传、任务 DTO

FileEntry = {id,name,size:string,status,created_at:string,snapshots:SnapshotSummary[],error:string|null}。
SnapshotSummary = {id,file_id,snapshot_index:number,analysis_id:string|null,object_count:string}。
Upload = {id,name,size:string,part_size:number,received_parts:number[],received_bytes:string,status}。
Task = {id,kind,status,stage,progress:number|null,message:string,error:string|null,result:object|null}。
状态：上传 uploading/completed/cancelled；File uploaded/processing/ready/failed；Task queued/running/cancelling/succeeded/failed/cancelled。进度 0..100，不知道时 null。

| 路径 | 请求 | data |
| --- | --- | --- |
| /health | {} | {status,version} |
| /uploads/create | {name,size:string} | Upload；part_size 建议 4 MiB |
| /uploads/status | {upload_id} | Upload |
| /uploads/part | multipart: upload_id,part_no,chunk | {upload_id,part_no,received_bytes:string} |
| /uploads/complete | {upload_id} | {file:FileEntry}；校验总长度/分块后完成，不自动解析 |
| /uploads/cancel | {upload_id} | {cancelled:true} |
| /files/list | {search?:string,limit?:number,cursor?:string} | Page<FileEntry> |
| /files/detail | {file_id} | FileEntry |
| /files/delete | {file_id} | {deleted:true}；处理中的文件返回 CONFLICT |
| /files/parse | {file_id} | {task_id}；解析所有 snapshots，默认强引用分析并持久化 |
| /tasks/status | {task_id} | Task；result={snapshots:SnapshotSummary[]} |
| /tasks/cancel | {task_id} | Task；协作取消，不能仅修改 UI 状态 |
| /tasks/retry | {task_id} | {task_id}；新任务，不篡改历史失败状态 |
| /snapshots/detail | {snapshot_id} | SnapshotSummary + {header,warnings} |
| /analyses/create | {snapshot_id,include_weak?:boolean} | {task_id} |
| /analyses/detail | {analysis_id} | {id,snapshot_id,status,include_weak,capabilities,warnings} |

分块允许乱序；同一分块重复上传内容一致则幂等成功，不一致返回 CONFLICT。complete 幂等返回同一 File；分块缺失或长度不符不得创建已完成文件。文件名只作显示名，服务器使用自己生成的 ID 保存。

## 分析查询

以下所有请求必须带 analysis_id。统一返回持久化的同一份分析结果；找不到为 NOT_FOUND，尚未完成为 NOT_READY，不悄悄切换到另一个分析。

ObjectSummary = {id,class_id,class_name,kind,shallow_size:string,retained_size:string|null,array_length:string|null,display:string|null}。
ClassRow = {class_id,class_name,loader_id:string,count:string,shallow_size:string}。
ReferenceRow = {source:string,target:string,label:string,strength:string,object:ObjectSummary}；object 是当前查询方向对应的邻居。

| 路径 | 请求中 analysis_id 之外的字段 | data |
| --- | --- | --- |
| /analyses/overview | 无 | {object_count,class_count,root_count,reachable_count,unreachable_count,shallow_size,top_classes:ClassRow[],top_objects:ObjectSummary[],warnings:string[],size_accuracy:string}；所有 count/size 是字符串 |
| /classes/list | search?,sort?:count/shallow_size/name,order?:asc/desc,limit?,cursor? | Page<ClassRow> |
| /classes/detail | class_id | ClassRow + {super_id,fields,static_fields} |
| /classes/instances | class_id,limit?,cursor? | Page<ObjectSummary> |
| /objects/detail | object_id | ObjectSummary + {dominator_id:string|null,file_offset:string} |
| /objects/resolve | address:string（十进制或 0x） | ObjectSummary |
| /objects/fields | object_id,limit?,cursor? | Page<{name,declaring_class_id:string,value:{type_name,value:string}}> |
| /objects/elements | object_id,start?:string,limit? | {items:{index:string,type_name,value:string}[],next_start:string|null,total:string} |
| /objects/references | object_id,direction:in/out,limit?,cursor? | Page<ReferenceRow>；保留平行边和 label |
| /dominators/list | parent_id?:string,limit?,cursor? | Page<ObjectSummary>；null/省略是虚拟根的直接子节点，按 retained_size 降序 |
| /gc-roots/list | kind?:string,limit?,cursor? | Page<{object_id:string,kind,thread_serial:number|null,frame_number:number|null,object:ObjectSummary|null}> |
| /threads/list | limit?,cursor? | Page<{serial:number,object_id:string,name,stack_trace_serial:number|null}> |
| /threads/detail | thread_serial:number | {thread,frames,roots} |
| /queries/create | type:"paths_to_gc_roots",object_id,max_depth?:number,max_visited?:number | {task_id,query_id}；采用 analysis 固定引用策略，默认 max_depth=256,max_visited=100000 |
| /queries/status | query_id | {id,status,error:string|null} |
| /queries/result | query_id | {status,truncated,reason,nodes:ObjectSummary[],edges:{source,target,label,strength}[],root:object|null,visited_count:string} |
| /queries/cancel | query_id | {cancelled:true} |

首版路径查询返回一条最短路径。status 明确区分 found/unreachable/depth_limit/visit_limit/cancelled；超出搜索预算不能当 unreachable。无任意 SQL/Cypher 接口。Retained Size 按类不能简单对实例 retained 求和。

## 引擎 Rust 边界（已冻结，变更先报协调者）

共享模型定义在 heap-model。heap-parser 提供：

```rust
pub fn parse_file(path: &std::path::Path) -> Result<heap_model::HeapDump, ParseError>;
pub fn read_array_elements(path: &std::path::Path, header: &heap_model::Header,
    object: &heap_model::HeapObject, start: u64, limit: usize)
    -> Result<Vec<heap_model::HeapValue>, ParseError>;
```

heap-analyzer 提供：

```rust
pub fn analyze(snapshot: &heap_model::Snapshot, options: &heap_model::AnalysisOptions)
    -> Result<heap_model::AnalysisResult, AnalysisError>;
pub fn shortest_root_path(snapshot: &heap_model::Snapshot,
    options: &heap_model::AnalysisOptions, object_id: u64,
    max_depth: usize, max_visited: usize) -> Result<heap_model::RootPathResult, AnalysisError>;
```

协作取消可增加带 cancellation/progress callback 的函数，同时保留上述普通函数作为便捷包装。Server 通过 spawn_blocking 调用 CPU/文件工作，不在异步 reactor 内直接运行解析和图算法。模型 BTreeMap<u64,...> 用于内部领域层，API 必须显式转换 idom/retained/array_length 等映射中的数字为字符串，不能把内部序列化结果直接无条件暴露。
