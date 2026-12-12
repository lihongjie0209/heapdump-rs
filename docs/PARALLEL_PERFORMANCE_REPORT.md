# 双Agent优化结果：内存与查询速度

日期2026-12-12。已完成实现、root审查及四个独立实验窗口。相对各自冻结基线，内存和查询速度均有明确改善；本轮没有重跑MAT，不能将本表称为MAT对照或把跨窗口收益相乘。

| 实验范围 | 优化前中位数 | 优化后中位数 | 实测结果 |
| --- | ---: | ---: | --- |
| 9.974GB H2，解析+resolve峰值RSS | 5.320GiB | 3.678GiB | 降低30.86%，约少1.642GiB |
| 同上，解析阶段时间 | 10.459秒 | 8.673秒 | 用时降低17.08% |
| 242MB H2，完整导入峰值RSS | 162.41MiB | 120.86MiB | 降低25.58% |
| 同上，完整导入时间 | 1.29秒 | 1.25秒 | 仅小幅3.10%，CPU中位不变 |
| 9.974GB H2，同库完整类MAX查询 | 4.81秒 | 3.99秒 | 用时降低17.05%，三对均改善 |
| 同上，查询user CPU | 3.81秒 | 2.96秒 | 降低22.31%，三对均改善 |

每项均三对交错AB/BA/AB，CPU0/1、新进程，全部样本保留。主机为home-ubuntu AMD Ryzen7 5700X、47GiB、Ubuntu/WSL2。数据为固定H2生成的真实JVM快照，非生产事故dump。完整来源与前期MAT边界见[LATEST_PERFORMANCE_REPORT.md](LATEST_PERFORMANCE_REPORT.md)。

## 两条实现线

内存Agent在独立HERDR工作区perf-memory实现导入专用ImportObjectFact64字节、ImportEdgeFact24字节，代替临时数组中的80/40字节表示。所有地址、偏移、长度和Option存在标记均无损，包括None/Some(0)/Some(MAX)。公开读取用ObjectFact/EdgeFact保持原样；parser直接收集紧凑事实，writer逐条还原，不构造整组展开数组。真实HPROF引用ordinal在u32范围，超范围的合成ArrayElement转换为typed Err，不截断。V2文件编码保持不变。

速度Agent在独立工作区perf-speed先实现机器整数/BigInt精确比较快路径，随后单独实现opaque source_context。NativeSource对象行不再构造两个内部String和有内容的BTreeMap，而以dense ID与source-kind token保留扫描身份。完整u64地址另行保存并核对；解释器仅传递token、不将它作为用户列或JSON输出。普通表列、SQL/OQL字段与通配符差异、引用链/循环、fallback、NULL和精度规则保留，retained-row预算显式计入QueryRow大小。没有同时修改字面量缓存或IR。

最终产品源码`1eb2c03`，冻结二进制SHA256
`7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf`，本地`var/perf-final-row-context-1eb2c03/heapdump`。root组合验证139项workspace测试、fmt、all-target Clippy、release依赖/空PATH检查及9项CLI故障检查通过。[原始工程检查](../tools/qa/evidence/parallel-memory-speed-20261212/README.md)。两个Agent均已完成任务，无后台重测试。

## 大样本内存：明确是解析阶段

root用同一份工具源码/lock分别编译旧事实与紧凑事实的只读probe，对同一个9,974,245,298字节H2文件执行六次解析。每次前的完整源SHA预热在计时外，最后再校验一次，共七次。scan计时与/proc VmHWM在语义哈希之前捕获；GNU进程时间和maxRSS覆盖scan+hash+output，原始数据另列，不能混为同一指标。

六次全部32336395个对象和77838532条引用，按顺序规范化哈希完整地址、字段位置/长度、Option存在位、kind/type、site/ordinal和强弱，再核对完整metadata/header/延迟warning位置，全部一致。规范化只排除Rust布局填充，不归一化语义值；约1MiB批缓冲，不复制整组事实数组。

没有写数据库、建立CSR、运行支配树或完成完整导入。因此**不能声称10GB完整导入峰值已降到3.678GiB，也不能声称完整导入快17%**。该规模的最新完整导入单次观察仍是上一轮M1的51.57秒/5.924GiB；这两个不同范围不能计算提速倍率。[全部三对与语义哈希](../tools/remote-validation/evidence/h2-parser-memory-508ce2c-20261212-12/README.md)。

## 小H2完整流水线：文件逐字节一致

使用同一242,407,538字节、50000SQL行H2快照，六次新建库均reused=false，完整导入含扫描、图分析、索引落盘和完成。峰值RSS三对均降低，导入wall仅小幅下降，user CPU中位0.63秒不变，不夸大吞吐收益。

六个数据库全部415,906,944字节，整个文件SHA均为
`44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a`。
覆盖内嵌源、对象、引用、类索引/CSR、分析、警告与metadata。移除每次私有源link，仅移动DB到空目录，用外置空catalog和不可用PATH重开成功；完整summary/histogram136类、MAX1/MIN2精确地址/值和100202行完整扫描一致。所有数据文件保留，不将后续功能命令的时间算作查询基准。

[全部三对导入/RSS及六文件SHA](../tools/remote-validation/evidence/h2-pilot-memory-508ce2c-20261212-14/README.md)。这证明该242MB输入完整流水线内存改善，不能外推任意规模或代替10GB完整导入实验。

## 查询速度：第二项收益明确，第一项较弱

私有整数比较快路径的本地生成流式诊断用时下降约11.7%，分配次数和requested bytes完全相同；BigInt小值内联，不能把对象构造当作实际堆分配。独立真实H2查询仅4.88→4.78秒，约2.05%，user CPU3.82→3.81秒基本不变，末对CPU回退。完整原始轮次保留，未将局部结果外推。

[整数单项完整真实对照](../tools/remote-validation/evidence/h2-integer-speed-6690aed-20261212-11/README.md)。

opaque行身份以已包含紧凑事实和整数快路径的冻结版本作基线，单独跑下一组三对；没有复用前窗口时间。完整ValueBigint6266176行MAX过滤及地址/值投影，4.81→3.99秒，user CPU3.81→2.96秒。system0.97→1.02秒、RSS11436→11524KiB基本不变，不声称这些指标改善。

六次完整结果、两个null游标、truncated=false一致，每次前完整17GB DB SHA及末尾SHA共七次均不变。没有COUNT/OBJECTS替代、少扫捷径或截断精度。[opaque行身份完整对照](../tools/remote-validation/evidence/h2-row-context-1eb2c03-20261212-13/README.md)。

## 限制与剩余工作

- 本轮未重新运行MAT，所有改善均相对各自冻结Rust基线；不能宣布新的MAT倍率。
- 10GB完整导入尚未复测。宿主D盘80GiB运行底线以上不足以保留六个17GB输出，故大规模用只读解析阶段、小规模用完整导入，范围明确分开；未删除旧数据腾空间。
- n=3、共享WSL2主机、SHA预热、启动/输出范围限制仍存在，不报告可靠p95或所有工作负载收益。
- 文件格式不变意味着文件大小没有下降；紧凑内存表示未变成落盘压缩。
- 后续应重新采样当前版本的writer/CSR/分析阶段容量与RSS，优化临时构建数组的并存；不能再把旧80/40字节数组当作当前导入表示。

全部host-volume lease与预算、取消和终止规则持续有效。[完整物理容量守卫日志](../tools/remote-validation/evidence/h2-host-capacity-leases-20261212/README.md)。CPU窗口11–14均已结束，快照/旧结果全部保留。
