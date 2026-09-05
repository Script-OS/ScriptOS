# Archive 意图/决策吸收账本（intent ledger）

> 建立：2026-09-06 文档分离（`docs/` 仅维护事实，开发过程迁入 `openspec/`）时，对 `docs/archive/` 全部历史笔记做的一次**逐文件、逐条**核实：每一条原始架构「意图」与「决策」在当前权威文档（`docs/architecture/`、`docs/decisions/`、`docs/interfaces/`、`docs/roadmap/`）中的去向。
>
> **本账本取代 [`README.md`](README.md) 早期「历史素材吸收表」的状态标注**：README 表写于 2026-08-13/08-21，本次核实发现其中若干状态过时、低估或高估（差异逐条见 §C）。README 原文一字未改；冲突处以本账本为准。
>
> 状态含义：**已吸收(位置)**＝权威文档已有对应正文/ADR；**部分吸收**＝有承接但不完整或权威发生转移；**已被取代**＝有后续 ADR/正文明确推翻（取代关系必须留痕）；**未吸收**＝权威文档零对应、也无取代说明——这些条目需要逐条裁决：立项，或明确否决并记录，不得静默遗忘。

---

## 1. 原始设计文档.md（2022-09）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 系统原生支持快照、回滚 | 已吸收 | `docs/architecture/workspace/lifecycle.md:13`（快照=AssemblyRevision+data+safe revisions，D37/D74） |
| 系统原生支持热更新 | 部分吸收（重新解释为用户态热更新：新装配版本+干净重激活，不迁移进程内存） | `docs/architecture/workspace/lifecycle.md:13` |
| 工作区划分、belong to 用户、跨工作区文件不可见、同用户工作区数据交换机制 | 已吸收 | D6（`docs/architecture/system-model/layer-model.md`）、D69/D117–D120、数据交换经 transfer/share CAP（`lifecycle.md:15`） |
| 一个工作区属于多个用户且多用户权限无区别（暂定） | 已被取代（membership 模型区分 owner/成员；clone 只设发起者为 owner） | `docs/architecture/workspace/lifecycle.md:16`、D117–D120 |
| NPM 式包机制、包属系统 base、一次下载全局共享后"激活" | 已吸收 | 不可变 PackageRevision 全局对象 + PackageInstance（`docs/architecture/storage/immutable-package-store.md`、D67/D68/D76、E12） |
| 包管理器是系统 API 的一部分 | 已吸收 | Package Store=SYSTEM 服务、assembler 持装配权威（`layer-model.md:17`、D36/D67） |
| 【安全\|隐私】防遍历 base 系统软件清单 | **未吸收** | 无对应正文 |
| 只读原始软件包运行、用户数据各自保存 | 已吸收 | sealed cache RO/RX 映射（`immutable-package-store.md:61`）+ data/safe/temp（E3） |
| 不按规范打包不能进 base，只能作为单工作区可执行文件 | 部分吸收 | PackageRevision 运行语义 contract/admission（D92 hard cut）；"非规范包限于单工作区"未明文 |
| 包执行仅见当前工作区环境（data/safe/temp） | 已吸收（E3） | `docs/architecture/workspace/app-deps-safe-data.md`、D74/D76 |
| 新工作区镜像创建（全/部分/仅软件/仅文件镜像） | 已吸收（E11：clone=assembly/data/safe 可选投影） | `lifecycle.md:15`、D73 |
| 工作区销毁并释放空间 | 已吸收 | destroy→tombstone→purge（`lifecycle.md:15`） |
| 父子工作区 | 部分吸收（被收窄：parent 只保留 lineage、无环境继承权、无通用 merge） | `lifecycle.md:15`；字面仅出现在熵域分离（`docs/architecture/kernel/time-and-entropy.md:149`） |
| 读写层原理实现备份点 | 未吸收/被取代（快照改用 revision 集合；CoW 只在 MM 页级 PrivateCow） | `docs/architecture/system-services/memory-service.md:1670` |
| 权限层级 GLOBAL/USER/WORKSPACE/PACKAGE（belong-to 链） | 部分吸收（转化为 typed 身份绑定 (ExecutionSubject, WorkspaceId, PackageInstanceId, ProcessId)+委托；无 GLOBAL 层字面概念） | `docs/architecture/system-model/capability-model.md:9` |
| SYSTEM 工作区只属 SYSTEM 用户且不可改 | 已吸收 | `capability-model.md:22`、D12/D68 |
| USER=标签、平级、不可见 | 已被取代（D41/D69：不能退化为单用户标签） | `docs/decisions/index.md` D41、`docs/architecture/system-services/identity-and-credentials.md` |
| WORKSPACE=标签、文件转移=权限转移 | 已吸收 | DataGrant/transfer CAP（`capability-model.md:13`） |
| WORKSPACE 切换 freeze 非 daemon + timeout | 已吸收（E4/D73"有界 freeze"即 timeout 语义） | `docs/architecture/workspace/lifecycle.md`、`docs/architecture/foundations/philosophy.md` E4 |
| 授权方式：临时/永久/时效性 | 已吸收 | `capability-model.md:11`（deadline/重启/撤销失效）、D70 |
| 内置自定义发行版/预装环境功能 | **未吸收** | 无对应正文 |
| 激进热插拔系统（CPU/mem）multics-like | 部分吸收（内存属性正交化支持 hot-unplug；CPU/设备 live 热插拔明确"启动期而非热插拔"） | `layer-model.md:54`、`memory-service.md:591/1951`、`docs/decisions/D121-dtb-resource-adaptation.md:107` |
| 完全模块化 kernel（no kernel）丢进包管理器 | 已被取代 | D7；`philosophy.md:25` 明列 |
| 包管理器设想：装配图拼装只读构件、不占额外硬盘、版本多样 | 已吸收 | assembler/AssemblyRevision/sealed cache/内容寻址去重（`layer-model.md:37`、D35/D67/D68） |
| 第三方应用级包管理器（pip 等）对接 | **未吸收** | 无对应正文 |
| 系统级优先（系统包 vs pip 同名命令） | 部分吸收（E12/D71：consumer binding+policy，不能同名全局覆盖；命令优先规则未落） | philosophy.md E12、`immutable-package-store.md` |
| 默认搜索排序、官方源优先 | **未吸收** | 无对应正文 |
| 安装第三方嵌套包必须指明第三方源 | **未吸收** | D71 的 consumer-local alias 与"第三方源"不是同一机制 |

## 2. SOS基本哲学.md（2023-05）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 不可变内核：系统分区不可变、可变区域用户持有 | 已吸收 | immutable Package Store + BootGeneration 不可变（`immutable-package-store.md`、D67、D123/D125） |
| 内核仅包含必要功能 | 已吸收 | D7 |
| 系统内核仅允许单用户模式或启动时更改/切换 | 已吸收（形式改变：kernel 更新需新 boot generation+干净重激活；boot-control A/B 由 HiveBase 保护） | `docs/architecture/kernel/faults-and-interrupts.md:297`、D123 |
| 资源即文件(?)（IO/mem 皆文件） | 未吸收/被否定（typed service/cap handle 取代文件化资源；/dev /proc 明确非权威） | `docs/architecture/foundations/system-invariants.md:13`、`docs/architecture/storage/namespace-layout.md:32` |
| 指令执行注册表（行为按类型注册、RPC 封装为指令而非新二进制） | 部分吸收——E2 仍标"设计方向"，但实质已落地（命令经 assembler action lookup 得 exact ActionHandle；审计覆盖"任何行为"） | `philosophy.md:13`（E2）；`docs/architecture/execution/shell-and-command-execution.md:37`、`layer-model.md:37`、D71 OperationId、`capability-model.md:25`。**建议回写 E2 状态** |
| 进程间互发信息需要隔离 | 已吸收 | 可信调用上下文/DelegatedCall（`docs/architecture/kernel/ipc.md` §2.16.7） |
| IPC as Service、下层资源以服务形式提供 | 已吸收 | D14 + 一切皆 typed provider（`system-invariants.md`） |
| workspace=特定版本服务集合+跨机资源调度共享+隔离机制 | 部分吸收（隔离 D6/D23、版本化服务 D71 已吸收；"服务集合"与"跨机资源调度和共享"无正文，跨机仅 lore 同步 D17/D24） | `layer-model.md` §2.6 |
| Linux 兼容层=一组 Service adapter/libos | 已吸收（"内核提供兼容层 syscall"被明确取代） | `docs/architecture/system-model/object-and-identity-model.md:22`、`philosophy.md:25` |
| 驱动分层：接口层上游/实现层厂商、种类注册或进主线 | 已吸收（D26；治理流程细节仍未决问题 2，`docs/architecture/index.md:90`） | D26、`system-invariants.md:16` |
| 不稳定接口机制承载实验性/废弃驱动 | 部分吸收（只有 InterfaceId 稳定/实验分级；"废弃驱动承载机制"无对应） | `system-invariants.md:16` |
| 三层概念架构（内核/驱动层、系统层、用户层） | 已吸收（HiveBase 进一步细分为 M/H 两层） | `layer-model.md` §2.1 |
| 内核回归 CPU Driver | 已吸收 | D7 决策理由原文 |
| GUI 属于哪个层次？ | 已收口 | D20（用户层应用，POC 不做） |

## 3. SOS基本元素.md（2024-01）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| bootloader 层 | 已吸收 | D27 启动链 |
| SBI/UEFI 类抽象层、"独立可对外提供资源的 BIOS 系统"（待定） | 部分吸收（HiveBase-M 承担 M 态 trap+SBI；"对外提供资源"演化为 HiveBase-H 资源账本/DeviceHandle，但"BIOS 即资源服务"的原始构想未明说） | D27、`layer-model.md:20-25` |
| HiveBase 计划用 wasm/llvm 虚拟机+IR 避免硬件架构问题 | **未吸收/被放弃**（全 Rust + RISC-V H 扩展直接虚拟化，无任何 IR 层痕迹；无 ADR 记录此放弃） | D2/D3；`layer-model.md` 全文无 IR/LLVM |
| 微内核（CPU&Mem Driver） | 已吸收 | D7/D13 |
| 系统层（进程管理）、用户层 | 已吸收 | `layer-model.md` §2.1 |

## 4. 系统设计草稿.md（2024-01）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 应用执行尽量避免不必要的系统调用 | 已吸收（极简陷入面仅 3 类逻辑入口） | `layer-model.md:57`、D110 |
| 详细定义权限等级分级 | 已吸收 | 四级特权（`layer-model.md:44`）+ typed Grant rights（`capability-model.md`） |
| 宏内核 vs 微内核、内核层次划分 | 已定论 | D7（极简微内核） |
| 系统进程仅是一类进程、崩溃不导致内核不可用 | 已吸收 | 服务=VU 进程、PM 监督与崩溃恢复（`docs/architecture/system-services/process-manager.md`）、generation unhealthy（D86） |
| 系统级进程解耦、消息传递层级结构 | 已吸收 | StartAfter DAG（`process-manager.md:89`） |
| 微内核过多 syscall 优化（参考 TCP/IP） | 已吸收（极简陷入面 + direct handoff 快路径） | `ipc.md:1135`、`layer-model.md:57` |
| Singularity 清单管理代码资源（清单描述依赖/功能） | 已吸收（术语演化为 PackageRevision canonical contract + AssemblyRevision + dependency requirements；Singularity 出处未引用） | D92/D71、`immutable-package-store.md` |
| 权限继承模型（Machine→Firmware→OS→用户→应用，逐级递减） | 部分吸收（两级/四级特权隔离 + 预算/权限沿链只能收窄；"三次继承"框架未正文化） | D5/D11、`ipc.md:1178` |
| 云原生？SystemKernel 处于 Hypervisor 层？Workspace 独立分配硬件资源 POC 不考虑 | 已吸收 | D5（HiveBase=HS/SoS=VS guest）、B2 静态配额 + MEM-1/5/6（`layer-model.md:45`） |
| 考察 H/S 权限级指令 | 已吸收 | D2、D28–D30 |
| Workspace 间隔离与执行时上下文切换 | 已吸收 | D6/D23、§2.22 sessions |
| workspace 应当是纯用户态、不具备敏感操作权限 | 部分吸收（概念被"隔离级别是属性"取代：vm workspace=VS guest 含内核、sandbox workspace=进程组纯用户态） | `layer-model.md:12`、D6 |
| 与 Linux 多用户模式的区别 | 已吸收 | D69/D117–D120 |
| Main Workspace？workspace merge？合并感染风险？ | 已收口（明确否定通用 merge；数据交换必须显式 CAP；感染风险由 quarantine/SyncPolicy 回应） | `lifecycle.md:15`、D79 |
| dead workspace 回收站机制 | **未吸收** | 无对应正文 |
| Workspace 调度在 Hypervisor 层建立利用硬件优化 | 已吸收 | HS 层 guest 调度 D56–D64（`layer-model.md:58`、`docs/architecture/kernel/process-thread-and-scheduling.md` §2.9） |
| User 本质是标签和身份、无实际结构分层 | 已被取代 | D41/D69（"不能退化为单用户标签"） |
| SYSTEM 仅特殊用户、只可开机进入、正常使用不可进入 | 已吸收并修正（D12/D68 修正为：受信任 SYSTEM 服务运行期由 immutable generation 维持） | `capability-model.md:22`、D12/D68 |
| 微内核驱动/模块以软件包形式存在、每工作区指定 kernel 版本包（Docker 式） | **未吸收**（workspace=VM 隐含 guest 固定于 boot generation，但 per-workspace kernel 包机制无正文） | 无对应正文 |
| SYSTEM 嵌套场景（测试反病毒沙箱）、SYSTEM 不能固定 UserID | **未吸收** | 无对应正文 |
| 独立栈浪费空间？更高效的栈管理？ | 已吸收（E9/D78：guard+demand growth、虚拟连续物理可移动、无固定物理栈区） | `layer-model.md:54`、D78 |
| 一体化 RPC 和 IPC | 已吸收 | cap_invoke typed operation 统一 IPC/RPC（`ipc.md`、D110） |
| 微内核随核心数提升效率、多端并联 | 已吸收 | D56–D64 多 hart |
| 三个基本元素 Capability+UserID+Time | 已吸收 | D70：Grant(subject, resource, rights, **deadline**, grantor, delegation) |
| 基本权限集、自定义权限集、权限集导入加载 | **未吸收** | 无对应正文 |
| CAP 是用户配置、进程自动获得用户 CAP、二进制仅 RWX 无 CAP、启动前临时赋予且为用户 CAP 子集 | 已被取代/部分（方向反转：argv/env 不产生权限；应用不能因"由当前用户启动"获得用户数据树；启动改为 assembler LaunchAuthority+StartPermit 一次性 Move；"子集收窄"保留在委托收窄/GrantRestriction） | `capability-model.md:13`、D103/D113、`ipc.md:1178` |
| 更改用户 CAP 需向 SYSTEM 请求、"计算机管理凭证"≠sudo | 部分吸收（typed authentication/admission 已有；"管理凭证=传统管理员权限"概念未正文化） | D117–D120、`identity-and-credentials.md` |
| 授权可指明时间（有效期 X 天、重启后失效） | 已吸收 | `capability-model.md:11`"临时授权可按 deadline、重启或显式撤销失效" |
| 启动进程默认附加当前用户 CAP；更新用户 CAP 不影响已启动应用 | 部分吸收/被取代（初始 grants 由 assembler 批准并快照 initial grant digest；"用户 CAP 环境变量"机制被有意废弃） | `capability-model.md:11`、D103 |
| 内核调度是否给 SYSTEM 自由调度权限 | 已收口（D102：SYSTEM 无调度特权，只有有界 recovery reserve） | `docs/architecture/index.md:94` |

## 5. 系统组成讨论.md（2024-09）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 计算节点 mem-storage-io 模型 | **未吸收** | 无对应正文 |
| FS base ZFS | 未吸收/被取代（lore + persistent raw store 取代，且无"取代 ZFS"的明示） | D8/D35、`docs/architecture/storage/hivebase-layout.md` |
| workspace list 跟随 sys-workspace | **未吸收** | 无对应正文 |
| sys-workspace 滚动强制所有 workspace 回滚 | **未吸收**（被 boot generation+干净重激活模型静默取代） | 无对应正文 |
| workspace-archive 用于移动介质 | **未吸收** | 无对应正文 |
| CPU/GPU 统一编址 | **未吸收**（仅"统一虚拟内存升级"作为后置触发条件存在） | `docs/roadmap/deferred/index.md:25` |
| 进程与地址空间绑定 | 已吸收（E5） | `docs/architecture/system-model/object-and-identity-model.md:9` |
| 线程要加指令集 tag | 已吸收（IsaTag/ExecutionClass，正文明确引用"原始设计提出"） | `process-thread-and-scheduling.md:76` |
| mem 分配管理：只有分页 | 已吸收 | VS satp Sv39 + 禁止影子页表（`docs/architecture/kernel/address-space-and-memory.md:35-39`） |
| workspace 同步：远程 shadow 模式 / 异步 git 式 | 已吸收 | D9（shadow 是模式、lore 是引擎） |
| 系统权限管理：设备/驱动 | 已吸收 | D72/D87、`capability-model.md:23` |
| 设备抽象层（HAL）、设备共享/独占协议 | 部分吸收（共享 driver/独占/无 IOMMU 规则已有；"HAL"术语与统一抽象层未正文化） | `capability-model.md:23`、`system-invariants.md:16` |
| 通用资源管理机制 | 部分吸收（device-and-resource 统一资源接口 + E1 资源治理设计方向） | `docs/architecture/system-services/device-and-resource.md`、philosophy.md E1 |
| 集成包管理系统 | 已吸收 | D67/D68 |
| drivers | 已吸收 | D26/D72 |
| system api | 已吸收 | typed provider/service（`system-invariants.md`） |
| shell（管理和实现机制） | 已吸收 | D49、`docs/architecture/execution/shell-and-command-execution.md` |
| 通用通讯模型 | 已吸收 | D16 网络渠道统一抽象（`layer-model.md:62`） |
| 进程同步机制 | 已吸收 | D100 统一 wait core/AtomicWait（`process-thread-and-scheduling.md:64`） |

## 6. 架构概念模型.md（2025-08）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 异构计算支持 | 部分吸收（设计后置：异构算子队列=用户态调度服务） | `layer-model.md:58`、D15、`docs/roadmap/deferred/index.md:9` |
| 基于包管理和少量用户数据同步的跨 PC 工作区同步 | 已吸收 | D8/D9/D17 |
| 分布式计算能力 | 已吸收（方向，推进顺序明确） | `layer-model.md` §2.6 |
| 分布式内存共享 | 部分吸收（仅以 UB 网络"网络内存≈Cache"设计方向后置形式存在，无具体设计） | `layer-model.md:66` |
| 微内核 | 已吸收 | D7 |
| 运行时内核更新 | **已被取代**（kernel 更新需新 boot generation+干净重激活；D125 明确"不是可热更新文件"）——README 与吸收表均未记录此取代关系 | `faults-and-interrupts.md:297`、`docs/decisions/D125-machine-generation-manifest.md:14` |
| CPU/GPU/DPU 看作外设、以驱动屏蔽硬件差异 | 部分吸收（DeviceHandle/驱动统一 D72；GPU/DPU 队列后置；"专业人士设计 API"无对应） | D72、`layer-model.md:58` |
| OS 最低需求=基本能力交集 API、可运行于最低配设备、特有能力作额外接口 | **未吸收** | 无对应正文 |
| 分布式平行权限层（投票）+ 单点权限隔离双重安全机制 | 已吸收（明确标为设计方向） | `capability-model.md:26`、`docs/architecture/security/threat-model.md:18` |
| 微内核+强隔离、禁止用户进内核 | 已吸收 | D7/D11、`capability-model.md:26` |
| 自顶向下、硬件标准层次、硬件实现在内核仓外、内核=硬件资源调度器 | 已吸收 | D7/D26、HiveBase 持 HPA/设备所有权（`layer-model.md:20-22`） |
| 内核提供 Linux 兼容层（含 syscall） | 已被取代 | libOS/Service adapter 非核心（`object-and-identity-model.md:22`、`philosophy.md:25`） |

## 7. 进程模型.md（2024-07）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 进程包装→进程粒度权限申请、行为监控、流量监控 | 部分吸收（D22：POC 裁剪为 CAP 继承与检查；目标审计扩展到一切系统可观察安全相关行为；"流量监控"无独立对应条目） | `docs/decisions/index.md` D22、`capability-model.md:25`、`docs/architecture/index.md:114` |
| 所有进程的行为都作为记录 | 已吸收 | 审计范围 hash-chain append-only（`capability-model.md:25`、D70） |
| 进程调度：IPC 轮转、未收到信号/未工作的进程挂起休眠、常驻调度器统一响应拉起 | 已吸收（idle 常驻+时间片轮转；统一 wait core/deadline/取消/唤醒收束各子系统 Blocked 标志） | `layer-model.md:58`、`process-thread-and-scheduling.md:64`（xous 参考链接未保留，属合理省略） |

## 8. HongMeng kernel.md（对照笔记）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| IPC 池大小需按场景适配（过小阻塞、过大浪费） | 已吸收 | 弹性池+InvocationPolicy 有界队列/水位（`ipc.md:1154-1163`、D14/D86） |
| 水管模型 vs 持续连接/预绑定服务 | 已吸收（弹性池+warm cache"只是性能状态，不是连接权威"——直接回答了原文疑问） | `ipc.md:1156` |
| 低于阈值预扩容，避免资源耗尽时同步申请 | 已吸收 | 低水位触发后台扩容（`ipc.md:1158`、D86） |
| IPC 调用链开销远高于预期 | 已吸收 | 调用链深度纳入性能统计（`ipc.md:29`）；fastpath 有界审计（`ipc.md:1611`） |
| IPC OOM 时重复资源回收直到成功执行 | 已被取代（E6/D86：有界回收+预算耗尽返回 ResourceExhausted） | `ipc.md` §2.16.8、`layer-model.md:56`、philosophy.md E6 |
| IPC 消耗归因初始调用者 | 已吸收 | OriginExecutionContext/ResourceChargeOwner（`ipc.md:1178`、D86） |
| HM 部分服务驻内核但以资源域强制隔离（ARM watchpoint/intel PKS） | **未吸收**（SoS 选择全 VU 化+特权级隔离，未引入资源域/PKS 机制；对照笔记性质，建议标注"非目标"） | 无对应正文 |
| 不同 IC 权限级隔离通过部署时配置、不与系统强耦合 | **未吸收**（当前隔离由 BootGeneration/machine profile 固定，与该方向相反） | 无对应正文 |
| 强鉴权易带来性能问题、调用链依赖放大 | 部分吸收（direct handoff 快路径+预授权快路径 §2.16.13 已作回应；`docs/architecture/security/ipc-authenticity.md` 无显式性能权衡条目） | `ipc.md:1135/1611` |

## 9. workspace design.md（2025-07）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| HiveBase-H 提供 workspace 管理功能（含切换） | 部分吸收（HiveBase-H 持 workspace/resource ledger 与 WorkspaceCreatedFact 提交点；但 session 切换权威在 SoS §2.22，不在 HiveBase-H） | `layer-model.md:21`、`lifecycle.md:16`、`docs/architecture/workspace/sessions-and-switching.md` |
| workspace 用独立栈？还是仅不可见其他 workspace 的内存页？ | 已吸收（统一抽象：vm workspace=独立 VS 地址空间、sandbox=进程组；栈 Preserve+Movable+guard） | `layer-model.md:12/54`、E5/E9/D78 |
| workspace 创建时提供内存使用限制（独立/限制大小） | 已吸收 | B2 静态配额（D28）+ MEM-1/5/6 grow/shrink/quota（`layer-model.md:45`）；shrink 语义（`memory-service.md:140`） |
| "workspace 自身提供"（未写完） | 无内容可核对 | — |

## 10. 内存管理设计草稿.md（2025-02）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 可丢弃内存（可从硬盘再加载）优先放可热拔设备；不可丢弃放可靠内存 | 已吸收（README"其余后置"低估了这条——正文逐字吸收） | Reclaim=DropAndReload/Preserve + HiveBase 按机械属性选介质：DropAndReload+Movable 优先可热拔层、Preserve 只放可靠内存（`memory-service.md:591`、`layer-model.md:54`、D78） |
| 三级页表：H 扩展 U(VS)→global VS→HS；非 H 扩展 U→S→S | 部分吸收（H 扩展方案落地为硬件两级翻译 VS satp Sv39 + HS hgatp Sv39x4 G-stage；"非 H 扩展回退"未吸收——平台恒有 H 扩展，属合理放弃但无说明） | `address-space-and-memory.md:35-39`、D2 |
| 用户态/内核态内存管理分离、用户态不向内核申请内存 | 已吸收（D13 三层职责：内核只执行映射与 fault 派发、不含分配策略） | `layer-model.md:50-53`、D93–D98 |
| 优先保证内核内存/内核空间最小化/内核不足强制回收用户态（换出） | 部分吸收/被取代（内核不常驻内存策略+reserve 层已吸收；"内核不足抢用户态内存"被否定：无未承诺额度返回 ResourceExhausted，不回收已承诺进程） | `layer-model.md:29`、`memory-service.md:157` |
| bitmap 上下两层表（空间表+扩展表记权限） | 部分吸收/被取代（allocation bitmap 仅存留于 Native block allocator 元数据 D122；权限不走位图，走 typed handle/PTE） | `memory-service.md:1485/1527`、D122 |
| 程序包装记录自己的区块表、内部看连续虚拟内存 | 已吸收（E5） | `object-and-identity-model.md:9` |
| 权限/回收/Cache/申请机制（空占位标题） | 已吸收（由 memory-service §2.19 commitment/回收/page cache/申请整体承载） | `memory-service.md`、D93–D98 |
| APP 内部内存共享（内核态-用户态、用户态-用户态经包装映射） | 部分吸收（MemoryObject/DataGrant 机制在；共享可写 file mapping 明确另立 ADR，第一阶段只读映射+PrivateCow） | `memory-service.md:1670/1880` |
| 权限在内存管理做还是进程管理做 | 已吸收（typed MemoryObject 权限随对象、访问点检查） | D94–D98 |
| 强制隔离/检查进程访问的内存地址落在可用范围内 | 已吸收 | 每 AddressSpace 唯一 LayoutWindow、kernel 拒绝所有越界 projection（`docs/architecture/index.md:97`、D98） |

## 11. 内存分页设计草稿.md（2023-03）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 虚拟内存页→物理地址映射关系、布局与管理 | 已吸收 | `docs/architecture/kernel/address-space-and-memory.md` §2.10（VS satp Sv39 GVA→GPA 归 sos-kernel、HS hgatp Sv39x4 GPA→HPA 归 HiveBase、4KiB/2MiB 分层粒度、帧池唯一来自 DTB）；`memory-service.md` §2.19；D93–D98/D121/D127 |
| 隔离粒度二选一：workspace/进程粒度页表隔离 vs 平坦内存+SIP | 已被取代但**未选择项无留痕**（实际走页表隔离：D5/D11 + E5 + D29 + D115 每 AddressSpace 随机布局；"SIP 隔离"备选从未被显式否决记录） | "SIP" 仅命中 RISC-V `sip` 寄存器（`process-thread-and-scheduling.md:485`），"平坦内存"零命中 |
| 统一内存（统一外设内存、动态调度各种内存） | 部分吸收（后置） | `docs/roadmap/deferred/index.md:25`「统一虚拟内存升级」只收"异构内存统一虚拟地址"半句；"统一各种**外设**内存"的设备内存统一编址含义无条目 |

## 12. 堆栈设计草稿.md（2022-10）

> README 标注"设计方向，后置"——**低估**，实际已收束为正式决策。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 栈是统一资源，由系统统一调度管理（预留+动态分配，非程序自控） | 已吸收 | E9（`philosophy.md:20`）；D78「stack 使用 guard+demand growth、无固定物理栈区」；`layer-model.md:54`；D115「栈由系统 reservation+guard+demand growth 管理，StartCommit 校验 PC/SP」 |
| 栈表管理专门划分的栈区域、不够时申请扩大 | 已吸收（形式重构） | demand growth 取代集中式「栈表扩区域」；`ipc.md:1159`（invocation stack 服从 D78）；`docs/interfaces/kernel-abi/native-abi-v5.1.md:112`。「栈表」作为显式数据结构名已不存在（由 MM MappingRecord/系统 reservation 承接） |
| 栈虚拟地址连续→物理不一定连续 | 已吸收 | E9 原文「虚拟连续而物理可移动」；D78 `Preserve+Movable` |
| 不用弹簧模型（隐含取舍） | 已吸收（隐式） | guard page + demand growth 即替代方案 |

## 13. IR可行性及内存分配草稿.md（2023-06）

> README 指向"未决问题 8"——**指针失效**（现未决问题 8 是 IPC 定量默认值）。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 多 ISA（x86/arm/riscv/SASS/SPARC）+ 中间层 IR（LLVM IR/PTX/SPIR/MLIR）作为跨硬件执行层 | 未吸收（实质被双轨执行取代，但**无显式取代记录**） | 权威执行路线 = Native ELF + WASM 双轨（D19→D91→D92，`docs/decisions/D066-ipc-and-original-design.md:36`、`docs/architecture/execution/native-elf.md`、`docs/architecture/execution/wasm.md`）；跨 ISA 可移植性由 WASM 承担；GPU ISA（SASS/PTX/SPIR）在权威文档零命中 |
| SSA、named-variable(alloca) vs temp-variable(%n) IR 形式细节 | 未吸收（仅间接） | `docs/architecture/execution/wasm.md:30` 仅对 runtime 内部 SSA/checkpoint IR 提出约束，不吸收 IR 选型 |
| 调用帧与 checkpoint 语义：block 边界必有 checkpoint、caller 保存现场、checkpoint 处登记 temp 顺序、block 边界清空 reg、block 参数进 IR、block 间 temp 隔离、checkpoint 调用前/后影响影子空间、不兼容已知调用约定 | 已吸收 | E10（`philosophy.md:21`）；`wasm.md:30-36` 逐条复述并收束为可测试约束（比 E10 完整，README/E10 均未指向它） |
| 「要不要做 IR 执行层」的立项决策 | 部分吸收（悬置） | 既未立项也未否决：wasm.md 把 IR 降为 runtime 内部实现（「不进入 WIT、Startup ABI 或 Native ABI」）；deferred 与未决问题均无对应条目；**E10 归属「Task I 输入」是悬空引用——全 docs 中不存在 Task I** |

## 14. 驱动架构思考.md（2024-07）

> README 指向"未决问题 7"——**指针失效**（现未决问题 7 是 UART RX 已收口）；实际对应现未决问题 2（D26）。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 某些硬件资源完全提供给对应的用户态驱动 | 已吸收（边界被收窄收口：驱动=用户态 VU 进程，持 DeviceHandle/MMIO/DMA；D72/D87 收束为受控授权，"不把已经获准直接映射 MMIO 的恶意 driver 变成沙箱"） | `layer-model.md:16`；`device-and-resource.md`；D26/D72/D87 |
| OS 只提供资源协助管理、协调、枚举硬件能力 | 已吸收 | `device-and-resource.md` §2 权威分层（HiveBase 持 PhysicalDeviceId/Lease/隔离，微内核禁止「枚举策略」；§2.1 DTB resource inventory 即设备能力枚举）；未决问题 2 保留治理细节 |

## 15. 内核设计文档/IPC设计文档.md

> README"已吸收（独立 IPC 服务+弹性池）"——大方向准确，但为部分吸收 + 多处被取代且取代关系无记录。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| IPC 理想化基于共享内存实现 | 已被取代（部分保留为数据面）：目标 IPC = typed invocation（D82 Invoke/Send/Stream、inline+typed attachment）；共享内存零拷贝只经 typed SharedRegionHandle/BufferHandle（D87）；裸共享内存不再是 IPC 主路径 | `docs/decisions/D066-ipc-and-original-design.md:26-31`、`ipc.md` §2.16；内核保留「共享映射机制」权威（`kernel/ipc.md:37`） |
| 服务向管理进程注册接口、使用方查询、管理进程查权限、记录锁/使用人/权限 | 已吸收（形式重构） | `ipc.md:36`（IPC 管理服务：建立/撤销 endpoint、受控解析、接口 revision 协商、维护可重建注册事实）；provider 选择权威归 assembler（D83） |
| 可见性管控 | 已吸收 | `ipc.md:36` |
| 共享内存读写锁、句柄+互斥锁、多进程共享组 API | 已被取代（generational EndpointHandle + Borrow/Move/Delegate/DelegateExact；同步原语由 D101 统一 wait core/AtomicWait 承担，初期明确不提供 kernel mutex/condvar/semaphore） | `ipc.md:64-73`、`D066-...md:44` |
| IPC 管理与内存管理是否合一；独立 IPC 内存池+不够再扩容；虚拟内存访问管控 | 已吸收（已有答案） | D14「IPC 独立服务 + 弹性池」；D86 有 quota 弹性普通池+低水位预扩容+内核专有 reclaim reserve+有界回收+ResourceExhausted+归因 OriginExecutionContext；E6 明确「归因与独立回收资源由 D86 保留，无限重复回收被取代」；内存管理独立为 SYSTEM MM（D13/D94） |
| 弹性 IPC 管理：集群管理进程 fork 处理进程、同进程协同响应、响应限制与能力声明（kernel mod 或 capabilities） | 未吸收/已被取代（无记录） | `ipc.md` grep「集群/fork」零命中；「弹性」被重新诠释为弹性**执行资源池**（D86）而非弹性**管理进程集群**；「kernel mod」方向被 D88 显式拒绝（`D066-...md:32`）——README/E6 均未提及此半句 |

## 16. 分离内核参考.md（2025-08）

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| okernel（linux-okernel / linuxkit okernel）分离内核参考链接 | **未吸收**（全 docs（archive 外）grep `okernel / separation kernel / 分离内核` 零命中；README 仅标「参考」，不构成吸收记录） | 概念远亲存在（HiveBase 边界 D5/D11、极简微内核 TCB D7、D88 拒绝服务入内核），但没有任何权威文档承认或引用该材料 |

## 17. 分布式调度思考.md（2025-07）

> README"已吸收（异构队列后置）"——主判断成立，但仅方向句被吸收，机制细节多数未吸收。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| hart 间负载均衡 + Kernel 提供粗粒度算子调度、OS 细粒度调度 | 已吸收（后置/机制已立项） | D15；`layer-model.md:58`；多 hart 机制 D56–D64 + `process-thread-and-scheduling.md` §2.9（S2 central → S3 分层 DSQ + 空闲 hart 工作窃取）；`docs/roadmap/deferred/index.md:9-10` |
| 「谁关心某个问题，谁去对应队列取任务」；CPU 满载 GPU 空载互救；任务拆分给 GPU 的归一化评估与调度权重 | 部分吸收（「按队列取任务」的形态由本地队列+工作窃取吸收；「任务拆分算法→归一化评估→调度权重」「CPU/GPU 互救规则」只有「负载评估」四字方向语，无机制规格） | §2.9 S3 |
| 一级队列：评估队列属性（是否分布式远端队列、拆分/回收代价） | 未吸收 | 权威文档零对应（仅「分布式调度后续加入」一句方向话） |
| 稳定调度接口承诺（定型后接口不可删减？） | 部分吸收（间接） | D129 版本化规则 + deferred「新增 versioned `SchedulerPolicy` typed interface」间接覆盖；无独立条目 |
| 本地队列式调度是基础，后续加入分布式 | 已吸收 | `layer-model.md:58` 原句直接吸收；D15 |
| Flux 参考（github bugthesystem/Flux） | 未吸收 | 权威文档零引用（与 okernel 同样无落点记录） |

## 18. 分布式文件系统和有限储存一致性.md（2023-06）

> README"设计方向保留"——准确，实际吸收度比 README 印象更高。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 整个计算机架构转向网络架构（正视网络不可靠性） | 部分吸收（「转向网络架构」的强主张未成为目标；UB 网络仅列后置方向句） | `layer-model.md` §2.6、`layer-model.md:66` |
| 储存结构按实时探测延迟划分层次 | 已吸收（设计方向） | `layer-model.md:67`（逐条对应原笔记） |
| 优先存取当前节点 + 数据冗余 + 节点掉线数据可用 | 已吸收（设计方向） | 同上 |
| 链路不可靠（基于 UB？）、可裁剪协议、链路层上构建共享协议 | 部分吸收（「网络渠道统一抽象」+ 自研组网实验线 wireguard+PBFT（E8/D17）承接工程面；「可裁剪协议/基于 UB 的分层链路共享协议」无独立条目） | `layer-model.md:62/65` |
| 定义数据落盘逻辑 | 已吸收 | `docs/architecture/storage/atomicity-and-recovery.md`、`persistent-raw-store.md`（durable receipt、crash-atomic）；`terminal-and-io.md:20`（`DurabilityClass`） |
| 数据分叉问题 | 已吸收 | `layer-model.md:67`「数据分叉由修订链解决」+ D8/D9 |
| OS 决定哪些同步哪些不同步 | 已吸收 | E7 + D79（temp 永不同步、safe opt-in+E2E、data 按 SyncPolicy、package 仅 Package Store）；`hivebase-layout.md:23-24` |
| 方案取舍：魔改 FS+定制协议 vs 采用版本控制 | 已吸收（决策=版本控制） | D8 + D35（自研 lore 语义子集 blake3+FastCDC） |

## 19. 文件版本控制底层设计.md（2024-06）

> README"已由 lore 方案取代组网部分，标记 API 未决（未决问题 6）"——结论正确，**编号过时**（现为未决问题 5，D25）。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| 分布式系统间版本控制 | 已吸收 | D8/D9 lore；`hivebase-layout.md` §2.3 全篇 |
| 类 Tailscale 的自适应 VPN 多节点组网工具 | 已被取代 | D17「lore server 先行，自研组网独立实验线」+ `layer-model.md:65` + deferred「自研组网并入」；未引入 Tailscale 类第三方 |
| 系统级 API 标记哪些文件由系统同步 | 已吸收（设计方向，API 未定） | D25 + 现未决问题 5「同步文件标记 API 语义……具体 API 形态待 lore 集成阶段产出」（`docs/architecture/index.md:93`） |
| 恶意软件通过同步机制蔓延 | 已吸收 | E7 + D79 理由栏原文「防止同步机制成为恶意软件传播与供应链绕过路径」；`hivebase-layout.md:24`「修订链只提供可回溯性，不能阻止恶意传播」 |

## 20. UB相关概念模型设计.md（2023-05）

> README"设计方向，后置"——主条目准确，子项多数未吸收。

| 意图/决策 | 状态 | 证据 |
|---|---|---|
| UB 网络承担资源整合/调度/互联；整个网络视为一台大计算机、网络内存≈Cache（L1-Cache-内存-磁盘层级重映射） | 已吸收（设计方向，后置） | `layer-model.md:66`；`docs/roadmap/milestones/m1.md:33` 明确后置含「UB 网络」 |
| GPU 租聘（跨机架多卡、免冗余 CPU 采购） | 未吸收 | GPU 仅出现在「异构算子队列后置」与「统一虚拟内存升级（GPU/DPU）」两处方向句，「GPU 租赁/池化」无条目 |
| Bare Metal 不装系统、经 UB 硬件+BIOS 聚合调度硬件资源 | 未吸收 | 无对应；HiveBase 定位是 M/HS 虚拟化底座（D5/D27），非裸金属网络资源聚合 |
| 异地内存调度延迟可能不可接受（机房内可接受） | 未吸收（无独立条目） | 「异地内存/远程内存」零命中 |
| 所有设备平等、一切靠驱动（OS Kernel 就是 CPU 驱动） | 部分吸收 | D7 理由栏「保持'内核回归 CPU 驱动'哲学」直接呼应；设备统一为 DeviceHandle/typed grant 而非 /dev 文件（`system-invariants.md:10`）；但「设备平等」的强主张未明文采纳——驱动仍分层（boot-critical/SYSTEM driver 属 data-plane TCB vs 普通 driver） |

---

## A. 完全未吸收清单（权威文档零对应，也无取代说明）——需逐条裁决：立项 / 明确否决并记录

1. **内置自定义发行版/预装环境功能**（原始设计文档）。
2. **防遍历 base 系统软件清单的隐私约束**（原始设计文档）。
3. **包源治理三条**（原始设计文档）：官方源优先的默认搜索排序；安装第三方嵌套包必须指明第三方源；与第三方包管理器（pip）的对接与同名命令优先规则。
4. **dead workspace 回收站机制**（系统设计草稿）。
5. **基本权限集/自定义权限集/权限集导入加载**（系统设计草稿）。
6. **SYSTEM 嵌套场景（反病毒沙箱测试）、SYSTEM UserID 不能完全固定**（系统设计草稿）。
7. **每工作区指定 kernel 版本包（kernel as package，Docker 式）**（系统设计草稿）。
8. **计算节点 mem-storage-io 模型**（系统组成讨论）。
9. **系统组成讨论 FS 组三条**：workspace list 跟随 sys-workspace；sys-workspace 滚动强制所有 workspace 回滚；workspace-archive 移动介质（被 boot generation 模型静默取代，未记录）。
10. **CPU/GPU 统一编址**（系统组成讨论）。
11. **OS 最低需求=基本能力交集 API**（架构概念模型）。
12. **HM 资源域强制隔离（watchpoint/PKS）与"权限级隔离靠部署时配置"**（HongMeng kernel.md，对照笔记；建议标注"非目标"）。
13. **"计算机管理凭证"（向 SYSTEM 请求权限的凭证，≠sudo/root 接管）概念**（系统设计草稿）。
14. **分离内核参考.md 整文件**（okernel/分离内核材料零引用、零落点）。
15. **IR 草稿的多 ISA/多 IR 中间层愿景**（LLVM IR/PTX/SPIR/MLIR、SASS/SPARC 跨硬件执行层）：被 D91/D92 双轨执行实质取代，但「不做通用 IR 层」无显式 ADR/取代记录；GPU ISA 相关内容零命中。
16. **分布式调度思考的一级队列远端评估**（是否分布式远端队列、任务拆分/回收代价评估）。
17. **分布式调度的调度权重归一化评估与 CPU→GPU 任务拆分/互救规则**。
18. **UB 草稿的 GPU 租聘/多卡租赁模式**。
19. **UB 草稿的 Bare Metal 无 OS 资源聚合**。
20. **UB 草稿的异地内存调度延迟评估**。
21. **IPC 设计文档的「弹性 IPC 管理」半句**（集群管理进程 fork 处理进程、进程间协同响应）：被单 IPC 管理服务+弹性执行资源池取代，但取代关系在 E 表与 README 中均无记录。

## B. 部分吸收/状态需回写清单

1. **E2 指令执行注册表**仍标"设计方向；Task D/F 输入"，但 assembler action alias/typed OperationId/审计已实质覆盖其内核——`philosophy.md:13` 状态过时，建议回写。
2. **热更新**被重新解释为"用户态热更新、不迁移进程内存"，与原意（系统原生热更新）有偏差，未标注这是收窄（`lifecycle.md:13`）。
3. **IPC as Service 的"workspace=服务集合+跨机资源调度和共享"**：跨机资源调度/共享部分无正文（跨机仅 lore 同步）。
4. **驱动"不稳定接口机制"**：只有 InterfaceId 稳定/实验分级，"承载实验性和废弃驱动"的机制缺失。
5. **CAP 自动附加用户 CAP 的原始设想被有意反转**（显式授权、argv/env 不产生权限、不能因被用户启动而获得用户数据）——这是取代而非保留，README"权限部分已吸收"的表述未区分。
6. **进程模型"流量监控"**无独立对应条目；README 对该文件的状态备注"未决问题 3"已过时（进程包装实际已由 D22 默认决策收口）。
7. **运行时内核更新已被取代**（新 boot generation+干净重激活，`faults-and-interrupts.md:297`）——README 与 §2.8 吸收表均未记录这一取代关系。
8. **多处静默取代无说明行**：ZFS→lore；读写层备份→revision 快照；父子工作区→lineage-only；多用户共享工作区→owner/成员模型；User=标签→D69 取代；资源即文件→typed handle；HiveBase IR/wasm/llvm 虚拟机路线→全 Rust+H 扩展。§2.8 末尾只记录了 3 项被取代想法，上述均不在其中。
9. **HM 强鉴权性能权衡**未在 `ipc-authenticity.md` 显式记录为设计输入（仅以 fastpath/direct handoff 形式间接回应）。
10. **内存 bitmap"空间表+权限扩展表"**：空间表部分被 D122 bitmap 吸收、权限部分被 typed handle 取代——两种去向均无吸收表条目。
11. **非 H 扩展页表回退方案**：合理放弃（平台恒有 H 扩展）但无说明。
12. **workspace design.md"HiveBase-H 提供 workspace 切换"**：切换权威已移至 SoS §2.22，README"已并入统一抽象"掩盖了这一权威转移。
13. **SIP 备选方案（内存分页草稿）**：决策走页表隔离已收口，但「SIP vs 页表」这一开放问题本身及其否决理由在权威文档零留痕（已隐性收口、未记账）。
14. **分布式调度「谁关心谁取任务/按属性分队列」**：仅吸收为本地队列 + S3 工作窃取形态。
15. **分布式调度「稳定接口不可删减」**：仅由 D129 版本化 + deferred SchedulerPolicy 间接覆盖。
16. **分布式 FS 草稿「架构转向网络架构」强主张**：仅保留为 UB 网络后置方向句。
17. **「可裁剪协议/链路层共享协议（基于 UB）」**：由网络渠道抽象 + 组网实验线间接承接，无可裁剪协议条目。
18. **内存分页草稿「统一各种外设内存」**：deferred 只收「统一虚拟内存（异构内存 GPU/DPU）」，外设内存统一编址无条目。
19. **UB「所有设备平等靠驱动」**：仅 D7 哲学呼应；驱动实际分层（SYSTEM driver 属 data-plane TCB）。
20. **IPC「基于共享内存」主路径**：被 typed invocation + typed attachment 取代，共享内存仅存于 D87 typed SharedRegionHandle 零拷贝数据面；共享内存路线的取代无记录。
21. **IPC「读写锁/句柄+互斥锁/共享组 API」**：被 EndpointHandle Borrow/Move/Delegate + D101 wait core 取代（无显式取代说明）。

## C. `archive/README.md` 吸收表本身的错误/失效指针（本次核实点名）

1. `进程模型.md` 状态备注引用"未决问题 3"——已过时。
2. `内存管理设计草稿.md`："三层职责已吸收，其余后置"——**低估**：可丢弃内存分类、用户态 MM 分离、越界防护、区块表、热拔介质放置均已逐字吸收。
3. `系统组成讨论.md`："大部分已吸收"——**高估**：ZFS、滚动回滚、workspace-archive、CPU/GPU 统一编址、计算节点模型均无着落。
4. `原始设计文档.md`："细节（包优先级、授权方式）未全保留"——**半对半错**：授权方式（临时/时效/重启失效）其实已完整保留（D70）；真正未保留的是包源治理、发行版、热插拔、父子工作区、读写层等。
5. `HongMeng kernel.md`："已吸收（弹性 IPC 池）"——基本属实，但"OOM 重复回收被 D86 取代"和"资源域对照未采纳"未提。
6. `架构概念模型.md`："愿景方向保留"——属实，但漏掉"运行时内核更新"已被取代这一硬结论。
7. `SOS基本哲学.md`："哲学已被吸收"——基本属实，但"资源即文件"实际被否定、"指令执行注册表"仅设计方向状态未回写。
8. `IR可行性及内存分配草稿.md` →"未决问题 8"失效（现未决问题 8 是 IPC 定量默认值）；实际吸收形态是 E10 + `execution/wasm.md:30-36`。
9. `驱动架构思考.md` →"未决问题 7"失效（现未决问题 7 是 UART RX 已收口）；实际对应现未决问题 2 / D26。
10. `文件版本控制底层设计.md` →"未决问题 6"失效（现为未决问题 5，D25）。
11. `堆栈设计草稿.md` 状态标注过时：README 写"设计方向，后置"，实际已由 D78/E9 收束为正式决策。
12. `philosophy.md` E10 归属「Task I 输入」是悬空引用：全 docs 中不存在 Task I（philosophy.md:21 是唯一出现处）。

## D. 后续补核（2026-09-06 组C：访问控制模型 / cordis-分析笔记 / 退役专题 / hivebase层设计文档 / ARCHITECTURE.md 快照 / excalidraw 图）

> 待补：组 C 逐文件核实结果（访问控制模型.md、cordis-分析笔记.md、fs-arch-2026-08-19.md、shell-app-2026-08-17.md、handoff-2026-08-17.md、hivebase层设计文档/×2、ARCHITECTURE.md 快照归宿映射、excalidraw 图文字标签）。
