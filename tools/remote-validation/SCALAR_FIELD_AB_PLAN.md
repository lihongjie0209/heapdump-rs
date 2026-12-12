# Q3 targeted scalar-field：只读查询 A/B（准备态）

仅本地准备，未SSH/upload/hash大型DB/执行Native。父调度审阅、Q3正式冻结和独占窗口三项完成后才可运行。本脚本不修改旧query_handle_ab.py，不进行import/DB复制/MAT/图分析/冷缓存操作。

## 固定身份与未满足条件

- A=Q2 source `7eafe98`，binary SHA `93732103052fe5b97cfd59bdd29c17c2df7c5a7abdcd8073ad0b72902433dc14`。
- B=Q3按目标ordinal读取单字段；`CANDIDATE_SHA/CANDIDATE_SOURCE=None`，必须父调度正式冻结后提交精确值。目前脚本在任何路径解析/guard/写目录前拒绝运行，不能通过命令行绕过指纹。
- 同一个现有不可变RHEAP002数据库：16,946,302,855 bytes，SHA `87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`。路径由父指定，不复制，不导入，不改索引/原始数据。
- 建议精确窗口 `root-h2-scalar-q3-ab-20261212-07`；若父最终命名不同，审阅后同步固定常量与lease，不能宽松接受其他窗口。

## 测量与完整性

三对顺序AB/BA/AB，每项新进程、CPU0,1、独立空catalog、PATH/JAVA_HOME不可用、固定locale。每项前做全DB SHA并校验（6次），六项结束后再做完整SHA（第7次）；SHA不进入GNU time计时范围，记录SHA耗时。前后两个小二进制都校验冻结SHA。文件若大小或SHA变化即停止，不重试、不删除慢样本、不与旧窗口拼中位数。

查询复用共享QUERY：

```sql
SELECT v.@objectAddress AS address, v.value AS value
FROM org.h2.value.ValueBigint v
WHERE v.value = 9223372036854775807L
```

固定limit1000/offset0，不加OBJECTS/predicate shortcut/更窄扫描。每项必须exit0、codeOK、6266176 scanned_rows、truncated=false、两个cursor显式null，items仅一个精确地址12885736432/value字符串9223372036854775807。六项完整data还须与第一项Q2完全一致。测试拒绝rounded number、错误地址、未完整/少扫/缺cursor。

这只验证该真实H2 MAX全类查询的性能与输出，不等于所有scalar类型/layout/dangling/取消语义证明。Q3的header/layout完整验证、引用/非标量fallback、错误/取消等由产品单测与独立故障门禁覆盖，不能用本测量替代。

## Guard、空间与取消

只复用父main `p2_ab.Guard`/`digest_range`、共享lease_receiver；不复制过期的lease逻辑。运行参数强制 `--min-free-gib 80 --planned-write-gib 0`，外部宿主物理盘lease必须同window/boot、statusok、fresh且threshold80GiB，plannedwrite0由父controller固定。仅小日志写入；不是允许80GiB写入。Guest startup>=120GiB磁盘、30GiB RAM；runtime>=6GiB RAM、swap增长<=1GiB；每0.5秒校验lease/内存，hash分块校验，单query/hash<=900s。

父controller和协议guard启动后再授权。SIGTERM/SIGINT置stopped，下次check触发停止；仅清理本runner start_new_session自有组，TERM后最多5秒再KILL/reap。所有输出、失败、cancel、时间/RSS小日志保留，不能确认子进程退出就不释放窗口。work/evidence须不存在、不同且互不嵌套，所有新目录写入先guard。完成先通知父释放CPU，再汇总；不再启动额外查询。

## 计划调用形状（尚未执行）

```text
python3 scalar_field_ab.py --baseline FROZEN_Q2 --candidate FROZEN_Q3
  --database EXISTING_IMMUTABLE_DB --work-dir UNIQUE_NEW_WORK
  --evidence-dir UNIQUE_NEW_EVIDENCE
  --window root-h2-scalar-q3-ab-20261212-07
  --min-free-gib 80 --planned-write-gib 0
```

证据包含identity/runnerSHA、实际命令与环境、6项time/user/sys/RSS、内存与swap、7次DB哈希、全部stdout/stderr、每对gate/status/failure。不采perf，不下载17GB，不碰V1/V2/P2/Q2历史产物。报告给每对与中位数、分开user/sys；n=3与SHA-warm缓存限制明确。只有验证结果才能声明改进，不能从单字段实现直接推断倍数。

本地纯测试命令：`python3 -m unittest discover -s tools/remote-validation -p test_scalar_field_ab.py -v`，4项通过；不启动subprocess、远程或大数据操作。

## 正式冻结更新

父调度已冻结Q3 source `906853c`，binary SHA `07399311a7b1687af18c48bd058f9abb2a897dc0d74cbc1a4fb18371bd01859c`，本地 `var/perf-q3-906853c/heapdump`。124项workspace测试、fmt、all-target clippy与release依赖/空PATH检查通过。准备态None已替换为精确常量；运行仍须正式window07有效lease。
