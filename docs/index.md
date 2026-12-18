# ScriptOS 架构与设计文档

本目录维护 ScriptOS 的核心架构设计与渐进式演进路线图。文档与代码遵循同一工程准则：**保持概念极简、边界正交、始终可运行演进**。`architecture/` 仅记录当前已落地的权威运行事实；尚未进入主线实现的远期探索单独归入 `research/`。

## 文档地图

1. **[整体分层与 Workspace 架构](architecture/overview.md)**
   - M / HS / VS / VU 四特权级职责边界（PLIC UART0 RX 硬件中断 + Tickless `wfi`，4 核稳态空闲 ~0.05% CPU）
   - Workspace 统一抽象（在线交互式扩缩容 `32..64 MiB`、隔离级别作为属性）与多 Workspace 协同
   - 物理内存与虚拟地址空间布局、9 个 4 KiB W^X PIE 系统服务确定性启动、服务监督树自愈与有序关机序列
2. **[存储架构：共享 CAS 与 LayerFS 式 WorkspaceOverlay](architecture/storage.md)**
   - `data` / `safe` / `trash` / `shadow` / `temp` 空间语义与双区乒乓压缩 GC / 按需动态卷扩容
   - 借鉴 LayerFS 的双层架构：内容寻址存储（FastCDC + BLAKE3）+ 每 Workspace 轻量可写 `WorkspaceOverlay`
   - 零拷贝快照挂载、Whiteout 墓碑、显式 `commit`、任意深度递归 `fork`、`.lww` 冲突收敛以及跨 VM 信箱 / 跨 QEMU UDP L2 实时增量 CAS 同步
3. **[安全模型、能力句柄 IPC 与声明式包装配](architecture/security-and-ipc.md)**
   - 硬件特权隔离（`kernel_caps` 根账本 + Sv39 设备/目录隔离）+ `CAP` 模板与单次限时受控 `SYSTEM` 配置凭证（无 `sudo`/`su`，策略持久化于 Lore）
   - 内核防 ABA 轻量能力句柄 IPC、服务监督树重生代数失效与 `service-ipc-reg` 带通道治理的类型化指令契约注册表
   - Cordis 风格的声明式只读包装配（多版本 Realm、官方源优先、硬件反枚举与快照导出）
4. **[双轨执行模型、4KiB W^X 分页与指标网络渠道](architecture/execution-and-networking.md)**
   - RISC-V Native PIE ELF（全部 9/9 系统服务 + 全部 56/56 `/bin` 命令 = 65 个 4 KiB W^X PIE，含 `fastfetch`、多线程 `grep`/`blake3sum`/`sort`/`du`/`lz4`/`stress`、可重入 `shell`、`shutdown`、`lsdev`、`env`、`ifconfig`/`ping`/`dns`/`curl`/`netstat`、`kill` 与 `top`）、流式环形管道与后台作业控制，以及 WASM（原生 `env` + 可选 WASI Preview 1）透明双轨执行
   - 微内核 4KiB W^X 分页、按需弹性用户栈（K2）、进程注意力调度与 IPC 权重继承、零分配进程遥测（S3）、`ADR-T1` 轻量三层分支版本化环境变量（`/pkg/@env` + Session Overlay + 只读启动页）以及用户态 `service-mm` 统一 4 KiB 页帧 / 2 MiB 块分配器解耦
   - 常驻受监督 `service-net` 统一指标网络渠道（`Channel`）与纯用户态零堆微协议栈（Ethernet II / ARP / IPv4 / ICMP / UDP-DNS / 单流 TCP + HTTP/1.x）、跨 QEMU UDP L2 增量同步、ANSI/VT100 帧缓冲与跨 Workspace 受控通道
5. **[驱动接口契约与通道治理](architecture/driver-interface.md)**
   - 用户态驱动接口契约（`DriverContract`：常驻受监督 `blk` / `net` v1.0）、监督重启 VirtIO MMIO 静默复位与 `KCAP_DEV_MAP` 最小硬件隔离
   - `OpcodeSpec` 零膨胀通道分级（`Stable` / `Experimental` / `Deprecated`）与受控 `SYSTEM` 开关治理
6. **[权威架构决策集（ADR）](decisions/index.md)**
   - [治理总纲与索引](decisions/index.md)：明确 **MVP 安全与极简治理红线**（舍弃过度内部密码学仪式，任何启动签名或重型密码学方案必须经用户显式裁决后方可立项）
   - [核心基础架构决策（D2–D64）](decisions/foundations.md) 与 [目标架构演进决策（ADR-T1..ADR-T10）](decisions/target-architecture.md)
7. **[演进路线图](roadmap.md)**
   - Phase 1、Phase 2、Foundation 1..5 及 `ADR-T1` 三层版本化环境变量 + 用户态微网络工具集完整闭环基线及 Phase 3 长期实验线

## 远期架构研究笔记（`research/`，未合入主线）

- **[Linux Workspace 与 OCI 只读构件稀疏加载研究笔记](research/linux-workspace-oci.md)**（Phase 3 E3）：以 ScriptOS 的 Cordis 装配图、`/data` `/safe` `/tmp` 三空间纪律、时限 `CAP` 门控与统一 `Lore CAS` 为纲，吸收 `unoci` 的流式 `OCI Tar -> EROFS (LZ4)` 元数据前置与按需稀疏块加载机制。

## 工程准则（反过度防御纪律）

ScriptOS 遵循 **Gall 定律**（*“一个能工作的复杂系统必然是从一个能工作的简单系统原位演化而来的”*）：

- **信任硬件边界，拒绝内部零信任仪式**：隔离由 RISC-V `hgatp`（HS 态）与 `satp`（VS 态）页表硬件强制执行；系统内部服务之间不搞启动期全链路自哈希互证、多层加密收据（Witness/Receipt）或静态编译期角色账本。
- **机制与策略分离**：`hivebase` 管跨 Workspace 物理配额与设备归属，`sos-kernel` 只做最小 CPU 驱动（上下文切换、页表原语、管道与 IPC 投递），内存分配策略、服务监督策略、包装配策略、文件系统与驱动均留在用户态服务中独立演进。
- **真实运行取代内嵌剧本**：内核与系统服务中绝不塞入测试分支、模式字节或槽位填充傀儡进程；所有验证通过宿主端单元测试与外部 QEMU 交互脚本完成。
