# `crates/` —— Cargo Workspace 成员说明

ScriptOS 的 Rust crate 按硬件特权级（HS / VS / VU）、应用 SDK 与纯算法库划分。核心算法与数据结构可在宿主端用 `cargo test` 验证（当前共 **417 项**宿主单测，0 失败，0 警告）。

## 成员总览

| Crate | 运行特权级 | 环境边界 | 核心职责 |
|---|---|---|---|
| `boot` | HS | `riscv64` `no_std` | HS 态汇编入口（`0x8020_0000`），完成 128 KiB 启动栈 + 4 × 64 KiB 副核栈初始化、4 核分流并移交 `hivebase`；附带 `run.sh` 构建/双冷启动验收脚本与 `test-udp-sync.sh` 双 4 核 QEMU 跨机 UDP 同步实测脚本 |
| `hivebase` | HS | `no_std`（宿主可单测） | 虚拟化资源底座（512 MiB 物理池）：`fdt` 零堆硬件拓扑全量发现（`WS_OP_DEV_INFO(26)`）、每工作区严格 `hgatp` Sv39x4 G 阶段外设窄映射与销毁前设备静默复位、交互式工作区在线扩缩容与 `WS_OP_GPA_TO_HPA(25)` 查询、4 MiB 纯净引导模板（`0x8200_0000..0x8240_0000`）、共享只读包与服务缓存、**4 核全对称无绑定注意力加权 `vtime` SMP 调度**（支持 `WS_OP_SET_WEIGHT(23)` / `WS_OP_SCHED_INFO(24)`、工作窃取、跨核 TLB 一致性）、**PLIC UART0 RX 与 VirtIO 外设四级无轮询硬件中断路由（`WS_OP_IRQ_CONSUME(27)` / `WS_OP_IRQ_ACK(28)`）及 Tickless `wfi`/IPI 低功耗休眠（4 核空闲实测 ~0.05% CPU）**、动态多交互 Workspace（`ws create [name]`）+ 并行计算 worker（`ws create --compute [name]`）、每工作区 ASCII 命名（`WS_OP_SET_NAME`/`WS_OP_GET_NAME`）、全局 `Ctrl-]` (`0x1D`) 前缀切屏/摘要热键、W4 后台自动冻结、每工作区 4 KiB 虚拟控制台（`vcon` + `ws logs`）、每工作区 16 KiB `dmesg` 环形日志（`klog`）、前台切屏代际（`FG_EPOCH`）、`Ctrl-C` 串口分发及 32B 跨 Workspace 指标邮箱通道（`channel`） |
| `sos-kernel` | VS | `riscv64` `no_std` | 极简微内核（`0x8500_0000`）：Sv39 2MiB/4KiB 分页（强制硬件 W^X、K2 弹性栈缺页上调与 Guard Page、设备与包目录硬件隔离）、**32 槽（`MAX_PROCS = 32`）**带代数的 VU 进程表与引导根服务（`PM=1`/`MM=2`）最小 `kernel_caps` 及异常停机保护、**进程级注意力加权 `vtime` 调度与同步 IPC 权重继承**（`SYSCALL_PROC_ATTENTION(24)`）、**内核 8 槽 × 4 KiB 环形流式管道**（`SYSCALL_PIPE(25)` + `Error::BrokenPipe`）、**用户态外设中断绑定与唤醒**（`SYSCALL_IRQ(26)`）、`Suspended -> Ready` 原子装载与非根进程中止回收、防 ABA 轻量能力句柄 IPC、512 槽弹性消息池、Tickless VS 态 `wfi` 阻塞唤醒、受限系统服务日志通道 `SYSCALL_KLOG(23)`、全局 `Ctrl-C` 转发、S3 零分配进程遥测与 Death Watcher（共 **26 个**最小机制系统调用） |
| `shared` | VS / VU | `no_std`（宿主可单测） | 内核、底座与用户态之间的最小 ABI 契约：26 个系统调用号、`MAX_PROCS = 32`、`MAX_IRQS = 64`、页权限位、能力句柄权限位、`Error` 错误码（含 `BrokenPipe = 11`）、40B `Message` 布局、流式管道句柄与 16 KiB `stdout` / 48 KiB `stdin` 共享窗口，以及 Workspace 操作码（`WS_OP_LIST(0)..=WS_OP_IRQ_ACK(28)`）与 `dev_info` 拓扑编码 |
| `sos-app` | VU / WASM | `no_std` | 同源 PIE ELF 与 WASM 的入口、参数、环境、流式管道/捕获标准流与 `is_stdout_captured`、VFS 文件与同步标记操作（`set_sync_class` / `get_sync_class`）、单调时钟、主动让出/等待与 Workspace 邮箱 |
| `sos-services` | VU | `no_std`（库可宿主单测） | **全部 9 个 4 KiB W^X PIE 用户态系统服务**（根账本持有者 `service-pm(1)` 与统一 4 KiB 页帧 / 2 MiB 块及显式物理内存承诺账本 `service-mm(2)` 打包于 `boot-services.bin`；受 `PM` 服务监督树守护并支持故障自愈重生的常驻 `service-ipc-reg(3)`、`service-store(4)`、`service-blk(5)`、`service-vfs(6)`、`service-assembler(7)`、`service-net(8)` 及按需 WASM 执行器 `service-exec` 打包于 `system-services.bin` `@ 0x89A0_0000`）与 `action_view`（`ADR-T3` 四命名空间与 16 槽命令视图 + `ADR-T2` `/deps` 直接依赖编解码）、`endpoint` / `grant`（`ADR-T4` 代际句柄与 `ADR-T5` 作用域化 `GrantTable`）、`aslr`（`ADR-T7` 4 KiB PIE 地址随机化）、`ws_env`（`ADR-T1` 三层版本化环境变量）、`elf`、`service_image`、`system_image`、`wasm`、`wasm_wasi`、`ansi_fb`、`cordis`、`cap_policy`（含 `ADR-T8` `BlueprintWire`）、`chan_frame`、`schema`（含 `DriverContract` 与 `ARG_INLINE_VOID`）纯逻辑模块 |
| `apps` | VU | RISC-V `no_std` / 宿主测试 | **全部 52/52 个 4KiB W^X PIE `/bin` 系统工具**（含 `ADR-T6` 可重入多会话 `shell` 与显式有序关机工具 `shutdown`、`ADR-T9` FDT/PLIC 设备诊断工具 `lsdev`、`ADR-T1` 三层环境变量工具 `env`、网络工具集 `ifconfig`/`ping`/`dns`/`curl`/`netstat`、作业与进程终止工具 `kill`、全屏实时监控器 `top`、全屏编辑器 `edit`、交互分页器 `more`、启动/内核日志查看器 `dmesg`、`df`/`which`/`free`/`uptime`/`uname` 及全部标准 CLI 工具；共 **61 个**全系统 W^X PIE 二进制）。`shell` 支持 `pkg action`（`ADR-T3` 无包装进程原地类型化服务 RPC）、嵌套子会话、`shell -c <cmd>`、`shell <script.sos> [args]`、三层环境变量（`Workspace Base ⊕ Session Overlay`）、2..=4 级并发内核流式管道、尾部 `&` 后台作业与 `jobs`/`fg` 内建、彩色工作区提示符、`cd`/`cd -`、`alias`/`unalias`、智能 Tab 补全、`$?`/`$VAR`、引号、`>`/`>>`/`<`、`;`/`&&`/`||`、持久 `/mnt/disk/.history`、`Ctrl-A/E/U/K/W/L`、`Ctrl-C` 最内层前台精准中断与统一 80 列 `--help` |
| `lore-store` | VU / 库 | `no_std` + `alloc`（宿主可单测） | 内容寻址存储核心：FastCDC 分块、BLAKE3 哈希、`LOREseg1` v2 崩溃安全双区乒乓扇区日志（支持 `OBJECT`/`BRANCH`/`PACKAGES`/`BRANCH_DELETE`/`SYNC_MARKER`/`POLICY`/`BLUEPRINT`）、可达根集 Mark-and-Sweep CAS GC（`gc.rs`）、双区崩溃安全压缩与离线/在线动态卷扩容重平衡、`WorkspaceOverlay`（W2 三模板模式、W3 `fork` + 零拷贝 `PutRef` 移交、W5 `/trash`、`.lww` 合并）、`sync_meta`、`archive`（`SOSARC\0\x01`）、`sync_proto`（`SOSDLT\0\x01` + 带宽自适应分批）、`policy_store`、`blueprint_store`（`ADR-T8` `SBP\x01` 下次启动蓝图）与 `chan_sync`（跨 VM 信箱与跨 QEMU UDP L2 同步共享三阶段编解码） |
| `fs` | VU / 工具 | `no_std` + `alloc`（可选 `std` `fatimg`） | 用户态 VFS trait 抽象、`ramfs` 内存树、`fatfs`（FAT32 读写适配）及宿主端 FAT32 镜像打包工具 `fatimg` |
| `mem` | VU / 库 | `no_std`（宿主可单测） | 面向用户态服务与运行时的分级（size-class）内存分配器，采用带外页描述符、延迟回收链表与按需提交位图 |
| `net` | VU / 库 | `no_std`（宿主可单测） | 统一指标化网络渠道 `Channel` 抽象、`virtio-net` legacy MMIO 驱动（含监督重生前 `REG_QUEUE_PFN = 0` 干净复位）、内置 `VirtualPeer` 虚拟网关/DNS/HTTP 对端的 `SimulatedChannel`，以及纯 `no_std` 零堆微协议引擎 `proto`（Ethernet II / ARP / IPv4 / ICMP / UDP-DNS / 单流 TCP + HTTP/1.x） |
| `virtio-blk` | VU / 库 | `no_std`（宿主可单测） | 零静态变量（`.bss`/`.data` 为空）的 `virtio-blk` legacy MMIO 扇区读写驱动，支持多 Workspace G 阶段偏移 DMA、`capacity_sectors()` 动态容量读取与监督重生前队列干净复位 |

## 依赖方向纪律

```text
apps ──► sos-services ──► shared
              │
              ├──► lore-store
              ├──► fs
              ├──► mem
              ├──► net
              └──► virtio-blk

boot ──► hivebase ──► shared
sos-kernel ──► shared
```

- **微内核不依赖任何高层库**：`sos-kernel` 只依赖 `shared`，不引入 ELF/WASM 解析器、文件系统、块驱动、对象存储或分配器策略。
- **应用不直触底层设备或存储引擎**：`apps` 仅通过防 ABA 能力句柄、IPC 协议与共享数据页访问 VFS、块设备、PM、MM、IPC-Reg 与常驻网络服务。
- **纯逻辑优先下沉宿主单测**：RISC-V PIE ELF 规划、重定位与 4 KiB ASLR 地址派生（`sos-services::{elf,aslr}`）、服务打包与统一页帧/物理承诺协议编解码、类型化指令契约编解码（`sos-services::schema`）、Cordis 装配求差（`sos-services::cordis`）、LayerFS 增量层与 `.lww` 合并（`lore-store::overlay`）、跨 Workspace / L2 同步帧编解码及堆状态机（`mem`）均在宿主端直接运行单元测试。
