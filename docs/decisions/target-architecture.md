# 目标演进架构决策（Target Architecture：ADR-T1 至 ADR-T10）

本文档从前期架构推演（原 `D66–D139`）中去芜存菁，剥离过度密码学验证与繁琐的跨虚机自举仪式，并针对终端会话重入、硬件设备/用户态驱动闭环以及双层并发（1:1 线程 + 双轨无栈协程）补齐规范，提炼出 **10 组高度契合 ScriptOS 设计哲学**的核心演进 ADR，作为当前及后续迭代的权威设计指南。

## ADR-T1：三层版本化环境变量与“环境零特权”铁律（源自 D116 / D103）

- **背景与问题**：将环境变量仅存放在单个 Shell 进程的私有 `.bss` 内存中，会导致冷重启丢失、工作区 `snapshot` / `rollback` / `fork` 无法连同环境配置一起回滚，且会话临时实验变量与工作区持久基线混杂，还会把全量环境无差别暴露给所有子进程。反之，为其单独设立跨控制虚拟机的重型加密服务又违背了极简原则。
- **核心决策（已落地）**：
  1. **三层环境架构（`Workspace Base → Session Overlay → Process RO Snapshot`）**：
     - **Workspace Base（工作区持久基线）**：作为工作区级受控元数据存储在本地 Lore 版本树（由 `service-vfs` / `service-store` 托管于普通文件视图不可直写的系统元数据槽，而非 `/data` 下可绕过校验随意篡改的裸文本文件），携带单调递增修订号（CAS 防静默覆盖），并**天然随工作区 `snapshot`、`rollback`、`lore fork` 与冷重启原子持久化与回滚**。
     - **Session Overlay（会话增量分支）**：交互 Shell 内的普通 `export KEY=VALUE` 与 `unset KEY`（含对基线键的遮蔽墓碑）仅修改当前会话层增量；只有通过显式的工作区环境提交指令（需写权限与 CAS 校验）才将变更写入 Workspace Base。
     - **Process Read-Only Snapshot（进程只读快照）**：系统基础服务以 `NoEnvironment` 启动（彻底消除“先有环境服务才能启动基础服务”的自举环）；应用进程启动时由加载器合成按键名字典序规范化排列的不可变环境区，以硬件只读页（`PAGE_PERM_R`）映射至进程启动页，运行期 `sos_app::var()` 直接读只读内存（**稳态零 IPC**），进程内局部修改绝不反向污染父会话或工作区。
  2. **按包最小可见性**：键名限制为大小写敏感的规范 ASCII 标识符，值为无 `NUL` 的字面字节（存储层不执行 `$VAR` 或 `~` 展开）；第三方或受限包可按清单白名单裁剪可见环境变量，不默认继承父会话的全部杂项变量。
  3. **环境零特权铁律（`Env != Authority`）**：环境变量**永远只是普通业务配置，绝不构成身份、权限或凭据来源**。真实身份只认内核密封的调用者上下文，目录/设备访问只认 `CAP` 租约，敏感密钥绝不放入环境变量；原生 `PATH` 仅作为受控命令视图的查找顺序提示，不能把未授权路径变为特权入口。

## ADR-T2：原生七根命名空间与三层数据所有权/同步隔离（源自 D74 / D76 / D79 / D133 / D137）

- **核心决策（已落地）**：
  1. **拒绝 Unix FHS 全局杂糅目录树与遗留裸 `/disk`**：ScriptOS 原生根命名空间彻底移除遗留 `/disk` 根挂载，不设 `/usr`、`/etc`、`/var`、`/dev`、`/proc` 作为系统权威接口，统一收束为正交的七类原生根视图：`/bin`（封存系统工具与 `ActionView` 动态发布的命令视图）、`/app`（`AppFs`：当前运行包实例自身的只读 `manifest` 与 `payload`，非包主体下为空只读目录）、`/deps`（`DepsFs`：经 `CMD_QUERY_PKG_DEPS` 仅投影当前运行包在所属 Realm 显式声明的**直接依赖** `/deps/<alias>/{manifest[,payload]}`，严格隐藏传递依赖与同工作区无关活跃包）、`/data`（经授权的用户/工作区持久业务数据）、`/safe`（按 `(Workspace, Package)` 严格隔离的包私有版本化持久状态）、`/tmp`（按包身份引用计数的激活期内存临时态）、`/mnt`（`MntMount`：显式外部卷挂载根，外部交换卷统一挂载于 `/mnt/disk`，对受限包主体 `pkg_id != 0` 强制经 `GrantTable::query_explicit_path` 要求显式 `GrantScope::PathPrefix("/mnt...")` 授权，拒绝无作用域 `base_caps` 与 `GrantScope::Any`）。
  2. **存储 CoW 与三层生命周期对齐**：`/data` 与 `/safe` 共享底层 Lore CAS 写时复制（CoW）对象去重，工作区 `snapshot` / `rollback` / `fork` 原子绑定 `/pkg/@env` 与 `/data`、`/safe` 状态，而 `/tmp` 在进程退出或回滚时清空且永不纳入快照。
  3. **同步安全边界**：`/tmp` 永不同步；`/safe` 默认本地独占；远端节点拉取的增量必须先落地带来源标记的只读隔离分支（`/shadow/<peer>`），经显式检视与合并后才进入工作区，**严禁远端同步字节直接成为可执行代码或包装配图输入**。

## ADR-T3：`Assembler` 命令视图（ActionView）与无包装二进制的直接类型化 RPC（源自 D66 / D71 / E2）

- **核心决策（已落地）**：
  1. **启动编排与生命周期职责解耦**：`service-pm` 专注进程创建、死亡事实收集、服务监督与权限快照；包装配求解、多版本激活与 `/bin` 动态命令视图（`CMD_PKG_ACTION = 0xB3` -> `CMD_ACTION_SET = 13` / `CMD_ACTION_QUERY = 14`）发布统一收归 `service-assembler` 与 `service-ipc-reg`。
  2. **四类命名空间强类型彻底分离（`sos_services::action_view`）**：消费者局部内容依赖别名（`DepAlias` -> `/deps/<alias>`）、服务接口标识（`InterfaceId`）、服务操作码（`OperationId`）与终端动作名（`ActionName` -> `/bin/<action>`，`1..=16` 字节 ASCII `[a-z0-9_-]`，严禁遮蔽 55 个封存 `BIN_APPS`，包失活时自动剔除）各自拥有独立新类型空间，同一 Workspace 内多 Realm 并存是一等基础能力。
  3. **指令即类型化 RPC（零包装 ELF 派生）**：`pkg action` 发布的 Action 既可指向活跃包入口（`ActionTarget::Package`），也可直接指向已注册系统服务的类型化 `OpcodeSpec`（`ActionTarget::TypedRpc`，含无参 `ARG_INLINE_VOID`）——Shell 解析到 `TypedRpc` 时直接在进程内发起受 `QueryScope::ServiceTag` + `spec.cap_mask` 门控的类型化调用（原生支持标准输出重定向与管道组合，**0 包装 ELF 进程派生**），同时在 `/bin/<action>` 投影 `#!action rpc <iface>.<op>` 只读描述符并由 `which` / `df` 实时呈现。

## ADR-T4：拒绝“万物皆文件”，转向代际端点句柄、三态 IPC 与受控零拷贝（源自 D80 / D82 / D83 / D87）

- **核心决策（已落地）**：
  1. **拒绝伪文件资源接口**：设备、进程、网络协议栈、内存与工作区控制一律通过类型化服务协议与能力句柄暴露，不通过读写 `/dev/*` 或解析 `/proc/*` 文本伪装系统 API（Linux 兼容环境的 `/dev`、`/proc` 仅由沙盒内适配层局部合成）。
  2. **代际 `EndpointHandle` 替代裸 PID 寻址**：`service-ipc-reg` 为全部 `KIND_PROC` 系统服务（含 `pm`、`mm`、`stor`、`blk`、`vfs`、`asm`、`net`）铸造并维护 `HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT` 句柄，在 `CMD_LOOKUP`（置位 `LOOKUP_FLAG_GRANT_HANDLE`）时通过 `SYSCALL_HANDLE_GRANT` 向调用方委托单调收窄的 `HANDLE_RIGHT_SEND` 槽；用户态客户端（`app_vfs::Client`、`apps::client`、`net_ops`、`sys_ops`）统一经 `EndpointHandle` 通信，监督树原地重启递增 `generation` 后旧句柄立即返回 `Error::InvalidPid` 并透明重绑新代端点。
  3. **三态通信与受控零拷贝数据面（`BlockLease`）**：`OpcodeSpec` 在不增加 8B 线协议体积的前提下编码 `IpcMode::{Invoke, Send, Stream}`（`ps ipc` 实时呈现 `[invk]`/`[send]`/`[strm]`）；客户端在线协议统一采用 `BlockLease::WIRE_GPA_CALLER_LEASE (0)` 表达自身 2 MiB 工作块租约，`service-pm` 经 `CMD_LEASE_BIND(13)` 登记租户绑定，全部 5 个数据面服务（`vfs`/`blk`/`net`/`assembler`/`store`）调用 `MM::CMD_MAP` 时强制校验真实 IPC `sender` 归属，任何外部物理地址（`HPA`）伪造均 fail-closed 返回 `Error::CapDenied`。

## ADR-T5：正交四元组身份、作用域化 `Grant` 与凭据脱离快照回滚（源自 D69 / D70 / D117 / D120）

- **核心决策（已落地）**：
  1. **正交安全主体**：执行上下文的完整安全身份由 `Principal = (UserId, WorkspaceId, PackageInstanceId, ProcessId)` 正交组成（`caps grants [pid]` 实时可查）；包上下文（`pkg_id != 0`）严格受清单上限与作用域约束，绝不自动获得用户的环境性全局读写权或全局网卡篡改权。
  2. **定长零堆 `GrantTable` 与单调收窄委托**：`service-pm` 维护 96 槽定长 `GrantTable`，每条 `ScopedGrant` 绑定 `GrantScope::{Any, PathPrefix([u8; 20]), ServiceTag([u8; 4])}`、权限位、单调时钟 `deadline` 与委托深度 `max_depth (0..=4)`。子进程（含嵌套子 Shell）仅在父 `max_depth > 0` 时按 `depth - 1` 自动继承；显式转授（`GRANT_FLAG_DELEGATE`）强制校验 `rights ⊆ parent`、`scope ⊆ parent`（按路径段边界）、`deadline <= parent` 且 `depth < parent`；`service-vfs` 经 22B 无损前缀采样单消息 `CMD_CAP_QUERY_SCOPED(0xCC)` 实施路径前缀 PEP（自动拦截兄弟路径、`..` 穿越与窄前缀下的整分支快照），`service-net` 与 `service-store` 按 `ServiceTag` 实施跨服务隔离。
  3. **账户/策略与业务文件树回滚解耦**：`SystemPolicy`（Lore `RecordKind::Policy = 6`）与运行期 `GrantTable` 完全独立于 `/data` 分支快照树——执行工作区文件快照 `rollback` 时仅回退业务文件与分支基线环境，已撤销的 `ScopedGrant` 与已更新的策略绝不会“回滚复活”（`caps check-grant` 实机验证）。

## ADR-T6：可重入多会话 Shell、解耦 Workspace 生命周期与独立整机 `shutdown`（源自 D49 / D99 / D105–D107）

- **背景与问题**：早期实现将交互 Shell 硬编码绑定为单例 `SHELL_PID = 9` 与单块 `SHELL_W_VA_PM` / `EXEC_PID_CUR` 全局状态，导致在 Shell 中再次执行 `shell`、`shell -c` 或 `shell <script.sos>` 无法重入（或争抢同一前台槽位死锁），且顶层 Shell 一旦 `exit` 或异常崩溃便直接级联关闭整个 Workspace 乃至触发整机 `SBI SRST` 关机，把“普通终端会话进程”与“Workspace / 操作系统生命周期”错误捆绑在了一起。
- **核心决策（已落地）**：
  1. **多槽位可重入 `ShellSession`（无固定 `SHELL_PID` 特权锁死）**：`service-pm` 以定长多槽位会话表（`ShellSession[0..MAX_SHELL_SESSIONS]`，每会话拥有独立 2 MiB 工作块、独立前台子进程跟踪、独立后台作业归属与管道暂存）替代 `SHELL_PID == 9` 单例假设。任意 `/bin/shell` 实例启动时通过 `CMD_SHELL_INIT` 动态领用独立会话槽位，原生支持嵌套交互子 Shell（`shell`）、单行求值（`shell -c "<cmd>" [args...]`）、脚本子进程执行（`shell <script.sos> [args...]`）以及子 Shell 标准输出参与管道与重定向（如 `shell -c "..." | wc -l`），各层拥有隔离的 `cwd`、`Session Overlay` 环境变量与别名表，并准确向上层传递 `$?` 退出码。
  2. **Workspace 生命周期与顶层 Shell 解耦（崩溃/退出自动自愈重拉）**：Workspace 的权威宿主是 `hivebase` + `sos-kernel` + 核心常驻服务群，而非某一个 Shell 进程。顶层交互 Shell 执行 `exit`（或 `Ctrl-D` EOF）以及意外崩溃退出时，仅回收该会话关联的孤儿作业与临时块，并由 `service-pm` 自动拉起全新干净的顶层交互会话（不重跑 `init.sos`，不丢失 `/data`、`/tmp`、`/pkg/@env` 与后台常驻服务状态）。
  3. **会话 `exit` 与整机优雅 `poweroff` / `shutdown` 严格分离**：`exit [code]` 永远只结束当前这一层 Shell 会话；整机有序落盘下电必须显式通过顶层会话内建 `poweroff`、封存命令 `/bin/shutdown [-P]` 或控制台硬件电源热键 `Ctrl-] P` 触发——先将当前工作区及所有被自动解冻唤醒的后台/冻结交互工作区（经 `WS_DESTROY_POWEROFF_ALL` + `WS_SELF_FLAG_POWEROFF` 协同）的脏 `.history` 落盘，再在各存活工作区并发执行 `CMD_SYSTEM_SHUTDOWN` 逆依赖停机链（`net` 静默 RX/TX DMA -> `vfs` 同步关闭全部 `FdTable` 并卸载挂载表 -> `asm` -> `store` -> `blk` 发送 `VIRTIO_BLK_T_FLUSH` 硬件刷盘并复位 DMA -> `ipc-reg` -> `mm` -> `pm`），待全部交互工作区汇合完成后再由 `hivebase` 停靠副核并向 M 态发出 `SBI SRST`。

## ADR-T7：4 KiB PIE 地址随机化与显式内存承诺（源自 D93–D95 / D115）

- **核心决策（已落地）**：
  1. **发挥全栈 PIE 的按进程布局随机化价值**：全系统服务与命令均已构建为位置无关可执行文件（4 KiB W^X PIE）；`service-pm` 加载器（`sos-services::aslr::AslrRng`）为每个运行期独立 Sv39 地址空间在 `0x4400_0000..0x4FE0_0000`（`190 MiB`，预留 `512 KiB` 映像尾余量，共 `48,513` 个 4 KiB 对齐槽位与连续 64 KiB 桶防碰撞）内选择差异化虚拟装载基址并动态重定位 `R_RISCV_RELATIVE`，而离线预重定位引导根服务 `PM(1)` / `MM(2)` 保留 `0x4010_0000` 并标记 `EntropyQuality::FixedBoot`。在缺乏硬件真随机源（TRNG）时绝不阻塞系统启动，采用混合单调时钟抖动、工作区 ID 与进程代次的确定性 SplitMix64 流派生，并在启动日志（`dmesg`）与进程遥测（`ps maps`）中显式标记 `DegradedNoEntropy`。
  2. **虚拟预留与物理承诺（Commitment）分离**：在无磁盘交换分区的配置下严格禁止匿名可写内存无担保超售（Overcommit）；`service-mm` 维护每进程未物化承诺账本（`CMD_MM_COMMIT = 12`），在全工作区范围强制执行 `occupied_pages + reserved_pages <= capacity_pages` 不变量（覆盖 `CMD_MM_COMMIT`、`CMD_ALLOC`、`CMD_ALLOC_PAGE` 与在线缩容 `CMD_MM_SHRINK`）。每个运行期 PIE 进程准入前必须先预承诺 K2 弹性栈懒加载余量（`14 × 4 KiB = 56 KiB`），运行期栈缺页通过 `ALLOC_PAGE_CONSUME_COMMIT` 直接扣减该预承诺配额完成物化（总承诺量恒定），进程退出、中止或受监督服务重生时经 `CMD_RECLAIM` 自动清零回收，保证已承诺内存绝不会在写时因物理页耗尽突发随机崩溃。

## ADR-T8：每 VM 本地自治控制面与启动蓝图“下次生效”边界（源自 D132 / D134 / D135）

- **核心决策（已落地）**：
  1. **每 SoS 实例本地自治**：当 `hivebase` 同时承载多个虚拟机级 Workspace（`ws 0`、`ws 1` 及动态 `ws 2..7`）时，每个 SoS 内核拥有自己本地自治的 `service-pm(1)`、`service-mm(2)`、`service-ipc-reg(3)`、`service-store(4)`、`service-blk(5)`、`service-vfs(6)`、`service-assembler(7)` 与 `service-net(8)` 控制面，仅管理本内核对象与本卷状态；`hivebase` 统一调度物理帧、G 阶段页表与跨工作区受控通道，绝不把本地内存分配、策略或包管理变成跨 VM 远程 RPC。
  2. **声明式启动蓝图“下次启动生效”（`Running` vs `PendingNextBoot`）**：用户通过 `ws blueprint [status | stage [--graph <path>] [--exp <on|off>] [--max-safe-ttl <ms>] [--user-caps <mask>] | clear]`（`CMD_BLUEPRINT = 0x20`）暂存下一启动周期策略与声明式装配图。暂存期经 `SystemGate` 边界校验及 `IP_PID::CMD_VALIDATE_GRAPH(16)` 零副作用干跑校验后持久化至本地 Lore 卷 `RecordKind::Blueprint = 7`（`SBP\x01`，双区 `gc_and_compact` 全程保留），**绝不篡改当前运行态 `SystemPolicy`、实验性 RPC 开关或活跃包图**；仅在下一次冷启动或 `ws restart` 的 `service-pm` 早期引导阶段（VFS/Assembler 启动前）经 `apply_staged_boot_blueprint()` 原子晋升并清空待生效槽位。

## ADR-T9：FDT 单一硬件拓扑源、四级用户态中断投递与动态设备能力授权（源自 D80 / D121 / 设备与驱动正交化）

- **背景与问题**：此前硬件发现仅从 FDT 读取了 `/memory` 容量，VirtIO 块设备与网卡的物理基址、槽位归属均靠编译期硬编码常量，且外设完成通知依赖轮询或退化自旋等待，既没有打通从硬件 PLIC 到用户态驱动的真实外部中断链路，也缺乏符合 ScriptOS 哲学的运行时硬件拓扑检视工具。
- **核心决策（已落地）**：
  1. **HS 启动期一次性 FDT 全量拓扑发现**：`hivebase` 在 HS 引导期解析设备树（FDT）并冻结权威硬件拓扑表——涵盖物理内存区间、在线 CPU 核心数、`timebase-frequency`、PLIC 控制器、UART 以及全部在线 `virtio,mmio` 外设节点的 MMIO 基址/长度、中断号（IRQ）与实测设备类型（`blk` / `net`），按确定性物理基址顺序切分归属至对应 Workspace，并通过受控超调用 `WS_OP_DEV_INFO` 向 Guest 内核及监督服务暴露只读拓扑快照。
  2. **四级无内核驱动的纯机制外部中断链路（`HS PLIC -> HVIP.VSEIP -> VS SYSCALL_IRQ -> VU Driver`）**：`sos-kernel` 绝不内嵌任何具体块设备或网卡驱动，仅提供最小中断转发机制：
     - `hivebase` 在 PLIC 使能已发现外设 IRQ；收到 HS 外部中断后在 PLIC `claim` 并**立即屏蔽该电平触发 IRQ 源**（防止 VirtIO Legacy MMIO 电平中断在用户态驱动写 `INTERRUPT_ACK` 前引发中断风暴），累加硬件 IRQ 计数、置位目标 Workspace 待决位图并通过 `hvip.VSEIP`（或跨核 IPI 唤醒）注入 VS 层；
     - `sos-kernel` 开启 `sie.SEIE`，在 VS 外部中断陷阱中经 `WS_OP_IRQ_CONSUME` 拉取本 Workspace 待决 IRQ 位图，唤醒阻塞在 `SYSCALL_IRQ(IRQ_OP_WAIT)` 上的已绑定用户态驱动进程；
     - 用户态驱动（`service-blk` / `service-net`，均保持 `kernel_caps == 0`）读取设备寄存器并写入 `INTERRUPT_ACK` 清空设备侧中断电平后，调用 `SYSCALL_IRQ(IRQ_OP_ACK)` -> `WS_OP_IRQ_ACK` 由 `hivebase` 重新解除 PLIC 该 IRQ 屏蔽，形成零轮询、零中断风暴的闭环。
  3. **动态 `(MMIO, DMA, IRQ)` 设备能力授权与类型化 `/bin/lsdev`**：`service-pm` 在启动与故障自愈重启（`supervise-fault`）期间依据 `WS_OP_DEV_INFO` 动态向用户态驱动授予精确的 4 KiB MMIO 页、DMA 物理块与 `IRQ_OP_BIND` 绑定（进程退出时内核自动解绑回收）。硬件拓扑、驱动绑定 PID 与实时中断计数统一经 `CMD_DEV_LIST` 类型化 RPC 由可参与管道的 `/bin/lsdev` 呈现，**绝不引入 `/dev/*` 或 `/proc/interrupts`、`/sys/*` 伪文件**。

## ADR-T10：seL4 / Zircon 式极简 1:1 内核线程（Process/Thread 解耦 + Futex + IsaTag）与双轨零堆无栈协程

- **背景与问题**：单执行流 `Process` 模型将“安全与地址空间容器”和“CPU 调度阻塞实体”绑定在同一结构中，既无法在同一地址空间内并发推进阻塞 I/O 与计算或提供零系统调用快路径同步原语，也缺乏在 RISC-V 原生 PIE 与 WebAssembly 双轨之间同源通用的协作式异步并发抽象；反之，若照搬 POSIX `pthread` 信号掩码、内核重互斥锁或有栈绿色线程（M:N），又会严重破坏微内核极简边界与 `W^X` 零超售内存纪律。
- **核心决策（已落地）**：
  1. **微内核 `Process` / `Thread` 正交解耦与 +2 复用系统调用（26 -> 28 项）**：`sos-kernel` 保持每 Workspace 单 vCPU（跨 Workspace 4 核对称 SMP 仍归 `hivebase`）与单 `2 MiB` 映像红线，将 `Process`（`MAX_PROCS = 32`）收敛为纯粹资源与能力容器（Sv39 `satp`、16 槽代际 `CapHandle`、每进程 `MessageQueue`、`watcher`、`kernel_caps`、`ProcMetrics`），将 `Thread`（`MAX_THREADS = 64`，每进程上限 `MAX_THREADS_PER_PROC = 16`）确立为唯一执行与阻塞调度实体（独立 `TrapFrame` 含 `tp/x4` TLS 指针与继承主线程 `gp/x3`、独立注意力加权 `SchedState` `vtime`、异构算力亲和标签 `IsaTag::{Rv64Gc, Rv64V, Wasm32, Accel}`、`sleep_until`、`futex_gpa` 及退出自动唤醒 `clear_tid_va`），全线程共享 16 KiB Run-to-Completion 内核陷入栈。仅新增 **2 个**正交多路复用原语：`SYSCALL_THREAD(27)`（`SPAWN / EXIT / JOIN / SELF / CTL / IPC_TRY_RECV`）与 `SYSCALL_FUTEX(28)`（`WAIT / WAKE / REQUEUE`，按物理地址 `GPA` 索引并复用 Tickless `sleep_until` 定时唤醒）；主线程退出或进程级致命异常原子终结并回收同进程全部活跃兄弟线程。
  2. **子线程弹性栈显式物理承诺（`ADR-T7` 零超售延续）与用户态快路径 `FutexLock`**：在用户地址空间 `0x4140_0000..0x4150_0000` 划分 16 个 64 KiB 子线程栈槽（每槽底端 4 KiB 永久未映射硬件 Guard Page + 60 KiB 弹性栈：初始映射栈顶 2 页 RW 并经 `service-mm::CMD_THREAD_STACK(15)` 预承诺 13 页懒加载配额，子线程回收时精确归还已物化页与剩余预承诺）；`MAGIC_PAGE_FAULT` 携带 `fault_tid` 并由 `service-pm` 经 `SYSCALL_FAULT_REPLY` 按 `fault_pid | (fault_tid << 16)` 精准恢复缺页子线程。用户态客户端（`sos_services::sync::FutexLock` / `app_vfs::Client`）通过 4 字节 Drepper 三态原子锁在无竞争快路径零系统调用串行化同进程多线程 VFS/IPC 数据面请求。`ps threads [pid]`（或 `ps -t [pid]`，经 `CMD_THREAD_LIST = 0x24`）、`ps stats`（多线程时附加 `thr=<n>`）与 `/bin/top`（顶栏 `| <Y> thr`）提供完整线程与 `IsaTag` 可观测性。
  3. **`sos-app` 双层并发 SDK（1:1 线程原语 + 原生/WASM 双轨零堆无栈协程）与多线程 `/bin` 应用集**：`sos_app::sync` 提供 `FutexMutex`、`FutexCondvar`（基于 `FUTEX_OP_REQUEUE` 消除广播惊群）与 `Parker`；`sos_app::thread` 封装子线程栈承诺申请/释放、`tp` TLS、`IsaTag` 标注与 `JoinHandle`，直接支撑封存 `/bin` 中的并行 `grep`、`blake3sum`、`sort`、`du`、`lz4`（`SOSLZ4v1` 条带并行压缩 + BLAKE3 校验）与异构多线程压测/观测演示工具 `stress`；`sos_app::coro` 基于 Rust 编译期生成的 `core::future::Future` 状态机实现零堆分配、零汇编写栈切换的单线程无栈协程执行器（`LocalExecutor`、`block_on`、`yield_now`、`sleep_ticks`、`join2`/`join3`、有界异步 `Channel`），在 `riscv64gc-unknown-none-elf` 4 KiB W^X PIE 与 `wasm32v1-none`（零 `call_indirect` 原生兼容 `service-exec`）双轨及宿主单测下同源一致运行。
