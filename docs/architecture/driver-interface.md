# 用户态驱动模型、FDT 拓扑发现与中断治理（K4 + ADR-T9）

ScriptOS 的设备驱动全部以独立 **VU 用户态 4 KiB W^X PIE 服务进程**运行，在微内核零设备驱动代码、零 `/dev/*` 或 `/proc/*` 伪文件（ADR-T4）的前提下，通过 `hivebase::fdt` 全量硬件拓扑发现、四级外部中断投递（`PLIC -> HVIP.VSEIP -> SYSCALL_IRQ(26) -> VU Driver`）、硬件 Sv39 窄映射隔离、静态 `DriverContract` 描述符、`service-pm` 服务监督树故障自愈与 `service-ipc-reg` 接口通道治理实现完整的用户态驱动闭环。

---

## 1. 静态驱动契约（`DriverContract`）与 FDT 动态设备装配

`crates/sos-services/src/schema.rs` 中的 `DRIVER_CONTRACTS` 作为单一编译期事实源（纯 `const`，零堆分配）声明所有受管用户态设备驱动的版本、设备资源边界与指令契约：

| 驱动服务 | 注册键 (`ServiceName`) | 契约版本 | 私有 MMIO 页 | RAMDISK 块 | 专用 DMA 块 | 内核授权边界 | 部署与监督形态 |
|---|---|---|---|---|---|---|---|
| `service-blk` | `"blk "` (`NAME_BLK`) | `v1.0` | `2 × 4 KiB` (`BLK_MMIO_VA = 0x40C0_0000`，FAT + Lore) | `16 × 2 MiB` (`RAMDISK_VBASE = 0x4200_0000`) | `0`（VirtIO 环位于 W 块） | `KCAP_DEV_MAP(PM)` + `SYSCALL_IRQ` | 常驻受监督 PIE（PID 5） |
| `service-net` | `"net "` (`NAME_NET`) | `v1.0` | `1 × 4 KiB` (`NET_MMIO_VA = 0x40E0_0000`，按 FDT 分配 VirtIO-net) | `0` | `1 × 2 MiB` (`NET_DMA_VA = 0x40A0_0000`) | `KCAP_DEV_MAP(PM)` + `SYSCALL_IRQ` | 常驻受监督 PIE（PID 8） |

### 1.1 FDT 全量发现、四级中断路由与监督复位不变量（ADR-T9）

1. **HS 态零堆 FDT 硬件发现与确定性分配（`hivebase::fdt`）**：启动期一次扫描 DTB 识别 CPU 核数、`timebase-frequency`、物理内存、PLIC、UART0 与全部 `virtio,mmio` 槽位，结合实机 MMIO 头探测过滤空槽位并按 `mmio_base` 升序归一化（消除 QEMU `virt` 逆序生成节点导致的槽位漂移），按确定性策略将 `[FAT, CAS]` VirtIO-blk 对与 VirtIO-net 分配至对应交互式 Workspace，通过 `WS_OP_DEV_INFO(26)` 向持有 `KCAP_PROC` 的 `service-pm` 暴露只读拓扑与实时 PLIC 中断计数。
2. **零默认设备暴露与仅 `PM` 私密窄映射**：所有用户进程 Sv39 页表根 `root[0] = 0`，普通进程直访 MMIO 或 RAMDISK 立即触发页异常。`service-pm` 启动驱动时动态查询 `WS_OP_DEV_INFO`，仅将分配给当前 Workspace 的设备物理页映射至 `BLK_MMIO_VA` / `NET_MMIO_VA` 并调用 `SYSCALL_IRQ(26, IRQ_OP_BIND)` 将对应 PLIC IRQ 绑定至驱动 PID；未获配物理网卡的工作区自动启用 `CHANNEL_SIMULATED`。
3. **四级无轮询外部中断投递与防风暴遮罩**：外设触发中断后经 `PLIC Claim (HS) -> 原子遮罩该 IRQ 源并置位 WS_PENDING_IRQS + 注入 HVIP.VSEIP -> sos-kernel INTR_CAUSE_VSEXT(9) (VS) 唤醒 BlockedIrq 驱动进程 -> 驱动写 VirtIO InterruptACK 并调用 SYSCALL_IRQ(IRQ_OP_ACK) -> WS_OP_IRQ_ACK(28) 解除 PLIC 遮罩`。`service-blk` 与 `service-net` 在 VirtIO 队列等待及网络休眠步进中均使用带超时底线的 `irq_wait`，彻底消除忙等空转。
4. **UART 与 HS 独占中断永久隔离**：QEMU 16550 UART 物理页（`0x1000_0000`）永久禁止以 `U=1` 映射入任何用户进程，且 HS 独占的 UART0 `IRQ 10` 在内核与底座双层拒绝任何客户机 `IRQ_OP_BIND`（返回 `Error::InvalidArg`，由 `caps check` 实机对抗验证）。
5. **控制面与数据面分离**：40B IPC 仅承载定长控制元数据；块读写与网络帧收发统一经共享块或预映射 DMA 数据面窗口搬运。
6. **崩溃自动解绑与监督重绑自愈**：驱动进程退出或异常崩溃时，`sos-kernel::proc::exit_process` 自动解绑其名下全部 IRQ 并清理挂起状态；`service-pm` 在重拉 `service-blk` 或 `service-net` 前先据 FDT 分配表对目标 VirtIO MMIO 执行 `REG_STATUS = 0` + `REG_QUEUE_PFN = 0` 静默复位，清零 DMA 块，原 PID 槽位重生（`generation` 递增）并重新执行 `(MMIO, DMA, IRQ)` 映射与 `irq_bind`。

### 1.2 驱动操作集

- **`blk` (`BLK_OPS`)**：
  - `read(blk->u64)[stable]`（`CMD_READ = 1`）：按块号与 `disk_id` 读取 512B 扇区至客户端共享块；`disk_id = 1` 仅授权 `VFS_PID`，`disk_id = 2`（Lore 卷）经独立共享页仅授权 `ST_PID`。
  - `writ(blk->u64)[stable]`（`CMD_WRITE = 2`）：将客户端共享块 512B 写回目标块设备，同源鉴权。
  - `size(u32->u64)[stable]`（`CMD_SIZE = 3`）：按 `disk_id` 查询扇区总数与扇区字节数（支持 `call blk size <disk_id>`）。
  - `sz0(u32->u64)[depr]`（`CMD_SIZE = 3`，`InterfaceChannel::Deprecated`）：`blk.size` 的废弃别名，仍可执行但触发废弃审计日志。
  - `xdbg(u32->u64)[exp]`（`CMD_SIZE = 3`，`InterfaceChannel::Experimental`）：实验性块诊断入口，默认策略下被 `service-ipc-reg` 拒绝并返回 `Error::CapDenied`。
- **`net` (`NET_OPS`)**：
  - `send(blk->u64)[stable]`（`CMD_SEND = 1`）：将客户端共享块帧送入当前活跃渠道（`virtio` / `simulated`）TX（承载 `run net` 与跨 QEMU `lore sync serve-net / pull-net` L2 同步帧）。
  - `recv(blk->u64)[stable]`（`CMD_RECV = 2`）：非阻塞接收 L2 帧至客户端共享块缓冲。
  - `metr(void->u64)[stable]`（`CMD_METRICS = 3`）：读取当前渠道吞吐（`throughput_bps`）、收发字节与帧计数（`netstat` 随时可查）。
  - `swch(u64->st)[stable]`（`CMD_SWITCH = 4`）：运行期无感热切换底层网络驱动渠道。

---

## 2. 接口生命周期通道（`InterfaceChannel`）

为在不膨胀 8 字节 `OpcodeSpec` 线协议的前提下支持接口灰度演进与平滑废弃，`InterfaceChannel` 压缩编码于 `OpcodeSpec.arg_kind` 的高 2 位（`bits 6..=7`），低 6 位（`0x3F`）保留基础参数类型标签：

| 通道枚举 | 位值 (`arg_kind >> 6`) | 展示标签 | 默认运行时行为（`service-ipc-reg`） |
|---|---|---|---|
| `InterfaceChannel::Stable` | `0` | `[stable]` | 默认放行，向调用方转授 `HANDLE_RIGHT_SEND` 句柄 |
| `InterfaceChannel::Experimental` | `1`（及未定义保留值 `3` 按 fail-closed 处理） | `[exp]` | 默认**阻断**：打印 `[service-ipc-reg][experimental] <svc>.<op> blocked (policy off)` 并返回 `Error::CapDenied`；仅在 S2 `SYSTEM` 策略显式开启后放行 |
| `InterfaceChannel::Deprecated` | `2` | `[depr]` | 允许继续执行，但每次绑定解析均打印 `[service-ipc-reg][deprecated] <svc>.<op> is deprecated` 以便迁移追踪 |

---

## 3. S2 × K4 受控准入治理

实验性接口开关纳入 Phase 2.2 S2 受控 `SYSTEM` 配置门禁，维持运行期零 `sudo`/`su`/`setuid` 与零 `kernel_caps` 提权不变量：

1. **单一事实源**：`cap_policy::SystemPolicy.allow_experimental` 默认为 `false`（`off`），随 `CMD_SYSTEM_POLICY` 回复的 `[16..20]` 暴露给 `caps system status`。
2. **单次审计凭证变更**：仅封存 `/bin/caps` 可执行 `caps system set-experimental <on|off>`，流程为申请单次 5 秒有效 `SYS_OP_SET_EXPERIMENTAL(4)` 凭证 → `CMD_SYSTEM_REQUEST` 核销并输出 `[service-pm][audit] system allow_experimental <old> -> <new>` → `PM_PID` 向 `IP_PID` 发送 `reg_protocol::CMD_SET_EXPERIMENTAL(12)` 同步生效（`service-ipc-reg` 严格校验 `sender == PM_PID`，非 `PM` 调用一律返回 `Error::CapDenied`；`service-ipc-reg` 被监督重启后，`PM` 自动重新推送当前 `allow_experimental` 策略）。
3. **在线可观测（`ps ipc` 与 `/bin/lsdev`）**：
   - `ps ipc` 实时展示全系统 7 个在线服务（`reg`、`stor`、`blk`、`vfs`、`mm`、`net`、`pm`）的指令签名、通道标签（`[stable]` / `[depr]` / `[exp]`）与静态 `DriverContract` 资源契约摘要：
     ```text
     drivers: blk v1.0 (mmio=2p ramdisk=16b), net v1.0 (mmio=1p dma=1b)
     ```
   - 封存只读诊断工具 **`/bin/lsdev [-v]`**（第 52 个 `/bin` PIE）经 `service-pm::CMD_DEV_LIST(0x1E)` 结构化查询 FDT 平台摘要、每台硬件外设的 MMIO 基址/尺寸、PLIC IRQ 号、归属（`hs` / `ws<N>` / `unassigned`）、绑定的用户态驱动进程（如 `blk(pid=5)`、`net(pid=8)`）及实时 PLIC 硬件中断计数，输出纯文本表格可直接接入流式管道（如 `lsdev | grep virtio-blk`），全程不引入任何 `/dev/*` 或 `/proc/*` 伪文件。
