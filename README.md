# ScriptOS (SOS)

[![Rust no_std](https://img.shields.io/badge/Rust-no__std-orange?logo=rust)](Cargo.toml)
[![Target](https://img.shields.io/badge/Arch-RISC--V%2064GC%20%2B%20H--Ext-blue)](docs/architecture/overview.md)
[![Microkernel](https://img.shields.io/badge/Microkernel-28%20Syscalls-brightgreen)](crates/shared/src/lib.rs)
[![Userland](https://img.shields.io/badge/Userland-65%20%C3%97%204KiB%20W%5EX%20PIE-blueviolet)](crates/apps/COREUTILS.md)
[![Host Tests](https://img.shields.io/badge/Host%20Tests-435%20Passed-success)](#测试与验证)

**ScriptOS** 是一个面向 RISC-V 虚拟化与异构协同场景、从零构建的全 Rust 实验性操作系统（约 125K 行 Rust/ASM，13 个 Workspace Crate）。它不复刻 POSIX 宏内核传统，而是围绕 **Workspace 一等隔离抽象**、**M/HS/VS/VU 四特权级硬件分层**、**极简 CPU 驱动微内核**、**内容寻址写时分层存储（Lore CAS）** 与 **声明式包装配** 重新组织操作系统结构。

[核心特性](#核心特性) · [架构概览](#架构概览) · [快速开始](#快速开始) · [交互体验](#交互体验) · [测试与验证](#测试与验证) · [仓库结构](#仓库结构) · [文档导航](#文档导航)

---

```text
[ws0] / > fastfetch
      .============.         user@ws0
     / .----------. \        --------
    / /   _____    \ \       OS: ScriptOS 0.2 riscv64 (M/HS/VS/VU)
   / /   / ___/ >_  \ \      Host: QEMU Virt FDT (512 MiB, 8 devs, 42 IRQs)
  < <    \__ \       > >     Hypervisor: HiveBase hgatp (1ws: 1fg)
   \ \  ___/ /  OS  / /      Workspace: ws0 [FG] (wt=400, h0, mig=0)
    \ \ /____/     / /       Kernel: sos-kernel 0.2 (28 syscalls, Sv39 W^X)
     \ `----------' /        Uptime: 14 secs
    / `============' \       Shell: sos-shell 0.2 (56 PIEs, 0 act, env r0)
   /  .------------.  \      CPU: RV64GC (4 harts, Attention SMP) @ 10 MHz
  <    HS | VS | VU    >     Memory: 12.25 MiB / 32.00 MiB (38%)
   \  `------------'  /      Commit: 1.62 MiB / 30.00 MiB (5%, E2 64K)
    \ .============. /       Lore CAS: 184.00 KiB / 16.00 MiB (1%) [main@a0 +0]
   / /  Hive::Lore  \ \      Threads: 10 procs / 10 thr (10gc)
   \ \   W^X  PIE   / /      Packages: 2 cordis (1 realm), 8 svc, 56 bin
    \ `------------' /
     `=============='
```

---

## 为什么是 ScriptOS

传统操作系统常将文件系统、设备驱动、网络协议栈、权限策略与兼容层全部堆进宏内核，并围绕“万物皆文件”与全局 `root` 组织系统。ScriptOS 选择了一组更正交的设计边界：

- **Workspace 是第一公民**：隔离边界、物理内存配额、存储快照、环境版本、网络渠道与调度权重统一归属 Workspace；交互式虚拟机、轻量计算 Worker 与一次性检疫沙盒共享同一套底层原语。
- **拒绝微内核膨胀与“万物皆文件”**：`sos-kernel` 仅保留 **28 个**正交机制系统调用，零内置外设驱动、零 `/dev/*` 或 `/proc/*` 伪文件；内存分配、VFS、块/网卡驱动、网络协议栈、包装配与服务监督全部在独立用户态进程中演进。
- **用硬件边界与能力租约取代 `root`/`sudo`**：依靠 RISC-V `hgatp` + Sv39 4 KiB `W^X`、防 ABA 代际能力句柄、四元组 `Principal` 与限时 `CAP` 租约实施最小权限控制，没有全局超级用户提权路径。
- **遵循 Gall 定律与务实极简纪律**：优先保证系统始终可编译、可交互、可端到端验证，拒绝在内部组件间堆砌过度密码学仪式或不可维护的复杂自举环。

### 关键规格一览

| 维度 | 当前已验收基线 |
|---|---|
| **硬件分层与平台** | RISC-V 64GC + H 扩展（QEMU `virt` 4 核 `-smp 4` / 512 MiB），M / HS / VS / VU 四特权级 |
| **多核调度与能耗** | 4 核对称无绑定注意力 `vtime` SMP + PLIC 硬件中断 + Tickless `wfi`，4 核稳态空闲 **~0.05% CPU** |
| **微内核规模** | `sos-kernel` **28 个**系统调用，`MAX_PROCS = 32`，`MAX_THREADS = 64`（1:1 线程 + GPA `Futex` + `IsaTag`） |
| **用户态二进制** | **65 / 65** 全部为 4 KiB `W^X` PIE ELF（9 个系统服务 + 56 个 `/bin` 工具），支持按进程 PIE ASLR |
| **内存治理** | 统一 4 KiB 页帧 / 2 MiB 块分配、零无担保 Overcommit 显式承诺账本、E2 分级可丢弃缓存、在线扩缩容至 64 MiB |
| **存储与容器引擎** | FastCDC + BLAKE3 Lore CAS、`WorkspaceOverlay`、双区乒乓压缩 GC、跨 VM / 跨 QEMU UDP 增量同步、纯 `no_std` OCI-EROFS |
| **验证门禁** | **435 项**宿主单元测试（0 失败 / 0 警告）+ 4 核双冷启动全功能验收 + 双 4 核 QEMU 跨机 UDP 同步实测 |

---

## 架构概览

ScriptOS 借助 RISC-V H 扩展将系统划分为职责严格正交的四个硬件特权层：

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/scriptos-architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/scriptos-architecture-light.svg">
  <img alt="ScriptOS 四特权级系统架构（M / HS / VS / VU）" src="docs/assets/scriptos-architecture-dark.svg" width="100%">
</picture>

<p align="right"><sub>独立预览：<a href="docs/assets/scriptos-architecture-dark.html">Terminal 深色 HTML</a> · <a href="docs/assets/scriptos-architecture-light.html">Editorial 亮色 HTML</a></sub></p>

| 特权级 | 核心组件 | 职责边界 |
|---|---|---|
| **M 态** | `RustSBI Prototyper` | 跨路径/跨镜像源可复现固件（锁定 Commit + Lockfile + 1 项委派补丁 + SHA-256）、4 核 HSM 启动、时钟源与 `SBI SRST` 关机 |
| **HS 态** | `hivebase` | FDT 零堆硬件发现、`hgatp` G 阶段隔离与动态扩缩容、共享只读镜像缓存、4 核对称注意力 SMP、PLIC 外设与 UART0 中断路由、4 KiB 虚拟控制台与 16 KiB `klog`、跨 Workspace 32B 邮箱通道与检疫沙盒围栏 |
| **VS 态** | `sos-kernel` | 最小 CPU 与中断路由驱动（仅依赖 `shared`）：Sv39 2 MiB/4 KiB `W^X` 分页、弹性栈缺页上调、32 进程 × 64 线程解耦调度与 GPA `Futex`、8×4 KiB 内核流式管道、用户态 IRQ 绑定、防 ABA 能力句柄 IPC 与 Death Watcher |
| **VU 态** | `sos-services` + `apps` | 根账本 `PM(1)`/`MM(2)`、确定性受监督常驻服务 `IPC-Reg(3)..Net(8)`、按需 WASM/WASI 执行器 `Exec`、可重入多会话 `/bin/shell` 及全部 55 个原生命令行工具 |

---

## 核心特性

### 1. Workspace 一等抽象与 4 核对称注意力 SMP

- **三类统一 Workspace 形态**：支持带独立内核/服务/Lore 卷的一等交互式工作区（`ws 0`、`ws 1` 及动态 `ws 2..7`，支持 ASCII 命名 `ws rename` 与原槽重启 `ws restart`）、无 MMIO 轻量并行计算 Worker（`ws create --compute`），以及零物理 MMIO 硬件隔离的一次性原生检疫沙盒（`WS_CREATE_QUARANTINE`）。
- **4 核无绑定注意力 `vtime` 调度**：受 `scx_rust_scheduler` 启发，全部 4 核对称认领任意就绪工作区并支持跨核工作窃取与 `hfence.gvma + hfence.vvma` TLB 一致性；前台权重 `>= 400`、后台交互 `100`、计算 `50`，支持 `ws attention` 在线调权。
- **后台零功耗冻结与 Tickless 休眠**：非 Daemon 后台工作区切离即自动冻结（跨全核严格 0 CPU 时间片、0 定时器唤醒）；结合 PLIC UART0 RX 硬件中断（IRQ 10）、4 KiB UART RX 环反压（无损多行粘贴）与全链路 Tickless `wfi`，4 核 QEMU 稳态空闲功耗实测仅 **~0.05% CPU**。
- **在线弹性扩缩容与全局切屏**：交互工作区支持在线 `ws grow` 至最高 `64 MiB` 及 `service-mm` 协同安全 `ws shrink`；内置每工作区 4 KiB 虚拟控制台缓冲（`ws logs`）、跨工作区受控邮箱通道（`ws send / recv / chan`）以及 HiveBase 全局 `Ctrl-]` 热键。

### 2. 极简微内核、全栈 4 KiB W^X PIE 与服务监督树

- **100% 4 KiB `W^X` PIE 与按进程 ASLR（`ADR-T7`）**：全部 9 个系统服务与 56 个 `/bin` 工具（共 65 个二进制）均编译为位置无关 4 KiB `W^X` PIE 并配备 K2 按需弹性栈与永久未映射 Guard Page；运行期进程在 `0x4400_0000..0x4FE0_0000`（48,513 个 4 KiB 槽位）随机化装载基址，无硬件 TRNG 时在 `dmesg` / `ps maps` 显式标记 `DegradedNoEntropy`。
- **零超售物理承诺与 E2 分级可丢弃内存**：`service-mm`（PID 2）统一管理 4 KiB 页帧与 2 MiB 块，维护显式物理内存承诺账本（`CMD_MM_COMMIT`）杜绝无担保匿名 Overcommit；同时落地 Multics 风格 **Pinned vs. Discardable** 分级页池，为不可变 `Lore CAS` 与 `OCI-EROFS` 提供 256 槽 BLAKE3 可丢弃只读页缓存（Second-Chance Clock 驱逐，受压或 `ws shrink` 时自动无损回收）。
- **确定性服务监督树自愈**：`PM(1)` 与 `MM(2)` 任一异常终止即立即 `FATAL` 停机隔离，杜绝残缺根账本运行；常驻服务 `IPC-Reg(3)`、`Store(4)`、`Blk(5)`、`VFS(6)`、`Assembler(7)`、`Net(8)` 发生故障时由 `PM` 自动执行 VirtIO MMIO 静默复位、内存零泄漏回收、原 PID 槽递增代数（作废旧句柄）与新 ASLR 基址重生并完成状态重握手（支持 `caps supervise-fault` 在线故障注入自检）。
- **多 Workspace 协同优雅下电（`ADR-T6`）**：`poweroff` / `/bin/shutdown` / `Ctrl-] P` 会自动刷写脏 `.history`、解冻唤醒全部存活交互工作区并行执行逆依赖停机链、同步卸载 VFS、向 VirtIO-blk 下发 `VIRTIO_BLK_T_FLUSH` 并静默复位 VirtIO DMA，汇合后再触发 `SBI SRST`。

### 3. 原生七根命名空间、五对象 VFS 与 Lore CAS 存储

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/scriptos-storage-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/scriptos-storage-light.svg">
  <img alt="ScriptOS 存储架构：七根 VFS、WorkspaceOverlay、Lore CAS 与 OCI-EROFS" src="docs/assets/scriptos-storage-dark.svg" width="100%">
</picture>

<p align="right"><sub>独立预览：<a href="docs/assets/scriptos-storage-dark.html">Terminal 深色 HTML</a> · <a href="docs/assets/scriptos-storage-light.html">Editorial 亮色 HTML</a></sub></p>

- **原生七根命名空间（`ADR-T2`）**：摒弃 Unix FHS 杂糅目录树，收束为正交的 `/bin`（系统命令与 `ActionView`）、`/app`（运行包自身只读根）、`/deps`（直接依赖投影）、`/data`（持久业务数据）、`/safe`（限时高敏区）、`/tmp`（瞬态内存树）、`/mnt`（显式外部卷挂载，如 `/mnt/disk`），辅以只读 `/pkg`、`/trash`、`/shadow`。
- **五对象解耦用户态 VFS 与动态挂载**：`SuperBlock` / `MountNamespace` / `Inode` / `OpenFile` / `FdTable` 完全解耦，配合独立 `512 KiB` Store DMA 数据面解除传统传输窗限制，支持受控运行时 `mount` / `umount`（含 `/mnt/disk` 在线 `ro`/`rw` 重挂与活跃 FD 占用保护）。
- **LayerFS 式 `WorkspaceOverlay` 与双区压缩 GC**：`lore-store` 基于 FastCDC + BLAKE3 实现内容寻址、零拷贝 `PutRef`、Whiteout 墓碑、分支快照/回滚、三模式模板初始化、`fork` / `handoff`、只读 `/trash`、`.lww` 确定性合并、可达根集 Mark-and-Sweep 双区乒乓压缩 GC（`lore gc`）以及卷扩容后透明双区重平衡（实机验证 `32 MiB -> 48 MiB` 零丢数）。
- **三层版本化环境变量与跨机增量同步**：按 `ADR-T1` 将工作区基线环境变量作为受保护元数据 `/pkg/@env`（单调 `revision` CAS）纳入 Lore 分支树，随 `snapshot` / `rollback` / 冷重启原子演进；`lore sync` 同时支持离线归档（`SOSARC`）、同机 32B 邮箱增量同步（`serve-ws / pull-ws`）与跨 QEMU 实例 UDP L2 增量 CAS 同步（`serve-net / pull-net`）及只读 `/shadow` 视图。
- **纯 `no_std` OCI Tar → LZ4 + EROFS v1 稀疏引擎**：`crates/oci-erofs` 零外部压缩库依赖，单遍流式将多层 OCI `tar` 消解白障与 `usrmerge` 软链后写入 `Lore CAS`（4 KiB / 64 KiB LZ4 簇级去重），生成符合 Linux `erofs_fs.h`（`0xE0F5_E1E2`）的前置头与 `.ocim` 清单，支持 `/bin/lore oci` 单簇按需稀疏读取且原生纳入 GC 与跨机同步根可达性。

### 4. 分层能力安全、Cordis 包装配与原生检疫沙盒

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/scriptos-security-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/scriptos-security-light.svg">
  <img alt="ScriptOS 安全隔离与能力体系：硬件边界、service-pm PDP 与 QBox 检疫沙盒" src="docs/assets/scriptos-security-dark.svg" width="100%">
</picture>

<p align="right"><sub>独立预览：<a href="docs/assets/scriptos-security-dark.html">Terminal 深色 HTML</a> · <a href="docs/assets/scriptos-security-light.html">Editorial 亮色 HTML</a></sub></p>

- **代际句柄与零 HPA 租约（`ADR-T4`）**：微内核为每进程维护 16 槽 4 字节代数绑定 `CapHandle`，由 `service-ipc-reg` 委托单调收窄的 `EndpointHandle` 并在 8B `OpcodeSpec` 内表达 `Invoke`/`Send`/`Stream` 三态与 `Stable`/`Experimental`/`Deprecated` 通道治理；数据面采用零物理地址 `BlockLease` 并强制校验发送方归属，阻断外部 HPA 伪造。
- **正交主体与作用域化 `GrantTable`（`ADR-T5`）**：身份由 `Principal(uid, ws, pkg, pid)` 构成，`service-pm` 维护 96 槽定长 `GrantTable`（`Any` / `PathPrefix` / `ServiceTag`、`deadline`、`max_depth` 单调收窄），且安全策略与授权表完全脱离 `/data` 文件快照回滚，已撤销权限不会“回滚复活”。
- **声明式 `CAP` 模板与无 `sudo` 治理**：支持 `minimal`/`readonly`/`standard` 及 `.cap` 自定义模板；特权系统策略调整仅限封存 `/bin/caps` 经一次性 5 秒白名单 `SystemTicket` 核销，全部变更记入审计日志并持久化于 Lore `POLICY = 6`；支持 `ADR-T8` `ws blueprint` 声明式下次启动蓝图。
- **Cordis 多版本 Realm、`ActionView` 与检疫准入（E3-S4）**：支持静态只读包与持久化在 `Lore CAS` 中的在线动态包（`pkg install` / `uninstall`）统一编址、多 Realm（`@1..=@15`）并存、官方源优先与租户防枚举；`pkg action`（`ADR-T3`）可将类型化服务 RPC 直接投影至 `/bin` 原地调用（0 包装 ELF 进程派生）；`pkg install -q` + `pkg verify` 拉起一次性零 MMIO `WS_CREATE_QUARANTINE` 沙盒，经 128-bit BLAKE3 会话密钥防伪 MAC 与多维围栏试跑零违例后原子晋升 `[dyn,verified]` 并全额回收 64 MiB HPA。

### 5. 双轨执行、双层并发与用户态微网络栈

- **PIE ELF + WASM/WASI 透明双轨**：`service-pm` 依据魔数自动派发 RV64 4 KiB `W^X` PIE 与 `.wasm`；`service-exec` 同时提供原生 `env.*` ABI 与直连 VFS 有状态 `OpenFile` FD 的零堆 `wasi_snapshot_preview1`（17 项导入，支持 40 KiB+ 随机 `seek/tell/stat` 与异常确定性回收）。
- **1:1 内核线程 + 双轨无栈协程（`ADR-T10`）**：`sos-kernel` 通过 `SYSCALL_THREAD(27)` 与 GPA `SYSCALL_FUTEX(28)` 提供 1:1 抢占式线程、独立 `tp` TLS 与异构 `IsaTag`（`rv64gc`/`rv64v`/`wasm32`/`accel`）；`sos-app` 封装 `FutexMutex`/`FutexCondvar(REQUEUE)`/`Parker` 及可在 RV64 PIE 与 `wasm32v1-none` 同源运行的零堆无栈协程执行器 `sos_app::coro`。
- **可重入多会话 Shell 与 56 个原生 `/bin` 工具**：`/bin/shell` 支持最多 4 并发嵌套会话、`2..=4` 级真正并发内核流式管道（零 16 KiB 截断与零临时文件）、尾部 `&` 后台作业、`jobs`/`fg`/`kill`、智能 Tab 补全、Emacs 行编辑与 `/mnt/disk/.history` 持久历史；内置并行多线程 `grep`/`blake3sum`/`sort`/`du`/`lz4`/`stress`、`fastfetch`、`top`、`edit`、`more`、`lsdev`、`env` 等 56 个命令。
- **四级硬件中断用户态驱动与零堆微网络栈（`ADR-T9`）**：通过 `PLIC -> HVIP.VSEIP -> SYSCALL_IRQ(26) -> VU Driver` 实现零轮询中断闭环；常驻 `service-net`（PID 8）在用户态实现 Ethernet II / ARP / IPv4 / ICMP / UDP-DNS / 单流 TCP + HTTP/1.x 微协议栈，支持 `virtio` 与内置 `VirtualPeer` 的 `simulated` 双渠道热切换，配套 `/bin/{ifconfig,ping,dns,curl,netstat}`。

---

## 快速开始

### 环境依赖

- **Rust `stable` 工具链**（带跨平台编译目标）：
  ```bash
  rustup target add riscv64gc-unknown-none-elf wasm32v1-none
  ```
- **可复现固件构建工具链**（首次拉取并构建 M 态 `RustSBI Prototyper` 所需，由 `build-fw.sh` 锁定校验）：
  ```bash
  rustup toolchain install nightly-2026-05-11 --profile minimal
  rustup component add rust-src llvm-tools-preview --toolchain nightly-2026-05-11
  ```
- **`qemu-system-riscv64`**（需支持 RISC-V H 扩展与 `virt` 平台）
- **Python 3**（用于镜像装配与端到端交互验收）

### 编译与启动

```bash
cd crates/boot

# 1. 首次构建并校验可复现的 M 态 RustSBI 固件（幂等，已就位且 SHA-256 一致时自动跳过）
./build-fw.sh

# 2. 编译全栈 RISC-V / WASM 组件，并在当前终端启动 4 核交互式 ScriptOS Shell
./run.sh

# 仅编译组件并初始化缺失的 FAT32 / Lore 镜像（保留已有磁盘，不启动 QEMU）
./run.sh build
```

> **提示（Workspace 初始化脚本）**：可将 `ws 0` / `ws 1` 的启动初始化脚本分别保存为宿主目录下的 `0.sos` 和 `1.sos`，通过 `SOS_WORKSPACE_INIT_DIR=/path/to/templates ./run.sh` 注入；脚本会在对应工作区首次出现前台提示符前自动执行（两个文件均可省略）。

### 常用控制台热键

| 快捷键 | 作用 |
|---|---|
| `Ctrl-]` 后按 `0..7` | 瞬时切换前台至指定编号 Workspace |
| `Ctrl-]` 后按 `l` | 输出全部 Workspace 状态摘要 |
| `Ctrl-]` 后按 `P` | 触发全机多 Workspace 协同优雅下电 |
| `Ctrl-C` | 精准中断当前最内层前台任务/管道（不误杀外层 Shell 与后台 `&` 作业） |

---

## 交互体验

进入提示符 `[ws0] / > ` 后，可以直接体验以下核心能力（全部命令均支持 `-h` / `--help`）：

```bash
# 系统架构遥测、硬件拓扑与实时监控
fastfetch -a                          # 双色六边形 Logo + 四级特权/承诺账本/Lore/缓存/网络遥测
lsdev -v                              # 查看 FDT 拓扑、VirtIO MMIO、PLIC IRQ 与用户态驱动绑定
ps threads && ps ipc && ps maps       # 查看 1:1 线程、类型化服务契约与 PIE ASLR 内存布局
free -c && df && dmesg                # 查看零超售承诺账本、E2 分级缓存、七根空间与启动日志
top                                   # 80×24 零闪烁差分刷新实时监控器（q 退出，top -b 批处理）

# 多 Workspace 4 核对称 SMP 与在线扩缩容
ws create dev                         # 动态创建命名交互式工作区（32 MiB RAM + 24 MiB Lore 卷）
ws grow 0 4 && ws shrink 0 4          # 在线扩容/安全缩容工作区内存配额（2 MiB 步进，最高 64 MiB）
ws attention dev high && ws list      # 在线调节注意力权重并查看各核分配与迁移统计

# Lore CAS 快照、双区 GC 与三层版本化环境变量
echo "hello scriptos" > /data/note.txt
snapshot v1 && echo "draft" > /data/note.txt && rollback v1
lore gc && lore status                # Mark-and-Sweep CAS 垃圾回收与双区乒乓压缩
export MODE=dev && env status         # 查看 Session Overlay 与 /pkg/@env 基线差异

# 多线程并行 Linux 工具与 4 级并发内核流式管道（零临时文件）
stress -c 2 -m 1 -f 2 -t 800 &        # 后台拉起异构 1:1 线程负载，可用 ps threads / jobs 观测
cat /mnt/disk/README.TXT | tr a-z A-Z | sort -j 2 | wc -l
blake3sum -r -j 2 /data               # 多线程并行 BLAKE3 目录哈希校验

# Cordis 包装配、ActionView 无包装 RPC 与网络微栈
pkg list && pkg action list           # 查看多版本包与 /bin 动态 ActionView
call blk size 0                       # 从 Shell 直接发起类型化服务 RPC
ifconfig && ping -c 2 10.0.2.2        # 查看网卡状态并经用户态零堆微协议栈发包

# 全机多 Workspace 协同优雅下电（落盘历史 + VFS 卸载 + VirtIO FLUSH + SBI SRST）
poweroff
```

---

## 测试与验证

ScriptOS 的核心算法、协议编解码、页表/PIE 规划、VFS、CAS 存储与 OCI 引擎均下沉至宿主端执行快速单元测试，并配合真实 4 核 QEMU 端到端脚本把关：

### 1. 宿主端全量单元测试（435 项，0 失败，0 警告）

```bash
CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" \
  cargo test -p shared -p hivebase -p lore-store -p mem -p net -p virtio-blk -p oci-erofs -p apps -p sos-app

CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" \
  cargo test -p sos-services --features pkgimg --lib --bin pkgimg

CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 RUSTFLAGS="-D warnings" \
  cargo test -p fs --features fatimg
```

### 2. 4 核 QEMU 双冷启动端到端验收

```bash
cd crates/boot

# 使用临时磁盘执行 4 核双冷启动全功能验收（涵盖 65 PIE、监督树 6/6 故障恢复、
# ADR-T1..T10、32 MiB -> 48 MiB 扩容重平衡、E2 分级缓存、OCI-EROFS 与检疫沙盒）
./run.sh test

# 并发启动两台独立 4 核 QEMU 实例（UDP 18013 <-> 18014），实测三轮跨机 L2 增量 CAS 同步
./test-udp-sync.sh
```

---

## 仓库结构

```text
ScriptOS/
├── Cargo.toml                 # Cargo Workspace 定义（13 个成员 crate）
├── Cargo.lock                 # 依赖版本锁
├── README.md                  # 项目概览与快速上手
├── crates/                    # 全栈 Rust 源码（详见 crates/README.md）
│   ├── boot/                  # HS 引导入口、固件构建 build-fw.sh、启动/测试脚本 run.sh & test-udp-sync.sh
│   ├── hivebase/              # HS 态 RISC-V H 扩展虚拟化底座
│   ├── sos-kernel/            # VS 态极简微内核（28 个系统调用）
│   ├── shared/                # 内核、底座与用户态共享的最小 ABI 契约
│   ├── sos-services/          # VU 态全部 9 个系统服务（PIE）及核心运行时/策略模块
│   ├── apps/                  # VU 态可重入 /bin/shell 与全部 56 个原生命令行工具（PIE）
│   ├── sos-app/               # PIE ELF 与 WASM 双轨同源应用 SDK（含线程/Futex/无栈协程）
│   ├── lore-store/            # FastCDC + BLAKE3 内容寻址存储、WorkspaceOverlay、GC 与增量同步引擎
│   ├── oci-erofs/             # 纯 no_std 多层 OCI Tar 虚拟拼接、LZ4 + EROFS v1 稀疏加载引擎
│   ├── fs/                    # 五对象解耦 VFS、RamFs、FAT32 适配与宿主镜像工具 fatimg
│   ├── mem/                   # 无标准库带外页描述符分级内存分配器
│   ├── net/                   # 指标化网络渠道抽象、virtio-net、VirtualPeer 与零堆 TCP/IP/HTTP 微协议栈
│   └── virtio-blk/            # 零静态状态的 virtio-blk legacy MMIO 块驱动
├── docs/                      # 权威架构文档、ADR 决策集、路线图与远期研究笔记
│   ├── index.md               # 文档总导航与工程准则
│   ├── assets/                # 架构 / 存储 / 安全双主题独立 HTML 与自适应 SVG 图表
│   ├── architecture/          # 已落地的 5 篇分主题权威架构说明
│   ├── decisions/             # MVP 安全治理红线、基础决策（Foundations）与目标演进 ADR（ADR-T1..T10）
│   ├── roadmap.md             # 渐进式演进路线图与已验收基线
│   └── research/              # Phase 3 远期实验研究笔记
└── openspec/                  # 功能规格说明与归档变更记录
```

<details>
<summary><strong>展开查看 13 个 Crate 的特权级、环境边界与核心职责对照表</strong></summary>

| Crate | 运行特权级 | 环境边界 | 核心职责 |
|---|---|---|---|
| [`boot`](crates/boot) | HS | `riscv64` `no_std` | HS 汇编入口（`0x8020_0000`）、4 核栈分流，以及 `build-fw.sh` / `run.sh` / `test-udp-sync.sh` |
| [`hivebase`](crates/hivebase) | HS | `no_std`（宿主可测） | FDT 全量发现、`hgatp` 隔离与扩缩容、4 核对称注意力 SMP、PLIC 中断路由、Tickless `wfi`、跨 WS 邮箱与检疫围栏 |
| [`sos-kernel`](crates/sos-kernel) | VS | `riscv64` `no_std` | 28 系统调用微内核：Sv39 4 KiB/2 MiB `W^X`、32 进程 × 64 线程、GPA `Futex`、流式管道、`SYSCALL_IRQ` 与防 ABA 句柄 IPC |
| [`shared`](crates/shared) | HS / VS / VU | `no_std`（宿主可测） | 28 系统调用号、29 项 `WS_OP_*` 超调用、40B `Message` 布局、错误码、权限位与拓扑编码 |
| [`sos-services`](crates/sos-services) | VU | `no_std`（库可宿测） | 9 个 4 KiB `W^X` PIE 系统服务及 `elf`/`aslr`/`mm_tier`/`cordis`/`grant`/`action_view`/`wasm_wasi`/`ansi_fb`/`schema` |
| [`apps`](crates/apps) | VU | `riscv64` / 宿主测试 | 可重入 `/bin/shell` 与全部 56 个 4 KiB `W^X` PIE 命令（详见 [`COREUTILS.md`](crates/apps/COREUTILS.md)） |
| [`sos-app`](crates/sos-app) | VU / WASM | `no_std` | PIE ELF 与 WASM 同源 SDK：参数、环境、流式标准流、VFS、1:1 线程、`Futex` 同步原语与双轨零堆无栈协程 |
| [`lore-store`](crates/lore-store) | VU / 库 | `no_std` + `alloc` | FastCDC + BLAKE3 CAS、`LOREseg1` v2 双区乒乓压缩 GC、`WorkspaceOverlay`、归档、跨机增量同步、策略/蓝图/动态包持久化 |
| [`oci-erofs`](crates/oci-erofs) | VU / 库 | `no_std` + `alloc` | 零外部压缩依赖的多层 OCI Tar 虚拟拼接、LZ4 编解码、EROFS v1 前置头与 Lore CAS 单簇稀疏读取（详见 [`oci-erofs/README.md`](crates/oci-erofs/README.md)） |
| [`fs`](crates/fs) | VU / 工具 | `no_std` + `alloc` | 五对象解耦 VFS trait、`ramfs`、`fatfs` 适配与宿主端 FAT32 打包工具 `fatimg` |
| [`mem`](crates/mem) | VU / 库 | `no_std`（宿主可测） | 带外页描述符与延迟回收链表的无标准库分级堆分配器 |
| [`net`](crates/net) | VU / 库 | `no_std`（宿主可测） | 指标化网络渠道 `Channel`、`virtio-net`、`SimulatedChannel`（`VirtualPeer`）与零堆 ARP/IPv4/ICMP/DNS/TCP/HTTP 微栈 |
| [`virtio-blk`](crates/virtio-blk) | VU / 库 | `no_std`（宿主可测） | 零静态状态（空 `.bss`/`.data`）的 `virtio-blk` MMIO 驱动，支持动态容量查询与监督重生前队列复位 |

</details>

---

## 演进状态与设计红线

- **已完成主线基线**：Phase 1（用户空间原生化与持久化闭环）、Phase 2（多版本包、同步、全屏工具与 WASI）、Foundation 1–5（4 核注意力 SMP、双区 GC 扩容、流式管道、PLIC Tickless 低功耗、全系统 4 KiB `W^X` PIE 与服务监督树）、**ADR-T1..ADR-T10** 全部目标演进架构，以及 Phase 3 先行子项 **E2 分级可丢弃页缓存**、**E3 `oci-erofs` 稀疏加载引擎** 与 **E3-S4 原生检疫沙盒准入闭环**。
- **远期独立实验线（Phase 3，不阻塞主线）**：去中心化自组网（E1）、异构 GPU/DPU 算力调度与跨机统一内存（E2 后续）、虚拟机级原生 Linux Guest 挂载 `.ocim` 根层（E3 后续）。详见 [演进路线图](docs/roadmap.md)。
- **永久拒绝回流的反模式**：
  1. 拒绝在内部服务间堆砌全镜像自哈希互证、线性见证收据链或未经裁决的重型启动签名仪式；
  2. 拒绝在内核与系统服务中内嵌测试分支或傀儡进程；
  3. 拒绝将文件系统、外设驱动、网络协议栈、包管理或兼容层塞入 `sos-kernel`。

---

## 文档导航

- **总览与治理**：[文档导航与工程准则](docs/index.md) · [权威架构决策集（ADR 总纲）](docs/decisions/index.md) · [基础定型决策（D2–D64）](docs/decisions/foundations.md) · [目标演进决策（ADR-T1..T10）](docs/decisions/target-architecture.md)
- **权威架构事实**：
  - [整体分层与 Workspace 架构](docs/architecture/overview.md)
  - [存储架构：Lore CAS 与 LayerFS 式 WorkspaceOverlay](docs/architecture/storage.md)
  - [安全模型、能力句柄 IPC 与声明式包装配](docs/architecture/security-and-ipc.md)
  - [双轨执行模型、4 KiB W^X 分页与指标网络渠道](docs/architecture/execution-and-networking.md)
  - [用户态驱动接口契约、FDT 发现与中断治理](docs/architecture/driver-interface.md)
- **模块与路线图**：[Crate 职责与依赖边界](crates/README.md) · [Coreutils 与 Shell 规范](crates/apps/COREUTILS.md) · [OCI-EROFS 稀疏引擎说明](crates/oci-erofs/README.md) · [演进路线图](docs/roadmap.md) · [远期研究：Linux Workspace 与 OCI 稀疏加载](docs/research/linux-workspace-oci.md)

---

## 致谢与灵感来源

ScriptOS 在架构演化过程中汲取并致敬了以下开源项目的设计思想：

- [RustSBI](https://github.com/rustsbi/rustsbi) —— M 态可复现 RISC-V SBI 固件基座
- [LayerFS](https://github.com/Ephemeral-AI-Lab/layerfs) —— 写时分层与内容寻址存储模型灵感
- [scx_rust_scheduler](https://github.com/sched-ext/scx) —— 注意力加权虚拟时间（`vtime`）多核调度启发
- [unoci](https://github.com/taeold/unoci) —— 流式 `OCI Tar -> EROFS v1 (LZ4)` 元数据前置与按需稀疏加载启发
- [uutils/coreutils](https://github.com/uutils/coreutils) 与 [fastfetch](https://github.com/fastfetch-cli/fastfetch) —— 用户态命令工程组织与终端架构遥测灵感
