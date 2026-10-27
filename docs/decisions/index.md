# 已确认决策记录（ADR 索引与摘要，原 §4）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## 4. 已确认决策记录（ADR 摘要）

本节按时间保留 ADR 编号和实现证据。**后编号 ADR 可以取代前编号 ADR；被取代的旧行只用于解释历史实现，不再约束目标架构。** 本轮主要取代链为：D12→D68/D77，D19 的执行优先级→D91→D92，D22→D70，D26/D50 的设备数据面→D72/D87，D31/D33/D34 的 PID/平面名/无限回收 POC→D82–D89/D94/D96/D101/D110，D36/D43/D48/D49 的编排归属→D66，D37→D74，D38/D39/D42→D71，D41/D45→D69/D70，D44/D46 的固定 cache→D67/D94，D43 的退出协议→D90，D46 的手写 WASM 子集定位→D91/D92，D65 的“VS 默认 2MiB、4KiB 后置”→D93，D78 的单一 Owner/未定义 commitment→D94/D95，D89 的抽象分页快路径→D96/D97，shell exit/PM 固定 shutdown cascade/guest SRST→D99，单 ProcessContext 调度/Blocked 标志/裸 rdtime→D100–D102，raw getchar/直接 UART/固定 shell PID→D105–D107/D110，W-block capture/status 与 `/tmp/.pipe`→D103/D104，当前 0–12/裸 PID-GPA/workspace passthrough/append-only 编号纪律→D110，D58/D63/D111 的单 guest 单 vCPU/单 hart M1→D121，`mem` caller-arena/single-hart/global-list 的长期边界→D122，磁盘自报 selector/普通 block 可见 boot range/非原子 boot-control 更新→D123，VirtIO legacy boot transport/双版本 fallback→D124，磁盘/DTB/环境临时拼装 machine policy 与默认双 workspace→D125。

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
| D18 | POC 6 项验证主线 | 见 `docs/roadmap/milestones/m1.md` |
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
| D29 | SoS 内核运行形态：`sos-kernel` 作为 hivebase 的 **VS 级 guest** 运行（G 阶段恒等映射），其用户进程为 VU 模式；内核自建 VS 级 Sv39 页表（内核页 U=0、进程页 U=1）；内核 guest 区域静态固定（0x85000000..0x87000000，32MiB，链接=装载地址，免 PIC），内核镜像由 QEMU `-device loader` 在装配期装入（POC 装配机制，Task F 包机制取代） | docs/architecture/system-model/layer-model.md §2.1 SoS 系统层=guest OS 内 VS 微内核+用户态服务，与 HiveBase-H 分层自洽（默认决策，可推翻） |
| D30 | VS 定时器虚拟化路径：HS 转发 SBI TIME set_timer（VS ecall→HS→M，转发时清 hvip.VSTIP）；HS 使能 sstatus.SIE + **sie.STIE** 接收 M 侧委派的 STIP（rustsbi-qemu mideleg=全委派，已源码+实测确认）；HS 收到 S-timer 中断时**先应答**（sbi set_timer(MAX) 清 STIP 防重入）再置 hvip.VSTIP 经 hideleg(bit6) 注入 VS；内核（VS）须自开其虚拟 sie.STIE + SIE 才能接收 VSTIP。hedeleg 委派面（F1b 扩展）：VU 异常委派给 VS 内核自主处理（bit8 VU ecall、bit12/13/15 VS page fault、**bit2 illegal-instruction**——F1b 死亡转换前提，实测无 bit2 则 VU 非法指令直达 HS 杀死整个 guest）。时间片调度在内核，HS 不感知进程 | PLAN 验证"时间片轮转可见"需要真实定时器；这是 H 扩展定时器虚拟化的标准路径（含实测修正：每因使能位 + 重入应答 + VU 异常委派面，默认决策可推翻） |
| D31 | shared/ 的早期定长 Message + sender/receiver PID 是 POC ABI；当时保留结构化错误与 syscall 追加纪律。目标由 D82–D89/`docs/architecture/kernel/ipc.md` §2.16 取代为 EndpointHandle、可信 CallContext 和 typed operation，追加纪律再由 D110 取代为 exact-revision 新 ABI；禁止 PID 公共寻址或把 payload/sender 字段当安全身份 | 保留最小 IPC 证据，同时关闭身份伪造通道；历史编号不形成兼容债务 |
| D32 | 历史设计意图吸收：早期原始设计中的 12 项补充（`docs/architecture/foundations/philosophy.md` §2.8 E1–E12）作为设计方向与任务输入并入权威文档；「no kernel / Linux 兼容进内核 / 每 CPU 一内核」三项已被 D7/D15 取代，不再作为目标 | 治理要求单一权威来源；吸收不推翻任何已决决策（默认决策，可推翻） |
| D33 | Task D 服务栈运行模型是历史 POC：系统服务 = VU 进程、well-known PID、Blocked-recv、独立 Sv39 地址空间、2MiB map block、初始 4 项弹性队列和 QEMU loader。目标保留 VU 隔离、blocked 调度与弹性资源证据；well-known PID、无限回收语义和 loader 权威分别由 D83、D86、D66/D67 取代 | POC 第 3 条主线的最小服务模型，不再固化目标 ABI/资源策略 |
| D34 | 2MiB MM block、4-byte 名字表、固定初始队列和阈值预扩容是 Task D2 POC 载体；初始调用者归因保留。平面注册名由 D71/D83 取代，池耗尽目标由 D86 改为紧急 reserve + 有界回收 + `ResourceExhausted` | 保留机制证据，不把测试尺寸或不安全 liveness 假设固化为目标契约 |
| D35 | lore 集成形态（E1/E2a 实测证据修正 D8 的 POC 路径）：**系统内（E2/F）= 自研 lore 语义子集**——blake3 内容寻址 + **自研 FastCDC 语义分块器**（gear 滚动哈希 + min/avg/max 切块，规格参照 FastCDC 论文；E2a 实测 fastcdc crates.io 全版本无 no_std，2.0.0 仅缺一行 `#![no_std]` 但 fork 违反不 vendor——故自研，约 150 行）+ 不可变修订链 + 轻量分支；依赖集 = **仅 blake3**（crates.io、no_std 已验证）；不 vendor、不提取 lore 代码；**lore 本体定位 host 侧，经 CLI/server 二进制使用**（POC 二阶段 D17 跨机同步路线不变）；「lore 作为库直接复用」放弃——两条硬事实：① Epic 私有 quinn-proto fork（0.11.13 版本号、`max_rtt`/`is_crypto` 无公开源）② MSRV ≥1.89；子集以 E1 四语义验证为规格，对象格式与 lore 的对齐性为演进项 | E1/E2a 实测证据（API diff、最小复现、全版本 grep、riscv 交叉构建）；自研分块器与 D4「自研核心」一致（默认决策，可推翻） |
| D36 | 装配图解析、版本策略和 reconciliation 位于 SoS 用户态 assembler，HiveBase 不持包策略；D66/D68 进一步把 Package Store 独立为 SYSTEM VU 服务并收束 assembler/PM 权威 | 机制、校验与 workspace policy 分层 |
| D37 | **由 D74 扩充**：保持干净重激活与不迁移进程内存；snapshot 从（装配图，data）扩为（AssemblyRevision，data revision，safe revisions），排除 temp | safe 必须随装配原子回滚 |
| D38 | **已由 D71 取代**：workspace 单 provider 只是早期 POC 限制；同 workspace 多版本现在是基本能力 | consumer-specific binding 才能表达真实依赖闭包 |
| D39 | **由 D71 收束**：保留“包声明需求、装配图决定实例”的分工；取消平面依赖键，改为 content alias / InterfaceId / OperationId / action alias 分离 | 不同对象需要不同身份与存活语义 |
| D40 | Cordis 借鉴落地范围（全部为 Task F/G 设计输入，不回改已 review 的 Task D）：① 撤出顺序 + 存活绑定（注册表条目与提供者进程存活绑定，依赖者先撤、提供者后回收——provided-by 语义）；② L-Raise 失败语义（启动/运行失败 = 已装效应全恢复 + 记录在条目 + 不自动重试，重启为编排层决策）；③ interception 元数据承载 safe 授权与 CAP 时限（策略在 context、运行时可调，检查在 SoS 服务层——D11 不变）；**不引入**进程内 fiber 概念（进程 = 组件粒度） | 采用的核心约束是：每个装配 effect 要么幂等、要么记录逆操作；provider 撤出时先停止提供并撤出 consumer，再回收 provider；依赖变化只重算受影响子图，静止后的运行绑定应与从同一 AssemblyRevision 冷启动收敛到同一结果。进程仍是组件与故障隔离粒度，不引入进程内 fiber（用户确认 2026-08-14，可推翻） |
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
> D51–D55 是旧 POC 阶段的文件系统、coreutils 与 Shell-app 决策。它们不再存在于当前 PLAN；仍然存在的机制由对应 crate README 明确标作当前实现事实。凡与 D66–D130 冲突之处均已被取代，不能再作为目标架构来源；本表自 D56 继续记录仍需追踪的取代链。

## 后续决策分卷

| 决策范围 | 主题 | 正文 |
|---|---|---|
| D56–D65 | 多 hart 调度演进 | [`D056-scheduling-multihart.md`](D056-scheduling-multihart.md) |
| D66–D110 | 原始设计核对、IPC、安全、执行、内存与基本系统机制收束；D92补充固定PackageRevision/provenance分层 | [`D066-ipc-and-original-design.md`](D066-ipc-and-original-design.md) |
| D111–D112 | M1 可使用性范围与一次性切换 | [`D111-m1-scope.md`](D111-m1-scope.md) |
| D113–D116 | StartCommit wire、启动授权、地址布局与 workspace env；补充MM初始化pending重试与RO+NX import window | [`D113-startcommit-wire.md`](D113-startcommit-wire.md) |
| D117–D120 | Identity/Credential、workspace membership/create 与 group 路标 | [`D117-identity-and-credentials.md`](D117-identity-and-credentials.md) |
| D121 | DTB 驱动的平台资源自适应与 M1 资源矩阵 | [`D121-dtb-resource-adaptation.md`](D121-dtb-resource-adaptation.md) |
| D122 | mimalloc 借鉴边界与 Native runtime heap；补充连接既有32KiB profile与历史64KiB决议；2026-10-09补充取代历史helper总64poll上限为普通64poll加至多一次owned确定终局Close（总65syscall） | [`D122-native-runtime-heap.md`](D122-native-runtime-heap.md) |
| D123 | BootMachinePolicy、双页 boot-control、HiveBase protected I/O/private handoff，以及raw-slot SoS kernel bootstrap唯一权威 | [`D123-boot-store-control-authority.md`](D123-boot-store-control-authority.md) |
| D124 | Production boot block 只接受现代 VirtIO MMIO Version=2；mandatory flush、单 queue split ring、无 legacy fallback | [`D124-modern-virtio-boot-block.md`](D124-modern-virtio-boot-block.md) |
| D125 | formal boot 工件只消费唯一编译期 `MachineGenerationManifest`；同一 manifest 同时驱动 typed policy 与 raw image provisioning，私钥外置；M1 production 默认单 normal workspace，A/B workspace 仅测试 | [`D125-machine-generation-manifest.md`](D125-machine-generation-manifest.md) |
| D126 | bootstrap ABI v1.1 由live execution record在`a1/a2/a3`交付三组placement base，`a4`自证revision，`a5..a7`作must-be-zero未来扩展预留；SoS按signed plan复核后才能建立`vsatp` | [`D126-kernel-bootstrap-entry-registers.md`](D126-kernel-bootstrap-entry-registers.md) |
| D127 | D127 当时在 Native ABI v4.1 分配root-pinned `MemoryControl=20`；当前 Native ABI v5.1 继承该 type tag，由exact SYSTEM MM初始表持有并在联合Ready激活。当前interface revision 3开放device layout四项机械操作、machine-approved pinned DMA publication与MM-selected non-DMA Endpoint bulk publication，不复用one-shot handoff、角色名或裸AddressSpace identity | [`D127-memory-control-authority.md`](D127-memory-control-authority.md) |
| D128 | 真实认证、exact workspace admission、detached TerminalSession、shell StartCommit、ControllerReady与seat attach的安全顺序；D135取代机器启动出口定义，D139固定Terminal发布门并承载login-control，Identity/Credential迁为上层普通服务 | [`D128-interactive-activation.md`](D128-interactive-activation.md) |
| D129 | 正式版本名统一为 `vMAJOR.MINOR`；major 是破坏性变化，minor 只允许兼容新增。现有 `xxx-vN` 迁移为 `xxx-vN.1`；wire 整数与 magic/domain 仍表达 major，不能借 minor 偷用 reserved bytes | [`D129-interface-versioning.md`](D129-interface-versioning.md) |
| D130 | D90 AddressSpace reclaim由kernel-local lifecycle/VM/resident/HiveBase composite完成；raw reclaim enum与caller-writable bool删除，opaque receipt只在实际PTE closure、逐页分型scrub/recycle和root/ASID回收后原地消费。共享只读页保留，Private/SystemSecret页必须擦除；boot rollback复用同一机制 | [`D130-address-space-reclaim.md`](D130-address-space-reclaim.md) |
| D131 | 独立Audit root提前承担启动收集，C3七根/C4十一根；C3仅有界易失保留，C5首次用户激活前必须完成持久化；kernel-local Drain/Wait联合交付，不以普通IPC递归消费audit source | [`D131-startup-audit-collection.md`](D131-startup-audit-collection.md) |
| D132 | 当前采用本机 VM/GuestOS 模型，每个 SoS 内核实例各有本地 PM/MM/Audit，只管理本内核对象；HiveBase统一物理帧、G-stage及全机资源。远程workspace后置，具体单assembler与本机协议由D139收敛 | [`D132-local-sos-authority.md`](D132-local-sos-authority.md) |
| D133 | 持久snapshot/clone采用CoW与不可变内容共享，软件、safe、用户data按原owner分离；不做完整硬复制。此为存储原则，内存页CoW仍后置，D137改称fork且回收后置，D139固定树/extent/恢复 | [`D133-storage-cow-principle.md`](D133-storage-cow-principle.md) |
| D134 | M1整套启动蓝图可替换，下一次启动生效；当前运行实例固定原选择，不实施服务/session在线迁移。执行器/配置/信任及闭包由D135/D139固定 | [`D134-startup-blueprint-switch-boundary.md`](D134-startup-blueprint-switch-boundary.md) |
| D135 | 基础资源Ready即OS启动；workspace就绪蓝图末项启动可替换加载器，由它读取有权用户可改的系统配置。各加载器自定格式，OS固定入口/能力/生命周期；最小交接即末项完成，坏配置显式恢复；最小读取先可用、默认独立常驻、必需目标达成才记可用/保留工件、M1服务级编排已定。工程合同由D139收敛，wire/实现另验 | [`D135-staged-startup-blueprints.md`](D135-staged-startup-blueprints.md) |
| D136 | M1接受普通业务先成功、审计异步落盘及断电有界丢失；容量压力先暂停新业务。按实验性OS完成最小闭环，D139固定闭合前缀/单批次/ack，wire/预算另验，不追求零损失或精确丢失统计 | [`D136-bounded-asynchronous-audit.md`](D136-bounded-asynchronous-audit.md) |
| D137 | M1持久分支称fork，初始默认父本一致、CoW共享且后续独立写，不新建用户/workspace；clone未来另定。静止快照、干净rollback，物理回收后置、满盘拒写 | [`D137-workspace-persistent-fork.md`](D137-workspace-persistent-fork.md) |
| D139 | M1组成与交接定稿：每VM单assembler、Foundation/固定seed、配置单writer/RO入口、Terminal登录、有限本机通道、Audit闭合前缀、CoW树与分支选择；具体wire和工件预算进入各change首切片 | [`D139-m1-runtime-composition.md`](D139-m1-runtime-composition.md) |
| D138 | M1关机完成必要数据和选定业务审计的持久关闭；盘上Clean不证明最终reset全程健康，末尾维护/退出记录可失，不要求额外持久见证 | [`D138-minimal-orderly-shutdown.md`](D138-minimal-orderly-shutdown.md) |
| D140 | 启动内容的运行期验证沿签名链传递：manifest签名→catalog commitment（含全部对象摘要）为信任根，raw-store首读全验+会话凭据保留，package/assembler不再各自发起第二遍全量内容哈希；密码学等价（篡改必破坏签名链），TCG下10s交互就绪的必要前提 | [`D140-boot-verification-transit.md`](D140-boot-verification-transit.md) |

这些文件共同组成 §4 的 ADR 记录；本索引只负责导航与取代链摘要，不能被当成 D56–D130 正文的替代品。
