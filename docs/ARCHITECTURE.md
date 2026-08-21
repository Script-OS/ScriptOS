# ScriptOS (SOS) 权威架构文档

> 状态：**权威来源（单一事实）**。本文档由 2026-08-02 七轮架构问答整理而成，取代所有零碎设计文档的"目标架构"地位。
> 原设计文档一律视为**历史素材与思路参考**，仅在有明确标注时作为决策依据；本文档与旧文档冲突时，以本文档为准。
> 历史素材已于 2026-08-13 归档至 `docs/archive/`（原笔记区副本，不维护）。
> 旧文档阅读索引与状态标注见根目录 `README.md`。
> 本文档位于 `docs/`（归档规则见 §7）。
> 人类与 AI 的实现/验证纪律由 `docs/IMPLEMENTATION-GUIDELINES.md` 规定；它不能修改本文的目标权威，只约束如何安全落地。
> 2026-08-19 至 2026-08-21 已完成一轮 `docs/archive/` 原始意图与当前架构的人工核对，并基于微内核 IPC 性能分析继续收束调用安全、进程启动/退出、双轨执行 ABI、用户态 pager、地址空间随机布局、系统托管 workspace env、可信引导和一次性生产切换；本轮确认的取代关系见 D66–D116。实现现状若与这些目标不变量冲突，属于待迁移债务，不构成事实反向覆盖架构的理由。

## 1. 项目定位

| 维度 | 决策 |
|---|---|
| 根本目标 | **研究驱动、真实可用的操作系统**：允许在实现早期推倒错误 POC，但每个正式里程碑必须形成可启动、可交互、可持久恢复的端到端系统，而不是只验证孤立机制 |
| 硬件平台 | **RISC-V，QEMU 起步**（利用 H 扩展 VU/VS/HS/M 四级特权；真机后置） |
| 技术栈 | **全 Rust**（主线内核/HiveBase/系统服务 + 分布式组网实验线均迁 Rust） |
| 应用执行格式 | **双轨一等公民、Native 优先**：ScriptOS Native ELF 与 WASM 都是正式执行格式；同一入口存在合规的目标 ISA Native ELF 时，默认装配策略优先 Native ELF，WASM 保留可移植、受控运行时与跨 ISA 路径 |
| 实现策略 | **复用基础设施，自研核心**：rustsbi / QEMU / lore 等做底座；HiveBase、内核、workspace 模型、安全机制自研 |
| 后向兼容 | **默认不兼容**（研究型项目无兼容义务） |

## 2. 目标架构蓝图

### 2.1 分层结构

```
┌──────────────────────────────────────────────────────────────────┐
│ userland: workspace set                                          │
│   one abstraction; isolation is an attribute                     │
│   vm workspace: VS guest; sandbox workspace: process group       │
│   apps use libos/service adapters                                │
├──────────────────────────────────────────────────────────────────┤
│ SoS system layer                                                 │
│   normal ws: assembler, PM, MM, IPC, FS, driver, network         │
│   SYSTEM control ws: trusted VU services incl. Package Store     │
│   VS microkernel: IPC, scheduling, paging, interrupts            │
├──────────────────────────────────────────────────────────────────┤
│ HiveBase-H: hypervisor substrate                                 │
│   HPA frames, G-stage maps, workspace/resource ledger            │
│   DeviceHandle, MMIO/DMA ownership, sealed-object mapping        │
├──────────────────────────────────────────────────────────────────┤
│ HiveBase-M: boot/trap layer                                      │
│   BootROM handoff, M-mode trap, enter HiveBase-H in HS           │
└──────────────────────────────────────────────────────────────────┘
```

**二进制来源与 `/bin` 权威（D66/D67）**：`crates/apps` 是 ScriptOS 自有应用的源码仓库，不是运行时安装树。NORMAL 环境中的二进制权威来源是 persistent raw store 内经 Package Store 校验的不可变 `PackageRevision`；FAT `/disk/bin`、QEMU `-device loader` 和固定 cache 区只能是迁移期载体，不得成为目标启动或 exec 权威。`/bin` 是 assembler 从当前 `AssemblyRevision` 生成的只读 action 投影，不存放或复制二进制字节。

**shell 与验证边界（D66）**：交互 shell 是由 assembler action 启动的普通用户态包。NORMAL boot 的环境激活、默认 action 选择和 exec 编排全部属于 assembler；PM 不再持有 `/bin`、应用目录或启动策略。VERIFY 场景必须迁出生产服务实现，作为外部/专用测试 harness 驱动同一公开契约，不保留生产服务中的 VERIFY 分支。

启动链：`BootROM → stage0 → HiveBase(M) → HiveBase-H(HS) → SoS Kernel(VS)`。
四级特权（RISC-V H 扩展）：VU-0 / VS-1 / HS-1 / M-3。
**资源治理语义（设计方向，§2.8 E1）**：sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 有权在空闲时冻结/缩减 workspace 资源投入远程计算；B2 已实现静态配额。**第一刀动态化 = MEM-1/5/6（2026-08-18）**：动态 guest 可 `ws grow`/`ws shrink` 相邻 2MiB（op 7/9）并用 `ws quota` 查 size（op 8）；kernel A / B2 仍静态。完整 sudo 鉴权 / 冻结 / 非相邻仍为下一层。

### 2.2 核心抽象：Workspace

- **统一抽象**：所有 workspace 是同一抽象，**隔离级别是属性**（虚拟机级 / 轻量沙盒级），HiveBase 按属性选择实现路径。
- **环境是装配出来的**：包管理器提出期望，Package Store 校验并提升不可变对象，assembler 独占 `AssemblyRevision` 的生成、reconciliation、环境激活与启动编排权。用户和应用不能直接挂载或伪造 `/bin`、`/app`、`/deps`。
- **装配图是确定绑定**：装配图至少包含 Actions、PackageInstances、ContentBindings、ServiceBindings、StateBindings 与初始 CapabilityPolicy；它是 lore 不可变对象，增量 reconciliation 只替换受影响子图。
- **标识空间分离**：包内容依赖用 consumer-local alias 绑定 exact export；进程外服务依赖用稳定 `InterfaceId`；接口操作用 `OperationId`；命令别名是 assembler action entrypoint。禁止把包依赖键、IPC 服务名、操作名和命令名压成同一平面键空间。
- **多版本是基本能力**：同一 workspace 可同时装配 `A@1.1` 与 `A@1.2`；具体 consumer 的内容 alias 或 `InterfaceId` provider binding 决定其版本，不能依赖 workspace 全局单 provider 假设。
- **快照/热更新语义**：workspace 快照原子包含（AssemblyRevision，data revision，safe state revisions），排除 temp；恢复 = 检出 + 干净重激活，进程从干净状态重启；用户态热更新通过新装配版本完成，不迁移任意进程内存状态。
- **两级混合隔离**：默认虚拟机级（强隔离、验证 H 扩展），轻量沙盒级用于 trusted/内部场景。
- **生命周期**：clone 是同一个投影原语，可选择 assembly/data/safe 子集；parent 只表达 lineage，不产生环境继承权。无通用 workspace merge；数据交换必须经显式 transfer/share CAP。destroy 先释放运行态并进入可恢复 tombstone，purge 才删除持久对象与引用。
- **切换语义**：workspace 切换由 HiveBase 的 `WorkspaceFocusOperation` 单点提交，同一个 `FocusEpoch` 同时约束调度前后台事实与交互 seat 绑定；终端输入在提交窗口 fail-closed，旧 epoch 的输入绝不重标为新 workspace。提交后再对旧 workspace 的非 daemon 进程执行有界 freeze，daemon/服务继续在后台配额中运行。终端 detach、workspace background 与 freeze 是三个正交状态，详细契约见 §2.22；超时必须是结构化结果，不允许无限等待或把“切换”简化成裸 UART 接收方替换。
- **权限不是目录层级**：`USER`、`WORKSPACE`、`PACKAGE` 是执行主体、对象和资源请求上的正交安全标签；未授权对象在 lookup/枚举阶段即不可见。SYSTEM 是不可由普通用户进入或构造的控制身份，但系统运行期可以存在经 immutable generation 引导的 SYSTEM 服务。

### 2.3 存储与同步底座：lore

- **复用 [lore](https://github.com/EpicGames/lore) 的对象语义与 host 侧能力**（内容寻址 + Merkle 树 + 不可变修订链 + 分块去重 + 稀疏物化 + 轻量分支）。系统内按 D35 实现 no_std 语义子集（blake3 + 自研 FastCDC 分块器），lore 本体经 CLI/server 二进制定位 host 侧；不再声称将 lore crate 直接嵌入系统。
- **统一底座**：软件包仓库与 workspace 数据同步**共用同一套 lore 存储原语**（去重、只读共享、按需物化天然满足"包只读共享不占额外硬盘"）。
- **persistent raw store 是权威介质**：QEMU 挂载的 raw 磁盘承载 lore 对象、manifest、不可变包版本、依赖对象、workspace 数据和引用账本。FAT `/disk` 仅是经授权的普通/可移除数据面，不承载系统二进制权威。
- **shadow 是授权后的上层模式**：只能覆盖明确授权的 subtree，并携带 revision 与 provenance；底层仍由 lore 修订链驱动。
- **同步默认不传播**：temp 永不同步；safe 仅显式 opt-in 且端到端加密；data 按对象 `SyncPolicy`；package bytes 只由 Package Store 管理。远端变更先进入 quarantine branch，绝不直接成为当前 data root、exec 来源或 assembly 输入。
- **同步安全风险（§2.8 E7）**：修订链只提供可回溯性，不能阻止恶意传播；必须用来源标记、隔离分支、显式授权与 assembly 禁入共同防御。
- **已知张力（演进触发条件）**：lore 是 centralized 服务端架构，与去中心化自组网愿景冲突。当前接受 centralized（POC 单机 local 模式起步），**当"无服务器组网"成为硬需求时**重新评估（届时接口已由引擎抽象隔离，可替换）。

### 2.4 安全模型

- **主模型：typed Capability**：授权记录为 `Grant(subject, resource_or_interface, rights, deadline, grantor, delegation)`；权限位只是 `rights` 的局部编码，不能再用单个全局 `u32` 表示系统能力。
- **执行身份由系统绑定**：每个执行上下文至少绑定 `(UserId, WorkspaceId, PackageInstanceId, ProcessId)`；跨 workspace gateway 必须从可信上下文盖章真实来源，禁止相信 payload 自报身份。
- **启动快照与检查职责**：assembler 给出已批准的身份、namespace 和初始 grants；PM 保存进程的 initial grant digest、freeze-time lifecycle attachment snapshot 与死亡事实，这些只用于审计/回收，不替代当前 HandleTable；资源/接口提供方在访问点按 exact typed grant 检查。临时授权可按 deadline、重启或显式撤销失效。
- **用户数据授权**：应用不能因“由当前用户启动”而获得用户完整数据树；文件选择、媒体库或目录授权产生 `DataGrant`，再由 namespace 投影或 typed handle 提供访问。授权可撤销，不改变对象所有权与计费归属。
- **路径不携带权限**：symlink 只保存目标文本，路径解析必须从调用者显式提交的 `NamespaceHandle`/`DirectoryHandle` 取得不可扩大的 `ResolutionRoot`，逐分量检查可见性与 grant。服务不得接收一个裸路径后改用自己的 ambient namespace 代调用者解析；窄 DataGrant 中的绝对链接仍以该 grant 的 synthetic root 为 `/`。完整契约见 §2.13.5 / D108。
- **不可伪造不依赖“随机编号”**：本地 capability、handle、CallId 和 generation 的安全性来自内核/权威服务的 typed table、调用上下文、作用域与不复用纪律，不来自编号难猜。密码学随机性由显式授权的 SYSTEM Entropy Service 提供；无安全熵时基础本地机制继续，但任何依赖不可预测性或未另行证明 nonce 唯一性的操作 fail-closed。完整契约见 §2.23 / D109。
- **场景补充**：永久只读区采用 BLP（不向上读、不向下写）等模型按需引入。
- **安全职责分层**：
  - HiveBase：workspace 边界、HPA/设备所有权、资源账本、sealed-object 映射原语。
  - SoS 微内核：进程身份绑定、地址空间和 IPC 机制，不持有包或文件策略。
  - SYSTEM/普通 VU 服务：在各自接口边界实施包、命名空间、数据和设备策略。
- **SYSTEM 边界**：普通用户无 SYSTEM 登录、调试、替换、挂载或自行构造路径。SYSTEM Package Store 可以在正常运行期存在，但只能由 immutable boot generation 建立并通过受限接口服务普通 workspace。
- **设备映射正式不变量**：只有被授权的驱动/资源服务才能获得 writable MMIO、块数据面或 DMA 所有权；禁止把 MMIO 或 RAM disk/块区以 U=1 RW 映射给全部 VU 地址空间。无 IOMMU 时，不可信 workspace 禁止直接 DMA，必须经共享 SYSTEM driver、bounce buffer 或复制数据面。
- **交互输入正式不变量**：物理输入只能沿当前 `InteractiveSeat -> TerminalSession -> ForegroundBinding` 的 exact generation/epoch 路由。旧事件、旧 controller lease、旧 seat permit 和 payload 自报 workspace 均不能改变路由；一个会话的普通 stdout 也不能伪造 SYSTEM trusted overlay、剪贴板授权或文件访问。
- **审计范围**：记录一切系统可观察的安全相关行为——typed action、跨边界 IPC/RPC、CAP 变化、包提升与装配、namespace 变更、设备映射、workspace 与资源操作。保留初始调用者，workspace 日志 hash-chain append-only；SYSTEM 流用户不可改。默认不记录原始 payload 或用户文件内容。
- **双重安全机制（设计方向）**：分布式平行权限层（投票）+ 单点权限隔离（微内核强隔离、用户禁入内核）。

### 2.5 内核机制

- **极简微内核**（VS 模式特权组件仅）：IPC + 调度 + 分页 + 中断。其余全部用户态服务。
- **内存三层职责**（D13；完整对象、commitment 与 pager 契约见 §2.19 / D93–D98）：
  - HiveBase：G 阶段页表（hgatp，workspace GPA 窗口 ↔ HPA 帧）+ 物理帧池 + 配额。
  - SoS 内核：VS 级 satp（进程 GVA ↔ GPA；分页原语，不含分配策略）。
  - SYSTEM Memory Manager：`MemoryObject`、`MappingRecord`、commitment、页驻留/回收策略与 VS fault 解析权威；它通过 typed grant 请求 HiveBase 兑现 workspace 资源，不把“申请哪块 HPA”的策略塞进内核。
  - 内存属性正交描述：`Reclaim = DropAndReload(BackingRevision) | Preserve`、`Mobility = Movable | Pinned`、`Residency = Pageable | Wired`，并分开 `SecurityScope`、`ChargeOwner` 与 lifecycle attachments。包/只读文件页可重建；heap/stack 为 Preserve+Movable；pager-critical 工作集为 Wired；DMA 至少为 Wired+Pinned。
  - G 阶段默认按 2MiB workspace extent 管理，VS 进程页从正式独立地址空间起使用 4KiB；对齐的 2MiB VS leaf 只是可拆分优化。HiveBase 决定物理放置与 hotplug，MM 决定分配/回收，内核只执行已经授权的映射与 fault 派发。
- **IPC/RPC**：完整权威契约见 §2.16。IPC 管理服务只负责 endpoint 建立、注册事实与受控解析；assembler 持有 `InterfaceId -> provider` 的装配权威；微内核持有不可伪造 handle、可信调用上下文、路由、调度交接、队列和映射机制。稳态调用使用激活期签发的 `EndpointHandle`，不按 PID 或字符串重新发现服务。IPC 执行资源使用弹性普通池和内核专有紧急回收池；耗尽只允许**有界回收与重试**，失败归因初始调用者并返回结构化错误，禁止无限回收直到成功。provider 死亡使对应 endpoint epoch 失效；assembler 根据死亡事实执行依赖撤出或 reconciliation，PM 不持装配策略。
- **Native 陷入 ABI**：正式 VU→VS 边界只保留 `cap_invoke`、`wait_control` 和 `current_execution` 三类逻辑入口；文件、terminal、进程编排、内存策略、workspace、随机数和设备业务都经 typed provider，不成为 syscall。kernel object 与用户态 endpoint 共用 capability invocation 语义，但由 target handle type/revision 分开 operation schema。完整契约见 §2.24 / D110。
- **调度**：内核仅本地 CPU 调度（时间片轮转、idle 常驻）；异构算子队列（CPU/GPU 队列、负载评估）作为**用户态计算调度服务，设计后置**；本地队列是基础，分布式调度后续加入。**多 hart 调度演进（D56–D64，用户确认 2026-08-17）见 §2.9**——HS 层 guest 调度机制（pick_next 决策点/central→DSQ 形态）与多 hart 规则 R1–R11 为当前权威。

### 2.6 网络与分布式

- **网络渠道统一抽象：纳入 POC**。任何物理连接（以太网/wifi/蓝牙/i2c…）都是"网络渠道"，只分速率不分协议；OS 提供统一接口，应用只看网络性能指标。其他 OS 中表现为 tun 设备。
- **分布式推进顺序**：
  1. 跨 PC workspace 同步：直接部署 **lore server**（POC 第二阶段）。
  2. 自研组网（wireguard + PBFT 改进、无服务器、异构设备互联）：**独立实验线**（全 Rust），成熟后并入 HiveBase 网络栈；长期愿景，不阻塞主线。实验线范围（§2.8 E8）：设备入网双向认证（"好心人网络" + 物理 PIN）、网络能力播报与网关选举、同账号设备注意力机制。
  3. UB 网络（整个网络视为一台大计算机、网络内存≈Cache）：设计方向，后置。
- 存储一致性设计方向：按延迟分层存储、数据冗余、节点掉线本地可用、数据分叉由修订链解决。

### 2.7 进程模型

- **职责收缩**：PM 只负责进程槽/生命周期协调、结构化死亡事实和用于回收/审计的 capability attachment snapshot；assembler 负责 workspace 环境激活、action/entrypoint 解析、启动顺序、provider binding 与死亡后的编排策略。PM snapshot 不是运行期授权来源。
- **进程与地址空间绑定（§2.8 E5）**：进程拥有独立地址空间 + 程序包装记录自己的区块表（内部看连续虚拟内存）；Task C POC 两进程共享内核页表为简化，Task D 演进。
- **typed action**：任何执行/IPC/RPC/资源操作都以类型化 action 或 interface operation 表达；`/bin/<alias>` lookup 返回绑定具体 AssemblyRevision 的 `ActionHandle`，不是可读写二进制或指向调用者 `/app` 的普通 symlink。
- **更新一致性**：新的 `/bin` lookup 读取当前 workspace AssemblyRevision；返回的 ActionHandle 固定目标 revision，避免 lookup/exec 竞态。已运行进程的 `/app`、`/deps` 与 CAP 快照保持其启动版本，直到退出或明确重新激活。
- **进程内信任闭包**：被加载到同一地址空间的动态库/插件共享宿主身份、CAP、safe 与故障域；需要安全隔离的组件必须作为独立 provider 进程运行。
- **启动输入输出**：assembler 在 `LaunchOperation` 中固定不可变 `StartupData` 与显式 `InitialHandleTable`；标准输入、输出、错误是 typed stream handle，不是环境字符串、公共 PID、裸 UART 或隐式继承的全局 fd。Native libOS 和 WASI adapter 可以在进程内把同一语义适配成各自熟悉的 ABI，不能改变能力边界。完整契约见 §2.22。
- **workspace env 权威（D116）**：持久 env 由 SYSTEM control workspace 中统一的 Workspace Environment Service 按 `WorkspaceGeneration` 托管；workspace base、session branch 和 process snapshot 是同一服务的三层 revision。assembler 只消费 exact `EnvViewHandle` 并把服务签发的不可变 EnvBlock 映射进 Startup Arena，不能自行拼装或相信调用者 payload。env 只承载普通配置；权限/资源经 `InitialHandleTable`，身份经内核 sealed execution context，密钥经专用 capability。完整契约见 §2.22.1。
- **执行层次（D100）**：Process 持有地址空间、身份、CAP 和 D90 生命周期，Thread 是内核唯一可调度实体并携带 ISA/execution-class tag；语言 runtime 的 task/future/fiber 留在用户态，不建立第三套内核调度身份。完整状态、等待和退出语义见 §2.21。
- libos：进程内服务代理。Linux compatibility 仅是 D92 长期路线，若触发也必须由 sandbox 内 Service adapter/personality/libOS 提供，不能进入微内核核心；当前不把 Linux ELF 标记为可执行入口。

### 2.8 历史设计意图吸收清单（2026-08-13，源自 docs/archive/ 原始笔记）

原始笔记中的设计意图经重新整理后并入权威文档（D32）。本表保留来源追踪；经后续 ADR 收束的项目以对应主小节和最新 ADR 为准。实现若冲突，应登记迁移债务或重新发起架构决策，不能未经确认反向覆盖本文档。

| # | 补充项 | 内容摘要 | 来源笔记 | 归属 |
|---|---|---|---|---|
| E1 | 资源治理语义 | sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 可冻结/缩减空闲 workspace 资源投入远程计算；进程迁移时存储资源一并迁移；核间调度网络化的序列化安全问题 | HiveBase原始设计 | 设计方向；B2 静态配额之上演进。**MEM-1/5/6 起步**：动态 guest 相邻 grow/shrink + quota 查询（无鉴权/无冻结/无非相邻） |
| E2 | 指令执行注册表 | 任何行为（执行/IPC/RPC）在系统指令表中按类型注册；RPC 可封装为指令而非新二进制 | SOS基本哲学 | 设计方向；Task D/F 输入 |
| E3 | data/safe/temp 三层数据空间 | data = 经 DataGrant 暴露的用户/workspace 所有数据；safe = package-private、版本化持久状态；temp = activation-scoped 临时态 | 原始设计文档 | 已由 D74/D76 收束，见 §2.13 |
| E4 | workspace 切换 freeze 语义 | 切换时有界 freeze 非 daemon；daemon/服务继续在后台配额中运行 | 原始设计文档 | 已由 D73 收束，见 §2.2 |
| E5 | 进程与地址空间绑定 | 进程拥有独立地址空间；程序包装记录自己的区块表（内部看连续虚拟内存）；Task C 两进程共享内核页表为 POC 简化 | 系统组成讨论/内存管理草稿 | §2.7；Task D 输入 |
| E6 | IPC 耗尽回收与归因 | 原笔记提出 IPC 池 OOM 时重复回收直到成功、消耗归因初始调用者，并识别调用链开销 | HongMeng 笔记/IPC设计文档 | 归因与独立回收资源由 D86 保留；“无限重复直到成功”被 D86 取代为有界回收、预算耗尽返回结构化失败，见 §2.16.8 |
| E7 | 同步安全风险 | 远端进入 quarantine branch；temp 不同步、safe opt-in+E2E、data 按 SyncPolicy、package 仅 Package Store；禁止同步结果直接成为 exec/assembly 输入 | 文件版本控制底层设计 | 已由 D79 收束，见 §2.3 |
| E8 | 组网实验线范围 | 设备入网双向认证（好心人网络 + 物理 PIN）、能力播报与网关选举、同账号设备注意力机制 | 分布式组网实验 | §2.6 D17 实验线范围 |
| E9 | 栈表统一管理 | 栈是 Preserve+Movable 的 execution-context 内存；guard page + demand growth，虚拟连续而物理可移动，不设固定物理栈区 | 堆栈设计草稿 | 已由 D78 收束，见 §2.5 |
| E10 | IR 检查点执行模型 | block 边界 checkpoint、caller 保存现场、block 参数进 IR、block 间 temp 隔离、不兼容现有调用约定 | IR可行性草稿 | 设计方向；Task I 输入 |
| E11 | 镜像创建三类型 | clone 统一为 assembly/data/safe 可选子集的投影；parent 只保留 lineage，无通用 merge | 原始设计文档 | 已由 D73 收束，见 §2.2 |
| E12 | 包管理器系统级优先 | 包管理器提出来源与版本期望；Package Store 校验/提升全局对象，assembler 按 consumer binding 和 policy 解析，不能按同名全局覆盖 | 原始设计文档 | 已由 D67/D68/D71 收束，见 §2.12 |

**已被后续决策取代的原始想法（不再作为目标）**：「完全模块化 kernel（no kernel）」（D7 定极简微内核）、「内核提供 Linux 兼容层 syscall」（定为 Service adapter/libos 非核心）、「每 CPU 一个内核取全局共享队列」（D15 本地调度先行）。

### 2.9 调度机制与多 hart 演进（D56–D64，2026-08-17 用户确认）

**三层调度关系**（职责分离，互不替代）：① HS 层 guest 轮转（`run_rotation`，调度对象 = guest）；② HS 层前台输入路由（`ws switch`，调度对象 = 控制台输入归属，不改执行权）；③ VS 层进程调度（内核 `next_running`，调度对象 = VU 进程）。**共同不变量：切换只发生在 trap 边界**——这是诊断行原子性与验证锚点的根基。

**机制面稳定不变量**（多 hart 演进不可破坏）：
1. 轮转只在 trap 边界发生（每 hart 自己的 trap 边界）；
2. ctx 保存/恢复机器 hart 中立（`GuestContext` 为完整执行快照——guest 在 hart 间迁移 = 移交 ctx 指针，切换代码零改动）；
3. 默认策略恒为现 RR（固定次序轮转），VERIFY 恒选 RR；
4. VERIFY 判定锚点保持 `-smp 1` 逐字零回归（D63）。

**形态演进**（参考 scx/sched_ext 的机制/策略分离、DSQ、central scheduling；rCore-N SMP 与 K210 多核报告的启动协议、per-hart 锚定与单所有权教训）：
- **现状（单 hart）**：单个 `run_rotation` 固定次序扫描 ws 表 + 单 mtimecmp = min(全体 deadline)。
- **S2 central scheduling**：决策 hart（hart 0）独占全部共享状态（guest 表/分配器/调度决策/调度诊断行），执行 hart 只跑自己的 guest 集、在 trap 边界经**请求槽 + IPI** 请示（RPC）；每 hart 编程自己的 mtimecmp（覆盖自己 guest 集的 min deadline）。
- **S3 分层 DSQ（Deferred，演进触发条件见 §6）**：per-hart 本地队列（免锁）+ 全局队列（锁/原子）+ 空闲 hart 工作窃取（scx DSQ 模型）。
- **guest:hart 1:1 分区、guest 单 vCPU**（D58）——多 hart 改动集中在 hivebase/boot 层，sos-kernel 与服务栈零改动；单 guest 多 vCPU 为 Deferred（触发条件见 §6）。

**guest 状态机**（S1 起，D61）：`Ready / Running(hart) / Dead / Done` 四分；**单所有权不变量**：每个 guest 恰在 {某 hart 的 Running, Ready 集, Dead/Done} 之一（预防 K210 报告记载的「正在某核执行 + 仍在就绪队列 → 被另一核抢跑」bug 类）；切换时执行 hart 先放回 Ready 集再取下一个（对应 K210 `run_current_thread_later`）。

**策略面**：调度决策点 = `pick_next`（S1 抽象；**hart 中立契约**：输入 = 本 hart 视角的队列快照（值语义），不引用全局轮转迭代状态——S1 写出的策略代码多 hart 下零改动）。策略 = RR（默认）/ 前台优先（S4，D62：前台 guest 优先获得时间片、后台让路）/ EDF 相对截止期（设计方向，scx_lavd 思路，利用既有 per-guest deadline + VSTIP 机制）。

**多 hart 规则 R1–R11**（自 2026-08-17 起对所有相关任务生效）：
- R1 状态三分法：新状态只允许 (a) boot 后不可变 / (b) per-hart / (c) hart0 独占（其它 hart 经 trap/IPI 请求）；禁止新增「全局可变 + 单 hart 论证」第四形态。
- R2 pick_next hart 中立（见上）。
- R3 跨 hart 唤醒只经 `kick_hart(hart)` 边界（单 hart 下 no-op；多 hart = SBI IPI）；禁止直接写其它 hart 的状态。
- R4 调度/分配器诊断行由决策 hart 独占打印（central 形态 = hart 0）。
- R5 每 hart 定时器循环：mtimecmp 重编程以「该 hart 的 guest 集」为单位（现集合 = 全集，未来 = 分区）。
- R6 per-hart 执行环境自足：HOST_FRAME/CURRENT_GUEST/轮转 static/HS 栈全部 per-hart；boot 契约显式化——`rust_main(hartid)` 按 hartid 分流（hart 0 = 全局初始化 + send_ipi 唤醒；副 hart = per-hart 初始化），停靠协议兼作 .bss 安全屏障（副 hart 在 hart 0 完成初始化前不碰任何全局——K210 教训）。
- R7 控制台行原子性（D59）：record 级串行化，见下。
- R8 输入路径串行化：`uart_poke_rx` + getchar 序列只允许前台 guest 的宿主 hart 执行；后台 hart 只查 FOREGROUND 标志返回 NoData，不碰 UART 寄存器。
- R9 分配器永归决策 hart：REGIONS/PT_POOL/ws 表所有权不随形态演进转移（分配器上锁无限期推迟）。
- R10 多对象状态变更单线程化：create/destroy/switch/RPC 等一律经决策 hart 的 dispatch 路径串行执行，执行 hart 只做单对象无嵌套操作（按构造消除 WAIT_LOCK 类死锁）。
- R11 共享设备初始化一次性（hart 0），per-hart 资源各自初始化。

**控制台输出模型（D59，用户方案确认）**：锁的是一条 **record** 而非字符——per-hart 格式化缓冲 → `spin_lock_irqsave`（RISC-V AMO `.aq/.rl`；锁前关本 hart 中断防「持锁被同锁的 interrupt printk 抢占」自死锁）→ 整条 record 持锁输出 → unlock/restore。panic 路径：**panic owner hart 选举**（首个 panic 的 hart 独占输出）+ emergency 无锁 raw UART（liveness 优先于排版）。guest 侧输出经 HS 转发为字符粒度、不承诺 record 级——跨 guest 交错由**归一化锚点**（W2_FLAT 先例）容忍。演进三阶段：Phase 1 = 持锁整条输出（S2 起点，QEMU 模拟串口下持锁成本可忽略）；Phase 2 = 先格式化后持锁（per-hart buffer）；Phase 3 = record ring buffer + console owner（Deferred，触发条件见 §6）。

**空闲模型（D60；目标交互语义由 D105/D106 收束）**：建 **UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 空闲的硬件机制前提。D60 的 guest getchar 轮询只保留 POC 零回归价值；正式用户输入必须由 SYSTEM Terminal Provider 经 typed ByteSource/TerminalEvents 和 `WorkspaceFocusOperation` 提供，见 §2.22。硬件中断可以唤醒可信 input adapter，但不能自行决定 workspace/session 路由。依赖固件升级（D57）。

**安全网**（吸收 scx watchdog/starvation）：per-guest 饥饿计数（连续 N 个轮转点未被选中 → 结构化诊断 + 强制调度一次，不静默不整机 halt）；`pick_next` 返回非法句柄/死 guest → 结构化错误 + 回退 RR（对应 scx「非法返回值即卸载」的静态等价物）；两者必须有可断言锚点（负向测试）。

### 2.10 页表与物理内存所有权（D65；粒度与 fault 语义由 D93–D98 收束）

> 目标：QEMU 只指定这块「硬件」有多少 RAM；虚实转换、帧分配、workspace 窗口全部由 ScriptOS 自管。不是移植 Linux mm，也不是 mimalloc。

**现状（要摆脱的写死）**：`run.sh -m 256M` 已给出 RAM，但系统把 `0x80000000..0x90000000` 与一批 HPA（内核 32MiB、B2、cache、ramdisk、MM 池 8×2MiB）写死在常量里。G 阶段几乎恒等（GPA=HPA，D28）；grow 只能吃紧邻空闲。换 `-m` 或非相邻空闲即失效。

**硬件事实（RISC-V H-ext + Tolaria）**：

| 层 | CSR | 翻译 | 所有者 |
|---|---|---|---|
| VS | satp Sv39 | GVA → GPA | sos-kernel |
| HS | hgatp Sv39x4 | GPA → HPA | hivebase |
| M | 无客户页表 | — | rustsbi |

这是硬件两级翻译（Tolaria《内存虚拟化》的 EPT/NPT 对应物）。**禁止影子页表**（VMM 再维护一套 GVA→HPA）：H 扩展就是为了不做这个。改 PTE 后必须 `sfence.vma` / `hfence.gvma`（Tolaria《页表遍历与 TLB 一致性》：TLB 软件失效）。这里必须分开两类异常：VS `scause=12/13/15` 是进程 GVA→GPA fault，由内核派发给已绑定的 SYSTEM MM pager；HS `scause=20/21/23` 是 GPA→HPA 的 G-stage fault，正常已授权页面在安装 VS PTE 前就必须有 HiveBase backing，因此它默认表示 extent/grant/隔离不变量破坏，不能转发给普通 pager 临时补页。G 阶段叶 **U=1**（QEMU 11 平台事实，与 VS 的 U 位语义不同）。

**ScriptOS 独有点（相对 Linux / 相对影子页表）**：

1. **Workspace-first GPA**：一个 workspace 对内看见连续 GPA 窗口；HPA 帧可散布。grow = 再要帧并接到窗口高地址，不必 HPA 紧邻。这是 MEM-6 Deferred「非相邻 grow」的架构解，不是搬 guest。
2. **三层不合并**：HiveBase 不管「哪个进程该得哪页」；内核不管「哪帧空闲」；MM 不管 PTE 位。Linux 把三件事揉进一个 mm_struct——我们刻意拆开（D13）。
3. **没有 Linux VMA 语义包袱**：目标映射描述是 §2.19 的 `MappingRecord`；MM 可以使用有界 interval index 实现查找，但不引入 Linux `vm_area_struct`/maple-tree 的文件、fork、signal 和兼容策略。现 POC 的进程区块表只是迁移载体。
4. **分层粒度而不是单一默认页**：HiveBase 继续以 2MiB extent 作为 workspace 物理分配、回收和 hotplug 的默认单位；一个 extent 内有 512 个 4KiB GPA 页。VS-stage 从正式进程 VM 起以 4KiB 为标准页，才能精确表达 ELF 段权限、WASM linear memory、stack guard/demand growth、CoW 和文件页。对齐且 512 页的 backing/权限/安全域完全一致时才允许合并为 2MiB VS leaf；任何子页权限、CoW、guard 或撤销差异都必须先拆回 4KiB。
5. **帧池来自发现的 RAM**：DTB `/memory` `reg` 减去保留（固件、HS、QEMU loader 镜像、MMIO）。页表页本身也从帧池出，淘汰写死 8 组 PT 池。
6. **装配镜像先保留**：`-device loader` 写入的 HPA 在发现后记 reserved，PT-1/2 不搬。运行期装载（cache / vfs 物化）走帧池。

**地址角色**（以后不再混用「物理」一词）：

```
QEMU -m N  ──►  Host RAM  ──►  HPA（真实机器页）
guest 以为的物理地址      ──►  GPA（workspace 窗口）
进程指针                  ──►  GVA（统一链接 0x40000000 + W 块 …）
```

**分批（PLAN Task PT；实现不得一次改完）**：

| 批 | 做什么 | 明确不做什么 |
|---|---|---|
| PT-1 | 发现 RAM（DTB `/memory` 或 opaque）；打印基址/长度；与现行 REGION_* 对照 | 不改任何映射 |
| PT-2 | HPA 帧池（2MiB）；现行静态区登记为 reserved；自由帧与 `region_alloc` 空闲同构 | 不改 hgatp 内容；不发帧 |
| PT-3 | 动态 guest 的 G 阶段按帧建映射（GPA 连续、HPA 可散）；grow 先紧邻、否则散帧 + `hfence.gvma` | 不改内核 satp；loader / id 0/1 仍恒等；create 默认 2MiB |
| PT-4 | 页表页从 2MiB 帧切组（64 组）；8 组写死池退役。slab 用 reserved 空隙帧，不抢自由 first-fit | 该 POC 批次当时不改 syscall 0–12；目标迁移仍由 D110 完全取代；不改 W1/C/D 起点 |
| PT-5 | 内核/MM 看见「GPA 区块」（`map_block` a2 / create 镜像源）；恒等窗口数值不变 | 仍是 2MiB POC，不冒充 §2.19 的 4KiB VM/pager；不做换出；不改 MM 池地址 |

PT-1–PT-5 只负责先消除写死 HPA 和恒等 G-stage，不再决定目标进程页粒度。随后 4KiB VM/pager 迁移必须显式淘汰调用方传裸地址的 `map_block/unmap_block` ABI，不能把 2MiB block 包一层新名字后继续使用。

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；把 G-stage fault 当普通进程 page-in；因一个获授权的 4KiB sealed page 就给 workspace 暴露包含其他安全域数据的整块 2MiB leaf；PT-1 就改 `-device loader` 地址。

### 2.11 运行时权威与服务职责

#### 2.11.1 职责边界

| 组件 | 持有的权威 | 明确不持有 |
|---|---|---|
| HiveBase-H | HPA 帧、G 阶段映射、workspace 资源账本、设备/MMIO/DMA ownership、sealed object/map 机制 | 包格式、版本求解、workspace namespace、应用启动策略 |
| SoS 微内核 | 进程/地址空间/IPC/调度/中断机制，可信执行身份绑定 | 包、文件、装配、设备策略 |
| SYSTEM Memory Manager | MemoryObject/MappingRecord、虚拟区间、commitment、VS fault 解析、匿名/文件 VM 页驻留与回收协调 | HPA 选择、G-stage PTE、VS PTE 写入、包/文件持久字节、进程生命周期策略 |
| SYSTEM Package Store | 包 hash/signature 校验、全局不可变对象池与索引、引用/GC、sealed cache | workspace 的版本选择、action alias、应用启动顺序 |
| SYSTEM Terminal Provider | InteractiveSeat、TerminalSession、seat/controller/foreground binding、输入 profile、presentation/scrollback 与输入输出顺序 | workspace 调度权威、focus 最终提交、shell 选择、应用启动、包解析、物理设备/MMIO 所有权 |
| workspace assembler | AssemblyRevision、NamespaceRevision、依赖绑定、环境激活、NORMAL boot/exec 编排、reconciliation | HPA 分配、包对象校验、进程槽回收 |
| IPC 管理服务 | 按 AssemblyRevision 建立/撤销 endpoint、接口 revision 协商、受控解析与可重建注册事实 | provider 选择、每次调用路由、业务 payload 中转、内核 handle 铸造 |
| PM | boot generation 的首个 VU 生命周期根；按不可变 BootServiceSet 维持 root processes；管理普通进程生命周期、结构化死亡事实、进程身份与 CAP 快照 | `/bin` 内容、版本选择、普通 provider restart policy、依赖撤出策略、NORMAL/VERIFY 场景策略 |
| 测试 harness | VERIFY 场景、断言、故障注入与回归驱动 | 生产服务分支与生产策略 |

NORMAL 启动与 exec 的唯一目标路径是：

```text
immutable boot generation
  -> bootstrap creates PM from BootServiceSet
  -> PM starts exact bootstrap root processes
  -> persistent raw store validated
  -> Package Store ready
  -> assembler activates AssemblyRevision
  -> assembler resolves ActionHandle / PackageInstance
  -> PM creates the already-authorized process
```

PM 可以拒绝非法的进程创建参数并报告死亡，也可以按 BootServiceSet 对固定 root role 执行有界重启；它不能自行扫描 FAT、VFS 或静态命令表选择镜像。BootServiceSet 的静态启动依赖不属于 workspace 装配图，不能被普通包或用户修改。assembler 也不能绕过 Package Store 把任意 workspace staging 内容变成可执行映射。

#### 2.11.2 AssemblyRevision 与检视语义

一个生效装配版本至少包含：

```text
AssemblyRevision
├── Actions              alias -> PackageInstance + Entrypoint
├── PackageInstances     PackageRevision + loader + realm policy
├── ContentBindings      consumer + alias -> dependency export
├── ServiceBindings      consumer + InterfaceId -> provider instance
├── StateBindings        package instance -> safe state branch
├── CapabilityPolicy     initial grants + resource constraints
└── InteractiveProfile?  ShellAction + terminal/input/lifetime policy
```

用户检视“当前 workspace 可用二进制”时，检视的是 assembler 对当前装配版本提供的只读视图，而不是遍历磁盘：

- **可直接执行项**：Actions，即 `/bin` 的有效内容；
- **已激活环境**：当前 AssemblyRevision 中的 package instances、content/service/state bindings；
- **保留版本**：workspace 因 rollback、snapshot 或其他 consumer 引用而保留、但未必可直接执行的 PackageRevisions；
- **已下载未激活对象**：只表示 staging/Package Store ready 状态，不自动成为当前环境。

assembler 的 inspect 操作可以向有 `WorkspaceInspect` 权限的管理工具展示 PackageId、revision hash、签名状态、依赖闭包、provider binding、保留原因和脱敏空间统计；它不能暴露全局 Package Store、其他 workspace 的引用或底层 raw store 路径。普通应用只看自身 `/app`、`/deps` 和获授权接口，不能枚举完整 workspace 装配图。

`/bin/<alias>` 是 action endpoint：lookup 返回绑定某个 AssemblyRevision 的 `ActionHandle`，exec 时 assembler 为目标进程构造其自身 namespace。它既不是二进制文件，也不是调用者 namespace 中指向 `/app` 的 symlink。新的 lookup 读取当前激活版本；已经签发的 handle 与已运行进程继续固定旧版本，避免检查/使用竞态和隐式热替换。

### 2.12 包对象、Package Store 与不可变代际

#### 2.12.1 包不是封闭的应用类型

`PackageId` 表示逻辑包身份，`PackageRevision` 表示经内容 hash 固定的不可变版本；`PackageInstanceId` 由 PackageRevision、DependencyBindings 和 realm policy 确定。包不使用“命令/图形应用/服务/资源包”互斥枚举，而由下列可组合内容特征描述：

| 特征 | 含义 |
|---|---|
| Entrypoint | 可由 action、服务启动或显式调用的入口 |
| ExecutableObject | ELF、WASM、脚本或其他 loader 支持的执行对象 |
| RuntimeCode | 动态库、模块、进程内插件 |
| Resource | UI、字体、模型、模板、本地化等不可变数据 |
| Metadata | 图标、许可证和展示信息；不是授权权威 |
| Export | 允许 consumer 从 `/deps` 看到的内容子集 |
| ProvidedInterface | 通过 InterfaceId 暴露的进程外服务 |

独立系统命令只是“有 Entrypoint/ExecutableObject、没有自带资源树”的包形态；完整应用可以同时拥有入口、代码、资源、exports 和 provided interfaces。包形态不隐含信任等级或 SYSTEM 权限。manifest 可以保留任意生态内部布局，但必须为对象声明 hash、内容分类、loader/ABI、execute 权和 export contract；系统不得靠文件扩展名或固定路径猜测对象语义。

#### 2.12.2 下载、提升、装配与多版本

包安装使用以下边界：

1. 普通 workspace 包管理器按该 workspace 的代理、网络和用户交互下载到 workspace staging；进度和临时空间计入该 workspace。
2. 包管理器把候选对象句柄、来源和期望 hash 交给 SYSTEM Package Store。
3. Package Store 独立读取、校验 hash/signature、解析内容分类并提升为 persistent raw store 中的不可变 PackageRevision；失败对象不能进入可执行池。
4. Package Store 返回 ready reference；assembler 与 workspace 持有者按策略生成新的 AssemblyRevision。
5. 新装配版本原子激活；成功后 staging 可回收。已有进程和 rollback references 继续固定旧对象。

依赖的选择在装配版本生成时完成，运行期只映射已锁定结果；禁止在首次打开 `/deps` 文件或首次调用接口时静默重新做版本求解。optional dependency 的变化也必须生成新 AssemblyRevision。同一 workspace 内多个版本可以并存，各 consumer 的 exact binding 决定使用哪个版本。

#### 2.12.3 Package Store 的信任边界

Package Store 是 dedicated SYSTEM control workspace 中的高信任 VU 服务。普通用户和普通 workspace 不能登录、替换、调试、挂载、遍历或观察其全局池；只通过受限的 stage/promote/reference/inspect-summary 协议交互。它不进入微内核，也不进入 HiveBase-H：

- HiveBase-H 只提供存储账本、配额、物理帧、sealed object handle 和 RO/RX 映射机制；
- SoS 微内核不理解包格式、版本或签名策略；
- Package Store 负责全局 pool/index/refs/GC 和 cache；
- assembler 负责某个 workspace 选择什么以及如何装配。

固定地址、固定大小、QEMU loader 预装的 package cache 只允许作为 POC 过渡。目标 cache 是动态 sealed cache：Package Store 获得已分配帧并写入，校验后 seal/revoke write，得到 `SealedObjectHandle`；assembler 只能请求把该 handle 以 RO/RX 映射给获授权 PackageInstance。cache 可驱逐，persistent raw store 始终是权威来源。

#### 2.12.4 不可变系统代际

不可变更新分为两层：

- **machine generation**：firmware、HiveBase-H/M 和最小机器 bootstrap；只在 boot/single-user/recovery 中切换；
- **workspace boot generation**：SoS kernel、BootServiceSet、PM、最小 block/store client、bootstrap assembler，以及 SYSTEM control workspace 中的 bootstrap Package Store，签名且不可变；更新产生新 generation，经重启切换，旧 generation 保留用于 rollback。

运行期只允许用户态 package/assembly 重装配，不替换正在运行的 SoS kernel。bootstrap Package Store 可以在验证 persistent store 后把服务移交给受信任的较新 runtime Package Store，但移交双方、对象版本和恢复入口都属于 boot generation 契约。persistent store 不可用或校验失败时，系统进入显式 recovery workspace，不能静默退回 RAM store 并伪装成正常启动。

### 2.13 启动文件系统、运行时 namespace 与容量

#### 2.13.1 启动交接

启动文件系统采用分阶段交接：

1. 只读 bootfs/initramfs 只包含启动 SoS kernel、BootServiceSet、PM、block driver、persistent store client、bootstrap Package Store 和 bootstrap assembler 所需的最小对象；
2. boot handoff 验证 generation/BootServiceSet 并创建 PM，PM 只按 RootProcessSpec 启动 bootstrap root processes；
3. block 服务建立唯一受控的数据面，挂载并验证 persistent raw store；
4. SYSTEM Package Store 恢复对象索引、引用账本与 sealed cache并发布 ready epoch；
5. bootstrap assembler 读取目标 workspace 的 AssemblyHead/AssemblyRevision，构造最终 NamespaceRevision；
6. 对最终 root 执行原子 pivot；bootfs 从普通 namespace 隐藏并在不再被 bootstrap 引用时回收，`/tmp` 重新建立而不是继承 bootfs 内容。

不得把 bootfs、FAT `/disk` 或临时 RAM store 当作 NORMAL 环境的持久根。恢复环境必须明确展示失败原因，并且不能把不完整环境发布成当前 AssemblyRevision。

#### 2.13.2 原生 namespace

原生 PackageInstance 的 root 是 assembler 构造的只读虚拟 mount namespace，不是 persistent raw store 的 lorefs 根：

```text
/
├── bin/       当前 workspace AssemblyRevision 的 action view
├── app/       当前 PackageInstance 的 sealed 自身内容
├── deps/      当前 consumer 的 exact direct content exports
├── data/      获 DataGrant 授权的用户/workspace 数据视图
├── safe/      package-private、版本化持久状态
├── tmp/       当前 package activation 的 tmpfs
└── mnt/       外部卷与跨 workspace share 的显式绑定
```

映射原则：

- `/app` 和 `/deps` 是由 assembler 控制、对用户和应用不可写也不可伪造的运行时投影；映射真实 sealed object pages，而不是复制文件。
- `/app` 是“当前包实例的 self root”，不是已安装应用列表。shell 的 `/app` 是 shell，自 shell exec 出的新程序拥有自己的 `/app`。
- `/deps/<alias>` 只暴露 consumer 直接声明且 provider 显式 export 的内容；传递依赖属于其直接 consumer 的私有实现。service dependency 走 InterfaceId，不进入文件树。
- `/deps` 的 read 不自动授予 execute/load。被允许载入进程内的 RuntimeCode 成为宿主信任闭包；需要隔离的插件必须是 provider process。
- `/app`、`/deps` 可以投影 PackageRevision 中的 immutable symlink，但 link 只在当前 PackageInstance 的 exact namespace 中按 D108 解析，不能补出未声明依赖或另一个版本。
- `/bin` 只发布 action，不提供二进制字节来源，也不接受 symlink entry。用户检视环境通过 assembler inspect，而不是从 `/app`/`/deps` 反推全局安装状态。
- `/mnt/<binding>` 只来自明确的 volume/share capability；不存在所有进程默认可见的 `/disk`。

原生 root 不提供 `/usr`、`/lib`、`/etc`、`/var`、`/home`、`/dev`、`/proc`、`/sys`、`/boot` 或 `/packages` 作为权威接口。设备、进程、网络、workspace、包和内存使用 typed service/cap handles；只读诊断投影按需提供。Linux/POSIX 兼容环境可由 libOS 在其 sandbox 内合成 FHS、`/dev`、`/proc` 和 overlay，但不能改变原生安全模型。

交互终端同样不通过原生 `/dev/tty` 表达。进程从 `InitialHandleTable` 获得 exact `ByteSourceHandle`、`ByteSinkHandle`、`TerminalControl` 或 `TerminalEvents`；兼容层可以在自身 namespace 中合成 `/dev/tty`，但路径不能扩展 controller、workspace focus 或 physical seat 权限。

#### 2.13.3 data、safe、tmp 与 mnt

`/data` 表达对象所有者，而不是 Unix home：

```text
/data/<username>/     稳定 UserId 所有的数据，经授权后的稀疏视图
/data/@workspace/     WorkspaceId 自身所有的共同数据
```

username 是 workspace 内唯一、可变的显示名；安全判断、快照、审计和计费绑定稳定 UserId。`@` 前缀保留给系统命名。用户改名只生成新 NamespaceRevision，不改变对象身份和已签发 handle。未授权用户目录或子树在 lookup/枚举阶段不可见；由某用户启动也不等于应用自动获得该用户完整目录。workspace 成员治理资格对等不等于可以读取彼此数据，跨用户读取仍需所有者 grant。

`/safe` 的隐私所有者是 package：

- 默认 `/safe/user` 绑定 `(WorkspaceId, UserId, PackageId, SafeBranch)`；
- 明确声明并获授权的 `/safe/workspace` 绑定 `(WorkspaceId, PackageId, SafeBranch)`；
- 普通 shell、其他包和文件管理器不能浏览或修改内容，但用户可查看占用、备份、清除和决定卸载后的保留策略；
- 新 PackageRevision 从旧 safe revision 建 CoW 分支，迁移成功后与新 AssemblyRevision 原子提交；rollback 同时恢复旧 assembly 和 safe head；
- 同一 safe branch 只有一个 write lease。并行不兼容版本绑定不同分支，不提供通用 state merge。

`/tmp` 属于 PackageInstance activation，退出、withdraw、rollback 或重新激活时清空，永不进入 snapshot/sync。`/mnt` 保留源对象的 owner 与计费归属；grant 只赋予访问，不把外部或其他用户数据变成当前应用所有。

应用生成但希望用户感知、管理和在卸载后保留的图片、视频、项目或文档必须进入用户授权的数据对象，不能依赖 `/safe` 取得用户数据所有权。系统无法仅靠后缀判断语义，但权限 UI、配额、备份和发布策略应把“用户数据”与“应用内部状态”明确分开。

#### 2.13.4 空间可见性与配额

workspace 存储默认 thin-provisioned，不为每个 workspace 创建磁盘分区或固定文件系统容量。HiveBase 维护逻辑 quota/reservation 和实际 block/object allocation；grow/shrink 改变账本额度，不执行传统 filesystem resize。

在未额外限制硬件信息时，workspace 可以感知脱敏后的整盘总量，但只能看到：

- `system`：HiveBase、boot generations、Package Store、全局不可变对象池、metadata/恢复预留等系统占用的聚合值；
- `others`：其他 workspace 的聚合占用，不展示名称、数量、用户或对象细节；
- `own`：当前 workspace 的 data/safe/staging/snapshot 等详细逻辑量与实际分配量，并可继续按 UserId、`@workspace` 和 PackageId 展开。

`statfs` 返回当前 grant、workspace quota、系统 reserve、已承诺 reservation 和物理余量共同约束下的“实际可再分配量”，不能直接把裸盘 free blocks 报给应用。不可变包对象物理上计入 system pool，同时向 workspace 展示其 reference/logical size；共享或 grant 不转移对象计费所有权。可选 user/package 子预算从 workspace quota 派生，仍不形成分区。

#### 2.13.5 Symlink 与 capability-scoped 路径解析（D108）

ScriptOS Native v1 正式支持 symbolic link。用户会在项目目录、配置、资源布局和工具链中使用 symlink，不能为了规避路径安全问题就删掉这个语义；但是 symlink 必须只是名称重定向，绝不能变成一种隐藏 capability。

正式定义是：

```text
SymlinkEntry {
  TargetText,          # 相对或绝对 UTF-8 路径文本
  LinkGeneration,
  OwnerAndCharge,
  Metadata
}
```

`TargetText` 不是 `FileObjectId`、handle、ActionHandle、EndpointHandle 或 sealed-object reference。创建 symlink 只创建一个目录项，不证明目标存在，也不授予目标权限，不 pin 目标 revision，更不能把一个不可见对象“借链接暴露”给调用者。目标 rename/unlink、DataGrant 变化或 namespace 重装配以后，link 可以自然成为 dangling link。

##### ResolutionRoot：解析权来自哪个视图

每次路径解析都必须从显式 handle 取得不可扩大的 `ResolutionRoot`，不能临时改用调用进程拥有的更宽 ambient namespace：

```text
ResolutionContext
├── exact NamespaceRevision / synthetic grant view
├── CurrentDirectory
├── ResolutionRoot
├── caller identity + handle rights
└── relevant namespace / grant / directory epochs
```

- 从进程 `NamespaceHandle` 或正常 `WorkingDirectory` 派生的 `DirectoryHandle`，ResolutionRoot 是该进程固定 NamespaceRevision 的 `/`，因此绝对 symlink 可以访问该进程本来就可见的 `/app`、`/deps`、`/data` 等投影。
- 文件选择器、DataGrant 或跨进程委托直接签发的窄 `DirectoryHandle` 使用一个 synthetic single-binding view：授权子树就是它的 `/`。其中的绝对 symlink 也只能从这个合成根解析，不能跳回接收者完整 namespace。
- `Delegate` 只能保留或收窄 ResolutionRoot，不能因为接收者持有更宽 NamespaceHandle 就自动扩大。使用哪个 handle 发起解析，就使用哪个 handle 的 root；两种 authority 不能隐式合并。
- `..` 在可见 namespace 图中正常向上；到达 ResolutionRoot 后，root 的 parent 仍是 root。跨 mount root 返回 namespace 中可见的父节点，绝不进入 backing object 未授权的真实父目录。
- VFS operation 不能只有裸 `PathText`；请求必须同时携带发起解析的 namespace/directory handle 和解析意图。受托服务不得把调用者给出的相对或绝对路径放进服务自身的 working directory、完整 namespace 或 host/backing filesystem 中解析，否则就是 confused-deputy 越权。

也就是说，把 `/data/alice/project` 的窄 DirectoryHandle 交给应用以后，即使项目中存在 `escape -> /data/alice/private`、`escape -> ../../../private`，它们也只能在 synthetic root 内求值，不会借应用可能拥有的其他 handle 越权。

##### 相对、绝对和跨投影解析

相对 symlink 从 link 所在目录开始；绝对 symlink 从当前 ResolutionRoot 开始。路径中的每一个普通分量、`..`、mount crossing 和 symlink expansion 都由 workspace Namespace/VFS provider 在同一个解析 operation 中处理，并在每一步检查：

1. 当前 DirectoryHandle/NamespaceHandle generation 仍有效；
2. exact NamespaceRevision、binding 和 grant epoch 没有失效；
3. 当前 caller 对下一分量有 lookup/traverse 权；
4. 目标节点在当前 view 中可见；
5. backend 没有跨越其声明的 security/ownership boundary。

未授权目标与不存在目标对普通调用者统一表现为 `NotVisible`。如果 link entry 本身可见，持有 `ReadLink` right 的主体可以读取它存储的 TargetText；这只暴露 link owner 已经写入的字符串，不证明字符串指向的目标存在。follow 仍要重新做目标权限检查。

symlink 可以跨 `/app`、`/deps`、`/data`、`/safe`、`/tmp` 或 `/mnt` 投影，但只能跨到当前 ResolutionRoot 已经包含且调用者可见的 binding。一个包在 `/app` 中写 `../deps/render/lib` 不会自动创建依赖；只有 assembler 已经给该 PackageInstance 装配了 exact `/deps/render` export 时才可解析。link 不能让 runtime 搜索未声明 package、其他版本或传递依赖。

##### 对外操作与 final-component 规则

不为 symlink 增加公共 `SymlinkHandle`。它是目录中的一种 entry，使用父 `DirectoryHandle` 和显式 follow mode 操作：

```text
CreateSymlink(parent, name, target_text)
ReadLink(directory, path)
Metadata(path, FollowFinal | NoFollowFinal)
Open(path, FollowFinal | NoFollowFinal)
Unlink(parent, name)                 # 不跟随 final symlink
Rename(parent, old, dst, new)        # 移动 link entry 本身
```

- 普通 `Open` 默认 `FollowFinal`；`lstat` 等价于 `Metadata(NoFollowFinal)`。
- `ReadLink` 读取 final symlink 自身，不 follow；对非 symlink 返回 `WrongObjectKind`。
- follow 一个可见 link 不要求 `ReadLink` right；`ReadLink` 只控制是否能直接取得 `TargetText`，follow 是否成功仍完全取决于后续逐分量 traverse/lookup 权限。
- `Unlink`、`Rename`、替换 entry 和读取 link metadata 不 follow final component；中间分量中的 symlink 正常展开。
- `CreateSymlink` 需要父目录的 create-entry/create-symlink right，但不要求调用者拥有目标权限，也不要求目标已经存在。名称已经被任意 entry 占用时返回 `AlreadyExists`。
- `OpenOrCreate(FollowFinal)` 遇到 dangling final symlink 时，可以沿 target 定位最终父目录并创建目标，但必须在同一个 operation 中校验目标父目录的 create right、ResolutionRoot 和全部 epochs；它不能退化为“先 readlink、再拿字符串另发 create”。若调用方要创建/替换 symlink entry 本身，必须显式使用 `CreateSymlink`/entry mutation，而不是依赖含糊 open flags。
- 一个已经成功的 open 返回绑定 exact object/generation/rights 的 handle；之后的 I/O 不再反复按原路径解析。攻击者在 open 后替换 symlink，只影响下一次 lookup，不会把现有 handle 偷换到新目标。

这些 operation 由 Namespace/VFS provider 实现，微内核只校验 typed handle、CallerContext、transfer 和生命周期。backend `Inode`/path hash 仍是 provider 内部机制，不能暴露为调用者可拼接的 capability。

##### 一致性、TOCTOU 与并发 mutation

“每个分量都检查权限”仍不够。如果 provider 先逐段查路径、最后再按缓存的 inode/path 签发 handle，另一个线程可以在中间 rename 或替换 symlink。正式 open/metadata 必须具有一个线性化结果：要么返回依据一组一致目录 revisions 解析出的 exact handle/metadata，要么明确失败。

允许的实现方式是：

- 不可变 `/app`、`/deps` 直接固定 PackageRevision/NamespaceRevision；
- lore-backed tree 在一次 resolution 中固定一个 tree/branch head revision；
- ramfs 等 mutable backend 为每个相关 directory 使用 mutation sequence/lock，发布结果前重新验证；
- 外部 filesystem adapter 必须提供等价的 resolve/open 原子边界或由 provider 持有有界锁；无法证明时返回 `NamespaceChanged/BackendRace`，不能继续使用旧 path tuple。

发生并发 mutation 时，provider 可以在调用 budget 内有界重启；超过 attempt/deadline 返回 `NamespaceChanged`。DataGrant revoke 与 handle publish 同样在线性化门竞争：revoke 先提交时本次 follow 不能发布新 target handle，open 先提交时返回的 handle 进入独立 DataGrant handle-revocation 契约，symlink 本身不提供 grandfathering 或额外 pin。已有 handle 在后续 grant revoke 时的完整处理仍由待确认的通用 DataGrant contract 决定，D108 不偷渡该项决策。

##### 循环、长度和资源耗尽

symlink expansion 必须有公开、可测试的上限：最大 follow 次数、累计展开字节、路径分量数、单 target 长度和一次 operation 的 directory reads 都受 ABI ceiling 与 caller budget 约束。具体数值在 §5 的 VFS ABI 规格中确定，语义固定为：

- 自环、互环、超过 follow ceiling 都返回 `LinkLoop`；
- assembler 构造 NamespaceRevision 时必须拒绝静态 mount/binding cycle；backend 若仍返回循环目录图，也受同一 operation budget 约束，不能靠“它不是 symlink”绕过有界解析；
- 超过文本/分量 ceiling 返回 `NameTooLong/PathTooLong`；
- 解析占用的 CPU、buffer、backend read 和重试计入初始调用者，不从 SYSTEM recovery reserve 无限补充；
- 错误不得暴露循环中不可见节点的身份；重复攻击可以按 metadata 聚合审计，但默认不记录完整用户路径或 target text。

TargetText 必须是长度编码的合法 UTF-8 路径文本，拒绝 NUL 和非法编码；它不执行环境变量、`~` 展开、shell substitution、URI、`proc/self/fd`、object-id escape 或“magic link”。这些属于调用者 shell/libOS 的字符串预处理，不进入 VFS resolver。

##### 各目录和执行边界

| 位置 | Native v1 symlink 规则 |
|---|---|
| `/data` | 有对应目录 mutation rights 时可创建；target follow 仍按 DataGrant/ResolutionRoot |
| `/safe` | package 只能在自己的 safe binding 内创建 entry；link 指向外部不产生新权限 |
| `/tmp` | activation 内可创建；activation withdraw 后与其他 tmp entry 一起失效 |
| `/mnt` | 由外部 backend 声明是否支持；不支持时返回 `NotSupported`，不得用 sidecar 伪造语义 |
| `/app`、`/deps` | 可以包含 PackageRevision 中经语法/边界校验的 immutable symlink；运行时不可改，dangling link 合法 |
| `/bin` | 不使用 symlink；每个名字仍是 assembler `ActionView` entry，命令别名也由装配图表达 |

Package Store 在 promote 时只验证 link entry 类型、TargetText 编码/上限和对象边界，不因 target 字符串自行添加 package dependency。assembler 可以在激活时报告当前装配下的 broken link，但不能因为一个 symlink 临时改选版本或 provider。

symlink 不授予 execute/load。即使 `/data/tool -> /app/bin/tool` 能被普通 file open 解析，执行仍必须经过 `/bin` ActionHandle、exact PackageInstance 和 NativeLoadPlan/WASM entry contract；`mmap(PROT_EXEC)` 也继续服从 D92/W^X/sealed executable grant。普通 link 不能伪造 `/bin` action、PackageRevision 或 loader input。

link entry 的存储、metadata 和 snapshot 计入 link owner；访问目标的 I/O/commit 仍按目标 owner、caller 和 provider 契约计费。snapshot/rollback 只恢复 TargetText 与 entry metadata，不保存“当时解析到了谁”；恢复后重新 follow 可能成功、dangling 或 NotVisible，这是名称引用本来的语义。

##### 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| 窄 DataGrant 中 `x -> /private` | 从 synthetic ResolutionRoot 解析，不能借调用者完整 namespace 越权 |
| DirectoryHandle 委托给拥有更多 grants 的进程 | root 不扩大；同一 handle 的解析结果不因接收者 ambient authority 变宽 |
| symlink 指向不可见或已撤销目标 | follow 返回 NotVisible/Revoked；readlink 至多返回 link owner 写入的 TargetText |
| target 不存在 | link 可以存在；普通 follow 返回 `NotVisible`，显式 OpenOrCreate 只有具备目标父目录 create right 才能创建；特权 assembler 诊断可以报告 broken link，但不能把该差异变成普通调用者的存在性 oracle |
| 解析中 link 被 rename/replaced | directory revision/sequence 校验失败并有界重试；不能把检查旧 link、打开新 target 混成成功 |
| `a -> b`、`b -> a` 或超长 expansion | 在 ceiling 内终止为 LinkLoop/PathTooLong，资源计入 caller |
| package link 指向未声明 `/deps/x` | 当前 NamespaceRevision 没有 binding，NotVisible；assembler 不补依赖、不运行时求解 |
| user link 指向 `/bin/foo` 并请求执行 | file resolver不能产生 ActionHandle；执行请求仍由 assembler action lookup决定 |
| workspace rollback/restart 后重放旧解析结果 | NamespaceRevision/directory/handle generation不匹配，旧 result不能命中新 generation |
| 外部 backend 不支持 symlink | 明确 NotSupported；不能静默复制目标内容或创建含义不同的普通文件 |

Native v1 仍不支持 hardlink 和普通应用动态 mount。hardlink 涉及同一对象的多 NameBinding、owner/charge、unlink 后存活、safe/data 边界和 snapshot identity，需要独立决策；动态 mount 涉及运行中 NamespaceRevision 更新、现有 DirectoryHandle 视图和撤销事务，也不能借 symlink 一并引入。symlink 解决的是用户需要的名称重定向，不改变这两个边界。

当前 `docs/FS-ARCH.md` 尚未定义 symlink，并保留了路径 IPC、“权限层未齐时默认可见”和固定 `/disk` mount；这些均属于 POC/旧专题事实，其中与 D69/D70/D76/D80/D108 冲突的部分不再约束目标实现。权威 PLAN 已在 2026-08-20 重写；FS 专题文档仍留到 VFS-1/FINAL-2 按本手册原子重构，不能在此之前反向覆盖本节。

### 2.14 资源接口原则

VFS 只对持久字节、命名空间和经授权的文件视图具有权威性。拒绝把所有资源统一伪装成文件：

- 设备、MMIO、DMA、块数据面使用 DeviceHandle/映射 grant；
- 进程、workspace、package、网络和内存使用 typed services、cap handles 与 actions；
- 标准流、terminal session、shell control 和 workspace focus 使用 typed stream/session/control handles；`/dev/tty`、裸 UART 与临时文件不能成为原生控制接口；
- `/proc`、`/dev`、`/sys` 风格只读视图只是管理工具或 libOS 的可选投影，不能成为权限授予或对象所有权的权威；
- 文件路径及 symlink `TargetText` 不能替代 InterfaceId、OperationId、ActionHandle、SealedObjectHandle、DataGrant 或任何 typed capability。

共享磁盘/网络设备由 SYSTEM driver 服务多个 workspace。只有设备可以安全独占时，driver 才能运行在目标 workspace；没有 IOMMU 时，不可信 workspace 不能直接拥有 DMA。InterfaceId 分稳定/实验等级并带版本化契约，禁止全局 MMIO 扫描发现设备或让应用自行解释硬件寄存器。

### 2.15 控制面监督与崩溃恢复

#### 2.15.1 监督根：PM 执行 BootServiceSet

ScriptOS 不另设通用 supervisor 进程。每个 workspace boot generation 的 PM 是该 generation 的首个 VU 进程和生命周期根；SYSTEM Package Store workspace 也使用同一机制。PM 的 root supervision 权威完全来自 immutable `BootServiceSet`，不是 PM 内置的包名、路径或环境策略。

`BootServiceSet` 是 boot generation 签名内容的一部分，至少包含：

```text
BootServiceSet
  GenerationId
  RootProcessSpec[]

RootProcessSpec
  RootRoleId
  RootImagePlan: BootObjectRef + digest + wired layout
  ExecutionIdentity
  InitialHandleTableDigest
  StartAfter: RootRoleId[]
  HealthContract
  RestartPolicy
  ExhaustionAction
```

字段语义：

- `RootRoleId` 是 generation 内稳定角色，不是 `/bin` alias、PackageId 或 IPC 名；
- `RootImagePlan` 的 BootObjectRef 是 bundle 内部 offset/range，不是尚未存在的运行期 handle；它必须指向 persistent raw store 受保护 boot slot 中被 boot generation 验证的 exact sealed bytes 与 wired 初始布局。QEMU 只挂载磁盘和承载 firmware，不提供 root executable source，PM 也不能换成“同名最新版”；
- `ExecutionIdentity` 和 `InitialHandleTableDigest` 是 boot handoff 已经 seal 的
  StartCommit 输入；PM 只能把 exact generation 的 root permit 交给内核消费，不能
  填写、替换或扩张任一身份/授权字段；
- `StartAfter` 只表达固定 bootstrap 顺序，不承担普通 package dependency resolution；
- `HealthContract` 定义启动完成、存活心跳和结构化退出条件；
- `RestartPolicy` 必须有预算、时间窗和 backoff；
- `ExhaustionAction` 只能把 generation 标成 unhealthy 并上报，不允许 PM 改装环境自救。

root bundle 的读取不能依赖尚未启动的 block/store root。HiveBase boot 层持有一个仅在
machine boot handoff 前有效的 boot-only block reader：它只能读取 boot descriptor
固定的受保护 LBA/range、只能写入 boot-reserved memory、不能访问普通 workspace
数据或作为通用 VFS/Package Store。HiveBase 校验外层长度/边界并把完整 bundle 与
device/boot generation facts 交给 SoS verifier；SoS 再校验 descriptor、object digest、
布局和 grants。PM/正式 block driver Ready 后，该 boot reader 关闭并撤销临时映射，
运行期所有块 I/O 只走 DEV-1 受控数据面。QEMU 仅提供 virtio 设备和 raw disk bytes，
不解析或选择 bundle 内容。

bootstrap 只允许首先从 BootServiceSet 提交 PM。boot verifier 可以为清单中的其他 root 机械建立 pager-exempt 的 Wired AddressSpace、受保护 stack 和已经完整 staging 的线性 `StartPermit`，但不能使它们 Ready；这些 permit 作为 PM 的 exact initial handles 交付。PM 只能按 `StartAfter` DAG 消费这些 permit，不能重排违反依赖的启动、替换 image/identity/grants，或把 root authority 转授给普通进程。普通 process create 仍必须由 assembler 的 workspace-scoped `LaunchAuthority` 发起。

这里存在两条启动来源，但只有一套 StartCommit 语义：普通进程的
`ExecutionContext + InitialHandleTable` 只能由 assembler 根据 committed
AssemblyRevision/LaunchOperation seal；bootstrap root 只能由 immutable
BootServiceSet 的 boot handoff seal。PM 负责生命周期槽、死亡事实和 snapshot
协调，也可以作为 permit 的提交者，但它拿到的是不可改写的 one-shot permit。PM
不能从 PID、root role、镜像路径、环境变量或自己的数据库补齐 ExecutionContext，
也不能把普通 assembler permit 改造成 generation-root permit。

root 集合不是内核硬编码的“五进程表”。一个可交互 machine generation 通常至少列出 SYSTEM MM、bootstrap assembler、最小 block/store、Package Store，以及 SYSTEM Terminal Provider；headless generation 可以不列 terminal。Entropy Service 可以作为显式 root 以 `Unseeded` 启动，不能反向要求 PM/handle/StartCommit 先取得 secure random。Workspace Environment Service 不必进入最小 root 集：assembler 可以用声明 `NoEnvironment` 的普通 EntryContract 启动它，待它恢复 EnvRevision 后再激活需要 env 的 shell/应用。MM 的 pager-critical 工作集和替换实例预算由 BootServiceSet 固定，不能等 MM 已经 fault/死亡后再向它自己申请。普通 shell、应用、可选 provider、用户安装的 driver 和 workspace daemon 禁止进入 BootServiceSet。

M1 只实现单 BootGeneration。PM 启动任一 root 失败或 root 死亡时，内核发布可信死亡事实，PM 将 generation 升级为 unhealthy 并进入受控关机/重启；不得由内核根据角色名自行重启，也不允许 PM 临时换 image 自救。预算化原地 restart、BootRoleLease handoff 和多 generation 切换只有在 pager-critical closure、持久恢复与替换状态都能证明后才启用。BootServiceSet 可以保留这些策略字段作为后续 schema，但 M1 不宣称已经执行它们。

#### 2.15.2 bootstrap/runtime role handoff

bootstrap assembler 与 bootstrap Package Store 可以向已验证的 runtime 实现 handoff，但不得形成两个并行权威。允许 handoff 的 RootProcessSpec 必须声明对应的 typed handoff interface；handoff 使用 generation-scoped `BootRoleLease`：

- 每个 RootRoleId 同时至多有一个 active lease holder；
- bootstrap 实现初始持有 lease；
- candidate 必须先通过 Package Store/boot policy 验证并完成状态恢复检查；
- role state、candidate sealed handle 与 handoff epoch 先写入持久 handoff record，再原子转移 lease；
- bootstrap process 可以进入不持权的 passive recovery 状态，但仍由 PM 维持；
- runtime holder 死亡会撤销 lease并唤醒 bootstrap holder；bootstrap 根据持久 record 决定重试 candidate 或恢复自身实现；
- bootstrap 自身死亡由 PM 从 BootServiceSet exact image 重启；新实例读取 handoff record，不能盲目夺回仍有效的 lease；
- handoff 失败保持旧 holder，不允许“新旧都可写”或无 holder 却发布 ready。

未声明 handoff interface 的 root role 只能随新的 boot generation 更新。PM 只执行 lease/liveness 机制，不选择 runtime candidate 或解释包版本。

#### 2.15.3 普通进程与 root process 的恢复权分离

普通进程或 provider 的 restart/withdraw policy 属于 AssemblyRevision，由 assembler 执行；PM 只报告 death fact 并执行 assembler 发出的合法生命周期请求。root process 的 restart policy 属于 BootServiceSet，由 PM 机械执行。禁止把任一侧的策略复制到另一侧：

- assembler 不能替换 PM 或绕过 BootServiceSet 创建 generation root；
- PM 不能因为某个普通 provider “看起来重要”就自行重启；
- 内核只报告退出、fault 和地址空间事实，不决定 restart；
- HiveBase 只处理 workspace/generation unhealthy，不理解 package/provider 依赖。

RestartPolicy 至少包含 `max_attempts`、`window`、`backoff_floor`、`backoff_ceiling` 和结构化 exhaustion action。每次失败记录 RootRoleId/PackageInstanceId、cause、attempt、first/last failure time 与调用链初始主体。禁止零 backoff 无限重启；预算耗尽必须使故障向上升级，而不是清零计数继续循环。

#### 2.15.4 故障域与对外语义

| 故障对象 | 允许继续的状态 | 暂停/失败的操作 | 恢复与升级 |
|---|---|---|---|
| 普通应用 | 其他 package instances 继续 | 指向死亡进程的调用返回 `ProviderDead` | PM 发布 death fact；assembler 按 AssemblyRevision withdraw/restart |
| 普通 provider | 已固定但未依赖该 provider 的进程继续 | 新调用和受影响依赖返回 `ProviderDead`/`DependencyUnavailable` | assembler 有界重启或撤出受影响子图 |
| SYSTEM MM | 已 resident 且 PTE 有效的线程可以继续；旧 FaultPermit 默认失效 | 新 mapping/commitment/permission change/page-in 暂停，pending fault 保持 FaultBlocked | PM 用 wired replacement budget 重启 exact root；按 §2.19.10 对账并推进 PagerEpoch，失败则 workspace generation unhealthy |
| runtime assembler | 已运行进程、已有 `/app`/`/deps` 和 sealed mappings 继续 | 新 `/bin` lookup、exec、装配、provider reconciliation 返回 `ControlPlaneUnavailable` | bootstrap assembler 经 BootRoleLease 恢复；失败预算耗尽上报 unhealthy |
| bootstrap assembler | 当前 runtime holder 若健康可继续；既有进程继续 | recovery/handoff 能力退化 | PM 从 BootServiceSet exact image 重启 |
| Package Store | 已 pinned/sealed 对象和有效 handles 继续 | install、upgrade、GC、cache miss、新 reference/signature 校验返回 `PackageStoreUnavailable` | SYSTEM workspace PM 重启 bootstrap Package Store并重建索引 |
| SYSTEM Entropy Service | IPC、进程、内存、VFS、签名校验等确定性本地机制继续 | 旧 endpoint generation 失效；新 secure RandomFill、密钥/token 生成和需要新 nonce state 的操作返回 `EntropyUnavailable` | PM 从 BootServiceSet exact image 有界重启；replacement 必须 fresh seed，否则公开保持 DegradedNoEntropy，禁止恢复旧 DRBG state |
| block/store root service | 纯计算与已驻留只读页可继续 | 新持久读写、commit、snapshot 返回 `PersistentStoreUnavailable` | PM 有界重启；禁止静默 RAM fallback |
| SYSTEM Terminal Provider | 非交互计算、文件和匿名 pipe 继续；workspace/scheduler focus fact 仍由 HiveBase 保持 | 新 seat attach、输入、presentation 与 controller 操作 fail closed；旧 terminal endpoints 返回 `ProviderDead`/`SessionLost` | PM 按 exact root role 有界重启；assembler 重建受影响 TerminalSession/shell。初期不承诺跨 provider crash 无损恢复交互会话 |
| PM | 不允许旧进程带着不可验证 CAP snapshot 继续 | 整个 workspace generation 失效 | 内核/HiveBase 触发 workspace restart，不做 PM live reconstruction |
| SoS kernel | 无可信 guest 运行态 | 全部 guest 操作停止 | HiveBase 重启相同 workspace generation |
| SYSTEM control workspace | 普通 workspace 已固定运行态继续 | 全机 package mutation/cache miss 暂停 | HiveBase 仅重启 SYSTEM control workspace |
| HiveBase-H | 无可信 workspace 调度/资源账本 | 全机停止 | machine reboot；按 machine generation 失败预算 rollback/recovery |

失败必须 fail closed。`ControlPlaneUnavailable`、`PackageStoreUnavailable`、`PersistentStoreUnavailable`、`ProviderDead`、`DependencyUnavailable` 和 `GenerationUnhealthy` 是不同结构化错误，不能统一吞成 NotFound、空结果或自动 RAM 降级。

#### 2.15.5 assembler 恢复所需运行事实

assembler 不能把当前环境权威仅保存在 RAM。它的可恢复状态分为：

- persistent `AssemblyHead`：当前已提交 AssemblyRevision 的唯一指针；
- persistent assembly operation journal：未完成事务和 effects；
- PM `ProcessSnapshot`：当前 ProcessId、ExecutionContext、PackageInstanceId、NamespaceRevision、initial grant digest、当前 HandleTable/lifecycle attachment epoch 与 lifecycle state；这里的 snapshot 是恢复/审计事实，不是服务访问时的授权替身；
- PM bounded `DeathJournal`：assembler 不可用期间发生但尚未确认消费的结构化 death facts；
- provider registry snapshot：由进程存活和 AssemblyRevision 可重建，不能成为独立权威。

PM 在 assembler 不可用时不执行依赖策略，只保留运行事实。DeathJournal 每条记录有单调序号；assembler 恢复时先读取 ProcessSnapshot，再从最后确认序号重放 death facts，然后 reconcile 到 AssemblyHead。只有 assembler 持久确认消费后，PM 才能回收对应记录。DeathJournal 达到容量上限时，PM 必须把 generation 标成 unhealthy；禁止覆盖未消费事实后继续假装环境一致。

assembler 故障期间，已有 ActionHandle 仍保留其目标 revision 身份，但新的进程 namespace 需要 assembler 构造，因此不得由 PM 直接执行。恢复完成并重新发布 ready epoch 前，新的 lookup/exec 都返回 `ControlPlaneUnavailable`。

#### 2.15.6 Package Store 恢复所需状态

Package Store 的 RAM index、cache replacement state 和进行中的验证任务都不是权威。恢复来源只有：

- persistent raw store 中的 immutable objects；
- hash/signature 验证结果及其 policy/version provenance；
- append-only publish/reference journal；
- workspace/snapshot/boot generation 持有的 live references；
- HiveBase sealed-object ledger 和仍被 pin 的 handles。

恢复时先停止 GC 和新 promote，校验 journal 完整性，重建 object/reference index，再与 HiveBase sealed ledger 对账，最后发布新的 PackageStore ready epoch。孤立但完整的对象在引用关系确认前只能进入 quarantine/reclaim-candidate，不能自动装配；索引指向缺失/损坏对象时必须报告 corruption 并进入 recovery，不能下载同名对象悄悄替换 hash。

Package Store 不可用期间，assembler 只有在已持有目标 PackageInstance 的全部有效 SealedObjectHandles、NamespaceRevision 和 grants 时才能继续启动它；需要 cache fill、引用续期、签名判断或任何新对象的启动必须失败关闭。

#### 2.15.7 AssemblyHead 事务与崩溃一致性

每次装配变更使用全局唯一 `OperationId`，并在 persistent journal 中维护以下单调阶段：

```text
Prepared
  -> ReferencesAcquired
  -> NamespaceBuilt
  -> Validated
  -> HeadCommitted
  -> OldReferencesReleased
  -> Finalized
```

提交协议：

1. 读取 `base = AssemblyHead`，解析并写入 candidate graph；
2. 向 Package Store、safe store 和资源服务取得 candidate 所需 references/leases；
3. 构造尚不可见的 NamespaceRevision 和 provider plan；
4. 验证全部 exact bindings、CAP、safe migration 与启动前置条件；
5. 以 compare-and-swap 执行 `AssemblyHead(base -> candidate)`；这是唯一可见提交点；
6. 提交成功后才撤出旧 provider、释放旧 references 并完成清理；
7. 写入 Finalized，并按 retention policy 回收 journal。

崩溃恢复规则：

- `HeadCommitted` 之前崩溃：旧 AssemblyHead 保持权威；candidate effects 必须可逆或幂等回收；
- `HeadCommitted` 之后崩溃：candidate 已是权威；恢复只补做 provider convergence、旧引用释放和 finalize，禁止退回 base 覆盖用户已观察的新 head；
- CAS 因 head 已变化而失败：candidate 不得强行覆盖，必须基于新 head 重新求解；
- safe migration 的新 SafeBranch 与 candidate 一起提交，旧 branch 在 rollback retention 到期前保留；
- temp 永不参与提交；data/safe 的持久写失败时不得发布 candidate；
- 每个外部 effect 必须接受 OperationId 做幂等去重，或提供可记录的逆操作；
- 同一 workspace 同时只允许一个 AssemblyHead writer lease，读者可并发读取不可变 revisions。

#### 2.15.8 generation 失败升级

PM 自身不能监督自己。PM 被 bootstrap 标记为 generation critical root；内核只负责识别该 root 的死亡并向 HiveBase 报告 `GenerationRootLost`，不在内核中实现 restart policy。HiveBase 按 workspace generation ledger 执行：

1. 在 generation restart budget 内重启同一 workspace generation；
2. 同一 generation 重复失败则启动上一个已知可用 boot generation；
3. 无可用旧代、persistent store corruption 或 SYSTEM control workspace 持续失败时进入显式 recovery workspace；
4. 所有切换记录 generation、cause、attempt 和选择依据，写入 SYSTEM audit stream。

workspace 级失败不自动升级为整机 reboot；SYSTEM control workspace 可以单独重启，普通 workspace 保持已固定运行态。只有 HiveBase/machine generation 自身失效，或机器资源账本无法恢复时，才进入 machine reboot/rollback。

### 2.16 IPC/RPC 权威契约、安全边界与性能路径

本节定义 ScriptOS 进程外调用的目标契约。早期 `Message { sender, recver, payload[32] }`、well-known PID、4-byte 注册名和固定队列只是 POC 传输证据，不是目标 ABI，也不具备安全身份语义。目标 IPC 不是“向某 PID 发送一段由调用者自述身份的字节”，而是：assembler 对 exact provider 的确定装配、IPC 管理服务建立受控 endpoint、微内核签发不可伪造 handle 并携带可信调用上下文、provider 在资源访问点执行 typed grant 策略。

性能动机参考 OSDI 2024 [*Microkernel Goes General: Performance and Compatibility in the HongMeng Production Microkernel*](https://www.usenix.org/conference/osdi24/presentation/chen-haibo)。外部论文只提供经验和测量线索；本节经用户确认的 D82–D89 才是 ScriptOS 权威约束，不能用论文中的 IC0/IC1、address token 或具体实现反向覆盖本系统边界。

#### 2.16.1 性能目标与优化顺序

IPC 性能不能只用“一次陷入多少周期”衡量。系统必须同时测量并优化：

```text
total call cost
  = call frequency
  * per-call route/auth/switch/copy cost
  + queue/scheduling delay
  + nested-call amplification
  + duplicated mutable-state synchronization
  + IPC execution-resource allocation/reclaim
  + paging, audit and gateway side effects
```

优化顺序固定为：先消除不必要的调用和重复状态，再让稳态绑定与鉴权成为 O(1)，再优化本地请求/回复交接，最后才考虑扩大信任域。不得为了减少一次地址空间切换，先把普通服务放进微内核或让地址本身变成权限。

每个目标实现至少能按 `InterfaceId/InterfaceRevision/OperationId` 统计：调用次数、成功/失败、inline/attachment 字节、排队时间、执行时间、direct-handoff 命中率、调用链深度、慢路径原因、pool 水位/扩容/回收、deadline/cancel、gateway 往返与结构化错误。性能统计不记录原始 payload；完整链路只做受权限控制的有界采样，不能让观测本身成为无界内存或隐私通道。

#### 2.16.2 权威分层

| 组件 | IPC/RPC 权威 | 明确禁止 |
|---|---|---|
| assembler | 从当前 `AssemblyRevision.ServiceBindings` 决定 consumer 的 `InterfaceId -> exact provider instance`；决定独立或 combined provider 形态 | 不路由每次调用，不铸造内核 handle，不按运行时同名重新求解 |
| IPC 管理服务 | 根据已批准 binding 建立/撤销 endpoint，执行受控解析、接口 revision 协商和可见性检查，维护可重建注册事实 | 不自行选择“最新版”provider，不成为 payload 数据中转站，不覆盖 assembler binding |
| SoS 微内核 | endpoint 对象与 epoch、per-process handle table、可信调用上下文、路由/队列/continuation、调度交接、handle transfer、共享映射机制、pool 与结构化死亡转换 | 不理解包版本、文件路径、用户数据或设备业务策略，不相信用户 payload 身份 |
| provider | 实现 `InterfaceId/OperationId` 的业务语义；在具体资源访问点检查对象/接口 grant；管理其 execution context、栈和服务状态 | 不凭 sender 自报字段扩权，不把自己的广泛权限自动借给 origin |
| PM | 创建/退出进程、保存 CAP 快照和死亡事实 | 不选择 provider，不代理普通调用，不成为 IPC 授权中心 |
| HiveBase/gateway | workspace 边界、跨边界来源盖章、资源账本、设备/DMA ownership；跨 workspace/机器重新封装调用 | 不把本地 handle 数值直接转发，不解释 workspace 内接口业务 |

IPC 注册表是 AssemblyRevision 和进程存活事实的可重建投影，不是第三个 provider 选择权威。IPC 管理服务故障时，已经签发且 endpoint epoch 仍有效的本地 handle 可以继续；新的解析、endpoint 发布与更新返回 `ControlPlaneUnavailable`。恢复时从 AssemblyHead、ProcessSnapshot 和 provider liveness 重建，不从残留名字表猜测环境。

#### 2.16.3 Endpoint、handle 与稳定标识

`Endpoint` 是微内核持有的可路由 provider 对象。provider 先创建 unpublished endpoint；只有当 IPC 管理服务验证当前 AssemblyRevision 确实把该 `InterfaceId` 绑定到该 `PackageInstanceId/ProcessId`，接口 revision 和 grant policy 均满足时，才能发布。发布至少绑定：

```text
PackageInstanceId
ProviderProcessId
EndpointEpoch
InterfaceId
InterfaceRevision
AllowedOperationSet
Realm / Workspace boundary
Provider entry trampoline
Invocation policy
```

consumer 不持有 endpoint 内核地址，而持有 `EndpointHandle`。handle 只存在于进程的内核 handle table，逻辑上绑定 endpoint、允许的 operations/rights、有效期、delegation 限制和 revocation epoch；用户可见值只是 `(slot, generation, type)` 的局部索引。handle 数值不能序列化后在另一个进程、workspace 或机器中继续作为权限使用。

公开 IPC API 禁止 receiver PID 寻址。`ProcessId` 只是生命周期事实和审计字段，不是授权对象；PID 复用不能劫持旧 endpoint。provider 死亡时内核原子推进/撤销 endpoint epoch，未完成调用得到 `ProviderDead`，旧 handle 变成 stale；若 assembler 启动新 provider，则发布新 endpoint/epoch，只有重新解析或 reconciliation 后签发的 handle 指向新实例。仍存活的旧 generation/provider 可以继续服务绑定其旧 AssemblyRevision 的既有 handle，不能被“同名新版本”隐式替换。

handle 只能通过内核 attachment 传递：

- `Borrow`：只在一次调用/明确期限内借用，原 owner 保留所有权；
- `Move`：接收方获得所有权，发送方 handle 在发布调用时原子失效；
- `Delegate`：创建 rights、deadline、budget 和再委托深度都不超过父 handle 的子 handle。

禁止在 payload 中放 handle 数值模拟传递；禁止 delegate 扩权、延长 deadline、重置 revocation epoch 或清除 provenance。

##### AUTH-1 当前实现切片：编码、授权规则和对象表分离

第一纵切已经把最容易混成一团的三种职责分开：

```text
shared::kernel_abi
  RawHandle 位布局、HandleType、TransferMode、KernelStatus
                 │ 只描述 wire
                 ▼
security
  Rights / finite Deadline / Budget / Delegation / RevocationStamp
                 │ 只证明使用或派生没有扩权
                 ▼
sos-kernel::capability
  per-Process slots / ObjectRef / generation / transfer commit
```

`shared` 不能保存 table 或对象实现，否则用户态 wire crate 会反向拥有内核状态；
`security` 不能铸造 handle 或持有用户数据库，否则纯授权规则会变成第二个授权
中心；只有微内核解释“当前 CallerContext 应该查哪张表”，并在该表中解析 local
slot。kernel 为了让这部分在进 QEMU 前可以做状态机测试，增加了同 package 的
no_std library target；它不是另一个内核或新服务，kernel binary 直接使用同一份
实现。

当前 table 容量是每 Process 32 项，只是实现参数，不进入 Native ABI。每个
occupied entry 是：

```text
local slot generation
ObjectRef { HandleType, object-arena slot, object generation }
GrantCeiling {
  Rights,
  finite BootMonotonic Deadline + ClockEpoch,
  interface-scoped OperationBudgetCeiling,
  remaining DelegationDepth,
  RevocationStamp { authority, epoch }
}
Retention = Owned | Borrowed(BorrowScopeId)
```

`GrantCeiling` 这个名字是有意的：第一切片还没有可信 subject、resource/grantor
身份和 delegation provenance，不能拿 bounds + revocation stamp 冒充 D70 的完整
Grant。完整 Grant 由后续 StartCommit 将 ExecutionContext、ObjectRef、delegation
provenance 和此 ceiling 一起绑定后形成；权限真值仍是当前 HandleTable entry，不能
从启动时 snapshot 恢复已经关闭或撤销的权利。

HandleTable 与 Process 也故意不实现 `Copy/Clone`。capability table 是 Process 的
单所有权安全边界；按值复制整张表会绕过 Duplicate/Move 的 generation 和审计
提交点。静态 Process arena 使用逐槽 const 构造，而不是靠 `Copy` 重复一个初始
值。单个 `Capability` 只允许在持有 authority gate 的内部 prepare/commit 临界区
作为暂存值复制，不能暴露成第二张可独立使用的 table。

entry 不保存内核裸指针、用户 VA、PID 路由或 payload 身份。raw handle 的 type tag
只做快速拒绝；最终仍要同时匹配 table 中 exact local generation、ObjectRef type，
以及随后 object arena 中的 generation/epoch。一个相同的 raw 数值放进另一 Process
只会查另一张 table；如果那里恰好有同值 entry，它代表的是该 Process 自己已有的
capability，不会跨表指向原对象。这正是“不依赖编号难猜”的含义。

slot 状态已经扩展为 `Vacant(next_generation)`、`Occupied`、
`Escrowed(operation, exact generation)`、
`Reserved(operation, transfer mode, source slot/generation)` 和 `Retired`。generation 0
从不签发；第一次签发为 1，Close 后先摘除 entry 再推进
generation。达到 24 bit 最大值的最后一个 handle 被关闭后，slot 永久 Retired，
绝不回绕。尚未使用过的空槽解析为 `InvalidHandle`；用过后空置、generation 不匹配
或 retired 解析为 `StaleHandle`；exact generation 上伪造 type 返回
`WrongHandleType`。Escrowed source 的 exact raw 暂时返回 `OperationDenied`，Reserved
target 即使被猜中也保持 `InvalidHandle`；它们都不算用户可见 occupied，却会阻止
Process finalization，必须由 exact LaunchOperation commit/abort 收口。

Close 只完成 local 摘除，所以即使 provider/object 已经死亡、撤销或过期也必须
成功；但它不是“先删 entry，以后有空再清理”。当前机制已经要求调用者同时提供
`ObjectAccess` gate：Close 在摘除 exact slot/generation 后立即调用不可失败
`release(ObjectRef)`；Duplicate、Borrow、Delegate 则只在 target slot 全部预留完成
后调用可失败 `retain`，retain 前缀失败会逐项 release 回滚，table 尚未发生任何
变化。对象引用计数和析构 receipt 不能依赖 provider RPC，也不能晚于 local commit
才临时猜测引用归属。

但“local Close 不等待 provider”不等于“删除 entry 后忘掉对象”。Reply、
Invocation、Borrowed mapping、one-shot permit 等 kernel object 必须有本地、不可
失败的 release hook；hook 负责减少 exact object generation 的引用、解除临时映射
或把遗留状态并入 D90 attachment snapshot，随后 provider 业务清理才可以异步。
第一切片已经固定 hook 契约；随后新增的不可变控制 `BufferArena` 已真实实现 exact
object generation、引用计数、revocation 和有界读取，但尚未接入 production object
authority、析构 receipt 或 D90 attachment snapshot。旧 create 又只产生空表，因此
当前退出路径要求 table 完全 quiescent：Occupied、Escrowed、Reserved 任一存在都
fail-fast，防止后续开发者把没有 object gate 的旧 finalization 当成完整析构。
`sos-kernel::objects::ObjectAuthority` 已作为 IPC 外部的 Buffer 半区
composite：mint 控制 Buffer、Live `install_live` 转移进 HandleTable、D90
`close_all` 经同一 `ObjectAccess` 释放引用。Endpoint/Invocation/Reply 仍由
`IpcObjectRouter`/`IpcAuthority` 路由，File/device 在本层 `WrongHandleType`。
provider 进程的 Endpoint 析构 receipt 是 D90 `ReclaimDomain::Ipc`：由
`provider_died` 关闭 owned endpoint、终结 in-flight invocation，再由 PM 记录；
finalize 的 `close_all` 只释放仍在 table 中的 local handle 引用。生产
`create_process` 仍不铸造这些 handle。
`close_all` 先拒绝未收口 escrow，再以同一 handle/lifecycle gate 完成“摘
local entry + release exact object reference”，最后才允许地址空间 finalization。

授权派生不是“取个看起来更小的数”而是逐域证明：requested rights 必须是父集的
子集；deadline 必须属于同一 ClockEpoch 且不更晚；operation budget 不得增加；
delegation depth 不得增加；RevocationStamp 必须逐字保留。Restrict 和
same-process Duplicate 使用同一收窄规则；Delegate 还必须实际消耗至少一层深度。
Borrowed entry 可以在同一 Process 内 Duplicate，但副本继承 exact BorrowScope；
它不能再次跨 protection boundary transfer，因此无法通过 Move/Delegate 把一次
调用的临时借用变成长寿命 capability。

这里的 `OperationBudgetCeiling:u64` 不是全系统通用“资源币”。它只在 exact
`(HandleType, InterfaceRevision)` 定义的 budget domain 内解释，schema 必须固定
单位、消耗点和未用额度的处理；不同 interface 的数值不能相加、比较或互换。
CPU、物理内存、I/O bytes/queue entries 等多维资源继续由可信
`CallContext/BudgetSet` 记账，并同时受 workspace/resource quota 约束。这样 handle
可以对自身操作次数/工作量做便宜的单调收窄，又不会让一个标量掩盖真实资源账本。

request attachment 不是普通的“立刻跨表复制”，而是绑定 exact Invocation 的三阶段
事务。它在内部只有 `Prepared -> PublishedUndelivered -> Delivered`，任一未交付终态
进入 `Released`；这些不是新的用户对象或 ABI 状态，而是同一 attachment reservation
的内核阶段：

1. **Prepare**：在 source/target Process authority gate 内一次复制并解析 descriptor，
   拒绝超过八项、同一 source slot 重复、stale/type 错误、borrowed source 再 transfer
   和任何 schema/Grant 不匹配。为 target 预留全部不可见 slots；Move 进入可精确恢复
   原 slot/generation 的 escrow，Borrow/Delegate 为 reservation retain exact object
   reference。任一失败都 release retain 前缀、恢复 Move 与 target vacancy，两张表对
   外逐字不变；
2. **Invoke publish**：caller InvocationHandle、Endpoint FIFO entry、readiness 与全部
   attachment reservation 在同一线性化点发布。只有此时才推进 Move source
   generation，原 object reference 转归 reservation；Borrow/Delegate source 保持
   可用。target reservation 仍不可解析，provider 不能绕过 FIFO 提前看到附件；
3. **Receive delivery**：exact provider 成功从 FIFO 领取 request 时，全部 target
   reservations 才一次转为可解析 handle，并与 kernel-observed CallerContext 和不可变
   request 同时交付。若 cancel/deadline/provider death 在 Receive 前先赢得 terminal，
   Move reservation 被 release 而不复活 sender slot，Borrow/Delegate retain 被
   release，未发布 target slot 恢复原 generation。Receive 后 Move/Delegate 服从普通
   target handle 生命周期；Borrow 在 invocation terminal 时按 BorrowScope 一次撤销并
   推进 target generation。

这个划分同时保证两件事：publish 成功以后不能把 Move 假装成“从未发生”而交还给
sender；Receive 以前也不能为了减少一次提交就让 provider 提前解析 handle。descriptor
只在 Prepare 前由 immutable BufferHandle exact window 读取一次，之后所有阶段只使用
kernel-owned fixed arrays，不能在排队后重新读取可能变化的调用者内存。

result attachment 是反向绑定同一 exact Invocation 的独立三段事务，不是
request BorrowScope 的延长：

1. **Reply Prepare**：provider 的 result descriptor 复用同一 canonical envelope，
   revision 1 要求 scalar words 为空、count 与 control 一致，且只接受
   `Move | Delegate`。`Borrow` 作为 `InvalidDescriptor` 拒绝，因为 result 离开
   Reply 后没有可信的 provider-local BorrowScope；当前正被消费的 ReplyHandle 也不能
   同时作为 result source。全部 provider source Grant、revocation/deadline、重复 slot
   和 caller table 容量在 effect 前验证；Move 进入可回滚 escrow，Delegate retain
   exact reference，caller slots 仍不可见；
2. **Reply terminal publish**：只有 Reply 赢得 `Pending -> Terminal(Success)` 时，
   terminal fact 才固化 attachment count，全部 caller reservation 才标记为已发布，
   并永久推进 Move source generation。如果 deadline/cancel/provider death 已先赢得
   terminal，或 Reply 在线性化点发现 deadline 已到，则撤销未发布结果：Move 的原
   raw generation 精确恢复，Delegate retain 释放，不留下半个 caller reservation；
3. **TakeResult delivery / abandon**：带 `Invocation.TakeResult` right 的 exact
   InvocationHandle 先重查全部 child Grant，再一次将全部 caller reservation 变为
   可解析 handle。消费位属于 Invocation object，不属于 raw slot；因此 duplicate
   InvocationHandle 中只有一个能领取，后续返回 `AlreadyCompleted`。如果 child 在
   terminal 后、TakeResult 前被撤销或过期，terminal status/inline fact 不得改写；
   TakeResult 返回独立 delivery status，释放全部 reservation 并一次性消费取回权，
   不允许永久失效的结果反复占用 table slots。

“无人领取”是正式终态，不是泄漏例外。若 caller 在 Reply 之前已关闭所有
InvocationHandle，成功 Reply 仍会提交 Move，然后立即释放无观察者的 result
reservation；不能因为接收者离开就复活 provider source。若最后一个观察 handle 在
terminal 后、TakeResult 前 Close，则先 abandon 结果再释放 Invocation reference；
Close 仍不等于 Cancel。该规则已收入通用 HandleTable meta Close，因此不存在绕过
typed IPC method 的泄漏通道。Process finalization 可以无条件释放已 publish 的
reservation，但遇到未 publish escrow/reservation 仍必须拒绝并要求 D90 先中止 exact
transaction，不能局部 close 后再报错。

StartCommit 的 InitialHandleTable staging 不是普通 invocation attachment。
`prepare_initial_handles` 只接受长期 `Move | Delegate`：Move source 从 Occupied 进入
Escrowed；Delegate source 保持可用，但在任何 table mutation 前为不可见 target
reservation retain 一个 exact object reference。invocation-local Borrow 在
StartCommit 返回时就应失效，因此作为 initial handle 一律拒绝，不能借启动事务延长
BorrowScope。全部 source、Grant 收窄、重复 slot、target 容量和 Delegate retain
通过后，target 才从 Vacant 进入不可见 Reserved；retain 前缀失败会逐项 release，
两张 table 仍逐字不变。

commit 在发布前对每个 reserved child Grant 重新核对当前 revocation stamp 与
BootMonotonic deadline，任何对象死亡、撤销或过期都保持全部 target 不可见。全部
通过后才一次发布 target raw handles，随后推进 Move source generation；Delegate
source 不变，prepare 所持 reference 转归 target entry。abort 则把 Move source 的原
Capability、raw handle、slot 和 generation 逐字恢复，release 每个 Delegate
reservation 的 reference，并把 target 恢复为未消费 generation 的 Vacant。这里用
exact generational internal operation object 作为当前机制测试 key；它仍使用历史
`KernelPermit` type，属于 D113 明确要求在 ABI 激活前删除的实现债务，不能直接暴露
到 production wire。重复提交/中止的最终幂等结果由 typed StartPermit 状态机保存。

formal meta dispatcher 也已经存在于同一 kernel mechanism library：它只接收经过
`shared::kernel_abi::decode_request` 的 `CapInvokeRequest`。Restrict/Duplicate 先按
Buffer interface Read right、当前 ClockEpoch/deadline 和 revocation stamp 解析 exact
Buffer object，先要求授权窗口恰好 32 bytes，再以明确的小端序读取
GrantRestriction；失败结果的 `a1..a3` 全为 0。Close 不读取 buffer、deadline、
revocation 或 provider 状态，直接走 local release hook。非 meta operation 当前明确
返回 UnsupportedOperation，绝不回落到旧消息入口。不可变控制 Buffer arena 已经由
真实 dispatcher test 使用，但 production trap 尚未切换 0/1/2，production object
authority 与第一个 typed provider operation 也尚未接入，因此不能
宣称 Native ABI 已在 VU runtime 激活。

普通 invocation descriptor 的第一段真实读取边界也已经落下。
`read_invocation_descriptor` 先从当前 Process HandleTable 解析具有有效 Read grant 的
exact Buffer object，重查 ClockEpoch/deadline/revocation，再一次读取授权 window；
读取以后不再保存 Buffer 引用或用户地址。revision 1 固定 `word_count <= 16`、
`attachment_count <= 8`、最大 480 bytes，并只接受
`header -> u64 words -> 40-byte attachments` 的无 gap/无尾随紧凑布局；空 section 的
offset 必须为 0，非空 offset 只能是规范计算结果，Buffer window 必须恰好等于
`total_bytes`。解析结果进入两个 fixed kernel-owned arrays，同时拒绝 attachment count
与 control 不一致、保留位、非法 transfer mode 和重复 source slot。

同一 HandleTable mechanism 已经实现三阶段所需的真实状态转换，而不是保留在文档：
Prepare 共用 InitialHandle staging 的 `Escrowed/Reserved` 状态，允许 request 的
Borrow/Move/Delegate；Invoke publish 只把 reservation 标为已发布并推进 Move source
generation，target 仍不可解析；Receive delivery 重查全部 child grant 后才一次发布
target raw handles；publish 前 abort 恢复 Move exact generation，publish 后 terminal
release 则绝不复活 Move，并清理未交付 reservation 或已交付 BorrowScope。

这组原语已经接入同一个 `IpcAuthority` slow-path gate。InvokeStart 在 Endpoint/policy
preflight 后一次读取 descriptor，将额外 words 保存到 immutable Invocation request，
再以 caller/provider 两张 exact HandleTable 准备 reservation；enqueue 成功才推进 Move
并发布 request，enqueue 前任何失败都会 abort Invocation 与全部 staging。Receive 在
弹出 FIFO/创建 Reply 前重查 attachment grants，随后才一次发布 provider handles；若
撤销或对象死亡使 head 永远不能交付，内核先把 exact Invocation 终结为可信 transport
failure、释放 reservation并清扫 queue head，而不是让坏 head 永久阻塞 FIFO。
Reply、Cancel、per-provider deadline expiration 与 provider death 都在赢得 terminal
后清理同一 BorrowScope/未交付 reservation。`IpcObjectRouter` 只把
Endpoint/Invocation/Reply 路由回现有 arenas，其余 Buffer/File/device kind 交给外部
production composite authority，避免 IPC 模块反向拥有所有对象。

这证明 host-testable composite path 已经能够传 request attachment，并以 result
Move/Delegate + one-shot TakeResult 完成反向所有权交付；它还不是 VU production
IPC，因为 Process table registry、完整 ExecutionContext/Grant provenance、formal trap
dispatcher 和 D90 接线仍未完成。

当前内核是单 hart，trap 临界区已经提供上述 gate 的独占性；这不是 SMP 语义的
替代。T5 必须让 close/invoke/move/revoke/D90 freeze 在同一个 per-Process
authority/lifecycle gate 上竞争，并证明 publish 线性化，禁止另做一套“多核快
路径”。同理，现有旧进程创建接口没有 StartCommit、可信 ExecutionContext 或
InitialHandleTable，因此只创建空表，不按 PID、镜像位置或 well-known 服务角色
偷偷补 capability。正式可用仍取决于 StartCommit 原子绑定
`(UserId, WorkspaceId, PackageInstanceId, ProcessId)`、当前 HandleTable provenance 和
initial handles，以及 formal `cap_invoke` 对 production trap、production composite object
authority 和首个 typed object operation 的接入。

##### IPC-1 当前 Endpoint 切片：publication 引用、epoch 与 bounded FIFO

当前 `sos-kernel::endpoint` 已经实现 fixed-capacity typed generational Endpoint
arena。对象状态严格单向：

```text
Unpublished
  -- sealed publication commit --> Published(endpoint epoch, publication fact)
  -- provider death -------------> Dead

Published
  -- provider death -------------> Dead(next endpoint epoch)
```

provider 创建 Unpublished 对象时只获得一个 root-handle reference，同时分配唯一
receive WaitSource。publish 固化 package instance、workspace、interface id/revision、
operation-set fact 和 invocation-policy fact，并增加一个内核 publication reference；
所以 provider 关闭本地 root handle 只失去该观察/控制引用，不会让已经签给 consumer
的服务绑定凭空消失。provider death 才释放 publication reference。最后一个外部引用
释放后对象 generation 才推进，用尽则 Retired。

`PublicationPermitArena` 已把 publication 收成一次性内部 permit：Assembler 或
BootServiceSet 密封后，`publish_with_permit` 核对 Live StartCommit 的
package/workspace/issuer，并与 permit 中的 Endpoint/Process 逐字匹配。重复消费
返回原 EndpointEpoch。`EndpointPublication` 仍是 permit 内的不可变 fact，不是
用户 ABI descriptor。低层 `publish` 只在 permit 校验之后做机械提交；生产 trap
仍不得直接调用它。entry trampoline 当前是不透明 `TrampolineId`，不是用户 VA。

Published Endpoint 自带有界 FIFO 和 request readiness。队列项只有 exact
`Invocation ObjectRef(kind, slot, generation)`；CallerContext、payload sender、PID
数值和用户地址都不进入路由身份。enqueue 在 queue-full 或 readiness sequence 已不可
推进时保持 endpoint/queue 不变；成功则和 WaitSource readiness publish 位于同一个
EndpointAuthority+WaitCore gate。Receive 必须来自 exact provider Process 和当前
EndpointEpoch，FIFO 非空才取项；伪造 provider、旧 epoch 和空队列分别得到
OperationDenied/OperationDenied/WouldBlock，均不改变队列。provider-side wait grant
必须同时含 `Receive` 与 `WaitReceive` right，interest 当前只能是
`RequestAvailable`，consumer Invoke handle 不能借普通 Wait right 冒充 receiver。

provider death 先把 endpoint 置为 Dead、非回绕推进 EndpointEpoch，并销毁 receive
source，使已经 Waiting 的 Thread 以 ProviderDead 唯一醒来；随后按 FIFO 原样 drain
全部 queued Invocation。drain result 标为 must-use，外层 IPC/lifecycle gate 必须在
释放 gate 前让每一个 exact Invocation 赢得或观察其 ProviderDead terminal。当前
`IpcAuthority` 已实现这个 composite death gate；production Process D90 尚未调用它。

##### IPC-1 当前 slow path：HandleTable、queue reference 与一次性 Reply

`sos-kernel::ipc_core::IpcAuthority` 同时持有 caller/provider HandleTable 调用边界、
EndpointArena、InvocationArena、ReplyArena 和唯一 WaitCore，已经形成第一个不经过
PID Message 的完整 mechanism slow path：

```text
caller local EndpointHandle
  -> fixed-cost grant + exact Endpoint publication/policy check
  -> Invoke: reserve caller InvocationHandle slot + queue/source capacity
     Send:  queue/source capacity only; caller table 不必留新 slot
  -> create immutable Invocation request and wait source
  -> Invoke: publish caller InvocationHandle + exact endpoint FIFO entry
     Send:  publish FIFO entry only; 入队成功即对 caller 完成

provider local EndpointHandle(Receive)
  -> verify trusted current provider + current EndpointEpoch
  -> Invoke: reserve provider ReplyHandle slot, pop exact Invocation,
     transfer queue reference to Reply object, deliver one-shot ReplyHandle
  -> Send: pop exact Invocation, deliver kernel-observed caller + immutable
     request, Success-terminal the one-way object, reply = INVALID

ReplyHandle.Reply
  -> verify local slot/right/revocation + trusted provider + live endpoint epoch
  -> compete for Invocation terminal
  -> consume object-level Reply once + close current raw ReplyHandle
  -> release Reply-owned Invocation reference
```

InvokeStart/Send 的次序有意不把失败留给 commit 后：caller result handle vacancy（仅
Invoke）、Endpoint
queue vacancy、下一次 readiness sequence、Invocation/source capacity、Endpoint grant
的 type/right/deadline/revocation、expected interface revision 和 immutable operation
policy 都在 publish 前检查。Invocation request 固定 expected revision、非保留
OperationId、inline count 与 canonical inline words；provider 看到的是这份 kernel
object fact，不能在 Receive 时从另一块用户内存重新解释。当前
`InterfacePolicyAccess` 是 immutable operation-set registry 的查询 facet；它不允许
每次调用重新按接口名字或最新版 provider 求解。

每条 endpoint queue entry 必须拥有独立 Invocation reference。不能拿 Pending
continuation reference 同时冒充 queue ownership：Cancel/timeout 会释放 continuation；
若 caller 又 Close，队列将只剩 stale ObjectRef。Invoke 的提交顺序是 create 产生
caller handle + continuation 两个 refs，enqueue 前再 retain queue ref；Receive 把
queue ref 无增减转交 Reply object。Send 的 create 只有 continuation，enqueue 前同样
retain queue ref；caller 不持有 InvocationHandle，因此不能 Cancel/TakeResult。
Receive 领取 Send 后在同一 gate 内 Success-terminal 并释放 queue ref，不铸造
ReplyHandle。满队列不得丢弃，背压为 `ResourceExhausted`（v1 `KernelStatus` 尚无独立
`QueueFull` 值）。terminal queue prefix 被清扫或 provider death drain 时才 release
queue ref；Reply 成功、AlreadyCompleted consumption 或最后 ReplyHandle Close 时
release Reply ref。这让每一条结构边都对应一个可审计引用，而不是靠对象“应该还活着”。

Receive 不把已经 Cancel/timeout/provider-terminal 的旧 queue entry 交给 provider。
它在 bounded FIFO 中清扫 terminal prefix、发布新的 readiness sequence并释放 exact
queue ref，再尝试第一个 Pending entry。若清扫后才发现 provider handle table 或 reply
pool 无容量，返回的是 `Failed { status, wakes }`，而不是会丢弃已经生成 WakeBatch 的
普通无副作用错误。未发生清扫的同类失败仍保持 queue/object/table 逐字不变。

Reply 的 one-shot 属于 Reply object，不仅属于某一个 raw slot。same-process
Duplicate 可以产生多个收窄 handle，但第一个 exact authorized Reply 赢得 object
`Available -> Consumed` 后，其他副本只能观察 AlreadyCompleted；伪造 provider、错
Endpoint generation/epoch 在 terminal/consume/Close 前失败。Reply object 自 Receive
起持有转入的 Invocation reference，因此 caller Cancel 并 Close InvocationHandle 后，
provider 的旧 ReplyHandle 仍能确定性观察 AlreadyCompleted，而不是悬空指针或命中新
generation。

当前 composite provider-death 只接受 exact provider Process，不接受调用者任选一个
endpoint 代替进程死亡事实。它先枚举该 Process 的全部 Unpublished/Published
Endpoint，使它们全部进入 Dead、推进各自 epoch并 destroy receive source；随后所有该
provider 的 Pending Invocation 竞争 ProviderDead terminal，最后逐项释放各 endpoint
drain 出的 queue refs。in-flight Reply object 保留其 own ref，稍后由 D90
HandleTable teardown 关闭；即使 Reply 数值泄漏也不能越过 endpoint epoch 或 provider
ExecutionContext 校验完成调用。

当前 composite Start/Send/Receive/Reply/TakeResult 已贯通 canonical descriptor 与
request/result attachment 事务；额外 scalar words 与 attachment count 固化进
kernel-owned immutable Invocation record，Receive/TakeResult 都返回 fixed bounded handle
array。永久失效的 request delivery head 会 terminal+cleanup 后继续 FIFO，
Cancel/deadline/provider death 与 Reply 共用同一 request 清理路径；result
Move/Delegate 则由 object-level one-shot TakeResult 交付或 abandon。publication fact
已由 `PublicationPermit` 在 publish 提交点铸造，并与 provider StartCommit 身份
对齐。InvokeStart 已从 Live StartCommit
观察 `SealedCaller`（User/Workspace/PackageInstance/HandleTableEpoch），Receive 交付
的 `CallContext` 第一跳 origin 与 current_sender 相同，payload 自报的 Process
ObjectRef 不能通过 identity lookup。Send 已走同一 sealed caller / policy / FIFO
路径，但入队成功不等于 provider 完成，Receive 也不签发 ReplyHandle。
delegation chain、独立 AuditTraceId 与
resource charge 账本尚未展开。formal `cap_invoke` 已能把 Endpoint
Start/Send/Receive 分进同一 IPC gate 并返回 `a0..a3`。host Blocking 融合等于
InvokeStart → wait(Invocation.Terminal) → TakeResult；阻塞 Receive 等于
wait(Endpoint.RequestAvailable) → Receive。`prepare_wait_many` 已能解析
Endpoint/Invocation handle，并支持同一 wait 上的多个 Invocation source；
wait 的 Cancel/timeout 不 Cancel 仍 Pending 的 invocation。生产 trap 仍未把这些路径挂到 Thread park。
reclaim reserve、production Process-table/object router、
formal trap 和 direct handoff 都未接入。任何 production 路径在这些边界完成前
都不得把 low-level `enqueue_bound_invocation` 暴露为普通调用接口。

#### 2.16.4 激活、解析与稳态调用路径

正常成功路径为：

```text
AssemblyRevision commits exact ServiceBinding
  -> assembler activates provider plan
  -> PM creates already-authorized provider process
  -> provider creates unpublished endpoint
  -> IPC manager validates binding/revision/visibility
  -> microkernel publishes endpoint + epoch
  -> consumer receives narrowed EndpointHandle
  -> steady-state calls use handle directly
```

完整的名字、包、版本、realm 和 grant 求值只发生在装配、endpoint 发布、首次解析、委托、授权变化或 reconciliation 边界；稳态 dispatch 不扫描字符串服务名、grant 列表、package manifest，也不调用 assembler/Package Store 再决定目标。新的 lookup 服从当前 AssemblyRevision；已经签发的 handle 固定原 endpoint/epoch，直到 provider 死亡、显式撤销、deadline 到期或 generation 失效。

未获可见性授权的 lookup 返回 `NotVisible`，不能通过 `NotFound`、版本差异或时间差泄漏 endpoint 是否存在。调用者曾合法持有的 handle 若随后失效，可以返回精确的 `StaleHandle`、`ProviderDead`、`GrantRevoked` 或 `GrantExpired`，以便可靠恢复。

#### 2.16.5 operation 的三种调用语义

一个 versioned interface schema 必须为每个 `OperationId` 声明 request/reply schema、调用模式、允许的 handle attachment 类型与 transfer mode、inline 上限、错误集合、deadline/cancel、幂等/重放要求、stream credits、所需 rights 和审计类别。目标支持三种模式，但共享同一 endpoint、身份和授权模型：

- `Invoke`：有界 request/reply。调用方逻辑任务在得到 reply、error、cancel 或 deadline 前等待；同一微内核内满足条件时可走 direct handoff，否则进入有界请求队列；
- `Send`：异步单向事件。发布成功只表示进入受限队列，不表示 provider 已完成；必须定义丢弃禁止、背压和确认语义；
- `Stream`：先用受鉴权的 control call 建立 stream，再以 `BufferHandle`/ring 和 credit 流动数据；控制、关闭、错误和 ownership 仍走 typed IPC。

小参数使用固定上限的 inline payload 或寄存器 ABI；大对象、文件页、块、网络帧和媒体数据使用 typed handle attachment。禁止为绕过 schema 把任意大 payload 塞入内核消息，也禁止让所有调用强制异步或强制同步。libOS 可以把 `Invoke` 包装成 future、阻塞函数或语言 runtime task，但不能改变底层 deadline、取消和错误语义。

调用者提交的最小请求逻辑为：

```text
EndpointHandle
ExpectedInterfaceRevision
OperationId
Mode / flags
Deadline
InlinePayload
HandleAttachments[]
```

`CallId`、可信 `CallContext` 和 reply continuation 由内核创建，调用者不能自选。transport error 与 provider 返回的 application error 必须分开编码，不能把 `ProviderDead`、`QueueFull`、`OperationDenied` 吞成业务 `NotFound`。

#### 2.16.6 可信调用上下文、防伪与有效权限

任何安全身份都来自微内核或跨边界可信 gateway 的盖章，不来自 payload。一次 dispatch 的不可变 `CallContext` 至少携带：

```text
CallId
OriginExecutionContext       // 链的初始主体
CurrentSenderProcess         // 直接上游
SourceWorkspace
SourcePackageInstance
CallerHandleTableEpoch
InvocationGrantDigest
DelegationChain
ResourceChargeOwner
AuditTraceId
Deadline
RevocationEpoch
```

provider 当前正在执行的身份仍由它自己的 `(UserId, WorkspaceId, PackageInstanceId, ProcessId)` 决定，不因接收调用而变成 origin。调用链下游的有效权限是以下集合的交集，而不是任一项的并集：

```text
endpoint-handle operation rights
INTERSECT current provider's downstream right
INTERSECT origin explicitly delegated right
INTERSECT attached resource-handle right
INTERSECT deadline/revocation/budget
INTERSECT gateway/workspace boundary policy
```

面向用户资源的 endpoint 默认使用 `DelegatedCall`：服务只能代表 origin 使用被明确委托的对象和操作。provider 自身维护、恢复、GC 等 `OwnCall` 必须从单独的 SYSTEM/maintenance endpoint 或新的自主调用链发起，并以 provider 自身计费；禁止沿用上一位用户的 origin context，也禁止用 provider 的环境权限替用户访问其未授权数据。这样防止文件选择器、网络代理、包服务或驱动成为 confused deputy。

完整策略在 handle 铸造/刷新时求值；每次 dispatch 仍必须执行固定成本检查：handle slot/generation/type、endpoint epoch、interface revision、operation rights、deadline、grant/revocation epoch、attachment 类型/rights/ownership、调用深度和资源预算。检查完成前不得发布消息、转移 handle、映射 buffer 或让 provider 观察请求；失败必须原子回滚 attachment 状态。

reply 使用内核创建的一次性 continuation/`ReplyHandle`，绑定 `CallId`、caller、provider endpoint epoch 和 deadline。只有当前 invocation 可消费一次；超时、取消、provider 死亡或首次 reply 后即失效。禁止 provider 向 caller PID 另发一条消息冒充回复。

#### 2.16.7 本地 `Invoke` direct handoff

direct handoff 是同一 SoS 微内核内 `Invoke` 的可选快路径，不是新的安全模型。满足 operation 允许、provider 可运行、调用链/资源/审计均有余量、没有跨 workspace gateway 且 endpoint 未要求排队串行化时，内核可以绕过一次普通调度选择：

1. 固化 caller continuation 并把 caller Thread 置为 Waiting；用户态 task/future 是否随之挂起由 runtime 决定；
2. 创建 provider-owned `InvocationContext`，使用 provider 地址空间、注册的 entry trampoline 和 provider 栈；
3. 把有界 CPU budget、priority ceiling 和更短 deadline 捐赠给 invocation；
4. 切换到 provider，但保持 provider 的安全身份，只把可信 CallContext 作为调用来源；
5. reply/error 时销毁或回收 invocation context，通过一次性 continuation 恢复 caller；
6. provider fault/exit 时内核完成 `ProviderDead`，不得让 caller 永久悬挂。

调度上下文捐赠只能收窄：provider 不能提升 origin 优先级、延长 deadline、突破 caller/workspace CPU budget，调用结束也不能保留捐赠预算。该机制不是“把 caller thread 连同能力搬进服务”，也不把 caller 用户栈映射给 provider。小参数可由 ABI 寄存器/inline 区传递；大数据仍走 handle attachment。

如果 provider 忙、operation 需要串行化、direct 条件不成立或 fastpath 资源不足，语义等价地退到有界队列；调用者不能据此观察 provider 内部敏感状态。同步 `Invoke` 必须支持 deadline 和 cancellation；取消只撤销尚未发布的 effects，已提交的业务 effect 由 operation 的幂等/事务契约处理，不能假设杀死 invocation 自动回滚外部状态。

嵌套调用必须有 generation 配置的最大深度和环检测。`A -> B -> A` 只有目标 operation 显式声明 reentrant-safe、原 invocation 已处于可安全暂停状态且有独立状态保护时才允许；否则排队或返回 `ReentrantCall`。所谓 ABA 栈复用只能作为经证明安全的实现优化，不能让两个活跃 invocation 共用同一可写栈或未隔离临时状态。

#### 2.16.8 invocation pool、紧急回收与资源归因

IPC 执行资源包括队列项、continuation、CallContext、provider invocation stack、临时映射、audit record 和 gateway state。它们必须有独立账本与上限，不能隐式占满普通 heap 后再声称“IPC 没有限额”。

普通资源采用弹性池：

- provider/hart 可以有有界 warm cache，但缓存只是性能状态，不是连接权威；
- 高频 endpoint 可以由 AssemblyRevision/测量结果预热，禁止默认永久“每 caller 一栈”；
- 低水位触发后台扩容，调用关键路径不做无界同步分配；
- invocation stack 服从 D78：`Preserve + Movable`、guard page、demand growth，实际物理提交按需；
- 空闲栈/context 可回收，provider 死亡必须释放其 pool ownership；
- 队列、pool 和 per-origin outstanding call 都必须有显式 quota 与背压。

普通 provider 的 `InvocationPolicy`（队列上限、outstanding 上限、调用深度、warm target、stack 上限、reclaim budget）属于 AssemblyRevision 的 provider plan；boot root endpoint 的对应策略属于 BootServiceSet。具体数值由基准和目标设备决定，但都必须有界、可审计并在 generation 内固定，provider 不能在压力下自行取消上限。pool 当前水位、per-hart cache 和扩容历史是可丢失性能状态，不进入 AssemblyHead，也不能成为恢复权威。

微内核另保留用户不可见、不可转移、不可通过普通 endpoint 消耗的 reclaim reserve，只允许资源回收、必要死亡完成和解除资源环依赖的固定控制路径使用。普通池耗尽时：

```text
detect exhaustion and charge origin
  -> enter reclaim path with reserved context
  -> perform bounded reclaim under attempt/time/resource budget
  -> retry original dispatch
  -> success, or return ResourceExhausted
  -> repeated abuse feeds quota/lifecycle policy
```

本决策明确取代 E6/D33/D34 中“重复回收直到用户 IPC 必然成功”的目标语义。无限重试会造成 reclaim livelock 和拒绝服务；紧急池保障的是回收控制面有机会运行，不保证任意用户请求最终成功。reclaim reserve 自身不足或损坏必须升级为 workspace generation unhealthy，而不是借普通用户内存继续递归回收。

调用链同时保留 `OriginExecutionContext`、当前 provider 和 `ResourceChargeOwner`。由某个用户请求引发的下游 CPU、IPC context、临时 buffer、内存和设备队列默认计入 origin；provider 自主维护从新的 `OwnCall` 链计入 provider/SYSTEM 预算。deadline、priority 和 budget 沿链只能收窄，防止通过中间服务洗掉配额或制造优先级放大。

#### 2.16.9 共享内存、BufferHandle 与 stream 数据面

ScriptOS 吸收共享内存零拷贝，但拒绝“虚拟地址就是 capability”。地址没有对象类型、generation、delegation、operation rights 和可靠撤销语义；任何裸 VA、GPA、HPA 或用户指针都不能跨进程充当授权令牌。

共享数据必须由 typed `SharedRegionHandle`/`BufferHandle` 建立，至少绑定 owner、长度/页集合、访问模式、generation、reclaim/mobility、deadline/revocation、可用 endpoint/operation 和资源计费主体。映射页只能包含接口声明的数据布局，禁止暴露内核指针、页表、任意 kernel object 或未净化的相邻内存。

Buffer ownership 使用显式状态机：

```text
CallerOwned
  -> ReadBorrowed -> CallerOwned / Revoked
  -> WriteTransferred -> Returned / Revoked
  -> Revoked
```

- `ReadBorrowed` 期间 sender 写权限必须被冻结，或系统提供调用时点的只读 snapshot/copy；
- `WriteTransferred` 是独占 move，发送方映射/handle 在发布时失效；
- `Returned` 必须经内核完成 ownership 转移后原 owner 才能重新写；
- 不同信任域默认禁止 `SharedMutable`；确需共享写必须由专门接口定义单写者、原子/锁协议、失败恢复和撤销，不得成为通用模式；
- provider 不能在 deadline 后继续访问 borrowed buffer；revocation 必须撤销映射或使后续访问 fault/失败；
- stream ring 必须有 producer/consumer ownership、credit、序号、关闭 epoch 和损坏检测；满队列施加背压，禁止覆盖未消费数据。

控制面 descriptor 使用 Buffer 的不可变 snapshot 形态。当前内核机制中的
`BufferArena<N, BYTES>` 以固定容量槽保存 exact 授权窗口、object generation、
revocation stamp 与 kernel reference count；创建时只有一个 owned reference，
Duplicate/Borrow/Delegate 在发布前 retain，Close/生命周期回收在同一 authority gate
不可失败 release。最后引用消失时先净化窗口，再推进 object generation；generation
用尽的槽永久 Retired，不能让旧 ObjectRef 通过回绕复活。revocation epoch 同样禁止
回绕；epoch 已在最大值时再次撤销，会把对象推进为只可 release 的
terminal-revoked，读取、retain 和重新签发全部 fail-closed，不能让 max-epoch grant
永久可用。

长度语义属于调用 schema，不属于“读一下 Buffer”这个动作。对象先报告授权窗口
长度，随后只允许从窗口起点复制调用方要求的有界前缀：GrantRestriction 要求窗口
**恰好** 32 bytes，拒绝短缺和尾随数据；WaitMany 只要求窗口**至少**覆盖
`count * 32`，更大的授权窗口不会被误拒绝，但本次调用也不会读取多余字节。任何
provider 都不能借“大概够长”扩大解析范围。arena 创建时给出的 revocation authority
也只能来自可信 StartCommit/provider authority，不能由 VU payload 自报。

这类 control snapshot 不是 bulk data plane 的替代。MM-backed Buffer 仍应是现有
MemoryObject 的 exact window，并执行上面的 CallerOwned/ReadBorrowed/
WriteTransferred/Returned 状态机、mapping revoke 和资源计费；不能为了复用当前
inline storage 而增加第二种公开 Buffer handle 或恢复 SharedMutable 默认语义。当前
arena 尚未由 production StartCommit/operation 铸造 handle，也不提供 WaitSource；它
只证明真实对象 generation、引用和 descriptor 读取边界已经不再依赖 fake accessor。

设备与块/网络路径正式采用“IPC 控制面 + 受控共享数据面”：初始化、配置、授权、错误恢复和关闭走 typed IPC；块、包、网络帧等高频数据走 BufferHandle/ring；完成通知走 `Send` 或 stream event。数据面 handle 不授予 MMIO、整个块设备或 DMA ownership。DMA buffer 必须是 `Pinned` 并绑定设备/IOMMU domain；无 IOMMU 时使用 SYSTEM driver-owned bounce buffer，普通 workspace 不直接 DMA。该规则扩充 D72，并取代全 VU U=1 RW 映射。

#### 2.16.10 combined provider 与隔离预算

减少 IPC 次数和重复可变状态优先于把单次 IPC 做到极端。assembler 可以在不同 AssemblyRevision 中显式选择：

```text
separate providers:
  InterfaceA -> ProviderA process
  InterfaceB -> ProviderB process

combined provider:
  InterfaceA -> CombinedProvider process
  InterfaceB -> CombinedProvider process
```

combined provider 必须是经 Package Store 校验的 exact sealed PackageRevision/PackageInstance，同时发布多个明确接口；不是运行时把两个任意进程、地址空间或 safe state 自动融合。consumer 仍只依赖稳定 InterfaceId，不能通过部署形态判断权限或改变协议。

同一进程内的接口实现共享地址空间、执行身份、CAP、safe 可见性和故障域，遵循 §2.7 的进程内信任闭包。AssemblyRevision 必须显式记录这种扩大后的信任域、grants、StateBindings、restart policy 和资源预算；combined provider 不能假装同时拥有多个互不相干的进程身份，也不能自动挂载被替代 provider 的私有 safe。

一份可变系统状态只能有一个提交权威。分离部署时也禁止 FS、MM、driver 等各自维护可独立提交的同一 page-cache、引用计数或 ownership 副本；必须由一个 provider/object owner 提交，其他组件持受限 handle 或消费事实流。combined provider 可以让这一权威成为进程内共享状态，但不能制造第二个写入权威。

当前明确不引入 HongMeng IC0/IC1 式普通服务入内核或内核地址空间机制隔离：微内核 TCB 仍只含 D7 机制，普通 provider 默认独立 VU 地址空间，可信组合使用 combined VU provider。只有真实 profile 证明在 activation prebinding、direct handoff、共享数据面和 combined provider 后，地址空间切换仍是主要瓶颈，才可重新提出新的特权隔离 ADR；在此之前不得以性能名义映射可写 kernel object、关闭进程隔离或加载服务代码进微内核。

#### 2.16.11 跨 workspace、跨机器与重放防护

direct handoff 只适用于同一可信 SoS 微内核内。跨 workspace 调用必须经过可信 gateway：gateway 从内核上下文取得真实来源，重新检查边界 policy，生成新的目标侧 handle/call context，并保留 origin/delegation/audit provenance；本地 handle slot、PID、VA 和 ReplyHandle 数值禁止越界转发。

跨机器 transport 必须使用双向认证、机密性与完整性保护，至少包括 channel epoch、AEAD、单调 sequence/nonce、replay window、peer/workspace/interface binding 和密钥轮换。`CallId` 只解决关联，不单独提供密码学防重放。operation schema 必须声明幂等性/idempotency key 与重试条件；transport 在未知提交结果时不能擅自重放非幂等 mutation。

跨 workspace/机器在内核层一律视为异步 transport，即使 libOS 向调用方呈现等待式 `Invoke`。deadline 沿 gateway 只能缩短；断链、对端重启、channel epoch 变化分别返回结构化 transport error。remote reply 必须关联 authenticated call/channel 和目标 generation，不能仅凭 CallId 或来源地址接受。

本地队列依靠内核完整性、唯一 CallId、endpoint epoch 和一次性 ReplyHandle 防止伪造回复/陈旧回复；跨边界再叠加认证加密、sequence 和 replay window。查找不可见对象仍返回 `NotVisible`，不得利用 gateway 错误泄漏远端 workspace、package 或 provider 存在性。

#### 2.16.12 失败、审计与可观测性

目标 transport 至少区分：`NotVisible`、`InvalidHandle`、`StaleHandle`、`InterfaceMismatch`、`OperationDenied`、`GrantExpired`、`GrantRevoked`、`ProviderDead`、`DependencyUnavailable`、`QueueFull`、`ResourceExhausted`、`DeadlineExceeded`、`Cancelled`、`ReentrantCall`、`GatewayUnavailable`、`AuditUnavailable` 与 provider application error。精确数值和 ABI 布局由后续接口规范固定，但实现不得退化为空结果、通用 NotFound、无限等待或静默重试。

每个跨边界调用的安全审计记录至少包含 CallId/AuditTraceId、origin/current provider、workspace/package、InterfaceId/OperationId、grant snapshot/epoch、delegation 摘要、资源归因、结果和时间，不记录默认 payload。fastpath 只生成固定上限记录并进入有界 audit buffer；hash-chain 封装与持久批量写出不在同步调用关键路径逐条完成。必要审计记录不能静默丢弃：buffer 压力先施加有界背压，仍无法记录时按 operation policy fail closed 并返回 `AuditUnavailable`；SYSTEM/recovery 路径使用独立保留额度，不能与普通调用争抢至死锁。

性能 counter 与安全 audit 是两条语义：counter 可聚合且不成为授权事实，audit 必须可归因和防篡改。优化验收必须同时报告吞吐、p50/p95/p99、最大调用链、内存占用、pool/reclaim、失败率和安全路径覆盖；不得只展示无鉴权、无审计、单 provider 空载的最短循环。

#### 2.16.13 预授权机制快路径与明确禁止项

IPC 性能分析产生一条可推广但不扩大内核策略面的规则：用户态服务可以提前决定策略并铸造有界 typed grant/handle，内核随后只执行已授权的机械动作并记录事实，复杂或耗尽情形回到用户态慢路径。分页的权威语义已经由 §2.19 收口：VS fault 基线由内核派发给绑定的 SYSTEM MM；只有 MM 针对 exact MappingId/epoch、对象页、权限、commitment 与有界 reserve 签发 `FaultPermit` 后，内核才可以跳过本次往返并写入预留 oplog。permit 只是 MM 先前决定的批量缓存，不是第二个 pager；reserve 耗尽、file/package cache miss、权限变化和新 commitment 一律回到 pager IPC。本节不授权把 MM/FS/Package Store 策略移入微内核。

以下路径是正式禁止项：

- 相信 payload、caller 填写的 sender/PID/UserId/PackageId 作为安全身份；
- 以 receiver PID、字符串服务名、文件路径或裸地址作为公开 IPC 授权对象；
- 每次调用重新扫描装配图、包 manifest 或完整 grant 图；
- 让 provider 因接到调用而获得 origin 身份，或让 origin 自动继承 provider 的环境权限；
- 通过普通消息伪造 reply、重复消费 ReplyHandle 或在 endpoint epoch 变化后接受旧回复；
- 无界队列、无界嵌套、无界重试、无界 stack pool、无 deadline 的跨边界同步等待；
- 默认跨信任域 shared-mutable memory，或把 kernel object/内核指针映射成所谓 address token；
- 把本地 handle/PID/VA 原值传到另一 workspace/机器；
- 由 IPC 管理服务、PM 或 gateway 绕过 assembler 选择 provider；
- 运行时自动融合服务进程、把普通服务塞入 IC0/IC1、或以性能为由绕过 D72 设备数据面不变量；
- 把 audit、quota、reclaim 或 cancellation 当作可选调试功能而从生产调用契约删除。

### 2.17 进程退出与资源注销事务

进程退出不是一个“释放当前进程槽”的单点 syscall。ScriptOS 把页表机制、内存分配策略、HPA/G 阶段账本和外部资源所有权拆在 SoS 内核、MM、HiveBase 和各资源 provider 中，因此退出本质上是一个由 PM 协调的跨资源域事务。

这里需要同时保留两个看起来容易冲突的结论：

- 进程退出不需要 PM 做“是否允许退出”的策略审批；PM 只能拒绝伪造、越权或与当前状态不符的请求，不能要求普通进程继续运行。
- 进程不能绕过 PM 直接完成全部销毁；PM 是资源注销事务的唯一协调者，内核只做停止执行、映射机制和最终销毁。

服务的优雅停止是另一个上层协议：assembler 或持有相应 ProcessHandle rights 的控制者先调用 `RequestStop(deadline)`，provider 停止接收新工作、排空必要事务并保存状态，然后由进程自身申明退出。一旦退出申明提交，该进程就不再获得用户态执行机会，不能把“退出后再做清理”当成可依赖路径。

#### 2.17.1 状态机与提交点

```text
Draft
  -> Prepared          # executable/namespace/grants/mappings sealed
  -> Live              # kernel StartCommit，首线程可以进入 Ready
  -> ExitPending       # kernel freeze commit
  -> Reclaiming        # PM resource-reclaim transaction
  -> Finalizing        # reclaim receipts complete
  -> Completed         # kernel finalization + completion fact
```

`Draft -> Prepared -> Live` 的启动事务由 §2.18 定义；D90 的退出事务从 `Live -> ExitPending` 开始。`Live` 只表示进程实例已经提交且尚未进入退出事务，不表示某个线程正在 CPU 上运行。`Running`、`Ready` 和 `Blocked` 只属于线程调度状态，不能再作为进程生命周期状态。

一次退出事务由 `(ProcessId, ExitOperationId)` 唯一标识，并绑定当时的 ExecutionContext、HandleTable epoch 与 lifecycle attachment snapshot。该 snapshot 只用于回收/审计，不能重新授权。`ProcessId` 本身就是包含 workspace/boot generation 和内部进程槽 generation 的不透明实例身份，绝不等于可复用的裸 slot 整数。不允许调用方在 payload 里自填身份作为权威。状态只能单向前进，所有跨服务命令都必须以 ExitOperationId 幂等；重复声明、重复回收或重复最终提交只能返回已有状态/结果，不能再释放一次资源。

1. **freeze commit**：进程调用内核介导的 `process_exit_declare(status)`。内核从当前执行上下文取得真实 ProcessId，原子停止该进程全部线程，固定 status/cause/时间/当时 grant snapshot，然后通过 D86 的内核保留生命周期通路向 PM 投递不可伪造的 `TerminationFact`。在该提交点之前，禁止回收任何会影响进程继续执行的资源。
2. **reclaim commit**：PM 把进程置为 `Reclaiming`，根据该进程的资源所有者集合执行注销。每个参与者以同一 ExitOperationId 返回结构化 reclaim receipt；PM 在必要 receipt 齐全前不得宣告完成。
3. **finalize commit**：PM 持回收结果请求内核最终销毁。内核再次校验进程仍是同一 ProcessId/ExitOperationId 的不可运行实例，销毁 VS 页表根、线程、调度上下文、内核 IPC 队列和进程槽机制状态，产生 `FinalizedFact`。进程槽在此提交点之前禁止复用；之后即使复用 slot，也必须使用新 generation 的 ProcessId，旧事务重试只能命中旧 tombstone/最终结果，不能命中新进程。
4. **completion publication**：PM 把 TerminationFact、reclaim outcome 和 FinalizedFact 合并记入 ProcessSnapshot/DeathJournal，发布最终 `CompletionRecord`。assembler 消费该事实执行 provider withdraw/rebind/restart，但不参与页、帧或进程槽释放。

`TerminationFact` 与 `CompletionRecord` 不是两个可竞争的死亡权威：前者是内核对“已不再执行”的不可变事实，后者是 PM 对“资源注销和机制销毁已完成”的聚合结果。外部 wait 语义后续必须明确等待哪个阶段，不能再用单 watcher PID 暗示两者等价。

#### 2.17.2 事务原子性与并发边界

这个事务不是可以将已释放的页、DMA lease 和 endpoint 全部倒放回去的全局 rollback transaction，而是一个只能前进的 monotonic teardown transaction。这里的“原子”指明确提交点之间不暴露非法状态：

- freeze commit 前进程处于 Live，任何可影响它执行的资源都不得被回收；freeze commit 后进程永不恢复为 Live。
- 已成功回收的资源不在失败时回滚；事务留在 ReclaimPending，对未完步骤幂等前进。
- 必要 reclaim receipt 不全时不得 finalize；finalize 失败或回复丢失时，用同一 ExitOperationId 重试并取回同一 FinalizedFact。
- CompletionRecord 只能引用已提交的 TerminationFact/reclaim receipts/FinalizedFact，不能由 PM 根据“大概已清理”自行合成成功。

资源创建与退出并发是最容易漏回收的窗口。所有 process-scoped 资源都必须使用已有 typed handle/映射机制在进程生命周期表中安装一条 attachment，至少绑定 resource domain/reclaim endpoint、owner/scope、ProcessId 和 lifecycle epoch。内核只保存完成注销所需的机制元数据，不理解资源内容或回收策略。无法用普通 typed handle/映射表达的 process-scoped 对象，也必须通过同一内核机制安装 lifecycle attachment；禁止存在只记在 provider 私有表中、退出时无法枚举的孤立资源。

provider 可以先准备尚未发布的局部对象，但只有在内核中安装 handle/attachment 成功后才能把它交给进程。attachment install 与 freeze 使用同一 ProcessId/lifecycle epoch 线性化门：如果 install 先提交，它必须出现在退出的 attachment snapshot 中；如果 freeze 先提交，install 返回 `ProcessExiting`，provider 撤销尚未发布的局部效果。禁止先向进程返回资源、稍后再异步登记 cleanup participant。

freeze commit 会关闭 lifecycle epoch 的新 attachment 提交门，并固定一份只读 attachment snapshot 供 PM 编排注销。安装临界区必须有界且不执行 provider 业务代码；因此 freeze 只需与短小的机制提交线性化，不必持锁等待任意用户态资源创建。

assembler 可以在 TerminationFact 后立即规划 withdraw/restart，但新 provider 只能在旧 endpoint epoch 已关闭后对外发布；如果 StateBinding、DeviceLease 或其他对象要求单写权威，新实例必须等待对应旧 lease 的 reclaim receipt，不能仅凭“旧进程已停止”就形成两个写入权威。

#### 2.17.3 分层资源权威

| 层/服务 | 退出事务中持有的权威 | 明确不做 |
|---|---|---|
| PM | 进程生命周期状态、ExitOperationId、资源注销协调、receipt 集合、CompletionRecord | 不修改 MM bitmap/页策略，不直接编辑页表，不选择 restart/provider 策略 |
| SoS 微内核 | 原子停止线程、可信 TerminationFact、handle/mapping lifecycle attachment 线性化、GVA→GPA 映射机制、最终销毁 | 不决定回收/换出策略，不解析资源内容、包或 provider 依赖 |
| MM | 进程区块/页对象/映射账本、回收序与保留/丢弃策略 | 不直接修改 satp PTE，不自行销毁进程身份 |
| HiveBase-H | HPA 帧、G 阶段映射、workspace 物理内存/容量账本 | 不理解进程包、argv、endpoint 或应用退出策略 |
| IPC/driver/FS/其他 provider | 各自 endpoint、buffer、DMA pin/IOMMU domain、lease 和会话引用账本 | 不接受普通进程伪造的“代他人回收”请求 |
| assembler | 基于 AssemblyRevision 处理依赖撤出、重绑定和重启策略 | 不是资源回收协调者，不释放进程页或内核对象 |

PM 必须能在不广播扫描全部服务的前提下找到该进程的生命周期资源所有者。MM/IPC 等必需 attachment 在进程创建提交时安装，动态资源在 handle/映射发布时安装。freeze 后 PM 从只读 attachment snapshot 得到有界 resource domain/reclaim endpoint 集合；每个 provider 继续保有该域内的逐对象账本，PM 不复制第二份 allocation ledger。所有 reclaim 命令都必须验证 PM 的 lifecycle authority 和目标 ProcessId/ExitOperationId，禁止按裸 PID 或全局广播注销。

#### 2.17.4 回收顺序和资源作用域

正常顺序为：

1. freeze commit 保证所有线程不可运行；
2. IPC 管理机制关闭该进程拥有的 endpoint，停止新调用，对无法完成的 in-flight call 返回结构化 provider termination error；
3. driver 撤销 device lease，停止 DMA，解除 IOMMU/pin 或完成 bounce buffer 归还；
4. 共享内存/文件/设备 provider 释放借用或所有权引用；
5. MM 请求内核撤销该进程的 GVA→GPA 映射，回收匿名私有页、stack 和进程私有 buffer，降低共享/package object 的映射引用；
6. HiveBase 根据 workspace capacity/reservation 策略，决定对应 HPA 是留在 workspace 已分配空闲池，还是归还全局帧池；
7. receipt 齐全后才允许 finalize commit。

给子进程分配资源的调用者不等于资源 owner。PM/assembler 可以代为请求分配，但 MM 和资源 provider 记录的 owner/charge subject 必须是目标 ProcessInstance 或经明确声明的更长作用域，不能默认记到 PM。否则 PM 只能按应用名写特例释放路径，无法做可恢复、可审计的通用回收。

资源注销必须服从真实作用域：

- 匿名页、stack、进程私有 buffer 等 ProcessInstance-scoped 资源在该事务中回收；
- 借入的 SharedRegion/Buffer/File/Directory 只撤销当前借用引用，不销毁真实 owner 的对象；
- package 代码/资源页只移除当前映射引用，不删除 Package Store 中的不可变对象；
- `/safe` 与 `/data` 是持久作用域，进程退出不得删除其内容；
- `/tmp` 属于 PackageInstance activation，只在 activation withdraw/rollback 或重激活时按 D74 清理，不因任意单进程退出而删除。

#### 2.17.5 fault、强制终止与失败恢复

正常退出、致命 fault 和强制终止只能有一套退出事务：区别只在 freeze commit 的 cause/status/actor，后续都进入同一 `Reclaiming -> Finalizing -> Completed`。fault 由内核先停止并投递 TerminationFact；强制终止只能由持有对应 ProcessHandle rights 的主体发起，PM 验证后请求内核 freeze。不允许通过清除 watcher 使“协议退出”消失于可信死亡事实之外。

任一必要资源服务暂时不可用时，进程保持不可运行的 `ReclaimPending`：PM 在 D86 有界预算内重试或按 BootServiceSet 恢复必需 root role，但不得把超时、断链或 `0 blocks` 当成回收完成证明。资源状态无法重建、receipt 不全或回收预算耗尽时，workspace generation 必须进入 unhealthy/recovery，不能复用进程槽或将未确认页重新分配。

PM 死亡时不存在另一个普通进程接管该事务；按 D81 由内核/HiveBase 将整个 workspace generation 置为不可信并重启，再依据 workspace/G 阶段权威账本统一回收。这是 PM 作为 generation 生命周期根的必然结果，也避免再增加一套互相备份的进程管理权威。

#### 2.17.6 现有 POC 的保留与取代关系

当前 `CMD_EXIT_REQUEST -> IPC dereg -> dependent withdraw -> MM reclaim -> exit grant -> process_exit` 证明了“注销先于最终销毁”和“MM 按 owner 回收”的机制可行性，这两点保留。但以下都是迁移期实现，不是目标契约：

- 进程用普通 IPC 发请求、等 PM 回复后再调 `process_exit`；
- 正常退出前清 watcher，使正常退出不产生可信 TerminationFact；
- PM 同步解释 provider 依赖并逐个等待 dependent withdraw ack；
- PM 为子进程申请内存时把 owner 记到自己，再通过应用专用分支手工释放；
- MM 已死或 reclaim 失败时跳过回收并继续宣告退出完成。

D90 保留 D43 的“内核产生死亡机制事实、PM 管生命周期、assembler 管恢复策略”，但取代 D43/POC 中正常退出清 watcher、PM 同步编排依赖和进程获准后再自退的具体协议。

### 2.18 双轨一等执行 ABI、启动事务与装载契约（D92）

这一节同时回答三件事：ScriptOS 执行什么格式、一个执行对象怎样从装配图变成可调度进程，以及二进制能够声明什么、不能决定什么。三者不能拆开各自实现，否则很容易重新出现“文件路径选镜像、loader 临时找依赖、PM 先运行再补授权”的多重权威。

#### 2.18.1 Native ELF 与 WASM 都是一等公民

ScriptOS 正式采用双轨执行模型。`ScriptOS Native ELF` 和 `WASM Component` 都可以成为普通 action、用户应用、系统服务或资源服务的正式 `ExecutableObject`，具有相同的 package、assembly、namespace、CAP、IPC、审计、资源计费和 D90 生命周期地位。格式本身不产生信任等级：Native ELF 不因直接执行机器码获得 SYSTEM、MMIO、DMA、裸资源或更宽 CAP；WASM 也不因线性内存边界省略独立 ProcessId、地址空间或退出事务。Native 的 VU→VS 边界由 §2.24 / D110 的 exact KernelABIRevision 与三类逻辑 trap 固定；WASM adapter 使用同一 handles/服务语义，不建立第二套系统调用模型。

| 术语 | 含义 | 权威地位 |
|---|---|---|
| ScriptOS Native ELF | 目标 ISA 机器码，遵守 ScriptOS Native ABI、ELF 装载与 capability 边界 | 一等公民；同一入口存在合规机器原生变体时默认优先 |
| WASM Component | Component Model/WIT 描述的可移植应用对象 | 一等公民；可移植、跨 ISA、受控 runtime 路径 |
| WASM Core module | `wasm32v1-none` 等 Core Wasm 对象 | bring-up、底层模块和 VERIFY 可用；不等于完整应用 ABI |
| Linux ELF | 依赖 Linux UAPI、initial stack、syscall、signal、thread 与 VFS 语义的 ELF | 只进入长期兼容路线；当前不可执行 |

同一 `Entrypoint` 可以由一个包发布多个等价 executable variant，但每个 variant 必须声明相同的 `EntryContractId`，不能只因为名字相同就认为行为相同。assembler 在生成 `AssemblyRevision` 时按以下默认顺序选择一次：

1. 当前 ISA 存在经 Package Store 校验、满足 entry contract、依赖、ABI 和 workspace policy 的 Native ELF 时，选择 Native ELF；
2. 不存在合规 native variant，或者 assembly policy 明确要求可移植/跨 ISA/WASM runtime profile 时，选择 WASM；
3. 将选中的 object、runtime/loader、依赖、namespace 和初始 grants 一并锁入 PackageInstance、ActionHandle 与后续启动事务。

选择结果不是启动时的“fallback 顺序”。Native 启动失败后禁止在同一个 LaunchOperation 中静默改跑 WASM，反之亦然；这会改变代码身份、性能、故障原因和审计事实。需要改选格式时必须由 assembler 生成新的 AssemblyRevision 或新的显式 LaunchOperation。一个包可以只提供 Native、只提供 WASM，或同时提供两者；“一等公民”表示两条路径都有完整契约，不表示所有包必须双发。

machine generation、workspace boot generation、SoS kernel、WASM runtime 和最小启动服务天然依赖 ISA 原生可信链。Rust custom target 一旦能够稳定生成满足本节约束的系统二进制，ScriptOS 自有系统程序和同时提供双变体的普通入口都默认优先 Native ELF。WASM 保留为正式路径，而不是 native 失败后的临时兜底。

#### 2.18.2 ExecutableObject 声明需求，AssemblyRevision 固定结果

`ExecutableObject` 仍是 PackageRevision 的内容特征，不增加第二套包实体。manifest 对每个 executable variant 至少固定：

```text
ExecutableObject
├── ObjectHash
├── Format                  WasmComponent | WasmCore | NativeElf
├── TargetProfile           exact versioned ISA/WASM profile
├── EntryContractId
├── Entrypoint
├── RequiredFeatureSet
├── AbiRequirement          Native/WIT/Startup ABI requirement
├── DependencyRequirements
├── RuntimeBinding          exact runtime/loader requirement
└── DerivedArtifactPolicy   validation/AOT/load cache policy
```

二进制和 package manifest 负责声明“我需要什么”；assembler 负责在当前 workspace 中选择“这次实际绑定什么”。对象格式、目标 profile、runtime/loader 和依赖都必须来自经 Package Store 校验的声明，再由 assembler 固定到 `AssemblyRevision`。禁止根据扩展名、magic、ELF `EI_OSABI`、导出函数名、环境变量或调用者 payload 猜测执行 ABI。

`ActionHandle` 固定的不是一个路径或一段 bytes，而是：

```text
(AssemblyRevision,
 PackageInstance,
 Entrypoint,
 ExecutableObject,
 RuntimeOrLoader,
 ExactDependencyBindings,
 NamespaceRevision,
 InitialGrantPolicy)
```

因此 `/bin/<alias>` lookup 与真正 launch 之间即使发生包更新，已经签发的 handle 仍指向原来的完整闭包；已运行进程也不会被隐式换掉 `/app`、`/deps`、runtime 或 Native 共享对象。

#### 2.18.3 exec、启动事务和唯一提交点

ScriptOS `exec` 的原生语义不是 POSIX `execve` 的“原地替换当前进程映像”，而是向 assembler 提交一个受权的 `LaunchOperation`。shell 的前台执行、服务激活和应用持有 spawn capability 后的子进程创建都复用这条路径；调用方不能自行把 workspace 可写 bytes 映射成可执行页，也不能绕过 assembler 指定任意 loader。

启动不是 PM 填字段的 create syscall，而是一条由五个权威协作完成的事务链：

| 权威 | 只负责 |
|---|---|
| assembler | Action、PackageRevision、依赖闭包、namespace、初始授权和执行格式 |
| Package Store | 经校验的不可变 code object 与内容身份 |
| loader | 根据 exact NativeLoadPlan 装载/重定位并关闭写窗口 |
| SYSTEM MM | 随机虚拟布局、MappingRecord、首栈、commitment 和 PagerBinding |
| SoS kernel | 校验 capability/映射/PC/SP/W^X/代际并原子发布机制对象 |
| PM | 提交许可、观察生命周期、记录死亡事实并协调回收；不能改变启动内容 |

这里仅需要两种启动能力，不建立通用 `KernelPermit`：

```text
LaunchAuthority                         # 长期、可撤销、受 scope 约束
├── AuthorityId + Generation
├── IssuerClass = WorkspaceAssembler | BootServiceSet
├── WorkspaceGeneration + UserScope
├── AllowedExecutionClasses / ABI revisions
├── RevocationEpoch
└── bounded draft/resource budget

StartPermit                             # 一次、线性、只能 Move
├── LaunchOperationId
├── LaunchAuthorityGeneration
├── ProcessId + LifecycleEpoch
├── AssemblyRevision + PackageInstance
├── InitialLayoutSeal
├── InitialThreadPlan
├── InitialHandleStaging
└── PermitState
```

普通 assembler 持有 workspace-scoped `LaunchAuthority`；BootServiceSet 使用同一
类型但 scope 进一步绑定 `BootGeneration + RootRoleOrdinal + RootImagePlanDigest +
exact initial grants`。内核不保存“哪个 PID 是 assembler”的角色表。`StartPermit`
不能 Duplicate/Delegate/Borrow，只能在 assembler 与 PM 之间 Move；Commit 前 Close
等价于 abort，Commit 后 Close 只释放观察权。PublicationPermit、FinalizePermit、
FaultReply 等其他一次性对象必须使用各自 type/schema，禁止多个 arena 以同一个
`KernelPermit` raw type 产生碰撞或错型调用。

assembler 的控制面与 AddressSpace 内部状态分别推进：

```text
LaunchOperation: Requested -> Resolved -> AddressSpaceBuilt
                              -> DraftAllocated -> Prepared -> StartCommitted

AddressSpace: Building -> InitialLayoutSealed -> DraftBound
                         -> Live -> Frozen -> Reclaimed
```

`PreparedAddressSpace` 不成为新的公共对象类型；它只是 AddressSpace 的
`InitialLayoutSealed` 内部状态。seal 固定初始 mapping 集合和 pager，不会永久冻结
Live 进程后通过正式 MM 协议建立的新 heap/shared/file mapping。

StartPermit 状态只有一条提交边和一条取消边：

```text
Prepared -> Consuming -> Consumed(StartFact)     # Consuming 后不再允许失败工作
Prepared -> Aborting  -> Aborted(StartFailure)   # Close/取消/authority或seal失效
```

`Consuming/Aborting` 是内核 gate 内的瞬时态，对用户不可观察。错误 target/type、非法
descriptor 或未知 operation 在定位到有效事务以前无副作用返回；一旦有效 permit 的
authority/revocation/mapping/seal 重查失败，则必须走唯一 Aborting 路径并缓存同一
StartFailure，不能留在 Prepared 让调用者用已经失效的布局反复试探。

初始布局与首 Thread 事实必须分开：

```text
InitialLayoutSeal
├── AddressSpaceId + Generation
├── LaunchOperationId + AssemblyRevision
├── NativeLoadPlanDigest + MappingSetDigest
├── CodeObjectBindings
├── PagerBinding + PagerEpoch
├── StartupData/EnvBlock MappingId
├── LayoutRandomizationGeneration + EntropyQuality
└── SealGeneration

InitialThreadPlan                       # StartPermit 内部记录，不是 handle
├── EntryMappingId + EntryOffset
├── StackReservationId + InitialSpOffset
├── TlsMappingId / TlsOffset
└── ExecutionClass
```

入口和栈使用 `MappingId + offset`，而不是相信裸 PC/SP。SYSTEM MM 可以在 ProcessId
尚未分配时先把栈归属到 `(AddressSpaceId, LaunchOperationId,
StackReservationId)`；`StartPrepare` 成功时再原子绑定到
`(ProcessId, ThreadId, LifecycleEpoch)`。

正常启动顺序为：

1. assembler 收到绑定 ActionHandle 的受权请求并分配 LaunchOperationId；此时没有 ProcessId；
2. assembler 固定 executable/runtime/deps、namespace、EnvView 和 initial grants；
3. SYSTEM MM 建立随机布局与首栈，loader 完成 eager relocation、RELRO、W^X 和
   I-cache 同步，AddressSpace 进入 `InitialLayoutSealed`；
4. `StartPrepare(LaunchAuthority, Move(AddressSpace))` 从 authority scope 派生
   User/Workspace 身份，分配 Draft ProcessId 与初始 ThreadId，返回私有
   ProcessHandle 和线性 StartPermit；调用者不能在 payload 中自报这些身份；
5. `StartStageHandles(StartPermit)` 分批 staging InitialHandleTable，只接受 exact
   generation 的 Move 与受限 Delegate；
6. `StartCommit(StartPermit)` 完成唯一线性化，Process 进入 Live，初始 Thread 进入
   Ready，并返回缓存的 StartFact。

StartPrepare 返回的 ProcessHandle 仍是同一种 generational ProcessHandle，不新增
DraftProcessHandle；但是 Draft 状态下只有私有查询/取消语义，service registry 和普通
观察者不得在 StartCommit 前获得它。所有可能失败的容量工作必须在 Commit 前完成：
Process/Thread/handle slots、ready-queue 节点、StartFact 槽和 lifecycle attachment
全部预留。StartCommit 不能调用用户态服务或临时分配内存。

`StartCommit` 在同一个 per-Process authority/lifecycle gate 中：

1. 重查 LaunchAuthority/permit generation、revocation/deadline、LaunchOperation、
   AssemblyRevision、ABI、AddressSpace/seal、PagerBinding 和全部 staged grants；
2. 把 permit 从 `Prepared` 置为内部 `Consuming`，安装尚不可见的目标 HandleTable，
   绑定 immutable ExecutionContext、AddressSpace 和初始 Thread；
3. 校验 entry 位于当前 RX executable MappingRecord，SP 位于同代 RW+NX 栈且满足
   ABI 对齐，guard 未映射，所有 code page 已 seal，整个 AddressSpace 不存在 W+X；
4. 以 `Process Prepared -> Live` 作为唯一对外线性化点，同时发布初始 handles，
   令 Thread `New -> Ready` 并进入已经预留的调度节点；
5. 把 permit 置为 `Consumed`，生成绑定 ExecutionContext digest、InitialGrantDigest、
   InitialLayoutSeal digest 和提交序号的 StartFact。

当前授权事实始终是 Process 的 live HandleTable。`InitialGrantDigest` 只是 StartFact
中的启动审计事实，不建立可传递、会随动态 handle 变化而过期的 GrantSnapshot
授权对象。ExecutionContext 是 Process 的 immutable 内部记录，也不需要独立
capability。重复提交同一 permit 返回缓存的 StartFact；其他 permit 命中同一
lifecycle epoch 返回 `AlreadyCompleted/StalePermit`，不能启动第二次。

`Requested/Resolved/AddressSpaceBuilt` 在 StartPrepare 前失败时没有 ProcessId，由
MM 回收未绑定 AddressSpace/stack。StartPrepare 成功后，专属于本次启动的
AddressSpace、stack、页表和 code mapping 已不可返还给 assembler；取消、seal 失效
或 Commit 拒绝都以同一 ProcessId 进入
`StartFailed -> Reclaiming -> Completed`。InitialHandleTable 的 Move source 则必须
从 Escrowed 恢复 exact raw handle/slot/generation；Delegate release 新增 reference，
目标 reserved slot 从未可见。abort 以 LaunchOperationId 幂等。StartCommit 之后的
runtime/WASM 初始化失败属于 Live 进程的 `InitializationFailed`，只走 D90，不能
倒退为“从未启动”或返还已经发布的 handles。

#### 2.18.4 进程、线程、入口和服务发布是不同状态机

进程生命周期由 PM 协调、内核强制提交：

```text
Draft -> Prepared -> Live -> ExitPending -> Reclaiming -> Finalizing -> Completed
```

线程调度状态只由微内核管理：

```text
New -> Ready -> Running
Running -> Ready          # preempt/yield
Running -> Blocked        # IPC/wait/page wait
Blocked -> Ready          # wake
New|Ready|Running|Blocked -> Frozen -> Terminated
```

进程可以有多个线程；一个或全部线程处于 `Waiting` 时，进程仍然是 `Live`。历史 POC 的 `ProcState::{Running, Blocked, Exited}` 曾把进程生命周期和线程调度混在一起，而且可能在所有映射尚未完成时先标记 Running。CORE-1 已删除这组混合状态并建立独立 Process/Thread 表。

##### LIFE-1 当前实现切片：旧五对象机制与 D113 迁移债务

`sos-kernel::lifecycle` 已把 `Draft -> Prepared -> Live` 和 D90 的
`Live|StartFailed -> ExitPending -> Reclaiming -> Completed` 收成同一个
host-testable authority gate。`declare_exit_with_waits` 在 freeze 提交点把该
Process 的 bound WaitCore waiter 以 ProcessFrozen 终结，Waiting Thread 不会
进入 ready queue。内核分配 Process 槽并绑定 ProcessId；Assembler 或
BootServiceSet 才能密封内部 `KernelPermit`；提交点一次发布旧命名的 GrantSnapshot、
ExecutionContext、AddressSpace 令牌、首 Thread 和已经 staging 的
InitialHandleTable，并盖章 `StartFact`。失败保持 Prepared 或进入 `StartFailed`，
不把槽退回 Vacant，也不把 Thread 标 Ready。freeze commit 固定不可变
`TerminationFact` 和只读 attachment snapshot，关闭 live attachment 门，并把该
Process 的全部 Thread 置 Frozen；未发布 Prepare 必须先 abort。Live 之后的动态
handle 经同一 gate 安装：install 先提交则进入 freeze snapshot，freeze 先提交则
返回 `ProcessExiting`。PM 侧 reclaim 目前记录内核机制域（HandleTable、AddressSpace）以及按需的 IPC
域幂等 receipt：Live provider 在第一次 Endpoint 发布后调用
`require_ipc_reclaim`，freeze 固定该需求；`IpcAuthority::provider_died` 成功后
才允许记录 `ReclaimDomain::Ipc`。receipt 齐全后 finalize 才 `close_all`、释放
Thread 槽、回收 StartPermit 槽，并以新 generation 复用 Process 槽，旧 ProcessId
只命中 tombstone 上的 `CompletionRecord`。这套五对象/通用 KernelPermit 只证明
原子 staging 与 D90 gate，必须按 D113 收缩为 Process 内部 identity+HandleTable、
typed StartPermit 与审计 digest 后才可进入正式 ABI。这仍不是生产路径：POC
`create_process`/`exit_process` 继续立即装配或销毁根/queue/初始 Thread。内核
不得把 well-known PID 或镜像地址编成 BootServiceSet `ExecutionContext`，也不得
在 freeze 后自行签发 MM/IPC reclaim receipt；那两条路径分别属于 BOOT-1 与 PM
协调的 D90 reclaim。

入口由 manifest 显式声明行为，不靠包类别或文件名猜测：

| 入口 | 执行语义 |
|---|---|
| command | 运行一次，返回或 trap 后进入 D90；通常由前台调用者等待 CompletionRecord |
| service | 初始化完成后显式提交 Ready，随后才允许发布 endpoint；停止时先 Draining，再进入 D90 |
| library/component | 只能作为 RuntimeCode/content dependency 使用，不能直接从 `/bin` 启动 |

服务端点还有独立的 `Private -> Published -> Draining -> Withdrawn` 状态。`Live` 只说明进程已经开始执行，不代表服务已经 Ready，也不代表 endpoint 已 Published。系统对外区分：

- `Started`：StartCommit 已发生；
- `Ready`：应用/服务显式完成初始化；
- `Completed`：D90 已完成资源注销、finalize 和 CompletionRecord 发布。

#### 2.18.5 WASM 的正式 ABI 与执行状态

WASM 正式应用 profile 面向 Component Model、WIT 和 `wasm32-wasip2`；`wasm32v1-none`/Core Wasm 用于 bring-up、低层模块和 VERIFY。engine 是 assembler 锁定的可替换 runtime binding，不进入应用身份：早期可以用 no_std Core engine 验证真实 Rust target 产物，正式 Component 路径必须提供对应 component/WIT runtime。手写 MVP fixture 只能证明基础解释机制，不能声明 WASI 或 Component 兼容。

一个 WASM 应用实例对应一个 ScriptOS ProcessId 和独立地址空间。runtime 作为 exact `/deps` RuntimeCode 进入该进程的 trust closure，每个实例拥有私有 Store、linear memory、table 和 host context；禁止默认把多个互不信任应用塞进共享 runtime 进程。只有 AssemblyRevision 显式声明 D88 同信任域 combined provider 时才允许合并故障域和 CAP。

WASM runtime 内部状态不写进 PM 的进程枚举：

```text
RuntimeBoot
  -> Instantiating
  -> Invokable
  -> Executing
Executing <-> HostCallWait
Executing -> Yielded -> Executing
Executing -> Returned | Trapped
```

WASM 实例化可能执行 module start function、调用 import、产生外部副作用并 trap，因此不能在一个“尚未启动、以后可以假装不存在”的 draft 中运行不可信组件代码。正确顺序是先对已经完整装配的 runtime 进程执行 StartCommit，再由 runtime 实例化 component/module。实例化失败产生 `InitializationFailed`/WasmTrap 并进入 D90，不回滚为“从未启动”。服务只有在实例化和自身初始化成功后才能提交 Ready。

WIT resource handle 只是 WASM 世界中的类型表示，不自动成为 capability。adapter 必须把它绑定到当前进程持有的 generational typed handle，并在每次 host call 中保留 D82–D89 的 origin、deadline、delegation、charge、cancellation 和 audit。目录、网络、时钟、随机源、设备、stdio 和 preopen 都不得作为 ambient authority 绕过 assembler 初始授权；WASI `random.get` 必须绑定 §2.23 的 RandomInterface，无 endpoint 或 DegradedNoEntropy 时返回结构化失败，禁止 runtime 自造 fallback PRNG。

CPU 公平性由微内核时间片抢占保证；runtime fuel/checkpoint 只负责 guest 指令预算、可取消执行和确定性测试，不能替代 kernel scheduling。`HostCallWait` 映射为真实 IPC/wait 阻塞，超时与取消由调用上下文处理，不能指望 fuel 唤醒阻塞 host call。

#### 2.18.6 Native ELF、`/app`、`/deps` 与 NativeLoadPlan

ScriptOS Native ELF 是正式一等执行格式。Rust custom target、SDK 和 linker policy 由项目自己定义；研究型项目不承担旧 ABI 兼容，但每个不可变 PackageRevision 必须锁定生成它时的完整闭包：

```text
Architecture / ISA feature set
Rust toolchain revision
Custom target spec hash
ScriptOS Native ABI revision
KernelABIRevision / TrapAbiClass
Startup ABI revision
Link/load policy revision
```

主 executable 位于当前 PackageInstance 的 `/app` 投影；直接 RuntimeCode dependency 通过 `/deps/<alias>` 投影。`/deps` 只显示 consumer 直接声明并获 export 的内容，传递依赖仍由 assembler 的 exact binding graph 私下提供给 loader。文件树可见性不是执行授权：普通 read grant 不能自行 `mmap(PROT_EXEC)`，只有 ActionHandle 锁定的 load plan 可以请求从 sealed object 建立 RX 映射。

正式 Native 对象使用位置无关形态：主程序为 `ET_DYN` PIE，进程内依赖为 `ET_DYN` PIC；禁止 text relocation、长期 RWX 和未声明的 executable mapping。RuntimeCode 一旦映射到同一地址空间，就共享宿主 ProcessId、CAP、safe、审计身份和 fault domain。不可信插件或需要独立授权的组件必须成为 provider process，通过 typed IPC 交互。

Native ELF 从安装到执行的正常路径为：

1. Package Store 在 quarantine/promote 阶段解析每个 ELF，校验 ELF header、program headers、entry、segment bounds/alignment、R/W/X、TLS、BSS、RELRO、dynamic section、symbol/version table 和 relocation policy；
2. Package Store 生成规范化、sealed 的单对象 ELF metadata；原始 ELF 仍是不可变权威；
3. assembler 根据当前 AssemblyRevision 解析每个依赖槽位到 exact PackageRevision/RuntimeCode export，不在运行期按路径或 SONAME 搜索；
4. Package Store 按 assembler 给出的 exact binding graph 物化并 seal `NativeLoadPlan`，但不能自行改选版本或 provider；
5. 启动事务在 Draft 进程中按 plan 映射主 ELF 和完整依赖闭包，写入进程私有 GOT/TLS/data，执行 eager relocation，随后 revoke write、完成 RELRO 和 RX/RO/RW 最终权限；
6. 所有映射、StartupBlock、初始 handles 和首线程 entry 上下文固定后才允许 StartCommit。

`NativeLoadPlan` 是从 ELF 和 AssemblyRevision 派生的装载权威，至少固定：

```text
NativeLoadPlan
├── RootElfObjectHash
├── MemberElfObjectHashes
├── DependencyEdgeBindings
├── PlacementConstraints
├── SegmentMappingsAndFinalPermissions
├── EntryRva
├── RelocationBindings
├── GotPltInitialization
├── TlsLayout
├── RelroRanges
├── KernelABIRevision
├── TrapAbiClass
├── StartupAbiId
├── LoaderPolicyRevision
└── SourceAssemblyRevision
```

每个成员内部仍保持 ELF `PT_LOAD.p_vaddr` 的相对关系；不同 ELF 之间的布局不是由各自 header 天然给出的。NativeLoadPlan 只固定对齐、重定位范围和必要 placement constraints，SYSTEM MM 在每个 AddressSpace 中生成 `ResolvedNativeLayout`：

```text
actual address = per-process randomized object base + segment offset
```

调用跳转正确性来自确定的 symbol binding 和 relocation，不是简单把库“放得足够近”。group/member placement 由 SYSTEM MM 按进程独立随机化；无 approved entropy 时只能在 InitialLayoutSeal 中显式记录 DegradedNoEntropy，不能把确定性 base 冒充安全状态或永久 ABI。纯 PIC RX 页可以跨进程共享，GOT、TLS、可写数据和需要 base relocation 的页保持进程私有。

#### 2.18.7 Native 依赖版本、符号绑定和多版本

ELF 可以而且必须声明需求，最终结果仍由系统装配。这里要分开四个经常被压成一个“版本号”的概念：

| 维度 | 例子 | 作用 |
|---|---|---|
| PackageVersion | `render@1.4.2` | provider 的发布版本 |
| VersionConstraint | `>=1.3.0,<2.0.0` | consumer 可接受的包版本集合 |
| AbiContractId | `script.render.native/3` | 调用约定、数据布局和导出契约 |
| PackageRevision | 内容 hash | assembler 最终选中的不可变构建 |

前三者写入 ELF/manifest 的 requirement；第四项通常由 assembler 选择，但 ELF 也可以用 `RevisionPin` 要求精确构建。pin 仍然只是约束：系统要么绑定该 revision，要么报告依赖不可满足，ELF 自己不能完成选择。

标准 `DT_NEEDED` 保留为 ELF 链接槽位和局部 SONAME，标准 symbol version table 保留逐符号 ABI 需求；ScriptOS 的 `NT_SOS_IMPORTS` 为每个槽位补充完整约束：

```text
ImportRequirement
├── DependencySlotId
├── ProviderId
├── PackageVersionConstraint
├── AbiContractId
├── DtNeededOrdinal
├── SymbolVersionSetDigest
├── OptionalRevisionPin
└── RequirementFlags
```

assembler 只能选择同时满足以下条件的候选：

```text
ProviderId matches
and PackageVersion satisfies VersionConstraint
and AbiContractId matches
and every required symbol version exists
and target/toolchain/load policy is compatible
and workspace policy allows the binding
and RevisionPin matches when present
```

选择失败必须在 `Resolved` 之前返回 `DependencyVersionUnsatisfied`、`AbiContractMismatch`、`RequiredSymbolVersionMissing`、`RevisionPinUnavailable` 或 `DependencyPolicyDenied`，不能留到第一次函数调用时才失败。

符号解析按依赖边而不是进程全局模糊搜索：先查当前 ELF 自身，再查该 ELF 声明的 exact direct bindings；consumer 若直接使用一个符号，就必须直接声明依赖。这样 `A@1.1` 和 `A@1.2` 可以在同一进程的不同依赖分支并存，不因相同 SONAME/符号名互相截获。第一阶段正式禁止 `LD_LIBRARY_PATH`、`LD_PRELOAD`、以 `RPATH/RUNPATH` 选择包、lazy binding、隐式 symbol interposition 和任意 `dlopen`。将来若引入 live dynamic load，必须单独定义 assembler 授权、attachment、版本更新和失败原子性，不能复用 Linux 环境搜索语义。

ELF 的 Native RuntimeCode requirement 与 Package Manifest 中同一 dependency slot 必须一致；Package Manifest 可以额外声明资源、服务和可选内容依赖，但不能对同一 native slot 给出另一套约束并让系统静默求交集。理想实现由同一构建依赖描述同时生成 manifest 和 ELF note，Package Store 在 promote 时交叉校验，不一致直接拒绝。

Rust 没有稳定的跨编译器 Rust ABI。跨包 RuntimeCode 若暴露稳定 C ABI 或明确版本化的 ScriptOS Native ABI，可以使用版本范围、AbiContractId 和 symbol version；若直接暴露 Rust 类型、trait、泛型布局或 Rust calling convention，则必须精确锁定 Rust toolchain、custom target、AbiContractId 和 provider PackageRevision，否则静态链接进主 ELF。

#### 2.18.8 ScriptOS ELF 扩展规则

ELF 中的信息按三个消费平面划分：section table 服务构建/包工具，program header/dynamic/note 服务 Package Store 与 LoadPlan，运行中进程只消费已经解析的 StartupBlock 和 initial handles。section header 可以被 strip，因此任何启动必需信息都不能只存在自定义 section 中。

Native ELF v1 采用最小扩展：

| ELF 位置 | ScriptOS 规则 |
|---|---|
| `EI_OSABI` | 标识 ScriptOS Native ABI；正式数值稳定前可以是明确登记的 provisional 值，但不能单独作为执行权威 |
| `EI_ABIVERSION` | 只表达粗粒度不兼容 ABI epoch；完整身份在 note 中 |
| `e_machine` | 始终表达真实 ISA；RISC-V 使用 `EM_RISCV`，ScriptOS 不是新机器类型 |
| `e_flags` | 保留 processor psABI 语义；v1 不塞 package、permission 或重复 OS 标志 |
| `PT_NOTE`/`SHT_NOTE` | 承载必须由 loader 看见的 `.note.scriptos.*` |
| 普通非 alloc section | 可承载 build/provenance/debug 元数据，但不是启动权威 |
| OS-specific `PT/SHT/DT` 和 flag 范围 | v1 预留；只有标准 ELF 无法表达真实装载语义时才分配 |

一个标准 `PT_NOTE` 至少包含：

- `NT_SOS_ABI`：note schema、NativeAbiId、KernelABIRevision requirement、TrapAbiClass、StartupAbiId、SDK/host interface set、对象角色、link model 和 dependency contract digest；
- `NT_SOS_IMPORTS`：§2.18.7 的 dependency slot、版本、ABI、symbol-version 和 revision-pin requirements。

完整 Package Manifest 不复制进单个 ELF：一个包可能包含多个 ELF/WASM、资源、服务接口和 state schema，`PT_SOS_MANIFEST` 会制造两份包权威。也不定义 `SHT_SOS_CAPABILITY`：ELF 最多声明自己需要某个 interface/ABI，实际 capability 只能由 AssemblyRevision/LaunchOperation policy 通过 StartCommit 安装进当前 HandleTable。任何 ELF 字段、note、section、symbol 或 path 都不能扩大权限。

当前不分配 `PT_SOS_*`、`SHT_SOS_*` 或 `DT_SOS_*`。只有未来出现一种标准 `PT_LOAD/PT_TLS/PT_NOTE/PT_DYNAMIC` 和外部 NativeLoadPlan 都无法表达、且忽略后会破坏装载正确性或安全边界的新行为，才允许通过新 ADR 分配 OS-specific 编号。metadata 使用标准 `PT_NOTE/SHT_NOTE/SHT_PROGBITS` 即可，不因为编号范围存在就创造新类型。

Package Store 对扩展采用 fail-closed：未知 note schema major、未知 mandatory feature、未知 OS-specific program header、未知且 `SHF_ALLOC` 的 loader-critical section 一律拒绝；未知 optional note 字段或非 alloc 诊断 section 可以忽略/保存。note descriptor 使用有界、版本化的确定二进制表，所有 offset/count/length 必须校验，不把 JSON 或不受限对象图放进高信任解析路径。原始 ELF 只在 quarantine/promote 阶段深解析，启动时使用已经规范化、sealed 的 metadata/NativeLoadPlan，微内核永远不解析 ELF。

`PT_DYNAMIC` 可以继续使用标准 `DT_NEEDED`、`DT_SONAME`、`DT_RELA/DT_RELR`、symbol versions 和 eager binding 标志，但 `DT_NEEDED/SONAME` 只是局部链接身份，不是 PackageId；`RPATH/RUNPATH` 不参与装配。Native ELF v1 拒绝 `PT_INTERP`，loader 由 assembler 锁定，不允许 ELF 内路径选择另一个解释器。

#### 2.18.9 派生产物不是新的二进制权威

Package Store 中的原始 ELF/WASM 对象和 manifest 是持久权威。WASM validator IR、component adapter、预解码、JIT/AOT native image，以及 Native ELF metadata、NativeLoadPlan、预重定位 segment template 都是可驱逐派生物，必须记录原始对象 hash、生成器/runtime/loader revision、target、feature/ABI、AssemblyRevision 或 dependency-closure hash 和 compile/load policy revision。

派生代码只有在生成者受信、校验完成、write 权撤销并 seal 后才能 RX 映射。cache miss、驱逐或校验失败只能重新生成，或者回到该 executable profile 明确允许的解释执行；不能把派生 native bytes 反向提升为新的 PackageRevision 身份。JIT 若存在必须遵守 write -> seal -> execute，禁止长期 RWX；AOT/JIT/load-plan 生成组件也不能因能生成机器码而获得包选择、CAP 扩权或任意进程映射权。

#### 2.18.10 Linux ELF、当前 POC 与取代关系

Package Store 可以把 Linux ELF 当普通不可变 bytes/resource 保存，但不得把它 promote 为当前 ScriptOS Entrypoint。能解析 `PT_LOAD`、能生成 flat image、或者 Rust 能编译 `riscv64gc-unknown-linux-musl`，都不等于支持 Linux ABI。重新立项至少要求以下语义形成可测试契约：

- process/thread/task、wait、futex、signal/exception 和 assembler-authoritative exec；
- 4KiB VM/page fault、`mmap`/`mprotect`/`brk`、TLS 和动态 loader；
- fd/open-file-description、目录、poll/epoll、socket、时钟和 Linux initial stack/auxv；
- `/proc`、`/dev`、FHS 合成视图不泄漏其他 workspace/HiveBase 状态；
- Linux PID/`fork/clone/execve` 不取代或绕过 ScriptOS ProcessId、assembler 和 D90；
- foreign syscall/exception route 保留内核盖章 caller、generation、sequence 和防重放回复。

条件满足后，Linux 语义仍由 sandbox 内用户态 personality/libOS 提供；微内核不内置 Linux syscall 表、VFS 或 signal policy。起步范围应从版本化静态 musl profile 开始，再单独决定动态 musl、glibc 和 container。

D92 取代 D91 的“WASM 是普通应用默认、Native ELF 仅实验路径”优先级，但保留 D91 已确认的 WASM 一进程一身份、Component/WIT 方向、派生缓存非权威和 Linux 用户态兼容边界。D92 同时恢复并重构 D19 的“原生优先”方向：现在的原生对象必须是经 Package Store 校验、由 assembler 装配、遵守统一启动/D90 事务的 ScriptOS Native ELF，不是旧 POC 的 flat blob。

当前 `--oformat=binary` 平铺 RISC-V app、固定 VA/argv 区、PM 直接物化镜像，以及手写 131-byte WASM/MVP 解释器只保留 bring-up/VERIFY 证据。它们不能继续定义 Native ELF、WASM、启动 ABI 或 executable selection。实现迁移应先让 single-member NativeLoadPlan 跑通，再扩展多 ELF `/deps`、版本约束和 edge-bound relocation；WASM 则先跑通真实 Rust Core target，再进入正式 Component/WIT profile。两条路径最终都必须经过同一 ActionHandle、LaunchOperation、StartCommit、typed host/service interface 和 D90。

### 2.19 MemoryObject、commitment 与用户态 pager（D93–D98）

这一节解决的不是“把 2MiB block 改成 4KiB block”这么简单。真正需要固定的是：内存的逻辑身份放在哪里、虚拟区间由谁解释、物理页由谁提供、一次 fault 能授权什么，以及 MM 自己死亡或缺页时系统还能不能闭合账本。正常路径和恶意路径必须使用同一组对象与 epoch，不能先实现一个裸地址 pager，再指望后续补权限。

#### 2.19.1 最小对象模型：MemoryObject + MappingRecord

目标模型只增加两个长期逻辑对象，不复制 Linux 的 VMA、匿名页对象、inode page cache 和 `mm_struct` 组合体：

```text
MemoryObject
├── MemoryObjectId + Generation
├── Size
├── Backing
│   ├── Anonymous
│   ├── SealedObject(SealedObjectHandle, exact revision/range)
│   └── FileRevision(FileObjectHandle, RevisionId, exact range)
├── SecurityScope
├── ChargeOwner
├── BackingAuthority
├── Reclaim              DropAndReload | Preserve
├── Mobility             Movable | Pinned
├── Residency            Pageable | Wired
├── IntegrityPolicy
└── LifecycleAttachments

MappingRecord
├── MappingId + Generation
├── ProcessId + LifecycleEpoch
├── AddressSpaceId
├── GvaRange             [start, end)
├── ObjectRange          object_offset + length
├── MaxPermissions       R/W/X ceiling
├── CurrentPermissions
├── SharingPolicy        Private | ReadShared | ExplicitMutable | PrivateCow
├── CommitCeiling
├── Guard/GrowthPolicy
├── MappingEpoch
└── State                Reserved | Active | Closing | Closed
```

`MemoryObject` 表达“这段字节是什么”，`MappingRecord` 表达“这个进程怎样看见其中一段”。一个对象可以有多个 mapping；进程退出只移除自己的 lifecycle attachment，不因为最后一个局部 VA 消失就擅自删除 Package Store 对象、文件 revision 或仍被其他进程引用的共享匿名对象。

D78 的 `Owner=ExecutionContext` 对单进程匿名区足够，但对全局 sealed cache、共享内存和跨进程 transfer 不够。目标语义必须拆开：

- `SecurityScope` 决定哪些身份可以获得引用；
- `ChargeOwner` 决定 commitment/resident/cache 成本归谁，handle transfer 不自动洗掉计费；
- `BackingAuthority` 决定谁能提交持久 bytes/revision；
- `LifecycleAttachments` 决定 D90 freeze/reclaim 必须等待哪些引用解除。

页不是第三种公开长期对象。驻留槽只是某个 backing authority/MM 内部按 `(MemoryObjectId, object_page_index, generation)` 管理的状态，物化时产生短生命周期、不可伪造的 `ResidentPageHandle`。用户、普通 provider 和 IPC payload 不得持有页表项、内核指针、裸 HPA/GPA 或用 VA 冒充 page capability。

MM 可以用 interval tree、排序数组或其他有界索引查 `MappingRecord`，但那只是实现。这里拒绝的是把 Linux VMA 携带的 fork、文件写回、signal、overcommit 等语义整包搬入，不是拒绝高效区间查找。内核保留一个由 MM 安装并带 epoch 的 `KernelMappingView`，只包含 fault dispatch 和机械校验需要的范围、对象类型、最大权限和状态；它是派生执行视图，不是第二份映射策略权威。

#### 2.19.2 四层权威不能合并

| 层 | 权威 | 收到什么 | 明确不能做什么 |
|---|---|---|---|
| HiveBase | HPA frame、2MiB workspace extent、G-stage、可靠性/hotplug、跨 workspace frame ownership | typed commitment/extent/sealed-map 请求 | 不解释 GVA、文件、ELF、stack 或进程策略 |
| SoS 微内核 | AddressSpace、VS PTE、trap、TLB/I-cache 同步、FaultWait、typed mapping/page handle 机械校验 | MM 已决定的 mapping/fault reply | 不选 backing、回收对象、求解包或扩张 commitment |
| SYSTEM MM | MemoryObject/MappingRecord、GVA 分配、commitment、fault 解析、匿名页和 file-backed VM 页驻留/回收 | 内核盖章 FaultContext、exact backing handles | 不写 HPA/G-stage/VS PTE，不把路径或 hash 当 capability |
| Backing provider | exact revision 的持久 bytes、校验和提交 | 被收窄到具体 revision/page 的 fill/read 请求 | 不决定进程 VA、PTE 权限或 workspace 包版本 |

MM 需要物理资源时，通过 authenticated typed gateway 请求 HiveBase 兑现已经批准的 workspace commitment；内核可以转发和盖章，但不能替 MM 选择对象或替 HiveBase 选择 HPA。HiveBase 返回的是带 workspace/extent/page generation 的 handle，地址数值只存在于受信任的派生表中，不作为公共 ABI 返回给调用者。

assembler/BootServiceSet 决定一个地址空间绑定哪个 pager、初始 executable mappings 和最大权限；PM 只保存进程生命周期/CAP 快照并协调 D90。普通应用不能因为持有文件 read grant 就创建 executable mapping，也不能把自有 pager endpoint 装进地址空间。

#### 2.19.3 4KiB VS 页与 2MiB G-stage extent

目标页表采用“不同层解决不同问题”的粒度：

- HiveBase 默认以 2MiB extent 分配、回收、计入 workspace quota 和执行 hotplug；
- 一个 extent 内包含 512 个 4KiB GPA page slot，由 MM 管理逻辑分配；
- VS-stage 的标准进程页为 4KiB；ELF `PT_LOAD` 边界、RELRO、WASM linear memory、stack guard、CoW、file page 和不同 R/W/X 权限都按 4KiB 表达；
- 只有连续 512 页在 backing、security scope、sharing、lifecycle、权限和撤销行为上完全一致时，才允许合并为 2MiB VS huge leaf；任一子页需要 CoW、guard、权限收窄或撤销时，必须先原子拆分再生效。

G-stage 的“默认 2MiB”不等于“任何情况只能建 2MiB leaf”。普通 workspace 私有 extent 可以使用 2MiB G-stage leaf；跨 workspace 共享的 sealed 4KiB page 必须使用 4KiB G-stage leaf，或者整个 2MiB extent 的全部内容都属于完全相同的获授权可见集合。禁止因为 workspace 获得其中一个包页，就把同 extent 内属于别的包、用户或 workspace 的数据一起暴露给它。物理分配单位仍可保持 2MiB，这个例外改变的是映射/隔离粒度，不是让 VU 自己管理 HPA。

对 VM 级 workspace，G-stage 是真实安全边界；对同一 SoS kernel 内的轻量 sandbox workspace，2MiB extent 主要是 HiveBase 计费/放置容器，进程隔离仍由 4KiB VS PTE 和内核对象完成，不能假装它拥有一个独立 guest G-stage。反过来，运行完整外来 guest OS 的 VM workspace 自己处理其 VS page fault，SoS MM 不进入那个 guest 的进程页表；HiveBase 只继续执行 G-stage ownership/quota。D96 的 pager 协议只适用于 SoS 微内核管理的 VU AddressSpace。

一次 workspace grow 先由 HiveBase 把一个或多个 HPA extent 接到连续 GPA 窗口，再向 MM 发布可细分的 extent handle。第一次 4KiB fault 可以促使一个已承诺 extent 被实际物化，但 VS PTE 安装前目标 GPA 必须已经有 G-stage backing；正常执行不能依赖 `scause=20/21/23` 再补 HPA。G-stage fault 默认是 stale grant、错误 extent、隔离越界或 HiveBase 账本损坏，必须冻结相应 workspace generation 并审计。

workspace shrink 只从连续 GPA 窗口高端移除完整 extent。MM 必须先停止新分配，把 DropAndReload 页丢弃、把 Preserve+Movable 页迁到保留 extent，并证明 512 个 slot、页表引用、fault operation 和 device attachment 全部清空；存在 Pinned 页或无法迁移的 Wired 页时返回结构化 `ExtentBusy`，不能强拆。缩小 quota 还不得低于现有 PreserveCommitted、pager/reclaim reserve 和 pinned minima；物理 extent 归还也不自动撤销仍有效 commitment，二者必须分别提交并对账。

撤销/迁移顺序也分层：VS PTE 修改后对相关 ASID/GVA 执行本地和跨 hart `sfence.vma`；G-stage 修改后对 VMID/GPA 执行 `hfence.gvma`。ASID/VMID generation 复用前必须完成对应全局失效。旧页只有在全部 hart 的失效确认、所有 mapping attachment 和 DMA/device attachment 都撤销后才能清零并重新分配。RX 页完成物化或 write→seal 后，还必须在可能执行它的 hart 上完成 `fence.i`/等价 I-cache 同步。

#### 2.19.4 reservation、commitment 与 resident 是三笔账

内存可见量必须区分：

| 量 | 含义 | 是否保证保存内容 |
|---|---|---|
| VirtualReserved | 占用 GVA 区间和 MappingRecord 元数据 | 否 |
| PreserveCommitted | 系统已经承诺可以保存不可重建内容 | 是 |
| Resident | 当前已有 HPA backing 并可安装/已经安装 PTE | 取决于对象属性 |
| ReloadableResident | 当前驻留但可从 exact backing revision 重建的 cache | 不需要 Preserve 承诺 |

初期不提供通用 swap，也不允许匿名内存无担保 overcommit。MM 在让一段 Preserve 内存首次可写之前，必须用 OperationId 向 HiveBase/workspace resource ledger 取得 commitment receipt，先扣 workspace/user/package 的明确额度，再推进 `CommitCeiling`。MM 更新失败要回滚 receipt；HiveBase 扣账失败则 mapping/grow 不可见。物理 extent 可以延迟到 fault 时物化，但是一旦 commitment 已返回成功，后续合法 fault 就不能再把普通 `NoMemory` 交给应用；无法兑现属于系统承诺破坏，应冻结并恢复 generation。

HiveBase 的全机 PreserveCommitted 总量必须小于可靠容量扣除 machine/workspace/pager/reclaim reserve 后的上限。尚未 resident 的 commitment 可以暂时由 DropAndReload cache 占用物理帧，但压力到来时必须先驱逐 cache 兑现承诺，不能再借给另一个不可回收 consumer。回收只允许丢弃 exact backing 可用的 clean page 或迁移 Movable page；没有 backing 的 Preserve 页不可因“系统紧张”被静默清空。新申请确实无未承诺额度时返回 ResourceExhausted，而不是随机杀死别的已承诺进程来伪装成功。

具体对象按下面处理：

- Native heap/allocator 可以先 reserve GVA，但只有 commit 成功的页才能暴露为可写；扩张失败同步返回 `ResourceExhausted`。
- WASM `memory.grow` 只有在 MM commitment 成功后才更新可见 linear-memory size；失败保持旧 size，不留下半增长状态。
- stack 拥有 `ReservedLimit`、`CommittedFrontier` 和永久 guard。触及声明的下一增长带进入 MM 慢路径申请 commitment；失败产生 `StackLimitExceeded`。永久 guard 或越过 ReservedLimit 不是扩容请求，而是 MemoryViolation。
- 已 commit 但从未触碰的匿名页可以保持逻辑零、尚未 resident；首次物化后，在没有 swap/checkpoint backing 时不能被丢弃。
- sealed/file clean page 使用 `DropAndReload(exact revision)`，只占 resident/cache 额度，不冒充 Preserve commitment。

`Residency=Pageable` 只表示“在语义允许时可以不驻留”，不允许丢掉不可重建 bytes。无 swap 时，已经写过的 Preserve anonymous page 即使标记 Pageable，也只能迁移，不能 `Resident -> Absent`。`Wired` 表示必须保持驻留，但可以是 Movable；`Pinned` 表示物理位置不可移动，并隐含 Wired。pager-critical code/data 通常 Wired+Movable，DMA buffer 为 Wired+Pinned。

HiveBase 根据 MM 已授权对象的机械属性选择介质：DropAndReload+Movable 优先进入可迁移/可热拔层；Preserve 在没有认证 secondary backing 时只能位于可靠内存；Pinned 不能落入待 hot-unplug extent。未来若引入 swap，必须另行固定 workspace-scoped encryption/authentication、MemoryObject/page generation、nonce、防重放、写入原子性和故障恢复；“有一个磁盘文件”不构成 Preserve 保证。

##### 每 AddressSpace 随机布局与系统管理的代码/栈（D115）

程序只能声明 ELF 对齐、segment 相对关系、TLS、stack 上限等布局约束，不能选择最终
用户虚拟地址。SYSTEM MM 为每个 AddressSpace 维护权威 `VirtualLayoutRegistry`：

```text
VirtualLayoutRegistry(AddressSpaceId, Generation)
├── executable mappings
├── dependency mappings
├── private data / GOT / TLS / BSS
├── heap reservations
├── ThreadStackReservation[]
├── shared mappings
└── guard / reserved gaps
```

范围唯一性只在同一个 AddressSpace 内成立；系统级索引必须以
`(AddressSpaceId, VirtualRange, MappingGeneration)` 为键。不同进程使用相同数值
GVA 没有冲突，禁止为了“全机地址唯一”建立会降低熵、制造碎片并允许地址槽 DoS 的
全局平面 VA 分配器。

代码内容与代码地址是两张不同的账。Package Store 可以按
`PackageObjectId + Version + ContentDigest + ABI + SealGeneration` 维护全局不可变
code object，并让多个进程共享经过 seal 的 RX/RO 物理页；每个 Process 的虚拟基址、
成员顺序和空洞仍由自己的 VirtualLayoutRegistry 独立随机化。GOT、TLS、BSS、private
relocation 和其他 RW+NX 数据始终进程私有。装配图决定“映射哪些 exact code
objects”，SYSTEM MM 决定“在这个 AddressSpace 映射到哪里”。

正式 ScriptOS Native ELF 因而必须是可重定位的 `ET_DYN` PIE/PIC。不同 member
可以独立随机 placement，调用正确性依赖 NativeLoadPlan 固定的 symbol binding、
GOT/PLT 与 relocation，而不是要求 `/deps` 相对主程序保持某个写死距离；目标 ABI
不接受要求固定最终 VA 的 `ET_EXEC`，也不接受 text relocation。loader 只能在 Draft
阶段取得受限 W+NX relocation window；完成后撤销 W、建立 RX/RO/RELRO、执行
`fence.i`，StartCommit 机械拒绝任何 W+X 或未 seal executable mapping。

每个 Thread 的用户栈由 SYSTEM MM 独立建立：

```text
ThreadStackReservation
├── AddressSpaceId + Generation
├── StackReservationId + MappingEpoch
├── ReservedRange + InitialCommittedRange
├── GuardLow + GuardHigh
├── InitialSpOffset
├── MaximumGrowth
├── provisional LaunchOperationId
└── bound ProcessId + ThreadId + LifecycleEpoch?
```

栈始终 RW+NX，上下 guard range 永久不可映射；初始 SP 在 ABI 对齐下增加随机偏移。
触及合法增长带才派发给 exact SYSTEM MM pager，超出 MaximumGrowth 或命中 guard
直接成为 MemoryViolation。Thread/Process D90 必须撤销 reservation、等待映射与 fault
闭合、清零物理页后才允许复用；多个 Thread 不能共享活动栈。

ASLR 只是利用缓解，不是 capability 或内存安全边界。它必须与 W^X、NX、guard、
mapping generation、页表用户不可写、调试/崩溃地址脱敏共同生效。正式启动从 Entropy
Service/boot entropy 取得 per-AddressSpace seed；没有 approved source 时必须把
`EntropyQuality=DegradedNoEntropy` 固定进 InitialLayoutSeal/StartFact，不能假装
获得了安全随机化。基础本地进程可以按显式降级策略运行，依赖不可预测布局的安全
操作 fail-closed。测试所需固定 seed 只能来自独立 test BootGeneration/AssemblyRevision，
不能成为 production runtime mode 分支。

#### 2.19.5 backing 与 page cache 只有一个提交权威

“单一 page-cache 权威”不是新增一个全机万能 cache daemon，而是同一 backing page 不能被两个服务各自维护成可独立提交、可独立 dirty 的副本：

| Backing | 持久/内容权威 | resident cache 权威 | MM 的角色 |
|---|---|---|---|
| Anonymous | MM 持有的 MemoryObject；初期无外部 backing | MM | commitment、zero/COW、驻留、迁移、回收 |
| Package/derived sealed object | SYSTEM Package Store + persistent raw store | Package Store sealed cache | 持有 mapping ref、计费引用并请求映射，不复制成第二份 cache |
| FileRevision | VFS/lore provider 的 exact immutable revision | MM 的 file-backed VM clean-page cache | 分配 resident page、让 provider 定向 fill、安装/驱逐 |

Package Store 继续是 D67/D68 的全局 sealed cache 权威。它导出的 `SealedObjectHandle` 固定对象 hash、range、最大权限和 seal generation；MM 只增加/移除某个 MappingRecord 的引用。纯 PIC/无进程私有 relocation 的 RX/RO 页可以共享；GOT、TLS、匿名 BSS、private relocation 和 writeable data 必须是进程私有对象。WASM AOT/JIT cache 与 Native 预重定位页只有在 source object、runtime/loader、target、policy 和 dependency-closure digest 全部固定且 write 已撤销后，才能成为同类 sealed cache。

任何 cache eviction 都必须先阻止新 mapping/fault ref，再等待已有 MappingRecord、InstallPrepared 和 TLB 可达性全部释放；“对象 bytes 仍在磁盘”不允许绕过引用闭合提前复用 resident frame。多个 workspace/NUMA 域可以为了隔离或局部性保留同一 immutable revision 的多个 clean replica，但它们共享同一个内容/commit 权威，不得各自变成可写分叉。package cache 的物理成本仍按 D75 计入 system pool，workspace 只显示自身 reference/logical size，不能因多 workspace 引用重复宣称拥有同一物理页。

FileRevision mapping 固定 revision，不跟随路径 head 变化。MM 取得空白 page handle 后，只把一个被限制到 exact `(FileObjectHandle, RevisionId, page_index, length)` 的 fill window 交给 provider；provider 不能写邻页、改 PTE 或选择另一个 revision。fill 完成后撤销 provider write、校验长度/摘要并 seal，之后才允许映射。VFS/lore 可以缓存目录、metadata、压缩 chunk 或对象块，但不能再维护一份与 VM page 独立 dirty/writeback 的同页副本。

第一阶段只支持 read-only file mapping。`PrivateCow` 写入会在 MM 中创建带 CopyOrigin 的匿名 Preserve overlay，源 revision 仍只读；文件本身的修改继续走 VFS/lore 事务并产生新 revision。共享可写 file mapping、脏页 writeback、截断竞态和持久 commit 顺序必须另立 ADR，不能先做一个类似 `MAP_SHARED` 的接口再让 MM/VFS 同时声称权威。

内容 hash 相同也不自动授权物理共享。跨 workspace 的 package/public sealed page 可以经 HiveBase 重封 handle 只读共享；`/safe`、DataGrant 文件、密钥、用户私有匿名页和其他秘密数据默认禁止基于内容去重后跨 security scope 合并，避免 page-fault/cache timing 和“是否存在相同内容”的侧信道。存储层去重也不能改变 D75 的逻辑计费和脱敏统计。

#### 2.19.6 PagerBinding 与可信 FaultContext

用户提出的“内核把缺页异常派发给负责内存的系统服务进程”是正式权威路径。这里的“内核”是管理该 VU AddressSpace 的 SoS 微内核，不是 HiveBase，也不覆盖自行管理 VS-stage 的完整外来 guest OS。每个普通 SoS AddressSpace 在 StartCommit 前必须安装：

```text
PagerBinding
├── AddressSpaceId
├── PagerEndpointHandle
├── PagerProcess/Role identity
├── PagerEpoch
├── FaultBudgetPolicy
└── RecoveryBinding
```

普通进程的 binding 来自 assembler 锁定的 LaunchOperation；bootstrap/root 地址空间来自 immutable BootServiceSet。应用不能通过 syscall、payload、环境变量或文件替换自己的 pager。endpoint 使用既有 typed IPC 机制，但直接保存在内核 AddressSpace 对象中，不经过 PID、字符串服务名或运行期 registry lookup；只有内核 fault origin 可以 Invoke，只有当前 pager holder 可以消费一次性 reply。

启动时不能先依赖尚未运行的 MM。PM、MM、bootstrap assembler 和 pager-critical provider 先以 BootServiceSet 的 `WiredOnly` root 形态启动：所有启动期可能触达的页都已经安装，PagerReady 之前出现任何额外 fault 都是 generation/bootstrap 不变量破坏。MM 发布 ready epoch 后，root 的非关键 mapping 才能激活 PagerBinding；MM 自己的 fault/recovery 路径始终留在 Wired 闭包中。这样不需要增加“给 pager 再配一个 pager”的递归层。

进程产生 VS-stage fault 时，线程先从 `Running` 进入 `FaultBlocked`。每个 Thread 在创建时已经内嵌一个 `FaultWait` 槽，因此 fault 路径不需要临时向 MM 申请内存，且单线程同时至多有一个 pending fault。内核从 trap/PTE/进程对象生成可信上下文：

```text
FaultContext
├── FaultId
├── ProcessId + LifecycleEpoch
├── ThreadId
├── AddressSpaceId + PagerEpoch
├── MappingId + MappingEpoch
├── FaultPageGva
├── InstructionPc
├── AccessKind            Execute | Read | Write
├── FaultKind             NotPresent | CowWrite | Permission | Tracking
├── OriginExecutionContext / ChargeOwner
└── FaultReplyHandle      one-shot, exact page/fault bound
```

`FaultPageGva`、PC、access kind 和身份来自硬件 trap 与内核当前对象，不读取调用者消息。若地址完全不在任何 active/reserved `KernelMappingView`，或者 access 已超过 MM 预先安装的 MaxPermissions，内核可以直接按既有决定产生 MemoryViolation，不必让攻击者用随机地址淹没 pager。只有“区间存在且可能由 MM 合法解决”的 fault 才派发。

内核态自身的 instruction/load/store fault 永远不能伪装成用户 fault 发给 VU MM，否则 MM 可以借内核 bug 改内核映射。公共 syscall/IPC 也不应长期直接解引用 pageable user pointer；优先使用 inline 参数和 typed BufferHandle。少量启动期 copyin/copyout 必须在显式、可恢复的 user-access 边界内校验，失败返回 `InvalidUserBuffer`，不能把 supervisor fault 的 PC 交给 pager 继续执行。

#### 2.19.7 fault 解析、回复能力与唯一安装点

基线状态机为：

```text
Captured
  -> Dispatched
  -> Authorized
  -> Materializing
  -> InstallPrepared
  -> Installed
  -> Resumed

Captured|Dispatched|Authorized|Materializing|InstallPrepared
  -> Rejected | Failed | Cancelled
```

MM 收到 FaultContext 后按 `(AddressSpaceId, MappingId, MappingEpoch, GVA)` 查权威 MappingRecord：

1. 再次校验 mapping 仍为 Active、lifecycle 未 freeze、access 在权限内；
2. 判断这是 zero materialization、stack growth、CoW、resident sealed page，还是需要 backing provider page-in；
3. 对需要 I/O 的 fault 保持 FaultReplyHandle pending，只阻塞故障线程；不返回含糊 `Retry` 制造无限 fault loop；
4. 多线程同时 fault 同一 `(MemoryObjectId, page_index, generation)` 时可以合并一次 materialization，但每个线程仍有自己的 FaultId/reply；
5. 物化成功后只返回下列 typed 结果之一。

```text
InstallPage {
    FaultReplyHandle,          # 已经固定目标进程和 GVA，reply 不再携带任意 pid/va
    ResidentPageHandle,
    ObjectPageIndex,
    FinalPermissions,
    ExpectedMappingEpoch,
}

Reject { FaultReplyHandle, MemoryViolationReason }
Fail   { FaultReplyHandle, BackingUnavailable | IntegrityViolation | ... }
Cancel { FaultReplyHandle }
```

fault 不能成为 confused-deputy 通道。MM page-in 使用的是 MemoryObject 内已经固定、被收窄到 exact revision/range 的 backing handle，不根据 faulting process 提供的 path、hash、provider name 或 payload 临时打开文件。faulting origin 也不会继承 MM/Package Store 的 SYSTEM 权限；下游 I/O 只拿完成该对象页所需的 fill capability。

内核对 `InstallPage` 只做机械校验：reply 一次性且未过期；process/lifecycle/pager/mapping epoch 全匹配；page handle 的 workspace、MemoryObject/page index、security scope、share mode 和 generation 与 KernelMappingView 一致；页大小/对齐/范围无溢出；FinalPermissions 不超过 mapping/object ceiling；X 只来自 NativeLoadPlan/WASM code-generation policy 允许的 sealed executable object；永远禁止 W+X；普通 file/data/anonymous page 不能靠 MM 回复升级为 executable；MMIO/DMA 必须走 D72 DeviceHandle 路径，不能借 page fault 安装。

真正的安装线性化点仍在内核：

1. 为 FaultId 占用预留 recovery/oplog 槽并把页引用、计费 token 和 D90 lifecycle attachment gate 置为 `InstallPrepared`；
2. freeze 与 install 在同一个 `(ProcessId, LifecycleEpoch)` 门竞争。install 先赢则该页成为必须回收的 attachment；freeze 先赢则 reply 返回 `Cancelled/StaleEpoch`；
3. 在 address-space mutation lock 下写 PTE，执行本地/远端 TLB 同步；RX 页完成 I-cache 同步；
4. 将 fault record 改为 Installed，消费一次性 reply，再把线程放回 Ready；
5. 中途崩溃时根据 InstallPrepared、PTE、page ref 和 oplog 选择幂等完成或回滚，不能出现“PTE 已可访问但页没有 owner/charge”的状态。

重复 reply 返回 `AlreadyCompleted`，过期 reply 返回 `StaleEpoch`，不得第二次映射或释放页。所有 range/end/page-index 运算必须 checked，拒绝非 canonical Sv39 地址、零长度绕回、跨用户/内核边界和对齐溢出。

#### 2.19.8 预授权快路径只是 MM 的批量回复

第一阶段所有可解决 VS fault 都按 §2.19.6–7 派发给 MM，先验证正确性和基准。后续只有 profile 证明 pager IPC 是主要频率/尾延迟成本时，MM 才可以把一组确定决定编译成 generational `FaultPermit`：

```text
FaultPermit
├── MappingId + MappingEpoch
├── exact GVA/ObjectPage range
├── allowed Access/FaultKind
├── exact resident handles or zero/Cow reserve
├── already-debited commitment/cache budget
├── max consumptions
├── one oplog slot per consumable token
├── deadline
└── PagerEpoch + PermitGeneration
```

可预授权的机械情况只有：已 commitment 的匿名零页从 zeroed/pre-backed reserve 物化、exact source+destination 的私有 CoW、已经 resident 且 exact revision 的 RO sealed/file page、以及已 commitment 的 stack materialization。cache miss、首次 file/package fill、新 commitment、权限提升、新 executable materialization、完整性判断、MMIO/device mapping 和跨信任域 SharedMutable 一律不能快化。

命中 permit 时状态可走 `Captured -> PermitMatched -> InstallPrepared -> Installed -> Resumed`；安装、D90 attachment、W^X、TLB/I-cache 和 page-handle 校验完全不变。每个可消费 token 在签发时已经扣账并绑定 oplog 槽，内核不能先映射再赌 MM 以后补账；token 单调消费，不得 reset 重放。permit 失效、耗尽、未知或 oplog 无空间时回到 pager IPC，而不是扩大内核策略。

MM endpoint 死亡会推进 PagerEpoch，因此默认同时撤销旧 FaultPermit；只有已经 resident、PTE 仍有效的页继续运行。将来若确实需要 permit 跨 fail-stop 恢复继续，必须由 BootServiceSet 明确允许一种完全自包含、独立 recovery epoch 的 permit class，并证明其 page/reserve/oplog 不依赖旧 MM；当前不提供该例外。新 MappingRecord、new commitment、cache miss、权限变化和 permit replenishment 全部 fail closed。也就是说，快路径只优化正常路径，不把 MM 变成“平时可以不要”的服务。

#### 2.19.9 CoW、共享内存与撤销

`SharedRegionHandle`/`BufferHandle` 是对现有 MemoryObject 的受限引用，不增加 `Shared` backing type。共享语义沿用 D87：ReadBorrowed 可以多方只读；WriteTransferred 同时只有一个写 owner；ExplicitMutable 只允许 AssemblyRevision/Grant 明确声明的同信任域，跨信任域默认拒绝。跨 workspace handle 必须由 HiveBase/gateway 重封并建立目标 workspace 的 G-stage mapping，不能传递原 GPA/HPA/VA 数值。

PrivateCow 写 fault 的顺序是：保持源页 RO → MM 为该 private anonymous overlay 取得 Preserve commitment 和 exclusive zeroed destination → 从 exact source generation 复制 → 绑定目标 `(MemoryObjectId,page_index)` → 安装 W、非 X 的私有页。并发写 fault 由 MM 对对象页串行化或比较 generation；失败的重复物化只释放自己未发布的 destination，不能覆盖赢家或双重扣账。源页在 copy 完成前不能被驱逐/复用。

共享 mapping 的撤销不是“把 handle 表里一项删掉”就完成：先递增 region/mapping epoch 并禁止新 attachment，再把相关 MappingRecord 置 Closing，停止或同步访问线程，清 PTE，完成所有 hart 的 TLB shootdown，等待内核/driver/DMA in-flight attachment receipt，最后才释放 page ref。撤销只能阻止后续访问，无法抹除对方此前已经复制到私有内存或持久化的数据；上层授权 UI 和协议不能承诺不可能的“收回已读内容”。

一个 mutable page 从一个 security scope 转移到另一个 scope 前必须在旧 mapping/TLB/DMA 引用全部结束后清零。跨 workspace extent 由 HiveBase scrub；同 workspace 跨进程的新匿名页由内核在首次安装前从 exclusive fresh handle 机械清零，不能相信普通进程或仅凭 MM payload 声称“已经清过”。共享 RO sealed page 无需清零，但 exact revision/seal 必须仍有效。

#### 2.19.10 pager-critical 闭包、启动与 MM 恢复

`Wired` 与 `Pinned` 必须分开。Wired 表示 fault 路径运行期间绝不能缺席，但仍可在受控 quiesce+remap 后迁移；Pinned 表示物理位置不能变，通常用于 DMA。assembler/BootServiceSet 从真实 page-in 调用图计算 pager-critical dependency closure，至少包括：

- 内核页表、FaultWait、fault dispatch、TLB shootdown 和 emergency record；
- MM 的 handler、MappingRecord/commitment 索引、fault stack 和恢复入口；
- typed IPC 的 endpoint/continuation/reserved queue 与有界 priority donation；
- page-in 所需的 Package Store/VFS object provider、block driver、最小 metadata 和受控 fill/bounce buffer；
- 对这些组件执行恢复和审计所需的最小状态。

闭包中的核心代码、栈、页表、队列和 metadata 在允许普通 pageable process StartCommit 前必须已经验证并 Wired。构图时如果“为了 page-in A 必须先 fault B，而 B 的 page-in 又需要 A 的 pageable state”，assembly/boot validation 直接失败。MM 自己可以有 pageable 的诊断或非关键功能，但所有会在 fault/recovery 调用链触达的状态必须在闭包内；不能用“MM 有另一个线程”掩盖同一地址空间的缺页循环。

pager IPC 不与普通消息争最后一个动态对象：每个 Thread 的 FaultWait 已预留，pager endpoint 有独立有界 reserve，faulting thread 向 MM 进行有界 direct handoff/priority inheritance，CPU/IO/内存成本仍归因 OriginExecutionContext。攻击者最多占用自己已获准创建的 thread/fault slots；队列拥塞时 fault 留在内核 Thread 状态并等待 pager pull，不能丢失、伪装为成功或无限创建新 envelope。普通 workload 不能消费 pager/reclaim reserve。

MM 作为 BootServiceSet root role 必须有一份独立的 wired replacement budget。MM 死亡后不能先“找 MM 给新 MM 分内存”：旧实例先被 freeze，现有 PTE 和 page refs 保留；PM 按 exact RootProcessSpec 启动预留 replacement，assembler/boot recovery 推进 PagerEpoch。故障期间：

1. 已 resident 页继续执行；
2. 旧 FaultPermit 随 PagerEpoch 默认失效；
3. 新 mapping/commitment/page-in/permission change 暂停；
4. pending FaultWait 保留，不改投未经授权的 pager；
5. pager 自身旧资源在新 MM 完成对账后，才由 recovery-only 固定路径回收。

MM 的 RAM replacement policy 不是权威。低频 MemoryObject/MappingRecord/commitment mutation 只有在受保护、有界的 recovery journal 记录事实后才返回成功；MM 周期性把逻辑 checkpoint 提交到 SYSTEM state store，内核只保留 checkpoint 之后的 bounded mutation/fault oplog。每页是否 resident 可由 KernelMappingView/PTE、page-handle refs、Package Store sealed ledger 和 HiveBase extent ledger 交叉重建，不要求每次普通 fault 同步写磁盘。

新 MM 的 reconciliation 输入只有：BootServiceSet/AssemblyRevision、最近 checkpoint、内核 mapping/fault/oplog snapshot、HiveBase commitment/extent ledger、Package Store sealed refs 和 D90 lifecycle facts。它先冻结新 mutation，按 OperationId/epoch 去重，分类 live/pending/orphan attachments，确认 charge 与引用闭合，再 CAS 发布新的 pager-ready epoch。任一 PTE 找不到 page owner、一个 page generation 同时出现冲突 owner、commitment 小于已发布 Preserve、或 journal 缺口无法解释时，workspace generation 进入 unhealthy/restart，不能猜测归属继续运行。若 SoS kernel 与 MM 状态一起丢失，当前架构不承诺保活恢复，按 D77/D81 重启整个 workspace generation。

SYSTEM MM 属于 TCB，本设计按 fail-stop/buggy 服务防御，不声称容忍 Byzantine MM。typed page/mapping scope、W^X、workspace G-stage 和一次性 reply 可以限制一个被攻陷 MM 跨 workspace、映射设备或重放旧页，但不能保证它在自己被授权管理的同一 security scope 内仍作出正确分配。检测到 MM 自相矛盾、审计违规或完整性失败时必须撤销 pager epoch并进入 recovery，不能让另一个普通服务投票决定哪份映射是真的。

#### 2.19.11 failure 语义与对抗性不变量

| 情况 | 结果 |
|---|---|
| 地址不在 MappingRecord、永久 guard、权限超过 ceiling | 内核/MM 产生可信 `MemoryViolation`，Native 进入 D90 |
| WASM linear-memory 越界 | runtime 产生 WASM trap；不得伪造 page fault 扩张 memory |
| stack 进入合法但未 commit 的增长带 | MM 尝试 commitment；失败为 `StackLimitExceeded` |
| `memory.grow`/heap 扩张额度不足 | 同步 `ResourceExhausted`，可见大小保持旧值 |
| 已 commit Preserve 页合法物化却无资源 | 系统 commitment invariant 破坏，freeze/recovery，不返普通 OOM |
| exact backing 暂时不可用 | 只阻塞 faulting thread至 deadline，之后 `BackingUnavailable` |
| revision/hash/seal 不匹配 | `IntegrityViolation`；撤销 cache 页，通知 backing authority/assembler，终止依赖进程；pager-critical 对象则 generation unhealthy |
| MM/pager endpoint death | 保留 pending FaultWait，按 §2.19.10 恢复；禁止 fallback 到名字相同的进程 |
| G-stage guest-page fault | HiveBase 隔离/账本故障；冻结 workspace，不走普通 pager |
| kernel-mode fault | kernel/generation 故障路径；绝不交给 VU MM 修改映射后继续 |

当前 Native ABI 没有 Unix signal/自定义 SIGSEGV 语义，MemoryViolation 默认终止进程并复用 D90。未来若增加 versioned exception/personality endpoint，必须另行定义可恢复 fault 的范围；它只能处理语言/兼容层异常，不能替换 SYSTEM PagerBinding 或获得任意 mapping 权。

普通可解决 fault 默认只阻塞故障 Thread，Process 仍为 Live，其他线程继续运行；只有 permission revoke、huge-page split、address-space mutation barrier 或 D90 freeze 才允许扩大到地址空间/进程级 quiesce。RISC-V PTE A/D 位只是回收与观测 hint，不能单独证明 owner、dirty commit 或某页已经无人访问；清除/重采样仍服从 TLB fence。活动页表 frame 始终属于内核 Wired+Pinned 机制内存、U=0，绝不能作为普通 MemoryObject 映射给 VU；只有在地址空间 quiesce、切换根并完成 TLB 失效后，页表页才允许释放或迁移。

实现和评审必须逐项检查下面的攻击面：

- **伪造/重放**：FaultEvent 只由 trap 产生，reply 一次性且绑定 exact page/fault；PID、VA、path 和 sender payload 都不是权威。
- **stale reply/ABA**：Process、AddressSpace、Pager、Mapping、MemoryObject、page 和 handle 都带 generation；unmap、permission revoke、pager restart、D90 freeze 任一 epoch 变化都会使旧 reply/permit 失效。
- **跨对象/跨 workspace 映射**：ResidentPageHandle 必须派生自 MappingRecord 固定的对象和 security scope；普通 frame、邻接 GPA 或相同 hash 不能替代授权。
- **缓存投毒/TOCTOU**：page-in 固定 exact revision，fill window 有界，write 在校验/seal 前后明确撤销；路径 head 更新不改变已映射 revision。
- **W^X/JIT**：匿名/file/data page 永不直接 X；生成代码只能 `Write -> Seal -> Execute`，切换时撤销旧 alias并完成 I-cache 同步。
- **use-after-free**：清 PTE 不等于可以立即复用；必须等待跨 hart TLB、mapping/ref、fault op 和 DMA/device receipt 全部闭合。
- **fault storm**：一线程一 FaultWait、创建线程先扣额度、pager queue/reserve 有界、成本归因 origin；随机地址在 KernelMappingView 外直接拒绝。
- **低内存递归**：pager-critical closure 和 replacement budget 不得从普通池临时借用；reclaim 有界，耗尽升级 recovery。
- **隐私侧信道**：秘密页不做跨 security-scope memory dedup；普通 fault audit 不向用户暴露其他 workspace 的 PC/GVA/cache 命中或物理共享事实。
- **审计耗尽**：mapping/fault 安装使用预留 fixed-size oplog；安全必要记录无槽时 fail closed。正常页访问内容、用户文件 bytes 和完整寄存器不进入审计；高频成功记录可以批量 hash-chain，但不能静默消失。
- **硬件错误/hot-unplug**：DropAndReload 页从 exact backing 重建；Preserve 页只有在有 replica/swap backing 时可恢复，否则相应 process/workspace unhealthy；Pinned extent 不参与拔出。

#### 2.19.12 当前 POC 的保留证据与迁移边界

当前 `service-mm` 的 8×2MiB bitmap、well-known pid 2、调用方 payload 传 VA、返回名为 HPA 的裸 GPA、`map_block(sender, va, gpa, perm)`、固定 owner 表，以及内核把 VU load/store page fault 直接转死亡，只证明“分配策略可以在用户态、PTE 操作可以留在内核、fault 可以转换成单进程死亡”。它没有实现 MemoryObject、4KiB VM、commitment、PagerBinding、typed page handle、page cache 或恢复事务。当前 cache/RAM disk/MMIO 对全部 VU 的共享 U=1 映射还直接违反 D72/D94–D98，必须视为验证期债务。

迁移顺序由依赖关系决定，不要求一次重写全部实现：

1. 先提供 4KiB VS PTE、AddressSpace/ASID generation、跨 hart shootdown 和 typed page/mapping primitive；保留 PT-1–PT-5 的 2MiB G-stage extent。
2. 建立 MemoryObject/MappingRecord、workspace commitment ledger 与 D90 attachment gate，淘汰公共裸 GPA/HPA ABI。
3. 把 SYSTEM MM 最小闭包 Wired，安装 BootServiceSet/LaunchOperation PagerBinding；所有可解决 fault 先走逐 fault IPC。
4. 依次贯通 anonymous zero/stack growth、Package Store sealed page、read-only FileRevision page-in，再做 PrivateCow 与显式共享/撤销。
5. 完成 MM checkpoint/recovery journal、pager restart 对账和故障注入后，才允许把 page fault 从“实验机制”提升为 NORMAL 依赖。
6. 只有基准证明逐 fault IPC 成为主要瓶颈，才实现 FaultPermit/page reserve/oplog 快路径；优化不得改变前五步的安全与失败语义。

在全部迁移完成前，现有 2MiB block 路径可以继续承载 VERIFY，但新增 Native ELF/WASM 正式 loader、stack growth 或 file mapping 不得继续扩展它并宣称符合目标 ABI。

### 2.20 Workspace 停止与整机关机/重启事务（D99）

关机不是“最后一个 shell 退出以后顺手发一次 SBI”，而是跨 machine、workspace、process 三层的单向生命周期事务。这里先定义基本系统必须具备的最小闭环；完整设备热拔出、通用跨服务持久化事务、用户身份认证和网络会话迁移仍然后置，不能借关机章节提前塞进 HiveBase 或 PM。

#### 2.20.1 三种终止必须分开

ScriptOS 把下面三件事作为不同 operation：

| operation | 作用域 | 最终权威 | 结果 |
|---|---|---|---|
| `ProcessExitOperation` | 一个 ProcessInstance | PM 协调、内核提交，见 D90 | 发布 CompletionRecord，workspace 继续运行 |
| `WorkspaceStopOperation` | 一个 workspace generation | HiveBase 控制 workspace 状态；assembler/PM 完成内部收口 | generation 停止或按明确请求重启 |
| `MachineShutdownOperation` | 当前 machine generation | HiveBase | 全部 workspace 收口后 PowerOff 或 Reboot |

shell `exit` 只结束 shell 进程或它代表的交互 session，不推导 workspace stop，更不能推导 machine shutdown。`PowerOff` 和 `RebootCurrentGeneration` 必须由显式的受权请求产生；更新到另一个 machine generation 还涉及 boot selection/rollback，不在 D99 中伪装成普通 reboot。

#### 2.20.2 唯一权威与防伪边界

HiveBase 是唯一可以接受整机 power operation、改变 machine shutdown state 并最终调用 SBI SRST 的组件。用户态调用者只能持有由 boot/assembly policy 签发的 generational `MachinePowerControl` handle，经内核附加可信 CallerContext 后向 HiveBase 请求；当前没有完整用户认证并不等于可以使用 payload 中的 username、PID、workspace id 或命令名代替授权。

一次被接受的请求形成：

```text
MachineShutdownOperation
  ShutdownOperationId
  MachineEpoch
  Action: PowerOff | RebootCurrentGeneration
  Reason
  TrustedInitiator
  DeadlineProfile
  State
```

`ShutdownOperationId` 和 `MachineEpoch` 由 HiveBase 产生，绑定当前 machine generation，不能由 guest 自报。相同 request/operation 的重试返回同一状态；陈旧 epoch、伪造 operation id 或来自未授权 workspace 的请求必须拒绝并审计。第一个成功提交的普通请求固定最终 Action，后续调用者不能把 poweroff 改成 reboot、撤销关机或重新打开 admission；HiveBase 自身的 fatal/emergency 路径只允许把 orderly 模式升级为 forced 模式，不改变调用身份历史。

SoS kernel、PM、assembler、shell 和普通服务都不得直接向 M 态发送整机 SRST。guest kernel 最终只能向 HiveBase 提交“本 workspace 已 KernelQuiesced”的可信机制事实；真正 reset 始终发生在 HiveBase 已经停止所有 workspace/hart 之后。

#### 2.20.3 全机状态机和提交点

```text
Running
  -> ShutdownCommitted
  -> Quiescing
  -> Draining
  -> Finalizing
  -> ResetCommitted
  -> PoweredOff | Rebooting
```

`Running -> ShutdownCommitted` 是全机唯一线性化点。HiveBase 以 compare-and-swap 提交 operation，并同时关闭至少下列 admission：

- 新 workspace create/restart 和 generation switch；
- 新 exec/LaunchOperation、AssemblyRevision activation 和 provider activation；
- 包 promote/GC、snapshot/rollback 以及新的持久 mutation；
- 会延长 shutdown 依赖闭包的新长期 lease、device ownership 或 commitment。

已经进入不可回滚提交点的 operation 可以完成；尚未提交的 operation 必须取消并返回 `SystemShuttingDown`。每个 provider 仍然必须按自己的 operation 语义报告“已完成”或“已取消”，不能因为全机要关机就丢弃 reply、伪造成功或留下调用方不知道结果的半操作。

提交以后状态单向推进，不能回到 `Running`。原因不是形式上的状态机洁癖，而是 provider 一旦停止接收新调用、CAP/endpoint 开始撤销、进程进入 D90，就已经不存在安全的全局 rollback。

#### 2.20.4 WorkspaceCloseEpoch 与职责分工

HiveBase 为每个待停止 workspace 签发一次性的 `WorkspaceCloseEpoch`，经内核分别绑定到当前 assembler、PM 和 kernel generation。它只是关闭当前 generation 的授权和幂等关联键，不是新的 supervisor 服务，也不能转授给普通进程。

- assembler 收到 close epoch 后冻结环境 mutation，依据当前 AssemblyRevision 把普通 action/provider 置为 Draining，并按 consumer/provider 反向依赖撤出；
- PM 接受 assembler 已批准的普通进程 stop 请求，对正常退出、超时强制终止和启动中取消统一执行 D90；
- PM 依据同一个 close epoch 暂停 BootServiceSet 对“预期关闭”的 root restart，不能因为 root 主动退出又把它拉起；
- 内核关闭新 thread/process/attachment admission，执行 freeze、handle/endpoint revoke 和页表/调度机制销毁；
- HiveBase 只观察 workspace close state、deadline 和最终 kernel fact，不解析包依赖，也不逐个杀 VU 进程。

没有合法 close epoch 时，PM 仍必须执行 BootServiceSet 的 restart policy。也就是说，普通进程不能通过伪造 shutdown 消息关闭监督，再杀死 root role 制造一个无人恢复的 generation。

#### 2.20.5 正常收口顺序

单个 workspace 的目标状态机是：

```text
Running
  -> StopPending
  -> AssemblyDraining
  -> RootDraining
  -> KernelQuiesced
  -> Stopped
```

正常路径按下列顺序推进：

1. assembler 停止新的 action lookup/exec、装配切换和 provider publish；新调用从仍存活 endpoint 得到 `SystemShuttingDown`/`ProviderDraining`，不能排入一个永远不会再处理的队列。
2. 普通 command、应用和 provider 收到 typed stop notification。provider 先停止接新调用，再在有界时间内完成或取消 in-flight operation，随后由各进程自行声明退出并进入 D90；这不是向 PM 申请退出许可。
3. assembler 按 AssemblyRevision 的反向依赖图撤出普通 provider。固定 PID、注册顺序、服务名字典序或手写 shutdown 链都不能替代依赖图。
4. 普通 assembly 完全退出后，assembler 发布 `AssemblyDrained`。runtime/bootstrap assembler 随后也可以退出；PM 仍保持 generation 生命周期根。
5. BootServiceSet root 按 `StartAfter` 所表达依赖的逆拓扑停止。持久 store/block 路径必须保持到需要持久化的普通状态已经收口，SYSTEM MM 必须保持到其他 VU 地址空间和 D90 内存 attachment 已回收；PM 是最后退出的 VU root。
6. 内核确认没有可运行 VU thread、pending D90 kernel attachment、可达 user endpoint 或未关闭地址空间后，停止本 workspace vCPU/timer/interrupt delivery，向 HiveBase 发布一次性 `KernelQuiesced` fact。
7. HiveBase 把 generation 标为 Stopped。若 operation 是 workspace restart，只有旧 generation 的 G-stage/资源账本已经达到可安全复用的终态，才允许重新创建；这一要求不能用整机关机的“不再复用、马上 reset”捷径替代。

多个普通 workspace 可以并行执行前五步。dedicated SYSTEM control workspace 最后收口，因为其他 workspace 可能仍依赖它的 Package Store、持久 store 或系统资源 provider；全机依赖存在时仍按显式依赖关系决定顺序，而不是按 workspace id 猜测。

#### 2.20.6 Graceful 不是 veto，forced 也不是假装成功

每一层都使用 boot monotonic time 上的有界 deadline；具体 clock/timer ABI 在后续时间章节固定，但不得使用可回拨 wall clock 判断关机超时。应用可以利用 stop notification 保存状态，却没有无限延期或否决已经提交的 power operation 的权力。

正常 deadline 耗尽后逐级升级：

1. assembler 停止等待业务级 drain，PM 请求内核冻结未退出进程，并以 `ShutdownForced` 原因进入 D90；
2. provider/MM/IPC receipt 无法闭合时，workspace 保持 forced/unhealthy 标记，不把未确认资源重新分配给另一个运行中 workspace；
3. PM、assembler 或 kernel 本身失效时，HiveBase 停止调度整个 workspace、解除 timer deadline，并把它从 machine runnable set 移除；
4. machine shutdown 路径不再复用该 workspace 的 frame/device resource，直接在全机 freeze 后进入 reset，因此可以在完整 driver detach/DMA reclaim 尚未实现时保证最终可终止；同样的 shortcut 不允许用于运行中机器的 workspace restart。

任何 forced、receipt 缺失、持久 flush 失败或 SYSTEM root 异常都会使结果成为 `Unclean`。`Unclean` 仍然允许按最终 deadline 关机，但不能打印 clean、发布伪造的 durable receipt 或让下一次 boot 跳过恢复。禁止因 shutdown IPC 发送失败而 panic/spin，禁止一个普通服务用“不回复”永久阻止掉电。

fatal/emergency shutdown 可以跳过普通用户态 draining，但仍应先冻结所有可控 workspace、停止副 hart 并解除调度；如果平台已经失去这些机制，HiveBase 必须记录它实际完成到了哪一步，不能把 emergency 路径描述为 orderly shutdown。

#### 2.20.7 最小持久边界，不提前发明通用事务

D99 不定义跨全部服务的通用 transaction manager。关机只要求一个最小、可判定的 durable boundary：

- boot 时，bootstrap persistent store 为当前 machine/boot generation 写入 `BootSessionOpen(SessionId, GenerationId)`；
- ShutdownCommitted 后，VFS/safe/store 停止接收新 mutation，已经提交的写必须完成到 durable revision 或明确取消；
- store 在自身 operation 全部 settle 后请求 block provider drain queue，并在设备支持时执行 cache flush/barrier；
- 所有必须 receipt 都成功、没有 forced workspace 后，由 persistent store 追加对应的 `BootSessionClosed(SessionId, Clean)` 并再次确认 durable；
- HiveBase 只持有并校验绑定 SessionId/ShutdownOperationId 的 opaque completion receipt，不把 lore、文件系统或 block transaction policy搬进 HS；
- closed record 缺失、flush unsupported/失败、receipt 不匹配或上次 session 仍为 open 时，下次启动必须进入 unclean recovery 判定。

`BootSessionClosed` 只能证明本次 orderly close 的必要条件已经满足，不原子包含所有 workspace snapshot，也不替代后续要设计的持久事务。无法写入 clean record 时仍继续 poweroff/reboot，只是结果保持 Unclean。

#### 2.20.8 ResetCommit 与 poweroff/reboot 共路

当所有 workspace 已 `KernelQuiesced` 或被 HiveBase forced freeze，并且 clean/unclean 结果已经固定后，HiveBase 才能提交 `ResetCommitted`。提交以后不再进入 guest，不再执行用户态恢复逻辑：

1. 从 runnable set 移除全部 guest，解除所有虚拟 timer deadline；
2. 停止/park 副 hart 并收齐平台允许范围内的 halt acknowledgment；
3. 固定最终 ShutdownResult 与审计尾记录；
4. `PowerOff` 调用 platform shutdown，`RebootCurrentGeneration` 调用 platform reboot；两者此前的收口路径完全相同；
5. SBI 意外返回时进入本地不可运行 halt，不得重新调度一个已经 ResetCommitted 的 workspace。

由一个 guest 请求 SRST、再由 HiveBase 临时观察其他 guest 是否“看起来结束”不是这个协议。guest 只报告自身 quiesced，HiveBase 维护全机 operation 和 quorum；普通 workspace 的故障也不能被误判为全机 power request。

#### 2.20.9 当前 POC 的取代关系

当前 NORMAL 的 shell exit、PM 固定 PID shutdown cascade、fabricated provider withdraw、MM/assembler/IPC 固定顺序、PM self-exit 后内核直接 SRST，以及 HiveBase 为 VERIFY 临时 boot/同步收口另一个 guest，只保留 bring-up 和 QEMU 退出码证据。它们没有 `MachinePowerControl`、ShutdownOperation、WorkspaceCloseEpoch、admission close、依赖图 drain、bounded forced path 或 clean/unclean durable boundary。

迁移时先建立 HiveBase machine operation 和显式 power capability，再贯通单 workspace close epoch、assembler/PM/D90 收口、KernelQuiesced 和最终 SRST；随后补多 workspace 并行 drain、SYSTEM-last、最小 flush/BootSession record 与 fault injection。VERIFY 可以继续检查最终 QEMU exit code，但不得再要求生产 PM 内置测试场景的固定 PID 级联。

### 2.21 Thread、统一等待/唤醒与单调时间（D100–D102）

ScriptOS 已经在 IPC、pager、process completion、shutdown 和 CAP 中使用了“等待、deadline、取消、唤醒”，但如果每个子系统各自维护一个 Blocked 标志，最终一定会出现检查以后才睡眠、对象已经复用却收到旧 wake、一个线程被重复入队、timeout 被误当成业务回滚等问题。本节把这些机制收束成一个内核 wait core，同时把 Process、Thread 和用户态 task 的边界固定下来。

#### 2.21.1 Process、Thread、Task 不是同一个东西

| 层次 | 权威状态 | 谁调度 | 共享与隔离 |
|---|---|---|---|
| Process | ProcessId、AddressSpace、身份、handle/CAP table、资源 attachment、D90 lifecycle | 不直接调度 | 是安全、资源和故障边界 |
| Thread | ThreadId、寄存器、PC、stack/TLS binding、wait/fault、调度预算和 ISA/execution-class tag | SoS kernel | 同 Process Thread 共享地址空间、身份和 handle/CAP table |
| task/future/fiber | 语言状态机、用户栈/continuation、runtime cancellation | process 内 runtime | 不产生新的内核身份、CAP 或地址空间 |

内核唯一可调度对象是 Thread。Process 的 `Live` 只表示它仍可拥有线程和资源，不能再被实现成一个同时代表地址空间、线程、IPC recv buffer 和调度状态的 `ProcessContext`。用户 runtime 可以在一个或多个 Thread 上调度任意数量的 task，但内核不理解 task id，也不能让 task 绕过 Process identity 获得独立 capability。

原始设计提出“线程携带指令集 tag”，正式模型保留这个方向：每个 Thread 在创建时固定 `ExecutionClass/IsaTag`，当前 Native RISC-V Thread 只能由匹配的 SoS CPU scheduler 执行，WASM task 仍由其 runtime 的 host Thread 承载。未来异构执行可以增加新的 execution class 和 provider，不能因此把 Thread 状态序列化后交给任意设备运行，或让 ISA tag 自行授予设备/远程执行权限。

#### 2.21.2 Thread 创建、调度与完成

Thread 状态机是：

```text
Created
  -> Ready
  -> Running(hart) <-> Ready
  -> Waiting(WaitId) -> Ready
  -> ThreadExited

Ready | Running | Waiting
  -> FrozenForProcessExit       # 只由 D90 freeze commit
```

**当前实现切片（CORE-1，2026-08-20）**：目标状态机没有缩小，不过代码先完成了
一条可运行的纵向切换，而不是同时伪造多线程、wait core 和 D90 已经存在。

- Process 表与 Thread 表已经分开。Process 当前只保存 `Vacant/Live/Retired`、Sv39
  `satp`、generation、initial Thread/live-thread count，以及尚未迁走的 PID IPC
  queue/watcher；寄存器、PC 和调度状态不在 Process 中。
- Thread 当前保存 `TrapFrame`、Process 归属、generation、
  `ExecutionClass::NativeRv64Integer`、WaitResult/FaultWait reserve 和
  `Created/Ready/Running/WaitingLegacyIpc/ThreadExited/FrozenForProcessExit`。
  调度器只扫描 Ready Thread。现阶段每个 Process 仍只创建一个 initial Thread，
  这是保持旧服务可运行的迁移切片，不是“一进程永远只有一线程”的系统契约。
- 每个 Thread 当前有独立的 16KiB kernel stack。`TrapFrame` 只有
  `regs[32] + sepc`；当前 Thread frame、当前 Process `satp`、当前 kernel stack
  分别通过 `CURRENT_CTX`、`CURRENT_ADDRESS_SPACE_SATP`、
  `CURRENT_KERNEL_STACK_TOP` 发布。AddressSpace 因而不能再伪装成 Thread frame
  字段。
- VU trap 入口先保存 `t1` 和完整整数 frame，再清 `sscratch` 进入 kernel
  domain。kernel domain 的 trap/错误重入直接 panic，不再用 `sepc` 高低地址猜
  from-U/from-S。返回统一清 `SPP/SIE/VS/FS/SUM/MXR`、置 `SPIE`；FPU/vector
  在出现 per-Thread save/restore 前保持 Off。定量布局见 `docs/NATIVE-ABI.md`
  §2.1。
- 旧 IPC 仍把 queue 放在 Process 中，但 recv 空队列只把当前 Thread 置为
  `WaitingLegacyIpc`，wake 只把 exact initial Thread 放回 Ready。它仍会从等待
  Thread 的 `a0` 取旧用户 buffer，并经目标页表翻译跨上下文写消息，这一段只到
  WAIT-1/IPC-1 为止，不能扩展成正式接口。
- Thread 从 Created 发布 Ready 前已经按 exact slot/generation 绑定 production
  WaitEntry；退出 freeze 在 queue、handle 和地址空间 teardown 前执行
  `freeze_thread -> detach -> unbind`。当前 production wait authority 的 source 和
  registration 容量明确为 0，因为旧 PID IPC 和不可变控制 Buffer 都不是合法
  WaitSource；第一个 waitable typed object arena 接入后才能依据对象/Thread quota
  核算容量，不能先造占位 source。
- 当前退出在单 hart、kernel `SIE=0` 的临界段内执行
  `FrozenForProcessExit -> revoke queue/root -> ThreadExited/finalize -> Process
  Vacant | Retired`，已经避免“先销毁地址空间、Thread 仍被调度”的所有权倒置；
  未耗尽 generation 的槽仍会立即复用，且没有 D90
  fact/receipt/tombstone/completion，所以只属于 CORE-1 机械顺序证明，不能替代
  LIFE-1。
- Process/Thread generation 已经禁止 wrapping：generation 达到最大值的槽在退出时
  进入 `Retired`，本次 kernel lifetime 不再复用，不能从最大值回到 1 制造 ABA。
- 当前表和 current projections 仍使用单 hart `UnsafeCell` 纪律。T5 以前不能让
  第二个 hart 同时调度这些 Thread；多 hart 需要 per-hart current projection、
  ready-queue 锁/原子状态迁移、remote wake 与 TLB/IPI 收口，不能直接把当前
  单 hart 写序列解释成 SMP 安全。

这一切已经通过完整 QEMU VERIFY 的 preempt/yield、IPC wait/wake、fault/exit 和
双 workspace 启动回归，但是尚未通过“两 Thread 同进程”“最后 Thread 1→0”与
多 hart 竞争。因此实现状态是 `IMPLEMENTED`，不是目标状态机已经 `VERIFIED`。

单所有权不变量与 guest 调度一致：一个 Thread 任一时刻恰好位于某 hart 的 Running、一个 ready queue、一个 WaitId、ThreadExited 或 FrozenForProcessExit 之一。preempt/yield 必须先把旧 Thread 从 Running 原子移回 Ready，再选择下一项；wake 只能把 exact Waiting Thread 放回 ready queue 一次。跨 hart wake 只更新目标调度队列并经内核 IPI/kick 边界提示目标 hart，不能直接改写另一个 hart 正在运行的寄存器帧。

LaunchOperation 在 Prepared 阶段建立初始 Thread 的 PC、stack/TLS mapping attachment 和 execution class；StartCommit 才允许它从 Created 进入 Ready。后续 Thread 默认只能由所属 Process 持有的 process-local ThreadCreate right 创建：调用方先经 MM 建立并 commit stack/TLS，内核再校验 entry 位于当前 executable MappingRecord、stack/TLS 属于同一 live lifecycle epoch、权限满足 W^X/guard 要求，并原子安装 thread attachment。外部 ProcessHandle controller 可以请求 stop/freeze，却不能指定一个 PC 向别人的地址空间注入线程。

Thread 数量、kernel stack、FaultWait、wait registration 和调度预算同时受 Process/workspace quota 限制。创建失败不会留下 Ready Thread 或只安装了一半的 stack attachment；create 与 D90 freeze 共用 lifecycle gate，freeze 先提交时返回 `ProcessExiting`，create 先提交时新 Thread 必须进入 D90 snapshot。

`thread_exit(status)` 只终止当前 Thread并发布不可伪造的 `ThreadCompletionRecord`。初始 Thread 返回不自动杀死仍在工作的 sibling；最后一个 live Thread 退出时，内核以 live-thread count 的唯一 `1 -> 0` 转换创建一次 ProcessExitOperation，进入 D90。并发的两个最后退出候选不能发布两个进程退出事实。任一 Thread 显式 `process_exit_declare(status)` 则按 D90 冻结全部 Thread；之后其他 Thread 没有继续跑 destructor/cleanup 的机会。

ThreadId/ThreadHandle 必须 generational。具有 Wait right 的 ThreadHandle 可以观察 completion，completion record 在所有合法观察者释放 handle 或 Process 最终回收前保留；join 不是读取可复用 slot 的瞬时状态，也不因第一个 waiter 读取就让其他授权观察者看到 NotFound。未处理的 MemoryViolation、非法指令和其他同步硬件异常默认终止整个 Process，因为 sibling 与 faulting Thread 共享可能已经损坏的地址空间；语言 panic 可以在 runtime 内 catch 或转换为 thread_exit，但不能伪装内核 fault。

#### 2.21.3 一个 wait core，既有 typed handle 直接成为 source

初期不建立持久 `WaitSet`、kernel mutex、semaphore、condvar 或一套新的公共 WaitHandle。每种已经存在的 typed object 只要需要等待，就在内核内部提供统一的 `WaitSource` 契约：stable generational `WaitKey`、当前 readiness predicate、单调 `ReadinessSeq`、有界 waiter registration 和 revoke/death 终态。

用户 ABI 的抽象是：

```text
wait_many(
  specs: bounded WaitSpec[],
  deadline: AbsoluteMonotonicDeadline
) -> ReadySet | DeadlineExceeded | Cancelled | SourceError

WaitSpec =
  HandleReady(TypedHandle, InterestMask, ObservedSeq)
  | AtomicValue(LocalAddress, Width, ExpectedValue)
```

Endpoint receive readiness、Invocation completion、Process/Thread completion、stream credit 和 typed resource readiness 都通过它们原有 handle 暴露，不再包一层通用文件描述符或公共 WaitHandle。空 specs 加 deadline 就是 sleep-until。一个 Thread 同时至多有一个 active WaitId；spec 数、registration 内存和 source fan-out 都有固定上限并计入调用 Process，避免用巨型 wait array 或反复 attach/detach 消耗内核 reserve。

`WaitSet` 后续只有在真实网络/GUI/runtime 基准证明反复注册或 bounded wait-many 分片成为主要成本时才重新讨论。即使届时增加持久 multiplexer，也必须复用本节的 WaitSource、sequence、revoke 和 terminal CAS，不能再定义第二套唤醒语义。

##### WAIT-1 当前实现切片：先固定 lost-wake 和 terminal 边界

`sos-kernel::wait::WaitCore` 已经实现一个固定容量的机制内核，并已接入 production
Thread bind/freeze/unbind 生命周期；它还没有接入 production trap/scheduler 的
阻塞与恢复路径。它内部只保存
generational `WaitSourceId`、每 Thread 一个 `WaitEntry` 和有界 registration pool；
`prepare_wait` 先做全量校验、第一次 poll 与 registration 容量预检，再把 entry 置为
`Registering`，`commit_wait` 二次 poll 后才允许进入 `Waiting`。任何 source ready、
deadline、cancel、revoke、provider death 或 freeze 都只能赢得一次
`Registering|Waiting -> Terminal` 转换。source 销毁也必须先完成这个转换和 detach，
再推进 source generation。

Wait core 同样不能把“调用者是内核代码”当成 Thread 身份证明。Thread table 发布
exact slot/generation 时必须先 `bind_thread(ThreadKey)`；之后 prepare 只接受这一个
绑定。finalization 的 `unbind_thread` 会拒绝仍处于 `Registering/Waiting` 的 Thread，
所以 D90 必须先用 `ProcessFrozen` 赢得 terminal 并 detach。Terminal result 在正常
返回路径由 `take_result` 消费，在 Process 已冻结时则允许由内核随 Thread 一起丢弃；
slot 绑定到新 generation 后，旧 ThreadKey/WaitId 只能得到 `StaleHandle`。这条规则
使 Thread slot ABA 和 WaitId 自身的 generation 成为两层独立校验，而不是依赖调用
顺序碰巧正确。

这里需要注意当前代码中的“terminal CAS”是语义，不是假装已经解决了 SMP：host
首切片在同一个可变 gate 内串行化全部状态变化；多 hart 接入时必须给这同一个状态机
增加锁或原子 transition，并继续保证 source state、registration detach 和 ready-queue
publish 的线性化顺序，不能另写一个绕过二次检查的 wake fast path。只有状态原来确实是
`Waiting` 的 WaitId 才进入 `WakeBatch`；`Registering` 时 ready 的 Thread 仍然 Running，
由 `commit_wait` 直接取得 terminal result。D90 freeze 获胜时则只 detach，不允许把
Thread 放回用户态 Ready。

当前 result 保存在 kernel-owned entry，wake path 从不保存或写入用户 VA；空 specs
已经表达 sleep-until，ClockEpoch、registration exhaustion、重复 source、stale source
generation 都有结构化结果。formal `prepare_wait_many` 也已经把 ABI target 接到这条
路径上：先用当前 Process 的 BufferHandle Read grant 读取 `count * 32` 的有界前缀，
按显式 little-endian 解码每条 `WaitSpec`；再对每个 target 重查 local handle 的
type/generation、grant deadline/revocation，由 exact object interface 解释 Wait right
和 interest mask。这个解析阶段只允许查询既有 facet，所有条目通过前不得创建 source、
挂 registration 或发布其他 effect；不同 handle 即使最终落到同一 WaitSource，也由
core 在 mutation 前按重复 source 拒绝。

deadline 不再要求每个子系统保存自己的 timer。WaitCore 直接扫描同一组 bounded
per-Thread entry：`next_deadline` 只比较 Registering/Waiting 的绝对 deadline，并在
发现混合 ClockEpoch 时返回 `ClockEpochMismatch`；调用方先以当前 epoch 执行
`expire_due`，让旧 epoch wait 进入 terminal，再查询最近期限。到期的 Registering
Thread 仍在 kernel 调用路径，只保存 DeadlineExceeded/ClockEpochMismatch 供
`commit_wait` 观察；只有此前真正 Waiting 的 WaitId 才进入 WakeBatch。初期 Thread
上限固定，确定性 O(ThreadCount) 扫描比新增 timer wheel 更少状态；真实 profile 证明
扫描成本成为瓶颈后才可在同一 API 后替换数据结构。尚缺的是把最近期限实际编程到
production timer interrupt，并在 ready-empty 时 WFI，不是再造一套 deadline 语义。

bind/cancel/unbind 已经接入 production Thread create 与旧 exit freeze，但这不表示
D90 已完成：当前退出仍缺 TerminationFact、attachment snapshot、receipt 和
CompletionRecord。mechanism library 中第一个真实 `WaitObjectAccess` 已由下节的
`InvocationAuthority` 实现，但 production composite object authority 仍未接入它，
mechanism Endpoint source 也已存在，Process/Thread source 仍未建立；per-Thread copyout、deadline
选择到 production timer 的编程/重编程、ready-empty WFI、
AtomicWaitKey/unmap/CoW 和跨 hart wake 仍属于 WAIT-1 后续切片。所以这一步证明的是
typed-source prepare 与等待状态机的机械边界，不是 `wait_control` 已经可以由 VU 调用。

#### 2.21.4 防止丢失唤醒和重复唤醒

一次 `wait_many` 至少按下列顺序执行：

1. 校验全部 handle type/right/generation、AtomicValue mapping 和 deadline epoch；对重复 WaitKey 归一化或拒绝，不能重复扣 registration budget；
2. 读取 readiness predicate/ReadinessSeq；已经 ready 时立即返回，不先睡眠；
3. 预留当前 Thread 的 WaitId 和全部 registration 槽，再把 waiter 挂到 source；任何中途失败原子拆除已经挂上的项；
4. registration 完成后重新读取 predicate/sequence。检查和登记之间发生过变化时直接消费该变化，不进入 Waiting；
5. 与 D90 lifecycle gate 一起把 Thread 从 Running 提交为 `Waiting(WaitId)`；
6. source ready、deadline、handle revoke、provider death、显式 wait cancel 以同一个 `Pending -> Terminal(cause)` 线性化转换竞争；单 hart 可以由统一 gate 实现，SMP 可以使用锁或 compare-and-swap，但只能有一个胜者把此前确实 Waiting 的 Thread 入 Ready 一次，其余路径只做 detach/观测，不能再次 enqueue；
7. Thread 真正恢复 syscall 时重新 poll 全部 specs，返回当前 ReadySet、sequence 和 terminal cause。

ready 是可重新检查的状态，不默认预留资源。例如两个 Thread 同时等待同一个 receive endpoint，都可能被告知 endpoint ready，其中一个先取走消息后，另一个 receive 得到 `WouldBlock` 并重新 wait；内核不能为了避免正常竞争把 readiness 偷偷升级成消息所有权。真正需要一次性所有权的对象应由它自己的 operation 返回 reservation/handle。

内核 wake path 只写 Thread 自己的 kernel wait-result slot，不再像当前 POC 一样切到另一个进程的页表或直接把消息写进对方保存的用户 VA。因为等待期间同 Process 的另一个 Thread 可能 unmap/CoW/回收那个 buffer；跨上下文写会把一个普通用户竞态升级成内核任意写或 panic。小结果可以从寄存器返回，大结果在 Thread 恢复 syscall 时按当时 MappingRecord copyout；copyout 不再合法时返回结构化 fault/error，不能使用旧翻译。

D90 freeze 与 wait terminal 竞争时，freeze 一旦提交就不再让该 Thread 返回用户态；它负责撤下所有 registration 并把引用纳入 exit attachment。source 在对象 revoke/reuse 前必须完成 waiter detach，generation 不匹配的 late wake 被丢弃并审计为 stale mechanism event，不能命中新创建的 Thread。

#### 2.21.5 Invocation、timeout 和 cancellation 的关系

caller-side 异步 Invoke 返回 generational `InvocationHandle`，其 completion/error/revocation 是普通 WaitSource；阻塞式 Invoke 是 start+wait+take-result 的同语义包装，合格的同内核调用仍可按 D85 direct handoff。provider-side 一次性 ReplyHandle 与 caller-side InvocationHandle 不是同一个 handle，双方都绑定 exact CallId/endpoint epoch/deadline。

timeout/cancel 结束的是等待或调用 continuation，不自动回滚 provider 已提交的业务 effect：

- reply/cancel/deadline 谁先在线性化点获胜，决定 caller 看到的 invocation terminal result；
- reply 已提交后到来的 cancel 返回 AlreadyCompleted；cancel 先提交后旧 ReplyHandle 失效；
- provider 是否已经修改文件、safe state 或设备队列，只能由该 OperationId 的幂等/事务契约回答，不能从“caller 没等到 reply”反推；
- 只取消 `wait_many` 不等于取消 Invocation。调用者必须显式消费 InvocationHandle 的 Cancel right，否则 operation 可以继续并在稍后完成；
- Process D90 会撤销/转移它拥有的 InvocationHandle 和 ReplyHandle attachment，不能留下指向已销毁 Thread 的 continuation。

##### IPC-1 当前实现切片：Invocation 对象先贯通唯一 wait core

当前 `sos-kernel::invocation` 已经把这一语义落为 fixed-capacity、typed generational
对象，而不是继续复用 PID `Message`。每个 live Invocation 固定保存：

```text
CallId = invocation object slot + generation
CallerProcess ObjectRef
ProviderProcess ObjectRef
Endpoint ObjectRef + nonzero EndpointEpoch
finite BootMonotonic Deadline + ClockEpoch
RevocationStamp
ImmutableRequest { ExpectedInterfaceRevision, OperationId, InlineCount, InlineWords }
WaitSourceId
Pending continuation reference + handle/queue/Reply references
Pending | Terminal(transport status, provider status, inline words)
```

创建原语接收 `now`，在分配对象槽或 WaitSource 前拒绝已到期 deadline 和跨
ClockEpoch；因此未来 Endpoint dispatch 不能先发布调用、再等 timer sweep 修补一个
本来就不应开始的 operation。初始两个引用分别属于即将交给 caller 的
InvocationHandle 和 kernel-owned Pending continuation。关闭最后一个用户 handle
只减少前者，不会把 Close 偷换成 Cancel；provider 仍可完成 operation。terminal
transition 释放 continuation 引用，无观察者时立即销毁 WaitSource 并推进对象
generation；仍有 duplicate handle 时 immutable inline terminal record 保留到最后一个
引用释放。

底层 `reply` 只能由当前 composite ReplyHandle 消费路径调用，不是接受用户自报字段
的 ABI。它除 exact Invocation generation 外，还逐字匹配当前
provider Process ObjectRef、Endpoint ObjectRef 和 EndpointEpoch；任一不符均在 effect
前返回 `OperationDenied`。Reply、显式 Cancel、deadline/ClockEpoch 和 provider death
使用同一 `Pending -> Terminal` 提交点，先到者发布 Invocation Terminal readiness，
后到者只得到 `AlreadyCompleted`，不能覆盖既有结果。Reply 到达时若当前时刻已经达到
deadline，deadline terminal 获胜，provider status 不再发布。

`InvocationAuthority` 同时持有 Invocation arena 和 WaitCore，是当前单 hart 的联合
authority gate。terminal readiness 发布、registration detach、Waiting Thread 唤醒、
continuation release 与零引用 source 销毁都在这个 gate 内完成；SMP 只能给同一边界
加锁/原子化，不能拆出独立 reply fast path。Invocation 的 wait facet 只接受带
`Invocation.Wait` right 的 grant，且 interest mask 当前只能是 `Terminal`。因此
猜中 raw handle、CallId、provider PID 或 WaitSource 数值都不构成调用/回复/等待权限。

这一切仍不是完整 IPC。terminal status/inline 是可重复读取的 immutable
fact；result handles 则已先为 caller 预留 slots，并把 ReplyHandle 一次消费、
Invocation terminal 与 Move/Delegate publish 收束在同一 composite gate，只能由
object-level one-shot `TakeResult` 取得。trusted provider 目前仍只由 exact Process
ObjectRef 表达，caller/provider HandleTable 也仍由 host composite 调用者传入，
还没有从完整 ExecutionContext 与 production Process registry 自动导出。完整
CallContext 的 delegation/audit/charge、resource charging、reclaim
reserve、D90 snapshot、production object routing/trap 和 direct handoff 仍未实现。
host Blocking 融合已等于 Start/wait/TakeResult。当前切片已证明
InvokeStart/Send/Receive/Reply/TakeResult 的对象生命周期、回复防伪、
单向事件入队背压、双向 attachment 所有权与 WAIT terminal 可以共用一条机制，但不构成
production ABI cutover。

这一区分也适用于 page fault 和 shutdown：FaultWait 使用同一个内核 wait core 和预留槽，但它是 PagerBinding 内部机制，没有可交给应用的 WaitSpec；shutdown deadline 到期会触发上层 forced state transition，不是简单唤醒一个仍可继续工作的线程。

#### 2.21.6 AtomicWait 的稳定身份

Native runtime 需要 futex 类的低成本同步，但用户 VA 只在当前 MappingRecord 中有意义，不能作为跨进程 capability 或全局 wait key。`AtomicValue(LocalAddress, Width, ExpectedValue)` 进入内核后解析为：

```text
AtomicWaitKey =
  MemoryObjectId + ObjectGeneration + ByteOffset + SyncEpoch

WaitRegistration additionally binds
  ProcessId + ThreadId + MappingId + MappingEpoch
```

内核只允许自然对齐、受支持宽度、当前可读且带 `AtomicWait` 权的 mapping。普通同进程 anonymous MemoryObject 可以承载线程同步；跨进程使用必须来自双方获授权的 shared MemoryObject/SharedRegion，不能因为知道相同 VA 数字就互相 wake。waker 也从自己的 mapping 解析到同一个 object/offset 后才能 `atomic_wake_one`/`atomic_wake_n`。

wait 时先以原子方式读取值：不等于 ExpectedValue 就返回 `ValueChanged`；相等才按 §2.21.4 登记并再次检查 sequence/value。wake 只是性能提示，允许 spurious wake，用户库必须循环读取条件。unmap、permission revoke、object destruction、mapping epoch 变化会取消该 registration；PrivateCow 后的 waker 解析到新 MemoryObject，不再错误唤醒旧共享对象的 waiter。需要跨进程长期同步的区域必须明确使用 non-CoW shared contract。

初期不实现 PI-futex 或让内核解释 mutex owner。AtomicWait 没有可信 owner，恶意/死亡线程也可能永远不 wake，所以 pager、PM、shutdown、reclaim reserve 等 SYSTEM 关键闭包不得依赖普通共享内存锁获得 liveness；跨服务关键链使用 typed IPC、deadline 和 D85 的有界 budget/priority donation。用户库可以在 Process 内构造 mutex/condvar/semaphore，但其业务正确性仍由库负责。

#### 2.21.7 BootMonotonic、workspace 时间视图与 deadline

内核安全时间不是 wall clock，而是 machine generation 内的：

```text
MonotonicInstant {
  ClockEpoch,
  Ticks
}
```

HiveBase 维护 `BootMonotonic` 权威并向 SoS kernel 提供 timer deadline/now 机制。ClockEpoch 在无法证明连续性的 machine reboot、timer source reset 或恢复边界推进；不同 epoch 的 instant 禁止直接比较。所有 kernel wait、IPC deadline、runtime CAP expiry、shutdown、reclaim 和 restart backoff 使用绝对 monotonic deadline，relative duration 只在 libOS/runtime 读取 now 后转换一次，避免层层转发累积漂移。

普通 VU 看到的是当前 workspace 的 monotonic view：它可以有固定 offset 和受 policy 限制的分辨率，但必须单调、可由内核无歧义转换到 BootMonotonic。该时间在 workspace 被后台化、停止调度或有界 freeze 时继续前进；恢复后已经过期的 timer/CAP/lease 立即按过期处理，不能通过主动冻结自己延长授权。跨 workspace Invoke 不信任 payload 中的绝对 ticks，kernel/gateway 把已经校验的剩余 deadline 重封进 CallContext，并且只能缩短。

高精度 raw `rdtime` 默认不直接开放给普通 VU，避免绕过 workspace time view 和分辨率策略；基线用 syscall/只读受控 time view，只有基准证明读取开销显著时才增加可校验的只读 fast page。wall clock、时区、日期和 NTP 校时属于用户态时间服务，可以跳变或不可用，不能直接决定内核 timeout、D99 clean shutdown、CAP 是否仍有效或资源是否可以复用。需要“某个现实日期到期”的长期授权，未来由持久授权服务重新求值；当前 runtime deadline 在 reboot/ClockEpoch 改变后失效，而不是猜测新旧 wall time 的对应关系。

初期不增加公共 Timer 对象。runtime 自己维护 timer heap，把最早 absolute deadline 交给 wait_many；周期 timer 也由 runtime 依据原始 phase 计算下一次绝对时间，避免每次 `now + period` 累积漂移。内核只从实际 Registering/Waiting Thread 的 bounded entry 导出最近期限；当前固定 Thread 上限下直接扫描，只有 profile 证明有必要时才在同一语义后替换为 queue/timer wheel。deadline 到期始终走统一 terminal CAS。

#### 2.21.8 调度预算、唤醒和真正的 idle

wake 只使 Thread 具备 Ready 资格，不凭空增加 CPU budget、提升 priority 或改变 workspace quota。IPC direct handoff 的 donation 仍服从 origin budget、priority ceiling、deadline 和调用深度；调用完成/取消后未用预算归还，不能被 provider 永久保留。AtomicWait 因为没有可信 owner，不进行隐式 priority inheritance。

SYSTEM root 使用与普通 Thread 相同的调度状态机。BootServiceSet 可以为 pager、PM、shutdown/reclaim control path 明确预留有界 recovery CPU budget、priority ceiling 和每周期上限，这解决的是“资源压力时仍能推进恢复”，不是授予 SYSTEM 无界自由执行。reserve 使用和耗尽必须计数/审计；reserve 仍无法推进时按相应 generation unhealthy/forced path 升级，不能无限抢占普通 workspace。

当 ready queue 为空时，内核读取最近的合法 wait deadline，编程 timer，然后进入 WFI/平台 idle；IPC、timer、device interrupt 或跨 hart kick 重新产生 Ready Thread。`所有线程 Waiting` 是事件驱动系统的正常状态，不再等同于内核死锁并 halt。真正的死锁/饥饿由有界 watchdog、等待图诊断和服务 health contract 报告，但诊断不能凭“当前没有 Running”直接关机。没有任何未来 deadline 的系统也可以等待外部 interrupt；机器掉电只能走 D99 显式 operation 或 fatal policy。

idle 不能实现成 trap handler 内调用当前 `halt()->wfi`。trap 临界区仍关闭中断，且
CORE-1 把 kernel-domain trap 定义为确定性 panic；在这个域里睡眠既没有可恢复的
Thread ownership，也可能只积累 pending interrupt 而无法经过正确 trap return。
调度器必须先原子提交“没有 Running 用户 Thread + 当前 hart 进入 kernel-owned idle
context”，按 `next_deadline` 编程 timer，处理编程前后已经到期/已经产生 Ready 的竞态，
再从具有明确 trap-entry/return 语义的 idle domain 开中断并 WFI。wake 只把目标 Thread
入 Ready 并 kick idle hart；idle context 随后经普通 scheduler 选择并恢复 exact
Thread frame。错误终止的 `halt` 永远不参与这条路径，避免把 panic 停靠误报成系统
可唤醒 idle。

#### 2.21.9 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| source 在检查后、registration 前 ready | 二次 predicate/sequence 检查发现变化，Thread 不睡眠 |
| 两个 source、timeout 与 cancel 同时到达 | 只有一个 terminal CAS 把 Thread 入队；恢复后重新 poll 得到完整 ReadySet/原因 |
| handle/Thread slot 已复用后收到旧 wake | generation/WaitId 不匹配，丢弃 stale wake，不能命中新对象 |
| 同 Process 另一个 Thread unmap wait output buffer | wake 不跨上下文写用户 VA；恢复 copyout 时重新校验 mapping |
| wait specs/注册资源耗尽 | 原子返回 ResourceExhausted，Thread 保持 Running；不得半挂 waiter |
| endpoint 被其他 waiter 先消费 | 当前 operation 返回 WouldBlock，调用者按新 sequence 重试 |
| AtomicWait mapping 被 unmap/CoW/revoke | registration 被取消或 spurious wake；旧 object key 不跟随到新对象 |
| Thread exit 与最后线程计数竞争 | 只有唯一 1→0 转换创建 ProcessExitOperation；ThreadId 不提前复用 |
| D90 与 wait/create 并发 | lifecycle gate 决定先后；freeze 后没有 Thread 返回用户态或新建成功 |
| workspace freeze 后恢复 | BootMonotonic 继续，过期 deadline 立即终止；不能延期 CAP/lease |
| wall clock 回拨/跳变 | 只影响用户态显示/策略重求值，不改变内核已有 deadline |
| SYSTEM recovery reserve 耗尽 | 结构化升级 unhealthy/forced，不无限执行、不静默饿死普通线程 |

#### 2.21.10 当前 POC 的取代与迁移顺序

历史 `ProcessContext { regs, sepc, satp, state, queue }` 曾把 Process、唯一 Thread、IPC queue 和调度状态揉在一个固定槽里；`Running/Blocked/Exited` 同时承担线程调度和进程槽生命周期。CORE-1 已经拆掉这个结构，当前调度器只消费独立 Thread 的 Ready/Running/Waiting 状态；WAIT-1 也已有独立的 generational WaitId、registration、二次检查和 terminal 机制。不过 production IPC 还没有调用这个 core，仍直接经目标页表向等待 Thread 保存的 recv VA 写消息；全部 Waiting 仍被判为无可运行项并 halt，deadline 仍直接比较裸 `rdtime`，ThreadHandle、join、恢复时 copyout 与统一 lifecycle gate 也尚不存在。所以当前代码证明的是所有权拆分和 wait 机械状态转换，不构成 D100–D102 已经整体实现。

迁移顺序必须保持每一步可验证：

1. **已完成第一切片**：拆出 Process/Thread/TrapFrame、initial Thread 和 per-Thread kernel stack，保留单 Thread/process 行为跑通现有调度；generational Process/ThreadHandle 仍归 AUTH-1；
2. **已完成机制首切片**：建立固定容量 wait core、kernel-owned wait-result、registration 后二次检查与唯一 terminal transition；下一步把它绑定真实 Thread/lifecycle gate，并把 IPC recv 从跨上下文写用户 buffer 迁到恢复时 copyout；
3. 接入 Endpoint/Process/Thread/Invocation readiness 和 bounded wait_many，再实现 AtomicWait/AtomicWake；
4. 引入 ClockEpoch、BootMonotonic/WorkspaceMonotonic 转换、absolute deadline queue 和 ready-empty WFI；
5. 最后扩展多 Thread/process、跨 hart wake、fault/D90 竞态、registration exhaustion 和时钟/freeze fault injection，再基于基准决定是否需要 WaitSet/time fast page。

Native ELF/WASM StartupBlock 可以在第 1 步固定初始 Thread layout，但 thread ABI、wait spec 字节布局、宽度/上限和 clock tick 单位仍应形成独立可测试规格，不能由当前 struct 偏移或 syscall 编号自然长成事实标准。

### 2.22 标准流、终端会话、workspace 焦点与多 shell 契约（D103–D107）

ScriptOS 的交互不能建立在“当前 UART 属于哪个 PID”上。标准输入输出首先是进程启动时显式授予的 byte stream；terminal 是在这些 stream 之上的用户态 presentation/control 服务；workspace focus 则是 HiveBase 的调度与物理交互路由事务。这三层分开以后，切换 workspace 不需要重写每个进程的 stdio，shell 崩溃不会销毁 terminal session，pipe 也不会借用文件系统模拟。

本节确认的四条总不变量是：

1. 应用的 stdio 始终连接稳定的 `TerminalSession` 或其他 exact stream endpoint；workspace 切换只替换 session 外侧的 seat binding。
2. `WorkspaceFocusOperation` 由 HiveBase 线性化；调度 foreground 与交互绑定引用同一个 `FocusEpoch`，切换窗口内输入 fail-closed，旧事件不得改标签投递给新 workspace。
3. terminal detach 不产生 EOF；presentation state 与有界 scrollback 留在原 session，超限历史可以显式截断，但需要可靠保存的输出必须写文件或日志 sink。
4. shell 遵守 `InteractiveShellEntryContract-v1`，每个 session 同时只有一个 controller lease；并行 shell 使用多个 session，同 session 的嵌套/替换使用事务化 `ControllerHandoff`，不依赖固定 shell PID、内核 process group 或 shell 专用 syscall。

#### 2.22.1 StartupData 与 InitialHandleTable

`StartupBlock` 只是总称，必须分成不可伪造权威之外的启动数据与显式 handle 表：

```text
StartupContext
├── StartupData                 immutable, bounded, length-coded
│   ├── EntryContractId
│   ├── argv[]
│   ├── EnvBlock mapping reference     absent only for NoEnvironment EntryContract
│   └── ABI/action display metadata
└── InitialHandleTable          typed, generational, rights-bounded
    ├── StandardInput?
    ├── StandardOutput?
    ├── StandardError?
    ├── WorkingDirectory?
    ├── Namespace
    ├── ProcessSelf
    └── entry-contract-specific handles
```

真实 `UserId/WorkspaceId/PackageInstanceId/ProcessId`、当前 HandleTable、namespace
revision 和 charge owner 仍由内核可信执行上下文与 assembler（root 为
BootServiceSet）sealed LaunchOperation/StartCommit permit 绑定；PM 只保存并转交
内核已盖章的 ProcessSnapshot，不能补填这些字段。`StartupData` 中即使存在便于
展示的同名字段，也不构成授权依据。argv 与 EnvBlock 都是有界、长度编码、只读的
启动投影，禁止依赖调用者用户地址或无上限字符串。环境变量只能影响应用自己的
普通策略：它不能选择 `/deps` 绑定、loader、pager、provider、namespace、DataGrant
或设备权限。`PATH` 在原生 shell 中至多是 `/bin` ActionView lookup 策略，不能把
任意文件变成 executable authority。

##### Workspace Environment Service：base、session branch 与 process snapshot（D116）

workspace env 的唯一持久权威是 SYSTEM control workspace 中的统一 Workspace
Environment Service，不是 shell 内存、assembler 临时 map、普通 VFS 文件或内核。
服务实现用户不可替换，但值可以由持有相应写 capability 的用户工具修改；服务必须
从 sealed caller context 取得 workspace/user scope，拒绝 payload 自报身份。

同一个服务托管三层 revision：

```text
Workspace Base Environment             persistent, per WorkspaceGeneration
        ↓ derive
Session Environment Branch             per shell/session, persistent across shell handoff
        ↓ seal for LaunchOperation
Process Environment Snapshot           immutable EnvBlock mapped read-only
```

Workspace base 使用不可变 `WorkspaceEnvRevision`：

```text
WorkspaceEnvRevision
├── WorkspaceId + WorkspaceGeneration
├── RevisionId + ParentRevisionId
├── CanonicalEnvironmentMap + ContentDigest
├── CommitSequence
└── AuthorIdentityFact
```

修改必须提交 `expected_revision + bounded mutations` 并以 CAS 产生新 revision；并发
写冲突返回 `RevisionConflict`，不能 last-writer-wins 静默覆盖。base revision 属于
workspace metadata，随 workspace snapshot/clone/rollback 选择 exact revision，不作为
`/data` 中可绕过服务编辑的普通文件。服务自身通过声明 `NoEnvironment` 的普通
EntryContract 由 assembler 启动，从而不形成“先有 env 才能启动 env 服务”的循环。

普通 `export KEY=value` 修改当前 session branch；显式的
`workspace-env set/commit` 才以具有 `WorkspaceEnvWrite` right 的操作更新 workspace
base。多个 terminal/shell session 可以从同一 base 派生不同 branch；shell 替换、
controller handoff 或 workspace 切出/切回不自动销毁 branch。进程内 `setenv()` 只改
libOS 本地 overlay，既不写回 session，也不写回 workspace。持有 spawn/EnvDerive
rights 的进程若要把 local overlay 传给新进程，必须向 Environment Service 提交有界
mutation 派生新的 EnvViewHandle，再把 exact handle 交给 assembler；系统不隐式复制
父进程内存中的字符串表。

裸 RevisionId 不是选择凭证。Environment Service 签发 scoped `EnvViewHandle`：

```text
EnvViewHandle
├── WorkspaceGeneration
├── BaseRevision + SessionBranchRevision
├── VisibleKeySet
├── Expiration + RevocationEpoch
└── ViewDigest
```

shell/spawner 向 assembler 交付 exact EnvViewHandle，而不是自报 `KEY=value`。assembler
核对同一 workspace generation、EntryContract/package 声明的 key allowlist 和 view
有效性；Environment Service 生成 canonical EnvBlock，SYSTEM MM 把它映射到 Startup
Arena，InitialLayoutSeal/StartPermit 同时绑定 `EnvRevision + ViewDigest + MappingId`。
运行中的 `getenv()` 由 libOS 直接读取该只读映射，稳态零 IPC；base/branch 后续更新
只影响新 LaunchOperation。确需 live config 的应用必须另获显式 watch/service handle，
不能让同一启动页在背后可变。

key 大小写敏感并使用受限 ASCII identifier，value 为无 NUL 的 UTF-8；duplicate key、
非法编码和超过单 key/value/总 map 上限的输入全部拒绝。canonical encoding 按 key
排序；服务存字面值，不执行变量、`~`、command substitution 或路径展开。

env 永不成为权限事实：cwd/namespace/stdio/DataGrant/device 走 typed handles，真实
身份走 sealed ExecutionContext，secret/token 走 credential capability。`HOME`、
`PWD`、workspace id 等兼容字符串至多是显示提示，任何 provider 都不得据此授权。
Environment Service 故障不影响已有 EnvBlock；需要 env 的新启动在 Resolve 阶段
fail-closed，只有 EntryContract 明确声明 `NoEnvironment` 才可在服务不可用时继续。

handle 不做 Unix 式“复制整个父进程 fd table”隐式继承。shell/调用者只能向
assembler 提交期望的 stream binding 与自己有权提供的 source handles；assembler
在 LaunchOperation 中逐槽批准 `Move`、受限 `Delegate` 或新建 endpoint，PM/内核
只执行已批准参数。未列出的 handle 不进入子进程，delegate 只能收窄
rights/deadline/interface-scoped operation budget/delegation depth。

InitialHandleTable 不接受 `Borrow`。这里的 BorrowScope 属于一次 invocation，
StartCommit 返回后必须统一回收；把它放进初始表会把临时调用引用静默升级成进程
生命周期引用。需要共享长期入口时由 assembler 批准受限 Delegate；需要唯一所有权
时使用 Move；新建 endpoint 则由启动事务直接持有新对象的初始 reference。

`Move` 在 Prepared 阶段把 source slot 从 `Occupied` 变成
`Escrowed(LaunchOperationId, exact generation)`：原持有者暂时不能使用，目标进程
也只能持有不可见的 reserved entry。StartCommit 在发布目标表的同一线性化点永久
消费 escrow；abort 则把原 source slot 恢复为 `Occupied`，raw handle/slot/generation
逐字不变。禁止先 Close 推进 generation，再“补发一个差不多的 handle”；那会破坏
等待者、审计和幂等重试。所有启动数据、初始 handles、stream endpoint attachment、
ExecutionContext、AddressSpace、首 Thread 和目标 HandleTable 都在 Draft/Prepared
阶段建立，并与 D90 lifecycle gate 一起由 `StartCommit` 一次发布；提交前失败必须
原子撤销已经 escrow/reserve 的 handles，提交后不得再偷偷补 stdin、身份或扩权。

Native libOS 可以把三个标准槽在进程内部适配成 `0/1/2`，WASI adapter 可以映射到同一组 host streams；数字 fd 与 WASI resource 都只是局部 ABI，不成为内核公共命名空间。没有输入输出的 headless service 可以缺省相应槽，应用必须看到明确的 `NoStandardStream`，不能自动回落裸 UART。

#### 2.22.2 ByteSource、ByteSink 与匿名 ByteChannel

标准流只需要两个最小接口：

```text
ByteSourceHandle: Read / PollReadable / Close
ByteSinkHandle:   Write / Flush / PollWritable / Close
```

两者都是 generational typed handle，read/write 通过 §2.21 `WaitSource` 暴露 readiness；小数据可以 inline，大块数据复用 D87 `BufferHandle`/credit data plane。接口实现可以来自 terminal、匿名 channel、文件、日志或受控 adapter，但调用者不能根据裸地址、PID 或文件路径冒充 endpoint。

每个 sink 还公开两项不可伪造的能力属性，而不是让程序从路径猜测：

- `DeliveryClass = LosslessStream | PresentationStream`：匿名 pipe 和文件是 lossless 数据通路；terminal 是 presentation 通路，字节被 terminal state machine 消费后，其旧 scrollback 可以按明确规则截断。
- `DurabilityClass = Volatile | Flushable | DurableReceiptCapable`：`Flush` 只表示该 provider 定义的缓冲边界已经完成，不自动等于持久介质落盘。只有持久 store 返回的 durable receipt 才能参与 D99 clean shutdown 或业务事务证明。

匿名 `ByteChannel` 由内核/IPC 机制层维护 source/sink endpoint、generation、bounded credit、readiness sequence 与 close 事实，字节本身可以经 bounded ring/buffer data plane 传送。它不解释文本、编码、换行、terminal escape 或 shell 语法。正式语义是：

- 同一 writer 的字节顺序保持；多个 writer 共享 sink 时只保证每个 writer 的程序顺序，以及不超过公开 `AtomicWriteLimit` 的单次 write 不被其他 writer 拆入。跨 writer 的业务顺序必须由上层协议定义。
- write 允许 partial result；credit 耗尽时返回 `WouldBlock` 或经 §2.21 等待，禁止无界内核缓存。读端同样必须处理 partial read。
- 最后一个 writer handle 关闭且已接受的 buffered bytes 被读尽后，reader 才观察 EOF。session detach、workspace background、一个 writer 退出或暂时没有数据都不是 EOF。
- 所有 reader 关闭后，后续 write 返回 `BrokenStream`；ScriptOS 不用 `SIGPIPE` 隐式杀进程。D90 关闭进程持有的 endpoint attachment，参与 launch 的 shell与 assembler 也必须丢弃自己的多余副本，否则 EOF 会被泄漏的 writer handle 永久推迟。
- channel 容量、buffer pages、等待 registration 和复制/映射成本计入 origin workspace/process；SYSTEM reserve 不得用来吞掉普通应用的无限输出。

#### 2.22.3 重定向、真实 pipeline 与完成事实

文件服务为已授权文件对象提供同一个 ByteSource/ByteSink 契约，因此 `<`、`>`、`>>` 和 stderr 重定向只是在 LaunchOperation 中选择 exact initial handle。shell 可以请求只授予某个目标文件的 sink，而不是把整个目录 DataGrant 交给子进程。create/truncate 在 child `StartCommit` 前完成时已经是用户可见文件 effect；当前不伪称它与进程启动构成一个跨 VFS/PM 事务，失败时 shell 必须报告“重定向已创建/截断但进程未启动”。

`p0 | p1 | ... | pn` 的正式执行路径是：

1. shell 通过 assembler action lookup 把每个命令解析为绑定 exact AssemblyRevision 的 ActionHandle；
2. 建立 `n` 个有界 ByteChannel，把相邻 stage 的 sink/source 逐槽放入各自 InitialHandleTable；
3. shell 把 pipeline topology 与已有 handles 作为请求交给 assembler；assembler 为每个 stage 独立固定 namespace、load plan、CAP 与 stream bindings并编排 LaunchOperation，PM 发起已批准的进程创建，内核机械安装 lifecycle/handle attachments；
4. assembler 在不要求所有进程“同时一条指令启动”的前提下连续推进 StartCommit，使所有已提交 stage 并发运行；shell 立即关闭自己不再需要的 channel 副本；
5. shell 通过 exact ProcessHandle/CompletionRecord 等待每个 stage，并按 shell 自身策略计算 pipeline status。

中间 stage 启动失败时，尚未提交的 launch 全部 abort；已经提交的 stage 由 shell持有的 ProcessHandle 请求停止，所有多余 endpoint 都要关闭，使 reader 获得 EOF、writer 获得 BrokenStream，而不是永久挂起。这里不新增“原子进程组”：一次 pipeline 的 ProcessHandle 集合由 shell 在用户态持有，Ctrl-C/stop 对集合中的 exact generation 逐一发起，任何失败都返回结构化结果。

普通 child completion 来自 D90 `CompletionRecord`，至少绑定 exact ProcessId/generation、ExitKind、ApplicationStatus、termination cause 和单调时间；PM 不再把“最后退出码”写入 shell 的固定共享 W-block。pipeline 采用最后 stage、pipefail 或自定义聚合规则都属于 shell policy，不能反向改变 PM 的死亡事实。

LaunchOperation 的进程生存关系使用 `LifetimePolicy = BoundToLauncher | Detached | AssemblyManaged`：前台命令通常 BoundToLauncher，显式后台任务可 Detached，服务由 AssemblyManaged。初期不实现 POSIX session/process group/job-control signal。只有出现“任务必须跨 shell crash/reattach 存活，并要求组级 freeze、原子预算或组级授权”的真实需求时，才允许另立 `ExecutionScope` ADR；不能先复制 Unix process group 再寻找用途。

#### 2.22.4 TerminalSession 是稳定中间层

交互路径固定为：

```text
physical input/output device
  -> trusted device/input adapter
  -> InteractiveSeat
  -> SeatBinding
  -> TerminalSession(workspace generation)
  -> ForegroundBinding
  -> shell or foreground launch-set streams
```

`InteractiveSeat` 表示一套可以承载本地交互的物理输入与显示输出。当前基线只有一个 local seat 和一个机器级 foreground workspace；`SeatId` 仍必须 generational，为未来多 seat 保留无歧义身份。未来多 seat 若需要同时影响 scheduler foreground，必须先定义新的 focus-domain policy，不能让两个 provider 各自声称“全机前台”。一个 workspace 可以拥有多个 TerminalSession；一个 session 在当前基线最多绑定一个可输入 seat，不提供多个 seat 同时控制同一 session。只读镜像也后置，避免借“镜像”产生第二个输入源或 controller。

`TerminalSession` 是 SYSTEM Terminal Provider 持有的 workspace-scoped 虚拟终端，绑定 exact WorkspaceGeneration，并至少拥有：

- terminal input/output endpoints 与 terminal profile；
- current presentation/screen state、geometry revision、有界 scrollback；
- `SeatBinding`、`ForegroundBinding` 与各自 epoch；
- current `ControllerLease` 与 controller epoch；
- input/output sequence、detach/truncation/controller-lost 等 typed events。

assembler 激活带 `InteractiveProfile` 的 workspace 时，先请求 provider 为 exact WorkspaceGeneration 创建/恢复 TerminalSession，再把 session-scoped stdio/controller handles 放入 ShellAction 的 LaunchOperation。没有 InteractiveProfile 的 headless workspace 不会凭空获得 shell或 seat；把它切为交互目标必须先由有权主体显式生成新的装配/会话操作，`WorkspaceFocusOperation` 不能让 Terminal Provider自行挑一个 shell补齐。

应用 stdio 连接 TerminalSession，而不是 InteractiveSeat 或 UART。因此 A 切到 B 时，A 中仍运行或冻结的进程无需换 handle；其输出只进入 A 的 session，重新切回时再从 A 的 presentation state 继续显示。文件、匿名 pipe 和日志 sink 完全不参与 seat switch。

`ForegroundBinding` 是 session 内部的输入/control 路由事实，由持有当前 ControllerLease 的 shell建立，目标是 exact process/launch set 与标准输入入口；provider 必须校验目标属于同一 WorkspaceGeneration、持有该 TerminalSession 的 input attachment，且调用者确实持有对应 ProcessHandle/control right，不能接受 payload 中的裸 PID。它不是内核 process group，也不赋予 workspace focus right。每次 read 操作捕获 current `ForegroundEpoch`，完成前若 foreground 已变更，旧操作返回 `NotForeground`/cancel，不得消费新 foreground 的输入。原 handle 可以在进程以后再次成为 foreground 时发起新 read，因此不需要通过改写进程 fd 来恢复任务。

SYSTEM Terminal Provider 是高信任 VU 服务：它能观察物理按键与各 session 的 presentation，普通 workspace 不能替换、调试或登录。它从设备服务获得 typed input/display interface，不获得或接管 MMIO ownership；它也不选择 workspace、shell 包或应用，不解析 `/bin`。每个 input/output/control endpoint 在签发时已经绑定 exact TerminalSession/WorkspaceGeneration，provider 依据内核盖章 CallContext 与 endpoint binding 路由，拒绝 payload 自报的 SessionId/UserId/WorkspaceId。HiveBase 持有 workspace focus/scheduler 权威，assembler 持有 session 的 `InteractiveProfile` 与 shell启动/恢复策略，内核只执行 handle/epoch/route/wait 等机械约束。

#### 2.22.5 四类 epoch 必须分开

“同一 epoch”只适用于同一个状态机，不能拿一个全局整数掩盖不同生命周期：

| Epoch | 权威 | 保护的竞态 |
|---|---|---|
| `FocusEpoch` | HiveBase | 当前机器 foreground WorkspaceGeneration 与 scheduler/seat focus commit 的 ABA |
| `SeatBindingEpoch` | Terminal Provider，受 FocusCommit 约束 | 某 seat attach 到哪一个 exact TerminalSession；旧物理输入和旧 attach permit |
| `ForegroundEpoch` | Terminal Provider，受当前 ControllerLease 操作 | session 内 shell/前台 launch set 的切换、旧 blocked read 消费新输入 |
| `ControllerEpoch` | Terminal Provider | shell crash、controller replacement、嵌套 shell handoff 后旧 lease 继续控制 |

另外，WorkspaceId、TerminalSessionId、ProcessId、SeatId 本身都带 generation。event、permit、handle 或 reply 只绑定它实际需要的 exact generations/epochs；不得因为 `FocusEpoch == ControllerEpoch` 数值碰巧相同就接受，也不得在 slot 复用后只比较裸 id。epoch wrap 前必须停止该 generation 或扩大表示，不能静默回到旧值。

#### 2.22.6 WorkspaceFocusOperation 的唯一提交点

workspace switch 的状态机为：

```text
FocusRequested
  -> TargetPrepared
  -> SeatBindingPrepared
  -> FocusCommitted
  -> OldWorkspaceBackgrounded
  -> OldWorkspaceFrozen | OldWorkspaceRunningInBackground

pre-commit failure -> Aborted, old focus remains authoritative
```

成功路径如下：

1. 调用者必须持有 generational `WorkspaceFocusControl`，请求中固定 old/new WorkspaceGeneration、SeatId、operation id 与 absolute deadline；payload 自报身份无效。
2. HiveBase 校验目标可进入 foreground 后，先让目标 workspace 恢复最小 scheduler/terminal/assembler 闭包。此时目标仍不能收到 physical input。
3. SYSTEM Terminal Provider 预备目标 presentation，暂停 seat 的新输入分发，并返回一次性 opaque `SeatBindingPermit`。permit 精确绑定 SeatId、old/new TerminalSession generation、预期 next FocusEpoch/SeatBindingEpoch、operation id 与 deadline；它不能被复制、改目标或跨 operation 重放。
4. HiveBase 重新校验 target generation、permit、shutdown/lifecycle gate 后，在一个线性化点提交 `FocusRecord(new workspace, new FocusEpoch)`；scheduler foreground 事实和 terminal binding 授权都引用该记录。这里的“原子”是唯一逻辑事实，不要求 HiveBase 与用户态 provider 在同一 CPU 指令同时写内存。
5. Terminal Provider 只能在观察到 exact FocusCommit 后消费 permit、推进 SeatBindingEpoch、attach 新 session，并恢复 physical input。提交与 attach 之间输入保持关闭；宁可短暂无输入，也不能让 A/B 双投递。
6. 新 session 获得 `SeatAttached(FocusEpoch, SeatBindingEpoch, GeometryRevision)`；旧 session 获得 detach event。之后才把旧 workspace 标为 background，并按 D73 对非 daemon 做有界 freeze。旧 workspace freeze 不能提前到 commit 之前，否则一个准备失败会让当前用户界面无故被冻结。

commit 前任何校验、target resume、presentation prepare 或 permit 步骤失败，都撤销临时状态并继续使用旧 binding。commit 后不能因 provider ACK 丢失就暗中切回旧 workspace；HiveBase 的 FocusRecord 已是事实，新 workspace 暂时处于 `FocusedButInputUnavailable`，Terminal Provider/replacement 必须按 FocusEpoch 对账。切回 A 是新的 WorkspaceFocusOperation，而不是回滚旧 operation。

并发请求按 HiveBase operation id/FocusEpoch 串行；后到请求引用陈旧 old epoch 时返回 `StaleFocus`。D99 `ShutdownCommitted` 关闭新的 focus admission：未提交 operation abort，已提交 operation 只完成 fail-closed 收口后进入 shutdown。target workspace 在 commit 前死亡或 generation 变化会使 permit 失效；commit 后死亡则进入无交互目标/恢复策略，绝不能把同 id 的新 generation 自动接到旧 seat。

#### 2.22.7 输入、terminal profile 与控制事件

物理输入在可信采集边界被组成有界 `InputBatch` 并盖章：

```text
InputBatch {
  SeatId + generation,
  FocusEpoch,
  SeatBindingEpoch,
  InputSequence,
  payload
}
```

Terminal Provider 只能把 batch 投递到其 epoch 指定的 session。FocusCommit 前已经被旧 TerminalSession 接受的 batch 仍属于旧 session；commit 时还停留在 seat/adapter ingress、尚未归属 session 的旧 batch 必须丢弃并产生 sequence gap/`InputInterruptedByDetach`。两类都绝不能重标成新 epoch 给 B。粘贴、IME composition 与其他多事件输入使用同一批次/transaction epoch，切换中未完成的组合被取消或留给旧 session，不能前半段到 A、后半段到 B。key-repeat 状态在 focus commit 清除；commit 后只有新采集事件可以建立新 repeat。

detach 后，session 的 terminal input read 保持 pending/not-ready并收到 `SeatDetached` 控制事件，不返回 EOF，也不缓存“物理 seat 后来输入给别的 workspace”的按键。显式关闭 TerminalSession/ByteSource 或 provider death 才能产生 EOF/SessionLost。输入队列和 incomplete batch 均有界、计入目标 workspace；普通应用不能通过不读取 stdin 消耗 SYSTEM reserve。

安全审计默认只记录 focus/handoff operation、handle subject、epoch、sequence gap、截断与拒绝原因，不记录原始按键、粘贴内容、屏幕字节或 shell命令。provider 释放 input batch、关闭 session或复用缓冲区前必须 scrub；调试/crash dump 也不得把其他 workspace 的 input/presentation 暴露给普通用户。确需会话录制时必须是用户可见、独立授权且有明确 owner/retention 的 lossless sink，不能借普通系统审计静默开启。

TerminalSession 至少支持两种输入 profile：

- `CookedUtf8Lines`：provider 形成有界 UTF-8 line/编辑结果，适合最小 shell；
- `RawKeyEvents`：向 controller 提供规范化 key/text/resize/focus event，行编辑和快捷键由 shell实现。

这是 typed profile，不是把 Linux `termios` 搬入内核。TerminalControl 的 rights 还必须区分 session controller 与 foreground-scoped profile/query：只有 ControllerLease holder 能建立 ForegroundBinding、切换 session 默认 profile或发起 handoff；全屏/交互 child 可以获得绑定 exact TerminalSession/ProcessId/ForegroundEpoch 的受限 control handle，用于请求 raw events、查询 geometry或订阅 resize，但不能 rebind foreground、取得 seat/focus权或把 control再委托给任意进程。foreground变更后，该受限 handle 自动失效/降为 NotForeground。

`Ctrl-C` 等组合键先成为 `InterruptRequested` terminal event 交给当前 shell controller；shell 再对自己持有的 exact foreground ProcessHandles 发 `RequestStop`。ScriptOS 当前没有异步 signal 注入，也不能让 terminal provider 按裸 PID 杀进程。用户请求输入结束也必须是显式的 `EndOfInputRequested(ForegroundEpoch)`：在 cooked profile 中，它只结束当前 foreground input view或由 shell解释为空行退出，不能关闭整个 TerminalSession；detach、background和临时无输入永远不冒充 EOF。resize/focus变化同样以带 GeometryRevision/epoch 的 typed event通知，不使用 signal。

#### 2.22.8 输出、presentation、scrollback 与 escape 安全

TerminalSession 为接受的 presentation output 分配单调 `OutputSequence`，更新 `ScreenRevision`，并维护：

```text
PresentationState {
  ScreenRevision,
  GeometryRevision,
  LastAppliedOutputSequence,
  BoundedScrollback,
  TruncatedBeforeSequence?
}
```

detach 不改变 output sink 指向。后台 A 的输出继续进入 A 的 session，不能穿到当前 B 的物理显示；重新 attach A 时，provider先按当前 geometry/capabilities 渲染 screen snapshot，再给出显式 truncation marker 和可用 output delta。UART adapter 无法重建像素屏幕时，也必须输出带 SessionId/epoch 的分隔/replay，不能把多个 workspace 的字节静默混成一个可信 transcript。

presentation history 是有界的：provider 可以在已经把字节应用到 current screen state 后丢弃最旧 scrollback，并设置 `TruncatedBeforeSequence`；current presentation、截断事实和 sequence 不能一起被静默丢掉。如果 provider 连 current state/ingress 都处理不动，必须对 writer施加 ByteSink backpressure，不能无限吃内存。terminal 输出的 CPU、内存和 history quota 计入产生输出的 workspace/package；高信任 provider 身份不能洗白费用。

普通 stdout 是不可信 presentation data。escape parser 必须限制控制序列长度、参数数、嵌套/字符串缓冲和解析 CPU；未知或超限序列按可显示替代/拒绝处理。OSC clipboard、hyperlink、文件打开、通知、字体/窗口控制等危险功能必须有独立 terminal capability 与用户授权，绝不能因为程序打印一段字节就得到 DataGrant 或修改宿主。SYSTEM trusted overlay、鉴权提示、recovery UI 和 audit console 使用与 workspace presentation 可辨识且不可覆盖的通道；普通应用不能用清屏、光标定位或同色文本伪造其来源。

需要完整、可追责、跨 detach/provider crash 保存的输出必须显式写 `LosslessStream` 文件或日志 sink。terminal scrollback 不是 audit log、构建产物仓库或事务记录。D59 的 emergency/raw UART 只服务 kernel/HiveBase panic 与最小诊断，和用户 terminal stdout 完全分离。

#### 2.22.9 InteractiveShellEntryContract-v1 与多 shell

assembler 在 AssemblyRevision 的 `InteractiveProfile` 中固定 default `ShellAction`、输入 profile、环境默认值、launcher lifetime policy、detached output policy 和 controller-loss recovery policy。Terminal Provider 不打开 `/bin/shell`，也不根据包名猜 bash/zsh；assembler 按 action/entry contract 选择 exact package revision。

一个实现 `InteractiveShellEntryContract-v1` 的 shell 至少获得：

- StandardInput、StandardOutput、StandardError；
- `TerminalControl(ControllerLease)` 与 `TerminalEvents`；
- WorkingDirectory、Namespace、ProcessSelf；
- assembler 的 action lookup/launch interface；
- 可选的 shell-private config/history safe state、RawKeyEvent source、session inspect 和 background log sink。

contract 规范启动/控制接口，不规范命令语法、提示符、补全、配置文件或 history 格式。bash 风格、zsh 风格或其他 shell 可以共存，只要 adapter/实现满足 contract；不同 shell 的 private safe 数据不会因此互相可读。

每个 TerminalSession 同时至多一个有效 `ControllerLease`。要在同一 workspace 并行运行多个独立 shell，应创建多个 TerminalSession；每个 session 有自己的 input/output/presentation/controller/foreground 状态。要在同一 session 启动嵌套 shell或替换当前 shell，必须走：

```text
ControllerHandoffPrepared
  -> TargetShellReady
  -> ControllerHandoffCommitted(ControllerEpoch + 1)
  -> OldControllerWaiting(HandoffCompletionHandle)
  -> TargetRelinquishedOrExited
  -> PreviousControllerRestored | AssemblerFallback
```

target shell 先按 exact ProcessId/generation 和 EntryContract 启动但不获得 controller；其 startup/terminal handles 校验且报告 ready 后，old controller提交一次性 handoff。commit 推进 ControllerEpoch，使 old lease 当场失效，新 shell获得新 lease；old shell只能等待 HandoffCompletionHandle，不能与 child 同时读 input 或改 foreground。target exit/relinquish 后，只有 exact previous process generation 仍存活时才能发新 epoch lease返还；否则 assembler 按 InteractiveProfile 启动 fallback controller。handoff depth、pending handles 与恢复栈有界，循环/超限返回结构化错误，不能用无限嵌套耗尽 provider。

TerminalSession 的寿命长于 shell。controller 进程 D90/fault 时，provider撤销 lease并进入 `ControllerMissing`，停止/有界拒绝新的 interactive input，向 assembler发布 `ControllerLost(SessionId, ControllerEpoch, cause)`；assembler 决定启动哪个 replacement shell，成功后获得新 ControllerEpoch。Terminal Provider 不自行启动包。若旧 shell死时仍有 foreground child，provider不把 controller偷偷交给 child也不替它选生死；`BoundToLauncher` child 按 launcher/D90策略停止，Detached/AssemblyManaged 则继续但没有交互输入，直到 assembler建立合法 controller/foreground binding。

ControllerLease 只管理自己的 TerminalSession。它不包含 WorkspaceFocusControl、InteractiveSeat 所有权、其他 session inspect、用户完整 DataGrant 或 provider debug right；恶意 shell不能通过 delegate controller lease 获得切 workspace 或窃听其他会话的能力。

#### 2.22.10 detach、background、freeze 与生命周期

TerminalSession 至少有三个正交状态轴，禁止压成一个 `active` 布尔值：

| 状态轴 | 典型状态 | 含义 |
|---|---|---|
| seat attachment | Detached / Attached | 是否投影到物理 InteractiveSeat；决定 physical input/presentation |
| workspace scheduling | Foreground / Background | HiveBase scheduler policy 与配额；不是 terminal 所有权 |
| execution | Running / PartiallyFrozen / Closing | D73 freeze 与 D99/D90 生命周期；不改变 stream 历史事实 |

因此 detached+background+running、detached+partially-frozen、attached+foreground 都是合法组合。D102 BootMonotonic 在这些状态下继续前进；重新 attach 后已经过期的 CAP/deadline 仍过期。TerminalSession 不进入 workspace snapshot/sync，scrollback 初期也不承诺跨 reboot；safe/data/file output 仍按各自持久契约处理。

session close 会撤销 controller/foreground/seat handles，关闭 terminal stream endpoints并进入相应 D90 attachment 回收；它不删除进程写入的 data/safe/file。workspace generation restart 使旧 TerminalSession generation 全部失效，不能把新 workspace generation 接到旧输入队列。D99 shutdown 在 focus admission 关闭后 detach/close sessions，Terminal Provider只能提交自己的 volatile quiesce receipt；它没有资格把未 flush 的文件输出声明为 durable。

Terminal Provider crash 是 fail-stop 边界，而不是透明热备承诺：匿名 pipe、文件 I/O 与非交互进程继续，HiveBase FocusRecord保持；旧 terminal endpoint 返回 `ProviderDead/SessionLost`，input fail-closed。PM 按 BootServiceSet 重启 exact provider，assembler重建受影响 session/shell；初期允许 presentation/scrollback 丢失，但必须显式报告 SessionLost，不能把新 provider generation伪装成旧 session继续投递。若未来要求 provider crash 后无损 reattach，必须先把 presentation journal/endpoint rebinding 做成独立可恢复协议，不能靠复用 id 实现。

#### 2.22.11 对抗性与失败矩阵

| 情况 | 必须发生的结果 |
|---|---|
| A→B 切换时旧 UART/driver 队列仍有字符 | 已被 A session接受的仍属 A；尚在 seat ingress 的丢弃并记 gap；绝不改标给 B |
| permit 准备后 target workspace 重启/死亡 | generation 校验失败，permit撤销；commit 前 A 保持 focus |
| HiveBase commit 后 Terminal Provider 在 attach 前崩溃 | B 是权威 foreground但 input fail-closed；replacement按 FocusRecord对账，A 不自动重新获 input |
| 两个 focus request 并发或重放旧 request | HiveBase按 operation id/FocusEpoch串行；陈旧 old epoch 返回 StaleFocus |
| focus 与 D99 shutdown 竞争 | ShutdownCommitted 后拒绝新 focus；未提交的 abort，已提交的有界收口，不阻塞整机关机 |
| old workspace freeze 失败/超时 | focus事实不回滚；返回结构化 background/freeze outcome，daemon按后台 quota继续 |
| blocked stdin read 跨 foreground/controller change | ForegroundEpoch/ControllerEpoch失配使旧 operation cancel/NotForeground，不能偷走新输入 |
| detach 后程序等待 stdin | 保持 not-ready并收到 SeatDetached，不返回 EOF、不读取其他 workspace 输入 |
| 粘贴/IME/按键 repeat 跨 switch | batch留旧 session或取消；repeat state清除，不拆分并重标到新 session |
| 后台恶意程序无限打印 | 输出留本 session，按 workspace quota/backpressure；有界历史截断并留下 marker，不占 SYSTEM reserve |
| 程序用 escape伪造系统提示或读 clipboard | trusted overlay域不可覆盖；危险 escape需要独立 capability/授权，否则被过滤/降级显示 |
| shell crash且 child仍运行 | controller撤销；provider不把权限送给 child。BoundToLauncher按策略停止，其他策略继续但无交互 |
| nested shell handoff ACK 丢失/old shell同时操作 | ControllerEpoch是唯一事实；old lease失效，重试按 operation id幂等，不出现双 controller |
| pipeline某 stage启动失败或 shell崩溃 | 关闭多余 endpoint，已启动 stage按 LifetimePolicy处理；不得因泄漏 writer handle永不 EOF |
| stdout/stderr共享 terminal sink并发输出 | 小于 AtomicWriteLimit 的 record不拆入；跨 writer顺序只按 sink接受序列，不伪造全局业务顺序 |
| application把 terminal Flush 当持久化成功 | 接口暴露 durability class；无 durable receipt不能用于 clean/transaction证明 |
| Terminal Provider重启复用旧 session id | provider/session generation不匹配，旧 handle失效；只允许显式新 session/recovery协议 |

#### 2.22.12 当前 POC 的取代与迁移顺序

当前 TERM-1/PIPE-1 只能作为机制烟雾测试：shell通过非阻塞 getchar syscall直接轮询前台 workspace，行编辑只存在于固定 shell；普通应用仍可能直接写 UART；stdout capture 使用固定约 2KiB W-block，`|` 通过 `/tmp/.pipe` 顺序落文件，`<` 甚至可能退化为向 argv追加路径；PM/共享 W-block保存最后 status，shell用裸 PID/轮询判断前台进程。这些行为没有真实 stdin、并发 backpressure、EOF、session、epoch或 controller lease，全部被 D103–D107 取代。

迁移必须保持每一步能独立验证：

1. 先固定 StartupData/InitialHandleTable 与 generational ByteSource/ByteSink ABI，让 Native/WASM 使用同一标准槽；保留 UART 只作为一个临时 terminal sink adapter。
2. 实现有界 ByteChannel、readiness/credit/EOF/BrokenStream，把 PIPE-1 从 capture 文件迁成并发 pipeline；CompletionRecord取代 W-block status。
3. 启动 SYSTEM Terminal Provider，建立单 local InteractiveSeat、TerminalSession、presentation与 input profile；禁止普通应用直接写 raw UART。
4. 实现 HiveBase WorkspaceFocusOperation、one-shot SeatBindingPermit、四类 epoch和切换 fault injection，再把现有 foreground ws polling迁出 shell/应用。
5. 实现 InteractiveProfile、InteractiveShellEntryContract-v1、ControllerLease/Handoff/controller-loss恢复；用两个不同 shell package和同 workspace多 session验证兼容性。
6. 最后加入 detach/freeze/shutdown/provider-crash、旧输入重放、输出洪泛、escape滥用、partial pipeline launch和nested handoff极限测试，再根据测量确定 buffer/scrollback/atomic-write等定量默认值。

实现过程中不得为了保留当前 syscall号、W-block布局、固定 PID或 `/tmp/.pipe` 行为而扭曲这些契约；项目无后向兼容义务，迁移完成后应删除旧旁路。

### 2.23 安全熵、随机接口与无熵降级（D109）

ScriptOS 不能把“不可伪造 handle”和“随机数”混成同一个问题。本地 capability 的安全边界必须在系统完全没有安全熵时仍成立；另一方面，WASM/Native 应用、密钥生成和安全协议又确实需要一个不能由调用者伪造的随机来源。所以这里分成两条互不替代的链：本地对象用 authority-local identity 保证完整性，随机字节由单一 SYSTEM 服务提供。

#### 2.23.1 本地身份不是 secret token

`Handle`、`EndpointHandle`、`ReplyHandle`、`ProcessId`、`ThreadId`、`CallId` 和各类 operation id 都不以“攻击者猜不到整数”为安全假设：

- handle 是调用进程/权威服务 table 中的 typed slot + generation，并由可信 CallerContext 决定查哪张表；猜中其他进程使用的数值不会跨表取得对象；
- `CallId`、`WaitId`、FaultId 和一次性 reply/permit 只要求在各自 authority epoch 与对象作用域中不复用，可以由单调计数产生；
- slot generation 接近回绕时必须退休 slot 或推进不会与仍存活引用混淆的 authority epoch，不能随机挑一个 generation 后假设碰撞不会发生；
- raw handle 和本地 CallId 不可序列化成跨重启、跨机器或持久 bearer token。需要跨边界认证的引用必须走 D89 gateway/transport 与未来身份、密钥契约，不能拿一个本地整数顶替。

因此 `Unseeded` 不会让 IPC、调度、内存、VFS、exec 或关机 capability 突然可伪造。随机性只进入真正依赖不可预测性或密码学 nonce/key 的接口。

#### 2.23.2 唯一随机权威：SYSTEM Entropy Service

系统只建立一个逻辑 Entropy Service。它是用户不可替换、不可登录、不能从普通 workspace 直接控制的 SYSTEM VU 服务；微内核、PM、assembler、runtime 和各设备 driver 不再各自维护第二套通用 CSPRNG。

```text
approved raw source providers
  ├── platform/CPU entropy input（平台存在时）
  ├── authorized RNG device driver
  └── HiveBase sealed early seed（平台确实提供时）
              │ source identity + batch sequence + health/provenance
              ▼
        SYSTEM Entropy Service
        ├── source admission / health state
        ├── versioned mixer + CSPRNG
        ├── EntropyEpoch / reseed budget
        └── caller quota + audit metadata
              │ typed RandomInterface EndpointHandle
              ▼
        Native runtime / WASI adapter / authorized SYSTEM consumer
```

HiveBase 只负责硬件归属，并可以把平台已经提供的 early seed 作为 sealed 启动输入交给服务；它不因为身处 HS 就自动成为通用 random API。MMIO RNG、virtio-rng 或其他设备来源仍服从 D72：只有被授权的 driver 可以触碰数据面，driver 用 source-ingest capability 向 Entropy Service 提交 sample batch。普通应用提交的字节、时间、PID、地址、调度抖动、日志内容和固定 build seed 一律不计为可信 entropy。

source health test 只能发现已知的卡死、重复或接口故障，不能证明攻击者未知的熵位数。服务必须记录 source class、provider generation、最后成功 batch sequence 和健康状态，但禁止记录 raw sample、内部 CSPRNG state 或返回给调用者的随机字节。单一 source 失败时可以继续使用仍被批准的其他来源；所有来源都不能满足当前 seed/reseed policy 时进入降级状态，不能把低质量输入悄悄标成 secure。

Entropy Service 自己不能依赖 secure random 才能被 PM/assembler 启动、取得 endpoint、分配内存或注册 provider，否则系统会形成“先有 RNG 才能启动 RNG”的环。它作为 BootServiceSet 中的可降级 root，在 IPC/MM/进程基本机制可用后以 `Unseeded` 启动；PackageRevision 验证、StartCommit 和本地 handle 安装仍走确定性链。只有随后依赖 secure random 的 consumer admission 被它的状态门阻塞。

#### 2.23.3 对外接口不是 `/dev/random`

包若需要随机性，在 requirement 中声明 `RandomInterface`；assembler 按 workspace policy 绑定 exact Entropy Service endpoint，并在 `InitialHandleTable` 中显式传给进程。Native runtime 与 WASI `random.get` 只做进程内 ABI 适配，不得在缺少 endpoint 时退回时间戳、地址哈希或固定 PRNG。原生 namespace 不建立 ambient `/dev/random`/`/dev/urandom`；Linux personality 日后可以在自己的 sandbox 中投影，但底层仍必须使用同一 endpoint 与授权。

最小 operation 是 bounded `RandomFill(output, length, quality_requirement)`：

- 要么按请求的 quality 填满全部长度并成功，要么不发布部分成功结果；请求长度、并发数、CPU 和 buffer 使用都计入初始调用者；
- 小结果可以 inline reply，大结果使用 D87 的 transferred/returned `BufferHandle`，不能把裸 VA/GPA 或默认 SharedMutable 交给服务；
- transferred output 在返回前对调用者不可见。若 fill、cancel、copyout 或 provider 生命周期在提交前失败，buffer 必须清零后归还或直接撤销，不能把部分 CSPRNG output 和未初始化旧内容一起暴露；内部 counter 即使已经推进也不回滚；
- DRBG output 不等同于每次消耗同等数量的物理 entropy，所以不能让一个应用靠高频读取“抽干熵池”；但是服务仍按 output/reseed budget、deadline 和 caller quota 有界服务，防止 CPU、队列和 reseed source 被耗尽；
- success 的线性化点是内部 state/counter 已推进且结果准备发布。reply 丢失、cancel 或调用者死亡时，这段 output 直接丢弃；重试生成新结果，不重放旧字节。因此 `RandomFill` 是 non-idempotent operation，不能被 IPC/gateway 自动重试；
- 服务按内核盖章的 WorkspaceGeneration、ProcessGeneration、PackageInstanceId、endpoint generation 和 EntropyEpoch 做 domain separation。调用者 payload 自报的 workspace、purpose 或 stream id 只能作为附加上下文，不能决定安全域。

Random endpoint 只提供随机字节，不代签名、不保管应用长期密钥，也不因为提供随机数而授予网络、Package Store、用户数据或系统身份能力。密钥管理、设备身份、认证和持久 secret store 仍是后置主题。

#### 2.23.4 状态机与无熵启动

```text
Unseeded
  ├── approved fresh seed accepted ──> CryptoReady(EntropyEpoch, reseed budget)
  └── boot continues ───────────────> DegradedNoEntropy

DegradedNoEntropy
  └── approved fresh seed accepted ──> CryptoReady(new EntropyEpoch)

CryptoReady
  ├── bounded output / healthy reseed ─> CryptoReady
  ├── reseed deadline/budget exceeded ─> ReseedRequired
  └── service generation dies ─────────> endpoint revoked; replacement starts Unseeded

ReseedRequired
  ├── approved fresh reseed ───────────> CryptoReady(new EntropyEpoch)
  └── secure request ──────────────────> EntropyUnavailable
```

用户确认的策略是：`DegradedNoEntropy` 不阻塞最小本地系统。确定性验证、hash/内容寻址、签名校验、IPC、内存、VFS、shell 和本地进程仍可运行；因为这些机制本身不要求生成新的 secret。以下操作必须 fail-closed：

- 新密钥、不可预测 bearer token、密码学 challenge/session secret；
- 依赖新随机 nonce，且没有独立持久计数/唯一性证明的加密操作；
- package signing、设备 enrollment 或其他明确要求 secure random provenance 的 SYSTEM operation；
- 应用请求 `quality_requirement = Cryptographic` 的 `RandomFill`。

失败是立即、结构化的 `EntropyUnavailable/ReseedRequired`，可以进入普通 WaitSource 等待状态变化，但服务不能把请求无限挂起。系统状态必须通过受控诊断接口和 trusted terminal overlay 明确显示，不能只写一行容易漏掉的日志，也不能把 degraded 标成 healthy/secure NORMAL。已存在且由其他契约证明 nonce 唯一性的密码学状态是否可以继续，不由 D109 猜测；对应协议必须自己声明，不满足就按 fail-closed 处理。

#### 2.23.5 crash、snapshot、clone 与 rollback

Entropy Service 的内部 CSPRNG state、raw seed 和 EntropyEpoch 不进入 workspace snapshot、lore 同步或普通 crash dump。ScriptOS 的 workspace 恢复本来就是干净重激活：新 WorkspaceGeneration/ProcessGeneration 获得新 endpoint domain，不恢复旧进程随机流。

承载 raw seed、mixer state 和 CSPRNG state 的 MemoryObject 必须标为 SYSTEM-secret、不可分享、不可执行、不可文件 backing、不可 debug/export，并在服务退出或页归还前 scrub。最小实现将这一小组页设为 `Preserve + Wired`，避免 pager/reclaim 把秘密状态当普通匿名页迁出；它仍计入 SYSTEM Entropy Service 的明确配额，不能借“安全关键”申请无界 wired memory。source input 与失败 output scratch 使用同样的清零纪律。

服务崩溃时，旧 endpoint generation 立即失效。replacement 不允许从可能回滚或泄露的普通文件恢复一份旧 DRBG memory image；在持久 secret store/anti-rollback 计数器尚未形成独立契约前，它必须重新取得 approved fresh seed，否则保持 `DegradedNoEntropy`。已经发给应用并被应用写入 data/safe 的随机结果只是应用数据，可以随该数据 rollback；但是 rollback 后再次请求必须来自新鲜服务状态，不能因为恢复了旧 workspace revision 而重放同一 output stream。

clone 同样不复制随机流。父子 workspace 即使拥有相同 PackageRevision、data revision 和 safe revision，也因不同 WorkspaceGeneration/endpoint binding 获得域分离输出。未来若允许 live process checkpoint，必须先定义不可回滚 EntropyEpoch 或 checkpoint-time rekey；在此之前 D37 的“干净重激活”边界保持不变。

#### 2.23.6 VERIFY 与开发环境

确定性随机数对测试有价值，但不能作为生产服务中的隐藏分支。VERIFY harness 可以在专用 AssemblyRevision 中绑定一个实现同一 schema 的 deterministic test provider，并固定 seed 复现实验；该 workspace 必须标记 `RandomQuality = DeterministicTest`，且不获得生产 signing、enrollment、secret promotion 或真实外部认证 endpoint。测试 provider 不能被 runtime 根据“真实 RNG 失败”自动选择，也不能让产物声称来自 cryptographic randomness。

QEMU 的 secure NORMAL profile 应显式接入宿主支持的 approved RNG source；没有该设备或 source health 失败时，按同一个 `DegradedNoEntropy` 状态运行，不能用 QEMU 时钟、测试 seed 或 host 脚本常量伪装生产熵。

#### 2.23.7 对抗性与失败矩阵

| 场景 | 必须结果 |
|---|---|
| 应用猜测另一个进程的 handle/CallId | typed table + CallerContext 不命中；安全性不依赖随机编号 |
| 普通进程伪造 raw entropy source | 没有 source-ingest capability，样本不进入 mixer |
| RNG driver 重放 batch 或设备输出卡死 | source identity/generation + batch sequence + health state 拒绝/降级，不能继续标记 CryptoReady |
| 所有 source 缺失或启动期尚未 ready | 系统进入 DegradedNoEntropy；基础本地功能继续，secure operation 返回 EntropyUnavailable |
| 一个应用持续请求大块随机数据 | bounded request、caller quota、output/reseed budget；不能占用 SYSTEM recovery reserve 无限服务 |
| reply 丢失后自动重试 | 原 output 已消费并丢弃；RandomFill 标记 non-idempotent，生成新结果且 transport 不自动重放 |
| workspace snapshot/clone/rollback | 不包含 provider state；新 generation/domain 不能复现父或旧 revision 的 stream |
| Entropy Service crash/restart | 旧 endpoint 撤销；replacement 从 Unseeded 重新取 fresh seed，禁止恢复普通磁盘中的旧 state 假装安全 |
| 恶意 provider 或虚拟化 host 谎报熵质量 | source policy/provenance 只能限制信任面，无法凭 health test 证明诚实；不能满足部署信任假设时只允许 degraded，强 attestation 后置 |
| 诊断、审计或 crash dump | 只记录状态/来源类别/epoch/计量，不记录 raw sample、CSPRNG state 或 output bytes |
| 测试 seed 泄漏到 NORMAL | VERIFY provider 仅存在于专用装配且无生产 signing/enrollment 能力；NORMAL 不设 deterministic fallback |

#### 2.23.8 实现顺序与未决数值

最小实现先固定 `RandomInterface` schema、状态查询、`RandomFill` 的非幂等语义和 `EntropyUnavailable`，再接一个 QEMU approved source 与一个外部 VERIFY deterministic provider；随后做 service crash、source 卡死、重复 batch、reply 丢失、clone/rollback 和请求洪泛测试。CSPRNG/mixer 算法与版本、seed/reseed 阈值、最大请求、per-caller quota、source health policy、EntropyEpoch 编码和平台 source 列表必须形成独立可测试规格，但这些数值不能改变“单一 SYSTEM 权威、无熵基础系统继续、secure operation fail-closed、provider state 不随 workspace 回滚”的 D109 不变量。

### 2.24 Native 最小陷入 ABI 与 capability invocation（D110）

正式 syscall ABI 不能从当前 0–12 编号表继续追加出来。当前表把 raw console、PID IPC、进程创建、2MiB GPA 映射、死亡 watch、mtime 和 workspace 控制全塞进 VU `ecall`，它验证了 trap/调度/服务链可以跑通，但已经和 D66–D109 的职责分层冲突。目标边界更简单：只有必须修改内核调度状态、handle table、wait registration、PTE/AddressSpace 机制或当前执行上下文的动作才陷入微内核；文件、包、terminal、设备、随机数和策略对象都留在 typed provider。

D110 的定量 revision 1 已独立固定在 `docs/NATIVE-ABI.md`，Rust 线级定义在
`shared::kernel_abi`。本节继续作为职责、安全与状态机权威；寄存器编号、位布局、
保留位和稳定状态码以该定量规格为准。当前 POC runtime 尚未激活它，这一点不能
因规格已经写出而被误报为实现完成。

#### 2.24.1 三类逻辑入口

目标只保留三类逻辑 trap。revision 1 已固定 `a7=0/1/2`、两个 inline word、
最多八个 attachment、32-byte invocation descriptor header 和 40-byte
HandleAttachment；下列签名表达与定量编码一一对应的逻辑语义：

```text
cap_invoke(
    TargetHandle,
    OperationId,
    InvokeMode,
    AbsoluteDeadline,
    InlineArgs,
    HandleAttachments
) -> KernelStatus + InlineResult + ReturnedHandles

wait_control(
    WaitOperation,
    WaitSpecs,
    AbsoluteDeadline
) -> KernelStatus + ReadyResult

current_execution(
    Yield | ThreadExit | ProcessExitDeclare,
    StatusOrRequestedReason
) -> KernelStatus | no-return
```

这三个名字表示 ABI class，不要求每个 class 最终只能占一个数值。实现可以为常用模式安排多个 entry number 或 fastpath，但它们必须复用同一对象、权限、提交点和错误语义；不能因为多分配了一个 syscall 编号就长出第二套 IPC、wait 或 exit 状态机。

#### 2.24.2 `cap_invoke`：handle type 决定 schema

`cap_invoke` 是 capability 调用入口，不是“万能字符串 dispatch”。`TargetHandle` 先在当前进程 handle table 中按 slot/generation/type 解析，然后由 target 的 object/interface revision 选择 operation schema；不同 handle type 的 `OperationId = 1` 完全可以表示不同操作，不存在全系统平面 op namespace。

典型 target/mode 如下：

| TargetHandle | 允许的调用语义 |
|---|---|
| `EndpointHandle` | typed `InvokeBlocking`、`InvokeStart`、`Send`；只有绑定 provider Process/endpoint epoch 且带 `Receive` right 的 provider-side handle 才允许 `Receive`，普通 consumer handle 永远不能冒充接收端；operation set 由 interface revision 固定 |
| `ReplyHandle` | 一次性 `Reply`，绑定 exact CallId/caller/endpoint epoch/deadline |
| `InvocationHandle` | `TakeResult`、`Cancel`、状态读取；completion 同时是 WaitSource |
| `ProcessHandle` / `ThreadHandle` | 只执行 handle rights 允许的机制控制、状态读取与 completion wait，不接受裸 PID |
| one-shot permit | `StartCommit`、`InstallMapping`、`CreateThread`、`FinalizeProcess` 等已经由相应权威准备好的机械提交 |
| `ClockHandle` | 读取 D102 workspace time view/ClockEpoch；未来可被等价 time fast page 优化 |
| HiveBase gateway handle | 向 HS 提交已经类型化并绑定来源的 workspace/resource operation，不转发任意 SBI extension/opcode |

Stream 仍按 D84：先对 EndpointHandle 做 control invoke，得到 BufferHandle/ring/credit
等 typed data-plane handles；不存在单独的 `read/write/socket/file` syscall。handle
的 `Close`、same-process `Restrict/Duplicate` 属于内核保留的 meta operation：

- 三者只接受 `InvokeMode::Blocking` 且 inline/attachment count 都为 0；这里的
  Blocking 只是同 trap 返回，不允许等待 provider；
- Close 的 `a2..a6` 全为 0，没有 descriptor 或 operation deadline。它只按当前
  Process local slot/generation 原子摘除 entry 并执行不可失败的 kernel-local
  release hook，所以 provider/object 已死亡、epoch/revocation 已失效或 grant
  deadline 已过期都不能阻止关闭；
- Restrict/Duplicate 的 `a6` 必须是授权窗口恰好 32 bytes 的 BufferHandle，内容为
  `GrantRestriction { rights, deadline, operation_budget_ceiling,
  delegation_depth, reserved=0 }`。它不是普通 invocation descriptor；
- Restrict 原地收窄且 raw handle 不变。Duplicate 先预留新 local slot 和 object
  reference，成功只在 `a1` 返回新 RawHandle；任一失败都不改变 parent；
- 两者只能保留或收窄 rights、deadline、interface-scoped operation budget 和
  delegation depth，并逐字保留 provenance/revocation stamp，不能借 Duplicate
  刷新授权 epoch。

跨进程 transfer 仍只能作为已校验 40-byte HandleAttachment 以
`Borrow/Move/Delegate` 发生，payload 中的整数永远不是 handle。

`InvokeBlocking` 在语义上严格等于 `InvokeStart -> wait_many(InvocationHandle) -> TakeResult`；provider 的阻塞接收严格等于 `wait(endpoint readiness) -> Receive`。内核可以把它们融合成一次 trap/direct handoff，减少切换和 copy，但 timeout、cancel、ReplyHandle、ReadinessSeq、D90 freeze 与资源归因必须和拆分路径完全一致。fastpath 失败只退回等价慢路径，不能换错误、扩权或自动重放 operation。

#### 2.24.3 `wait_control`：只保留一个阻塞核心

`wait_control` 承载 D101 的 bounded `wait_many`、空 specs 的 sleep-until、`AtomicWait` 和 `AtomicWakeOne/N`。Endpoint receive、Invocation、Process/Thread completion、stream credit、terminal event 与设备 completion 都使用对象自身的 WaitSource，不增加 `select/poll/epoll/park/sleep` 各自的内核状态机。

唯一允许直接提交 local VA 的场景是 `AtomicWait/AtomicWake`：内核必须在当前 AddressSpace 中把它解析为 `MemoryObjectId + ObjectGeneration + ByteOffset + SyncEpoch`，同时校验 mapping/right/alignment/width；VA 只是一种当前 mapping 定位方式，不成为可传递 capability。普通 wait specs、result array 或大量 handle list 不使用任意用户 pointer，按 §2.24.6 走 bounded inline/BufferHandle。

`AtomicWake` 只是提示，不证明 mutex owner，也不授予对象访问。`wait_control` 的 registration、二次检查、terminal CAS、copyout 和 freeze 竞争完全沿用 §2.21；融合的 receive/invoke 也只能调用这个 core。

#### 2.24.4 `current_execution`：无需 handle 也必须终止

当前执行上下文转换必须在 handle table 已耗尽、全部普通 endpoint 已撤销或 PM/MM 正在故障恢复时仍可调用，因此不要求先持有一个“self handle”：

- `Yield` 只是调度提示；没有其他 Ready Thread 时可以立即返回，不承诺发生切换；
- `ThreadExit(status)` 结束当前 Thread，发布 D100 ThreadCompletionRecord；最后一个 live Thread 的唯一 `1 -> 0` 转换触发 Process D90；
- `ProcessExitDeclare(status, requested_reason)` 执行 §2.17 的 freeze commit，原子停止全部 Thread并发布可信 TerminationFact，此后不返回用户态。它不等待 PM 批准，也不立即释放页、endpoint、页表根或进程槽。

当前 Process/Thread 身份与可委托的 self-control handle 由 `StartupData/InitialHandleTable` 提供，不增加 `getpid/gettid` 或 ABI query trap。`KernelABIRevision/TrapAbiClass` 已在 NativeLoadPlan、StartCommit 和只读启动描述中 exact 固定；应用需要展示或适配时读取该描述，不能靠试探未知 syscall 枚举内核能力。

调用者可以提供 application status 和“主动请求退出”原因，但不能伪造 `HardwareFault`、`KilledByController`、`IntegrityViolation` 等系统 termination class；最终 cause 来自 trap、ProcessControlHandle 操作或内核当前路径。Thread 创建时必须已经为 completion/final-thread transition 预留必要内核槽；process exit 使用 D86/D90 专属有界 reserve。即使 reserve 异常耗尽，内核也先保持进程 Frozen/ExitPending 并升级 generation unhealthy，绝不能返回进程让它继续执行或就地释放一半资源。

#### 2.24.5 服务先决策，内核消费 one-shot permit

`cap_invoke` 统一入口不代表普通应用可以直接要求内核创建任意进程或映射任意页。跨服务决定必须先形成不可伪造的一次性 permit：

```text
PreparedKernelOperation
├── PermitType + PermitGeneration
├── IssuerAuthority / PolicyRevision
├── exact Process/Thread/AddressSpace/LifecycleEpoch
├── exact object/range/final permission ceiling
├── ChargeOwner + already-reserved budget/receipt
├── deadline/revocation/maximum consumptions
└── operation-specific recovery/oplog attachment
```

- 普通进程只能由 assembler 在完成 LaunchOperation 后 seal StartCommit permit；
  bootstrap/root 只能使用 BootServiceSet boot handoff seal 的 permit。PM 可以协调
  generational Process slot 并提交 permit，但不能创建、改写或补填其中的
  ExecutionContext/InitialHandleTable/initial thread facts；普通启动的 target 是
  workspace-scoped LaunchAuthority，root permit 则被 BootServiceSet 约束到 exact
  BootGeneration/role/image plan，内核不维护 PID/角色授权表；
- MM 维护 MemoryObject/MappingRecord、commitment 和权限策略，内核只消费 exact mapping/thread-stack permit 修改 PTE/调度对象；
- PM 在 D90 receipts 齐全后持 finalize permit 请求内核销毁进程机制对象；
- HiveBase gateway 对 workspace、G-stage extent、power/resource operation 重新校验 origin 和 HS authority，不让 VS kernel 成为裸 SBI 代理；
- Device/driver、Package Store、VFS 等服务如果需要内核机械动作，也只能提交目标、范围、generation 和 rights 已经封死的对应 permit。

permit 的消费与 lifecycle attachment、handle publish、PTE/Thread 可见性在同一个线性化门提交。重复消费返回 `AlreadyCompleted/StalePermit`，不能执行第二次；freeze/revoke 先提交则 permit 失败并回收其预留资源。调用者 payload 中的 PID、VA、GPA、HPA、路径、包 hash 或 provider name 不能替代 permit 字段，内核也不调用 assembler/MM 现场重新做策略求值。

#### 2.24.6 参数、buffer 与 attachment ABI

v1 参数传递遵守下面的边界：

- 常见 target、operation、mode、deadline 和少量 scalar/inline bytes 走寄存器，保证 IPC fastpath 不先解析一棵用户内存结构；
- 大 payload、wait spec 数组、attachment descriptor 和大结果使用带 length/generation/access mode 的 typed `BufferHandle`，不是裸 VA/GPA/HPA；
- descriptor 是 bounded、versioned、无递归 pointer 的平面布局。revision 1 最多
  16 个额外 `u64` words、8 个 attachment 和 480 bytes，只接受 header/words/
  attachments 的唯一紧凑布局与 exact Buffer window；所有 offset/length/count/end
  运算 checked，拒绝 gap、尾随字节、非规范空 offset、整数回绕、overlap alias、
  重复 handle slot 和超 ABI ceiling；
- revision 1 的 `HandleAttachment` 固定 40 bytes，并显式携带
  `operation_budget_ceiling`；Restrict/Duplicate 则使用独立 exact 32-byte
  `GrantRestriction`，不能把二者或普通 invocation descriptor 互相解释；
- `AbsoluteDeadline` 必须携带/绑定正确 ClockEpoch；旧 epoch、相对 timeout 偷换或超调用者 deadline ceiling 都返回结构化错误；
- kernel 先一次读取 descriptor 到 fixed kernel-owned arrays，再验证全部 scalar、target、
  attachment type/rights/ownership、目标 handle-table 容量和 budget。request attachment
  按 §2.16 的 Prepare → Invoke publish → Receive delivery 推进：Move 只在 Invoke publish
  失效，target handle 只在 Receive 可见；中途失败必须按所处阶段原子撤销或释放
  reservation，不能出现“调用未发布但 Move 已丢失”或“尚未 Receive 已看见附件”；
- reply 返回新 handle 时先预留 caller slot；slot 不足必须在 reply 提交前成为显式 `HandleTableFull/ResourceExhausted` 路径，provider attachment 的归属按 schema 原子保留、返还或撤销，不能悬空。

少数必须读取当前进程普通内存的 copyin/copyout 只允许在显式 fault-safe uaccess 边界进行：不持 address-space/IPC 全局锁、不跨上下文切换、不保存另一个进程的用户 VA 等待以后写入。pageable pointer fault 返回 `InvalidUserBuffer` 或由调用线程在正常 MappingRecord 上先解决，不能让 supervisor fault 递归派发成代表内核访问的普通 pager request。性能 profile 以后如果证明 typed BufferHandle 准备成本过高，可以增加 per-thread call frame/fast page，但它必须是同一 ABI 的优化，不能恢复任意共享内存消息区。

#### 2.24.7 trap frame、寄存器与执行状态

正式 trap entry 必须先把用户态完整可见状态保存到当前 Thread 的 kernel-owned trap frame，再使用 scratch registers、切换内核栈或调用 Rust；不能像当前 POC 那样在保存 `t1` 前把它当 trap 判别临时寄存器，最后要求所有调用方靠额外 asm clobber 猜内核行为。

revision 1 的寄存器、结果清零和 preservation 集已在 `docs/NATIVE-ABI.md` 固定；
实现仍必须把下列 trap-frame 不变量逐项证明并纳入 CORE-1 验证：

- `ecall` 使用的 class/argument/result registers，以及唯一允许改变的返回寄存器；其余 GPR（尤其 `tp`）按契约保存；
- syscall 返回的 `sepc` 只推进一次，blocked/fused call 恢复同一 continuation；非法/未接受 trap 不误跳过下一条指令；
- `sstatus` 中用户可控与内核保留位的保存/清洗规则，SUM/interrupt enable 不能被用户返回态污染；
- 每个 Thread 使用 kernel-owned trap frame/kernel stack，内核不在用户栈上保存敏感状态；
- NativeLoadPlan 允许的 FPU/vector/ISA execution class。允许某扩展就必须按 dirty/ownership 规则保存恢复；未声明的扩展明确 fault，不能在切线程或 syscall 后泄漏前一个 Thread 的寄存器；
- 返回前清除未定义 result register、padding、临时 buffer 和可能包含内核指针/其他进程数据的状态。

这些规则同时适用于 timer interrupt、page fault、IPC direct handoff 和 nested kernel path。中断可以延迟当前 syscall，但不能观察半安装 handle/PTE 或用另一个 Thread 的 trap frame 返回。架构只要求定义明确的 preserved/clobbered set，不要求永远保存所有未来向量扩展；具体集合由 `KernelABIRevision + ExecutionClass` 固定。

#### 2.24.8 handle close、并发调用与 D90

close 只阻止该 local handle 之后发起新操作，不自动撤销已经成功发布的 Borrow、Invocation 或 provider 业务 effect。需要取消 in-flight Invoke 时必须持有并消费 InvocationHandle 的 Cancel right；需要撤销远端授权时必须走 grant/revocation epoch。`Move` 在调用发布点让 sender slot 失效，`Delegate` 同时创建收窄 child；close、invoke、move、revoke 和 D90 freeze 都在 handle/lifecycle gate 上竞争，不能靠执行顺序猜测。

阻塞 syscall 进入 Waiting 后，D90 freeze 一旦提交就不再返回用户态；wait registration、InvocationHandle、ReplyHandle、prepared permit 和待安装 result slots 都进入 attachment snapshot。provider reply、deadline、cancel、close、provider death 和 freeze 仍由各自 terminal CAS 决定唯一结果。非幂等 operation、RandomFill、文件 mutation 或设备 command 不得因为 trap 被中断、reply 丢失或用户 wrapper 收到 transient error而自动重试；是否安全重试只来自 interface schema/idempotency key。

`cap_invoke` 可能形成调用链，但 D85 的最大深度、cycle/reentrant policy、budget donation 和 direct-handoff ceiling继续生效。generic entry 不能因为 target 是 kernel object 就跳过 origin/charge/deadline，也不能因为 target 是 SYSTEM endpoint 就把 provider 身份和 caller identity合并。

#### 2.24.9 Native、WASM、SYSTEM 与未来 personality

ScriptOS Native ELF 通过 SDK/libOS 使用这三类入口。程序可以手写 `ecall`，但只能提交自己 handle table 中的 slot；知道一个别处 handle/PID/GPA 数值不会增加权限。SYSTEM VU 服务使用同一 ABI，只是 BootServiceSet/assembler 给它的初始 root handles 不同，不存在未文档化的“服务专用 syscall 表”。

WASM module 不直接拥有 syscall ABI。Component/WASI adapter 把 guest resource 调用转换为 runtime Process 已持有的同一 typed handles；AOT/JIT code 只有通过 validator、engine code-generation policy和 W^X sealed mapping 才能执行。如果 guest 借 runtime bug 取得任意 native code execution，它至多进入该 runtime Process 的既有 trust closure，仍不能越过内核 handle table；需要更强隔离的 WASM consumer必须使用独立 Process。

未来 Linux compatibility 不加入第二张内核 Linux syscall 语义表。若静态 musl personality 立项，Process 的 `TrapAbiClass` 必须在 StartCommit 固定，foreign trap 由内核盖章 caller/generation/sequence 后转给 exact personality endpoint；VFS、signal、fd、fork 等语义仍在 sandbox 用户态。ScriptOS syscall number、Linux number 和 service OperationId 不因数值相同而进入同一 namespace。D110 当前不启用 foreign route。

#### 2.24.10 ABI revision 与错误分层

每个 machine/SoS boot generation 只承诺它声明的 exact `KernelABIRevision` 集合；目标起步只激活一个正式 Native revision，不为历史 POC 或旧 Native revision保留兼容分支。Native ELF requirement 与 loader/runtime requirement 由 assembler 固定进 NativeLoadPlan，StartCommit 前再次由内核核对：不匹配就拒绝启动，不能等第一条未知 syscall 才猜测 ABI，也不靠应用循环 probe feature。

kernel revision、service interface revision、WIT world revision 和 PackageRevision 是不同标识。VFS 增加 operation 不要求修改 kernel ABI；重新排列 kernel trap frame 也不能假装只是某个 service minor version。kernel 更新需要新 boot generation和 workspace 干净重激活；旧进程 trap frame/地址空间不跨 kernel ABI恢复，data/safe/AssemblyRevision 按既有事务重新装配。

返回值至少分两层：

- `KernelStatus`：`Success`、`InvalidHandle`、`StaleHandle`、`WrongHandleType`、`UnsupportedOperation`、`AbiRevisionMismatch`、`OperationDenied`、`DeadlineExceeded`、`Cancelled`、`WouldBlock`、`InvalidUserBuffer`、`HandleTableFull`、`ResourceExhausted`、`ProcessExiting`、`ProviderDead` 等 transport/mechanism 结果；
- provider application result：由 versioned interface schema 定义，只有 KernelStatus 成功取得合法 reply 后才解释。

Native libOS 可以映射为自己的 error type或兼容 errno，但内核不维护每线程 errno。未知 trap class/operation 必须无副作用返回 `UnknownKernelCall/UnsupportedOperation`，不再像当前 POC 一样直接杀进程；重复恶意调用照常计入 CPU/audit/budget，不能借错误处理取得无限 reserve。真正硬件非法指令、MemoryViolation、伪造 return privilege 或完整性破坏仍进入 D100/D90 fault termination。

#### 2.24.11 当前 0–12 的取代关系

| 当前 POC syscall | 正式目标 |
|---|---|
| `PRINT` / `GETCHAR` | 删除；stdout/stdin 使用 ByteSink/ByteSource 与 Terminal Provider，raw console 只供 kernel/HiveBase emergency diagnostics |
| PID `IPC_SEND/IPC_RECV` | `cap_invoke(EndpointHandle, ...)`；内核生成 CallerContext/ReplyHandle，不按 PID 寻址 |
| `PROCESS_CREATE` | assembler（root 为 BootServiceSet）seal LaunchOperation/StartCommit permit，PM 只协调 generational slot/提交，内核消费 exact permit；普通应用无裸 create syscall |
| `MAP_BLOCK/UNMAP_BLOCK` | 删除 raw PID/VA/GPA 形式；MM 决策 MappingRecord，内核消费 mapping permit 执行 4KiB PTE 机制 |
| `PROCESS_EXIT` | `current_execution(ProcessExitDeclare)`，只 freeze/发布事实，D90 后续回收 |
| `WATCH(pid)` | ProcessHandle/ThreadHandle WaitSource + TerminationFact/CompletionRecord，删除 watcher PID 槽 |
| `TIME` | `cap_invoke(ClockHandle, Now)`；未来只读 time fast page 必须语义等价 |
| `WORKSPACE(op,id)` | typed HiveBase gateway handle，按 origin/rights/operation schema 调用；不开放任意 HS/SBI passthrough |
| `YIELD` | 保留为 `current_execution(Yield)`；只是 hint |

当前 `crates/shared` 的“syscall 编号固化、只可追加”、40-byte Message、`Error` enum、`service_vfs`/shell/PM wrapper 和 `kernel_trap_handle` 大型 `match a7` 都是 POC 兼容纪律，不约束 D110。正式迁移完成后直接删除旧分支和旧 wrapper，不维护双 ABI。`print/getchar/workspace` 的内核转发、固定 PID、跨上下文写用户 VA、2MiB map 和 exit 即释放等旁路必须随各自正式 provider/机制落地而消失。

#### 2.24.12 对抗性与失败矩阵

| 场景 | 必须结果 |
|---|---|
| 用另一个进程的 handle 数值调用 | 只查当前 handle table；slot/generation/type 不匹配，返回 Invalid/StaleHandle |
| 用 Endpoint operation id 调 kernel object或反向混用 | target type/revision 选择独立 schema，返回 WrongHandleType/UnsupportedOperation，无平面 op 混淆 |
| 普通应用提交 PID/GPA/HPA/path 请求创建映射/进程 | 没有对应 one-shot permit，内核拒绝；不会现场向 MM/assembler 猜测授权 |
| attachment 校验到一半失败 | 调用、slot reservation、Move/Delegate 和 provider visibility 全部不发布，原 owner 保持一致 |
| reply 成功但 caller handle table 已满 | reply 提交前走显式容量结果；returned handles 按 schema 原子保留/返还/撤销，不形成孤儿 |
| close 与 in-flight Invoke/revoke竞争 | 各自在线性化点决定；close 不伪装 cancel，revoke epoch阻止后续使用，已提交业务 effect 不倒放 |
| fused blocking Invoke/Receive 与慢路径结果不同 | 视为内核错误；两者必须共用同一 WaitId、deadline、cancel、reply与resource accounting |
| syscall 参数指向 pageable/unmap/恶意重叠内存 | 普通 payload 不接受裸 pointer；受控 uaccess失败返回 InvalidUserBuffer，不在持锁内递归 fault |
| trap entry 先使用 `t1`/FPU/vector再保存 | 禁止；必须先保存声明的用户状态，返回前清洗未定义寄存器，防止破坏/泄漏 |
| ProcessExitDeclare 时内核 reserve耗尽 | 进程保持 Frozen/ExitPending并升级 unhealthy；不返回用户态、不半释放、不等待 PM批准 |
| 用户把主动 status伪造成硬件 fault/killed cause | kernel只接受 application status/requested reason；可信 termination class由实际 trap/control path生成 |
| 旧 Native ELF 在新 kernel revision上运行 | assembler/StartCommit exact mismatch拒绝；不保留旧编号兼容、不用运行时 probe |
| WASM guest或 SYSTEM服务尝试隐藏 syscall旁路 | WASM只经 adapter；SYSTEM同一 ABI/handle检查；无 raw SBI/MMIO/console/pager旁路 |
| 未知 syscall/opcode洪泛 | 无副作用结构化失败并计费/审计；不能扩权或耗尽 recovery reserve，也不因普通未知号直接整机/进程崩溃 |

#### 2.24.13 实现顺序、已经固定的数值与剩余门

迁移先定义 `KernelABIRevision`、三类 logical request/result、typed target dispatch、KernelStatus 与 trap-frame preservation；随后用 EndpointHandle 替换 PID IPC，并把 wait_many/direct handoff贯通。再依次用 Process/Thread/Mapping permits替换 process_create/map/watch/exit，接 ClockHandle和 HiveBase gateway，最后删除 raw console/workspace/0–12 wrapper。Native SDK/libOS 与一个真实 Native ELF作为第一消费者；WASI adapter复用同一 handles做交叉验证。

定量 ABI 不再停留在“之后再定”。`docs/NATIVE-ABI.md` 与
`shared::kernel_abi` 已经固定 revision 1 的 `a7=0/1/2`、argument/result
registers、inline word ceiling、descriptor/attachment/wait wire layout、
`RawHandle = slot24 + generation24 + type16` 和 KernelStatus 数值；Rust host
layout/invalid-bit tests、RISC-V release build及 ELF 常量检查已经通过。汇编中的
call 编号由 `global_asm const` 直接取 Rust 常量，不维护第二份手写编号。

CORE-1 同时固定了第一版 RV64 integer trap contract：`TrapFrame = regs[32] +
sepc`，size `0x108`；每 Thread 当前有 16KiB kernel stack；`satp` 通过独立
AddressSpace projection 恢复；`sscratch != 0` 只表示 VU frame，进入 kernel 后
立即清零；返回 mask `0xC6702` 清 `SIE/SPP/VS/FS/SUM/MXR`，再置
`SPIE=0x20`。按地址猜测 trap 来源的 `trap_from_s` 已删除。完整 QEMU VERIFY
已经覆盖数千次 timer preemption、阻塞/唤醒、fault/exit 和双 workspace 重启。
P1 还在既有 QueueFull→yield 点设置互异的 x1–x31 canary 与故意不可作为 kernel
stack 的用户 `sp=0x202`，恢复后先快照再逐项比较并产生 `GPR31_OK`。这证明当前
integer frame 经真实调度往返保持，不把它扩大解释为所有 formal operation 均已
证明各自的 clobber/preserved 契约。

剩余的不是重新讨论这些数值，而是完成它们的消费者和压力门：

1. 让新 dispatcher 真正消费 0/1/2，逐项校验保留位，并一次删除旧 0–12；
2. 将 TrapFrame offset 从“Rust 布局断言 + 汇编字面 offset”改为同一生成源；
3. 实现真实 handle table、Endpoint、WaitId 与 D90，使 descriptor/attachment/
   completion 不再只是线级 schema；
4. 在已经通过的 x1–x31 yield canary 之外，用 kernel synchronous fault、恶意
   descriptor、两 Thread、`-smp 2/4` 和真机/profile 固定其余 preservation 与
   fastpath 门槛。

后续实现可以在新 ABI revision 中改变尚未承诺的容量，但不得回写 revision 1
既有字段，也不得重新引入 Linux syscall policy、PID 寻址、裸资源地址、任意用户
pointer、第二套 wait/exit 状态机或旧 ABI compatibility branch。

## 3. POC 范围（第一阶段验证主线）

**POC 追加验证线（D56–D64，Task SM）**：多 hart 调度演进——HS 层 guest 调度机制（pick_next 决策点 + 状态机四分 + 饥饿 watchdog）+ 多 hart central 形态（-smp 2 验证/-smp 4 验收）+ 前台优先策略（S4）；详细路线见 PLAN Task SM 系列与 §2.9。

**6 项验证主线**（其余机制仅设计不实现）：

1. **包/装配机制**（优先）：lore 底座 + 装配图 + 只读映射 + 版本多样化（Task F1 服务层装配 + F2 hivebase 双 guest 跨 guest 只读共享，见 PLAN）。
2. **两级隔离**：VS 虚拟机 workspace + 轻量沙盒 workspace，同抽象不同隔离级别。
3. **极简微内核 + 系统服务栈**：IPC/调度/分页/中断 + 用户态进程管理、Memory Manager、IPC 管理服务。早期定长 Message/PID 队列只保留机制验证价值；目标契约是 §2.16 的 EndpointHandle、可信 CallContext、Invoke/Send/Stream、弹性/紧急池与受控共享数据面。
4. **Capability 权限**：typed Grant、可信执行身份、时限/委托/撤销、用户不可进入 SYSTEM 控制边界。
5. **快照回滚 / 分支**：基于 lore 修订链的 workspace 生命周期验证。
6. **网络渠道抽象**：OS 统一渠道接口（应用只看性能指标）。

**POC 追加验证线（D47–D49，Task J）**：「获取用户输入 → 启动基本 APP → shell」交互闭环——主线 1（包/装配）与主线 3（微内核+服务栈）的交互面收口：控制台输入链（getchar syscall 11，非阻塞 + NoData）+ 装配器 launch（包 → 块 → 进程）+ 独立 shell 服务（pid 10）。非目标：FS、argv/env、job control。

**POC 第二阶段（可选）**：lore server 跨机部署 + 经授权 subtree 的 shadow/quarantine 模式（D79）。
**执行形态迁移（D92 取代 D91 的优先级）**：现有 POC 的平铺 RISC-V app 和手写 WASM MVP 模块只保留机制证据。下一阶段优先让 Rust custom target 生成合规 ScriptOS Native ELF，并以 single-member NativeLoadPlan 贯通 Package Store→assembler→StartCommit→D90，再扩展 `/deps` 多 ELF、版本约束与 edge-bound relocation；WASM 同时按“Core bring-up、Component/WIT 正式应用”贯通同一启动/退出和 typed host interface。两种格式均为一等公民，同一入口有合规目标 ISA native variant 时默认装配 Native ELF；Linux ELF 不进入当前实现范围。archive IR 草稿的 checkpoint/block 模型仍是 runtime 内部设计参考，不自动成为对外 ABI。
**内存形态迁移（D93–D98）**：PT-1–PT-5 继续先消除写死 HPA/G-stage，但 2MiB block、裸 GPA、well-known MM PID 和 fault 即死亡只保留 POC 证据。正式 Native ELF/WASM loader 依赖 §2.19 的 4KiB VS page、MemoryObject/MappingRecord、commitment、PagerBinding 和 D90 attachment；逐 fault pager 正确性先于 FaultPermit 优化，PLAN 后续只能按 §2.19.12 拆任务，不能自行选择另一套 pager ABI。
**关机形态迁移（D99）**：现有 shell exit→PM 固定 PID 级联→guest SRST 只保留 QEMU bring-up 证据。目标必须先由 HiveBase 线性化显式 MachineShutdownOperation，再由 assembler/PM/D90 按依赖收口 workspace，最终以 KernelQuiesced/forced freeze 汇聚到唯一 SRST；关机失败有界升级，clean 只由 durable flush 与 BootSessionClosed 证明。对应实施项已经进入权威 PLAN 的 POWER-1，不再以旧 Task 日志推进。
**线程/等待/时间迁移（D100–D102）**：CORE-1 已经拆开 Process/Thread/TrapFrame、per-Thread kernel stack 和线程级 `WaitingLegacyIpc`，删除按 `sepc` 猜 trap 来源；但是每进程仍只有一个初始 Thread，IPC wake 仍跨上下文写保存的用户 VA，ready-empty 仍 halt，deadline 仍是裸 `rdtime`。下一步按 PLAN 的 AUTH-1/WAIT-1 继续建立 bounded wait_many、generational WaitId/sequence、恢复时 copyout、AtomicWaitKey、BootMonotonic absolute deadline 和 ready-empty WFI；用户 task/fiber、mutex/condvar/timer heap 留在 runtime，SYSTEM 只获得 BootServiceSet 明示的有界 recovery CPU reserve。
**标准流/terminal/shell 迁移（D103–D107）**：当前 raw getchar、直接 UART、固定 W-block capture/status、`/tmp/.pipe` 顺序模拟、固定 shell PID 和 foreground polling 只保留交互烟雾测试证据。目标先固定 StartupData/InitialHandleTable 和 ByteSource/ByteSink/ByteChannel，再建立 SYSTEM Terminal Provider、稳定 TerminalSession、HiveBase FocusEpoch 与 InteractiveShellEntryContract；workspace 切换不改进程 stdio，detach 不 EOF，多 shell 不依赖内核 process group。对应实施顺序已经写入权威 PLAN 的 STREAM-1/TERM-1/FOCUS-1/SHELL-1。
**安全熵形态迁移（D109）**：当前 POC 没有正式 random authority，也不能把 rdtime、地址、PID、固定测试 seed 或 xorshift fixture 当作安全熵。目标先保持本地 handle/CallId 的 table+generation 安全不依赖随机，再建立单一 SYSTEM Entropy Service 和显式 RandomInterface。无 source 时进入 DegradedNoEntropy 而不是阻塞最小本地系统；secure operation fail-closed，VERIFY deterministic provider 只由外部测试装配注入。
**Native 陷入 ABI 迁移（D110）**：当前 0–12、PID Message、raw console/workspace 转发、process_create/map_block/watch 和“编号永久只追加”只保留 POC 证据。目标以 exact KernelABIRevision 启动 Native ELF，只保留 cap_invoke、wait_control、current_execution 三类逻辑 trap；策略服务先生成 one-shot permit，内核只做 handle/等待/上下文/PTE 等机械提交。Native/WASI/SYSTEM 复用同一 capability 语义，不维护旧 syscall compatibility。
**明确后置**：异构算子队列调度、统一虚拟内存、自研组网、UB 网络、进程行为审计全量实现、GUI（定位于用户层应用，见 D20）。

### 3.1 M1「最小相对完善系统」里程碑范围（D111，2026-08-20 用户确认）

**定位**：M1 是目标架构的第一个端到端中间里程碑。它的验收集小于 PLAN「完成的定义」十五条，但**不推翻任何目标架构决策**：M1 外特性仍以本文档为目标继续有效，M1 只是不为它们设验收门。取舍原则 = **架构骨架必须完善且正确**（全部适用权威边界符合 D66–D116、无 POC 旁路残留），并且最小用户路径必须真实可用。

**M1 验收集（全部满足才算 M1 完成）**：

1. **微内核主干**：formal ABI v1（`cap_invoke`/`wait_control`/`current_execution`）是 VU→VS 唯一陷入面；旧 syscall 0–12、PID Message、raw console/time/workspace passthrough 全部删除；Process/Thread、generational handle、统一 wait core、EndpointHandle IPC、typed LaunchAuthority/StartPermit、StartCommit/D90 全部生产化。骨架支持多 Thread，但 M1 只运行每进程一个 Thread。
2. **内存**：VS 4KiB 页、MemoryObject/MappingRecord、commitment 四态、per-AddressSpace VirtualLayoutRegistry、系统管理的随机 code/heap/stack、永久 guard、exact PagerBinding 逐 fault 协议；backing 仅 anonymous zero + sealed initial Native image + stack demand growth。CoW、通用 file-backed/shared writable mapping、FaultPermit、demand package page reload 不在 M1。
3. **可信启动**：BootGeneration bundle 来自 persistent raw store 的受保护 boot slot；内核验证并只先提交 PM，PM 从 InitialHandleTable 消费 exact root StartPermits。QEMU loader、内核硬编码五角色表和 runtime NORMAL/VERIFY 分支均不属于启动权威。
4. **包与装配**：Package Store 完成 workspace 本地下载 staging → hash/manifest 校验 → SYSTEM 不可变 PackageRevision promote → ready receipt；assembler 完成 AssemblyRevision、`/bin` 只读 ActionView、`/app`、`/deps`、多版本 direct binding 和激活更新。FAT `/disk/bin` 不再提供 executable bytes。
5. **Native 工具链**：Rust custom target、linker policy、CRT/`_start`、panic/allocator、StartupData/EnvBlock parser、最小 libOS 和 package builder 能产生并验证真实 `ET_DYN` PIE ScriptOS Native ELF；先闭合 single-member LoadPlan，再以至少一个真实多 member/relocation corpus 证明 `/deps`，不把“只支持 `R_RISCV_RELATIVE`”与多 ELF 同时冒充完成。
6. **VFS 与容量**：typed Namespace/Directory/File handle、`/bin`·`/app`·`/deps`·`/tmp`·`/data/<username>`·`/safe` 基本语义可用；M1 支持 capability-scoped symlink、工作目录、创建/读写/rename/unlink 和 system/others/own 脱敏容量视图。hardlink、动态 mount 与完整 quota 策略后置。
7. **env、标准流和交互**：Workspace Environment Service 提供 base revision、session branch 与只读进程 EnvBlock；shell 是普通 Action，至少支持命令解析、`export`、cwd、启动、退出码、重定向与真实并发 pipeline；stdio 为显式 ByteSource/ByteSink，pipeline 为有界 ByteChannel；单 SYSTEM Terminal Provider/单 TerminalSession 完成 UART adapter、输入、输出与有界 backpressure。多 session、ControllerHandoff、workspace focus 切换后置。
8. **应用闭环**：核心命令集以 Native ELF PackageRevision 安装并经 `/bin` ActionHandle 启动，能够查看/修改 `/data/<username>`、使用 env/cwd、组成 pipeline、观察 CompletionRecord，并在失败时得到结构化结果；不接受由 harness 直接调用旧服务路径代替用户闭环。
9. **数据与关机**：workspace data/env/assembly revision 的最小 snapshot/rollback/clone 投影闭环；POWER-1/2/3 的单 workspace 形态可用，clean 只由 durable flush + BootSessionClosed 证明，重启后持久对象、引用和 active revisions 一致（T6）。
10. **熵与验证**：Entropy Service 接口与 DegradedNoEntropy 形态就位；本地 handle 安全不依赖随机，无 approved source 时 secure operation fail-closed；T0–T4 + T6 全过（`-smp 1`），所有 production test-mode 分支和 M1 对应 POC 旁路归零。T5 多 hart 不属 M1 门。

**M1 明确不验收（目标不变、仅后置）**：WASM 执行轨（D92）；轻量沙盒级 workspace（§5 未决问题 1）；多 workspace 并行与 focus 切换事务化（D106）；多用户隔离的完整 enforcement（对象标签仍必须正确）；网络渠道与分布式同步；每进程多 Thread 与完整 TLS；CoW 与通用 file-backed/shared writable mapping；hardlink、普通应用动态 mount 和完整 quota 策略；多 TerminalSession/ControllerHandoff；AUDIT-1 全量审计；DEV-2 完整设备生命周期；Component/WIT；direct handoff/register-inline 等 IPC 快路径；Linux 兼容、GUI、IR checkpoint、异构调度、UB、自研组网。

## 4. 已确认决策记录（ADR 摘要）

本节按时间保留 ADR 编号和实现证据。**后编号 ADR 可以取代前编号 ADR；被取代的旧行只用于解释历史实现，不再约束目标架构。** 本轮主要取代链为：D12→D68/D77，D19 的执行优先级→D91→D92，D22→D70，D26/D50 的设备数据面→D72/D87，D31/D33/D34 的 PID/平面名/无限回收 POC→D82–D89/D94/D96/D101/D110，D36/D43/D48/D49 的编排归属→D66，D37→D74，D38/D39/D42→D71，D41/D45→D69/D70，D44/D46 的固定 cache→D67/D94，D43 的退出协议→D90，D46 的手写 WASM 子集定位→D91/D92，D65 的“VS 默认 2MiB、4KiB 后置”→D93，D78 的单一 Owner/未定义 commitment→D94/D95，D89 的抽象分页快路径→D96/D97，shell exit/PM 固定 shutdown cascade/guest SRST→D99，单 ProcessContext 调度/Blocked 标志/裸 rdtime→D100–D102，raw getchar/直接 UART/固定 shell PID→D105–D107/D110，W-block capture/status 与 `/tmp/.pipe`→D103/D104，当前 0–12/裸 PID-GPA/workspace passthrough/append-only 编号纪律→D110。

| # | 决策 | 理由 |
|---|---|---|
| D1 | **已由 D111 的可用里程碑取代**：仍允许研究性推倒错误 POC，但正式路线必须形成真实可启动、可交互、可持久恢复的 OS | 避免“研究项目”成为长期保留不可用旁路或只完成孤立机制的理由 |
| D2 | RISC-V + QEMU，H 扩展 | 与文档一致，虚拟化验证需要 |
| D3 | 全 Rust | 与 rustsbi/lore 一致，统一工具链 |
| D4 | 复用基础设施，自研核心 | 控制工作量，核心机制自研 |
| D5 | HiveBase=底座（HS），SoS=guest（VS） | 虚拟化分层，workspace 虚拟机化 |
| D6 | workspace 统一抽象，隔离级别是属性 | 模型优雅，两级实现可分别走通 |
| D7 | 极简微内核（IPC/调度/分页/中断） | 保持"内核回归 CPU 驱动"哲学 |
| D8 | lore 对象语义作为包与同步的统一底座；系统内集成方式由 D35 修正为自研 no_std 子集，lore 本体在 host 侧复用 | 内容寻址/去重/稀疏物化与设想天然契合 |
| D9 | shadow 是模式，lore 是引擎 | 分层解决 git/shadow 分歧 |
| D10 | Capability 主干 + 场景补充 | 文档主线，可完整验证 |
| D11 | 安全分层：HiveBase 边界，SoS 内权 | 与两级隔离自然对应 |
| D12 | **已由 D68/D77 取代**：旧结论“运行期不存在 SYSTEM 服务”仅保留为历史；现约束是用户不可进入 SYSTEM，受信任 SYSTEM 服务可由 immutable generation 在运行期维持 | Package Store 需要高信任但不应进入内核/HiveBase |
| D13 | 内存三层职责 | 与两级隔离自洽（用户主动选择一步到位） |
| D14 | IPC 独立服务 + 弹性池；目标职责和安全/性能契约由 D82–D89 收束 | 文档主线，弹性池值得验证 |
| D15 | 内核本地调度，异构队列后置 | 内核保持极简 |
| D16 | 网络渠道抽象纳入 POC | 用户明确要求（第 5 轮） |
| D17 | lore server 先行，自研组网独立实验线 | 跨机同步低成本先行 |
| D18 | POC 6 项验证主线 | 见第 3 节 |
| D19 | **执行载体并存事实保留，具体权威与优先级由 D91、最终由 D92 取代**：原生二进制 + wasm 载体 | 历史决策没有定义 Package Store、assembler、统一启动事务和正式 ELF/WASM ABI |
| D20 | GUI 定位于用户层应用，POC 不做（默认） | 2023 遗留问题收口；workspace 内应用即可承载 |
| D21 | 补充模型按场景引入，其余不引入（默认） | 仅永久只读区等具体场景用 BLP |
| D22 | **POC 裁剪，目标由 D70 取代**：早期只实现 CAP 继承与检查；目标审计范围扩展到所有系统可观察的安全相关行为 | 保留历史范围，不限制目标架构 |
| D23 | 两级隔离共享同一套服务接口语义（默认） | IPC 可见性、配额语义一致，仅隔离机制不同 |
| D24 | lore server 拓扑：POC 二阶段单 server（默认） | 先验证基本跨机同步 |
| D25 | 同步来源标记进入二阶段；其安全边界已由 D79 扩充为 SyncPolicy、E2E safe、quarantine 与 assembly 禁入 | 不阻塞一阶段，但不得只靠“可回滚”代替隔离 |
| D26 | 驱动接口与实现分层；POC 用 virtio 验证。具体 DeviceHandle/MMIO/DMA ownership 与无 IOMMU 限制由 D72 收束 | 机制与策略分离 |
| D27 | 启动链承载映射：QEMU BootROM → rustsbi-qemu（=stage0+HiveBase-M，M 态 trap+SBI）→ `boot/` crate（=HiveBase-H 进入点，0x80200000 进入 HS）。Task B 起 HiveBase-H 核心实现位于 `hivebase/` crate，boot 仅保留启动进入与交接 | PLAN 禁自写 SBI；rustsbi-qemu 即 rustsbi 官方 QEMU 平台固件，与 D4"复用基础设施"一致；自研 M 态固件不增加 POC 验证价值（默认决策，可推翻） |
| D28 | Task B 验证配置：guest 恒等映射（GPA=HPA，hgatp Sv39x4，G 阶段翻译真实生效）+ 静态分区配额（配额=区域大小）+ HS 顺序运行循环（时间片调度归 Task C）。trap 委派：HS 自主配置面 = stvec/hedeleg；**medeleg/mideleg 归 M 态固件**（QEMU 11 实测 HS 读写 medeleg 均触发 illegal-instruction），委派覆盖由行为探针验证 | 验证"两级隔离"主线的最小必要复杂度；按需映射/超售与调度在对应演进触发条件出现时升级（默认决策，可推翻；medeleg 归属为平台实测修正） |
| D29 | SoS 内核运行形态：`sos-kernel` 作为 hivebase 的 **VS 级 guest** 运行（G 阶段恒等映射），其用户进程为 VU 模式；内核自建 VS 级 Sv39 页表（内核页 U=0、进程页 U=1）；内核 guest 区域静态固定（0x85000000..0x87000000，32MiB，链接=装载地址，免 PIC），内核镜像由 QEMU `-device loader` 在装配期装入（POC 装配机制，Task F 包机制取代） | ARCHITECTURE §2.1 SoS 系统层=guest OS 内 VS 微内核+用户态服务，与 HiveBase-H 分层自洽（默认决策，可推翻） |
| D30 | VS 定时器虚拟化路径：HS 转发 SBI TIME set_timer（VS ecall→HS→M，转发时清 hvip.VSTIP）；HS 使能 sstatus.SIE + **sie.STIE** 接收 M 侧委派的 STIP（rustsbi-qemu mideleg=全委派，已源码+实测确认）；HS 收到 S-timer 中断时**先应答**（sbi set_timer(MAX) 清 STIP 防重入）再置 hvip.VSTIP 经 hideleg(bit6) 注入 VS；内核（VS）须自开其虚拟 sie.STIE + SIE 才能接收 VSTIP。hedeleg 委派面（F1b 扩展）：VU 异常委派给 VS 内核自主处理（bit8 VU ecall、bit12/13/15 VS page fault、**bit2 illegal-instruction**——F1b 死亡转换前提，实测无 bit2 则 VU 非法指令直达 HS 杀死整个 guest）。时间片调度在内核，HS 不感知进程 | PLAN 验证"时间片轮转可见"需要真实定时器；这是 H 扩展定时器虚拟化的标准路径（含实测修正：每因使能位 + 重入应答 + VU 异常委派面，默认决策可推翻） |
| D31 | shared/ 的早期定长 Message + sender/receiver PID 是 POC ABI；当时保留结构化错误与 syscall 追加纪律。目标由 D82–D89/§2.16 取代为 EndpointHandle、可信 CallContext 和 typed operation，追加纪律再由 D110 取代为 exact-revision 新 ABI；禁止 PID 公共寻址或把 payload/sender 字段当安全身份 | 保留最小 IPC 证据，同时关闭身份伪造通道；历史编号不形成兼容债务 |
| D32 | 历史设计意图吸收：archive 原始笔记 12 项补充（§2.8 E1–E12）作为设计方向与任务输入并入权威文档；「no kernel / Linux 兼容进内核 / 每 CPU 一内核」三项已被 D7/D15 取代，不再作为目标 | 治理要求单一权威来源；吸收不推翻任何已决决策（默认决策，可推翻） |
| D33 | Task D 服务栈运行模型是历史 POC：系统服务 = VU 进程、well-known PID、Blocked-recv、独立 Sv39 地址空间、2MiB map block、初始 4 项弹性队列和 QEMU loader。目标保留 VU 隔离、blocked 调度与弹性资源证据；well-known PID、无限回收语义和 loader 权威分别由 D83、D86、D66/D67 取代 | POC 第 3 条主线的最小服务模型，不再固化目标 ABI/资源策略 |
| D34 | 2MiB MM block、4-byte 名字表、固定初始队列和阈值预扩容是 Task D2 POC 载体；初始调用者归因保留。平面注册名由 D71/D83 取代，池耗尽目标由 D86 改为紧急 reserve + 有界回收 + `ResourceExhausted` | 保留机制证据，不把测试尺寸或不安全 liveness 假设固化为目标契约 |
| D35 | lore 集成形态（E1/E2a 实测证据修正 D8 的 POC 路径）：**系统内（E2/F）= 自研 lore 语义子集**——blake3 内容寻址 + **自研 FastCDC 语义分块器**（gear 滚动哈希 + min/avg/max 切块，规格参照 FastCDC 论文；E2a 实测 fastcdc crates.io 全版本无 no_std，2.0.0 仅缺一行 `#![no_std]` 但 fork 违反不 vendor——故自研，约 150 行）+ 不可变修订链 + 轻量分支；依赖集 = **仅 blake3**（crates.io、no_std 已验证）；不 vendor、不提取 lore 代码；**lore 本体定位 host 侧，经 CLI/server 二进制使用**（POC 二阶段 D17 跨机同步路线不变）；「lore 作为库直接复用」放弃——两条硬事实：① Epic 私有 quinn-proto fork（0.11.13 版本号、`max_rtt`/`is_crypto` 无公开源）② MSRV ≥1.89；子集以 E1 四语义验证为规格，对象格式与 lore 的对齐性为演进项 | E1/E2a 实测证据（API diff、最小复现、全版本 grep、riscv 交叉构建）；自研分块器与 D4「自研核心」一致（默认决策，可推翻） |
| D36 | 装配图解析、版本策略和 reconciliation 位于 SoS 用户态 assembler，HiveBase 不持包策略；D66/D68 进一步把 Package Store 独立为 SYSTEM VU 服务并收束 assembler/PM 权威 | 机制、校验与 workspace policy 分层 |
| D37 | **由 D74 扩充**：保持干净重激活与不迁移进程内存；snapshot 从（装配图，data）扩为（AssemblyRevision，data revision，safe revisions），排除 temp | safe 必须随装配原子回滚 |
| D38 | **已由 D71 取代**：workspace 单 provider 只是早期 POC 限制；同 workspace 多版本现在是基本能力 | consumer-specific binding 才能表达真实依赖闭包 |
| D39 | **由 D71 收束**：保留“包声明需求、装配图决定实例”的分工；取消平面依赖键，改为 content alias / InterfaceId / OperationId / action alias 分离 | 不同对象需要不同身份与存活语义 |
| D40 | Cordis 借鉴落地范围（全部为 Task F/G 设计输入，不回改已 review 的 Task D）：① 撤出顺序 + 存活绑定（注册表条目与提供者进程存活绑定，依赖者先撤、提供者后回收——provided-by 语义）；② L-Raise 失败语义（启动/运行失败 = 已装效应全恢复 + 记录在条目 + 不自动重试，重启为编排层决策）；③ interception 元数据承载 safe 授权与 CAP 时限（策略在 context、运行时可调，检查在 SoS 服务层——D11 不变）；**不引入**进程内 fiber 概念（进程 = 组件粒度） | 三者是 Cordis 借鉴中收益/成本比最高的；均无需新特权组件；论文核心机制（可逆效应/响应式 coeffect/收敛定理）以设计动机存于 docs/archive/cordis-分析笔记.md（用户确认 2026-08-14，可推翻） |
| D41 | **已由 D69 取代**：workspace 成员治理资格可对等，但 UserId 数据、safe 与授权必须区分；其他用户对象默认不可见 | 多用户不能退化为单用户标签 |
| D42 | **已由 D71 取代**：禁止包依赖键、IPC 服务名、operation 和 command alias 共用平面键空间 | 类型化身份避免歧义和错误重绑定 |
| D43 | 内核拥有权威死亡状态转换并报告结构化 death fact；PM 管进程生命周期和快照；assembler 消费死亡事实执行 provider withdrawal/reconciliation。早期由 PM 编排全服务 teardown 的实现由 D66 取代 | 死亡事实是机制，依赖恢复是装配策略 |
| D44 | F1/F2 和双 guest 只读共享保留为 POC 证据；`0x89000000..0x8A000000` 固定共享 cache、QEMU loader 和配额豁免不再是目标，由 D67 的动态 sealed cache 取代 | 物理共享证据不应固化缓存布局 |

| D45 | Task G 的全局权限位、单 UserId 和 PM query 是 POC 证据；目标由 D69/D70 取代为系统绑定执行身份、typed Grant、PM 局部快照和资源端检查 | 保留已验证时限/撤销路径，不固化单用户全局权限集 |

| D46 | 自研 wasm MVP 解释器与 import→syscall 往返只保留为执行载体 bring-up/VERIFY 证据；固定 cache/PM 选映像由 D66/D67 取代，公开 WASM ABI、Rust target 与双轨优先级由 D91/D92 取代 | 手写 fixture 不能冒充 Rust WASM toolchain/runtime conformance |

| D47 | 控制台输入路径（Task J1）：UART → SBI legacy console_getchar → HS 转发 → 新 syscall getchar（**编号 11**，Task C 确认；10 已被 SYSCALL_TIME 占用，D45）；语义 = 非阻塞 + NoData 结构化错误（与 D31 一致，内核不缓存，输入缓冲在 shell 层）；HS 转发面 = hivebase ecall 转发表（F2 已合入，门禁解除）；固件支持待 W1 验证（rustsbi-qemu@b82151a console_getchar，缺失走 fw-patches 补丁 + sha256 重锁）；双 guest 共享 UART → 输入归属 guest A 独占（POC 默认） | 输入是交互闭环全链第一缺口；非阻塞语义避免内核等待队列新复杂度（用户确认 2026-08-14，可推翻） |
| D48 | store→memory→process_create 证明运行期装载可行；目标启动由 D66/D76 收束为 ActionHandle→PackageInstance namespace→PM create，不再假定平铺二进制或 PM 应用目录 | 物化机制与启动权威分离 |
| D49 | 独立 shell service/pid 10 是历史交互 POC；NORMAL shell 是 assembler action 启动的普通 package，VERIFY 由生产服务外 harness 承载 | shell 不应成为特殊系统服务 |

| D50 | RAM disk/block service 证明块协议可行；其固定区和全 VU U=1 RW 映射被 D72 判定为安全违规。目标 persistent raw store、受控 block data plane、boot pivot 与 quota 语义见 D67/D72/D75 | 保留块层证据，废弃不安全映射 |

> D20–D46 为架构师默认决策，用户可随时推翻；推翻时更新本表并调整对应任务。
> D47–D49 为 2026-08-14 交互闭环（Task J）用户确认决策，同样可推翻。
> D36–D44 为 2026-08-14 clarify 会话用户确认决策（Cordis 借鉴落地与 Task F 拆分），同样可推翻。
> D50 为 2026-08-15 用户确认决策（RAM disk 先行；FS 详细设计待用户）。
> D51–D55 定义于 PLAN.md（FS-1、Task M 系列、Shell-app），本表自 D56 续。
> D51 方案 C 的实现拆解（2026-08-19 用户协同）= PLAN `FS-ARCH-0` + `docs/FS-ARCH.md`；其中与 D66–D108 冲突的过渡实现按新 ADR 迁移。

### 多 hart 调度演进决策（2026-08-17，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D56 | 目标 hart 数 = **2 验证 / 4 验收**；路线 **S0→S1→S2→S4**（S0 规则与登记 → S1 机制面抽象 → S2 多 hart central → S4 前台优先策略）；S3 分层 DSQ 与 N5 等为 Deferred | -smp 2 覆盖「决策 hart + 执行 hart」关键场景，-smp 4 为验收目标；机制面先行保证 S2 时策略面与状态机已就位（用户确认 2026-08-17，可推翻） |
| D57 | **固件升级 rustsbi 0.4.1**（用户建议：已更新到 0.4.1）——S2 preflight 首项；升级后重验 B1/C1/D1 平台事实（SRST panic、getchar 非阻塞、aclint/nakedasm 补丁对应面、sha256 重锁）；若出现阻塞问题**回报用户再决策**，不自行回退补丁链或换版本 | 0.2.0-alpha.3 为历史锁定版本，0.4.1 具备更完整的 HSM/IPI/PLIC 能力面；历史 SRST panic 教训要求升级走 preflight 验证而非随 S2 混改（用户确认 2026-08-17，可推翻） |
| D58 | 多 hart 形态：**S2 = central scheduling**（hart 0 独占决策/共享状态/诊断行，执行 hart 经请求槽 + IPI RPC）+ **guest:hart 1:1 分区 + guest 单 vCPU**（内核/服务栈零改动）；S3 = per-hart 本地队列 + 全局队列 + 工作窃取（scx DSQ 模型） | central 形态让现有不变量（trap 边界轮转、诊断行原子、分配器无锁）最大程度存活；1:1 分区亲和无迁移（K210 实证）；scx_central→DSQ 演进历史压缩为我们的路线（用户确认 2026-08-17，可推翻） |
| D59 | 控制台输出模型 = **record 级 AMO 锁**（用户方案）：per-hart 格式化 → `spin_lock_irqsave`（AMO `.aq/.rl`、锁前关本 hart 中断）→ 整条 record 持锁输出；panic = owner hart 选举 + emergency 无锁 raw UART；guest 侧字符粒度输出由归一化锚点（W2_FLAT 先例）容忍；Phase 2/3（先格式化后持锁 / record ring buffer）Deferred | 「锁一条 record 而非一个字符」是用户给出的并发序列化原则；irq-save 防持锁自死锁；panic liveness 优先于排版（用户确认 2026-08-17，可推翻） |
| D60 | 空闲模型 = **建 UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 前提；guest getchar API 在该阶段保持轮询兼容。正式输入 API/路由由后续 D105/D106 取代，D60 只保留硬件唤醒与 POC 零回归结论 | 先解除 WFI 与轮询 UART 的硬件冲突；后续不让迁移期 getchar 自然长成 terminal ABI |
| D61 | **guest 状态机四分（Ready/Running(hart)/Dead/Done）进 S1**，含单所有权不变量 | K210 报告记载「正在执行 + 仍在就绪队列 → 双跑」真实 bug 类的前瞻预防；单 hart 下零行为变化，S2 从重构变启用（用户确认 2026-08-17，可推翻） |
| D62 | S4 优先级策略语义 = **前台优先**（前台 guest 优先获得时间片、后台让路） | scx_rustland「交互优先」思路对应现有交互诉求；EDF 相对截止期为后续设计方向（用户确认 2026-08-17，可推翻） |
| D63 | 验证载体：**VERIFY 保持 -smp 1 逐字零回归 + 新增 verify-mp.sh** 承载多 hart 锚点 | 现有判定集是全部历史证据的回归基线，多 hart 化一次性迁移风险不可控；独立入口可证伪地验证新形态（用户确认 2026-08-17，可推翻） |
| D64 | per-hart 时间统计（N5，K210 ThreadTrace 思路）= **Deferred** | 不阻塞 S2；trigger = 需要测量 guest 亲和性/决策开销时立任务（用户确认 2026-08-17，可推翻） |
| D65 | **页表与物理内存所有权（ScriptOS 独有，非 Linux 移植）**：QEMU 只声明 RAM，系统发现后自管；VS satp=GVA→GPA、HS hgatp=GPA→HPA，禁止影子页表；HiveBase/内核/MM 三层职责、连续 workspace GPA 窗口、散布 HPA 帧、TLB fence、G-stage U=1、页表页来自帧池和 loader 区保留等结论继续有效。旧结论“VS 默认 2MiB、4KiB 仅在压力触发后 upgrade”由 D93 取代；PT-1–PT-5 的 2MiB block 只保留为消除写死 HPA 的迁移阶段 | 保留两级硬件翻译和权威分层，同时不让早期 block 粒度覆盖 Native ELF/WASM/stack/CoW 所需的正式 4KiB VM |

### 原始设计核对与 IPC 性能/安全收束（2026-08-19，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D66 | `/bin` 是 assembler 从当前 AssemblyRevision 发布的只读 action view；assembler 是 NORMAL boot/exec、环境激活与 reconciliation 权威。PM 收缩为进程生命周期、死亡事实和 CAP 快照；VERIFY 迁出生产服务 | 消除 FAT/static table/PM 多重启动权威和测试策略污染 |
| D67 | persistent raw store 是 PackageRevision、manifest、依赖对象与引用账本权威；FAT 仅普通授权数据面。固定 cache/QEMU loader 退为过渡，目标为 Package Store 写入、校验、seal 后的动态可驱逐 cache | 保持持久性、不可变多版本、去重与可恢复性 |
| D68 | Package Store 是 dedicated SYSTEM control workspace 中用户不可登录/替换/调试/挂载/遍历的高信任 VU 服务；HiveBase 只给账本/帧/sealed map 机制，微内核不持包策略 | 包核心脱离可替换内核，同时不落入用户信任域 |
| D69 | USER/WORKSPACE/PACKAGE 是对象与执行上下文的正交安全标签；身份至少绑定 `(UserId, WorkspaceId, PackageInstanceId, ProcessId)`。`/data/<username>` 以稳定 UserId 为权威，成员治理对等不等于互读数据 | 恢复原始多用户不可见性并避免 Unix 用户目录成为权限权威 |
| D70 | CAP 升级为 typed `Grant(subject, resource/interface, rights, deadline, grantor, delegation)`；系统边界盖章真实调用者。审计覆盖 typed action、跨边界 IPC/RPC、CAP、package/assembly、namespace、device、workspace/resource，使用 hash-chain append-only 且不默认记录 payload | 单个 u32 权限位无法表达对象、委托、时限和跨边界归因 |
| D71 | content dependency 使用 consumer-local alias→exact export；service dependency 使用 InterfaceId→provider；operation 使用 OperationId；command 使用 assembler action alias。同 workspace 多版本为基本能力，运行期不重新求解 | 取消 D38/D42 的平面键与单 provider 假设 |
| D72 | 只有获授权 driver/resource service 可映射 writable MMIO、块数据面和 DMA；无 IOMMU 时不可信 workspace 禁止直接 DMA。VFS 不作为 DeviceHandle/InterfaceId/资源授权的替代物 | 全 VU U=1 RW 映射是正式安全违规 |
| D73 | clone 统一为 assembly/data/safe 子集投影；parent 只表达 lineage；不提供通用 merge。switch 有界 freeze 非 daemon，daemon 留在后台 quota；destroy→tombstone，purge 才物理删除 | 把原始生命周期设想转成可恢复、可归因的状态机 |
| D74 | data 是经 DataGrant 暴露的用户/workspace 所有数据；safe 分 user/workspace scope、按 package 隔离并使用版本化分支/单写租约；temp activation-scoped。snapshot 原子含 assembly+data+safe、排除 temp | 支持多用户、多版本、迁移与可靠 rollback |
| D75 | workspace 存储 thin-provisioned；quota/reservation 与 on-write allocation 分离，statfs 返回实际可分配量。空间只暴露 system/others 聚合和 own 明细。bootfs→raw store→Package Store→assembler→atomic pivot，失败进入显式 recovery | 避免伪分区、信息泄露与静默 RAM 降级 |
| D76 | 原生 root 是 assembler 构造的 `/bin`、`/app`、`/deps`、`/data`、`/safe`、`/tmp`、`/mnt` 视图；`/app`/`/deps` 用户不可控。包由 Entrypoint/ExecutableObject/RuntimeCode/Resource/Metadata/Export/ProvidedInterface 等可组合特征描述，不设封闭应用类别 | 支持命令、资源应用、服务、WASM 与外部生态，而不引入 Linux 全局安装树 |
| D77 | machine generation 与 workspace boot generation 都是签名不可变代际，只在 boot/single-user/recovery 切换并保留旧代 rollback；运行期只重装配用户态。bootstrap Package Store 可验证后 handoff | SoS kernel 可替换不应破坏包核心与恢复链 |
| D78 | 内存属性正交化的方向保留：package/file cache 可 DropAndReload，heap/stack Preserve+Movable，DMA Pinned，stack 使用 guard+demand growth、无固定物理栈区。单一 Owner 和未定义 Residency/commitment 的部分由 D94/D95 扩展 | 支持热插拔、回收和移动而不混淆“可丢弃”“可移动”“必须驻留”和“由谁计费” |
| D79 | 同步默认不传播：temp 永不、safe opt-in+E2E、data 按 SyncPolicy、package 仅 Package Store；远端进入带 provenance 的 quarantine branch，不能直接成为 root/exec/assembly | 防止同步机制成为恶意软件传播与供应链绕过路径 |
| D80 | 拒绝 universal resource-as-file：VFS 权威只覆盖持久 bytes/namespaces；设备、进程、网络、workspace、package、memory 使用 typed services/cap handles/actions，FHS/dev/proc 仅由 libOS 或管理视图合成 | 路径不具备表达资源所有权和操作契约的能力 |
| D81 | 不新增通用 supervisor；PM 是 boot generation 的首个 VU 生命周期根，只按 immutable BootServiceSet 维持 exact root roles。普通恢复策略仍属 assembler。PM 死亡导致 workspace generation 重启；assembler/Package Store/block root 可局部有界恢复，故障期间已有 sealed 运行态继续、新控制面操作 fail closed。AssemblyHead 使用 OperationId journal + CAS 唯一提交点；预算耗尽逐级升级至 generation rollback/recovery | 避免 PM/assembler 循环依赖，同时不新增第二套进程或授权权威 |
| D82 | versioned interface 的每个 OperationId 显式声明 `Invoke`（有界请求/回复）、`Send`（异步事件）或 `Stream`（共享数据流）；三者共用 EndpointHandle、可信身份、CAP、deadline、取消、错误和审计语义。小参数 inline，大数据只走 typed attachment | 不把所有 IPC 强制成一种同步模型；按业务依赖选择最低总成本路径 |
| D83 | assembler 在激活期把 InterfaceId 解析到 exact provider；IPC 管理服务据此建立 endpoint，微内核签发 per-process generational EndpointHandle。稳态调用不重新查名字/包/grant，不允许 receiver PID 公共寻址；provider 死亡推进 endpoint epoch 使旧 handle 精确失效 | 同时消除运行期重解析成本、PID 复用劫持和服务名伪造 |
| D84 | 调用身份、CallId、origin/current sender、workspace/package、当前 HandleTable epoch、invocation grant digest、delegation、charge owner、deadline/revocation 与 audit trace 均由内核/可信 gateway 盖章。有效下游权限取 endpoint、provider、origin 委托、resource handle、deadline/budget 和 gateway policy 的交集；reply 使用一次性 continuation，handle 仅可 Borrow/Move/收窄 Delegate。handle 的 operation budget 只在 exact interface domain 内解释，40-byte attachment 显式携带 ceiling；CPU/内存/I/O 等多维资源仍由 CallContext/BudgetSet 计量 | 防止 payload 身份伪造、confused deputy、伪造回复、越权委托、预算跨域洗白与陈旧调用 |
| D85 | 同一微内核内合格的 `Invoke` 可走 direct handoff：caller 等待，内核在 provider 地址空间和 provider-owned stack 上建立 InvocationContext，捐赠有界调度预算/优先级/deadline并以一次性 continuation 返回。只迁移调度上下文，不迁移 caller 身份/CAP/用户栈；跨 workspace/机器不得 direct handoff | 获得 RPC-like 低延迟，同时保持地址空间、身份和能力隔离 |
| D86 | IPC 使用有 quota 的弹性普通 pool、低水位预扩容和内核专有 reclaim reserve；stack 服从 guard+demand growth。下游消耗默认归因 OriginExecutionContext，provider OwnCall 自行计费。E6/D33/D34 的“回收直到成功”被有界 attempt/time/resource budget 取代，耗尽返回 ResourceExhausted，reserve 失效升级 generation unhealthy | 保证回收控制面 liveness，同时关闭无限重试、资源洗白和 reclaim livelock/DoS |
| D87 | 共享内存零拷贝只能通过 typed SharedRegionHandle/BufferHandle，使用 CallerOwned/ReadBorrowed/WriteTransferred/Returned/Revoked ownership；裸 VA/GPA/HPA 不得作为 capability，默认禁止跨信任域 SharedMutable。驱动/块/网络采用 typed IPC 控制面 + credit ring/buffer 数据面，仍服从 D72 的 MMIO/DMA/IOMMU/bounce-buffer 边界 | 吸收 address-token/数据面性能收益而不牺牲类型、撤销、所有权和设备隔离 |
| D88 | assembler 可在 AssemblyRevision 中显式选择独立 providers 或一个 exact sealed combined provider 同时实现多个 InterfaceIds；不做运行时进程融合。可变状态必须只有一个提交权威，combined provider 扩大的 identity/CAP/safe/fault domain 必须显式记录。当前拒绝 IC0/IC1 式普通服务入内核/内核地址空间 | 优先通过减少调用和重复状态提升性能，不扩大微内核 TCB 或隐式信任域 |
| D89 | 跨 workspace gateway 必须重封 handle/CallContext并保留 provenance；跨机器使用认证加密、channel epoch、sequence/nonce、replay window 与 operation idempotency，transport 语义异步。IPC 验收同时测频率、链深、队列/切换/复制/pool/reclaim/安全路径；安全 audit 固定记录后批量 hash-chain，必要记录不可静默丢弃。可推广“服务预决策、内核执行 typed 预授权机械动作”的快路径，但不得搬入业务策略 | 性能优化覆盖完整调用图，并保持跨边界防伪、防重放、可审计与极简内核边界 |
| D90 | 进程退出是 PM 协调的两阶段资源注销事务：内核介导 `process_exit_declare` 原子停止全部线程并产生可信 TerminationFact；typed handle/mapping attachment 安装与 freeze 共用 ProcessId/lifecycle epoch 线性化门；PM 以 `(ProcessId, ExitOperationId)` 幂等协调 IPC/driver/MM/HiveBase/其他 provider 回收；receipt 齐全后才由内核销毁页表根、调度/IPC 机制对象并发布 CompletionRecord。正常退出、fault 和强制终止复用同一状态机；未确认回收不得复用身份/页/进程槽，失败留在 ReclaimPending 并有界恢复或升级 generation unhealthy | 保留微内核内存三层和资源 provider 单一权威，同时消除“活进程的页先被回收”、回复丢失、退出与新资源发布竞争、裸 PID 伪造、重复 free 和未回收资源被重新分配的事务窗口 |
| D91 | **优先级由 D92 取代，结构性结论保留**：确认 WASM 一进程一身份、Component/WIT/typed host interface、原始 executable 为权威且 AOT/load cache 为派生物；Native ELF 使用版本锁定 custom target；Linux ELF 等基础语义成熟后仅以用户态 personality/libOS 立项 | 先完成了 Rust target 可用性与 Linux/ScriptOS ELF 边界裁决，但“WASM 默认、Native 实验”不再是当前目标 |
| D92 | ScriptOS Native ELF 与 WASM 都是一等执行公民；同一 EntryContract 存在合规目标 ISA Native ELF 时，assembler 默认优先 Native，并在 AssemblyRevision 中一次锁定，禁止失败后静默换轨。两种格式共用 ActionHandle、LaunchOperation、StartCommit、Process/Thread 分层状态和 D90。Native ELF 以 `/app` 主对象、`/deps` RuntimeCode、sealed NativeLoadPlan、PIE/PIC、eager edge-bound relocation、版本/ABI/symbol requirements 和最小 ELF note 扩展运行；WASM 采用 Core bring-up + Component/WIT/WASIp2 正式 profile。二进制只声明需求，最终 PackageRevision/CAP 由 assembler/系统决定 | 保留 WASM 可移植与受控 runtime 能力，同时让已经具备完整工具链和正式装载契约的机器原生程序成为系统默认高效路径；避免把原生重新退化为 flat blob、环境库搜索或权限旁路 |
| D93 | 内存粒度正式分层：HiveBase 默认以 2MiB workspace extent 做物理分配/回收/hotplug，MM 在其中管理 512 个 4KiB GPA slot；VS 进程页从正式 VM 起一律以 4KiB 为标准，2MiB VS leaf 只在 backing/权限/security/lifecycle 完全一致时作为可拆分优化。跨 workspace sealed 子页使用 4KiB G-stage leaf 或 visibility 完全一致的整 extent | Native ELF 段、WASM linear memory、stack guard、CoW 和文件页不能由 2MiB block 安全/经济地表达；同时保留 workspace extent 与 HPA 管理的简单边界 |
| D94 | 内存长期逻辑对象只有 MemoryObject 与 MappingRecord；页驻留是内部状态，不暴露全局 PageObject。SecurityScope、ChargeOwner、BackingAuthority 与 LifecycleAttachments 分离；MM 是映射/commitment/fault 权威，Package Store 保持 sealed package cache 权威，MM 保持 anonymous/file-backed VM page 权威，同一 backing page 不得出现两个独立 dirty/提交权威。文件 mapping 初期只读，私有写转 anonymous CoW，共享可写 file mapping 延后 | 避免复制 Linux mm/VMA/page-cache 组合体，关闭共享对象计费洗白、双缓存写回冲突和文件 revision TOCTOU |
| D95 | 明确 VirtualReserved/PreserveCommitted/Resident/ReloadableResident 四种量；无 swap 初期禁止匿名内存无担保 overcommit。Preserve 在首次可写前必须取得 HiveBase/workspace commitment，合法已 commit fault 不得再返普通 OOM；WASM memory.grow、heap 和 stack frontier 先 commit 后可见。内存属性扩展为 Reclaim/Mobility/Residency，pager-critical 为 Wired、DMA 为 Wired+Pinned | 把“按需分配”与“是否保证保存内容”分开，防止系统在写入发生后才发现无法兑现不可丢失内存 |
| D96 | SoS 管理的 VS fault 唯一权威语义是内核经不可伪造 PagerBinding 把可信 FaultContext 派发给 exact SYSTEM MM；普通 binding 来自 LaunchOperation，root binding 来自 BootServiceSet/WiredOnly 启动，应用不可替换。FaultReplyHandle 一次性绑定 exact process/address-space/mapping/page/epoch，MM 返回 typed Install/Reject/Fail/Cancel，内核只执行 W^X、scope、generation、TLB/I-cache 与 D90 gate 的机械校验。G-stage fault、kernel-mode fault 和完整外来 guest OS 自管的 VS fault 均不得进入该 pager | 实现用户态内存策略，同时防止伪造 fault/reply、陈旧安装、MM 泛化映射权、confused deputy、启动递归和跨特权级异常混淆 |
| D97 | 逐 fault pager IPC 是基线；FaultPermit 只允许 MM 对 exact MappingId/epoch、对象页、权限、已扣 commitment/reserve 和预留 oplog 作批量预决策。zero/COW/已 resident RO page 可机械快化，cache miss、新 commit、权限提升、executable 首次物化和 device mapping 必须慢路径。install、unmap、CoW、共享撤销与 D90 freeze 共享 epoch/attachment 线性化；页复用必须等待跨 hart TLB 和 DMA/device receipts | 吸收微内核 IPC 性能经验，但不让快路径成为第二个 pager 或产生未计费、不可恢复、use-after-free 的 PTE |
| D98 | assembler/BootServiceSet 计算并 Wired pager-critical 闭包，为每 Thread 预留 FaultWait、为 pager/reclaim 保留独立 IPC/内存和 MM replacement budget。MM 死亡后 resident PTE 可继续、旧 permit 默认随 PagerEpoch 失效、新 mutation fail closed；新 MM 依据 checkpoint、bounded recovery journal、KernelMappingView/PTE、HiveBase/Package Store ledger 和 D90 facts 对账，不能闭合则 generation unhealthy。秘密页禁止跨 security scope 内容去重，owner 变更前 scrub；SYSTEM MM 属 TCB，只承诺 fail-stop 恢复和跨 workspace/设备机械遏制，不宣称 Byzantine 容错 | 关闭 pager 自缺页、低内存递归、恢复时猜测归属、fault storm、stale cache、数据残留和共享物理页侧信道等对抗性盲区 |
| D99 | 整机关机/重启是 HiveBase 唯一线性化的 MachineShutdownOperation；调用者必须持有 generational MachinePowerControl，shell exit、PM 或单个 guest SRST 均不构成全机请求。提交后关闭新 workspace/exec/assembly/package/persistent admission，assembler 按 AssemblyRevision 反向依赖 drain，PM 以 WorkspaceCloseEpoch 抑制预期 root restart 并执行 D90，内核发布 KernelQuiesced，HiveBase 最终停止所有 workspace/hart 后调用 SBI。graceful 有界升级为 forced，任何 forced/flush/receipt 失败标记 Unclean 但不得无限阻止关机；clean 只由 store/block durable flush 和 BootSessionClosed 证明。PowerOff 与 RebootCurrentGeneration 共用同一收口路径 | 把会话退出、workspace 停止和整机掉电分开，保持 assembler/PM/HiveBase 既有权威边界，防止伪造关机、root 被重启、单 guest 越权掉电、固定 PID 级联和失败 spin，同时在完整设备/事务设计后置时仍提供可终止且不伪造 clean 的基本系统闭环 |
| D100 | Process 持有地址空间、身份、共享 handle/CAP table 和 D90 生命周期，Thread 是内核唯一可调度实体并拥有寄存器、stack/TLS、wait/fault、预算和 ISA/execution-class tag；语言 task/future/fiber 只存在于用户 runtime。StartCommit 发布初始 Thread，后续创建与 mapping/lifecycle gate 原子关联；thread_exit 只结束自身，唯一 live-thread 1→0 转换触发一次 Process D90，process_exit 冻结全部 Thread；未处理的同步硬件 fault 默认终止共享地址空间的整个 Process | 消除一 ProcessContext 同时承担地址空间、线程、队列和调度状态的混淆，在不增加第三套内核 task 实体的前提下支持 Native/WASM runtime、多线程、join、D90 和未来异构 execution class |
| D101 | 内核只提供一个 wait core：既有 typed handle 通过 WaitSource/readiness sequence 进入 bounded wait_many，空集合+deadline 表达 sleep；每 Thread 至多一个 generational WaitId，registration 后二次检查关闭 lost wake，ready/timeout/cancel/revoke/death 以 terminal CAS 保证只入队一次，恢复时重新 poll/copyout，禁止 wake 跨上下文写保存的用户 VA。异步 Invoke 以 caller-side InvocationHandle 成为 source；AtomicWait 把 local VA 解析为 MemoryObject+offset+SyncEpoch 并绑定 MappingEpoch，支持 spurious wake，不把 VA 当 capability。初期不提供持久 WaitSet、kernel mutex/condvar/semaphore 或 PI-futex | 让 IPC、pager、completion、shutdown、runtime synchronization 共用可证明的等待/取消边界，关闭检查后睡眠、ABA、重复 enqueue、buffer unmap 任意写、超时伪装业务回滚和共享地址伪造，同时控制内核对象数量 |
| D102 | HiveBase 持有 machine-generation BootMonotonic，时间值绑定 ClockEpoch；kernel wait、IPC/CAP/shutdown/reclaim 使用 absolute monotonic deadline，workspace time view 在后台/freeze 时继续前进，wall clock 不参与安全判断，reboot/不连续恢复推进 epoch。runtime 自管 timer heap，初期无公共 Timer 对象；ready queue 为空时内核编程最近 deadline 并 WFI，不能把全部 Waiting 当死锁 halt。SYSTEM root 仍走相同调度器，只能从 BootServiceSet 获得有界、可计费的 recovery CPU reserve | 防止 wall-clock 回拨、freeze 延长授权、相对 timeout 漂移和无工作即停机，同时给 pager/PM/shutdown 在资源压力下留下可审计的最小推进预算而不创建无界 SYSTEM 特权 |
| D103 | StartupContext 分为有界不可变 StartupData/EnvBlock 与显式 InitialHandleTable；argv/env 不产生权限，stdio/working-directory/namespace 等按槽传递 generational typed handle，未列出 handle 不隐式继承。普通 ExecutionContext 只能由 assembler scoped LaunchAuthority seal，root 只能来自 BootServiceSet handoff；PM 只协调/提交不能补填。Process 内部 identity+HandleTable、AddressSpace 与首 Thread 由 StartCommit 一次发布，StartFact 只保存 initial grant digest；initial staging 只允许 exact-generation Move 与受限 Delegate，拒绝 invocation-local Borrow；commit 前重查 revocation/deadline，abort 恢复 Move 原 generation并 release Delegate reservation | 防止环境字符串、PM/PID、父进程 fd 表、启动后补身份/handle、Borrow 生命周期升级或裸 UART 成为隐藏授权面，并让 Native/WASM 共用同一执行输入输出契约 |
| D104 | 标准输入输出采用 ByteSource/ByteSink；匿名 ByteChannel 提供 bounded credit、partial I/O、WaitSource、AtomicWriteLimit、last-writer EOF 与 all-reader BrokenStream。文件重定向复用同一接口，pipeline 的 stages 独立准备并并发 StartCommit；CompletionRecord/ProcessHandle 取代 W-block status，当前不引入内核 process group | 取代固定 capture 区和 `/tmp/.pipe` 顺序模拟，在不复制 POSIX 全套对象的前提下获得真实 backpressure、close、失败回收和 shell 可组合性 |
| D105 | SYSTEM Terminal Provider 持有 InteractiveSeat、workspace-scoped TerminalSession、presentation/profile 与 seat/controller/foreground binding；应用 stdio稳定连接 TerminalSession，workspace 切换只替换外侧 SeatBinding。detach 不 EOF，后台输出留原 session；scrollback有界且截断显式，可靠输出必须使用 lossless file/log sink | 让 A/B workspace 可往返切换且不改写每个进程 stdio，分离物理设备、虚拟终端、调度和持久日志，并阻止后台输出串线 |
| D106 | WorkspaceFocusOperation 由 HiveBase 以 FocusEpoch 唯一线性化；Terminal Provider 只提供 exact generation/epoch/deadline 的 one-shot SeatBindingPermit。FocusEpoch、SeatBindingEpoch、ForegroundEpoch、ControllerEpoch 分离；旧 InputBatch 不得重标，新旧切换窗口 input fail-closed。pre-commit失败保留旧 focus，post-commit provider失败保持新 focus并对账，不静默回滚 | 关闭旧输入重放、A/B 双投递、provider伪造 focus、slot ABA、准备失败先冻结旧 workspace以及跨 shutdown/restart 错接 generation 等竞态 |
| D107 | shell 统一为 InteractiveShellEntryContract-v1；assembler 的 InteractiveProfile选择 exact ShellAction并负责 controller-loss恢复。每 TerminalSession只有一个 ControllerLease；并行 shell使用多个 session，同 session嵌套/替换通过 ready-before-commit的 ControllerHandoff推进 ControllerEpoch。无固定 shell PID、shell syscall、隐式 signal或内核 process group | 兼容 bash/zsh 等不同用户态 shell而不固化其语法/实现，让 shell可崩溃恢复、嵌套和替换，同时保持 terminal/focus/launch权威不被 shell接管 |
| D108 | Native v1 正式支持相对/绝对 symlink，但 symlink 只保存 TargetText，不携带 capability、对象身份或执行权。每次解析绑定发起 handle 的 ResolutionRoot：正常 Namespace/WorkingDirectory 以进程 NamespaceRevision 为根，窄 DataGrant/委托 handle 以 synthetic grant root 为根，委托只能收窄。每分量重新校验可见性/grant，open 在一致 directory revisions 上一次签发 exact handle；follow/retry/长度均有界。`/app`/`/deps` 可含 immutable link，`/bin` 永远是 ActionView；hardlink 与动态 mount 后置 | 保留用户和工具链实际需要的 symlink 语义，同时关闭绝对链接逃逸、ambient namespace 扩权、symlink swap TOCTOU、循环 DoS、未声明依赖和伪造 executable/action 等路径 |
| D109 | 本地 capability/handle/CallId 的不可伪造性来自 authority-local typed table、CallerContext、generation/epoch 与不复用纪律，不依赖随机编号。随机字节由用户不可控的单一 SYSTEM Entropy Service 通过显式 RandomInterface 提供；approved source 经授权 driver/HiveBase sealed input 进入，Native/WASI 不得 ambient fallback。无安全熵时最小本地系统进入 DegradedNoEntropy 继续运行，但密钥、不可预测 token 和无独立 nonce 唯一性证明的安全操作 fail-closed。provider state 不进入 workspace snapshot/clone/rollback，崩溃后必须 fresh reseed；VERIFY deterministic provider 只存在于无生产 signing/enrollment capability 的专用测试装配 | 让本地微内核安全不被硬件 RNG 可用性绑架，同时不把时钟、PID、固定 seed 或恢复后的旧 DRBG 状态伪装成密码学安全随机；统一 Native/WASM random 接口并关闭低熵启动、source 伪造、回滚重复流、reply 自动重放、耗尽攻击和测试熵污染生产边界 |
| D110 | 正式 Native VU→VS ABI 完全取代当前 0–12 POC，不承担旧编号兼容；Native ELF/NativeLoadPlan/StartCommit exact 匹配 KernelABIRevision。逻辑陷入面只保留 `cap_invoke`、`wait_control`、`current_execution`：target handle type/revision 分隔 operation schema，blocking invoke/receive 只融合 D101 wait core；大参数使用 typed BufferHandle，除 AtomicWait 外不把 local VA 当 capability。HandleAttachment 固定 40 bytes；Restrict/Duplicate 使用 exact 32-byte GrantRestriction，Close 无 descriptor/deadline且不依赖 provider/object 存活。进程/线程/映射/workspace等策略先由 assembler/BootServiceSet/MM/HiveBase生成 exact one-shot permit，PM 只能机械协调/提交；文件、terminal、包、设备、随机和 service policy不成为 syscall。ProcessExitDeclare 只做 D90 freeze且无需 PM批准；Native/WASI/SYSTEM复用同一能力语义，Linux personality后置 | 把“极简微内核”落实到真实 trap边界，删除 PID/GPA/raw console/SBI passthrough和内核策略入口；同时关闭 generic invoke类型混淆、attachment半转移、预算丢失、PM自填身份、阻塞双状态机、pageable pointer递归 fault、trap寄存器泄漏、退出半回收和旧 ABI残留，并允许 direct handoff/register inline 等性能优化在同一安全语义内实现 |

> D66–D116 为 2026-08-19 至 2026-08-21 原始设计核对与后续 IPC/进程生命周期/执行载体/内存 pager/关机/线程等待时间/交互终端/namespace/安全熵/Native ABI、可信启动、地址随机化与 workspace env 讨论中确认的目标决策。权威手册、ABI 与 PLAN 必须同步更新，代码现状只作为迁移证据。

### M1 里程碑范围收束（2026-08-20，用户确认）

| # | 决策 | 理由 |
|---|---|---|
| D111 | M1「最小相对完善系统」不是机制演示：单 hart/单 UserId/单 normal workspace 下，formal ABI、PM-first boot、4KiB pager、Package Store/assembler/Native 工具链、typed VFS+symlink+容量、Workspace Environment Service、单 TerminalSession、shell/coreutils/pipeline、持久 revision 与关机必须形成真实用户闭环；WASM、多 workspace focus、多用户完整 enforcement、多线程和性能快路径后置。完整验收集见 §3.1 | 关闭“架构骨架存在但系统无法实际使用”的范围漏洞，并让每个 M1 组件都能被公开用户路径验收（2026-08-21 用户确认） |
| D112 | P1 采用**增量构建、一次 runtime cutover**：formal ABI/handle/wait/IPC/StartCommit/最小服务与外部 harness 可以在独立代码路径逐步完成，但 production 不引入双 dispatcher、per-service strangler、legacy↔new bridge 或跨世界发现。切换里程碑在同一原子变更中启用 0/1/2、切换完整最小服务闭包和 BootGeneration、删除旧 0–12/Message/loader/VERIFY production path；旧 POC 由 Git branch/worktree 保存 | 目标主干的强依赖使按服务切换需要额外兼容 ABI、身份桥和双生命周期，复杂度大于一次切换；独立构建/测试仍能控制风险（2026-08-21 用户确认） |

### StartCommit wire 与启动契约收束（2026-08-20，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D113 | 启动授权使用长期 scoped `LaunchAuthority` 与线性 Move-only `StartPermit`，删除 generic KernelPermit；StartPrepare 从 authority 派生用户/workspace身份并绑定 sealed-unbound AddressSpace，StartPermit 内部保存 InitialThreadPlan（MappingId+offset），StartCommit 原子发布 Process 内部 ExecutionContext/HandleTable、AddressSpace 和初始 Thread。InitialGrantDigest 只进 StartFact 审计，不存在作为当前授权的 GrantSnapshot 对象；Permit 重复提交幂等，commit 前 Close=abort。具体语义见 §2.18.3 和 `NATIVE-ABI.md` §4.3 | 消除 payload 身份、内核角色表、permit type 碰撞、PC/SP 所有权混淆、过期 snapshot 权威和五对象人为拆分（2026-08-21 用户确认） |
| D114 | M1 BootGeneration bundle 来自 persistent raw store 的受保护 boot slot，包含不定长 exact RootProcessSpec/DAG/Wired RootImagePlan；kernel boot verifier 机械准备 root 并只先 StartCommit PM，PM 从自己的 InitialHandleTable 消费其余 exact StartPermit。QEMU loader 不提供 root bytes，内核不并行启动固定五角色；交互 generation 必须包含 Terminal Provider，正常包闭环必须包含 Package Store。M1 单 generation，root 失败进入 unhealthy→受控重启，不做原地替换 | 恢复 PM 作为生命周期/死亡事实根，同时避免 boot 对 pager/Package Store 的循环依赖和“loader 已降权但仍是 bytes 来源”的矛盾（2026-08-21 用户确认） |
| D115 | 所有用户 code/deps/private data/heap/thread stack/shared mapping 由 SYSTEM MM 在每个独立 AddressSpace 内随机分配并登记；跨进程 GVA 不要求唯一。不可变 RX/RO 物理页可共享，虚拟 placement 独立；Native ELF 必须 PIE/PIC，栈由系统 reservation+guard+demand growth 管理，StartCommit 校验 PC/SP、mapping generation、seal 与 W^X。熵不足显式记录 DegradedNoEntropy | 以统一 MappingRecord/VirtualLayoutRegistry 提供 ASLR 和利用缓解，同时避免全局 VA 表的碎片、低熵与 DoS；随机化不替代 capability/W^X/NX（2026-08-21 用户确认） |
| D116 | SYSTEM Workspace Environment Service 按 WorkspaceGeneration 托管 immutable base revision、session branch 和 process snapshot；shell `export` 修改 session branch，显式 workspace-env commit 才更新 base。LaunchOperation 必须提交 exact EnvViewHandle，服务生成只读 EnvBlock 映射到 Startup Arena；env 非权限，身份/资源/secret 分别走 sealed context、typed handle/credential。Environment Service 以 NoEnvironment EntryContract 自举，不增加 ConfigView 服务 | 统一多 shell、持久化、并发 CAS、snapshot/rollback 与零 IPC getenv，同时阻止 env 成为 ambient capability 或由 assembler/shell 任意伪造（2026-08-21 用户确认） |

## 5. 未决问题

1. **轻量沙盒级 workspace 的安全下限细节**：与虚拟机级共享接口语义已定（D23），具体隔离机制实现细节待任务中确认。
2. **驱动接口/实现分层的治理机制细节**：规范归属已定（D26），治理流程（注册/进主线标准）待驱动任务细化。
3. ~~lore 引擎集成的裁剪范围~~ → **已收口（2026-08-14，D35 + E1 评估）**：整 crate no_std 化不可行；系统内自研语义子集（blake3+fastcdc）、lore 本体 host 侧经 CLI/server。
4. **WASM profile 的实现规格**：D92 已确认“Core bring-up + Component/WIT/`wasm32-wasip2` 正式应用”的分阶段组合；仍需在实现前固定 WIT world/version、WASI 接口覆盖、validator conformance、engine revision、AOT key 和 adapter 生成位置。engine 可以替换，但不得改变一进程一身份、StartCommit 后实例化和 typed host capability 边界。
5. **同步文件标记 API 语义**：D25 定为设计方向，具体 API 形态待 lore 集成阶段产出。
6. ~~**SYSTEM 的调度特权**~~ → **已收口（D102）**：SYSTEM 与普通 Thread 共用调度机制，只允许 BootServiceSet 明示有界 recovery CPU reserve/priority ceiling/周期上限；reserve 耗尽升级 unhealthy/forced，不存在无界“自由执行”。
7. ~~**UART RX 中断路由的 guest 面语义**~~ → **已收口（D105/D106）**：D60 的 raw getchar 轮询只用于 POC；正式输入经 SYSTEM Terminal Provider 的 typed ByteSource/TerminalEvents、WaitSource 与 epoch 路由，UART RX 中断只负责唤醒可信 input adapter，不决定 workspace/session。
8. **IPC 剩余定量默认值**：D82–D89/D110 与 `docs/NATIVE-ABI.md` 已固定对象、权限、状态、cap_invoke 边界、handle 位宽、inline/attachment 上限、40-byte attachment、32-byte GrantRestriction 和失败语义；最大调用深度、队列/warm pool/reclaim 预算、各 interface 的 operation budget 单位及 schema 编码仍需基于 QEMU/真机基准形成独立可测试规格。这些数值可以调优，但不得重新引入 PID 寻址、裸地址 capability、跨 interface budget 换算、无界资源或 payload 身份。
9. **内存/pager 具体 ABI 与定量值**：D93–D98 已固定 MemoryObject/MappingRecord、4KiB VS 页、commitment、PagerBinding/FaultContext/FaultReply、FaultPermit、page-cache 权威、Wired 闭包、失败与恢复语义；实现前仍需用独立可测试规格固定 handle/epoch 位宽、FaultContext 字节布局、每线程 FaultWait 大小、recovery/oplog 编码、PTE software bits、ASID/VMID 分配、最大 mapping/fault 数、commit/reserve 默认值和基准阈值。这些数值可以调优，但不得重新引入裸地址、应用自选 pager、匿名 overcommit、双 page cache 或 G-stage fault 普通补页。
10. **启动、线程与二进制剩余编码**：D92/D100–D104/D110/D113/D115 已收口 assembler-authoritative exec、scoped LaunchAuthority/typed StartPermit、PM 非身份权威、StartupData/InitialHandleTable、typed stdio、Process/Thread/用户 task 分层、三类逻辑 trap、permit consumption、Thread/process exit、统一 wait/AtomicWait、monotonic deadline、WASM 实例化时机、NativeLoadPlan、ELF requirement/selection、per-AddressSpace random layout 和双轨优先级；`docs/NATIVE-ABI.md` 固定线级编码。实现前仍需以生成源固定 ELF note 编号、完整 relocation whitelist/corpus、TLS、未来 FPU/vector class、constructor/destructor、panic/unwind、LaunchAuthority restriction 和 EnvBlock 字节上限。它们不得重新打开执行权威、静默换轨、runtime 搜索依赖、CAP 自声明、PM 自填身份、隐式 handle 继承、任意 user pointer、旧 syscall兼容分支或第二套等待状态机。
11. **stream/terminal 的定量 ABI**：D103–D107 已固定对象、权威、状态、失败和安全语义；实现前仍需以独立规格和基准固定 handle/epoch 位宽、StartupData 与 event schema、channel credit/buffer/AtomicWriteLimit、wait fan-out、terminal ingress/output limits、scrollback quota、escape parser limits、focus/handoff deadline、geometry/profile negotiation 和各类审计字段。数值可以调优，但不得重新引入裸 UART路由、旧输入重标、detach EOF、无界历史、双 controller、固定 shell PID或 `/tmp/.pipe`。
12. **Native VFS/namespace/DataGrant 完整契约与 symlink 定量 ABI**：D108 已固定 symlink、ResolutionRoot、follow/final-component、TOCTOU 和执行隔离语义；实现前仍需固定 handle/schema 编码、最大 target/path/follow/retry 数、name normalization policy、FileObjectId/DirectoryObjectId、enumeration continuation、DataGrant 对已发布 handle 的 revoke 语义、create/rename/unlink/write/durable 边界与 backend conformance。D108 不能被实现成旧路径 IPC 上的一次字符串递归，也不代表其余 VFS 问题已经默认决策。
13. **Entropy Service 算法与定量规格**：D109 已固定单一 SYSTEM 权威、显式 RandomInterface、DegradedNoEntropy、non-idempotent RandomFill、snapshot/clone 排除和 VERIFY 隔离；实现前仍需由安全评审与目标平台实验固定 CSPRNG/mixer 算法版本、seed/reseed policy、source health policy、最大请求/并发/caller quota、EntropyEpoch 编码、QEMU/真机 approved source 清单与状态查询 schema。算法和数值可以替换，但不得让本地 capability 依赖“随机编号”、引入 runtime fallback、恢复旧 DRBG state 或在无熵时伪造 CryptoReady。
14. ~~**Start 授权模型**~~ → **已收口（D113）**：StartPrepare target 是 workspace/root scoped LaunchAuthority，输出线性 Move-only StartPermit；内核无 PID/角色表，PM 只能 Move/消费 exact permit。剩余的字段宽度、rights bit 和 operation id 属于 `NATIVE-ABI.md` 的定量实现任务，不再是架构分歧。

> 已通过默认决策收口的原问题（GUI 归属 D20、补充模型时机 D21、进程包装范围 D22、隔离语义 D23、server 拓扑 D24、标记 API D25、驱动分层 D26）不再列为未决。
> 多用户身份、默认不可见性和 `/data/<username>` 已由 D69/D74 收口；更细的共享 UI 与密钥恢复策略仍可后续设计，但不能回退为单用户标签。

## 6. 演进触发条件

- lore centralized → 去中心化：当"无服务器组网"成为硬需求时重估（D8/D17）。
- 异构队列调度升级：当多核/异构设备成为主要矛盾时（D15）；多 hart **机制**演进已立项（D56–D64，§2.9），异构算子队列仍后置。
- central → 分层 DSQ（S3）：当 hart 数超过 4 或需要 hart 亲和/负载均衡时（D58）；届时分配器/全局队列引入锁与原子。
- 分配器/共享状态上锁：当所有权需要离开决策 hart 时（R9 维持期间无需）。
- emergency/debug console Phase 2/3（先格式化后持锁 → record ring buffer + console owner）：当真实硬件波特率下持锁诊断输出成为可观测瓶颈时（D59；用户 terminal presentation 已由 D105 分离，不能复用这条 raw console 作为 stdout）。
- 运行时策略热切换：当 NORMAL 用户想现场对比调度策略时（boot 时选择 + 重启生效先行）。
- 用户态调度策略服务（scx_rustland 思路）：当策略需要动态状态或频繁实验时；届时新增 versioned `SchedulerPolicy` typed interface，由 assembler 固定 provider、由授权控制面生成有界 activation permit，内核只消费策略输出并执行调度机械动作；不得向旧 syscall 12 追加 workspace op 或恢复 passthrough 转发链。
- 进程级调度策略（优先级/截止期）：当 guest 内服务延迟/吞吐竞争成为主要矛盾时（S4 之后；内核 next_running 契约点已预留）。
- persistent WaitSet/time fast page/专用 trap fastpath：先按 D101/D102/D110 跑通 bounded wait_many、恢复时 copyout、AtomicWait、ClockHandle.Now、absolute deadline 与 ready-empty WFI；只有真实 runtime/网络/GUI 基准证明重复 registration、wait-many 分片、clock trap 或 generic cap dispatch 成为主要成本时才增加，并且必须复用 WaitSource/sequence/terminal CAS、workspace time view、typed handle 校验与同一提交点，不能以优化名义新增第二 ABI 语义。
- IC0/IC1 式特权隔离重估：只有 profile 证明 activation prebinding、O(1) 鉴权、direct handoff、共享数据面和 combined provider 全部落地后，地址空间切换仍是主要瓶颈时才允许重新提 ADR；触发只允许讨论，不自动授权服务入内核。
- 预授权缺页 fastpath：先按 §2.19 跑通逐 fault pager、fault injection 与恢复对账；只有 profile 证明 pager IPC 频率/尾延迟成为主要矛盾时才启用 FaultPermit/page reserve/oplog，且只缓存 MM 已作出的有界决定。
- 单 guest 多 vCPU：当 guest 内并行成为硬需求时（届时 GuestContext 派生多 vCPU 上下文 + guest 内 IPI）。
- per-hart 时间统计（N5）：当需要测量 guest 亲和性/决策开销时（D64）。
- 恒等 GPA=HPA → 帧池 + 非恒等 G 阶段（D65）：当 QEMU `-m` 成为唯一硬件内存输入、写死 HPA 表成为主要矛盾时（Task PT 系列；本条件已触发，2026-08-18）。
- 统一虚拟内存升级：当真实异构内存（GPU/DPU）进入验证范围时（内存三层之上的第四层扩展）。
- 自研组网并入：当分布式组网实验线（Aware/PBFT，全 Rust）验证成熟时（D17）。
- 系统内存储子集 ↔ lore 对象格式桥接：当 POC 二阶段 lore server 跨机同步接入时评估（D35）。
- 动态资源申请/冻结（E1）：MEM-1/5/6 已落地相邻 grow/shrink + quota 查询（动态 guest、无鉴权）。完整 sudo 式升级 / 冻结 / 非相邻 / 远程算力调度仍后置。
- 进程独立地址空间（E5）：Task D 实现进程管理服务时（Task C 的共享页表简化随之替换）。
- 2MiB VS huge-page 合并：4KiB 已由 D93 变成正式 VM 前置条件，不再等待“浪费明显”才升级；只有连续 512 页在 backing/权限/security/lifecycle 上完全一致且基准证明 TLB 收益显著时，才增加可拆分 huge-page promotion。
- shared writable file mapping：只有 VFS/MM 单一 dirty owner、write lease、truncate/commit/crash recovery 和 revision publication 形成独立 ADR 后才允许；此前 read-only mapping + anonymous PrivateCow 是唯一文件 VM 语义。
- hardlink：只有 FileObjectId/DirectoryObjectId、多个 NameBinding 的 owner/charge、unlink 后引用、safe/data 跨域限制、snapshot/rollback 与 GC 语义形成独立 ADR 后才允许；不能把 D108 symlink entry 换成对象 id 就声称支持。
- live namespace update / 动态 mount：只有运行中新增 DataGrant 必须稳定出现在路径树、且 direct handle 不足时才讨论；届时必须定义 NamespaceRevision 更新、现有 DirectoryHandle view、revoke 和并发 open 的事务，普通应用不能直接编辑 mount table。
- 持久 entropy seed / 跨重启随机连续性：只有设备根密钥、受认证 secret store、anti-rollback counter、crash-atomic 更新和清除/轮换语义形成独立 ADR 后才允许；此前 Entropy Service 重启必须 fresh seed，无 source 就保持 DegradedNoEntropy。per-hart/consumer-local DRBG 只有 profile 证明单一服务成为瓶颈时才讨论，并且必须保持 D109 的唯一逻辑权威、domain separation 和 reseed 状态。
- 进程内细粒度组件 / fiber（D40 推论）：当出现进程内插件式组合需求（服务内多组件动态装卸）时（届时在服务进程内引入 fiber 层）。
- 进程状态迁移（DSU 式）：当「干净重激活」语义下的保活迁移成为硬需求时（D37）。
- 反应式语义全面推广：Task F1 落地撤出顺序 + 存活绑定后，若需推广到全部服务调用时（D40①）。
- 多 physical seat / view-only mirror：单 local InteractiveSeat 与多 TerminalSession 已由 D105/D106 收口；只有出现多个用户同时交互的硬需求时，才定义 focus domain、scheduler foreground集合、mirror disclosure与独立输入 ownership，不能简单复制当前全机 FocusRecord。
- Linux ELF compatibility（D92）：只有在版本化 syscall 语义、4KiB VM/page fault、thread/futex/signal、fd/poll/socket、ELF initial stack/TLS/dynamic loader、VFS namespace 和 assembler-authoritative exec 都形成可测试契约后才允许立项；起步范围为用户态 personality/libOS 承载的静态 musl profile，不能以“ScriptOS Native ELF 已能加载”提前触发，也不能把 Linux syscall/VFS/signal policy 搬进微内核。

## 7. 文档维护规则

- 本文档同时是目标架构的**单一权威来源与 ScriptOS 权威系统手册**。新架构决策必须先完成讨论、确认并更新本文档，再修改 PLAN、专题文档或实现。
- 每项正式决策不能只留 ADR 一句话；正文必须给出术语/实体、唯一权威、成功路径、状态转换、持久提交点、故障与恢复、可见性与安全边界、明确禁止路径，以及它取代的旧决策/过渡实现。尚未确认的推测只能进入“未决问题”，不得混写成目标事实。
- ADR 记录“决定了什么及为何”，正文记录“系统必须如何工作”；PLAN 只能引用已确认 ADR/正文拆解任务，不能借实现任务自行创造架构。
- 旧文档仅作为历史素材与设计动机参考，不修改其内容（除非后续明确立项重写）。
- 实现与本文档冲突时，未经新的明确架构决策，现状一律视为迁移债务；不得以“已经实现”为由反向覆盖手册。若新证据确实要求改架构，先回到讨论与 ADR，再更新正文、PLAN 和实现。
- 文档更新必须直接重构到自洽状态；Git 保存历史，不为保留旧文字而让权威正文长期并存互斥结论。历史 POC 行若保留，必须明确标注被哪个新 ADR 取代。
- 归档规则（2026-08-13 起）：除 README 外，架构、计划、契约、测试规范、性能基线等文档一律置于 `docs/`；根目录 `README.md` 仅保留项目简介与文档导航。
