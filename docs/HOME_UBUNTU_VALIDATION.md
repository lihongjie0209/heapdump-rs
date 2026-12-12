# HOME-UBUNTU 独立 MAT / Native 验证

日期：2026-12-12。**本报告只统计这一次远端新运行，不与本地或历史样本合池。输入仍是原来的百万 Node、71,374,818 bytes HPROF，不是 10GB 数据。**

本轮 n=3 的 fresh workflow 中位数：Native **1.56s**，MAT **5.05s**，MAT/Native **3.237×**。完整类扫描 long-max 查询：Native **0.93s**，MAT **2.50s**，**2.688×**。所有轮次通过规定的精确结果检查。

## 环境与身份

- SSH 目标别名 home-ubuntu；AMD Ryzen 7 5700X、16 logical CPUs，计时双方 affinity 固定 CPU 0,1，MAT ActiveProcessorCount=2。
- 远端也运行于 **WSL2**：Linux 6.18.33.2-microsoft-standard-WSL2，Ubuntu 24.04/glibc 2.39，lscpu hypervisor Microsoft。不能描述为裸机 Linux；它是另一台 AMD 机器，与此前本地 Intel WSL 主机区分。
- /root/heapdump-rs-validation/20261212 位于远端 root ext4（findmnt: /dev/sde），不是 Windows /mnt/c。开始时 MemTotal 49,329,780KiB（约47.0GiB）、MemAvailable 45,589,976KiB（约43.5GiB），磁盘可用约407GiB；原始状态见环境证据。
- MAT 运行时：Ubuntu OpenJDK 21.0.13.1；JDK 仅用于开发验证。Native 子进程设置 PATH=/nonexistent、JAVA_HOME=/nonexistent、LD_LIBRARY_PATH 为空，fresh import 与全部查询均成功。
- 计时前协调者安装了linux-tools-generic，并验证软件cpu-clock计数器可用；本验证未改sysctl/系统调优、未清空页缓存。没有在计时期间运行perf、安装软件或并发的本项目generation/benchmark。
- Native 冻结二进制：`/root/heapdump-rs-validation/20261212/bin/heapdump-fe26294`，SHA-256 `5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a`；协调者提供源码 provenance `fe262941c83b7c7ddc2764d321804d9950d40312`。本验证独立校验二进制 hash，没有在远端重建。
- 原始 dump SHA-256：`f33b9f07eae3da2d69d0c637fe7994c41630a138839f9d41c7620517253d7273`；MAT 1.17.0 archive SHA-256：`e1ea80a7984d411e4c4d7dfbab092da9255f7b772d681a256a61049bcc883767`，API jar 名称与 SHA 均固定。
- [完整身份记录](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/identity.json)、[主机/挂载/ldd/Java](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/host-environment.json)、[结束状态](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/host-after.json)。

## 统一执行协议

三 pairs，顺序分别 Native→MAT、MAT→Native、Native→MAT；workflow 与 query 各自遵循该顺序。每个 workflow 使用新的私有源副本和独立目录/数据库/索引/catalog，没有复用旧索引。每次 workflow 前重新核对源与二进制 SHA，输入因此为 SHA-warmed；没有 cold-cache 控制。
Native workflow = 显式 fresh import（必须 reused=false）+ 一个新进程的 ScaleFixture histogram。MAT workflow = 首次解析、包含支配树计算及对应 histogram 文本报告。启动与输出成本均计入；两者不是纯 parser 或纯图算法计时。
MAT 固定 -keep_unreachable_objects、-Xmx2g、-XX:ActiveProcessorCount=2、headless/en_US、format=txt、unzip、limit=100000；首轮日志必须出现 Calculating Dominator Tree。Native 输出 JSON，MAT 输出 TXT。引用/不可达 root、大小模型和输出路径存在差异；精确对齐的是规定的类数量与查询值，不将 retained 字节等宣称为全面匹配。
代表查询在各自该 pair 刚建成的数据库/索引上使用新进程重开，不进行 query warm-up；MAT 必须日志出现 Reopening parsed heap dump。两个进程各受 300s 超时约束，超时 helper 会终止整个 process group（TERM，5秒后KILL）。所有步骤前磁盘至少2GiB余量。

## 每次 fresh workflow

单位 s；峰值 RSS 为 KiB。Native workflow 的 RSS 取 import/histogram 两个子进程的较大值，不把两个峰值相加。主表用 GNU time wall（0.01s精度）；Python高精度 observed wall、user/sys 和每条命令保存在原始 JSON。

| Pair | 顺序 | Native import | Native workflow | Native RSS KiB | MAT workflow | MAT RSS KiB | MAT/Native wall |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | Native→MAT | 1.48 | 1.48 | 270,336 | 5.35 | 895,216 | 3.615× |
| 2 | MAT→Native | 1.56 | 1.56 | 270,188 | 5.05 | 908,584 | 3.237× |
| 3 | Native→MAT | 1.65 | 1.65 | 270,316 | 4.73 | 930,996 | 2.867× |

Native import 中位 1.56s；observed import 中位 1.584599s。Native workflow 中位 peak RSS 270,316KiB（263.98MiB）；MAT 908,584KiB（887.29MiB）。
Native histogram 的 GNU wall 在本机有轮次舍入到0.00s；不表示实际无成本，observed wall 和独立日志完整保留。

## 每次代表性 long-max 查询

Native：`SELECT n.number AS value FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807`。MAT：`SELECT n.number FROM ScaleFixture$Node n WHERE n.number = 9223372036854775807L`。两者必须恰好得到一条精确数字行 `9223372036854775807`，不以 histogram 或其他捷径替代字段扫描。

| Pair | 顺序 | Native wall | Native RSS KiB | MAT wall | MAT RSS KiB | MAT/Native wall |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | Native→MAT | 0.93 | 7,736 | 2.60 | 557,652 | 2.796× |
| 2 | MAT→Native | 0.93 | 7,628 | 2.50 | 546,336 | 2.688× |
| 3 | Native→MAT | 0.97 | 7,636 | 2.45 | 548,792 | 2.526× |

Query peak RSS 中位：Native 7,636KiB（7.46MiB），MAT 548,792KiB（535.93MiB）。MAT 包含 JVM 启动/打开索引/报告输出，不能把这一差值全部归因为 query 执行器内存。

## 正确性与独立文件

- 六个 fresh workflows 都精确检查 ScaleFixture$Node=1,000,000、ScaleFixture$Node[]=1；Native 三轮均 reused=false，MAT 三轮均无既有 .index。
- Native 每轮删除私有源副本，把唯一 DB 移入新的 independent 目录，在 empty cwd/catalog/PATH 下验证 core signature：summary、histogram、字段、long min/max、数组 `[-9223372036854775808,9007199254740993,9223372036854775807,0]`、完整58826入边计数、双向引用页、完整 Root 路径、前20项 dominators。
- Core signature 对比固定 accepted native-6ef 语义 reference；MAT 对比只有指定类计数和 long-max 结果，没有声称整个对象图/retained/所有查询都完成跨工具等价。
- canonical datasets/large.hprof 原件保留；只删除协议中的 Native 私有副本来证明无源查询。三个 Native DB、三个 MAT 源副本/索引/报告及 catalog 均留在远端独立 runs 目录。

## 磁盘与目标判定

三轮 Native 单文件均 370,559,647 bytes（353.39MiB，包含内嵌 HPROF）。MAT source+index 为 136,427,901–136,427,902 bytes（约130.11MiB）。Native 约为 MAT 的 2.716 倍，**磁盘仍明显更大**；没有用远端空间充裕掩盖这个劣势。
在本次 AMD HOME-UBUNTU WSL2 环境、原百万 Node workload 下，Native import 已低于约3s、peak RSS低于约300MiB；fresh workflow约3.24×、代表性long-max约2.69×。这是本次三轮独立 CLI 工作流观察，不是对所有查询/所有机器的保证；不能与本地样本合并，也不能推导任意10GB dump可运行或比MAT快同样倍数。

## 证据与复跑

- [完整 summary](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/summary.json)、[逐workflow](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/workflows.json)、[逐query](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/queries.json)、[完成状态](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/status.json)。
- [小证据SHA清单](../tools/remote-validation/evidence/home-ubuntu-fe26294-20261212-pairs01/SHA256SUMS.json)，目录包含所有 stdout/stderr/time JSON、MAT文本表、三份 Native core signature、身份/环境；复制前原证据共175,523 bytes。
- 远端大文件保留于 `/root/heapdump-rs-validation/20261212/runs/home-ubuntu-fe26294-20261212-pairs01`；原始远端小证据在同根 `evidence/home-ubuntu-fe26294-20261212-pairs01`。
- Portable runner 为 [fresh_home_ubuntu.py](../tools/remote-validation/fresh_home_ubuntu.py)，是旧 fresh_mat_native.py 的独立副本；仅调整远端路径/存储环境标签并增加 host metadata/status记录，沿用未修改 optimization_ab/core_signature 与 GNU time helper。旧脚本、旧结果未覆盖。
- 复跑必须使用全新的 work/evidence 目录，先核实 SHA 和资源，再调用该 runner；不能在已有pair目录重新执行并宣称 fresh。以下路径都属于远端，不在本地执行。

```sh
python3 -u /root/heapdump-rs-validation/20261212/tools/remote-validation/fresh_home_ubuntu.py \
  --native /root/heapdump-rs-validation/20261212/bin/heapdump-fe26294 \
  --native-sha256 5b1d2d2905f1e38cdcd46e28bda90f6a35fa77672478c20eed1d05cb6468da7a \
  --native-source fe262941c83b7c7ddc2764d321804d9950d40312 \
  --mat-home /root/heapdump-rs-validation/20261212/mat/mat-1.17.0/mat \
  --dump /root/heapdump-rs-validation/20261212/datasets/large.hprof \
  --accepted-signature /root/heapdump-rs-validation/20261212/tools/validation/native-6ef8d8a-20261212/02-large-0-signature.json \
  --work-dir /root/heapdump-rs-validation/20261212/runs/NEW-UNUSED-RUN \
  --evidence-dir /root/heapdump-rs-validation/20261212/evidence/NEW-UNUSED-RUN
```

本轮未下载/生成/测试10GB公开dump，未做cold-cache、硬件计数器或全查询套件测量。远端CPU在timings完成后已释放，后续generation pilot不属于这些样本。
