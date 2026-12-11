# 整体分层与 Workspace 架构

## 1. 四特权级硬件分层

ScriptOS 利用 RISC-V H 扩展将系统拆分为职责严格的四层：

```mermaid
flowchart TD
    subgraph VU["VU 态：全 4KiB W^X PIE 用户态服务与应用 (54 个 PIE)"]
        APPS["/bin/shell (PID 9)、全部 45 个原生命令（含 kill、top、edit、more、dmesg、df/which/free/uptime/uname）、PIE ELF 与 .wasm 载荷"]
        SVCS["根账本服务 PM(1) + 统一页帧 MM(2) | 受监督服务树：IPC-Reg(3) / Store(4) / Blk(5) / VFS(6) / Assembler(7) / Net(8) + 按需 Exec"]
    end
    subgraph VS["VS 态：sos-kernel（极简微内核，25 个系统调用）"]
        KRN["Sv39 2MiB+4KiB W^X 页表 | 32 槽注意力调度 + IPC 权重继承 | 流式环形管道 | 防 ABA 能力句柄 IPC | Death Watcher"]
    end
    subgraph HS["HS 态：hivebase（虚拟化资源底座）"]
        HB["DTB 内存发现 | hgatp G 阶段隔离 + 在线扩缩容 | 4 核对称注意力 SMP 调度 | PLIC UART0 IRQ 10 + Tickless wfi | 跨 Workspace 受控通道"]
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
- **HS 态（`hivebase`）**：管理整机物理内存（2MiB 帧/区域池）、`hgatp` Sv39x4 两级地址转换、交互式工作区在线扩缩容动态页映射（`WS_OP_GPA_TO_HPA(25)`，允许 `ws 0..7` 在线 `ws grow` / `ws shrink` 扩缩 `0x8700_0000..0x8900_0000` `+32 MiB` 区间至最高 `64 MiB`）、跨 Workspace 只读包与服务缓存共享、**4 核全对称无绑定注意力加权 `vtime` SMP 调度**（受 `scx_rust_scheduler` 启发：全局 `HS_LOCK` 认领池、前台聚焦权重 `>= 400`、后台交互 `nvcsw` 短脉冲平滑加权、计算工作区权重 `50`、竞争自适应时间片、跨核工作窃取、`hfence.gvma + hfence.vvma` TLB 一致性，以及 `WS_OP_SET_WEIGHT(23)` / `WS_OP_SCHED_INFO(24)` 控制与遥测）、**PLIC UART0 RX 硬件中断（IRQ 10）与全链路 Tickless `wfi`/IPI 低功耗休眠**（16550A `IER_RDI` 中断到达时自动唤醒阻塞于串口的前台 Guest 并重编程 `stimecmp`，4 核 QEMU 稳态空闲功耗实测仅 **~0.05% CPU**，`ws irqs` 实时观测中断计数）、每 Workspace 自定义 ASCII 名称（`WS_OP_SET_NAME(21)` / `WS_OP_GET_NAME(22)`）、每 Workspace 4 KiB 虚拟控制台环形缓冲（`vcon`，`WS_OP_VCON_DUMP(17)`）、每 Workspace 16 KiB `dmesg` 环形日志缓冲（`klog`，`WS_OP_KLOG_WRITE(19)` / `WS_OP_KLOG_DUMP(20)`）、64 B 前台 UART RX 环、每工作区 `Ctrl-C` (`0x03`) 原子中断标志（`WS_OP_TAKE_INTR(18)`）、全局 `Ctrl-]` (`0x1D`) 前缀热键（`Ctrl-] 0..7` 锁外瞬时切屏、`Ctrl-] l` 工作区摘要、`Ctrl-] Ctrl-]` 字面 `0x1D`），以及受控的跨 Workspace 指标邮箱通道。
- **VS 态（`sos-kernel`）**：定位为**最小 CPU 驱动**。仅依赖 `shared`，提供 **25 个**正交机制系统调用（控制台 I/O 与 Tickless 阻塞唤醒、让出/定时休眠、40B IPC 与防 ABA 能力句柄铸造/发送/单调收窄转授/销毁、进程创建/原子启动/中止回收/退出、2MiB 块与 4KiB W^X 页映射/解映射、Death Watcher、单调时钟、Workspace 转发、K2 缺页挂起回复 `SYSCALL_FAULT_REPLY(21)`、S3 零分配进程遥测 `SYSCALL_PROC_METRICS(22)`、受限系统服务日志通道 `SYSCALL_KLOG(23)`、进程级注意力权重设置/查询 `SYSCALL_PROC_ATTENTION(24)` 与内核流式环形管道 `SYSCALL_PIPE(25)`），支持 `MAX_PROCS = 32` 进程槽、512 槽 IPC 消息池、192 槽 L0 页表池与 8 槽 × 4 KiB 环形流式管道（`Error::BrokenPipe = 11`），内置进程级注意力加权 `vtime` 调度器（`WEIGHT_PROC_FG = 400`、`WEIGHT_PROC_NORMAL = 100`、`WEIGHT_PROC_BG = 50`）与同步 IPC 权重继承（前台客户端向系统服务发起阻塞 IPC 时临时传递高注意力权重）；不解析 ELF/WASM、不分配物理页、不认识文件系统或网络协议。
  - **最小根账本能力（`kernel_caps`）与根服务故障停机保护**：内核引导期仅直接启动 **2 个**根账本服务（来自预重定位 4 KiB W^X `boot-services.bin`）——`PM(1)` 持有 `KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`，`MM(2)` 持有 `KCAP_MAP | KCAP_MINT_GRANT`（`0 = idle` 仅占 `0x8520_0000` 单页 4 KiB `RX` 页）；`PM(1)` 在启动或监督重启 `service-ipc-reg(3)` 时显式向其委托 `KCAP_MINT_GRANT`，所有其余运行期服务与用户进程（`pid >= 4`）恒保持 `kernel_caps == 0`。若根账本持有者 `PID 1` 或 `PID 2` 在正常有序关机之外意外终止，微内核立即输出 `[sos-kernel] FATAL: root service pid <1|2> terminated unexpectedly — halting workspace` 并停机隔离该工作区，绝不带残缺根账本盲跑。
  - **硬件设备、块内存与包目录私密隔离**：所有用户进程页表根均不链接 MMIO L1 表（`root[0] = 0`），共享内核 L1 表（`root[2]`）仅包含内核自身（`U=0`）、包目录槽 `0x8960_0000`（`U=0` 只读）、系统服务镜像包 `0x89A0_0000`（`U=0` 只读）与其余共享只读缓存（`U=1` 只读），彻底取消默认的全局 `U=1` MMIO（`0x1000_0000..0x1020_0000`）、RAMDISK（`0x8A00_0000..0x8C00_0000`）与包目录暴露。仅持有 `KCAP_DEV_MAP` 的 `PM` 可向对应系统服务私有虚拟地址空间映射非可执行窗口：`service-blk` 独享 `RAMDISK_VBASE = 0x4200_0000`（32 MiB）与 `BLK_MMIO_VA = 0x40C0_0000`（2×4 KiB VirtIO-blk 页），`service-net`（仅 `ws 0`）独享 `NET_MMIO_VA = 0x40E0_0000`（1×4 KiB VirtIO-net 页），`PM`/`IP`/`ST`/`VFS`/`ASM` 及运行 `/pkg` WASM 时的瞬态 `service-exec` 独享包目录只读映射 `CACHE_VA = 0x4100_0000`（`0x8960_0000`），`PM` 独享系统服务镜像只读映射（`0x89A0_0000`）；QEMU 16550 UART 页（`0x1000_0000`）永不允许以 `U=1` 映射入任何用户进程。详见[驱动接口规范与通道治理](driver-interface.md)。
- **VU 态（`sos-services` + `apps`）**：**全部 9/9 个系统服务与全部 45/45 个 `/bin` 系统命令（共 54 个二进制）均运行在各自独立的 4 KiB W^X Sv39 用户地址空间中**（`R|X` 代码页、`R` 只读数据/启动页、`R|W` 数据页、初始 2×4 KiB = 8 KiB K2 弹性栈按需扩容至 64 KiB + 永久未映射硬件 Guard Page `0x402E_F000`，彻底告别 2 MiB `RWX` 平铺服务镜像）。`service-mm`（PID 2）作为统一 4 KiB 页帧与 2 MiB 块分配器统一管理 `0x8520_0000..0x8900_0000` 全部动态物理帧（默认 `32 MiB` 配额下 `15 × 2 MiB = 30 MiB`，在线 `ws grow` 至 `64 MiB` 时扩展至 `31 × 2 MiB = 15,872 × 4 KiB` 页，零永久碎片，并通过 `CMD_MM_SHRINK(11)` 协同安全在线缩容）。`service-pm`（PID 1）对常驻服务 `ipc-reg(3)`、`store(4)`、`blk(5)`、`vfs(6)`、`assembler(7)` 与 `net(8)` 实施确定性**服务监督树（Supervision Tree）**故障隔离与自愈重启。

## 2. Workspace 核心抽象与 4 核对称注意力 SMP 模型

在 ScriptOS 中，**Workspace 是计算、存储视图、权限边界与资源配额的第一抽象**，传统的“虚拟机”与“轻量计算沙盒”统一在同一组契约之下：

- **全核对称无绑定、在线扩缩容与注意力加权调度**：
  - **一等交互式 Workspace（`ws 0`、`ws 1` 及默认 `ws create [name]` 动态创建的 `ws 2..7`）**：拥有独立 `hgatp` 根页表、独立 `sos-kernel` 实例、完整受监督服务栈与独立 32 MiB 块设备 RAMDISK，支持自定义 ASCII 名称（`ws rename <id|name> <new>`）、**在线动态扩缩容**（`ws grow <id|name> <n>` 按 2 MiB 步进在线扩容至最高 `64 MiB`，`service-mm` 即时感知新增物理帧；`ws shrink <id|name> <n>` 由 `PM` 与 `MM::CMD_MM_SHRINK` 校验高段页帧空闲后安全归还底座）、在线注意力权重调节（`ws attention <id|name> <high|normal|low|1..10000>`）以及 HiveBase 全局 `Ctrl-]` (`0x1D`) 热键。启动期 `hivebase` 仅需在 `0x8200_0000..0x8240_0000` 备份 **4 MiB** 纯净内核与引导根服务模板镜像（`sos-kernel` + `boot-services.bin`，较旧平铺布局节省 10 MiB 保留内存）；`ws 1` 默认处于 `Standby` 态，`ws create` 优先激活 `ws 1`（初始 `Frozen`），其后动态为 `ws 2..7` 分配 32 MiB Guest RAM + 32 MiB 私有 RAMDISK（划分为 8 MiB `DISK_RAM` 与 24 MiB Lore CAS `DISK_STORE`）。全部交互式工作区无核绑定，可在任意在线 hart（Hart 0..3）上并行执行与工作窃取；切离的非 `daemon` 工作区自动进入 `Frozen` 状态（跨全部 4 核严格 0 CPU 时间片、0 宿主定时器中断），配合 PLIC UART0 RX 硬件中断与 Tickless `wfi` 实现 4 核稳态空闲 **~0.05% CPU**。
  - **并行计算 Worker（`ws create --compute [name]`）**：显式以 `WS_CREATE_COMPUTE(1)` 创建的 2 MiB 无 MMIO 轻量计算工作区（默认权重 50），支持弹性扩缩容（`grow` / `shrink` / `quota`）与显式冻融（`freeze` / `thaw` / `daemon`），与交互工作区共用统一 4 核对称调度池。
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
| `0x8900_0000..0x8A00_0000` | 16 MiB | **跨 Workspace 共享只读区**。含 `0x8900_0000` 初始化脚本、`0x8902_0000` 45 个 `/bin` PIE 镜像（`system-commands.bin`）、`0x8960_0000` Cordis 包目录（`U=0` 只读隔离）、`0x8980_0000` `service-hello` 演示载荷与 `0x89A0_0000..0x8A00_0000` 7 个系统服务 PIE 打包镜像（`system-services.bin`）。 |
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
   - 拉起并监督 `4 = service-store` 与 `5 = service-blk`，经 `KCAP_DEV_MAP` 将 RAMDISK（`0x4200_0000`）与 2×4 KiB VirtIO-blk MMIO 页（`0x40C0_0000`）私密映射进 `service-blk`，建立扇区交换页并等待 `MAGIC_STORE_READY`，随后恢复冷重启持久化的 S2 `SystemPolicy` 与自定义 `.cap` 模板；
   - 拉起并监督 `6 = service-vfs`（发布 `"vfs "`，挂载 `/` 当前分支与只读 `/bin`，补齐初始 `/data`、`/safe`）；
   - 拉起并监督 `7 = service-assembler` 完成初始 Cordis 包装配；
   - 拉起并监督常驻网络服务 `8 = service-net`（分配专用 2 MiB `NET_DMA_VA = 0x40A0_0000`；`ws 0` 私密映射 `NET_MMIO_VA = 0x40E0_0000` 并默认激活 `CHANNEL_VIRTIO`，`ws >= 1` 默认激活 `CHANNEL_SIMULATED`，发布 `"net "` 契约）；
   - 发布 `"pm  "` 指令契约并以分离内存模型 4 KiB W^X PIE 启动 **`9 = /bin/shell`（`SHELL_PID = 9`）**，输出简洁 2 行欢迎横幅并进入彩色交互提示符 `[ws0] / > `；用户进程与按需 `service-exec` 使用槽位 `10..=31`。
3. **服务监督树故障自愈协议（F5 Part 3）**：
   当受监督服务 `PID 3..=8` 发生意外异常崩溃（如页违例或故障注入 `caps supervise-fault <reg|store|blk|vfs|asm|net>`）时，`service-pm` 捕获 `MAGIC_DEATH`：
   - 若目标为 `blk(5)` 或 `net(8)`，先对私有 VirtIO MMIO 执行 `REG_STATUS = 0` + `REG_QUEUE_PFN = 0` 硬件静默复位；
   - 调用 `MM::CMD_RECLAIM` 零泄漏回收故障实例名下全部 4 KiB 页（含按需生长的弹性栈页）与私有 2 MiB 块；
   - 从只读 `system-services.bin` 将对应 4 KiB W^X PIE 重新装载入**同一确定性 PID 槽位**（微内核自动递增该槽 `generation`，所有指向旧实例的能力句柄立即因代数失配失效并返回 `Error::InvalidPid`）；
   - 重新装配 `KCAP_MINT_GRANT`（`ipc-reg`）或 `KCAP_DEV_MAP` 私有窗口并执行状态重握手（`ipc-reg` 重建全部在线服务契约与活跃 Cordis 包图并重推 `allow_experimental`；`store` 从持久 Lore 扇区重挂载活跃分支；`vfs` 重挂载已提交分支 tip 并丢弃未提交 Overlay/tmpfs 脏草稿，输出明确审计日志），恢复后记录 `[service-pm][supervise] service pid <N> (<name>) recovered (respawn #<k>)`。
4. **有序关机级联**：用户在 Shell 执行 `exit` 后，`service-pm` 置位有序关机状态、回收剩余后台作业与 `SHELL_PID(9)` 的 4 KiB 页及数据面块，按逆依赖顺序通知常驻服务 `8..=2` 有序退出，最后由内核经 `SRST` 请求 `hivebase` 安全停靠全部 4 核并整机关机。
