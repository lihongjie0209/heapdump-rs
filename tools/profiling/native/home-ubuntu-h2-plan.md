# HOME-UBUNTU：约 10 GB H2 后续诊断协议（准备态）

状态：**仅准备，尚未执行本协议的 perf/native/MAT 命令**。独立三轮配对 benchmark 正在使用远端 CPU；必须等其结束且父调度明确释放新窗口后才开始。此文不修改产品、不安装工具、不改 sysctl、不启动额外生成，也不读取/hash 10 GB 源文件来干扰计时。

目的：对这份成熟 H2 受控负载取得实际 CPU Top 3 和内存生命周期证据。百万 Node 的 memset/lookup/符号窗口结论只当历史线索，不预设它们仍是 H2 热点。诊断不是新的配对速度测量。

## 身份与隔离

| 项目 | 固定值 |
|---|---|
| 主机 | SSH `home-ubuntu`，AMD 5700X，16 logical CPUs，约 47 GiB WSL2 RAM |
| Native source provenance | `fe262941c83b7c7ddc2764d321804d9950d40312` |
| Native binary | `/root/heapdump-rs-validation/20261212/bin/heapdump-fe26294` |
| Native SHA-256 | `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a` |
| Canonical source | `/root/heapdump-rs-validation/20261212/large-generation/full-2120000/heap.hprof` |
| Source bytes | `9974245298` |
| Source SHA-256 | `b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597` |
| 来源 | H2 2.3.232，2120000 rows、真实 PK/secondary index、唯一 VARCHAR；生成数据，非生产 dump |
| Perf | `/usr/lib/linux-tools/6.8.0-155-generic/perf`；该主机已验证 software cpu-clock 可用 |
| 输出根 | 新建 `/root/heapdump-rs-validation/20261212/profiling/h2-fe26294-<UTC-run-id>/`，不存在才创建 |

本地同源冻结副本 `var/perf-p1-fe26294/heapdump` 的小文件 SHA 已只读复核与上表一致。远端二进制/源 SHA 的再次核对留在正式诊断窗口，原始 paired 结果及生成记录保持独立。若正在执行的 paired benchmark 选择了不同 binary/query/flags，先核对父调度记录，不能静默切版本。

Canonical source 只读；新 profile 的 DB、catalog、trace、time、stdout/stderr 全部在唯一新目录，fresh import 必须 reused=false。保留成功/失败/取消的所有剩余产物，不覆盖 paired DB、MAT 索引或 pilot。原文件不会复制到本机或当作输出路径。query 重开本次 profile DB，确保不需要重解析源。

## 资源与 raw trace 硬预算

开始前（新窗口内）要求 MemAvailable≥30 GiB、输出盘 free≥120 GiB；结合 paired 实测 Native DB 大小再确认完整 DB 加余量可容纳。整个过程不运行 MAT、generation 或其它重分析。

- 每 0.5 秒读取 MemAvailable、全局 swap、进程树、Java/Native RSS（本协议没有 Java workload）和输出盘 free；每 0.1 秒检查 trace 大小。
- MemAvailable<6 GiB 或磁盘 free<120 GiB 时终止当前 owned process group，保留 cancellation/partial 原因。其余占盘/内存由父调度协调，不清理历史数据或改变系统设置。
- 每个 workload 的总超时≤900s；TERM 后最多 8s，再 KILL，记录实际终止和完成状态。不得超时后把残留进程当已释放 CPU。
- **不做逐 syscall record + DWARF**。syscall/fault 只 perf stat 计数；CPU event 才进行低频采样。

本地当前 task-related perf.data 六份合计 `70,293,584 bytes`，约 67.04 MiB。新 trace 暂分配 import 80 MiB、query 40 MiB，总保留约 187.04 MiB，距 200 MiB 留约 12.96 MiB 作为 mmap/flush/元数据余量。开始前重新清点本地+远端本任务全部 raw trace，重复拷贝也计入占用；不复制新 raw trace 到本机，仅取回 SVG/folded/小报告。

实际 monitor 使用较低 stop threshold 和保留余量，确保最终全部 raw trace **小于 200 MiB**。任一 per-run 或全局阈值接近时停止整个本次 workload/process group，保留 partial trace 和退出状态，不能删旧 trace、自动改频率重跑或把 partial 当 complete。若原 trace 增加导致预算不足，报告并等待父调度，先不启动。

## 两个 workload，而非重复多轮 perf 计时

### A. Fresh Native import：49 Hz full CPU

一个 `cpu-clock`（无 `:u`）事件，49 Hz、DWARF 8192、mmap pages=256，workload affinity CPU 0,1，与 paired 的分析政策一致。wrapper 是绝对路径 perf/taskset/time；Native 本身继续用独立 catalog、JSON、quiet，保留 standalone 环境设置。输入 SHA 核对不放在该采样 workload 里面。

计划命令形状（`RUN` 为新唯一目录；**此处没有执行**）：

```text
perf stat -x, -o RUN/import-counters.csv -e COUNTERS --
  perf record -F 49 -e cpu-clock --call-graph dwarf,8192 -m 256
    -o RUN/import/perf.data --
    /usr/bin/taskset -c 0,1 /usr/bin/time -v -o RUN/import/time.txt
    /root/heapdump-rs-validation/20261212/bin/heapdump-fe26294
      --quiet --format json --catalog-dir RUN/catalog
      import CANONICAL --output RUN/native.heap --name h2-profile
```

实际实现应调整 stat wrapper 层次，使计数明确是 workload 还是包含 perf helper；manifest 记录完整 argv/process scopes。full CPU 原始栈按 comm 区分 Native 与 helper，统计不把 wrapper 混成产品热点。

只采一次 full CPU import，可导出两张图：

1. full user+kernel SVG，保留真实原始调用栈和未知帧。
2. **从同一 trace 中筛选 leaf 为用户态的 samples**，再生成 user-only SVG，明确标注“derived from cpu-clock”，不是独立的 `cpu-clock:u` 重跑。不能只删 kernel frames 却保留 kernel sample 权重，然后冒充 user CPU。

这样得到相同 import 的两个视角，减少第二次约 10 GB 导入与重复样本对预算的压力。两图分母不同，不叠加百分比。若父调度要求独立 `:u` 重跑，先重新核算预算/窗口，再执行。

候选 counters：page-faults、minor-faults、major-faults、context-switches、cpu-migrations，以及 sys_enter_read/write/lseek/pread64/pwrite64/fsync/fdatasync/mmap/munmap/brk/openat/close/ftruncate/fallocate。先做轻量可用性检查；不支持的 event 保留错误，不改权限。计数不代表耗时；0 次某 syscall 也不能否定其它 FS 或 page-fault 路径。

### B. Representative ValueBigint MAX query：99 Hz full CPU

查询以 paired 完成后锁定的**同一完整类扫描**为准，典型 IR/文本为：

```sql
SELECT v.value AS value FROM org.h2.value.ValueBigint v
WHERE v.value = 9223372036854775807
```

复用 paired 的 exact projection/alias/limit/offset，不为 profile 添加更窄 OBJECTS 输入或提前 LIMIT。必须验证结果精确字符串、完整扫描/不截断、与 paired golden signature 一致；不能把 50k pilot 的 MAX 个数直接断言为 full 基数。

使用 `cpu-clock`（包含 kernel）、DWARF 8192、CPU 0,1，重开本次私有 profile DB，新进程。选择频率依据 paired 的 CPU user 秒数，而非墙钟：

- 先用保守估算 `频率 × CPU秒 × 10 KiB + 8 MiB 元数据` 与 40 MiB cap 比较。
- 本次固定 99 Hz。已恢复的 paired MAX user6.01s/sys14.34s，必须覆盖 system CPU；估算按总 CPU 秒数，超过预算则停止保留 partial，不自动改频率重跑。
- 不因 99 Hz 的样本多就把它和 49 Hz 的绝对计数直接比较；报告样本/period/频率与不确定性。

这次应测出 H2 上剩余 read_at/字段解码/数字解释器/分配/其它工作的真实份额，不能先认定 find_object 仍像旧 Node 版本占 40%。

## 完整性、取消和输出

每条 capture 写入：expected/actual binary SHA、source bytes/SHA、source commit、query/args/env、host/kernel/挂载/CPU与调度状态、perf 版本、frequency/event/stack bytes、计数器可用性、开始/结束时刻、退出码、timeout/guard/cancel 原因、trace bytes、recorded/lost samples。数据和程序复核在自己的窗口执行，不用它们给 paired benchmark 预热。

完成 import 的 gate：退出0、code=OK、reused=false、新 DB 存在、源 hash 没变；query 退出0、完整 exact golden 输出。trace 丢样/截断/高比例未知帧单列。取消导致 Native 清理自己的临时 DB 属正常产品行为；保留剩余文件和诊断，不擅自改产品以留下半成品。停止全部 owned children 后，**先向父调度释放 CPU**，再离线导出图和报告。

导出使用既有固定 FlameGraph commit `41fee1f99f9276008b7cd112fca19dc3ea84ac32`、CDDL notices，与真实 perf script/folded。raw trace 保留远端，取回小工件；输出图带 H2/source/binary 标记，不能套用 Node before 图名。禁止把失去符号的帧重新命名成预期瓶颈。

## Kernel 与导入阶段归因

`kernel_summary.py` 互斥分区可复用方法：只计已观察 Native TGID（comm 会被截断），先按 leaf 分 user/kernel，再以 syscall ancestor 分类 read、write、fsync、用户 fault、其它 syscall/IRQ。每 sample 只进入一个类别；inclusive 只作调用链证据，不能求和当 wall。

另外明确查调用者：

- CLI `hash_source` 的首次/完成后 fingerprint 读取和 CPU hash。
- parser 扫描/metadata resolver；不假设旧大 symbol window 仍存在。
- Native embedded source copy 的文件 read/write + SHA 与 raw section 长度。
- index encoding/write、final file sync、directory sync/catalog 原子发布与 kernel writeback/FS allocation。
- anonymous minor fault、输出 pagecache 分配、用户 buffer 初始化分别沿真实 caller 确认，不能因 clear_page 就全叫匿名缺页。

不删除输入指纹、内嵌原文、fsync、源删除后可查询或原子发布语义来追目标。所有图只覆盖采样 CPU，不能分离未采到的磁盘等待/调度等待；kernel 符号/权限不足则如实限制。

## 内存与 Top 3 交付标准

冻结 Native 原封不动。GNU time peak RSS、/proc VmRSS/VmHWM 时间线和 source-lifetime code 一起看；这些都不是 live allocator bytes。先从新 profile DB 的小 directory/metadata 提取实际对象/边/section counts，结合固定版本结构的 ABI size 与可见 Vec length/capacity，列出 facts、address map、CSR/分析数组、结果、编码临时缓冲的账目。未测容量的项目只给估算，不能用 Node 的 N/E 比例乘 10 GB，也不能拿 RSS 差额硬填 HashMap/allocator/文件映射成本。

如冻结 bin 的阶段证据不足，后续由父调度另开窗口运行**开发诊断副本**的 phase marker/容量清单；与本 frozen profile 分开，明确扰动，不让它替代独立 benchmark。此准备任务不编译该副本。

最后按**这份 H2 的实际证据**给三个可操作项：各自 self/inclusive 分母、调用链/指令或字节证据、未知部分、最小单项 A/B、正确性和取消门禁、对照资源。可能的 parser/map/LT/query/copy/FS 候选全部待测，不预先排除或保送。对 H2 的性能结论继续引用独立配对数据；profile wall 仅列诊断，不将不同频率/机器/窗口的数值当加速比。

## 恢复后的执行器与宿主盘 lease

本地准备工具 `home_ubuntu_h2_profile.py`，尚未启动远端。必须父调度审阅并开独占窗口。
固定窗口 `root-h2-profile-v1-20261212-02`，lease 位于远端
`/root/heapdump-rs-validation/20261212/guards/root-h2-profile-v1-20261212-02/state.json`。
执行器直接调用共享 `tools/remote-validation/lease_receiver.py::valid_lease`，启动前和每0.5秒检查 boot_id、finite monotonic age[0,30]、窗口/status/driveD、160GiB阈值。
WindowsD真实物理余量由父调度外部controller每10秒发布；执行器不运行PowerShell/SSH、不复制凭据。无新鲜lease即拒绝启动或停止自己的new-session进程组。

`status.json` 保存 run_token、active_owner的PID/PGID/start_ticks/command SHA、已见子进程身份、phase与资源；每30秒输出进度。
外部取消可使用 `home_ubuntu_h2_profile.py cancel --status STATUS --reason REASON`；校验进程身份后仅TERM其私有组，主monitor最多5秒后KILL/reap，整体900秒内。
输入采用同ext4 hardlink，明确SHA核对已预热cache，非冷缓存计时；成功导入后仅unlink私有hardlink，再重开DB执行完整MAX，canonical保留。

两个采样都full CPU；使用 `perf script -F comm,pid,tid,time,period,event,ip,sym,dso -i perf.data` 离线导出，然后
`home_ubuntu_h2_stacks.py CAPTURE SCRIPT` 按capture.json观察到的Native TGID筛选，产生native-full.script/native-user.script及互斥CPU分区。
user子集只保留user leaf，unknown另列；不得只删除kernel帧保留其权重。用已固定FlameGraph脚本对两个script分别stackcollapse/flamegraph。
原始trace不下载；SVG/folded/summary完成后取小工件。先释放CPU，再离线导出；本地4项安全/筛选测试不构成实际采样完成。
