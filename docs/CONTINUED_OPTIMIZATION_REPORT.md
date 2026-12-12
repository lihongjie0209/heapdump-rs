# 继续优化：直接字段值与延迟图列

日期2026-12-12。在上一轮最终产品1eb2c03基础上，两个独立Agent分别实现、root审查并完成独立三对A/B：

| 范围/指标 | 本窗口基线中位数 | 候选中位数 | 结果 |
| --- | ---: | ---: | --- |
| 9.974GB H2同库，完整类MAX查询 | 3.89秒 | 3.52秒 | 用时降低9.51%，三对均改善 |
| 同上，user CPU | 2.92秒 | 2.60秒 | 降低10.96% |
| 242MB H2完整导入，峰值RSS | 120.625MiB | 108.824MiB | 降低9.78%，三对均改善 |
| 同上，导入wall | 1.26秒 | 1.27秒 | 基本持平、略慢0.79%；不是提速 |

不把这轮与上一轮百分比相乘，不将小规模内存结果外推到10GB完整导入。本轮没有重跑MAT。主机仍为home-ubuntu Ryzen7 5700X、47GiB、Ubuntu/WSL2，CPU0/1，固定生成H2真实JVM快照，非生产事故dump。全部慢样本、弱收益和新旧文件保留。

## 查询：避免HeapValue字符串中转

速度Agent在独立HERDR perf-speed-next工作区实现FieldScalar/read_field_scalar。Instance的Long/Int/Reference等直接解码为机器值，NativeSource直接映射Scalar，避免先构造type_name/value字符串再解析。Class静态字段保留Stored(HeapValue)原语义，包括未知类型仍在旧scalar路径报Unsupported。Char仍为数字Text，finite/-0/inf保持，parser API保留NaN raw bits，查询映射保持原字符串往返的NaN canonicalization。

旧read_field委托同一个typed路径再into_heap_value，旧read_fields作为独立全页oracle不变。header/tag/address/class/payload/full-layout类型及长度、ordinal和选定boolean校验均保留，未调整缓存、class分页、字面量、IR、比较政策或扫描范围。Snapshot ObjectHandle仍绑定file/snapshot，不新增可伪造事实构造器。

窗口15：冻结基线1eb2c03/SHA7394c0698ebd38ec031b28e6b2a02fbd1a840b3ed8c850240aa86ff71a0641bf，对比字段候选36f029c/SHA63e0328aea892d5185c2e8307a9ed9d7c8a15eb7078fbe1dedd6956c5862a53f。
同一不可变16946302855B快照，六次新进程AB/BA/AB，每次前整库SHA在计时外，末尾再SHA，共七次。6266176条ValueBigint完整扫描与精确MAX地址/值、双nullcursor/truncatedfalse完整data相等。查询sys中位0.98→0.98秒不变，RSS11036→11148KiB略高，不声称内存收益。

此实验只测Long字段代表查询，不是所有primitive的速度保证；其他类型的正确性由全primitive/4与8字节ID、极值、UTF16、IEEE、静态和损坏数据测试覆盖。全部逐次GNU/observed/user/sys/RSS/输出/命令与校验见[字段直接解码证据](../tools/remote-validation/evidence/h2-typed-field-36f029c-20261212-15/README.md)。

## 内存：释放事实后回读图两列

内存Agent在独立perf-memory-next工作区只改变writer生命周期：对象记录、histogram和class index按原顺序写完，释放对象事实/class staging后flush，再用File::open(temp)的独立文件描述符，以最多256KiB heap块从已写对象section的LE offset0/48读取address/shallow两列。避免16*N字节图列和64*N对象事实并存，未使用共享cursor的try_clone，不整section读回，不改CSR/分析或持久字节。

代价是每个snapshot多一次flush/独立FD和逻辑64*N字节顺序读。边界/count/width/end/filelen/地址顺序、每块取消和原子清理仍检查，回读失败不发布partial。helper错误注入、跨块/极值/空图/游标独立/多snapshot/golden与取消回归通过。

窗口16：typed字段基线36f029c对比组合候选010383b/SHAbaeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da，两个版本都包含相同typed读取代码，只有writer不同。固定242407538B H2 pilot，775540对象，六次新建库AB/BA/AB，原源每次SHA预热及末尾SHA共七次，计时只含完整导入。

峰值RSS123520→111436KiB，约少11.80MiB，与该pilot减少16*N并存字节的容量估算接近，未做阶段RSS分摊。三对RSS均降低；wall1.26→1.27秒、user0.62→0.62、sys0.51→0.52秒，没有观察到导入提速。root保留该实现，因为有明确内存下降和较小观察时间代价，但不能保证大dump的读取开销相同。该pilot额外逻辑读约47.34MiB；完整32m对象H2将多读约1.93GiB，这是容量估算，不是测得的大规模成本或峰值。

六个文件全部415906944B，整个SHA均为44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a，且强制等于上一轮已知参考，并非只比较新候选之间。完整summary/histogram136类/MAX1/MIN2与首基线相等。每次移除私有source link，只移动DB到空目录，外置空catalog/TMPDIR和不可用PATH重开及ONLY-file检查通过。全部快照仍保留，后续功能命令时间只作诊断，不当查询性能。[完整导入逐次证据](../tools/remote-validation/evidence/h2-writer-columns-010383b-20261212-16/README.md)。

## 集成、范围和剩余事项

最终组合源码010383b，冻结二进制SHAbaeb6ea1151f42c3002b4a78f5d118731be25274d42e45141b943885624ef7da，本地var/perf-writer-columns-010383b/heapdump。root组合150项workspace测试、fmt、all-targetClippy、release依赖与空PATH检查、9项CLI故障检查通过。[原始工程记录](../tools/qa/evidence/continued-optimization-20261212/README.md)。

- 本轮没有新10GB完整导入测量；3.52秒是字段候选36f029c的独立查询结果，最终组合只增加writer读回，不能将不同实验拼成新MAT倍率。
- 文件格式/大小不变；没有压缩payload、删除索引、跳过校验或省略分析换速度。
- 新output预算显式3GiB，六个既知文件总约2.324GiB加日志；startup>=83GiB、runtime>=80GiB，不降低运行底线，不删除旧数据。实际allocated/memory/swap/900s/owned-group guard全部通过。
- n=3、SHA预热、共享WSL2系统和生成应用负载限制仍存在，不报告可靠p95或所有查询的保证。
- 下一步需采样最新版本，确认字段Reader缓冲分配、重复对象元数据加载、CSR/分析数组等剩余开销；本轮没有把这些未实施项目算作收益。

[独立工作与验证计划](CONTINUED_OPTIMIZATION_PLAN.md)、[完整物理磁盘lease记录](../tools/remote-validation/evidence/h2-host-capacity-leases-20261212/README.md)。两个实验窗口均已结束，无后台重任务。
