# Q4 reader buffer 热路径：只读查询 A/B（本地准备）

没有SSH/upload/远端hash/Native执行，window08仍由parser独占。旧Q2/Q3脚本和历史结果不改。只有父调度完成Q4测试、正式冻结SHA并授权window09后才能运行。

## 固定边界

A=M1 source `9f261a5`，SHA `b549a09cde3c7ff8a6e143c13d6be6486b83bcc7a2be30c60dff9b48fd224fcc`。M1相对Q3仅writer地址map不同，查询相同；本协议只打开既有DB，不运行writer，不将M1导入收益纳入查询结论。

B=Q4，尚未冻结，`CANDIDATE_SHA/CANDIDATE_SOURCE=None`；脚本在路径读取/guard/创建目录前拒绝运行。父冻结后提交精确常量，不接受任意命令行candidate SHA。预期产品变化：read_at向caller缓冲区直接复制（object栈64字节、SectionReader复用parser buffer），LRU从最新页开始查找；缓存容量、淘汰政策、格式/边界/错误语义保留。这些是候选设计，不是性能收益结论。

DB仍现有17GB RHEAP002：16,946,302,855 bytes，SHA `87f71154c750e344ac956894b22e869e390bdd709ea1bbdca56614243e0e6caa`。路径由父指定；不import、不复制DB、不写索引、不运行MAT/perf。

窗口严格固定 `root-h2-reader-q4-ab-20261212-09`，使用父外部宿主D真实物理盘lease、共享receiver/p2_ab.Guard/digest_range；强制 `--min-free-gib 80 --planned-write-gib 0`，只允许小日志写入。guest启动磁盘120GiB/RAM30GiB、运行RAM6GiB/swap增量1GiB、900s查询和hash期限。lease/内存每0.5秒检查、SHA分块检查；取消只TERM/KILL/reap自身new-session组，保留全部失败和部分日志。确认无残留后先向父释放CPU。

## 六项查询与七次非计时SHA

CPU0,1，顺序AB/BA/AB；每项新进程与独立空catalog、PATH/JAVA_HOME不可用、固定locale。每项前完整DB SHA并核对（6次），六项后再完整校验（第7次），均在GNU time范围外。另核对两个冻结二进制SHA。没有冷缓存控制、query预跑或自动重试；slow/failed samples全部保留。

完整查询复用共享QUERY：

```sql
SELECT v.@objectAddress AS address, v.value AS value
FROM org.h2.value.ValueBigint v
WHERE v.value = 9223372036854775807L
```

limit1000、offset0；每项必须exit0/codeOK/scanned_rows6266176/truncated=false、next_cursor/next_offset显式null、items仅精确address12885736432与MAX字符串9223372036854775807；六项完整data与首个M1基线相同。此门禁不替代buffer跨页/短读/越界/淘汰政策/取消等产品测试。

报告包含每对wall/user/sys/RSS和中位数、7次SHA/耗时、实际runner身份、commands/env、原始stdout/stderr/内存/失败。不同窗口不能相乘，不引用Q3历史5.3秒当本基线，也不报告新MAT倍数。n=3不代表显著性或p95。

计划调用（尚未执行）：

```text
python3 reader_buffer_ab.py --baseline FROZEN_M1 --candidate FROZEN_Q4
  --database EXISTING_DB --work-dir UNIQUE_WORK --evidence-dir UNIQUE_EVIDENCE
  --window root-h2-reader-q4-ab-20261212-09
  --min-free-gib 80 --planned-write-gib 0
```

本地4项纯测试通过：`python3 -m unittest discover -s tools/remote-validation -p test_reader_buffer_ab.py -v`。没有启动subprocess或远端操作。

正式冻结：Q4 source `0b163cb`，SHA `a0728a0e6fa50918806d5f56b2211b636dcb9bc79bcd766aebb8326232fe2c75`，local `var/perf-q4-0b163cb/heapdump`。127项workspace测试、fmt、all-target clippy、release独立运行检查通过。None常量已固定，仍必须有效window09 lease。
