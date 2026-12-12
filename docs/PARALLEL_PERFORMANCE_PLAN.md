# 内存与速度两条独立优化线

基线main620849b，产品Q4源码0b163cb。用户要求两个独立Agent继续优化；不恢复Web，不新增查询语言特性，不要求旧文件格式兼容。所有旧报告、失败、慢样本与大型文件保留。

| 角色 | HERDR工作区 / 分支 | 所有权与最小目标 |
| --- | --- | --- |
| 内存Agent perf_memory | wCC / perf-memory | 导入专用ObjectFact64B与EdgeFact24B，保留公开读取事实80/40B；parser紧凑收集、writer逐项还原；共享model契约由root批准 |
| 速度Agent perf_speed | wCD / perf-speed | 私有精确整数比较快路径；避免机器整数进入有理数转换；第一项不改API；第二项root批准opaque row context，移除native行内部Map；不改字段读取或字面量缓存 |
| root | wBM / main | 契约/所有权审批、probe、冻结构建、独立测量、整合与报告 |

内存Agent的新增导入类型保留完整u64地址/偏移/长度和Option presence（None/Some(0)/Some(MAX)不能混同）。引用site ordinal按真实HPROF u32范围编码，超范围typed Err，禁止截断。公开ObjectFact/EdgeFact及持久V2原始字节接口保持，不能构造整组解包Vec制造第二份事实数组。测试覆盖ABI、serde、极值、继承/隐藏字段、静态、引用强弱/重复/dangling、多snapshot、取消和完整落盘等价。

速度Agent第一项只优化整数compare：NULL/Reference(0)先处理，signed/unsigned/reference通过i128无损比较；BigInt保留预算检查与精确比较，decimal/float和原错误顺序保持。必须以旧有理数路径作oracle，覆盖跨类型、边界、NULL、IEEE、预算与完整流式查询。BigInt小值可能内联，不能未经计数就把构造对象等同堆分配。

第一项独立真实H2查询只测得约2.05%wall变化，CPU中位基本不变，因此保留弱收益结果后，root批准第二个独立项：QueryRow新增可选opaque source_context，解释器仅传递、不作为用户列或输出；NativeSource用dense与source-kind token替代每行两个内部String和BTreeMap插入。普通表列、地址fallback、字段链/通配符语义保留，retained-row预算显式计入QueryRow大小。第二项须单独相对packed+integer基线测量，不将两项收益混算。

## 独立验证

1. root冻结相同工具源码的旧/新只读parse-probe：原9.974GB H2，六次AB/BA/AB新进程CPU0/1，每次源SHA预热在计时外。记录scan阶段时间、scan结束前VmHWM、GNU wall/user/sys/RSS、事实len/cap/ABI与完整规范化对象/引用/metadata SHA。该工具不写数据库、不跑图分析；结果只称解析阶段，不能替代完整导入。
2. 新整数快路径与冻结Q4在同一17GB不可变数据库上六次AB/BA/AB，完整ValueBigint6266176行MAX过滤与地址/值投影。前各一次整库SHA预热和末尾SHA，不纳入query计时；完整data/cursors一致，禁止COUNT/OBJECTS或少扫捷径。
3. opaque context与冻结packed+integer基线在同一个不可变DB上执行独立六次查询和七次整库SHA，方法同上一项，不复用前窗口时间。
4. 内存的完整pipeline用受控小H2样本做新库A/B、原源私有link移除/仅DB迁移/空PATH重开，首对整个文件SHA一致；规模与结果单列。实际执行前按文件大小核算预算，不能因空间紧张删除原始证据或降低底线。

远端D盘最近观测87.46GiB，运行底线80GiB；禁止自行创建多份17GB库。只读测量仅小日志，使用显式planned0；小新库实验须显式容量预算与startup reserve。guest虚拟空间不能替代宿主VHD物理盘lease。root统一独占远端heavy窗口，所有children有截止时间/内存/swap/owned group终止；构建缓存全部/mnt/wsl-cache，构建限-j2。

本地generated-stream微基准仅作CPU/分配诊断，不把requested bytes当RSS，不从局部倍率推导真实dump或MAT优势。最终报告保留所有样本、收益、退化和未测项；不同窗口不乘倍率。
