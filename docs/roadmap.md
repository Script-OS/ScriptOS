# ScriptOS 演进路线图（ROADMAP）

ScriptOS 遵循 **Gall 定律（Gall's Law）**——一切有生命力的复杂系统都必须由一个始终可快速编译、可交互运行、可端到端验证的精简系统原位演进而来。

本路线图以当前已验收的精简核心为基线，将系统与用户空间演进划分为**近期主线（Phase 1，已完成）**、**中期生态与底座加固（Phase 2 + Foundation 1..5，已完成）**与**远期独立实验线（Phase 3）**三个层级，同时明确列出永久拒绝回流的反模式。

---

## 0. 当前已验收基线（Verified Baseline）

以下能力经 **421 项**宿主单测（0 失败，0 警告）与 **4 核（`-smp 4`）** RISC-V H 扩展 QEMU 双冷启动全量验收（`crates/boot/run.sh test`）及双 4 核 QEMU 跨实例 UDP 增量同步实测（`crates/boot/test-udp-sync.sh`）验证（权威架构决策详见 [`docs/decisions/`](decisions/index.md)）：

- **硬件分层、4 核对称无绑定注意力 SMP、在线交互扩缩容与 PLIC 硬件中断 Tickless 低功耗（M / HS / VS / VU）**：`hivebase`（HS）管理 512 MiB DTB 物理内存、`hgatp` G 阶段隔离、4 MiB 纯净引导模板（`0x8200_0000..0x8240_0000`）、只读共享包与服务缓存、多 Workspace 生命周期、命名、在线扩缩容与注意力权重（`create [--compute] [name] / rename / attention / list / status / logs / irqs / grow / shrink / quota / switch / freeze / thaw / daemon / destroy`，以及 `WS_OP_SET_NAME(21)` / `WS_OP_GET_NAME(22)` / `WS_OP_SET_WEIGHT(23)` / `WS_OP_SCHED_INFO(24)` / `WS_OP_GPA_TO_HPA(25)`，其中交互工作区支持在线 `ws grow` 至最高 `64 MiB` 及 `service-mm` 协同安全 `ws shrink`）、全局 `Ctrl-]` (`0x1D`) 前缀热键、每工作区 16 KiB `dmesg` 环形日志缓冲（`WS_OP_KLOG_WRITE(19)` / `WS_OP_KLOG_DUMP(20)`）与只读前台代次 `WS_OP_FG_EPOCH`；全部 4 个在线 hart（Hart 0..3，各配 64 KiB 副核栈）在统一 `run_hart_scheduler` 主循环下对称无绑定认领任意就绪的交互式或计算工作区；启用 **PLIC UART0 RX 硬件中断（IRQ 10）与全链路 Tickless HS/VS `wfi` 休眠**，切换前台自动冻结非 daemon 后台工作区（跨全部 4 核严格 0 CPU 时间片、0 宿主定时器中断），**4 核 QEMU 全机稳态空闲功耗实测仅 ~0.05% CPU（`< 0.1%`）**。
- **极简微内核、Process/Thread 解耦注意力调度、GPA `Futex`、内核流式环形管道、用户态外设中断与根账本隔离（`ADR-T10`）**：`sos-kernel`（VS）聚焦最小 CPU 驱动职责（**28 个**正交系统调用，仅依赖 `shared`），将 `MAX_PROCS = 32` 进程资源容器与 `MAX_THREADS = 64`（每进程上限 `MAX_THREADS_PER_PROC = 16`）1:1 线程执行流彻底解耦（每线程独立 `TrapFrame`、`tp` TLS、`IsaTag` 与 `SchedState`，共享 16 KiB Run-to-Completion 内核陷入栈），支持 512 槽 IPC 消息池、192 槽 L0 页表池、**8 槽 × 4 KiB 内核流式环形管道**（`SYSCALL_PIPE(25)` + `Error::BrokenPipe(11)`，支撑并发 2..=4 级原生 PIE 管道零 16 KiB 截断与零临时文件）、**四级无轮询用户态外设中断绑定/唤醒**（`SYSCALL_IRQ(26)`，配合 `hivebase::fdt` 拓扑发现与 `PLIC -> HVIP.VSEIP` 遮罩投递）以及 **`SYSCALL_THREAD(27)` + GPA 索引 `SYSCALL_FUTEX(28)`**（`WAIT / WAKE / REQUEUE` + Tickless `sleep_until`）；内置**线程级注意力加权 `vtime` 调度器**（`SYSCALL_PROC_ATTENTION(24)`：前台 `400`、常态/服务 `100`、后台作业 `50`）与**同步 IPC 权重继承**；引导期仅直接启动 2 个根账本服务（`PM=1` / `MM=2`，来自预重定位 4 KiB W^X `boot-services.bin`；`0 = idle` 为单页 4 KiB `RX` `@ 0x8520_0000`），任一根账本服务意外终止时立即输出 `[sos-kernel] FATAL: root service pid <1|2> terminated unexpectedly — halting workspace` 并停机隔离；移除全部用户地址空间默认的 `U=1` MMIO、RAMDISK、包目录（`0x8960_0000`）与服务包（`0x89A0_0000`）暴露（QEMU UART `0x1000_0000` 永不以 `U=1` 或 G 阶段暴露至任何客户机进程）；支持 2MiB 大页与 4KiB Sv39 L0 细粒度 W^X 分页及 K2 按需弹性用户栈（`0x402F_0000..0x4030_0000` + 永久硬件 Guard Page `0x402E_F000`）。
- **全系统 65/65 4 KiB W^X PIE、按进程 PIE ASLR（`ADR-T7`）、显式内存承诺 `service-mm` 与 `service-pm` 服务监督树**：**全部 9/9 个系统服务**（`service-pm(1)`、`service-mm(2)`、`service-ipc-reg(3)`、`service-store(4)`、`service-blk(5)`、`service-vfs(6)`、`service-assembler(7)`、常驻 `service-net(8)` 与按需 `service-exec`）与**全部 56/56 个 `/bin` 系统命令**（可重入 `/bin/shell` 及 55 个 CLI 工具，含 `/bin/fastfetch`、多线程 `grep`/`blake3sum`/`sort`/`du`/`lz4`/`stress`、`/bin/shutdown`、`/bin/lsdev`、`/bin/env`、`/bin/{ifconfig,ping,dns,curl,netstat}` 与 `/bin/kill`）100% 迁移为 4 KiB W^X PIE ELF（0 个 2 MiB `RWX` 平铺服务或 `/bin` 命令残留），运行期进程在 `0x4400_0000..0x4FE0_0000`（`48,513` 个 4 KiB 槽位）按进程随机化装载基址（无硬件 TRNG 时显式标记 `DegradedNoEntropy`，`ps maps` 实时可查）。`service-mm(2)` 升级为跨 `0x8520_0000..0x8900_0000` 的统一 4 KiB 页帧、2 MiB 块与 **显式物理内存承诺账本（`CMD_MM_COMMIT = 12`）**（默认 `32 MiB` 配额管理 `15 × 2 MiB = 7,680 × 4 KiB` 页，在线扩容 `64 MiB` 时无损扩展至 `31 × 2 MiB = 15,872 × 4 KiB` 页，准入期预承诺 14 页弹性栈配额并在缺页时以 `ALLOC_PAGE_CONSUME_COMMIT` 扣减，拒绝一切无担保匿名可写 Overcommit，`free -c` 与 `caps check-commit` 实时验证，`CMD_MM_SHRINK(11)` 校验空闲帧与承诺总额协同安全缩容）。`service-pm(1)` 对常驻服务 `PID 3..=8` 实施确定性**服务监督树（Supervision Tree）**自愈（VirtIO MMIO `REG_STATUS = 0` + `REG_INTERRUPT_ACK` + `REG_QUEUE_PFN = 0` 静默复位、`MM::CMD_RECLAIM` 零泄漏回收、原 PID 槽代数递增并重新随机化 PIE 基址重生使旧句柄自动返回 `Error::InvalidPid`、私有设备/目录映射恢复以及 `ipc-reg`/`store`/`vfs` 状态重握手，支持封存 `caps supervise-fault <reg|store|blk|vfs|asm|net>` 在线故障注入自检）。
- **代际 `EndpointHandle`、三态 IPC、受控零拷贝 `BlockLease`（`ADR-T4`）与正交四元组 `Principal` / 作用域化 `GrantTable`（`ADR-T5`）**：内核每进程 16 槽代数绑定能力句柄（`MINT / SEND / GRANT / DROP`），由 `service-ipc-reg` 按服务标签委托 `HANDLE_RIGHT_SEND` 代际 `EndpointHandle`（受监督服务重生后旧句柄立即 `InvalidPid` 并透明重绑），并在 8B `OpcodeSpec` 内零膨胀表达 `Invoke` / `Send` / `Stream` 三态契约与驱动契约（`blk v1.0` / `net v1.0`，`ps ipc` 实时呈现 `[invk]`/`[send]`/`[strm]`）。数据面全面落地零物理地址 `BlockLease`（`gpa == 0` + `MM::CMD_LEASE_BIND(13)` + `CMD_MAP` 全 5 服务强制调用方归属校验，外部 HPA 伪造即刻 `CapDenied`）。`service-pm` 以正交四元组 `Principal(uid, ws, pkg, pid)` 与 96 槽定长 `GrantTable`（`Any` / 20B `PathPrefix` / 4B `ServiceTag`、`deadline`、`max_depth 0..=4` 单调收窄与子进程 `depth - 1` 递减继承）协同 `service-vfs`（22B 无损路径样本 PEP）、`service-net`、`service-store` 执法；`GrantTable` 与 `SystemPolicy` 彻底脱离 `/data` 快照树回滚（`caps grants`、`caps grant-path/revoke-path`、`caps grant-svc/revoke-svc` 与 `caps check-grant` 实机验证，运行期零密码学仪式、零内核膨胀）。
- **原生七根命名空间（`ADR-T2`）、五对象解耦 VFS + 受控运行时动态挂载、在线可写 `Lore CAS` 动态包体系、`ADR-T1` 三层版本化环境变量、双区压缩 GC 与每 VM 下次启动蓝图（`ADR-T8`）**：各 Workspace 拥有完全本地自治的控制面（`pm=1..net=8`）与独立 Lore 对象库，支持 `RootHeader` v2 双区乒乓压缩 GC（`lore gc`）、满区自动压缩、离线/在线动态卷扩容、`RecordKind::Blueprint = 7`（`ws blueprint status|stage|clear`，下次启动/重启原子晋升并清空）以及 **`RecordKind::DynPackages = 8` 在线可写动态包表**（`UnifiedCatalog` 融合静态槽 `0..15` 与动态槽 `16..31`，支持 `pkg install` / `pkg uninstall` 在线安装 ELF/WASM 载荷至 `Lore CAS`、GC 根保护、跨动静态契约依赖、`ActionView` 绑定、七根空间隔离与冷重启恢复）；工作区持久环境变量以受保护元数据 `/pkg/@env`（单调 `revision` CAS）随 Lore 分支树原子快照/回滚/冷重启恢复。`service-vfs` 基于五对象解耦 VFS（`SuperBlock` / `MountNamespace` / `Inode` / `OpenFile` / `FdTable`）与独立 `512 KiB` Store DMA 数据面，收敛为正交的七类原生根视图 `/bin`、`/app`、`/deps`、`/data`、`/safe`、`/tmp`、`/mnt` 及只读 `/pkg`、`/trash`、`/shadow`，并支持**受控运行时动态 `mount` / `umount`**（`/mnt/<name>` 有界 `ramfs` 或 `SubtreeFs` 目录绑定挂载、`/mnt/disk` 在线 `ro`/`rw` 重挂与卸载、`FdTable::has_open_under` 活跃 FD 占用保护、敏感源防环/防越权硬拦截及 `/bin/df` 实时呈现）；`lore sync` 同时支持离线增量包、跨 VM 32B 邮箱实时增量同步以及跨 QEMU 实例 UDP L2 实时增量 BLAKE3 CAS 同步。
- **`ActionView` 无包装进程类型化 RPC（`ADR-T3`）、可重入多会话 Shell 与多工作区协同优雅 `poweroff`（`ADR-T6`）、FDT/PLIC 设备治理（`ADR-T9`）、1:1 线程 + 双轨零堆无栈协程（`ADR-T10`）、有状态流式 WASI 与用户态零堆微网络栈**：`service-assembler` 与 `service-ipc-reg` 以强类型分离 `DepAlias`、`InterfaceId`、`OperationId`、`ActionName`（`1..=16` 字节，严禁遮蔽封存 `/bin`），通过 `pkg action` 在 `/bin` 动态投影包入口或 `ActionTarget::TypedRpc`（由 Shell 在进程内原地调用并支持管道/重定向，0 包装 ELF 进程派生）；`/bin/shell`（每工作区最多 4 个并发会话）支持嵌套交互、`shell -c`、`shell <script>`、顶层退出自愈重拉，以及一等内建 `poweroff` / 封存 `/bin/shutdown [-P]` / 全局 `Ctrl-] P` 触发的**全机多 Workspace 协同优雅下电**（自动解冻唤醒后台交互工作区刷写脏 `.history`、同步卸载 VFS、向 VirtIO-blk 发送 `VIRTIO_BLK_T_FLUSH` 并静默复位 VirtIO-blk/net DMA 后汇合 `SBI SRST`）；`ADR-T9` 提供 FDT 拓扑全量发现、四级 PLIC 中断投递与 `/bin/lsdev`；常驻 `service-net` 提供用户态零堆微协议栈与 `ifconfig`/`ping`/`dns`/`curl`/`netstat`，配合基于 `ADR-T10` 1:1 线程池与 `Futex` 的多线程 Linux 常用工具集 `grep`/`blake3sum`/`sort`/`du`/`lz4`/`stress`与 `/bin/fastfetch`（共 **56/56** 4KiB W^X PIE `/bin` 系统命令），`service-exec` 同时支持原生 `env.*` 与直连 `service-vfs` 有状态 `OpenFile` FD 的流式 `wasi_snapshot_preview1`（17 项导入，解除 4 KiB 缓冲上限，支持 `40 KiB+` 随机 `seek/tell/stat` 与异常确定性回收）。

---

## 1. Phase 1：用户空间原生化与持久化闭环（已完成 ✅）

**阶段目标**：补齐用户空间与底层架构之间的代差，使 ScriptOS 从“35 个固定平铺命令的命令行原型”演进为真正围绕**指令注册、双轨应用、声明式包装配与持久快照**运转的原生用户态系统。

截至 2026-12-10，Phase 1 全部闭环（24 项 OpenSpec 变更归档，全部 `/bin` 系统命令完成 4 KiB W^X PIE 迁移，固件源码跨镜像源可复现性锁定规范摘要 `0b0feec4d8b2f07ad69086d1e6bea72269deebe3eb489c34828be7650bd8a1b9`）。[固件构建与校验](../crates/boot/build-fw.sh)

### 1.1 动态执行与「一切皆指令」Shell（A1 + A3，已完成 ✅）
- ELF/WASM 动态命令发现、`#!sos` / `.sos` 四层嵌套脚本、`call` / `alias` 直调类型化服务指令及 `SOS_WORKSPACE_INIT_DIR` 工作区初始化脚本。

### 1.2 双轨统一应用 SDK（A2，已完成 ✅）
- `sos-app` 同源构建 RISC-V 64 位 4 KiB W^X PIE ELF 与 WASM，统一暴露参数、环境变量、标准流、VFS 文件与同步标记 API、单调时钟、让出与 32B 跨 Workspace 邮箱接口；全部 `/bin` 工具（含分离数据面的 `/bin/shell`）100% 迁出 2 MiB 平铺块。

### 1.3 Cordis 声明式应用包与包级三空间隔离（P1 + P3 + P5，已完成 ✅）
- 共享只读包目录内容寻址去重、`pkg list / apply` 原子切换及 `/pkg` 启动应用的 `/data`、时限 `/safe/<pkg>`、实例引用计数 `/tmp/<pkg>` 三空间隔离。

### 1.4 共享 CAS 跨重启持久化（D1，已完成 ✅）
- 独立 VirtIO-blk Lore 扇区追加日志、活动分支与已提交文件树跨冷重启精确恢复及包选择持久化。

---

## 2. Phase 2 & Foundation 1..5：Workspace 完整生态、底座加固与跨机协同（已完成 ✅）

**阶段目标**：完善 Workspace 的生命周期体验、多版本软件治理、跨 VM / 跨机增量同步、外部兼容边界以及全系统 4 KiB W^X 服务监督树与 Tickless 硬件中断底座。

### 2.0 硬件信任根与最小设备隔离底座（已完成 ✅）
- 独立每 VM Lore 持久卷裁决；微内核 `kernel_caps` 根能力位掩码与零默认 `U=1` MMIO / RAMDISK / 包目录暴露（UART `0x1000_0000` 永久硬件隔离）。

### 2.1 Workspace 生命周期增强（W2 + W3 + W4 + W5，已完成 ✅）
- W2 三模式模板初始化（`full-copy` / `shared-base` / `seed-copy`）、W3 父子 `fork()` 与零拷贝 `PutRef` `handoff`、W4 非 Daemon 后台自动冻结（跨全核严格 0 CPU 切片、0 定时器中断）及 W5 崩溃安全只读 `/trash` 回收站。

### 2.2 多版本构件、环境模板与权限集治理（P2 + P4 + S2，已完成 ✅）
- P2 多版本 Realm（`@1..=@15`）并存与 `pkg export`、P4 硬件级包目录 `U=0` 隔离 + 官方源优先 + 租户防枚举，以及 S2 声明式 `.cap` 模板 + 单次短时限白名单 `SystemTicket` + Lore `RecordKind::Policy = 6` 冷重启策略持久化。

### 2.3 跨 VM / 跨机增量同步与存储标记 API（D2 + D3，已完成 ✅）
- D2 应用级路径同步标记（`Sync` / `LocalOnly`，持久化于 `SYNC_MARKER = 5`）与 `SOSARC\0\x01` 便携离线归档；D3 带宽自适应增量同步协议（`SOSDLT\0\x01`）、只读 `/shadow` 视图、`.lww` 合并与跨 VM 32B 邮箱实时增量同步（`lore sync serve-ws / pull-ws`）。

### 2.4 运行时打磨、终端人机工效、全屏应用与可选 WASI（K2 + K4 + S3 + A5 + A4 + UX 1..3，已完成 ✅）
- K2 按需弹性用户栈（`8 KiB -> 64 KiB` + Guard Page `0x402E_F000`）、K4 静态 `DriverContract` 与 `Stable/Experimental/Deprecated` 通道治理、S3 零分配进程遥测（`ps stats`）、A5 纯 `no_std` 80×24 脏格差分帧缓冲与 `/bin/top`、A4 可选沙盒化 `wasi_snapshot_preview1` 适配层，以及 UX-1..3 静默启动横幅、16 KiB `dmesg` 环、彩色多列 `ls`、日常系统工具集（`df`/`which`/`free`/`uptime`/`uname`）、持久 `/mnt/disk/.history`、Workspace ASCII 命名、全局 `Ctrl-]` 热键、`/bin/more` 分页器与 `/bin/edit` 全屏编辑器。

### 2.5 Foundation 1..5 架构底座全面硬化与跨 QEMU UDP 同步（已完成 ✅）
- **Foundation 1（4 核对称无绑定注意力 `vtime` SMP，已完成 ✅）**：4 核（`-smp 4`）统一无绑定 `run_hart_scheduler`、受 `scx_rust_scheduler` 启发的注意力加权 `vtime` 调度与工作窃取、`ws attention` 在线调权及跨核 `hfence.gvma + hfence.vvma` 一致性。
- **Foundation 2（Lore Mark-and-Sweep CAS GC、双区乒乓压缩与按需卷扩容，已完成 ✅）**：`RootHeader` v2 双区崩溃安全压缩（`lore gc` + 满区自动压缩）及 `virtio-blk` / `service-store` 动态容量感知与无损扩容重平衡（实机验证 `32 MiB -> 48 MiB` 零丢数扩容）。
- **Foundation 3（`MAX_PROCS = 32`、进程级注意力调度、同步 IPC 权重继承、内核流式环形管道与后台作业控制，已完成 ✅）**：新增 `SYSCALL_PROC_ATTENTION(24)` 与 `SYSCALL_PIPE(25)`（8 槽 × 4 KiB 内核环形缓冲 + `Error::BrokenPipe`），实现真正并发 2..=4 级原生 PIE 流式管道（48,640 B 四级流式管道零截断、零 `/tmp/.pipe`）、Shell 尾部 `&` 后台作业（私有 4 KiB `stdin` 页、`WEIGHT_PROC_BG = 50`）、`jobs` / `fg`（提升至 `WEIGHT_PROC_FG = 400`）与第 45 个 PIE **`/bin/kill`**。
- **Foundation 4（PLIC UART0 RX 硬件中断 IRQ 10 与全链路 Tickless 低功耗休眠，已完成 ✅）**：`hivebase::plic` 启用 QEMU `virt` PLIC context 1（S-mode）上的 16550A UART0 RX 中断（IRQ 10）并在 `trap.rs` 中排空串口、唤醒阻塞于 `SYSCALL_GETCHAR` 的前台进程与 Guest，消除 Shell 空闲定时轮询（`ws irqs` 可实时观测硬件中断计数）；**4 核 QEMU 稳态空闲宿主 CPU 实测降至 ~0.05%（`< 0.1%`）**。
- **Foundation 5（全系统 9 服务 4 KiB W^X PIE 化、统一 4 KiB 页帧 `service-mm` + 在线交互 `ws grow/shrink`、服务监督树与常驻 `service-net` 跨 QEMU UDP 增量同步，已完成 ✅）**：
  - 将全部 9 个系统服务迁移为 4 KiB W^X PIE ELF（`PM=1`/`MM=2` 打包于预重定位 `boot-services.bin`，HS 交互模板缩减至 `4 MiB`；其余 7 个服务打包于只读 `system-services.bin` `@ 0x89A0_0000`），连同 `/bin` 扩展工具集实现全系统 **65/65 个 PIE 二进制**编译期段级与 4 KiB 页级严格 W^X 校验；
  - 将 `service-mm(2)` 升级为跨 `15..31` 个 2 MiB 物理帧的统一 4 KiB 页帧与 2 MiB 区块分配器（零永久 Slab 碎片），打通交互工作区 `ws 0..7` 在线 `ws grow`（最高 `64 MiB`）与 `MM::CMD_MM_SHRINK(11)` 协同安全 `ws shrink`；
  - 建立 `PM(1)` 根账本守护与 `PID 3..=8` 确定性**服务监督树**（根服务 `PID 1|2` 异常即刻 `FATAL` 停机遏制；受监督服务 `ipc-reg(3)`、`store(4)`、`blk(5)`、`vfs(6)`、`assembler(7)`、`net(8)` 崩溃后自动静默复位 VirtIO MMIO、零泄漏回收页/块、原 PID 槽递增代数重生作废旧句柄并重握手恢复业务，`caps supervise-fault` 6/6 服务实机故障恢复零泄漏通过）；
  - 将 `service-net` 升级为 `NET_PID = 8` 常驻受监督服务（`SHELL_PID = 9`），实现基于 `ETHERTYPE_LORE_SYNC = 0x88B6` 与 `chan_frame` 三阶段握手的跨 QEMU 实例 UDP L2 Lore 增量 CAS 同步（`lore sync serve-net / pull-net`），由 `crates/boot/test-udp-sync.sh` 双 4 核 QEMU（UDP `18013 <-> 18014`）三轮增量同步与合并实测通过。

---

## 3. Phase 3：长期独立实验线（远期愿景，不阻塞主线）

以下方向具有较高探索不确定性或强硬件依赖，按需作为独立模块孵化，仅在触发条件成熟时接入主线：

- **E1 去中心化自组网（N3）**：基于 WireGuard/TUN 的跨异构链路自动中继与无服务器拓扑发现、无互联网设备的物理 PIN 双向认证就近入网、网关能力播报以及同账号多设备“注意力机制”路由。
- **E2 异构算力调度与统一内存（N4 + K3）**：
  - **E2 第一步（Multics-like 分级可丢弃内存与不可变 CAS/OCI 页缓存按需无损回收，已完成 ✅）**：`service-mm`（`crates/sos-services/src/mm_tier.rs`）将 4 KiB 物理页划分为 **Pinned（不可丢弃承诺页）** 与 **Discardable（可随时无损丢弃的只读内容寻址缓存页，不占用进程匿名可写承诺配额）** 两级，采用自底向上 Pinned / 自顶向下纯可丢弃帧双向物理隔离、Second-Chance Clock 按需页面驱逐、2 MiB 大块分配压力下纯可丢弃帧自动整帧聚拢回收，以及交互式工作区 `ws shrink` 尾部纯可丢弃扩展帧自动无损驱逐；`service-vfs` 对 `Lore CAS` 检出与 `oci-erofs` 稀疏簇读取透明接入 256 槽域分离 BLAKE3 可丢弃页缓存（驱逐后零损按需回源 `service-store`，`lore gc` 后自动自清理），`/bin/free`（`-c` / `-t` / `-d|--drop-caches`，顶层会话零信任门控）提供完整分级遥测与受控缓存释放。
  - **后续远期子项**：面向 CPU / GPU / DPU 的算子能力队列与负载权重调度，以及跨机高速互联下的网络内存分层模型。
- **E3 异构 Guest 与高阶安全实验（W6 + S4）**：
  - **E3 第一步（多层 OCI Tar 无拷贝虚拟拼接、LZ4 + EROFS v1 前置头与 Lore CAS 稀疏检出引擎，已完成 ✅）**：落地纯 `#![no_std] + alloc` 零外部压缩库依赖的 `crates/oci-erofs`（内置 LZ4 块编解码、流式 USTAR/PAX/GNU Tar 配额解析、符合 OCI Image Spec v1.1 的 `.wh.<name>` / `.wh..wh..opq` 多层白障与 `usrmerge` 拼接、合成期无侵入虚拟文件注入、Distroless `/bin/sh` 自动兜底、EROFS v1 `0xE0F5_E1E2` 前置头 + `SOSOCI\0\x01` `.ocim` 清单生成及按需单簇稀疏读取 `ErofsReader`），打通 `lore-store` GC/归档/增量同步 `KIND_CHUNK` 簇级去重可达性与 `/bin/lore oci <pack-tar|ingest|inspect|cat>`（详见 [Linux Workspace 与 OCI 只读构件稀疏加载](research/linux-workspace-oci.md) 及 [`crates/oci-erofs/README.md`](../crates/oci-erofs/README.md)）。
  - **E3-S4 原生检疫沙盒 Workspace 与动态包原子准入闭环（已完成 ✅）**：保持 `sos-kernel` 26 系统调用零改动，在 `hivebase` 落地硬件 `hgatp` 隔离、零物理 MMIO（无 VirtIO-blk / VirtIO-net / 物理 UART）、一次性 32 MiB Guest RAM + 32 MiB 私有 RAMDISK 的原生检疫沙盒 `WS_CREATE_QUARANTINE(2)`，实施 Hypervisor 逃逸围栏（拦截跨工作区枚举、生命周期篡改与宿主 FDT 探测并统计超权计数）与父子专属通道围栏；结合 128-bit BLAKE3 会话密钥通道防伪 MAC、不启动 `/bin/shell` 的受限单次试跑监督器（`!CAP_SAFE_ACCESS`、零 `/safe` 租约、零 `/mnt` 授权、7 根 `ADR-T2` 命名空间围栏与毫秒级看门狗强杀）、未验证 `[dyn,quarantine]` 包在 `UnifiedCatalog` 全路径硬阻断激活（`pkg apply` / `ws blueprint stage` / 冷启动恢复）、`pkg install [-q|--quarantine]` 与 `pkg verify` S3 法医审计报告及零违例原子晋升 `[dyn,verified]`，试跑结束无条件 `WS_OP_DESTROY` 100% 回收 64 MiB HPA。
  - **后续远期子项**：在虚拟机级 Workspace 中直接引导 Linux 等非 SoS 内核并按工作区装配图挂载 `.ocim` 只读根层，以及分布式平行投票安全层。

---

## 4. 明确拒绝回流的反模式（Permanent Non-Goals）

无论演进到哪个阶段，以下复杂度一律禁止引入核心路径：

1. **禁止内部服务间零信任密码学仪式**：不在进程创建、页映射或常规 IPC 路径上重算全镜像自哈希，不构造线性见证人/收据（Witness/Receipt）链。
2. **禁止在内核与服务中内嵌测试剧本**：不引入 `VERIFY` 模式分支或进程槽占位傀儡进程，所有验收由宿主单测与外部 QEMU 自动化脚本驱动。
3. **禁止破坏微内核最小化定位**：文件系统、包管理、ELF/WASM 解析、服务监督策略、网络协议与兼容层一律留在用户态服务中演进，`sos-kernel` 始终保持最小 CPU 驱动规模。

---

## 5. 演进验收门禁

任意子阶段合入前必须同时满足：
1. **宿主全量单测全绿**（当前 **421 项**，0 失败，0 编译警告）；
2. **4 核（`-smp 4`）QEMU 双冷启动端到端验收通过**（`cd crates/boot && ./run.sh test`，退出码 `0`，日志零 `PANIC`）及**双 4 核 QEMU 跨机 UDP 同步实测通过**（`./test-udp-sync.sh`，退出码 `0`，日志零 `PANIC`）；
3. **4 核 QEMU 稳态空闲宿主 CPU `< 1%`**（当前实测 `~0.05%`）；
4. **架构文档与本路线图状态同步更新**，确保文档永远描述真实可运行的系统。
