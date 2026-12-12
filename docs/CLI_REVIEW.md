# CLI 跨进程 QA（2026-12-12）

## 修复后复验

协调者在 `e2f079e` 修复下述三个问题，独立验证 Agent 对冻结 release 二进制 `ba8aef13b2046f27c8644d3a73b8fa5aa11d4e59da980d3720971578189c8fe7` 重跑，9 项均通过。证据及环境见 [COMPARISON_REPORT.md](COMPARISON_REPORT.md)。发布/删除使用备份或隔离文件补偿普通 I/O 失败；这不等于实现了断电或进程崩溃后的跨文件事务恢复。以下保留原始失败观察。

审查对象：父工作区 /root/code/heapdump-rs 的 `target/static/debug/heapdump`；源树审查时 HEAD 为 0838209dcbdbc92653b7ce9b9248322b6670d2d1。未修改 CLI/Store 源码。实验仅写 /tmp 独立目录。

复跑：

```sh
python3 tools/qa/review_cli.py --binary /root/code/heapdump-rs/target/static/debug/heapdump --fault-publication
```

`--fault-publication` 仅用于 Linux 开发测试，需要 gcc。它编译自己的 LD_PRELOAD 注入库，仅让目标名以 catalog.json 结尾的 rename 返回 EACCES；模拟目录发布失败，不修改被测程序。发布二进制不需要此工具或 C/Python 运行时。

结果保存在脚本输出及打印的临时目录 review.json。当前记录为 6 项通过、3 项发现问题。下面是修复前观察，不是最新实现的完成状态；修复后应复跑脚本。

## P1：失败的数据库发布已替换旧库

位置：app.rs import 最终 fs::rename(temporary,destination) 在 catalog.insert/save 之前，无补偿。

复现：先 import a.hprof --name first，再将完全相同字节复制为 b.hprof；在故障注入环境执行 import b.hprof --force。CLI 返回 exit=1、code=IO_ERROR；旧数据库 SHA 已改变，info first 的 source_name 从 a.hprof 变为 b.hprof，但 catalog.json 仍是 a.hprof。这违反 `--force` 失败保留旧库以及 DB/catalog 一致性约定。对于初次导入，等价故障会留下未登记正式数据库。

建议：替换期间保留旧 DB backup；catalog 发布失败时补偿恢复旧 DB/清除新 DB；成功后再清理 backup。不能仅把 catalog 保存提前，而留下相反方向的悬挂条目。catalog/DB 跨两个文件的崩溃一致性还需明确恢复策略。

## P1：删除目录发布失败时数据库已经不可恢复删除

位置：app.rs remove 先 fs::remove_file 再 catalog.remove/save。

复现：登记单独 copy DB 为 delete-me，开启相同故障注入执行 remove delete-me --delete-database；CLI exit=1，而数据库已删除、原 catalog 条目仍保留。

建议：先移动为可回滚的墓碑文件，在 catalog 发布成功后再 unlink；失败恢复原路径。删除原始 HPROF 不在授权范围，当前实验确认并未删除源文件。

## P2：复用导入静默忽略显式 name/output

位置：app.rs import by_hash 提前 return，以及 register 已有路径的提前 return。

复现：import a.hprof --name first；相同内容 b.hprof 执行 import b.hprof --name second --output requested.duckdb。返回 OK/reused=true，实际名称仍 first、requested.duckdb 没生成，info second 返回 NOT_FOUND。

建议：复用前校验显式选项；若不实现别名/拷贝语义，就明确返回 CONFLICT 而非成功。register 相同 DB 且传入不同 --name 也应采用相同规则。

## 已验证通过

- 8 个并发进程完成 20 次独立数据库登记，catalog 20 条全部保留，没有丢失更新。
- 对象 ID 9007199254740993 读取与 JSON 输出保持精确字符串。
- 坏 HPROF 的 --force 解析失败，旧 DB SHA 不变。
- 损坏 JSON catalog 返回明确错误，原内容不被覆盖。
- 直接数据库路径的 info 可以绕过损坏的 discovery catalog，保持独立文件可读。
- 在 Hashing 进度出现后发送 SIGINT，exit=130/code=CANCELLED，旧 DB SHA 不变。

尚未测试：突然断电、磁盘耗尽、目标平台 Windows rename 行为、跨 catalog 同一 DB 的互斥、所有取消时间窗口。没有将这些未测项当作发现的问题。
