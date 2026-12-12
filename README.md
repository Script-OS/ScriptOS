# ScriptOS (SOS)

ScriptOS 是一个面向 RISC-V 虚拟化与异构分布式场景、从零构建的全 Rust 实验性操作系统。它不复刻 POSIX 宏内核传统，而是围绕 **Workspace 统一抽象**、**HiveBase 硬件虚拟化底座**、**极简微内核** 与 **声明式包装配 / 轻量级写时分层存储** 重新组织系统结构。

## 核心设计理念与已落地能力

1. **Workspace 为第一公民**：Workspace 是隔离、资源配额、命名空间与状态演进的统一边界。默认 512 MiB 物理池支持通过 `ws create [name]` 动态创建多个带完整内核、服务、独立 Lore 卷与 Shell 的命名交互式 Workspace（`ws 0`、`ws 1` 及动态 `ws 2+`，支持 `ws rename <id|name> <new>` 与按名切换/管理、在线弹性扩缩容 `ws grow` / `MM` 协同安全缩容 `ws shrink` 至最高 `64 MiB`，以及 HiveBase 全局 `Ctrl-]` + `0..7` / `l` 瞬时热键），并支持显式 `ws create --compute [name]` 拉起轻量并行计算 worker；全部交互式与计算工作区在 **4 核对称无绑定 SMP（`-smp 4`）** 上由受 `scx_rust_scheduler` 启发的注意力加权 `vtime` 调度器统一调度（前台权重 `>= 400`、后台交互默认 `100` + 短脉冲 `nvcsw` 平滑加权、计算默认 `50`、竞争自适应时间片、跨核工作窃取与 `hfence.gvma + hfence.vvma` TLB 一致性，支持 `ws attention <id|name> <high|normal|low|1..10000>` 在线调权），非 daemon 后台工作区自动冻结且零 CPU 调度；配合 **PLIC UART0 RX 硬件中断（IRQ 10，`ws irqs` 可观测）与全链路 Tickless HS/VS `wfi` 休眠**，4 核 QEMU 稳态空闲功耗实测仅 **~0.05% CPU**（`< 0.1%`），并配备每工作区 4 KiB 虚拟控制台环缓冲（`ws logs`）、切屏代际重绘与跨界 32B 受控邮箱通道（`ws send / recv / chan`）。
2. **四特权级硬件分层（M / HS / VS / VU）**：
   - **M 态（RustSBI）**：跨镜像源可复现固件引导、4 核 HSM 启动、时钟与系统复位；
   - **HS 态（`hivebase`）**：FDT 零堆硬件拓扑全量发现（`WS_OP_DEV_INFO(26)`）、每工作区严格 G 阶段外设窄映射与动态页映射（`WS_OP_GPA_TO_HPA(25)`）、共享只读包与服务缓存、4 核全对称无绑定注意力加权 `vtime` 工作窃取调度（`WS_OP_SET_WEIGHT(23)` / `WS_OP_SCHED_INFO(24)`）、PLIC UART0 RX 与 VirtIO 外设四级无轮询硬件中断路由（`WS_OP_IRQ_CONSUME(27)` / `WS_OP_IRQ_ACK(28)`）及低功耗 `wfi`/IPI 休眠、每工作区 ASCII 命名（`WS_OP_SET_NAME`/`WS_OP_GET_NAME`）、全局 `Ctrl-]` (`0x1D`) 前缀切屏/摘要热键、每工作区 4 KiB 虚拟控制台（`vcon`）、每工作区 16 KiB `dmesg` 环形日志缓冲（`klog`）与跨 Workspace 受控邮箱通道；
   - **VS 态（`sos-kernel`）**：保持“最小 CPU 驱动”定位（**26 个**机制系统调用，`MAX_PROCS = 32`），仅提供 Sv39 地址空间（2MiB 大页 + 4KiB 细粒度 W^X 页、按需弹性用户栈与永久 Guard Page、设备与包目录硬件隔离）、进程级注意力加权 `vtime` 调度与同步 IPC 权重继承（`SYSCALL_PROC_ATTENTION(24)`）、内核 4 KiB 环形流式管道（`SYSCALL_PIPE(25)` + `Error::BrokenPipe`，支撑并发多级原生管道零 16 KiB 截断与零临时文件）、用户态外设中断绑定与阻塞唤醒（`SYSCALL_IRQ(26)`）、防 ABA 轻量能力句柄 IPC、系统服务日志通道（`SYSCALL_KLOG(23)`）、全局 `Ctrl-C` 转发、零分配进程遥测（S3）、根账本服务（`PM=1`/`MM=2`）异常停机保护与 Death Watcher；
   - **VU 态（`sos-services` + `apps`）**：**全部 9 个系统服务与全部 52 个 `/bin` 系统工具（共 61 个二进制）100% 构建为 4 KiB W^X PIE ELF**（配备硬件 Guard Page、K2 弹性栈及 `ADR-T7` 按进程 `0x4400_0000..0x4FE0_0000` 4 KiB PIE 地址随机化，无硬件 TRNG 时显式标记 `DegradedNoEntropy`）。`service-pm`（PID 1）与统一 4 KiB 页帧 / 2 MiB 块分配器及显式物理内存承诺账本 `service-mm`（PID 2，`CMD_MM_COMMIT(12)` 零无担保 Overcommit）作为根账本持有者，由 `service-pm` 构建确定性 **服务监督树（Supervision Tree）** 统一监督并自愈重启常驻 `service-ipc-reg(3)`、`service-store(4)`、`service-blk(5)`、`service-vfs(6)`、`service-assembler(7)` 与常驻网络服务 `service-net(8)`（含 VirtIO MMIO 静默复位、4 KiB/2 MiB 与承诺账本零泄漏回收、代数递增防 ABA 句柄作废、新随机 PIE 基址重生、状态重握手与 `caps supervise-fault` 故障注入验证），可重入多会话 `/bin/shell`（`ADR-T6`，最多 4 并发会话、顶层 `exit` 自愈重拉，显式 `/bin/shutdown` 有序关机）、`/bin/lsdev`（`ADR-T9` FDT/PLIC 设备与驱动诊断）、`/bin/env`、`/bin/{ifconfig,ping,dns,curl,netstat}`、`/bin/top`、`/bin/dmesg`、`/bin/kill` 与按需 WASM 执行器 `service-exec` 全部运行在隔离用户态。
3. **LayerFS 式轻量存储、三层版本化环境变量（`ADR-T1`）、双区压缩 GC 与跨 VM / 跨 QEMU 增量 CAS 同步**。A、B 各自拥有持久 VirtIO Lore 卷（默认 32 MiB，支持按需动态扩容至任意容量并在重启后透明重平衡，已实机验证 32 MiB → 48 MiB 零丢数扩容；动态 `ws 2+` 拥有独立 24 MiB RAMDISK Lore 卷），复用 FastCDC/BLAKE3 CAS 对象，内置可达根集 Mark-and-Sweep CAS 垃圾回收与崩溃安全双区乒乓压缩（`lore gc` 及满区自动压缩）；将工作区基线环境变量作为受保护分支元数据 `/pkg/@env`（单调 `revision` CAS）纳入 Lore 分支树（`Workspace Base -> Shell Session Overlay -> 进程只读启动快照`，随 `snapshot`/`rollback`/冷重启一致演进）；并完整支持三模式模板初始化（W2）、父子 `fork()` 与零拷贝 CAS 文件移交（W3）、只读 `/trash` 回收站（W5）、路径级同步标记与 `SOSARC\0\x01` 离线归档（D2）、基于 32B 跨工作区信箱的双 VM 增量同步（`lore sync serve-ws / pull-ws`），以及基于常驻 `service-net`（`ETHERTYPE_LORE_SYNC = 0x88B6`）的 **跨 QEMU 实例 UDP 隧道实时增量 BLAKE3 CAS 同步**（`lore sync serve-net / pull-net`）与只读 `/shadow` 视图（D3）。[存储架构](docs/architecture/storage.md) · [LayerFS](https://github.com/Ephemeral-AI-Lab/layerfs)
4. **极简分层安全与 MVP 反过度密码学治理**：依靠硬件特权级隔离（`kernel_caps` + Sv39 设备/目录隔离）、代数绑定的防 ABA 能力句柄、声明式 `CAP` 模板（`minimal`/`readonly`/`standard` + `.cap`）与单次限时白名单受控 `SYSTEM` 配置凭证（无 `sudo`/`su` 提权，变更与自定义模板经 Lore `POLICY = 6` 冷重启持久化）；严格遵循 [`docs/decisions/`](docs/decisions/index.md) MVP 安全简化治理红线——内部组件之间拒绝全镜像自哈希重验、线性收据链（Witness/Receipt）或未经用户显式裁决的启动签名仪式。
5. **透明双轨执行、可重入多会话 Shell 与用户态零堆微网络协议栈**：`service-pm` 根据文件魔数透明派发 RISC-V 64 位 4KiB W^X PIE ELF（全部 52 个 `/bin` 工具，含可重入 `/bin/shell`、`/bin/shutdown`、`/bin/lsdev`、`/bin/env`、网络工具集 `/bin/{ifconfig,ping,dns,curl,netstat}`、`/bin/kill`、`/bin/top`、`/bin/edit`、`/bin/more`、`/bin/dmesg` 与 `df`/`which`/`free`/`uptime`/`uname`）与 `.wasm` 模块（`service-exec` 同时支持原生 `env` 与可选沙箱化 WASI Preview 1 `wasi_snapshot_preview1` 适配层）；常驻受监督 `service-net` 在用户态运行零堆微协议栈（Ethernet II / ARP / IPv4 / ICMP / UDP-DNS / 单流 TCP + HTTP/1.x，严格分离 40B IPC 控制面与 2 MiB 共享块数据面），支持 `virtio` 与内置 `VirtualPeer` 的 `simulated` 双渠道热切换及跨机 L2 增量 CAS 同步。

## 快速开始

### 环境依赖

- Rust `stable` 工具链。构建系统镜像和预装应用需要 `rustup target add riscv64gc-unknown-none-elf wasm32v1-none`。
- `qemu-system-riscv64`（需支持 RISC-V H 扩展与 `virt` 平台）
- Python 3（用于自动化测试脚本向串口按节奏注入命令）

### 编译与启动

进入 `crates/boot` 目录运行构建与启动脚本：

```bash
cd crates/boot

# 编译全部 RISC-V 组件并在当前终端启动交互式 ScriptOS Shell
./run.sh

# 构建系统组件，首次创建 A、B 的 FAT32 与 Lore 镜像，保留已有磁盘
./run.sh build

# 用临时磁盘执行 4 核（-smp 4）QEMU 双冷启动全功能端到端验收（含 32 MiB -> 48 MiB 扩容与 F5 服务监督树恢复）
./run.sh test

# 启动两台独立 4 核 QEMU 实例（UDP 18013 <-> 18014）实测跨机 L2 Lore 增量 CAS 同步与合并
./test-udp-sync.sh
```

可选的 Workspace 初始化脚本位于宿主目录。将 A 的脚本保存为 `0.sos`，B 的保存为 `1.sos`，再用 `SOS_WORKSPACE_INIT_DIR=/path/to/templates ./run.sh` 启动。两个文件均可省略。脚本在对应 Shell 的首次前台提示符前运行，可用 `export`、`cd` 和普通命令配置会话。

进入 Shell（彩色工作区提示符 `[ws0] / > ` 或自定义名 `[dev] /data > `，非零退出码自动显示红色 `[N] > `）后可执行 `help`、`ps [ipc|stats|maps]`、`dmesg [-c]`、`df`、`which`、`free [-c]`、`uptime`、`uname [-a|-s|-r|-m]`、`lsdev [-v]`、`kill <pid|%job>`、`jobs`、`fg [%job]`、`more [path]`（交互分页器，管道自动透传）、`edit <path>`（80×24 备用屏幕全屏编辑器，`Ctrl-S`/`Ctrl-Q`）或任意命令的 `--help` 查看 80 列分组帮助；启动时仅输出简洁 2 行欢迎横幅并将底座/内核/服务日志静默收拢至 16 KiB `dmesg` 环形缓冲；支持 `ws create [name]` / `ws rename <id|name> <new>` / `ws blueprint [status|stage|clear]`（`ADR-T8` 声明式下次启动蓝图） / 在线 `ws grow` 与 `ws shrink` 及 HiveBase 全局 `Ctrl-]` + `0..7`/`l` 热键即时切换/列出工作区、原生七根命名空间（`/bin`、`/app`、`/deps`、`/data`、`/safe`、`/tmp`、`/mnt`，`ADR-T2`）、标准静默成功与可读错误输出、80 列彩色多列 `ls [-l|-1]`（管道/重定向自动降级为无转义纯文本）、`cd`（无参至 `/data`）与 `cd -`（`OLDPWD` 往返）、`$?`/`$VAR` 展开、单/双引号参数、最多 4 级并发内核流式管道（任意字节量零截断，内建/WASM/脚本自动回落 16 KiB 捕获缓冲）、尾部 `&` 后台作业与 `jobs`/`fg`/`kill` 生命周期管理、`>`/`>>` 重定向、`;`/`&&`/`||` 链式执行、`Ctrl-C` 前台中断（不误杀后台 `&` 作业）、`Ctrl-A/E/U/K/W/L` 行编辑、智能命令/子命令/`/pkg`/路径 Tab 补全、`history [-w|-c]` 内建（持久化于 FAT32 `/mnt/disk/.history` 跨冷重启保留，零 Lore `/data` 脏页污染）、`top`（`top -b`/`-n`/`-d`）实时监视台，以及 `pkg action`（`ADR-T3` `/bin` ActionView 无包装进程类型化服务 RPC）与 `call blk size 0` / `alias` / `unalias` 类型化服务调用。

### 运行宿主端单元测试

```bash
CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" cargo test -p shared -p hivebase -p lore-store -p mem -p net -p virtio-blk -p apps -p sos-app
CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" cargo test -p sos-services --features pkgimg --lib --bin pkgimg
CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" cargo test -p fs --features fatimg
```

## 仓库目录结构

```text
ScriptOS/
├── Cargo.toml                 # Cargo Workspace 定义
├── README.md                  # 项目概览与快速上手
├── crates/                    # 内核、虚拟化底座、系统服务、基础库与应用源码
│   ├── README.md              # 各 crate 职责、特权级与测试边界说明
│   ├── boot/                  # HS 态引导入口与 QEMU 启动/测试脚本 run.sh、test-udp-sync.sh
│   ├── sos-app/               # PIE ELF 与 WASM 同源应用 SDK（含内核流式管道与标准流封装）
│   ├── hivebase/              # HS 态虚拟化资源底座（G 阶段隔离、4 核对称注意力 SMP、PLIC UART IRQ 10、跨 Workspace 通道）
│   ├── sos-kernel/            # VS 态极简微内核（26 个系统调用、32 槽注意力调度、流式环形管道、外设中断绑定、4KiB W^X 分页、防 ABA 句柄 IPC）
│   ├── shared/                # 内核与用户态共享的系统调用与消息 ABI 契约
│   ├── sos-services/          # VU 态全部 9 个 4KiB W^X PIE 系统服务（含统一页帧 MM 与 PM 服务监督树）及运行时组件
│   ├── apps/                  # VU 态全部 52 个 4KiB W^X PIE 系统命令（含可重入 shell、shutdown、lsdev、env、ifconfig/ping/dns/curl/netstat、kill、top 等）
│   ├── lore-store/            # 内容寻址存储引擎（FastCDC + BLAKE3 + Mark-and-Sweep GC 双区压缩 + 按需扩容 + WorkspaceOverlay）
│   ├── fs/                    # 用户态 VFS 抽象、ramfs、FAT32 适配与宿主镜像工具 fatimg
│   ├── mem/                   # 无标准库分级页堆分配器（带独立页描述符与提交位图）
│   ├── net/                   # 指标驱动的网络渠道抽象、virtio-net、模拟渠道 VirtualPeer 与零堆微协议栈（ARP/IPv4/ICMP/DNS/TCP-HTTP）
│   └── virtio-blk/            # 零静态状态的 virtio-blk MMIO 块驱动
└── docs/                      # 架构设计、权威决策集、路线图与远期研究笔记
    ├── index.md               # 文档导航与工程准则
    ├── decisions/             # 提炼恢复的权威架构决策集（ADR：MVP 安全治理红线、基础决策与目标演进 ADR）
    ├── roadmap.md             # 渐进式演进路线图（Gall 定律）
    ├── architecture/          # 分主题权威架构文档（描述已落地运行事实）
    └── research/              # 远期实验线研究笔记（Phase 3，未进入主线）
```

## 文档阅读入口

- [文档导航与工程准则](docs/index.md)
- [权威架构决策集（ADR）](docs/decisions/index.md)
- [整体分层与 Workspace 架构](docs/architecture/overview.md)
- [存储架构：CAS 对象库与 LayerFS 式 WorkspaceOverlay](docs/architecture/storage.md)
- [安全模型、能力句柄 IPC 与声明式包装配](docs/architecture/security-and-ipc.md)
- [双轨执行模型、4KiB W^X 分页与指标网络渠道](docs/architecture/execution-and-networking.md)
- [驱动接口契约与通道治理](docs/architecture/driver-interface.md)
- [演进路线图](docs/roadmap.md)
- [研究笔记：Linux Workspace 与 OCI 只读构件稀疏加载](docs/research/linux-workspace-oci.md)
