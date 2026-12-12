# 后续独立优化：typed字段与writer图列生命周期

从main0d32e2c（最终产品1eb2c03，139测试/9QA）继续，两个既有Agent在新HERDR worktree perf-memory-next/wCE与perf-speed-next/wCF开发；旧工作区、证据和冻结二进制保留。root负责契约、审查与独立测量。

速度候选：字段从raw数值解码后不再先创建HeapValue字符串再parse回Scalar。新增parser FieldScalar与read_field_scalar，和原read_field共用header/身份/完整layout类型及长度校验；Class static保留Stored(HeapValue)原语义，Instance用精确机器值，其他kind保持None/错误范围。公开HeapValue字符串、Char数值Text、boolean、finite/-0/inf/NaN与u64引用精度及错误政策不变。Snapshot ObjectHandle仅桥接绑定file/snapshot，不开放可伪造fact构造器。不同时改缓存/字面量/class分页。

内存候选：writer先按原顺序写对象记录/类索引并释放对象事实，再分配graph地址/shallow两列，从已flush的对象section用独立只读FD和256KiB有界块回读。避免16N图列与64N对象事实并存；代价是多读64N字节及一次flush。必须测实际RSS和速度，理论容量不能当作收益。文件格式/字节、发布、fsync、取消、错误清理与多snapshot保留，不混CSR cursor改动。

验证仍是CPU0/1、AB/BA/AB、新进程、所有慢样本保留。typed字段用同一不可变17GB数据库，完整6266176行MAX过滤/地址值投影，6次query与7次整库SHA，explicit80GiB/planned0。writer用固定242MB H2样本6次新库导入，源预SHA非计时，source-private unlink/ONLY-file MOVE/空PATH重开，summary/完整H2类/MAX/MIN与首基线一致，并要求每个文件都等已知415906944B/SHA44677898a9440dbcd1ca80d993cb014042a1dad467c555b551db466b1951dc6a。

writer新窗口显式planned3GiB（六个既知文件合计约2.324GiB加日志余量），startup host>=83GiB/runtime>=80GiB；不是降低运行底线，也不删除旧数据。实际allocated<=3GiB，guest与RAM/swap/900s/owned group guard不变。容量不足就停止，不能静默使用planned0假装只读。root统一远端heavy窗口，cache仍/mnt/wsl-cache，-j2。

此轮只相对各自冻结Rust基线；不复用上一轮时间、阶段结果或MAT倍率。若某项无RSS收益或速度退化，原样报告并决定是否保留实现。

已完成：typed36f029c相对上一轮查询耗时3.89→3.52秒；writer010383b相对typed基线完整pilotRSS120.625→108.824MiB，但wall1.26→1.27秒无提速。最终150测试/9QA通过，全部完整哈希及输出门禁通过。独立原始证据和代价见[CONTINUED_OPTIMIZATION_REPORT.md](CONTINUED_OPTIMIZATION_REPORT.md)。
