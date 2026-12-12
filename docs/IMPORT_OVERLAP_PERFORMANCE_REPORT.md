# 导入耗时优化：并行首次摘要与解析

日期2026-12-13。用户将导入耗时列为本轮优先目标。**导入并行已实现为实验选项，但最终稳定提速未验收，默认保持串行。** 最终909e8c1/SHA0d65eb88ccb6a89fff2a25686ed113b8a9d152219d829cb9003bcc06f11b0cb7，通过`heapdump import app.hprof --parallel-import`启用实验路径。

两对A/B使用早期候选9e9cc1e/SHAabb31b3ec7f4117982d65f6e9207dec5435c3c667d05f773bd013c821f4e75f8，对照837c78d/SHA487e90686cee7101389d12b35504c66c6e2470bd28e5b8f8db97598940295868。随后393a9e5增加源身份/时间检查，单次验收1.59秒，未确认稳定胜出；这一观测保留，不能并入早期候选成绩。

## 早期候选的完整导入实际对照

home-ubuntu/CPU0,1，242407538字节真实JVM生成H2 pilot，775540对象。每次使用全新目录/catalog、相同源硬链接basename，完整导入均reusedfalse；计时前源SHA预热不计时。AB/BA两对，全部四个样本保留，不混入旧窗口。

| 配对/顺序 | 基线wall秒 | 候选wall秒 | wall减少 | 基线user秒 | 候选user秒 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1/AB | 1.27 | 1.14 | 10.24% | 0.61 | 0.69 |
| 2/BA | 1.16 | 1.10 | 5.17% | 0.64 | 0.63 |
| 中位数 | **1.215** | **1.120** | **7.82%** | **0.625** | **0.660** |

用户态CPU时间增加5.6%，system中位0.510→0.500秒；峰值RSS111332→111654KiB，即108.723→109.037MiB，增加约0.314MiB。这里观察到的是并行重叠减少等待时间，不是减少了总CPU工作。仅两对证据有限，不声称可靠p95或通用倍率。[完整逐次证据](../tools/remote-validation/evidence/h2-import-overlap-9e9cc1e-20261213-22/README.md)。

四个完整数据库均415906944字节，整个SHA严格等于已知参考44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a，未做归一化。source SHA前后共五次不变；完整summary、136个H2普通类、ValueBigint100202扫描、MAX一条/MIN两条地址与精确long值全部一致。每次删除私有源硬链接并只移动数据库到空目录，在空catalog/不可用PATH下重开和查询通过，全部文件仍保留。后续功能查询用时只是诊断，不当查询基准。

## 补充检查后的单次验收：未确认稳定提速

复核并发读取时发现，需要防止parser与hash在路径替换/内容修改前后读到不同版本。393a9e5在并行准备前后检查大小、modified，以及Unix dev/ino/ctime纳秒身份；改变即拒绝，原三次SHA校验仍保留。其二进制SHA709a835433a6dee110099d69638b2c963fbe5c95a5dc43a57af0c6c2e2ec2562。

窗口23做一次新的完整同源导入：**wall1.59秒、user0.66、sys0.49、RSS111752KiB**。wholefile415906944B/SHA及全部签名/源删除重开通过。[完整原始记录](../tools/remote-validation/evidence/h2-import-guarded-393a9e5-20261213-23/README.md)。这次耗时高于早期候选样本，没有删除或替换。缺少同窗对照，不能归因于新增检查或推导回归倍率，但也不能宣布最终版稳定更快。

因此909e8c1把并行保留为`--parallel-import`实验选项，默认恢复原串行路径。最终版本没有新的远端性能测量；不能将早期7.82%标作最终909版本收益。最终64MiB CLI集成回归验证了显式选项与串行输出逐字节相等、删除源后仍可独立查询，这是正确性测试，不是速度基准。

## 火焰图与具体改动

先对冻结837c78d做完整pilot导入499Hz cpu-clock/DWARF采样：574个样本、lost0。SHA256 digest_blocks自身29.62%，内核clear_page_erms17.25%、copy_to_iter8.36%，writer4.36%。是采样CPU比例，不是wall比例或大堆比例。SHA后端已经使用SHA-NI，不把更换语言等同于更快。[交互火焰图](../tools/profiling/native/evidence/import-837c78d-20261213-21/raw/flamegraph.svg)、[全部采样与命令](../tools/profiling/native/evidence/import-837c78d-20261213-21/README.md)。采样所产生的导入时间含perf开销，不计入A/B。

原路径：首次源SHA → parser scan/resolve → 复制原始HPROF并再次SHA校验 → 索引/分析/落盘 → 结束源SHA稳定性校验。实验路径只让首次SHA与parser scan/resolve在两个线程中同时运行，等两者结束后继续原来的构建流程。**三次摘要工作、复制校验、结束稳定性检查、分析、取消、fsync与原子发布均保留**，格式与索引字节没有改变。

适用条件是输入>=64MiB，且catalog没有同source_size条目；否则保留hash-first路径，先判断复用，避免扫描已解析的同一dump。已存在其他不同尺寸dump也可走并行路径。后台hash使用scoped thread，所有正常/错误/取消退出前都join；hash错误优先级保留，解析错误不会留下后台工作。没有增加依赖或HTTP/查询协议。

最终156项workspace测试、一项既有ignored micro，fmt、all-targetClippy-Dwarnings、release/无PATH运行及9项CLI故障检查通过；9项资源预算测试通过。新增测试对比串行/并行准备的精确SHA与整个native字节，覆盖源替换/修改、预取消、缺失源、非法HPROF、选项默认关闭和64MiB完整CLI往返。[工程原始记录](../tools/qa/evidence/import-final-20261213/README.md)。

## 资源与范围

- 这不是新10GB完整导入结果，也不是与MAT的新比较。不能把7.82%乘入历史10GB导入时间；约3秒的大堆完整导入目标仍未验收。
- 当前宿主D盘余量不支持再生成大型完整快照。此次采样显式planned1GiB/start81，A/B显式planned2GiB/start82；运行底线仍为80GiB，没有删除旧数据或降低底线。四个A/B文件约1.55GiB，guest磁盘/RAM/swap/allocated-bytes/900秒/owned-process guard全部通过。随后额外单次验收以planned0.5GiB/start80.5运行，底线仍80GiB；最终空间不足以再保留一组完整平衡复测，未删除旧文件释放空间。
- 相同SHA预热、共享WSL2主机、生成H2样本与n=2限制成立。单核或冷的慢磁盘上，两路读可能没有收益甚至退化；需要独立测量，不能保证普适。最终单次1.59秒与早期候选分开，未跨SHA混算。
- 当前页缓存复用候选5d0051e已测试，但在用户强调导入后转入perf-page-reuse-pending分支，主线a99af9b恢复查询读取代码，未执行该候选性能测试，没有计入任何收益。
- 下一步首先需D盘至少82GiB空闲，完成最终实验路径的242MB pilot两对同窗验收，再按大库预算安排10GB完整导入。若仍优化CPU/内存，应按新采样优先检查图构建与零初始化，避免仅凭小样本将并行收益推广到整个大堆流程。

本轮采样、A/B、最终单次验收与四个资源窗口均已结束，无后台重任务。[全部资源lease记录](../tools/remote-validation/evidence/h2-host-capacity-leases-20261212/README.md)。
