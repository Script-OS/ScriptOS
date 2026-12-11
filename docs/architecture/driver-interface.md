# 用户态驱动接口规范与通道治理（K4）

ScriptOS 的设备驱动全部以独立 **VU 用户态 4 KiB W^X PIE 服务进程**运行，在微内核零设备驱动代码的前提下，通过硬件 Sv39 窄映射隔离、静态 `DriverContract` 描述符、`service-pm` 服务监督树故障自愈与 `service-ipc-reg` 运行时接口通道治理实现稳定的驱动演进边界。

---

## 1. 静态驱动契约（`DriverContract`）

`crates/sos-services/src/schema.rs` 中的 `DRIVER_CONTRACTS` 作为单一编译期事实源（纯 `const`，零堆分配）声明所有受管用户态设备驱动的版本、设备资源边界与指令契约：

| 驱动服务 | 注册键 (`ServiceName`) | 契约版本 | 私有 MMIO 页 | RAMDISK 块 | 专用 DMA 块 | 内核授权边界 | 部署与监督形态 |
|---|---|---|---|---|---|---|---|
| `service-blk` | `"blk "` (`NAME_BLK`) | `v1.0` | `2 × 4 KiB` (`BLK_MMIO_VA = 0x40C0_0000`，FAT + Lore) | `16 × 2 MiB` (`RAMDISK_VBASE = 0x4200_0000`) | `0`（VirtIO 环位于 W 块） | `KCAP_DEV_MAP(PM)` | 常驻受监督 PIE（PID 5） |
| `service-net` | `"net "` (`NAME_NET`) | `v1.0` | `1 × 4 KiB` (`NET_MMIO_VA = 0x40E0_0000`，`ws 0` VirtIO-net) | `0` | `1 × 2 MiB` (`NET_DMA_VA = 0x40A0_0000`) | `KCAP_DEV_MAP(PM)` | 常驻受监督 PIE（PID 8） |

### 1.1 `KCAP_DEV_MAP` 硬件隔离与监督复位不变量

1. **零默认设备暴露**：所有用户进程 Sv39 页表根 `root[0] = 0`，不挂载全局 MMIO 或 RAMDISK 映射；普通进程直访 `0x1000_0000` 或 `0x8A00_0000` 立即触发硬件 `scause=13` 载入页异常并被隔离回收。
2. **仅 `PM` 私密窄映射**：微内核 `mmu::gpa_valid` / `mmu::gpa_page_valid` 强制仅持有 `KCAP_DEV_MAP` 的引导期根服务（`PM = PID 1`）可映射非可执行（`!X`）设备 MMIO 页与 RAMDISK 区块；驱动进程自身 `kernel_caps == 0`，无法自行扩展映射。其中 `ws 0` 为常驻 `service-net` 映射 VirtIO-net MMIO（默认激活 `CHANNEL_VIRTIO`），`ws >= 1` 不映射网络 MMIO（默认激活 `CHANNEL_SIMULATED`）。
3. **UART 永久隔离**：QEMU 16550 UART 物理页（`0x1000_0000`）在微内核层永久禁止以 `U=1` 映射入任何用户进程（包括 `PM` 自身）。
4. **控制面与数据面分离**：IPC 仅承载定长元数据；块读写与网络帧收发统一经 `service-mm::CMD_MAP` 共享块或 `PM` 预映射数据面窗口搬运，禁止以 IPC 消息流冒充大块数据面。
5. **监督重启前 VirtIO MMIO 静默复位**：当 `service-blk` 或 `service-net` 异常终止触发 `service-pm` 监督重启时，`PM` 在清零/回收 DMA 缓冲之前先行向对应 VirtIO legacy MMIO 写入 `REG_STATUS = 0` 并对所有队列写入 `REG_QUEUE_PFN = 0`（配合驱动 `init()` 队列清零与内存屏障），确保 QEMU 释放旧 vring 游标且零残留 DMA 写回污染，随后以递增进程代数原槽位重生并重新注册契约。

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
3. **在线可观测**：`ps ipc` 实时展示每个已发布服务（共 7 个在线服务：`reg`、`stor`、`blk`、`vfs`、`mm`、`net`、`pm`）的指令签名、通道标签（`[stable]` / `[depr]` / `[exp]`）与全部静态 `DriverContract` 资源契约摘要：
   ```text
   drivers: blk v1.0 (mmio=2p ramdisk=16b), net v1.0 (mmio=1p dma=1b)
   ```
