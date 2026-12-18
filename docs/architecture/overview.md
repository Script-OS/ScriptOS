# 整体分层与 Workspace 架构

## 1. 四特权级硬件分层

ScriptOS 利用 RISC-V H 扩展将系统拆分为职责严格的四层：

```mermaid
flowchart TD
    subgraph VU["VU 态：全 4KiB W^X PIE 用户态服务与应用 (65 个 PIE)"]
        APPS["可重入多会话 /bin/shell、全部 56 个原生命令（含 fastfetch、多线程 grep/blake3sum/sort/du/lz4/stress、shutdown、lsdev、env、网络工具、top、edit）、PIE ELF 与 .wasm 载荷"]
        SVCS["根账本服务 PM(1) + 统一页帧 MM(2) | 受监督服务树：IPC-Reg(3) / Store(4) / Blk(5) / VFS(6) / Assembler(7) / Net(8) + 按需 Exec"]
    end
    subgraph VS["VS 态：sos-kernel（极简微内核，28 个系统调用）"]
        KRN["Sv39 2MiB+4KiB W^X 页表 | 32 进程 × 64 线程注意力调度 + Futex + IPC 权重继承 | 流式环形管道 | SYSCALL_IRQ 中断路由 | 防 ABA 能力句柄 IPC"]
    end
    subgraph HS["HS 态：hivebase（虚拟化资源底座）"]
        HB["FDT 全量设备拓扑发现 | hgatp G 阶段隔离 + 在线扩缩容 | 4 核对称注意力 SMP | PLIC 外设遮罩 + HVIP.VSEIP 注入 + Tickless wfi | 跨 Workspace 通道"]
    end
    subgraph M["M 态：RustSBI 固件"]
        SBI["硬件引导 | 时钟源 | 系统复位 (SRST)"]
    end

    APPS --> SVCS
    APPS --> KRN
    SVCS --> KRN
    KRN --> HB
    HB --> SBI
```

### 各层边界不变量

- **M 态（RustSBI）**：仅负责硬件上电初始化、4 核 HSM 启动、定时器中断投递与 `SRST` 关机，不包含任何 OS 策略。
- **HS 态（`hivebase`）**：承担**硬件拓扑全量发现（`hivebase::fdt`，零堆解析 CPU / RAM / PLIC / UART0 / 全部 VirtIO MMIO 并按 `mmio_base` 升序确定性分配给各交互式 Workspace）**、整机物理内存（2MiB 帧/区域池）、`hgatp` Sv39x4 两级地址转换与设备页严格隔离、交互式工作区在线扩缩容动态页映射（`WS_OP_GPA_TO_HPA(25)`，最高 `64 MiB`）、跨 Workspace 只读包与服务缓存共享、**4 核全对称无绑定注意力加权 `vtime` SMP 调度**（`WS_OP_SET_WEIGHT(23)` / `WS_OP_SCHED_INFO(24)`）、**PLIC 全外设中断认领遮罩、`HVIP.VSEIP` 客户机外部中断注入（`WS_OP_DEV_INFO(26)` / `WS_OP_IRQ_CONSUME(27)` / `WS_OP_IRQ_ACK(28)`）与 UART0 RX 硬件中断（IRQ 10）+ 全链路 Tickless `wfi`/IPI 低功耗休眠**（4 核 QEMU 稳态空闲功耗实测仅 **~0.05% CPU**，`lsdev` 与 `ws irqs` 实时观测每设备中断计数）、每 Workspace 自定义名称、4 KiB `vcon` 环、16 KiB `klog` 环、4 KiB 前台 UART RX 环 + 16550A/PLIC 硬件反压、`Ctrl-C` 中断标志、全局 `Ctrl-]` (`0x1D`) 热键，以及受控跨 Workspace 指标邮箱通道。
- **VS 态（`sos-kernel`）**：定位为**最小 CPU 与中断路由驱动（零内置外设驱动）**。仅依赖 `shared`，提供 **28 个**正交机制系统调用：除用户态外部中断原语 `SYSCALL_IRQ(26)`（`IRQ_OP_BIND / WAIT / ACK`，配合 `sie.SEIE`、`INTR_CAUSE_VSEXT(9)` 将 `HVIP.VSEIP` 零轮询投递至对应 VU 驱动）外，按 **ADR-T10** 将 `Process`（`MAX_PROCS = 32` 安全与地址空间容器）同 `Thread`（`MAX_THREADS = 64`、每进程上限 `MAX_THREADS_PER_PROC = 16` 调度实体，携带独立 `tp` TLS、`IsaTag` 与 `SchedState`）彻底解耦，共享 16 KiB Run-to-Completion 内核陷入栈，新增 `SYSCALL_THREAD(27)`（`SPAWN / EXIT / JOIN / SELF / CTL / IPC_TRY_RECV`）与 GPA 索引 `SYSCALL_FUTEX(28)`（`WAIT / WAKE / REQUEUE` + Tickless `sleep_until`），支持 512 槽 IPC 消息池、192 槽 L0 页表池与 8 槽 × 4 KiB 环形流式管道（`Error::BrokenPipe = 11`），内置线程级注意力加权 `vtime` 调度器与同步 IPC 权重继承；不解析 ELF/WASM、不分配物理页、不认识块/网卡寄存器或文件系统。
  - **最小根账本能力（`kernel_caps`）与根服务故障停机保护**：内核引导期仅直接启动 **2 个**根账本服务（来自预重定位 4 KiB W^X `boot-services.bin`）——`PM(1)` 持有 `KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`，`MM(2)` 持有 `KCAP_MAP | KCAP_MINT_GRANT`（`0 = idle` 仅占 `0x8520_0000` 单页 4 KiB `RX` 页）；`PM(1)` 在启动或监督重启 `service-ipc-reg(3)` 时显式向其委托 `KCAP_MINT_GRANT`，所有其余运行期服务与用户进程（`pid >= 4`）恒保持 `kernel_caps == 0`。若根账本持有者 `PID 1` 或 `PID 2` 在正常有序关机之外意外终止，微内核立即输出 `[sos-kernel] FATAL: root service pid <1|2> terminated unexpectedly — halting workspace` 并停机隔离该工作区，绝不带残缺根账本盲跑。
  - **硬件设备、块内存与包目录私密隔离（ADR-T9）**：所有用户进程页表根均不链接 MMIO L1 表（`root[0] = 0`），共享内核 L1 表（`root[2]`）仅包含内核自身（`U=0`）、包目录槽 `0x8960_0000`（`U=0` 只读）、系统服务镜像包 `0x89A0_0000`（`U=0` 只读）与其余共享只读缓存（`U=1` 只读）。仅持有 `KCAP_DEV_MAP` 与 `KCAP_PROC` 的 `PM` 依据 `WS_OP_DEV_INFO` 动态查询当前 Workspace 获配的 FDT 外设，向对应系统服务映射私有非可执行窗口并绑定 PLIC IRQ：`service-blk` 独享 `RAMDISK_VBASE = 0x4200_0000`（32 MiB）、`BLK_MMIO_VA = 0x40C0_0000`（获配的 2×4 KiB VirtIO-blk 页）及其两条 PLIC IRQ；`service-net` 在获配 VirtIO-net 的工作区独享 `NET_MMIO_VA = 0x40E0_0000`（1×4 KiB VirtIO-net 页）及其 PLIC IRQ；QEMU 16550 UART 页（`0x1000_0000`）与 UART0 `IRQ 10` 永不允许映射或绑定给任何用户进程。详见[用户态驱动模型、FDT 拓扑发现与中断治理](driver-interface.md)。
- **VU 态（`sos-services` + `apps`）**：**全部 9/9 个系统服务与全部 56/56 个 `/bin` 系统命令（共 65 个二进制）均运行在各自独立的 4 KiB W^X Sv39 用户地址空间中**（`R|X` 代码页、`R` 只读数据/启动页、`R|W` 数据页、主线程初始 2×4 KiB = 8 KiB K2 弹性栈按需扩容至 64 KiB + 永久未映射硬件 Guard Page `0x402E_F000`，以及 `0x4140_0000..0x4150_0000` 共 16 槽 × 64 KiB `ADR-T10` 子线程弹性栈窗口）。按 **ADR-T7**，除引导包 `PM(1)`/`MM(2)` 驻留 `0x4010_0000`（`FixedBoot`）外，全部运行期服务与应用均在 `0x4400_0000..0x4FE0_0000`（`48,513` 个 4 KiB 槽位）按进程随机化 PIE 装载基址（无硬件 TRNG 时显式标记 `DegradedNoEntropy`）；`service-mm`（PID 2）统一管理 `0x8520_0000..0x8900_0000` 全部动态 4 KiB 页帧、2 MiB 块、显式物理内存承诺账本（`CMD_MM_COMMIT(12)` + 子线程栈承诺 `CMD_THREAD_STACK(15)`）与 **Phase 3 E2 分级可丢弃只读内容缓存页池**（`CMD_MM_CACHE(14)`，Pinned vs. Discardable 双向物理隔离与按需无损驱逐）；`service-pm`（PID 1）对常驻服务 `ipc-reg(3)`..`net(8)` 实施**服务监督树**自愈重启（重生时重新随机化 PIE 基址），负责 **Phase 3 E3-S4 原生检疫沙盒试跑编排**（`CMD_QUARANTINE_TRIAL(0x22)`），并按 **ADR-T6** 维护最多 4 个并发可重入 `/bin/shell` 会话（`MAX_SHELL_SESSIONS = 4`）与顶层交互会话（`SHELL_PID = 9`）自愈重拉，将会话退出（`exit`）与显式整机关机（`/bin/shutdown`）彻底解耦。

## 2. Workspace 核心抽象与 4 核对称注意力 SMP 模型

在 ScriptOS 中，**Workspace 是计算、存储视图、权限边界与资源配额的第一抽象**，传统的“虚拟机”与“轻量计算沙盒”统一在同一组契约之下：

- **全核对称无绑定、在线扩缩容与注意力加权调度**：
  - **一等交互式 Workspace（`ws 0`、`ws 1` 及默认 `ws create [name]` 动态创建的 `ws 2..7`）**：拥有独立 `hgatp` 根页表、独立 `sos-kernel` 实例、完整受监督服务栈与独立 32 MiB 块设备 RAMDISK，支持自定义 ASCII 名称（`ws rename <id|name> <new>`）、**原槽位与名称保留的冷重启（`ws restart <id|name>`，严格拒绝未占用动态槽位并在销毁后精确按原 `ws_id`、原交互/计算模式及原自定义名称重建以原子晋升待生效 `NextBootBlueprint`）**、**在线动态扩缩容**（`ws grow <id|name> <n>` 按 2 MiB 步进在线扩容至最高 `64 MiB`，`service-mm` 即时感知新增物理帧；`ws shrink <id|name> <n>` 由 `PM` 与 `MM::CMD_MM_SHRINK` 校验高段页帧空闲后安全归还底座）、在线注意力权重调节（`ws attention <id|name> <high|normal|low|1..10000>`）以及 HiveBase 全局 `Ctrl-]` (`0x1D`) 热键。启动期 `hivebase` 仅需在 `0x8200_0000..0x8240_0000` 备份 **4 MiB** 纯净内核与引导根服务模板镜像（`sos-kernel` + `boot-services.bin`，较旧平铺布局节省 10 MiB 保留内存）；`ws 1` 默认处于 `Standby` 态，`ws create` 优先激活 `ws 1`（初始 `Frozen`），其后动态为 `ws 2..7` 分配 32 MiB Guest RAM + 32 MiB 私有 RAMDISK（划分为 8 MiB `DISK_RAM` 与 24 MiB Lore CAS `DISK_STORE`）。全部交互式工作区无核绑定，可在任意在线 hart（Hart 0..3）上并行执行与工作窃取；切离的非 `daemon` 工作区自动进入 `Frozen` 状态（跨全部 4 核严格 0 CPU 时间片、0 宿主定时器中断），配合 PLIC UART0 RX 硬件中断与 Tickless `wfi` 实现 4 核稳态空闲 **~0.05% CPU**。
  - **并行计算 Worker（`ws create --compute [name]`）**：显式以 `WS_CREATE_COMPUTE(1)` 创建的 2 MiB 无 MMIO 轻量计算工作区（默认权重 50），支持弹性扩缩容（`grow` / `shrink` / `quota`）与显式冻融（`freeze` / `thaw` / `daemon`），与交互工作区共用统一 4 核对称调度池。
  - **原生检疫沙盒 Workspace（`WS_CREATE_QUARANTINE(2)`，Phase 3 E3-S4）**：由宿主 `service-pm` 为 `pkg verify` 按需创建的 64 MiB（32 MiB Guest RAM + 32 MiB 一次性私有 RAMDISK）零物理 MMIO 硬件 `hgatp` 隔离沙盒（默认命名 `qbox-<id>`，`WS_STATUS_FLAG_QUARANTINE = 1 << 7`）。HiveBase 在 HS 层施加**逃逸围栏**（硬阻断跨工作区枚举、创建/销毁/切换及宿主 FDT 探测并累计超权计数）与**父子专属通道围栏**（禁止与兄弟工作区互通，宿主亦禁止 `ws switch/thaw/grow` 介入）；沙盒内不启动 `/bin/shell`，完成单次受限候选包试跑与 128-bit BLAKE3 MAC 签名 S3 法医报告回传后无条件 `WS_OP_DESTROY` 100% 归还 64 MiB HPA。
- **受控跨 Workspace 指标通道与跨 VM / 跨 QEMU 实时增量同步（`hivebase::channel` + `service-net` + `chan_frame`）**：
  不同 Workspace 之间不存在任何共享可写物理页；同机跨 Workspace 通信经 HS 层 32B 有界邮箱环（`ws send / recv / chan`）完成，承载 `lore sync serve-ws / pull-ws` 实时增量同步；跨物理节点 / 跨 QEMU 实例则复用同一套 `chan_frame` 三阶段 BLAKE3 CAS 协议（`MSG_ADVERTISE -> MSG_WANT -> MSG_DELTA`），经本工作区常驻 `service-net`（`ETHERTYPE_LORE_SYNC = 0x88B6`）完成 `lore sync serve-net / pull-net` L2 实时增量同步。
- **零冗余只读包与服务共享**：所有 Workspace 在 G 阶段共享同一段只读物理缓存区（`0x8900_0000..0x8A00_0000`，权限 `R|X` 无 `W`），只读系统命令（`/bin`）、常驻/按需系统服务镜像（`system-services.bin`）与 Cordis 软件包代码在整机物理内存中仅驻留一份。

## 3. 物理内存布局（QEMU `virt` 512 MiB 基线）

| 物理地址区间（HPA） | 大小 | 归属与用途 |
|---|---|---|
| `0x8000_0000..0x8020_0000` | 2 MiB | M 态 RustSBI 固件区 |
| `0x8020_0000..0x8140_0000` | 18 MiB | HS 态 `boot` + `hivebase` 代码、每核 64 KiB 栈与 G 阶段页表池（`0x8120_0000` 起 64 组 × 32 KiB） |
| `0x8200_0000..0x8240_0000` | 4 MiB | 交互式工作区内核（2 MiB）与 `idle/PM/MM` 预重定位 4 KiB W^X 引导包 `boot-services.bin` 纯净模板镜像（HS 启动期冷拷贝） |
| `0x8400_0000..0x8500_0000` | 16 MiB | 动态 Workspace 物理内存池（低段，承接 `--compute` 计算工作区或交互工作区在线 `ws grow` 扩展帧） |
| `0x8500_0000..0x8700_0000` | 32 MiB | **Workspace A (`ws 0`)**（`0x8500_0000` 内核 + `0x8520_0000..0x8700_0000` 共 **15 个 2MiB 帧 = 30 MiB** 统一由 `service-mm` 管理 4 KiB 页帧与 2 MiB 块；在线 `ws grow` 可追加映射 GPA `0x8700_0000..0x8900_0000` 至最高 64 MiB） |
| `0x8700_0000..0x8900_0000` | 32 MiB | **Workspace B (`ws 1`)**（G 阶段将 GPA `0x8500_0000..0x8700_0000` 偏移映射至此，默认 `Standby` 按需实例化；同样支持在线扩缩容至 64 MiB） |
| `0x8900_0000..0x8A00_0000` | 16 MiB | **跨 Workspace 共享只读区**。含 `0x8900_0000` 初始化脚本、`0x8902_0000` 56 个 `/bin` PIE 镜像（`system-commands.bin`）、`0x8960_0000` Cordis 包目录（`U=0` 只读隔离）、`0x8980_0000` `service-hello` 演示载荷与 `0x89A0_0000..0x8A00_0000` 7 个系统服务 PIE 打包镜像（`system-services.bin`）。 |
| `0x8A00_0000..0x8C00_0000` | 32 MiB | Workspace A 独立块设备 RAM 区 |
| `0x8C00_0000..0x8E00_0000` | 32 MiB | Workspace B 独立块设备 RAM 区 |
| `0x8E00_0000..0x9FE0_0000` | 286 MiB | 动态 Workspace 物理内存池（高段，供多个动态交互式工作区 32 MiB RAM + 32 MiB 私有 RAMDISK、在线 `ws grow` 扩展帧及计算工作区分配与回收） |
| `0x9FE0_0000..0xA000_0000` | 2 MiB | QEMU 512 MiB 末端 DTB 保护帧 |

## 4. 确定性服务启动、服务监督树自愈与有序关机

系统启动不依赖任何槽位填充进程，确定性 PID 布局与监督层级清晰固定：

1. **内核引导创建（根账本持有者）**：
   - `0 = idle`（单页 4 KiB `RX` `@ 0x8520_0000`）；
   - `1 = service-pm`（4 KiB W^X PIE，根账本持有者，`boot-services.bin`）；
   - `2 = service-mm`（4 KiB W^X PIE，根账本持有者，统一接管 `0x8520_0000..0x8700_0000` 中已占用引导页之外的全部空闲 4 KiB 页与 2 MiB 帧）。
2. **PM 顺序编排与常驻服务监督树（`system-services.bin` `@ 0x89A0_0000`）**：
   - 拉起并监督 `3 = service-ipc-reg`（委托 `KCAP_MINT_GRANT`，自举加载 `"reg "` 指令契约表）；
   - 拉起并监督 `4 = service-store` 与 `5 = service-blk`，按 `WS_OP_DEV_INFO` FDT 分配结果经 `KCAP_DEV_MAP` 将 RAMDISK（`0x4200_0000`）与获配的 2×4 KiB VirtIO-blk MMIO 页（`0x40C0_0000`）私密映射进 `service-blk`，调用 `SYSCALL_IRQ(IRQ_OP_BIND)` 绑定对应两条 PLIC IRQ，建立扇区交换页并等待 `MAGIC_STORE_READY`，随后恢复冷重启持久化的 S2 `SystemPolicy` 与自定义 `.cap` 模板，并按 **ADR-T8** 在 VFS/Assembler 启动前检查并原子晋升、清空本地 `RecordKind::Blueprint = 7` 待生效下次启动蓝图（`ws blueprint`）；
   - 拉起并监督 `6 = service-vfs`（发布 `"vfs "`，挂载 `/` 当前分支、`/bin`、`/app`、`/deps`、`/tmp`、`/mnt` 等原生七根命名空间视图，补齐初始 `/data`、`/safe`）；
   - 拉起并监督 `7 = service-assembler` 完成初始 Cordis 包装配；
   - 拉起并监督常驻网络服务 `8 = service-net`（分配专用 2 MiB `NET_DMA_VA = 0x40A0_0000`；若当前工作区在 FDT 中获配 VirtIO-net，则私密映射 `NET_MMIO_VA = 0x40E0_0000`、绑定其 PLIC IRQ 并激活中断驱动 `CHANNEL_VIRTIO`，否则激活 `CHANNEL_SIMULATED`，发布 `"net "` 契约）；
   - 发布 `"pm  "` 指令契约并以分离内存模型 4 KiB W^X PIE 启动顶层交互会话 **`9 = /bin/shell`（`SHELL_PID = 9`，会话槽 0）**，经 `CMD_SHELL_INIT` 握手后输出简洁欢迎横幅并进入彩色交互提示符 `[ws0] / > `；普通用户进程、嵌套子 `/bin/shell`（会话槽 `1..=3`）与按需 `service-exec` 使用槽位 `10..=31`。
3. **服务监督树与顶层 Shell 会话自愈协议（F5 Part 3 + ADR-T6 + ADR-T9）**：
   - 当受监督服务 `PID 3..=8` 发生意外异常崩溃时，内核 `exit_process` 自动解绑其持有的全部外部 IRQ，`service-pm` 捕获 `MAGIC_DEATH`，对 `blk(5)` 或 `net(8)` 依据 FDT 分配表执行 VirtIO MMIO `REG_STATUS = 0` + `REG_QUEUE_PFN = 0` 静默复位，调用 `MM::CMD_RECLAIM` 零泄漏回收全部 4 KiB 页与私有 2 MiB 块，在**同一确定性 PID 槽位**重生（`generation` 递增使旧句柄立即返回 `Error::InvalidPid`），并重新完成 `(MMIO, DMA, IRQ)` 授权绑定与状态重握手。
   - 当用户在嵌套子 Shell 执行 `exit` 时仅退出当前子会话并归还其独立 2 MiB 工作块，返回父会话且父会话 `cwd` 与 `Session Overlay` 完好无损；当顶层交互 Shell（`SHELL_PID = 9`）因 `exit` 或异常退出且未处于整机关机态时，`service-pm` 回收旧会话并在 `SHELL_PID` 自动自愈重拉全新顶层 Shell 会话，绝不误触发工作区或整机关机。
4. **全机多 Workspace 协同优雅下电（`poweroff` / `/bin/shutdown [-P]` / `Ctrl-] P`，ADR-T6）**：仅当顶层会话执行内建 `poweroff`、封存 `/bin/shutdown` 或用户按下全局热键 `Ctrl-] P` 时，系统先刷写脏 `.history` 并经 `WS_DESTROY_POWEROFF_ALL` 通知 `hivebase` 进入全机排空态——自动终结无盘计算/检疫工作区、解冻并唤醒全部后台交互工作区（`ws 0..7`）在 4 核上并行排空会话与作业，按逆依赖顺序驱动常驻服务下线（含 `service-net` 静默 VirtIO-net DMA、`service-vfs` 同步关闭全部 `FdTable` 与卸载挂载表、`service-blk` 发送 `VIRTIO_BLK_T_FLUSH` 硬件刷盘并复位 VirtIO-blk DMA），待全部存活交互工作区汇合退出（带 3s 防死锁兜底）后由 `hivebase` 停靠副核并调用 `SBI SRST` 下电。
