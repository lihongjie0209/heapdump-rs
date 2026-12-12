# 9.97 GB H2：V1 实际 CPU 火焰图

2026-12-12，home-ubuntu 独占诊断窗口 `root-h2-profile-v1-20261212-02`。这是生成的真实 H2 数据库受控负载，不是生产 dump。结论：目前导入优先优化地址解析/重复查找及数组生命周期；查询优先减少全对象扫描与字段读取。不是 DuckDB 瓶颈：本次被冻结的实现使用 native snapshot。LT 不是首要瓶颈。

## 固定输入、方法和安全

源码 `fe262941c83b7c7ddc2764d321804d9950d40312`，二进制 SHA `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`；H2 dump 9,974,245,298 bytes，SHA `b25ac7a675ff23ba73336b744c852d7b358c91ee52b0072c7216a5f823846597`。前后校验均通过。runner 上传父 main 审阅版 SHA `7c9c2601ee7740973c4922dc22db957dcd641df574a222238aa75203834ca07d`。

一个 fresh import 49 Hz full `cpu-clock`，随后一个 MAX 查询99 Hz full `cpu-clock`，DWARF8192、CPU0,1、mmap256 pages。perf `/usr/lib/linux-tools/6.8.0-155-generic/perf`；不改 sysctl/权限。输入同 ext4 hardlink，SHA核对预热了缓存；导入成功后仅unlink私有hardlink，canonical保留，查询重开自有DB。`PATH=/nonexistent/JAVA_HOME=/nonexistent`。MAX 与原 paired address+value 投影、long literal、limit1000保持一致：返回地址12885736432、精确MAX字符串，scanned_rows6266176，truncated=false，golden精确一致。

宿主Windows D实际空间由外部controller每10秒发布lease，runner每0.5秒调用共享boot/monotonic/status/disk谓词；另检查guest120GiB、startup30GiB/runtime6GiB、900秒与trace上限。没有触发保护，没有重跑。完成后active_owner=null并通知父释放CPU，随后只离线导出。

raw仅保留远端：`/root/heapdump-rs-validation/20261212/profiling/h2-fe26294-20261212-02/`。旧+新raw107021204B≈102.06MiB，未复制新raw到本机。此目录小证据见 [evidence](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/)。import3575 samples，query742（Native741、helper1），两项lost0。Native按观察TGID筛选而非截断comm；unknown祖先保留，8KiB栈截断限制inclusive归因。FlameGraph commit `41fee1f99f9276008b7cd112fca19dc3ea84ac32`，CDDL-1.0；仅工具脚本，无产品代码复制。

## 图与诊断数据

- [导入 full CPU](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/import/native-full.svg)、[同trace用户态子集](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/import/native-user.svg)
- [MAX full CPU](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/query-max/native-full.svg)、[同trace用户态子集](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/query-max/native-user.svg)

用户态子集只保留user-leaf samples；不是删kernel帧后保留权重，也不是另跑 `:u`。folded权重是采样CPU period ns，不是wall。self可按互斥leaf解释，inclusive不能相加。

| 诊断项 | import | MAX |
|---|---:|---:|
| GNU time wall / user / sys，秒 |74.67 /48.31 /24.66|7.50 /6.00 /1.35|
| peak RSS KiB |6086040|10996|
| read / lseek 次数 |212237 /84484|716897 /716887|
| write / fsync |16150 /4|2 /0|
| minor faults（stat含wrapper） |3889138|2022|
| major faults（stat含wrapper） |1|0|
| GNU time filesystem input/output blocks |616 /32846576|0 /8|

这不是新的配对速度结论。原MAX sys14.34秒未复现，本轮是源校验+fresh import后的缓存状态；原独立source-removed query也曾sys1.72秒。没有证据把历史14秒全部归因某函数或称其已修复。syscall tracepoint计数有测量开销；GNU time和perf wrapper覆盖范围见capture.json。

互斥Native CPU采样：import user65.54%、kernel read6.85%、write12.87%、userfault12.42%、其它syscall1.76%、fsync0.28%、其它0.28%；MAX user81.92%、read13.36%、其它syscall4.45%、其它0.27%。这是CPU分区，不包括未运行的IO/调度等待。

## 可操作 Top 3

1. **导入地址解析和重复查找。** `write_snapshot` self21.37%；[annotate](../tools/profiling/native/evidence/home-ubuntu-h2-v1-20261212-02/import/writer-annotate.txt) 中两组SwissTable control-byte/key probing四处合计82.99%函数内self，约17.74%总CPU采样。可定位于冻结writer245–269行：创建address→dense HashMap并逐edge查询source/target（已有source-last缓存）。HashMap insert另4.22%self。parser `resolve_snapshot` 的Filter::count另7.33%self，冻结compact747–755每edge对objects二分判dangling，随后writer又解析端点。**最小A/B：** 使用一次受控端点映射同时产出dangling诊断，保留原warning、平行边、missing-source/target、取消、精确idom/retained语义；先测时间和内存，不直接换LT。地址map替换需保留恶意地址下的复杂度与正确性。LT dominators inclusive6.66%（self2.57%），analyze_dense inclusive8.06%，不可与caller叠加。
2. **导入数组/写入的页分配与生命周期。** kernel write12.87%和userfault12.42%分别沿ext4 buffered-write/pagecache分配、匿名fault出现；clear_page self12.73%横跨两种路径，不能全算匿名内存。writer会同时建立端点map、MappedEdge、双向u64持久CSR、强引用u32分析CSR及cursors；其冻结242–387行明确部分drop/reuse但仍有重叠。**最小A/B：** 诊断阶段容量+RSS标记后，逐一提前释放/reuse不再需要的数组或分块编码，保留内嵌源和全部索引、原子发布/fsync。不要删fingerprint/source-copy来凑目标。SHA self18.10%中app hash_source链约12.03%、create内copy约6.04%；app前后fingerprint与copy校验读的是不同语义时点，优化需证明稳定性，不能宣称可全部消除。
3. **查询的对象扫描/字段物化与小读取。** read_at inclusive39.49%、self17.25%；全对象filter_map→object，以及property→all_fields→field_values→read_fields→SectionReader→read_at两条实际链。MAX read/lseek均约716k，read kernel13.36%；本轮无major fault/FSinput，仍有cache-to-userspace复制，不能全称磁盘IO。all_fields inclusive32.21%、object28.98%相互重叠，不可相加；numeric BigInt parse5.66% inclusive属后续项。**最小A/B：** 先单独测class-members索引避免逐一访问全部32336395个对象，仅枚举6266176个匹配类成员，再测单字段定点读取/重复object decode复用；不能在同一candidate同时改数字语义或索引政策。V2 class-index尚未在此诊断中运行，收益未定。

这三项按可操作方向排列，不是可相加的wall秒节省预测。内存与IO关联的第二项尚缺精确分配容量，不能把RSS全部塞入HashMap。

## 内存事实和仍缺的证据

/proc每0.5秒实际导入RSS：约15s4.89GiB、30s5.32GiB、38.23s5.80GiB峰值、45s4.63GiB、60s3.49GiB、70s约15.9MiB；GNU time峰值5.80GiB。采样最小MemAvailable39.25GiB，swap始终0。MAX稳定约9.75MiB RSS。RSS下降支持构造数组有阶段生命周期，但没有phase marker，不把这些秒数强行对应某产品阶段。RSS含allocator驻留，不是live Vec容量；ext4 pagecache也不是全算进Native RSS。

本冻结样本没有分配器trace/各Vec capacity/阶段marker，所以尚不能精确拆出facts/map/CSR/analysis字节或保证300MiB目标。下一步需要另授权的诊断副本给N/E/容量/phase（不替代本冻结CPU或独立benchmark），再决定最大峰值的最小单项修改。保留完整warning/取消、source-independent reopening、精确MAX/MIN/NULL、随机图oracle和跨进程查询门禁。
