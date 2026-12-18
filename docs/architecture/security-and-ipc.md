# 安全模型、能力句柄 IPC 与声明式包装配

## 1. 极简分层安全模型

ScriptOS 的安全设计建立在**硬件强制隔离**、**内核防 ABA 轻量能力句柄**、**根账本/受监督服务分层**与**时限能力租约（Timeboxed Capability）**之上，坚决摒弃将系统内部做成“零信任密码学迷宫”的过度防御做法。

### 1.1 硬件隔离底线与服务监督边界

- **跨 Workspace 边界（HS 态 `hgatp`）**。G 阶段页表隔离私有内存，为共享包与服务缓存设置 `R|X` 权限。A、B 各自只能访问分配给自己的 FAT 和 Lore 块设备 MMIO 页，`ws 0` 独占 VirtIO-net MMIO 页。驱动使用本 Workspace 的 DMA 缓冲区，Lore 扇区接口仅接受本地 `service-store` 的请求。[设备与持久卷](storage.md#5-qemu-介质与冷启动恢复)
- **同 Workspace 进程边界（VS 态 `satp` 100% 4 KiB W^X、按进程 PIE ASLR 与目录隔离）**：全系统 **65 个二进制**（全部 9 个系统服务与全部 56 个 `/bin` 工具）均运行在独立 4 KiB W^X Sv39 页表中（禁止同时具备 `W` 与 `X` 权限），并在弹性栈底 `0x402E_F000` 保留永久未映射 Guard Page。按 **ADR-T7**，离线预重定位引导包中的 `PM(1)` 与 `MM(2)` 固定装载于 `0x4010_0000`（`FixedBoot`），其余全部运行期系统服务、`/bin` 工具与用户 PIE ELF 均在 `0x4400_0000..0x4FE0_0000`（`48,513` 个 4 KiB 页槽，连续 64 KiB 桶去重）按进程随机化装载基址（无硬件 TRNG 时以 SplitMix64 确定性流派生并显式报告 `DegradedNoEntropy`，受监督服务崩溃重生时亦重新随机化基址，可由 `ps maps` 与 `caps check-commit` 实机验证）。物理包目录槽 `0x8960_0000..0x8980_0000` 与系统服务镜像槽 `0x89A0_0000..0x8A00_0000` 在全局共享内核页表中均设为 `U=0` 只读；包目录仅由持有 `KCAP_DEV_MAP` 的 `service-pm` 以只读非可执行方式私密映射到 `VA 0x4100_0000` 给 6 个授权系统服务（`PM`、`IP`、`ST`、`VFS`、`ASM` 及运行 `/pkg` WASM 时的瞬态 `service-exec`），Shell 与一切用户进程直接读取 `0x8960_0000` 会触发硬件 `scause=13` 载入页异常（`caps probe-pkg-cache` 可实机验证）。
- **根账本持有者 vs. 受监督系统服务**：内核引导期仅授予 `PM(1)`（`KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`）与 `MM(2)`（`KCAP_MAP | KCAP_MINT_GRANT`）根能力，两者异常终止时微内核立即输出 `[sos-kernel] FATAL: root service pid <1|2> terminated unexpectedly — halting workspace` 并停机遏制；常驻服务 `ipc-reg(3)`（由 `PM` 显式委托 `KCAP_MINT_GRANT`）、`store(4)`、`blk(5)`、`vfs(6)`、`assembler(7)` 与 `net(8)`（`4..=8` 均 `kernel_caps == 0`）由 `PM(1)` 监督——崩溃后经 VirtIO MMIO 静默复位、`MM::CMD_RECLAIM` 零泄漏回收与原 PID 槽代数递增重生，任何残留的旧能力句柄均因 `generation` 失配自动失效并返回 `Error::InvalidPid`。

### 1.2 `CAP = 用户配置 + UserID + 时间期限` 与声明式模板

应用与普通服务的敏感资源权限由 `service-pm` 集中维护，模型扁平直接：

- **快照继承与槽位清扫**：新进程创建时继承当前 Workspace 策略中的用户基准权限快照（默认 `CAP_STORE_READ | CAP_IPC_USE`，且永久基准严禁包含 `CAP_SAFE_ACCESS`）；进程退出或故障崩溃时立即清扫该 PID 名下的全部动态授权，杜绝槽位复用残留。
- **会话期文件权限、零静默自提权与时限 `/safe` 租约**：`CAP_FS_READ` 与 `CAP_FS_WRITE` 在交互会话期保持有效（`u64::MAX`，仅在显式 `CMD_CAP_REVOKE` 或应用窄模板如 `readonly`/`minimal` 时收回，绝不存在任何 Shell 静默重授后门）；封存 `/bin/*` PIE（驻留引导只读 `system-commands.bin`）与 `ActionTarget::TypedRpc` 控制面调用统一按 `ServiceTag("pm  ")` 的 `CAP_IPC_USE` 门控（同时保留活跃 `ShellSession` 对 `/bin/caps` 与 `/bin/shutdown` 的应急访问以免 `minimal` 锁死会话），而工具内部的全部 VFS 读写操作严格由 `service-vfs`（PEP）向 `service-pm`（PDP）逐次鉴权。`/safe` 专属门禁 `CAP_SAFE_ACCESS` 始终绑定单调时钟截止期（10 MHz `rdtime` ticks），严格受 `max_safe_ttl_ms`（默认 `60_000 ms`，硬上限 `300_000 ms`）约束：未授权返回 `Error::CapDenied`，超时返回 `Error::CapExpired`。
- **声明式 `CAP` 权限集模板与嵌套子会话单调权限边界（`ADR-T5` × `ADR-T6`）**：`service-pm` 维护 3 项不可变内建模板（`minimal` / `readonly` / `standard`）与最多 9 项运行期由 VFS `.cap` 文件导入的自定义模板（`CMD_CAP_TEMPLATE`，`caps template list|load|apply`），随系统策略一并持久化到 Lore 卷（`POLICY = 6`）。`service-pm` 永久封堵遗留裸物理地址 2 MiB RWX `CMD_CREATE` 入口（恒返 `Error::CapDenied`），并严格区分顶层登录会话（`SESSIONS[0]`）与嵌套子 Shell（`SESSIONS[1..3]`）：嵌套子会话（及其派生的 `/bin/caps`、`/bin/ws`、`/bin/kill`、`/bin/shutdown`）禁止执行系统级与跨会话变更（`CMD_SYSTEM_TICKET`/`CMD_SYSTEM_REQUEST`、`TMPL_OP_REGISTER`、`CMD_PKG_SAFE`、`CMD_SUPERVISE_FAULT`、`CMD_SYSTEM_SHUTDOWN`、工作区写操作 `WS_OP_CREATE|DESTROY|RESTART|SWITCH|GROW|SHRINK|SET_NAME|FREEZE|THAW|DAEMON|SET_WEIGHT`、`ws blueprint stage/clear`、`pkg apply` 与 `pkg action` 写操作）、禁止无作用域 `CMD_CAP_GRANT` 与跨会话 `revoke`/`kill`；在子会话内调用 `TMPL_OP_APPLY` 仅允许对当前子会话自身单调收窄既有权限（禁止反向提权回 `standard` 或签发 `safe_access`），调用 `CMD_CAP_GRANT_SCOPED` 强制经 `GrantTable::delegate_narrowed` 受限于子会话当前持有的权限与剩余委托深度。`service-ipc-reg` 亦将 8 个核心系统服务名严格锁定至确定性系统 PID 并预留注册槽位，杜绝任何用户或受限包进程抢注劫持或耗尽监督恢复槽位。

### 1.3 受控 `SYSTEM` 配置凭证与反膨胀红线

- **无 `sudo`/`su` 交互式提权**：运行期不存在任何 `sudo`、`su`、`setuid` 或 `kernel_caps` 提权路径，内核态 `sos-kernel` 不为配置管理扩张任何权限。
- **单次、短时限、白名单 `SystemTicket`**：仅封存只读 `/bin/caps`（PM 以 `EXEC_NAME == TAG_CAPS` 鉴权，任何 `/pkg` 或未封存 ELF 一律返回 `Error::CapDenied`）可经 `CMD_SYSTEM_TICKET`（`0xCA`）为显式白名单系统配置变更操作铸造单次使用、5 秒有效期、绑定调用者 PID 与操作码的临时凭证，并在 `CMD_SYSTEM_REQUEST`（`0xC7`）中核销生效：
  - `SYS_OP_SET_MAX_SAFE_TTL`（`caps system set-max-safe-ttl <ms>`）：调整 `[1_000, 300_000] ms` 的 `/safe` 租约上限并立即生效；
  - `SYS_OP_SET_USER_CAPS`（`caps system set-user-caps <mask>`）：调整新建进程的永久用户基准能力（严禁写入 `CAP_SAFE_ACCESS`）；
  - `SYS_OP_SET_WS_QUOTA`（`caps system set-ws-quota <ws_id> <max_blocks>`）：设置指定 Workspace 的 2 MiB 块扩容配额上限（由 PM 在 `WS_OP_GROW` 入口强制执行，交互工作区最高支持 32 块 = 64 MiB）；
  - `SYS_OP_SET_EXPERIMENTAL`（`caps system set-experimental <on|off>`）：控制 `service-ipc-reg` 对 K4 `Experimental` 通道服务操作的运行期总开关（默认关闭，开启后经 `CMD_SET_EXPERIMENTAL` 推送至 `IP_PID`，并在 `IP_PID` 监督重启后自动重推）。
  - **冷重启持久化**：`service-pm` 在启动期 `MAGIC_STORE_READY` 后调用 `ST_PID::CMD_LOAD_POLICY`（严格限定 `sender == PM_PID`）从 Lore `POLICY = 6` 记录恢复 `SystemPolicy` 与自定义模板；每次 `CMD_SYSTEM_REQUEST` 或 `TMPL_OP_REGISTER` 成功后通过瞬态隔离页 `POLICY_SCRATCH_VA_PM` 即时落盘 `CMD_SAVE_POLICY`。
  - 无凭证、伪造令牌、操作码不匹配、调用者不匹配或已核销重放均返回 `Error::CapDenied`，超期凭证返回 `Error::CapExpired` 且立即作废；原始 `CMD_CAP_GRANT` 禁止以 `CAP_TARGET_USER`、系统服务（`pid < SHELL_PID`，即 `pid < 9`）或 `/pkg` 实例为目标（仅允许 `CMD_CAP_REVOKE` 对 `CAP_TARGET_USER` 单调收窄）；同样，`/bin/kill`、`/bin/shutdown`（`CMD_SYSTEM_SHUTDOWN`）、`/bin/lsdev`（`CMD_DEV_LIST`）、进程 ASLR 地址布局查询 `ps maps`（`CMD_PROC_MAPS`）与封存专属监督探针 `caps supervise-fault` 严格校验封存标签或活跃会话身份，禁止未封存 ELF 越权探测其他进程随机化基址或终止根服务。全部成功变更与拒绝事件均输出 `[service-pm][audit]` 审计行（可通过 `caps system probe` 与 `caps check-commit` 实机验证对抗边界）。
- **受限系统服务日志通道与用户态中断/设备表能力门禁（`SYSCALL_KLOG(23)` + `SYSCALL_IRQ(26)` + `WS_OP_DEV_INFO(26)`）**：`sos-kernel` 仅允许引导与常驻系统服务（`pid < SHELL_PID`，即 `1..=8`）经 `SYSCALL_KLOG(23)` 写入本工作区 16 KiB `klog` 环；`SYSCALL_IRQ(26)` 的 `IRQ_OP_BIND` 与 `WS_OP_DEV_INFO(26)` 严格要求 `KCAP_PROC`（仅 `PM_PID = 1`），`IRQ_OP_WAIT` / `IRQ_OP_ACK` 严格校验调用方是否为已绑定该外设 IRQ 的唯一驱动进程，且 HS 独占的 UART0 `IRQ 10` 永久拒绝任何客户机绑定（`Error::InvalidArg`）；普通进程直调上述原语恒返 `Error::CapDenied`（由 `caps check` / `caps check-handle` 实机对抗自检）。
- **MVP 务实安全边界（拒绝过度密码学仪式）**：依赖硬件地址空间隔离（`hgatp` + Sv39 4KiB W^X + PLIC 源级遮罩）与防 ABA 能力句柄作为核心安全基石；禁止运行期内部自哈希互证、线性收据/见证人（Witness/Receipt）链或未明确要求的启动/镜像签名验签开销。

## 2. 防 ABA 能力句柄 IPC 与类型化指令注册表

### 2.1 内核轻量级能力句柄表（`sos-kernel::proc::CapHandle`）

为解决快速短生命周期进程或受监督服务重生复用 PID 槽位引发的 **ABA 误投递问题**，并支持最小权限委托，`sos-kernel` 在每个进程控制块（`MAX_PROCS = 32`）内维护 16 槽紧凑能力句柄表（每槽仅 4 字节：`target_pid: u8, rights: u8, generation: u16`）：

- **代数绑定防 ABA**：每次进程槽分配或受监督服务原槽重生都会递增 16 位非零 `generation`；通过 `SYSCALL_HANDLE_MINT(16)` 铸造句柄后，若目标进程退出/崩溃且同一 PID 被新实例复用，`SYSCALL_HANDLE_SEND(17)` 检测到代数失配会立即作废旧句柄并返回 `Error::InvalidPid`。
- **单调权限收窄转授**：`SYSCALL_HANDLE_GRANT(18)` 要求源句柄显式具备 `HANDLE_RIGHT_GRANT` 位，且派生权限必须满足 `new_rights ⊆ src.rights`，任何权限放大尝试均返回 `Error::CapDenied`（可通过 `caps check-handle` 与 `caps supervise-fault` 实机自检）。
- **零消息队列污染探活**：`handle_send(slot, null)` 直接在内核校验目标同代存活状态，无需向子进程队列注入空探针消息。

### 2.2 类型化服务指令注册表（`sos-services::schema` + `service-ipc-reg`）

围绕“一切皆指令”的组合式理念，`service-ipc-reg`（PID 3）不仅维护服务名与依赖图，还索引全系统 **7 个在线核心服务**（`reg`、`stor`、`blk`、`vfs`、`mm`、`net`、`pm`）在启动期发布的**类型化指令契约（`OpcodeSpec`，8 字节/条）**：

- 每条指令显式声明：`opcode`、4 字符助记符（如 `read`、`cmit`、`merg`、`al4k`、`shrk`、`metr`）、请求数据面类型（`u64` / `blk` 共享块 / `page` 页规格 / `cap` 租约规格）、**生命周期通道**（`arg_kind` 高 2 位零膨胀编码 `Stable` / `Experimental` / `Deprecated`）、返回类型（`st` / `u64` / `hash`）以及所需 PEP 权限门禁（`[SR]`、`[FR]`、`[FW]`）；`schema.rs` 同时以 `DriverContract` 静态声明用户态驱动接口契约（详见 [驱动接口契约与通道治理](driver-interface.md)）。
- 用户与代理可随时通过 `ps ipc` 查询全系统 7 个在线服务的类型化指令签名、K4 生命周期通道（`[stable]`/`[depr]`/`[exp]`）与 **ADR-T4 三态 IPC 模式**（`[invk]`/`[send]`/`[strm]`）及驱动契约；用户态客户端统一经 `service-ipc-reg::CMD_LOOKUP(LOOKUP_FLAG_GRANT_HANDLE)` 获取代际 `EndpointHandle` 并以零物理地址 `BlockLease (gpa == 0)` 发起数据面传输，由 `service-mm::CMD_MAP` 强制校验真实发送方所有权/租约绑定（外部 HPA 伪造一律 `CapDenied`）。同时，`service-pm` 按 **ADR-T5** 维护正交四元组 `Principal(uid, ws, pkg, pid)` 与 96 槽定长作用域化 `GrantTable`（`Any`、`PathPrefix`、`ServiceTag`、`deadline` 与 `max_depth` 单调收窄），配合 `service-vfs`/`service-net`/`service-store` 经 `CMD_CAP_QUERY_SCOPED(0xCC)` 精确执法且完全免疫 Lore 文件快照 `rollback`（可通过 `caps grants`、`caps grant-path/revoke-path`、`caps grant-svc/revoke-svc` 与 `caps check-grant` 实机验证）。

### 2.3 从 Shell 调用服务与 `Assembler` 命令视图（`ActionView`，`ADR-T3`）

`call blk size 0` 返回 RAM 盘的块数和块大小，`call reg look vfs` 返回 VFS 提供者的 PID 和种类。两列结果用空格分隔，可进入流式管道或重定向到文件。参数错误、未发布可调用签名和服务返回错误都会产生非零状态，脚本可以用 `||` 处理。

服务在签名中声明可由命令文本编码的参数（支持无参 `ARG_INLINE_VOID`、消息偏移 4 的小端 `u32` 或右补空格的四字节标签），回复包含状态和两个整数字段。注册表在同一次具名查询（`bind_call`）中对用户进程校验 `QueryScope::ServiceTag` + `spec.cap_mask` 能力门禁，返回签名并向调用者转授仅含 `HANDLE_RIGHT_SEND` 权限的提供者句柄，内核在发送时检查进程代数。

按 **ADR-T3**，`sos_services::action_view` 将消费者局部依赖别名（`DepAlias` -> `/deps/<alias>`）、服务接口标识（`InterfaceId`）、操作助记符（`OperationId`）与终端动作名（`ActionName` -> `/bin/<action>`，`1..=16` 字节 ASCII `[a-z0-9_-]`，严禁遮蔽封存 `BIN_APPS`）彻底分离为四类正交强类型。用户可通过 `pkg action [list | bind <act> <iface> <op> | bind-pkg <act> <pkg> | unbind <act> | clear]` 经 `service-assembler` 编排 `/bin` 命令视图：当动作指向 `ActionTarget::TypedRpc` 时，Shell 直接在进程内调用类型化 RPC（完整支持重定向与管道，**0 包装 ELF 进程派生**），并在 `/bin/<action>` 投影只读 `#!action rpc <iface>.<op>` 描述符；当动作指向 `ActionTarget::Package` 时启动绑定包实例，且在 `pkg apply` 失活该包或动态非系统服务退出时自动清理失效绑定。`service-assembler` 在每次 `ActionMutation` 生效后同步经 `CMD_MIRROR_ACTION(0x21)` 镜像至根账本 `service-pm`，使 `ActionView` 在 `service-assembler` 或 `service-ipc-reg` 任一受监督服务故障重生后均能零丢失自动恢复。会话局部轻量别名 `alias` / `unalias` 亦继续保留。

## 3. Cordis 预装包、多版本 Realm 与包源/租户治理

构建镜像时，`pkgimg` 读取 [packages.manifest](../../crates/boot/packages.manifest) 并输出 v3 格式包目录（`SOSPKG\0\x03`）。每一行在 7 个标准列之后可附带可选属性 `source=<id>`（默认 `official`）和 `tenants=all|ws:<id>[,ws:<id>...]`（默认 `all`，即 `tenant_mask = u32::MAX`）。候选唯一身份为 `(source, name, version)`。载体可以是 RISC-V ELF 或 WASM，服务键沿用注册表的四字节名称，`-` 表示空列表。payload 路径相对于清单所在目录。每个共享目录最多容纳 32 个候选修订，每个 Workspace 同时装配最多四个条目。每个包最多提供四个键、依赖四个键。

```text
name version carrier provides deps caps payload
sum 1.0 wasm sum cnt - ../../target/wasm32v1-none/release/examples/checksum.wasm
count 1.0 elf cnt vfs fs_read ../../target/riscv64gc-unknown-none-elf/release/wc
sum 2.0 elf sum cnt - ../../target/riscv64gc-unknown-none-elf/release/examples/checksum
sum 2.0 elf sum cnt - ../../target/riscv64gc-unknown-none-elf/release/examples/checksum source=community tenants=all
alt-only 1.0 elf alt vfs fs_read ../../target/riscv64gc-unknown-none-elf/release/examples/checksum source=community tenants=all
vault-a 1.0 elf va vfs fs_read ../../target/riscv64gc-unknown-none-elf/release/examples/checksum tenants=ws:0
vault-b 1.0 elf vb vfs fs_read ../../target/riscv64gc-unknown-none-elf/release/examples/checksum tenants=ws:1
```

工作区尚未保存过包选择时，按启动镜像的初始 `ActiveSelection`（按当前 Workspace 过滤可见性）装配，默认选择 `sum 1.0` 和 `count 1.0`。构建器按载体字节计算 Lore 块域的 BLAKE3 地址。引用同一地址的清单共用一段代码，清单修订摘要纳入 `source`、`tenant_mask`、名称、版本、服务声明和能力。运行 `target/release/pkgimg --inspect crates/boot/target/packages.bin` 可以查看每条记录的来源、租户掩码、修订、内容地址和物理镜像内的字节偏移。[初始图](../../crates/boot/packages.graph)

QEMU 将包镜像一次性装入 `0x8960_0000` 的 2 MiB 物理槽。内核将该大页设为 `U=0` 只读，由 `service-pm` 仅将其私密映射至 `0x4100_0000` 给 6 个授权系统服务。A、B 的 assembler 分别验证镜像并在本地服务注册表上装配。Cordis 支持 Realm 作用域（`@1..=@15`，默认主 Realm 为 `@1`）：同 Realm 拒绝同名或同提供键冲突，不同 Realm 允许同名与同提供键并存；依赖解析严格遵循“系统服务（`KIND_PROC`）优先 → 同 Realm 提供者 → 主 Realm `@1` 回落”。活动条目在 `/pkg` 按来源与 Realm 分层发布：

| `/pkg` 虚拟路径 | 含义与隔离规则 |
|---|---|
| `/pkg/<name>` | 默认主 Realm（`@1`）的官方源（`source=official`）包。 |
| `/pkg/<source>/<name>` | 默认主 Realm（`@1`）的第三方来源包（`source != official`），永不遮蔽 `/bin` 或官方 `/pkg/<name>`。 |
| `/pkg/@<realm>/<name>` | 非默认 Realm（`@2..=@15`）的官方源包（如 `/pkg/@2/sum` 与 `/pkg/sum` 共存）。 |
| `/pkg/@<realm>/<source>/<name>` | 非默认 Realm（`@2..=@15`）的第三方来源包（如 `/pkg/@3/community/sum`）。 |

Shell 默认 `$PATH=/bin:/pkg`，`/bin/<cmd>` 始终先于 `/pkg/<cmd>` 解析，且裸 `/pkg/<cmd>` 仅解析主 Realm 官方包。PM 检查发起方的读取权限、当前 Workspace 可见性与装配状态。一般能力取父进程与清单的交集，时限授权保留原截止时间。源码分别见 [装配器](../../crates/sos-services/src/bin/service_assembler.rs) 和 [Cordis](../../crates/sos-services/src/cordis.rs)。

### 在线切换多版本装配图与快照导出

`pkg list` 仅列举对当前 Workspace 可见的候选包（对不可见租户包完全隐藏），逐行显示 `[<source>/]<name>`、版本、载体、状态（`available`、`active` 或 `active @2` / `active @1,@2`）及租户私密标记 `[private]`。输出可重定向或接到管道。

`pkg apply <路径>` 从 VFS 读取完整目标图，每行格式为 `[source/]name version [@realm]`（支持空行和 `#` 注释）：
- **官方源优先（P4）**：未限定 `source/` 的行仅匹配 `source == "official"`，即使官方源不存在该名称也绝不回落至第三方源（返回 `NotFound`）；安装第三方包必须显式写为 `<source>/<name> <version>`。
- **租户防枚举（P4）**：请求对当前 Workspace 不可见的租户候选与请求不存在包返回完全相同的 `Error::NotFound`。
- **多版本并存（P2）**：以下装配图可在同一 Workspace 同时运行 `sum 2.0`（ELF，`@1`）、`sum 1.0`（WASM，`@2`）与 `community/sum 2.0`（ELF，`@3`），三者共同绑定主 Realm 的 `count 1.0`：

```text
count 1.0
sum 2.0
sum 1.0 @2
community/sum 2.0 @3
```

`pkg export <目标路径>` 经 `ASM_PID::CMD_PKG_EXPORT` 将当前 Workspace 已装配的多版本选择按规范 `(realm, slot)` 顺序导出为可确定性往返的图快照文件，随后可随时经 `pkg apply <目标路径>` 完整还原。

### 运行期在线可写 `Lore CAS` 动态包体系（`UnifiedCatalog`，槽位 `16..31`）

除引导期只读共享包缓存（静态槽 `0..15`）外，每个 Workspace 还拥有持久化在本地 Lore 卷中的**在线可写动态包表（动态槽 `16..31`，`DYN_PKG_SLOT_BASE = 16`，最多 16 个动态候选）**，由 `UnifiedCatalog` 在 `service-pm`、`service-ipc-reg`、`service-assembler` 与 `service-vfs` 中与静态目录无差别统一编址（总槽位 `0..31`）：

- **在线安装与检疫隔离准入（`pkg install [-q|--quarantine] <vfs-bin> <[source/]name> <version> [provides|-] [deps|-] [caps|-] [tenants=...]`）**：`service-assembler`（`CMD_PKG_INSTALL = 0xB4`）以 `READ_FOR_PID_OFF = caller` 委托 `service-vfs` 按**发起者真实 `CAP_FS_READ` 与 `/safe` 租约**流式读取候选二进制（杜绝代理越权读取），自动校验 4 KiB W^X PIE ELF（`ElfPlan::parse`）或合法 WebAssembly 模块（`wasm::parse`），经 `service-store`（`CMD_DYN_PKG_INSTALL = 40`）将二进制载荷存入 `Lore CAS` 并把元数据（含准入标志位 `DYN_PKG_FLAG_QUARANTINED` / `DYN_PKG_FLAG_VERIFIED`）持久化为 `RecordKind::DynPackages = 8`（`SOSDPK` 记录）。带 `-q|--quarantine` 安装的不可信候选包标记为 `[dyn,quarantine]`，在 `UnifiedCatalog::validate_selection` 中被硬阻断激活（`pkg apply`、`ws blueprint stage` 与冷启动恢复一律返回 `Error::CapDenied`）。
- **原生检疫沙盒试跑与原子晋升（`pkg verify [--timeout-ms <ms>] <[source/]name[@version]> [args...]`，Phase 3 E3-S4）**：`service-assembler`（`CMD_PKG_VERIFY = 0xB6`）检出候选载荷并委托 `service-pm`（`CMD_QUARANTINE_TRIAL = 0x22`）拉起一次性硬件 `hgatp` 隔离、零物理 MMIO 的检疫沙盒 `WS_CREATE_QUARANTINE(2)`。宿主与沙盒 `PID 1` 通过 128-bit BLAKE3 会话密钥（`compute_qbox_mac`）双向鉴权流式传输载荷与回传 32B `QuarantineReport`（彻底挫败沙盒内非特权进程经 `WS_OP_CHAN_SEND` 伪造 `PASS` 帧攻击），并在 HS 逃逸围栏、父子专属通道围栏、7 根 `ADR-T2` 命名空间围栏（强制剥离 `CAP_SAFE_ACCESS`、零 `/safe` 租约、零 `/mnt` 授权，写入落于一次性 RAMDISK 对宿主零污染）及毫秒级看门狗时限下试跑 ELF/WASM 候选包；汇总 `verdict`、`exit_code`、`syscalls`、`ipc_sent`、`page_faults`、`cap_checks/cap_denials`（合并用户态 IPC/VFS 拒绝、HS 逃逸围栏拒绝与通道伪造检测）后无条件 `WS_OP_DESTROY` 回收 64 MiB HPA。仅当零违例 `PASS` 且沙盒已确认销毁时，才经 `service-store`（`CMD_DYN_PKG_SET_FLAGS = 43`）原子晋升为 `[dyn,verified]`。
- **GC 根保护、跨层依赖与冷重启持久化**：所有已安装动态包的 `payload_rev` 与准入状态（`[dyn]` / `[dyn,quarantine]` / `[dyn,verified]`）在 `lore gc` 双区乒乓压缩中均作为一等存活根保护，跨冷重启与在线扩容自动恢复；动态包与静态包共享同一套 4 字节 `text_tag` 契约键空间，支持动态包依赖静态包契约、多 Realm（`@1..=@15`）并存、`pkg action bind-pkg` `/bin` 投影以及完整的 `ADR-T2` 七根命名空间隔离。
- **安全卸载（`pkg uninstall <[source/]name[@version]>`）**：严格拒绝卸载只读静态包、当前处于激活态的动态包，以及卸载后会导致更高槽位同名活跃包 `stable_name_id` 漂移的锚点槽位（返回 `Error::CapDenied`）；去激活并卸载后，无主载荷对象在下次 `lore gc` 时自动回收。

assembler 只接收受信任 Shell 的图变更、在线安装卸载与导出请求。注册表在一次调用内完成多 Realm Cordis 条目、提供键和依赖订阅的原子校验，随后请求存储服务保存修订摘要（`@1` 保持 `pkg.revision`，`@2..=@15` 采用 `sos-realm-v1\0` 域分离 BLAKE3 摘要 `revision_for_realm`），存储确认后再提交新绑定。冷启动或 `service-ipc-reg` / `service-assembler` 监督重生时均自动还原当前活动包图，无需改动静态包镜像格式。

### 包的文件空间与授权

应用从 `/pkg` 启动时，PM 按 `(source, name)` 生成独立稳定身份 `stable_name_id` 并将本次修订的能力声明绑定到进程。官方源与第三方源同名包持有不同 ID，彼此的 `/safe` 租约与 `/tmp` 内存树彻底隔离。按 **ADR-T2** 纵深防御原则，`service-pm`（PDP）与 `service-vfs`（PEP `vfs::spaces::space`）对所有受限包主体（`pkg_id != 0`）实施严格的原生 7 根命名空间围栏——仅允许访问下表列出的 6 类包可见子树，对 `/`、`/bin/*`、`/pkg/*`、`/trash/*`、`/shadow/*` 及根命名空间散落文件的任何越界探测一律立即返回 `Error::CapDenied`。

| 包访问的路径 | 内容和生命周期 |
|---|---|
| `/app/manifest`、`/app/payload` | 当前运行包实例自身的只读清单元数据与二进制载荷（内禀只读，写操作恒返 `EROFS`；非包主体下 `/app` 为空只读目录）。 |
| `/deps/<alias>/manifest`、`[/deps/<alias>/payload]` | 仅投影当前运行包在所属 Realm 显式声明的**直接依赖**，严格隐藏传递依赖与同工作区无关活跃包（访问返回 `ENOENT`）。 |
| `/mnt/disk/<文件>` | 显式外部卷挂载；受限包主体（`pkg_id != 0`）除清单声明对应读写位外，还必须持有显式 `GrantScope::PathPrefix("/mnt...")` 授权（如 `caps grant-path /mnt/disk r`，拒绝无作用域 `base_caps` 与通配 `GrantScope::Any`）。 |
| `/data/<文件>` | 当前 Workspace 共用，可按清单及启动者的文件权限（或路径前缀 `ScopedGrant`）读写。 |
| `/safe/<包名>/<文件>`（官方包） / `/safe/<source>/<包名>/<文件>`（第三方包） | 存入当前 Workspace 的 Lore overlay（官方包落于 `/pkg/<包名>`，第三方包落于 `/pkg/@src/<source>/<包名>`），随已有提交、回滚机制管理。每次访问都要求清单声明 `safe_access` 且用户对这个 `(source, name)` 的租约有效；第三方包越权访问官方 `/safe/<包名>` 恒返 `CapDenied`。 |
| `/tmp/<包名>/<文件>`（官方包） / `/tmp/<source>/<包名>/<文件>`（第三方包） | 同 `(source, name)` 活动实例共用独立内存目录。最后一个实例正常或异常退出后释放，下一次启动看到空目录。 |

用户通过 `caps grant-pkg-safe <name|source/name> <ms>` 和 `caps revoke-pkg-safe <name|source/name>` 管理包私有敏感目录租约。`/bin/caps` 不再直接访问包目录镜像，而是将包标识直接发往 `service-pm::CMD_PKG_SAFE` 由服务端按当前 Workspace 可见性解析，对其他租户的私密包返回与不存在包完全一致的 `Error::NotFound`。

VFS 路径上限是 128 字节。官方包名最多 120 字节，第三方包 `<source>/<name>` 最多 119 字节，以确保 `/pkg/@15/<source>/<name>` 与 `/safe/<source>/<name>/x` 均落在上限内。
