# ScriptOS 实施计划

> 状态：**实施任务的单一权威来源**。目标架构与安全不变量由 `docs/architecture/` 对应正文定义，本文件只回答“按什么依赖顺序把当前 POC 迁到目标架构、每一步怎样证明完成”。
> 具体实现与验证纪律见 `openspec/dev/implementation-guidelines.md`；任务不得用局部进度绕过其中的一次 cutover、测试隔离和 capability/wire 约束。
>
> 本计划从 2026-08-20 起取代旧的 Task A–PT 累积式 POC 日志。旧任务、逐次 QEMU 锚点和临时地址核算由 Git 保存，不继续混在当前路线中。一个旧功能“已经跑过”只能作为机制证据，不能证明 D66–D121 已实现。

## 0. 当前结论

当前系统是一套能启动、能在 QEMU 中运行多个 VU 服务、能验证 lore/FAT/virtio/命令行机制的 POC。但是它的运行时主干仍然是：

- syscall 0–12 永久追加；
- PID 寻址的 40-byte `Message`；
- `Process/Thread/TrapFrame` 已完成第一轮纵向拆分，但仍只有每进程一个初始
  Thread，IPC 等待、进程退出和 completion 仍是迁移支架；
- well-known PID、固定 2MiB VA/GPA/HPA 槽和 QEMU loader；
- PM 内嵌 VERIFY/NORMAL 场景、启动顺序、退出授权和服务依赖策略；
- 所有 VU 可见的 package cache、RAM disk 和 MMIO 共享映射；
- `/bin`、stdio、pipeline、workspace focus 仍由旧路径或模拟路径表达。

这些代码可以继续作为 Git 中的回归证据，但不是目标 ABI，不能再向上追加正式功能。新的实现采用“增量构建、一次 runtime cutover”：

1. 在 production runtime 之外固定 Native formal ABI、trap frame、Process/Thread、handle、wait、IPC、StartCommit/D90 和 4KiB VM；
2. 用独立 test BootGeneration/AssemblyRevision 贯通 PM-first boot、raw store、Package Store、assembler、Environment Service、Native ELF、VFS、terminal、shell 与关机，不在生产服务里增加场景分支；
3. 当最小闭包和外部验收同时成立时，在一个原子切换里启用 formal 0/1/2、切换完整服务闭包并删除旧 0–12/PID Message/QEMU loader/VERIFY production path；
4. 切换后再扩展 WASM、多 workspace focus/创建、完整多用户与 group、多线程、网络和性能快路径，不维护 legacy↔new 兼容层。

任何任务若要求跳过这个顺序，必须先证明它没有把 PID、裸地址、路径或环境变量重新变成权限和执行权威。

## 1. 完成的定义

“ScriptOS 当前架构已经实现”必须同时满足下面的条件；只完成其中一部分不能把本计划标记完成。

1. 正式 Native 进程只使用 exact `KernelABIRevision` 的 `cap_invoke`、`wait_control`、`current_execution` 三类逻辑陷入；旧 0–12 分发表和 wrapper 已删除。
2. 内核唯一调度对象是 `Thread`；`Process` 只持身份、地址空间、handle table、资源 attachment 和 D90 生命周期。
3. IPC 只接受当前进程 handle table 中的 typed generational handle；没有公开 PID 路由、payload 自报身份、跨上下文写用户 VA或伪造回复路径。
4. 所有阻塞统一使用一个 wait core；IPC、completion、stream、terminal、deadline、AtomicWait 复用同一 registration/sequence/terminal-CAS 语义。
5. 进程启动只有 assembler scoped `LaunchAuthority -> StartPermit -> StartCommit`，root 只有 BootServiceSet 预封 permit；退出只有 D90 freeze/reclaim/finalize。PM 不批准退出、不填身份、不选择普通 provider，也不包含 VERIFY 场景。
6. VS 进程页为 4KiB，SYSTEM MM 持有 `MemoryObject/MappingRecord/commitment/VirtualLayoutRegistry`，系统统一随机分配 code/heap/stack 并管理 guard；用户 fault 经 exact `PagerBinding` 派发，内核只机械安装 PTE并拒绝 W+X。
7. BootGeneration 与 NORMAL 二进制来自 persistent raw store 中经验证的 boot bundle/不可变 `PackageRevision`；内核只先提交 PM，`/bin` 是 assembler `ActionView`，FAT `/disk/bin`、flat blob 和 QEMU loader 不再是启动权威。
8. Native ELF 与 WASM 都经过同一 ActionHandle、namespace、initial handles、StartCommit、typed host interface 和 D90；存在合规 Native variant 时 assembler 默认选择 Native。
9. 原生 namespace 只暴露 `/bin`、`/app`、`/deps`、`/data/<username>`、`/safe`、`/tmp`、`/mnt` 的正式语义；VFS 使用 typed object/namespace handle，symlink 受 `ResolutionRoot` 限制，容量只公开 system/others/own 脱敏统计。
10. workspace env 由 SYSTEM Environment Service 的 base/session/process revisions 托管；stdio 是显式 `ByteSource/ByteSink`，pipeline 使用并发有界 `ByteChannel`；workspace 切换经 HiveBase `FocusEpoch` 与 Terminal Provider one-shot permit，不改写进程 env/stdio。
11. HiveBase 从一份 BootGeneration DTB resource inventory 发现并分类所有平台资源；
    enabled memory ranges/harts 和受支持设备全部进入实际消费路径。只有被授权的
    driver/resource service 可以获得 writable MMIO、块数据面或 DMA ownership；普通 VU
    不共享整个设备/磁盘可写映射。block capacity 来自设备 config，完整合法 LBA 可达；
    workspace grant 扩大不是容量识别的隐式副作用。
12. workspace stop 与 machine poweroff/reboot 使用 D99 的单向事务，只有 HiveBase 可以最终 SRST；clean 必须有 durable receipt 证明。
13. 本地 handle 安全不依赖随机数；随机性只来自显式 SYSTEM Entropy Service。无熵时最小本地系统继续，安全随机请求 fail-closed。
14. UserId、credential verifier、workspace membership 分别由 SYSTEM Identity/Credential Service 的持久记录持有；认证/admission 使用 typed generational handles，assembler 据此密封进程 UserId。首用户无默认密码，凭据不进入 VFS/snapshot/clone；workspace create 只有 HiveBase WorkspaceCreatedFact 一个提交点；group 使用 PrincipalRef 且不以共享密码或数字 gid 冒充身份。
15. VERIFY 由生产服务外的 harness 驱动公开契约；生产 PM、assembler、VFS、store、terminal 和 driver 中没有场景分支或硬编码测试 PID。
16. host、cross、QEMU、故障注入、多 workspace/多 hart 与持久重启验收矩阵全部通过；
    同一构建在 D121 的 `-m`、`-smp 1/2/4`、block image size 资源矩阵下不需要手改
    OS 配置，且仓库中不存在本计划列出的旧旁路残留。

> 迁移说明（2026-08-21 docs 重组）：本文件自原 `docs/PLAN.md` 迁入（§1.1 与 §15 已拆出，见下方指针）；
> 正文未改写，章节编号保留。章节号 → 文件映射见 [`architecture/index.md`](../../../docs/architecture/index.md)。

> M1 任务归属映射（原 §1.1）已迁至 [`roadmap/milestones/m1.md`](../../../docs/roadmap/milestones/m1.md)。

## 2. 任务状态和证据等级

**2026-10-14 主代理控制点**：逐项 review 处置、共同 authority 边界及新16MiB候选 profile 的裁决见
[F1/F2实施展开](../c5-native-application-launch/implementation-plan.md#2026-10-14-主代理架构控制与逐项-review-处置)。
原 Native18 producer A 十三根编译通过，但 SYSTEM resident3925>3584，整机未产出；
新 profile 必须保留原 semantic+transport 共同准入、重新证明两 workspace 物理布局/元数据/栈与实际启动，
不能继承旧 Guest 或借本次容量变更关闭 F1/F2/M1。ActiveBatch 保持 `C5-FIRST-USER-ACTIVATION`。

2026-10-23：[BP3 迟到 Ready 原 owner 修正](../c5-service-startup-blueprint/evidence/20261023-bp3-late-ready-after-loader-death.md)在已确认 loader Completion 后拒绝子节点 Ready，沿既有 `cleanup_exit` 事实且不增加状态。两种特性组合的原 owner Host 各22项通过；未重建 Native/Guest，BP3、C5、M1继续开放。

2026-10-23：[BP3 Stop 已知拒绝重试](../c5-service-startup-blueprint/evidence/20261023-bp3-stop-refusal-retry.md)在正式 loader 原 `StopPending` 上保留同一 token；Namespace 已知 `Unavailable` 后先观察 Completion，再重试 exact child Stop，避免 PM 期限零效果拒绝后的永久等待。两组 Host 各11项及 RV64 loader check 通过；Guest/完整失败矩阵与 M1 继续开放。

2026-10-23：[C1 Native Byte caller 子片](../c5-stream-terminal-foundation/evidence/20261023-c1-native-byte-callers.md)按既有 ABI v11 wire 构造 typed Read/Write，runtime-native 28项及原sort门12项通过。Kernel 生产对象/创建/WaitCore sequence 与普通互传仍开放，不据此关闭 C1 或 M1。

2026-10-23：[C1 ByteChannel/WaitCore typed pair 子片](../c5-stream-terminal-foundation/evidence/20261023-c1-byte-wait-io.md)把定长 generational channel 槽、双WaitSource无部分创建、读写 effect、最后引用关闭、readiness 发布与结果 sequence 接在原 WaitCore 上，并补双 owned handle 无部分签发；同门双端创建先预检handle再发布channel，channel定向15项通过。生产受权调用者/CapInvoke、D90、计费和普通互传未接线，C1 与 M1 继续开放。

2026-10-13：[Assembler publication Source 权限完整性](../assembler-publication-source-permission-integrity/proposal.md)登记当前 C5 新 selector 的 Native-first 权限错配；独立同输入 Host 红控制返回 Err(Body)，coding 修正后绿控制及冻结 services417项通过。后续冻结源码正式回归services417项、Native17完整producer及13根原Stack/SP投影门独立通过（SYSTEM assembler119776/131072B）；publication-only角色沿原checked LoadPlan独立判定；原2.1y.3a、Guest/ordinary Start及C5出口保持开放，证据见[本项记录](../assembler-publication-source-permission-integrity/evidence.md)。

**C4 栈预算注释同步（2026-10-12）**：[原项目P3 follow-up](../kernel-stack-fact-reconciliation/evidence.md#2026-10-12-p3-源码注释-follow-up)只修正 `verify-formal-abi.sh:994/:1027` 两条当前注释，准确写明512KiB Thread/idle、496KiB live-token及16KiB reserve。行数和全部非注释字节相同，原门值/历史C3不变；sh-n、strict、diff及独立v327有限接纳，无新build/test/VM声明。普通MM/C5/M1继续开放。

**F1 assembler 完整输入私有保留（2026-10-12）**：[原C5有限接续](../c5-native-application-launch/evidence/20261012-f1-assembler-complete-input-retention.md)在原 owner 中保留同次完整 catalog/winner PackageRecord/objects/provenance，manifest 借用唯一 record 副本。672同源下 unfiltered Host4809/0/31、当前九根 caller Host2911/0/9、Native104原20call/17交付程序/13预算门/完整7150layout及首Source实际48READ/21560B后retain接续通过；独立v324–v326接受源/Host/Native历史和当前交付工件/实际Guest有限链。已清理的Cargo依赖原路径不称仍在场。当前Native17及全部原预算不变；完整MM转交/独立checker、AS/lifetime、F1/F2/C5/M1开放，有限保留不能代签普通启动。

**ordinary MM 输入与请求合同（2026-10-12）**：[原C5合同登记](../c5-native-application-launch/evidence/20261012-f1-ordinary-mm-input-contract.md)明确同次完整catalog/Package输入、独立checker与实际Source publication覆盖，复用D122 MM BootWired heap及原MemoryControl retained operation，补全owned Move拒绝收尾、完整Header重放和terminal ACK退休。独立v320–v324有限接纳；未来Native18/MemoryControl6/SystemMemory5/MM Entry v5只在原联合实施时hard cut，当前ABI未启用。collector同源Native/Guest与ordinary MM/AS/lifetime、F1/F2、C5/M1继续开放，不以合同登记替代执行。

**A2 SYSTEM首批持久交付与恢复（2026-10-09）**：[原change的有限运行证据](../c5-durable-audit-delivery/evidence/20261009-a2-system-durable-restart.md)关闭2.2的exact SYSTEM Audit v2/domain5合同：完整host-v17为2589通过/0失败/30 ignored，producer-v8实际20调用/17工件与633项源一致；首批99条完整Raw回读及exact ack、Head前和Head后未ack两个原盘重启均通过，新session3分别previous为空/引用原Head24，旧session2批次从恢复盘另行完整回读。NORMAL B3、同stream连续压力、A3–A5、strict SYSTEM9及完整M1仍开放。实际原kernel栈门另有D130整代回收529280>507904字节的资源债务，单独归A3；没有提高预算或以A2有限成功代签该门。

**Bootstrap 首次进入合同校正（2026-10-08）**：[独立文档项](../kernel-bootstrap-entry-contract-reconciliation/design.md)核原 G-stage owner 的 VMID-scoped fence 在汇编 hgatp publication 之前完成，以及首次 HS `SIE=0, SPIE=1` 与 guest VS 初态的边界；仅修正 ABI v1.1 原段落，不改 fence/entry 产品代码、revision 或运行验收结论。验证与范围见[证据](../kernel-bootstrap-entry-contract-reconciliation/evidence/20261008-entry-contract.md)。完整 F1/F2、B3/B4 和 M1 保持开放。

**F1 普通 ProcessSelf common 来源（2026-10-06）**：[原 4.1 实施证据](../c5-native-application-launch/evidence/20261006-f1-process-self.md)沿同一普通 Prepared Process/StartPermit 生成不可见 self grant，复用原 staging、Commit/Abort/Close/D90；User/System、五-word OwnCall、Snapshot 与 Live self final closure 已有宿主闭环。新增 operation 按原版本规则硬切 Native ABI 12，真实签名 fixtures、ordinary catalog/trust 和 C4 十一根 profile 已重建。正式门 14 组结果共 3686 次通过执行/10 ignored，越过 profile/cross/ELF/调用图/栈/rustfmt 后仍由 PID 808/800、裸地址 624/610 拒绝；未到 signed raw 或 guest。获批准 Assembly、machine scoped grant/User admission、Namespace、普通 MM Prepared 和正式普通 assembler consumer 仍开放，不以本片关闭 F1 2.1、4.2、B1 或 M1。

**F1 共同静态部署域前置（2026-10-06）**：[原 change 的 SYSTEM/User v2 证据](../c5-native-application-launch/evidence/20261006-f1-static-deployment-realms.md)将普通部署、namespace 匹配、资源父行、Action 与 LoadPlan 共用原 checked factory/import，并同步硬切五个外层 magic 和四个摘要 domain。最终完整 packaging 调用 RC=0，374 passed/12 ignored；mixed signed ELF 夹具实际重建 canonical 图并核两域来源差异，仍不认证 Assembly 批准、machine grant 或 User admission。原 DataGrant User recipient 边界保留；F1 2.1、BP1 2.1a、F2 与 guest/登录/shell/app-deps 开放。自有 Cargo target 清理553408018逻辑字节。

**B1 完整机器输入数据前置（2026-10-06）**：[原 change 的 Manifest 分型与 source 投影](../c5-normal-workspace-runtime/evidence/20261006-b1-complete-machine-input.md)复用既有 owner/topology，绑定 SYSTEM/normal placement 与 v6/tag2 全字段摘要；approved encoder 从同一 Manifest 投影 source policy，旧消费者在副作用前拒绝 M1。当前 formal 工件仍属旧 C4，实际 M1 双 VM producer、九 raw grants、私有 handoff、资源/guest 与 B1 2.2/2.3/2.5 保持开放，不能以类型/host 拒绝门代签运行授权。

**B1 Foundation 六工件编排前置（2026-10-06）**：[原 change 的 producer 入口](../c5-normal-workspace-runtime/evidence/20261006-b1-foundation-artifacts.md)复用 PM/MM/Audit 原 builder，从新启用 m1-boot,c4-memory-import 的三实际 ELF 生产两侧六工件，固定3/7/11及本地 context。packaging 157 passed/11 ignored、独立 actual 用例1 passed；合成部署/provenance不代签完整 Manifest、九/四根 source 或运行时。B1 2.2/2.3/2.5 仍开放。

**B1 SYSTEM boot RawStore 三项投影（2026-10-06）**：[原 change 的投影证据](../c5-normal-workspace-runtime/evidence/20261006-b1-system-boot-raw-bindings.md)从 checked topology 同一 SYSTEM roster 的实际 role 与既有九 caller policy 中 Audit/Package/Assembler domain/mask 配对，并按真实 role 排序；非序数 role、独立 domain/mask 和三名 caller 的 30 个 operation 决策及拒绝矩阵通过。合法 ordinary User/System（均位于 SYSTEM workspace）及同 generation/同 role 的 normal-workspace BootRoot 均被拒绝。shared 默认配置 230 passed、`boot-handoff` 配置 273 passed，均 RC=0。此为 final-kernel 批准后的只读对账前置，不是 pre-ELF 编译输入、capability grant 或真实 runtime consumer。下一闭环须由同一 provisioning 提供 pre-ELF 机器值、真实 RawStore ELF/初始 grant/Ready 与实测 staging 预算并逐字段对账 final topology，同时交付 ordinary/normal grant 和 transport consumer；因此 B1 2.2/2.3/2.5 仍开放。

**B1 RawStore 业务域消费迁移（2026-10-06）**：[原 change 证据](../c5-normal-workspace-runtime/evidence/20261006-b1-raw-provider-domains.md)使原 stream/arena owner 分别消费 canonical 业务域和原 boot 授权表，M1 九域 pre-ELF 值直接从同一 checked policy 派生；九域 host 隔离及原提交/重试/清理语料通过。最终 shared 默认238、runtime feature351、packaging lib157/11 ignored及独立 actual1通过；真实 C3/C4 ELF 的原 Ready、完整 artifact 与0/256页边界通过，初版无效 test admission 失败及修正保全。此片不批准真实 M1 RawStore ELF、九域 Ready/资源 freeze 或 ordinary/normal grants/transport，B1 2.2/2.3/2.5 保持开放。

**B1 M1 RawStore 编译/工件闭包（2026-10-06）**：[原 change 证据](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-raw-store-profile.md)以同一checked九caller policy和实际四roles供给pre-ELF生成源码、target boot3/provider9、576页staging、Ready v6及readonly200B ELF metadata；原builder核对同profile并生产完整artifact，final9/4 topology只后置重发。shared240/354、packaging159/12 ignored、原C3/C4与实际M1两用例2通过。公开fixture部署不代签全机MM/grants或正式预算，ordinary/normal授权、transport、完整machine/source/handoff/guest及B1 2.2/2.3/2.5仍开放；新metadata保留方式曾被原Native OSABI门拒绝，已保全并修正保留方式，原ABI门不变。

**B1 SYSTEM Entropy 局部制品（2026-10-06）**：[原 change 证据](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-entropy-artifact.md)已完成原 owner 内的 M1 adapter：canonical role7/index6/object27、Audit+RNG 依赖、同 C4 MM v3/服务 Ready、五 handles/单源页和旧入口互拒。实际三 ELF、15 个完整制品部件通过原 Native gate；C4/M1 的 LOAD 字节相等而 whole ELF/PackageRevision 各自绑定。无新 seed profile、注册表或 MM authority；唯一完整机器 producer、normal assembler/transport、两 kernel/source/handoff、seed failure 和 guest 尚未交付，B1 总体继续 PARTIAL。

原 B1 2.2 的 [SYSTEM Package 局部制品片](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-package-artifact.md)复用原 owner 和同一 checked RawStore pre-ELF 输入；target 从语义 caller 读取实际 Package/Assembler role，保留 200B readonly metadata，Ready v6 绑定消费事实而 artifact getter 对完整 profile 全等。M1 精确三读 mask7、Audit/Raw 依赖36、local index7/object31，原 C4 v5 及新入口互拒；Ready 相同的 Audit role/normal row 漂移仍拒绝。shared240/355、Package88、packaging163/14 ignored 通过，实际 C4/M1 双 ELF 用例显式1 passed；保留初版 alloc/LTO recipe 错误及原门拒绝记录后按原 formal codegen 通过。Catalog/provenance StartupData、五 handles、一页 Raw Bulk 与原 MM 2MiB heap 生命周期保持；完整9/4 producer、唯一 provisioning、两 kernel/source/handoff、普通 authority/transport、failure/guest 尚未交付，2.2/2.3/2.5 不勾选。

原 B1 2.2 的 [SYSTEM Assembler preparation 局部制品片](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-assembler-artifact.md)复用原 owner 和既有 checked RawStore pre-ELF 输入：实际语义 Assembler/Package/Raw role 与 Assembler domain/mask 进入 Ready v8，原 200B readonly metadata 和完整 profile getter 全等门拒绝 Ready 等值漂移。固定 SYSTEM index8/object35、Audit/Package/Raw 依赖164、精确9项 Raw operation mask511（排除 ReleaseObject）；五 handles、两 Ordinary Bulk 及 Ready 前3个64KiB allocator页（48个4KiB MM页）的 heap 释放沿原 consumer。shared240/356、原业务49、packaging165/15 ignored、显式双actual1与四条编译拒绝通过；初版测试E0425保全并修复。两工件plan576/image86016/mapped393216，额外196608B临时heap不包含在mapped内。该片只闭合 SYSTEM preparation seed 的输入到工件；唯一完整9/4 producer、最终资源/两kernel/source/handoff、ordinary LaunchAuthority/PM/Identity、NORMAL transport、seed failure与guest仍待共同交付，2.2/2.3/2.5及F1/F2/BP3保持开放。

**B1 完整 root provenance 前置（2026-10-06）**：[原 change 的输入门](../c5-normal-workspace-runtime/evidence/20261006-b1-source-provenance.md)在同一 approved source encoder 必需消费九/四根 canonical detached 证明，按同一 Manifest 验已核对 PackageRevision、epoch、roster。完整 packaging lib 154 passed/10 ignored，13 根拒绝矩阵及相同 package 跨 VM 复用通过；合成 host 证据不代签真实工件整组、source lease/local handoff 或资源/guest，B1 2.2/2.3/2.5 仍开放。

**B1 Assembler preparation 依赖迁移（2026-10-06）**：[原 change 的局部闭包](../c5-normal-workspace-runtime/evidence/20261006-b1-assembler-seed-dependencies.md)同步五 handles、两 bulk profiles、Ready v7、实际 ELF/linker 与 kernel route，移除 pre-Ready Identity 调用，保留 Package/raw 验证、domain-4 Head exact CAS 和释放 heap 后 Ready。新 C4 十一根准备 guest RC=0；完整原 formal 累计 3681 passed/10 ignored 后仍被 PID 808/800、裸地址 626/610 拒绝。当前 C4 健康闭包不代签 M1 九/四编排、Identity 未就绪隔离或普通 LaunchAuthority/PM/Identity admission；B1 2.2/2.3/2.5、F1/F2/BP3 保持开放。

**B1 本地 kernel 编译输入前置（2026-10-06）**：[原 change 的局部源码投影与对账](../c5-normal-workspace-runtime/evidence/20261006-b1-local-kernel-source.md)复用同一 M1 root 结构检查及完整 root/grant/内存序列化器，生成不含最终 kernel 或全机摘要的本 VM typed 源码；后置完整 workspace profile 重发源码进行逐字节对账。合成九/四根的实际 host 编译回读只证明该数据闭环，真实 root/provenance、唯一 provisioning、两个 kernel ELF/完整 manifest producer 与私有 handoff 未接线；B1 2.2/2.3 及 guest/登录/shell/app-deps 保持开放。

**历史 ABI11 整代 profile 投影（2026-10-06）**：[原 change 本轮证据](../formal-profile-artifact-reconciliation/evidence/20261006-abi11-reprojection.md)保全修正后的两次原 producer、十一根实际 ELF、完整 29 字段审阅及五文件机械格式修复。最终 profile 140799 字节、SHA-256 `7b803fb1efa21ca959a67707e5a01241dc5687ddf470db6778e765caa9f668c6`，原官方复跑越过 profile/cross/ELF/调用图/栈/rustfmt；14 组结果共 3666 次通过执行、10 ignored，非唯一用例数。642 构建输入前后全等；完整调用最终 RC=1，原债务门仍为 `808/800` 与 `624/610`，规则/基线不变，归 C6/C7 的实际替代/退役。未到 signed raw/root semantics/guest，原 1.3/2.1/2.2 继续开放；自有 Cargo target 清理 2011063589 字节。该切片不代签 M1 system/normal9/4、普通 SYSTEM target/grants 或登录/shell/app-deps。

**F1 独立 kernel binary 编译门修复（2026-10-06）**：[原 2.3 修复证据](../c5-native-application-launch/evidence/20261005-f1-kernel-binary-visibility.md)闭合完整正式脚本新确认的 E0624：library 的同一 exact subject/issuer/package predicate 提供有文档的必要 public 可见性，判定 body 与 authority 不变。实际 none-elf `sos-kernel` binary cross build RC=0；原正式脚本复跑越过该门和十一根构建后，在未同步 checked profile 比较门 RC=1。完整失败/成功日志与实际 ELF 已归档。该修复不代签整代 profile、签名/guest 或完整 F1/B1；[bc5c 独立复验](reviews/20261005-f1-system-identity-review.md)的 host 与 actual PM/MM 结论继续限定其固定输入，后续门由原 change 各自验收。

**BP1 loader接口/默认DAG codec（2026-10-05）**：[原change实施收据](../c5-service-startup-blueprint/evidence/20261005-bp1-loader-dag-codec.md)固定格式无关入口语义及无权威DAG v1字节，host parser/encoder和预算/节点拒绝测试通过；未接真实assembler普通launch、配置Head、资源grant、Ready/Stop或guest。BP2–BP5及B1/F1/A2继续开放。

**BP1/F1 exact Action 目标缺口（2026-10-05）**：DAG v1 节点的 PackageRevision/Entry ordinal 不能区分同一包入口在不同已检查 provider/deployment 下的 Assembly、Action 与 LoadPlan；当时 host `NativeAction` 仅涵盖 User；后续 F1 静态 v2 前置扩展见本轮收据，仍不代签普通 SYSTEM 服务启动。已拆为[BP1 2.1a](../c5-service-startup-blueprint/tasks.md)与[F1 2.1](../c5-native-application-launch/tasks.md)开放项，先定义可持久重建的共同目标与分别授权，再改 BP1/BP2 codec 和真实 launch consumer；已交付的 BP1 结构/资源 host 测试不变，也不授启动权。

**BP1/F1 持久引用 host 切片（2026-10-06）**：[原 change 证据](../c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.md)共用原 RawStore ObjectId 固定完整 Native-only/headless SOSWSEL2，加 realm/声明名选择原 checked Action；默认 DAG 硬切 v2，原 checker 先核 exact source 再核完整独立 composition/owner，沿原 LoadPlan 重建。实际完整 checked source 超过原 256 KiB 明确拒绝；不保存 host ordinal、不查 later Head。来源认证/取得、完整闭包强保留、BP2 记录、machine grant/User admission、整图真实准入及 runtime 保持原 F1 2.1/BP1 2.1a 开放。

**BP2 配置/选择 codec 前置（2026-10-06）**：[原 change 证据](../c5-service-startup-blueprint/evidence/20261006-bp2-selection-codec.md)固定 immutable opaque config 与同 assembler owner 的 next-start/last-usable 数据记录，复用原 exact Action Reference，按 M1 §2.1 拒绝合法 User loader。声明 raw 依赖只核 canonical 和 loader source membership，不认证完整闭包/retain。最终 shared 默认237、boot-handoff280及原 DAG/config/selection 集成2次通过，均无 failed/ignored；初版 User loader 允许由 review 纠正并保全。未切正式 preparation Head，未新增 Ref key/revision owner；真实 CAS/operation recovery、durable claims、管理/RO view、必需目标与 BP2/BP3/BP5 consumer 继续开放。

**B1 v3 feature 回归修复（2026-10-05）**：[2.4 修复证据](../c5-normal-workspace-runtime/evidence/20261005-b1-v3-feature-gate.md)仅给 golden hash 断言补 `boot-handoff` gate；默认 shared 223/223、该 feature 265/265 通过，原 E0599 消失，专属 Cargo target 已清理。B1 2.2/2.3、F1/F2/BP3 的生产迁移仍开放。

**当前独立复审（2026-10-05，B1 v3 与 assembler）**：[12接点报告](reviews/20261005-b1-v3-and-assembler-review.md)接受a040的非零pair/固定索引/v3值层顺序，确认golden漏cfg使default test E0599，原B1追加2.4待修；父default和当前feature各1例通过，当前default library通过，636固定Git输入下default Cargo仍101。真实旧assembler先Identity后Ready、Ready后sleep及C4六grant已移交原B1/F1/BP3，不用重排11根或旧Ready代签9/4与首loader。2.2/2.3、双VM/登录/shell/app-deps保持开放。

**当前 B1 v3 值层切片（2026-10-05）**：[pair/index 局部证据](../c5-normal-workspace-runtime/evidence/20261005-b1-kernel-pair-policy.md)将两侧固定局部 kernel 索引和 plan/image object 摘要纳入 topology v3 preimage；shared boot-handoff 265/265 通过。仍无真实 ELF→批准值 producer、manifest/HiveBase actual pair 对账、双 VM handoff 或 guest 验收，B1 2.2/2.3 不勾选。

**当前独立审计（2026-10-05，B1 kernel 构建与批准）**：[8接点报告](reviews/20261005-b1-kernel-build-graph-review.md)确认原 B1 两处规格缺口：exact ELF revision 与完整 manifest 编译会成环；revision 声明不能单独证明运行时 plan/image 的批准。已补 D125/M1 source/B1 的无环局部投影、topology v3 actual pair/固定索引与私有 handoff 对账门，24份固定53e输入只读核对。当前 C4 无环；该审计轮未改生产代码或运行产品测试，B1 2.2/2.3、真实双VM与登录/shell/app-deps继续开放。

**后置独立复审（2026-10-05，B1 identity/policy-first）**：[原报告补审小节](reviews/20261005-b1-slot-control-review.md#后续-ec11c703-独立补审)另固定c703（含ec11），接受五字段whole-source对照及current policy过滤后选页；复用原636输入、仅两份Git delta，634不变，独立定向6/4通过。未发现新缺陷；原2e3结论/10/11/4/门收据不变，未复跑formal/guest或代签B1生产接线。B1 2.2/2.3与登录/shell/app-deps继续开放。

**当前独立复审（2026-10-05，B1 slot/control 与 host 签名准备）**：[16接点报告](reviews/20261005-b1-slot-control-review.md)限定接受6dad682f/2e3bea17纯codec与header准备；636份固定Git输入下定向10/11/4通过，459份真实债务输入default/details仍RC1、808/800与624/610。生产恢复必须保留当前machine policy逐页过滤后选择及same-queue WRITE/FLUSH提交，旧manifest/全源lease不代签M1。未确认新codec缺陷，B1 2.2/2.3与实际双VM、登录/shell/app-deps继续开放。

**当前独立复审（2026-10-05，B1 双 VM source 与九 raw policy）**：[17接点报告](reviews/20261005-b1-source-and-raw-policy-review.md)限定接受纯 parser、host encoder 和九 caller 值层；原 B1 规格已分开本地成功/失败终态及父 source 释放，消除新设计中 SYSTEM 等 normal 的前置环和 rollback 推进启动的错误。两轮各 634 固定 Git 输入下，shared feature 256、encoder 2、更新后 raw policy default/feature 12/13 独立通过；真实 default/details 仍 RC1、808/800 与624/610。B1 2.2/2.3 的签名/实际双 VM consumer、资源与 guest 验收继续开放，后续 slot/control codec 另审；本报告不代表登录、shell 或 app/deps 完成。

**当前独立复审（2026-10-05，债务计数修复）**：[14接点报告](reviews/20261005-architecture-debt-count-recheck.md)接受cd05cdae原P2计数修复；12条件×3模式36次独立外部正反结果符合预期，工具错误/无效或超范围结果RC2，合法大数保持比较。修前/修后真实default/details共4次仍RC1、808/800与624/610；P2原4项限定闭合，无threshold/scope/profile/runtime变化。正式全门/签名/guest及登录/shell/app-deps继续原项目，整体审计继续。

**当前独立复审（2026-10-05，B1 Device存在性）**：[6接点报告](reviews/20261005-b1-device-publication-review.md)接受a02c8494原2路径修复：block/rng必有对应class的唯一Device，其他M1条目拒绝；86份固定Git输入下default模块11/11独立通过，222只list，初次harness路径错误保留。owner feature12仅转引，B1 2.2/2.3、双VM签名/实际consumer与登录/shell/app-deps仍open，整体OS审计继续。

**当前独立审计与修复（2026-10-05，债务计数错误）**：[12接点报告](reviews/20261005-architecture-debt-count-result.md)确认计数管道吞掉wc错误：一条超限命中在空/0错误输出下default/zero四次均RC0，另保全4次真阳性/空输入控制。独立[P2修复](../architecture-debt-count-result-integrity/proposal.md)现已完成，修复后[15组外部对照与真实门收据](../architecture-debt-count-result-integrity/evidence/final-count-result/README.md)证明计数错误RC2拒绝，真实default/details仍因PID808/800、raw624/610返回RC1；既有rg/分类修复保持，baseline与实际债务拒绝不变。只限原checker计数，无新runtime/签名/guest证据，整体审计及登录/shell/app-deps继续。

**当前独立复审（2026-10-05，M1设计提交闭包）**：[设计复审](reviews/20261005-m1-design-publication-review.md)承接46片历史审计，按108份候选的历史哈希、差异与Git依赖收口：同步D139已定owner及A1/C1有限状态，C1引用已提交复审证据，H-R物理回收继续后置。设计独立入库，C1四源码与实施收据另交；本轮文档检查不代签runtime、登录/shell或`/app`、`/deps`，整体审计继续。

**当前独立复审（2026-10-05，C1字节流核心）**：[13项报告](reviews/20261005-c1-byte-channel-review.md)限定接受有界ring与原WaitCore的host组合；确认小原子写在部分credit下直接等待WRITABLE会空转，原C1合同已明确BROKEN interest加失败写同门sequence、credit变化发布及重新Write，不增加等待位。两轮各572输入，14次host执行/13唯一通过；C1仅2.1 partial，typed创建/wire/CapInvoke/计费/D90与普通包T2仍open。规范引用的未提交M1设计另作自洽文档提交，不夹入机制提交；启动/登录/shell/app-deps不因此完成，整体OS审计继续。

**当前独立复审（2026-10-05，A1审计前缀）**：[12项报告](reviews/20261005-a1-closed-prefix-review.md)限定接受2c4ec4dc的local window/typed wire：creation-order空洞、withdraw、Drain交付后关闭、唯一seal及exact ack退款成立。独立初冻1192项与decoder后置35项全过，合计1227执行/1192唯一；两轮570输入及最终五核心文件Git对账保全。正式18,272-byte栈与profile仅转引实施日志，原debt仍拒绝；A2–A4、signed raw/guest及普通登录/shell/app-deps另核，整体OS审计继续。

**当前独立复审（2026-10-05，AnonymousMemory执行契约）**：[12项报告](reviews/20261005-anonymous-memory-contract-recheck.md)限定接受deefa672的R1–R4：公开poll为unsafe，跨异步effect/unknown的payload与控制区寿命义务明确，NativeHeap安全外观原owner证明保持。570同源冻结输入、302执行/287唯一host、原54身份全覆盖，四个target编译控制和两个实际consumer ELF通过；Assembler摘要变化，整代profile/full formal、签名/guest与登录/shell/app-deps另核，整体OS审计继续。

**当前独立复审（2026-10-05，StartPermit寿命）**：[20项报告](reviews/20261005-startpermit-lifetime-recheck.md)接受3320ef0a原4项限定实现：Close/finalization两个事件在原bounded slot闭合，预算单次归还、MAX退休、容量背压与旧raw拒绝成立。1,271执行/1,116唯一host，actual ELF bootstrap63,200/65,536、51 S1 root最大425,232/507,904和打包门通过；555同源输入及原漏数/修正收据保全。未执行普通PM/真实trap/硬件/guest；Native unsafe/profile与用户登录/shell/app-deps另核，整体审计继续。

**当前独立复审（2026-10-05，MM DMA request）**：[20项报告](reviews/20261005-mm-dma-request-recheck.md)接受38ef6ab3原4项的限定实现：MM admission高水位/跨operation key/pending保留与kernel原source-grant恢复分别成立；77执行/62唯一含一容量补验，actual MM ELF 20,656/131,072及原容量门通过。566同源输入、完整ELF/图/栈输出已归档，未执行Endpoint实际串接、签名/QEMU/硬件；StartPermit和Native unsafe另行复审，整体审计继续。

**当前独立复审（2026-10-05，VM root owner）**：[20项报告](reviews/20261005-vm-root-binding-recheck.md)接受45b0d3fd的原8项/R1–R4限定闭合：151执行/86唯一host，actual ELF entry prefix、bootstrap63,184/65,536及51 S1 root最大425,232/507,904、打包资源门独立通过。完整ELF/plan/image与555同源输入保全，未执行签名/QEMU/硬件；后续DMA与StartPermit独立复审，整体审计和普通登录/shell/app-deps继续。

**当前独立复审（2026-10-05，分类器/bulk收据）**：[24项报告](reviews/20261005-classifier-and-bulk-receipts.md)对原两个4项清单限定签收：分类器609冻结输入/10次checker，当前808/800与624/610仍拒绝；bulk565同源输入/49执行36唯一，双门、原grant恢复与Close后不重签成立。修正收据的awk先前类别stdout，保留两次副本漏输入失败/三strict；正式ELF仅转引，新的DMA/VM修复及十一根guest、普通登录/shell/app-deps另核，整体审计继续。

**当前独立复审（2026-10-05，VM拓扑/扫描收据）**：[24项报告](reviews/20261005-vm-topology-and-scan-receipts.md)核原VM8项/扫描器4项；30bddf99的PTE alias拒绝经默认61/C4 67复跑，root/ASID引用仍漏，原change追加4项待办，不能按8checked声明签收整体闭合。a1976e33错误传播经24次实际调用/13条完整元数据限定接受，后续分类器另核。554同源输入、四项观察和失败收据/三strict已归档；无新RV64/QEMU或普通登录/shell/app-deps验收，整体审计继续。

**当前独立复审（2026-10-05，Block后置复核）**：[20项报告](reviews/20261005-block-reply-reachability.md)按原5.2/5.8与effect合同1.1–1.3追查B20：真实dispatcher、固定binding、grant/deadline与Reply仲裁已逐项核，尚未证明post-I/O错误能交付有效Unavailable，也未穷尽全部寿命路径。a1976e33 coherent副本8项既有host测试通过、两strict；保留失败构建/重构输入及并行WIP时点，不新增生产修复或代签当前启动/C5/app-deps，整体审计继续。

**当前独立复审（2026-10-05，架构债务门）**：[24项报告](reviews/20261005-architecture-debt-gate.md)按P0-C/C6/C7及formal调用点审查：全扫描错误可报zero、宿主PID和否定legacy说明误分类分别立项，各4项未实施。历史156/当前453源及14次shell/rg收据保全，六项目strict；原实际余债仍RC1，不抬threshold。anonymous/Block effect原6/6仅文档范围接受；清理自有审计副本及inactive Cargo residue，保留28最终ELF/C4 raw与冻结输入。不代签当前正式启动/C5/app-deps，整体审计继续。

**当前独立复审（2026-10-05，block ordering与合同修复）**：[28项报告](reviews/20261005-block-ordering-and-contract-receipts.md)核Package4/4、uaccess6/6、import profile3/3、retirement3/3及2ecd60b6 ordering5/5原收据。只读冻结/六项目strict；实际汇编与设备读写/reset由实施方运行，Flush推断/原完整工件留存与正式门RC1、外部TERM/无Ready-SRST限制不抹平。Root只更新审计导航，普通登录/shell/app-deps未因此完成；UART接点归原C6旧断言覆盖，整体OS审计继续。

**当前独立因果对照与修复收据（2026-10-04）**：[18项报告](reviews/20261004-secondary-block-causal-controls.md)三轮新QEMU补原二进制B往返后block2144复现、ready恢复仍失败、A迟到完成后错误offset重试。两次隔离RV64/两strict，三runner外部TERM/143，无修复或双SRST通过；原B4项未勾、最小修复仍待裁定，LB17沿C6/C7。82821d3d assembler4/4、a84ad953 DMA5/5、150fe892 stack docs2/2收据静态已核，未重跑peer验收；三个stopped-child宿主控制无新finding。正式登录/shell/app-deps与D124边界不变。

**当前独立追查（2026-10-04，A/B块读与修复收据）**：[12项QEMU追查](reviews/20261004-secondary-workspace-block-live.md)从8a3beea隔离构建，B cmp/hello成功后切回A block2143失败；两诊断确认poll耗尽、A套B偏移和PFN重装后status0，原B2144因果仍待收敛。五轮含一个旧日志排除案例，均外部TERM/runner143，无整链通过。原B分流4项保持未完，旧LB17归C6/C7；1d14d071 wait与c3810d8a H codec各4/4实施收据静态已核，Root未重跑其host/RV64/guest，不代签C5登录/app-deps。

**当前修复收据（2026-10-04，Native入口bridge）**：e233ad15已完成原提案4/4，原bridge改为unsafe并承接一次性入口及StartupData映射寿命合同，symbol/C ABI/寄存器不变。实施收据记录2个类型案例、15原runtime-native tests、2个RV64 consumer链接、11个系统服务目标编译及专属缓存清理；Root静态核代码与收据，未重跑这些命令。原20项审计及3 metadata观察保持修复前历史快照；无真实StartCommit/guest或普通登录/shell/app-deps验收。

**当前修复收据与分流（2026-10-04，HPA/RTT/B块读）**：镜像布局f571914b为4/5，A NORMAL退出0、A/B MM/IP启动已验，1.4完整guest收口仍待H结果和B数据面；原RTT fc16f68b为5/5，仅原23host/RV64层证据。B扇区2144/cmp失败另立`legacy-secondary-workspace-block-regression`四项待办，[8项复核](reviews/20261004-secondary-workspace-block.md)只确认转引收据与transfer错误分支，未确认根因。11定位后冻结输入/2strict、0新tests/build/guest，不为C5登录/shell/app-deps或D124替代验收加legacy升级旁路。

**当前独立复审（2026-10-04，H结果载荷）**：[16项报告](reviews/20261004-net-result-payload.md)确认40-byte Message仅有32-byte payload，原app第七字段和PM offset32读取超界。`legacy-net-result-payload-integrity` P2/4unchecked；原RTT5/5与host/cross证据保持。20前采输入（4源不变、8foreign文档快照）/10摘录/7host观察（4错误现状、3局部模型）/2strict/peer历史QEMU日志，0本轮Cargo/RV64/new guest；已有HPA修复f571914b之后仍需该H结果修复和独立B读盘收口，普通C5/M1登录/shell/app-deps不由retained POC签署。

**当前独立复审（2026-10-04，Native入口bridge）**：[20项报告](reviews/20261004-native-entry-bridge.md)确认宏生成safe bridge允许同模块Rust直接调用或取得safe函数指针，原unsafe raw parser所需映射/寿命前提未在调用类型表达。独立P2 `native-entry-bridge-rust-safety-boundary` 4unchecked，不混原raw trap项目。1份源编译前冻结、31份后采清单（28同HEAD）/13consumer声明、metadata RC0/预期RC1/RC0、2strict；0runtime/unit tests/Cargo/RV64/guest，不签署普通登录/shell/app-deps或整机出口。

**当前独立复审（2026-10-04，装配器inactive消费者）**：[20项报告](reviews/20261004-assembler-inactive-consumers.md)确认移除清绑定后same-revision skip漏掉新图仍需的inactive消费者，独立P2、4unchecked；原37c7571b替换失效项目保持4/4完成。25冻结输入（24同HEAD、D40行不变的ADR工作区副本1）/19摘录/15、17、10原回归（共享10原tests）/6新观察/2strict；3个冷热差异及3控制，无Cargo/RV64/QEMU/ordinary launch，failed不重试仍保留。

**当前独立复审（2026-10-04，NORMAL wait终态）**：[20项报告](reviews/20261004-normal-harness-wait-result.md)核三层进程owner，确认自然child终态与USR1 wait值相同、迟到通知会再请求旧PID并改报124；独立P2、4unchecked。13冻结输入/4source、8原tests（7dynamic+1string）、6host观察、2strict；三个runner精确摘录含观察gate，没有完整runner/QEMU/guest/PID复用/误杀。原NORMAL项目4/5部分实施，SRST/provider准入只同步完成收据，整体OS审计继续。

**当前独立复审（2026-10-04，装配器替换消费者）**：[20项报告](reviews/20261004-assembler-replacement-consumers.md)中的消费者失效现由37c7571b实施、4项已勾；同键provider准入由b3dee3db实施、4项已勾。本次host/RV64收据为15/17/10项宿主回归与RV64服务构建；原743030de修复前审计未混作本次运行。未重跑guest；formal typed graph及C5 app/deps尚未验证。

**当前独立复审（2026-10-04，HS terminal退出）**：[18项报告](reviews/20261004-hs-terminal-rotation.md)确认的VERIFY Done重入已由d5b970eb修复，4项已勾；收据记10原sched+7host场景及RV64库。原6观察/2strict为历史审计，guest因boot产物/HPA未执行，不代签正式shutdown或C5。

**当前独立复审（2026-10-04，retained boot放置）**：[18项报告](reviews/20261004-legacy-boot-placement.md)按既有HPA项目5项tasks复核当前release kernel与准入/allocator边界。RW LOAD至0x855e5030，覆盖MM/IP；仅改flat loader不能消除BSS冲突。161输入/150 source-Cargo、95个构建前冻结的本地编译依赖保全；解析adapter的初次失败及修正均记录。该项目仍5项未实施，无新项目/源码修复、全部服务构建或QEMU；普通登录/shell/app-deps仍沿原consumer验收。

**当前独立复审（2026-10-04，RawStore执行器）**：[20项报告](reviews/20261004-raw-store-executor.md)补5.2/5.8/STORE-1/DEV-1提交序列与恢复分类；五个原函数体配真实ReceiptOnly plan执行7项host观察、25场景，两次共14次执行仅7个测试名。57个local编译依赖已冻结，最终94输入/79 source-Cargo及lock保护；确认Unavailable合同歧义，独立文档立项未实施。真实post-I/O Reply可达性、硬件/QEMU与普通登录/app-deps仍未验收，不改原tasks。

**当前独立审计（2026-10-04，物理账本）**：[18项报告](reviews/20261004-frame-ledger.md)补审MM-1/BOOT-1/DEV-1的原FrameLedger分配、失败原子性、typed lease、隔离和归还边界，未确认新缺陷。76份最终输入（66 source/Cargo）保护下20原tests+4宿主观察通过；初测后依据dep-info补收独立tests文件并复跑，48次执行仅24个不同测试名。wrapper/boot owner静态核，无新hardware/C5普通app/deps证据，不勾原任务。

**当前独立审计（2026-10-04，旧装配器增量）**：[原20项报告](reviews/20261004-legacy-assembler-reconciliation.md)确认的[旧效应撤销](../legacy-assembler-replacement-effect-teardown/proposal.md)与[传递移除](../legacy-assembler-transitive-withdrawal/proposal.md)已分别由de54b9ae/646e44e3实施，各4项已勾；原6观察/3strict与实施host/RV64收据分开。本次替换消费者复审另拆两个P2，见最新报告；原guest仍受独立boot overlap阻塞，普通app/deps沿C5。

**当前独立审计（2026-10-04，旧guest生命周期）**：[18项报告](reviews/20261004-legacy-guest-lifecycle.md)确认的[完整初始化](../legacy-guest-create-backing-initialization/proposal.md)由e953132b实施，5项已勾；[容量/销毁说明](../legacy-guest-lifecycle-contract-reconciliation/proposal.md)由caa22fa4同步，3项已勾；restart说明由6f91c5fb同步。原8项host观察/3strict与新实施收据分开，真实guest仍受独立HPA冲突阻塞，不授予正式scrub/Workspace/M1出口。

**当前独立审计（2026-10-04，旧G-stage拓扑）**：[16项报告](reviews/20261004-legacy-gstage-topology.md)确认的[中间表分离](../legacy-gstage-root-table-separation/proposal.md)已由7b8b6f71实施，5项已勾；实施host PTE/allocator与RV64库收据归原项目，原4项观察/2strict仍为历史审计，不代签guest翻译或正式C4。

**当前独立审计（2026-10-04，HS轮转/RPC）**：[22项报告](reviews/20261004-hs-rotation-rpc.md)核对S1/S2调度、跨hart请求槽和正式trap入口；新增[watchdog绕过idle-disarm的P2](../legacy-scheduler-idle-watchdog-eligibility/proposal.md)，5项未实施、产品未改。冻结59输入，10个原调度模块测试和6项host观察完成，2条strict通过；host使用mock邻接模块，0 Cargo/QEMU/硬件执行，不代签M1多hart或用户闭环。

**当前独立审计（2026-10-04，H/I/J/K）**：[剩余13片报告](reviews/20261004-m1-persistence-cutover.md)接续A–G的33片，按task/spec核完M1交接46片；正式runtime仍待实施，fork/tuple journal/受控关机/资源矩阵/C6–C7由原change承接。[旧NORMAL进程归属P2](../legacy-normal-harness-process-ownership/proposal.md)已由0951993b部分实施，原5项中4项已勾、guest task2.1保留未勾；收据记录8项隔离wrapper宿主测试，原run.sh缺boot ELF而preflight RC1、无QEMU argv/guest，HPA重叠独立待修。原162输入/6strict/2mock为历史审计，本次只同步收据导航；当前profile P1沿原项目，整体OS审计继续。

**当前启动链复验（2026-10-04）**：当前官方formal门在十一根构建后的checked profile比较处RC1；两份原生成器候选字节相同，五角色17个digest字段变化，见[12项报告](reviews/20261004-current-boot-revalidation.md)。已立[整代工件同步项目](../formal-profile-artifact-reconciliation/proposal.md)，5项task未实施；产品profile未改。631输入无漂移，3525次配置化host测试执行通过/7ignored，原15项verdict通过；29工件/496depfiles/308本地路径归档，专属1793003996-byte Cargo缓存已清。未生成签名raw或运行QEMU；旧C4出口仍属旧链，当前工件freshness与登录/shell/app/deps继续按各自门验收。

**当前独立审计（2026-10-04，assembler preparation）**：按task5.5/ASM-1核15项，见[报告](reviews/20261004-assembler-prepare.md)。39项原host tests（prepare6/preparation10/raw20/durable3）、2条strict通过；317输入/10 path crates，53depfiles/164本地路径保全，专属123,603,089-byte Cargo缓存已清。durable原17 Write/Flush事件形成36快照观察，不计为guest或额外tests。当前文档否认已保全原C4出口的一段追加[既有phase项目](../phase-current-evidence-reconciliation/proposal.md)；仅提案扩展，原task/正文/产品不改，普通用户激活仍未由preparation代签。

**当前独立审计（2026-10-04，Native recipe）**：按task4.2、NATIVE-1/ASM-1和C5 F2/F5核16项，见[报告](reviews/20261004-native-recipe.md)。6项原host recipe tests、2条strict通过；318输入/10 path crates冻结，52实际depfiles的137本地路径全部保全，专属114,359,812-byte Cargo缓存已清。没有新增提案、产品/原task修改或guest运行；kernel stack文档副本归既有修正任务，MM实际安装/seal、Entry与actual deps执行仍未由host物化代签。

**当前独立审计（2026-10-04，正式对象转移/观察边界）**：按IPC-1/AUTH-1、InitialHandle与C5 F1/F2核18项，见[报告](reviews/20261004-formal-transfer-boundary.md)。当前formal零附件/唯一真实bulk Buffer及MM exact结果门守住本表Invocation观察边界；generic helper范围不误判为当前可达缺陷。5项唯一原host测试（补充输入后复跑）与2条strict通过，338基础+40外部include资产/12 path crates保全，专属386,763,180-byte Cargo缓存已清理；无新增提案、产品/原任务修改或guest证据。C5普通launch新增入口必须重验observer/result归属，登录/shell/app-deps仍按原切片。

**当前独立审计（2026-10-04，保留服务私有IPC）**：按原task J/D48、D43与C5 F3–F5/C7 K1核20项，见[报告](reviews/20261004-retained-private-ipc.md)。确认assembler请求参数跨普通checkout等待，recv_reply重借同RECV，立[独立修正](../legacy-assembler-request-borrow-lifetime/proposal.md)，4项未实施。VFS同类问题归原项目；store/blk独立槽、PM owned消息不误报。6条strict通过，无Rust构建/tests/QEMU、产品或原任务改动，不代签登录/shell/app-deps；整体OS审计继续。

**当前独立复审（2026-10-04，旧网络DMA参数）**：[原18条接缝审计](reviews/20261004-net-dma-retention.md)保留当时未提交helper/RV64证据；后续a84ad953原5/5与反向首次切换guest已由[新收据复核](reviews/20261004-secondary-block-causal-controls.md)静态核对。GO/descriptor/QueuePFN/8帧echo按原实施收据成立，临时反转标准runner返回1；Root未重跑peer验收，不代签NET-1/M1。

**当前独立复审（2026-10-04，初始栈绑定）**：按[原修正项](../start-stack-binding-integrity/proposal.md)逐项核19条接缝，见[报告](reviews/20261004-start-stack-binding.md)。冻结未提交lifecycle修正的123项原host tests、RV64 library与正式kernel-only ELF build、2条strict均通过；原5tasks仍unchecked，本轮未确认新finding、未改实现或phase。未执行签名/QEMU，不代签登录、shell或`/app`/`/deps`；整体OS审计继续。

**当前独立审计（2026-10-04，VFS私有IPC）**：18项原task/spec接缝见[报告](reviews/20261004-vfs-private-ipc.md)。确认保留VFS的请求Message参数跨嵌套shutdown与RECV独占重借用冲突，立[限定修正](../legacy-vfs-request-borrow-lifetime/proposal.md)，四项任务未实施。7条strict成功、初次缺metadata拒绝保留；无Rust编译/tests/QEMU，不代签C5 VFS/in-flight关闭或/app/deps。整体OS审计继续。

**当前独立复审（2026-10-04，Boot cleanup / M1收尾）**：按task/spec核对25项，见[报告](reviews/20261004-boot-cleanup-m1-tail.md)。9fb内容前正式cleanup修复经20项原host tests、6条strict复验；H/I/J/K十三片仍设计交接，无整机fork/关机/资源矩阵/生产切换证据。未确认新缺陷，未改实现或原任务勾选；整体OS审计继续。

**当前独立复审（2026-10-04，lore分支根恢复）**：按root/rollback合同核对12项，见[报告](reviews/20261004-lore-branch-root.md)。d18的main/s1重建选择缺陷沿既有项目由c27修正；锁定原依赖版本的host恢复、继续写入及三处读失败观察通过，guest IPC/durable/多客户端不代签。6条strict通过，整体OS审计继续。

**当前独立审计（2026-10-04，M1登录/app-deps主链）**：按A/B/BP/C/D/E/F/G的33个实施切片核对合同、当前consumer和提交边界，见[逐项报告](reviews/20261004-m1-login-app-chain.md)。C4历史启动不代签当前工作树，C5设计勾选不表示runtime完成；主链缺口沿原change实施，本轮无新finding/proposal。9条严格OpenSpec验证RC0，0编译/原Rust测试/QEMU；整体OS审计继续。

**当前独立审计（2026-10-04，Formal trap汇编）**：[报告与证据](reviews/20261004-formal-trap.md)补查20项正式入口/frame/CSR/continuation接缝。19个输入在7条命令执行前后保持；一个隔离S/U裸机QEMU fixture实际执行原汇编并验证31 GPR往返、四result槽与CSR/栈断言，未运行原Rust tests。替代Rust桩、fixture offsets及4KiB栈不证明正式HS/VS、authority或256KiB预算；未确认新缺陷，不改实现/task，不代签登录/shell/app/deps。

**当前独立审计（2026-10-04，纯布局机制）**：[报告与证据](reviews/20261004-layout-core.md)补查18项layout-core及boot/MM静态消费边界。9项唯一原tests一次通过，23条纯数值原库观察另计；716项冻结输入执行前后保持。未确认新缺陷，不增加权威实体或修复项目，不改实现、任务勾选，也不代签启动后登录/shell/普通应用及/app/deps。

**当前独立审计（2026-10-04，保留legacy块驱动）**：补查20项FS-BLK/D124条款。[报告与证据](reviews/20261004-legacy-block.md)保全4项唯一原tests一次通过、两份metadata consumer、10条owned-memory观察及冻结原库RV64汇编。确认safe地址、完成关联、屏障顺序及失败后状态四组P2，按D124归已有C6 J3/C7 K1候选退役输入；不是已完成删除manifest，不新增旧驱动升级/兼容层。729个输入执行前后保持，后续共享源码变化另记；未改OS实现、C5/C6/C7任务勾选或验收登录/shell/普通/app/deps。

**当前独立审计（2026-10-04，fs全局状态）**：在原VFS审计后补查16项FS-VFS/FS-RAM所有权条款。[报告与证据](reviews/20261004-filesystem-state.md)确认公开safe global/registry未表达线程和借用owner，统一立[实例状态修正](../filesystem-instance-state-ownership/proposal.md)，PROPOSED、4项任务未实施。15项唯一原串行tests一次通过，3份metadata接受与1份预期拒绝均未执行函数；727个输入、34项并行设计和19个实际本地编译路径已核对。优先删除未消费注册支架并使用原RamFs实例，不新增registry/authority；未改OS实现、原tasks或C5 apply，不代签guest/普通登录、shell及/app/deps。

**当前独立审计（2026-10-04，保留命令前端）**：按原M1/M2、Shell-app、ENV/PIPE/HIST与当前C5分期核对27项。[报告及原证据](reviews/20261004-command-frontend.md)保全51项原host pass、两份仅编译见证、12条原补全helper及4条PM安全假内存观察。safe裸地址读取、PM终止符容量、补全集合/候选容量各自立项，共10项未实施任务。源码/权威正文/原tasks未改，719输入与34foreign保全，专属缓存已清理；不代签guest、登录/shell/普通/app/deps或打开C5 apply。

**当前独立审计（2026-10-04，宿主启动与存储产物）**：按DEV-1/BOOT-1、RawStore formatter、provenance producer与原tasks核对26项。[报告及原证据](reviews/20261004-artifact-publication.md)保全28项既有host pass、6项原helper文件系统与9项原CLI观察。standalone formatter的UTF-8 store-id边界panic已立[限定P2修正](../raw-store-cli-input-validation/proposal.md)；无日期构建指南漂移补入原phase状态同步项。两项均PROPOSED未实施，OS实现/权威正文/原tasks未改；专属缓存清理，不代签fsync/unlink故障、掉电、正式十一根重建、QEMU或C5登录/shell/普通/app/deps。

**当前独立审计（2026-10-03，Native客户端trap边界）**：按tasks2.2/2.3/5.3与NATIVE-1核对26项。[报告与证据](reviews/20261003-native-client.md)确认raw invoke的safe API未表达Rust对象寿命/别名义务，已立[限定P2修正](../native-trap-rust-safety-boundary/proposal.md)，PROPOSED未实施。54项原host tests通过，两个构造器函数只编译未执行；E0514编译失败与同compiler补跑保全，不代签guest访存、kernel授权绕过或完整Native支持。未改OS实现/原tasks/权威正文，独占缓存已清理，C5 apply与登录/shell/普通/app/deps运行门不变。

**当前独立复审（2026-10-05，Native trap Rust执行边界）**：按4b970a93原五项task与26个Rust修改路径核21项。[报告及证据](reviews/20261005-native-trap-safety-recheck.md)核原54/54身份、302次/287唯一host、四个target编译控制和十一SYSTEM根加probe共十二个RV64 ELF；raw unsafe已生效，但AnonymousMemory安全poll的mapping/lifetime证明不足，原change的[R1–R4](../native-trap-rust-safety-boundary/followups/20261005-anonymous-memory-execution-contract.md)继续OPEN。冻结c802共571个repository输入，首次漏公开fixture失败及补跑保全；不改生产/原checkbox/foreign正文，不代签profile、全formal、签名、guest或登录/shell/普通app/deps。

**当前独立审计（2026-10-03，Native notes/profile/provenance）**：按tasks4.2/4.3、5.3及接口核对26项。[逐项报告与原始证据](reviews/20261003-native-provenance.md)未确认新的实现缺陷；来源证明当前machine digest v4/v5域与corpus状态漂移补入原Native接口同步提案，仍PROPOSED未实施。33项唯一既有host tests通过，38个非harness package tuple与根锁一致；原配置失败/feature零匹配保全，不以局部host准入代签publication、ordinary launch、登录/shell或/app/deps运行。OS实现、原任务与权威正文未改，C5 apply不变。

**当前独立审计（2026-10-03，Boot ELF）**：按BOOT-1、tasks2.2/5.8与D126/boot-bundle/kernel-bootstrap核对26项。[逐项报告与原始证据](reviews/20261003-boot-elf.md)确认分配前有界准入及formal入口aligned bounds两个P2，分别PROPOSED未实施；Root当前ABI数字补入原文档同步项目。49项唯一既有host tests通过、1项真实ELF ignored，13条原producer/allocator观察保全；入口补零来源仅记policy待明确，不混入确认修复。未改OS实现、原tasks或权威正文，无QEMU/签名/普通用户运行，C5 apply不变。

**当前独立审计（2026-10-03，D121平台清单）**：按DEV-1/MM-1/BOOT-1接缝核对28项。[报告与证据](reviews/20261003-platform-inventory.md)确认DTB严格准入、相邻RAM联集保留区、拓扑/IRQ节点保留及MMIO owner隔离四组P2，均PROPOSED未实施。21项既有host tests与22条真实parser/pure-ledger观察；真实QEMU DTB仅导出/解析，不代签OS启动或C6资源矩阵。未改OS实现、原tasks或权威正文，C5 apply不变。

**当前独立审计（2026-10-03，lore-store）**：按E1/E2/FS与STORE-1退役边界核对26项。[报告与证据](reviews/20261003-lore-store.md)确认根身份、rollback发布顺序、树namespace及旧磁盘准入四项P2，分别PROPOSED未实施。16项既有tests一次通过，14个真实rlib观察仅证明retained库；初次并行plan更新中止与后续执行分开保全，旧DiskBackend不回生产。未改OS实现/原tasks/权威正文，正式VFS/RawStore与普通/app/deps及C5 apply门不变。

**当前独立审计状态同步（2026-10-03，workspace）**：动态槽选择旧路径修复已由3651d034实施、5/5项完成；该收据仅覆盖保留槽以外的旧 `workspace.rs` 选择路径，不建立正式 WorkspaceCreatePermit、focus 或 membership。散帧/连续前缀修复已由6b32b204实现宿主闭环、4/5项完成，1.4真实guest映射与回收仍因缺boot ELF及kernel PT_LOAD/BSS与固定service HPA重叠未验收；restart说明同步由6f91c5fb完成5/5，仅文档/注释。原[workspace审计](reviews/20261003-workspace-focus-membership.md)的16项shared tests与8项host模型观察是修复前审计，不计作本次重跑。正式MM gateway/all-hart、formal/M1、真实guest和普通app/deps仍未验收。

**当前独立审计（2026-10-03，网络）**：按NET-1、IPC/Device/SyncPolicy及M1范围核对26项。[报告与证据](reviews/20261003-network-channel.md)确认RX完成完整性、TX超时custody、virtqueue发布/通知、旧服务DMA状态保存及RTT真实关联五项P2，分别立独立提案，PROPOSED、未实施。17项唯一既有host tests通过；最终14条观察=13条未修改net rlib方法+1条source-derived初始化序列，不是guest/NIC流量。首次compiler不匹配与固定RUSTC补跑分开保全；两专属Cargo缓存共14248KiB和observer binary已清理。19项源码/Cargo与5项最初工作树设计输入在执行期间保持；并行M1设计不暂存，NET-1后置、C5 apply及普通/app/deps门不变。

**当前独立审计（2026-10-03，VFS/Environment）**：按VFS-1–4、ENV-1与C5 E1–E4核对27项。[报告与证据](reviews/20261003-vfs-environment.md)确认RamFS live引用跨unlink/slot复用偷换对象、FileOps u64 offset缩窄错误写入，另确认FAT可见目录offset错位，分别立[生命周期保留](../ramfs-live-inode-retention/proposal.md)、[完整offset](../ramfs-file-offset-integrity/proposal.md)与[可见目录offset](../fat-directory-visible-offset/proposal.md)，PROPOSED、未实施。27项唯一既有host tests通过，另5项StartupData声明未运行；首轮10项+补充5项fs/fatfs真实rlib观察只证明旧backend，FAT path-reopen仍归原C5 E2迁移。24项源码/Cargo输入保持，两专属缓存共165724KiB及两个observer binary已清理；未改OS实现或原tasks，D139并行设计已冻结为输入而未暂存，不开放formal VFS/Env或C5 apply。

**当前独立审计（2026-10-03，WASM runtime）**：按WASM-1、D46→D91/D92、双轨格式与FINAL-1核对22项。[报告与证据](reviews/20261003-wasm-runtime.md)确认旧MVP两个signed division对MIN/-1返回Ok(5)、独立engine应trap，另立[限定P2修正](../wasm-signed-division-semantics/proposal.md)，尚未实施。5项唯一既有host tests通过；metadata首次CLI参数错误RC1/0项与正确补跑分开，8个有效模块仅核对trap/return分类。runtime-wasm占位、WASM-1 TODO/M1后置和正式Core/Component门保持；两专属Cargo缓存及observer binary已清理，没有新guest、Native普通应用或C5 apply证据。

**当前独立审计（2026-10-03，IPC生命周期）**：按IPC-1、AUTH-1/LIFE-1接缝与IPC正文核对28项，未确认新的实现缺陷；同因旧现在时扩展既有Capability证据同步提案，未改权威正文。[报告与证据](reviews/20261003-ipc-lifecycle.md)区分正式bounded Receive整批事务、generic Blocking/Send机制、Reply/Cancel/deadline终局和one-shot结果交付。53条exact host命令各通过1项唯一测试，另19项声明未运行；原始106份日志保全、专属755,004KiB Cargo缓存已清理，没有新guest/QEMU证据，长期task与C5 apply状态不变。

**当前独立审计（2026-10-03，Power / shutdown）**：按POWER-1/2/3、tasks6.1–6.3、D99及最新D136/D138核对24项。正式受权poweroff/reboot、全机关闭准入与持久关闭尚未实现，既有C5 orderly-shutdown覆盖，无新缺陷另立项。[报告与证据](reviews/20261003-power-shutdown.md)沿真实handoff追踪formal HS未知扩展拒绝，区分旧POC SRST、D90后的WFI、启动Open/RecoverOpen与staging Close。盘上Clean只证明必要数据关闭持久完成，末尾维护可失；不新增reset witness或无限追写门。5项相邻声明未运行，没有Cargo/guest/签名和缓存；最小保证已确认，停止依赖/wire/预算仍待工程设计，C5 apply未开。

**当前独立审计（2026-10-03，Persistent RawStore）**：按STORE-1、task2.5/5.1/5.2/5.8与RawStore架构/格式核对27项，未确认新的实现缺陷；[当前证据](../raw-store-current-evidence-reconciliation/proposal.md)、[segment代际时机](../raw-store-segment-generation-contract-reconciliation/proposal.md)、[Receipt准入I/O边界](../raw-store-receipt-admission-order-contract-reconciliation/proposal.md)分别PROPOSED未实施。六组101项host tests通过，正式bin仅静态核对两Flush/owner/Ready链；完整[报告与证据](reviews/20261003-persistent-raw-store.md)分开原C3/C4 guest与本轮host结果。未改Rust/权威规格/ABI/预算/lock/task勾选，专属缓存650112KiB已清理，不代签Grow/Close/GC、普通登录/shell/app/deps或C5 apply；并行设计增量不整体入库。

**当前独立审计（2026-10-03，Block数据面）**：按DEV-1、tasks 2.1/2.2/2.3/2.4/2.8/5.2/5.8与Device/D123/D124/RawStore合同核对24项。确认[DMA发布到MMIO通知顺序缺口](../block-dma-mmio-ordering-integrity/proposal.md)，PROPOSED、未实施；post-I/O Buffer复核疑点缺正式成功Reply/RawStore恢复可达性，不混入项目。8组实际host命令34项通过（27主范围+7辅助）；原33声明保留，第8组多1项formal_runtime helper单独对账。简化RV64 Release/volatile序列编译RC0，只说明lowering，非正式ScriptOS block ELF/guest/乱序复现。[完整报告与证据](reviews/20261003-block-data-plane.md)保存输入SHA、原日志、编号源码、选择差异与cleanup。专属Cargo缓存926064KiB已清理；未改Rust/ABI/预算/锁文件/权威正文/原tasks勾选，未签名或QEMU，不开放C5 apply，保留并行M1设计。

**当前独立审计（2026-10-03，Audit collection）**：按AUDIT-1、tasks 2.6/2.7/2.8/5.8与D131、audit-record、Native v10.0继承的v9.1 typed stream核对25项。未确认新实现缺陷；[record当前接线/证据说明同步](../audit-record-current-evidence-reconciliation/proposal.md)已由abc14faa实施，4项已勾；本次仅按文档收据同步导航，没有重跑typed Audit或guest。32条既有host命令42项通过（codec/helper14、arena/ledger机制27、capability1），6项既有Wait/uaccess overlap不运行；bin host空main不算collector验证。[报告与证据](reviews/20261003-audit-collection.md)区分新host结果、静态formal copyout/activation与引用原C4故障对账。累计2048×656=328页，Drain不返还全代额度，Audit死亡不阻塞独立D90预留。专属934548KiB Cargo缓存已清理；未改主线Rust/原规格/原task勾选，未重新签名/QEMU；C5 durable/self-accounting及登录/shell/普通 `/app`/`/deps`门保持独立，不并入并行M1设计。


**当前独立审计（2026-10-03，Device/IRQ/DMA）**：按DEV-1、tasks 2.1/2.2/2.3/2.4与Device/D121/D124/IRQ规格核对22项。确认[DMA binding key代内约束缺口](../dma-binding-key-generation-integrity/proposal.md)，PROPOSED、未实施；IRQ active external抢占文字同因补入[原scheduler同步项](../scheduler-readiness-preemption-contract/proposal.md)。五条主线host命令73项通过，另1项隔离错误现状观察确认first key55后第二pin接受55/54；未第二次HS bind，未证明C4多pin/普通用户可达。53项HiveBase声明因host架构编译阻挡未执行，明确stable工具链的RV64 cross check通过不算tests。完整[报告与证据](reviews/20261003-device-irq-dma.md)保留初次编译失败、工具链重试、parser correction及Git输入；两个owned Cargo target共1,577,204KiB已清理。主线Rust/ABI/预算/权威正文/原tasks勾选与C5 apply未改，未跑签名/QEMU；并行M1设计保留。

**当前独立审计（2026-10-03，标准流、terminal与pipeline）**：按STREAM-1/TERM-1/SHELL-1与M1第8项逐项核对20条，未确认新的实现缺陷。现有ByteSource/ByteSink tags、EntryContract和InitialCapabilityBindings仅固定静态输入；正式ByteChannel数据面、credit/EOF/BrokenStream、trusted TerminalSession/ControllerReady与ordinary并发pipeline仍归已有[C5 stream](../c5-stream-terminal-foundation/tasks.md)/[shell](../c5-native-shell-experience/tasks.md)后续门。新跑shared两条命令共16项codec tests通过，8项packaging checks复用上一轮且source/fixture相同，不计作本轮执行。完整[报告与证据](reviews/20261003-stream-terminal.md)区分AuditStream、legacy交互与M1单seat/session，不将后置FOCUS变为前置；owned Cargo target清理前76856KiB，已删除。未改Rust/ABI/原tasks勾选、normative正文或C5 apply；并行M1设计保留。

**当前独立审计（2026-10-03，Entropy/RNG）**：按RNG-1、tasks 2.2/2.7g/5.4/5.7/5.8/6和RandomInterface逐项核对22条。确认[生产quality拒绝分类偏差](../entropy-random-quality-rejection-contract/proposal.md)与[Random§9当前D90证据过期](../random-secret-reclaim-evidence-reconciliation/proposal.md)，分别PROPOSED、未实施。六条实际命令共40项通过（24core、5codec、6Entropy helper、1source assertion、4transport helper）；包括3项既有KAT，不证明approved源熵或NIST/FIPS认证。完整[报告与证据](reviews/20261003-entropy-rng.md)记录原日志、25份Git输入、typed scrub/current文档对照和可达性限制。专属Cargo缓存451272KiB已清理；未改Rust/ABI/预算/权威正文/原task勾选，未运行签名/QEMU或普通用户consumer，不开放C5 apply；并行M1改动保留。

**当前独立审计（2026-10-03，Formal调度、计时与idle）**：按CORE-1/WAIT-1、Thread/time §2.21.2/2.21.7/2.21.8逐项核对18项，没有确认新的实现缺陷。28条exact命令各选中并通过1项，分类为21项host状态fixture、2项helper、5项source/assembly字符串断言。正文未交代临时§389既有用户选择的受限readiness preemption，已立[限定文档同步项](../scheduler-readiness-preemption-contract/proposal.md)；当前formal预算的C3/C4副本补入[既有stack同步项](../kernel-stack-fact-reconciliation/proposal.md)。两项均PROPOSED、未实施。完整[报告与证据](reviews/20261003-scheduler-time.md)保留原输出、Git输入、选择历史及任务快照；owned Cargo target清理前772160KiB，已删除。host测试不代签guest CSR/WFI/SMP、运行期timer/CPU quota抢占或普通用户登录/shell/`/app`/`/deps`。权威正文、原task勾选与C5 apply不变，并行M1设计改动排除本轮提交。

2026-10-03设计进展：用户确认[D132本机每SoS实例PM/MM/Audit](../../../docs/decisions/D132-local-sos-authority.md)及[D133持久CoW原则](../../../docs/decisions/D133-storage-cow-principle.md)。权威正文与ADR已同步；本机bootstrap/assembler交接、D1持久Audit、D4 clone对象/回收范围及D5关机保证仍为设计门，生产apply未开。

D1后续确认：[D136](../../../docs/decisions/D136-bounded-asynchronous-audit.md)接受普通业务先成功、审计异步持久及断电有界丢失；容量压力先暂停新业务。按实验性OS最小闭环推进，详细批次/额度接口与有限预算继续设计，不以旧草案的全部精细机制作为实施要求。此确认不打开生产apply，也不代替D5关机裁决。

D4/D5后续确认：[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)将当前操作正式命名fork，默认父本一致、独立可写持久恢复；clone留给未来。M1静止快照、rollback干净启动，物理回收后置。[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)固定必要数据关闭及选定审计持久边界，最终维护尾部可失；D135补充默认服务故障停受影响依赖/保留诊断/显式恢复，无自动重启循环。本轮用户范围选择已完成，下一步收敛最小工程合同与逐片交付说明，生产apply未开。


同日D3新增[服务启动蓝图提案](../c5-service-startup-blueprint/proposal.md)。[D134](../../../docs/decisions/D134-startup-blueprint-switch-boundary.md)确认下一次启动替换，[D135](../../../docs/decisions/D135-staged-startup-blueprints.md)确认基础资源Ready即OS已启动、D3负责其后系统服务。目标roster不能继承C4全部roots，须逐项迁移；D128安全顺序保留，原发布者/循环部署重新设计。基础闭包、精确入口/部署与配置持久合同仍待定，生产apply未开。

随后用户确认：workspace就绪蓝图末项启动可替换加载器，加载器依据系统存储配置执行有权用户可改造的上层图；各实现自定格式，OS只固定启动/能力/生命周期接口。最小交接即末项完成，不等整图验证/服务Ready；坏配置停图，保留诊断和上一份可用配置，由明确选择决定下次恢复，不自动回退。已同步D135及正文，后续合同见[D3定稿及实施交接](../c5-service-startup-blueprint/implementation-plan.md)。

本轮用户接受四项建议：受限/只读/绑定本次版本的最小配置入口先就绪，默认加载器独立常驻，必需目标全部达成后记录可用并保留匹配loader/config/包引用，M1采用服务级编排与typed登录内部流程。已补充后续agent合同检查表与验证切片；精确存储/权限/入口/停止/恢复仍需闭合，D1/D4/D5不由本次确认扩展，生产apply未开。

任务状态只使用五种值：

| 状态 | 含义 |
|---|---|
| `TODO` | 尚未开始，或只有旧 POC 证据 |
| `ACTIVE` | 属于当前唯一 ActiveBatch、正在共同形成同一个不可拆 runtime 边界；不允许出现未列入该 batch 的第二条活跃主线 |
| `IMPLEMENTED` | 代码路径已经实现，但还没有完成该任务要求的全部运行/故障证据 |
| `VERIFIED` | 所有验收门通过，旧路径已删除，文档和状态表已回填 |
| `BLOCKED` | 架构输入或外部条件确实缺失；必须写明证据，不能用来代替困难实现 |

当前唯一`ActiveBatch = C5-FIRST-USER-ACTIVATION`，设计交接已完成，有限实施沿原切片推进；C3、C4历史phase exit已达。C4审计修复与补验收的最终clean-checkout gate、signed input新盘/同盘重启、两个真实consumer及故障对账见[C4出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)，完整日志已在Git归档。这些是其exact输入的历史出口，不是当前工作树正式全门或guest复验。

C4 exit不代表长期task `VERIFIED`、C5、C7或M1完成。旧POC整体删除仍在C7/M1。当前C5架构与实施交接已完成：D132–D138业务范围及[D139运行组成](../../../docs/decisions/D139-m1-runtime-composition.md)已固定，Audit闭合前缀/额度、分阶段seed/单assembler、配置单writer、Terminal登录、CoW/fork选择和停止依赖不再待用户裁决。[M1总计划](m1-e2e-plan.md)及[46切片交接](m1-implementation-handoff.md)覆盖12个change。A1 local window/typed wire有限实施已由2c4ec4dc及独立复审确认；A2 SYSTEM有限首批/重启合同已验收，NORMAL持久通道归B3；C1局部机制已获host复审，四源码与实施收据随后独立提交。A3–A5、C1生产接线、B1/B2与普通启动等继续按前置产出唯一wire、真实预算和consumer。D130首个普通长作用域ReadBorrowed的实际live-owner验收等审计门仍须在相应consumer前关闭；host/guest/C6/C7不因设计交付勾选，当前正式全门的真实余债拒绝结果保留。

**默认loader参考取舍（2026-10-03，后续澄清）**：用户明确zinit不契合或需大规模改造时仅参考，不必直接使用。[固定源码评估](../c5-service-startup-blueprint/zinit-reuse.md)显示较多宿主接口耦合，当前以设计参考为主，取消BP1最小移植验证和BP3必须使用上游核心的前置；仅独立、少量适配且有净收益的代码可选复用。仍为46切片，D139合同不变，无vendor、目标编译或运行兼容结论。

当前实现事实：Package Entry 的 MMNativeHeap scratch 在 Ready 前核全历史成功闭包与当前 catalog/current trust；assembler preparation 的 heap 在 Ready 前 dealloc/decommit/release。正常消费者与 all-Ready 后 assembler 退出均有直接 Native 证据；该事实不授予用户激活。

**M1端到端设计交接（2026-10-03后续收敛）**：[总计划](m1-e2e-plan.md)、[裁决记录](m1-architecture-decisions.md)和[46切片](m1-implementation-handoff.md)已覆盖D111十二项。12个change逐项给出文件入口、前置、提交/失败/恢复与验收；D139同步权威工程合同。具体wire/真实工件预算属于首个适用实施切片，尚未执行。本页早期“范围/工程语义待定”日志仅保留讨论时事实，当前状态以§2本段和tasks §6为准；不重开C3/C4，不冒充登录/shell或M1已实现。

**当前独立审计（2026-10-03，依赖与Native装配）**：按tasks 4.1/4.2与Native ELF/静态LoadPlan逐项核对18项，未确认新的实现缺陷。[逐项报告与证据](reviews/20261003-dependency-native-load.md)保全两条实际命令、五个binary的102项既有host tests、35个Git输入及69个静态引用fixture。provider1/provider2的1.0.0/1.0.1替代选择不等于双版本同时运行；双import/variant/重复节点与真实RuntimeCode环均为host内容证据。runner派生metadata更正保留原日志；567416KiB独占Cargo缓存已清理。当前Native launch/VFS的普通StartCommit、多版本与运行期`/app`/`/deps`任务继续沿既有C5门，本轮不新增提案或开放apply，C4出口不变。

**当前独立审计（2026-10-03，D90 completion）**：按退出/终结、D130-K和typed Close逐项核对14项，确认target finalization提前回收StartPermit，使仍持有的终态观察不能关闭，已立[限定修正项](../start-permit-terminal-observation-lifetime/proposal.md)，PROPOSED、未实施。[逐项报告与证据](reviews/20261003-d90-completion.md)保全9项既有host tests、1项走过typed freeze/D130/6页fixture scrub/final release的错误现状观察，以及初版编译失败。ACK前后Close均StalePermit；holder D90后续影响为静态核对，真实普通PM/DeathJournal/Native ACK接线沿既有C5 Native launch/shell项目，不重复立项。host证据不代签QEMU或用户启动，C4出口和C5 apply状态不变。

**当前独立审计（2026-10-03，SystemMemory请求身份）**：按tasks 5.1/5.2/5.8补查12项跨operation身份边界，确认Pinned DMA adapter未接入原MM请求高水位/受理事实，已立[限定修正项](../mm-pinned-dma-request-identity/proposal.md)，PROPOSED、未实施。[逐项报告与证据](reviews/20261003-mm-request-identity.md)保全13项既有host tests、一项三case错误现状观察、编译失败及摘要更正。观察限于MM authorization/decode/target；独立kernel三根fixture不代签完整MM binary、十一根C4或硬件。两个专属Cargo target共1270556KiB已清理；旧观察保留但本轮过滤，工作树继续受pinned保护。ordinary D90、完整用户启动及C5 apply另行验收。

**当前独立审计（2026-10-03，Ready后普通SYSTEM MM请求）**：按tasks 5.1/5.2/5.8与MM-2/DEV-1核对18项，确认换用新request id可再次发布同一bulk profile，已立[单次发布修正项](../bulk-profile-single-publication/proposal.md)，PROPOSED、未实施。[逐项报告与证据](reviews/20261003-mm-system-runtime.md)保存15项既有host tests、两项独立错误现状观察及全部零选/编译/额度拒绝记录。MM合法7页输入和kernel三根host夹具分别证明admission/publication缺口，不代签真实十一根C4、硬件或C5登录/shell/`/app`/`/deps`。本轮仅增审计与提案，保留并行M1架构文档；两个专属Cargo target共1820068KiB已清理，test-only工作树因pinned保护继续保留。

**当前独立审计（2026-10-03，MM四态与栈增长纯机制）**：按MM-2/PAGER-2核对18项region authority、checked记账、exact token、same-page coalescing与frontier提交点，确认候选Preserve/resident分账合计尚未验证时调用带expect的观察器，越界先panic而非OverCommitted，已立[限定修正项](../mm-commitment-candidate-overflow/proposal.md)，PROPOSED、未实施。14项原模块tests与1项kernel host闭环通过；debug/release各两个公开API错误现状观察不计入通过测试，未申请真实backing。完整[逐项报告与证据](reviews/20261003-mm-core.md)保全命令、harness/lock、原stderr及源码SHA；owned target清理前807764KiB，已删除。该纯机制尚未接入production trap/IPC，不代签MM-2/PAGER-2全量、C4启动或C5 apply/登录/shell/`/app`/`/deps`。

**当前独立审计（2026-10-03，Native host 路径）**：按 task 4.2、symbol/load recipe、source-bound LoadPlan 与 `/app`/`/deps` 静态描述逐项核对，确认版本 header/aux 边界表述冲突、Native 接口仍写 ABI 7/旧 host 状态、当前 C4 kernel 栈预算仍误写 C3 数字三个文档修正项目，已分别 [版本链立项](../native-version-chain-contract/proposal.md)、[接口状态立项](../native-interface-state-reconciliation/proposal.md)与 [预算事实立项](../kernel-stack-fact-reconciliation/proposal.md)。现有动态符号 8 项测试 RC=0，16 份真实 ELF 的 note 字节提取均为 ABI 10/Startup 2；正常正式 ELF anchors 为 stack 512KiB/live-token 496KiB/non-IPC 16KiB，独占 Cargo 缓存已清理。完整 [逐项报告与 Git 保全证据](reviews/20261003-native-load-path.md)不代签普通启动。本轮不改实现或 normative 正文，提案修正任务未实施，C5 唯一设计门与 apply 状态不变。

**当前独立审计（2026-10-03，Buffer custody 与 D130）**：按原 IPC/Buffer/lifecycle 与 tasks 5.2/5.8 的 bulk/D90 条款逐项核对，未确认新的实现修正。隔离复现确认 CustodyLatent 在首次 pager 激活前后两种安装顺序都可 capture/deliver fault；这只证明 fault admission，MM anonymous selector/正式安装桥/resident custody gate 仍独立校验，不能推导非法 PTE。复现及六个既有定向 host tests 最终通过；三个 D130 首次因未设置正式 host 栈配置而 RC=101，保留失败并按既有 `RUST_MIN_STACK=67108864` 复跑通过，不混同 guest 栈预算。完整[逐项报告及 Git 证据](reviews/20261003-buffer-custody-d130.md)保留命令、原日志、源码身份与隔离补丁；专属 Cargo 缓存已清理。主实现/权威正文未改，不新增修复提案或 apply 窗口，ordinary 共享 consumer 与 C5 用户激活门保持。

**当前独立审计（2026-10-03，WaitCore / Invocation / D90）**：逐项核对登记/二次 poll、deadline/cancel 单赢家、future-readiness、exact freeze 与 Invocation observation。确认 ordinary direct/batch 发布可从 MAX-1 进入 Terminal 保留序号 MAX，以及 ordinary exact ACK 可把合法 Terminal 的 level 清零，已立[机制修复项](../wait-terminal-snapshot-integrity/proposal.md)；WAIT-1 的过期现在时及恢复 repoll 与 exact winning-result 契约冲突另立[文档同步项](../wait-contract-evidence-reconciliation/proposal.md)。隔离 wait 模块 57 项 RC=0：55 个既有基线与两个断言错误现状的观察测试，不代表缺陷已修复；普通 MAX fixture 内部 seed 与 kernel-internal ACK 不证明公开用户可达。完整[逐项报告及原始证据](reviews/20261003-wait-core.md)保全命令、源码身份和测试补丁；独占 Cargo 缓存已清理。本轮未改主线 Rust/权威正文，两项 PROPOSED，不重开 C4 出口、不推进 C5 apply。

**当前独立审计（2026-10-03，Capability / IPC 授权链）**：按 AUTH-1 与原 IPC/lifecycle tasks 核对 ceiling 收窄、ClockEpoch、撤销重验、sealed caller、Move/Delegate/Borrow、slot generation 和 typed release，未确认新的实现缺陷。grant 截止 tick 可用与 operation 到期不同，不改比较符。49 个既有 host tests 与一个隔离 Borrow Duplicate 补验通过，首次因 no_std 夹具诊断行编译失败的 RC=101 原日志保留；补验只证明真实 HandleTable/helper 加 FakeObjects 范围，不代签 guest/完整 D70。IPC 无日期的旧切片陈述仍把 production 输入、Native VU 与 D90 写成缺失，另立[当前证据同步项](../capability-current-evidence-reconciliation/proposal.md)。完整[逐项报告及 Git 证据](reviews/20261003-capability-authority.md)保全两版补丁、命令和源码身份；专属 Cargo 缓存已清理。主线实现/权威正文不变，新项 PROPOSED；用户/DataGrant、AUTH-1 完整门和 C5 apply 状态不变。

**当前独立审计（2026-10-03，Native uaccess / copyout）**：按current identity/SATP、checked range、两页MappingRecord/resident/U权限、security class、fault marker/CSR及Receive/TakeResult/FaultReceive/AuditDrain分别核对，未确认新的实现缺陷。八条命令14项既有host tests通过，其中一项仅源码字符串断言，不能代签真实RISC-V访存fault/CSR恢复；caught invariant panic原日志保留。IPC的未限定480B permit总上限与AuditDrain专用656B、完整copy helper过期production不可达注释另立[限定同步项](../native-uaccess-contract-reconciliation/proposal.md)，不改generic gate或事务顺序。[逐项报告与Git证据](reviews/20261003-native-uaccess.md)保全命令/原日志/输入SHA；独占Cargo缓存已清理。本轮无主线实现/规范正文改动，新项PROPOSED，不重开C4、不推进C5 apply或普通用户启动。

**当前独立审计（2026-10-03，VM mapping / root / ASID）**：按 MM-1、tasks 2.3/2.4 和 D130 的 VM 机械部分核对 14 项条款，确认同根重复本地 table 使 detach 在清 PTE 后、shootdown 前 panic，以及跨 root 本地 table 共享使 detach/free 改动或释放 active peer 的 table。已立[限定拓扑预检项](../vm-local-table-topology-integrity/proposal.md)，状态 PROPOSED，修复未实施。60 项既有 host tests 与三项隔离当前行为观察通过；夹具直接改写 kernel-private non-leaf PTE，未证明普通用户或完整生产 D130 可达，RFENCE counter 不代表真实 ACK。[逐项报告及 Git 证据](reviews/20261003-vm-mapping.md)保全原日志、输入 SHA、两版纯 test patch；独占 Cargo target 已清理、review worktree 已归档，原 C4 fixture 保持。本轮不改主线 Rust/权威正文/预算，不代签 MM-1 全量或推进 C5 apply。

**当前独立审计（2026-10-03，FaultDispatch / PAGER-1）**：逐项核对18项key、capture/delivery、MAC/route/view epoch、匿名安装、终态freeze、pager death与D130条款，未确认新的实现缺陷。47项既有host tests最终通过；首轮两个BootKey filter模块名不匹配、一个边界属性行漏选均精确补跑，原清单/命令/日志及caught invariant panic保全。Memory Service仍称fault wire未开通/ABI7、模块顶部仍称不接production trap的过期状态，另立[限定证据同步项](../fault-current-evidence-reconciliation/proposal.md)，状态PROPOSED，未实施。完整[逐项报告及Git证据](reviews/20261003-fault-dispatch.md)区分状态机/真实host VM/publication、静态正式消费者与本轮未运行的RISC-V trap/copy/fence；独占Cargo target已清理。主线Rust/权威正文与预算保持，不代签PAGER-1全量，不重开C4或推进C5 apply/普通登录与`/app`/`/deps`启动。

**当前独立审计（2026-10-03，MM-2 / 匿名内存 operation journal）**：逐项核对18项三层准入、exact key/highwater、Unknown/absence、metadata/backing、Decommit关闭及mapped退款、空Virtual Release、ACK与D90条款，未确认新的实现缺陷。kernel41、MM45、HS43、共享codec13项既有host tests通过，共142项；HS harness直接引用当前journal/FrameLedger、使用测试data-plane，未执行实际aperture/G-stage/all-hart。Memory Service当前结语仍称匿名grants与十一根guard关闭，另立[限定状态同步项](../anonymous-current-evidence-reconciliation/proposal.md)，PROPOSED、未实施；Package/assembler受限C4接线不代签普通用户或完整H4。[逐项报告及Git证据](reviews/20261003-anonymous-operation.md)保全四命令、原日志/两版汇总、输入与任务片段SHA；两次专属Cargo target清理已确认。主线实现/权威正文/预算不变，不重开C4，不推进C5 apply/登录、shell及`/app`/`/deps`。

**当前独立审计（2026-10-03，MEM-HEAP-1 / Native heap frontend）**：逐项核对18项allocator/backing边界、exact selector、全范围empty预检、未知quarantine、same-ID replay、owned handle收尾、Release、有限driver与非递归OOM条款，未确认新的实现缺陷。mem39、runtime-native19、SYSTEM bootstrap11项既有host tests通过，共69；实际Package全局allocator与assembler Ready前exact Decommit/Release静态复核，原C4出口独立保留。README旧消费者及host大小另立[限定同步项](../native-heap-consumer-evidence-reconciliation/proposal.md)，M1/umbrella旧六根/十根当前phase投影另立[独立状态项](../phase-current-evidence-reconciliation/proposal.md)，均PROPOSED未实施。[逐项报告与Git证据](reviews/20261003-native-heap.md)保全三命令、原日志、物理测试集合、输入与MEM-HEAP-1任务片段SHA；专属target清理前495504KiB，已确认删除。本轮无主线实现/权威正文/预算或QEMU/RV64改动，不代签完整H3–H6、普通用户、C5或登录/shell/`/app`/`/deps`闭包。

**当前独立审计（2026-10-03，LIFE-1 / 普通启动事务）**：逐项核对20项Prepare/Stage/Commit/Close、exact coordinator、escrow/rollback、seal/PTE及production publication条款，确认初始Stack selector未核kind与pager/population，[栈绑定修正项](../start-stack-binding-integrity/proposal.md)PROPOSED；两项隔离host观察分别接受原Anonymous/FullyMapped/无guard的TLS record和ServicePager FullyMapped Stack，不能直接作正确性回归合入。原2026-08-31请求deadline等号债务仍未修，既有formal route在deadline=now成功三步，[独立机械项](../request-deadline-boundary-integrity/proposal.md)不改变grant ceiling。[MappingSet v7/v6副本冲突](../layout-digest-contract-reconciliation/proposal.md)与[Startup ABI/current production证据](../startup-current-evidence-reconciliation/proposal.md)另立文档项，均未实施。48项唯一既有host tests、两项错误现状观察通过，共30命令；[逐项报告及Git证据](reviews/20261003-start-transaction.md)保全原日志、输入/LIFE-1片段SHA和102行纯test补丁。专属targets清理前754112/755160KiB，已删除，review worktree已归档；主线Rust/权威正文/预算不变，无新QEMU/RV64/普通User验收，不重开C4或推进C5 apply/登录、shell及`/app`/`/deps`。

**当前独立审计（2026-10-03，namespace / 装配身份）**：按task 4.2和ASM-1/NATIVE-1/VFS-1–3核对26项同源Content/State、七根/外部view、full/related、Action域、Assembly→Action/LoadPlan单向身份、导入重验和真实消费者边界，未确认新的实现修正。首轮69项及无重叠补集13项既有host tests通过，共16命令82 unique；N05 symlink静态描述、N18跨实例writer专项仅源码/测试声明核对，未冒充本轮执行。完整[逐项报告与Git保全证据](reviews/20261003-namespace-identity.md)保存原日志、runner、输入/任务SHA及机器初始不存在/清理记录；两个专属target清理前506088/534072KiB，均已删除。实际assembler Entry仍为C4无用户preparation；本轮无主线Rust/权威正文/新测试/QEMU/RV64改动，不新增无具体问题的change，不代签AssemblyHead/ActionHandle/VFS/普通User运行或推进C5 apply。

**当前独立审计（2026-10-03，Identity创建历史 / 只读恢复）**：按IDENTITY-1 C4边界及task5.4/5.5核对24项UserRecord/journal/membership、完整Head/预算、token/名字/creator、current caller、raw owner/IPC/copy、实际Entry/consumer；未确认新的实现修正。恢复协议ceiling0与现行1、Ready域v1与v2、旧ticks与既有授权缩放，以及Identity当前证据段的旧未接线说明，归[限定合同/证据同步项](../identity-recovery-contract-reconciliation/proposal.md)，PROPOSED未实施。12命令76项唯一既有host tests通过、formal ELF case1 ignored不计passed，原durable1项检查16个该CAS快照；assembler client/Credential专项只读未运行。[逐项报告及保全证据](reviews/20261003-identity-recovery.md)独立核对原stdout带原因的ignored行，记录元数据regex漏匹配更正，无重跑或改写原日志。专属target初始不存在、清理前660876KiB，已删除；无实现/权威正文/新测试/签名链/QEMU/cross/worktree改动，不代签首用户、认证/admission、登录/shell或普通`/app`/`/deps`，C5设计门/apply状态不变。

**当前独立审计（2026-10-03，Credential enrollment / 只读恢复）**：按IDENTITY-1 C4边界及task5.1/5.4核对24项record/enrollment、唯一双方Head、独立Identity来源、SystemSecret state/raw/stack与Ordinary control页、Invocation收尾及actual Entry/boot/MM准入，未确认新的实现修正。Ready v1/现行v2、旧call/grace与既有缩放、raw/Secret门“未接线”的过期当前段，归[限定合同/证据同步项](../credential-recovery-contract-reconciliation/proposal.md)，PROPOSED未实施，idle1,000,000正确保留。8命令34项唯一既有host tests通过、formal ELF1 ignored，本轮durable1项检查64个CAS快照；kernel专用gate/raw专项为源码核对，未计passed。[逐项报告与保全证据](reviews/20261003-credential-recovery.md)保留原日志、baseline Git SHA、声明和错误输入路径None更正；专属target初始不存在，清理前625872KiB，已删除。没有Rust/权威正文/新测试/签名链/QEMU/cross/worktree改动，不重复已达C4 root-death验收，不代签非空guest verifier、KDF/session/admission或登录/shell/`/app`/`/deps`，C5设计门/apply状态不变。

**当前独立审计（2026-10-03，Package Store / catalog）**：按PKG-1、task4.1–4.5/5.1/5.3及record/object/journal/catalog核对26项，未确认新的实现修正。已补的非catalog成功历史在Ready前遍历完整闭包，错误invalidate；current trust保持独立。catalog文档的Buffer ceiling0/现行1、Package grant/Ready4/现行5、assembler5/现行6及服务未接/C4未达的当前说明，归[限定合同/证据同步项](../package-catalog-contract-reconciliation/proposal.md)，PROPOSED未实施。14命令142项唯一既有host tests通过、formal ELF1 ignored；原publication durable两项中的606个Write/Flush快照与RecoverOpen仍为host盘模型，不代签Promote Endpoint或物理掉电。[逐项报告及保全证据](reviews/20261003-package-catalog.md)保存原日志、baseline输入、声明与清理；专属target初始不存在、清理前702280KiB，已删除。无Rust/权威正文/新测试/ELF/签名链/QEMU/cross/worktree改动，不重复原C4出口，不授首用户登录/shell、普通`/app`/`/deps`或长期PKG-1 VERIFIED；C5设计门/apply不变。

**当前独立审计（2026-10-03，BOOT-1 / slot/source trust）**：按D123/D125/D131及slot/bundle合同核对24项外层认证、control选择、source lease、kernel pair与实际SoS准入，未确认新的认证绕过。13命令41项既有host tests通过，无失败/ignored；HiveBase26项候选仅有声明、未执行，arm64/RV64汇编结构判断不作实际编译失败。slot owner专项key/signature与header/range验证缺口归[语料补全项](../boot-slot-negative-corpus-completion/proposal.md)，PROPOSED、未新增测试或改实现。早期magic负例与post-repair实际signature-bit/HS拒绝证据已分开，[逐项报告及Git证据](reviews/20261003-boot-trust.md)保全原始/更正库存、日志、基线及清理；专属target初始不存在、清理前1087044KiB、已删除。没有新签名raw/ELF/QEMU或硬件DMA/flush验收，不重开C4、不授完整BOOT-1 VERIFIED或登录/shell、普通`/app`/`/deps`，C5设计门/apply不变。

**当前独立审计（2026-10-03，BOOT-1 / resident容量与物化）**：按task/spec核对22项容量、内容提交、PTE发布、联合回执与回滚owner，确认内容提交前BackingLive经materializer正式cleanup trait被固定Scrub拒绝的P1断点，已立[限定修复项](../boot-precontent-backing-cleanup/proposal.md)，PROPOSED未实施。25项唯一既有host tests通过；两项隔离错误现状观察经formal-c3,c4-memory-import复验通过，首次默认配置及缺machine include的编译失败日志保留，不能代签guest。完整[逐项报告与原始证据](reviews/20261003-boot-resident.md)区分低层helper覆盖和实际trait入口；专属Cargo及隔离源码副本按ownership清理，原target未知新增量不猜删。主线Rust/authority/wire未改，没有新raw/ELF/签名/QEMU，不重开C4正常出口，不授完整BOOT-1 VERIFIED或登录/shell、普通`/app`/`/deps`，C5设计门/apply不变。

**当前独立审计（2026-10-03，BOOT-1 / MM handoff）**：按task/spec核对24项格式/profile、Candidate、整窗PTE close、逐页scrub/recycle、registry sole ownership、Ready及丢回复观察；两处P2规范漂移归[格式同步](../boot-memory-import-profile-contract/proposal.md)与[提交点对账](../mm-import-window-retirement-contract/proposal.md)，PROPOSED未实施，transport内容前building-tail清理归同因[已有P1](../boot-precontent-backing-cleanup/proposal.md)。20命令27次成功执行、25项唯一既有host tests通过，0failed/ignored；C3数值仅静态，C4容量exact test已运行。完整[逐项报告/原证据](reviews/20261003-mm-handoff.md)保留初始清单、实际声明、原metadata/stdout及无损stderr、source SHA、清理保全脚本失败与恢复；root按实际967300KiB观测删除专属target。未改主线Rust、authority/wire/预算，未新增测试/raw/ELF/签名/QEMU，不代签硬件fence、完整MM/终止图或普通登录/shell、`/app`/`/deps`，C5设计/apply不变。

**范围闸门（2026-09-09，临时§137）**：允许分别构建并验证四新root工件；只有四domain/staging、
catalog/profile、初始授权、内核准入/回收和实际资源预算共同闭合后，才运行exact十一根test generation。
所有新格式共用host/VU的单一wire source，不在kernel引入包解析、依赖求解或业务authority。
ordinary共享只读D130借用在首个真实consumer前闭合；若只需原有界IPC Buffer，不提前造sealed cache。
空库无用户；C5真实admission后才完成用户Assembly/Action与启动，不能使用占位UserId。
C4 Audit沿D131保持有界收集及终止预留，C5持久checkpoint/self-accounting仍是首次用户激活硬门。
C3历史证据冻结，新generation按原签名/formal/raw门完整对账，不保留运行期兼容模式。
C3 曾采用 Thread/idle 256KiB、runtime live-token 240KiB、非 IPC 预留 16KiB；当前 C4 Thread/idle 实际分配 512KiB、runtime live-token 上限 496KiB、非 IPC 预留 16KiB。D126 bootstrap 64KiB 与 HS 128KiB 独立保持；后续容量调整须重新走预算与正式门。

> 以下带日期的 §279 以后条目与 §2.1 历史条目均为历史 checkpoint，保留其当时输入和结论；不作为本次当前状态、下一步或 C4 出口的权威。

**历史 checkpoint（临时§279，2026-09-15）**：§273 的 Package StartCommit 死门已按用户裁决处理。本切片把
`SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` 从 30s 放宽到 120s（`120 * BOOT_MONOTONIC_TICKS_PER_SECOND`
= 1_200_000_000 ticks@10MHz），并把 `MACHINE_POLICY_EPOCH` 6→7；十一根 checked profile source 经
官方 `build-c3-profile-source` 重新生成后按字节安装，签名 raw 与 stage-only QEMU 同步到新策略。
C4 首次 runtime 仍必须走 `last_transaction_offset != 0` 的完整 verify/commit（RecoverOpen 是
本切必需项），不能退回 C3 空盘 formatter。窗口仍只在共同 seal 取样一次，StartCommit 不刷新；
没有新增超时机制，也没有 per-root 刷新。120s 是 §273 建议的 4× 步进；若十一根 Ready 仍死在
该 ceiling，180s 是已授权的后续 fallback，本切不预先放宽。Package 7 页 heap 未改尺寸（峰值
2015/2048，+2 mapping 页仍低于 2048），只把该事实记入文档。5.7 仍不勾选：stage-only QEMU 通过
不等于十一根 Ready；boot-auth 与 ELF/native_profile current-trust 继续推迟。5.6–5.8 保持开放。

**历史实现增量（临时§216–218，2026-09-12）**：Startup ABI v2 的 Native requirement、
真实 ordinary/closure corpus 与 Entry 拒绝门已同步；assembler 消费本代 Package receipt，
逐节点核 exact revision 后持久化，返回栈帧在 Ready 前释放。§218 继续绑定恢复时的 exact
Head 到复用/ObjectPut/CAS，并修复未知写效果后仍 Abort 的问题。149 项服务测试、3 项
原 raw 持久测试（36 个中断观察）与更新后的真实 RV64 ELF/producer 通过。
§215 的 11 根/12 StartAfter 独立 profile 保留，live exact-seven 与 `manifest()` 仍为 7 根 v4。
Package 完整内容/current trust（5.3）、独立 trust preimage 和实际资源/完整调用深度（5.6）、
四 domain/staging 的真实运行及 D90 故障恢复（5.8）继续；这些门闭合前不签十一根 generation。

§219 按 5.3 的真实 `no_std + alloc` 消费依赖推进原 D122/MEM-HEAP-1 H1：修复 caller-arena
原型的 range-first 释放、页游标回绕与跨 64KiB unified span 记账，补齐 metadata/list 对抗
和 requested/allocated/延迟/碎片基线。27 项 mem 测试、47 项现有消费者测试及 RV64 no_std
检查通过。§220 已在同一 crate 替换为 H2 class-exclusive page/三list/out-of-band core，
并适配两个原消费者；26项mem、50项消费者测试及RV64 core构建通过。此依赖属于本窗口
NATIVE-1，下一步接 H3/H4 的 MM 慢路径与回收；caller arena不接替Package正式heap，
多Thread并发/owner退出与完整hardening继续H5/H6。

§221 核对H3前置链：Native MM当前只处理device layout与已声明bulk/DMA window，
匿名commitment尚未进入MemoryControl/production runtime。已有MM-2/PAGER-2核心已从
冻结的sos-services原子迁入scriptos-system-services，kernel host闭环同步迁移，无兼容
重导出。物化commit/abort验证失败现在交还原线性token，保留重试/回滚能力；14项MM
核心与三crate共1124项host回归通过。该迁移不提供runtime backing receipt或MM请求
入口；H3/H4、Package正式heap与完整验证仍未闭合。

§222 继续核对匿名预留将复用的kernel view路径，修复MappingRecord到KernelMappingView
丢失永久guard的问题：两侧guard进入机械投影、exact record比较与view/set v2内部摘要，
Active/Reserved view按完整占用范围排斥，guard仍不派发fault。旧实现两项定向回归失败，
修复后kernel944项通过；真实ScriptOS target的formal kernel ELF与其汇编边界检查通过。
同一ELF的45个runtime roots及bootstrap调用图门通过，runtime最深231376、bootstrap
60816 bytes，原栈预算不变。整代资源/QEMU证明尚未完成，不沿用冻结C3运行证据代签
当前ELF；H3实际接线继续。

§223 闭合上述kernel动态预留的跨层准入：ordinary view、device与bulk投影共同检查
sealed LayoutWindow、initial mapping/guard、未ack的runtime reservation和全范围PTE空洞，
并读取同一Published fault view集合。实际MemoryControl device入口已传入生产fault owner，
bulk保留原latent-view preflight及原子发布。948项kernel测试、真实formal ELF与汇编/调用图门
通过，runtime231376、bootstrap60816 bytes不变。真实匿名MM Endpoint、commitment/backing
和H4释放事务仍未完成；本轮没有新增authority或heap handle。

§224 给同一HiveBase FrameLedger补齐workspace物理租约机制：复用资源workspace身份，
exact完整extent与单调epoch，release/quarantine失败交还原lease，和boot/legacy占用互斥。
18项原模块host测试通过；FrameRecord仍56 bytes，账本仅增加8 bytes。实际HS ELF发现并
修复初始化临时栈重叠，原`frames::init`固定函数边界后最深123024 bytes，128KiB及汇编
门、8项证明器回归通过。该内部lease未接运行期gateway，不等同于Preserve receipt；
MM请求、资源journal、quota、G-stage/ResidentPage与H4闭合仍待继续。

§225 将现有4MiB boot resident arena接到该workspace lease：身份来自核验后的machine
profile，原reservation保存物理owner，aperture发布前及SourceLive/SourceClosed均重验
workspace一致。boot journal epoch与物理lease epoch分离；释放/隔离失败保留原lease，
完整branch撤销和fence后才能最终scrub/release。27项限定host源模块测试通过，其中
真实4MiB CPU内存及原FrameLedger覆盖非fixture reservation生命周期。独立实际HS ELF
最深122880 bytes，原128KiB/汇编门及8项证明器回归通过。运行期匿名授权、quota/
Preserve commitment与H3/H4仍未完成，不把既有arena的接线当运行期获取入口。

§226（2026-09-13）复核H3额度来源：ordinary `ResourceLimits`及父子ceiling语义已批准，
但SYSTEM root的运行期拨款事实、MM子额度与HiveBase workspace/可靠容量账的联合提交
此前尚未落定。[运行期准入方案](runtime-memory-admission-design.md)现已于2026-09-13
获用户确认，按machine policy/import → HiveBase真实journal → MM/kernel请求 → Native consumer推进。
独立修复resident word读取的上界加法溢出：原实现回归panic，修复后27项限定host测试
及实际HS ELF门通过，最深122880 bytes，8项证明器回归通过。H3/H4和tasks 5.3仍开放。

§227（2026-09-13）用户已批准运行期记账分工。C4的原BootServiceSet现可显式携带
workspace/root页额度及四类reserve，v7摘要完整绑定，C4入口拒绝缺组件或非十一根roster。
旧HS/kernel consumer在真实import/owner尚未接通前明确拒绝新组件。shared320、packaging111
（7项需独立服务ELF的既有测试ignored）、kernel948及HS policy1项通过；实际HS/VS ELF和
汇编/调用图门通过（HS122896、runtime231376、bootstrap60832 bytes），栈预算不变。
真实machine定量输入/import、workspace容量/额度journal、MM匿名请求和Native consumer仍
继续H3，未新增待确认设计问题，不以构建policy或拒绝门勾选5.3/H3/H4。

### 2.1 当前执行快照（2026-10-02，C4 审计修复与补验收）

> 下列带日期的条目是历史 checkpoint，保留当时输入与判断；其“当前/下一步/仍未勾”等文字不覆盖本节开头的 2026-10-02 当前事实。最终缩放交叉引用按任务账本校正：§410 是 ×10；最终 ×100000 的授权事实见 §422/§438，不据此更改已授权常量。

**历史 checkpoint（2026-09-30，临时§397）**：第 5 次之后下一条是 Ready 6，不是写成 14 的指令。自由运行的原因仍未读到。**5.1–5.9 保持未勾。**

**2026-10-02 5.7 证据运行 A/B（临时§437）**：CryptoReady 事件位定案（boot_install_fault_reply_key；production() 返回 Unseeded 故 Ready≠CryptoReady）；Run A 新盘单启动 ELEVEN＋CRYPTOREADY 双达；Run B 同盘重启双双复现；盘 sha golden→83fd7ca1→97b598fb＝持久化闭环。清单 ✓×7＋△×2（可选加强）。5.7 未勾，两项 △ 不阻塞。**5.1–5.9 保持未勾。**

**2026-10-02 里程碑：ELEVEN_READY（临时§435/§436）**：§434 误读纠正（op8=ABORT；无 Begin 重试）；根因＝§433 半修复（provider 侧 required_buffer_rights 漏改 RW）；一行修复（raw `ed9de68d` kernel `aeafa8da`）。census 96s 十一根全 Ready 首达（§394 立项以来首次）。七项真 bug 修复链：§407/§415+§426/§430/§432/§433+§435。下一阶段＝5.7 验收清单（CryptoReady、RecoverOpen×3、catalog 消费、空库断言、身份记录）＋修复链 openspec 化。**5.1–5.9 保持未勾。**

**2026-10-02 缩放不变墙定案＝launch 超时（临时§423）**：×100000 仍 84s 死（四档不变）⇒ 绑定者＝未缩放 `SYSTEM_ROOT_LAUNCH_TIMEOUT=1200s`；boot 钟≈14×mtime（mtime 直读 82.3s 实证；§420 时钟表述修正）。launch ×10（12000s≈14min 墙钟），其余维持 ×100000。**5.1–5.9 保持未勾。**

**2026-10-02 机制定案：journal 重试寿命＝窗口（临时§422）**：MM 阻塞等待无忙轮询；mtime 实测 icount 600s 墙钟＝777 guest-s。失败链＝journal 项携带原始 envelope deadline（逐字段相等重试）×10000 窗 1000s 被驻留吃穿。修正 §420 H2 否证（snapshot 不查 now）。缩放按总 boot 时长定尺寸 → ×100000（10000 guest-s，有依据）。**5.1–5.9 保持未勾。**

**2026-10-02 icount 实测：MM 同点死（临时§421）**：旧链不可复现；当前链 icount 25min 仍 MM unimp（illegal 14=13 良性+1 MM）。两时钟口径同构 ⇒ 瓶颈=每请求指令量（~1e8/请求）非逻辑缺陷；主嫌疑 MM serve 忙轮询。下一片：读 wait 模式判别，重估 5.7 验收策略。**5.1–5.9 保持未勾。**

**2026-10-02 §419 判别完成，环境定案转 icount（临时§420）**：H1/H2 双否（snapshot 同 deadline 过、transact 拒）；唯一时间臂 ⇒ guest 时钟 ~10.8× 墙钟；MM 每条 ~8.3s guest（D415 逐页物化）队列积压吃穿窗口。结论：wall-clock TCG 不可作 5.7 环境，转 icount census（`d70a15fe` 原窗口）。**5.1–5.9 保持未勾。**

**2026-10-01 ×10000 实测：机制未闭合（临时§419）**：仍 MM DeadlineExceeded；死亡时间 86–751s 方差大（边缘阈值）；失败请求窗口疑似 ~2.5G（未缩放源）。两假设：H1 运行时铸造 grant 上限 / H2 serve/journal 重放陈旧 deadline。下一片：断 MM ecall 读真 deadline 序列一次定案。盲目放大已停止。**5.1–5.9 保持未勾。**

**2026-10-01 ×1000 实测＋机制改判（临时§418）**：死亡 84s→490s 随缩放推移；定案＝MM 串行排队时延>调用方窗口（现场 deadline=Entropy t≈57.8s+250s 窗，处理时已过 182s），非物化/预算/grant 缺陷。修订 ×10000；备选转 icount。**5.1–5.9 保持未勾。**

**2026-10-01 ×100 仍不足，修订 ×1000（临时§417）**：x100 同一 MM DeadlineExceeded（Credential digest 为拆代下游）。统一缩放因子再乘 10。**5.1–5.9 保持未勾。**

**2026-10-01 §415 验证＋缩放修订 ×100（临时§416）**：修复生效——Ready 稳定 8（Package 墙消失）；新墙 MM Frozen：匿名 Preserve 链 16 次/Commit 逐页 Materialize 在 ×10（1s）TCG 下 DeadlineExceeded→按设计 unimp。授权内修订仿真缩放 ×100。**5.1–5.9 保持未勾。**

**2026-10-01 §415 修复交接：Preserve-Commit 终态后逐页物化**：网关已有每页 `materialize_anonymous_page`（故障路径同款三步）；落点＝production_runtime dispatch 层，Success 前逐页物化（≤16 页/次），中间态不得假成功。验证＝×10 census Package 越过首次分配。**5.1–5.9 保持未勾。**

**2026-10-01 根因定案：HS 要求 Materialize，内核 Commit 未发起（临时§414）**：固件契约原文「Prepare/Commit 不发布映射；Materialize 才建」——内核 commit 终态直接回 Success 未物化 PTE；NativeHeap 写 payload 即炸，非 pager 根无声死。修复所有者＝内核 Commit 终态路径（回 Success 前物化）。**5.1–5.9 保持未勾。**

**2026-10-01 判别完成＋修正：payload 仅前 0x2000 被映射（临时§413 修正）**：故障写＝`write_link` 合法空闲链（写 payload 是设计）；真缺陷＝commit 后仅 2×4KiB 落地（+0x2000 前链写全成功，首个 ≥0x2000 即炸，旧镜像同址）。内核 Commit 臂只置 CommitPending，PTE 走 HS exchange。下一片：沿 workspace exchange 找 PTE 发布点。**5.1–5.9 保持未勾。**

**2026-10-01 首因命名：Package 堆匿名页存储故障被 pager 拒收（临时§412）**：×10 镜像七入口排除后命中 `formal_handle_ordinary_terminal_fatal(0xefb12)`＝unimp 无声路径；code=15 存储页故障，stval=堆+0x2e80 未提交匿名页，sepc=拷贝循环 `sd`。链：pager 预检 Err→terminal_fatal→无声 D90→世代 Unhealthy→PM PermitDead 退出。§C4 堆准入未证的实锤。下一片：判别 Err 臂并修。**5.1–5.9 保持未勾。**

**2026-10-01 ×10 落地：ready 8–9 稳定（临时§411）**：raw `1e439692`、语义门过；12 轮全到 ready=8（一次 9）后 PM ProviderDead 终止。五条失败生产者断点全零命中；wait-source 池假设已源码否证（每根一代一枚固定源）；TERM_UNSTARTED 17 命中=良性规划。新锚点：`FreshUnhealthy` disposition（TERMINAL 文档含「世代 Unhealthy」）→ 下探 `commit_ordinary_boot_root_d90`。**5.1–5.9 保持未勾。**

**2026-10-01 用户授权仿真缩放 ×10（临时§410）**：全部有限窗口常量 ×10（1M→10M 族）、launch 超时 120s→1200s；4 次重试/容量/借用窗不动；摘要变化属预期、无运行时分支。验证：全链重编→census。**5.1–5.9 保持未勾。**

**2026-10-01 失败分布全命名+icount 误判修正（临时§409）**：八轮摘要=raw[6,14]×2/[8,14]×2/Idp[4,8]×1/[4,6]×2/raw[8,20]×1，全部死在 Package 前的读链尾延迟。icount「无拆代」系 monitor 饿死误判（12min `-d int` 6921 行=5min，尾部拆代）。**TCG 本机十一根不可达＝环境 vs 密封预算的产品取舍，待用户决策**；5.1–5.6 宿主子项不受阻。**5.1–5.9 保持未勾。**

**2026-10-01 §407 修复 wall-clock 复验（临时§408）**：8 轮普查 max Ready 7，静默停机 0/8（前 15–25%）；§390 摘要 1/8 边缘复发（记不重开）；剩 0xe/8/6 时序族。**5.1–5.9 保持未勾。**

**2026-10-01 §407 修复已验证（临时§407 补）**：新 raw `d70a15fe`（仪表已撤）。icount 25 分钟零冻结零拆代（修复前 60s 必死）；七根全活跃。未越过 Entropy 进 Package——下一片。**5.1–5.9 保持未勾。**

**2026-10-01 根因定案：等待循环复用过期 deadline（临时§407）**：`SourcePending.deadline` 一次计算、每轮三 ecall 复用；wait_many 容忍超时而 snapshot/close 不容忍 → 过期即致命退出。修复＝同函数内把 snapshot/close 的 DeadlineExceeded|ClockEpochMismatch 归约为 SourceDeadline。真 bug，真机同样会踩。**5.1–5.9 保持未勾。**

**2026-10-01 icount 静默终止命名：Entropy Wait/超时静默退出（临时§406）**：冻结帧单往返读取（icount 下禁 `stop`）：`ProcessExitDeclare(8,8)`=DeadlineExceeded/Stage::Wait，唯一产出位点 `wait_source_or_random` 的 snapshot_control 过期拒绝。链：Entropy 静默退出→PM→拆代。icount=真机时间预算 vs 墙钟有时通过——矛盾指向 icount 设备/定时器语义，对真机推断力存疑。**5.1–5.9 保持未勾。**

**2026-10-01 icount 复验推翻静默停机的墙钟归因（临时§405）**：`-icount shift=0`（mtime 随指令、真机时间预算）下失败确定性复现（两次陷阱日志同冻 6582 行）；末序=PM ecall→scrub_backing 拆代→静默。**静默终止形态非墙钟**，§404 统一仅对 14/8/6 保留。icount⇒单线程 TCG 饿死 monitor/gdbstub（pc=0 是空回复）；GDB 在 icount 下不可用。下一步命名失败根与 status。**5.1–5.9 保持未勾。**

**2026-10-01 观察弧闭合：三形态同为 100ms 窗（临时§404）**：槽 7 观察点 `0→2→3→4…→5(Frozen)`，写 5 者 `commit_freeze_process_threads_exact_in_place`←permit 弃置←root start 失败；PM 的 `start_commit` 窗 = `PM_BOOT_REQUEST_WINDOW_TICKS`=100ms。14/8/6/静默停机全部统一为 TCG 墙钟 vs 100ms 窗口族，无内核逻辑缺陷。5.7 需满足窗口的执行环境；不放宽 100ms。**5.1–5.9 保持未勾。**

**2026-10-01 停机链闭合：Package 静默终结→PM ProviderDead 退出（临时§403 终报）**：PM_EXIT status=16 两轮捕获；普查显示 Package(槽7) Frozen 早于拆世代，是第一因——无 ready_failed/无 exit 声明/无 pager。强嫌疑：launch/StartCommit 失败（`fail_pm_start`，kernel 0x58e），关联 Package 512 页 ReserveAnonymous 准入未证。下一片：`fail_pm_start` 断点读参。**5.1–5.9 保持未勾。**

**2026-10-01 停机生产者=PM process_exit_declare（临时§403）**：0x53c 停机位三生产者由排除法只剩 `formal_handle_pm_process_exit`（0xefbe6）；源头 process-manager.rs:211——PM 的 post-Ready 失败走静默 exit 声明，无摘要无事件。发射超时被时间否证（57s<120s）。底层 status 抓取中。**5.1–5.9 保持未勾。**

**2026-10-01 静默挂起=世代退出停机（临时§402）**：monitor 采样 PC=0x55e，`wfi;j` 环、中断全关——设计上的最终停机位。静默轮=世代在 boot 中途终止，普通失败入口未触发；PM 失败入口（0xefc02）从未监听，判别 census 进行中。**5.1–5.9 保持未勾。**

**2026-09-30 Identity Memory/6 不是确定性墙（临时§401 修正）**：离线判别排除 gva/length 守卫——MM 忠实回 `base+0x1f000`/4096，§365 轮 Memory 已通过。0x6 剩 decode/close 两臂，`close 失败会把超时掩成 6`。阻塞回到 §400 的墙钟边际。**5.1–5.9 保持未勾。**

**2026-09-30 14 = 连续四个 100ms 到期（临时§400）**：硬件观察点十六轮零次 14（停顿冻结 mtime）；全部可重试写入都是 8；端点 FIFO 满的直接 14 被 4 容量+同步调用者排除。根因是 TCG 链路时延叠宿主抖动，不是内核 bug。**5.1–5.9 保持未勾。**

**2026-09-30 14 号失败对上 RelationRead（临时§399）**：线程普查落地（threads 表 `t0+0x7b86a0+slot*0x140`）。14 轮普查：raw-store Running、Entropy Ready、Package 起仍 Reserved。摘要 `[19,14]`= RelationRead/ResourceExhausted——扫描已越过前缀到关系页。仪表静态在失败停点不可读（satp 推测已切走）。**5.1–5.9 保持未勾。**

**2026-09-30 仪表镜像首败对上 Identity Recovery/DeadlineExceeded（临时§398）**：`d4c022ca` 自由运行两次捕获同摘要 `[5,8]`——Identity Recovery 等 raw-store 回包超 100ms。raw-store 前缀读在这张镜像上没再失败，§393 的 14 对布局敏感。仪表静态未读到，验收前撤。普查锚点 `a3` 是内核栈活帧，不是 threads 存档帧；formal 单调钟 `rdtime`/mtime 走宿主墙钟，100ms 窗口受宿主抖动影响。**5.1–5.9 保持未勾。**

**2026-09-30 停住每次 Ready 后前缀不再以 14 失败（临时§396）**：同一镜像上 Ready 到 7，失败变成 Identity `Memory` / `AbiRevisionMismatch`。直接写 14 的指令没执行。第 6 次契约是 C4 Entropy。不是自由运行。**5.1–5.9 保持未勾。**

**2026-09-30 停住客户机时写死 14 的指令不执行（临时§395）**：会冻住 tick 的那一轮在 170 秒内没有执行 `0x9d2f6f6a`，还多看到两次 Ready。自由运行的 a0 仍未读到。不放宽 100ms。**5.1–5.9 保持未勾。**

**2026-09-30 Audit 不再在两次 Drain 之间 yield（临时§393）**：新 raw `a5cbfff0…` 上 Ready 仍是 5。第一段失败从 `AuditUnavailable` 变成 raw-store `ReservedPrefixRead` / `ResourceExhausted`。不加大 4。**5.1–5.9 保持未勾。**

**2026-09-30 累计序号超限还没读到（临时§392）**：admission 比较第一次看到 capacity=`0x800`，当时 source_sequence=0，分支不走。失败路径 `0x11ea9e` 没有读数。不加大 2048。**5.1–5.9 保持未勾。**

**2026-09-30 两次 ReadyFailed 对上公式（临时§391）**：第一段是 raw-store `ReservedPrefixRead` / `AuditUnavailable`。第二段是 Entropy `Clock` / `ProcessExiting`，在第一段之后。不加大 2048。**5.1–5.9 保持未勾。**

**2026-09-30 就绪抢占内核编入签名镜像，只读计数 Ready 5 / ReadyFailed 2（临时§390）**：§389 实现结果不改源码只重编：内核按 `verify-formal-abi.sh` 486–499 行同参块重编，`7a3c6d9d…`→`73006972…`，profile `6bd573c9…` 前后不变；栈预算 65536 未提高，最大单帧 392592 属 runtime 侧，经现成 `formal-call-depth.awk` 两图裁决通过（bootstrap `LIMIT 65536` 最深 63184、S1 `LIMIT 507904` 51 root 全 OK 最深 425216）；`build-c3-raw-image` 按 3022–3082 行原文签出 `target/review-2026-09-30/preempt-boot/formal-c3.raw`（100663296 bytes，sha `52b6129f…`；epoch6 key 只传路径，identity-protocol 旧 raw `404f7a82…` 未动）；语义夹具负例 exit 101 后真路径 1 passed；只读硬件断点计数 180s：HS 停一次读 base 后断点表空，再武装 `formal_handle_boot_root_ready`/`formal_handle_ordinary_ready_failed` 两点，**Ready 5、ReadyFailed 2**（failure digest `db67825d…59d4`、`e027a640…d61f`，全文见 tasks §390）。不是十一根 Ready，不是 CryptoReady。**5.1–5.9 保持未勾。**

**2026-09-30 选定就绪抢占，不放宽 100ms（临时§389）**：用户选了 §340 的第一边。非空 future wake 切到该批最小槽，空批仍回当前 root。`1_000_000` 与 machine epoch 不动。实现结果：就绪抢占尾部已接 InvokeStart / 外部中断 / provider reply / provider receive（拷贝后 Delivered restore），宿主测试 `cargo test -p sos-kernel --lib formal_readiness_preemption -- --test-threads=8` 1 passed / 0 failed（细节见 decision-review §389 实现结果）。签名与计数见临时§390。**5.1–5.9 保持未勾。**

**2026-09-30 这条过截止的 Read 已经跑在 block 的线程上，迟到是 §340 未选的抢占（临时§388）**：不再跑 QEMU。线程 3 Running、线程 5 Waiting。不实现就绪抢占，也不改 `1_000_000`。574640 tick 不记到某一根上。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂上 current_thread=3 且线程 3 为 Running，线程 5（raw-store）为 Waiting（临时§387）**：同一 raw 只停 `0x11d4cc` 一次。t0=`0x24d04624`，deadline=`0x24c78174`，超出 574640 tick。四个调度字是 3、`0x5ca3da68`、`0x800040000005c288`、`0x5cc3fe90`。改正后的状态基址 `0x7b87c8`：线程 3 Running，线程 5 Waiting，线程 2 和 7 Ready，线程 9 和 10 Reserved。过截止发生在 block 自己的线程里，不是它还没被选中。前一个运行者这次没读到。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂又一轮自由运行实例带全线程表读数：a6=0x5c97a7e0（与 §384 同槽址但 deadline 不同，不配成同一次调用）、t0=`0x27298aca` 过 deadline=`0x272008ec` 623070 tick；算出的状态地址全 0，不接受为线程表；current_thread=3（临时§386）**：不改代码、不重编、不重签，同一 raw（sha `404f7a82…`）同一协议只读硬件断点观察（纯 GDB 命令文件无 Python；不在入队点下断点；HS 0x80200534 停点读 kernel_base=0x5c0e1000 后 delete 且断点表空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，停点半字 `46a1` 相符，sp/ra 与 §366 HIT_1 等同值；约 68s 首命中，只停第一次，无 continue 循环）。读数：a5=0x1、t0=`0x27298aca`、deadline u64@(a6+0x328)=`0x272008ec`（两个原文并记），t0 大于 deadline，差 `0x981de`=623070 tick（只写 tick 不换算秒）；request 两 u32=2/1（按口径 revision 2、operation Read）、caller u32@(a6+0x90)=5；current_thread u64@($base+0x17bae90)=3，$base=kernel_base+0x1a4000=0x5c285000；slot 0–10 按给定公式读 state u8/process u64/generation u32 全部为 0 原文（0 不在 2/3/4 三档内，不标注 Ready/Running/Waiting）。a6 与 §384 的 0x5c97a7e0 同值，但 deadline 与 §384 的 `0x27733cba` 不同，generation 与 deadline 未同时相同，不配成同一次调用。全部地址可读，无 UNREADABLE，未换公式。原 raw 前后 sha 不变，私有副本跑后 `373a49f5…`。证据 `target/review-2026-09-30/expire-thr/`。**5.4/5.7 保持 `[ ]`。**

**2026-09-30 截止臂又一轮自由运行实例：invocation slot 3、generation 1（该槽第一次占用），t0=`0x277c850e` 大于 deadline=`0x27733cba` 608340 tick（临时§384）**：不在入队点停，只武装 kernel_base+0x11d4cc（半字 `46a1` 现核相符）一点，首命中即读即退：a5=1（generation）、a6=0x5c97a7e0；a6−§382 测得的 slot 0 槽址 `0x5c979b80`=0xc60=3×0x420，商 3 余 0，所以这次是 invocation slot 3、generation 1，是这个槽的第一次占用，不是 §382/§383 的 slot 0、generation 6 那条第一条 Read——两条都是 raw-store 打给 block 的 Read，但不能配成同一次调用；request 两 u32=2/1（按口径 revision 2、operation Read），caller slot=5、caller generation=1。只写 tick 不换算秒。**5.1–5.9 保持未勾。**

**2026-09-30 InvokeStart 唤醒后仍回到调用方，正式线程不被时间片抢走（临时§385）**：没有再跑 QEMU。`commit_formal_future_wake_batch_in_place` 只把线程改成 Ready，`formal_restore_leaf` 回到调用方。定时器中断在正式 trap 分类里是 `InvariantBreach`。§384 的 608340 tick 可以由这个调度造成，但还没有读到 block 当时的线程状态。不加大 1_000_000。**5.1–5.9 保持未勾。**

**2026-09-30 同一轮里第一条 Read 入队后，连停 240 次入队仍没有走到截止臂（临时§383）**：slot 0 generation 6，deadline=`0x148e8c1c`，`$time`=`0x1481d8fa`，还剩 832290 tick。到第 240 次入队时 generation 已是 `0xeb`，截止臂 SKIP=0。离开槽不是成功。每次都停，和自由跑到第一次过截止不是同一种调度。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 入队点读数：本轮第一条 raw-store 打给 block 的 Read（invocation slot 0、generation 6）入队时未过截止：`$time`=`0x143f741a` 早于 deadline=`0x144c4bfe` 841700 tick（临时§382）**：不改代码、不重编、不重签，同一 raw（sha `404f7a82…`）同一协议只读硬件断点（纯 GDB 命令文件无 Python，命中前 continue 循环、最多 48 次检查）：只武装 0x16e90a（恰 4 字节 `a74080e7`=`jalr -0x58c(ra)`，经 0x16e906 `auipc` 进 `commit_enqueue_bound_invocation_with_readiness`（0x11c37a），llvm-objdump/llvm-nm 现核，与 trap/restore 禁区不相交），s5/s6/s7 契约与 0x16e920 起 ld/slli/addi 序列一致，live=*(u64*)(s5+8)+0x2620+s6*0x420 不换公式。HS 读 kernel_base=0x5c0e1000 后 delete 确认断点表空；第 1–10 次检查无一同时 rev=2/op=1/caller slot=5（原文照记），第 11 次命中记录后 quit：s6=0、s7=6、live=0x5c979b80，deadline u64=0x144c4bfe、epoch=1、caller generation=1、u32@+0x98=0xee5c0004 低 16 位 4（Process，slot 5=raw-store），endpoint 1/1/1（Endpoint）；`p/x $time`=`0x143f741a`（CSR rdtime 直接读成）。两个原文并记，只写 tick 不换算秒：time 小于 deadline，差 841700 tick；若 deadline 是 now+1_000_000，从那个 now 到入队指令已过 158300 tick。§381 的第二类情况（入队时 rdtime 已不早于 deadline）在这条 Read 上不成立，第一类未被本轮读数触及；该 Read 之后是否、何时被 Receive/判过期无本轮读数。live 数值与 §380 的 a6 相同但属另一轮，不配成同一次调用。全部地址可读，无 UNREADABLE，未换偏移，窗口未动。原 raw 前后 `404f7a82…` 不变，私有副本 `expire-enq/run.raw` 跑后 `85a83868…`。证据 `target/review-2026-09-30/expire-enq/`。**5.4/5.7 保持 `[ ]`。**

**2026-09-30 这条 Read 在 Receive 取走前被判过期，一次相等的 wait 解释不了超出的 598990 tick（临时§381）**：没有再跑 QEMU。`0x167776` 把 `s5` 当作 now 传给 `prepare_expire_if_due`。block 的 receive 窗口同样是 1_000_000。入队前已开始的 wait，超时不会晚于调用方截止。实际从 `clock_now` 到 Receive 约 1_598_990 tick。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂另一轮实例读出同一形 Read，且首次同时读到 now 与 deadline：t0=`0x1d8cfc18`、deadline=`0x1d83d84a`，超差 598990 tick（临时§380）**：不改代码、不重编、不重签，对 §378 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu t0, a3` 落入——t0 在 `0x11d448` `mv t0, a3` 定值、其后无写入，停在该点时就是 now.ticks；a3 是 `0x11d4b6` 从 a6+0x328 载入的 deadline u64；进该点前 epoch 门 0x11d4aa/0x11d4b2 已比过（a6+0x330 u32 == (u32)a7，a7 仅在 0x11d43e `mv a7, a4` 写一次），0x13 路径经 0x11d4ca `j 0x11d4ce` 跳过该点，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§378 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 52s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374/§375/§377/§378 同值），停点复核半字 `0x46a1` 后读：**p/x $t0=`0x1d8cfc18`、x/gx a6+0x328=`0x000000001d83d84a`（两个原文并记，不用差值代替任何一个）；t0 大于 deadline，差 0x923ce=598990 tick，小于 `RAW_STORE_REQUEST_WINDOW_TICKS`（1_000_000），只写 tick 不换算秒；epoch u32@(a6+0x330)=0x00000001、a7 低 32 位=0x00000001（入口 now epoch，epoch 相等是落入该点的前提）**；request 两 u32 u32@(a6+0x3c8)=0x00000002、u32@(a6+0x3cc)=0x00000001——一个是 2、另一个是 1（1/3/4 之一），按口径 2 是 revision=`BLOCK_SERVICE_INTERFACE_REVISION`、1 是 operation=`BLOCK_SERVICE_OPERATION_READ`（Read）；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xee5c0004 低 16 位是 4（Process，slot 5=raw-store，与 §375 同形同值，高半字照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375/§377/§378 同形）。**a6=0x5c979b80 与 §375 同值、与 §372/§373/§374/§377/§378 的 0x5c97a7e0 不同：这是另一轮的另一条 invocation，不配成 §378 那一次调用、也不配成 §375 那一次，但同形，仍是 raw-store 打给 block 的 Read**（§379 的 Pending 判定在本轮实例上得到直接读数：t0 已过 deadline）。全部地址可读，无 UNREADABLE，未换偏移，只停第一次命中不外推。`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-now/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `85a83868…`（该轮自身首命中约 52s 即停机，与 §365–§378 副本终态 `373a49f5…` 不同是停机时刻不同所致，照实记录不解释）。证据 `target/review-2026-09-30/expire-now/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 这条 Read 在 block Ready 之后，过截止时仍是 Pending（临时§379）**：没有再跑 QEMU。profile 里 raw-store 的直接依赖掩码是 8，即 block。StartPermit 等它 Ready。block 发布 Ready 之后才 Receive。停点 `0x11d4cc` 的 t0 是 now.ticks（`0x11d448` `mv t0, a3`，`0x11d4ba` `bgeu t0, deadline`）。还没有读 t0，不加大 1_000_000。**5.1–5.9 保持未勾。**

**2026-09-30 `prepare_expire_if_due` 截止臂首命中真实 request：revision=2（`BLOCK_SERVICE_INTERFACE_REVISION`）、operation=1（Read）、attachment_count=1，raw-store 打给 block 的这条过截止调用是 Read，不是 DescribeNamespace（临时§378）**：不改代码、不重编、不重签，对 §377 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§377 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 66s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374/§375/§377 同值），读 **a6=0x5c97a7e0（与 §372/§373/§374/§377 同值；§375 的 0x5c979b80 是另一轮实例，同点不同轮如实并记，不配成同一次 invocation）：第一次读到真实 request 字段（按 host 核对布局 request 在 a6+0x338，deadline 808=0x328、endpoint 1020=0x3fc 同一布局）——u32@(a6+0x3c8)=0x00000002、u32@(a6+0x3cc)=0x00000001、u8@(a6+0x3d2)=0x01；一个 u32 是 2、另一个是 1（1/3/4 之一），按口径 2 是 revision=`BLOCK_SERVICE_INTERFACE_REVISION`、1 是 operation=`BLOCK_SERVICE_OPERATION_READ`（Read），attachment_count=1 与 Read 携带一个 Buffer 一致，即 raw-store 打给 block 的这条过截止调用是 Read，不是 DescribeNamespace**；§377 读的 a6+0x4a0 起五字节在 request（a6+0x338 起 0xa0）之后，本轮不再读，其全 0 读数照原文保留、不是 operation 数据；§376 的源码读法（第一次 block 调用是 describe_namespace）不因本轮推进或推翻，本轮也不把这条 Read 说成第一次 block 调用（截止臂只对已过截止的调用停机，首命中不必是第一次 block 调用）。caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xccf70004 低 16 位是 4（Process，slot 5=raw-store 与 §375/§377 同形；u32 与 §377 同值、高半字照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375/§377 同形，block 的服务端点）。停点处复核断点地址半字 `0x46a1`。全部地址可读，无 UNREADABLE，未换偏移。本轮之前有一次未采用的尝试：命令文件把武装前字节核对放在 HS 停点做，该时刻 kernel 尚未装入 kernel_base、读到 0xffff，按"不是就停"即退（未武装、无任何读数，原 raw 全程未受影响），正式命令文件改为停点复核半字后才读字段，私有副本在正式轮开始时重新从原始 raw 复制。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-op2/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373/§374/§377 副本终态同值）。证据 `target/review-2026-09-30/expire-op2/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂首命中 request 五字节全 0：两个 u32 都是 0，revision/operation 不命名，不说成 DescribeNamespace（临时§377）**：不改代码、不重编、不重签，对 §376 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§376 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 65s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374 同值），读 **a6=0x5c97a7e0（与 §372/§373/§374 同值；§375 的 0x5c979b80 是另一轮实例，同点不同轮如实并记，不配成同一次 invocation）：request 副本（LiveInvocation+0x410 起 0xa0 字节，`prepare_bounded_receive_into` 复制）里 +0x90/+0x94 两个 u32（=a6+0x4a0/+0x4a4）全 0，+0x98/+0x99/+0x9a 三个 u8（=a6+0x4a8/0x4a9/0x4aa）也全 0——两个 u32 既不等于 revision 2，也不等于 Read=1/Write=2/Flush=3/DescribeNamespace=4 中的任何一个，按口径 revision/operation 都不命名、只写原文，这次命中不能说成 DescribeNamespace，也不说成任何 block 操作**；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xccf70004 低 16 位是 4（Process；slot 5=raw-store 与 §375 同形，u32 高半字 0xccf7 与 §375 的 0xee5c0004 不同值，照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375 同形，block 的服务端点）。停点处复核断点地址两字节 `a1 46`（`46a1` 的内存字节序）。全部地址可读，无 UNREADABLE，未换偏移。本轮之前有一次命令文件笔误的未采用尝试（HS 停点交付后 gdb 即报错退出，约 4.5s、无任何读数；原 raw 全程未受影响，私有副本在正式轮开始时重新从原始 raw 复制）。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-op/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373/§374 副本终态同值）。证据 `target/review-2026-09-30/expire-op/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 raw-store 打给 block 的截止是 `now + 1_000_000`，不是半程授权（临时§376）**：没有再跑 QEMU。`RAW_STORE_REQUEST_WINDOW_TICKS` 是 1_000_000；block 调用的绝对截止是当时的 `now()` 加上这个窗口。内核只接受跨度不超过 `BLOCK_DRIVER_MAX_CALL_TICKS`（10_000_000）的截止。§375 的 `0x1be1252e` 减去 1_000_000 得 466739950，没有读到创建时的 now，也不换算成秒。源码里第一次 block 调用是 DescribeNamespace，本次没有 operation 字，不能当成已经观测到的那一次。Identity 打给 raw-store 的截止仍是另一条调用。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 `prepare_expire_if_due` 截止臂 reply_binding 调用方字段：caller ObjectRef slot=5、generation=1、kind 低 16 位是 4（Process slot 5 = raw-store）；u32 0xee5c0004 的高半字是下一字段，endpoint ObjectRef slot=1、generation=1、kind=1（Endpoint）；deadline=0x1be1252e、epoch=1（临时§375）**：不改代码、不重编、不重签，对 §374 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；读取点现核 `reply_binding`（入口 0x11caee）：0x11cb32 `ld a2,0x90(a1)` 再 0x11cb34 `lw a3,0x98(a1)` 为调用方 process 的 ObjectRef（内存序 slot、generation、kind），0x11cb40/0x11cb44 `lw 0x400/0x404(a1)`、0x11cb54 `ld 0x328(a1)`、0x11cb58 `lw 0x330(a1)`，停点 a6 与 reply_binding 的进参 a1 是同一 LiveInvocation 槽地址（0x11d474 `add a6,a4,a3` 之后 a6 未被重写），八个读数照这些偏移从 a6 取、不换偏移。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§374 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 49s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374 同值），读 **a6=0x5c979b80（新值；§371 的 0x5c979fa0、§372/§373/§374 的 0x5c97a7e0 是别的轮实例，同点不同轮如实并记，不配成同一次调用）；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xee5c0004，低 16 位是 Process；deadline 只记 0x1be1252e，不换算成秒；clock epoch u32@(a6+0x330)=0x1；endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`**。调用方是 raw-store 的 process slot 5，不是 §373/§374 的 invocation slot 3。全部地址可读，无 UNREADABLE，未换偏移。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-caller2/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `85a83868…`（照实记录，与 §365/§366/§371/§372/§373/§374 副本终态 `373a49f5…` 不同值，不配对）。证据 `target/review-2026-09-30/expire-caller2/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 reply_binding 字段区：provider ObjectRef slot=3、generation=1、kind=4（Process），endpoint ObjectRef slot=1、generation=1、kind=1（Endpoint）——这次过截止的调用在 block 的服务端点；slot 分解商 3 余 0 与 §373 同值（临时§374）**：不改代码、不重编、不重签，对 §373 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；六个 u32 按内存序 slot、generation、kind 读取（kind 数值对照 `kernel_abi.rs` 139–142 行）。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§373 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 66s 首命中（STOP_REASON=gdb_exited、GDB_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a5=0x1、a6=0x5c97a7e0、a1=0x5cc3f380、*(u64*)a1=0x5c977560（与 §373 同一组值）；provider（a6+0x3f0 起）slot=0x3、generation=0x1、kind=0x4=`HandleType::Process`；endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`**；delta=a6−*a1−0x2620=0xc60，÷0x420 商 3 余 0，回代等于 a6，这次调用的 invocation slot=3、a5=1，与 §373 同值；服务名只写一句：启动时 `create_unpublished` 只在 `boot_materializer.rs`（3753–3791 行）按 root 下标顺序给每个 EndpointProvider 分配槽，PM（root 0）和 Audit（root 2）没有 EndpointProvider，第一个是 C4 MM（root 1）= endpoint slot 0，下一个是 block（root 3，`C4_BLOCK_DRIVER_INITIAL_HANDLE_INTENTS` 里的 EndpointProvider）= endpoint slot 1，generation 1 表示这个槽没有被释放过——所以这次过截止的调用在 block 的服务端点上，不是 Identity 的 raw-store 调用（raw-store 根的 EndpointProvider 排在其后）。停点处复核断点地址两字节 `a1 46`（`46a1` 的内存字节序）。全部地址可读，无 UNREADABLE。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-endpoint/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373 副本终态同值）。证据 `target/review-2026-09-30/expire-endpoint/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 a6/a1 槽址分解：同一组读数按基址 0x2620 整除得 slot=3、余数 0；generation 寄存器 a5=1。按 0x620 相减的商 10 余 800 少减了 0x2000，不采用（临时§373）**：不改代码、不重编、不重签，对 §372 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；入口字段序按反汇编现核 0x11d440 `lw a5,0x4(a2)`（对象第二个 u32，后续与槽内 generation 比较）、0x11d44a `lhu a3,0x8(a2)` 须等于 3（`HandleType::Invocation`）、0x11d454 `lw a3,0(a2)` 须小于 64（slot）、0x11d460–0x11d474 按 `a6 = *(u64*)a1 + 0x2620 + slot*0x420` 算槽地址——对象在内存里的顺序是 slot、generation、kind，第一个 u32 不叫 kind；停点处 a3 是该点指令的立即数 8，不当作 slot。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§372 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，约 63s 首命中（STOP_REASON=gdb_exited、GDB_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a5=0x1、a6=0x5c97a7e0、a1=0x5cc3f380、*(u64*)a1=0x5c977560：先按 0x620 相减得商 10 余 800，那一减漏了 lui。基址是 0x2620 时，a6−*a1−0x2620=0xc60，÷0x420 商 3 余 0；回代等于 a6。这次调用的 slot 是 3，generation 寄存器 a5 是 1**；除法/取余由 gdb 命令文件内整数运算完成并经 host 侧独立复算逐字一致。全部地址可读，无 UNREADABLE。a6 与 §372 的 0x5c97a7e0 同值，同点不同轮如实并记，不配成同一次调用；不对任何服务名。本轮只停第一次命中，不外推成该点每次命中的固定读数；余数 0x320 只按原文记录，不解释成槽内偏移或任何字段；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-slot/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372 副本终态同值）。证据 `target/review-2026-09-30/expire-slot/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 48 字节前导区：a6+0x2f8 起 12 个 u32 除 +0x320=1 外全 0，无 kind=1 且 generation 非 0 的三元组，a6 头三字仍 1/0/1（临时§372）**：不改代码、不重编、不重签，对 §371 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§371 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，约 65s 首命中（STOP_REASON=gdb_exited，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a6=0x5c97a7e0（与 §371 的 0x5c979fa0 不同值，同点不同轮如实并记，不配成同一次调用）**：`x/12xw a6+0x2f8`——deadline（+0x328）之前 48 字节 12 个 u32 原文：**+0x2f8=0、+0x2fc=0、+0x300=0、+0x304=0、+0x308=0、+0x30c=0、+0x310=0、+0x314=0、+0x318=0、+0x31c=0、+0x320=1、+0x324=0**——这 48 字节里没有任何三个连续 u32 构成 kind=1 且 generation 非 0 的三元组，不写成 endpoint 读数，+0x320 的 1 只按 u32 原文记录、不写成 endpoint epoch；复读 u32@(a6+0)=1、+4=0、+8=1，与 §371 相同。全部地址可读，无 UNREADABLE；本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-span/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371 副本终态同值）。证据 `target/review-2026-09-30/expire-span/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂首命中：a6 读数 generation=1、call slot=0、call generation=1、deadline=0x23c2e2b4、epoch=1，+0x308/+0x314 两组三元组全 0（临时§371）**：不改代码、不重编、不重签，对 §370 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入；其前 0x11d474 `add a6,a4,a3`、0x11d478 `ld a3,0(a6)`、0x11d484 `lw a3,0x414(a6)`、0x11d4b6 `ld a3,0x328(a6)` 确认停点 a6 是已过 generation 核对的 LiveInvocation 槽地址；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=`*(u64*)(a0+0x100)`=0x5c0e1000（与 §365–§370 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 62s 首命中（ra=0x5c248784=base+0x167784，§366 HIT_1 同返回点；sp=0x5cd3d710 新值），读 a6=0x5c979fa0：**generation u32@(a6+0)=0x1、call slot u32@(a6+4)=0x0、call generation u32@(a6+8)=0x1；deadline ticks u64@(a6+0x328)=0x0000000023c2e2b4=599,974,580（10 MHz 下 ≈59.997s）；clock epoch u32@(a6+0x330)=0x1；review 线程按布局反推排位在 +0x308 与 +0x314 的两个 12 字节三元组读数全 0、+0x320 u64=0x1——generation 0 不是合法 ObjectRef，两组全 0 不写成 provider/endpoint 读数，slot=0 也不对应任何具体服务名**。全部地址可读，无 UNREADABLE。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `373a49f5…`（与 §365/§366 副本终态同值）。本轮之前有一次未采用纯命令文件协议的尝试：gdb 已在 0x80200534 交付停点但驱动脚本误判未停、超时 detach 后 guest 自由跑完 boot，原始 raw 全程未挂载未受影响，私有副本重新复制后本轮才执行。证据 `target/review-2026-09-30/expire-live/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 返回点 30 次命中全部 Ok：判别逐次 2、状态逐次 WouldBlock(10)，未出现状态 8（临时§370）**：不改代码、不重编、不重签，对 §369 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：0x167784 恰 2 字节 `653a`=`ld a0, 0x188(sp)`（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点），其后 0x167786 `li a1, 2`、0x167788 `bne a0, a1, 0x167826`；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x167784=0x5c248784 一点，每次命中读 u64@($sp+0x188) 与 u32@($sp+0x190)，仅判别 2 且状态 8 才读 sp+0x178 起三个 u32 后 quit，否则 continue、上限 30 次、第 30 次仍不是即 quit：**30 次命中逐次原文 disc=0x2、status=0x0000000a——判别值全部 2=Ok、状态全部 10=`KernelStatus::WouldBlock`（不是 8），没有任何一次满足判别 2 且状态 8，sp+0x178 起三个 u32 按协议未读**（第 1–2 次 sp=0x5ccbd710 与 §369 首命中同值、第 3–30 次 sp=0x5cc3d710 与 §366 HIT_1 同值，30 次 ra 均 0x5c248784；同 sp 不单独构成同一调用证明）。本轮无 §366 型 "target is running" stub 错误，gdb 第 30 次命中后干净 detach（exit 0），180s 看门狗未触及；30 次是上限截断的观察，不外推成该点永不返回状态 8。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §365–§369 副本终态同值）。证据 `target/review-2026-09-30/expire-due/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 返回点 0x167784 首命中即 Ok：判别 2、状态 WouldBlock(10)，endpoint ObjectRef 仍 kind=1、slot=4、generation=3（临时§369）**：不改代码、不重编、不重签，对 §368 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：`prepare_bounded_receive_into`（起点 0x1669ac）内 0x167784 恰 2 字节 `653a`=`ld a0, 0x188(sp)`（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点，§366 HIT_1 同址），其后 0x167786 `li a1, 2`、0x167788 `bne a0, a1, 0x167826`——sp+0x188 的 u64 等于 2 才是 Ok 落入；Ok 分支 0x16778c `lwu a0, 0x190(sp)` 与 `li a1, 10` 比较；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x167784=0x5c248784 一点，命中读 u64@($sp+0x188)，≠2 继续、上限 8 次：**第 1 次命中即 disc=2=Ok**（pc=0x5c248784、sp=0x5ccbd710、ra=0x5c248784；sp 与 §367/§368 的 0x167776 停点同值、三字读数也相同，形态上相容为同一调用帧，但同 sp 不单独构成同一调用证明；§366 HIT_1 同返回点 sp=0x5cc3d710 是另一实例），再读 **u32@($sp+0x190)=0xa=10（`KernelStatus::WouldBlock`）**、**u32@($sp+0x178)=1、+0x17c=4、+0x180=3——字段序 kind、slot、generation**（对照 `capability.rs` 的 `ObjectRef`；kind=1=`HandleType::Endpoint`，与 §367/§368 同帧读数相同；不对应到任何具体服务名）。即这次 `prepare_expire_if_due` 向 `prepare_bounded_receive_into` 返回 Ok 且状态 WouldBlock，与 §366 同点记录的截止臂 Err(状态 8) 并存，是同一调用点的另一条结果路径，不据此写调度已修好或 Pending 已消失。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §367/§368 副本终态同值）。证据 `target/review-2026-09-30/expire-ret/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 0x167776 停点按修订读法读 a4 前槽：a4=0xf00、三字 UNREADABLE，invocation 读数未取得（临时§368）**：不改代码、不重编、不重签，对 §367 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：0x167776 仍是 `addi a2, sp, 0x178`、0x167778 `mv a3, s5`、0x16777a `mv a4, s2`、0x167780 `jalr -0x33e` 调 `prepare_expire_if_due`；另核 0x16774a/0x16774e `lw a7/a6, -0x28/-0x24(a4)` 所在基本块在 0x167754 以 `j 0x1674e6` 结束，不在 0x167776 的直线前驱路径上，停点 a4 是否仍指向那两条 `lw` 的源对象只能实证。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x167776=0x5c248776 一点，首命中（pc=0x5c248776、sp=0x5ccbd710、ra=0x5c2483d8=base+0x1673d8，与 §367 首命中逐字相同）按修订读法读：**`$a4`=0xf00（非内核 VA），`*(u32*)($a4-0x28)`/`-0x24`/`-0x20` 三个 u32 全部 UNREADABLE，按口径不换地址、不复跑——本轮没有取得 invocation 的 kind/slot/generation 读数**。停点寄存器只读：`$a7` 低 32 位 0x4、`$a6` 低 32 位 0x3（候选来源是那两条 `lw`，但停点 a4 已被改写，这两个值不判定为 invocation 的 slot/generation，只按原始数字记录）；`$s5`=0x137bba84 只记寄存器原始值、不解引用（§367 同点读数 0x13d2b654、其 run1 0x139ee964，同点不同值如实并记）。`$sp+0x178/+0x17c/+0x180` 三个 u32 仍为 **kind=1、slot=4、generation=3**（endpoint ObjectRef，与 §367 相同；不对应到任何具体服务名）。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §367 副本终态同值）。证据 `target/review-2026-09-30/expire-inv/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_bounded_receive_into` 调用点 0x167776 首读 endpoint ObjectRef：kind=1、slot=4、generation=3（临时§367）**：不改代码、不重编、不重签，对 §366 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：`prepare_bounded_receive_into`（起点 0x1669ac）内 0x167776 仍是 `addi a2, sp, 0x178`（llvm/GNU objdump 同显 `1ab0`），其后 0x167780 `jalr -0x33e` 调 `prepare_expire_if_due`、0x167784 返回点，与 §366 HIT_1 一致。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x167776=0x5c248776 一点，首命中（pc=0x5c248776、sp=0x5ccbd710；ra=0x5c2483d8=base+0x1673d8，落在 `prepare_bounded_receive_into` [0x1669ac,0x167906) 内，是 jalr 之前该函数自己的返回地址）读 sp+0x178/+0x17c/+0x180 三个 u32：**kind=1、slot=4、generation=3**（字段序 kind/slot/generation 对照 `capability.rs` 的 `ObjectRef` 现核；kind=1 即 `HandleType::Endpoint`——这次传给 `prepare_expire_if_due` 的是 endpoint 的 ObjectRef，不是 invocation 自己；不对应到任何具体服务名）。`$s5`（`mv a3, s5` 第 4 实参）原始值 0x13d2b654，stub 下解引用三字 UNREADABLE——不写成 deadline/epoch，不解释成秒。私有副本跑后 `85a83868…`，原 raw 前后 `404f7a82…` 不变。证据 `target/review-2026-09-30/expire-id/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 prepare_expire_if_due 截止臂命中 2 次：ra 落在 prepare_bounded_receive_into 与 revalidate_bounded_receive（临时§366）**：不改代码、不重编、不重签，对 §365 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入，0x13 路径从 0x11d4ca 跳过；执行时 `$ra` 仍是调用者返回地址；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，命中打印 pc/ra/sp，上限 8 次：**命中 2 次**——HIT_1 ra=0x5c248784=base+0x167784（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点，函数 `<IpcAuthority<16,64,64,64,32,101,512>>::prepare_bounded_receive_into::<ObjectAuthority<28,480>,32,4,6>` 起点 0x1669ac +0xdd8，sp=0x5cc3d710）；HIT_2 ra=0x5c24667e=base+0x16567e（`0x16567a jalr -0x238` 调 `prepare_expire_if_due` 的返回点，`revalidate_bounded_receive::<ObjectAuthority<28,480>,32,4,6>` 起点 0x164e12 +0x86c，sp=0x5cc3e930）；符号与两条 jalr 调用目标由当前 kernel `7a3c6d9d…` llvm-nm -a/llvm-objdump 现核，不按命名猜。读数形态：bounded receive 先在 `prepare_bounded_receive_into` 准备该次截止的终态（调用仍 Pending、截止到点 → 状态 8），提交前再由 `revalidate_bounded_receive` 复核同一次截止——与 §365 的 Identity `Transport(DeadlineExceeded)` 读数、§361 的 provider 持续 Pending/请求窗 deadline 到期读数相容；这只是两次命中的调用方读数，不判定是哪个 endpoint、不把调度写成已修好，`IDENTITY_RAW_REQUEST_WINDOW_TICKS`=1_000_000（100ms@`BOOT_MONOTONIC_TICKS_PER_SECOND`=10_000_000）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。第 3 次 in-loop continue 起 stub 报 "Cannot execute this command while the target is running"（§356/§358 已记录的 stop/continue 状态机缺陷形态），循环提前终止，目标持续运行到 180s 看门狗收尾；8 次上限未达，第 3 次及以后无命中记录、不外推。六份 raw 跑后 sha 复验：五份旧 raw 与 §365 记录逐一相同（`1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…`/`7803feeb…`），本轮 raw `404f7a82…` 前后不变，私有副本跑后 `373a49f5…`（与 §365 副本终态同值）。证据 `target/review-2026-09-30/expire-caller/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity Protocol 变体编号编入签名镜像；首个 ReadyFailed 命中读出 Transport(DeadlineExceeded)（临时§365）**：把 §364 已通过 host 测试的 Protocol 显式变体编号按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-identity`（nightly-2026-07-20、identity codegen contract、脚本 338–347 行 identity 支路：build-std=core,compiler_builtins、features c4-memory-import、target `targets/scriptos-rv64.json`）：ELF `f2c88188…`→`c5806fd5…`（165064→165312 bytes），其余十根与 probe sha 逐一不变（pre/post-build-identities.txt）；编入前复跑 host `identity_raw` 8 测试通过（8 passed/0 failed/183 filtered）。`build-c3-profile-source` 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同（profile-run1.rs == profile-run2.rs；48B 公开 provenance fixture 按脚本 420 行 printf 原样执行、只写 `target/review-2026-09-30/identity-protocol/`）；与旧 checked profile 的 diff 只有 identity 根四个 digest（root_image_plan/execution_context/root_image_bytes/package_revision）；页预算 measure-pages.py identity 根 67/46/65 ≤ 1024×3、十一根合计 1681/1340/1659 ≤ 4096/2048/2048、ADMISSION-OK（page-budget-measurement.txt）后才安装 checked profile `8f96968d…`→`6bd573c9…`。HS/kernel 按脚本 profile 比较之后的块重编：HS `c768c8be…`→`cfa34956…`（813160 bytes）、kernel `4741db61…`→`7a3c6d9d…`（2436400 bytes），大小不变。`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/identity-protocol/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `404f7a82…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径实证真读镜像（`boot_generation.rs:3012` panic NotFound，exit 101；正路径第一次误用相对路径同形 NotFound，改绝对路径后）**1 passed; 0 failed; 1079 filtered out**。随后按 §352/§361/§363 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟、单次连接；kernel_base=0x5c0e1000 现取、读后 delete 且 `info breakpoints` 确认为空；断点偏移 llvm-nm -a 从当前 kernel `7a3c6d9d…` 现取 0xeee22——唯一以 `formal_handle_ordinary_ready_failed` 结尾的符号，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；只武装该一点，**首次命中读 trap frame 即 quit，无 continue 循环**）：op=4、status=22（`KernelStatus::WrongState`）、digest 32 字节 `68fa1e183bdfe0ffbd04f4429c15dddb2192b81eeba8e4b26b6dc1160d6a6c56`。**整段 32 字节相等判定：与固定三条（InvalidShape `81fc0482…`/UnsupportedOperation `0634b9dd…`/NonCanonicalReply `fae594d0…`，host 侧独立重算与任务下达值逐字一致）逐一整段比较全部不等；Transport/Delivery 扫描 `[5,22,1,4,status]`/`[5,22,1,5,status]`（status 0–64）命中 `status=8` = `Transport(DeadlineExceeded)`**（`KernelStatus::DeadlineExceeded=8` 对照 `kernel_abi.rs` 显式赋值；匹配器正/负例自测通过，candidates.txt/digest-crosscheck.txt）。即本轮 Identity `Stage::Recovery`(5) 恢复失败是 `RawStoreServiceProtocolError::Transport(KernelStatus::DeadlineExceeded)`：class 1、detail 4、第五字 8——§364 的变体编号在 guest 上有了读数，与 §361 的 provider 持续 Pending、请求窗 deadline 到期的读数相容；Identity 恢复失败本身仍未修复、未查因，Package 堆耗尽依旧无读数（首次 ReadyFailed 仍是 Identity）。五份旧 raw 前后 sha 不变（`1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…`/`7803feeb…`），新 raw 前后 sha 不变，私有副本跑后 `373a49f5…`。证据 `target/review-2026-09-30/identity-protocol/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity 恢复失败 Protocol detail 显式编号，host 可分辨协议错误变体（临时§364）**：§363 读出的 Identity 恢复失败摘要只有 class 1/detail 0——旧 `Protocol(_)` 臂写死常量 0，`RawStoreServiceProtocolError` 五个变体全部折叠成同一个 0。`identity_raw.rs` `recovery_failure` 的 `Protocol(error)` 臂仍报 `KernelStatus::WrongState`、class 仍 1，detail 改显式 match（枚举无 repr，禁 `as u32`）：InvalidShape=1、UnsupportedOperation=2、NonCanonicalReply=3、`Transport(status)`=4 且 detail 后追加 `status as u32`、`Delivery(status)`=5 同样追加 status；前三个变体仍四段 `[stage, 22, 1, detail]` 不变长，后两个是五个 u32，前缀 `ScriptOS Identity Failure v1\0`、stage 与 Kernel/Provider/Body/History/ObjectBinding 字节全部不变。`identity_raw_tests.rs` Protocol 断言 `InvalidShape` 由 `&[5,22,1,0]` 改 `&[5,22,1,1]`，新增 `UnsupportedOperation`=`&[5,22,1,2]`、`NonCanonicalReply`=`&[5,22,1,3]`、`Transport(KernelStatus::WouldBlock)`=`&[5,22,1,4,10]`（WouldBlock=10 先核 `kernel_abi.rs` 再写入）、`Delivery(KernelStatus::WouldBlock)`=`&[5,22,1,5,10]`；`cargo test -p scriptos-system-services --lib identity_raw -- --test-threads=8` 8 passed/0 failed，`scriptos-identity` RV64 nightly-2026-07-20 check-only（同 §362 命令形，只产 rmeta 不产 ELF）通过。**只是 host 源码能分辨 Protocol 变体：guest 未重编、未重签、未跑 QEMU（Identity 根 ELF 仍 `f2c88188…`），上一轮镜像读出的 detail 0 不能反推 §363 那次失败是哪个变体**。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Package 堆 phase u32 编入签名镜像；首个 ReadyFailed 命中为 Identity 恢复失败，Package 堆阶段无读数（临时§363）**：把 §362 已通过 host 测试的第 5 个摘要字（exhaustion=5 且 step=3 时的 `DrivenHeapError::phase`）按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract 含 lto=fat，不重建其它根）：ELF `740787dd…`→`36e18aaa…`，其余十根与 probe sha 逐一不变；profile 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同后安装 checked profile：`15b74f09…`→`8f96968d…`，页预算 measure-pages.py 十一根合计 1681/1340/1659 ≤ 4096/2048/2048（package 根 175/111/173）；HS/kernel 按脚本 profile 比较之后的块重编（`7034d384…`→`c768c8be…`、`cf3d4821…`→`4741db61…`，813160/2436400 bytes 不变）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/heap-phase/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `7803feeb…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径 panic（`boot_generation.rs:3012` NotFound，exit 101）再以真路径 1 passed。随后按 §352/§361 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟、单次连接；kernel_base=0x401c7000 现取；断点偏移 llvm-nm -a 从当前 kernel `4741db61…` 现取 0xeee22——唯一以 `formal_handle_ordinary_ready_failed` 结尾的符号，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；HS 停点读 base 后 delete 且 `info breakpoints` 确认为空；只武装 `formal_handle_ordinary_ready_failed` 一点，**首次命中读 trap frame 即 quit，无 continue 循环**）：op=4、status=22（`KernelStatus::WrongState`）、digest 32 字节 `39071998c0de74b4b70b18c79909cc621ff7c41ed147e8560965c82395fe6032` **与七个 PHASE 候选整段比较全部不等 = 无匹配**（七候选 host 侧独立重算与任务下达七值逐字一致、匹配器正/负例自测通过）；该 digest 整段等于 `BLAKE3("ScriptOS Identity Failure v1\0" ‖ u32le 5 ‖ u32le 22 ‖ u32le 1 ‖ u32le 0)`，即 Identity `Stage::Recovery`(5) 的恢复失败摘要：`KernelStatus::WrongState`(22)、class 1 = `ReadError::Protocol`、detail 0（`identity_raw.rs` `recovery_failure`；Identity 根 ELF 与 §361 相同 `f2c88188…` 未重编）。**本轮只停了第一次 ReadyFailed：它是 Identity 恢复失败，不是 Package 的 Heap 耗尽——§362 的 phase 编号在本轮 guest 上没有任何读数，digest 的任何中间字节不得叫 PHASE**；为什么首个 ReadyFailed 从 §361 的 Package 变为 Identity 恢复失败未查因。Package 耗尽与 Identity 恢复失败均未修复；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动；四份旧 raw 全程 `1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…` 不变，新 raw 前后 sha 不变，私有副本跑后 `b6a01c9b…`。证据 `target/review-2026-09-30/heap-phase/`。**5.3/5.4/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂 5/step 3 再追加 phase u32，host 可分辨 64 次轮询停在哪一阶段（临时§362）**：step 3 是 `poll_step` 末尾共用落点，host 侧 `AnonymousMemory` 以显式 match 记录该落点**进入**的 Phase（Clock=1、Snapshot=2、Start=3、Wait=4、Cancel=5、Take=6、Close=7；Poisoned 不到该落点、不编号），其它返回保持 0；`DrivenHeapError.phase` 仅 exhaustion=5 且 step=3 时取 `heap.last_phase()`，ReadyFailed 摘要在 arm/step 之后追加第 5 个 u32（前缀不变，臂 1–4 与 step≠3 字节不变）。本轮只改 host 源码与 host 测试：guest ELF 未重编、raw 未重签、未跑 QEMU，§361 的 guest 读数仍只有 step=3、无任何 phase 的 guest 读数，任何阶段都不得写成已在 guest 上看到；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 堆末步 step u32 编入签名镜像；guest 读出 step=3（临时§361）**：§360 的第 4 个摘要字按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract，不重建其它根）：ELF `e83344da…`→`740787dd…`，其余十根 ELF sha 逐一不变；profile 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同后安装 checked profile：`8b56881f…`→`15b74f09…`，页预算按 profile-regen 同一算法实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048；HS/kernel 按脚本 profile 比较之后的块重编（`e725a966…`→`7034d384…`、`5d4c3609…`→`cf3d4821…`，813160/2436400 bytes 不变）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/heap-step/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `5f5ca64f…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径 panic（`boot_generation.rs:3012` NotFound）再以真路径 1 passed。随后按 §352 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟；kernel_base=0x419b6000、偏移 0xeee22 现取，与 trap/restore 禁区不相交；HS 读 base 后 delete 确认空；只武装 `formal_handle_ordinary_ready_failed`，首次命中读 trap frame 即 quit，无 continue 循环）：op=4、status=14、digest `4360fcabe13f139a58f011d40d2d4bb69e10fec80c0d13310645587ba62ae65b` 与七候选中 STEP 3 整段相等——arm=5 下 64 次 poll 停在 step 3（阶段末尾 Pending），与 §353/§357 MM op7 持续 Pending 的读数相容。step=3 只是本次失败读数，Package 耗尽未修复；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动；原三份 raw 全程 `1f901b29…`/`1890ae93…`/`5b99c81f…` 不变。证据 `target/review-2026-09-30/heap-step/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂 5 追加末步 step u32，host 可分辨 64 次轮询停在哪一步（临时§360）**：§352 只能读出 arm=5，仍说不出 64 次 poll 停在哪一步（三种 Pending 与被吞的三态无法区分）。`runtime-native` `AnonymousMemory` 增 `last_step: u32`，`poll_with` 在返回前记录：1=descriptor close 后 Pending、2=TakeResult `WouldBlock`、3=阶段末尾 Pending、4=`Kernel(DeadlineExceeded)`、5=`Kernel(ClockEpochMismatch)`、6=`Kernel(AuditUnavailable)` 或 Transport 携带此三态、7=其它终态返回（含 Idle/Completed/Poisoned），`NativeHeap::last_step()` 转发；`DrivenHeapError` 增 `pub step: u32`，仅 exhaustion=5 时取 `heap.last_step()`、其余臂为 0，`*_with` 包装仍只传 `error`；`bin/package.rs` `fail_with_exhaustion` 仅 `exhaustion=Some(5)` 时在 stage/status/5 之后追加第 4 个 u32（前缀不变），臂 1–4 与其它 stage 字节不变。host `bootstrap_heap` 10 项测试通过（新增 TakeResult 恒 `WouldBlock` 走满 64 次→exhaustion 5/step 2 回归；既有 AuditUnavailable 走满轮补 step 6 断言）；`runtime-native --lib memory` 11 项通过（该模块受 `c4-memory-import` 门控，原样无 feature 命令 0 条 memory 匹配，故带 feature 复跑）；`scriptos-package` RV64 nightly-2026-07-20 check-only 通过。**只有 host 源码能区分末步，step=2 目前只是 host 测试值，无 guest 读数**；guest ELF 未重编、raw 未重签、未跑 QEMU，`HEAP_PROGRESS_LIMIT`=64 与 `PACKAGE_CALL_DEADLINE_TICKS` 未动，**5.3/5.7 不勾选**。

**2026-09-30 armed_key 缺席臂（0xba144）与 transact_anonymous 0xa 立即数（0xfa758）只武装三轮：各 180s 均 0 次命中（临时§359）**：对 §352 同一 raw（sha `5b99c81f…`）两段会话纯 GDB 命令文件协议、one-shot（命中即 printf pc/ra/a0 并读停点 guest 两字节后 quit，不 continue 进循环，0 命中也停）。武装偏移先 llvm-objdump 现核：`preflight_anonymous_view_reservation`（起点 0xb9f42，`armed_key().is_none()` 失败臂 fault.rs:9026–9028）内 0xba144=`4529 li a0,0xa`、ret 在 0xba162；`transact_anonymous`（起点 0xfa38e，至 0xfb362）体内恰两条 0xa 立即数 0xfa648/0xfa758。三轮 HS `_enter_formal_boot_kernel`（0x80200534）均命中读 kernel_base=0x5b877000 后 delete、`info breakpoints` 确认为空；随后只武装 0x5b931144（=base+0xba144，两轮）与 0x5b971758（=base+0xfa758，一轮）各挂满 180s 看门狗收尾，**0 次命中，无 pc/ra，停点 guest 字节核对不适用（ELF 侧 4529 已静态核对）**。父代理对轮 1 武装地址（0x5b971344）的质疑经生成命令文件与 gdb 回显排除，未复跑同地址、按其第二口径改核 0xfa758；该形态 §358 已证能交付停点、本轮无 stop/continue 循环，0 命中不能完全排除 §356 stub 因素但更支持 guest 未经过该 PC。原 raw 前后 sha 均 `5b99c81f…` 不变，三份私有副本终态均 `d23f7f71…` 与既有各轮同值。**命中前不把 armed_key 缺席臂或 0xa 立即数当 Package 64 次耗尽的原因，密钥问题不写成已修复**。证据 `target/review-2026-09-30/armed-key/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 只武装 0xfa328 复跑：5 次命中槽值全 0，无 10；第 5 次后停点不再交付（临时§358）**：按父代理纯 GDB 命令文件两段会话协议（无 Python stop 回调，continue 只在 commands 内）对 §352 同一 raw（sha `5b99c81f…`）复跑。开始时 1234 被上一轮活跃会话占用，该会话退出、端口空闲后执行。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5b877000（与 §353/§357 同值）后 delete，第二段武装 kernel_base+0xfa328=0x5b971328，读 u32@($sp+0x264)：**slot 序列 0,0,0,0,0（5 次命中，sp 均 0x5c2d5080），没有 10**；无候选返回地址。第 5 次 in-loop continue 后无更多命中、无错误输出，目标持续运行直到 180s 看门狗杀 QEMU（Remote connection closed）；40 次上限未达，无法区分 guest 真实不再经过该 PC 与 §356 已证的 stub 状态机停止交付，与 §356 纯 CLI 轮 5 命中形态一致，与 §357 的 39×(-1) 口径不冲突（此 5 点非 op7 完成点）。原 raw 前后 sha 均 `5b99c81f…`，私有副本跑后 `d23f7f71…` 与既有各轮同值。证据 `target/review-2026-09-30/return-slot/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 槽读点最终读数：MM op7 重试循环 39 次完成全部 -1，无 10；§353 WouldBlock=10 被修正（临时§357）**：对 §352 同一 raw 按 §356 读点口径（u32@($sp+0x264)、`0xfa328` `lw` 执行前、不读 a0）再观察。偏离"只武装 0xfa328"：跨完成边界预装使 guest 冻结（§356），改用 §353 轮已验证的 basic-entry op7 过滤后再武装。basic 283 停点 + slot 39 停点全部交付，**39 次 op7 完成槽值全部 0xffffffff(-1)，无 10**；323 周期后会话死亡（gdb+QEMU stub 快速 stop/continue 缺陷，§356），180s 收尾。**修正 §353：首次 op7 交换槽值 -1 非 WouldBlock，ret-a0=0xa 是过渡值**；"WouldBlock 前最后调用的函数"在可达窗口无答案。原 raw 前后 sha 均 `5b99c81f…`。证据 `target/review-2026-09-30/would-block/`。**5.3/5.7 不勾选**。

**2026-09-30 停点机制排查：纯 CLI 可交付停点；Python stop/原生条件/HS-True 三路均不可靠（临时§356）**：原生条件立即死亡（无交付）；HS True 后 continue 被吞（早 detach，guest 自由跑完 boot，run.raw=`59212f71…`）；纯 CLI（delete+info 验证+hbreak 循环）交付 5 次 u32=0x0 后第 6 次 continue 死亡。跨完成边界预装 0xfa328/0xfa9fe 时 guest 本体冻结 ~+61s（run.raw=`d23f7f71…`）。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 `0xfa32c` 读点：a0 已是 0；`dispatch_anonymous` 无 fp，帧链不可行（临时§355）**：条件与 Python stop 并存时条件被无视，5 次命中 a0=0x0、s0=fp=0x1 后会话死亡；s0 是数据临时寄存器（`0xfa08a slli`），ra 槽 `0x428(sp)`、帧 0x430，fp=0x1 走 `fp-8/fp-16` 首层即未映射。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 ret 处读 a0：a0 不是 `transact_anonymous` 的 Result 判别值（临时§354）**：ret BP（0xfa9fe）5 次命中 ra=kernel_base+0xfa328、a0=0x5c2d52d0=sp+0x250（`0xfa30c addi a0,sp,0x250` 调用参数残留）、s0=0x1；§353 的 a0=0xa 读数不能当状态。5 次后 gdb 停止交付停点、目标冻结。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 MM 首次 op7 交换返回 WouldBlock=10，guest 返回位 ecall+4（临时§353）**：对 §352 同一 raw 再做一轮只读硬件断点观察（全 Z1、只读、tcp/1234 空闲、180s、stop cap 30；kernel_base=0x5b877000 现取；原 raw 前后 sha 均 `5b99c81f…`，写盘由私有副本 `mm-pending/run.raw` 承载，跑后 `d23f7f71…`）。断点链全部 llvm-nm/llvm-objdump 现取，不与 `formal_trap_entry`/`formal_restore_leaf` 相交：HS `_enter_formal_boot_kernel`（0x80200534，命中读出 kernel_base 后 disable）→ kernel `formal_handle_mm_capability_basic`（kernel_base+0xe6028，仅 MM 路由；op 过滤用二进制实际字段 u32@(a5+0x28)==7，`formal_handle_mm_capability` 路由器与 `dispatch_layout_memory_control` 同偏移交叉验证；90 次非 op7 调用 op=1/3/5/6/0xffffff00 直接 continue）→ 首次 op=7=`MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS` → `MemoryControlAuthority::transact_anonymous` 唯一 ret（link 0xfa9fe，全函数仅一条 `8082 ret`；该函数无 trap frame 参数，按父代理定案在 ret 读 a0/ra）。读数：**a0=0xa=10=`KernelStatus::WouldBlock`**（ra=kernel_base+0xfa328，调用方 `dispatch_anonymous` 内）。guest 返回位置由该 op7 停点实参给出：ecall sepc=a2=0xbc74a15e=MM link **0x1415e**（MM 全 ELF 唯一 `ecall`，即 `runtime_native::trap::invoke` 的 asm，crates/runtime-native/src/trap.rs:2092），resume=a3=0xbc74a162=link **0x14162**，MM 运行基址 **0xbc736000**（页对齐，两地址均落指令边界，交叉一致）；resume 起 16 字节 `e82e sd a1,0x10(sp)`、`01753713 sltiu a4,a0,0x17`、`177d addi a4,a4,-1`、`00a76433 or s0,a4,a0`。对应 MM registry：`progress_anonymous_operation` 在 `mm_registry_anonymous.rs:1475` `exchange(operation.kernel_request(action)?)`，1477–1489 行把 WouldBlock 收成 `MmSystemMemoryReply::Failed(Pending)`；首次交换 action 按 1470–1474 行循环首项为 Prepare（自唯一一次 op7 观察推断）。WouldBlock 只是观察记录，未修复；**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂编入签名镜像；guest 读出 arm=5（临时§352）**：§351 的耗尽臂按 `verify-formal-abi.sh` 同参编入 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract 含 lto=fat，不重建其它根）：ELF `456e2b82…`→`e83344da…`，其余十根 ELF sha 逐一不变；`build-c3-profile-source` 按脚本 426–470 行同参两次生成逐字节相同（48B 公开 provenance fixture 按脚本 420 行 printf 原样执行、只写 `target/review-2026-09-30/package-arm/`）后安装 checked profile：`3adfb56e…`→`8b56881f…`，页预算按 profile-regen 同一算法实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048；HS/kernel 按脚本 profile 比较之后的块重编（`a6fc4560…`→`e725a966…`、`8d98156a…`→`5d4c3609…`，栈大小未动）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/package-arm/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `5b99c81f…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具按任务要求先以不存在路径实证其真读镜像（`boot_generation.rs:3012` panic NotFound）再以真路径通过（1 passed/0 failed/1079 filtered）。随后按 §348/§350 同一协议做只读硬件断点观察（全 Z1、只读、1234 空闲、11 stop < 40、180s 墙钟收尾；kernel_base=0x5b877000 现取；断点偏移与 trap/restore 禁区不相交）：Ready = **7**；ReadyFailed 去重 **1** 次（frame a0..a5 全读）：op=4、status=**14**=`KernelStatus::ResourceExhausted`、digest 32 字节 `651126391c204ac4462a45380eb69bc590daddbe6ac07c3b8978a49b1cc6447a`；整 32 字节复算 = BLAKE3("ScriptOS Package Failure v1\0"‖u32le 9‖u32le 14‖u32le 5)，即 §351 新三段公式（同一检查器对旧 `42b2349a…` 复算回旧两段公式，自证）；arm（digest 字节偏移 8 的那个 u32，即 a3 低 32 位）= **0x38452a46 = 944056902**，对应耗尽臂 5（`HEAP_PROGRESS_LIMIT` 进度上限走满，同 §304 形态）。ProcessExit **1**（形态同 §350）。arm 只是分类证据：新代码进镜像由整段匹配新公式证明，Package 耗尽本身未修复。§345 旧 raw 全程 `1f901b29…`、§350 raw 全程 `1890ae93…` 不变（写盘由私有副本 `package-arm/run.raw` 承载，跑后 `d23f7f71…`）。七 ≠ 十一，root 身份无证据不判定。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package Heap/ResourceExhausted 失败摘要追加耗尽臂 u32（临时§351）**：针对 §350 确认的 Package `fail(Heap=9, ResourceExhausted)` 旧两段摘要分不出失败臂，`bootstrap_heap` 三个驱动循环改出 `*_reporting` 返回 `DrivenHeapError{error, exhaustion}`（1=Allocator、2=provider Pending、3=CapacityExceeded、4=Unavailable、5=进度上限走满，其余错误仍 0 且 status 不变），原 `*_with` 变 `map_err` 包装；`bin/package.rs` `zeroed`/`GlobalAlloc::alloc` 改调 reporting，exhaustion≠0 时 ReadyFailed 摘要在 stage/status 两字后追加该 u32，exhaustion=0 与其它 stage 字节不变，KernelStatus 数值、64 次进度上限、对外 `KernelCallError` 与 dealloc WrongState 均不动。host 侧 9 项 `bootstrap_heap` 测试（含 2 条新分类回归）与 `scriptos-rv64` 两 bin check-only 通过；本轮只改 host 源码，guest ELF 未重编、raw 未重签、未跑 QEMU，已签镜像里的两段摘要不变，新第三字留待下一次真实失败观察。**5.3/5.7 不勾选**。

**2026-09-30 Identity 失败摘要编入签名镜像；本轮 ReadyFailed 是 Package（临时§350）**：§349 的 `recovery_failure` 摘要按 `verify-formal-abi.sh` 同参编入 guest。只重建 `scriptos-identity`（nightly-2026-07-20、identity codegen contract，不重建其它根）：ELF `883887a4…`→`f2c88188…`；`build-c3-profile-source` 按脚本 426–470 行同参两次生成逐字节相同（48B 公开 provenance fixture 只写 `target/review-2026-09-30/identity-class/`）后安装 checked profile：`651426a7…`→`3adfb56e…`，页预算按 producer image plan 实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048 不变；HS/kernel 按脚本在 profile 安装后重编（`34bb297e…`→`a6fc4560…`、`35a4679f…`→`8d98156a…`，栈大小未动）；`build-c3-raw-image` 按 3022–3088 行同参签出新 raw `target/review-2026-09-30/identity-class/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `1890ae93…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具按任务要求先以不存在路径实证其真读镜像（在 `boot_generation.rs:3012` panic NotFound）再以真路径通过（1 passed/0 failed/1079 filtered）。随后按 §348 同一协议做只读硬件断点观察（全 Z1、只读、1234 空闲、11 stop < 40、180s 墙钟收尾；kernel_base=0x56027000 现取；断点偏移与 trap/restore 禁区不相交）：Ready = **7**；ReadyFailed 去重 **1** 次——本轮把 frame a0..a5 全读（补上 §348 未读的 guest a5/frame+0x78）：op=4、status=**14**=`KernelStatus::ResourceExhausted`、digest 32 字节 `42b2349ab41af0a1927f407b8e73c67dc57c97c49e53f17ae09c20f791e9ce90`；整 32 字节复算 = BLAKE3("ScriptOS Package Failure v1\0"‖u32le 9‖u32le 14)，即 **Package** `fail(Stage::Heap=9, ResourceExhausted)` 旧两段公式，与 §303/§314 记录的 `42b2349a…` 逐字节同值。按任务口径记录 class（digest 第 3 个 u32）=0x7b407f92、detail（第 4 个 u32）=0x7dc6738e——但 status≠WrongState 且整段匹配 Package 两字公式，这两个字只是该公式摘要的散列字节，**不是** Identity 的类别/细目编号；本轮没有出现 Identity 源的 ReadyFailed，§349 新摘要在 guest 上的实际读数仍未获得。ProcessExit **1**（形态同 §348）。§345 旧 raw 全程 `1f901b29…` 不变；新 raw 前后 sha 不变（写盘由私有副本 `identity-class/run.raw` 承载，跑后 `b93ed17b…`）。七 ≠ 十一，root 身份无证据不判定。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity 恢复失败摘要区分类别（临时§349）**：针对 §348 只能读出 stage=5 + `WrongState=22` 分不出类别的失败摘要，host 可编译的 `identity_raw::recovery_failure(stage, error)` 在保持 `Source(Kernel)` 旧两段公式（`kernel_call_failure_status` 映射 + 前缀/stage 不变）的同时，给其余收成 `WrongState` 的失败在原 stage/status 两字后追加 class/detail 两字：Protocol=1、`Provider(status)`=2/detail=status、Body=3、History=4/detail 按 `creation::Error` 十二项显式编号（Format=1…Membership=12，无 repr 不用 `as u32`）、ObjectBinding=5；`bin/identity.rs` 恢复失败分支改调该函数再走原 `boot_root_ready_failed` 收尾，`fail()` 与其它 stage 不动，无新内核 ABI/错误枚举。host `identity_raw` 8 测试通过、`scriptos-identity` check-only 编译通过；guest 未重编/重签/未跑 QEMU，新摘要尚无 guest 观察。**5.4/5.7 不勾选**。

**2026-09-30 只读硬件断点观察：Ready 7、ReadyFailed 1、ProcessExit 1（临时§348）**：已读 digest 前 24 字节按小端还原，是 Identity `Stage::Recovery=5` + `WrongState=22` 失败摘要的前缀（最后 8 字节未读）。对同一 §345 signed raw（原 raw 跑前跑后 sha256 均 `1f901b29…` 逐字节不变；启动写盘由私有副本 `target/review-2026-09-30/ready-count/run.raw` 承载，跑后 `ff4270d4…`，与 §347 副本同值）与 HS `34bb297e…`、kernel `sos-kernel-formal-c3` `35a4679f…`、固件 `e176b0bb…`，按 `verify-formal-c3-qemu.sh` 95–103 行同一 QEMU 参数另加 `-gdb tcp::1234 -S` 自跑轻量只读硬件断点观察（gdb 17.2、QEMU 11.1.1，1234 预先确认空闲）。符号本次用 `llvm-nm -a` 现取（未沿用旧文档 `0xe4776`）：HS `_enter_formal_boot_kernel`=0x80200534，命中一次后 disable（未 delete）；kernel 是链接基址 0 的 PIE，运行地址=kernel_base+链接偏移，kernel_base=0x51d13000 由 HS 入口停点读 BootKernelTrapFrame+0x100（kernel entry sepc）取得并通过页对齐/高位 VA 校验；kernel ELF 内断言 6 个断点偏移（最小 0xe2718）与 `formal_trap_entry`[0x25c,0x3d0)、`formal_restore_leaf`[0x460,0x53c) 不相交，通过。全程 11 次 stop、全硬件断点、只读（`debugger_wrote_guest_memory_or_registers=false`）：Ready（`formal_handle_boot_root_ready`）**7** 次、ReadyFailed 去重 **1** 次（分派入口与 ordinary 路由各停 1 次，1ms 内同 sepc/status；frame 读 op=4、status 0x16=22=`KernelStatus::WrongState`、sepc=0xa84c66a6）、ProcessExit（`formal_handle_process_exit`）**1** 次；`pm_ready_failed`/`ordinary_process_exit` 0 次。第 7 次 Ready 后约 3s 失败、随即 ProcessExit，之后静默到 180s 收尾（GDB 停顿计入 guest 时钟，时序只记不判）；qemu.log 46 行形态与 §347 逐字一致，锚点后仍无任何 UART 输出。七次 Ready 不是十一根完成：本观察不带 root 身份证据，是哪七根不判定，失败 root 也不判定。摘要 `target/review-2026-09-30/ready-count/summary.txt`。**5.7 保持 `[ ]`**。

**2026-09-30 无断点 180 秒 UART 观察（临时§347）**：对同一 §345 signed raw（运行前后 sha256 均 `1f901b29…` 逐字节不变；启动写盘由私有副本 `target/review-2026-09-30/uart-180/run.raw` 承载，运行后 `ff4270d4…`，保留）与 HS `34bb297e…`、固件 `e176b0bb…`，不用官方 harness（其在 `entering formal kernel` 锚点即退出），按 `verify-formal-c3-qemu.sh` 95–103 行同一 QEMU 参数自跑：墙钟 180s 后仅对该 pid 发 SIGTERM，进程正常退出。`uart.log` 共 46 行/4051 bytes：`entering formal kernel` 出现 1 次（行 45），此后直到 180s 无任何 guest 输出；Ready/ReadyFailed/CryptoReady/PANIC/FAILED/Heap/ProcessExit 计数全部为 0（行 21 RustSBI 横幅含小写 “ready”，与 SoS Ready 事件无关）。只记录看到的行：这不是十一根 Ready，也不是 CryptoReady；静默原因本观察不判定。摘要 `target/review-2026-09-30/uart-180/summary.txt`。**5.7 保持 `[ ]`**。

**2026-09-30 stage-only QEMU 通过（临时§346）**：官方 `crates/boot/verify-formal-c3-qemu.sh` 对 §345 signed raw（`1f901b29…`，100663296 bytes）与 HS `boot-formal-c3`（`34bb297e…`）跑 stage-only QEMU（QEMU 11.1.1、timeout 60s，固件 `rustsbi-prototyper.bin` `e176b0bb…` 为既有产物未重建）：exit 0，锚点 `formal C3 QEMU stage-only/pass: authenticated source + private owner installed`，日志 `target/review-2026-09-30/formal-raw/stage-only.log`；harness 在临时目录私有副本上运行、退出即删，原 raw 运行前后 sha256 逐字节不变，无残留 qemu 进程。该脚本只检查这一行锚点即退出，不是十一根 Ready：只证明 authenticated source + private owner installed 进入 formal kernel，没有十一根 Ready、没有 CryptoReady。**5.6/5.7 不勾选**。

**2026-09-30 C4 signed raw 回读（临时§345）**：官方 `build-c3-raw-image` 按 `verify-formal-abi.sh` raw-image 段（3022–3088 行）同一参数重建 signed raw：前置核对十一根 ELF、HS `boot-formal-c3`（`34bb297e…`）、kernel `sos-kernel-formal-c3`（`35a4679f…`）、Package ELF（`456e2b82…`）与 checked profile（`651426a7…`）逐字节同 §344；既有外部测试 boot key（`…epoch6-boot.der`）仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读取、未复制、未新造。新 raw `target/review-2026-09-30/formal-raw/formal-c3.raw` 100663296 bytes（= `FORMAL_RAW_IMAGE_BYTES`）sha256 `1f901b29362dac093aeb57441c196163e62bf2399eb31b4315df09704222b06b`；`target/review-2026-09-16*`/`target/review-2026-09-22*` 旧镜像未触碰。随后按脚本 3086–3088 行同一命令（stable RUSTC/CARGO、`RUST_MIN_STACK=67108864`、features `formal-c3,c4-memory-import`）跑 `formal_signed_raw_image_passes_kernel_root_semantics`：roster 认证 slot header→payload/bundle 校验→`verify_boot_root_plans` root 语义准入，`1 passed; 0 failed`。日志 `target/review-2026-09-30/formal-raw/{build-raw,kernel-test}.log`。不是 QEMU、无十一根 Ready。**5.3/5.6/5.7 不勾选**。

**2026-09-30 正式脚本前缀通过（临时§344）**：官方 `crates/boot/verify-formal-abi.sh` 在 §343 新 checked profile（仍 `651426a7…`）上完整运行至缺 key 预期终点：host（default 与 c4 feature 两组 `--lib --release`）、cross（none-elf check、`scriptos-rv64` 十一根重建）、profile 整代 `cmp -s`、HS 栈与 kernel ELF/反汇编/调用图门、十一根 Native call-depth、debt（`architecture debt did not increase`）、rustfmt 与 `git diff --check` 全部通过后打印 `formal ABI host/cross/ELF/debt enforced gates passed`；HS `boot-formal-c3`（813160 B，`34bb297e…`）与 `sos-kernel-formal-c3`（2436400 B，`35a4679f…`）在 profile 比对成功后按脚本重编，`scriptos-package` 复现 `456e2b82…`。该行之后仅因 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 未设置 exit 2；未签 raw、未跑 QEMU、无十一根 Ready。日志 `target/review-2026-09-30/formal-prefix/verify.log`。**5.3/5.6/5.7 不勾选**。

**2026-09-30 checked profile 整代重生（临时§343）**：官方 `build-c3-profile-source` 按 `verify-formal-abi.sh` 同一 CLI（本次重建的十一根 ELF、`--stack-bytes 131072`）整代重生并替换 `machines/qemu-virt-m1-profile.rs`，第二次生成 `cmp -s` 逐字节通过。11 个 role 各仅 plan/context/image-bytes/revision 四个 digest 变化（128KiB 栈与当前源码所致），handle/ready digest 不变；旧 Package 局部补丁作废。按 kernel blueprint 准入口径实测每根 virtual/preserve/resident 均在 1024/1024/1024 内，workspace 合计 1681/1340/1659 ≤ 4096/2048/2048；Package 2MiB heap 是 NativeHeap→MM 运行期匿名记账，不在 image plan。未签 raw（`SCRIPTOS_C3_BOOT_SIGNING_KEY` 未设置）、未跑 QEMU、无十一根 Ready。**5.3/5.6/5.7 不勾选**。

**2026-09-22 复核优先（临时§341–342）**：已修复缺 Ed25519 严格验签、历史 policy 被误当当前 trust、完整 Native 验证未进入 Entry 三处问题。Package 现在通过原 MM-backed heap 保留完整对象，并调用共用 Native content/profile/ELF 核心；实际 RV64 ELF 零运行时重定位，完整调用图 116096 bytes，Native 根统一预算改为128KiB。当前两包的同工具链 host heap 探针峰值15页，2MiB arena 可容纳；这不代签真实 MM/Ready。下一步须按新 ELF/栈/heap 成本核对并重生成整代 profile，现 checked profile 仍是旧工件。无断点120秒只有进入 formal kernel 的 UART 证据；不由旧断点时间差直接选抢占或增加100ms。**5.3/5.6/5.7 不勾选**。

**2026-09-22 当前切片（要定的是就绪抢占，不是到点抢占，临时§340）**：设备中断把 RNG 标成 Ready 后仍回到正在跑的 root。等到 deadline 再抢占，`wait_device` 会变 `DeadlineExceeded`，RNG 走 `Cancelled` 并 reset，还是没有第二次 Success。两条：中断就绪时切到 RNG，`1_000_000` 不动，kernel 变了所以重签，policy epoch 不动；或连同“调度余量不在这 100ms 里”一起改 ceiling。§336 晚 21130，§332 另一次晚 44930，没有一个已知够用的新数字。**5.7 不勾选**。

**2026-09-22 当前切片（100ms ceiling 和 idle-only timer 选不出改法，临时§339）**：第二次填后 describe 仍晚 21130 tick。RandomInterface v1.1 / D125 把单次 source 封在 100ms，调度余量在 400ms，改数字要新 machine generation。调度文档把首次 timer 限制在 idle，不抢占正在运行的 root。direct handoff 不在 production composite，M1 明确不验收。yield 也到不了 RNG。两条都要你定：按现有 WaitCore 抢占，或连同那句调度余量一起改 ceiling 并重新签名。在此之前不改代码。**5.7 不勾选**。

**2026-09-22 当前切片（Entropy 等待后从下一个 slot 找 Ready，临时§338）**：§337 写反了。`formal_handle_ordinary_invocation_wait` 用 `preflight_formal_next_ready_target`，从当前 slot 的下一个开始，不从 0 开始。root 按 index 顺序占第一个空槽，Package 是 Entropy 的下一个。RNG 要绕一圈才到。一次 yield 也走同一个扫描，中间还有 Ready 就不会到 RNG。100ms 在 `invoke_start` 时已经固定。不加大常数，也不加抢占。**5.7 不勾选**。

**2026-09-22 当前切片（2.1ms 超时不是 Ready 的 Package 压过 RNG，临时§337）**：同一笔 §336。attempt 还剩 1625070 tick，没有截断。Ready 扫描取最低 thread slot；root 按 index 顺序占第一个空槽，所以 Ready 的 RNG 先于 Ready 的 Package。PM 进 `sleep_until` 后不是 Ready。Package 里让出只在它正占着 CPU 时有用，这次没证明这一点。剩下两条还没定：抢占当前 root，或改已封存的 100ms。**5.7 不勾选**。

**2026-09-22 当前切片（snapshot 之后取样，第二次 describe 仍晚 21130 tick，临时§336）**：新 raw `a91d3006…`。两次都给满 `0xf4240`，attempt 没有截断。第二次从取样到填后 describe 1020900 tick，`a0=1`，状态 8，晚 21130 tick。停点只比 implied now 晚 230 tick。这次没有把 1020900 拆成投递和设备等待。不从这笔数加大 `1_000_000`。抢占、Pending 轮询让出、改已封存 ceiling，都还没定。**5.7 不勾选**。

**2026-09-22 当前切片（100ms 改到 snapshot 返回之后取样，临时§335）**：source endpoint 的 `maximum_call_ticks` 是 1_000_000，attempt deadline 放进 invoke 会被内核拒绝。snapshot 字节里的 attachment 用 attempt deadline；snapshot 系统调用仍用取样前的 `earlier(now+1_000_000, attempt)`。snapshot 返回后再取一次 `now`，invoke 和 `SourcePending` 用这个新的 100ms。RNG 不改。常数和 policy epoch 不改。ELF 仍会变。**5.7 不勾选**。

**2026-09-22 当前切片（现有契约选不出第二次 batch，临时§334）**：抢占运行中的 root 是调度文档明确后置的扩展。把晚到的 `wait` Success 改成 `DeadlineExceeded` 只会让 RNG 走 `Cancelled` 并 reset，仍然没有第二次 batch。`DescribeLocalWindow` 必须带未过期的有限 deadline，不能改成 0。heap 的 64 次 Pending 轮询不让出，但 D131 的 yield 不覆盖它，这次也没点名是谁占着 CPU。三条路都还没定：抢占、在 Pending 轮询里让出、或改已封存的 100ms。**5.7 不勾选**。

**2026-09-22 当前切片（再停 receive 后第二次 describe 成功，临时§333）**：这不是 §332 那次。第二次选择到 receive 553790 tick，设备等待 68490 tick，填后还剩 369800 tick。`formal_checked_sbi_time` 只在 resumable idle 里编程；invoke start 唤醒后仍回到调用方。运行中的 root 不会在别人的 deadline 上被抢占，所以 100ms ceiling 在那段时间里不被执行。要就这点做抢占，还是改 100ms 的起算或数值，都还没定。**5.7 不勾选**。

**2026-09-22 当前切片（同一次启动里第二次 100ms 全额给了，仍然晚 44930 tick，临时§332）**：attempt `0x10e0b860` 比第二次选择晚 1661620 tick，没有截断。第二次从选择到 `wait` 返回 1044720 tick，返回 `a0=0` 时已晚 44930 tick，填后 describe 状态 8。第一次填后还剩 140340 tick。还没把这 1044720 拆成投递和设备等待。先不改起算点，也不加大常数。**5.7 不勾选**。

**2026-09-22 当前切片（§330 的 773604 是减法错误，临时§331）**：同一 JSON 重算。第二次加法到紧挨着第二次 `wait_device` 的那次 receive 是 510980 tick，不是 773604。第一次是 747860。另一次启动的设备等待是 89840 和 63380 tick；那一次第二次返回时还剩 420820 tick。§329 那次返回晚 60740 tick 是另一次启动，不能和这 510980 相减。先不改 100ms 的起算点。下一步是同一次启动里同时看到 deadline 选择和填后 describe。**5.7 不勾选**。

**2026-09-22 当前切片（第二次等待成功时 deadline 已过，临时§329）**：同一 raw `fc4fba0f…`。第二次 `wait` 返回 `a0=0` 时，time `0x1181c5fc`，deadline `0x1180d8b8`，已晚 60740 tick。填后 describe 再晚 6710 tick，状态 8。第一次填后检查还剩 119800 tick。不能从这笔预算里再切一块给 describe。下一步需要取舍：加长 `ENTROPY_SOURCE_BATCH_DEADLINE_TICKS`（改 policy 并重新签名），或接受这次错过。不在内核里把晚到的设备唤醒改成超时，那也得不到第二次 Success。**5.7 不勾选**。

**2026-09-22 当前切片（第二次 Unavailable 是填完后的 describe 超时，临时§328）**：同一 raw `fc4fba0f…`。不停第一个 describe 时，第二次 commit `a2=5`，`ra` `0x1e68`。`0x1e56` 为 0。填后 describe 的 `0x2168` 第二次 `a0=1`，结果 `+0xc` 为 `KernelStatus::DeadlineExceeded`（8）。§327 的两次 Success 只在停在 `0x1d78` 时出现，不算这条路径。下一步：同一 deadline 覆盖 fill 和第二次 describe；修复必须在这块签名镜像上、不再打断 describe 时让第二次 describe 仍是规范成功。不改 deadline 数值、不抬 120s、不抬 heap。**5.7 不勾选**。

**2026-09-16 当前切片（第二次 Unavailable 跳过 reset，临时§325）**：`c4-epoch7-120s-describe-budget-hs-unav/` tag first。`0x1dc2` / `0x1e44` **0**。第二次仍 `0x1e64` Unavailable。`ensure_operational` 过了。下一步：execute 内层 describe invoke `0x1d78` 的 `a0`（0=Ok/window vs KernelStatus）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（RNG 两次 commit：Success 然后 Unavailable，临时§324）**：`c4-epoch7-120s-describe-budget-hs-rng/` tag first。`0x2d7a` **2 命中**：29.097 s Success epoch/seq 1/1（`0x21ca`）；29.261 s Unavailable（`0x1e64`）。`0x1e64` 是 describe/window 失败与 `reset_transport` 后 Unavailable 的共享 jal。仍 Heap/14。下一步：第二次 Unavailable 有没有走过 `reset_device` `0x1dc2`。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（一次 ingest，不是 CryptoReady，临时§323）**：`c4-epoch7-120s-describe-budget-hs-ing/` tag first。`0xf3e` reap 一次（28.873 s）然后 `0xbfa4` ingest 一次（28.884 s）。第一批只是 pair_start → DegradedNoEntropy。§322 两次 start vs 这一次 reap：第二次 fill 没被 reap。仍 Heap/14。下一步：RNG `entropy_source_reply_commit`（`0x2d7a`）几次。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（两次 start_source invoke 都是 Ok/Pending，临时§322）**：`c4-epoch7-120s-describe-budget-hs-src/` tag first。`0x2edc` 两次 `[sp+0x188]` tag **0**（Ok），Invocation gen 1/2。`0x196a` 仍 0。仍 Heap/14。下一步：`ingest_batch` `0xbfa4` 有没有吃到字节。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（Entropy 启了 source fill、从未 install，临时§321）**：`c4-epoch7-120s-describe-budget-hs-ent/` tag second。`0x3ca4` **2 命中**（28.487 / 28.636 s）；`0x196a` **0**。仍 Heap/14。下一步：两次 `start_source` 的 invoke 回什么（`0x2edc` Result tag）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（Entropy 从未 `fault.arm`，临时§320）**：`c4-epoch7-120s-describe-budget-hs-arm/` tag first。`0x9176a` 与 `0xba9e8` **0 命中**（含非 ASID-7）。Entropy Ready 28.3 s 已 late-arm。仍 Heap/14。Ready ≠ CryptoReady。下一步：Entropy Native 在 Heap/14 前有没有进 `install_boot_fault_key`（`0x196a`）或 `entropy_source_invoke_start`（`0x3ca4`）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（WouldBlock 生产者是 `armed_key().is_none()`，临时§319）**：`c4-epoch7-120s-describe-budget-hs-key/` tag first。第一次 ASID-2 命中 **`0xba144`**（`a0=0`），3 ms 后才是 `0xfa758`。Entropy Ready 早已发生；Ready ≠ key armed。仍 Heap/14。下一步：Entropy 在 Heap/14 前有没有走进 `fault.arm` / `dispatch_formal_boot_fault_key_install`（ASID 7）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（kernel WouldBlock 是 Reserve preflight `0xfa758`，临时§318）**：`c4-epoch7-120s-describe-budget-hs-kwb/` tag second。第一次 ASID-2 命中 **`0xfa758`**（`prepared()` 回 WouldBlock、Reserve 不落墓碑），`s8=10`。`0x10297e` 与 `0xfa648` **0 命中**。仍 Heap/14 `42b2349a…`。MM probe 0。下一步：`prepared()` 里谁回了 10——源码指向 `preflight_anonymous_view_reservation` 的 `armed_key().is_none()`（ELF `0xba144`）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（MM Prepare 回 WouldBlock，临时§317）**：`c4-epoch7-120s-describe-budget-hs-mm/` tag first。内联 `0x19de`：Prepare 交换 **WouldBlock=10** → `0x1934` Failed(Pending)。排序扫描 0 命中。`ra=0x1900` 钉 Prepare 不是 Commit。kernel-only 仍 Heap/14。下一步：kernel `transact_anonymous` 第一次 WouldBlock 是哪条臂（`observation()` PreparePending vs 已有 PreparePending vs preflight），**不要**武装 422 次 MM probe。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（第一次 Take 是 Failed(Pending)，s5==0，临时§316）**：`c4-epoch7-120s-describe-budget-hs-heap/` tag first。第一次 ReserveAnonymous Take **Failed(Pending)**（OperationId 5）。`0x8b6` 上 `s5==0`，64 步耗尽。**但**观察器在 `s5!=0` 时也停了 63 次，Take 不是无税。kernel-only 轻量仍 Heap/14，所以 64 步不够是生产事实。下一步：MM 侧第一次 Prepare/Commit 为何 Pending（不要再停 64 次循环），不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（kernel-only 仍是 Package Heap/14，临时§315）**：`c4-epoch7-120s-describe-budget-hs-light/` tag first。无 user BP。七根 Ready 后 Package Heap/14 `42b2349a…`，无 raw-store `[2,22,32]`。Occupied kernel-only 是 Heap/15，因为 describe 7 先杀死 raw-store。ceiling=1 让 describe Ok，Package 走到 `HEAP_PROGRESS_LIMIT=64`。下一步：命名生产路径上 64 步为何耗尽（先看第一次 ReserveAnonymous Take），不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（ceiling=1 describe 是 Ok，临时§314）**：HS 进 kernel。raw-store text `0x800ec000`（非 Occupied `0x87759000`）。tag second-corrected：ASID 6 三次 describe `0x800f2950` 均为 **Ok**（a0=0，窗 `e7804069…` 与 ELF 一致，长度 `0x1000`），`fail_after_ready` 0 命中。七根 Ready 后 Package Heap/14 `42b2349a…`。下一步：kernel-only 轻量 GDB（不武装 describe），看生产死亡是否仍是 Heap/14。**5.7 不勾选**。

**2026-09-16 当前切片（HS+kernel 已对 ceiling=1 profile 重建，临时§313）**：新 raw `86316410…`；HS `85de9e05…`；kernel `ff5a2dbb…`；plan digest `cd3677f7…` ≠ Occupied `4692e5f1…`。SOSBCTL1+32 仍 `8f40bb91…`（与 `b8ec02cf…` 同）。frozen/layout16/Occupied/`b8ec02cf…` 未覆盖。Ready 仍 `0xe4a54`，helper 仍 `0x15f264`，HS entry 仍 `0x80200534`。下一步：轻量 GDB，UART 须进 kernel，describe `0x6950` 不得是不容忍的 7。**5.7 不勾选**。

**2026-09-16 当前切片（HS 拒新 raw：machine-policy digest，临时§312）**：轻量 GDB tag first，UART `FAILED at protected-store`，未进 kernel，describe `0x6950` 0 命中。SOSBCTL1+32：新 raw `8f40bb91…`，frozen/layout16/Occupied 均为 `902458b9…`。HS `29a1094e…` 与 Occupied kernel 仍编进旧 profile。下一步：按官方 recipe 重建 HS + Occupied-helper kernel（现 profile），再新路径签名 raw；不覆盖 frozen/layout16/Occupied/`b8ec02cf…`。**5.7 不勾选**。

**2026-09-16 当前切片（ceiling=1 新路径签名 raw，临时§311）**：官方十一根 Native ELF + `build-c3-profile-source` + `build-c3-raw-image`。新 raw `target/review-2026-09-16/c4-epoch7-120s-describe-budget-raw/formal-c3.raw` `b8ec02cf…`。kernel 仍 Occupied `1b2d4691…`，plan digest 仍 `4692e5f1…`。profile `a023a92a…` 与 Occupied `4bc62fff…` 不同；raw-store/Package/Identity Buffer Borrow `maximum_operation_budget` 八处 0→1。frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…` 未覆盖。guest 未跑。下一步：轻量 GDB，describe `0x6950` 不得是不容忍的 7。**5.7 不勾选**。

**2026-09-16 当前切片（host Borrow ceiling 0→1 已落地，临时§310）**：raw-store / Package / Identity encode+policy 按 block 先例改为 1。kernel `descriptor_budget` 4/4：1 能 describe，0→BudgetExceeded，2 过不了 policy。ready-fact pin 随 Package/Identity 规则改为 `7fb22e61…`（live 打印一致）。Occupied kernel / helper / 窗 / 签名镜像未动。guest 仍是旧 Native ELF（ceiling 0）。下一步：官方重建十一根 Native ELF + profile source + **新路径**签名 raw（kernel 仍 Occupied `1b2d4691…`），不覆盖 frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…`。**5.7 不勾选**。

**2026-09-15 当前切片（describe 7 是 grant BudgetExceeded，临时§309）**：源码唯一，不跑 GDB。`route_buffer_describe_local_window` 在 `describe_local_bulk_buffer` **之前** `permits(BUFFER_READ, now, 1, …)`。`raw_store_service` Borrow 附件 `operation_budget_ceiling: 0`，`restrict` 把 minted grant 收成 0，`1 > 0` → **BudgetExceeded** → 7。窗口 `provider != binding.provider()` **走不到**。resolve 要 BUFFER_READ，附件 rights 含 READ，不是 RightsDenied。税路径 deadline 先返回 8（§303）。先例：2026-09-08 block encode+policy ceiling=1。下一步须授权：raw-store（及同一缺口的 Package/Identity）wire+policy 0→1，重建 profile/ELF/签名 raw。不改 Occupied helper，不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（生产死亡是 describe OperationDenied=7，临时§308）**：`c4-epoch7-120s-occupied-borrow-describe-fail/` tag **second**。describe Result `0x6950`：**Kernel(OperationDenied=7)**，不容忍。`fail_after_ready` ra = text+`0x69c2`（describe）。然后 `[2,22,32]` + Package Heap/15 `cd84b16c…`。guest bytes 与 ELF 一致。tag first 是税（0 命中、Heap/14）。Occupied helper / reply 17 **不在生产死路上**。下一步：为何 `DescribeLocalWindow` 回 7（grant RightsDenied/BudgetExceeded/Revoked 或 `describe_local_bulk_buffer`）。不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（生产路径到不了 reply_commit，临时§307）**：`c4-epoch7-120s-occupied-borrow-prod-commit/` tag **first**。raw-store Ready 后只武装 `0x12320`（ASID 6）。**0 命中**。仍是 `[2,22,32]` + Package Heap/15 `cd84b16c…`。Occupied helper 不在这条死路上。ELF 候选：`describe_runtime_buffer` `0x6950` 不容忍 OperationDenied=7 → `0x69ba` `fail_after_ready`。下一步：Ready 后武装 describe Result `0x6950` + `fail_after_ready` `0x3e4a`，读 status 和 ra。**5.7 不勾选**。

**2026-09-15 当前切片（轻量 Occupied 生产死亡仍是 Heap/15，临时§306）**：`c4-epoch7-120s-occupied-borrow-light-death/` tag **first**。只武装 kernel Ready / ReadyFailed / ProcessExit-continue / gate / idle。七根 Ready 后 1.4s：raw-store ASID 6 **`[2,22,32]`**（`fail_after_ready`），然后 Package Heap/**15** ProcessExiting `cd84b16c…`，再 PM `[2,16,6]`。这是 §293/§294 形状，不是 §303 的 Heap/14。§303 第一次 reply **DE=8** 是 serve 观察器税；Occupied helper **未在无用户态 BP 的路径上改变死亡**。下一步：raw-store Ready 之后只武装第一次 `reply_commit`（ASID 6），读生产路径的 commit 状态（17 vs 7 vs 其它）。不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（Reserve 信封是 Reserved，不是 Pending，临时§305）**：`c4-epoch7-120s-occupied-borrow-mm-pending/` tag **second**。Package 第一次 ReserveAnonymous id 2 Take：**transport=0 / provider Success / `Reserved { reservation=0x100000007, gva=0x88ce0000 }`**。MM Pending 五站在该 constructor 之后才武装，**0 命中**。随后 CommitAnonymous id 3 开工；Identity Recovery/WrongState `0ff59993…` 收代。tag first 同样是 Reserved（解码器用错 OperationId）。未授权 tag **third**：同一 Take 是 **Failed(Pending)**，constructor 重放 id 2 一次，MM 五站仍 0 命中（武装晚于第一次 progress），仍是 Identity `0ff59993…` 收代。§304 的 13× Reserve Pending 是 package-heap 64 个 invoke 停点烧掉 0.1s 窗。下一步：轻量 ReadyFailed-only。**5.7 不勾选**。

**2026-09-15 当前切片（Package Heap/14 是 `HEAP_PROGRESS_LIMIT` 耗尽，临时§304）**：`c4-epoch7-120s-occupied-borrow-package-heap/` tag **second**。`allocate_zeroed_with` **arm 3**：PC `0x1030`、`s5==0`。`fail(9,14,0)`，digest `42b2349a…`。13× ReserveAnonymous id 2。信封当时没读。§305 用信封推翻「生产路径一直 Pending」。冻结/layout16/Occupied 未动。**5.7 不勾选**。

**2026-09-15 当前切片（第一次 reply 不再是 17，是 DE=8，临时§303）**：Occupied raw `33dcaaf7…` GDB serve `c4-epoch7-120s-occupied-borrow-serve/` tag **second**。第一次 `raw_store_reply_commit` **DE=8**（容忍），无 `[2,22,32]`。Package Heap/14 `42b2349a…` 由 §304 钉成 arm 3。冻结 `3dc4260c…` / layout16 `de464f53…` 未动。**5.7 不勾选**。

**2026-09-15 当前切片（Occupied kernel 已打进新 raw，UART-only 不能判别 17，临时§302）**：新 ELF `1b2d4691…`（2436392 B）打进新路径 raw `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-raw/formal-c3.raw` `33dcaaf7…`，plan digest `4692e5f1…` ≠ layout16 `08f8e58b…` ≠ frozen `ca02c475…`。冻结 `3dc4260c…` / layout16 `de464f53…` 未覆盖。UART-only 私拷 `e3623e8f…`：C4 名字空间与死亡盘 `ad01b019…` 相同。§303 用 GDB 钉死第一次 reply 是 8 不是 17。**5.7 不勾选**。

**2026-09-15 当前切片（Occupied Borrow helper 已落地，临时§301）**：`preflight_borrowed_request_attachment` 现在也认 `Occupied { object, Borrowed(scope) }`；Reserved 臂 fail-closed 不变；仍不看 deadline/revocation。host `borrowed_request_attachment_survives_delivery` 与 `delegate_consumes_depth_and_borrow` 独立复跑通过。未改 `prepare_reply`、raw-store 容忍集、`PACKAGE_CALL_DEADLINE`。§302 已把 helper 打进新 raw。**5.7 不勾选**。

**2026-09-15 当前切片（Reply 17 是 Receive 之后仍按 Reserved 查 Borrow，临时§300）**：C4 reply `is_pending` 块复用了 Receive **前**的 `preflight_borrowed_request_attachment`（只认 `Slot::Reserved { published: true, Borrow }`）。`commit_bounded_receive` 对 bulk 已 `commit_request_attachment_delivery`：Reserved→**Occupied**。guest Receive Ok 208B 之后槽已是 Occupied，helper 空选 → **17**。不是 grant 过期（该函数不看 deadline）。host `prepare_reply` 过期是 **DeadlineExceeded**（trap Ok，raw-store 吃 8）。即使 describe 不 DE，reply 仍会 17。加长 `PACKAGE_CALL_DEADLINE`、raw-store 容忍 17 都不对。拟修：helper 在 post-delivery 也认 `Occupied { Borrowed(scope), object }`。§301 已落地 helper。**5.7 不勾选**。

**2026-09-15 当前切片（17 来自 `preflight_borrowed_request_attachment` `0x9b046`，临时§299）**：`c4-epoch7-120s-layout16-preflight-stale-line/` tag **second** 确认（first 同形，epilogue `ra=0x47bda04a`=`kernel_base+0x9b04a`）。describe DE → `bulk_buffer_for_invocation` `0x9aff2`（Ok(Some)，源码 Err 只有 2/7）→ **`capability::preflight_borrowed_request_attachment` `0x9b046`** → epilogue `0x9a4ce` **s5=17** → handler `0xea86a` s4=17 → user-mode commit 17 → `[2,22,32]` → Package Heap/15 `cd84b16c…`。`0x9b19a` / `0x9b066` / `0x9af64` **0** 次。盘 `ad01b019…`。冻结 `3dc4260c…` 未动。host 过期 reply 是 DE。§299 当时把 17 说成 grant 过期，§300 更正。不改 production、不加长窗、不容忍 17。**5.7 不勾选**。

**2026-09-15 当前切片（StalePermit 来自 preflight 臂 `0xea86a` / s4=17，临时§298）**：`c4-epoch7-120s-layout16-reply-arm-live/` tag **second**（first 是 Identity Recovery 分叉）。describe DE @68.803 → 插入四臂（user SATP **未**读 kernel VA）→ **唯一**命中 `preflight_formal_active_provider_reply_into: Err` @`0xea86a` / `0x47c2986a` @68.810，**s4=17**，guest `9720ffff`=ELF，satp raw-store `0x8000600000047ce8`，window=true；bulk / `!current_is_exact` / revalidate / wake-batch **0** 次。user-mode commit StalePermit @68.811（`error_tag_word=0x1100000000`）→ `[2,22,32]` → Package Heap/15 `cd84b16c…`。盘 `ad01b019…`。冻结 `3dc4260c…` 未动。host `ipc_core` 过期 reply 是 **DeadlineExceeded**；guest formal preflight 回了 **17**。不改 production、不容忍 17、不加长调用窗。下一步：preflight **里面**哪条 `return StalePermit`。**5.7 不勾选**。

**2026-09-15 当前切片（describe DE 之后才装四臂：second Aborted，其余 Identity Recovery，临时§297）**：`c4-epoch7-120s-layout16-reply-after-describe/` 五次。`second` 打到 §294 形状的 describe **DE=8**（raw-store satp `0x8000600000047ce8` @67.341s），`kernel_base=0x47b3f000`（Ready `0x47c23a54`−`0xe4a54`）正确，但在 **user SATP** 上 `memory()` kernel VA → `MemoryError`，观察器误当成字节不匹配并 abort，**未插入** kernel 臂、未见 commit。first/third/fourth/fifth 是 Identity ReadyFailed **Recovery / WrongState=22** digest `0ff599933d50049b0f46d85994ecf56c79a87900c9cf1eb2b5a632cf72b42751` = `BLAKE3("ScriptOS Identity Failure v1\\0"‖u32le 5‖u32le 22)`；`identity.rs` 的 `_` 臂：`recover()` 不是 `Source(Kernel(_))`（Body / Provider / Protocol / History / ObjectBinding）。UART-only / §293 仍是 Package Heap/15，Identity 未启动——这条是调试器下更常见的分叉，不是无 GDB 的 5.7 死因。冻结 `3dc4260c…` / 签名 `de464f53…` 未覆盖。不改 production。下一步：同一延迟装臂，**禁止**在 describe 停点读 kernel VA。**5.7 不勾选**。

**2026-09-15 当前切片（reply StalePermit 四臂：本切未复现 commit，临时§296）**：`formal_handle_provider_capability_reply` 四条互斥 Err 臂已在 ELF 上钉死（preflight `0xea86a`/s4、bulk `0xea894`/s8、`!current_is_exact` 硬编码 `li a0,0x11` @`0xea9b6`、revalidate `0xea9f6`/s0）。guest 11 次 **0** 次 `describe`、**0** 次 user-mode `reply_commit`、**0** 次 raw-store ASID 6、**0** 次 status 17。先装 kernel 臂会停到别的 root 的 preflight **DE=8**（ASID 2/4/5），调试税把 §294 形状打没。不改 production。下一步：只在 user-mode describe DE **之后**才装这四臂。**5.7 不勾选**。

**2026-09-15 当前切片（DescribeSession 信封 deadline 在 Receive 时仍剩 3.6ms，临时§295）**：tag **third** 读 `RECEIVE_BYTES`（revision 2）：operation **DescribeSession=1**，envelope deadline epoch 1 / `698,459,720`，receive-path `clock_now` epoch 1 / `698,423,590`，**already_expired=false**（+36,130 ticks = +3.613 ms）。随后仍是 describe **DeadlineExceeded** → reply_commit **StalePermit** → `[2,22,32]`。窗口是在 Receive 之后的 provider 路径里耗尽的，不是进门前已过期。wait 自身 0.1s 窗在返回 Ok 时已过 1.78s guest ticks（内核按 readiness 唤醒、未按 wait deadline 截断）。不改 production、不加长 `PACKAGE_CALL_DEADLINE`。**5.7 不勾选**。

**2026-09-15 当前切片（raw-store 第一次请求：describe DE → reply_commit StalePermit，临时§294）**：layout16 新 raw `de464f53…` 上钉死 `fail_after_ready`。不是 wait/receive 循环。**第一次** Receive 之后：`describe_runtime_buffer` 返回 `DeadlineExceeded=8`（该点容忍，映射 `Cancelled`），紧接着 `raw_store_reply_commit` 返回 **`StalePermit=17`**（不容忍：只吃 8/9/3/18）→ `fail_after_ready` → `[2,22,32]`。deciding tag **third**；first 同 StalePermit 但观察器在 ProcessExit 崩了；second 在 describe 冷路径以 `OperationDenied` 死（未装 describe 臂）。Package Heap/15 仍是连带。未改 production。下一步：Receive 当时 envelope.deadline 对 now。**5.7 不勾选**。

**2026-09-15 当前切片（layout16 新签名 raw 的 guest：Memory/14 消失，Package Heap/15，临时§293）**：新 raw `de464f53…`（SOSKERN1 digest `08f8e58b…`=layout16 ELF）上轻量观察，guest Ready/gate 字节与 ELF 一致。七根 Ready `pm, mm, audit, block, rng, entropy, raw-store`（text 身份与冻结 light 相同）。**Package Memory/14 `c1f88bf2…` 不再出现**。新失败：Package ReadyFailed **Heap / ProcessExiting=15** digest `cd84b16c…`；其前 raw-store `ProcessExitDeclare [2,22,32]`=`fail_after_ready`（WrongState / RuntimeState），其后 PM `[2,16,6]` 然后 `generation-terminal-idle`。Identity/Credential/assembler 未 Ready 也未 ReadyFailed。CryptoReady 仍 0 次 fault-key reply。盘终态 `ad01b019…`（RecoveredOpen）与无 GDB UART-only **逐字节相同**，不同于旧 kernel 的 `8dfde2df…`；冻结 `3dc4260c…` 未动。120s 不是约束（ceiling ~150s，剩 ~62s）。**5.7 不勾选**。

**2026-09-15 当前切片（layout16 kernel 必须进新签名 raw，临时§292）**：§290/§291 把 `MAX_LAYOUT_MAPPINGS` 8→16 并只重建了 host ELF `6bf2d158…`，仍用签名 raw `3dc4260c…` 做 guest。该前提不成立：QEMU `-kernel` 是 HS `boot-formal-c3`，SoS kernel 是 bundle object 45（`SOSKERN1` / `C4_KERNEL_IMAGE_OBJECT_INDEX`）。现盘 `kernel_revision_digest=ca02c475…`，新 ELF 的 `KernelElfPageTemplate` digest 是 `08f8e58b…`；Ready/gate 窗口在 raw 与 guest RX 里出现 0 次。layout16 的 first/second/UART-only 因此**不是**新 kernel 证据（second/UART-only 的 `8dfde2df…` 只证明旧 kernel 仍 RecoverOpen）。本切**撤回**“不重建签名 raw”的隔离约束，改成：用同一套十一根 Native ELF / HS / firmware / Native profile / epoch 7 / 120s / 同一 boot signing key，把 `6bf2d158…` 打进**新路径**的签名 raw，**不覆盖** `target/c4-epoch7-120s/formal-c3.raw`。不重生成 `qemu-virt-m1-profile.rs`（Native 根 profile 不含 kernel 映像尺寸）。guest 观察必须先核 raw 内 kernel 窗口与 digest，再下轻量断点。**5.7 不勾选**。

**2026-09-15 当前切片（提高 `MAX_LAYOUT_MAPPINGS` 8→16，临时§290）**：§288/§289 已证明 Package/Identity 的 14 出自 raw-store 8/8 boot-wired 表。C4 协议已要求对该 AS 再装 custody latent view；该常数是实现参数。本切按方案 1 把 `MAX_LAYOUT_MAPPINGS` 8→16（`lifecycle.rs`），保持 `MAX_ROOT_IMAGE_MAPPINGS=8`、不改协议/镜像/签名输入。host：`custody_latent_install_admits_boot_wired_prefix_and_exhausts_at_layout_ceiling` 独立复跑通过；`boot_generation` 测试夹具跟随生产 ceiling。guest 仍须重建 `sos-kernel-formal-c3`。**5.7 不勾选**。

**2026-09-15 当前切片（Identity Memory/6 钉到 acquire_raw_window 的 NonCanonical 臂，临时§289）**：§288 已点名失败槽是 raw-store。本切**不再跑 QEMU、不改 production**，用 §287 run-2 的两次 MM `Failed(CapacityExceeded)` 与 Identity 源码对照。Package 的 14 是 canonical Failed→`ResourceExhausted`；Identity 的 6 不是这条。第二次 Failed（95.758s）在 Package ReadyFailed（95.825s）之前，观察器误标 package，但 Package 不对 CapacityExceeded 重试，故是 Identity 的 acquire。Identity ReadyFailed 6 在 95.875s，即 Package 14 **之后**。6 = `NonCanonicalSuccess`：要么 `close.is_err()` 吞掉已提交的 Failed 信封，要么 `take_terminal`/`decode` 形不合。超时是 8。不实施修复。**5.7 不勾选**。

**2026-09-15 当前切片（失败槽点名 raw-store，静态对照 load plan，临时§288）**：§287 已读出失败槽 `0x4b961ba0` 的八条 view（size `0x62000/0x1000/0x65000/0x1000/0x1000/0x12a000/0x1000/0x10000`，`+0x408=5`）以及另外两槽 `+0x408=3/4`，但未点名 root。本切**不再跑 QEMU、不改 production**。对照当前签名输入 `scriptos-raw-store` 的六条 `PT_LOAD` 页对齐 MemSiz 与 rec0–5 **逐项相同**，guest 基址首尾相接；block/rng 的 LOAD0 同样对上另外两槽 rec0。`C3_*_ROOT_INDEX` 3/4/5 与 `+0x408` 一致。失败是 raw-store 的 boot-wired 8/8 表已满，Package/Identity 还要对它装第 9 条 custody latent view（`validate_new_view` 先于空槽搜索通过，故不是既有区间别名）。`MAX_LAYOUT_MAPPINGS=MAX_ROOT_IMAGE_MAPPINGS=8`。本切不实施修复，取舍见 decision-review §288。**5.7 不勾选**。

**2026-09-15 当前切片（读失败槽自己那八个 view 记录，并按 `$s9` 分组：§286 的“一个数组被填满”被实测收回，临时§287）**：§286 已把两次失败 bulk publish 钉到 `preflight_view_install::<true>` 的 **views-full** 那条（无空槽，`MAX_LAYOUT_MAPPINGS = 8`），但它只把 `$s9` 读成**一个数**，据此写下“同一次 run 内该数组随 publish 1→5 被填满”。本切**不改任何 production 代码**，在§286 观察器上**不新增任何断点**（两arm、四个§285 Result检查点、publish入口/返回、Ready/ReadyFailed、fault-key install、deadline gate、fatal、MM `reply_commit` 全留；§284 两个占用断点仍丢弃），只在**既有**两个 arm 停点多读：`$s9` 处八个 view 记录**逐个 16 个 u64**（每条一次 `read_memory` 读满 0x80 字节再切片）、槽头 u32（`+0x408/0x40c/0x410/0x4f8/0x4fc/0x500/0x504/0x508/0x50c`，一次 0x108 字节 span 读）、`$s9` 相对 publish-1 的差与以 0x510 计的槽数、`satp_ppn_low16`；全部是停在扫描内的 `memory()` 读（`trap/restore=false`、`debugger_wrote_guest_memory_or_registers=false`），armed 偏移集与§286**逐位相同**（21 个），`selfcheck-view-slots.py` 按**当前** kernel 重定位两处 arm，自检 **101** 项 0 失败。**brief 的字段假设实测失败并照实记录**：假设的 mapping=word1/epoch=word2低u32/base=word3/size=word4 中，word1 与 word3 恒为 `1`、word4 是跟随 word2 的小整数（按此假设失败槽每个 view 的 base 会是 `1`）——观察器把假设与**16 个原始字并排**落盘，故无需重跑即可修正；原始字支持的读法是 word0=判别值、word5=`MappingId`、word6=`base`、word7=`size`，word2 不命名，`+0x508`=`next_epoch`（由 `lw s7, 0x508(s9)` 钉住）、`+0x500` 等于该槽初始区间 id 的记录数（6/6/8，且槽 `0x4b961180` 加装 runtime view 后仍为 6 而 occupied 由 6→7）。证据目录 `target/review-2026-09-15/c4-epoch7-120s-view-slots/`（新目录，未动§286 及更早证据），pristine `3dc4260c…` 私有 COPY 两次运行后逐字节不变、未改窗口/epoch/profile/签名 raw、未重跑 180s、未 commit，跑前 16 项输入哈希全匹配。**结果**（`observations-view-slots-second.json`，gdb exit 0、71 次暂停；第 1 次运行未复现 raw-store 先 ReadyFailed/8/`b8bf5a1e…`@88.797s、六根 Ready、只有 3 次 publish，按 run tag 保留）：七根 `pm, mm, audit, block, rng, entropy, raw-store`（raw-store Ready 93.679s）；package `Memory`/14/`c1f88bf2…`(95.812s)、identity `Memory`/6/`1a00f7aa…`(95.863s)；5 次 publish 中第 4、5 次 `a1=14`，对照同§285（`from_mm_authority` tag=1、`preflight_view` tag=2/status=14、`reserve_bulk`/`project_bulk` `not_reached`）。**三个 `$s9`**（`view-slot-reading-second.json`，按 `$s9` 分组、绝不按 tag 顺序）：`0x4b961180`（publish-1/3）、`0x4b961690`（publish-2）、`0x4b961ba0`（publish-4/5），相邻差 `0x510` 与 `2×0x510`，即**三个连续 `AddressSpaceFaultSlot`**；每次停点 `satp_ppn_low16=47145`（MM 在执行 publish op，`satp` 分不出目标 AS）。**失败槽 `0x4b961ba0` 8/8 全 occupied**：`0x1b`/`0xa2ea6000`/`0x62000`、`0x1c`/`0xa2f08000`/`0x1000`、`0x1d`/`0xa2f09000`/`0x65000`、`0x1e`/`0xa2f6e000`/`0x1000`、`0x1f`/`0xa2f6f000`/`0x1000`、`0x20`/`0xa2f70000`/`0x12a000`、`0x21`/`0xb219c000`/`0x1000`、`0x22`/`0x870d1000`/`0x10000`（**4 条恰为 4096 字节**），槽头 `+0x500=8`、`+0x508(next_epoch)=9`、`+0x408=5`；三槽记录 id 连续小值 `0xf..0x14`/`0x15..0x1a`/`0x1b..0x22`，而**本 run 自己**成功的第 3 次 publish 装进槽 `0x4b961180` rec6 的那条 view 是 `0x100000002`（base `0xb5fa9000`/size `0x1000`）——故失败槽那八条都装于本 run publish-4 到达**之前**（publish-1..3 没扫过该 base），其 `+0x500=8` 即整张表，live 的 `is_boot_wired_view`＋“occupied initial prefix is never removed by runtime mutations” 解释了为何 runtime 安装在此必失败；epoch arm 仍**不是**原因（`s7=9`，分支未取），同一 publish 的 `views_full` 与 `epoch_exhausted` 八条记录**逐字相同**（对照），`views_full` 停点 `ra=base+0xa68f4`、epoch 停点 `ra=base+0xba066`，即 dump 是扫描内 `memory()` 读而非 `jalr` 入口。**三个 `$s9` 只答到“三个不同 AS”**：各 base 的 view 集不同，唯一可见每槽判别值是 `+0x408=3/4/5`；profile 两处 bulk window 声明 `owner_mapping_index: 3` 与 `4` 是该字的**候选**读法而非结论。120s 仍**不是**约束（epoch 7、ceiling 144.963755s、8 次 gate 样本最后剩 **50.367s**、无 deadline rejected）；`RecoverOpen` 盘态哈希 `8dfde2df…` 与§281–§286 及控制逐字节相同（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1、4 个 4KiB 脏页），raw-store Ready(93.754s) 快照哈希即终态哈希；CryptoReady 仍未观察且**不声称**（fault-key install 停点 1 次、`user_pc` 未解析到任何 root、reply 0 次）。残余：identity 的 6 仍未解释；三槽所属 root 未定；word2 未命名、`+0x500` 读法由初始区间 id 计数支撑而非符号；180s 未使用；5.3/5.8/5.9 未动；**不提**任何 production 修复——两个上限**照引不改**：`MAX_LAYOUT_MAPPINGS: usize = 8`（`crates/sos-kernel/src/lifecycle.rs:1775`）与 `MAX_ROOT_IMAGE_MAPPINGS: usize = 8`（`crates/shared/src/boot_root.rs:29`），尤其**不**提提高二者；**不**声称 pool-full。**5.7 不勾选**。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测 `preflight_view_install` 的两条 `ResourceExhausted` 分支，临时§286）**：§285 已把两次失败 bulk publish 钉到
`FaultDispatchAuthority::preflight_custody_latent_view_install` 返回 14（`+0x1006a0` 处 tag=2/status=14，`reserve_bulk`/`project_bulk` 记 `not_reached`），但该函数只做记录形状检查
就委托 `preflight_view_install::<true>`，后者体内**恰有两条** `ResourceExhausted`（`if slot.next_epoch == u32::MAX`、`let Some(index) = slot.views.iter().position(|item| item.is_none()) else`），
是哪一条在§285 时未测。本切**不改任何 production 代码**，在§285 观察器（四个 Result 检查点保留为对照）上加**两个**硬件断点，直接停在两条分支**自己的指令**上：
`+0xa684e`（`lw s7, 0x508(s9)`＋`li a1, -1` 之后的 `beq s7, a1, 0xa68e0`；断点停在指令**执行前**，`taken` 由所读 `s7==a1` 推得）与 `+0xa6a08`
（八个 `0x80` 步长 `ld …, N(s9)` 槽位扫描(0x0…0x380)全非空后才到的 `li a1, 0xe`，其前 `bne a1, a0, 0xa6a08` 即跳向它的分支）。两处都在唯一的 `<true>` 单态符号
`…preflight_view_installKb1_EB8_`(0xa6762, size 0x2b2) 内，偏移跑前由 `selfcheck-view-arm.py` 按**当前** kernel `llvm-objdump` 重新定位，自检 **96** 项全通过 0 失败
（含八条槽位 `ld` 逐条给出、唯一跳向 armed 地址的 `bne`、armed 前 8 字节内无 `jalr`、扫描起点 0xa68f4 即 `jalr memcpy`(0xa68f0) 的返回地址、live 源码两条分支与 `validate_new_view` 体内 0 条
`ResourceExhausted`、`MAX_LAYOUT_MAPPINGS: usize = 8` 与 `views: [Option<KernelMappingView>; VIEWS]`）。§284 的两个占用断点本切**丢弃**
（`occupancy_control_breakpoints_kept=false`、`publish_availability_armed=[]`，其读数§284/§285 已在本 kernel 上记过）；其余同§285：硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、未在 `formal_trap_entry`/`formal_restore_leaf` 与 StartCommit 代价阶段下断点、pristine `3dc4260c…` 的私有 COPY 且运行后逐字节不变、
未改窗口/epoch/profile/签名 raw、未重跑 180s 控制、未 commit，跑前 16 项输入哈希全部匹配。证据目录 `target/review-2026-09-15/c4-epoch7-120s-view-arm/`（新目录，未动§285 及更早证据）。
**结果**：第 1 次运行未复现（raw-store 自己先 ReadyFailed `ReservedPrefixRead`/14、盘停 `e1d3f5e5…`，按 run tag 保留）；第 2 次复现七根 Ready、package/identity 两个 digest 与 PM 声明，
5 次 publish 中第 4、5 次 op 返回 `a1=14`，对照读数仍为 `from_mm_authority` Ok、**`preflight_view` tag=2/status=14**、`reserve_bulk`/`project_bulk` 未到达；**两次失败都命中 `views_full`**
（八个槽位字无一是空判别值 2，`vacant_slots_at_stop=[]`），epoch 分支虽也停到但 `s7=9`（`next_epoch=9`≠`u32::MAX`，分支**未**取），其停点 `ra=0x4b73f066`=`base+0xba066`（custody 包装的返回地址，
证明停的是 publish op 那次调用），`views_full` 停点 `ra=0x4b72b8f4`=`base+0xa68f4`（扫描内 `memcpy` 返回地址，**不是** `jalr` 入口）——即 14 出自 **`slot.views` 无空槽**那条
（`MAX_LAYOUT_MAPPINGS = 8`，`crates/sos-kernel/src/lifecycle.rs`），`next_epoch` 耗尽**不是**原因；本切**不提**提高 `MAX_LAYOUT_MAPPINGS` 等任何 production 修复。
120s 仍不是约束（epoch 7、ceiling 143.355814s、8 次 gate 样本最后剩 **52.642s**、无 `LaunchAuthority deadline rejected`）；CryptoReady 仍未观察（fault-key install 停点 **0** 次，不声称）；
持久盘终态 `8dfde2df…` 与§281–§285 及控制逐字节相同（anchor B `RecoveredOpen`/gen 20/session 2/unclean 1）。**残余**：identity 的 6 仍未解释、180s 未使用、5.3/5.8/5.9 未动；
**5.7 不勾选**（Ready 仍七根、package/identity/credential/assembler 四根从未 Ready、无 CryptoReady、无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。
证据见 decision-review §286 与 tasks 5.7 临时§286。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测四次调用中哪一次返回 14，临时§285）**：§284 只把失败的两次 bulk publish 收窄到"两个占用闸门**之后**"
（`reserve_bulk_buffer`/`project_bulk_layout_reservation` 或更后），说不出是哪次调用返回的 14。本切不改任何 production 代码，只在§284 观察器上加**四个**硬件断点，停在
两个闸门之后那四次调用的 **Result 检查指令**上（不是 `jalr` 入口）：`+0x10064a`（`jalr BulkBufferBinding::from_mm_authority`(0x10063c) 后的 `beq s1,s4`，tag 2=Err）、
`+0x1006a0`（`jalr FaultDispatchAuthority::preflight_custody_latent_view_install`(0x100694) 后同形）、`+0x1006ea`（`jalr BufferArena::reserve_bulk`(0x1006de) 后的 `beqz s1`，
tag 0=Err）、`+0x1007ac`（`jalr StartCommitAuthority::project_bulk_layout_reservation`(0x1007a2) 后的 `bne a0,a1=2`，tag 2=Err）。四处偏移跑前由
`selfcheck-later-gate.py` 按**当前** kernel `llvm-objdump` 重新定位（kernel 仍 `c52e75f4…`），四处都在 `publish_bulk_buffer_window`(0xff9da, size 0x1308) 符号内，
自检 **79** 项全通过 0 失败；§284 的两个占用断点**保留为对照**。证据目录 `target/review-2026-09-15/c4-epoch7-120s-later-gate/`，硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、pristine 运行后仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制，第 3 次运行 gdb exit 0、**75** 次暂停。
**结果**：5 次 publish，前 3 次四个 site 全命中且全为 Ok；**第 4、5 次（op 返回均 `a1=14`）**：`from_mm_authority` tag=1(Ok)，**`preflight_view` tag=2(Err)、status=14=`ResourceExhausted`**，
而 `reserve_bulk`/`project_bulk` **从未到达**（记为 `sites_not_reached`，不记作 Ok），代码在 `+0x1006a0` 即跳 `common_err`(0xffb12)——即两次失败是
`FaultDispatchAuthority::preflight_custody_latent_view_install` 返回 14，"Buffer 池无空槽"与本流程的 14 **无关**。该函数委托的 `preflight_view_install` 在 live 源码里恰有两条
`ResourceExhausted`（`slot.next_epoch == u32::MAX`、无空 `views` 槽），**本切不再声称是哪一条**。读数独立性：每次停点 `pc` 即 armed 地址、`ra` 是那次 `jalr` 的返回地址，
寄存器值与该 Result 隐藏返回槽 4 个字逐位相符（`tag_matches_slot`/`status_matches_slot_u32` 均 true），即 status 读在 Result 检查指令而非 `jalr` 入口。复现§282/§283/§284：
七根 Ready、MM 先 8 次 `Success`（2 次无 attachment＋6 次 window 形）后**恰好两次** `Failed(CapacityExceeded)`、两个 digest 仍 `c1f88bf2…`(package,98.054s)/`1a00f7aa…`(identity,98.102s)、
PM 仍声明 `[2,16,6,…]`(98.144s)；占用对照读数 23/25、22/24、20/23、19/22、19/22（后两对比§284 差一格，因本 run MM 多提交一次带 attachment 的 window 回复；仍非 0、`bltu` 不溢出）。
120s 仍不是约束（最后剩 47.276s，无拒绝）；CryptoReady 仍未观察到；持久盘终态 `8dfde2df…` 与§281–§284 及控制逐字节相同。**残余**：本切第 1、2 次运行未复现（raw-store 自己先
ReadyFailed stage 8 `ReservedPrefixRead`/14，盘停在 `e1d3f5e5…`），与§283 第 1 次同一分叉，按 run tag 保留证据、按事实记录、不归为 guest 内禀；identity 的 6 仍未解释。
证据见 `target/review-2026-09-15/c4-epoch7-120s-later-gate/`、decision-review §285 与 tasks 5.7 临时§285；**5.7 不勾选**（Ready 仍七根、无 CryptoReady、四根仍未 Ready，
无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测 kernel publish op 的两个占用闸门，临时§284）**：§283 由 kernel op 的**返回**
（`a1=14`）论证"本流程唯一返回 14 的闸门是 `objects.buffer_available()==0`"——这是**过头论断**：该闸门之后，
`now.ticks.checked_add(profile.buffer_deadline_window_ticks).ok_or(ResourceExhausted)` 的溢出、`reserve_bulk_buffer` 与
`project_bulk_layout_reservation` 同样可返回 14。本切不改任何 production 代码，只在§283 观察器上加**两个**硬件断点**实测**
这两个闸门：kernel `publish_bulk_buffer_window`(0xff9da, size 0x1308) 内的 `+0x10054e`（`jalr HandleTable::available`(0x10054a)
之后的 `beqz a0`）与 `+0x10055c`（`jalr BufferArena<28,480>::available`(0x100558) 之后的 `li s0, 0xe`，其下一条 `beqz a0`
(0x10055e) 即 `ResourceExhausted`=14；`HandleTableFull`=13 是上面那条）。两处偏移由 `selfcheck-buffer-avail.py` 按**当前**
kernel `llvm-objdump` 重新定位（均在 `publish_bulk_buffer_window` 符号内；运行时 `ra==pc` 逐条为真，证明停的是 `jalr` **之后**
那条），并钉住其后的 `lui/add/ld s6,-0x3f0(a0)/ld s7,0xb8(sp)/add/bltu`——观察器在第二个停点**读取** `[sp+0x1c10]` 与
`[sp+0xb8]` 这两个源操作数，不额外下第三个断点；`BufferArena::available` 数 `BufferSlot::Vacant`、两个守卫**紧邻**、
`PRODUCTION_BUFFERS=14*2=28` 均由 live 源码解析比对（自检 69 项全通过）。仍硬件断点 only、`debugger_wrote_guest_memory_or_registers=false`、
pristine 仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制，全程 **57** 次暂停。§282/§283 复现：七根 Ready
（raw-store 89.971s）、两个 digest 仍 `c1f88bf2…`(package)/`1a00f7aa…`(identity)、MM 仍先 7 次 `Success` 后**恰好两次**
`Failed(CapacityExceeded)`、PM 仍声明 `[2,16,6,…]`(92.002s)。**实测占用数**（5 次 publish 两处都停到）：publish-1 23/25
（占用 3/28）→成功；publish-2 22/24；publish-3 21/22（占用 6）；**publish-4 20/21** 与 **publish-5 20/21**（占用 7/28）→
这两条 op 仍返回 `a1=14`。即失败那两次 **`buffer_available` 不是 0**（`beqz` 未选 14 那条）、`handle_available` 也不是 0、
`add/bltu` 操作数不溢出（`buffer_deadline_window_ticks`=9223372036854775807=i64::MAX，与 profile 同值），故 14 只能出自
**这两个闸门之后**（`reserve_bulk_buffer`/`project_bulk_layout_reservation` 或更后）：§283 的"唯一闸门"论断被**实测否证**，
本切**不**声称 pool-full、只报数（28 槽中 21 空、7 占用，与 MM 已发布的 7 个 Buffer 自洽），不提 production 修复。120s 仍不是约束
（`ceiling`=142.691s，最后剩 51.850s，无拒绝）；CryptoReady 仍未观察到；持久盘终态 `8dfde2df…` 与§281/§282/§283/控制逐字节相同。
证据见 `target/review-2026-09-15/c4-epoch7-120s-buffer-avail/`、decision-review §284 与 tasks 5.7 临时§284；**5.7 不勾选**
（Ready 仍七根、无 CryptoReady、四根仍未 Ready，无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的 MM bulk-window 回复只读 guest 观测，临时§283）**：§282 证明 package/identity 在
`Stage::Memory`（各根 `acquire_raw_window` → MM `AcquireBulkBufferWindow`）ReadyFailed，但说不出是 MM 哪条分支；本切不改任何
production 代码，只在§282 轻量观察器上加**两个**观测点：kernel `publish_bulk_buffer_window`(0xff9da，按当前 kernel `llvm-nm` 重新定位)
与 MM Native `TrapCall::reply_commit`(`mm_text_base+0x130fe`，`mm_text_base` 由本 run 在 MM 自己 Ready 回复处解出后才 arm)。**刻意不 arm**
`formal_handle_ordinary_invoke_start`/`_close`（对每个 ordinary IPC 都停，即§280 的 4909 次 trap 停税）。仍硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、pristine 仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制。参数映射按
反汇编读：`reply_commit` 返回 `Result<TrapCall,KernelStatus>` 为间接返回，a0 是隐藏返回槽，故 a1=reply 句柄、a2=provider status、
a3=指向 `[u64;2]` inline words 的指针（window 回复即 `[gva,length]`）、a4=descriptor、a5=attachment 数；自检 60 项把该形状与
`commit_system_memory_reply` 区间（末端 0x104de、区间内确有 1 处 `jalr→reply_commit`）逐条钉住。结果：`ready_order` 仍**七根**、两个
ReadyFailed digest 仍为 `c1f88bf2…`(package)/`1a00f7aa…`(identity)、PM 仍声明 `[2,16,6,…]`；raw-store Ready 后**恰好两次**
`Failed(CapacityExceeded)`（provider status 5，gva=length=0），每次前 5–10ms 都有一次 kernel op 6 入口，且该 op 的返回在第 3 次运行里读到
**`a1=14`=`KernelStatus::ResourceExhausted`**（成功那 3 次为指针形 `0x4c0a5c78`）。源码侧该 inner 路径对本流程唯一返回 14 的闸门是
`objects.buffer_available()==0`（相邻闸门是 `HandleTableFull`），而 MM 把 `ResourceExhausted|HandleTableFull` 映射为 `CapacityExceeded`，与观测
一致：故障钉在**kernel Buffer 对象池无空槽**（`PRODUCTION_BUFFERS=14×2=28`，`available()` 数 `BufferSlot::Vacant`），此时可观测 window
Buffer 只有 5 个，其余槽归属本切**不判定**、不提修复。identity 报的 6 **不是**该 provider status（`Failed(5)` 只会映射成 14），出自其自身
invocation 路径。120s 仍不是约束（`ceiling`=141.869s，最后剩 56.433s，无拒绝）；持久盘终态 `8dfde2df…` 与§281/§282/控制逐字节相同。
证据见 `target/review-2026-09-15/c4-epoch7-120s-mm-window/`、decision-review §283 与 tasks 5.7 临时§283；**5.7 不勾选**（Ready 仍七根、无
CryptoReady、四根仍未 Ready，无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的 ReadyFailed 只读 guest 观测，临时§282）**：本切是§281 的
直接续作，不改 production kernel/services、不改窗口/epoch/profile/签名 raw 字节、不重跑 180s no-GDB 控制。§281
止于 PM 的 `ProcessExitDeclare(ProviderDead, PermitTerminal)`，从未说明**失败的那一根**做了什么；而 Package 的
`fail(..., ready=false)` 走的是 `BootRootReadyFailed` 而非 `ProcessExitDeclare`，其 stage **只在**32 字节 failure
digest 里、不在任何寄存器，所以本切在§281 同一轻量观察器上加三个 handler：`formal_handle_ready_failed`(0xe24e2，
按 route 分派的总入口)、`formal_handle_ordinary_ready_failed`(0xeea8e)、`formal_handle_pm_ready_failed`(0xeede4)。
仍**不**在 `formal_trap_entry`/`formal_restore_leaf` 或 StartCommit 代价阶段下断点（自检 48 项全通过，运行中
`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`），硬件断点 only、`debugger_wrote_guest_memory_or_registers=false`、
私有 raw COPY、pristine 仍 `3dc4260c…`、全程 **28** 次暂停。线格式按源码读：a0=4、a7=2、a1.low32=status、
a1.high32=mm_stage（本切恒为 0）、a2..a5=digest、a6=0。GDB 自带 CPython 无 `blake3`、host 无 `b3sum`（均已实测），
故观察器内置纯 Python BLAKE3，并用 workspace 同一 `Cargo.lock` 版本的 blake3 1.8.6 离线编译独立 oracle 逐条校验
（215 条向量含块/块组/树边界、11 domain、16192 项解码表校验和、690 项 declared-stage 往返、589 项未声明 stage
拒绝，失败 0）。结果 `ready_order` 仍为**七根** `pm, mm, audit, block, rng, entropy, raw-store`，随后捕获两次
`BootRootReadyFailed`：**package** stage 4 `Memory` / status 14 `ResourceExhausted`（81.575s）、**identity** stage 4
`Memory` / status 6 `AbiRevisionMismatch`（81.621s），两个 digest 均独立重算一致且在全表各自唯一命中；`Stage::Memory`
是各根的 `acquire_raw_window` → MM `AcquireBulkBufferWindow`，**不是** Catalog，故本切未触及 5.3 current-trust 余项、
未加 boot-auth。81.659s PM 声明 `[2,16,6,…]` = ProviderDead(16)/PermitTerminal(6)，与§281 同一终态但提前。120s
窗口再次不是约束（`ceiling`=141.732s，最后样本剩 61.180s，无 `LaunchAuthority deadline rejected`，未放宽到
180s）；CryptoReady 仍未观察到。持久盘 COPY `8dfde2df…` 与§281 及 no-GDB 控制**逐字节相同**，anchor B 仍为
RecoveredOpen/gen 20/session 2/unclean 1。证据见 `target/review-2026-09-15/c4-epoch7-120s-ready-failed/`、
decision-review §282 与 tasks 5.7 临时§282；**5.7 不勾选**（Ready 仍七根、无 CryptoReady、四根从未 Ready，
故无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的轻量只读 guest 观测，临时§281）**：本切不改 production
kernel/services、不改窗口/epoch/profile/签名 raw 字节、不重跑已完成的 180s no-GDB 控制，只对同一 epoch-7/120s
签名输入再跑一次**轻量**只读硬件断点观察（仅硬件断点、`debugger_wrote_guest_memory_or_registers=false`、跑在 raw
的私有 COPY 上，pristine 仍 `3dc4260c…`）。轻量的定义是**不**在 `formal_trap_entry`/`formal_restore_leaf` 下断点
（§280 的 4909+4909 次停顿正是 entropy 那次短 deadline 被放大的来源），也不在 StartCommit 代价阶段下断点：只在 HS
入口（一次）、Ready handler、deadline gate（运行中实测 `6376e500`）、两个 process-exit handler、boot fault-key
install 与既有 fatal 符号处下断点，全程仅 **24 次**暂停。断点集在运行前由 `selfcheck-light.py` 用当前 kernel 的
`llvm-nm` 逐条核对符号、用 live `machines/qemu-virt-m1-profile.rs` 核对十一处 digest/entry contract，并断言无
armed offset 落在 trap/restore 代码区间或 StartCommit 代价阶段（41 项检查全部通过）。Ready 身份分两段取证：Ready
handler 处从保存的 trap frame 读请求摘要（a0=3、a7=2、a5/a6=0，a1–a4 拼出 32 字节 digest，直接指名声称根），
用户态返回 PC（`sepc+4`）的一次性断点处（satp 已切回用户表）用 128 字节前缀加整段 text SHA256 核身份并读
`$a0..$a3` 回复——因为 kernel 跑在自己的虚拟基址（0x4b685000），handler 上下文读不到用户 text、用户上下文读不到
kernel frame。结果 `ready_order` = `pm, mm, audit, block, rng, entropy, raw-store`（**七根**，§280 为六根），每根
均有精确 text 身份、profile digest 与 `[0,0,0,0]` 回复，且各根 satp 的 ASID 为 `0xb827 + root_role_id`（pm …b828、raw-store(role 6) …b82d、entropy(role 7) …b82e）；CryptoReady **未观察到**
（`install_boot_fault_reply_key` 断点未命中）。**120s 窗口不是本次约束**：8 次 gate 样本 `ceiling`=150.935s、
`now` 最高 89.308s（剩余 61.627s），全程无 `LaunchAuthority deadline rejected`，未放宽到 180s。终止来自 PM：
90.507s `ProcessExitDeclare` args `[2,16,6,…]`，即 status `KernelStatus::ProviderDead`(16)、stage
`PmBootstrapFailureStage::PermitTerminal`(6)，出现在 entropy 与 raw-store Ready 之后（等剩余四根 permit 时判 peer
死亡），说明仅 24 次停顿下真实终态是 PM 的 permit 终局而非调试器税。持久盘运行后为 `8dfde2df…`，与原
no-GDB 控制**逐字节相同**：4 个 4KiB 脏页，anchor A 仍 Open/gen 19/session 1，anchor B 为
`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288，且 raw-store Ready 时刻的盘中快照即为终态哈希，即 runtime
RecoverOpen 已落盘。证据见 `target/review-2026-09-15/c4-epoch7-120s-light/`、decision-review §281 与 tasks 5.7
临时§281；**5.7 不勾选**（十一根仅七根 Ready、无 CryptoReady、package/identity/credential/assembler 从未 Ready，
故无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据；未声明普通用户执行）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的只读 guest 观测，临时§280）**：本切不改 production
kernel/services、不改窗口与 epoch、不改签名 raw 字节，只对§279 的 epoch-7/120s 签名输入跑一次只读硬件断点
观察（观察器仅下硬件断点，不写 guest 内存/寄存器；运行在 raw 的私有 COPY 上，pristine 仍为 `3dc4260c…`）。
跑前逐字节核 raw/kernel/HS/firmware/profile 与十一根 ELF 身份；Ready 摘要改从**当前**
`machines/qemu-virt-m1-profile.rs` 的 `static ROOTS` 按 pm→assembler 顺序读十一处 `ready_contract_digest`，
并用同数组十一处 `entry_contract` 字节串绑定顺序，不用§268 旧 `generation-evidence.json`；根身份用 128 字节
前缀加整段 text SHA256 唯一匹配，不用重叠 layout 窗口。deadline gate 在当前 kernel 里以 `llvm-nm` 重新定位
`23recheck_authority_scopeB8_`=0x6e776、断点 +0x5a=0x6e7d0，运行中实测该 4 字节为 `6376e500`（`bgeu a0,a4`，
scope.deadline vs now），与本切预期一致，故 gate 已插桩。观测结果：first VU=pm；六根 Ready
（`pm, mm, audit, block, rng, entropy`），每根均有精确 text 身份、Ready handler 命中与同帧 Success `[0,0,0,0]`；
`raw-store` 已进 VU 并跑约 60 次 ecall，但从未发出 BootRootReady 请求；CryptoReady 未观察到。**120s 窗口本次不是
约束**：epoch 7，`ceiling`=153.568s，六次 gate 样本 `now` 最高 59.445s，最后一次剩余 94.123s，全程无
`LaunchAuthority deadline rejected`；未放宽到 180s。终止来自 entropy：`ProcessExitDeclare` args `[2,8,8,0,0,0,0,2]`
即 status `DeadlineExceeded`(8)、stage `EntropyFailureStage::Wait`(8)，此前两次 entropy Wait 返回 `[8,0,0,0]`。
持久盘上 C4 normal namespace 与 pristine **逐字节相同**（仍 Open/session 1/unclean 0/anchor 19/last_transaction
`RefCompareExchange`），即首次 runtime RecoverOpen 未落盘；整镜像只有 offset 0x2000 一个 4K 页变化（138 字节，
含 magic `SOSCMT1!`），运行后镜像哈希 `e1d3f5e5…` 与§279 stage-only QEMU 运行后同路径哈希一致，说明该写入是
可复现的启动期提交记录而非 RecoverOpen 证据。离线完整 readback 在 `src/main.rs:302: assembler preparation head ref`
panic，Package/Identity/Credential/assembler 四根从未进入 VU，故 Package catalog 消费与“唯一 normal 准备输入”
都无法取得。限制：guest 单调时钟随 host 墙钟推进，观察器约 1.1 万次停顿全部计入 guest 自身 deadline，entropy
那次短 deadline 的 `DeadlineExceeded` 本轮无法区分 guest 侧压力与观察器开销，故不据此改代码、不放宽窗口。
证据见 `target/review-2026-09-15/c4-epoch7-120s-guest/`、decision-review §280 与 tasks 5.7 临时§280；
**5.7 不勾选**（十一根中仅六根 Ready、无 CryptoReady、无落盘 RecoverOpen、无 catalog 消费、无 assembler 准备输入）。

**2026-09-15 当前切片（120s共同启动窗口与 machine epoch 7，临时§279）**：按用户裁决把
`SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` 从 30s 改为 120s（`120 * BOOT_MONOTONIC_TICKS_PER_SECOND`
= 1_200_000_000 ticks@10MHz，即 C3 10s→30s 的同一 4× 步进），并把 `MACHINE_POLICY_EPOCH` 6→7，
因为 `launch_timeout_ticks` 是签名 BootRoot profile 与 machine-policy 摘要的字段。十一根 checked
profile source 由官方 `build-c3-profile-source`（`verify-formal-abi.sh` 的同一 CLI、同一十一根 ELF 与
contract/linker 输入）重新生成后按生成结果安装（140402 bytes，11 处 `launch_timeout_ticks: 1200000000`，
无残留 300000000），不手改 profile，也不改 `BOOT_MONOTONIC_TICKS_PER_SECOND`。窗口仍只在共同 seal
取样一次，StartCommit 与逐根准入都不刷新；C4 首次 runtime 仍走 `last_transaction_offset != 0` 的完整
RecoverOpen，本切不新增超时机制、不批量化 I/O、不改 Package heap。签名 raw 复用既有 epoch6-boot 测试
私钥（文件名历史遗留，未新建密钥、未改 `TEST_PUBLIC_KEY`/`TEST_KEY_ID`），100663296 bytes SHA256
`3dc4260c…`；kernel ELF 2432056 bytes SHA256 `c52e75f4…`；官方 host tier-2 3370 passed、
`c3_system_boot` 19 passed、kernel 原签名镜像夹具与 stage-only QEMU 原 anchor 通过。完整
`verify-formal-abi.sh` 本次在其 legacy `sos-kernel`(riscv64gc-unknown-none-elf) 构建处以既有 E0061
中断（`memory_control.rs` 八参数 vs `proc.rs:926` 七参数，脏基线既有故障，与本切无关，未改 `proc.rs`），
故 profile/raw 由同一官方 CLI 按脚本原参数产出。安装后的 profile 相较 2026-09-13 旧文件还更新了十一根
ELF 派生摘要（`root_image_plan_digest`/`execution_context_digest`/`root_image_bytes_digest`/
`package_revision_digest`）：新签名镜像内嵌今日 root 字节，不等于§271/§273 那份输入；Ready 摘要、grant、
handle plan 与 memory policy 未变，provenance epoch 仍为 1、roster 未动。Package 7 页 heap 未改尺寸；
boot-auth 与 ELF/`native_profile` current-trust 继续推迟。证据见 decision-review §279 与 tasks 5.7
临时§279；5.7 不勾选，180s 仅在 120s 仍缺十一根 Ready 时作为已授权 fallback。

**2026-09-15 当前切片（Native Package provenance 名册归属检查，临时§278）**：在§277 的 parse/revision/epoch 之上，
`AttestationWalk` 现在把 selector preimage 头 16 字节之后的 roster 当作
`STARTUP_PROVENANCE_TRUST_KEY_BYTES`（64，来自 `shared::startup_abi`）整行、逐行比较每个 slot 的
`view.signing_key_id()` 与 `row[..32]`：不在名册内的 well-formed attestation 在 Ready 前以
`Provenance(BuildProvenanceError::UnknownSigningKey)` fail-stop，绝不当 Success。比较只用原始行字节，
不对 public key 求哈希、不调用 `provenance_signing_key_id`、不启用 boot-auth、不做 Ed25519。preimage 短于
16 字节、空 roster 或长度非 64 整倍在 mapping walk 之前按既有 `Read(Input)` 拒绝；parse → revision → epoch
→ 名册归属 → 512 字节字典序的顺序保持，字典序判定与 slot 的 key 无关。happy path fixture
（`consumer.provenance`，epoch 仍为 1）的 `signing_key_id()` 进入 roster row 0（public key 半段仍是既有非零
dummy），并新增未知 key 反例与"fixture key 在第 2 行"的正例。heap 仍 7 页、launch window、machine epoch、
Ready 摘要、grants 与 signed raw 均未改。证据与边界见 tasks 5.3 临时§278 与 decision-review §278，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package provenance 无签名结构检查，临时§277）**：provenance blob 在§276
的 mapping 流式校验之上继续被实际解析：对每个 fragment 窗口按 512 字节调用
`shared::build_provenance::BuildProvenanceView::parse`（不启用 boot-auth），要求全部 slot 严格按完整
512 字节字典序递增，且每个 payload 的 `package_revision_digest == node.revision`、
`trust_policy_epoch == u64::from_le_bytes(selector preimage[0..8])`（两个期望值分别来自已绑定 node 与
selector，绝不取自 record）；签名只需 parse 所需的非零，不验签、不做 native_profile/ELF。索引页按
`ObjectVerifier` 的请求位置识别，从不当作 attestation。不可解析（含全零 blob）、乱序/重复、revision
或 epoch 不符都在 Ready 前 fail-stop（新增 `Provenance(BuildProvenanceError)` 与 `AttestationOrder`），
happy path 改用真实 `consumer.provenance` fixture。解析复用既有 64KiB mapping scratch，无新增 heap 页
（仍 7 页）；Ed25519、boot-auth、launch window、machine epoch、Ready 摘要与 signed raw 均未改。证据与
边界见 tasks 5.3 临时§277 与 decision-review §277，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package winner record storage mappings，临时§276）**：Package 在
parse、revision 与 selector policy 三项通过后，继续用
`shared::package_object_storage::ObjectVerifier` 流式校验被选中 record 自身的 storage mapping：
每个 manifest 对象按 `manifest.object(index)` + `record.object_mapping(index)`，provenance 按
`provenance_mapping()`（长度必须为 `attestation_count * 512`，期望哈希只来自 mapping 声明），
缺 index/fragment、长度不符与哈希不符都是 source/storage 失败，不当 Unpublished、不当 Success；
mapping 声明与该层期望不一致在 `ObjectVerifier::new` 阶段即以 Identity 拒绝且不读字节。
索引页 4096 字节、fragment 最大 64KiB，故每次请求由原一页 owner 窗口的 4KiB 拷贝循环装配进
caller-owned 64KiB scratch（首回复 total 必须等于 object_bytes），从不整块读入对象。heap 改为
独立取整的 3+3+1 = 7 页 `div_ceil(PAGE)` 求和（旧字节和会少算），成功后先释放 mapping scratch
再释放 record、catalog 保留到 D90。attestation 验签、native_profile/ELF、boot-auth 与 launch
window/machine epoch/Ready 摘要/signed raw 均未改；证据与边界见 tasks 5.3 临时§276 与
decision-review §276，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package winner record current trust，临时§275）**：Package 在
bind catalog 之后、Ready 之前逐个读取 forest winner record：长度只由首个 ReadObjectRange 回复
的 total 给出（0 < total ≤ `package_record::MAX_BYTES`），逐页经原一页 owner 窗口拷入 scratch 并
按 raw ObjectId 验收，再用 `shared::package_record::PackageRecord` 解析并核对
`manifest.revision_digest() == node.revision` 与 `policy_component()` == typed selector 独立重建
的 provenance-trust preimage（epoch/count/reserved/roster）。缺对象、短拷贝、坏哈希与两处不匹配
都在 Ready 前 fail-stop。heap 预留 `(CATALOG_MAX_BYTES + RECORD_MAX_BYTES).div_ceil(PAGE)`=5 页，
record scratch 用后释放、catalog 保留到 D90。attestation/native_profile/ELF/存储映射与
boot-auth 仍延后；launch window、machine epoch、Ready 摘要与 5.1–5.4 其余门均未改。证据与边界见
tasks 5.3 临时§275 与 decision-review §275；5.3 仍未勾选。

**2026-09-15 当前切片（Native 七根 Entry 反例，临时§274）**：PM/MM/Audit/block/rng/raw-store/
Entropy 的 Native Entry 与 Identity/Credential 统一门：本根 EntryContract、argv 0、
NoEnvironment、明确缺席 BootRoot provisioning 四项任一不满足即以 `AbiRevisionMismatch` 在各自
原有 Entry 出口失败，先于 Clock/Ready/import trap，不解析 provisioning 内容。producer
`c3_system_boot` 的 `require_absent_provisioning` 保持；launch window、machine epoch、Ready
摘要、Package/assembler selector 与 5.3 current-trust 均未改。证据与边界见 tasks 5.1 临时
§274 与 decision-review §274；5.1 仍未勾选。

**2026-09-09 当前出口**：C3 **EXIT REACHED**，tasks 2.1–2.8已完成。§76核对全部原出口并
补齐真实block首段/中点/末页与越界Read：合法4KiB逐字copyback，越界InvalidRequest且Buffer
不变，四次原Close成功。v52/formal67生产基线、256KiB栈不变；无注入七根Ready/CryptoReady、
同盘RecoverOpen及published/unpublished故障回收证据分别由§72–75支撑。
3.1完成交接后进入tasks §4的C4设计门。§77采用内容依赖v1.0的分型/范围/身份规则，
与ServiceRequirements的InterfaceId键域分开；4.1共享codec与独立corpus已完成，shared 247项测试及RV64 no_std检查通过。
4.2已补服务依赖表v1、`package-manifest-design.md`草案及interface contract v1的结构/全文codec（临时§78–79）；
完整manifest v1外层、self revision和对象/interface交叉校验现已落地（§80），shared 269项测试及默认/带摘要RV64 no_std通过。
Native/WASM/ABI/state深验证、symbol/ELF对应及真实closure corpus、provenance和发布恢复仍未闭合，尚不启动C4 runtime或用户admission。
§81–87已补Native notes/dynamic/load recipe/full ABI self检查及实际构建provenance；当前consumer
复用真实Rust Startup入口，并在独立QEMU U-mode harness调用两个provider、发出exact退出请求。
完整semantic profile准入、装配identity corpus、独立machine roster及发布恢复仍是tasks §4的开放门；
该harness不运行ScriptOS StartCommit/D90，不更新冻结C3生产基线或内核栈。
§88补齐当前RV64/LP64、EagerPic.NoTls普通profile支持gate及PT_RISCV_ATTRIBUTES检查，
corpus不再使用平台profile占位值；完整装配identity、C4独立policy及持久发布门仍开放。
§89新增显式Content/Service依赖检查与保留环/共享关系的rooted BFS投影；真实双provider使用
同一consumer self/provenance。完整ordinary policy尚缺canonical输入，此依赖分量不作为
PackageInstance/Assembly/Action/LoadPlan/cache身份，4.2继续开放。
§90补`assembly-identity-design.md`：分开持久部署选择、可变head/显示视图和运行代际，
固定/bin新lookup与旧Action pin、safe branch/head、policy字段来源及有环组复用约束；
完整wire/policy codec和联合identity corpus继续实现，未新增runtime authority。
§91实现完整接口operation集的资源求交分量，reservation不压低，允许额度可收窄，失败
不写output；结果复用现有规则编码。它不代替完整capability/source授权或装配identity。
§92补StateSchema v1完整声明与全对象校验，状态正文/scope/migration选择进入self身份；
包负责实际数据格式与迁移实现，完整StateBinding/namespace/realm/capability仍待闭合。
§93补StateBinding静态输入及state投影：完整owner/scope/schema/迁移variant校验，候选内
单写检查。branch认证与实际lease/迁移事务不由host代签，完整装配输入和联合corpus继续推进。
§94在核对namespace输入时补ordinary manifest的不可变Symlink缺口，按D108保留完整
TargetText，不补隐式依赖或放宽执行选型；namespace canonical输入和实际VFS解析仍待完成。
§95从同一checked依赖图派生/app、/deps只读内容描述，完整self/显式export和原对象类型
得到保留；其余namespace根及完整授权输入仍待闭合，没有新增namespace运行权威。
§96推进独立provenance policy分量与实际ordinary验签，拒绝boot/provenance同公钥或同key ID。
完整唯一manifest/v4摘要和root/formal/raw联合迁移已有设计，尚未切换冻结C3生产信任输入。
§97将独立provenance输入完整纳入唯一manifest v4，root发布按machine公钥/epoch逐个验签，
测试machine epoch升为5。新profile与boot/kernel/raw整代重建，历史v52仍保留；正式
host/cross/ELF/signed raw门、两轮七根Ready/CryptoReady及同盘Open → RecoverOpen均通过。
shared305、packaging141项通过，4.3完成；4.2完整装配identity和4.4持久发布仍开放。
栈配置沿用256/240/16KiB，runtime最深231,328字节；bootstrap60,816、HS126,096字节。
§98核对并补定完整namespace授权前置：七根的单一输入、显式owner显示投影、静态view
closure，以及DataGrant对已打开目录/文件/派生流/映射的撤销与完成屏障。取舍已进入
`namespace-authority-design.md`和authority正文；完整typed输入/wire与联合identity仍待实现，
没有新增VFS运行时或把未知grant digest当作完整policy，4.2保持开放。
§99实现DataGrant选择的208-byte无权威编码，固定稳定名字、分型rights、委托深度及有限
lifetime。来源认证、完整namespace/realm/initial CAP和联合identity继续按原门推进；
没有新增runtime grant表、独立manifest或用户启动证据，4.2保持开放。
§100将七根namespace静态输入接入同一checked Content/State来源，补bin/tmp/data/mnt选择
与完整外部view闭包。canonical投影保留实际授权边界并分离显式显示alias，拒绝source/
child revision错配、cycle和mount shadow。完整Assembly外层wire及其余policy/identity继续
推进，host结构检查不作为VFS授权或用户运行证据，4.2保持开放。
§101在realm/initial CAP接线前补实际Native代码成员边界：只沿所选executable的RuntimeCode
位展开，按(node, executable)保留variant与共享，Service uses另行交给完整授权检查。
该代码投影不代替实例/Assembly/LoadPlan身份；其余完整policy与普通用户启动门仍开放。
§102以真实双import及循环RuntimeCode链接样本补齐共享/多variant/环证据，并修正ELF版本
辅助记录不能越过下一个主记录的错误前提。每成员host重定位与重编号检查通过；ordinary
realm必须是认证User subject，不能由user=None的静态namespace或资源槽身份推出。
§103补普通EntryContract的完整结构codec：固定必需槽位、接口全文身份和env key allowlist，
复用既有HandleType/Startup ABI。实际rights、provider/source和资源预算属于Assembly；
包内明确描述引用、初始CAP覆盖及运行消费继续开放，结构通过不代表admission通过。
§104将明确描述引用加入ordinary manifest v2，逐对象self检查核对完整描述及ID，并迁移
真实Native样本/签名。旧schema不回退，同self同ID冲突拒绝；Assembly跨self冲突与
slot/service/source/policy及实际初始表消费仍需联合闭合，4.2继续开放。
§105从同一checked图派生root描述与provider接口，拒绝跨self同ID不同描述，逐项覆盖
所选Service use和全部ServiceClient槽。共享槽保留provider节点/variant边界，完整operation
候选、limits与effective规则同时保留；来源grant、其余初始槽、realm及运行消费仍待联合
接线，没有新增局部identity/cache或准入捷径。packaging全量180项通过，4.2保持开放。
§106将client对应的provider接收槽显式纳入选择，从所选ProvidedInterface.entry的完整
契约核对用途/接口，拒绝借用其它Entry或按同接口隐式合并。来源设计分清ProcessSelf、
Namespace、provider/client与调用者转交；普通self/VFS producer、完整授权及身份仍须按
联合门实现，既有普通staging与BootRoot路径不混用，4.2保持开放。
§107把全部初始槽来源选择、服务和namespace接入同一图，Required/Optional、用途/来源、
完整对象type/interface、转交模式和服务两侧rights联合检查；namespace必须同User部署域
且与同图/app、/deps相等。输出保留选择，不铸造授权或局部identity；完整source认证、
provider总体规则、realm隔离/资源及ENV继续联合接线，4.2保持开放。
§108将全部client槽连接到同图唯一provider部署/entry/variant/接收槽，以provider明确
候选为起点求交完整规则。每个接收槽只保留一个最终集合，所有operation共享逐origin
累计上限；单个槽被RuntimeCode重复引用不重复计费域，服务环和节点重编号保持。
这是静态共享策略组合，当前来源认证、所有origin的资源总量、realm/ENV及完整identity
和运行安装仍须联合完成，4.2保持开放。
本轮shared 333项、packaging 201项全量回归及RV64 package-format无标准库编译通过；
设计取舍和细项证据见临时§108。
§109把持久EnvironmentPolicy接入逐Native实例检查结果，按实际EntryContract验证模式、
canonical可见key子集和EnvBlock容量。actual view/revision/values仍是每次Launch的输入，
不成为Assembly或代码实例身份；ENV-1运行服务/内容codec/MM seal、realm/总资源、来源
认证及完整identity继续开放。现有LaunchAuthority.resource_budget仅约束staged handles，
已记录为资源门后续设计边界，不能当CPU/内存/I/O额度。
shared 337项、packaging 204项全量回归及RV64 package-format无标准库编译通过，细项证据
见临时§109；4.2保持开放。
§110将持久资源规则接到checked Native组合，区分纳秒周期CPU/I/O与进程、线程、handle、
内存、队列和全部provider接收位置的同时占用上限。workspace/user/instance必须恰覆盖，
父子周期相同且逐维收窄；初始Process/Thread/页与启用handle的必要下界不可省略。
静态ceiling允许子额度重叠，不分配资源或保证同时兑现；Preserve commitment仍须单独
担保。实际metering、跨owner扣账与回收、active policy转换、realm/来源认证和完整
identity继续开放，4.2不关闭；设计与验证记录见临时§110。
§111把每workspace唯一的显式隔离选择并入原资源组合，直接改名NativeDeploymentBindings。
RuntimeCode共享宿主执行域，Native target/class沿实际self/profile取得；不新增realm ID、
库级policy或重复format。实际HiveBase容器/trusted admission、跨workspace gateway边界
及完整identity继续开放；generation不进入持久选择，4.2不关闭。packaging全量211项、
OpenSpec strict与目标格式检查通过，细项见临时§111。
§112将Native Action声明直接接入部署组合，按目标workspace/User/name严格排序并
检查引用，只保存名称和原部署关联，不重复entry/subject。别名不创建实例或额度，
Named过滤不要求当前表恰覆盖；完整wire/identity、旧Action pin和实际授权继续开放。
packaging全量213项及OpenSpec/目标格式检查通过；细项见临时§112，4.2不关闭。
§113补齐同图多根依赖拓扑，按Native声明键排序锚定并保留跨根共享、环和包级全部
Content/Service选择。原单根projection/digest不变；完整Assembly策略编码、相关实例
投影与全部identity仍待联合，不能把forest当完整身份。packaging全量216项及OpenSpec/
目标格式检查通过，细项见临时§113，4.2保持开放。
§114将当前checked Native的依赖、部署域/资源、code/namespace、ENV/初始grant、
provider/client原始与最终policy及Action统一为SOSNSEL1静态投影，全部图/实例引用
canonical重编号。重排不变、各字段变更及交集相同而原始规则不同的反例已覆盖，
packaging全量222项通过。完整Assembly wire、相关实例/SCC投影和identity corpus
继续推进；没有新增hash或runtime authority，4.2保持开放。细项见临时§114。
§115落地SOSNREL1当前Native相关投影：从根按client槽顺序沿checked provider关系BFS，
重锚定同一包图，只取可达Native的父域/自身policy，保留provider原始与最终规则，
省略反向clients、Action表和自身声明key。其它client仅通过final变化影响共享provider；
GrantRef不按名字建图。双向环/自环与重排、无关client/User变更和实际final变化已验证，
packaging全量225项通过。全局共享对应、完整wire/identity链仍待实现，4.2保持开放。
§116在两份checked组合间实现静态correspondence：同workspace/key且SOSNREL1相等的
候选，经过Native依赖收敛、同快照包节点双射冲突检查及失效传播，按current声明顺序
输出局部索引pair。单根全相等的Runtime共享拆分/合并会排除A/B而保留独立C，前后
不同包节点/Native顺序及双向环也已验证，packaging全量228项通过。运行对象/授权与
lease关联、完整wire和identity链继续验收；4.2保持开放，细项见临时§116。
§117明确多workspace Native组合只是host联合检查窗口，各workspace仍独立拥有
AssemblyHead；generation/CAS/OperationId属于提交事务，不混入持久选择。WorkspacePolicy
增加稳定assembler来源键，逐实例核对namespace ActionView同源，并纳入全量/相关投影。
同名不证明当前来源权限，也不要求source恰在本Native图内。完整外层持久格式、跨域
external binding/gateway及当前Head授权继续验收，4.2仍开放，见临时§117。
§118补全host跨workspace服务边的gateway来源和边界规则输入：恰覆盖实际跨域client槽，
完整接口求交结果单独留在route，避免一个出口限制反向改变共享provider。全量/相关
选择承诺来源及原规则，仍不创建gateway、不导入当前channel/generation或跨Head事务。
完整external wire、目标导出认证及运行资源门继续验收，4.2保持开放。
§119落实已有依赖forest分量的无堆shared导入检查及host真实包重验，不改变producer字节
或单根hash域。583项shared/packaging测试及RV64 no_std检查通过；完整target witness和
外层身份链继续定稿，不能以分量parser成功代签4.2或运行授权。
§120将既有code projection接回checked graph，按root entry/variant重新派生闭包并逐byte
核对，实际Service uses始终来自当前图。真实多import、共享/独立variant和RuntimeCode环
导入后继续通过重定位与最终权限检查；packaging全量237项通过。完整Native/Assembly
外层及联合身份仍继续闭合，4.2保持开放。
§121区分相关选择与provider聚合的完整核验证据，按指定workspace的全部跨域边派生
target roots，联合核对两份checked组合的exact声明/相关选择与共享关系。无关root不
参与本次共享冲突判定，但其对provider final的实际影响仍由完整聚合保留。packaging
全量241项通过，涵盖双target共享/拆分和包/Native重编号。完整外层
wire/identity、已发布证据来源和当前可用性继续接线，4.2保持开放。
§122补完整namespace/state投影导入，恢复选择后复用原包/域/view/状态检查，再与输入
canonical字节比较。外部view索引按稳定来源重建；当前授权仍由外层取得。244项
packaging测试通过，完整Native CAP/realm/资源与每workspace外层导入继续接线。
§123接通完整SOSNSEL1窗口导入：恢复原始ENV/grant/policy/realm/资源/Action选择，
复用实际包、namespace及原联合能力/部署检查，重算全部派生字段并全文比较后才调用
消费方。每workspace发布wire/identity、来源授权及跨实例状态写者入口继续闭合；
没有新运行对象，4.2保持开放。
§124在Native联合入口比较全部namespace的checked可写BranchRef，拒绝分别检查也合法
的两个同branch写者。namespace保留typed状态并复用原encoder，不增加wire或证明对象；
实际schema兼容、branch授权和lease仍归激活事务。56组矩阵及导入反例、packaging全量
249项通过；每workspace发布wire/identity继续推进。
§125将每workspace选择从host联合窗口分离：SOSWSEL1显式owner policy（含空装配），
全部local Native先作种子再展开远端服务闭包，保留多根共享；local完整namespace/Action
与remote相关见证分开，provider final仍取完整联合计算。正式外层独立导入/hash与已发布
证据绑定继续推进，4.2保持开放。
§126接通SOSWSEL1有界导入，复用窗口字段Reader；owner/local前缀、namespace模式及
引用范围先检查，再按外层expected owner与完整checked证据全文核对。远端related输入
不获得完整窗口重建入口，也不自证聚合。正式hash与发布认证、完整身份链继续实现。
§127固定Native/headless v1内容摘要及source-bound Action：复用BLAKE3与原canonical
全文，三种摘要分域，不转换为内核u64身份。Action从实际checked域/User/name声明
派生；related相等仍需全图共享对应。交互profile、LoadPlan/cache和发布证据链继续
实现，4.2保持开放；精确格式和取舍见Assembly身份设计与临时记录。
§128接入从同一checked装配及原始ELF派生的NativeLoadPlan静态内容：source/related/
namespace、完整ABI profile、段/RELRO、NEEDED成员及相对重定位共同进入SOSNLDP1，
摘要作为该类计划cache key。实际base不进入内容，host物化拒绝任何不同member重叠。
独立cache正文导入、获授权发布/当前证据及MM安装封页、交互profile继续实现，4.2未完成。
§129补SOSNLDP1借用导入视图，复用原组件容量与ABI/profile检查，扫描完整body而不
构造recipe。metadata用于取得候选source，实际消费仍与独立checked计划全文核对。
静态导入不承担持久cache或发布认证，4.2继续开放。
§130核对正式raw-store的ObjectPut/RefCAS、最新terminal receipt和双Flush提交路径，
固定Package Store发布边界：完整记录durable后以exact revision缺席CAS发布，保留闭包claim；
回复丢失从上层journal/索引恢复，不能借旧raw回执或内容相等代签成功。包ObjectHash与
raw ObjectId分域，原始对象存储映射需支持超过256KiB；映射/journal定量格式及corpus
下一步闭合，4.4保持开放。详见[发布设计](package-publication-design.md)，未新增runtime状态。
§131实现原始对象到raw-store的唯一存储映射：96-byte根、256KiB内容片段与4KiB/126项
顺序索引页。shared codec及64KiB有界流式校验重算raw/完整原始摘要，支持空对象和
u64长度，不因单raw对象容量限制manifest。真实full/stripped Native及跨页大对象、
覆盖/顺序/hash/长度反例已验证；完整包发布记录、候选/journal和持久恢复继续完成，4.4未关闭。
§132固定并实现完整包根记录：内联manifest、全部对象映射、原policy分量与证明集合
映射，最大156,000 bytes。Native host入口按独立expected revision和当前machine policy
重查full-self/profile、每份签名及全部原始对象/证明存储映射；多history和跨raw容量证明
集合通过，格式、签名/信任、原始内容和存储漂移均拒绝。operation/journal、revision索引
提交与回复丢失恢复下一步接线，4.4仍开放；本切片不证明根记录已durable或来自获授权索引。
§133固定并实现256-byte publication journal：已知Head、Prepare/Terminal交替与连续
sequence，caller持久token和exact candidate绑定；Prepare记录原winner/缺席，使相同
record的Published/Existing可区分。host按读取预算核对完整链与指定操作复用，预算/读取
失败不变成missing，旧NotPublished不因后续操作发布而失效。M1保留全部历史/claims；
原raw ObjectPut、Head/revision CAS和实际挂载恢复corpus下一步接线，4.4/4.5保持开放。
§134原raw页级发布corpus已接入：实际ObjectPut/Head/revision CAS COW计划生成页镜像，
464个Write/Flush中断组合逐个全量mount、RecoverOpen再mount，核对会话/代际与完整
日志/索引/对象claim。NotPublished后重提、同candidate Existing、持久Conflict replay
和回复丢失通过，坏payload/同ID不同Ref sequence拒绝。它是host完整页持久前缀模型，
未运行target Endpoint/设备；下一步按原要求审计4.4完整覆盖，4.4/4.5目前仍开放。
§135补齐不同合法record的first-published winner和当前trust变化，606个原raw中断组合通过。
候选必须匹配当前policy快照；已发布记录按独立当前policy重验全部原证明，不以历史快照
冻结roster，撤销/epoch变化也不擦除发布历史。4.4原设计要求与证据逐项核对完成，关闭
该门；target Endpoint、unknown fail-stop与容量不足的实际服务验收留在C4实施窗口。
下一步回到4.2完整装配/身份链剩余项，4.5联合门与exact十一根运行投影尚未开放。
§136完成4.2原schema/canonical corpus审计：真实full/stripped的同consumer self/provenance
双provider分支贯穿选择导入、workspace全文核对、Action和LoadPlan/cache重派生；另一
合法分支的window/workspace/plan不能混入当前图。五类静态身份与原字段/图关系矩阵
闭合，4.2关闭。4.1–4.4现均完成，下一步4.5联合PKG-1投影exact十一根实施窗口，
尚不创建新root/policy/runtime或用户admission；M1交互和真实activation仍须后续完成。
§137完成4.5联合审计与authority投影，当前进入tasks §5的十一根实施窗口，下一项5.1。
四新root/catalog尚未实现；默认normal只准备输入，不通过假UserId激活。四独占domain、
46 objects/12 edges、D130首consumer与Audit容量门见实施设计。本轮仅文档，不新增运行证据。
§138开始5.1：catalog v1复用原dependency forest与action seed，shared codec/host真实Native
构建导入已落地。独立commitment之后重验exact包/签名/entry/code closure，不产生User或
Assembly。raw provisioning、machine selector和四服务初始合同尚未接通，下一步继续5.1。
§139接通离线raw provisioning：原完整mount共用，实际ObjectPutNew/RefCAS及全部record/
claim/证明回读、文件RecoverOpen后重验闭合；输入非法/容量不足不发布。离线会话保持实际
Open，首runtime必须RecoverOpen，Close仍由后续真实协议完成。5.1继续selector与四root契约。
以下带日期补充保留历史过程，不覆盖本段当前结论。

**2026-09-08栈预算裁决，2026-09-13更新**：用户明确允许扩大内核栈、减少单帧优化。
C3采用256KiB Thread/idle stack与240KiB runtime call-depth/live-token预算；§264按真实
resident/VM反馈把C4实际分配扩为512KiB、预算496KiB。两档入口余量均16KiB，D126 bootstrap
64KiB与HS128KiB分别保持。下文旧32KiB/24KiB数字属于历史工件证据，不能继续作为新增拆分或
scratch的要求。预算与PM接缝记录见[临时决策§30–31](decision-review-2026-09-08.md#30-用户裁决扩大内核栈停止围绕旧单帧阈值做优化)。
新预算已通过 formal26 的 ELF/backing/signed raw 门与 v17 QEMU 回归；容量放宽不代签2.4资源闭包。

**最新验证补充（临时§67）**：生产基线v51/formal66沿用256KiB栈，完整最深调用链231,328字节。
MM完成窗口校验、私有registry staging及六次启动调用后，在原Ready请求处注入真实取指故障，
MM原D90、PM自然退出、878页回收、35项final事件、registry退役及883轮结束通过独立核验。
本轮只扩展host fixture，覆盖内核staged import因scrub Retry保留后经MM/PM终止与window关闭的
terminal retirement预检；未越过Completion/双方ack屏障。§68进一步核对正式同步HS不产出
Uncertain，当前没有该Retry返回用户态的实际运行依据，staged candidate最终组合证据保留为
未证明；不新增测试专用production接口。全Ready后MM真实故障已通过：原MM D90/control
revoke各一次，四个ordinary successor自然Exit，PM原Clock拒绝后自然Exit15/stage4，七根
published、829页scrub、35final、control退役和863轮结束由独立verify核验。§69进一步完成
RNG已Receive且原Unavailable Reply未提交时的首因fault：原Invocation/envelope/Reply关联、
七根最终释放、829页scrub、35final/control退役及865轮结束通过。不代签DMA执行中或Entropy
用户态Close。§70已实现内部MmTerminalOnly，复用原Ready-MM身份和PM barrier；全部ecall
在解码前拒绝，原非法指令进入既有D90。v52/formal67的929项kernel host及cross/ELF/debt/
signed raw通过，最深链仍231,328字节。真实Entropy原WaitMany入口PC0后，MM恢复原Wait，
原Clock收到15后自然unimp，完成原D90/control revoke；PM自然退出后829页scrub、35final/
control退役及864轮结束由独立verify通过。其它故障时序和C3出口保持未完成。
§71同v52另补Audit真实partial-store：写出32字节后受控清SUM，原cause15/fixup返回12，
source未提交、Wait原sequence1/READABLE保留，重试逐字交付同一EventId(1,1)；原启动继续到
RawStore Ready及299条Drain，独立verify与29项Audit host通过。受控CPU故障和外部公开重试
的边界见临时文档，不作为正常映射竞态或服务自身恢复的证明。
§72进一步闭合2.7：非空source下capacity+1仍保留原record/Wait，30项Audit host通过；
实际容量首因后Block/PM自然退出、5published/2unpublished、829scrub/35final/control退役与
852轮结束通过。当前v52无注入正常运行也完成mount/CryptoReady、全部Ready和301条Drain。
§73已补齐2.8：Audit暂停Drain、63次Yield期间其他根完成62轮调用，原Start返回20。
只读短程复核实际64槽无Vacant分支；完整运行Block/PM自然退出，5published/2unpublished、
829scrub/35final/control退役及852轮结束通过。结合现有正常和Audit退出证据，勾选2.8；
生产仍为v52/formal67，栈保持256KiB。后续核对2.2–2.5，raw-store重挂载/unclean recovery
等剩余出口继续独立闭合，不重复已完成的copy、容量或消费者停顿场景。
§74已按原要求勾选2.2，签名七根镜像回读/正常stage-only与Audit前置均有完整证据。
两次实际同盘启动另完成Open→RecoverOpen：anchor1/Closed→2/Open→3/RecoveredOpen，
session0→1→2、unclean0→0→1；两轮全部Ready/CryptoReady、301/304条Drain及原ClockEpoch1/2
通过，前后完整anchor/transaction与BootControl事实由独立链式verify核对。已挂载后异常中断
的重挂载子项闭合；2.3–2.5其余适用门继续汇合，不将此等同事务中途crash或POWER clean关闭。
§75已逐项核对2.3并勾选：ordinary三类终态入口、同一canonical current validator、source/idle
两栈域、不可失败tail与scratch清理及不同successor均有host/ELF/实际运行证据；其余root备注
已过期。2.4也已完成：七根全Ready后PM真实instruction fault，barrier后零用户restore，
七个D130、829个HS scrub、35个final事件/control退役与867轮结束均通过独立verify。
原Wait/IPC/Device/AS/Completion闭包逐项核对，Audit内部source依D131保留至重启。
下一项为2.5整个C3出口汇总；staged-import Retry不可达组合仍按§68保留条件性债务。
按用户再次确认，维持Thread/idle 256KiB，不为单帧数字增加拆分或scratch。
零digest ReadyFailed待办经完整
decoder/dispatcher调用链核对撤销为误报；证据和边界见[临时§67](decision-review-2026-09-08.md#67-撤销零-digest-误报补初始化后的-pre-ready-mm-时序)。

**2026-09-08 MM D90 当前切片**：Ready MM 已接联合 control revoke/fault freeze/provider Closing，
Started-not-Ready MM 复用同一 D90 尾段并保留实际 Armed handoff / Prepared control；双方退出顺序、
exact replay 和 commit 身份漂移拒绝通过 907 项 kernel host 回归。formal26 完整门及 1 项 signed
raw 语义通过；39 runtime ROOT 最深 185,184 / 245,760 bytes。最新冻结为 `audit-seven-v17/`，
正常 QEMU 两批 RNG / Entropy、CryptoReady、RawStore Ready / 301 条 Drain，以及早期 PM 退出
清除 current 的回归通过。slot 剩 356,992 bytes，resident 仍 878 / 1024 页；身份与证据见临时决策§34。
formal MM trap 跨栈尾段、D130 typed final release 和 PM 整代回收仍未完成，2.4 不勾选。

**2026-09-08 PM 跨栈当前切片**：三个 PM 终止入口现在先在源栈准备完整事务，再切到既有 idle
栈执行 D90，保留 ReadyFailed 的 materializer journal / phase 收尾。formal29 完整门通过，kernel
909 项（908 常规 + 1 signed raw）、42 条 runtime ROOT，PM source 最深76,736、idle32,016 bytes。
最新冻结改为 `audit-seven-v19/`；ProcessExit、ReadyFailed、真实 instruction page fault 三个早期
PM QEMU 场景均观察到首写前切栈、D90后current清零。正常七根启动、两批RNG Reply及CryptoReady
通过，本次含一次早期DeadlineExceeded，最终302条Drain。完整身份和证据见临时§35。
PM Unhealthy classifier、可消费wake的整代continuation、MM formal终止与D130 release仍未完成。


**2026-09-08 PM provider联合切片**：PM D90现在一并关闭真实provider Endpoint，并将未启动
permit Terminal与DestroySource按PM冻结后的状态放进同一个Wait batch。先Closing metadata、
再child cleanup归还PM client引用，最后PM freeze/联合Wait/ledger，避免旧引用快照覆盖正常release。
910项host和formal30完整门（另1项signed raw）通过；42个runtime ROOT，PM source最深120,832、
idle41,856 bytes，仍使用256/240/16KiB配置。冻结镜像为`audit-seven-v20/`；三个PM终止QEMU
及正常启动/两批RNG/CryptoReady/302条Drain回归通过。身份与本次证据见临时§36；2.4保持未完成。

**2026-09-08 kernel D90 首轮切片**：PM barrier 后从账本逐个选择尚无 TerminationFact 的
started ordinary root，MM 最后；每根独立预检/提交 D90 和 future wakes，既有 idle 栈每轮重置，
不增加持久游标。PM 自身也消费联合 Wait 的 future wakes，删除旧 registration-zero 门。
退出准入只要求无 current/active hart，保留 resident_harts 供后续 typed shootdown；原首次启动
Gate-1 不变。912+1 内核测试、formal33 全部门和 43 runtime ROOT 通过，新入口最深209,696 bytes，
沿用256/240/16KiB。最终 `audit-seven-v22/` 的早期 ReadyFailed 与七根 Ready 后 PM ProcessExit
均通过 QEMU；后者实测六次 D90、MM 第六、下一次返回 false，全程无用户恢复。临时§37记录
裁决、v21准入失败及修复、SHA与证据。IPC/bulk/fault/D130/completion回收仍未齐，2.4不勾选。

**2026-09-08 kernel IPC 回收切片**：全根 D90 后核对全部 ledger/lifecycle termination facts 与
零 Wait 注册，复用含 bulk 的 `reclaim_provider_ipc_step`，按 ordinary/MM/PM 顺序记录真实IPC receipt。
Frozen bulk view改为按两侧实际phase解析，不放宽Published/Frozen边界。913+1内核测试、formal34完整门
及43 ROOT通过，退出入口仍209,696 bytes/240KiB，resident878/1024页。最终 `audit-seven-v23/`
QEMU全Ready退出实测六次D90、一次bulk/Invocation terminal和五份IPC receipt；提前到最后Start后的
首次Yield退出也完成六次D90及五份receipt。详见临时§38；Device、剩余bulk ownership、fault、D130与
completion仍待收尾，2.4保持未完成。

**2026-09-08 ordinary ReadyFailed**：v47在Audit首次Ready前提交公开失败请求，真实D90唤醒
PM原StartPermit Wait；用户返回Terminal/u64::MAX，PM自然声明ProviderDead/PermitTerminal。
3根published、4根unpublished的final release/双方ack、829页scrub和MemoryControl退役通过，
835轮结束。证据见临时§62；镜像/期限/256KiB栈保持。MM Ready后真实零PC故障已在§63
定位到MmActive被formal fatal guard拒绝，尚未进入MM D90；该正式接线及其它根/调度时序待补。

**2026-09-08 全Ready后Audit退出/硬件故障**：共同launch起算与正文一致。v47仅保留8个启动观察断点，
terminal断点推迟到注入前安装；原30秒窗口内六次Start完成，MM及ordinary roles2–6实际Ready。
随后Audit公开退出、PM原Clock拒绝15后自然退出，七根published D130/final release/双方ack、
829页scrub与MemoryControl退役全部通过；同镜像全Ready后PC=0真实取指页故障也完成同一闭包，
两次各867轮结束。见临时§61；原v47镜像/期限与256KiB
栈均保持。ReadyFailed/MM fatal及ordinary successor其它时序仍需独立验证，整体项不代签。

**2026-09-08 post-MM StartFailed 原错误回复**：从原PM permit保留canonical root plan，
对照lifecycle/ledger StartFailed、retained rollback、首因及错误状态后，沿exact Unhealthy PM
回复并由PM自行退出。真实WaitSource耗尽的身份漂移反向测试、formal61完整门/929项kernel
host通过；v47公开Wait越过原启动期限后提交原Audit permit，真实失败回复8、PM自然退出，
829页scrub、七根final release/双方ack与MemoryControl退役，834轮结束；零PC回归835轮。
证据见临时§59，栈保持256KiB。去除启动期PM trap观察后仍跨过C3 300M tick启动预算，
起算/耗时下一步按§60核对；全Ready后Audit故障未到达注入点，2.3/2.4/2.7/2.8不勾选。

**2026-09-08 零PC取指故障修正**：通用trap身份检查保留CSR/frame精确匹配，移除额外
sepc非零门；不返回的Fault/D90不借用syscall continuation要求。formal60完整门/929项kernel
host通过；v46真实Audit PC=0产生取指页故障，完成D90、PM自然退出、829页scrub和七根
final release/双方ack，835轮结束；同内核self-exit回归通过。栈仍256KiB，见临时§57。
全Ready后Audit故障探测被post-MM StartFailed的生产fatal挡在注入前，已单独记录§58待处理；
2.3/2.4/2.7/2.8整体仍未完成。

**2026-09-08 Unhealthy PM 终态入口**：复用原ledger完整health与canonical PM证明，将
MMStartFailedPm收敛为PmTerminalOnly；非退出ecall在子分发前回复ProcessExiting，PM原错误
分支自行退出，MM失败仍保留原强绑定和status。formal59完整门/929项kernel host通过；v45
Audit真实self-exit后PM自然声明退出，829页scrub、七根final release/双方ack、MemoryControl
退役，835轮停止；同内核MM StartFailed回归880轮停止。栈保持256KiB。证据和裁决见临时§56；
其余ordinary/MM/全Ready后故障矩阵未代签，2.3/2.4/2.7/2.8整体不勾选。

**2026-09-08 MM StartFailed 最终收尾**：原 MM lease 消费点将完整 fault rollback fact
移交 ledger RolledBack slot；原 window 与 semantic 页在既有 idle gate 清零，全根
Completion/双方 ack 后退役原 registry。失败计划不授予 handoff/control 的最终关闭豁免。
formal58 完整门通过；v44 的真实 launch-expiry StartFailed 场景经49+829页HS scrub、
七根 final release/双方ack 后880轮停止，同内核 pre-Ready 回归884轮停止。Thread/idle 栈
保持256KiB，最深退出链231,328 bytes。证据与边界见临时§55；2.4整体保持未完成。

**2026-09-08 MM StartFailed transport 关闭**：原 window 与 whole-root detach 在同一失败
事务预检，消费同一次 VM closure 后进入 Closing，原逐页凭证继续用于 HS scrub/recycle。
正常 MM Start 只读预检；真实失败 fixture 已验证一次撤映射、错误 receipt 与可重试响应后
两页实际回收至 Closed。fault rollback 的 ledger 归属、idle 调度和该身份的 registry retirement
另行闭合，不以本切片代签整代失败收尾；证据见临时§54，2.4 保持未完成。
formal57-r2 完整门与最终 v43-r2 pre-Ready PM exit QEMU 回归通过，884 轮推进；
这条回归不代签 MM StartFailed 的 QEMU 收尾。

**2026-09-08 Ready MM control 退役**：D127 的 Revoking→Retired 接入原全根 final wave。
首个 effect 前核对原 ledger activation/termination 与 canonical profiles，全根 Completion/
双方 ack 后清原 profile 并置 Retired；普通关表仍保留 Revoking。guest 重初始化、同代 MM
replacement 与 workspace restart 保持独立。formal56 完整签名门及非空 profile 定向测试通过，
退出最深 231,328 bytes/256 KiB；实际 QEMU 证据见临时§53，2.4 保持未完成。
v42 三条 QEMU 均通过：正常全 Ready 在七根 Completion/双方 ack 后 control retire 返回一次，
868 轮 true/第 869 轮 false（含一份实际 Pending Bulk terminal）；Ready 后提前退出同样退役，
834 轮；pre-Ready 原 registry 事务 884 轮。输入、摘要与精确提交顺序见§53。

**2026-09-08 pre-Ready registry final wave**：在所有最终 effect 前，原 materializer 完整校验
registry/root receipts、MM termination、Armed handoff/Prepared control 和 Closed window，计划
仅在同 gate 借给 router；全根 Completion/双方 ack 后消费 optional staged import 并进入 Retired。
formal55 完整门、926 项 host 及 v41 真实 pre-Ready QEMU 通过：49 页 transport+829 页 semantic
HS scrub、2 份 published+5 份 unpublished Completion/双方 ack，原 registry 退役返回一次，
884 轮 true 后下一轮 false。最深退出调用链仍 231,328 bytes/256 KiB。其它 generation owner、
materializer-owned failed roots 和 staged candidate 的独立实测继续拆分，2.4 不勾选；见临时§52。
v41 同镜像 post-Ready 提前退出与正常全 Ready 均通过：分别 834/867 轮 true 后下一轮 false，
后者 7 次 detach、829 页 HS scrub、7 份 Completion/双方 ack。脚本、输入摘要和观察边界见§52。

**2026-09-08 混合 root final wave**：原短生命数组联合两种typed plan，完整root/ledger槽和
跨表引用数预检后先提交PM，再提交其余root。非零StartFailed必须匹配原termination和RolledBack
fact，最终完成观察要求全部root的Completion/双方ack。925项host、实际PM先关闭两个permit观察
再finalize child的fixture、formal54完整签名门通过；256KiB栈不变，最深231,328 bytes。
未Ready MM owner与materializer-owned失败root的混合收尾仍待闭合，2.4不勾选；详见临时§51。
v40真实MM Ready后提前退出通过：5份原typed rollback、2次detach、829页HS scrub，7次预检
先于2份published和5份unpublished Completion/双方ack，834轮true、下一轮false。此为root集合
闭合证据，不代签generation owner退役。
v40同镜像全Ready回归也通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；两条最终QEMU证据和输入摘要见临时§51。

**2026-09-08 per-root final release 输入收敛**：去掉原unpublished plan/closure对全代rollback
receipt的耦合，原draft与ledger terminal root共用同一typed plan校验；Aborted permit的
Process/LaunchOperation/LaunchAuthority、唯一Frozen Thread和原fault/AS/scrub/table必须全等。
全代materializer预检保留，closure编码域改为v2。925项host和formal51完整签名门通过，最深
231,328 bytes，256KiB栈不变。混合代caller、精确非零status准入和未Ready MM owner收尾仍待
接通，2.4不勾选；详见临时§50。
v38同镜像全Ready QEMU通过7次detach、829页真实HS scrub与7份Completion/双方ack，
867轮true、第868轮false。此为原published路径的v2回归，不代签新adapter的runtime接线。

**2026-09-08 未启动 root resident scrub**：在原整代屏障后，核对ledger完整fault rollback及
lifecycle原StartFailed/detached身份，再复用原journal和HS request/receipt清零。925项host与
formal49完整签名门通过，最深231,328 bytes，栈仍256KiB。v36真实PM提前退出完成全部829页
semantic scrub（新增未启动五根的698页）、49页transport及两个published AS detach，883轮true；
最终prepare仍StalePermit且无Completion，2.4保持未完成。见临时§49。
v36同镜像全Ready回归通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；本次Pending bulk为0。

**2026-09-08 未启动 root fault 回滚证明保留**：三条 ledger-owned cleanup 路径在首个副作用前
准备 typed fault plan，消费 lease 后把完整 fact 留在原 view journal。原 materializer-owned
PM/MM失败与整代回滚保持独立。925项host、扩展的真实PM清理fixture和formal47完整签名门通过，
栈仍256KiB，最深231,232 bytes。v35提前退出观察到五个child的真实typed rollback入口/返回，
后续仍完成49页transport、2次detach和131页semantic scrub；最终StalePermit、无Completion，
未启动root的scrub/final release与剩余owner仍待闭合，2.4保持未完成。详见临时§48。
v35同镜像全Ready回归通过7次detach、829页scrub和7份Completion/双方ack；867轮true，
第868轮false。退出断点按阶段安装，本次Pending bulk为0。

**2026-09-08 未 Ready MM 的 import transport 回收**：全代 D90/IPC/Device/layout 屏障后，
从 exact MM termination、StartFact、Armed handoff、Prepared control 绑定原 window journal，
整窗关闭一次，每轮最多 scrub/recycle 一页，Closed 后才进入 D130。保留 registry/control/handoff
owner。925 项 host 和 formal46 完整签名门通过，最深231,232 bytes，256KiB栈不变。v34真实
PM提前退出完成49页transport、2个AS detach和131页semantic scrub，185轮true后在最终prepare
返回StalePermit；transport切片通过，完整提前退出未通过。未启动root与剩余owner仍待处理，
2.4保持未完成；临时§47保留负证据、详细计数和摘要。
v34正常回归在七根Ready后再安装退出断点，通过7次detach、829页scrub及7份Completion/双方ack，
867轮true、第868轮false；此次无Pending bulk。两次提前安装全部退出断点的启动失败保留为负证据，
没有修改guest时钟或production deadline；详见临时§47。

**2026-09-08 已发布 root 最终回收**：整代 detach/scrub 后一次准备全部 lifecycle/ledger
最终计划，并核对跨表 Buffer/Device 总引用；同 gate 按 root index 完成 fault、root/ASID、实际
HandleTable、Thread/Process 回收，保存完整 Completion 后确认两侧 ack。PM 先关闭 child permit
观察，child 后回收 permit 槽。925 项 host 测试通过；formal45 全部门与 signed raw 通过，栈深
230,704 bytes，仍用256KiB。v33 QEMU 全Ready且有1个Pending bulk退出：7次最终prepare在首个
提交动作前完成，7份Completion/ledger记录/ack在一轮true提交；共868轮true、第869轮false，
exact完成观察通过且无用户恢复。完整证据和边界见临时§46；未启动/未Ready MM及整代owner
retirement仍待处理，2.4保持未完成。

**2026-09-08 D130 拆页/清零接线**：全代 D90/IPC/Device/runtime placement 屏障后，正式 idle
沿原 AddressSpace phase / resident journal 每轮 detach 一个 AS 或真实 HS scrub 一页。Ready MM
的最终 control 观察要求 Revoking 与 lifecycle exact TerminationFact，移除观察后保留 binding/profile。
924+1 kernel 测试与 formal44 全部门通过，退出调用深度 230,704 bytes，仍用 256KiB 栈。
root/ASID、fault domain、HandleTable 与 Completion 最终 release 尚待接线，2.4 不勾选；临时 §45
区分本阶段证据和后续 Completion-aware barrier 债务。
v32 QEMU 全 Ready 退出通过：原前置闭包后完成 7 个 AS detach、829 页真实 HS scrub/journal commit，
共 866 轮 true，第 867 轮 false；idle SP=0x5afa7000、current/sscratch=0，无用户恢复。输入与
runner/observer/trace 摘要已核验，证据在 `audit-seven-v32-generation-d130-detach-scrub4/`。

**2026-09-08 最终句柄引用预检修订**：Buffer/Device从use-time current_revocation检查改为
exact终态和引用数预检；按原HandleTable计划统计本次全部release，防止同对象多句柄下引用不足。
使用权限不恢复，Device仍需已消费driver receipt。924+1 kernel测试、formal42完整门和v30启动/
退出回归通过，仍用256KiB栈。正式D130尾部未接通，MemoryControl与Completion继续独立处理；
2.4不勾选，证据边界见临时评审§44。

**2026-09-08 runtime placement收尾**：全D90/IPC/Device barrier后，kernel沿原slot完成
BulkRevoked逐页HS scrub与projection release/ack；BulkReserved验证同代Frozen双方、exact
CallerOwned Buffer及空provider range后撤销observation，不提前清引用或owner页。923+1 kernel测试、
formal41完整门通过，栈仍256KiB，退出入口209,696 bytes。v29全Ready自然退出完成5个placement
release/ack，总计30轮true、第31轮false；借出期间退出专项按ReturnOnAnyTerminal先归还，再释放
4个placement，共31轮true。BulkRevoked尚无实际QEMU scrub覆盖，详见临时评审§43。
D130/HandleTable/completion尚未闭合，2.4保持未完成。

**2026-09-08 Device pin与最终receipt接线**：全D90/IPC后先terminal revoke原DmaWindow，
再quiesce/附件解绑，从原custodian pin journal完成backing unpin/release和resident DMA detach，
最后fn24及ObjectAuthority联合验证的driver receipt。terminal Buffer保留引用供后续HandleTable关闭。
920+1 kernel测试、formal40完整门与v28 QEMU通过；26轮true包含2份window撤销、2份pin回收、
2台Device释放和2份driver receipt，第27轮false，无用户恢复。栈保持256KiB，退出上界209,696 bytes。
D130/HandleTable/completion等整代闭包仍待处理，2.4不勾选；证据与裁决见临时评审§42。

**2026-09-08 Device attachment正式接线**：全设备静止后，从原slot选择附件，每轮DMA或MMIO
解绑一个。DMA静止receipt由已保存fn25 grant私有派生，失败保留同operation；MMIO复用Frozen
视图的逆序撤映射。formal39与v27 QEMU通过，18轮含4个真实附件终结；pin/Buffer与最终Device
reclaim仍保留。另修正G-stage先清slot再验leaf的错误，详见临时评审§41，2.4不勾选。

**2026-09-08 Device quiesce正式接线（接续下述机制切片）**：fn25返回独立可信静止事实，
kernel落入原Revoking slot后释放Stop journal；全D90、全IPC之后每轮静止一个Device。
QEMU backend执行有界VirtIO reset与隔离目标source的PLIC completion，保留全部attachment和pin。
fn24已接入真实backend，但最终Device reclaim、逐项解绑与pin释放尚未闭合，2.4仍未完成。
formal37完整门及v25 QEMU通过：14轮推进包含两次真实quiesce，细节与证据边界见临时评审§40。

**2026-09-08 Device quiesce机制切片**：HS原Revoking lease新增同operation的quiesce事实；允许
attachment存在时先静止硬件并保留physical owner，计数归零后才terminal release，成功重试不重复
backend。3项独立authority/counter测试与formal35完整门（913+1 kernel、43 ROOT）通过；沿用
256/240/16KiB，退出209,696 bytes、HS122,896 bytes。`audit-seven-v24/`七根Ready后PM退出QEMU
回归通过，仍为六次D90、一次bulk/Invocation terminal及五份IPC receipt。仅机制，真实reset/PLIC、
private quiesce wire与kernel DMA/MMIO/pin回收尚待接线，fn24仍关闭；2.4未完成，详见临时§39。

**2026-09-08执行更新**：用户授权未逐项决策按推荐推进并写临时记录。[D131](../../../docs/decisions/D131-startup-audit-collection.md)
已采用独立Audit root、C3七根/C4十一根、有界易失启动spool及C5前durable门。
取舍集中在[临时决策记录](decision-review-2026-09-08.md)。当前代码已切为 Native6 /
InitialHandlePlan4 / canonical七根；typed AuditStream Drain/Wait、真实328页spool、StartCommit
联合启用和未发布回滚已接入。完整host/cross/ELF/debt/signed raw门通过：kernel897项，37个
runtime ROOT全部满足24,576-byte门，完整入口59,712/65,536 bytes；新增实际签名镜像的kernel
root语义检查通过。真实物化为829 semantic + 49 import = 878/1024页，未扩大resident pool。

容量首因冻结工件为`target/c3-test-generation-20260907/audit-seven-v13/`及source-proof；v9–v12历史成功和负向记录全部保留。
v3已验证PM/MM/Audit/block/rng Ready、七根StartCommit、6次656-byte Drain成功与空源Wait。
Entropy的MM请求期限、source grant寿命和误用provider-only Describe已修正，ReadyContract为v3；
共同启动期限采用有限30秒、machine epoch4。v7已真实提交Entropy Ready、创建第一笔FillBatch，
双目标WaitMany成功阻塞并切换执行。v9补齐RNG provider分类和source附件预算后，RNG两批
Reply的epoch/sequence为1/1、1/2，Entropy两次TakeResult/Close成功并进入CryptoReady；同一冻结
镜像低干扰运行还观察RawStore Ready和301条Audit记录。完整逐trap运行仍暴露短Invocation grant
使延迟终局读取失败。v10已补齐最后observer的结果放弃、附件释放及local Close proof，
普通成功TakeResult/Close与RawStore Ready回归通过；provider退出注入后，PM在Unhealthy入口
先停机，尚未验证Entropy的Unhealthy Close返回。v11修正精确deadline当刻Cancel的到期仲裁，
两批Reply/TakeResult/Close、CryptoReady与301条Drain/RawStore Ready回归通过。v12已按临时
决策§25用既有source grant交集签发观察期限，actual SleepUntil跨过operation deadline后，
同一Invocation的TakeResult/Close成功；两批/CryptoReady/mount继续通过。v12-drain-reject还验证
未映射/只读Drain失败后READABLE/sequence不变，重试交付EventId(1,1)，并完成301条Drain及
CryptoReady/mount。v13已实现实际create精确容量事实、Root/AuditCapacity首因与formal联合wake，
897项kernel/完整正式门和正常301条Drain/CryptoReady/mount通过。MM首次Ready结果使用既有
同trap暂存区，栈深24,208 bytes。专项QEMU另实测capacity2048/attempted2049及同次Start的
AuditUnavailable返回。下一步独立闭合partial-store fault/source留存与D90/PM teardown。
2.2/2.7/2.8仍不勾选；历史六根证据不代签七根目标。

v14栈容量切片：128KiB Thread/idle、112KiB runtime门、16KiB入口余量已落代码，
kernel897及完整host/cross/ELF/debt/signed raw门通过。正式根从37补到39，PM ProcessExit
81,952 bytes、PM fatal82,896 bytes；原37根均保持通过，bootstrap59,712/65,536、
HS122,896/131,072。新增3,244,032 bytes kernel BSS，正常QEMU两批Reply/48-byte TakeResult/
Close、CryptoReady、RawStore Ready/301条Drain通过，resident仍878/1024页。
最新冻结为`target/c3-test-generation-20260907/audit-seven-v14/`与`audit-seven-v14-source-proof/`；
kernel SHA-256=`7b223610ef22144b6a6a3ca15d9cce87998bcf39ec859f5a136febe31d65b294`，
signed raw=`abaab2fc9e04b81995e208450e4d3ffd5b5e68d5cb19b7b5f8eb72c2ab5779e0`，
provisioned raw=`746982c7eac622164ed439c5859a16e697a4134d6bd413aaf4772a474f57d79b`。
输入、observer、trace与摘要分别保留；PM整代barrier/资源闭包仍未实现。
追加v14早期PM退出证据：PM Ready真实返回成功后，仅将用户寄存器改为同一ecall处的
ProcessExitDeclare(status7/reason9)。实际进入PM退出handler，完成旧PM D90尾段，抵达
`formal_kernel_idle_entry`入口时current_context和sscratch均为零。证明扩大栈后这条
81,952-byte调用链可执行；此时尚无non-PM StartCommit，observer在idle汇编执行前停止，
不代签D130 final release或整代teardown。证据保留于`audit-seven-v14-pm-early-exit/`。




本节给出开工依据；§2.3 的带日期记录只证明当时的 checkpoint。后来的审计若撤销旧证据，
必须更新本节，不能要求接手者从日志末尾猜当前结论。文档对账后已在合入 main 的基线上
完成正式 host/cross/ELF 调用图复测；33 个 runtime ROOT 与独立 bootstrap ROOT 均有
numeric depth，SoS 栈门通过；测试 key-backed signed raw 与 QEMU stage-only 已通过，
D126 已按用户裁决对齐 RV64 并通过真实入口正反例；HS stvec 对齐已修复并验证真实 VS ecall 路由，
尚无 six-root 运行证据。

| 范围 | 当前事实 | 尚缺的完成证据 |
|---|---|---|
| C1/C2 | 已达到各自 mechanism phase exit；仍保留长期任务 ACTIVE/IMPLEMENTED 状态 | C3 production binding、后续故障门、C7 删除；不重新开 C1/C2 主线 |
| C3 工件 | 七个 Native root真实ELF/artifact、exact-seven checked profile、7/6/30签名bundle与kernel实际root语义门已通过；实际物化878/1024页 | mount/CryptoReady及故障/恢复验收尚未通过 |
| C3 正式入口 | 唯一 formal runtime owner 已包含 PM/MM/ordinary root、MM bootstrap/Ready、wait/idle、IPC 与 Device/interrupt 接线；当前 host/cross/ELF/debt 与栈门通过 | ordinary D90 正式故障运行、PM 整代 teardown 及 signed raw/QEMU 运行与恢复证据仍未闭合 |
| 首个 P0：调用图与栈 | 1.1–1.3 已完成；已补齐入口父帧并完成回滚/BindGeneration 切片，完整 `_start` 为 59,664/65,536 bytes；两个 StartCommit 与实际 idle continuation 已进入 enforced ROOT，33 个 runtime ROOT 全部 ≤24,576 bytes；无 BLOCKED/UNKNOWN | 后续按当前256KiB/240KiB/16KiB预算重建ELF、backing与签名镜像门；栈闭合不等于C3出口 |
| 独立 P0：Device StartCommit | 2.1 已闭合：HS 前 effect-free 准备 exact WaitSource，lease 成功后不可失败地 arm；重入复用原 source | host 容量耗尽/同身份重入与 ELF 栈门通过；不代替外部 lease 的 QEMU 故障证据 |
| B3d | 用户已授权生成测试 boot key；epoch 2 的 signed raw 认证回读和 stage-only QEMU 已通过；HS owner 返回副本导致的栈溢出已修复 | D126 入口与 HS trap 路由已验证；runtime CSR 对齐已补齐；下一步追踪 bootstrap 共享错误出口的真实前驱，再验证 six-root；HS 完整栈门另补 |
| B3e 与 PM teardown | ordinary dispatcher/scratch/跨栈尾段的 host/ELF 门已通过；PM loss coordinator 仍只覆盖早期窗口 | B3e 正式入口 D90/CSR 故障运行；独立推进已启动 MM/ordinary roots 时的 PM whole-generation teardown，再汇合恢复证据 |

**1.1／1.2 历史 checkpoint（2026-09-07；当前状态见下方 1.3）**：正式 kernel 固定 `-C jump-tables=no`，
core/compiler_builtins 同步重建；exact ELF extractor、uaccess frame 和 BLAKE3/root-DAG
递归证明沿用 1.1 的已核实规则。1.2 将 source/transaction、materializer 和 runtime arenas
逐项写入既有 formal owner 的最终槽；transaction 结束或拒绝后擦除 source storage。
import-window abort 在同一 frame 内准备并消费原计划；空页表回收改用原有定长数组迭代，
保留 alias/cycle 与完整预检、断链、shootdown ACK、释放顺序，删除不再适用的两条 VM
递归注解。resident 提交借用 blueprint/roots，保留所有 exact 比较；布局预留的临时数组
在后续物化与 seal 前结束 lifetime。没有新增内存权威、放宽阈值或删除失败路径。
各链已独立提交（`7a39f8b` 至 `b78df44`），新测试覆盖 source 槽拒绝/重试/擦除、满页池
深链以及 alias/cycle 拒绝时的无副作用。

bootstrap 从 326,704 降至 **62,592 bytes**，低于 D126 的 65,536 bytes，已成为独立
stack domain 的 enforced ROOT；当前最热链为 `boot_to_pm_active →
progress_failed_production_materialization → rollback_published_pages_step →
close_import_window_before_layout_seal → abort_building → prepare_unmap_resident_4k`。
全部 33 个 root/probe 仍为 numeric，无 missing-size、unresolved-indirect 或未证明递归。
该 checkpoint 有 27 个 runtime ROOT 低于 24,576 bytes；进入 1.3 时的超限基线如下。

| root / probe | 保守 bytes | 预算 bytes | hottest path 入口 |
|---|---:|---:|---|
| `formal_handle_pm_post_mm_start_commit` | 36528 | 24576 | `dispatch_formal_post_mm_start_commit → start_production_post_mm_root → start_post_mm_root` |
| `formal_handle_pm_start_commit` | 42480 | 24576 | `dispatch_formal_mm_start_commit → start_production_mm → finish_mm_start` |
| `formal_handle_ordinary_capability` | 28944 | 24576 | `formal_handle_ordinary_mm_invoke_start` |
| `formal_handle_ordinary_mm_invoke_start` | 28848 | 24576 | `preflight_formal_ordinary_mm_invoke_start_into → prepare_invoke_start_into` |
| `formal_handle_mm_first_boot_root_ready` | 30400 | 24576 | `dispatch_formal_mm_boot_root_ready → commit_production_mm_ready_outcome` |

复现入口：`PATH=/Users/lordcasser/.cargo/bin:$PATH bash crates/boot/verify-formal-abi.sh`，
固定 nightly-2026-07-20 / `targets/scriptos-rv64.json`。本轮最终日志为
`/tmp/scriptos-c3-stack-formal4.log`：kernel release **834/834**、其余 host suites、RV64 build、
真实 Entropy ELF producer、extractor/walker 正反 fixtures 通过；bootstrap enforced gate 为 OK。
整体 exit 1 仍由上表 runtime 超限及两个 BLOCKED probe 引起，尚未运行签名/QEMU。
fmt、diff 与架构债务不增加门通过。此 checkpoint 的 ELF SHA-256 为
`db0992a7a65e949c932a136f7fa0f074f49219bcd13eb9caf4549430ab5192af`；ELF、完整 graph、
函数范围、disassembly、hottest paths 与重算脚本保存于本机
`/tmp/scriptos-c3-stack-review/iteration9/`，重算与最终门一致。

**1.3 当前实现证据（2026-09-07）**：完成 runtime/StartCommit 的逐项收束，两个
StartCommit 已进入正式脚本的 enforced ROOT，删除临时 BLOCKED probe 分支。32 个 runtime
ROOT 与独立 bootstrap ROOT 全部为 numeric OK；预算、UNKNOWN/间接调用拒绝规则和
BLAKE3 17-frame 保守递归证明均未放宽。

| enforced root | 当前 bytes | 预算 bytes |
|---|---:|---:|
| `formal_handle_pm_post_mm_start_commit` | 23600 | 24576 |
| `formal_handle_pm_start_commit`（包含 MM/post-MM 两条分派） | 24496 | 24576 |
| `formal_handle_ordinary_capability` | 23552 | 24576 |
| `formal_handle_ordinary_mm_invoke_start` | 22384 | 24576 |
| `formal_handle_mm_first_boot_root_ready`（runtime 最大值） | 24576 | 24576 |
| `formal_bootstrap_root_active` | 62592 | 65536 |

实现保留完整 exact token、检查顺序和失败分支：canonical resident receipt 用原 4096-byte
哈希字节流分段输入；IPC 直接写最终 invocation/enqueue 槽，只携带实际需要的 parent context；
MM Ready admission 借用最终槽，关闭 import window 后才移动原计划。MM/post-MM StartCommit
使用同一 `FormalRuntimeStorage` 中独立且可擦除的 operation scratch，publication/abort/success
原计划逐字段写入，dispatch 每次返回前清空整槽，拒绝重入；它不是 authority、journal 或新 phase。
该 owner 的 ELF storage 从 5,849,088 增至 5,861,376 bytes（按其对齐增加 12,288 bytes）。
Resident 反向遍历保留 canonical indices，detach 直接写单页计划并借用提交后 fact；摘要在调用方
最终槽初始化，布局与回收收尾借用原数据。启动预检、snapshot 校验与后续提交分别退栈后再调用。
未对完整 machine-facet/Device 身份凭据做字段删减，也未混入 Device local-tail 修复。

代码 checkpoint 为 `3ec16f0` 至 `7930c73`。完整复验日志
`/tmp/scriptos-c3-runtime-formal2.log`：kernel release **835/835**、其余 host suites、真实六根
producer/profile、RV64 build、ELF/uaccess、extractor/walker 正反 fixtures 与架构债务不增加门
全部通过。生成 profile 仅更新 raw-store 的三个派生身份摘要；加载镜像字节与其余五根不变，
由现有 canonical generator 重建，并再次通过 exact byte comparison，未旁路生成工件门。
正式 kernel image 为 **7,110,656 bytes**。脚本在完成 host/cross/ELF/debt 后因未配置
`SCRIPTOS_C3_BOOT_SIGNING_KEY` 以 **exit 2** 停在 signed raw-image 门；这不是栈失败，
没有 signed raw 或 QEMU 证据，不勾选 2.2。

最终 ELF SHA-256：`4f5b9cde23259a82e5effca2fe99854c19196913d7dff726f18cc87aa51cea34`。
ELF、生成 profile、完整 graph、function ranges、disassembly、固定 walker/extractor 与重算脚本
保存在本机 `/tmp/scriptos-c3-runtime-review/iteration18/`；复算与正式门一致。

**2.1 Device local tail checkpoint（2026-09-07）**：`WaitCore::preflight_create_source`
只读选定 exact vacant slot/generation；同一 gate 中 HS 不接触 WaitCore，成功后
`commit_create_source` 与 Device arm 不可失败地完成。gateway 失败直接丢弃未生效的 token，
沿用原 operation/resolution owner；Live pending 重入只接受原始空、无注册的 exact source，
即使其余 source 容量耗尽也直接复用。不扩容，不新增 persistent phase，不释放 Live Device。
生产 fixture 验证容量不足时 HS 调用为零、既有 StartFailed/typed Device return；lease-success
重入保留 Device binding、StartPermit 和空 termination fact；另覆盖 ambiguous operation/resolution
重试、source 非零快照拒绝及 vacant/live source ABA。最终 kernel host **839/839**。
完整 `verify-formal-abi.sh` 的 host/cross/ELF/debt 门通过；32 个 runtime ROOT 深度与 1.3 相同，
最大仍为 **24,576 bytes**，bootstrap 为 **62,736 bytes**，预算均未改变。
ELF SHA-256：`e58376c0319172b0502c8e91d3940a32f6f97644ffbf4ea81c699a2e851a97f8`；
kernel image 仍为 **7,110,656 bytes**，exact-six checked profile 不变。冻结工件及独立调用图
复现位于 `/tmp/scriptos-device-tail-review/`；完整门日志为
`/tmp/scriptos-device-tail-formal.log`，补强后的最终 host 日志为
`/tmp/scriptos-device-tail-host-final.log`。完整脚本仍只因缺外部 boot signing key 以 exit 2
停在 signed raw-image 门；不勾选 2.2、不声称 QEMU 已运行。

**2.3 ordinary terminal host/ELF checkpoint（2026-09-07；尚未完整验收）**：复核确认
ProcessExitDeclare、BootRootReadyFailed 与 synchronous fatal 已复用同一 ordinary D90
预检/跨栈提交；此次没有重造 dispatcher。`FormalTerminalScratch` 消费完成后 volatile 擦除
全部 MaybeUninit proof/wake backing，再以 Release 发布 Empty，并分别断言嵌套 payload
无 Drop；host 测试覆盖非法重入、提前清理、两次复用与完整擦除。
正式 ELF 门新增 terminal entry 符号范围、scratch/state/idle-stack anchors 与 exact PC-relative
地址检查，验证 19 条指令顺序、三个拒绝分支及尾跳都指向实际自循环 fail-stop；切栈前无
内存写入，完整设置 idle `sp` 后才调用 Rust。真实反汇编的 8 类 mutation（提前 call、缺
sscratch/Armed 门、store、寄存器覆盖、错误状态/分支、PC-relative 漂移）均拒绝。
补入 `formal_terminal_continue_rust` 作为 enforced ROOT，保留全部原 ROOT：实际 idle 栈域
为 **15,840 bytes**（含 continuation 自身 32 bytes），source outer gate 为 **18,240 bytes**；
33 个 runtime ROOT 全部 ≤24,576 bytes，bootstrap 为 **62,736 bytes**，阈值未变。
完整 formal host/cross/ELF/debt 门与 kernel **840/840** 通过；kernel image 仍为
**7,110,656 bytes**，六根 profile 不变。ELF SHA-256：
`4a553420b7a3d3960631b13d650e3d4c198f7656762457e7de3871f15456e4c7`。
日志 `/tmp/scriptos-terminal-formal.log`；冻结 ELF、exact checker、负例及独立 graph 复现
位于 `/tmp/scriptos-terminal-review/`。脚本仍因缺外部 boot signing key 以 exit 2 停在
raw-image 门，**实际 D90/CSR 故障运行仍无 QEMU 证据**，2.3 保持未勾选。

**2.2 测试 generation 与真实启动 checkpoint（2026-09-07）**：用户明确授权“自己生成一个测试用的”。
已生成随机 Ed25519 PKCS#8 DER，私钥仅保留在忽略的 `target/c3-test-keys/`，权限 0600；
canonical machine 仅更新测试 public root/key id，policy epoch 从 1 升至 2。
`SCRIPTOS_C3_RAW_IMAGE_OUTPUT` 可保留正式 builder 已认证回读的 raw，仍由原 builder 执行
no-clobber publication。完整 formal host/cross/ELF/debt/signed raw 脚本 **exit 0**，kernel **840/840**。

首次 QEMU 在 resident arena Drop 的 ownership 断言失败；实际 ELF 显示 HS raw 启动 frame
98,432 bytes 嵌套 owner publish 55,872 bytes，已超过原 128KiB 启动栈并覆盖紧邻的 frame ledger。
现把 publish/install 合为直接发布到已有唯一 owner slot，删除跨函数返回的 composite owner 副本，
并分离 transport/authentication 临时对象；保持原栈容量、typed lease 与 aperture-first 清理。
修复后正式链重建并通过 stage-only，raw 启动 frame 为 22,800 bytes。此证据只证明本次真实路径；
**HS 全调用图/栈域的保守门尚未闭合**，单独记录，不以 SoS 的 33 ROOT 门代替。

最终工件与日志位于 `target/c3-test-generation-20260907/`，精确输入见 `hs-fixed-inputs.json`：
- signed raw：67,108,864 bytes，SHA-256 `16c58f86bbea90d29a47c43a13927c79a3323b8401ef91e99e0cb3d8f6084c56`；
- boot ELF：SHA-256 `535b63fe7cc8996bb7ca111ad0d13a7f358802c9206efe236f626066ea983cd7`；
- SoS ELF：SHA-256 `8b9a133fdc962a1fac191fcf4a1f75f6b5ba57b0b1b5ed1a54bb384849af5b62`；
- RustSBI：锁定 SHA-256 `e176b0bb6e38bf2d8a044737fb106d52bd9a8b3f84bf138e06eeed7426408d6b`。

QEMU 11.0.3 使用现有单 hart/256MiB/modern virtio 拓扑，raw 每次从 pristine image 复制。
继续运行后的 GDB snapshot：image base `0x46616000`，PC `0x46616256` 为 `formal_entry_fail`，
RA=0；入口 snapshot 的 `sstatus` 与 t1 均为 `0x0000000200000000`，尚未调用 Rust entry。
[RISC-V H 规范](https://docs.riscv.org/reference/isa/priv/hypervisor) 允许 `vsstatus.UXL` 为
只读 VSXL 副本；当前 D126/ABI v1.1 却要求完整 `vsstatus=0`，实机无法满足。
**用户已裁决（2026-09-07）**：将 RV64 bootstrap exact `vsstatus` 修正为 `2 << 32`（UXL=64，其余位零），
同步 producer、assembly/Rust 检查、host/ELF 故障门及契约；不掩码忽略未知位，不兼容旧零值。
修正与验证已完成，证据见下方。2.2/2.3 保持未勾选；尚无 PM/MM/six-root/CryptoReady 或 D90 正式故障证据。
2.4 的独立架构审计已完成，代码尚未修改。

**D126 RV64 对齐 checkpoint（2026-09-07）**：shared 唯一常量、HiveBase record 初始化、SoS
assembly 与 Rust validation 均要求 exact `2 << 32`，`hstatus.VSXL` 在首次进入与每次 VS return
显式设为 2，其余入口约束不变。D123/D126/ABI v1.1 同步，不兼容旧零值。
实际 ELF 门验证完整 53 条入口前缀以及 exact fail-stop；旧零比较、错误 UXL、漏读、掩码、
错误分支、提前 call 和破坏 fail-stop 共 7 个 mutation 均被拒绝。host 逐位翻转全部 64 位
并额外拒绝零状态；kernel **841/841**，完整 formal host/cross/ELF/debt/signed raw **exit 0**。
33 个 runtime ROOT 仍 ≤24,576 bytes，bootstrap 仍 **62,736 bytes**。已用 canonical builder
重生成 exact-six profile，仅 raw-store root 的 3 个派生 digest 更新，root 拓扑/容量未变。

实机 QEMU 在 `_enter_formal_boot_kernel` 前读取 record-owned trap frame，确认 producer 的
`vsstatus=0x200000000`；干净输入抵达 `formal_rust_entry`。外部 GDB 分别注入 SIE、SUM、SPP、
FS 位后，四次运行均抵达 `formal_entry_fail`，未进入 Rust；没有新增 production scenario/marker。
精确参数、脚本、UART/GDB snapshot 与工件身份保留在
`target/c3-test-generation-20260907/d126-qemu/`：
- raw SHA-256 `4b70177f2a3f40999ff387ca2c9ab0a18dd4187b8a2b730af96d3931f6815fe5`；
- boot ELF SHA-256 `65483f3358f7f7cef7482fda8249a8477104c1202833f62399ce3a6b6c7860a3`；
- SoS ELF SHA-256 `98fac0e0f4fa651ea42c7b2ed82b80a7f6aa2ebb83e35c3b86663142430fd84a`。
干净输入继续运行后遇到独立路由问题：`scause=10`（VS ecall），却进入 `formal_bootstrap_trap`。
入口修正通过；随后审计发现 runtime quiescent 状态检查仍有字面零消费者，应继续按同一 RV64
基准修正，不能仅以 `_start` 通过就声称全部 runtime CSR 消费者已对齐。

**HS trap vector 对齐 checkpoint（2026-09-07）**：实际 `_boot_kernel_trap_entry` 曾位于
`0x8020035e`（旧 D126 前 ELF 也为 `0x8020035a`），低两位为保留 MODE=2，导致 `stvec` WARL
保留旧 bootstrap vector。仅在专用 trap label 前增加 `.balign 4`，地址变为 `0x80200360`；
formal ELF 门验证唯一 text symbol 的四字节对齐及首条 exact `csrrw t0,sscratch,t0`，旧 ELF
被拒绝，新 ELF 通过。完整 formal host/cross/ELF/debt/signed raw 再次 **exit 0**。
QEMU 捕获首次 VS ecall：`PC=stvec=0x80200360`、`scause=10`，`sscratch=0x802625c0`
指向 record-owned frame。参数与证据见 `target/c3-test-generation-20260907/hs-vector-qemu/`；
boot ELF SHA-256 `49d1b41e411fd536d29a562c8d92d3ac5f68dd0e934649b5820d857dd13f77ba`。
raw/kernel 与 D126 checkpoint 相同。继续运行后停在 `formal_runtime_stop`，RA 对应
`boot_to_formal_first_vu` 的共享错误出口。进一步 GDB 证明 storage 初始化与紧随的
`SourcePresented` 解析均成功；不能只凭返回地址把错误归因于这两个相邻分支。

**D126 runtime 消费者补齐（2026-09-07）**：7 处完整 `read_sstatus()!=0` 检查均改为
同一 shared RV64 exact 值，覆盖 first VU、trap hardware、terminal AS 切换、active yield/wait
及 MM Ready publication。仅检查 SIE/SPP 的其他状态检查保持原语义。
完整 formal host/cross/ELF/debt/signed raw **exit 0**；kernel **841/841**，原 33 runtime ROOT
及 bootstrap 62,736 bytes 门通过。当前工件重复 QEMU 干净入口与四类错误状态注入，结果不变。
证据位于 `target/c3-test-generation-20260907/runtime-status/` 与 `runtime-status-qemu/`；
SoS ELF SHA-256 `36a3cb3f417ae2a25dc16011c4cbcf7371b5e64ceb1a2cb89e2018454cdaac03`，
raw SHA-256 `9f25aef8001361000c704376cb12f818dc85f5fdc979a4f4c26a9f3814ff2d47`。
后续仍在共享 bootstrap 错误出口停机，须追踪实际前驱分支；这些 CSR 正反例不证明完整运行或 D90。


**完整入口栈门复核（2026-09-07）**：此前所有 62,736 bytes 记录仅覆盖
`formal_bootstrap_root_active` 子链。冻结 runtime-status ELF 的 `_start` 仍持有 208 bytes，
`formal_rust_entry` 仍持有 7,136 bytes，均为普通调用，4KiB SourcePresented 快照跨调用存活。
将根改为 `_start` 并补入已由入口 ELF 检查固定的 assembly frame 后，实际 walker 报
**FAIL _start 70080**，超过 D126 64KiB 4,544 bytes。1.2 重新打开，保留原预算继续切片；
此前脚本 exit 0 不能作为完整入口栈的证明。

**resident reservation 定位（2026-09-07）**：同一冻结工件的硬件断点证明
storage 初始化、SourcePresented 解析成功，`reserve_boot_root_layouts` 返回
`KernelStatus::ResourceExhausted`（14），尚未进入 mapping/backing/handle 物化阶段。
上层 resident commit 传播同一错误，inventory rollback 返回成功后走共享停机出口。
证据见 `target/c3-test-generation-20260907/resident-stage-trace/`；继续定位具体 reservation，
不能从通用错误推断 resident arena 或 VM pool 容量不足。


**LaunchAuthority 容量根因（2026-09-07）**：进一步硬件断点确认前四根 reservation 成功，
第 5 根 raw-store 已获得 Building AddressSpace，随后 `reserve_root_lifecycle_capacity`
返回 `AuthorityRejected(ResourceExhausted)`。每根同时占一个 LaunchAuthority，生产类型却固定
为 4 个槽，与当前 exact-six 不符。修复仅将该容量关联到现有 `C3_SYSTEM_ROOT_COUNT`；
测试使用真实 production lifecycle 类型覆盖六根同时预留、第七根拒绝以及 abort 后槽位代际复用。
resident 预算独立复核为 476 个语义页 + 30 个 MM import 页 = 506/1024；import stream 使用
35 个 memory object/mapping records（不能误用 bundle 的 26 个对象），14972 words、119776 bytes，
向上页对齐为 `0x1e000`，与 GDB 返回一致。VM/resident 容量未修改。新增测试与全部 kernel host **842/842** 通过；当前完整入口栈门仍在修复，尚未生成本轮 signed raw。


**bootstrap 回滚栈切片（2026-09-07）**：保持四处 import close 的先后和错误门，
将 draft detach、draft finalization、ledger-owned rollback、sealed-layout rollback 的现有局部
计划数组放入各自不可内联的私有函数；不新增状态或跨调用计划。kernel host **842/842** 通过，
33 个 runtime ROOT 仍通过。完整 `_start` 深度由 70,080 降至 **66,048 bytes**，现在最深路径
转为 BindGeneration 编码，仍超 64KiB 512 bytes；1.2 保持未完成，未运行签名或 QEMU。
本轮 ELF 和 formal 失败报告保存在 `target/c3-test-generation-20260907/rollback-stack-slice/`。


**完整 bootstrap 栈闭合（2026-09-07）**：BindGeneration 的 resident-key 预检移入独立
不可内联函数，blueprint 副本在 SBH1 编码前释放；检查顺序、失败状态、exchange 次数和 owner
均不变。完整 formal host/cross/ELF/debt/signed raw **exit 0**，kernel **842/842**，33 个
runtime ROOT 全部 ≤24,576 bytes，完整 **`_start` 59,664/65,536 bytes**。1.2 再次完成；
这次证明覆盖 assembly snapshot、Rust 入口父帧和所有 bootstrap 分支，预算没有放宽。
证据见 `target/c3-test-generation-20260907/full-entry/`：
- SoS ELF SHA-256 `dec550d6294005af1a3fce3c251740f6c3acc44301e7550f5bd745eb58bc9713`；
- signed raw SHA-256 `483d102baca742d7ebe7f8f579100f4fe17a4823645c0fafa44ce2f463625f5e`；
- boot ELF 与 HS vector checkpoint 相同。
这不替代真实六根运行、D90 和 HS 栈域的独立证明。


**新 signed raw 运行停点（2026-09-07）**：新镜像越过原四槽 reservation 阻塞，
1013 次 HS resident request 解析成功，随后完成 CommitMaterialized/Frozen 并到达 PM StartCommit。
实际 `start_pm` 返回 `BootMaterializerError::AuthorityRejected(DeadlineExceeded)`：kernel
`+0x4390a` 处 Result tag=2，payload=`0x000000080000000a`，其中 KernelStatus 8 为 DeadlineExceeded。
当前机器 launch timeout 为 1,000,000 ticks，配置时钟为 10,000,000 ticks/秒（100ms）；
下一切片须核对从 launch draft seal 到 StartCommit 的实际耗时和既有 timeout 意图，不能简单重置已签授权 deadline。
PM 失败后进入已存在的 unpublished rollback；HS `ResidentExchange` 随即返回
`BootPrivateHandoffOwnerError::InvalidRequest`（tag1/error3），a0..a5 全零，a6=1、a7=SBH1。
冻结后的 `session.bound_receipt()` 返回 None，拒绝发生在 resident parser 前；此外
source authority 的 Materialized 状态不再提供 source bytes，aperture 也已 SourceClosed。
这是独立的 Frozen 后 resident cleanup 闭包缺口；必须按既定 D115/D130 保留源释放边界，
审计 source-independent scrub 的 exact binding/operation，不可只放宽 session phase。
同一接口也被后续 MM Ready import-window scrub 使用，但本次尚未运行到 MM，不能将其算作实测。
证据目录为 `pm-start-return/`、`resident-hs-rejection/`、`resident-hs-invalid-page/`（位于同一
`target/c3-test-generation-20260907/` 下）。2.2/2.3/2.5 均保持未完成，没有 PM-first 或 CryptoReady 成功结论。


**Frozen resident cleanup 实测（2026-09-07）**：HS resident exchange 在 `Bound` 继续使用 live source；
在 `Frozen` 从已有冻结回执取原 binding，仅允许不依赖 source 的 `Scrub/AbortAcquire`。
其余三个操作在旧响应查找之前 fail closed；清零验证 SourceClosed 页表，未恢复 source leaves。
原 generation/target/page identity/DMA pin 和 operation tombstone 检查保持在同一 release 路径。
resident ledger 原模块经临时 host harness 执行 **6/6**：使用源码中提取的 device 数据类型/trait，
覆盖 Frozen 操作拒绝、source epoch/generation/target 漂移、清零与 exact retry、DMA pin 拒绝。
同时修正原 DMA test 的 ZeroPrivate mapping fixture（应指向 plan 的 mapping 2）。
此 harness 不执行 HS 硬件 owner，不等于 HiveBase 全库 host test；脚本/日志在 `frozen-cleanup-host/`。
完整 formal host/cross/ELF/debt/signed raw **exit 0**，SoS 仍为 59,664/65,536 bytes，33 个 runtime ROOT 全部通过。
HiveBase formal cross check 与 boot release build 通过。保持上一 checkpoint 的 SoS ELF 和 signed raw
不变，新 boot SHA-256 为 `51970d90c5743975bd55a35f73c61273ad798c28f477265ddd1b495577da611c`。
真实 QEMU 仍因原 100ms 窗口得到 PM `AuthorityRejected(DeadlineExceeded)`，随后在 kernel `+0x43a8e`
取得 `Ok(BootPublishedRollbackOutcome::Retired(_))`（Result tag=1），ledger phase 仍为 `Unhealthy`（11）。
不再触发此前 HS resident trap rejection，也没有发送 pre-Frozen source rollback。
证据见 `target/c3-test-generation-20260907/frozen-cleanup/` 与 `frozen-cleanup-qemu/`；
此证据只关闭 PM-start-failure 的 post-Frozen resident 清理停点，未覆盖 MM Ready、PM lost 或 CryptoReady。
独立计时在 seal 的 `rdtime a3` 后（kernel `+0x4514`）取得 222,024,780 ticks，
PM `start_pm` 入参（`+0x120d2`）取得 224,689,680 ticks/epoch 1，差值为 **2,664,900 ticks = 266.49ms**。
证据见 `launch-window-timing/`。这是带 GDB 断点的单次观测，不能当无调试器最坏耗时；
下一参数切片仍保持一次 seal snapshot 和签名 deadline 语义，并验证最后一个 root 的实际 admission。


**C3 launch 窗口修正（2026-09-07）**：机器策略 epoch 从 2 增至 3，六根共用的
`launch_timeout_ticks` 从 1,000,000 改为 100,000,000（10MHz 下 10 秒）。这是从同一次 seal snapshot
到所有 root admission 的有限启动窗口，独立于 MM 单次调用预算；没有刷新 deadline 或改 launch authority。
canonical profile 由现有六根 ELF producer 重新生成，diff 只有六个 timeout 字段。
完整 formal host/cross/ELF/debt/signed raw **exit 0**，kernel **842/842**，`_start` 仍为 **59,664 bytes**。
证据 `target/c3-test-generation-20260907/launch-window/`：
- SoS ELF SHA-256 `7b72da1e64f31b53c9f2afc4b7cf33e8bf3a2e2216620d3995a99f9e3d9e918d`；
- boot ELF SHA-256 `1e2aa847d09a81c0de49e1b973b8616391f85bd7ba918211712098a245eef9f5`；
- signed raw SHA-256 `62340b19d700ca21687f825d497d2651eac1005d0a801e8d6f2076bb55464838`。
真实 QEMU 的 PM `start_pm` 已成功返回；first-VU wrapper 入口的 ledger 为 `Active`（10）、
`started_mask=1/ready_mask=0`。随后 `ProductionRuntimeAuthority::enter_formal_first_vu` 返回
`StalePermit`（17），尚未调用 lifecycle 的 first-VU 函数，停在 kernel `+0x43e9a`。
证据目录 `launch-window-pm-result/`、`launch-window-vu-gate/`、`launch-window-vu-admission/`。
后续条件断点将拒绝收敛到 `+0x4319c`：live `initial_handle_table_snapshot` 与 materialization receipt
的 32 字节 table snapshot 比较不等（memcmp 返回 `0x6d`）；此前 root identity/context/lifecycle 检查通过。
`HandleTable::snapshot_id()` 将 BootStaged 与 Occupied 分开哈希，下一切片须对齐 StartCommit publication
前后 snapshot 的既定语义，不能删除身份检查或直接重签任意 live table。证据见 `launch-window-stale-permit/`。
本次证明已越过 PM launch 过期停点；10 秒窗口对最后一根 admission 的充分性仍待后续六根运行验证。
2.2 保持未完成，不能把 PM StartCommit 成功写成 PM VU、MM Ready 或 CryptoReady 成功。



**PM publication snapshot 校验修正（2026-09-07）**：保留 receipt 中 materialization 时的
BootStaged snapshot，也保留 raw table hash 的状态/mobility 区分。首次 PM VU 和 Clock→Ready
窗口改为验证精确 publication 变换：Occupied 中仅接受 Owned，StartPermit 必须 CoordinatorPinned，
其余 capability 必须 Movable；只在哈希流中还原 BootStaged 和 receipt 的原 StartPermit operation。
完整槽位、generation、object、grant 与空槽状态仍参与比较，不写回 table、不新增 receipt。
kernel host **843/843**，新增对抗测试覆盖 11 类 table 漂移，真实 PM materialization receipt
测试确认发布前后 raw hash 不同但精确变换校验成功。完整 formal host/cross/ELF/debt/signed raw
**exit 0**，完整 `_start` **59,520/65,536 bytes**，33 个 runtime ROOT 全部 ≤24,576 bytes。
证据 `target/c3-test-generation-20260907/boot-publication/`：
- SoS ELF SHA-256 `596a33a538a223968520f0acf818685f7e00e730343c9af83b879d425a922c40`；
- boot ELF 和 profile 与 launch-window checkpoint 相同；
- signed raw SHA-256 `857bf5c5104d18611bac19370ab1696ee5a867591fe50fa337f2db683c584008`。
真实 QEMU 已越过原 snapshot 拒绝并进入 lifecycle 的首次地址空间切换；在 kernel `+0x34698`
的 SBI RFENCE（EID `0x52464e43`、FID 2）ecall 被 HS boot trap 拒绝，`scause=10`。
该调用位于 VM ASID switch 的 hardware closure 之前，尚未命中 first VU restore。
证据见 `boot-publication-first-vu/` 的 GDB/UART 日志；下一切片独立核对 RFENCE admission，
2.2/2.3/2.5 保持未完成，不把此处推进写成 PM VU 或六根运行通过。


**Formal RFENCE 接线与 HS 栈阻塞（2026-09-07）**：正式 VS ecall 入口新增标准 RFENCE
FID 0/1/2；先验证 stopped-frame provenance 与 continuation，再经唯一 entered owner 的 receipt
取得 decision vHart/host hart/hgatp。只接受该单一 virtual route，all-available（含零 mask）也不扩权；
复用原 RFENCE gate/slot/range/ASID/ACK，SBI 仅返回 error/零 value。未改 legacy route。
源码提取的纯 host harness **5/5**（route、reply 与原 timer），完整 formal host/cross/ELF/debt/signed raw
**exit 0**，kernel **843/843**，SoS `_start` **59,520 bytes** 与 33 runtime ROOT 保持通过。
新 boot SHA-256 `e33237ce642b9fdcc7d1347de3694c136f2fd2bd4c208f4aa51dfced7f6bdadf`；
SoS/profile/signed raw 身份与 boot-publication checkpoint 相同，证据在 `rfence/` 与 `rfence-host/`。
两次 fresh-raw QEMU 都更早停在 protected-store，尚未到达 RFENCE；不能标记 RFENCE 运行通过。
GDB 在 acquire 返回处取 `RawBootError::Store(SourceReclaimFailed)`（bytes `21 11`），
在 `reserve_selected_source` 的 prepare 返回处取 `BootReservationError::Exhausted`（4）。
此时 SP=`0x802bfcc0`，已落入 `frames::POOL+11248`；HS `_stack_top=0x802e41f0`，
128KiB 栈底=`0x802c41f0`，越界 **17,712 bytes**。仅该调用点的已知父帧累计即
`432 + 90,432 + 22,800 + 34,992 + 128 = 148,784 bytes`，尚未包括 prepare 内部更深调用。
平台初始化的 90,432-byte frame 留存到 raw source 认证，静态 frame pool 被栈写覆盖；
需要单独缩短初始化 scratch 生命周期，并补 HS 完整调用深度证明。此问题再次说明 SoS 栈门
不能代签 HS，旧运行 checkpoint 也不能替代这一缺失安全门。2.2/2.3/2.5 均保持未完成。
证据在 `rfence-first-vu/`、`rfence-invalid-route/`（两者未到测试目标）、`rfence-store-error/`、
`rfence-source-reservation-error/`；后两者保存实际错误观察，不是故障注入。


**HS 初始化帧收束与首个 VU 取指（2026-09-07）**：平台初始化移入不可内联的
`initialize_formal_platform`，其 inventory/frame-ledger scratch 在进入 raw boot 前释放；原顺序和
同一 D121 authority 不变。调用者 frame 从 90,432 降至 **16 bytes**，初始化 helper 为 90,400 bytes。
真实 source reservation 返回点 SP=`0x802d4df0`，栈顶=`0x802e31f0`，当前使用 **58,368/131,072 bytes**；
source reservation 成功，原 frame pool 覆盖点消失。完整正式门 **exit 0**，kernel 843 项、SoS 59,520-byte
bootstrap 与 33 runtime ROOT 均保持通过。新 boot SHA-256 为
`c72178a8d47fc508fcd2d09683296dc7a169b32d8bee0b2d4039fa9fde122f45`，kernel/profile/raw 未变。
证据在 `hs-init-stack/` 与 `hs-init-stack-source-reservation/`。
诊断构建使用 stable rustc 的 `RUSTC_BOOTSTRAP=1 -Z emit-stack-sizes`；已对比全部 allocated sections
的地址、大小和内容与正式 boot ELF 相同，仅增加 metadata。复用现有 walker 时 HS `_start` 仍缺
precompiled `memcpy` stack size，trap root 缺 `panic_bounds_check` size，并存在未分类 indirect/jump-table
边；因此 **完整 HS 调用深度仍未证明**，不能以该单点 58,368 bytes 代替。输入/拒绝报告见 `hs-stack-proof/`。
正常 QEMU 到达 SoS `formal_restore_leaf`（kernel `+0x424`），证明 RFENCE 成功并完成首次 ASID switch。
独立故障运行将首个 RFENCE 的 mask 从 vHart 1（2）改为 vHart 0（1），返回 `a0=-3/a1=0`，未把物理
hart 0 误作 guest route；见 `hs-init-stack-invalid-route/`。正常运行随后在 PM entry VA `0x8b17a000`
取指失败：HS `scause=20`，`htval=0x31080000` 指向 GPA **`0xc4200000`**，即 resident arena 首页。
实际 G-stage leaf=`0x23a800d7`（flags `0xd7`，RW+NX），root=`0x8e800000`、mid=`0x8e80e000`；
与正文规定的固定 RW+NX resident megapage 一致。证据在 `hs-init-stack-first-vu/` 与 `hs-init-stack-resident-pte/`。
这暴露 SYSTEM executable resident 与固定 NX pool 的架构冲突；选项及建议记在 design 的 Open Questions，
等待用户裁决，不自行给 pool 增加 X 或新增 HS 页级权限权威。尚无成功执行的 PM VU 指令、MM Ready、
六根或 CryptoReady 证据，2.2/2.3/2.5 保持未完成。


**HS 决策 hart 完整栈门（2026-09-07）**：正式 boot 改用现有 pinned nightly 重建
`core/compiler_builtins` 并发出 stack metadata；关闭 jump tables 和 machine outliner，保留 panic
诊断。后者不能当普通 leaf 放行：实验中 outlined thunk 以 `t0` 返回并保留 outgoing 栈区。
六段汇编补 ELF FUNC extent，门从实际 PC-relative operand 解析地址并精确比对固定指令契约，
通过后才赋零 frame；保存/恢复 SP、sscratch、SIE 顺序及 handler call 均受检查。
调用图保留 `_enter_formal_boot_kernel → _boot_kernel_trap_entry` 的同一 HS 父栈，并将完整
bootstrap trap 诊断深度保守叠加到最深路径。canonical `_start` 为 **122,896/131,072 bytes**，
包含 `FrameLedger::build → panic_bounds_check → panic_fmt → rust_begin_unwind → putdec_emergency`；
bootstrap trap 实际为 **0 bytes**。UNKNOWN、missing-size 仍拒绝，没有边界截断或阈值放宽。
此门只证明当前 formal C3 的决策 hart，不能代签后续 SMP 的独立 16KiB secondary 栈。
完整正式 host/cross/ELF/debt/signed raw 门通过；六项新增变异/父帧组合测试通过，SoS 的
59,520-byte bootstrap 与 33 runtime ROOT 保持通过。证据 `hs-stack-gate/`、`hs-stack-gate-proof/`；
boot SHA-256=`255ff550e5ff3ea8657a4f78875fed8e025005c742f961127d941a09191b7127`，
kernel/profile/raw 同上一 checkpoint。**1.4 已闭合**，其余 C3 运行与故障出口仍独立验收。


**resident 执行权限裁决与实机验证（2026-09-07）**：用户已批准普通 resident pool 的
G-stage RWX、4KiB VS-stage 强制用户 W^X/NX。仅 resident 两个 megapage 的发布和 live/closed
精确校验改为 RWX；source/control、kernel image/private/stack 权限及原 owner/gateway/fence
保持原契约，正文已同步，没有新增 HS 页级权限状态。
改动后完整正式门通过，kernel 843 项、HS 122,896/131,072 和 SoS 全部栈门保持通过；真实
source-extracted aperture 发布/关闭/损坏校验测试 1/1 通过。boot SHA-256=
`d9e96e37ebb8f1ac134cbe1cf2fc4e8b5d6fbe04f77145916015a2b58fc08213`，kernel/profile/raw 未变；
身份、日志见 `resident-execute/`。
正常 QEMU 从 PM entry `0x8b17a000` 执行到第一条 VU ecall：VS `scause=8`、
`sepc=0x8b17b0a0`，见 `resident-execute-first-vu/`。
独立 fresh-raw 负向运行仅修改首次 restore frame 的 PC/SP：让 PC 指向已映射 RW+NX 栈页
`0xad8b2f70`，得到 VS instruction page fault **12**；令原 RX code 中既有 `sd ra,104(sp)`
写入 entry `0x8b17a000`，得到 VS store page fault **15**。两者均命中原 VS trap entry，未修改
任何 image 指令或 PTE；见 `resident-execute-nx/`、`resident-execute-rx/`。
因此 PM 取指阻塞和本次权限正反验证已闭合；MM Ready、六根/CryptoReady 与 D90/恢复仍待继续，
2.2/2.3/2.5 均未勾选。


**Published StartPermit 的运行期撤销校验（2026-09-07）**：PM Ready 后首个 MM permit WaitOne
返回 `OperationDenied`。真实 ELF 断点排除了身份、PM ready mask、handoff Prepared、WaitSource
等前置，`prepare_wait_control` 实际返回 Err(7)。根因是 runtime adapter 误用了只接受
`BootPermitObservation::Reserved` 的 staging revocation query；PM StartCommit 已将该 observation
发布为 `Published`。新增严格的只读 published query，验证 BootServiceSet issuer、同代 Live owner、
Published/coordinator 身份和 table pin，再读取同一 authority 的当前撤销戳；四个 runtime
wait prepare/commit recheck 调用点同步使用它，原 staging 校验保持 Reserved-only。
回归覆盖 Reserved 拒绝、Published 成功、错误 owner、解绑拒绝、重新 pin、撤销戳更新和旧 grant
拒绝。完整正式门通过，kernel **844/844**、HS **122,896/131,072**、SoS **59,520/65,536** 与
33 runtime ROOT 保持通过。证据 `published-permit/`；boot/profile 同上一 checkpoint，kernel SHA-256=
`f1b82c023c1ab0b514aaa5563258b804adf79eb53d4bdd2bf682fdf990aeb8d2`，raw=
`0216bd9ac5ffee6758d9cf0d605ca4fd34e01d94c574b279abfe0d218c9e8740`。
QEMU 现已完成 PM Ready、MM permit WaitOne、MM StartCommit 与 permit Close，随后切换到 MM VU；
见 `published-permit-runtime/`。MM 在 Ready 前 RuntimeContract 的一 tick endpoint Wait 后收到
`StalePermit`，报告 `BootRootReadyFailed(stage=5,status=17)` 并进入 fail-stop；尚未 MM Ready。
该独立检查继续定位，2.2/2.3/2.5 保持未完成。旧拒绝证据在 `resident-execute-runtime/`、
`resident-mm-permit-reject/`、`resident-mm-wait-result/`；其中公共拒绝块未命中的诊断由 GDB 中断
后观察原 runtime stop，不能把日志标题误作该断点命中。


**MM Ready 前 Endpoint 身份（2026-09-07）**：本地 handle slot 4 被误当成 Endpoint arena
object slot；真实断点中 capability.object.slot=0，原检查因此返回 StalePermit。现在从仍存活的
materializer journal 取得 MM initial handle 4 对应对象，继续精确比对 capability，保留 wait source、
撤销戳和 commit recheck。完整正式门与 844 项 kernel 测试通过，证据 `mm-endpoint/`；kernel
SHA-256=`f47e675df19fbfebfb9b46fdd883e483040c5175230daebdfff23fb0331b0dcf`，raw=
`eb77395e24c5344990820bd8402cdb8ebfdec61782042873487bf3169c19376a`。真实 QEMU 中 MM
RuntimeContract 已通过并发出 Ready 请求；随后 `scrub_backing` 写控制页 `0xc4000000` 触发
VS store fault 15，尚未提交 MM Ready，见 `mm-endpoint-runtime/`。根因是三页控制窗口只在 bootstrap
root 映射，而此时使用 MM root；用户已批准 design 中共享 supervisor alias 方案，实施证据见下。Ready 后的 namespace
假设也已独立修正：从当前 MM table 解析对象，并以既有 Published route 校验 provider、接口/版本、
operation set 和 sealed package/workspace 身份；共用 wait commit 在 mutation 前重查该路由，保留
原 table snapshot/capability/WaitSource/revocation 校验，不使用退休 journal 或新增状态。新增 host
回归覆盖 local slot 4 对象 slot 0 和六类身份漂移；完整正式门 **845/845**、HS **122,896**、SoS
**59,520** 与 33 runtime ROOT 通过。新证据 `active-mm-endpoint/` 的 kernel SHA-256=
`22be8658a11f2b4717c180640bbd62142c6ceafc4e1a2b7563891f286aa6bb7a`，raw=
`75f9a120efb61e57012a2b9ea83bea222a00051313b0c9c0ac134709f4c5c1ce`；
`active-mm-endpoint-runtime/` 复验 pre-Ready 新 commit 检查通过，仍在同一控制页 store fault 停止。
host fixture 只证明 table/route 身份校验，不能代签尚不可达的完整 active-MM dispatcher；2.2 继续未完成。


**控制页共享 supervisor 映射（2026-09-07，用户已批准）**：mailbox/scratch/DMA 三页以
`0x7FE00000/+4096/+8192` GVA 映射原 `0xC4000000/+4096/+8192` GPA，固定 U=0、RW+NX，
纳入既有 D126 slot 1 seal 与每个 root 的继承/重验。首次 bootstrap root 直接建立 alias；Bare
入口仍按原 GPA 读 handoff，分页后不保留 control GPA identity leaf。三条 transport 使用新 GVA；
source、其余 control backing 与 resident arena 不进入普通 root；无新增 owner、共享分支或切换状态。
bootstrap 测试验证 exact PPN/权限、前后空洞和 placement window 冲突；VM 测试验证两个 root
继承、普通 mapping API 拒绝及 D130/final release 不改 backing。完整正式门 **846/846**、HS
**122,896/131,072**、SoS **59,744/65,536** 和 33 runtime ROOT 全部通过，debt 未增加。
checked exact-six profile 已由原 producer 重生，变化仅为本次 raw-store 构建身份相关摘要。
证据 `control-alias/`：boot SHA-256=`6bfbeb5ba556fa3dc12720f9bb04e28bf52235ad9ab3e92f41c1ac0d81fd4fab`，
kernel=`ef2daded912774af74084f090603215d2fad73171b1e6b70e332f0c8c31de797`，
profile=`d96dc7b7e4e9193035cf27f8f460ea19041759153fe081b72102006e8569500a`，
raw=`5c952066502f5af8896e487f5f9c25a6f35777869270569ea9233be1283bb7a3`。
真实 `control-alias-runtime/` 已命中 MM Ready commit 并切回 PM，原 scrub store fault 消失。
`control-alias-fetch/load/store/` 分别对 mailbox 取指、scratch 读、DMA 页写产生 VS fault 12/13/15；
只调整初始 guest frame PC/SP 来执行已有指令，不改指令或页表。随后 PM 启动下一个根返回错误，
尚无六根/CryptoReady、完整 active-MM/DMA runtime 与 C3 故障恢复证据，2.2/2.3/2.5 保持未完成。


**启动期 PLIC closure（2026-09-07）**：block lease activation 的 pending 拒绝保留；D124 quiesce
在 exact owner 预检后、queue backing 释放前，以冻结 PLIC binding 清理启动期锁存的 source。
全局 `sstatus.SIE=0` 和整个 S-context enable bank 为零时，只启用/claim/complete 该 source；
complete 保持 source enabled，随后恢复原 priority/disabled 并检查 pending/ISR，异常 quarantine。
不改 per-cause `sie`、threshold 或其他 source。源码提取 PLIC 行为模型 5/5，完整 formal 门通过，
kernel 846、HS 122,896/131,072、SoS 59,744/65,536 和 33 runtime ROOT、debt 均保持原门。
证据 `boot-plic-v2/`、`boot-plic-v2-runtime/`、`device-close-host/`；boot SHA-256=
`b0d0d34e36fc2b508463384f4bc92f12cd0b4d3a3e61e9069c8af9daac482e19`，kernel/profile 与控制页 checkpoint 相同。
真实 QEMU 已越过 block、RNG StartCommit；随后 MM runtime 首个 Clock::Now 返回 WrongState(22) 并进入
entry-contract failure（VS illegal instruction），尚未证明这两根 Ready。2.2/2.3/2.5 继续未完成。
独立 runtime fn23 切片已纠正 PLIC completion 顺序：全部原 preflight 通过后，在 HS ingress 关闭的
同一 gate 内先 RMW 恢复 exact source enable，fence 后 complete，再记录原 last_completed 并恢复 SEIE。
没有第二条 claim/owner，重复 tuple 仍从原 tombstone 返回。扩展 PLIC 模型 6/6、完整 formal 门通过；
这里只证明 backend 顺序和既有软件门，重复真实 IRQ/ACK 的 QEMU 证据仍待 driver 运行路径推进。


**MM Ready 后 Clock 路由（2026-09-07）**：`dispatch_formal_mm_clock_now` 按既有 handoff phase
选择 Armed 或 active-MM service validator，保留原 table/epoch/facet 路由。原 pre-Ready gate 不放宽，
Committed 路径允许后续根已启动，并仍核对 exact MM 身份、receipt、sealed caller 与 Active MemoryControl。
完整 formal 门通过，kernel 846、HS/SoS 栈预算和 debt 保持；`active-mm-clock/` kernel SHA-256=
`b3b09ac95af51f3fa05f2d03abf4397de6f34d2a526b5863dc8aa74a3b3f7afb`。
`active-mm-clock-runtime/` 已证明 MM runtime Clock 成功，随后接收并完成两次 MemoryControl/回复。
下一阻塞是队列消费后的 Endpoint Wait 回复被 MM 解码拒绝；六根 Ready/CryptoReady 尚未成立。


**Wait sequence-only 成功解码（2026-09-07）**：MM 第三次 Endpoint Wait 实际返回
`Success/key=0/sequence=4/readiness=0`，符合 WaitCore 既定契约。IPC/Device decoder现允许该零level，
仍拒绝未知bit、非零user key或spec index；消费者更新sequence并通过既有typed操作/重试检查状态。
新增decoder正反例与runtime-native 10/10通过；完整formal门保持kernel 846、原栈预算与debt门。
exact-six profile由原producer重生，仅变更受影响镜像的身份摘要。证据 `wait-level/`、`wait-level-runtime/`：
kernel SHA-256=`fa4da1ec830b8b965e24eaa2e6bdbb140277fe03128107f4808ec2ff1f4e2450`，
profile=`c00754405c14ba8ff0690127545e2848b4640140161fb97fb527f2376cc69959`。
真实 QEMU MM 已继续服务，block 已提交 RootReady；随后普通 provider Endpoint Wait 尚未接入formal
selector而触发driver退出。下一切片补既定provider Wait接线；Receive/Reply同样需按实际可达路径独立核对。
尚未证明六根Ready/CryptoReady、真实重复IRQ/ACK或D90/恢复，2.2/2.3/2.5继续未完成。


**普通 provider Endpoint Wait（2026-09-07）**：复用 active MM 的 WaitCore、调度与 AS 切换，
按当前 root receipt 选择 MM/block/RNG/raw-store/entropy 的 canonical provider handle 和 Published route；
提交前重验 caller、table、capability、source/revocation，要求自身已 Ready。active deadline 在 preflight
拒绝旧 epoch；WaitCore prepare 的 grant/容量等错误均在 mutation 前返回调用者，登记后的异常仍 fail-closed。
四类 ordinary provider 的真实 Endpoint/local-table 正反例通过，kernel 847 项通过；完整 formal 门通过，
33 个 runtime ROOT 保持原预算，Endpoint Wait 为 19,136/24,576 bytes，HS/SoS bootstrap 不变。
证据 `provider-wait/`、`provider-wait-runtime/`：kernel SHA-256=
`fb54c43ae4222c303546c22015e96be3fade0f233152b84715847576fd4acd99`，profile 与 wait-level 相同。
QEMU 已提交 block、RNG RootReady，并分别经 provider Endpoint Wait 切出；PM 恢复后的 Clock 调用
在 dispatcher 身份分类中 fail-stop，下一切片定位 post-MM PM validator。尚未到 raw-store/entropy 的
服务 IPC，六根 Ready/CryptoReady、重复 IRQ/ACK、D90/恢复证据仍未齐，2.2/2.3/2.5 保持未完成。


**Committed MM 运行期句柄（2026-09-07）**：`pm-mm-table-trace/` 直接读到 MM 的七个已安装附件，
末两项为运行期 Buffer；旧 committed helper 的恰好五项检查返回 OperationDenied(7)，导致 PM
恢复后的身份分类失败。该 helper 现允许运行期附加句柄，保留五个 canonical selector 的精确
rights、唯一性、无 staging、Committed handoff/Active control 与 ledger digest/receipt 检查；
首次 Ready 的初始表预检不变。新增七句柄正例和缺失/权限/重复对象拒绝例，kernel 848 项通过；
正式门保持原 kernel/HS/SoS 栈预算，QEMU 已越过 PM 恢复及
raw-store/entropy StartCommit。证据 `pm-mm-table/`、`pm-mm-table-runtime/`，kernel SHA-256=
`f2e30eba4012506007e37021c9eddf618e2228cb1fefe390a3e72c33f3d9eab0`，profile 与 wait-level 相同。
当前阻塞为 raw-store 首条 Clock 构造前的用户栈 store fault：原 ELF `raw_store_main` 单帧
158,256 bytes，超过部署的 65,536-byte 用户栈；这不属于已证明的 SoS/HS 栈域，下一切片收束
该入口的实际调用链，不能扩大栈预算或用 host 结果代签运行。六根 Ready/CryptoReady 尚未成立。


**Raw Store verifier 原地复用（2026-09-07）**：两个既有静态 tree verifier 各 43,320 bytes；
原先用 `new()` 覆盖它们会在调用者栈构造完整临时值。新增既有 verifier 的原地 reset，替换
13 处覆盖，保持 pending journal、计数、range/receipt 状态与构造器语义一致。部分遍历 reset 后
重新完成另一根的行为测试通过；正式 host/cross/ELF/debt/signed raw 门通过，kernel 848。
原 producer 重生成 exact-six profile，仅 raw-store 四项镜像身份改变。证据 `raw-reset/`、
`raw-reset-runtime/`：raw-store ELF SHA-256=`b19ee3c5e2fc9ef2f6ca4f6a06955e8e30089d328319ed57adb818262291beb3`，
profile=`3fe7df85be7cc19000b418cc0975858d8dcbd0d8c521b5a6adb3e1ba62371dbd`。
入口单帧降到 47,328 bytes；QEMU 已通过首个 Clock、boot context 和两次 bulk window 获取，
随后 block DescribeNamespace 被现有 MM 专用 Endpoint selector 拒绝，发出 ReadyFailed(7)。
这只关闭已实测的首次入口越界，不是 raw-store 全栈证明：对应相同 PT_LOAD 的诊断 metadata
仍证明 main + plan_boot_session ≥75,360、main + promote_after_durable ≥65,904 bytes。
下一独立栈切片缩短 mount/plan/promotion 的父帧生命周期；之后按既有 typed 契约闭合无附件
DescribeNamespace Start/Wait/Receive/Reply/TakeResult/Close。bulk I/O 不混入该 RPC 切片。


**Raw Store 启动帧生命周期（2026-09-07）**：将既有 mount 验证与 boot-session durable commit
分别提取为顺序调用的 `verify_mount` / `commit_boot_session`，保持 admitted owner 按值传递、
静态 ledger 的唯一借用、durability 和 Ready 顺序。目标 main/verify/commit 帧分别为
7,392/34,448/24,080 bytes；已知 main+commit+plan 为 59,504、main+commit+promotion 为
50,048 bytes，关闭原先确定的父帧叠加超限。诊断 metadata 与 canonical ELF 的全部 PT_LOAD
布局和字节相同；完整调用图仍有局部 jump-table 与输入相关 BLAKE3 递归界限未证明，不能据此
宣称 raw-store 全链栈安全。完整 formal 门保持 kernel 848、原 HS/SoS/runtime 栈预算与 debt 门。
证据 `raw-phase/`、`raw-phase-runtime/`：raw ELF SHA-256=
`88dc215c2d706162efb359634ac8d9d94f9d2923cde5edb33b5eb52a69ed96dc`，profile=
`0d01919170361256fe2f4d3440247c5dd94e0ff8735e91f3eeca14b6cc815d34`。
原 producer 只更新 raw 四项镜像身份；signed-image QEMU 复验已通过两次 bulk 获取，仍在
DescribeNamespace Start 被 MM selector 拒绝（ReadyFailed 7）。下一切片闭合该无附件 RPC；
完整 mount/boot-session 运行与 raw 原生调用图证明仍待推进，2.2/2.3/2.5 保持未完成。


**Raw Store → block 无附件 namespace RPC（2026-09-07）**：普通 Start 按可信 caller receipt 与
canonical client handle 选择 MM/block，再校验各自 operation/shape；两服务的 op4 不再混淆。
Invocation Wait/TakeResult/Close 重验 actual provider receipt、Ready、canonical provider table、
publication、immutable request/context/audit 与 policy。provider Receive/Reply 复用原 IPC prepare/
revalidate/commit 和 future-wake/copyout 顺序，block 只接受 DescribeNamespace、NoBulk/零附件及
typed namespace reply；MM delegated result proof 仍仅在 MM 分支。新增 opcode/形状拒绝与真实
Start→Receive→Reply→Wait→TakeResult→Close 测试，kernel 851 项和完整正式门通过。
TakeResult 的新增观察事实曾将链推到 25,616 bytes；现直接写入调用者原有结果槽并原地消费，
全部事实保留，降至 19,120。33 runtime ROOT 全部满足 24,576；ordinary selector 24,240、
provider Receive 20,320、Reply 23,280，HS/SoS 为原 122,896/59,744，未放宽预算。
证据 `describe/`、`describe-runtime/`，kernel SHA-256=
`16e8acd81ca7d26692c19ef510a32135df48928d4b047f7e0c59c4655a6f77e6`；profile/六根 ELF 与 raw-phase 相同。
真实 QEMU trap 194/195 为 raw Describe Start/Wait，200/201 为 block Receive/Reply，208/209 为
raw TakeResult/Close；随后 raw 开始首个 anchor 读取，211 的 Process Snapshot 被 driver-only
身份 rebind 拒绝，212 发出 ReadyFailed(7)。下一切片关闭普通 raw/entropy 的既定控制快照准入，
再独立接入 bulk I/O；不以此证明 mount/boot-session、六根/CryptoReady 或完整 raw 原生栈安全。
2.2/2.3/2.5 继续未完成。


**普通根控制快照生命周期（2026-09-07）**：Snapshot/BufferClose 改用共同 ordinary-root
execution/start/receipt 校验，canonical ProcessSelf 选择覆盖 block/RNG/raw/entropy；driver 包装
继续只准 block/RNG，Device 和 Device Wait 的准入不变。快照既有 Process 权限、CurrentUserRange、
deadline/revocation、失败回收以及 typed Buffer Close 保留，未新增 authority/scratch。
四根句柄映射正例与 PM/MM 拒绝、原源码顺序门通过；kernel 852 和完整 formal 门通过，33 runtime
ROOT、HS/SoS 原预算保持。证据 `ordinary-snapshot/`、`ordinary-snapshot-runtime/`，kernel SHA-256=
`ccc3cd2c57d32223e8c517c07a803150027e144e872bde1be6b7071cacbeb449`；profile/六根 ELF 与 raw-phase 相同。
QEMU raw trap211 Snapshot 成功，212 已发出带一个附件的 block Read，213 关闭控制快照；该 Read
仍按当前无附件准入返回 UnsupportedOperation(5)，214 发出 ReadyFailed(5)。下一切片按已定 bulk
custody/映射契约闭合真实 Read，不能放宽 NoBulk Receive 或用直接映射旁路替代；六根/CryptoReady、
raw mount/全栈与 D90/恢复证据继续待完成，2.2/2.3/2.5 不勾选。


**Bulk I/O 正式接线前提（2026-09-07）**：ordinary Buffer::DescribeLocalWindow 已接入正式
dispatcher，复用 exact current table、ordinary StartFact/receipt 与既有 Buffer custody 查询；GVA、
长度和权限仅取已发布 provider mapping。既有 lifecycle bulk Reply composite 拆为 prepare/abort/
revalidate/commit，保留单一 IPC/Buffer/mapping token 和原归还顺序，使外层可在 PTE effect 前
预检 future wake。Reply 的 Live/current 检查不影响既有 quiescent/Frozen D90 terminal。
新增真实 NoBulk IPC roundtrip 验证 prepare/abort 不发布结果或消耗 Reply、重试后 commit/TakeResult
完成；该补充测试与 bulk 映射原子性、prepare 失败回滚/retry、revoke scrub/ack 回归通过，日志保存
为 `reply-seam-tests.log`。完整正式门通过 kernel 852（另新增一项上述 host 回归）、
34 runtime ROOT，新增查询入口 16,688 bytes，HS/SoS 原 122,896/59,744 bytes 和预算不变。
证据 `bulk-preconditions/`、`bulk-preconditions-runtime/`，kernel SHA-256=
`c780ab9bb6f1bde625ad8b233ae63a32c90c3c4ddf9f5aee78c4b1adb3848217`；profile/六根 ELF 未变。
QEMU 仍完整回归 namespace RPC 与控制快照前缀，raw trap212 的单附件 Read 在尚未接入的 Start
准入返回 UnsupportedOperation，213 关闭快照、214 ReadyFailed(5)。本切片不声称新 bulk Reply
composite 已被正式 I/O 消费，也不代签查询的运行期成功证据。下一步复用 PreparedInvokeStart
接入附件 publication，并以 sealed policy 对已创建 Invocation 做观察重验，不能用空附件重新
授权或伪造已回收的 source handle；Receive/terminal/cancel 的完整闭环仍须同批核实。
2.2/2.3/2.5 继续未完成。

**Bulk Start 与 policy 观察机制（2026-09-07）**：PreparedInvokeStart 新增单 Borrow Buffer 的
专用 prepare/revalidate/commit 入口，复用原 producer、不可见 rollback 和同一 visibility tail；
普通入口继续限制 NoBulk。bulk gate 重验 exact table/route/request/context、附件 reservation 与
live/prepared disposition 全等；实际 MM-backed 分类、PTE/custody 和 lease 仍只由 lifecycle
outer gate 提交。sealed policy registry 新增已创建 Invocation 的只读重验 facet，和首次完整
authorize 共用 scalar schema；首次调用仍校验实际 attachment，观察方必须核对 immutable audit
digest。未伪造终态已回收的 source handle，也未保存第二份 policy。
机制测试覆盖 future wake 准备失败后的回滚、普通入口拒绝 bulk、专用交付及 disposition 漂移；
policy 测试覆盖完整附件校验保留、记录形状与不同 digest。完整正式门 kernel 855、34 runtime
ROOT 与原 HS/SoS 预算通过。证据 `bulk-start-core/`、`bulk-start-core-runtime/`，kernel SHA-256=
`104cb7353d87b3c54094d733e7bbcac54ad6e32f9dee3bd7cc0a7204b66e8a6f`；profile/六根 ELF 未变。
QEMU 原前缀回归到 raw trap212 Read 准入拒绝、213 快照关闭、214 ReadyFailed(5)。新 bulk core
入口尚未被正式 Start 消费，该机制夹具不证明实际 PTE/custody 交付或完整原生栈。下一步接正式
Start/观察及 Receive 的 current-provider 到期/交付失败 terminal，禁止调用 quiescent-only
清理或在首个 effect 后继续第二次 Receive prepare。2.2/2.3/2.5 不勾选。

**正式 bulk Start 接线（2026-09-07）**：raw-store→block Read/Write 现在消费单 Borrow Buffer
专用 Start，Flush 保持无附件；观察重验消费 sealed policy 的 recorded facet。IPC prepare 后在
同一 trap scratch 原位准备 custody/VM/resident，future wake 与 current execution 全部预检后，
先交接映射再发布附件/FIFO/Invocation handle，最后释放双 AS lease；失败原位回滚。修复实测
约 60 KiB 的按值 proof 叠加，Start 最深链降至 23,920 bytes，未改 24 KiB runtime 栈预算。
Deadline 与 TransportFailure 共用 prepared transport carrier，但保留各自 cause/status 和 deadline
优先级；lifecycle 已拆 current-provider 与 quiescent/Frozen terminal prepare/abort/revalidate/commit，
尚未接入正式 Receive。测试覆盖 Borrow release 先于终态、abort/retry、NoBulk lifecycle composite
和 Frozen projection 重验，完整正式门及补充 host 均为 kernel 857 通过，34 runtime ROOT 通过。
证据 `bulk-start-wiring/`、`bulk-start-wiring-runtime/`，kernel SHA-256=
`ec6eab297418accb97ac75033289b55050b690f52de54abd26b2f979ee217dd5`，profile/六根 ELF 未变。
QEMU raw trap212 的 IPC prepare 成功，但 bulk mapping prepare 返回 InvalidHandle(2)，随后回滚，
213 关闭快照、214 ReadyFailed(2)。三个只读 diagnostic 子目录定位到 provider 的 Published view
缺失：MemoryControl v3 op6 已投影 latent MappingRecord，却未将其安装到 FaultDispatchAuthority。
下一独立切片补该唯一 view 发布/幂等重验，再验证实际 Start；不能在 Invoke 时伪造 view 或绕过
PublishedViewProvider。真实 bulk 交付、Receive/Reply/cancel、六根/CryptoReady 与恢复仍待闭合，
2.2/2.3/2.5 不勾选。

**latent provider view 发布（2026-09-07）**：MemoryControl op6 在已有 layout/Buffer provisioning
事务内预检 Fault view 容量、身份和 epoch；所有可失败检查完成后，提交 latent provider view、Buffer
和 MM-local handle。重试必须重验同一 Published view，不重复分配 epoch。BootWired 的窄安装入口
只接受 NX CustodyLatent record，普通动态安装和缺页分派保持拒绝；没有在 Invoke 阶段伪造 view。
既有原子/幂等测试增加 missing view authority 不留下 Buffer、实际 view 对齐 record、非法 population
拒绝、BootWired 普通安装拒绝与 replay epoch 不变。完整正式门 kernel 857、34 runtime ROOT、
原 HS/SoS 与 Start 23,920-byte 栈门通过。证据 `bulk-provider-view/`、`bulk-provider-view-runtime/`，
kernel SHA-256=`f4afa6ae1a975707f8b7a98902a3d559ed97e45b22dd91242f4cc1a4fe7e07fc`；
profile/六根 ELF 未变。QEMU raw trap212 Read 成功，213 关闭快照，214 以 Invocation handle
`0x3000001000008` 进入 Wait；block trap219 到达 Receive，220 请求退出。下一步闭合 bounded
Receive 的实际 Buffer 附件交付与 current-provider Deadline/TransportFailure，再接 bulk Reply/cancel。
该运行证据只证明 Start 与 caller Wait 已越过原拒绝点，仍不代表 I/O 完成、六根/CryptoReady 或恢复。
2.2/2.3/2.5 不勾选。

**正式 bounded bulk Receive（2026-09-07）**：Receive 以实际 Invocation→Buffer custody journal
识别唯一 Borrow reservation，预览并交付同一 handle，保留 raw-store→block 的 sealed identity、
immutable audit/policy、操作形状和精确 rights 重验。队头 bulk 到期或附件交付失败时，IPC 只给出
NeedsBulkTerminal；已有可清理前缀则先提交前缀。正式 outer gate 在同一 trap scratch 准备
current-provider VM/custody/transport terminal，future wake 与全部重验通过后，先撤映射、关闭
custody 和 Borrow，再发布终态。该头留在队列供下一次 Receive 清理，不在 effect 后再次 prepare。
新增测试覆盖交付/abort、容量失败无副作用、禁止直接提交 bulk terminal、deadline/transport
分类和 FIFO 前缀/已完成头清理；完整 host 860、bounded Receive 9 通过。实测按值 readiness
跨层使 Receive 达到 37,696 bytes，IPC/Invocation readiness 与 lifecycle mapping 改为原位后
降至 22,224；34 runtime ROOT、原 HS/SoS 预算与签名 raw-image 门通过，未提高栈限额。
最终证据 `bulk-receive-guard/`、`bulk-receive-guard-runtime/`，kernel SHA-256=
`360850b142762df36c081982c3b11059e9bdcb16eb45c42a7b6be136b72f4b5b`，profile/六根 ELF 未变。
QEMU trap219 Receive 返回 Success、Reply handle 和 224-byte envelope；trap220 对收到的 Buffer
执行 DescribeLocalWindow，返回 OperationDenied(7)。随后 trap221 Reply 返回 UnsupportedOperation(5)：
本切片同时封住尚未接 lifecycle bulk terminal 的正式普通 Reply，防止归还映射前发布终态。
222 block 请求退出，223 entropy Clock 后仍触发 runtime stop；不能计为 I/O 完成或恢复通过。
此前 `bulk-receive/` 诊断镜像曾暴露该 Reply 绕过问题，仅保留作拒绝前证据，不作为合格实现。
下一独立切片先接已有 bulk Reply 事务并定位 BufferDescribe 的拒绝，再推进 IRQ/ACK、cancel
与 D90/恢复。current-provider bulk 失败清理的硬件路径尚未被此次正常交付运行覆盖，仍需对应
运行证据。六根/CryptoReady 与 2.2/2.3/2.5 继续未完成。

**正式 bulk Reply（2026-09-07）**：正式 Reply 消费同一 PreparedReplyWithBulkTerminal carrier，
保留 IPC/scoped MM result prepare，随后在同一 scratch 原位准备 current-provider Buffer/VM
terminal；future wake 和原始 provenance/table/Reply/mapping 重验通过后，先完成映射归还与
Borrow/custody 关闭，再发布 Invocation terminal 和 one-shot Reply 消费。移除上一切片临时
NoBulk 拒绝，未添加平行 authority 或绕开原 MM DelegateExact 结果证明。block 回包依据
已接收 Invocation 的 operation 解码：DescribeNamespace 保留容量观测，Read/Write/Flush
只接受零载荷完成；新增测试覆盖全部 provider status、操作错配和非法附件/载荷。
完整正式门 kernel 861、34 runtime ROOT、签名 raw-image 通过；Reply 最深链 23,280 bytes，
仍在原 24 KiB 限额内。证据 `bulk-reply/`、`bulk-reply-runtime/`，kernel SHA-256=
`88d6e90ddcb8f8b650fe4aaa5de6352c3f92dc3306f52a460e57e24e1a7a3a4d`；profile/六根 ELF 未变。
QEMU trap219 Receive 成功，220 BufferDescribe 仍为 OperationDenied(7)，221 bulk Reply 返回
Success；block 继续 Wait/Receive，raw 在228/229 TakeResult/Close，230 ReadyFailed，231 后
runtime stop。该证据验证 provider failure 的实际 bulk Reply 归还路径，不能计为成功设备 I/O。
下一步定位并修正 BufferDescribe 的拒绝，继续 IRQ/ACK、cancel 与 D90/恢复；2.2/2.3/2.5 不勾选。

**Block Buffer 查询预算与真实 I/O（2026-09-08）**：Read/Write 的 shared Borrow descriptor 与
machine block Endpoint policy 同步使用 operation ceiling=1，允许 provider 的 DescribeLocalWindow；
这是 exact Buffer domain 内每次操作的上限，父 grant 原为1。组合回归消费真实 descriptor/policy，
验证1通过、旧0不能Describe、2不能通过policy。完整正式门 kernel862、34 runtime ROOT、
原HS/SoS预算及signed raw-image通过；Start/Receive/Reply仍为23,920/22,224/23,280 bytes。
证据 `bulk-describe-policy/`、`bulk-describe-policy-irq-runtime/`，kernel SHA-256=
`a94ce47d7eeb2d800f572772da680479b371e474d0c888134412356c8b8a78ba`；raw-store ELF与exact-six
profile已按编码/策略变化重新生成。QEMU两次Read完成：IRQ223/251、ACK227/255返回sequence1/2，
窗口前后查询成功，Reply229/257 provider Success，raw TakeResult236/264及Close237/265成功。
随后266 raw ReadyFailed(status11)、267 runtime stop，尚未完成mount；下一步核对normal namespace
provisioning。只修wire的中间 `bulk-describe-budget/` 被旧policy拒绝，仅保留诊断证据。
Cancel审计另记：formal入口当前拒绝Unsupported，无bulk terminal旁路；caller Wait超时不结束
Invocation，后续独立接既有owner-current Cancel机制。六根/CryptoReady和2.2/2.3/2.5仍未完成。

**Caller Cancel 准备接缝（2026-09-08）**：现有同步 cancel_with_bulk_terminal 拆为同一
PreparedCancelWithBulkTerminal 的IPC prepare、可选owner-current bulk prepare、abort/revalidate/commit，
保留caller grant与双方table snapshot检查及原mapping→Borrow/custody→terminal顺序。NoBulk不创建mapping。
IPC回归覆盖准备后table变化拒绝、abort后重新准备/提交；135项lifecycle回归、kernel862及完整正式门通过。
证据 `bulk-cancel-seam/`。本切片尚未接formal Cancel dispatcher，也没有新Cancel runtime栈入口或真实
bulk Cancel运行证据；terminal内部仍含按值readiness/WakeBatch，后续由实际入口ELF栈门决定是否需下沉。

**Formal caller Cancel 接线（2026-09-08）**：ordinary Invocation::Cancel现消费上述准备接缝，
以既有Reply scratch承载同一trap内的准备事实；bulk与future wake全部预检、当前执行与授权重验后，
提交mapping/Borrow/custody/terminal，再发布trap结果与唤醒。准备后的四个失败门均abort并清空scratch。
保留原caller grant和sealed policy，不引入新的取消权限。完整正式门kernel864、35 runtime ROOT、
原HS/SoS预算及signed raw-image通过；Cancel为21,888/24,576 bytes，Start/Receive/Reply预算不变。
证据 `bulk-cancel-dispatch/`，kernel SHA-256=
`47297c0854d85d459e7c6c308a9075effe67aabdfb230c858125b62afba8abef`。
`bulk-cancel-dispatch-irq-runtime/`复验两次Read、IRQ/ACK、Reply和TakeResult/Close成功，随后仍为
未格式化anchor的ReadyFailed(11)。这是既有I/O前缀回归，不是真实Cancel trap的运行证据。
独立债务：Invocation handle grant沿用operation deadline，raw-store却在Wait超时后请求Cancel；
过期grant可能拒绝该清理。当前不放宽授权或声称超时取消闭合，需单独核对取消/过期终结契约。
真实Cancel、D90和完整mount/CryptoReady仍待验证，2.2/2.3/2.5不勾选。

**当前架构输入：启动期 audit drain（2026-09-08）**：现有 provision-raw-store 生成63,488×512-byte
normal namespace，合成到正式镜像副本的physical LBA67,584，之前的启动prefix逐字节不变；未改guest状态。
脚本 `target/c3-test-generation-20260907/bulk-describe-policy-provision.py`，normal artifact SHA-256=
`1f908733590af4a93d29d20ac1d71cc23568fdae0d03aa9bb7342bc8caab7ee4`，composed image SHA-256=
`aa70ee6d98268638deaacaa65902be8e2a4b5a34d41a1f6ff4ec6aa03155f46a`。
`bulk-provisioned-mount-diag/`在kernel ReadyFailed入口捕获完整digest，精确匹配
ReservedPrefixRead(8)/AuditUnavailable(20)；anchor选择已通过。InvocationArena的64个audit capsule
只在take_terminal_audit后复用，生产路径尚无消费者；现有drain调用均在测试。
权威ipc.md已要求不丢记录，并将drain consumer/SYSTEM reserve/持久化留给AUDIT-1；不能通过放大
队列或自动丢弃terminal记录代替消费。需先裁决C3启动期最小drain owner、持久化前的暂存与满载失败
契约，再继续mount/CryptoReady。该依赖独立于formal Cancel接线，不改变2.2/2.3/2.5未完成状态。
用户随后授权展开架构设计；[启动期audit设计草稿](boot-audit-design.md)已给出独立Audit root、
原子Drain交付、易失spool、启动依赖和失败门。C3七根/C4十一根及C5前持久化是待裁决推荐，
尚未改变六根/十根权威；持久化递归规则另列设计门，不借本轮设计授权提前实现。
随后用户授权按推荐作默认决策，上述待裁决状态由D131与本节顶部执行更新取代；
保留本段作为设计演进记录，不再把用户逐项确认当作开工前置。

**D131单条Drain准备接缝（2026-09-08）**：现有InvocationArena source上的按值take已复用
同一PreparedTerminalAuditDrain机制；token只保存exact slot与完整record，含EventId，不新增队列或
重复authority字段。prepare/into无effect，record可只读供未来copyout，重验拒绝已消费/复用或漂移，
不可失败commit才释放source。三项新回归覆盖空/Active-only、Active洞、prepare/drop不消费、真实
消费与slot复用后stale、释放容量；17项invocation测试及kernel867全过。
证据 `audit-drain-seam/`，kernel SHA-256=
`46d6aa6c645d11fa8fcb0b4a2515b5705fd03335060847474c54b80125c0d092`，完整正式门35 runtime ROOT、
原HS/SoS预算与signed raw通过。此次仍构建现有六根profile；未新增公开AuditStream/Wait source，
没有Drain生产consumer、copyout故障或七根QEMU证据，2.2/2.7/2.8不勾选。

**D131容量输入审计（2026-09-08）**：raw-store bootstrap Read/Write/Flush与raw-store/block/rng
初始化MM调用会反复刷新单次deadline，没有总attempt上限；因此当前不能证明累计audit事件总量。
64MiB盘normal namespace为7,936页/30个arena segments，254页只覆盖reserved-prefix；现有artifact
资源profile仍支持1GiB/1023 segments。下一切片先固定有界重试及各metadata walker的逻辑请求上限，
再由固定wire record尺寸计算spool；不从实测成功次数或64个并发capsule反推总量。

**D131有界启动重试（2026-09-08）**：六处bootstrap重试已统一为最多4次attempt，含首次；
保留request identity、retryable分类、单次window与原失败stage。第4次仍retryable则ResourceExhausted，
无第5次Invoke/最终yield。三个ReadyContract推进v2并绑定次数，原producer只改变block/rng/raw-store
的镜像身份与Ready digest。shared定向7项、system-services lib25项与完整正式门通过，kernel867、
35 runtime ROOT与HS/SoS原122,896/59,744-byte链保持；signed raw认证通过。
证据 `bootstrap-attempts/`：kernel SHA-256=
`2e6df8aa0586199193ef4d3781cc93ae2ec0641d698a27cb81e7cdf0e60d4118`，profile=
`9c3be65b59a81c0abdab7646a0b14a4f37829f7817da0fc384c152e2140877d0`。
独立源码复核未发现重试语义漂移；这些证据尚不证明实际四次故障运行、mount总量或spool容量。

本generation的QEMU回归 `bootstrap-attempts-irq-runtime/` 在首个Read的driver执行期间遇到IRQ，
trap222后进入SoS assembly拒绝环，未完成两次Read。保留原trace与脚本，运行副本已清理；
未改guest寄存器/PTE。停点kernel+0x548，scause=interrupt9、guest sepc=0x93dd6f14、
sstatus=0x200000120（SPP=1）。源码确认formal HS恢复尾固定sstatus.SPP=1，物理IRQ打断VU时
没有保留原privilege；先前IRQ恰在VS idle时的成功证据不能覆盖这个分支。此独立D126恢复缺陷
拆为2.7b，不能通过放宽SoS的SPP拒绝检查解决。2.7a暂不勾选，待该修复后的真实块读回归。

**D126 formal HS恢复VU/VS（2026-09-08）**：HS trap在host状态恢复前要求硬件SPV=1并
保存sstatus.SPP；原record frame尾部使用一个word，总大小仍512 bytes，现有host/CSR offsets不动。
首次初始化为VS，后续SRET以保存位构造SPP和SPVP，保留SPV=1、VSXL=2与既有中断策略；
不读取guest vsstatus.SPP，也不放宽SoS拒绝。两个新增ELF变异检查拒绝固定SPP和跳过SPV来源检查；
8项HS汇编门、kernel867、完整35 runtime ROOT/signed raw/debt正式回归通过，HS/SoS链仍为
122,896/59,744 bytes。证据 `hs-guest-mode/`，boot ELF SHA-256=
`42a6c2552997936339eb3ee2cda748514f32b7281ffe6aef1a4c54a7bc494681`；kernel/profile/六个service
与bootstrap-attempts完全一致，排除了通过改变服务内容规避原IRQ时序的问题。

`hs-guest-mode-irq-runtime/`同步观察真实HS入口、saved SPP与最终HS SRET：1次VU来源、1184次
VS来源、含首次入口共1186次返回的模式断言全部通过。VU物理SEIP的HS状态为SPP=0、
hstatus=0x200000080，PC=0x93dd6f14；其注入的SoS trap222返回同一PC并保存原a0..a3。
第二次物理SEIP在VS trap entry PC=0x43db6260到达，SPP=1、hstatus=0x200000180，也正确恢复。
注意旧失败trace的SPP=1采样在SoS（V=1），是旧HS错误恢复后的结果，不是硬件VU→HS的原值。
两次block Receive219/244、ACK224/252（seq1/2）、Reply226/254成功；raw TakeResult233/261及
Close234/262成功。未格式化anchor导致预期ReadyFailed263（AnchorSelection7/InvalidDescriptor11），
随后264终止；这不是完整mount/CryptoReady证据。原始trace与只读debugger脚本保留，运行镜像副本
已清理，没有修改guest寄存器、页表或中断状态。2.7a/2.7b完成，2.2/2.7/2.8继续未完成。

**D131单条记录codec（2026-09-08，2.7c）**：shared新增authority-free的656-byte显式LE
InvocationTerminal记录，独立规格见[audit-record v1.1](../../../docs/interfaces/kernel-abi/audit-record-v1.1.md)。
复用现有身份/时间投影，严格检查framing、reserved、presence及身份/publication一致性；root没有parent
仍完整保留chain digest。InterfaceId拒绝零，opaque hash允许全部位型；不新增普通IPC或启用v5保留tag。
encoder先验证再直接写目标，不引入整条临时副本；独立字节fixture与typed期望值覆盖encode/decode，
11项codec测试通过。完整正式门shared236、kernel867、8项HS检查、35 runtime ROOT及signed raw通过，
HS/SoS链为122,896/59,744 bytes。共享代码变化经原producer重生checked profile，只更新23项工件身份字段，
ReadyContract等语义字段不变；没有绕过profile匹配门。

冻结证据 `target/c3-test-generation-20260907/audit-codec/`：kernel SHA-256=
`11b639da02f4c848bff78bb14bd7811fe2cd748c95da9f777eed5c1419474ffc`，profile=
`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-codec-irq-runtime/`真实QEMU完成Receive219/247、ACK227/255（seq1/2）、Reply229/257、
TakeResult236/264（48-byte结果）及Close237/265。随后未格式化anchor导致预期ReadyFailed266
（AnchorSelection7/InvalidDescriptor11），267终止。此运行HS来源为VU0/VS1189，1190次返回模式
断言通过；不声称本次覆盖VU来源IRQ。原trace与只读脚本保留，运行镜像副本已清理。
2.7c完成；codec尚无正式Drain消费者，不代签其运行栈、spool累计容量、七根或CryptoReady证据。

**D131 Terminal事实投影（2026-09-08，2.7d）**：kernel Terminal快照只读投影到既有656-byte
wire，SealedCaller统一持有ReceivedCallerIdentity投影，Receive/MM decode删除各自重复转换。
隐含Process kind在投影前验证，合法身份字段不变。投影/编码不消费source，不增加公开handle或队列。
真实Start/Send、delegated parent/chain、四身份错误kind与零generation覆盖，Invocation20项、
shared236/kernel870、8项HS检查、35 runtime ROOT、signed raw与格式检查通过；HS/SoS链保持
122,896/59,744 bytes，所有runtime ROOT预算未变。独立复核未发现字段遗漏或错误映射。
这只证明基础投影及原有Receive/MM路径，不代表未来正式Drain的按值构造栈已经证明。

冻结证据 `target/c3-test-generation-20260907/audit-projection/`：kernel SHA-256=
`b818d730b2fecec415237c0aa410086b0957536dc3f93d28eb6660b473f8d29f`；boot、六根ELF与checked
profile均与audit-codec一致，profile仍为`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-projection-irq-runtime/`完成Receive219/247、ACK227/255（seq1/2）、Reply229/257、
TakeResult236/264及Close237/265，未格式化anchor按预期ReadyFailed266/终止267。
HS来源VU0/VS1189，1190次返回模式断言通过；本次不提供VU来源IRQ新增证据。保留trace与只读
脚本，运行副本已清理。2.7d完成；2.7/2.8仍需容量、Wait/copyout、Audit及七根运行。

同轮资源核对从已认证audit-codec raw的真实六根RootImagePlan读取语义页：PM24、MM107、
block33、rng31、raw-store243、Entropy39，合计477页/35个mapping。import的object_count是
35个MemoryObject，不是26个bundle文件；`expected_stream_words(6,35,477,3)=14999`，
119,992 bytes向上取整为30页，联合占用507/1024，余量517页。只读诊断及输出保留在
`audit-projection/resident-budget.py`/`resident-budget.txt`，不替代原认证和canonical parser。
这是六根加入Audit前的真实页槽余量，不是spool额度。七根须重算Audit自身code/stack/startup/
spool映射及import；spool计入语义页和对应import记录，不能漏算或在语义总数之外重复加页。
SYSTEM终止额度按D131复用ledger每根一个当前最终TerminationFact，不新增队列，也不代签完整
D90 cleanup completion或全部未发布attempt历史。

**D131累计准入机制（2026-09-08，2.7e）**：InvocationArena仅增加generation/record capacity
绑定，复用单调event sequence累计用量；初始未绑定即拒绝，首次安装要求arena洁净，exact replay
不重置，额度变更和换代均拒绝。每次create先验证descriptor/deadline，再在Wait/charge等effect前
检查绑定、额度与sequence上溢；仅成功create的原不可失败尾段推进sequence。abort、Drain、
release/Close均不退款。byte-capacity上溢拒绝，未Dispatched draft保持原撤回语义，不新造Terminal。
host fixtures显式调用同一绑定机制；生产无test分支/默认无限额度，安装接口本身不证明实际spool。
Invocation24项、shared236/kernel874、8项HS检查及完整35 runtime ROOT/signed raw通过，
HS/SoS链仍为122,896/59,744 bytes。新增对抗证据包含new/init一致未绑定、Wait source满后失败不
烧额度、abort+Drain+release后仍耗尽、重入不退款/变额换代拒绝与sequence坏状态。独立复核通过。

冻结证据 `target/c3-test-generation-20260907/audit-admission/`：kernel SHA-256=
`79fce8dcb3c79bfc6dad242b268699fc53e6f29cfb0dd26f91d8bcee1c7e8dd8`；boot、六根ELF及profile
均未改变，profile仍为`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-admission-irq-runtime/`验证生产未绑定拒绝：MM Ready已提交，block首个ReserveDeviceLayout
Invoke（trap31）返回AuditUnavailable20、其余返回word为零；trap32报告MmioLayout ReadyFailed20，
随后切向RNG入口、trap33 Clock处进入既有formal stop。HS来源VU0/VS1103，1104次返回模式断言通过。
只读脚本/trace保留，运行副本已清理。该证据只证明未绑定无放行与既有错误路径，不证明七根成功、
整代调度freeze或D90完整回收；ReadyFailed后仍切至另一根的现状继续由2.3/2.4联合收尾解决。

累计准入裁决明确资源失败边界：所有已准入事实必须有真实保存空间，未知磁盘的完整工作量不靠
geometry推定，超预算在下一次Invoke前拒绝并由生产联合门使generation Unhealthy；不能以额度
失败替代正常mount/unclean recovery/CryptoReady成功验收。2.7e机制完成；真实Audit容量、七根
绑定、耗尽Unhealthy联合提交及Wait/Drain仍未闭合，当前不恢复六根临时放行。

**D131 Audit Wait联合机制（2026-09-08，2.7f）**：generation准入安装已移入
InvocationAuthority，同门预检/提交唯一WaitSource；失败保持未绑定，重入不重复创建。source
保留本代至重启，Audit进程退出不能销毁后续D90仍需的内部事实源。新调用也检查其Live状态与
level/Terminal一致性。单条terminal的联合batch容量1→2；bounded Receive按整个prefix只加
一次Audit边，正式容量5→6。terminal token记录exact Audit source快照并在外层提交前重验；
首次Terminal使level可读、后续Terminal不重复推进sequence。Drain快照还记录是否有其他Terminal，
copy前重验最后性，最后消费使用exact level清零且保留sequence。source静态预算100→101。

4项新增测试及原有回归共kernel878通过；覆盖安装source满时无半状态、相同安装不耗第二slot、
首/后续Terminal与Drain、最后性变化拒绝、两条deadline Terminal同批只发布一条Audit边并唤醒
Audit/Invocation waiter，以及Prepare后Drain使联合快照过期、Endpoint和Invocation无新effect。
最初默认debug全量测试在大型boot materialization fixture栈溢出；使用仓库既定release正式门后
全部通过，没有据此修改RV64预算。shared236、8项HS检查、35 runtime ROOT、debt及signed raw
完整门通过。HS/SoS为122,896/59,744 bytes；Cancel21,968、Receive22,320、Reply23,280、
InvokeStart23,920，MM first Ready24,576，均保持24KiB runtime门与原8KiB余量。

冻结工件`target/c3-test-generation-20260907/audit-wait/`的kernel SHA-256=
`afa7a2a6e84951d06afac05bda2a1bca32afde481cc10f778bc9c490a21a9632`；boot、六根ELF和profile
与上轮相同，完整manifest/formal.log已保留。`audit-wait-irq-runtime/`只读QEMU再次完成MM Ready，
trap31首次Invoke返回AuditUnavailable20且a1..a3为零，trap32 ReadyFailed20，trap33 RNG Clock
到原formal stop；HS VU0/VS1103、1104次返回模式断言通过。脚本与trace保留，临时raw副本清理。
不从该负向运行推定整代freeze/D90或Audit consumer已工作。

2.7f机制完成。下一生产切片按[audit-stream wire设计](audit-stream-wire-design.md)一起启用
Native6、InitialHandlePlan4、typed AuditStream Drain/Wait及七根真实spool绑定；当前仍是v5六根、
默认未绑定拒绝，未接用户copyout、数值spool、Audit root或耗尽Unhealthy联合门。

后续容量审计发现Entropy的Ready前MM循环仍无4-attempt上限，单独列2.7g；Ready后的首次播种和
reseed共用循环，没有总SeedAttempt上限，需保持CryptoReady/Degraded/长期恢复的职责边界后再
收束有限C3出口。正常首次CryptoReady增加1个MM请求和2个4096-byte RNG请求，前述formatter
1GiB正常已核对路径合计1345条；累计准入仍约束所有成功create，没有以服务循环代替其保留保证。
详情与推荐取舍见临时决策文档§7，不混入本轮已冻结源码。

**Entropy初始MM请求预算（2026-09-08，2.7g）**：唯一Ready前AcquireBulkBufferWindow现复用
已有retry_bootstrap_request，最多4次attempt、最多3次yield；保持同一request identity、每次
原有限window及Pending/Cancelled/DeadlineExceeded/ClockEpochMismatch分类。耗尽按
SourceWindow/ResourceExhausted报告ReadyFailed，其他错误立即结束。未修改Ready后的source loop、
Degraded或reseed状态机，不新增计数器。Entropy ReadyContract v2将次数纳入digest，已有变异
测试增加次数变化证明；其余五个ReadyContract不变。profile原producer重生23个身份字段，其中
6个plan、6个context、6个package、4个image、1个Ready digest；root数、拓扑、权限、资源不变。

Entropy binary现有6项、system-services lib25项（含无第五attempt/无末次yield、第四次成功及fatal
立即传播）、shared236、kernel878均通过；完整host/cross/8项HS检查/35 runtime ROOT/debt/signed raw
门通过。HS/SoS链仍为122,896/59,744 bytes，运行入口预算不变。冻结
`target/c3-test-generation-20260907/entropy-attempts/`：kernel SHA-256=
`11bdf5ddb2d008f3c87c5b60c348dba4003771b704e1963b62f60e663fb471e1`，profile=
`0502661d7d14f8a5629c763c25e38e422806a87c742f9de9ececf796e2ac635e`，完整manifest/formal.log已保留。
只读QEMU `entropy-attempts-irq-runtime/`再次提交MM Ready，trap31 Invoke返回AuditUnavailable20
且其余返回words为零，trap32 ReadyFailed20，trap33 RNG Clock到既有stop；HS VU0/VS1103、1104次
返回模式断言通过，脚本/trace保留、运行raw副本清理。它证明重建工件前缀回归，不证明Entropy
请求已执行或CryptoReady成功。下一步仍是typed AuditStream/真实spool/七根接线，不再扩展重试helper。

B3d happy-path 通过也不等于 C3 出口：D90 final closure、root failure 与恢复仍须满足阶段门。

后续路径仍是 C3 → C4 → C5 → C6 → C7/M1。2026-09-07 用户已裁决：C4 保留 exact 十根，
只完成无用户的控制面恢复、catalog 验证与装配输入准备；首次 enrollment/admission 和普通
Native 用户执行移到 C5。权威见 D125/D128 与 boot-and-initialization 正文。
已有 D92 ordinary requirement/provenance 设计门继续有效。与当前 P0 无依赖的 host 工作
只按既有范围许可推进，不能提前构建尚未过设计门的 Package root/state core。
MEM-HEAP-1 在 NATIVE-1 消费 D122 runtime heap 时开窗，不属于当前 C3 batch。

### 2.2 切片、任务与 cutover 的完成条件

- tasks.md 只列当前窗口的可执行切片。每项写明出口与前置，勾选时同时回填本节当前状态和
  对应任务的证据；切片完成不自动把长期任务设为 VERIFIED。
- C7 前要求 M1 替代切片达到 IMPLEMENTED，并通过其在 test generation 中适用的 C6 门。
  旧路径在 C7 才删除，不能把“旧路径已删除”的 VERIFIED 反过来设为 C7 前置。
- C7 同时启用 formal runtime、删除 M1 对应旁路并从正式启动路径复验 M1。满足完整
  Required gates 的任务回填 VERIFIED；尚缺 M1 外 T5/通用形态的任务保留原状态，另记 M1
  切片完成证据。M1 不等待 P7、WASM、FOCUS 或完整多主体矩阵。
- 本 umbrella 继续保存 §1 的完整长期目标。当前 tasks 全勾选后必须先核对 phase exit 并
  更新下一窗口；CLI all_done 不是 umbrella 归档授权。完整目标及 FINAL-2 达成后才归档，
  并迁移仍有效的任务入口、修复引用。

百分比不写入任务状态；测试数量不能折算成用户可用度。M1 的可观察验收以
[`m1.md`](../../../docs/roadmap/milestones/m1.md) 为准。

### 2.3 阶段证据与审计记录

以下记录按其日期和后续修正理解，不作为当前游标。旧记录中的“只缺 signing key”、
单函数栈数字或旧 extractor 的 call-depth OK，均不能覆盖 2026-09-02 的失败闭合修正。
当前 remaining work 统一回填 §2.1，不再在这里追加第二份“当前状态”。

**Decision（2026-08-31，post-MM scheduler切片边界）**：剩余P0分成两个原子切片，但两者共同构成
“child可运行”出口。切片A只把PM table中exact typed StartPermit经ledger反查后接入既有
`start_production_post_mm_root`与typed observation Close；MM permit继续走专用handoff StartCommit，普通root
不得复制composite或自报root/generation/role。formal runtime的generation-local Device owner必须在Frozen
inventory之后、PM StartCommit以前由既有operation namespace/gateway/control-page一次arm；当前Vacant owner若
不修正会使首个Device root必然失败，禁止以无Device fallback绕过。切片A只使child lifecycle Live且Thread
Ready，不宣称它已取得CPU。切片B在唯一`FormalPublicationState`上接通current-relative bounded Ready扫描、
generic wait/switch、WakeBatch整批交付、ordinary child Ready与Yield；不新增ready queue、PM私有调度ABI、
WaitSet或boot-only poll。首次PM等待block permit且MM尚未Ready时，保留已封闭的一次性
block-permit→MM启动特例；MM Ready唤醒PM并由PM同批StartCommit block与rng后，PM等待raw permit时
Ready集合为`{MM, block, rng}`，current-relative扫描必须先选MM。MM进入post-Ready endpoint wait后，
Ready集合变为`{block, rng}`，此时才选block；block Ready再由ledger发布raw permit并唤醒exact PM
WaitId。rng/Entropy链遵守同一Ready扫描与WaitSource规则，不得再按root增加专用切换分支。

切片B的调度顺序固定为：当前Thread发起时严格从其slot后一项开始回绕扫描其它Ready项，没有其它Ready才
同线程Yield成功；idle恢复从最低合法Ready slot开始。全部source/target frame、stack、AS/satp、vHart与
AddressSpace-switch计划先只读固定，之后才推进caller `sepc`并进入不可失败publication/硬件尾段。WakeBatch
必须先整批验证每个唯一WaitId对应`Waiting(Some(id))`及exact WaitCore terminal result，再消费结果、写saved
frame并各发布Ready一次；WaitSource只授予Ready资格，不直接指定下一CPU owner。完成A+B后才继续开放child
初始化所需的现有Clock/ProcessSelf/Endpoint/Invocation/MemoryControl/Device调用面；仅让Thread可切换、却让
block/rng在首个Device或MM调用处得到Unsupported，不能计为post-MM roots可用。

**Decision（2026-08-31，ordinary SYSTEM root active-call纵切面）**：调度切片B闭合后，以
B3a–B3d推进exact-six，禁止把已可构建的service binary或shared wire当成runtime可达。B3a只开放
active healthy generation中exact current ordinary BootRoot的基础面：按它自身HandleTable rights执行
`Clock::Now`与`ProcessSelf::DescribeBootContext`，以及ordinary `BootRootReady`。Ready的ledger/WaitCore
不得先提交Ready再尝试publication预检。联合事务必须先用短生命、无权威的prepared readiness
token预演将被提交的source sequence/level与exact `WakeBatch`，再由唯一`FormalPublicationState`对
该整批wait完整预检；之后才能在不可失败尾段提交ledger Ready与WaitCore terminal result，并断言
实际batch与预演全等，然后写当前root的Ready syscall成功回复、消费wait result、写saved frame并发布
Waiting→Ready。当前root保持Running，不因WaitSource被强制切走。从第一个Ready修改开始后任何
漂移只能fail-stop，不得返回可恢复错误留下半提交。重放Ready必须精确幂等，错误
digest/root/generation零修改拒绝。

**Progress（2026-08-31，B3a ordinary active-call基础面）**：`WaitCore`已经提供不复制整套authority的
const-generic future-readiness batch preview；短生命token绑定source pre/post sequence/level、canonical
多source顺序、exact WaitId/owner/generation与未来`WaitResult`，命中`Registering`零修改拒绝，terminal
readiness只允许相同level exact replay。ordinary active root的Clock、DescribeBootContext与Ready已经接入
formal dispatcher；Ready先完成ledger/WaitCore preview与whole-batch publication preflight，再提交Ready并
断言实际batch，当前caller保持Running，等待者才在不可失败尾段获得saved result并进入Ready。实现没有复制
`WaitCore`、没有要求current HandleTable等于initial snapshot，也没有调用legacy scheduler/trap。host kernel
641 tests与真实`riscv64gc-unknown-none-elf` cross check已通过；这只关闭B3a，尚未开放Endpoint/Invocation/
Reply，因此不能宣称SYSTEM service IPC或exact-six QEMU闭环完成。

B3b是一条不可拆成“只有provider”的production IPC纵切面：ordinary root作为client经已有
Invocation authority调用MM或前置provider，经正式WaitControl等待terminal；同一切片必须让ordinary
provider经Endpoint readiness、`Endpoint::Receive`与typed `Reply::Commit`完成回复。kernel-minted
envelope中的origin/current_sender、invocation policy、handle rights、deadline、attachment/bulk边界和reply
identity仍是唯一授权事实；服务payload不得自报workspace/domain/sender。这一切片是block/rng调用
MM、raw-store调用MM与block、entropy调用MM所需的Ready前置，不只是Ready后服务循环优化。
B3b必须复用B3a形成的future-readiness proof，而不能沿用“IPC先提交、返回`WakeBatch`后scheduler再
预检”的旧外层习惯。`InvokeStart/Send`入队发布Endpoint readiness、`Endpoint::Receive`清扫terminal
前缀或领取Send、`Reply::Commit`、Cancel/expire/provider-terminal等任何可能返回wakes的线性化点，
都要在首个不可逆IPC effect以前预演exact WaitCore terminal结果，并由唯一formal publication对整批
Waiting Thread做零副作用预检；提交后实际batch必须与prepared batch全等，随后才可在不可失败尾段
写frame并发布Ready。已有`CapInvokeCommit.wakes`仍可作为机制输出和断言值，但不能再被解释成“提交后
才发现需要尝试交付的通知”。B3b允许按client start/wait/take、provider wait/receive/reply分内部提交，
但只有两端通过同一Invocation/Reply/Wait authority真正闭环后才算该切片出口。

B3b内部按两个可独立审阅、但不能分别冒充阶段出口的提交推进。B3b1只把Endpoint enqueue/receive与
Invocation terminal这三类共同线性化点改成`IPC prepare/abort + future-readiness preview + formal
publication preflight + infallible commit`；Reply、Cancel、expire与provider-death必须复用同一
Invocation terminal split，不为每个operation复制一套wake桥。B3b2再把ordinary client的
`InvokeStart -> WaitInvocationTerminal -> TakeResult -> Close`与SYSTEM MM provider的
`WaitEndpointRequest -> EndpointReceive -> ReplyCommit`接入active formal dispatcher。两步都不增加
Native ABI、boot-only operation、第二套IPC authority或长期phase。

B3b1内部再按机制边界拆成B3b1a enqueue/Invocation-terminal与B3b1b Receive。B3b1b把一次
Receive定义为“连续terminal prefix + 至多一个Pending head”的原子事务：本次新终结的Invocation
source按FIFO顺序逐个进入future batch，already-terminal不重发；Endpoint source只以最终队列level发布
一次、sequence只推进一次，禁止沿用旧实现按每次内部pop重复发布同一source。prepare必须在任何queue/
terminal/reply/attachment/copyout effect前覆盖整个事务，故旧`Failed { status, wakes }`半提交返回不得进入
active formal path。当前C3机器策略的MM/block/raw queue均为4、rng为2；首版formal token只接受generation
admission已证明`resource_units <= 4`的Endpoint。全局64-unit arena容量不等于可以不经组合live-set核算就
实例化65-event token；更大queue留给重新核算stack/scratch profile后的machine generation，
不能运行时截断清扫或偷偷降级成多次可观察Receive。

**Progress（2026-08-31，B3b1a enqueue/单Invocation terminal preview）**：Endpoint enqueue现以
`PreparedEndpointEnqueue`绑定exact FIFO head/len/capacity、Endpoint epoch/source与B3a future-readiness；
caller Invocation在任何attachment/FIFO/audit visibility前可把该preview交给外层，失败仍完整abort不可见
reservation。Reply、Cancel、single due-expire与单Invocation provider-death terminal共用
`PreparedInvocationTerminalReadiness`，Reply preterminal与terminal visibility保持分离；Registering、ABA与
重复terminal均在首个effect前拒绝或精确重放。独立验收为kernel host 642 tests与真实RV64 lib cross check。
这只闭合单source机制缝：Receive多terminal prefix与D90/provider drain仍必须各自构造联合batch，不能逐个拼接
本token；active formal dispatcher也尚未接入，故B3b阶段未完成。

**Progress（2026-08-31，B3b1b bounded atomic Receive）**：`PreparedBoundedReceive`已经把一个exact
Endpoint FIFO的连续terminal prefix与至多一个live Pending head收进同一move-only短事务。新赢得的
Invocation terminal sources按FIFO顺序排列，already-terminal entry只作cleanup，exactly one Endpoint source
固定为最终事件；一次联合`PreparedReadinessBatch`之后才机械提交terminal state、Reply/handle、received audit、
FIFO pop与queue-reference release，Endpoint sequence整次只推进一次。token同时绑定current provider table
snapshot、Endpoint provider/epoch/source/head/len/capacity、完整Pending Invocation/audit/revocation/bulk形态，
Registering或任一prepare失败均零修改，commit drift fail-stop；当前机器queue容量大于固定prefix时直接拒绝，
不得运行时截断。独立验收为kernel host 647 tests、真实RV64 lib cross check及单token尺寸门；后续组合核算已经
证明单token门不足，不能把这项历史进度解释成formal Receive可安全接线。
该seam不调用旧`ReceiveResult::Failed`路径，仍未接active formal/uaccess，故只完成B3b1b机制出口。

**Decision（2026-08-31，B3b2 Receive stack profile纠正）**：64-bit布局下
`PreparedBoundedReceive<4,5,32>`在把不可由drainable audit capsule替代的live Invocation provenance固化后为
17368B；它已经内含唯一400B encoded envelope，不能再把另一份临时数组算作“方便实现”。与3728B future
publication proof和128B current-range permit同时存活时，源码组合live-set为21224B，因此formal production的
per-Thread kernel stack统一为32KiB、最宽IPC token ceiling为24KiB并保留8KiB调用余量；legacy runtime可在C7
前暂留16KiB，但不形成可选ABI或后向兼容承诺。32个formal Thread stack与独立idle stack合计使当时kernel
resident image增加540672B（132页），D126独立64KiB bootstrap stack与machine manifest不因此改变。

后续exact release artifact已否定“扩大stack即可且不需要in-place scratch”的推论：production
`preflight_formal_active_mm_receive`为54,144-byte frame，完整路径58,256 bytes，根因是prepare临时、outer
return、revalidate duplicate与commit result重复驻栈。正式修正是同一`FormalRuntimeStorage`内独立、可清理的
`FormalMmReceiveScratch`：IPC token/future proof/commit staging从producer起direct-out/in-place，revalidate
逐项重查原token而不重建；precommit错误先abort并清槽再回复，commit后清槽再回复。它不是authority、journal或
长期phase，且不能复用fail-stop terminal scratch；current-range permit保持真实栈lifetime，不做伪`'static`
存储。代码常量、host token门或单函数`.stack_sizes`只能作为输入，最终仍必须重建ELF/root image，证明所有
source-stack路径不超过24KiB、保留8KiB，并重新核对`16MiB slot - 4KiB header` bundle上限。在该in-place
producer/revalidate/commit与artifact gate完成以前，Receive仍是P0关闭项。

**Progress（2026-08-31，B3b2a core prepared seams）**：direct Start现由
`PreparedInvokeStart`联合持有既有caller-Invocation与Endpoint enqueue token，在任何FIFO/audit/handle/
readiness effect前固定caller table snapshot、SameProcess/Distinct无别名拓扑、distinct peer table snapshot、
Endpoint route/epoch/revocation和canonical request/context；future-wake preflight失败可完整abort invisible create，
commit的实际WakeBatch必须与preview全等。同slot异generation明确返回`StalePermit`。zero-attachment
`PreparedTakeResult`在copyout前只固定exact capability/grant/revocation/table/result与canonical envelope，
abort不消费one-shot result，commit重验全部事实后才推进`result_taken`；attachment-bearing result保持关闭。
`PreparedInvocationClose`只释放观察权，不把grant过期/撤销当成不可关闭，也不形成第二个result消费入口：当前表
最后observer仍有任意未领取terminal result时零effect拒绝。这里的observer计数只在B3b2a封闭策略下成立；
active formal必须继续禁止Invocation attachment/跨表迁移，并由一次`live_tables_mut`把distinct peer table与
`route.provider`的Process ownership绑定，core本身不得从裸HandleTable声称该证明。独立验收为kernel host
653 tests、真实RV64 lib cross check、三个token均小于16KiB且临时target已清理。该出口仍只是core seam；
在Start/Receive/Reply/Wait/TakeResult/Close进入真实`formal_runtime_dispatch_rust`前不得宣称B3b2a完成。

SYSTEM MM binary已经有真实provider loop，B3b的第一处断点在kernel active route；但真实首次
`SystemMemory::Reserve`进入MM后还会先执行`MemoryControl::Observe`，缺少投影时继续执行`Project`，而block/rng
拿到reservation后又立即进入`Device::MapMmio`。这些MemoryControl/Device路径属于B3c，因而B3b2不能把IPC
transport闭环写成真实MM业务成功。B3b2按三个小出口推进：B3b2a以block或rng启动代码使用的canonical
`SystemMemory::Reserve`（operation 1）请求形态，经exact active-generation/formal provider测试投影返回canonical
`Reserved`，闭合zero-request-attachment、zero-result-attachment的Start/Receive/Reply/Wait/TakeResult/Close。
该投影只证明正式dispatcher与同一policy/handle graph上的IPC传输，不得伪造MM registry、root Ready或production
business receipt；它只能存在于exact generation的host/formal fixture，不能在production `memory-manager` binary
增加按构建模式或隐藏operation分流的假业务分支。也不得为了测试让raw-store额外制造一笔无业务用途的reservation。
B3b2b再开放raw-store/entropy已经使用的`AcquireBulkBufferWindow`（SystemMemory operation 4）result-
attachment交付，证明provider的Buffer exact-delegate、caller TakeResult与Invocation/descriptor Close完整收尾。
B3b2c只把MM内部现有的SnapshotControlBuffer、MemoryControl operation 6和Buffer Close接入同一active formal
dispatcher并做连续性回归；op6是op4服务实现的受信中段，不表示endpoint链已经闭合，也不在IPC层复制bulk
语义。由于raw-store实际启动仍依赖block Ready，这一attachment路径可先由exact active-generation host/formal
fixture证明，最终production可达性由B3c之后的B3d QEMU全链证明。

**Decision（2026-08-31，B3b2b exact op4 result custody）**：不放宽 generic `ObjectAccess`，不新增
bulk-result authority、journal、phase或HandleType。Reply outer gate使用短生命 exact projection，仅对白名单
Buffer source放行既有`prepare_reply_attempt -> commit_reply_preterminal -> commit_reply_terminal`事务；
source descriptor只允许全零收窄字段的`DelegateExact`，source留在SYSTEM MM table，child depth固定
`1 -> 0`。校验必须分开绑定三组身份：SYSTEM MM控制面Reply route、raw-store/Entropy owner request/profile、
以及`BulkBufferBinding`中的block/rng数据面route；`BulkBufferBinding.provider`绝不是SYSTEM MM。
TakeResult扩展既有`PreparedTakeResult`，先预览将发布的exact raw handles并完成revision 0/body copy，再提交
attachment delivery与`result_taken`，最后发布final revision；不允许复用先消费后copyout的generic convenience。
B3b2b的Reply revalidate必须检查第一次prepare留下的post-prepare table snapshots与同一组不可见result
reservations；不得像零附件B3b2a那样再次执行完整`prepare_reply_attempt`，否则会重复reserve/retain并形成
第二份无法与原token原子对账的staging。
B3b2b只开放raw-store/Entropy的op4 zero-request-attachment、exact-one-result-attachment transport；MM内部
SnapshotControlBuffer、op6和typed Buffer Close继续由B3b2c闭合，不能用host fixture冒充production业务可达。

**Progress（2026-08-31，B3b2b/B3b2c active-formal机制闭合）**：ordinary raw-store/Entropy caller的
operation 4请求现在沿B3b2a同一Invocation/Endpoint/Reply/Wait/Take/Close authority进入active formal路径；
SYSTEM MM的成功Reply只允许一个exact `DelegateExact` Buffer结果，控制descriptor不得别名source或另一
live MM bulk Buffer，source仍留在MM table，caller只取得收窄child。prepare/revalidate继续绑定同一
active generation、caller/provider blueprint与StartFact、MM控制面route、真实block/rng数据面route、sealed
bulk profile和`BulkBufferBinding`，不会把SYSTEM MM误当成数据面provider。MM内部的
`SnapshotControlBuffer -> MemoryControl operation 6 -> typed Buffer Close`也已进入同一个current-MM
dispatcher；operation 6只接受canonical MemoryControl handle/type并在MM尚未Ready时调用唯一
`ProductionRuntimeAuthority`，禁止转入legacy `proc`或第二个全局runtime。当前完整kernel为699 tests全绿，
stable RV64 `formal-c3` cross check通过。该进度只证明active-formal transport、result custody与MM内部
publication连续性；真实Reserve、driver Device初始化、Ready和QEMU可达仍由B3c/B3d负责。

**Decision（2026-08-31，Entropy SystemSecret bulk唯一例外）**：generic bulk owner继续只接受
`MemorySecurityClass::Ordinary`。唯一例外是机器策略批准的exact C3 Entropy source scratch：owner必须为
Entropy root、只直接依赖canonical rng root，mapping必须是anonymous/private/fully-mapped、exact一页、
RW+NX、`SystemSecret`，profile必须全等匹配canonical SOSENTSR client/queue/deadline/budget并采用
`WriteTransferred`。MemoryControl必须以sealed profile、live owner/provider blueprint及endpoint
interface/revision/opset重建provider mapping；fault publication与terminal还必须重查同一
`BulkBufferBinding`、resident claims和唯一attachment。ReadBorrowed、多页、错误role/root/route/opset或
任意投影漂移均在首个effect前拒绝。该例外不增加HandleType、ABI字段、长期phase或通用secret sharing。

B3b2a还必须先关闭zero-attachment `TakeResult`的copyout事务缝。当前host convenience会在返回
`TakeResultCommit`前提交object-level `result_taken`，不能由formal dispatcher在此之后才尝试uaccess。
正式路径固定为`PreparedTakeResult(exact capability/revocation/result/table snapshot/encoded envelope)` →
current-range permit写invalid revision与body → 不可失败提交result consumption → 发布revision与当前trap reply；
prepare/copy失败必须让结果仍可领取。随后只开放成功TakeResult之后的exact Invocation Close，并以短生命
snapshot证明不存在任何未领取result；即使零attachment，最后观察者也不得借Close代替TakeResult消费，更不得借
泛化meta Close绕过result custody。B3b2a因此只有在ordinary IPC WaitOne、
Start/Receive/Reply、zero-attachment TakeResult copyout和Close全部经过active formal入口后才闭合。
MM Endpoint Wait必须接受服务循环携带的exact observed sequence并交由WaitCore核对，不得把`expected`写死为0；
ordinary Invocation Wait遵守同一规则。真正需要阻塞且当前没有其它Ready Thread时，必须复用既有resumable
kernel-idle/timer边完成`Running -> Waiting -> idle`，不能把`WouldBlock`作为用户可见成功路径返回，也不能在
当前Thread的trap stack上自旋或WFI。

**Progress（2026-08-31，B3b2a通用active wait/idle前置）**：formal publication不再保存全局
`pending-resume`或idle origin；exact `WaitId`只存在于`Thread::Waiting(Some(id))`与`WaitCore`。Active MM/PM
的`WaitOne`保留调用方实际observed sequence；当无其它Ready Thread且`commit_wait`确实进入Waiting时，先前已
固定的current-AS→kernel-idle边提交Running→Waiting、清空current并进入独立resumable idle。timer/source终结
产生的完整`WakeBatch`必须整批预检、整批消费并全部发布Ready，随后才从“既有Ready ∪ 本批wake”按最低合法
slot选择一个Thread恢复Running；idle origin不享有恢复优先权，同deadline其余wake保持Ready。空batch只重新
arm，`next_deadline=None`只把timer置为MAX并继续WFI。pre-ready MM的`expected == 0`专用契约保持隔离。
独立验收为kernel host 656 tests与exact stable RV64 lib cross check；这只关闭B3b2a所需的通用阻塞/恢复前置。

**Progress（2026-08-31，B3b2a ordinary op1 Start与provenance/stack前置）**：block/rng当前Active root
现在可以从自身exact HandleTable取canonical MM client Endpoint，经MM Published route和双方kernel-owned
`SealedCaller`进入既有`prepare_invoke_start`；future wake publication拒绝时完整abort不可见transaction，成功时
caller InvocationHandle、continuation、Endpoint FIFO/audit与完整WakeBatch一次提交。该入口只接受
`ReserveDeviceLayout` operation 1、Start、inline2、NoBulk、零descriptor/attachment，并拒绝payload自报身份、
非MM provider及generation/epoch/package/workspace/interface/opset漂移。`LiveInvocation`另行保留创建时的
`InvocationAuditBinding`，因此terminal audit capsule被收走以后，后续Wait/Take/Close仍能从同一个live对象证明
provider/interface/policy/mode provenance；getter只在crate内可见，不形成新authority。formal的32KiB Thread/idle
stack、24KiB IPC live-set和8KiB余量已成为编译期硬门，当前组合live-set为21224B。host 661 tests与exact stable
RV64 `formal-c3` cross check均通过。该提交点仍只接通caller Start：Receive/Reply/Invocation Wait/TakeResult/Close
尚未全部进入active formal dispatcher，因此当时的B3b2a仍未完成。

**Progress（2026-08-31，B3b2a ordinary Invocation Wait）**：block/rng当前Active root现在可以对同一
canonical MM operation 1 Invocation执行`WaitOne(INVOCATION_TERMINAL)`。入口保留调用者提交的observed
sequence并原样交给WaitCore，不把fresh handle常见的`expected == 0`写成ABI限制；它在WaitSource注册前固定并在
commit机械重验current Process/Thread/SATP/frame/stack、active generation、双方`StartFact`与
`SealedCaller`、caller/provider HandleTable snapshot、exact Invocation capability、MM Endpoint
publication/epoch/route，以及live Invocation的reply/context/audit/request/policy/NoBulk事实。立即terminal或
deadline只返回本次Wait结果，不取消Invocation；真正进入Waiting时则复用既有Ready选择或resumable kernel-idle
边，禁止自旋、返回伪成功或形成全局pending-resume。prepared token为2168B，不进入Receive的24KiB组合门；
ordinary-wait四项host对抗测试与独立exact stable RV64 `formal-c3` cross check通过。该提交点的
Receive/Reply、zero-attachment TakeResult copyout和typed Close仍未全部接入，因此当时的B3b2a仍未闭合。

**Progress（2026-08-31，B3b2a ordinary TakeResult与typed Close）**：block/rng当前Active root现已在
active formal入口取得zero-attachment Invocation结果。TakeResult先从同一live Invocation重新证明current
execution、exact HandleTable snapshot/capability、active generation、canonical MM route及
reply/context/audit/request/policy/NoBulk事实，再以结果的exact encoded length取得单一写permit；同一prepared
buffer按`revision=0 -> body -> commit_take_result -> final revision`发布，所有commit前失败均abort而保留结果，
final revision失败则fail-stop，禁止把已经消费的结果伪装成未领取。Invocation的meta Close也在generic Close前
被typed路径截获，只能调用`prepare/commit_invocation_close`；Pending Close仍不取消调用，terminal且最后一个
observer的未领取结果不得借Close丢弃。聚焦host测试、带64MiB测试线程栈的kernel 669 tests与exact stable
RV64 `formal-c3` cross check均通过。专用uaccess fault-injection harness作为测试强化后置，不为其引入production
分支；该提交点的 Receive/Reply 仍是 B3b2a 剩余的唯一 active-formal transport 缺口，因此当时本阶段尚未闭合。

**Progress（2026-08-31，B3b2a active-formal Receive/Reply 闭合）**：current MM 现在也已进入同一
`formal_runtime_dispatch_rust` 纵切面。`Endpoint::Receive` 只接受 canonical MM endpoint 的 bounded
Receive，请求信封必须由 kernel-owned live Invocation 重新解码并与 active generation、current MM route、
caller `StartFact`/`SealedCaller`、BootRoot blueprint/receipt 对齐；若本次交付存在 envelope copyout，则先以
exact user-range permit 完成 `revision=0 -> body` 预写，再在同一 current HandleTable snapshot 上机械重验并一次
commit FIFO pop、ReplyHandle publish、Received fact 与 future wake batch，最后写入 final revision。`Reply::Commit`
则只接受 zero-result-attachment 的 typed Reply handle，provider status 继续单真源地来自 decoded deadline
ticks，transport status 仍由 IPC terminal 决定并直接作为 trap 返回值；future wake 预检失败、current MM/caller
身份漂移、route/policy 漂移、table snapshot 漂移或 precommit copyout 失败都只会 abort，不会留下半提交状态。
新增 dispatcher route tests 已把 Receive/Reply 的顺序与唯一入口钉死；focused host tests验证了 Receive/Reply
exact shape 与 transport/provider status 解码分离。另一个 kernel-owned canonical op1 fixture 在同一
`IpcAuthority`/policy/handle graph 上真实执行
`Start -> bounded Receive -> Reply(Success/Reserved) -> terminal Wait -> prepared TakeResult -> typed decode -> Close`，
没有生产测试分支、MM registry或业务receipt；带64MiB测试线程栈的kernel 676 tests与独立 exact stable RV64
`sos-kernel --lib --features formal-c3` cross check 均通过。
至此 B3b2a 的 zero-request-attachment、zero-result-attachment op1 transport seam 正式闭合；下一出口转为
B3b2b 的 op4 one-`DelegateExact` result attachment，以及 B3b2c 的 SnapshotControlBuffer、MM op6 与 typed
Buffer Close continuity。

ordinary WaitOne的deadline只终结本次wait，不取消或伪造Invocation terminal。当前formal idle timer只汇总
WaitCore deadline；Invocation自身deadline的production driver仍按`ipc.md`既有债务单独接线，并与同一terminal
readiness/WakeBatch事务闭合。B3b2a的canonical provider立即回复路径不以此伪造完成，也不把deadline driver扩张
混入ordinary Wait切片。

Device layout的Project/Cancel/Observe/Acknowledge、`AcquirePinnedDmaWindow`、MMIO/DMA/interrupt仍全部属于
B3c；其中Observe/Project是现实MM首次Reserve的前置依赖，不是可被B3b2测试投影代签的后续优化。若B3b2只证明
业务拒绝回复，或没有至少一次canonical transport-success + provider-success，以及B3b2b要求的result attachment
delivery/take/close机制闭环，只能记为部分IPC路径可达，不能宣称B3b完成；即使这些机制门全部通过，也只能宣称
active-formal IPC闭环，真实MM Reserve、driver Ready与generation可达性仍分别由B3c/B3d验收。

B3c只开放exact C3 block/rng profile已授权的Device路径：MM预留并绑定的MMIO、pinned DMA
window、`MapMmio`/`BindDma`、device WaitSource与exact readiness-sequence interrupt ack。这些是两个driver
到Ready且raw-store能真实读块的P0；可后置的是多设备发现、通用用户驱动分配、更多queue与完整
workspace数据面，不是这条exact VirtIO路径本身。B3d最后以真实test BootGeneration/QEMU证明
`PM→MM→{block,rng}→{raw,entropy}`可达：PM等raw先选MM，MM endpoint wait再选block，ordinary
Ready唤醒exact PM WaitId，后续provider wait使Ready PM最终获得CPU。B3a–B3c只有host/schema证据不得
宣称exact-six runtime完成；Package Store、catalog/assembler、normal workspace与泛化设备数据面仍属后续里程碑。

**Decision（2026-08-31，B3c按唯一owner拆成五个原子切片）**：B3c不新增Native `UnbindDma`、通用
Device dispatcher、第二套PLIC/Device authority或物理身份ABI。formal路径只能使用
`FORMAL_RUNTIME_STORAGE.runtime`中的唯一`ProductionRuntimeAuthority`；SoS继续持有现有
`DeviceGenerationOwner`，HiveBase继续持有现有`PLATFORM_AUTHORITY`与`BOOT_PRIVATE_HANDOFF_OWNER`，
physical IRQ、PLIC source、HPA和private claim tuple永不进入VU ABI。实施和验收顺序固定如下：

1. **B3c-1，MM layout与pinned DMA route**：只接current MM的canonical MemoryControl op1
   `Project`、op3 `Observe`和op5 `PublishPinnedDmaWindow`。layout走联合ledger/lifecycle/current
   HandleTable/object/MemoryControl的唯一短事务；op5复用既有DMA production composite。证明
   Observe-absent→Project→Observe同一projection，以及错误root/generation/profile/Device/deadline/rights
   零副作用；禁止调用`crate::proc::dispatch_current_memory_control`或legacy runtime global。
2. **B3c-2，driver descriptor与Device初始化**：仅为exact active block/rng开放所需的
   `ProcessSelf::SnapshotControlBuffer`、typed Buffer Close、Device `MapMmio`/`BindDma`，并仅为block开放
   `DescribeBlockNamespace`。唯一production composite必须联合current StartFact、caller HandleTable、
   ObjectAuthority与live DeviceGenerationOwner；descriptor snapshot→Device call→typed close必须连续，
   不泛化给ordinary VU，也不开放VU侧DMA teardown。本项只有在ordinary block/rng还能通过同一个MM
   Endpoint发起exact `AcquirePinnedDmaWindow`、MM以一个`DelegateExact`结果attachment返回op5已发布的
   exact DmaWindow Buffer、caller可据此成功进入`BindDma`后才算闭合；MM op5本身可达不能替代这段
   request/reply transport证据。
3. **B3c-3，ordinary Device WaitOne**：仅接受exact block/rng Device handle；interest mask只能是
   `InterruptPending|Terminal`这两个bit的任意非空子集（包括二者组合），并要求canonical observed
   sequence/deadline。通过现有ObjectAuthority解析唯一Device WaitSource；Invocation wait与Device wait
   各自持有一个短生命prepared token，不合并成新的通用union，也不新增wait状态机。在修改WaitCore前完成
   scheduler/idle/future-publication整批预检，分别证明immediate、blocked、deadline、terminal及错误
   sequence/right/root的零副作用。
4. **B3c-4，HiveBase QEMU PLIC与VSEIP**：只从Frozen D121 inventory导出QEMU PLIC controller、
   decision-hart S context及block/rng source绑定；HS physical SEIP执行claim+mask、记录现有平台claim并注入
   VSEIP，private function 22/23只读取/完成同一个exact tuple且可精确幂等重试。`hideleg`只新增VSEIP，
   physical SEIP保留在HS；设备仍assert、未知status或身份漂移时不得complete/unmask。
5. **B3c-5，VS external trap publication与Device Ack**：formal trap只新增exact supervisor external
   interrupt。VSEIP按level持续到旧claim完成；普通entry先清`sie`，active restore/idle只从唯一Device pending
   fact动态导出VS SEIE，idle再按WaitCore deadline决定STIE，禁止pending且无target/deadline时进入无进展WFI。
   claim→Device readiness→WakeBatch必须先联合预演、再由FormalPublicationState整批预检、最后不可失败提交。
   active cause9不推进`sepc`、不写reply、不阻塞或抢占current。VU `AcknowledgeInterrupt`使用Wait结果中的同一
   sequence，经private function 23完成物理claim后才清readiness；stale ack、future-wake漂移或回复丢失均不
   得造成半提交。

B3c-1至B3c-3完成时只能称“formal Device调用面闭合”；B3c-4与B3c-5完成后才称exact block/rng Device
happy path production-reachable。即使五片全绿，仍必须由B3d的外部key-backed raw slot、signed bundle和真实
QEMU test BootGeneration证明六根启动，不能把host fixture或源码门冒充阶段出口。B3e普通root失败收口继续
后置，不混入happy-path切片。

**Decision（2026-09-01，B3d 独立 formal raw-slot QEMU harness）**：B3d不再增加bundle/profile/raw-image
producer，也不修改旧`run.sh`的VERIFY/NORMAL、loader、FAT或guest-rotation语义。新增的薄harness只消费
外部boot signing key已经生成并回读认证的`formal-c3.raw`，以RustSBI加载`boot-formal-c3`，让live QEMU DTB
经正式`start_formal_with_dtb -> raw_boot -> BootPrivateHandoff -> sos-kernel-formal-c3`调用图进入系统。
QEMU M1保持单hart、256 MiB与modern virtio-mmio；第一个transport必须是承载signed raw slot的virtio-blk
并匹配machine profile的`0x1000_1000/irq1`，第二个必须是virtio-rng并匹配`0x1000_2000/irq2`。禁止使用
`-device loader`把kernel/root bytes旁路塞进固定HPA，也禁止缺设备时临时放宽D121 inventory digest。

harness的正向证据至少分两级：HiveBase在authenticated source、private owner安装完成后、进入formal kernel
以前输出一个稳定stage锚点；SoS在formal bootstrap后输出BootGeneration resident/source-close、PM-first、
MM Ready和后续exact-six DAG实际到达的稳定线性点。串口锚点只是测试观察，不成为boot authority或成功
receipt；timeout、任一failure stage、DTB/profile漂移或未到达声明终点均必须非零退出。B3c尚未使六根全部
可达时，B3d只能按真实最后线性点分段声明，不能用“QEMU进程仍运行”冒充exact-six完成。临时raw、DTB与
target目录必须使用独立有界路径并在验收后清理。

**Progress（2026-08-31，B3c-1 MM layout/pinned-DMA formal route）**：current Active MM现在可从
canonical MemoryControl handle进入op1 Project、op3 Observe及op5 PublishPinnedDmaWindow；三者都要求
`!MmArmed`、exact HandleType、current execution对应的StartFact/HandleTable，并直接使用同一
`ProductionRuntimeAuthority`。op1/op3进入新的crate-private layout composite，且composite在投影任何
runtime field前再次只允许这两个operation；Cancel/Acknowledge既不能从formal arm进入，也不能直接借
composite旁路。op5复用既有DMA composite，op6保持独立且四条路径均禁止legacy `proc`/global runtime。
行为证据覆盖合法runtime owner上的Cancel/Acknowledge零状态变化，以及
`Observe(absent) -> Project -> Observe(same reservation)`；当前完整kernel 702 tests与stable RV64
`formal-c3` cross check通过。这里只闭合MM的layout/DMA调用入口，尚未开放block/rng的Snapshot、Device
Map/Bind/Describe或中断，因此B3c整体仍未完成。

**Progress（2026-08-31，B3c-2a driver control/Describe）**：formal ordinary路径现在只把exact active
block/rng root映射到各自canonical `ProcessSelf`与`Device` handle；raw-store、entropy、PM与MM不能借
相同raw-handle形状进入该切片。MM专名的Snapshot/typed Buffer Close实现已机械改成root-neutral helper，
不保留兼容wrapper；ordinary driver路由按`root rebind -> uaccess preflight -> mutable current table
projection -> dispatch`固定顺序，避免在live `&mut HandleTable`期间经lifecycle回读同一publication parent。
Device侧当前只开放block的`DescribeBlockNamespace`：composite在投影runtime authority前拒绝其它Device
operation，随后再次核对exact root/canonical Device、live `DeviceGenerationOwner`与current table；rng
Describe按`OperationDenied`关闭。MapMmio、BindDma、Unmap、Ack与Device WaitOne仍不可达。root/op gate的
行为测试与既有Device Describe机制测试通过，完整kernel为705 tests；formal verification已完成host/release、
none-elf、ScriptOS RV64、formal roots与kernel artifact阶段，最终raw-image门因本地未提供
`SCRIPTOS_C3_BOOT_SIGNING_KEY`而按预期停止，不能据此宣称签名BootGeneration/QEMU闭环。

**Progress（2026-08-31，B3c-2b Device Map/Bind route，部分完成）**：同一个formal Device composite现已
为exact block开放`MapMmio|BindDma|DescribeBlockNamespace`、为exact rng开放`MapMmio|BindDma`；Unmap、
Ack、unknown operation及raw/entropy/PM/MM均在runtime field投影前拒绝。composite按
`operation preguard -> current driver root rebind -> canonical Device -> trusted clock -> disjoint runtime fields`
进入唯一live `DeviceGenerationOwner::dispatch_mmio`，没有复制MMIO/DMA规则、第二owner或legacy旁路；完整
kernel 705 tests与stable RV64 `formal-c3` cross check通过。对抗性审阅同时确认这还不能称driver BindDma
闭环：block/rng真实启动在Bind前必须调用MM `AcquirePinnedDmaWindow`，但ordinary→MM当前仍只接受
`ReserveDeviceLayout`，MM active reply也仍拒绝PinnedDmaWindow结果。B3c-2剩余P0固定为一个独立transport
小片：开放block/rng的exact第二个MM operation与canonical profile，核对op5发布事实和DmaWindow
receipt，以one-`DelegateExact`结果attachment返回同一Buffer，并补BindDma请求边界的成功、错误
descriptor/rights/direction与replay行为测试；完成前不进入B3c-3的完成判定，也不宣称driver初始化可用。

**Progress（2026-09-01，B3c-2c pinned-DMA transport闭合，B3c-2完成）**：ordinary block/rng现在只能按
各自BootGeneration中封存的canonical DMA profile请求MM `AcquirePinnedDmaWindow`；raw-store/entropy仍只
允许bulk window，PM/MM及错误root/profile不能借同一operation进入。MM reply从active pre-ready root、
MemoryControl profile、Device binding、boot-owned MappingRecord、resident page facts与既有live
`PinnedDmaBufferReceipt`重建同一个DmaWindow，只接受一个requested bounds全零的`DelegateExact` attachment，
因此把exact Buffer授权委托给caller而保留MM source handle；TakeResult继续沿现有IPC delivery事务完成，
没有专用旁路或第二个transfer owner。`BindDma`把非零`binding_key`纳入pin use与Device attachment身份，
exact replay重新核对caller/custody/Device/lease/pin/window/direction/backing后返回原结果，不mint新operation、
不再调用HiveBase。若generation owner仍持有未决`Binding` journal，dispatcher会在任何本地mutation以前从
live pin与同一个`PreparedDma` attachment重建saved mapping operation并与transport tuple全等比较；new pin、
wrong key/window/direction/device/caller、缺失或漂移attachment均保留旧owner，且operation floor与gateway
调用计数不变。独立验收通过kernel host 710/710及stable RV64 `sos-kernel-formal-c3 --features formal-c3`
cross check。B3c-2至此完成；Device WaitOne、physical interrupt、Ack与driver Ready仍分别属于B3c-3至B3c-5，
不能据此宣称完整driver初始化或QEMU外部中断已可用。

**Progress（2026-09-01，B3c-3 ordinary Device WaitOne闭合）**：formal ordinary `WaitControl`现在先按
target `HandleType`把Invocation与Device显式分流，其它类型不能落入任一路径；PM→MM permit与MM专用wait的
既有优先级不变。Device分支只接受exact active block/rng root各自的canonical Device handle，逐次绑定并在
WaitCore mutation前重验current execution、active generation、root materialization receipt、`StartFact`、
`SealedCaller`、HandleTable snapshot、capability/revocation、Device class/driver/lifecycle/workspace/address space
与唯一interrupt WaitSource。interest只能是`InterruptPending|Terminal`的非空子集；pending或组合观察继续要求
`DEVICE_CONTROL`，Terminal-only的`Rights::NONE`按现有typed resolver拒绝。可信时钟先于lifecycle、table、
source和scheduler读取判定epoch与`now >= deadline`，过期请求不分配WaitId或registration；未过期请求仍用同一
trap时间快照进入现有WaitCore，因此old/future expected都返回当时的current sequence/readiness，不制造第二套
wait状态。阻塞分支复用既有active switch或resumable-idle尾，Invocation与Device各自保留短生命prepared token，
只共享瞬时commit结果。独立验收通过kernel host 714/714及stable RV64 `sos-kernel-formal-c3 --features formal-c3`
cross check，临时target已清理。这里只闭合ordinary Device等待调用面；physical claim、VSEIP、future-wake
publication与Ack仍属于B3c-5。

**Progress（2026-09-01，B3c-4a frozen QEMU PLIC binding）**：HiveBase现已从同一个Frozen D121
inventory导出私有`VerifiedPlicBinding`，exact绑定QEMU PLIC compatible/MMIO、enabled CPU-local
interrupt-controller→decision hart→cause 9的唯一S-context ordinal、非零device source、device register
range与`resource_digest`；重复/缺失context、错误hart/cause/controller、priority/enable/threshold/claim或
VirtIO InterruptStatus寄存器越界均fail closed。`prepare_lease`把该解释复制进现有
`InterruptLeaseState`，后续claim/complete只消费route冻结副本，不再按source动态回查inventory，也没有
新增public ABI、owner或dispatcher。stable RV64 formal-boot check已通过；同文件host负测已经加入，但当前
hivebase lib test仍被`boot_block.rs`/`boot_store.rs`的既有无关编译错误挡住，故不能记为已执行。
该切片只闭合物理身份freeze，不包含CommitLease硬件activation、SEIP claim/mask、VSEIP或function 22/23
production可达性，B3c-4仍未完成。

**Progress（2026-09-01，B3c-4b1 PLIC route事务机制）**：带interrupt的lease已经不能再通过普通
`CommitLease`直接进入Live；它必须先用冻结的`VerifiedPlicBinding`完成route activation全量预检，随后在
同一decision-hart gate内按`priority=1 -> threshold=0 -> enable-bit RMW`提交硬件线性点，并立即把同一lease
推进为Live。第二个相同`(controller, S-context, source)` route、旧activation token、device status非零、
pending bit或已enable source都会在首个MMIO write前拒绝；同一acquire operation的Live replay只返回原grant，
不会重复写硬件。physical ingress同样先冻结全部候选并证明全局无旧pending claim、source唯一且next sequence
可表示；PLIC claim为零不产生本地事实，非零claim后的mask与authority落账尾部不可返回普通错误，全authority
同时只允许一个pending physical claim。completion先证明exact Delivered tuple、source仍masked且VirtIO
InterruptStatus为零，再完成PLIC并RMW恢复source；同一tuple只完成一次，still-asserted时保留pending+masked。
generic AbortLease也已拒绝任何Live interrupt route，防止source仍enable时丢失authority。独立RV64
formal-boot check通过；host lib-test仍受仓库既有host/RISC-V test运行条件限制，当前测试代码不是已执行的
production证据。B3c-4b2必须在同一`device.rs`模块实现真实volatile backend，或只给
`PreparedInterruptClaim`提供只读、零分配的crate-private安全投影；unknown source只能由该消费路径进入
fail-stop，不能由backend伪造任意`ClaimedInterruptRoute`。hardware enable到authority Live之间还必须保持
decision-hart不可重入、HS nested external interrupt关闭。真实PLIC MMIO、HS SEIP claim/mask、SIE/HVIP、
formal trap和function 22/23仍未接线，因此B3c-4仍未完成。

**Progress（2026-09-01，B3c-4b2 HS external-interrupt production闭合，B3c-4完成）**：formal raw-slot
artifact现在只经installed `BootPrivateHandoffOwner`、exact workspace/HGATP/decision-hart provenance和同一
Frozen D121 authority进入真实QEMU PLIC路径。带interrupt的`CommitLease`使用volatile backend提交
`priority=1 -> threshold=0 -> source-enable RMW`；physical SEIP在读取claim register以前证明全部live route
共享同一controller/S-context/hart、全局没有旧pending且sequence可表示，非零claim以后不可失败地mask exact
source、关闭HS SEIE、记录同一claim并以bit-level RMW设置VSEIP。claim为0、无live route、旧pending下再次
进入physical SEIP以及unknown/重复source均fail closed，其中旧pending不会二次读取claim。private function
22/23已经通过同一个formal owner接到production backend：fn22把Claimed推进为Delivered且丢回复重读同一tuple；
fn23先验证Delivered tuple、source仍masked、HS SEIE仍关闭且VirtIO InterruptStatus为0，再按`PLIC complete ->
authority pending=None/last_completed -> source reenable/SEIE reopen/VSEIP clear`提交不可失败尾，相同tuple replay不
重复访问硬件。formal HS CSR边界精确写`hideleg=VSTIP|VSEIP`、`sie=STIE|SEIE`、`hcounteren=TM`，physical
SEIP bit9不委派；HVIP只对VSTIP/VSEIP做RMW。独立stable RV64 `hivebase --features formal-boot` cross check与
scoped diff gate通过，临时target已清理；host lib-test仍受仓库既有RISC-V-only `sbi-rt`条件限制。B3c-4至此只
证明HS物理闭环，VS `interrupt|9` trap、Device pending/WaitCore/future-wake联合publication以及Native Ack后的
不可失败本地尾仍属于B3c-5，完成前不得宣称driver可观察external interrupt。

**Progress（2026-09-01，B3c-5 VS external publication/Ack闭合，B3c完成）**：formal normal trap entry
在进入Rust以前先清`sie`，active restore与resumable idle只从唯一Device pending事实动态投影SEIE，idle另加
STIE；pending且没有Ready target/有限deadline时直接fail-stop，不进入无进展WFI。external cause只接受
`interrupt|9 + stval=0`。fn22取得的claim先与Device/WaitSource做只读preflight，再由
`FormalPublicationState`预演完整future-wake batch和idle canonical target；不可失败尾按Device pending、
WaitCore readiness、scheduler wake、owner read-journal closure固定顺序提交。active VU保持原frame、`sepc`和
Running current，不生成Native reply或隐式抢占。Ack只接受exact driver/HandleTable/Device binding与pending
sequence；已发布claim的终结不依赖过期Control grant，fn23物理完成成功后才由move-only local token清Device/
Wait readiness。completion journal关闭以前强制fn22不会访问transport，关闭后才允许N+1；回复丢失、stale
sequence与local replay均有host interleaving证据。绕过scheduler future-wake的旧whole-tail helper只在测试编译，
production只保留`preflight -> formal scheduler tail -> journal closure`。独立验收为kernel host 719/719及
nightly custom-target RV64 release check通过，临时target已清理。至此B3c只证明exact block/rng Device happy-path
调用图production-reachable；外部签名raw slot、live DTB与真实QEMU interrupt仍必须由B3d证明。

**Progress（2026-09-01，B3d stage-only harness checkpoint）**：新增独立
`crates/boot/verify-formal-c3-qemu.sh`，只消费调用方提供的`SCRIPTOS_C3_RAW_IMAGE`，不生成key/raw、不调用旧
`run.sh`或formal build verifier。它以RustSBI和`boot-formal-c3`启动单hart/256 MiB QEMU，显式把raw-slot
virtio-blk绑定到`virtio-mmio-bus.0`、virtio-rng绑定到`virtio-mmio-bus.1`；QEMU 11 live DTB独立对账为
`0x1000_1000/irq1`与`0x1000_2000/irq2`。HiveBase只在authenticated source和private owner安装完成以后、
进入formal kernel以前输出一个不参与authority/receipt/digest的稳定观察锚点。harness对D121/D124 admission、
raw boot、early trap、formal kernel trap rejection、timeout与进程提前退出均非零失败，并只报告
`stage-only/pass`，不把该锚点冒充resident/source-close、PM-first、MM Ready或exact-six完成。shell/fake-QEMU
分支证据与live-DTB设备位置已通过。固定RustSBI已由受锁定的commit/patch/Cargo.lock/toolchain重建并通过预期SHA-256，构建源码与缓存已清理、
只保留验证后的binary；当前仍缺机器测试信任根对应的外部boot signing key及由它生成的signed raw image，
因此尚未产生真实QEMU运行证据，B3d仍未完成。下一步必须先由正式build链生成并回读认证signed raw，再运行
该harness；SoS侧后续线性点只能按真实已可达阶段逐项增加，不能预写六根成功锚点。

在happy-path B3d后另列B3e闭合ordinary SYSTEM root terminal edge：block/rng/raw/entropy的
`BootRootReadyFailed`、`ProcessExitDeclare`与同步fatal不能复用当前“全局wait registration必须为零”的
PM-first terminal preflight。第一条线性边必须在不丢失PM已注册child-permit WaitId的前提下，联合提交
required-root D90/fault-domain freeze、generation Unhealthy/terminal permit readiness、current root冻结，
并把该provider的全部Endpoint一次从`Unpublished|Published`推进到`Closing`、销毁receive WaitSource但保留
death-journal/FIFO reference。它必须先按“退出进程wait freeze → root-index递增的StartPermit Terminal →
Endpoint ObjectRef递增的source destroy”模拟唯一future wait-event batch；同一WaitMany同时命中多个source时只按
该canonical顺序赢得一次结果。Formal publication随后对exact batch、排除退出Process后的successor/idle和
AddressSpace switch做完全部只读预检，mutation以后只允许不可失败提交并断言实际WakeBatch全等。普通调度规则
以退出Thread的原slot作为只读current-relative扫描锚点，排除退出Process后从下一slot起回绕选择首个
合法Ready Thread；没有候选才进入可恢复idle。这里不增加PM优先级、PM专用handoff或第二个scheduler cursor。

这里的`Closing`不是“全部IPC已经回收”。任意provider可持有多个带bulk的Pending Invocation，而它们会竞争
AddressSpace mutation lease；禁止在退出trap中构造一个无界、无法重试的全量清扫事务。第二层仍复用D90既定
有界进度：PM/内核reclaim coordinator令exact Process进入`Reclaiming`后，每个短事务至多终结一份Pending
Invocation，并分别在首个mapping/custody effect前构造包含其terminal source的future batch；全部Pending、
BorrowScope和bulk journal关闭以后，最后一个短事务才drain retained FIFO、推进Endpoint `Dead`并铸造
`IpcReclaimReceipt`。每次progress产生的WakeBatch都必须先预演再交付scheduler，不能等final receipt再合并，
也不能把“Endpoint已Closing”冒充D90 finalize完成。B3e前可验收exact-six成功路径，但不得宣称ordinary root
失败可恢复或C3 production robust。

B3e的state primitive仍按两个绿色切片收口，不把typed child release或bounded Invocation reclaim混进
termination authority。formal dispatcher拆分本身不进入该state primitive，但它是所有formal trap都必须
先经过的P0 artifact前置门，不能被留在B3e之外继续超出Thread stack。切片A先把ordinary root的D130 freeze
改为直接复用`PreparedD90ExitFreeze`，并增加
BootRoot-aware exact start-identity admission；ledger termination拆成不接触WaitCore的state-only token/commit。
Active中的首次失败把未启动StartPermit投影为root-index有序的`WaitEvent::PublishReadiness(Terminal)`；
already-Unhealthy或exact replay不得再次发布，也不得以空事件跳过核对，而要投影为同序的只读
`ObserveTerminalSnapshot`要求。观察只接受当前source已经是exact Terminal sequence/level；任一source仍Live、
level不同或残留active registration都说明ledger与WaitCore撕裂，必须在首个mutation前fail closed，不能借重试
顺手修复。当前generic `ObjectAccess`不能释放
Endpoint/Invocation/Reply child staging，因此ordinary root的prepared D90若含非零child abort closure，必须在
首个mutation前返回`UnsupportedOperation`；完整typed child router另列独立债务。切片B再由`boot_start`组合
D90 freeze、ledger state token、IPC provider-closing token和`preflight_wait_event_batch_after_freeze`，固定提交
顺序为“lifecycle/fault freeze -> Endpoint metadata Closing -> canonical WaitEvent batch -> ledger termination”，
第一步以后不得出现任何可恢复失败。

**Audit correction（2026-09-01，formal runtime stack是B3e前置P0）**：exact RV64 release
`.stack_sizes`证明旧`formal_runtime_dispatch_rust`单frame为157,360 bytes，远超formal每Thread与idle
stack的32KiB；旧ordinary terminal还分别有19,792-byte preflight frame、12,720-byte publication tail、
15,936-byte lifecycle D90 commit与8,928-byte future-wake commit。host test通过不能覆盖该artifact失败。
因此先把共同dispatcher收为只做route/cause/decode的小入口，并按terminal、MM/ordinary/PM capability、
Yield、Wait与Ready继续拆成`#[inline(never)] -> !` handler；每条release可达路径都必须有独立frame和exact
call-target证据，不能把单函数`.stack_sizes`冒充整条call depth。

**Progress（2026-09-01，dispatcher S1 checkpoint）**：共同入口已拆到1,296-byte release frame，host
kernel 794/794；MM basic、PM、Yield与route selector也已经分离。该checkpoint仍不是stack-safe出口：exact
artifact同时测得MM Receive production preflight路径58,256 bytes、ordinary capability handler 29,376 bytes、
MM Reply handler 24,272 bytes、Wait 13,808 bytes与BootRootReady 12,336 bytes。前两项确定越过32KiB，
MM Reply与后两项还缺真实call-depth/8KiB reserve证明。因此下一步先按OperationId继续拆ordinary/MM
Reply/Wait/Ready，并为MM Receive提供可回滚、非terminal的operation-local in-place scratch；不能复用下述
fail-stop terminal scratch，也不能提高stack ceiling掩盖aggregate复制。

**Progress（2026-09-01，S1b active MM Receive scratch）**：active MM Receive现已改为独立的
non-authority same-trap scratch，formal path不再复制第二份`PreparedBoundedReceive`，而是对原始token做
原位重验证，并把prepared receive、future wake与compact outcome直接写入kernel-private scratch后再提交；
所有可恢复出口都在reply前清空scratch。host `cargo test -p sos-kernel --lib` 已达795/795。exact RV64 release
`.stack_sizes` 当前测得 `formal_runtime_dispatch_rust` 1,296 bytes、`formal_mm_receive_path` 416 bytes、
`preflight_formal_active_mm_receive_into` 1,232 bytes、`prepare_bounded_receive_into` 7,776 bytes、
`preflight_publish_readiness_batch_into` 1,296 bytes；保守直达preflight路径合计12,016 bytes，已回到32KiB
thread stack与24KiB token ceiling/8KiB reserve可接受区间。该收口仅覆盖MM Receive这一路；ordinary
capability、MM Reply、Wait、Ready与B3d签名raw image仍各自保持未完成状态。

**Progress（2026-09-01，S1c ordinary capability classifier）**：ordinary capability现已按
`(OperationId, HandleType)`拆成八个独立`#[inline(never)] -> !` leaf；classifier release frame由29,376
bytes降至96 bytes。这里的HandleType不是栈优化附带条件，而是接口域安全边界：Clock Now、Process Snapshot
与MM Reserve均复用`OperationId(1)`，MM Start必须只接Endpoint、Clock Now只接Clock、Process操作只接
Process，禁止仅凭operation值把不同接口的调用误路由。exact RV64 release当前测得MM Start leaf 21,120
bytes、其直接preflight callee 5,136 bytes，保守live path为26,256 bytes，仍超过24KiB token ceiling并侵占
8KiB reserve；因此classifier与接口域分派已闭合，但ordinary MM Start仍是独立P0，下一步只对该leaf采用
route-local direct-out/in-place scratch。TakeResult 5,744 bytes、Invocation Close 4,864 bytes、Snapshot
512 bytes、Buffer Close 368 bytes、Clock/Describe/Device各96 bytes已经脱离union frame；仍须保留最终
call-depth门，不能仅凭单frame把这些leaf写成整个S1完成。

**Progress（2026-09-01，S1d ordinary MM Start scratch）**：ordinary MM Start现已使用独立
`FormalMmStartScratch`，Start token、future-wake proof与既有`InvokeStartResult`均从producer起direct-out并
原位abort/commit；production旧by-value formal入口已删除。首个IPC mutation以前重新绑定current execution、
硬件trap事实、exact caller/provider HandleTable snapshot与拓扑，并由IPC core重查Endpoint route/revocation、
canonical request/context、reply binding及audit reservation；任一失败先abort unpublished Invocation并清槽。
成功顺序固定为“IPC Start commit -> 当前trap frame reply -> future-wake publication -> postcheck -> scratch
Empty -> restore”。host kernel现为799/799。exact RV64 release测得Start leaf 304 bytes、production preflight
1,792 bytes、core prepare 6,624 bytes、caller prepare 4,080 bytes，已知最宽direct preflight链为12,800 bytes；
commit侧leaf 304 bytes、production wrapper 496 bytes、core commit 4,048 bytes、Endpoint readiness/FIFO commit
5,344 bytes，已知链为10,192 bytes，均低于24KiB ceiling并保留至少8KiB余量。formal ABI/ELF/debt门已通过，
全脚本仍只在外部缺失`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止；完整自动call-depth gate仍与其余S1
leaf一并保留，不能由本切片的手工已知链代签整个formal runtime。

**Progress（2026-09-01，S1e active MM Reply scratch）**：active MM Reply现已使用第四块独立的
`FormalMmReplyScratch`，既有prepared Reply token、可选future-wake proof与`ReplyCommit`从producer起
direct-out，并在同一trap内原位abort/commit；通用by-value入口只保留为薄wrapper。首个mutation以前重新绑定
current execution、硬件trap事实、provider/caller HandleTable snapshot、Reply capability/revocation、Endpoint、
Invocation readiness及MM delegated-result proof；任一可恢复失败都先撤销未发布result staging再清槽。成功顺序
固定为“result/request preterminal commit -> terminal与one-shot Reply消费 -> 当前MM trap frame -> future wakes ->
postcheck -> scratch Empty -> restore”。host kernel现为801/801。exact RV64 release测得Reply leaf 256 bytes、
production preflight 4,048 bytes、core prepare最大10,400 bytes、Invocation terminal-readiness preflight 2,640 bytes、
Wait readiness preflight 3,376 bytes，最宽已知preflight链为20,720 bytes；commit侧production wrapper 192 bytes、
core terminal commit 6,192 bytes、Invocation joint commit 3,008 bytes、terminal-state tail 3,424 bytes，连同leaf的
已知链为13,072 bytes。两者均低于24KiB token ceiling，并分别保留12,048 bytes与19,696 bytes的32KiB
Thread stack余量。formal ABI/ELF/debt门已通过，全脚本仍只在缺失外部
`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止；这些手工已知链不替代其余S1 leaf的最终自动call-depth gate。

**Decision（2026-09-01，S1f Wait先拆语义叶、再闭合原token）**：当前约950行的formal Wait handler把
zero-spec sleep、PM对MM permit的pre-Ready特例、ordinary Invocation/Device、MM pre-Ready/active Endpoint、
PM post-MM child permit与PM pre-Ready block permit的prepared/commit aggregate压在同一frame。S1f-A只按
`(FormalCurrentRoute, WaitOperation, HandleType/exact boot handle)`拆成八个独立`#[inline(never)] -> !` leaf，
删除无意义的ABI request重包装；`OrdinaryTerminalOnly`和`MmStartFailedPm`不得先进入active scheduler preflight。
这一切片不增加Wait scratch，因为WaitCore与Thread publication已经是WaitId、registration、result和saved frame的
唯一跨trap owner。拆分后必须分别测量preflight失败/Immediate、Waiting后切到Ready Thread、Waiting后进入
resumable idle三类exact RV64调用链；任一路径仍越过24KiB时，才允许给该单一路径增加仅
`Empty -> Writing -> Empty`的same-trap scratch，且必须在`commit_wait -> Waiting`以前清空。

**Progress（2026-09-01，S1f-A Wait语义叶checkpoint）**：formal Wait入口已收为96-byte的纯
route/operation/handle classifier，八个`#[inline(never)] -> !`叶分别承载zero-spec sleep、PM等待MM
permit、ordinary Invocation、ordinary Device、MM pre-Ready、MM active、PM active child与PM bootstrap
block事务；terminal-only route在任何scheduler/WaitCore preflight以前fail-stop，ABI request的无意义二次包装
已经删除。exact RV64 release测得各叶frame为2,432、128、5,856、4,112、944、2,432、2,432与
1,344 bytes；以汇编stack-domain boundary为终点的保守直接调用链最大值依次为18,688、16,384、
24,352、23,344、17,200、18,688、18,816与18,864 bytes。ordinary Invocation只比24KiB ceiling少
224 bytes，当前不为此预造scratch；S1f-B的direct-output/in-place原token闭合必须同时降低或至少由自动
call-depth门锁住该链，禁止把这224-byte偶然余量视为长期预算。

这一测量同时纠正了一个独立stack domain：`commit_wait -> Waiting`后源Thread经
`formal_resumable_idle_entry`放弃原栈，未来timer/device trap运行在kernel idle stack，因而不能把两段frame
简单相加；但该idle恢复域本身的已知链仍约46,240 bytes（`formal_resumable_idle_arm_rust` 1,216 +
`formal_resume_wait` 9,648 + `preflight_formal_resumable_wait_resume` 1,136 +
`validate_published_health_consistency` 21,744及其约12KiB嵌套一致性/digest尾段），真实越过32KiB idle
stack。S1f不得在此红门下宣称完成：下一独立切片必须按health/revalidation阶段拆叶或direct-output，不能提高
stack、复用same-trap Wait scratch或删减身份校验。host测试在显式16MiB host test-thread stack下801/801；
formal host/cross/ELF/debt门通过，完整脚本仍只在缺失外部`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。

**Progress（2026-09-01，S1f-A2-1 published-health借用/分叶）**：`BootGenerationBlueprint::root`
已经改为借用，`validate_published_health_consistency`从21,744-byte的按值聚合收为64-byte coordinator，
按header/source/mask、canonical root scan、PM retained handoff、MM retained、MM exact handoff/MemoryControl
digest与first-cause拆成顺序`#[inline(never)]`只读叶；Active、Unhealthy、PM StartFailed特殊形状及全部
拒绝条件保持不变。RV64中root scan为2,368 bytes、MM exact为864 bytes、MM handoff/digest叶为1,600
bytes，既有idle arm与resume链随之降到23,904与22,688 bytes。这关闭了32KiB idle stack硬溢出，但还不是
S1f-A2出口：当前完整published-health仍由target resume preflight在`WaitCore::expire_due`之后调用；下一步必须
在每次idle arm/trap、首个WaitCore或Device effect以前完成全局health校验，再以同一次interrupt-disabled
activation观察到的generation做selected target局部root/lifecycle/AS重绑定。观察值不是authority，不能跨WFI
缓存；Active与Unhealthy都必须保留，不能通过删掉Unhealthy cleanup恢复路径来降栈。

**Progress（2026-09-01，S1f-A2-2 resumable-idle健康线性化）**：每次resumable-idle arm与timer/
external trap现在都在`formal_boot_now`、`WaitCore::expire_due`、Device publication preflight/commit和任何
scheduler/AS mutation以前完成一次完整published-health校验；同一interrupt-disabled、single-owner activation
只携带观察到的`BootGenerationId`标量，spurious timer、external WouldBlock或重新进入WFI都会丢弃该观察值并在
下一次entry重新校验。wakeup选定target以后只重验generation/policy/phase与exact root/lifecycle/AS身份，不再把
全局拓扑扫描嵌套进prepared wake域；局部重绑定覆盖Process/Thread/AddressSpace、execution context/issuer、
launch operation、final layout seal、lifecycle epoch、ABI revision、start-commit sequence及尚未终结事实，
`initial_grant_digest`仍只是审计事实，不伪装成可与resident receipt比较的authority。Active、Unhealthy以及
canonical pre-Ready started root均保留，观察标量不得缓存、序列化或跨WFI使用。

exact RV64 release测得health coordinator/header/root/PM/MM-exact/MM-handoff叶分别为64/96/2,368/1,392/
864/1,600 bytes；`formal_resumable_idle_arm_rust`、`formal_resume_wait`和timer trap外层frame分别为1,232、
9,664和832 bytes。去掉恢复域中的重复全局扫描后，arm→expiry resume最大已知直接链为10,896 bytes，timer
trap→resume为10,496 bytes；external事务叶为14,384 + 10,144 = 24,528 bytes，仍低于24KiB prepared-token
ceiling 48 bytes，连同832-byte trap外层的物理链为25,360 bytes，低于32KiB idle stack并保留7,408 bytes。
external WouldBlock经`formal_resumable_idle_entry`重新设置`sp`，属于新的stack domain，禁止把旧frame与新arm
相加。host kernel为811/811；formal host/cross/ELF/debt门通过，全脚本仍只在缺失外部
`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。S1f-A2由此闭合，但48-byte事务叶余量必须由后续自动
call-depth门锁住，任何新prepared aggregate都不得进入该leaf。

S1f-B随后闭合与栈优化无关的安全边界：现有PM/MM prepared wait必须保存并在首个WaitCore mutation以前重验
原current Process/Thread/frame/stack/satp、硬件trap、HandleTable snapshot、resolved capability/object/revocation、
exact WaitSource及active generation/root provenance。production preflight采用direct-output、commit采用in-place，
通用by-value入口最多保留为薄wrapper；`prepare_wait_control`以后不得再出现普通错误。Immediate只消费exact result
并写当前frame；Waiting以后只允许“frame block -> Running→Waiting(exact WaitId) -> AddressSpace/hardware ->
selected target Running或resumable idle”的不可失败机械尾段。S1f-A的frame下降不能代签S1f-B，也不能用当前
single-vHart下漂移难以发生为由删除这道最终授权重验。

**Decision（2026-09-01，S1g BootRootReady按事务域拆叶）**：Ready classifier只允许exact Live
`Ordinary`、`Pm`、`MmArmed`和`MmActive`，分别尾调ordinary Ready、PM Ready、MM首次Ready与committed-MM
lost-success replay四个`#[inline(never)] -> !` leaf；`OrdinaryTerminalOnly`与`MmStartFailedPm`只能走既定terminal
operation，不能进入Ready。先删除handler中的ABI request重包装并取得四条真实RV64 call-depth；不得因旧总leaf
12,336-byte单frame或多个by-value aggregate尚未测量，就预先新造Ready scratch。若ordinary/PM链仍超限，它们可
共享一块仅`Empty -> Writing -> Empty`的same-trap `FormalBootRootReadyScratch`，只原位持有既有
`PreparedBootRootReadyWait`与future-wake proof；MM首次Ready属于import/handoff/MemoryControl/PM恢复的另一事务域，
不得复用该scratch，先消除深层未使用root aggregate再决定是否需要独立槽。

MM首次Ready还保留一项独立正确性债务：权威契约允许window close后的exact-idempotent scrub/revoke暂时失败并由
同一MM重试，当前formal leaf却把`dispatch_formal_mm_boot_root_ready`全部错误升级为fail-stop。S1g栈切片不得顺手
扩大范围；后续typed failure-classification只允许pre-import暂时失败或`WindowClosedAwaitingScrub`返回确定错误并
保持StartedNotReady，Candidate/identity/invariant漂移仍fail-stop，进入gateway import/materializer retire/handoff/
Ready最终不可逆尾段后则不再存在普通错误。

**Progress（2026-09-01，S1g-A Ready事务叶checkpoint）**：Ready入口已经成为零frame的exhaustive
tail classifier，ordinary、PM、MM first与MM replay四叶frame分别为12,368、496、1,392与496 bytes；
terminal-only两类route继续fail-stop，原preflight/commit/reply/wake/AddressSpace顺序及MM错误语义未改，
没有预造scratch。exact RV64保守直接调用链分别为34,784、35,056、81,968与28,224 bytes，因此该
checkpoint只证明事务域隔离，不能声称Ready stack-safe。ordinary/PM/replay首先应消除ledger blueprint/
receipt按值复制并采用direct-output/in-place，再测量是否仍需ordinary/PM专用scratch；MM first不得复用该槽，
其主要红链是`commit_boot_memory_handoff_and_mm_ready` 39,248-byte frame继续嵌套
`commit_retire_after_mm_import` 39,728-byte frame，必须在保持“import/handoff/MemoryControl/ledger Ready后
无普通错误”的前提下拆成原位不可失败commit叶。禁止提高32KiB stack、把两个materializer aggregate搬进
Ready scratch或用classifier零frame掩盖真实调用深度。

**Progress（2026-09-01，S1g-B1 Ready ledger借用）**：Ready热路径中
`active_runtime_root_is_mm`、`ready_receipt_from_lifecycle`、`preflight_root_ready_from_lifecycle_with_wait`、
`preflight_mm_handoff_ready`、`root_is_pm_or_mm`与`preflight_root`现在都直接借用ledger内唯一blueprint/
resident receipt；只在既有返回ABI确实需要时复制一个最终root plan/receipt，没有新增scratch、token、authority
或状态。RV64 release中Ready receipt由7,424降到1,008 bytes，root preflight由6,480降到48 bytes，ordinary
Ready ledger preflight由6,480降到4,400 bytes，MM handoff preflight为3,152 bytes；所有identity、digest、
termination、dependency与replay检查保持不变。

重新按实际直接call target核算后，ordinary最宽preflight链为12,368 + 4,128 + 4,400 + 1,008 + 48 =
21,952 bytes，commit链为12,368 + 4,432 + 128 = 16,928 bytes；PM链约15,856 bytes，committed-MM replay
约15,392 bytes，三者均已低于24KiB ceiling，因此正式裁决为**不创建**ordinary/PM Ready scratch。
MM first仍为81,968 bytes，原因仍是39,248-byte materializer commit嵌套39,728-byte retire，不得把本次
借用优化误写成MM Ready闭合。host kernel为811/811；formal host/cross/ELF/debt门通过，全脚本仍只在缺失
外部`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。下一步继续完成ordinary/PM direct-output/in-place与
committed-MM窄replay composite；它们用于消除剩余by-value事务边界和重复observation，不是创建scratch的理由。

**Progress（2026-09-01，S1g-B2 ordinary/PM Ready原位提交）**：ordinary Ready的ledger preflight现在把
`PreparedReadinessBatch`直接写入调用者最终`PreparedBootRootReadyWait`槽位，ledger与WaitCore commit均消费
同一原位proof；保留的by-value API只是一层`MaybeUninit`适配，不再成为formal热路径。formal ordinary leaf以
两个局部最终槽分别持有Ready proof与future-wake proof，并在任何ledger/WaitCore mutation以前比较预测wake；
之后唯一机械顺序仍是ledger/WaitCore commit -> trap reply -> future wake publication -> restore。PM继续先重验
exact current PM execution与sealed initial HandleTable snapshot，再使用同一ledger原位primitive；非空wake同样
在首个mutation以前拒绝，没有绕回generic MM dispatcher，也没有新增scratch、authority、phase或兼容路径。

RV64 release中ordinary leaf由12,368降至7,760 bytes，ordinary production preflight为672 bytes，ledger
preflight由4,400降至1,216 bytes，WaitCore direct-output preflight为1,296 bytes，ledger/WaitCore原位commit
分别为144/128 bytes；按真实直接调用目标计算的ordinary最宽保守链为10,944 bytes。PM leaf为496 bytes，PM
composite为4,768 bytes，其最宽保守链为7,776 bytes，二者均不需要Ready scratch。host kernel 811/811，
formal host/cross/ELF/debt门全部通过；全脚本仍只在缺失外部签名密钥处停止。下一独立切片是committed-MM
lost-success窄observation composite；MM首次Ready的81,968-byte commit/retire红链与Wait最终授权重验均不得
混入本切片结论。

**Progress（2026-09-01，S1g-B3 committed-MM Ready窄重放）**：`MmActive` formal leaf现在只从
authority-owned publication取得当前table，再进入一个只读composite。composite重新从lifecycle派生完整
current Process/Thread/AddressSpace SATP/frame/kernel-stack与`StartFact`，要求Active generation仍是exact
PM+MM started/ready健康形状，随后校验当前MM table只有canonical ProcessSelf、BootMemoryHandoff、
MemoryControl、Clock与SystemMemory Endpoint五个live attachment、固定selector/type/exact rights且没有
unpublished staging，最后只调用一次committed handoff + Active MemoryControl + ledger联合observation。它不再
先用handoff内digest观察、再经generic Ready dispatcher用调用digest重复观察，也完全不借用WaitCore、resident、
gateway、scrub或retired materializer；成功只返回既有health，formal reply不构造第二个`WakeBatch`。

错误域同时收口为：零digest是`InvalidDescriptor`；generation/handoff/MemoryControl阶段不成立是`WrongState`；
canonical selector、handle类型、rights、重复/额外attachment或unpublished staging是`OperationDenied`；execution、
StartFact、authority fact或digest漂移是`StalePermit`。committed-MM不得比较完整initial HandleTable snapshot：首次
Ready以前合法关闭临时control Buffer会推进vacant-slot generation，重放只能重验仍存活的canonical五对象。
RV64 replay leaf由496降至112 bytes，窄composite由624降至480 bytes，committed current validator为1,632 bytes，
最宽保守直接链由约15,392降至3,184 bytes。host kernel 811/811，formal host/cross/ELF/debt门绿色；全脚本仍只
在缺失外部签名密钥处停止。MM first的81,968-byte红链保持原样，下一步必须单独拆解其不可失败
materializer-retire/Ready commit tail，不能把重放快路径当作首次Ready的实现或恢复旁路。

**Decision（2026-09-01，S1g-C MM首次Ready原位关闭与错误域）**：保留
`MM_BOOT_IMPORT_MAX_RESIDENT_PAGES=1024`及其closed-world codec/machine profile；当前少页fixture不是缩容
依据，禁止用256/512上限掩盖按值聚合。`PreparedBootImportWindowCommit`收缩为小型close元数据，每页
`PreparedPageUnmap`直接写入materializer已有`prepared_page_unmaps`，resident retire proof直接写入
import-window authority已有`retirements`；失败只按exact initialized prefix撤销/清空。whole-window preflight
仍必须全部完成后才提交首个PTE clear，不能改成逐页preflight/commit。`Closing`本身就是window permanently
closed/awaiting scrub，不新增`WindowClosedAwaitingScrub` phase、scratch、journal或authority。

retire不得再以`BootImportWindowAuthority::new()`构造完整临时值，改为只在`Closed`且既有token前缀已消费时
字段级原位reset。Closed后的gateway import -> materializer retire -> handoff commit -> MemoryControl activate ->
ledger/WaitCore Ready收进private `#[inline(never)]`无`Result`叶；所有可失败preflight与PM wake/publication证明
必须在调用前完成。错误分类按产生stage形成typed outcome，不按宽泛`KernelStatus`事后猜测：首个PTE mutation
前仅明确零effect的gateway prepare暂时失败可回复重试；`Closing`后仅exact scrub/recycle未完成可回复重试并
保留同一Candidate、prepared import和已关闭window；identity/digest/authority/phase漂移一律fail-stop。formal
trap对retry只回复并恢复同一MM，成功才进入MM reply、PM wake和AddressSpace switch尾段。

实施拆为两个可独立验收的切片：S1g-C1只做close proof direct-output、prefix abort、import-window原位reset和
RV64 stack重新测量；S1g-C2再做无`Result`最终commit leaf与typed retry reply。C1不得顺手改变错误语义，C2不得
重新扩大codec/profile、引入新恢复实体或混入Wait最终授权重验、D130、Package Store、PM teardown。两片均需
host kernel、formal host/cross/ELF/debt与exact RV64 call-depth绿色；外部C3 signing key缺失继续作为环境门单列。

**Progress（2026-09-01，S1g-C1 MM import-window原位关闭）**：
`PreparedBootImportWindowCommit`已经只保留close lifecycle gate、retry phase和page count；整窗page-unmap proof
直接写入materializer既有`prepared_page_unmaps`，resident retire proof直接写入import-window authority既有
`retirements`。任一中途失败或显式abort都只逆序消费exact initialized prefix并把两组槽恢复为未初始化；成功
则在全部preflight完成后一次进入`ClosePrepared`。`commit_close`原位消费unmap，但detach只借用复制retire
proof，后者继续由`Closing`持有并只在exact page recycle时唯一消费，避免“detach先读空、recycle再读”的
未初始化槽。`Closed`以后authority以字段级reset清空seed/digest/projection/armed/counts、page facts和全部
token arrays，不再构造一个profile-sized `new()`临时值。

RV64 formal release实测materializer commit由39,248降到15,200 bytes，retire由39,728降到224 bytes，close为
368 bytes，formal MM-first leaf仍为1,392 bytes。按当前真实嵌套保守相加，最宽链约24,224 bytes，低于24KiB
ceiling但只剩352 bytes，因此C1只是原位所有权和栈红链checkpoint，不能代签C2或允许继续向该链添加普通
preflight。host kernel在既有测试线程16MiB stack配置下811/811；默认host test stack在HEAD基线同一失败物化
回滚用例也会溢出，已做基线对照，不归因于本切片。formal custom-target kernel/ELF与architecture-debt门通过；
受磁盘压力未重复执行会构建全部roots的完整formal脚本。下一步仍按C2裁决拆出无`Result`最终commit leaf并
把retry/fail-stop在产生stage类型化；同时要把MM-first exact route-depth纳入正式artifact门，不能依赖人工加法。

**Progress（2026-09-01，S1g-C2 typed MM Ready原子闭合）**：
production resident transport现在显式区分`Uncertain`与`Fatal`；只有exact scrub exchange的前者可以形成
`ResidentScrub/WouldBlock` retry，且`PendingUncertain`以同一operation id重发。gateway prepare在零staging
条件下只形成`ImportPrepare/ResourceExhausted` retry。authenticated reject、provider death、malformed wire、
identity/correlation/phase漂移均不可由formal按status猜成retry；fatal transport进入sticky quarantine。
formal first-MM路径删除了committed validator fallback，retry只回复并恢复同一MM，不取PM wait result、不发布
PM、不切换AddressSpace；成功后才读取caller-owned commit output并继续唯一PM wake/switch。committed-MM仍只走
零唤醒observer。

MM Ready的ledger/Wait proof已经改为ordinary Ready同形的direct-output
`PreparedReadinessBatch`，最终ledger leaf只原位调用`commit_publish_readiness_batch_in_place`，普通
`publish_readiness`/`publish_terminal_readiness`不再位于该call graph。为同时保持gateway staging前零effect
拒绝和24KiB栈门，复合事务采用四个`#[inline(never)]` sibling：transfer admission；一次构造后丢弃的
staging前ledger/Wait admission；可恢复close/scrub progress；`Closed`后重新构造并唯一消费exact proof的
finalization。第一份proof不跨retry、不进入authority或journal；第二份proof紧接gateway import -> materializer
retire -> handoff commit -> MemoryControl activate -> ledger/Wait Ready无`Result`尾段。这个顺序已经由错误
ready-contract保持gateway `prepare_calls=0`的host断言锁定。

最终RV64 release `.stack_sizes`显示公共formal/dispatch/production/orchestrator前缀为7,056 bytes；transfer
admission链为17,680 bytes，staging前ledger/Wait admission为16,272 bytes，Closed后final preflight为17,184
bytes，最终commit为13,936 bytes；close/scrub的gateway直达链也低于这些硬门。全部低于24KiB token ceiling并
为32KiB Thread stack保留至少8KiB。host kernel为814/814，formal custom-target kernel/ELF、fmt、diff和
architecture-debt门通过；完整root/signing脚本仍受外部key与磁盘预算约束，不由该checkpoint代签。S1g-C2至此
闭合，但它不代表post-MM exact-six、外部key-backed QEMU或NORMAL用户闭环已经完成。

**Progress（2026-09-01，S1f-B PM/MM Wait最终授权重验）**：PM/MM/sleep 的 prepared wait 现在保存
current Process/Thread/frame/stack/satp、generation、StartFact、sealed caller、HandleTable snapshot，
以及 resolved capability/object/revocation 与 exact WaitSource（zero-spec sleep 为全空）。production
preflight 改为 direct-output，commit 改为 in-place；通用 by-value 入口只保留为薄 wrapper。commit 在
首个 WaitCore mutation 以前重验上述身份，随后 `prepare_wait_control`/`commit_wait` 的普通错误改为
fail-stop。Immediate 只消费 exact result；Waiting 仍走既有
`frame block -> Running→Waiting(exact WaitId) -> AddressSpace/hardware -> selected target 或 resumable idle`
不可失败尾段。formal 叶子在 commit 前核对硬件 trap CSR，preflight 成功但未提交的 token 由
`abort_prepared_wait` 释放。不新增 Wait scratch。ordinary Invocation/Device wait 的既有身份快照保持不变。
host kernel 在 16MiB test-thread stack 下 816/816；formal ScriptOS RV64 custom-target kernel check、fmt、diff
与 architecture-debt 门通过。该切片不代签自动 call-depth 门、B3d 外部签名 raw/QEMU 或 B3e ordinary terminal。

**Progress（2026-09-01，S1 自动 call-depth artifact 门）**：`verify-formal-abi.sh` 现在对 S1 叶子做
保守直接调用链测量：`depth(f) = .stack_sizes(f) + max(depth(g))`，jal/jalr 注解为边，
`.Lpcrel_*` 不改当前函数，`formal_resumable_idle_entry` / `formal_terminal_entry` /
`formal_kernel_idle_entry` / `formal_restore_leaf` / `*_end` 为栈域终点。限值就是 ELF 里的
24KiB token ceiling。诚实 walker 下仍低于该限的 gated 叶子：Wait 八叶、TakeResult/Close/Receive、
Ready 四叶、Yield、ordinary terminal 两栈域、MM Reply、ordinary capability、MM Start。
未纳入本门的剩余栈债：PM StartCommit conservative 全 DFS 仍约 29,184 bytes
（abort 上 `commit_terminal_failure` admission 与 validate/canonicalize 附件数组），
不得用叶子白名单冒充已闭合。B3d 外部签名 raw/QEMU 与 B3e 失败恢复仍未完成。

**Progress（2026-09-01，S1 MM Reply 24KiB call-depth）**：`formal_handle_mm_capability_reply`
已纳入 `verify-formal-abi.sh` ROOT 列表。live prepare 把 descriptor/attachment reservation 与
unpublished abort 拆成 `#[inline(never)]` sibling（`prepare_reply_stage_result_attachments` /
`abort_reply_unpublished_result_attachments` / `prepare_reply_terminal_into`），terminal commit
把 zero-ref `destroy_source` 从 Invocation state tail 提到 `destroy_zero_ref_expect_empty`
sibling，不再叠在 10,400-byte prepare 或 joint-readiness frame 上。未新增 scratch，未提高
24KiB LIMIT。conservative DFS 由 29,728 降到 21,680 bytes；最热子链仍是 stage attachments →
`prepare_handle_reservations` → `IpcObjectRouter::release` → `WaitCore::destroy_source`。

**Progress（2026-09-01，PM StartCommit / unpublished-detach 栈切片）**：PM capability 的
StartCommit 已从 Clock/Close 分类器拆出独立 `#[inline(never)] -> !` 叶
`formal_handle_pm_post_mm_start_commit`（MM StartCommit 仍走既有 dispatch，不当作求和
root）。unpublished detach 的 `[Option<ResidentPageId>; RESIDENT_PAGES]` 双向日志改为
1024-bit slot bitmap + reverse `previous_page`，identity 检查（process generation、
lifecycle epoch、permit、layout seal）保持原样；reclaim attachment 改为 in-place
canonical visit，不再按值复制整份 `ResidentDetachFact`。post-MM 入口拆成 abort-plan
sibling 与 live finish sibling，失败才在 coordinator 上提交 unpublished detach。

exact RV64 release 测量（walker `depth = .stack_sizes + max(jal)`，与 artifact 门同规则）：
before 整条 dispatch 扇出为 71,312 bytes
（`formal_handle_pm_capability` 736 + `dispatch_formal_start_commit` 800 +
`start_production_post_mm_root` 32,016 + `preflight_boot_unpublished_detach` 30,944 +
`for_each_reclaim_target_attachment` 5,520）。after 专用 post-MM 叶 frame 128 bytes；
unpublished identity/bitmap 前向扫描约 2–4KiB，`commit_boot_unpublished_detach` 由
14,960 降到 4,448，单页 commit 为 10,976-byte sibling。真实 DFS 最热链现为 live finish
19,440 + `publish_terminal_readiness` 13,584，整叶约 53,216 bytes，仍高于 24,576。
macOS awk 对超长 Rust v0 符号会漏边，artifact walker 会把该叶显示为 224 bytes；因此**没有**
把它加入 ROOT 名单，不能把 walker 漏边写成 StartCommit 已闭合。B3d 外部签名 raw/QEMU
与 B3e ordinary-failure 恢复均不是本切片。

**Progress（2026-09-01，S1 call-depth walker 首条 CALL）**：artifact walker 把
`formal_handle_pm_post_mm_start_commit` 显示成 224 的原因不是 llvm-objdump 截断（`--wide`
对本 LLVM 无效，反汇编最长行约 770 且带闭合 `>`），也不是 BSD awk 记录长度（macOS
awk 20200816 可吃 200KiB 字段）。真正的洞是 `formal-call-depth.awk` 用
`caller SUBSEP ncall[caller]` 做边键：未初始化的 `ncall[caller]` 在字符串拼接里是 `""`
而不是 `"0"`，于是**每条函数的第一条 jal** 存进 `caller SUBSEP ""`，DFS 按 `i=0,1,…`
去取 `SUBSEP 0` 时永远拿不到。StartCommit 的第一条边是长 v0
`dispatch_formal_post_mm_start_commit`，第二条是 `return_formal_reply`（96），叶 frame
128，所以看起来像 224。图记录改为 TAB 分隔；`ncall[caller]+0` 后第一条边可检索。
漏边修复当时的 ELF：StartCommit 诚实 DFS **53216**（finish 仍嵌套 terminal publish）。
MM Reply 由漏边时的 21,680 变为 **22,128**，仍 OK。ordinary capability **28368** 与
MM Start **28272** 现在 FAIL：它们的第一条 jal 就是 preflight，abort 尾部叠着
`destroy_source` 13,200-byte frame；先前“OK”只是漏了这条边。回归：
`formal-call-depth-long-v0.in` 要求长 v0 caller 的第一条热边计入 50100，而不是只剩
196 的冷边。本切片不拆这两叶、不提高 LIMIT。

**Progress（2026-09-01，StartCommit finish / terminal-publish 栈切片）**：post-MM 成功路径把
`publish_terminal_readiness` 从 `finish_post_mm_start` 拆成 `#[inline(never)]` sibling。
WaitCore 增加 `preflight_publish_terminal_readiness` + 不复制 registration 表的
`commit_publish_terminal_readiness_in_place`；StartCommit 成功只走
`commit_terminal_permit_readiness`，不再把 ordinary `publish_readiness` 留在该 sibling 上。
finish 不再保存 32 槽 endpoint/facet plan 数组，auxiliary 内逐条 re-preflight 后提交；
ledger Started 位在 auxiliary 内 `commit_root_started_without_wait`，terminal wake 在
finish 返回后提交。coordinator 不再持有 abort-plan 聚合：admit sibling 只证明可 abort 并丢弃
plan，失败再由 `commit_post_mm_start_failure` 重做 abort preflight 并提交 unpublished detach。

exact RV64 release `.stack_sizes`：before 整叶约 53,216（`start_post_mm_root` 10,960 +
finish 19,440 + `publish_terminal_readiness` 13,584 + `commit_boot_start_with` 3,520）。
after 公共前缀 128 + 800 + 2,848 + coordinator 2,048；成功 sibling 为 admit 2,272 /
finish 6,000 + `commit_boot_start_with` 2,688 / wait 16 + 880 + in-place 112。成功路径约
18–22KiB，低于 24,576。conservative 全 DFS 仍约 37,648，最热链是 abort sibling：
`commit_post_mm_start_failure` 8,768 + `commit_boot_unpublished_detach` 4,448 +
`commit_one_unpublished_resident_page` 10,976 + `commit_address_space_detach` 6,320。
walker 已能看见第一条 jal，**仍然没有**把该叶加入 ROOT。未新增 scratch，未提高
24KiB LIMIT。`commit_permit_readiness` 的 Result-returning ordinary publish 仍是
PM/root 失败路径债务。B3d / B3e 恢复不是本切片。

**Progress（2026-09-01，StartCommit abort unpublished-detach 栈切片）**：abort 把
unpublished page detach 从 `commit_boot_unpublished_detach` 拆成 bind / page-loop /
per-page / hashed-commit sibling；`commit_address_space_detach` 的 scrub-only 路径只
validate + 写 `Detached`，不再二次拷附件数组；`commit_post_mm_start_failure` 变成
32-byte trampoline，preflight 收进 `commit_terminal_failure` 并在 unpublished 前
destructure admission。hasher 只活在 page-loop sibling。未新增 scratch，未提高
24KiB LIMIT，**没有**把 `formal_handle_pm_post_mm_start_commit` 加入 ROOT。

exact RV64 诚实 DFS：before 37,648 → after **29,184**。最热链仍是
`commit_terminal_failure` 6,064（admission）→ unpublished coordinator 976 →
page-loop 3,936 → `commit_one` 4,208 → hashed-commit 2,864 → thin detach 112 →
`validate_prepared_address_space_detach_with_mutation` 3,856 →
`canonicalize_attachment_set` 1,296 → memcpy。下一步应让 validate 不再重建整份
`ResidentDetachFact` 附件数组，或把 admission 从 unpublished 调用栈上拿掉。
host kernel 829/829。B3d / B3e 恢复不是本切片。

**Progress（2026-09-01，S1 ordinary MM Start 24KiB call-depth）**：walker 诚实化之后
`formal_handle_ordinary_mm_invoke_start` **28272** 与 classifier
`formal_handle_ordinary_capability` **28368** 是 FAIL，因为第一条 jal 就是
preflight，abort 尾部把 `WaitCore::destroy_source` **13200** 叠在 live prepare
上；先前“OK”只是漏边。两叶仍留在 ROOT 名单。live Start prepare 现把 unpublished
abort 与 generic attachment `release`→`destroy_source` 拆成 `#[inline(never)]`
sibling（`prepare_invoke_start_live_into` / `prepare_caller_invocation_live` /
`abort_created_caller_invocation` / `prepare_caller_stage_request_attachments`），
zero-ref 仍复用既有 `destroy_zero_ref_expect_empty`，未新增 scratch，未提高
24KiB LIMIT。

exact RV64 release conservative DFS：MM Start **22176**（leaf 288 + production
preflight 1,792 + thin `prepare_invoke_start_into` 80 + live_into 7,088 +
caller live 4,080 + create closure 2,784 + enqueue 2,672 + readiness
preflight 3,376 + memcpy 16）；classifier **22272** = 96 + 该 Start 链。
最热路径已是 live enqueue/readiness，不再经过 abort/`destroy_source`。
abort sibling 约 288 + 480 + 2,192 + 13,200，低于 live。MM Reply **21968**
仍 OK。`formal_handle_pm_post_mm_start_commit` 诚实 DFS 仍约 **37648**
（abort unpublished-detach），**没有**加入 ROOT。B3d 外部签名 raw/QEMU 与
B3e ordinary-failure 恢复不是本切片。host kernel 828/828。

**Audit correction（2026-09-02，Reply/StartCommit 原子性与栈证明）**：此前“formal
custom-target/ELF 门已过、只缺外部 signing key”的结论不成立。旧 call-depth extractor 只记录带符号调用，
walker 又把 self edge 当作零深度，因而会同时漏掉自递归、互递归、函数指针/vtable 与本地 jump table。门现已
改为对可达无符号 `jal/c.j/jalr/c.jr/c.jalr`、未知间接调用和任何未获证明的递归 fail closed；`ICALL`只允许
绑定exact callsite与唯一callee，`RECURSION_BOUND`只允许由独立输入上限证明的direct self recursion，多节点
SCC继续拒绝。boot bundle的BLAKE3 serial recursion由`MAX_BOOT_BUNDLE_BYTES=64MiB`推出最多17个active
frames；root依赖visitor由`MAX_BOOT_ROOTS=16`约束。默认`verify-formal-abi.sh`现在先执行24KiB runtime roots、
两个StartCommit blocked probe和64KiB `formal_bootstrap_root_active`，任一超限/递归/UNKNOWN都在签名与QEMU门
以前非零退出，不能再把“外部key缺失”写成唯一阻塞。

同一审计修正了两个真实事务裂口。Reply prepare过去在撤销未发布result attachment以前记录provider/caller
HandleTable snapshot；deadline-won或`AlreadyCompleted`带Move时，cleanup推进表generation，外层formal token
随后必然把合法结果误判为`StalePermit`。现在两张snapshot只在Move恢复、Delegate释放和caller reservation清理
完成后写入，active-MM deadline/AlreadyCompleted两条production-shaped测试锁定outer+inner revalidate、零pending与
Move恢复。post-MM StartCommit过去把ledger StartPermit terminal readiness带出lifecycle composite，在Process
Live/Thread Ready之后另行提交；endpoint/facet又在auxiliary内重新做可失败preflight。现在三类boot root都保存
exact publication token，并在lifecycle auxiliary内按“initial views/typed producer → ledger started + terminal
readiness/WakeBatch → Process Live → initial Thread Ready”提交；fresh StartCommit先拒绝已经terminal的WaitSource，
replay保持零变异。真实waiter、terminal snapshot与endpoint/facet/ledger/table快照测试已覆盖这条线性顺序。

栈侧只做有测量依据的收束，没有新增scratch或放宽阈值。root-local endpoint abort从错误的整代512槽收回到
checked 32槽；Endpoint publication与machine-facet activation按同一canonical InitialHandle序列共用一组32槽。
MM拆成2,080-byte入口、3,632-byte effect-free admission与11,024-byte finish；对应joint lifecycle commit
specialization为3,840 bytes。PM start frame为19,840 bytes；post-MM finish为14,048 bytes、joint commit为3,520
bytes。host kernel **832/832**、fmt/check/diff全绿，但这组单frame数字不是call-depth验收。新ELF中post-MM与
MM-root两个probe都先在`StartCommitAuthority::current_formal_execution`的无符号间接跳转处得到`UNKNOWN`，所以
尚无可签字的≤24,576 numeric DFS；不得把它们加入enforced ROOT或宣称StartCommit栈门闭合。

64KiB bootstrap门是另一项独立P0：当前`formal_bootstrap_root_active`先在
`initialize_runtime_storage`遇到`UNKNOWN`，并可达`BootGenerationLedger::begin` 75,888、
`BootRootMaterializer::init_from_transaction` 115,408、`verify_boot_root_plans` 69,920、
`boot_to_pm_active` 82,896、`ProductionRuntimeAuthority::init_in_place` 162,560与
`begin_production_generation` 163,312-byte单frame。下一步不是继续拆StartCommit的已收束局部，而是先为final
ELF建立exact local-jump/callee分类；当前既有enforced runtime roots也在
`current_formal_execution`、`validate_formal_current_started_root_trap`等exact callsite遇到`UNKNOWN`而整体红灯，
此前记录的各叶numeric OK只能视为旧extractor历史数据。取得numeric hottest path后，只拆真实超限链。
bootstrap大frame作为独立
BOOT P0逐项direct-output/in-place化。在这两个blocked probe与bootstrap root都进入enforced ROOT以前，C3不得
记为formal stack gate complete；这不阻止与其无依赖的Package Store/Assembler/VFS host机制并行推进。

**Split P0（不混入本切片，Device StartCommit local tail）**：对post-MM driver的对抗性复核还发现一个既有
窗口：`activate_boot_reserved_device`可能已经让HiveBase lease与本地Device slot进入Live，随后
`arm_interrupt_wait_source`才调用`WaitCore::create_source`；若此时source容量耗尽，当前路径返回普通
`AuthorityRejected`并可能进入StartFailed cleanup，而不是保留同一Device reconciliation owner。这违反“外部lease
成功以后本地publication half不可失败”的既定契约。独立修复必须在首个HS effect以前为exact Device预留/准备
WaitSource，或把任何post-lease本地拒绝统一留在同一reconciliation owner中；不得靠扩大WaitCore、把错误改成
`AlreadyCompleted`或释放live Device来掩盖。验收要注入最后一个WaitSource容量失败，证明HS调用数为零；并注入
lease-success后的重入，证明operation/resolution/Device object/StartPermit全等且不会terminalize generation。

ordinary terminal随后采用两个栈域：源Thread栈只做effect-free preflight，并把prepared D90、formal
publication、AddressSpace、expected wakes与bounded wake staging逐项写入kernel-private
`Empty -> Writing -> Armed` scratch；汇编在第一次D90 mutation以前切到既有kernel idle stack，Rust
continuation再以`Armed -> Consuming`原位提交`D90 -> future wake -> AS/hardware -> successor/idle`，全部
消费完成才回`Empty`。scratch不是authority、journal、recovery phase或兼容dispatcher；切栈后不得出现
`Result`、lookup、preflight、scheduler重选或aggregate by-value搬运。runtime stack/token/reserve按当前裁决为256KiB/240KiB/16KiB，
与D126 64KiB bootstrap input stack分别由最终ELF证明。上述dispatcher、scratch、
in-place tail及artifact gate全部绿色以前，B3e只能记为“host语义已接线”，不能记为formal runtime可执行或
ordinary failure可恢复。

**Next P0（B3e之后，PM whole-generation teardown）**：旧PM-loss只清未StartCommit child和PM，
不能清理已经Live/Ready的MM或ordinary root。按256KiB runtime stack预算，将其拆成effect-free
prepare与不可失败commit；PM trap完成全部child/PM/ledger/wait/scheduler/AS预检，首写前切kernel栈。
首个固定root上限gate内依次完成未启动child typed cleanup、真实PM D90、ledger首因/Terminal与
wake处理、AS/current清除。Active由PM作为首因进入Unhealthy；已有Root/AuditCapacity首因保持。
PM termination提交后，所有formal用户恢复路径必须拒绝；不再由旧PM尾段直接进入永久idle。
随后continuation逐started ordinary D90/Endpoint Closing、MM专用revoke/D90以及IPC/bulk/fault/
D130/completion推进，只从既有事实选择可推进项，不增加公开phase或持久teardown cursor。
这个边界沿用Live PM先清Prepared child的契约，不新增ExitPending coordinator/pin retention规则。
全部root及资源闭包仍是2.4出口；仅完成prepare/commit或准入检查不能勾选。详见startup-and-exit
正文与临时决策§32。

provider-closing prepared token必须区分`NoEndpoints`、`Fresh`与`AlreadyClosing`，不能把后两种零新增事件
都压成同一个空batch；`PreparedD90ExitFreeze`同时绑定lifecycle已有的sticky `requires_ipc_reclaim`，不从
Endpoint反推它；replay还要绑定exact ExitRecord中opaque IPC closure是否已经提交。Fresh lifecycle只接受
`requires=false + NoEndpoints`或`requires=true + Fresh`。exact replay在closure未提交时只接受
`false + NoEndpoints`或`true + AlreadyClosing`；closure已提交时必须`requires=true`，并允许已经保留Dead槽的
`AlreadyClosing`或已最终释放全部槽的`NoEndpoints`。其它组合均说明provider ownership、D90与Endpoint事务
撕裂，必须fail closed；open和terminal混合继续是`WrongState`。动态创建provider Endpoint必须与
`require_ipc_reclaim`处于同一Live lifecycle gate，不能先留下一个`false + Fresh`窗口。

**Audit correction（2026-09-01，provider replay必须证明WaitSource已销毁）**：
`Closing|Dead + source_live=false`只证明Endpoint metadata first-half已经写入，不能证明随后同批
`DestroySource`也完成。`AlreadyClosing`准入必须逐个用retained exact `WaitSourceId`观察旧generation为
`StaleHandle`；仍Live、畸形ID或任一Endpoint缺口都在首mutation前拒绝。slot复用到N+1时旧ID仍可作为销毁
证明，但replacement source必须保持不变。该门不回收FIFO/Pending Invocation，也不代签最终IPC closure。

**Audit correction（2026-09-01，ordinary terminal routes仍未闭合）**：当前 production helper
`terminate_current_system_root`/`terminate_current_system_root_ready_failed` 已存在，但
formal dispatcher 仍只把 `ProcessExitDeclare` 与 `BootRootReadyFailed` 接给 `pm_current`；
`ordinary_current` 尚无对应 route。与此同时，trap 顶层对非 PM 的
`SynchronousFatal` 仍直接 `formal_runtime_stop()`，没有进入 generation-aware terminal
coordinator。因此 B3e 的真实最小切片不是再造新 helper，而是：为 ordinary root 接通这三类
入口，统一复用现有 current-root production composite；同时把旧helper拆成可预演的state-only
termination commit，补齐D90 freeze、StartPermit Terminal与Endpoint source destroy的whole-batch
preflight/commit证据。Pending Invocation不混入这条首次退出大事务，而必须在随后每份D90 progress中各自完成
terminal preview、custody closure和wake交付。
同一 C3 formal dispatcher 在六根闭环验收前还必须接通最终 `Yield`；PM/MM现有结构化
`BootRootReadyFailed`与`ProcessExitDeclare`专用边不得重新退化为先返回
`UnsupportedOperation` 再靠后续 illegal-instruction fault 代替，所有 child 完成后的 PM 也不得以错误回复
占住唯一 VU 自旋。这些路由复用既有 generation-aware D90/scheduler authority，不新建 PM 私有退出或
yield 状态机；`Yield`不混入当前 MM pre-Ready timed-wait切片，但属于 key-backed QEMU 前置门。
其中`Yield`只保持通用`Running -> Ready -> 选择下一Ready Thread`语义：无其它Ready
Thread时必须同线程成功返回，不得偷换为kernel idle或PM私有park。该闭环现已按最小
契约接通：PM在全部child启动后先执行一次checked `Yield` 让其它Ready root取得运行权，
再次被调度后进入Native ABI已有的zero-spec WaitMany/`sleep_until(deadline)`并复用同一
WaitCore与timer/idle，不新增PM-only ABI；`runtime-native` 已提供canonical
`sleep_until(deadline)` constructor，`WaitMany(count=0, raw=INVALID)` 只保留给这条sleep
语义，不能再回退为错误拒绝或第二套sleep状态机。该项从B3e待实现清单移除，但保留为
QEMU前置回归门的一部分。

**Audit correction（2026-09-01，B3e prepared tail仍未机械化）**：现有wait-event preview已经保存
每个source的before/after、canonical winner、未来`WaitId/WaitResult`与最终`WakeBatch`，但commit仍逐事件调用
返回`Result`的publish/destroy函数；formal future-wake尾段也仍在事件提交后重新`preflight_take_result`。
这两处都不是可接受的两阶段提交。修正只能是：首个mutation前统一断言全部保存事实，之后直接写source after、
按保存WaitId提交Terminal并detach、返回保存WakeBatch，再由formal以不可失败exact consume发布Ready；不得在
commit尾段重新定位、扫描或调用返回`Result`的API。B3e专用event preflight还必须直接借同一个
`PreparedWaitFreezeBatch`，把freeze排除集、event排除集与formal D90 ThreadKey集证明为同一集合；generic
raw-ThreadKey接口仍保留“同slot不同generation不被排除”的正常语义，不能为了B3e全局收紧。

**Audit correction（2026-09-01，freeze/publication exact集合与单一写入者）**：
`PreparedWaitFreezeBatch`不能只保存active registration计数；它必须固定每个pending Wait的canonical
`spec_index -> WaitSourceId`形状，并在final preflight拒绝missing、extra、duplicate、等量置换和source ABA。
publication与WaitCore对完整ThreadKey集合必须双向全等，不能因为某个Thread没有pending Wait就允许任一侧
遗漏。formal B3e只接受`WaitingWaitCore`，不得继续把legacy IPC wait折叠成同一Waiting证据。Thread
`Frozen + wait=None`由lifecycle publication唯一写入；formal terminal token随后只做exact assert和自身阶段
推进，不能二次写状态来修补缺失的lifecycle commit。`ObserveTerminalSnapshot`和terminal exact retry的
mechanical tail必须物理不写回相同source state。

**Audit correction（2026-09-01，B3e ledger fixture必须生产可达）**：ordinary termination 的 state-only
准入不能只校验 mask、首因和 per-root termination 数组。进入该 gate 前还必须证明 exact source lease/epoch、
canonical root-view identity、started/termination 与 unpublished lease presence、非 PM StartPermit wait-source
集合，以及 PM/MM typed handoff topology。PM-StartFailed normalizer 前全部非 PM wait source 存在，完成后必须
同时为空；任何混合形态均 fail closed。当前手工把这些字段留空的 host fixture 必须替换为 production-shaped
构造或完整同构事实，不能把绕过 materialization/adoption 的状态计入 B3e 证据。MM initialization diagnostic
的完整字段重算作为独立 ledger-hardening 债务，不扩大 ordinary terminal 最小闭环。

**Progress（2026-09-01，B3e remaining-audit host evidence）**：四条 2026-09-01 audit
现已有 host fail-closed 证据，但 B3e 仍不是 formal-executable，也不是 ordinary-failure-recoverable。
dispatcher / scratch / in-place tail / artifact gate 必须继续独立绿色；本切片只闭合 host 语义证明洞。

1. AlreadyClosing WaitSource destroy：prepared token 现保留首次观察的 exact `WaitSourceId`。
revalidate 观察该 retained ID 为 `StaleHandle`，不再用 Endpoint 槽上的 live 字段代替。missing destroy、
slot 复用 N+1 后的 replacement 证明、畸形 ID / Endpoint gap 均在首 mutation 前拒绝；FIFO/Pending
Invocation 仍不回收。`NoEndpoints | Fresh | AlreadyClosing` 三态保持。
2. Freeze/publication exact set：`PreparedWaitFreezeBatch` 继续绑定 canonical `spec_index -> WaitSourceId`；
final revalidation 现另有 source ABA 与 wait-free ThreadKey 等量置换/遗漏拒绝。`ObserveTerminalSnapshot`
commit 按事件种类物理不写回 source。lifecycle publication 仍是 `Frozen + wait=None` 的唯一写入者；
formal terminal token 只 assert。formal 表的 `Waiting` 是 WaitCore 等待，没有 legacy IPC wait。
3. Prepared tail：wait-event commit 在首 mutation 前断言全部 before，随后只写 after / Terminal / detach /
保存的 WakeBatch，不再调用 `publish_readiness` / `destroy_source` / `preflight_take_result`。formal
future-wake 只 `observe_terminal_snapshot` + exact consume。B3e event preflight 借用同一
`PreparedWaitFreezeBatch`；generic raw-ThreadKey 接口仍允许同 slot 不同 generation 不被排除。
4. Ordinary termination ledger fixture：view identity/lease 走生产 adoption commit，receipt 用
materializer constructor，其余 published topology 为完整同构事实。hand-empty phase/mask/termination
不得作为 B3e 准入证据。PM-StartFailed 混合 wait-source 仍 fail closed。MM initialization diagnostic
完整字段重算仍是独立债务。

未闭合：formal runtime 可执行性、ordinary failure 恢复、PM whole-generation teardown，以及
`commit_permit_readiness` 仍走 Result-returning publish（PM/root Start 路径，不是 ordinary D90 尾段）。
host `cargo test -p sos-kernel --lib` 现为 823/823。

MM pre-Ready 的 Endpoint `WaitOne` 不允许以“请求期限足够短，进入kernel时大概率已过期”作为
实现假设。若调用时尚未到期且队列为空，MM必须真正进入WaitCore Waiting；当PM也在等待下一root时，
scheduler将当前AS切到kernel-owned idle domain，按`next_deadline`编程machine timer并在到期后通过
唯一terminal CAS恢复MM frame。该切片不同时实现普通VU时间片抢占，但必须使用正式timer/idle机制，
不得伪造`DeadlineExceeded`、增加boot-only poll或在trap stack上WFI。

最终接线必须在同一 runtime owner 上使用真实 SBH1 Bind/Frozen、resident backing/scrub、BootMonotonic 与
预绑定 DMA control page，依序执行 `RootsMaterialized -> PM Live/Ready -> MM StartedNotReady/Ready ->
post-MM root`；随后才把 Device CapInvoke/interrupt route 与真实 driver artifact 一次开放。DMA Buffer 必须保存完整
MemoryObject window/custodian/scope/live-pin observation并在 mint 与每次 BindDma 时重查 pin ledger，不能
退化为只携带裸 `DmaPinId` 的别名。synthetic Endpoint、零容量 object arena、永久
`ProviderDead` 的占位 control page、只会 Ready 的 driver、boot-only layout handle、legacy PID bridge或
第二套 dispatcher 都不能作为阶段桥。这个次序只是 C3 production binding 的内部前置门，不重新打开
已 phase-exit 的 C1/C2 mechanism，也不要求把整个 C7 cutover 拆成兼容双轨。

验证按风险分层：

| Tier | 证据 |
|---|---|
| T0 | `cargo fmt --check`、`git diff --check`、布局/生成物一致性检查 |
| T1 | host unit/property tests，覆盖边界、错误、ABA、重复消费和原子失败 |
| T2 | `riscv64gc-unknown-none-elf` release build；检查 ELF/section/relocation/镜像预算 |
| T3 | QEMU当前phase的正常路径：C3验证headless七根，C4验证十一根无用户准备，C5起验证单normal workspace；只通过公开接口观察结果，并按任务覆盖 D121 的 `-m`、`-smp 1/2/4`、block capacity 资源轴 |
| T4 | QEMU 故障注入：stale generation、资源耗尽、reply/cancel/freeze 竞争、provider crash、非法地址/权限 |
| T5 | 多 Thread、多 workspace 与 focus 在 `-smp 2/4` 下的深层并发、跨 hart wake/TLB/teardown 竞争；不代替 T3 的基本 enabled-hart 资源覆盖 |
| T6 | raw store 重挂载、unclean boot、journal replay、rollback/restart、clean shutdown receipt |

一个任务只有在其 `Required gates` 全部通过后才是 `VERIFIED`。宽泛的“QEMU 能退出 0”不能证明某个具体不变量；测试必须命中对应公开状态或故障结果。

## 3. 当前基线，不是目标完成状态

2026-08-20 审计得到的当前事实如下：

| 区域 | 可复用证据 | 仍违反的目标边界 |
|---|---|---|
| boot/HiveBase | RustSBI → HS → VS 启动、G-stage、workspace frame/rotation、多 hart 机制、virtio 探测已经存在 | RAM 与设备各自解析 DTB、单 range/固定 fallback/ceiling、固定启动 hart 集或静默截断、固定 virtio 槽、raw workspace syscall passthrough、固定映射、QEMU loader、focus 与 terminal 尚未事务化 |
| SoS kernel | VU trap、定时抢占、独立 Sv39 根、Process/Thread/TrapFrame 分层、per-Thread kernel stack、线程级 Ready/Running/Waiting、基本 IPC/PTE 操作已经存在 | 每进程仍只有一个初始 Thread；PID IPC、跨进程写 VA、2MiB map、0–12 分发、exit 仍立即 finalization、raw console/time/workspace syscall |
| services | PM/MM/IPC/assembler/store/VFS/blk/net/shell 均能作为 VU 运行 | well-known PID、PM 场景编排、payload 身份、裸 HPA/GPA、生产 VERIFY 分支、服务权威交叉 |
| storage/fs | lore 子集、raw `DiskBackend`、FAT32、ramfs/lorefs、virtio-blk 和文件命令有 host/QEMU 证据 | Package Store、AssemblyHead、boot pivot、typed VFS handles、DataGrant、symlink、单一 durable boundary 尚未形成 |
| apps/runtime | 多个 Rust 命令、argv/env、flat native app、手写 WASM Core 解释器可运行 | 不是 ScriptOS Native ELF/Component ABI；stdio、PATH、pipeline、completion 仍依赖旧服务协议 |
| tests | 本轮 host 基线：fs 15、net 17、sos-services lib 22、apps 51、lore-store 16、mem 13 均通过 | 大量测试固定旧 Message/PID/地址/日志文本；生产代码包含 VERIFY 场景；尚无 formal ABI、D90、pager、terminal/power fault matrix |

历史 raw lore disk 实现候选已经进入 Git；它只能作为机制证据。在被当前 STORE-1/BOOT-1 任务吸收并通过对应验证门以前，不得据此宣称目标持久存储已经完成。

## 4. 模块边界和所有权

不因为计划重写就先拆更多 crate。现有 crate 能表达边界时直接重构；只有出现无法通过依赖方向约束的真实循环，才提出新增 crate 的 ADR。

临时§166记录一项实际平台边界裁决：完整Native验证依赖host packaging中的六模块，Native服务
不能依赖包含文件系统/工件构建的std库；这些算法也不属于shared wire schema。原六模块整体迁入
`no_std + alloc package-native-core`，host与Native共用唯一实现。此处不新增provider或authority，
也不把heap/Endpoint/装配求解并入该核心；具体理由与验证见临时决策文档。

| 模块 | 目标职责 | 禁止进入 |
|---|---|---|
| `crates/shared` | formal kernel ABI 与跨进程 wire schema；只放 versioned POD/newtype/常量和布局测试 | 进程表、provider 策略、路径解析、分配器实现、旧兼容翻译 |
| `crates/sos-kernel` | trap、Thread 调度、handle/object、IPC/wait、AddressSpace/PTE、中断、D90 机械提交 | 包/VFS/device/random/terminal/workspace policy、PID 服务字典、场景 harness |
| `crates/hivebase` | 单一 BootGeneration DTB resource inventory、HPA/G-stage/workspace/设备所有权、hart bring-up、BootMonotonic、focus 与 machine power operation | 包版本、进程依赖、terminal parser、文件事务、各模块独立硬件配置表 |
| `crates/sos-services` | PM、MM、assembler、Package Store adapter、Identity/Credential、Workspace Environment Service、VFS、terminal、driver 等 VU provider | 通用 syscall ABI 所有权、隐藏内核旁路、VERIFY 场景 |
| `crates/packaging` | host工件构建及AssemblyRevision/NativeLoadPlan校验与求解，复用Native完整内容验证 | runtime持久后端、内核对象、进程表 |
| `crates/package-native-core` | host/Native共用的完整ELF、ABI/profile、provenance和包存储映射验证 | 文件系统/IPC、runtime heap实现、发布与执行authority |
| `crates/security` | typed Grant、rights 交集、deadline/delegation/revocation 的纯规则 | 用户数据库、随机数实现、内核 handle table |
| `crates/mem` | 可复用 allocator 数据结构 | workspace commitment、页表或 pager policy |
| `crates/fs` | backend-neutral VFS/inode/resolver 与具体 filesystem adapter | caller 身份伪造、进程 PID、assembler provider 选择 |
| `crates/lore-store` | 内容寻址、revision、branch、raw backend 和恢复原语 | workspace assembly policy、进程启动、VFS ambient namespace |
| `crates/virtio-blk` / `crates/net` | 驱动/渠道机制和受控 queue/data plane | 向普通应用暴露 MMIO/DMA、系统级授权策略 |
| `crates/runtime-wasm` | versioned WASM engine/validator/adapter | ambient WASI 权限、独立系统调用模型 |
| `crates/apps` | 普通 Native/WASM 包和 shell 实现 | 固定 PID、裸 UART、HPA/GPA、生产控制面特权 |
| `crates/boot` | machine/workspace boot generation 入口、镜像装配与外部 harness 启动 | 运行期 package/exec/VERIFY 策略 |

## 5. 依赖主链

任务按下面的前置条件推进。表中的“依赖”是强依赖；没有列出的 host-only schema/test 工作可以并行，但不能提前把未完成对象暴露为正式 runtime API。

| 阶段 | 主任务 | 强依赖 |
|---|---|---|
| P0 | 权威计划、外部 harness、基线门 | 架构 D66–D121 |
| P1 | Native ABI、Process/Thread、handle/Grant、wait/time、IPC、D90 | P0 |
| P2 | 单一 DTB resource inventory、4KiB AddressSpace、MemoryObject/commitment、pager、设备受控数据面 | P1；inventory substrate 先于同阶段 MM/device consumers |
| P3 | PM-first BootServiceSet、persistent store、Entropy、Identity/Credential、Package Store、assembler、Native ELF/WASM、StartCommit | P1 + P2 |
| P4 | typed VFS/namespace、data/safe/tmp/mnt、symlink、容量与持久 revision | P1 + P2 + P3 |
| P5 | Workspace Environment Service、stdio/ByteChannel、TerminalSession、workspace focus、多 shell | P1 + P3；文件重定向与 cwd 再依赖 P4 |
| P6 | workspace stop、machine power、durable clean/unclean | P1 + P3 + P4；terminal 收口依赖 P5 |
| P7 | 跨 workspace identity/group、审计、完整 device lifecycle、网络与分布式接口收口 | 相应 P1–P6 基础闭环 |
| P8 | C7/M1 删除与后续长期收敛 | M1 删除只依赖相应替代切片和 C6 出口；完整目标的全矩阵/文档收敛再依赖 P0–P7 对应实现 |

## 6. P0：权威重置与测试边界

### P0-A 重写权威计划

- **Status**：`VERIFIED`
- **Output**：本文件。
- **Done when**：旧任务日志不再作为当前路线；所有 D66–D121 都能映射到后续任务和验收门；Git 保留历史。

### P0-B 把 VERIFY 迁出生产服务

- **Status**：`IMPLEMENTED`
- **Progress (2026-08-20)**：已经建立独立的
  `crates/boot/verify-formal-abi.sh`。它从 production binary 外部执行 shared
  ABI host release tests、RISC-V kernel release build、ELF 常量检查、ABI
  格式检查、架构债务门和 `git diff --check`，因此 ABI/CORE 的第一条外部
  harness 已经形成。完整 QEMU `run.sh` 仍然消费公开启动链，但 PM、assembler、
  store、VFS、shell 内的历史场景编排尚未迁出，所以这里只能标
  `IMPLEMENTED`，不能标 `VERIFIED`。
- **Goal**：建立 host/QEMU 外部 harness，通过独立 test BootGeneration/AssemblyRevision、正式启动输入、公开 endpoint、fault injection handle 和日志/状态检查驱动验证。
- **Change surface**：`crates/boot` 下的运行脚本、测试 boot bundle 与独立 package/assembly 配置；删除 kernel/PM/assembler/store/VFS/shell 中的 `mode == A/V/D/N/VERIFY` 场景分支和内嵌 probe image。
- **Invariants**：production kernel/service binary 不因 test mode 选择另一条权限、存储、random、退出或 provider 路径；probe 是 test generation 中的普通 PackageRevision/Action，deterministic provider/seed 只能由专用 test AssemblyRevision 显式绑定。
- **Required gates**：T0–T3；NORMAL 与 test generation 使用同一公开 ABI/状态机；搜索确认生产内核/服务无模式分支、内嵌测试程序、场景 PID或固定步骤编排。
- **Migration note**：在 P1 尚未提供正式启动/endpoint 前，旧 harness 只作为 Git 回归证据；不得为了提早运行 formal probe 把新测试模式接入 production dispatcher。新的 closed-world test generation 准备完毕后一次替换旧 harness/runtime。

### P0-C 基线与架构违规扫描

- **Status**：`IMPLEMENTED`
- **Progress (2026-10-06，限定大页分类)**：沿原 checker 的严格分类入口，按 path 与完整
  source 仅排除 DTB RAM-union 和 checked Native host placement 两条数值 fixture；保留真实
  MEGAPAGE/map_block/unmap_block 与旧布局，不改 baseline。初始4315的156项、当前60的463项
  完整 eligible 输入与固定Git逐字相等，同一最终规则实际计数分别236/236、235/236；14个
  host控制及 strict/引用/diff通过。当前default/details仍RC1（PID808/800、raw624/610），
  expect-zero仍拒绝。原F1/D90日志的三项回归含fixed237/236，历史摘要漏项勘误见
  [独立审计](reviews/20261006-debt-regression-delta-review.md)，实施与逐成员证据见
  [本项收据](../architecture-debt-fixed-megapage-scope/evidence/20261006-fixed-megapage-scope.md)。
- **Progress (2026-08-20)**：`crates/boot/check-architecture-debt.sh` 已把十二类
  旧路径固化为 `architecture-debt-baseline.tsv`；默认门禁止任一计数上升，
  `--expect-zero` 是 FINAL-1 收敛门，`--details` 可定位命中。脚本语法、当前
  baseline 正向和 zero-mode 负向均已验证，并已接入外部
  `verify-formal-abi.sh`；多数类别仍非零，`--expect-zero` 尚未通过，也没有接入
  最终 CI，所以不标 `VERIFIED`。baseline 只允许随删除下调，禁止为通过检查
  而抬高。
  CORE-1 完成后已经把 `process_context` 从 21 锁到 0、`pid_message_ipc`
  从 828 锁到 819、`fixed_megapage` 从 237 锁到 236、
  `cross_process_uaccess` 从 3 锁到 2；其中第一类已经清零，后续提交不能恢复
  混合 `ProcessContext`。
- **Goal**：把旧 PID、syscall、裸地址、固定映射、raw UART、VERIFY branch 和 direct SRST 形成可机器检查的 debt list。
- **Output**：harness 中的负向扫描规则；每个后续任务完成时必须让对应计数归零，而不是只更新注释。
- **Required gates**：T0–T1；扫描允许显式标记的历史 fixture，但禁止目标模块新增命中。

## 7. P1：formal ABI 与微内核主干

### ABI-5 Native kernel ABI v5.1

- **Status**：`ACTIVE`
- **Architecture**：`docs/architecture/kernel/faults-and-interrupts.md` §2.24 / D110。
- **Progress (2026-08-24，v3前身机制)**：已建立 Native ABI 与
  `shared::kernel_abi`的首个正式候选；固定revision/class、`a7=0/1/2`、寄存器槽、
  `(slot,generation,type)`、status、descriptor/attachment/wait wire layout，
  并实现无副作用寄存器第一阶段 decoder。shared host release 线级测试 14/14，
  rustup stable 的 `riscv64gc-unknown-none-elf` release build 通过；kernel
  `entry.S` 的 ABI `.equ` 由 `global_asm const` 直接消费 Rust 常量，ELF `nm`
  当时实证revision=3、call=0/1/2、slot/generation=24；D127要求在开放production前原子重生为v4，
  这份旧revision ELF证据不能作为ABI-5出口。CORE-1 已把实际 trap
  runtime 切到 kernel-owned `TrapFrame`、per-Thread kernel stack 和独立 satp
  projection，并固定 integer-only `sstatus` 清洗。0/1/2 formal dispatcher 已接到
  production trap，并按 ProcessAbi 与冻结的旧 0–12 分流；但尚无 D114/C3 输入可
  铸造完整 ScriptOsNative 进程，历史 runtime 仍在运行，所以保持 `ACTIVE`，不得
  宣称系统已经激活Native ABI。D113 已把 type 9 重定为 StartPermit、增加
  LaunchAuthority 17，并从目标机制删除 generic KernelPermit/GrantSnapshot。
  当前仓库没有 C SDK，不为不存在的消费者新增一份手写 C 常量副本。
- **Progress（2026-08-27，v3 BootRootReady mechanism，v4原样继承）**：`current_execution`
  增加唯一 canonical `BootRootReady`：调用方只传非零 256-bit ready-contract
  digest，身份必须由 current Live StartFact 派生，SYSTEM MM 仍只走 memory-handoff
  联合门。shared decoder、typed Native client与mechanism已经闭合；D127只推进outer ABI revision/
  HandleType，不改变该operation wire，也不保留v3 decoder；
  production BootGenerationLedger+WaitCore 接线前 formal trap 无副作用拒绝，不伪造
  receipt。同一 revision 预留 StartPermit `CommitEligible|Terminal` wait interests，由
  BOOT-1 的联合 ledger/wait gate 落地。
- **Progress（2026-08-27，WaitOne inline fast path）**：当时v3尚未激活，因此直接把保留的
  `wait_control operation=4` 固定为 canonical `WaitOne`，不保留此前不存在的旧解释。
  target/interests/observed sequence 使用 `a3..a5`，spec count、`a4.high32` 与 `a6`
  必须为零；成功固定返回 user-key/spec-index 0。后续对抗审计发现“只返回 sequence/index”无法
  让多-bit interest 的调用方判断哪个 predicate 成立，现已在同一尚未激活的 ABI v4 中把
  `a3.high32` 固定为与 sequence 同 snapshot 的 readiness level、`a3.low32` 保持 spec index；不保留
  旧 zero-high-half 解释。sequence-only change 可返回 level=0 的 spurious success，非零 level 也只
  用于选择下一次 typed operation，不取代其 authority recheck。shared decoder、typed Native client 与
  production formal dispatcher 只把它投影为单条 WaitSpec，随后复用同一 WaitCore；host
  证据证明它与单项 Buffer-backed WaitMany 的 ready/register/wake/terminal 语义等价，并在
  非法 shape、错权和错 interest 时零 registration。C3 PM 因此无需为等待 child
  StartPermit 增加 boot-only Buffer source 或专用 wait syscall。
- **Progress（2026-08-27，BootMonotonic Clock v1 typed read）**：现有 `HandleType::Clock`
  直接固定 exact interface/revision/operation-set、`ReadNow` bit0 和 operation 1 `Now`，不新增
  TimeAuthority 或旧 time syscall。boot plan decoder、semantic policy 与 machine-facet mint
  分三层 fail closed；formal dispatcher 从 current Live StartFact 取得 Process/LifecycleEpoch，
  用同一 kernel-owned snapshot 完成 grant/revocation/active-facet/ClockEpoch 复核并返回
  `(ticks, ClockEpoch)`。`runtime-native` 只产生 zero-deadline canonical call，并把 success 收束为
  非零 epoch 的 typed instant与checked-add deadline。host 证据覆盖错误 interface/revision/
  operation-set、Prepared、跨 owner/lifecycle、错 epoch/right/shape 均零调用。production
  `ObjectAuthority` 仍显式拒绝 Clock：root-bound facet producer + active facet + composite router
  未在 C3 接线前，不得把只有 kernel 内部 snapshot 的状态宣称为可供 VU 调用的 Clock v1。
- **Decision（2026-08-27，D127 MemoryControl/ABI v4）**：现有device layout projection只有
  crate-private“trusted MM adapter”，不能证明生产caller。直接推进Native ABI到revision 4并分配
  `HandleType::MemoryControl=20`；boot storage另增`BootHandleSourceKind::MemoryControl=9`，必须与唯一
  BootMemoryHandoff同处exact MM root。control object在initial table中Prepared，D115联合MM Ready才
  激活并绑定registry/control epoch；不可Close/Restrict/transfer，MM death先Revoking。当前interface直接为
  v3：Project/Cancel/Observe/Acknowledge四项device-layout operation、machine-approved pinned DMA
  publication与MM-selected non-DMA Endpoint bulk publication；它不授权普通map/protect、MMIO或物理地址。
  旧interface v1/v2、Native ABI v1–v3和旧BootGeneration均不保留decoder或兼容支路。
- **Progress（2026-08-27，Native ABI v4.1 wire/type closure）**：Rust单一常量和formal kernel ELF
  assertion已原子推进到revision 4，`HandleType::MemoryControl=20`、四项operation/right、exact
  Buffer word schema、AddressSpace generation selector、reservation observation与runtime typed call/result
  已固定；通用Close/Restrict/Duplicate和table-to-table transfer均拒绝type20。SYSTEM root
  PackageRevision因ABI revision进入identity domain而生成新的v4黄金向量，不保留v3 package identity。
  formal host/cross/ELF/debt门通过。该阶段本身尚无boot producer或active authority；其后机制与
  production dispatcher 切片已补齐，但 ordinary boot 仍不会产出可调用实例，不能把 route 存在误报为
  当前系统已经激活 MemoryControl。
- **Decision（2026-08-29，D109 caller domain / Native ABI v5 hard cut）**：Entropy安全审计确认
  `WorkspaceGeneration`在`LaunchAuthorityScope -> ExecutionContext`处被降格为WorkspaceId，received
  Endpoint ObjectRef/Epoch也在`InvocationBinding -> ReceivedInvocationEnvelope`处丢失。二者都是所有
  provider可能需要的kernel-sealed调用事实，不能做Entropy私有旁路。当前ABI-5任务的最终出口因此固定为
  `KernelABIRevision=5 + ReceivedInvocationEnvelope v2`：ExecutionContext/BoundExecutionContext/
  SealedCaller统一持有既有WorkspaceGeneration；56-byte ReceivedCallerIdentity把12..16改为nonzero
  generation；envelope header在64..80加入Endpoint slot/generation/epoch，header/max变为192/400 bytes。
  `BootRootLaunchSpec.workspace_generation`作为重复authority删除，scope只从`context.workspace`派生；
  materializer/context/start equality都比较完整WorkspaceGeneration。`hash_sealed_caller`同步换域并纳入
  generation，`DelegationChain root/delegated v2 -> v3`；直接编码BoundExecutionContext/StartFact的
  digest在本切片精确推进：`BootRootObjectSet v1->v2`、`BootMemoryObjectRegistry v1->v2`、
  `BootCapacityJournal v2->v3`、`BootRootMaterialization v2->v3`、`BootResidentRootSet v1->v2`、
  `BootMmHandoffCommit v1->v2`、`BootMmMemoryControl v2->v3`与`BootMemoryImportOperation v1->v2`。
  `BootMaterializerRollback v1`不编码ExecutionContext，本切片不改；后续SystemSecret必须在这些已升级
  domain之上再次换版，不能在同一版本加入class。
  v4/envelope-v1 decoder、target和所有正式Native root
  package identity已在同一切片删除/重生，没有保留双轨。`native-abi-v7.1.md`现已记录
  仓库唯一wire，旧文档路径和全部现行引用也已原子刷新。
- **Progress（2026-08-29，Native ABI v5 identity/wire hard-cut gate完成）**：
  `KERNEL_ABI_REVISION=5`、`ReceivedInvocationEnvelope v2`与192/400-byte边界已进入shared decoder、
  runtime-native和kernel Receive copyout；WorkspaceGeneration从LaunchAuthority/BootExecutionContext贯穿
  ExecutionContext、StartFact、SealedCaller与received identity，零generation在普通authority mint和
  BootRoot draft观察前均失败关闭。received Endpoint ObjectRef/Epoch来自exact live route，不接受payload
  回填。重复`BootRootLaunchSpec.workspace_generation`已删除，delegation换v3，八个直接编码context/start
  fact的boot domain按上一条裁决升代，rollback与opaque outer domain保持原版本。v4文档路径、decoder、
  target和兼容分支已删除，五个现有SYSTEM root按v5重建；host、RISC-V、自定义ScriptOS target、ELF符号、
  package producer与architecture-debt联合门全绿。该进度完成ABI-5的hard-cut输入门，但不代表旧production
  runtime已切换；本任务保持`ACTIVE`直到C3 test BootGeneration消费v5 root、C7原子删除旧0–12世界。
- **Progress（2026-08-27，SOSIHPL3/MemoryControl boot authority）**：InitialHandlePlan 已无兼容分支
  推进到`SOSIHPL3`，`source_kind=9`只接受MemoryControl v3完整rights、nonzero budget和零resource/source/
  delegation/units；semantic verifier要求全bundle恰好一个、非PM、machine policy批准并与唯一
  BootMemoryHandoff同处exact MM root。materializer现铸造独立bounded control object、以exact MM
  generation/root/role/Process/LifecycleEpoch/AddressSpace/registry绑定，安装进BootStaged table并反绑
  InitialHandleTable snapshot；producer失败、整表rollback和PM对未启动MM的whole-generation sweep均经
  typed authority逆序回收，不把type20送入generic object fallback。
- **Progress（2026-08-27，D115 joint activation/MM D90）**：MM StartCommit后control保持Prepared，调用
  返回`WrongState`。Ready preflight把exact control与Armed handoff、完整StartFact、registry/table和
  kernel-derived object-generation ControlEpoch全等绑定；不可失败半依次提交MM private registry、退役
  materializer、消费handoff、激活control、在ledger保存handoff/control双摘要，最后发布Ready。失败和
  import-window scrub重试期间control/ledger保持Prepared/zero digest；丢回复观察必须同时匹配两份事实。
  普通started-root D90现拒绝SYSTEM MM，专用MM D90从live table解析唯一control并在lifecycle freeze前
  推进Revoking。MM已启动未Ready时的PM generic sweep也先fail closed，防止泄漏Armed handoff/import图。
- **Progress（2026-08-27，D127 MemoryControl production dispatcher）**：唯一 formal route 已在读取
  descriptor 前联合证明 ledger Active、current Live SYSTEM MM StartFact、Process-local handle grant，以及
  ledger 在 MM Ready 时持久化的 exact Active MemoryControl fact/digest；后者全等绑定 object、ControlEpoch、
  InitialHandleTable snapshot 与 registry digest。descriptor Buffer 只复制一次，AddressSpace identity 仅作
  target selector。Project按页数核对operation budget且只发布layout reservation，不创建PTE或接受HPA/GPA；
  Cancel/Observe/Acknowledge各消耗1 unit。Observe从lifecycle generational slot返回canonical
  `DeviceReserved|Prepared|DeviceLive|DeviceClosing|Released`，不接受MM自报attachment/mapping事实。host
  状态/权限/过期/预算/重放 host 证据及 cross/ELF/debt 门已闭合；legacy boot因ledger不进入Active仍不可达，
  未增加synthetic control或测试激活旁路。D127/ABI-5继续保持`ACTIVE`，随后补齐Revoking后的pager/device/layout
  receipts与Retired/finalize gate，以及materializer-aware的“PM在MM Started但未Ready时死亡”整图teardown；
  这些完成前不得把generic D90、role check、普通Close或直接函数调用当兼容桥。
- **Architecture correction（2026-08-28，D127 DMA runtime policy ownership）**：不再让op5在运行时回借
  会随boot source/materializer退休而消失的`BootRootPolicy` resolver。semantic verifier必须在source lease
  存活期保留每个root的完整canonical DMA profile；所有初始producer取得exact ObjectRef后，materializer把
  完整profile、per-root set digest与该root唯一初始Device ObjectRef移动进同一个MemoryControl Prepared
  journal。Ready gate验证canonical数量/顺序/digest并把journal纳入Active fact；此后MM registry只作投影，
  profile key只作selector。production op5只联合Active ledger/MemoryControl、resident/object authority及
  `Live DeviceGenerationOwner`，不接受第二个policy参数、不新增Policy Store或兼容dispatcher。Device
  close/replacement、profile/request漂移和lost-success必须由同一事务fail closed或exact-idempotent恢复。
- **Progress（2026-08-28，D127 boot DMA联合发布门）**：MemoryControl op5的kernel-private composite现从
  Active ledger重解started-not-Ready driver，读取Active MemoryControl封存的完整profile，再联合核对
  exact InitialLayoutSeal、完整RW+NX ZeroedPrivate mapping、逐页resident/source-lease identity、唯一
  Device及其OS/HiveBase workspace；MM HandleTable容量在任何HS effect前确认。pin/resident/operation/
  `DmaReserved`与provider-local Buffer handle由同一恢复事务发布；相同generation/process/request/profile
  重放只返回同一object，不同request id或profile selector漂移零HS调用失败。旧的boot-runtime直接pin wrapper已删除。
  production trap已把op5导入同一aggregate的专用短事务；不持有resident/Device owner的generic layout
  dispatcher仍显式`UnsupportedOperation`，不能成为旁路。本轮复核纠正了“只差安装owner”的过度表述：
  本条记录的是当时的checkpoint：彼时`formal-c3`仍是Empty ledger，必须先由真实raw entry在唯一`ProductionRuntimeAuthority`完成generation
  begin/bind/materialize并把Frozen generation的operation/session/control token一次放入aggregate的`Armed`
  槽，再完成PM-first与SYSTEM MM Ready；首个实际发布Device的post-MM root StartCommit只负责把同一槽转为
  `Live`。完整DMA profile已随MemoryControl从Prepared推进到Active，随后才与op5 route原子开放。禁止在空ledger上
  预装authority或用静态profile/fixture补洞；SYSTEM MM Acquire在完整顺序
  到达以前仍不可production-reachable，但缺口是raw generation尚未建立Active/Live事实，不是op5 ABI
  路由缺失；这项raw-generation/PM-first缺口已经由本节顶部所述production call graph关闭。MM artifact内的typed
  Acquire实现不能作为绕过该切换门的可达性证据。
- **Decision（2026-08-28，SystemMemory bulk publication）**：SystemMemory caller只提交nonzero request id与
  `BulkBufferProfileKey`；provider、GVA、页集、mode和rights均不能由caller自报。SYSTEM MM从sealed machine
  profile、active import registry和InitialHandlePlan Endpoint client解析唯一provider，在provider
  LayoutWindow中随机选择并封存runtime `VirtualLayoutReservationId + GVA`。MemoryControl直接推进为v3并
  新增op6 `PublishBulkBufferWindow`：descriptor固定owner AS/Process、request/profile key和上述provider
  reservation/GVA；kernel重新派生provider identity、length/mode/rights，联合owner resident mapping、
  provider layout/PTE、双方StartFact、Endpoint generation与Buffer custody后一次发布。相同请求只能恢复
  首次projection/ObjectRef/grant，lost reply不得重选地址或滚动deadline。缺少sealed target projection
  import时fail closed；禁止由kernel静态resolver、caller payload、第二个Buffer服务或新HandleType补旁路。
- **Decision（2026-08-27，production IPC dispatcher 原子边界）**：Endpoint Start/Send/Receive 只能由
  一个联合 runtime composite 同时观察 Active BootGeneration、exact generation policy registry、Live
  caller/provider sealed identity、IPC/Object/Wait arenas 与所需 Process-local HandleTable。provider 先由
  Endpoint publication 解析，之后才投影 table；跨 Process 使用不重叠双表，同 Process 使用单表 transfer
  transaction，禁止为复用双表 helper 制造两个 `&mut`、拒绝 self attachment 或把 raw handle 塞回 payload。
  Receive 以 envelope revision 作为 copyout commit marker：先清零 revision 并 fault-safe 写 body，失败零
  queue/handle publication；随后不可失败提交 FIFO/Reply/attachment/audit，最后在同一 range permit 下写 revision。
  post-commit marker fault 是 kernel invariant failure，不允许把已经提交的 request 伪装成用户态 copy error。
- **Progress（2026-08-27，production Endpoint Start/Send/Receive dispatcher）**：capability mechanism 已补齐
  single-table request attachment 的 prepare/publish/abort 对称事务，self Move/Delegate/DelegateExact/Borrow 不再需要重叠双表
  借用；Receive 以 revision marker sink 在 FIFO/handle publication 前完成可失败 body copy，提交后只执行受同一
  permit 保护的 marker store。`proc` 内唯一 composite 先从 Endpoint publication 导出 provider，再联合 Active
  ledger、exact registry、Live lifecycle identity、IPC/Object/Wait authorities 与一张或两张不重叠 table；formal
  trap 同门交付全部 WakeBatch。host 同进程/fault/retry 证据和 cross/ELF/debt 门已闭合后，三项 operation 才视为
  dispatcher 已接线。普通 Assembler/boot Endpoint producer 与进入 Active 的 production generation 尚未完成，
  所以 legacy boot 仍无可调用 Endpoint、无副作用 fail closed，不得把路由存在误报为系统 IPC 已激活。
- **Next gate（IPC production binding）**：先让正式启动链原子发布最小 SYSTEM Endpoint/MemoryControl graph 并进入
  Active，再在同一 authority 模式下接 Invocation Cancel/TakeResult、Reply Commit、Endpoint meta 与普通退出
  provider-death/D90。不得先开放无 attachment 子集、另设 synthetic peer table、复活旧 dispatcher，或把
  Receive 退回“先 pop 再 copy”的半实现状态。
- **Goal**：在 `shared` 中固定 `KernelABIRevision`、`TrapAbiClass`、三类 logical call、`KernelStatus`、typed raw handle、deadline、invoke/wait/current-execution 的有界 wire 类型；同时建立独立 ABI 规格。
- **Must include**：
  - exact revision 与 fail-closed mismatch；
  - handle `(slot,generation,type)` 布局和 invalid/retirement 规则；
  - target type 决定 operation schema，不建立全局万能 opcode；
  - transport status 与 provider result 分层；
  - 所有 descriptor 固定长度、无递归 pointer、checked count/offset；
  - RISC-V argument/result/preserved/clobbered register 契约和 `sepc/sstatus` 规则；
  - 未知 call 无副作用返回，不杀进程。
- **Not included**：旧 0–12 翻译、Linux syscall、VFS/terminal operation、任意用户 pointer。
- **Required gates**：T0–T2；size/alignment/discriminant/roundtrip/invalid-bit tests；Rust/assembly 从单一常量来源消费；若以后引入 C SDK，只能从同一来源生成 header，禁止手写第二份数值；ABI 规格和代码逐字段一致。
- **Exit cleanup**：当 P1 runtime cutover 完成时，删除 `shared` 顶层旧 syscall/Message/Error；不得留下 runtime dual ABI。

### CORE-1 Process、Thread 与 trap frame

- **Status**：`IMPLEMENTED`
- **Depends on**：ABI-5、P0-B。
- **Architecture**：`docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.1–2、`docs/architecture/kernel/faults-and-interrupts.md` §2.24.7 / D100/D110。
- **Progress (2026-08-20)**：第一轮纵向切换已经完成。
  - `Process` 只保留 `Live/Vacant/Retired`、地址空间 satp、迁移期 IPC queue/watcher、
    initial Thread、live-thread count 和 generation；寄存器、PC、wait 和调度
    状态已经全部移出。
  - 独立 `Thread` 表持有 `TrapFrame`、`ThreadState`、Process 归属、generation、
    `ExecutionClass`、WaitResult/FaultWait reserve；调度器只选择 Ready Thread。
    当前保留“一 Process 一个初始 Thread”兼容切片，没有伪造已经支持多线程。
  - 每个 Thread 有独立 16KiB kernel stack。汇编只从
    `CURRENT_CTX`、`CURRENT_ADDRESS_SPACE_SATP`、
    `CURRENT_KERNEL_STACK_TOP` 三个投影恢复状态，`satp` 不再塞进 trap frame。
  - trap entry 先保存 `t1` 和全部整数寄存器，再把 `sscratch` 清零进入 kernel
    domain；内核态 trap/错误重入确定性进入 `kernel_panic`，已经删除按 `sepc`
    地址猜测来源的 `trap_from_s`。返回清 `SPP/SIE/VS/FS/SUM/MXR`、置
    `SPIE`，当前只允许 `NativeRv64Integer` execution class。
  - 旧 IPC queue 仍属于 Process，但空 recv 只把当前 Thread 置为
    `WaitingLegacyIpc`，send 只把 exact waiting Thread 变回 Ready。退出路径已经
    固定 `FrozenForProcessExit -> resource revoke -> ThreadExited/finalize ->
    Process Vacant | Retired` 的单 hart 原子顺序；D90 completion/receipt 尚未实现。
    Process/Thread generation 不再 wrapping；最大值对应的槽在退出时永久
    `Retired`，不会回到 1 形成 ABA。
  - T0/T2/T3 证据已经通过：无 warning 的 RISC-V release build、ABI/债务门、
    完整 QEMU VERIFY（超过 2100 次切片、IPC 阻塞唤醒、fault/exit、双 workspace、
    最终 SRST）全部成功。P1 已在既有 QueueFull→yield 调度点把 x1–x31 置为互异
    canary，并故意使用不可作为 kernel stack 的用户 `sp=0x202`；恢复后先完整快照
    再逐寄存器比较，日志给出 `GPR31_OK`，证明当前 integer trap frame 和
    kernel-owned stack 经真实 yield/schedule 往返保持。它不替代所有 formal
    operation 的 clobber/preserved 契约测试。
  - QEMU 同时暴露出串口 `putstr` 会被 VSTI/HiveBase 输出分裂，外部 verifier 已按
    “完整行或 exact 唯一前后缀”处理，不把日志原子性当内核语义。尚缺真实两
    Thread、最后线程 `1 -> 0`、同步 kernel-fault/nested-trap 负向和 T5 多 hart
    竞争，因此状态是 `IMPLEMENTED` 而不是 `VERIFIED`。
- **Goal**：把当前 `ProcessContext` 拆为 Process object 与 Thread object；每个 Thread 有 kernel-owned trap frame、kernel stack、调度状态、FaultWait/wait-result reserve 和 execution class。
- **Required invariants**：trap entry 在使用任何用户可见寄存器前保存契约要求的完整状态；`tp`、FPU/vector policy、`sstatus` 和返回清洗明确；Thread 单所有权；Process `Live` 不等于 Thread `Running`。
- **Required gates**：T0–T5；单线程行为无回归；两 Thread 交替、preempt/yield、同步 fault、最后线程 `1->0`；寄存器 canary 和 nested interrupt 测试；Atlas/源码扫描确认调度器不再以 Process state 代替 Thread state。
- **Deletes**：`ProcState::{Running,Blocked,Exited}` 的混合语义和按 `sepc` 地址猜测 trap-frame 所有权的临时路径。

### AUTH-1 generational handle table、ExecutionContext 与 Grant provenance

- **Status**：`ACTIVE`
- **Progress（2026-08-24，D113 formal 纵切）**：
  - 权威边界已经写进代码依赖：`shared::kernel_abi::RawHandle` 只定义
    `type:16/generation:24/slot:24` 线级编码；`security` 只实现 rights 集合、有限
    BootMonotonic deadline、budget、delegation depth 和 revocation stamp 的纯收窄/
    使用规则；真正的 slot、对象引用和 transfer 提交点只在
    `sos-kernel::capability`。没有把 kernel table 放进 shared，也没有把安全服务
    变成运行期鉴权中转站。
  - kernel 已有 fixed-capacity per-Process `HandleTable`（当前参数 32，不属于
    ABI）：entry 只持 typed `ObjectRef(kind, object slot, object generation)` 与
    `GrantCeiling`，不持内核裸指针或用户地址。它明确不是尚未绑定 subject/
    grantor/provenance 的完整 D70 Grant。generation 0 永不签发；Close 后推进，
    24 bit 用尽即永久 Retired；fresh/used-vacant/occupied/retired 分别产生
    `InvalidHandle`、`StaleHandle`、正常解析或 `StaleHandle`，type/rights 错误单独
    返回 `WrongHandleType`/`OperationDenied`。HandleTable 与 Process 故意不实现
    `Copy/Clone`，静态进程表逐槽 const 构造，避免按值复制整张 authority table
    绕过 Duplicate/Move。
  - Close、Restrict、Duplicate 已成为无副作用可测试机制。Close 不查询 provider
    存活性；Restrict/Duplicate 对 rights、deadline/ClockEpoch、budget、delegation
    逐项拒绝扩张并保留 exact revocation stamp。borrowed duplicate 保留同一
    BorrowScope，不能借 duplicate 逃逸。
  - 最多八项的 Borrow/Move/Delegate/DelegateExact 已有 batch 原子算法：先验证 raw/source、
    重复 source、ownership、全部 grant ceiling 和目标 table 容量，再进入无失败
    publish；Move 只在目标全部安装后摘除 source，Borrow 绑定非零
    invocation-local scope 并可统一回收，borrowed entry 禁止再次跨边界 transfer，
    Delegate 必须实际消耗一层深度。
  - `Process` 已真实持有这张唯一表；StartStageHandles、formal trap、IPC 与 D90
    都经 exact Process slot 访问，不再维护 authority shadow/copy。formal D90 在
    receipts 和 staging 全量 preflight 后 `close_all` 并调用真实 release hook；旧
    create 因没有 StartCommit 只创建空表，legacy exit 对任何非空 formal table
    fail-fast，绝不按 PID、镜像地址或服务名补造/丢弃 capability。
  - `ObjectAccess` 已成为 HandleTable 唯一的对象引用边界：Close/borrow cleanup/
    `close_all` 在 local slot mutation 同一 gate 调用不可失败 release；Duplicate、
    Borrow、Delegate、DelegateExact 在 table publish 前 retain，retain 前缀失败会精确 release 回滚。
    Restrict/Duplicate 的 formal mechanism dispatcher 已通过 typed BufferHandle 的
    Read right、ClockEpoch/deadline、revocation 与 exact 32-byte window 实际读取小端
    `GrantRestriction`，结果始终规范化为 `a0..a3`；非 meta operation 不回落旧 IPC。
  - 第一个真实 object arena 已落为 fixed-capacity `BufferArena<N, BYTES>`。每个 live
    槽持有不可变控制面字节窗口、exact object generation、kernel reference count 与
    revocation stamp；最后引用释放时清空窗口并推进 generation，用尽即 Retired；
    revocation epoch 用尽时进入只可 release 的 terminal-revoked，不能让 max-epoch
    grant 永久可用。
    `ObjectAccess` 已把窗口长度查询与有界前缀读取拆开：GrantRestriction 要求窗口
    恰好 32 bytes，WaitSpec 只要求至少覆盖 `count * 32`，两种 schema 不再共用含混
    长度语义。真实 arena 已走通 Restrict/Duplicate/Close 和 retain/release；这仍是
    mechanism object，尚未由 production StartCommit/operation 铸造 handle，也不冒充
    MM-backed 大数据面或 waitable object。
  - InitialHandleTable staging 已取代只支持 Move 的示范：只接受长期 `Move | Delegate`，
    拒绝 invocation-local Borrow。双表 preflight 后 Move source
    `Occupied -> Escrowed(exact generation)`，Delegate source 保持可用并为 target
    reservation retain exact reference，target 统一 `Vacant -> Reserved`。commit 在
    发布前重查全部 child Grant 的 revocation/deadline，随后一次发布 target、只推进
    Move source generation；abort 恢复 Move 原 raw/slot/generation/capability，release
    Delegate reservation，target generation 从未消费。operation key 已是 exact
    typed StartPermit；控制本次 launch 的 permit 不得 escrow 进自身未发布目标表，
    其它 launch permit 仍可 Move 给 PM 的 root DAG。generic KernelPermit 与外部
    GrantSnapshotId 已删除。
  - host release gate 已覆盖 5 个 GrantCeiling 规则测试和 25 个 AUTH object/capability
    mechanism 测试：跨表猜值、stale/ABA、type confusion、duplicate 扩权、delegate 深度、
    重复 source、target-full/retain-failure Move 半失败、Borrow scope 回收、死亡
    provider close、handle/object slot 退役、immutable Buffer 有界前缀与撤销、真实
    typed restriction、Move|Delegate staging、撤销/过期重查、commit/abort 与 retain/
    capacity prepare failure。RISC-V release build、ELF/债务门和完整 QEMU VERIFY（约
    2100 次切片及双 workspace close-out）通过。旧 syscall 文本债务同时从 87
    收紧到 84。
  - 2026-08-20 已收口此前 ABI 阻塞项：当时按 revision 1 修正 `HandleAttachment` 为
    40 bytes；该历史 revision 现已由 Native ABI v5.1 取代，当前规格仍为
    40 bytes，新增 `u64 operation_budget_ceiling`；该标量只在 exact
    `(HandleType, InterfaceRevision)` domain 内解释，CPU/内存/I/O 等多维配额仍由
    CallContext/BudgetSet 记账。Restrict/Duplicate 使用 `a6:BufferHandle` 指向
    exact 32-byte `GrantRestriction`，Close 无 descriptor/operation deadline，不能
    因 provider/object 死亡、授权过期或普通 IPC 资源耗尽失败。Rust layout、reserved
    bits、canonical meta shape 和 wire→GrantBounds 转换已有 host test。
  - StartCommit 权威目标已由 D113 重置：普通进程只能用 assembler scoped
    LaunchAuthority 生成 Move-only StartPermit，bootstrap/root 只能来自 immutable
    BootServiceSet handoff；PM 只协调/提交，不能补填身份。唯一提交点绑定 Process
    内部 ExecutionContext/HandleTable、AddressSpace 和首 Thread；InitialGrantDigest
    只进入 StartFact 审计，不成为运行期授权 snapshot。
    InitialHandleTable 使用 operation staging：Move 必须恢复 source exact raw
    handle/slot/generation，Delegate 必须持有独立 reference，Borrow 不得进入初始表。
  - D113 coordinator 规则已定稿：StartPermit 在第一批 staging 前可线性 Move；第一批
    成功 staging 后绑定 exact coordinator Process generation 并禁止再次 transfer，
    Commit/Abort 清空 staging 后解除 pin。协调者 D90 必须对 visible/reserved/escrowed
    permit 做闭包预检，与 wait freeze 原子提交 child abort；最后 observation release
    同样进入 lifecycle abort，禁止 Prepared permit 孤儿化。共用 attachment 最终预检已
    fail-closed 拒绝 IPC request/result 中的 StartPermit；production IPC 只有在
    composite release gate 接通后才可删除该门。
  - `objects::ObjectAuthority` 已作为 IPC 外的 Buffer composite：mint 后经
    `install_live` 进入 StartCommit 进程表，D90 finalize `close_all` 释放 arena
    引用。File/device 仍非本层对象。
  - Endpoint 析构 receipt 已收紧为 D90 opaque `IpcReclaimReceipt`：Live provider 标记
    后 freeze 固定需求，只有完整 `IpcAuthority::provider_died` 能铸造绑定 exact Process
    generation 的 receipt；lifecycle 已删除可代签的 `ReclaimDomain::Ipc` 枚举分支。
    finalize 的 `close_all` 经 `IpcAuthority` 释放 remaining Endpoint 引用，内核仍不在
    freeze/`exit_process` 内自行签发该 receipt。
  - formal 0/1/2 trap 已路由 LaunchAuthority/StartPermit、meta capability、Endpoint
    invoke/wait/current-execution；旧 ABI 仍在 production 运行，只有 C7 原子切换才
    会使 v1 成为唯一 runtime，当前不得称为已完成切换。
  - reply 返回 handle 时 caller table 满会在 terminal 前提交 `HandleTableFull`，
    provider Move source 与 ReplyHandle 保持原样，腾出 slot 后同一 Reply 仍可完成。
  - D90 freeze 与 WaitCore 已能在同一提交点拆掉 waiter（ProcessExiting，无 ready
    入队）。多 hart T4/T5 竞争仍未测。
  - 尚未完成：D114 BootGeneration/assembler 铸造 production LaunchAuthority、
    SYSTEM MM 的 ResidentPage/大 Buffer 数据面、pager/真实服务输入、T4/T5 并发
    故障测试，以及 C7 对旧 0–12/runtime 的一次性删除。因此本任务仍是 `ACTIVE`；
    production publication 和 formal trap 已存在不等于 Native ABI runtime 已切换。
  - **Architecture correction（2026-08-28，MM-backed Buffer custody）**：第三个真实
    block root不能以“Device/DMA机制已闭合”为由先生成一个只会初始化和Ready的artifact。审计时
    `BufferArena`只有immutable control与driver-private DmaWindow两种对象，D87要求的普通bulk
    `CallerOwned -> ReadBorrowed/WriteTransferred -> TerminalClosed(RestoreOwner|RevokeOwner)`没有production authority。正式形态不新增
    HandleType、Buffer服务、SharedMutable默认或IPC回调MM：SYSTEM MM在铸造bulk Buffer时先把exact
    MemoryObject window、owner mapping、Endpoint publication、provider Process/AddressSpace和provider侧
    transfer reservation和唯一`ReadBorrowed|WriteTransferred` access shape sealed成一份fact；两种
    shape在线级都使用Invocation-scoped `Borrow`，通用`Move`保持永久转移语义并对M1 bulk拒绝。
    production IPC outer gate把handle reservation、owner PTE
    downgrade/unmap、all-hart shootdown、provider mapping publication与Invocation visibility联合提交。
    Reply/cancel/deadline/provider death/D90按同一journal撤provider mapping并shootdown，再按sealed
    disposition与受信terminal cause选择恢复owner，或保持owner不可见并进入typed revoke/scrub journal；
    随后才撤下provider BorrowScope并关闭custody。owner handle从未永久Move，不另行重签发。清理不确定时保持Closing/Revoked，不能复用页。未实现这条联合门以前，MM-backed
    bulk Buffer attachment必须在任何handle/PTE effect前fail closed，block/store/rng/terminal数据面不得用
    control snapshot、裸VA或DmaWindow冒充。2026-08-28机制切片已在现有Buffer generation中实现
    single-target MM projection、不可见内部reference、单调operation high-water，以及
    CallerOwned/Prepared/Published/Terminating(action)/TerminalClosed(action)/Revoked状态；revocation/deadline/route等失败全部位于
    mapping effect前，mapping receipt后的本地翻转为同一mutation gate内的无失败提交。该切片仍是host-tested
    mechanism，不是production closure。lifecycle/VM/resident现已成为receipt唯一production构造面并绑定逐页
    resident identity与exact-hart shootdown；下一步把该receipt与generic handle reservation和IPC Invocation
    visibility组成唯一outer gate。作为该closure的机械前置，VM resident protect现已与
    map/unmap一致收束为move-only Prepare/Commit/Abort：prepare只占住exact leaf并保持原PTE，整批预检失败可
    无shootdown回滚，commit才改权限并完成exact-hart closure；ordinary protect不再保留即时PTE旁路。resident
    page authority也已增加同一页的custody journal：publication逐页要求exact owner是唯一attachment且无DMA/
    并发install，ReadBorrowed增加provider attachment，WriteTransferred线性替换owner；return再逆转，期间普通
    install/release/pin/recycle和旧authorization全部fail closed。lifecycle现另有双AddressSpace短生命
    mutation lease：M1 publication仅在owner exact current trap hart active、provider inactive时取得，
    return对称要求provider current、owner inactive；lease期间两侧
    activate/deactivate、D90和device mapping入口全部fail closed；identity绑定exact Buffer/Invocation/单调
    operation sequence。它关闭了多页PTE顺序提交被provider提前观察的执行窗口。
    SMP必须以scheduler rendezvous保留同一lease语义，不能删除gate或把全局锁当成跨hart安全点。
    lifecycle现已把原Device-only数组收束为唯一runtime layout ledger：Device/Bulk共享
    `VirtualLayoutReservationId` slot/generation，bulk projection绑定exact invisible Buffer generation、
    owner window和provider MappingRecord；相同identity跨用途重解释、provider区间重叠及两份Buffer消费
    同一reservation均拒绝，且D90按owner/provider双侧查询。Buffer arena也已增加不可见reserve/commit/abort，
    projection成功后的Live发布不再有失败边。多页VM/resident composite现已对ReadBorrowed与
    WriteTransferred实现双向prepare/abort/commit：publication按owner-all -> resident-all -> provider-all，
    return按provider-all -> resident-all -> owner-all；runtime只保留`BulkReserved <-> BulkPublished`，
    published fact与receipt绑定ordered ResidentPageId/GVA set digest、actual page count及exact operation，
    return重算并constant-time核对。mapping commit后execution lease继续作为move-only token留给outer gate。
    对抗性复核又识别出terminal执行投影缺口：publication仍只允许owner-current；return必须同时覆盖
    provider-current正常Reply、owner-current caller cancel与两侧inactive的deadline/provider-death/D90，且
    三者共享同一mapping composite，禁止后台即时unmap旁路。M1每个Invocation最多一份non-DMA Endpoint bulk Buffer，
    其余attachment仍走generic capability；bulk只允许有reply lifetime的Borrow，Move/Send/Delegate类拒绝。
    generic IPC现已完成机械拆分：Invoke/Send的全部fallible解析、policy、Invocation/audit/source容量、
    attachment reservation与FIFO/readiness重查形成move-only prepare token；token保存descriptor一次复制后从
    exact source capability解析的attachment facts。commit不可失败地发布完整attachment set、FIFO/readiness与
    Dispatched audit，abort恢复Move exact raw generation并释放retain/queue ref/charge/audit/wait source；新增
    host回归证明prepare期间provider不可Receive且abort逐字恢复table/FIFO。下一步把production Start路径改为
    消费该token。作为唯一outer gate的对象侧前置，`ObjectAuthority`现只投影bulk generation的精确
    custody phase与prepare/abort/preflight/commit窄门，不暴露`BufferArena`，control/DmaWindow也不能被升级为
    bulk数据面。mechanism outer prepare现已直接消费generic token固定的exact attachment/caller/provider/route事实，
    从Live StartFact取得两侧AddressSpace，拒绝第二份bulk、Move/Send/Delegate类，并把SYSTEM MM
    封入generation的exact access shape、custody和全窗口
    VM/resident prepare合成一个move-only token；commit在generic visibility前联合提交
    bulk Buffer/PTE/resident/custody并继续持有execution lease。多页回归同时覆盖control不升级、Delegate/重复
    bulk/current-hart不匹配的effect-free拒绝。mapping/outer prepare随后删除裸`u8 current_hart`参数，只接受
    lifecycle私有字段的opaque execution projection；production无constructor，测试witness不进入构建。
    formal publication现已把同一scheduler快照中的Running Process/Thread/satp与bootstrap导入的不可变
    decision-vHart合成强`CurrentHartExecutionProjection`；lifecycle反查Live slots、root/ASID、satp与exact
    VM active bit后才铸造opaque bulk projection，legacy/no-scheduler固定返回None。outer production prepare
    只在发现真实bulk attachment后取这份强事实，普通capability调用不受影响。Reply/cancel/deadline/
    provider-death/D90的mechanism现已分别消费current或quiescent投影；production下一步把这些入口接入
    formal trap/timer/D90 coordinator。scheduler active-AS 不再用可分离的
    activate/deactivate 半边，而是先做target translation/I-cache closure、不可失败写`satp`、再一次提交
    old→target active归属的唯一composite；同时补齐可信current virtual-hart与formal scheduler接线。
    在此之前formal bulk
    attachment继续fail closed，不能把独立mapping closure解释为生产数据面已开放。直接Invoke/Send便利路径
    现会在generic prepare后调用对象权威的fail-closed transfer分类：默认拒绝Buffer，真实authority只放行
    immutable control与受既有Device/DMA闭包约束的DmaWindow，bulk精确abort并返回`UnsupportedOperation`；
    Reply result attachment也在任何reservation/terminal effect前执行同一门，不能从反向附件绕过typed outer transaction。
    provider数据面观察现已固定为Buffer v1 `DescribeLocalWindow(OperationId=1)`：formal dispatcher只在当前Live
    provider的exact HandleTable、`Buffer.Read` grant、deadline/revocation与`Published` custody全部一致时，
    从sealed provider MappingRecord返回page-aligned GVA/length及RO|RW观察；control/DmaWindow和非Published
    phase fail closed。通用Received信封保持原尺寸，不加入caller可报的GVA/length/access annotation。
    system block adapter也已删除自由选择length/custody的构造面，只能从该kernel observation派生
    `BoundBufferWindow`，并在queue credit前强制Read=RW/Write=RO。随后新增的固定容量
    `BlockEndpointAdapter`把exact call/audit identity、provider-local Buffer raw generation、原deadline、完整
    canonical request与首次
    observation绑定成generation-local `BufferTransferId`；同call/同Buffer重复绑定拒绝，queue失败按原
    invisible generation回滚，terminal释放后旧request不能跨slot ABA。每次copy/completion必须取回handle
    重做Describe并逐字段核对，device completion/reset本身不释放关联。当前仍缺production block root的
    resource-policy认证、ReplyHandle terminal关联、真实copy/bounce调用与virtio backend接线，不能把该
    host/cross ledger解释为block服务已可启动。
    Invocation唯一terminal现已拆为effect-free、move-only `PreparedInvocationTerminal`与不可失败commit：
    token固定exact generation/CallId/result/time并预检audit、charge、parent、WaitSource和零引用销毁；prepare
    后对象仍Pending且waiter不可见。Reply/cancel/deadline/provider-death机制已复用该线性化基础，typed
    outer gate在commit token前联合完成action-bound bulk mapping terminal、BorrowScope撤销与必要的result attachment
    publish/abort；production路由未接线前继续禁止先terminal再异步补PTE cleanup。
    2026-08-28后续slice已闭合host-testable provider-current Reply mechanism：generic Reply拆为可撤销prepare、preterminal capability
    commit与最终terminal commit；lifecycle唯一outer按provider-all unmap→resident-all return→owner-all
    restore→result publish/abort→request BorrowScope撤销→custody CallerOwned→terminal readiness顺序提交。
    ObjectAuthority可按exact Invocation反查唯一published/terminating bulk generation；production trap dispatcher
    尚未接线。普通Reply、Cancel、due scan、provider death及Receive deadline/delivery-failure清扫在发现bulk时均于首个effect前fail closed。
    owner-current Cancel的host-testable mechanism随后也拆成授权prepare、action-bound mapping terminal、BorrowScope/custody
    closure和terminal commit，复用同一primitive；production dispatcher仍未接线，generic Cancel门不解除。
    exact due Invocation的host-testable mechanism也加入quiescent outer：`Quiescent`只在独占lifecycle/VM
    borrow内私有构造，VM核对双方active set为零并占双mutation slot后，按相同顺序归还mapping并最后发布
    DeadlineExceeded；generic due scan已改用split terminal，但bulk门和production timer接线仍不解除。
    provider-death/D90 mechanism随后改为有界、单调progress：D90 Frozen/Reclaiming provider先把全部Endpoint
    从open推进Closing并用death-journal reference保留FIFO；后续每次最多终结一份Invocation，bulk按双方
    inactive的quiescent gate归还，且允许exact Frozen AddressSpace参与但拒绝Frozen current投影；最终只有
    Pending/bulk journal/BorrowScope均清空后才drain queue、推进Dead并把opaque IPC receipt记入exact
    ExitOperation。host回归覆盖Endpoint关闭、单Invocation terminal、receipt三步和Frozen provider mapping
    return。下一slice是production fault/exit coordinator、scheduler rendezvous与wake delivery接线；完成前
    generic bulk provider-death及其它便利门继续fail closed。
- **Depends on**：CORE-1、ABI-5。
- **Architecture**：`docs/architecture/system-model/capability-model.md` §2.4、`docs/architecture/kernel/ipc.md` §2.16.3/6、`docs/architecture/kernel/time-and-entropy.md` §2.23.1 / D69/D70/D82/D83/D109。
- **Goal**：每个 Process 建立 typed local handle table；内核绑定可信 `(UserId,WorkspaceId,PackageInstanceId,ProcessId)`，调用时生成不可由 payload 覆盖的 CallerContext。
- **Mechanics**：slot generation、type/right check、Close/Restrict/Duplicate、Borrow/Move/Delegate/DelegateExact 原子 transfer、revoke epoch、deadline/budget ceiling、slot retirement。
- **Required gates**：T1–T4；跨进程猜 handle、stale/ABA、type confusion、delegate 扩权、move 半失败、reply slot full、close dead provider、freeze race 全部有结构化结果。
- **Deletes**：公共 PID 作为授权对象、单全局 CAP 位图、payload sender/user/workspace 权威。

### WAIT-1 统一 wait core、BootMonotonic 与 AtomicWait

- **Status**：`ACTIVE`
- **Progress（2026-08-20，机制首切片）**：
  - `sos-kernel::wait::WaitCore` 已经建立固定容量、无动态分配的单一 wait authority：
    typed object arena 后续只需把 readiness facet 映射成 generational
    `WaitSourceId`，不再为 Endpoint、Invocation、completion 或 stream 各写一套
    Blocked/wake 状态机。source slot 在销毁前先以 `ProviderDead` detach 全部 waiter，
    之后才推进 generation；旧 publish 因此只能得到 `StaleHandle`，不能命中新对象。
  - wait 按 `Idle -> Registering -> Waiting -> Terminal` 执行。`prepare_wait` 先校验
    deadline epoch、全部 source 和重复项，再做第一次 poll，并在任何 mutation 前
    一次性预留全部 registration；`commit_wait` 完成第二次 poll，只有仍未 ready 的
    Thread 才能提交 Waiting。ready 发生在 register/commit 窗口时只把 wait 置为
    Terminal，不把仍在 Running 的 Thread 重复放进 ready queue。
  - ready、deadline、cancel、revoke、provider death 与 process freeze 复用唯一
    `Pending -> Terminal` 转换。当前 host 机制用同一个可变 gate 线性化，SMP 接入时
    必须给这一个 gate 加锁或 CAS，不能增加第二条 fast path。只有此前真正 Waiting
    的 wait 才进入 `WakeBatch`；freeze 获胜时会 detach，但不会错误返回用户态。
  - WaitCore 不再相信任意内部 `ThreadKey`：Thread 发布时必须用 exact
    slot/generation `bind_thread`，prepare 只接受当前绑定；slot finalization 前必须
    `unbind_thread`。Registering/Waiting 不能直接解绑，D90 需要先以
    `ProcessFrozen` 赢得 terminal 并 detach；Terminal result 可以在进程死亡时由内核
    丢弃。重新绑定新 Thread generation 后，旧 key 只能得到 `StaleHandle`。
  - 这套协议已经接入真实 production lifecycle，但没有伪造 runtime source：
    `proc` 中唯一的 `ProductionWaitCore<MAX_THREADS, 0, 0>` 在 Thread 从 Created
    发布 Ready 前 bind；旧 `exit_process` 在 handle/queue/address-space teardown
    以前逐 Thread 执行 `FrozenForProcessExit -> freeze_thread -> detach -> unbind`。
    source/registration 容量保持 0，直到第一个真实 waitable typed object arena 完成
    容量核算；不可变控制 Buffer 本身不是 WaitSource。
    mechanism library 中第一个真实 typed source 已由 IPC-1 的 `InvocationArena` 落下：
    exact Invocation generation 持有自己的 WaitSource，terminal publish、waiter detach、
    continuation reference release 与 source 销毁由 `InvocationAuthority` 和 WaitCore 的
    联合 gate 线性化。它不是旧 PID IPC 的包装，也尚未接入上述 production 零容量实例。
  - 结果只保存在 kernel-owned per-Thread entry，wake path 不接收或保存用户 VA；
    `take_result` 之后才回收 WaitId。空 specs 已能表达 sleep-until；ClockEpoch 不匹配
    和 absolute deadline 到期均为结构化终态。registration exhaustion、重复 source
    和 prepare 失败都保持 Thread/registration 无副作用。
  - WaitCore 已从同一 per-Thread entry 汇总 `next_deadline`，并以 `expire_due(now)`
    批量赢得全部到期 terminal transition，不新增 Timer/Blocked 状态。Registering
    到期只保存结果，Waiting 到期才进入 WakeBatch；不同 ClockEpoch 拒绝比较，必须先
    用当前 epoch 终止旧 wait 再重新编程 timer。当前采用对 bounded Thread 表的确定性
    扫描，不提前增加 timer wheel；production timer interrupt/WFI 接线仍未完成。
  - formal `prepare_wait_control` 已接通 HandleTable/object facet 边界：多项 descriptor 必须是
    当前 Process 中具有有效 Read grant 的 BufferHandle，kernel 只读取
    `count * 32` 的有界前缀并按显式 little-endian `WaitSpec` 解码；每个 target
    都重新查当前 table 的 type/generation，再校验 grant deadline/revocation，最后由
    exact interface 解释 Wait right 和 interest mask。所有 target 解析成功前不会调用
    wait core，因此 dirty record、错权、撤销和 stale object 都不能留下半 registration。
  - wait mechanism test 已覆盖首次 ready、register/commit 夹缝、不重复 wake、
    cancel/timeout 竞争、freeze、registration exhaustion、source generation 复用和
    ClockEpoch，以及 formal BufferHandle/typed target、错权/interest/reserved bits、
    expired request 不读取 descriptor、target revoke 和 Thread generation 复用。连同
    AUTH-1/descriptor/attachment、IPC-1 Invocation/Endpoint/composite 与 LIFE-1
    StartCommit/D90/SealedCaller 一起进入当前 kernel release test gate；shared 的
    WaitSpec/InvocationDescriptor/HandleAttachment endian roundtrip 也已进入 ABI gate。
  - production lifecycle 接入后，RISC-V release/ELF/债务门与完整 QEMU VERIFY
    再次通过；超过 2100 次调度、反复 Process/Thread 槽复用、fault/exit、双
    workspace close-out 均未触发 bind/unbind fail-fast。
  - IpcAuthority 已把 Endpoint/Invocation wait facet 接到同一 host composite：
    `prepare_wait_control` 从 caller table 解析 inline target 或 typed target/spec Buffer，
    再进入唯一 WaitCore。消费端没有 WaitReceive 的 Endpoint 在 registration 前
    拒绝。阻塞 Receive 融合等于 wait(RequestAvailable) → Receive。
    D90 freeze 经 `declare_exit_with_waits` 终结 bound wait 为 ProcessExiting，
    不把 Waiting Thread 返回用户态。`wait_many` 已覆盖双 Invocation source：
    先 ready 的 spec 唤醒；wait Cancel/timeout 不等于 Cancel invocation。
    formal 已接通 PM 等待 child StartPermit 与 SYSTEM MM pre-Ready Endpoint timed `WaitOne`，二者
    复用唯一 production WaitCore，且 PM、MM 可同时各自保存 exact `WaitId`。MM future deadline
    只在同一 ClockEpoch 且严格早于既有 PM wait 时准入；已经到期的请求仍走 canonical Immediate。
    MM 真正 Waiting 后按 `Thread Waiting(Some WaitId) -> MM/idle AddressSpace switch -> clear current`
    三段提交，随后在独立 resumable idle stack 上以 `expire_due -> SBI TIME -> expire_due` 封住 arm
    竞态。HiveBase 已在唯一 `BootKernelTrapFrame/_boot_kernel_trap_entry` 中接受 exact SBI TIME 和
    物理 STIP，以 bit 6 注入 VSTIP；SoS 唯一 stvec 以 VS bit 5 接收并只恢复 ledger 派生的 exact MM。
    host 615 项、formal ScriptOS RV64 custom-target release ELF、fmt/diff 门已通过；缺少外部签名 key，
    因而没有 QEMU 硬件三路径证据。legacy `trap.rs/proc.rs` 不属于这条 authority；旧 runtime 尚未
    切换，普通用户路径也不能据此声称已经使用 wait_many。
  - 尚未完成：把全部 production service object 的 WaitSource/readiness facet 接入
    composite authority，并把 revoke/death 与 source detach 置于同一 gate；完成
    AtomicWaitKey 与 unmap/CoW 竞态、真实多 Thread/多 hart 锁和 wake，以及 C7 后的
    唯一 v1 runtime。当前状态证明 formal PM StartPermit WaitOne、SYSTEM MM Endpoint timed
    WaitOne、typed-source prepare、lost-wake/terminal 与正式 timer/idle production call graph 成立；
    仍缺 key-backed QEMU 的 arm-before/arm-after/真实 STIP 证据。另有独立 D90 债务：formal
    `freeze_process_threads` 尚不能把 `Waiting(Some WaitId)` 与 WaitCore terminal/consume 原子归一化，
    当前只由闭世界 target 约束保证不可达，不能靠直接清空 wait 字段修补。
- **Depends on**：CORE-1、AUTH-1。
- **Architecture**：`docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.3–8、`docs/architecture/kernel/faults-and-interrupts.md` §2.24.3 / D101/D102/D110。
- **Goal**：实现 bounded `wait_many`、empty-spec sleep、WaitSource/ReadinessSeq、WaitId terminal CAS、absolute deadline、ready-empty WFI 和 AtomicWaitKey。
- **Required gates**：T1–T5；检查—登记竞态、双 source+timeout+cancel、stale wake、unmap/CoW、registration exhaustion、跨 hart wake、workspace freeze 后 deadline 过期。
- **Deletes**：各子系统私有 Blocked bool、裸 `rdtime` deadline、全部 blocked 即 halt、跨上下文写 wait 结果。

### IPC-1 EndpointHandle capability IPC

- **Status**：`ACTIVE`
- **Progress（2026-08-24，capability slow-path 纵切）**：
  - 已建立 fixed-capacity、typed generational `InvocationArena`。`CallId` 由内核对象
    exact slot/generation 产生；对象同时绑定 caller Process、provider Process、
    Endpoint ObjectRef、非零 EndpointEpoch、有限 BootMonotonic deadline 与
    RevocationStamp，payload 不能重写这些身份。
  - 创建同时分配唯一 WaitSource，过期或 ClockEpoch 不匹配在任何 arena/source
    mutation 前失败。初始引用由 caller handle 与内核 Pending continuation 分别持有；
    Close 最后一个用户 handle 只释放观察权，不暗中 Cancel，operation 可以继续，
    terminal 后无人观察时对象和 source 才立即推进 generation 回收。
  - Reply 的内部提交原语要求可信调度路径提供的 exact provider Process、Endpoint
    generation 与 EndpointEpoch 全部匹配；猜中 CallId 或从 payload 自报 PID 都不足以
    回复。Reply、显式 Cancel、deadline/ClockEpoch、provider death 竞争唯一
    `Pending -> Terminal`，后到者得到 `AlreadyCompleted`，既有 result 不被覆盖。
  - Invocation 自身已实现 `WaitObjectAccess`：只有带 Invocation.Wait right 且 interest
    mask 仅含 Terminal 的 grant 才能取得 source。terminal readiness、Waiting Thread
    唤醒、continuation reference release 和零引用 source 销毁在同一个
    `InvocationAuthority + WaitCore` gate 内完成；关闭 handle 不等于取消 wait，取消
    wait 也不等于取消 invocation。
  - terminal record 保存可重复读取的不可变 transport/provider status、两个 inline
    word 与 result attachment count；result handle 本身不重复读取。provider Reply 先在
    caller table 准备 Move/Delegate/DelegateExact reservation，只有 Success terminal 才推进 Move；
    deadline/AlreadyCompleted 恢复未发布 staging。所有 duplicate InvocationHandle 共享
    object-level one-shot `TakeResult`，第一次交付或失败清理后均进入 AlreadyCompleted。
  - Endpoint 的第二个纵切已建立 fixed-capacity typed generational arena、
    `Unpublished -> Published -> Dead` 单向状态、非回绕 EndpointEpoch、独立 publication
    reference 与有界 FIFO。publication 绑定 package/workspace/interface/revision、
    immutable operation-set fact 和 invocation-policy fact；当前结构仅供后续 sealed
    AssemblyRevision permit 的可信内核路径消费，不是用户可提交 descriptor。
  - provider-side handle 必须同时具有 Receive 和 WaitReceive right 才能等待 request
    readiness。enqueue/receive 与 readiness sequence 在同一 EndpointAuthority+WaitCore
    gate 内提交；queue full、伪造 provider 或旧 endpoint epoch 均在 FIFO/source
    mutation 前失败。队列只保存 exact Invocation ObjectRef，不保存 PID 或 payload
    sender。provider death 先推进 epoch、摧毁 source/wake waiter，再 FIFO drain 所有
    queued invocation，供外层同一 IPC gate 分别完成 ProviderDead。
  - `ipc_core::IpcAuthority` 已把 HandleTable、Endpoint、Invocation、Reply 和 WaitCore
    收束成第一个跨 arena 原子 slow path。InvokeStart 先验证 caller local EndpointHandle
    的 type/right/deadline/revocation、caller result slot、Endpoint queue/source 和
    immutable `InterfacePolicyAccess`，再创建 Invocation；queue 获得独立 object
    reference，caller handle、queue entry 与 readiness 全部成功后才发布。policy 拒绝、
    queue full 或 source exhaustion 不留下 handle、Invocation 或半条 queue entry。
  - Invocation request 现已不可变保存 expected interface revision、provider OperationId、
    inline count/words、最多 16 个 descriptor words 与 attachment count；revision 0、
    保留 meta-op 区和未使用槽脏值在对象分配前拒绝。provider Receive 从 exact queue
    entry取得这些 kernel-owned facts 和 kernel-observed caller，不重新读取 descriptor
    或相信 payload。
  - Receive 先预留 provider HandleTable slot 与 ReplyArena slot，再把 queue reference
    原子转归一次性 Reply object。Cancel/timeout 已经获胜的 terminal queue prefix 不会
    交给 provider，而是在同一 gate 中 FIFO 清扫并释放 queue ref；清扫后若后续 delivery
    因 slot/pool 失败，结果显式携带既有 WakeBatch，不能用普通 Err 丢失 wake effect。
  - ReplyHandle 固定 CallId、caller、provider、Endpoint ObjectRef+Epoch 与 deadline。
    exact trusted provider 才能消费；伪造 provider effect-free，成功 reply 或观察到
    AlreadyCompleted 都消费当前 one-shot raw handle。ReplyHandle 即使被 Duplicate，
    也共享同一 object-level consumed 状态，不能重复完成 Invocation。Reply object 在
    Receive 后接管 queue reference，Reply/Close 时精确释放，避免 Cancel+caller Close
    后 queue/Reply 留下 stale Invocation。
  - composite provider death 已改为只接收 exact provider Process，在一个 gate 内枚举并
    预检其全部 unpublished/published Endpoint、receive/invocation WaitSource、audit 与
    accounting；通过后以不可失败 half 推进各 EndpointEpoch、terminal 所有该 provider 的
    Invocation、释放 request scope 和 drained queue references，再铸造 opaque IPC reclaim
    receipt。失败保持全对象集不变，exact retry 可返回零工作量但同一 provider identity；queue
    或 in-flight Reply 都不能让 caller 永久等待。
  - canonical invocation descriptor parser 已接入真实 HandleTable/Buffer object 读取
    边界：revision 5 最多 16 个额外 `u64` words、8 个 attachment、480 bytes，只接受
    exact `header -> words -> attachments` 紧凑布局和 exact Buffer window。kernel 在
    grant/deadline/revocation 校验后只读取一次，再把结果保存到 fixed kernel-owned
    arrays；count 不一致、gap/尾随、脏保留位、非法 transfer mode 与重复 source slot
    都在任何 transfer effect 前拒绝。
  - request attachment 的目标事务已经固定为 Prepare → Invoke publish → Receive
    delivery：Prepare escrow Move、retain Borrow/Delegate 并预留 provider 不可见 slots；
    Invoke publish 才推进 Move source generation；Receive 才发布 provider handle。
    terminal 先于 Receive 时释放 reservation且不复活 Move，delivery 后 Borrow 在
    invocation terminal 撤销。HandleTable mechanism 与 parser 已接入 `IpcAuthority`：
    Invoke enqueue 前失败恢复 staging，Receive 重查后才发布 handle，永久撤销的 queue
    head 会先 terminal+cleanup 再继续 FIFO；Reply、Cancel、per-provider deadline 与
    provider death 都清理同一 reservation/BorrowScope。
  - result attachment 已实现反向 Reply Prepare → Success terminal publish → TakeResult
    delivery/abandon。revision 5 result descriptor 不接收 scalar words，只允许
    Move/Delegate/DelegateExact；Borrow 与“把当前 ReplyHandle 当 result source”在 effect 前拒绝。
    child grant 若在 terminal 后失效，TakeResult 保留 immutable terminal fact、返回独立
    delivery status、释放整组 reservation 并一次性消费。caller 在 Reply 前关闭全部
    observer 时，成功 Move 仍提交后立即释放；最后一个 InvocationHandle 在领取前 Close
    也释放结果，通用 meta Close 与 Process close_all 均不能绕过该清理规则。
  - Invocation 对抗测试覆盖真实 Waiting 唤醒一次、duplicate handle 生命周期、
    Close 不 Cancel、reply/cancel/deadline/provider-death 竞争、伪造 provider/epoch、
    缺失 Wait right/非法 interest、创建过期/跨 epoch 无副作用，以及 Send 的
    continuation-only 引用与禁止 Reply；连同 AUTH/WAIT、Endpoint lifecycle/queue、
    composite IPC 和 LIFE-1 的 StartCommit/D90/SealedCaller 测试，共同进入 kernel
    library gate，手册不固定容易漂移的测试数目。
  - InvokeStart 已要求 `CallerIdentityAccess`：只有 Live StartCommit 的
    `SealedCaller` 能进入 Invocation；Receive 交付的不可变 `CallContext` 已绑定 root
    origin、逐跳 current sender、继承的 sealed charge owner、调用前 content-addressed
    HandleTable snapshot、exact endpoint/publication/operation/attachment grant digest、
    delegation chain digest 与共享 audit trace。snapshot 覆盖 slot generation、完整
    grant 与 staging phase；事务精确 rollback 恢复同一 snapshot。Invocation slot
    recycle 不复用 event/trace sequence，统一 event sequence 耗尽 fail closed。猜 Process 槽在 lookup
    失败，不进入队列，这些字段也不接受 payload 回填。
  - Endpoint publish 已消费 Assembler/BootServiceSet 一次性 `PublicationPermit`：
    package/workspace 必须匹配 provider 的 StartCommit 身份，重复消费返回原
    epoch。IpcAuthority 组合测试已走该路径；低层 `publish` 不再作为组合层入口。
  - Send 慢路径已与 InvokeStart 共用同一 sealed caller、policy、descriptor
    与 FIFO 提交：要求 `ENDPOINT_SEND`，入队成功不签发 caller
    InvocationHandle，对象只由 continuation 与 queue reference 持有。满队列
    返回 `ResourceExhausted` 且不得丢弃。Receive 领取后 Success-terminal，
    `ReplyHandle` 为 INVALID；同一 FIFO 可先 Send 后 Invoke。Send 因没有
    provider-owned terminal 生命期，现已在任何 attachment reservation/Move
    escrow 前拒绝 Borrow，只允许 Move/Delegate/DelegateExact，不再交付返回时已 stale 的
    伪 Borrow handle。
  - **Progress（2026-08-27，Native Receive delivery contract）**：审计发现 internal
    `ReceiveResult` 已含 caller/CallContext/request/attachment，但 formal Native adapter 只返回
    ReplyHandle，因而任何真实 provider 都无法读取请求。v4 现已固定唯一
    `Endpoint operation=0 + Receive + inline(local_va,capacity)` shape；输出是最大
    384-byte、little-endian `ReceivedInvocationEnvelope v1`，包含 interface/operation、
    CallId/deadline/audit trace、kernel-sealed origin/current sender、immutable words 和已发布
    provider-local attachment handles。identity projection 明确不是 capability，replay bytes
    不能恢复权利。shared encoder/decoder 已验证 canonical length/reserved/identity/
    handle 约束，`runtime-native` 已有 typed constructor。该机制切片要求 production 接线由 current
    StartFact/AddressSpace 在弹出 FIFO 前对 exact U=1 writable resident range 取得短期
    不可失败 copyout permit，然后与 Reply/attachment publication 同门提交；映射/
    容量失败保持队头不变。后续 production uaccess sink 已按此契约接入；ordinary boot 尚未发布可达
    Endpoint，因此仍不得以旧的“只返回 ReplyHandle”adapter 或 route 存在声称 IPC-1 已激活。
    该 2026-08-27 的 v4/envelope-v1 记录已由 2026-08-29 Native ABI v5/
    `ReceivedInvocationEnvelope v2`（192-byte header、400-byte max、WorkspaceGeneration 与 received
    Endpoint ObjectRef/Epoch）取代；当前实现不保留旧 decoder、target 或 384-byte wire。
  - **Progress（2026-08-27，Native IPC client/provider wire closure）**：在不新增 syscall、
    Buffer 类型或专用同步对象的前提下，ABI v4 与 `runtime-native` 已固定 Endpoint Start/Send、
    Invocation Cancel/TakeResult、Reply Commit 的唯一 typed shape。TakeResult 使用 current caller
    AddressSpace 的 bounded immediate copyout，并由最大112-byte
    `InvocationResultEnvelope v1` 同时保留 immutable transport/provider/inline/result-count fact与
    独立 delivery status/delivered handles；Pending 返回WouldBlock，等待仍走唯一Invocation
    WaitSource。Reply复用其不存在的deadline槽之low32承载provider status，保留两个完整inline
    result，result descriptor继续只承载Move/Delegate/DelegateExact attachments。v4明确不开放无法完整表达
    result attachment与恢复语义的Endpoint Blocking trap；同步路径只能组合
    Start→wait→TakeResult。Endpoint `RequestAvailable`与Invocation `Terminal`的唯一readiness bit
    同时上提为shared ABI常量，runtime只用现有WaitOne提供两个typed constructor，不增加WaitHandle。
    shared canonical decoder、envelope正反向解析、runtime typed constructor/result parser tests已通过；
    该 wire closure 切片完成时 production dispatcher、uaccess permit与generation-local IPC owner的
    BootGeneration绑定仍待接线；后续切片已完成 Endpoint Start/Send/Receive 路由与 immediate copyout，
    但 ordinary boot 仍未发布可达 Endpoint，不能把 route 完成冒充 service IPC 已激活。
  - **Progress（2026-08-27，production runtime owner substrate）**：kernel binary 已删除分散的
    `LIFE_AUTHORITY`/零容量`WAIT_AUTHORITY`/零容量`OBJECT_AUTHORITY`，改为一个启动前原地初始化的
    `ProductionRuntimeAuthority`，唯一物理持有 lifecycle、BootGeneration ledger、Buffer/Device/DMA、
    Endpoint/Invocation/Reply、publication permits、WaitCore与MemoryControl。Process/Thread/HandleTable
    production tables因exact-slot publication继续独立存放，但与聚合体共用同一gate；代码不暴露
    whole-owner引用。该 substrate 切片落地时 trap 只借用 lifecycle/wait/non-IPC object 三个 exact fields；
    后续已按相同不重叠借用原则增加 Endpoint 与 MemoryControl 窄 composite，没有增加 whole-owner accessor。
    当前build profile为
    Endpoint 16×最多64 FIFO units、Invocation/Reply各64、publication permit 16、Buffer
    28×480 bytes inline metadata、Device 4×最多16 attachments、WaitSource 100、registration 512；这些只是需要machine-policy capacity preflight的
    kernel资源上限，不是ABI或固定root拓扑。ordinary boot 仍不进入可供这些路由使用的 Active generation，
    因而 Endpoint/MemoryControl 继续 fail closed；正式 producer 必须与 immutable policy registry、IPC owner
    和 root initial handles 整图发布，不得用 synthetic activation 补一条半路由。
  - **Progress（2026-08-28，runtime owner artifact boundary）**：聚合体类型、C3 build-profile
    常量和逐字段初始化协议已从 legacy `proc.rs` 提取到机制库的 `production_runtime`；legacy 回归
    工件只保留一个静态实例及其 exact Process/Thread publication。初始化测试同时发现旧代码虽写成
    “原地”，仍会用 `ProductionBootGenerationState::new()` / `ProductionResidentPageState::new()`
    构造大型按值临时并在 host debug 栈上实际溢出；两者现改为直接写最终 `MaybeUninit` 字段，测试在
    默认测试线程栈通过。后续切片已让 `formal-c3` 提供不含 legacy PID/queue/watcher/ABI selector 的正式
    Process/Thread publication storage，并在正式 vsatp/root fact 建立后原地初始化唯一静态 owner。legacy 与 formal
    是互斥 boot artifact，不得在一个 artifact 内保留两个实例、runtime selector 或跨 owner bridge；C7
    删除 legacy artifact 时一并删除其 publication/instance，而不是迁移状态。
  - **Historical checkpoint（2026-08-28，formal runtime publication/storage gate）**：formal artifact 的唯一静态
    `FormalRuntimeStorage` 只包含一份精简 Process/Thread/HandleTable/kernel-stack/current-projection 真值与一份
    `ProductionRuntimeAuthority`。不可复制的 publication token 只持有 exact publication storage 和同 owner
    `WaitCore` 的窄指针；StartPrepare reservation、StartCommit preflight/WaitEntry bind、Process Live、首 Thread
    Ready、current identity 反查与 D90 freeze/finalize 都沿用正式 trait，不从 PID、payload 或旧表补值。整个
    storage 逐字段写最终 `MaybeUninit` 位置，`Empty -> Writing -> Ready` 只允许一次且无 reset/selector。
    该checkpoint当时的`formal-c3`只在 authenticated bootstrap root 激活并发布 root fact 后执行此初始化，随后仍 terminal
    fail；它没有调用 BootGeneration begin/materializer、没有发布 PM/Endpoint、没有把任何 Thread 置 Running，
    也没有开放 trap/PLIC；这些当时的缺口后来已经推进到本节顶部所列First VU/PM Ready/fatal边界，
    本条不再表示当前状态。host 对抗测试与正式 RISC-V/ELF 门只构成该旧storage checkpoint的证据。
  - **Progress（2026-08-27，current-AddressSpace immediate uaccess mechanism）**：短期copyin/copyout不新增
    HandleType、ResidentPage长期pin状态或release receipt。唯一permit由lifecycle authority从production
    scheduler publication的exact Running Thread/Live Process/current satp取得身份，核对current Thread
    仍属于该Process，再反查StartFact与Live AddressSpace owner/ASID/root并重算satp；StartFact中的
    thread只表示initial Thread，不限制未来同Process的其它Thread。完整`1..=480`range逐页绑定Live
    MappingRecord、ResidentPageId与权限，拒绝guard、Device和未resident页。permit不可Clone/Copy/序列化，以lifetime
    借用同一mutation gate；单hart由trap gate保证，SMP必须提升为同一runtime lock。copy fault只返回
    `InvalidUserBuffer`且不派发pager。kernel mechanism现已实现current projection反查、联合U/PTE+
    Resident查询、最多两页的exact permit和host对抗测试；legacy production binary已补齐按值消费
    permit的from-user/to-user leaf adapter与exact-PC fault fixup，cross/ELF门固定五个恢复符号。
    formal artifact仍必须显式链接同一uaccess leaf，并在自己的trap entry于任何stack写入前识别
    `sscratch=1`、恢复原kernel stack后进入公共exact-PC fixup；公共unexpected-fault尾段由各artifact
    提供自己的fatal hook，不得引用legacy `_stack_top`。完成这项之前，formal
    `ProcessSelf::SnapshotControlBuffer`必须保持未开放，不能借`BootWired`假设省略fault containment。
  - **Decision（2026-08-27，fault-safe SUM recovery）**：不引入全局uaccess-active flag、可序列化
    exception table、恢复栈或临时`stvec`切换。唯一汇编leaf copy只在exact用户load/store前后短暂设置/
    清除`sscratch=1`，kernel buffer访问时marker必须为0；trap entry仅对该marker下两个已知instruction
    PC的load/store access/page fault跳到清SUM/marker的失败尾段，其余S-mode fault继续panic。该fixup
    不派发pager、不调度、不重试，也不把VA/permit跨trap保存；Rust adapter必须按值消费
    `CurrentUserRangePermit`并逐字节数核对调用方向与slice长度。
  - **Decision（2026-08-27，control Buffer production joint gate）**：第一个接线目标只开放
    `ProcessSelf::SnapshotControlBuffer`，不与尚缺immutable operation-policy registry的Endpoint IPC
    捆绑。唯一production composite在同一trap gate要求ledger=`Active`，联合current Live StartFact、
    caller唯一HandleTable、同一runtime owner的control Buffer arena与current-AS permit，并重查permit的
    process/lifecycle epoch/AddressSpace；任一失败零发布，`Unhealthy`同样拒绝。M1单代且active后不可
    replacement，User process由同一runtime owner绑定；未来多generation并存/替换必须显式扩展
    StartFact与object generation domain，不继承该隐含关系。
  - **Progress（2026-08-27，control Buffer production route）**：production trap 已只对
    `Process + SnapshotControlBuffer`进入上述联合门；ledger只公开非授权性的Active generation观察，
    exact StartFact必须由composite现场从lifecycle取得，不能用调用者传入/缓存的审计fact鉴权。copy source
    再把permit的process/lifecycle epoch/AddressSpace与该fact全等核对后按值消费，成功才mint immutable
    Buffer并issue handle。当前legacy boot ledger=`Empty`，所以路径仍实际fail closed；Endpoint/
    Invocation/Reply及policy registry没有被顺带开放。
  - **Decision（2026-08-27，immutable operation-policy registry）**：
    `OperationSetId`/`InvocationPolicyId` 只作 BootGeneration-local opaque key，不能兼任
    capability 或 content hash；完整 canonical rule set 由 kernel-computed BLAKE3-256
    `PolicySetDigest` 证明。固定容量 registry 按完整 set 原子追加，同 key+同 digest 幂等、同 key+
    异 digest fail closed，M1 不做单项删除、压缩或复用。规则覆盖 operation/mode/call-kind、
    inline/descriptor shape、逐 attachment type/transfer/grant ceiling，以及
    maximum call ticks、BudgetSet/outstanding/depth decision；lookup 返回的 digest 必须进入
    invocation grant 与 audit。
    registry mechanism、BootServiceSet machine profile 的完整 rule producer、semantic digest，及
    materializer 的 `PolicySetSeal -> PublicationPermit` 联合密封已经完成。publication commit 会把
    exact digest 固化进 Endpoint Published 状态；dispatch 对 registry lookup 结果做全等检查，错配在
    一切 Invocation/queue/audit/attachment effect 前返回 `StalePermit`。
  - **Progress（2026-08-27，generation-local policy owner）**：唯一 `BootGenerationLedger` 现在于
    成功 begin 内原地绑定 exact-generation registry，并在 exact prepublication rollback terminal
    commit 内同步销毁；失败 begin、transaction drop、source handoff 失败与普通 Endpoint 撤销均不
    产生错误 reset。materializer 已删除 caller-supplied registry 参数，全部 boot policy install/seal
    只能借用 transaction 内的同一实例；ledger 自身实现 Active-only read-only policy facet，代际缺失
    返回 `StalePermit`，pre-Active/Unhealthy 均拒绝。当前 M1 build profile 固定 16 sets/256 pooled
    rules，与 16 个 production Endpoint capacity 同源且不进入 Native ABI。下一实现门是 production
    dispatcher 联合借用 ledger+IPC authorities；ordinary Assembler effective-set producer 仍属于
    ASM-1，不能用 boot producer 代替。
  - **Decision（2026-08-27，policy producer 分层）**：共享 authority-free canonical schema
    同时服务 BootServiceSet 和普通装配，但两者不共享 producer authority。boot Endpoint
    的完整规则由 machine profile 给出并进入 BootServiceSet policy digest；普通包只在
    PackageRevision 内声明 interface 结构边界，Assembler 与 AssemblyRevision 的 resource/
    capability policy 确定性求交后才生成 effective set。包不能自授 CPU/内存/I/O、
    outstanding、deadline 或最终 delegation ceiling；runtime 对已提交结果只做
    exact-or-reject 安装，不再静默收窄。当前 formal machine 无启动期 Endpoint，因此直接
    删除裸 ID 路径，不增加 deny-all 占位或测试兼容旁路。
  - formal `cap_invoke` 已按 handle type/mode 分发 Endpoint 的 Start/Send/
    Receive 内部 mechanism；meta Close 仍走共用 dispatcher 并经 IpcObjectRouter
    释放引用；新 Invocation/Reply wire 与两条copyout都须等待上述原子 sink并保持
    `UnsupportedOperation`，不得改走旧进程号
    发送或丢弃 request 的返回路径。expected interface revision 取自
    handle 绑定的 publication，不是 payload。
  - host Blocking 融合已实现为 InvokeStart → Invocation.Terminal wait →
    TakeResult，并在领取后关闭内部 InvocationHandle。deadline 与 provider death
    走同一 WaitCore/Invocation terminal。阻塞 Receive 融合等于 wait(Endpoint
    readiness) → Receive。v5不提供普通Endpoint Blocking trap，future fusion仍不得把
    挂起的 Thread 伪装成 syscall 已返回或改变结果信封语义。
  - 固定成本 kernel audit capsule 已完成：dispatch 前独立预留，完整记录
    sealed origin/provider identity、interface/operation/mode/count/timestamps/outcome，不含 payload；
    `Reserved -> Dispatched -> [Received] -> Terminal -> Drained` 与 Invocation terminal
    位于同一 authority gate，压力在 queue/attachment effect 前返回 `AuditUnavailable`。
    root 调用铸造 AuditTraceId；每个 root/child hop 另取全局单调 AuditEventId，同一 trace 的
    sibling 或逆序 terminal 仍按 event sequence 确定排空。
  - `BudgetSet`/resource reservation 已完成：immutable policy 返回 actual
    operation units、四维 reservation、per-origin outstanding/累计 ceiling；handle 的
    operation ceiling 用 actual units 校验，grant digest 与 audit 绑定完整 policy decision。
    ledger 按 sealed `(UserId, WorkspaceId, PackageInstanceId)` 和 kernel-composed provider
    policy domain 聚合，dispatch 前原子预留，所有 terminal/未发布回滚只归还一次；多
    Process 无法绕过 quota，ceiling 漂移 fail closed。
  - 嵌套 `DelegatedCall` 已闭合：canonical descriptor 只携带具有独立
    `REPLY_DELEGATE` right 的 local ReplyHandle，不新增 payload context 对象；kernel 验证
    parent 已 Receive 且仍 Pending、exact provider/Endpoint epoch、deadline、继承/目标 policy
    depth ceiling 与逐维 budget。child 继承 root origin/trace/charge owner，siblings 在 parent
    内累计预留，terminal/未发布回滚精确退还；Send 拒绝委托，active ancestry provider cycle
    返回 `ReentrantCall`，parent 先 terminal 不回滚已发布 child。
    尚未完成：AUDIT-1 drain consumer/SYSTEM reserve/hash-chain/持久化、scheduler/MM/device
    实际消费与 workspace 全局 resource authority，
    生产 Process-table/object authority 与 trap 接线、reclaim
    reserve、direct handoff 与 T4/T5 竞争。因此当前只表示 IPC-1 已开始，不表示
    生产 IPC 或 Native ABI runtime 已切换。
- **Depends on**：AUTH-1、WAIT-1。
- **Architecture**：`docs/architecture/kernel/ipc.md` §2.16、`docs/architecture/kernel/faults-and-interrupts.md` §2.24.2/6/8 / D82–D89/D110。
- **Goal**：实现 unpublished/published Endpoint、provider-side Receive right、InvokeStart/Send、由Start→wait→TakeResult组成的同步调用、InvocationHandle、一次性 ReplyHandle、attachment 和有界 queue/pool。
- **Fast path order**：先正确 slow path，再 direct handoff，再 register-inline；fast/slow 必须共享同一 CallId、wait、deadline、cancel、accounting 和审计提交点。
- **Required gates**：T1–T5；伪造 caller/reply、provider death、reentrant cycle、deadline/cancel/reply 竞争、pool/reclaim exhaustion、non-idempotent 不自动重试、fused/slow 等价。
- **Deletes**：`Message {sender,recver,payload}`、well-known PID send/recv、4-byte runtime registry、跨页表回填保存的 recv VA。

### LIFE-1 StartCommit、D90 与 Process/Thread completion

- **Status**：`ACTIVE`
- **Progress（2026-10-06，Process observation 最终关闭）**：
  [原 D90 修复收据](../process-observation-final-close-integrity/evidence/20261006-process-observation.md)
  在原 exact published final-handle gate 接受全部合法 Process observations，commit 仅移除 holder 本地槽并计入 actual closure fact，target 生命周期/外部引用不变。
  实际 StartPrepare child StartFailed/Live、self/foreign 混合与空表覆盖完整 fault/Wait/D130 六页 scrub/published D90；target Completed/ACK 后同槽复用另由真实 holder 完整关闭，取得 count=1、snapshot/quiescent/completion/replay。
  完成/复用的整张 creator table 赋值由 NoopPublication fixture 提供，未声称 production Move；unknown kind、capability/generation 和 prepared snapshot 失配继续零修改拒绝。
  默认/C4 最终 kernel lib 1048/1146 passed。原正式运行发现独立 checked-profile 漂移后，沿原 [制品同步](../formal-profile-artifact-reconciliation/evidence/20261006-abi12-artifact-refresh.md)单独提交实际 producer 的 12 个派生字段；同源正式复跑14组共3690次通过执行/10 ignored，profile/cross/ELF/调用图/栈/格式通过，原门仍因PID808/800、固定大页237/236、裸地址624/610返回RC1。
  ABI12、原 owner/StartPermit/BootRoot composite、预算和债务基线保持；普通 assembler/PM、C5/C7、登录/shell/app-deps 与 guest 开放。
- **Progress（2026-10-06，原启动 OwnCall 输入完整性）**：
  [独立修复与收据](../start-descriptor-own-call-integrity/evidence/20261006-start-own-call.md)
  在原 StartPrepare/StartStageHandles 的 descriptor parser 后、首个 mutation 前拒绝
  delegated parent；已有 Self+Move+Delegate staging 保持 exact table/grant/coordinator/预算与引用，
  真实本地 Reply 的 installed/stale 和不存在 context 均拒绝，合法 OwnCall 与 IPC 委托控制保留。
  默认/C4 全量 kernel lib 分别 1046/1144 passed，实际 RISC-V kernel binary 构建与 ELF 读回 RC0。
  shared parser/GrantRestriction、ABI 12、原 scope 和 D90 owner 不变；完整正式门既有债务、
  approved Assembly/Namespace/MM Prepared、普通 assembler/PM consumer、C5/C7 和 guest 继续开放。
- **Progress（2026-08-24，D113/VM/D90 formal slice）**：generic
  `KernelPermit`、启动 `GrantSnapshotId` 与 AddressSpace image-facts PC/SP 已从
  目标机制删除。`StartCommitAuthority` 现在使用 scoped `LaunchAuthority`、
  Move-only typed `StartPermit`、permit-internal `InitialThreadPlan` 与 Process
  内部唯一 `HandleTable`；InitialHandleTable 的 Move/Delegate escrow、terminal
  abort、幂等 commit 和只审计 `InitialGrantDigest` 已锁定。production publication
  在 StartPrepare 预留真实 Process/Thread 槽，StartCommit 联合 preflight exact
  authority/seal/pager/PTE/grant/wait reservation 后，不可失败地发布 Process、首
  Thread、handles、`satp`、entry/SP/TLS。formal `cap_invoke` 和 current-execution
  trap 已接线；`ProcessExitDeclare`/单初始线程 `ThreadExit` 进入同一 D90 freeze。
  D90 联合 WaitCore、resident PTE、ASID、HandleTable 与 production slot 做全量
  preflight，随后 shootdown、归还驻留引用并 finalize；测试证明中途 preflight
  失败为零释放、重试可完成。Endpoint provider death receipt 仍不能由 freeze/
  `exit_process` 代写。
  BootGeneration/BootServiceSet handoff、assembler 的 production authority 输入、
  SYSTEM MM 真实 ResidentPage/PageAuthority、pager trap/endpoint 和 PM reclaim
  orchestration 尚未接入；旧 `create_process`/`exit_process` 仅冻结到 C7，不能
  作为另一套 formal runtime 或从 PID/镜像补写身份与初始 CAP。
- **Architecture frozen（2026-08-29，D130 typed AddressSpace reclaim/scrub；实现待接线）**：
  对SystemSecret路径的对抗审计确认，当前`record_reclaim_receipt(...,
  ReclaimDomain::AddressSpace)`允许raw enum代签，resident `commit_release`只撤attachment而未完成exact
  backing scrub/recycle。页authority会阻止缺scrub receipt的generation复用，所以当前是隔离滞留而非
  跨owner复用，但Process可以先Completed。D130已裁决：删除整个`ReclaimDomain`；HandleTable由finalize在
  actual `close_all`旁形成事实；AddressSpace由kernel-local lifecycle/VM/resident/HiveBase composite以
  `DetachPrepared -> DetachedAwaitingScrub -> Reclaimed`推进，并在actual root/ASID/AS generation回收后
  原地铸造/消费opaque receipt。receipt绑定exact Process/Exit/LifecycleEpoch/AddressSpace、完整leaf/page
  set、逐页disposition与actual counts。zero-reference页必须scrub/recycle；仍被其它AS合法ReadBorrowed的
  页只记录`RetainedShared`，Private/WriteTransferred/SystemSecret不得走共享保留。scrub失败保持PTE永久
  关闭和page不可复用，以同一page/backing operation exact-idempotent重试。该通用切片不调用SYSTEM MM，
  已发布BootRoot rollback也必须复用它；完成前generic D90与Entropy/Credential production reachability继续
  fail closed。权威实现顺序见D130 §“实现切片”。
- **Implementation checkpoint（2026-08-30，zero-reference detach 与 bounded scrub 已闭合）**：resident-local
  typed detach/scrub/recycle 原语、effect-free全地址空间prepare和短本地detach已经串成同一个
  production-compiled但尚不可达的lifecycle composite。调用方不能提交旧prepare token；同一`&mut`
  transaction先从exact `Reclaiming` Process/Exit重算GVA/ResidentPageId双向闭包，再由VM move-only
  root plan重查exact root、ASID、resident leaf set与inactive条件。lifecycle在首个PTE effect前持久化
  `DetachPrepared`，随后不可失败地清除整根resident PTE/leaf ledger、对exact resident-hart set只做
  一次translation closure，并按ResidentPageId顺序删除本AddressSpace的全部alias attachment。
  zero-reference page全部进入绑定同一teardown key/backing operation的`Detached` slot后，AddressSpace
  才推进`DetachedAwaitingScrub`。持久事实绑定exact AddressSpace/root pool identity/root GPA/ASID、
  Process/Exit/LifecycleEpoch、layout/page-set/prepare digests、target harts、VM leaf digest、resident
  disposition digest、actual leaf/unique/scrub/attachment counts和canonical scrub cursor；scrub accumulator
  的seed同样绑定完整translation/detach闭包，不能从游离计数重建。第一项effect后的任何漂移均为
  kernel invariant failure，不返回可恢复error。host全量513项覆盖正常多页、空root、真正active ASID
  零效果拒绝、隐藏leaf以及同一resident page在两个GVA的alias计数；旧raw reclaim入口在新状态拒绝。
  bounded scrub现在只从AddressSpace保存的exact Process/Exit/LifecycleEpoch/teardown key/cursor观察下一
  resident `Detached` fact并导出既有`ResidentScrubRequest`；错误operation、跳页、重复receipt和旧generation
  均零修改。消费receipt、推进resident generation、更新actual count/cursor与滚动digest属于同一本地
  不可失败提交；alias按unique page只擦除一次，empty root没有虚构请求。最后一页完成后只证明“无下一页、
  remaining=0、actual counts/digest闭合”，AddressSpace仍以`DetachedAwaitingScrub`持有空root/ASID。
  当前没有HiveBase production I/O、root/ASID/AddressSpace generation回收或production coordinator caller；
  remaining-owner/`RetainedShared` proof与完整dynamic `KernelMappingView`未闭合前，
  generic D130继续fail closed。
- **Implementation checkpoint（2026-08-30，MemorySecurityClass hard cut完成）**：唯一closed
  `MemorySecurityClass`只接受`Ordinary=0`和`SystemSecret=1`，无Default、未知值回退或第二份mapping标签。
  `RootImagePlan v3`、`LayoutMappingSet v6`、`SOSMMI5`、`MappingObjectBinding`/`KernelMappingView`/
  `ResidentPageClaims`、ResidentPageHandle integrity v2以及直接解释class或changed child receipt的digest
  已在同一切片换版，旧decoder/domain不再被target接受。D130 reclaim observation的直接leaf/resident/
  detached-set域已升v2，opaque-child envelope保持原版本；DMA、bulk、snapshot/export与RetainedShared gate
  均拒绝SystemSecret。现有五个root以显式Ordinary plan重建，尚无带SystemSecret mapping的production
  artifact，因此不能把格式传播完成写成Entropy reachability。
- **Next implementation slices（2026-08-30，RetainedShared 前置链）**：先把`FaultDispatchAuthority`纳入唯一
  `ProductionRuntimeAuthority`，由内核为initial与dynamic mapping统一分配nonzero
  `KernelMappingView.epoch`；`ResidentAttachment.mapping_epoch`只保存该epoch，初始映射必须先注册view再
  attach/map，SYSTEM MM/assembler/stream不能自选。fault owner随aggregate以unarmed key原地构造；
  BootWired view与non-dispatchable Thread owner登记不依赖key，ServicePager route/thread dispatch/reply只有在approved boot entropy一次性arm
  nonzero key后可用。initial登记必须实现`Staged -> Unpublished -> Published`与move-only rollback lease：
  materializer用staged view epoch准备resident/PTE，StartCommit auxiliary gate在scheduler publication前
  发布route与Thread；失败先撤PTE/attachment再消费lease，已Published禁止boot私有unregister。最后增加D130专用全有或全无mutation reservation，
  在同一个短gate中核验每个remaining owner的exact lifecycle/AddressSpace generation、current view、
  read-only PTE、attachment、claims与class，形成canonical `RetainedShared` digest；D90不向SYSTEM MM发RPC。
  这些切片都不接production dispatcher。随后在同一个production原子切换中
  以move-only VM/root release plan释放root和ASID、推进AddressSpace generation、原地铸造并消费opaque
  `AddressSpaceReclaimReceipt`，同时用actual HandleTable `close_all` fact替换旧布尔并删除整个raw
  `ReclaimDomain`/旧dispatcher。generation耗尽进入`Retired`也是合法完成，不建立双dispatcher或
  compatibility switch。
- **Progress（2026-08-30，D130-G/H fault owner core）**：唯一`ProductionRuntimeAuthority`已经原地持有
  unarmed `FaultDispatchAuthority`；initial view core已硬切到`Staged -> Unpublished -> Published`，
  move-only token/lease绑定exact AddressSpace、pager mode、完整view digest/count与nonzero epoch。
  Vacant generation floor允许跳过未观察代际和prepublication同代重试，但D90 release后拒绝同代复用；
  publish采用effect-free preflight与mutation前全量重查的不可失败commit。BootWired可以在Unarmed状态
  绑定exact首Thread，但fault只产生无reply/pending的bootstrap invariant；ServicePager的publish、后续
  Thread绑定、dynamic view与dispatch均要求Armed，后续Thread还必须继承首次publish固定的process、
  LifecycleEpoch与FaultOrigin。当前切片只建立owner core与host证明，尚未把approved entropy receipt、
  BootRootMaterializer、StartCommit auxiliary、prepublication rollback和D90 production composite接入；
  `ResidentAttachment.mapping_epoch`仍要在下一切片从layout generation切换为exact view epoch。
- **Next atomic cut（2026-08-30，D130-I）**：下一生产提交不得拆成按root或按阶段保留旧语义的旁路。
  materializer只在页准备期间持有Staged token；整代可失败prepare闭合后、第一项attachment/PTE publication
  以前提交为Unpublished，并把每个root的move-only lease移交`BootGenerationLedger`。ledger跨越materializer
  退休，统一供PM、MM、post-MM root StartCommit auxiliary或prepublication rollback消费，不能从digest/
  receipt重建lease；移交后ledger进入`RootViewsUnpublished`，回滚消费全部lease以后进入
  `RootViewsRollbackPending`，只有materializer完成本地capacity/scrub/finalize tail并Retired才允许回到
  `InventoryBound`。同一硬切还必须把initial resident attachment改为exact view epoch，删除boot路径上的
  `record.generation`双语义，并同步接通三条StartCommit、全部失败回滚、D130 exact current-view观察、fault
  freeze/thread unbind/release。materializer退休后的失败路径复用D130底层全AS detach verifier和短mutation
  gate，但保持`DraftBound|InitialLayoutSealed`的prepublication语义：先PTE/attachment closure并把零引用页
  绑定exact future StartFailed ExitOperation送入既有D130 `DetachedAwaitingScrub`，再消费ledger exact lease，
  最后提交同一identity的typed `StartFailed`。后续D90从既有scrub cursor续跑，不重扫空VM；不得借此提前推进
  Process `Reclaiming`或铸造D90 receipt，也不得新增长期rollback journal。post-draft整代回滚必须在第一项
  mutation前，把detach实际leaf/unique-page数、lease mapping数与canonical materializer journal/blueprint
  完整对账，rollback receipt使用对账后的实际计数。ledger
  只有在全部lease槽为空后才能clear generation。任一子项缺失都不得合并。approved entropy arm、runtime ServicePager dispatch、
  dynamic view生产入口继续作为后续独立切片；BootWired初始闭环不依赖reply key。
- **D130-J 前置内部切片（D130-I hard cut进入门）**：fault-only raw dynamic view安装/撤销已经收缩为move-only prepared core，
  由AddressSpace短mutation reservation包住；install只从accepted `MappingRecord`机械投影并共享initial的
  AS-local epoch计数器，完整candidate view进入identity digest；lifecycle申请reservation时必须回到fault
  authority重验current view set/slot/next epoch，禁止重复preflight形成的stale token在commit阶段panic。
  empty revoke必须先证明无pending fault、PTE与resident attachment。device map/detach等任何已prepare但
  尚可修改PTE的事务同时占用同一个AS mutation slot直至commit/abort，不能与View或D130 reservation交错。
  该内部切片仍没有production caller；第一个caller必须从lifecycle-owned layout/runtime reservation取得
  accepted `MappingRecord`，不得把caller自报record直接送入这些原语。随后建立
  内部protocol-core也已建立target+全部remaining owner/page的D130全有或全无reservation与`RetainedShared`
  证明：同一`(teardown key,reservation digest)`同时占住lifecycle-AS、fault-AS和candidate resident-page
  三类短mutation lane；target只接受
  `Process Reclaiming + AddressSpace Frozen + fault Frozen`，remaining owner接受
  `Live+(Published|PagerDead)`、`Frozen+Frozen`或
  `DraftBound+Unpublished`的exact组合；对全部candidate page反扫所有lifecycle root，关闭PTE-only owner缺口。
  discovery后按lifecycle-AS→fault-AS→page写短marker并完整二次核验；prepare/commit validation失败与显式
  abort都按exact key/digest/count清理三类marker，不依赖已签名phase/view重扫。StartCommit、Prepared abort、
  exit、initial publish、dynamic view、freeze、pager death、fault release、install/DMA/bulk均已受相应marker gate
  约束；generic resident detach已固定为scrub-only。成功由resident authority消费整组marker，mixed页分别进入
  Detached scrub或Live RetainedShared，不能再用只认Detached页的旧cursor。本切片仍不接production
  exit。`MappingViewState::Reserved`是可逐页物化的区间状态，不是逐页residency：具体共享页只要current
  view、只读PTE与attachment三方exact闭合即可保留；空Reserved区间或任一单边事实不能形成页存在证明。
  两个Frozen共享owner竞争时，后进入者只返回`WouldBlock`并在短reservation释放后重扫，不持锁跨HiveBase scrub。
  protocol-core现有host验证覆盖三层marker后的VM-prepare/commit-validation失败清理、DraftBound StartCommit/
  publish冲突、Live exit/freeze/pager-death冲突、dynamic view双向冲突、两个Frozen owner和mixed disposition；
  production唯一runtime gate、root/ASID release、最终receipt与Reserved+PTE的production FaultInstallCommit仍是
  后续原子接线，不能把内部core写成D130完成。
- **Checkpoint 审计边界（2026-08-30）**：ledger-owned unpublished lease、materializer rollback
  前半、resident gateway exact retry以及上述D130-J owner proof可以作为无production caller的
  host-verified checkpoint保留。当前`ProductionBootGenerationState`上的production-shaped方法仍把
  fault/resident authority作为参数传入，而不是只能从唯一`ProductionRuntimeAuthority`的同一incarnation
  私有投影；`UnpublishedViewLease`本身也不承担跨authority实例认证。因此这些方法不得接trap、NORMAL
  dispatcher或root coordinator。C3首次真实caller必须是`ProductionRuntimeAuthority`上的窄composite，
  在一个runtime gate内直接借用其lifecycle/fault/ledger/boot/resident/wait/object字段；不为lease增加可复制
  owner id，也不允许调用者拼装同形authority。现有StartFailed前半只安全停在
  `DetachedAwaitingScrub + Unhealthy`，没有root/ASID释放或`UnpublishedRollback` closure fact，不能被
  Completion/ledger清理/PM观察解释为完成。旧`prepare/commit_boot_terminal_finalize` raw receipt tail在
  typed final-release hard cut前继续不可达并必须随cut删除。
- **Atomic cutover boundary**：前置切片不得提前释放root/ASID、铸造receipt、删除raw
  `ReclaimDomain`或接旧coordinator：当前`ExitRecord`/`CompletionRecord`仍只有旧caller-writable布尔路径，
  若单独完成root释放只能丢失typed fact或制造临时双完成状态。后续先闭合remaining-owner/
  `RetainedShared`与dynamic view proof，再按上一项完成单次切换。
- **历史计划（已由2026-08-30 typed final-release checkpoint取代）**：先在无production caller状态建立`PreparedD90ExitFreeze`和
  `PreparedFaultDomainRelease` host闭环：退出prepare双向核对lifecycle/fault Thread set、fault owner/phase/
  pending与WaitCore，commit联合冻结fault和lifecycle；release prepare固定Bound/Pending/Terminal各自exact
  action，commit不再返回普通错误。随后分别加入不可转换的`PreparedPublishedD90FinalRelease`、
  `PreparedUnpublishedRollbackFinalRelease`与kernel-minted
  `AddressSpaceClosureFact`。fact kind只允许`PublishedD90`和`UnpublishedRollback`：已发布路径必须由private
  `AddressSpaceReclaimReceipt`原地消费；从未发布的StartFailed root完成lease/view/backing/root/ASID实际关闭
  后记录UnpublishedRollback，但绝不伪造fault Frozen、Published RetainedShared或D130 receipt。未发布的
  shared immutable package/code页使用独立`ReleasedBorrow` fact，只撤本地attachment并绑定外部owner/lifetime；
  current scrub-only unpublished core在普通共享package映射开放前必须补齐这条typed分支。最后一次硬切普通与
  published BootRoot exit、bounded progress、fault/root/ASID联合release、actual HandleTable close、
  CompletionRecord schema及全部raw `ReclaimDomain`/旧finalizer。Boot generation失败还必须在同一aggregate
  中联合preflight全部root的ledger rollback/empty-lease与closure plan，并原子发布全部closure facts；不得由
  materializer参数代签。任一子项缺失都不提交。当前HiveBase scrub
  adapter只足以关闭由boot generation journal取得的resident backing；在开放普通ServicePager运行时分配前，
  必须先把每个runtime page的exact backing operation/correlation纳入同一durable gateway authority，不能让
  D90按ResidentPageId猜测或复用boot-only correlation。M1的原子性仍明确依赖单decision hart+trap期间SIE关闭；
  多hart启用前必须把全部runtime accessor统一迁移到覆盖aggregate及外置Process/Thread表的显式guard，禁止只锁
  新D90入口而保留其它`'static mut`旁路。
  production caller复用exact `ProcessHandle`，不新增HandleType：只有boot handoff授予PM的
  `CoordinateReclaim` right可调用bounded `ProgressReclaim(ExitOperationId)`；kernel解析target handle并返回
  phase/sequence/pending observation，不把receipt交给PM。普通controller与dying Process均无该right；PM自身
  退出由BootGeneration内核协调器推进。同一right上的`AcknowledgeCompletion(ExitOperationId)`只在PM已把
  exact kernel CompletionRecord写入有界DeathJournal后使用，并只开放该Process槽的next generation；ack
  不删除单槽记录，old exact pair跨下一generation占槽仍可只读重放，直到同槽下一份CompletionRecord覆盖。
  它不接受完成bool/digest。BootRoot由ledger已记录termination/closure/completion的generation coordinator执行
  同一机械ack，不要求PM为自身确认。
- **Progress（2026-08-30，D90 typed freeze/fault-release checkpoint）**：无production caller的
  `PreparedD90ExitFreeze`已经联合核对lifecycle/fault current Thread双射、WaitCore、child abort、pending与
  D130 marker，并以不可失败commit先冻结fault再发布同一TerminationFact；exact retry重验Frozen两侧，
  不把split-brain当幂等成功。`PreparedFaultDomainRelease`固定每个Bound/Pending/Terminal action、historic
  first-owner provenance、完整initial/current view identity、pending和generation outcome；历史首Thread已按
  D100释放而sibling仍存活是合法形态。host kernel 561项通过。该checkpoint没有root/ASID/final receipt，
  没有删除raw入口，也没有production caller；到此停止扩展内部D130。下一步只实现C3真实SYSTEM-root
  caller所必需的Published/Unpublished final release和唯一aggregate投影。普通immutable package
  `ReleasedBorrow`在C4首个共享PackageRevision consumer前补齐；任意ServicePager backing、多workspace、
  多Thread深层竞争和SMP runtime guard不作为继续滞留C3的理由，unsupported shape保持fail-closed。
- **Progress（2026-08-30，typed final-release/replay checkpoint）**：
  `PreparedPublishedD90FinalRelease`与`PreparedUnpublishedRollbackFinalRelease`已经分别闭合fresh prepare、
  root/ASID/fault/Wait/HandleTable/Process不可失败final release、kernel-minted
  `AddressSpaceClosureFact + CompletionRecord`和exact replay；published路径还可在lifecycle已完成而ledger
  closure缺失时用同一CompletionRecord修复closure。单root lifecycle final-release 已经闭合 quiescent
  HandleTable、exact WaitCore、AddressSpace closure 与 CompletionRecord 的 prepare/commit；但整代
  unpublished rollback 尚未把 ledger root-completion 的全部拒绝条件纳入首个 lifecycle mutation 之前的
  联合preflight。当前外层仍可能先提交某个root的lifecycle final release，再由返回 `Result` 的 ledger
  record 拒绝，因此不能宣称canonical整代提交不可失败，也不能宣称后一个root失败时前缀零效果。
  当前仍不是production完成：
  published composite虽已在`ProductionRuntimeAuthority`，尚无真实trap/coordinator caller；unpublished
  composite也已有`ProductionRuntimeAuthority`上的crate-private wrapper，底层`boot_runtime`参数化helper只
  是其内部机制seam，不得成为另一条production接线；真实
  SYSTEM-root调用链也不存在。Completion handoff的host core已加入：final release后kernel tombstone在PM有界
  DeathJournal或BootGeneration ledger确认前阻止Process槽复用，exact
  `AcknowledgeCompletion(ProcessHandle, ExitOperationId)`只开放next generation；acknowledged记录跨下一代占槽
  仍可按old exact pair只读重放，直到同槽下一份CompletionRecord覆盖。普通allocator、boot reserve、
  `StartPrepare`、late reservation failure与MAX retirement均有focused host测试。它仍没有受信production caller，
  不得写成cutover完成。下一切片顺序固定为：bounded coordinator/真实SYSTEM-root caller（含PM
  DeathJournal/Boot ledger ack）→ cross/formal/QEMU门。
  该production caller必须同时接管`ScriptOsNative`的用户致命fault：当前trap的F1b `death_convert ->
  legacy exit_process`会绕过TerminationFact/D90/tombstone，只能继续服务冻结的`LegacySyscall`世界，不能处理
  formal进程。C3 test generation在C7前也不得同时启动LegacySyscall进程：legacy `process_create`直接扫描同一
  production Process表且不知道completion tombstone；为这段短迁移期增加跨世界查询桥只会形成第二套authority。
  正确切换是formal generation不产生legacy caller、Native fault进入D90，C7再整段删除legacy create/exit。
- **Progress / architecture debt（2026-08-31，boot unpublished rollback typed normalization）**：只把
  `Process未Live`或`started_mask==0`当作unpublished-safe是不成立的。`PmStartFailed`的专用整代
  normalizer已经形成production-shaped正向checkpoint并通过host正向闭环，`boot_runtime` aggregate API也已接入该primitive；
  这只证明当前受验证BootBundle与唯一formal coordinator的调用图可达，不等于下述exact seam硬化已经闭合。它以phase、
  不可变journal及
  ledger/lifecycle exact PM StartFailed事实作为短事务witness，不再读取或二次abort PM permit；先全量
  对齐root plan/draft/当前BootStaged snapshot，并联合preflight全部non-PM Prepared publication permit、
  Unpublished Endpoint完整引用集及无注册source、typed producer、table abort和terminal StartPermit
  WaitSource，随后才不可失败地逆序清理并把materializer推进到`LaunchDraftsFailed`。active Endpoint
  waiter会在零修改处拒绝；generic tail继续拒绝原始`PmStartFailed`。formal C3唯一kernel-private boot
  coordinator已在PM StartCommit terminal failure分支调用该aggregate，host、cross build与final-ELF静态门
  已通过；尚缺外部签名key驱动的QEMU故障注入，因此只能计为production call graph reachable，不能计为
  end-to-end teardown验收完成。normalizer与D130尾部完成后ledger保持`Unhealthy`，不得回到
  `InventoryBound`。
  `MmStartFailed`的published-D90状态边界已经确定，但其generation coordinator/closure caller尚未接线：
  它仍含Live/Published PM、Consumed permit/Published Endpoint及PM started bit，只能先走published
  D90/generation coordinator，永远不得转入unpublished rollback。
  后续验收仍需覆盖non-PM permit Consumed、Endpoint/WaitSource ABA、child snapshot漂移、全部preflight
  失败零修改及PM-only generation。ledger predicate必须证明canonical与越界StartPermit source数组均为
  `None`，coordinator还要独立证明WaitCore exact source已销毁；Consumed必须转published D90，Vacant/下一
  generation只有同一次bounded abort witness才可视为幂等。unpublished final-release preflight同时要求
  table quiescent及exact WaitCore可解绑；后续必须增加整代 ledger completion plan，在所有root的lifecycle与
  ledger prepare全部成功后才允许首个root提交，并把ledger record拆成不可失败commit half。专用commit
  在Process进入`Reclaiming`前重验同一WaitCore，不得以generic `ObjectAccess::close_all`补做typed cleanup。
  active waiter的单root零修改门已经覆盖；“后一个root失败时前一个root零修改”仍是整代completion plan的
  必补验收门。详细状态矩阵与
  安全门见`startup-and-exit.md` §2.18.6。
  后续最小硬化项：把post-Frozen ledger最终rollback commit的入口断言从
  `SourceReleasePending|RootsMaterialized|Unhealthy`收窄为exact `PmStartFailed + Unhealthy`，并直接测试
  `SourceReleasePending`只能对同一resident receipt重试Freeze、`RootsMaterialized`只能继续PM启动准入，以及
  `RootsMaterialized -> PmStartFailed -> Unhealthy -> typed normalizer`；同时为
  `preflight_initial_handle_normalization_ledger`补齐materializer/ledger逐root exact identity对齐；PM failure
  normalizer自身还要拒绝endpoint/initial-handle journal的prefix缺口、trailing残留、重复object/permit与
  blueprint intent漂移，并把PM observable state收窄为exact `ExitPending + DetachedAwaitingScrub`，不接受
  `Reclaiming`或completion tombstone代签当前attempt。generic D130 table-abort seam也要显式证明journal已空、
  table已quiescent且typed producers已归一化，不能只靠caller顺序约定。它们是局部契约与crate-private seam
  硬化，不得扩成新的phase、receipt或兼容路径，也不阻塞当前timed WaitOne/idle切片。
- **Architecture debt（2026-08-31，absolute-deadline 等号边界）**：WaitCore 已按
  `now >= deadline` 判定到期，但 kernel-local StartPrepare/StartCommit 等 launch request gate 仍按
  `deadline < now`，会让同一个 `AbsoluteDeadline` 在 exact tick 上得到相反结果。后续以一个独立机械
  切片把所有 request-side “尚未到期”统一为 `now < deadline` 并补等号边界测试；当前 PM→MM
  scheduler 切片不得只修 formal dispatcher 一处而保留 generic launch 的另一套语义。
- **Architecture decision（2026-08-31，production layout/caller gate）**：每个boot root的
  `LayoutWindow`与最大stack随机padding属于exact `MachineBootRootProfile`，进入
  `BootServiceSetPolicyDigest`与source-independent root blueprint。production resident commit将删除调用方
  `BootLayoutPolicy`参数，materializer只能消费逐root blueprint事实；当前C3各root可以同值但不能合并成
  global policy。formal-c3只允许调用同一个kernel-private boot coordinator，在唯一runtime mutation gate
  内完成begin/materialize/Frozen/PM StartCommit。Frozen前失败才走typed cleanup +
  `CommitRolledBack/InventoryFailed`；`PmStartFailed`已经post-Frozen，只做normalizer/D130并保持
  `Unhealthy`；`MmStartFailed`继续published-D90-only。禁止PM syscall、idle hook、formal常量窗口或第二
  dispatcher作为过渡。
- **Architecture debt / next gate（2026-08-31，early source-transaction retention）**：当前
  `begin_production_generation`把`ledger.begin -> BindGeneration -> initialize_materializer`放在一个
  返回`Result` 的 composite 内；Bind response丢失或本地init拒绝会drop唯一
  `BootGenerationMaterialization`，但ledger已是`BlueprintDerived/InventoryBound`且Busy。这是真实
  formal-c3 caller的P0阻塞，不得靠fail-stop或重建source slice掩盖。下一实现切片必须：
  把全部静态capacity/resident/key检查提到ledger mutation前；让本地begin先返回仍由唯一
  coordinator持有的live transaction；再以接收`&mut transaction`的分段方法执行exact-idempotent
  Bind和不可失败发布。不新增长期phase/entity，不返回可导致transaction被丢弃的owning
  error。host门必须覆盖首次Bind已在HiveBase提交但SoS丢response、exact request重试取回同一
  tombstone、非exact request拒绝、以及失败期间ledger generation/source epoch不重铸。
- **Architecture decision / next gate（2026-08-31，snapshot + pre-Frozen terminal close）**：第一次
  SBH1 exchange 前必须把 live `SourcePresented` page 复制为 caller-owned
  `[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]`；`begin/bind` API 只接收这份 snapshot，不得跨
  mailbox write 保留 live view。Frozen 前失败的本地 typed cleanup 必须统一驱动
  `abort_prepublication`/root-view rollback 直到 `Retired`，且 ledger 必须已回到唯一准入
  `InventoryBound`，才能发送 `CommitRolledBack`。Materializer rollback receipt 自身封闭
  source epoch，bridge 不接受 caller 自报 epoch/digest；非 `InventoryBound`、尤其
  `RootsMaterialized/Unhealthy`，transport 调用数必须为零。同步不返回的 formal
  coordinator 在栈上保留 opaque receipt，响应丢失时对 HiveBase tombstone 发送字节完全
  相同的请求；本阶段不新增长期 pending 实体。Host 门必须覆盖相位拒绝零transport、
  first-response-lost exact retry、receipt/ack drift、source epoch ABA 和
  `PmStartFailed Retired + Unhealthy` 绝不 terminal-close。
- **Architecture decision / staged acceptance（2026-08-31，formal PM execution，已完成到First VU/PM fatal静态门）**：先交付
  `PM Active, execution closed`：real raw producer/Frozen/PM StartCommit 可达，但 Thread 仍 Ready、
  current/VM active mask 仍空且立即停机。再以独立切片交付 `First VU execution`：在唯一
  runtime gate 中联合 exact PM StartFact、formal publication 与
  `switch_address_space(None, Some(PM AS), decision vHart, ...)`，原子提交 hardware satp、
  VM active/resident-hart 账本、Running/current tuple，再进入用户态。公共 Native trap
  save/restore/sret 从 `entry.S` 抽出，但 formal dispatcher 必须独立且只使用
  `ProductionRuntimeAuthority`；禁止引用 legacy `proc.rs`/`trap.rs` 或新增第二组 current state。
  bootstrap 侧同时将 kernel binding、group bases 与经过 PTE 前 `1..=63` 校验的
  decision vHart 收进现有 `BootstrapVsRootReceipt`；`PreparedFormalBootstrap` 取消 `Copy`，
  root fact/runtime owner 不再从松散 locals 补造事实。
  Formal entry 在首个 mailbox write 前还必须把完整 4 KiB `SourcePresented` volatile-copy 到
  caller-owned snapshot，并从同一次 `machine_generation::manifest()`取得 bootstrap 与 root policy；随后
  只尾调用一个 runtime facade。Formal bootstrap 的 source slice 必须在 page-table receipt 产生后结束；
  production facade不接收caller source地址/长期slice，aggregate只在fixed aperture内为live materialization
  transaction构造短借用，并在Freeze撤销lease前结束全部Rust引用。Production aggregate 内部从 ledger exact `ClockEpoch` 与当前 `rdtime`
  构造 PM StartCommit 时间，禁止 caller 注入。Bind/freeze/scrub/terminal 只对明确 provider uncertainty
  exact-retry；PM StartCommit 若返回错误但 ledger 仍为 `RootsMaterialized`，按内部不变量破坏 fail-stop，
  不盲重试；只有 exact `PmStartFailed + Unhealthy` 可进入 typed normalizer。Gate 1 成功还必须证明仅 PM
  started、ready mask 为零、current tuple/VM active-resident hart mask 为空、hardware仍使用bootstrap
  `satp`且`stvec/sscratch/sie`为零。
- **Closed architecture gate（2026-08-31，formal supervisor branch）**：Gate 1之后不能直接
  写PM `satp`。当前`VmCore::PagePerms`只会安装`PTE_U=1`的ordinary resident leaf，PM AddressSpace
  没有kernel code/runtime/stack映射；硬件切换后下一条S-mode指令不可证明可取。下一切片先把D126
  bootstrap root中kernel image/private、bootstrap stack与page-table arena所在的唯一1GiB L2 subtree
  封进`BootstrapVsRootReceipt`，并证明D123 source/control等private aperture位于其它slot。
  `VmCore`只采用一次该seal；每个AddressSpace root借用同一个exact external supervisor entry，普通
  user/MM/fault/device map与D130 walk全部拒绝该slot，final release只断开entry、不递归释放
  bootstrap-owned subtree。随后才实施First VU execution的Ready→Running/current tuple、现有
  `switch_address_space`、formal trap fail-closed入口与`sret`；首个formal ABI trap dispatcher/return和
  Native fatal→D90再单独接线。禁止以legacy kernel恒等区、直接identity map、`PTE_U` kernel页或裸
  `csrw satp`作为过渡。本阶段不引入KPTI双页trampoline；若未来采用，必须另行重做VM切换线性化。
  地址核对已确认旧exact-six六个root的`0x4000_0000..0x8000_0000`用户窗口与kernel supervisor
  同占L2 slot 1。下一切片先把C3普通root窗口、machine-policy digest、六root profile/generated
  source原子迁到slot 2（`0x8000_0000..0xC000_0000`）；slot 3从`0xC000_0000`起继续专属D123
  private aperture。旧窗口不保留兼容值，迁移完成前禁止Gate 2。
  实现切片不新增external table allocator或per-root refcount：receipt投影唯一
  `BootstrapSupervisorBranchSeal`，`VmCore`只可在无root/ASID/hart residency时adopt一次；此后
  `alloc_root`自动安装entry。所有普通GVA入口在`child_index`前拒绝sealed slot，D130 canonical walk
  只核对并跳过，`free_root`在whole-root closure内detach entry后仅释放local tree。seal digest按slot 1
  reachable tables的canonical DFS绑定root/arena/kernel binding并拒绝alias/cycle、`U=1`、W+X或slot 3
  混入。bootstrap page-table arena的RW data alias在M1视为kernel-private、非recursive mapping；boot后
  read-only化是会改变source closure/seal时点的独立hardening，不阻塞Gate 2。在此之前adopt、
  StartCommit、每次switch与D130/final-release preflight都必须重算live branch digest，不能只比root
  entry；hash必须发生在硬件切换或teardown首效应以前。
- **Depends on**：AUTH-1、WAIT-1、IPC-1；`RetainedShared`切片另依赖MM-2、PAGER-1的
  `MappingRecord`/`KernelMappingView`权威链。
- **Architecture**：`docs/architecture/execution/startup-and-exit.md` §2.17、§2.18.3–4，`docs/architecture/kernel/process-thread-and-scheduling.md` §2.21.2，`docs/architecture/kernel/faults-and-interrupts.md` §2.24.4–5，`docs/decisions/D130-address-space-reclaim.md` / D90/D92/D100/D110/D113/D130。
- **Goal**：实现 Draft/Prepared/Live/ExitPending/Reclaiming/Finalizing/Completed；scoped LaunchAuthority、typed linear StartPermit、InitialLayoutSeal/InitialThreadPlan、InitialHandleTable Move/Delegate staging、Process+AddressSpace+初始 Thread 原子 StartCommit、StartFact digest、lifecycle attachment gate、TerminationFact、reclaim receipt、FinalizePermit、CompletionRecord。
- **Required invariants**：退出无需 PM 批准；freeze 后不返回用户态；资源 install 与 freeze 线性化；slot在finalize与受信Completion ack前均不复用；正常/fault/kill 共用同一 teardown；reserve耗尽保持Frozen并升级unhealthy；DeathJournal满时以不ack形成背压，不丢Completion事实。
- **Required gates**：T1–T5；重复 start/exit/finalize、start failure、attachment/freeze race、PM/provider crash、receipt 丢失、最后线程并发、waiter 多观察者。
- **Deletes**：generic KernelPermit type/跨 arena raw 碰撞、启动 GrantSnapshot 权威、PC/SP 塞入 AddressSpace image facts、watch syscall、正常退出清 watcher、PM exit grant、exit 即释放进程槽、W-block last status。

## 8. P2：DTB 资源清单、内存、pager 与受控设备数据面

### MM-1 4KiB AddressSpace/ASID/PTE primitive

- **Status**：`ACTIVE`
- **Progress（2026-08-24）**：已实现有界 Wired+Pinned Sv39 页表池、exact
  Table/AddressSpace generation、4KiB map/unmap/protect、W^X/NX/canonical/overflow、
  exact active/resident virtual-hart ledger、标准 SBI RFENCE 与 HiveBase
  `HFENCE.VVMA`/`fence.i` request-ACK closure。调度切出保留 resident，mutation 只在 exact
  ACK 后释放 attachment/页表页/ASID；首次切入也同步 I-cache，Frozen 只允许切出。
  `-smp 1/2/4` resource-only QEMU 已对账 target/translation-ack/icache-ack。leaf PTE 编码 workspace GPA PPN，PTE 拆除所需的
  opaque ResidentPage identity 使用仅对有效 leaf 建项的有界稀疏派生索引，不再按
  `页表页 × 512` 常驻第二张 dense owner 表；唯一 backing/claims authority 仍是
  `ResidentPageAuthority`。map 使用 reversible unpublished prepare（把 exact
  attachment slot 转为 Reserved，并可建立空页表路径）+ one-shot infallible commit；
  外层事务失败时必须 abort 并裁剪空路径，unmap 在 shootdown 后才归还 resident
  identity。attachment/页表页/ASID 三种预算独立耗尽，且都在 leaf 发布前结构化失败。
  M1 profile
  当前为 240 个页表页、1024 个有效 leaf attachment 与 256 个同时 live ASID；ASID
  数值仍使用完整 16 位命名空间，只稀疏记录 live 集。空表裁剪、ASID 回绕不碰撞、
  generation 耗尽退休、attachment exhaustion 原子失败与 D90 整树回收均有 host
  test。C3 必须按正式 BootGeneration ResidentPage/commitment/recovery budget 重算这
  三项 ceiling，并用 per-workspace vCPU route/VMID 接通正式 trap scheduler；当前 DTB
  identity route + parked secondary 只证明 C2 transport。真实 HiveBase extent/page
  authority 与可选 huge-leaf 合并仍待后续门。
- **Depends on**：CORE-1、AUTH-1、LIFE-1。
- **Goal**：保留 HiveBase 2MiB G-stage extent，但 VS 进程页切到 4KiB；建立 AddressSpace/ASID generation、`Building -> InitialLayoutSealed -> DraftBound -> Live -> Frozen -> Reclaimed`、4KiB map/unmap/protect、跨 hart shootdown、I-cache sync 和页表页 Wired+Pinned 所有权。
- **Required gates**：T1–T5；canonical/overflow、W^X、seal 后初始 mapping mutation、guard、stale ASID、shootdown 后复用、2MiB huge leaf 拆分负向。公共 ABI 不返回 GPA/HPA。
- **Deletes**：`map_block/unmap_block` 和用户中间表 2MiB leaf 作为正式 VM。

### MM-2 MemoryObject、MappingRecord 与 commitment

- **原 fault owner 首次 pager 激活机制（2026-09-13，临时§243）**：启动 view 的原数组
  前缀永久 Wired，首次 route 激活不改初始 seal/digest/epoch；原动态 revoke 和 dispatch
  同时保护该前缀。move-only prepare 重查完整 owner、唯一首 Thread、当前 view set/epoch
  与 D130 reservation，旧 mutation/release token 随 route 变化失效。三项回归与四类运行时
  变异已覆盖机制；当前无 production caller，exact MM Ready/BootServiceSet、fault 专用
  typed IPC/reserve、动态 mapping 联合提交仍须接通，不开放匿名 grants，不勾选5.3/H3/H4。

- **FaultReply 密钥前置（2026-09-13，临时§242）**：原 Ready Entropy 通过 ABI7
  CurrentExecution op5，把同一 CryptoReady DRBG 的专用输出一次性装入原 fault owner。
  当前完整身份、私有 SystemSecret RW/NX resident range 与读取前重放门均由原 authority
  核验；显式密钥暂存区擦除。四类受控变异失败，实际 Native/47-root kernel 栈与调用链
  证据保留。七根 profile 按实际 ABI7 ELF 整体重建，是离线 checkpoint；未运行正式
  key trap 或十一根 generation。动态 view/ServicePager、VM leaf 与 fault 联合交易继续。

- **原kernel页身份消费（2026-09-13，临时§241）**：原Committed Preserve/当前完整
  StartFact/MMReady解析页，原HS adapter校验完整回复后绑定同一ResidentPageId；不找
  新Vacant，不重清内容或重置Live状态。来源随D130/bulk记录保留并绑定摘要，旧scrub
  无权回收Anonymous。正式fault尚未调用；VM叶/ServicePager/动态view、MM子Resident、
  H4/heap及十一根联合验收继续，匿名grants与整代guard保持，MM-2仍ACTIVE。
- **HS实际物化（2026-09-13，临时§240）**：原extent记录增加512位resident事实；原
  gateway v2从完整Committed Preserve接单页selector，首次whole2MiB清零→原G-stage
  RW/NX叶→HFENCE→resident计费，重试不清内容。原Frozen trap按journal逐叶重验整个
  private tail；64个未来GPA槽在原Prepare元数据中保留。HS headroom排除已物化位，
  Native op7拒绝Materialize。真实原表/原物理ledger回归、双运行负例和正式HS/kernel
  栈门见§240；kernel ResidentPageId/VM消费、MM子resident、fault/Pager与H4继续，
  anonymous grants与整代C4 guard保持关闭，本项仍ACTIVE。
- **Status**：`ACTIVE`
- **Current evidence（2026-09-12，临时§221）**：下述anonymous/stack核心现由
  `scriptos-system-services::mm_core`持有；冻结的legacy module与layout-core依赖已删除，
  kernel跨cratehost测试消费同一新位置，不增加kernel的production服务依赖。物化
  commit/abort失败交还原token，4项新增失败/回滚/原子range测试通过。Native MM
  Endpoint、exact caller/object/mapping registry、HiveBase commitment/reclaim与journal
  仍未接入；本地u64 identity/resident binding不能作为生产locator或receipt。
- **Guard projection evidence（2026-09-12，临时§222）**：kernel派生view保留两侧
  永久guard；initial/current/dynamic identity含guard，reserved view排斥完整占用范围，
  fault只命中data。5项边界/身份/动态重用回归、kernel944项与独立formal ELF构建、
  汇编边界和完整kernel调用图门通过（runtime231376、bootstrap60816 bytes），
  不据此宣称匿名MemoryControl、backing或H3/H4已经可用。
- **Runtime placement evidence（2026-09-12，临时§223）**：ordinary dynamic view与
  device/bulk投影按同一lifecycle range检查核对LayoutWindow、initial guard、未ack
  reservation及全范围PTE空洞；两个projection必须读取实际FaultAuthority的Published
  owner/view集合。双向排斥与失败无副作用已验证，948项kernel回归、formal ELF及
  汇编/调用图门通过。MM自有device/bulk外围guard仍在原registry，不另建kernel策略账。
- **Workspace backing primitive（2026-09-12，临时§224）**：唯一HiveBase FrameLedger
  增加workspace exact物理lease；原typed boot与legacy分配共账，失败不消耗frame/epoch，
  完整release/quarantine失败返回同一线性token，stale epoch与隔离frame拒绝释放。18项
  host原模块测试、独立实际HS ELF与128KiB调用图/汇编门通过（123024 bytes）。物理lease
  仍由未来资源事务持有；运行期gateway、OperationId journal、quota/Preserve receipt、
  G-stage/page backing与closure证明未接通，不作为H3成功commit或真实运行证据。
- **Resident owner接线（2026-09-12，临时§225）**：原4MiB boot resident reservation
  已持有一个覆盖两frame的workspace lease，取自核验后的machine profile。private
  aperture在prepare/commit和source关闭后的访问均重验tables与resident workspace；
  原boot epoch和物理lease epoch独立，关闭先验owner再scrub，失败保留原token。
  27项限定host源模块测试及实际HS ELF的128KiB调用图/汇编门通过（122880 bytes）。
  这是已有arena的生产owner接线，未开放Ready后acquire，也未实现runtime quota/
  commitment/journal；MM请求及H4闭合仍按原依赖推进。
- **Runtime admission设计边界（2026-09-13，临时§226）**：已确认existing
  `ResourceLimits`只是ordinary持久ceiling，不能代签实际容量；SYSTEM额度也不能取自
  legacy region_size或IPC operation budget。2026-09-13用户已确认
  [runtime-memory-admission-design.md](runtime-memory-admission-design.md)：HiveBase
  保存workspace额度与可靠容量账，MM保存逻辑子额度，SYSTEM拨款进入原machine-sealed
  root policy。实现已获授权；新runtime成功路径仍须按同一跨层journal接通并验证。
- **Runtime admission policy输入（2026-09-13，临时§227）**：记账分工已获用户确认。
  同一BootServiceSet的workspace/root三类页ceiling与四reserve进入v7摘要，C4外层拒绝
  缺组件/错roster；现有HS与kernel consumer拒绝尚不能import的新组件。shared320、
  packaging111（7 ignored）、kernel948、HS policy1及实际HS/VS ELF门通过，原栈预算不变。
  这是构建输入与运行拒绝边界，真实boot import、machine测量、两层journal、匿名接口和
  Native heap尚未接通，H3/H4继续开放；具体编码/数量沿既有授权实现。
- **Runtime admission import（2026-09-13，临时§228）**：同一 machine policy 经
  C4 编译 profile 的 SOSMMI6 到原 MM registry，完整 policy/root ceiling 绑定原
  registry/Ready 摘要；初始实际用量在对象创建前及 stage 前检查。默认 C3 保持 v5，
  HS 拒绝门保留。C4 联合 host tests 与 RV64 MM 实工件通过，但真实十一根 generation、
  machine 预算、HS workspace receipt/runtime journal 和匿名 heap 仍未闭合。
- **HS runtime parent（2026-09-13，临时§229）**：原 workspace owner 独占存储
  内接入 bounded 父额度/Preserve journal，以真实 FrameLedger lease 提前担保容量，
  同一 object 的4KiB请求复用2MiB extent。四类 reserve 不可被 ordinary 借用；Frozen
  对账包含原 boot semantic 和独立 temporary transport，后者沿原关闭事务精确退款。
  59项限定host测试和实际C3 HS原栈/汇编门通过（123024 bytes）。C4 HS guard仍保留，
  新匿名ABI/联合提交、PTE/fault、Native heap/H4与完整十一根资源门继续，不能由此宣告Ready。
- **MM runtime child（2026-09-13，临时§230）**：C4 SystemMemory revision2与explicit
  页范围descriptor已固定；C3/C4命名Ready与相应artifact/provenance不受feature偶然影响。
  原layout owner保留anonymous对象、128项终局journal与实际root子用量，含旧device/bulk
  virtual费用。完整workspace generation与请求高水位堵住漂移/重放，Unknown不退账。
  C4全部服务target check、实际MM ELF和相关host测试通过；匿名client仍不授予，kernel/HS
  联合提交、父runtime费用、PTE/fault、H4、Native heap与十一根联合门继续。
- **Private memory bridge（2026-09-13，临时§231）**：C4-only SBH1 function2使用原U=0
  控制页、原HS workspace journal/FrameLedger；默认C3及HS本地feature门均拒绝。共享
  请求替代HS重复类型，kernel原adapter核对完整回复，Unknown/error不代签Abort。
  默认/C4 shared与kernel、限定HS62项、真实两代HS原128KiB门与9项证明器回归通过；
  C4 kernel实际构建通过。Active MemoryControl匿名路由、联合operation journal/首次拒绝
  终局与关闭重发、PTE/fault及H4/Native heap继续；不以private wire代签Native成功。
- **Anonymous lifecycle projection（2026-09-13，临时§232）**：复用原32个runtime槽保存
  完整target StartFact与private匿名MappingRecord，双侧guard进入同一占用检查；按实际
  页表遍历检查空闲，64GiB预留不分配页表。class/scope/ChargeOwner从sealed root派生，
  物理workspace只从原HS semantic backing固定。退出后保留原槽直到确认abort或H4关闭；
  当前没有匿名PTE/fault view。15-word codec不扩v3 grant，Active MemoryControl journal、
  明确revision路由、完整import/highwater绑定与父子联合事务继续。
- **C4 terminal artifact repair（2026-09-13，临时§233）**：原MM原位D90借用scratch的
  control plan，移除既有C4 ELF中的416-byte搬移；不改变撤销校验和存储。实际两代kernel
  均通过原汇编、fixture、45-root与bootstrap栈门，runtime231376、bootstrap60832/61104
  bytes，原预算不变；这些可达路径证明不外推尚未接线的匿名慢路径。
- **Active anonymous transaction（2026-09-13，临时§234–235）**：原MemoryControl128项
  journal与C4 v4/op7已接formal MM路由，绑定sealed import/highwater、完整target与原
  physical workspace。Unknown保留意图，确认absent先关闭重发；退出不能撤回可能已发送
  的Commit。C4 MM grant5/Ready7独立于固定C3；不新增父额度/PTE。8项实际kernel反例、
  两feature的shared/kernel/packaging与HS原模块41项通过。补入遗漏MM入口后实际两代
  46-root栈/汇编门通过，原预算不变。MM服务bridge、client grants、fault/resident/H4、
  Native heap与C4其他根显式SystemMemory profile仍须继续。

- **MM Native admission / artifact repair（2026-09-13，临时§236–237）**：原MM journal
  通过独立snapshot接op7，确认终态才提交/退款，原拒绝原因稳定重放；最早pending优先，
  原Endpoint有限等待循环有界恢复同一operation。RPC超时不撤销已受理资源承诺，不另建
  worker/queue。跨调用者越过未送达旧请求的负例已复现并阻断。独立改原client roster为
  无指针值，移除既有Native MM的8/16个relocation，原装载门、实际producer和Ready
  goldens通过；Native栈19888/20288 bytes，64KiB预算内。共享表改变后实际两代kernel
  重跑原46-root/汇编门通过。匿名client、fault/resident、H4/heap和C4整代仍开放。

- **Anonymous metadata admission（2026-09-13，临时§238）**：原 op7 在 HS Prepare 前
  逐页占住原 resident identity/首次 attachment 和 VM path/leaf，失败精确回滚本次前缀。
  retained/resumed 使用原 leaf 的空余状态位，短 token 与 arena 容量不扩；bind/install
  abort 恢复原保留，PTE 仍无效。Unknown 和可能提交后的 target exit 保留元数据，确认
  原 Abort/absent 才归还并推进 resident generation。实际 resident headroom、HS runtime
  物化/G-stage、fault view/Pager/trap/install 与 H4 仍须接通，匿名 grants 不开放。

- **Resident headroom（2026-09-13，临时§239）**：HS/MM在各自原journal派生实际Resident
  加未物化Preserve的同时触碰上界，先于新事务/物理publication检查；不增加账或把预留
  记为Resident。exact replay不二次占用，Abort才排除，boot Preserve不双算。6项新反例
  与双层实际负例、service163/188和HS44项通过；真实两代HS/Native MM通过原装载/栈门，
  预算不扩。下一步原extent实际物化/G-stage及fault/H4，仍不开放匿名client授权。

- **Progress（2026-08-24）**：SYSTEM MM host-pure slice 已区分
  VirtualReserved、PreserveCommitted、Resident 与 ReloadableResident，并把
  preserve/resident ceiling 分账；Region 绑定 exact ledger generation，跨账本
  转换拒绝且失败无副作用。`VirtualLayoutRegistry` 已做 4KiB/canonical/guard/
  overlap 校验，使用 approved boot entropy 经 exact AddressSpace/layout generation
  域分离的 BLAKE3 keyed stream；确定性 fixture 明确记录 degraded quality。纯
  canonical/guard/overlap/placement/PRF 机制已原子提取到 `no_std layout-core`：crate
  不包含 AddressSpace、MappingRecord、MemoryObject、entropy approval、charge、PTE、seal
  或服务策略，`sos-services::mm_core` 不保留兼容重导出；production kernel 仅由私有
  BootGeneration genesis sealer 消费该机制，不向普通 trap/launch 暴露。placement API
  已补齐真实 power-of-two alignment，不再把 ELF 大对齐静默缩成 4KiB；exact import/remove与
  hole slot复用仍然只提供无权威机制，terminal closure必须由SYSTEM MM证明。host tests 与
  正式 RV64 target build 已进入验证门。SYSTEM MM 仍独占普通进程 registry 和 layout
  authority；BootGeneration sealer 只是 MM 未 Ready 时对 exact BootServiceSet roots 的
  有界一次性调用方。
  PAGER-2 第一切片进一步把 commitment 细化到匿名 MemoryObject 的 exact 4KiB
  object page，并实现线性 materialization prepare/commit/abort、same-page 合并、
  resident binding 与向低地址逐页增长的 per-Thread stack；VirtualLayoutRegistry
  和 kernel sealed layout 已从单低地址 guard 修正为 `GuardLow+GuardHigh`。kernel
  初始布局现显式区分 `FullyMapped` 与 `DownwardStack`：后者只为高地址端
  `InitialCommittedRange` 建 PTE，reserved-but-uncommitted 保持空页表；population、
  committed size 与双 guard 全部进入 seal digest，StartCommit 要求初始 SP 位于该
  committed range。MappingSet 以 MappingId 排序做 canonical digest，kernel 在 seal
  gate 对已安装 records 自行重算，拒绝存储顺序依赖或服务伪报；StartPermit/StartFact
  另持完整 InitialLayoutSeal digest，覆盖 pager/startup/env/layout generation/entropy，
  不再把 MappingSetDigest 错称为完整 seal。quota/resident 失败不推进 stack frontier，
  未发布 growth abort 原子退回原账。kernel C2 host slice 又建立了单一有界
  `ResidentPageAuthority`：handle 不再内嵌可伪造 claims，而以kernel-private integrity tag绑定exact
  object page/share/security scope/workspace/source、page generation 与 authorization
  epoch；install prepare 在 authority 内占用 epoch，commit/abort 线性闭合，并记录
  exact AS/mapping epoch/GVA/ChargeOwner attachment。回收必须零 attachment、无 prepared
  install 且持有 HiveBase exact scrub receipt；复用推进 page generation，耗尽永久
  retired，旧 page id/handle 不可 ABA 复活。初始 `MappingRecord` 已补齐 exact
  MemoryObject/page range/kind/share/security scope/workspace 与 ChargeOwner binding，
  以 `LayoutMappingSet v6` canonical digest固定，并显式绑定唯一closed MemorySecurityClass；`KernelMappingView` 只能从同一记录
  机械投影，sealed backing 永不恢复 W。Building 的 page-authority prepare 已复用
  fault 同一 claims/source/epoch gate；D90/unmap release 由 PTE walk 提供 exact AS
  generation/GVA，再由 authority 查回 mapping epoch/charge，退出路径不重报 claims。
  生产 MemoryObject registry、HiveBase
  commitment/scrub gateway 与 journal、charge/PTE/D90 组合事务、security-scope dedup
  policy 与服务 trap/IPC 仍未接入。
- **Depends on**：MM-1、LIFE-1。
- **Goal**：SYSTEM MM 成为对象/区间/commitment/VirtualLayoutRegistry 权威；区分 VirtualReserved、PreserveCommitted、Resident、ReloadableResident；每 AddressSpace 独立随机分配 code/deps/private data/heap/stack/guard，跨进程不要求 GVA 唯一；内核只保留派生 KernelMappingView。
- **Required gates**：T1–T4；PIE member placement、同 code object 不同进程不同 VA、允许跨进程数值 VA 重复、anonymous reserve/commit、per-Thread stack random offset/guard/growth、熵降级记录、quota/receipt 对账、D90 清零回收、无匿名 overcommit、跨 security-scope dedup 拒绝。

### MEM-HEAP-1 mimalloc-inspired first-class Native runtime heap

- **Status**：`ACTIVE`（C4 tasks 5.3 的 NATIVE-1 完整验证 consumer 已触发 D122 heap 依赖；H1 基线与 H2 串行 page-local core 已实施，H3–H6 未闭合）。
- **Architecture**：`docs/architecture/system-services/memory-service.md` §2.19.4
  “Native runtime heap 与 mimalloc page-local sharding”；mimalloc 只作为 block allocator
  算法参考，不成为 SYSTEM MM、kernel page authority 或 HiveBase physical authority。
- **Current evidence limit**：`crates/mem` 当前H2 profile使用32KiB class-exclusive page、
  23个class、allocation/local/atomic-remote三list、独立descriptor与bitmap、
  OwnerEpoch/generation/cookie、有界class队列、独立large range。core和remote
  publication/collection仍只有单owner串行证据；没有并发frontend或owner退出协议。
  `runtime-native::heap::NativeHeap` 已经接入原MM Endpoint的串行Reserve/Commit/Decommit/Release
  frontend；受限C4 Package root已将同一NativeHeap用作GlobalAlloc，assembler preparation也在Ready
  前执行exact dealloc/Decommit/Release。这些接线和C4出口证据尚未验收完整H3/H4 security
  profile、普通程序consumer、actual Installed/physical backing与回收或guest运行。`Heap::new`
  caller-arena constructor仍仅用于host/bootstrap，不能替代正式Package heap的MM-backed frontend。
- **H1 evidence（2026-09-12，临时§219）**：先做 checked arena range，再沿原 carved block
  边界定位，拒绝普通 interior/foreign、坏 header、未分配/回收地址；free-list 访问先核
  exact free block，coalesce/recycle 前核完整链且有循环上限。64KiB 游标改用 u32，
  unified span 覆盖整个小 arena，large 高端保持16-byte alignment。保留16-byte header
  并记录 requested/actual payload current/peak；27项安全/计量/固定seed trace、47项现有
  消费者回归和RV64 no_std检查通过。基线仍有可写header权威和遍历成本，不能冒充H2
  metadata isolation、有界热路径或完整stale ABA保护；实测数值及命令见§219。
- **H2 evidence（2026-09-12，临时§220）**：26项core/API/损坏/固定workload测试、
  18+32项现有消费者测试通过；RV64 no_std core最大单帧144 bytes，不代签完整调用链。
  原64KiB profile的同一32页命令序列large阈值从1KiB调为32KiB后，OOM45→0、内部浪费最大瞬时比例
  95.86%→27.08%；4页arena仍频繁耗尽。该轮每页control为9304 bytes、Heap control为832
  bytes，须计入H3/5.6真实commitment与资源门。ramfs仍8KiB，用原inode区间管理内容；
  legacy service保持18页可用容量，独立CONTROL和alignment padding不代表Native MM。
- **Depends on**：H1/H2 的纯 allocator core 可独立推进；H3 起依赖 MM-2/PAGER-2 的
  production MemoryObject、commitment、resident/scrub gateway；multi-hart ownership 依赖
  LIFE-1 与 scheduler；2MiB extent 回收依赖 HiveBase workspace ledger。
- **H3 prerequisite evidence（2026-09-12，临时§221）**：现有四态/anonymous/stack
  核心已迁入正式SYSTEM服务crate，失败不再消费无法恢复的prepare token；host 14项
  MM核心、三crate1124项回归及RV64 no_std library check通过。实际MM Endpoint只有
  device/bulk/DMA operations，不能将它们当匿名reserve/commit。后续继续既定MM-2/
  PAGER-2的exact registry与运行期backing/commitment事务，再接H3四类慢路径；不新增
  public HeapHandle，不复用boot-only gateway绕过runtime权限，也不提前签发Package Ready。
- **M1 boundary（D111/D122）**：必须交付 D122 要求的 Native runtime heap，不能以旧 caller-arena
  原型替代。按 H1/H2 → H3/H4 → H6 的真实单 Thread consumer 闭合布局、MM slow path、回收与
  hardening；H2 的三 list、out-of-band descriptor 与 OwnerEpoch 结构要求不因 M1 单 Thread 而删除。
  H5 的多 Thread/remote-free/迁移竞争和完整 T5 随对应执行形态后置；单 Thread Process D90
  bulk closure、OOM 非递归与跨 scope scrub 仍属于 M1。适用门按 D122 与 M1 验收逐项对照，
  不为先跑 hello 提前扩张 C3，也不把完整 T5 作为首次 Native 用户闭环的前置。
- **H1 — current-safety baseline**：在改算法前修正 foreign/interior pointer 的 range-first
  validation，统一 16-byte header 文档，加入 double-free/stale pointer/metadata corruption/
  fragmented-large/adversarial traces；记录 requested/allocated/current/peak、碎片率与
  alloc/free latency baseline。不得把 magic byte 描述成完整 stale-pointer 防护。
- **H2 — page-local core**：在同一个 `mem` crate 内替换为 class-exclusive
  `AllocationPage`、allocation/local-deferred/atomic-remote 三 list、out-of-band descriptor、
  bitmap/generation/cookie 与 available/full/empty-retained 有界队列；caller-owned arena 只
  保留为 host test 和 bootstrap backend，不再定义长期 OS backing 模型。AllocationPage大小、class table、
  retention 与 large threshold 都是 profile，不进入 ABI；当前32KiB的既有实现/验收见D122补充与B1记录。
- **H3 — MM slow path**：经已有 MM Endpoint capability，以 exact `MemoryObjectId +
  ObjectGeneration + MappingId + MappingEpoch` 接通 reserve、commit、decommit-empty、release；
  ID 只是由可信 caller context 重查的 locator，不新增 public `HeapHandle`/HandleType。
  slow-path IPC 使用 fixed-size inline/stack/pre-reserved control storage，证明 OOM/fault 时不会
  递归 malloc。commit 成功前不暴露可写 allocation；MM bootstrap arena 必须由
  BootGeneration 预先 Wired。
- **H4 HS evidence（2026-09-13，临时§249）**：原 workspace journal/extent 与 private
  aperture 接通 exact committed operation Release，覆盖已物化/未物化、shared extent、
  最后resident先撤G-stage但保留其它Prepared mask、全extent scrub后归还原lease、Released
  tombstone与额度返还。私有gateway v3，Native ABI8仍拒绝Release/Released。49项HS与
  72项组合owner测试、6项受控变异、实际HS/VS/MM ELF门通过；未接kernel关闭proof/sender、
  任意decommit range分解与终态ACK，不构成H4/5.3或十一根完成，匿名grants继续关闭。
- **H4 kernel D90 evidence（2026-09-13，临时§250）**：全代退出在原匿名journal恢复
  未决Prepare/Commit，再执行整范围VS/fault/resident关闭→HS Release→原resident退款→
  Virtual最后关闭。原resident closing状态和ReleasePending保留未知结果，无第二份账或
  release registry。正式sender接原mailbox，最终MemoryControl retire受终态门约束。
  尚不支持live decommit、MM五账/有界ACK；真实VS→HS/all-hart执行仍缺，H4不勾选。
- **H4 HS range evidence（2026-09-13，临时§251）**：原extent以页owner取代占用mask，
  private v4 Decommit使用新OperationId与任意exact range，可跨原Committed sources。
  Prepare只锁范围，Commit全范围预检后清零/返还；旧source Release跳过recommit洞，
  discard重放不碰新owner。原journal静态增加28KiB、容量/栈预算不扩；57/81项host测试、
  6项变异及实际HS/VS/MM资源门通过。Native ABI8不公开Decommit；live kernel/MM事务、
  五账/有界ACK与真实all-hart执行继续，H4/heap/5.3不勾选。
- **H4 kernel current-owner evidence（2026-09-13，临时§252）**：fault从唯一Virtual与原
  resident页槽反查当前source，再核验唯一Committed Preserve，历史range不再覆盖重承诺洞。
  closing/custody保留归属，重复/损坏槽及跨operation重占拒绝；无新增持久owner或容量。
  1032/973项kernel测试、5项行为变异和两模式kernel/HS原资源门通过。未开放live Decommit；
  原MM fault内层重试与pending恢复、resident结算、D90缺页证明和有界ACK继续，H4不勾选。
- **H4 live Decommit（2026-09-13，临时§253）**：ABI9 op7 接通原范围事务，整段预检后
  关闭 PTE/TLB/attachment，先保存 CommitPending 再发送 HS；未知保留源归属，明确完成才
  退款。原 source 计数证明 D90 的洞，退出先恢复 Decommit 后释放剩余 source/Virtual。
  MM 不再用历史范围判断页归属，按 mapped refund 一次结算，fault 内层推进原 journal，
  满额未知回执受固定期限约束。原 Native/profile/corpus 同步硬切，无新增账本/容量。
  证据见 review §253；whole-reservation Release、有界 ACK、heap 与真实跨层运行继续，
  匿名 grants 与 HS 整代 guard 保持关闭，H4/5.3/十一根不勾选。
- **H4 terminal ACK / empty Release（2026-09-13，临时§254）**：Native ABI10、HS v5 与
  C4 SystemMemory revision3 接入同一原 journal。ACK 不退款，未知结果保留；跨 ACK 的
  operation/object/mapping 高水位防止复活。空 Virtual 以实际页表池界限预检后 Closing，
  exact Released 才退布局和 guards；失败 Release 保留 fault 路由。D90 终态 ACK 是
  MemoryControl 退休前置，live source 不因上游 reply 退休而消失。后续依次接 allocator
  empty/drain、Native heap 与真实跨层证据；H4/5.3/十一根继续开放。
- **H3/H4 Native backing（2026-09-13，临时§255）**：原Heap增加本地commitment bitmap、
  单pending与exact epoch，empty范围隔离后才发Decommit；未知不重用，exact结果才恢复/丢弃。
  NativeHeap经固定控制区客户端接Reserve/按需Commit/Decommit/Release；request接续bootstrap
  high water，same-ID重放和owned handle收尾先于结果交付。真实MM host组合260轮及8项变异
  通过，RV64编译探针5872/65536、C4 MM20544/65536。实际Package consumer、wired预算、
  匿名grant/正式路由与真实跨层运行继续，H3/H4/5.3/十一根不勾选。
- **Package Native heap（2026-09-13，临时§256）**：真实入口以独立CatalogBinding长度
  选择1..3个原控制页，接续MM request1后Reserve/Commit，精确alloc并保留catalog到进程终止。
  C4只给Package匿名操作，Ready v5/grant5、机器range规则及kernel标量路径接通；修复其
  client revision和Clock/ProcessSelf路由。真实Package43792/65536、MM20544/65536，
  LOAD减少27页；原bootstrap阶段固定inline边界后C4/C3为61024/60800，预算不变。
  四项行为mutation与真实ELF producer检查通过；完整十一根、wired准入及跨层运行继续。
- **C4普通服务endpoint闭包（2026-09-13，临时§257）**：七条服务关系的23项操作接入
  原Start/Receive/Reply/Wait及bulk事务，WriteObjectChunk保持READ，标量descriptor仍NoBulk。
  修复原NoBulk prepare拒绝所有descriptor的阻断，连同§256 MM范围参数一并恢复；实际
  2/4/13-word IPC快照往返和失败回滚通过。已终态Reply不再要求已归还的Borrow。
  C4七处遗漏的MM client revision修正，全11根17条client/7个provider逐项对账通过；
  C3冻结construction不变。完整wired准入、NATIVE-STACK-1与真实十一根/跨层运行仍待闭合。
- **Assembler 临时heap（2026-09-13，临时§258）**：实际Entry以三页控制区接续MM
  high-water3，分配完整154660-byte恢复上限；业务成功后dealloc/Decommit/Release确切
  完成才Ready。Package循环提取为SYSTEM无状态helper，未知保留、拒绝不推进。
  Assembler grant/Ready6绑定op4..8；真实调用深度184528→32096/65536，LOAD23→35页，
  wired控制29040bytes须纳入5.6。RawStore旧栈超限与fault-key启动就绪另项处理，
  H3/H4、5.3、5.6、真实十一根及跨层运行仍不勾选。
- **Native heap启动门债务（§258审计）**：Entropy Ready不是CryptoReady/key Armed。
  Package仅依赖RawStore；原unarmed首次Reserve在fault view预检成为Aborted/NotAuthorized，
  Native保留pending并ReadyFailed。§259已接入原请求流的提交前等待；真实时序仍待5.7。
  HS已提交后的其它本地publication失败保留原journal，但MM非暂态错误目前fail-stop；
  随真实跨层故障矩阵单独处理，不和本批栈证明混算。
- **首次heap就绪等待（2026-09-13，临时§259）**：原fault匿名view合法性预检后，
  未Armed返回WouldBlock；MemoryControl Reserve在无副作用出口保留operation absent，
  不创建Aborted或消费kernel/HS高水位。MM已有Prepared和本地配额继续持有，同ID Pending
  重放到arm后再完整验证。129次等待、arm后原事务与退出拒绝、其它requester bulk
  并行路径已有host证据；64-poll上限及所有fault认证门保留，无新增Ready事实/ABI。
  真实Guest时序仍随5.7验证；提交后的其它publication失败单列继续。
- **Native MM拒绝判定债务（§255审计）**：Unavailable共用于NotActive与exact Aborted；
  client保守保留原request，不把该状态退款。若真实consumer需要继续推进，另项固定可判定
  terminal契约并测试phase变化；不得以所有Failed都可rollback掩盖不确定性。
- **H4 D90 扫描复杂度债务（§254审计）**：旧 empty-runtime-layout 退出预检仍按整个
  预留 GVA 范围扫描。另项改为受实际 VM pool 约束的遍历并覆盖 guards/attachment，
  保持 Frozen/D130 证明；不得与当前 ACK/Release 混为已修复。live Release 已使用有界遍历。
- **H4 — cross-layer reclaim**：实现 `EmptyRetained -> DecommitPrepared ->
  ReservedUncommitted`，按当前32KiB profile闭合每页8个4KiB PTE、all-hart TLB、fault/install、resident attachment、
  scrub receipt 与 commitment；64个AllocationPage全部安全释放后，HiveBase才归还/合并
  2MiB extent。失败保持原状态，不允许 partial decommit。
- **H5 — thread/lifecycle**：per-Thread frontend + atomic remote free；owner 由
  `ThreadId + OwnerEpoch` 标识，支持跨 hart 调度、Thread exit takeover/drain；Process D90
  freeze heap growth/fault 后整段回收，不扫描 block，也不创建全局 abandoned-page authority。
- **H6 — hardening/pressure**：free-list pointer encoding、per-heap/page cookie、randomized
  reuse、empty-page quarantine、large/sampled guard；跨 SecurityScope backing reuse 必须 scrub。
  purge 由 SYSTEM MM 的 pressure-aware typed monotonic policy 决定，不由 runtime 自治 timer
  释放系统承诺。secret 仍走 `SecretBufferHandle`，不得以 hardened heap 替代。
- **Required gates**：T1–T6；requested/allocated/committed/resident/extent 五账对齐；internal/
  external fragmentation；p50/p99/p999 与 bounded slow path；remote-free ratio；purge 后真实
  resident/extent 下降；quota shrink/D90；foreign/interior/double/stale/corrupt metadata；
  multi-hart race、migration/exit；last-free/remote-free/decommit race；重复 OperationId/reply
  丢失恢复；MM/HiveBase fault injection 无 partial commit/release；recursion-free slow path；
  cross-scope scrub；MM Ready 前 bootstrap heap 零 fault。
- **Forbidden substitutions**：不得用于 BootRootMaterializer fixed-capacity journal、kernel
  Process/Thread/Handle/PTE generational arena、MappingRecord index、WASM linear memory、
  shared/DMA buffer；不得把 size class/block metadata 传播到 kernel/HiveBase。

### PAGER-1 exact PagerBinding 与逐 fault IPC

- **Status**：`ACTIVE`
- **正式 fault 接线（2026-09-13，临时§248）**：ABI8 固定 192-byte receive 和原 MAC
  capability 的 48-byte reply；原 FaultWait/Thread FaultBlocked/共享 readiness 联合
  发布，C4 由原 MM committed range 与 MemoryControl journal 驱动 HS 物化和 retained
  Resident/VM 安装，成功恢复原 PC。终态先 D90 freeze 后消费 fault，PM 走整代 idle
  屏障。C3/C4 共用运输，C3 Reject；MM 安装与终态各自有固定期限。host/真实 ELF
  证据见§248；尚无真实 VS fault 往返执行证明，H3/H4、heap、5.3 与十一根仍开放。
- **独立资源债务 NATIVE-STACK-1（2026-09-13，临时§248）**：全量 Native `_start`
  栈门发现 raw-store C3/C4 为 118448/118480 bytes，assembler C4 为 184528 bytes，
  均超过原 65536。对上一轮 ABI7 ELF 的同算法检查得到相同值，属既有债务，不能混入
  fault 切片或提高预算。后续分别审查 RawStore ref mutation 的大值传递和 Assembler
  prepare_inputs 的 154752-byte 帧，沿原 owner 存储与 H3 heap 依赖闭合；须重建真实
  ELF、验证完整调用链和资源占用后才能关闭，十一根资源门保持阻塞。
- **NATIVE-STACK-1 RawStore闭合（2026-09-13，临时§260）**：四类generation plan仅保留
  624-byte规范transaction头和原anchor；写入时在既有Block页重建，保持两次Flush及
  sole admitted owner。promotion复用已归还页、receipt/ref校验顺序复用临时页；object
  merge先预检后原journal就地复制。实际C3/C4完整Native深度65344/65376，原65536预算
  与17层BLAKE3保守界不变，LOAD仍227页。加上§258的Assembler，本项已知栈超限关闭；
  C4仅余160bytes形式余量，后续改动必须重跑原门。真实十一根/完整wired五账仍需联合验收。
- **C4 RawStore实际入口闭合（2026-09-13，临时§261）**：修正C4工件声明四domain/
  256页而Native仍为空表的缺口。domain操作表改无指针mask，Ready保持原升序ID preimage；
  四slot payload进入原Secret scratch尾部，producer验证精确容量/尾部/Ready，并拒绝
  generic Audit模式冒充RawStore。启动/COW布局/Ready失败原地Drop分开栈生命周期，
  两Flush及sole owner边界不变。实际Native C3/C4为57808/65168≤65536，C4余368bytes；
  §260零slot工件不能替代本证明。LOAD227/500页、完整单root plan292/565页，C4新增
  256页staging+17页代码必须进入联合准入。fatal不Rust Drop，依原D90/D130 Secret回收；
  真实十一根fatal时序/整代Ready尚未验证，5.6/H3/H4继续开放。
- **C4 PM实际入口与根容量（2026-09-13，临时§262）**：Native编译期统一选择十child和
  Clock11，kernel按Clock类型分流后仍走原publication表与machine-facet权限。LaunchAuthority
  池补齐十一槽；旧七槽在整代prepublication预留第八根时失败，并非Package StartCommit。
  真实入口host、完整roster预留/超额拒绝/代际复用及五项变异通过。PM完整Native深度11392，
  单root plan72页；kernel 51 runtime根与bootstrap原栈门通过、整ELF常驻页数不增。
  未切默认整代或HS guard，十一根联合wired/Audit/信任输入和guest运行继续，5.6不勾选。
- **C4最终制品信任对账（2026-09-13，临时§263）**：保持roots→manifest构建方向，由
  packaging在最终manifest形成后重验十一份完整profile、两份原StartupData与十一份
  attestation；Package epoch和整表roster必须等于manifest唯一policy。shared纯digest不
  代替此准入，不增加第二个trust构造器。四项新增测试/七项生产变异与packaging338通过；
  全十一根真实ELF通过原Native门，实际producer联合fixture对账通过。LOAD1151页、
  完整plan1866页/68 mappings，当前1024页在blueprint准入已不足，还需MM import传输页。
  fixture额度/catalog/attestation不证明生产准入。下一项联合核对VM/resident、MM自身
  ELF反馈、HS inventory、boot slots/Audit与signed memory policy，5.6与整代保护门保持。


- **C4 resident与实际栈联合准入（2026-09-13，临时§264）**：原shared物理profile把C4
  arena/MM registry/kernel resident统一为2048页，独立VM索引4096；页表池仍240。
  真实MM registry增长40页后，十一根plan1906页，import109页，峰值2015/2048。
  实际D130深度423984，C4 Thread/idle实际512KiB、预算496KiB；VM初始化直接写目标，
  bootstrap恢复61024/65536，HS123040/131072，完整Native门保持。HS父账绑定保留
  transport调整值，四类reserve仍真实claim；四项生产变异、完整host及实际ELF门通过。
  kernel/HS自身wired成本已实测，不能并入8MiB user arena省略。fixture catalog/额度
  不是signed整代准入；下一项完整catalog/memory policy、HS physical inventory、boot
  slots/Audit与十一根guest继续，5.6及默认整代/HS guard保持。

- **C4容量反证与真实catalog（2026-09-13，临时§265）**：撤回§264尾部提出的全局resident
  ceiling约束；原Preserve在HS Prepare前已真实占住resident/VM容量，未知Decommit仅可
  保守占用，新增disjoint请求不能晚于承诺才发现metadata耗尽。补原路径交错回归。
  完整268-byte catalog经原raw存储回读，再与十一份实际SYS工件使用同一epoch/双公钥
  policy验证。仍为fixture trust，峰值2015/2048不变。实际kernel image为26689536bytes，
  46对象加slot prefix需28860352bytes，决定整代切换时A/B各32MiB、整盘96MiB，同步namespace。
  Audit静态328页/2048条不代替真实累计workload。下一项统一含catalog的manifest摘要、
  typed source、46对象assembly及HS/kernel消费，再做signed raw/physical/guest门；5.6不勾选。

- **完整C4 typed source生成（2026-09-13，临时§266）**：同一host formatter序列化原validated
  profile的完整root列表和runtime memory，不复制第二套嵌套规则输出器。七根checked source
  的私有符号/文案机械更新并与emitter逐byte一致；实际十一根源码140394bytes经独立编译
  执行，105509bytes完整typed投影及policy digest相同。非均匀额度回归、三项编译变异与
  packaging340通过。下一项catalog进入唯一manifest/v5、46对象assembly、signed raw及
  HS/kernel同源消费；原bootstrap已有machine摘要绑定，root policy不增加catalog owner，
  handoff不扩ABI。32MiB双槽/96MiB整盘及physical/Audit/guest联合门继续，5.6不勾选。

- **完整bundle与物理库存反证（2026-09-13，临时§267）**：同一assembler实际生成并回读
  11根/12边/46对象，bundle28856256bytes；独立profile再约束每根四对象摘要，防止重编码
  后互相自证。最后一根签名、context替换与dependency顺序反例以及packaging342通过。
  QEMU原HS实测256MiB只有22 free extents，完整输入在第8个kernel resident extent失败；
  正式harness改512MiB，实测150 free，仍只做原stage-only验收。原FrameLedger/HS父额度
  在保留全部启动lease、候选四类floor与六个heap chunk承诺下仍有余量；floor最终选值、
  唯一v5 manifest、签名raw及十一根guest继续。212MiB legacy reservations退出独立归C7，
  不在本批释放；5.6不勾选。

- **唯一v5与十一根签名盘（2026-09-13，临时§268）**：epoch6 manifest必选CatalogBinding，
  删除外部C4摘要算法；同源十一根projection、双provenance roster、HS journal与SoS切换。
  workspace4096/2048/2048、root各1024、四floor各512页；正式Native64KiB栈令初始为
  1400 virtual/1099 Preserve/1378 resident，SOSMMI6为81页，boot峰值1459，六heap保守1474。
  原物理账保留全部lease与floor后余110extent，六heap后余104。A/B各32MiB、整盘96MiB，
  原AtomicNewFile同时交付已验证31MiB普通存储区；实际kernel回读与512MiB QEMU入口pass。
  完整host/实际ELF栈门及三个有效变异通过，RawStore旧零staging工件由修正后的formal门拒绝。
  旧测试boot私钥不可用，epoch6外部test signer只编入公钥；原工件保持。十一Ready、实际
  catalog消费、RecoverOpen/重启、Audit累计及无用户准备仍由5.7/5.8独立验收，5.6不勾选。

- **C4 cold guest repair (2026-09-14, interim §269)**: actual Native text identities prove
  PM-first and PM/MM/Audit Ready, including the separate MM→PM wake. The original empty
  FaultReceive returned OperationDenied before Entropy could arm the key, causing MM `unimp`
  and PM PermitTerminal. Remove only the premature key check: empty is WouldBlock; matching
  pending faults still require the key in fault_context. Three regressions, a rejected compiled
  mutant, 1074 C4 / 982 default kernel tests, actual ELF gates and a newly signed image pass.
  The corrected guest observes six pre-Entropy WouldBlock responses and MM remains alive.
  Block then declares OperationDenied at DmaWindow stage 5; its exact rejection remains open.
  RawStore/CryptoReady/eleven Ready/assembler/reboot and 5.6–5.8 are not complete.
- **C4 protected DMA repair (2026-09-14, interim §270)**: original branch-level guest evidence
  proves the resident blanket Secret gate rejected the already approved Block bounce plan.
  Resident prepare/retry now receive the same sealed MmDmaPinPlan, preserving exact class,
  geometry, page identity, mutation and custody checks. No new authority or policy exception.
  The expanded protected resident regression, rejected old-gate mutant, 1074 C4 / 982 baseline
  kernel tests, actual ELF gates and signed-image semantics pass. The corrected guest completes
  PM/MM/Audit/Block/RNG Ready. PM next gets DeadlineExceeded on Entropy StartCommit; its precise
  timing/authorization gate is the next investigation. RawStore StartCommit succeeded but no
  RawStore/Entropy first VU instruction or RecoverOpen was observed; the normal suffix remains
  pristine Open/session 1. Eleven Ready, CryptoReady, preparation, reboot and 5.6–5.8 remain open.
- **C4 launch preflight cost (2026-09-14, interim §271)**: the actual deep authority branch
  proves expiry of the signed launch window, after request deadline admission. The complete VM
  detach operation now checks its supervisor branch once per read-only preflight and skips
  whole-ledger forward lookups for empty PTEs; the mandatory reverse ledger validation remains.
  Corruption and hidden-reservation mutants fail, 1075 C4 / 983 baseline tests pass, and actual
  ELF/signed-image gates pass. Observed VM walks fall from roughly 7.7–9.0s to 0.4–1.6s.
  The guest reaches seven Ready roots and proves first runtime RecoverOpen: persisted session 2,
  unclean count 1, anchor 20, last transaction RecoverOpen. Package next fails the unchanged
  launch deadline after RawStore Ready. CryptoReady, eleven Ready, assembler preparation and
  same-disk restart remain unverified. Trace remaining dependency work before deciding launch
  policy; broader admission/query/HS optimization stays separate. Tasks 5.6–5.8 remain open.
- **Independent HS startup cost (interim §269)**: the original 1378 semantic-page calls hash
  the full 28,860,352-byte bundle repeatedly (39,769,565,056 bytes total). Preserve the existing
  sealed source authority if removing this repetition in a separate cut; no cache or second
  owner, no skipped plan/image checks, and no performance change in the empty-queue repair.
- **Sealed-source semantic pages (2026-09-15, interim §272)**: production Initialize no longer
  re-hashes the Bound bundle. `BootResidentGatewaySource::from_bound_lease` takes the live lease
  digest and exact byte count with the sealed aperture; `new` is test-only. `semantic_page_bytes`
  still rejects digest-label mismatch and still authenticates RootImagePlan/RootImageBytes.
  Frozen remains source-less and only Scrub/AbortAcquire. Host rustc harness: 10/10
  `boot_resident_gateway` tests, including length mismatch, unbound digest, copy/zero, and
  object-digest mismatch. Ordinary `cargo test -p hivebase` remains blocked by host `sbi-rt`.
  Launch window, kernel, Native ELFs and signed raw are unchanged. Rebuilt HS
  `boot-formal-c3` is 813120 bytes, SHA256
  `f12d9052cd7dcc2be4ec21d0ac7e746cc07225b279d39a62f4cabe7bf6c678cb`; `_start` 123136/131072
  and the existing 9 HS stack/assembly tests pass. The C4 guest is not rerun in this cut;
  5.6–5.8 stay open.
- **C4 launch-window root cause (2026-09-15, interim §273)**：frozen §271 live-scan only.
  Seal is `seal_root_launch_drafts` just before first StartCommit (inferred 212.448 s).
  Seal→RawStore StartCommit is 25.05 s of the 30 s window; RawStore RecoverOpen then 44.38 s
  guest; Package snapshot 281.881 s rejects against ceiling 242.448 s. Entropy Ready is not
  the sink. Remaining VM/abortability debt and §272 HS hashing cannot close this gap. Timeout
  enlargement is a signed epoch decision; 5.6–5.8 stay open.

- **匿名 view 准入与发布（2026-09-13，临时§247）**：Prepare 占原 view 数组的 Prepared
  槽、区间与 epoch；正式 op7 在原 HS Committed journal 上完成 Ready MM 授权与 Reserved
  联合发布，才返回 live 成功。Frozen 晚到 Commit 保留待 H4，不发布；Abort 不回退 epoch。
  Preserve 须 exact published view，MM layout generation 与 fault view epoch 保持独立。
  typed fault/FaultBlocked/PTE 安装与 H4/heap/十一根整代仍开放，匿名 grants 和 guard 不变。
- **共享 readiness 位归属（2026-09-13，临时§246）**：已有 ordinary enqueue/direct
  receive/bounded receive 只更新原 WaitSource 的 FIFO 位。prefix narrowing 只保留 FIFO
  投影，完整聚合推迟到同一 gate 的 wait preflight；原 source snapshot/sequence/future
  wake 证明继续约束提交，D90 仍销毁整个 source。没有新增常驻状态或 WaitEvent 类型。
  WaitResult 返回完整位图且支持 sequence-only 唤醒，MM 双 interest/Native 解码须与
  typed fault receive 一起接通。fault 位尚未实际发布，ABI7 与匿名 grants 保持，H3继续。
- **Ready 授权组合（2026-09-13，临时§245）**：原 ledger 的 Active MM Ready 与当前
  lifecycle、原 control capability、canonical MM provider capability 和 Published Endpoint
  route 联合认证。提交前重新比较两份完整 StartFact、能力、route（独立发布 epoch/policy
  seal）与 fault plan。MM 必须 Ready，target 可 pre-Ready；MM 自身不允许自 pager。
  PagerEpoch 从本代 1 开始，fault reserve 使用原全局 Thread 槽，不增加 ordinary FIFO。
  真实三根启动 fixture 与 MM D90 覆盖该组合；历史 Ready 不产生新的运行授权。当前
  没有正式 fault caller，typed receive/wire、FaultBlocked/readiness、动态 mapping/VM
  联合提交仍待接通，H3/H4、Native heap、5.3 和十一根整代继续开放。

- **保留待接收事实（2026-09-13，临时§244）**：原 FaultWait 保存捕获 PC 与 delivered，
  capture 只返回 FaultId；pager 从原槽轮转 pull，move-only receive commit 后才能回复。
  失败预检不出队、不另建 Invocation、不再扣 pending；MAC v2 与 reply 同时绑定捕获
  PagerEpoch。D130 release v2 固定完整捕获/接收事实，reservation 阻止相关 mutation。
  当前仍是内核机制，正式 Ready/Endpoint、wire、FaultBlocked/readiness 与 VM/install 联合
  提交继续接线，不能把 host pull 当作生产 IPC 或真实缺页闭合。
- **Progress（2026-08-24）**：内核 host-testable `FaultDispatchAuthority` 已实现
  seal-bound exact PagerBinding、内核分配 mapping epoch、有界 per-Thread/AS
  FaultWait、可信 FaultContext 与 keyed one-shot FaultReply capability。随机地址、
  supervisor fault、超 MaxPermissions 在 IPC 前机械拒绝；Install 必须匹配 exact
  mapping/object page/share/security scope/workspace/ChargeOwner，并通过 page/PTE
  prepare 后一次 commit 再 wake。pager death、freeze、revoke/reinstall、duplicate/
  stale reply 与 generation 回收竞态均 fail-closed；AddressSpace 只有 freeze、
  pending 清零且所有 FaultWait 解绑后才可释放并安装下一代。production scause
  trap、真实 Endpoint Invoke、ResidentPage authority/charge reserve 与 scheduler
  FaultBlocked/Ready 接线仍待 C3。
- **Architecture refinement（2026-08-30）**：production owner不再要求在aggregate构造时已经有
  FaultReply key。唯一authority将view/epoch registry与reply-MAC armed相位正交保存：BootWired initial
  view先以linear staged/unpublished lease登记，ServicePager和fault IPC必须等待approved boot entropy
  一次性arm。initial attachment、fault reply、动态view和D130统一只使用`KernelMappingView.epoch`；
  `MappingRecord.generation`不得继续出现在`ResidentAttachment.mapping_epoch`。完整事务与失败顺序见
  D130-G/H及`memory-service.md` §2.19.1。
- **Depends on**：MM-2、IPC-1、WAIT-1。
- **Goal**：每 AddressSpace 在 StartCommit 前绑定 exact SYSTEM MM endpoint；fault 生成可信 FaultContext/one-shot reply，线程进入 FaultBlocked，MM 返回 typed Install/Reject/Fail/Cancel。
- **Required gates**：T3–T5；随机地址不淹 pager、supervisor fault 不派发、stale reply、duplicate reply、mapping/revoke/freeze race、pager death保留 FaultWait、低内存 reserve。
- **Deletes**：fault 即进程死亡作为唯一路径、应用选择 pager、裸 pid/va/page reply。

### PAGER-2 backing、CoW、recovery 与可选 FaultPermit

- **Status**：`ACTIVE`
- **Progress（2026-08-24，anonymous-zero/stack host slice）**：MM 纯模型已实现
  普通 committed anonymous zero 与 stack 下一增长页的 exact operation；M1 stack
  固定向低地址、以 4KiB 为增长量子，越 guard/跳页/额度不足均保持账本和 frontier
  不变。kernel `InstallPage` 已区分 `FreshAnonymousZero` 与 `ExistingResident`；
  resident capability 的认证来源区分 FreshExclusiveUninitialized、
  OwnedInitialized 与 VerifiedImmutable，fresh anonymous/stack 只有在唯一 install
  gate 机械清零整页后才允许发布 PTE/唤醒。跨 crate host test 已贯通
  MM growth plan → trusted FaultContext → fresh page install → MM frontier commit。
  page identity 层已有 host `ResidentPageAuthority`：opaque integrity-tag handle、独立 page
  generation/authorization epoch、single prepared reservation、exact lifecycle
  attachment、scrub receipt 与无 ABA 代际复用均有对抗测试；Building 初始页与
  fault 页已共享同一 page-authority prepare 规则，不再伪造启动 Thread 或另开宽松
  claims 路径。它尚未与测试
  zero/PTE/charge gate 合成 production transaction。真实 HiveBase receipt gateway、
  MM recovery journal、Endpoint/trap/scheduler 接线以及 sealed/FileRevision/CoW/
  shared/recovery 尚未完成，不能误报 NORMAL pager 已可用。
- **Depends on**：anonymous-zero/stack slice 只依赖 MM-2、PAGER-1；sealed package
  与 FileRevision 后续切片分别依赖 PKG-1、STORE-1。
- **Goal**：依次接 anonymous zero/stack、sealed package page、read-only FileRevision、PrivateCow、显式共享与撤销；完成 MM checkpoint/journal/reconciliation。
- **Gate before optimization**：逐 fault 正确性、恢复和 fault injection 全通过并有 profile 证明后，才允许 `FaultPermit`。
- **Required gates**：T3–T6；cache corruption、fill window 越界、CoW double materialize、pager restart、oplog gap、PTE 无 owner、commitment 破坏必须 unhealthy。

### DEV-1 DeviceHandle、MMIO/DMA 与 block data plane

- **Status**：`ACTIVE`
- **Depends on**：C1 mechanism closure。DEV-1 内部顺序固定为：先建立不依赖 MM-1 的
  single-pass inventory substrate；MM-1、hart/scheduler 与 PhysicalDevice authority 再
  消费同一 resource identity；DeviceHandle activation、MMIO/DMA attachment 和数据面
  adapter 最后依赖 AUTH-1、IPC-1、MM-1。不得把“DEV-1 整体依赖 MM-1”写成 inventory
  又反过来等待 MM-1 的环。
- **Architecture**：`docs/platforms/qemu/index.md`、
  `docs/architecture/system-services/device-and-resource.md` / D72/D87/D121。
- **Goal**：HiveBase 在 machine boot attempt 起点一次解析 DTB，形成 RAM/hart/device
  共用的 immutable hardware fact set，并在读取/验证 raw boot bundle 后把同一 inventory
  绑定到 exact BootGeneration；全部 supported enabled resource 得到唯一分类与实际
  消费路径。设备 owner 在 HiveBase，授权 driver 取得 exact DeviceHandle；控制走 IPC，
  数据走 BufferHandle/ring；无 IOMMU 使用 driver-owned bounce buffer。M1 minimal slice
  还要让全部 DTB RAM ranges 进入 HPA/extent 账本、全部 enabled hart 在同一 normal
  workspace online/schedulable，并给每个 virtio-blk、UART adapter 和 virtio-rng source
  adapter 建立窄数据面。block driver 从设备 config 读取完整 capacity/logical block size，
  不把 workspace 扩容混入本任务。
- **Boot ordering correction（D121）**：DTB 在 machine boot attempt 中只解析一次，
  inventory 先 `Discovered`，供 exact boot-only block reader 读取 raw boot bundle；取得并
  验证 `BootGenerationId` 后只做 identity/operation-floor bind 和 authority reconciliation，
  随后 `Frozen`。普通 driver/lease 必须等待 Frozen。C2 证明 parser/inventory/consumer
  mechanism 与资源集合对账；C3 才把它绑定到来自 raw slot 的正式 generation 并贯通
  block/RNG root data plane；C6 对完整 normal workspace 执行 D121 资源矩阵。
- **Progress（2026-08-24，contract freeze）**：权威手册已固定 HiveBase physical
  owner、post-StartCommit exact driver activation、`Device=19`、driver-local
  DeviceHandle、SYSTEM MM layout reservation + Device/AddressSpace/HiveBase 的MMIO四权威联合事务、
  MM-backed `Wired+Pinned` receipt、无 IOMMU
  SYSTEM bounce、queue/source epoch、Quarantined fail-closed 与 D90 typed Device reclaim
  receipt。DeviceHandle 禁止经普通 Invocation attachment 跨进程转交；block/LBA、UART
  与 entropy source policy 留在对应 SYSTEM service，不进入微内核。下一切片先实现
  host-testable Device object/revoke/attachment authority 与 lifecycle receipt gate；真实
  HiveBase G-stage/VS PTE/MM pin 联合接线完成前不宣称 NORMAL 设备路径已替换。
- **Progress（2026-08-24，host authority slice）**：shared ABI 已补齐既定
  `EnvView=18` 并固定 `Device=19`。kernel `DeviceAuthority` 已实现 exact
  driver/lifecycle/workspace/AS/lease binding、driver-local handle、MMIO/DMA generational
  attachment、trusted composite receipt、no-IOMMU 仅 driver-private bounce、revoke/stop、
  receipt 未消费或 handle 未关闭均禁止 slot 复用；`install_device_live` 与 D90 typed
  Device receipt gate 已闭环。普通 Invocation attachment 无法转交 DeviceHandle。
  `scriptos-system-services` 已从冻结的 legacy `sos-services` 接管唯一 block
  LBA/Buffer custody/有界credit与maximum-transfer/queue epoch状态机；不保留兼容 re-export。当时加入但
  没有production consumer、要求VU携带physical lease epoch的通用UART/entropy source gate，已在真实
  `SOSENTSR/v1`落地时删除，不能作为第二套source authority。block request 直接区分Read/Write/Flush，adapter-local
  BufferTransferId只作live attachment关联而不授权；物理DeviceLease epoch继续是kernel/HiveBase私有事实，
  不进入VU queue/ticket或completion参数；同一DeviceLease内的transport reset
  只推进 queue epoch，将 read 终结为 Cancelled、write/flush 终结为 CompletionUnknown，且
  driver payload 不能伪造这两个 reset-only 结果；queue reset 不再伪装成 lease replacement。
  D124现代Version=2 MMIO机制最初从HiveBase adapter抽入`virtio-block-core`，真实rng root加入后又把两个
  driver共用的reset/feature/split-queue/interrupt部分收束到唯一`no_std` `virtio-mmio-core`；block config/
  geometry/request/completion仍只在`virtio-block-core`。HiveBase与VU driver复用纯机制，但Device/MMIO/DMA/interrupt/
  protected-LBA authority仍只存在于各自外层，冻结的Version=1 `virtio-blk`不兼容重导出。
  D121 Frozen receipt中的inclusive resource-operation floor现由`BootGenerationLedger`一次性签发为
  唯一`DeviceGatewayOperationAuthority`；raw-floor production构造不存在，boot与post-start
  activation共用该counter，permit arena只管理permit generation。MMIO map/unmap已删除裸
  operation参数：map在首次gateway副作用前把mapping operation写入Prepared attachment，
  unmap在effect-free AS detach preflight后、VS-first detach commit前把unmap operation写入Live
  attachment；不确定结果保留exact
  journal并且generic abort/revoke begin不可擦除；已跨层Prepared journal会使revoke begin
  零副作用失败并要求先reconcile。DMA backing pin/unpin也已改由同一authority取号：pin在首次
  HS调用前写入Prepared pin，unpin在零device-use preflight后写入Revoking；不确定结果保留exact
  resident reservation/journal，只有exact terminal abort/release才能推进generation。Device-domain
  DMA bind/unbind也已使用同一authority，分别把mapping/unmap号固化到Prepared/Live attachment；
  Device revoke也已按每个Device/physical lease独立取号，operation在首次HS effect前固化到
  `Revoking`；driver级D90 receipt不再携带第二套sequence，多Device不能共用operation。
  以上均为 host mechanism；
  后续 activation slice 已加入 HiveBase bounded lease authority、authenticated VS→HS
  gateway transport、kernel one-shot activation permit、live `SealedCaller`/AddressSpace
  联结、失败回滚和幂等 consumed result；rollback 无法确认会使 gateway generation
  fail-closed。production owner对D121 Frozen inventory/唯一operation authority的持有、正式
  G-stage backend/SBI gateway、MM pin production transport、interrupt 与 SYSTEM Endpoint/Buffer production
  adapter仍是 DEV-1 剩余项；device-only VS PTE 与 host aperture composite 见下方后续切片。
- **Progress（2026-08-24，D121 inventory/consumer slice）**：HiveBase 已形成唯一的
  bounded single-pass FDT parser；它在局部 builder 中完成 header/structure/string、
  memreserve、multi-node/multi-range、nested bus translation、hart、interrupt/phandle、
  duplicate/overlap/overflow/MMIO page-isolation 与 capacity admission，全部验证成功后才
  一次发布 `Discovered`。RAM consumer 不再维护独立 `RamMap`，而是把全部 enabled RAM
  range 投影到唯一 2MiB 稀疏 HPA ledger，显式叠加 firmware/DTB 与冻结 POC reservation，
  静默截断和误释放 reserved extent 均失败闭合；当前 bounded C2 profile 的 512 extent
  ceiling 覆盖 1GiB，超限结构化拒绝。现有 region allocator 已成为该 ledger 上的冻结
  适配器，仍只使用旧固定窗口。hart consumer 从 inventory 精确派生 enabled mask，init
  hart 不假定为 0，HSM/IPI/RPC/stop quorum 只对 exact set 执行；resource-only QEMU
  harness 已通过 `-smp 1/2/4`、`-m 512M/1024M`，host fixture 覆盖多 RAM range 与高位
  extent 分配/回收，完整旧 `run.sh` 仍全绿。这里证明的是 C2 resource mechanism：normal
  workspace schedulable、device config classification/data plane、Bound/Frozen generation
  与 boot-profile minimum 仍未完成，不能把 DEV-1 标成 `VERIFIED`。这些是 C3/C6 的
  production/normal-workspace 门，不回溯否定只要求 resource mechanism 的 C2 phase
  exit；C2 的 remote TLB shootdown 与 exact hart/RAM 对账已经闭合。
- **Cross-layer correction（2026-08-24）**：HiveBase 不签内核 Process/AddressSpace。
  DEV-1 把 physical grant 与 local driver binding 分开：HS 从当前 guest 推导 generational
  `WorkspaceResourceIdentity`，只签 PhysicalDevice/lease/resource/window/isolation；kernel
  从 live `SealedCaller` 与当前 AddressSpace 取得本地身份，再与 resource-service 的一次性
  activation permit 联合。私有 VS→HS gateway 不是 Native ABI，VU 不能提交缓存 grant bytes
  直接 mint Device。跨层 MMIO 提交顺序固定为 HS G-stage 先提交但仍对 VU 不可达、VS
  device PTE 后发布；crash reconciliation 按 operation id 清除孤儿 aperture，不引入旧 runtime
  bridge。
- **Progress（2026-08-24，MMIO authority/composite slice；已由2026-08-27 layout projection切片收口）**：VS `VmCore` 的 leaf owner
  已正式拆为 Resident 与 Device 两域；device prepare 只预留路径/稀疏 owner slot，不发布
  PTE，commit 后固定 R、按 grant W、恒 NX，普通 pager/unmap/protect 无法操作。AddressSpace
  另有 32 项 bounded device ledger；其旧局部PTE状态已由后续SYSTEM MM projection状态机取代，单
  operation 当前最多 16 个 4KiB 页。HiveBase 已有 per-workspace GPA first-fit aperture authority、
  private HPA source resolution、per-lease operation floor 与 backend prepare/commit/unmap
  契约；shared grant只返回aperture/GPA span，不含HPA。当前kernel/HS composite固定
  HS-first map、VS-first unmap 顺序，host 测试覆盖 HS committed 重建、VS clear 后 HS 失败
  重试、错aperture/operation与恶意GPA别名页表池时gateway quarantine。本切片没有给
  旧 2MiB 全局 MMIO runtime 增加 adapter：正式 4KiB G-stage backend/SBI function 要在新
  BootGeneration resource closure 接入，之前仍不宣称 production MMIO 已替换。
- **Architecture correction（2026-08-24，DMA pin）**：MM pin 不归 Device authority
  自行追认。SYSTEM MM 的一次性 policy plan、kernel ResidentPage authority 保存的 exact
  page generations、HiveBase physical backing pin 与 kernel Device attachment 是四份不同
  真值。`PinnedDmaBufferReceipt` 只是 kernel-internal observation；Device prepare/commit
  必须 live-resolve `DmaPinId`，旧副本不能在 unpin/ABA 后重放。M1 每个 pin 只容纳一个
  device attachment；detach 后才能按 HS backing unpin → resident pin release → MM quota
  release 的逆序结束。实现顺序固定为 host/cross bounded pin ledger、resident recycle gate
  与 live-resolve composite先闭合，再接正式 HiveBase IOMMU-or-bounce gateway；production
  gateway 完成前不得把普通 Device attachment receipt 当作 DMA commit 证据。
- **Progress（2026-08-24，DMA backing-pin/composite slice）**：kernel 已拥有 bounded
  `DmaPinAuthority`，以 SYSTEM MM plan 联合 `ResidentPageAuthority` 的 exact page
  generation、`WorkspaceResourceIdentity` 与 backing operation；prepared/live pin 均阻止
  recycle，Device 每次 live-resolve 且 M1 只允许一个 device-use。HiveBase 已有 bounded
  physical backing-pin authority、per-resource-workspace operation floor、同一 G-stage GPA
  overlap gate 与 private backend HPA-alias contract；shared grant 不含 GPA/HPA。pin composite
  在全部本地preflight后从唯一代际authority取号并先写Prepared journal再提交HS；transport/
  commit/abort不确定和malformed grant quarantine都保留原operation与resident reservation，
  exact retry恢复同一witness，只有gateway证明terminal abort才允许释放。unpin不再接受caller operation，
  而是在零device-use后取号固化进Revoking，并
  固定 HS physical unpin → resident detach → HS terminal release → kernel generation reuse，
  release 失败保留可重试 tombstone。shared 19 项与 kernel 264 项 host test 全绿，kernel/
  HiveBase RISC-V cross build 通过。正式 Frozen-inventory gateway、IOMMU-or-bounce backend、
  SYSTEM MM/Buffer Endpoint 和 production runtime 接线仍未完成，
  DEV-1/C2 不得据此标 `VERIFIED`。
- **Progress（2026-08-26，Device-domain DMA binding slice）**：shared gateway已经删除
  caller构造的`DmaDeviceBindingReceipt`，改为opaque `DmaDeviceAddress`、绑定exact lease epoch/
  workspace/backing subrange/direction/mapping operation的`DmaDeviceBindingGrant`，以及绑定严格更大
  unmap operation的`DmaDeviceUnmapReceipt`。HiveBase新增bounded
  `Prepared -> Live -> Unmapped -> Released` ledger和`Prepared -> Aborted`失败支路；binding存续或
  尚未release时physical backing不能unpin，no-IOMMU同时在kernel与HS拒绝非driver-private bounce。
  kernel map在首次HS调用前共同保留Prepared Device attachment、pin-use和mapping operation；
  transport/commit/abort不确定或malformed grant保留同一journal，exact terminal abort才同时释放。
  unmap要求绑定Device/lease/binding/pin的typed quiesce receipt，把quiesce sequence与unmap operation
  固化到Live attachment；HS unmap/release成功后才对Device attachment和pin-use做同门不可失败删除，
  release失败使用同一operation和HS tombstone重试。host fixture覆盖commit effect后回复丢失恢复、
  release首次失败、pin提前unpin拒绝和exact retry；HS测试同时覆盖no-IOMMU transferred拒绝与
  operation/request漂移。剩余项是正式IOMMU/连续bounce backend、private SBI transport、SYSTEM
  MM/Buffer/driver adapter、BootGeneration production owner和production Device stop/reset wire；
  因此DEV-1仍是
  `ACTIVE`而不是`VERIFIED`。
- **Progress（2026-08-26，Device revoke closure slice）**：kernel删除Device-local
  `next_revoke_sequence`与driver级共享sequence；每个Device从本代唯一operation authority取不同号，
  Prepared MMIO/DMA owner存在时零副作用拒绝且不代替原composite清理，Revoking只封闭新建并允许
  已有Live attachment以更高operation逆序unmap。HiveBase physical lease同时核算MMIO aperture与
  DMA binding use，任何Prepared/Live/Unmapped use都阻止hardware-stopped；terminal release保留
  exact `Released` tombstone、返回独立`PhysicalDeviceReleasedGrant`并允许同tuple重试，后续更高lease
  generation才复用slot。kernel只在本地attachment为零、HS reset/stopped字段完全匹配且released grant
  验证成功后发布Revoked，随后
  才能聚合opaque D90 receipt。host测试覆盖begin/stop回复不确定时同operation恢复、两个Device不同号、
  Prepared owner不被revoke擦除、MMIO unmapped但未release仍阻止stop、release同tuple幂等与下一lease
  generation推进。正式platform reset、interrupt/queue use和private SBI编码仍是production gate。
- **Progress（2026-08-27，machine-bound 4KiB G-stage Device aperture）**：D125 manifest新增exact
  `KernelDeviceApertureProfile`并把machine-policy digest直接推进v2，不保留旧计算。QEMU C3固定
  `0x2000_0000..0x2020_0000`可见GPA，所在1GiB root branch与kernel placement、boot-private branch
  完全隔离；旧host测试使用的`0x4000_0000`与kernel第一窗口重叠，已删除。raw kernel materializer在
  同一G-stage extent中额外预留Device L1/L0，formal entry前将move-only table target交给唯一
  boot-private owner，最终receipt绑定profile、实际table HPA及安装完两类private拓扑后的完整table
  digest，receipt domain直接推进v2。新增不可达真实backend实现4KiB、R/按grant W/恒NX leaf，以及map/unmap的
  `shootdown prepare -> PTE effect -> infallible commit`；整张专用L0必须由bounded ledger完全解释，
  未登记leaf或拓扑漂移不自动修复。backend build失败会返还target与shootdown owner。当时仍缺实际
  generation-scoped多hart HFENCE.GVMA reservation/ack authority、private SBI和Device CapInvoke；
  后续transport进展见下一条，DEV-1继续`ACTIVE`。
- **Progress（2026-08-27，pre-reserved HFENCE.GVMA transport）**：HiveBase复用唯一
  `RFENCE_BUSY`与per-hart slot，增加private `Reserved -> Requested -> Acked` G-stage路径，没有新增
  IPI/RPC owner。prepare在PTE effect前预留exact slot并返回move-only token；abort只清同sequence的
  Reserved事实；commit发布请求并以`GPA >> 2 + exact VMID`执行逐页`HFENCE.GVMA`，等齐ACK后才释放
  gate。PTE effect后的异常/超时fail-stop，不返回可恢复错误。Device backend同步删除`Prepared: Copy`
  假设，map/unmap以move消费token。当前token只负责transport，不是hart mask authority；还需把
  workspace/root generation/VMID与schedulable-active-resident集合收进唯一G-stage composite owner，
  完成activation/deactivation和`resident = active`后才能把真实backend接入Device gateway。
- **Progress（2026-08-27，generation-scoped G-stage residency owner）**：formal boot不再把裸
  `DeviceGStageTableTarget`单独留在handoff owner，而是从opaque kernel bootstrap receipt和machine
  inventory构造32-slot `BootWorkspaceGStageOwner`，共同持有table/backend与唯一
  `GenerationGStageShootdownAuthority`。authority绑定workspace、root generation、16KiB root、14-bit
  VMID、immutable schedulable route及active/resident集合；当前实现route只有manifest decision hart，
  不要求A/B workspace或第二workspace。formal entry先preflight initial activation，execution record进入
  Entered后对exact VMID做本地全GPA closure并登记active=resident，assembly最后才写hgatp；旧all-VMID
  entry fence删除。root发布前Device mutation关闭；发布后map/unmap target只从resident快照产生，pending
  期间状态冻结，exact commit后`resident=active`。D121要求M1在同一owner增加全部enabled hart的scheduler
  activate/deactivate接线；single-decision-hart只是migration debt，不是未来profile。当前private Device
  CapInvoke/SBI仍关闭。formal host/cross/ELF/debt门已通过；
  legacy QEMU VERIFY在guest执行前因当前`sos-kernel`LOAD尾`0x8523f020`与固定
  `service-mm@0x85200000`重叠而被QEMU拒绝，故本条没有伪称运行证据。C7前必须恢复冻结harness或先由
  test BootGeneration无缺口替代它，不能继续把当前旧harness记作可运行T3基线。
- **Progress（2026-08-27，formal private Device MMIO transport）**：shared private extension以append-only
  `7..=11` 增加`PrepareMmio/CommitMmio/AbortMmio/UnmapMmio/ReleaseMmio`，不改写旧`0..=6`。
  六字request只携带lease/aperture、window range与operation，workspace/root/VMID/hart mask/HPA都不在
  payload中；所有reserved word、缩窄和bool均严格校验。formal trap现在只在record-embedded
  workspace/root/decision-hart、exact hgatp和`scause=10`全部一致时，把Device extension交给同一
  `BootPrivateHandoffOwner`；owner同时持有bounded aperture authority与已发布
  `BootWorkspaceGStageOwner`，因而没有第二个G-stage/residency权威。冻结的legacy `GuestContext`路径对
  MMIO function恒返WrongState。SoS侧typed register adapter完成exact prepare/commit/unmap/release重建，
  malformed或unknown committed response会保留aperture并隔离整个transport generation。host kernel 377 tests、
  HiveBase RISC-V cross check通过；本切片没有绕过上一条披露的legacy QEMU LOAD重叠，也没有
  宣称QEMU运行证据。Native `Device=19` CapInvoke、SYSTEM driver/Buffer adapter、DMA control object、
  interrupt/queue/reset transport仍是DEV-1的剩余gate。
- **Progress（2026-08-27，Native Device v1不可达generation-owner slice）**：Native ABI固定
  `MapMmio=1/UnmapMmio=2`与exact immutable Buffer descriptor，不引入raw syscall、SBI
  personality、旧operation alias或物理地址字段。kernel将lease/MMIO恢复与隔离状态合并为唯一
  `DeviceGatewaySession`，并新增move持有该session与ledger唯一operation namespace的
  `DeviceGenerationOwner`。Map在副作用前验证Device/Buffer handle、MapMmio/Buffer.Read grant、
  revocation、finite BootMonotonic deadline、descriptor、live StartFact lifecycle epoch与AddressSpace；
  Unmap是exact ownership-scoped teardown，不因Map right到期/撤销而被困住。每Device generation的
  mapping key严格递增，Prepared复用原operation，Live与Released exact重试不重复gateway effect，bounded
  tombstone复用后旧key仍Stale。SoS host 378 tests通过；production trap刻意保持UnsupportedOperation，
  只有BootGeneration owner、SYSTEM driver和真实初始Device/Buffer handles能整提交发布时才允许打开。
  因此本条只闭合wire/owner/mechanism，不改变DEV-1 `ACTIVE`状态，也不声称QEMU T3。
- **Progress（2026-08-27，Device GVA归还MM布局权威）**：Device v1直接不兼容切换为exact 56-byte
  descriptor并删除48-byte decoder；新增非零`VirtualLayoutReservationId(slot:32,generation:32)`，该值
  不是capability，只能全等消费受信SYSTEM MM adapter预先建立的AddressSpace generation、GVA、length、
  permissions projection。kernel不另做placement，以原32项有界device ledger统一承载
  `DeviceReserved -> Prepared -> DeviceLive -> DeviceClosing -> Released`；本地/HS terminal map abort只退回
  `DeviceReserved`，未消费取消只能由MM发起。Unmap在Device detach和HS stable release后进入`Released`，
  SYSTEM MM exact acknowledgement才推进slot generation或退役；ack前包括Released在内的全部状态均阻止
  D90；Vacant/Retired只保留一份last-release identity tombstone，使旧generation无法ABA、丢失ack可按原
  AddressSpace幂等重试且伪造AddressSpace失败。shared descriptor、Device request/attachment、generation
  owner、Map/Unmap composite与host tests已重生成；production Device trap仍保持`UnsupportedOperation`，
  等待C3真实SYSTEM MM adapter、BootGeneration owner和初始handle整提交接线。
- **Decision（2026-08-27，control Buffer bootstrap closure）**：Device MapMmio、IPC descriptor、
  WaitMany与Restrict/Duplicate共同依赖BufferHandle；若要求先经MM Endpoint创建Buffer，则第一次
  Endpoint descriptor本身形成循环。该阶段的v3因此在当时的ProcessSelf revision 1上定义唯一
  `SnapshotControlBuffer=1`：以两个inline word携带当前进程local VA与`1..=480`长度，内核从exact
  Live StartFact/AddressSpace验证完整U=1 readable resident且非Device/guard的range后一次复制，返回
  kernel-owned immutable BufferHandle。它不新增HandleType/服务/持久状态，不保存VA，不可用于bulk、
  shared或DMA；Buffer revocation从exact ObjectRef派生，调用方不能自报。production uaccess、真实
  generation-local Buffer capacity与formal trap必须和BootGeneration owner原子接线，前置机制切片不得
  用legacy uaccess、synthetic bytes或旧proc static提前开放。
- **Progress（2026-08-27，control Buffer mechanism closure）**：shared decoder 与 runtime typed
  constructor 已固定 exact ProcessSelf operation shape；kernel composite 只接受当前 Live ProcessSelf、
  current lifecycle revocation、有限 BootMonotonic deadline，并在复制前完成 HandleTable 与 BufferArena
  容量预检。受信 snapshot adapter 取得 exact StartFact/AddressSpace，一次复制后发布与原地址脱钩的
  immutable Buffer；失败零发布，revocation 从 exact Buffer ObjectRef 派生。slot 容量、最后可签发
  generation 与 Retired 条件已经统一到 24-bit RawHandle 可表示范围。production PTE/uaccess adapter、
  generation-local owner与trap现已由Active-only joint gate闭合；当前legacy boot ledger=`Empty`，所以
  实际formal runtime仍返回`UnsupportedOperation`，等C3真实激活后才可用。Endpoint IPC未因此开放。
- **Required gates**：T1、T3–T5；外部 harness 对账 QEMU DTB 与 resource inventory；
  `-m` 最小值/256MiB/512MiB/1GiB 的全部 range 都被保留或纳管；`-smp 1/2/4` 的
  enabled hart 全部 online/schedulable；多 block image size 与多盘下 config capacity
  等于发布容量，专用 scratch 盘的首/中/末合法 LBA 可达且末尾后一块拒绝；普通 VU 映射 MMIO/整盘
  失败、DMA buffer Pinned、driver death/revoke、stale completion、queue exhaustion、
  virtio-rng source 越权注入/陈旧 source epoch。
- **Deletes**：RAM/device 分散 DTB 解析、单 range/固定 RAM fallback/ceiling、固定启动 hart 集或静默截断
  或 virtio base/slot 扫描、固定 block capacity、全部 VU U=1 RW MMIO/RAM disk 映射和
  caller 自报 DMA/HPA。

## 9. P3：可信启动、熵、身份、包、装配与双轨执行

### BOOT-1 machine/workspace generation 与 BootServiceSet

- **Status**：`ACTIVE`
- **Progress（2026-08-24，C3 入口）**：C1/C2 phase exit 已闭合；当前第一条实现切片是
  raw boot-slot bundle schema + host parser/verifier + authenticity-receipt seam。它必须先以
  普通持久块输入闭合 canonical 格式、边界、对象摘要、PM/root DAG 与失败原子性，再接
  boot-only reader；内层结构通过只产生 `StructurallyVerifiedBootBundle`。外层签名/rollback
  与 kernel bootstrap plan、三个 root plan 子格式都通过后才允许 exact BootGeneration bind，不得借用 QEMU loader
  bytes、旧 PM image table 或 runtime mode branch 获取证据。
- **Progress（2026-08-24，inner bundle/auth seam）**：`shared::boot_bundle` 已实现 v1
  authority-free canonical decoder：显式 little-endian、checked range/ceiling、zero
  padding/reserved、唯一 PM、typed object refs、dependency coverage/duplicate/cycle 均
  fail closed。SoS `boot_generation` 只从 authenticity receipt seam 消费 exact bytes，重算
  domain-separated bundle/object BLAKE3-256、constant-time 比较并核对 exact ABI；成功值仍
  不是 `BootGenerationId`/StartPermit。外层 slot 签名/rollback 与 RootImagePlan、
  ExecutionContext、InitialHandlePlan 三个子格式是下一门，未完成前 inventory 保持
  `Discovered`。
- **Progress（2026-08-24，outer slot contract）**：v1 采用两个等长 SYSTEM-reserved A/B
  slot；每槽 4096-byte canonical header 由 HiveBase machine-generation trust roster 中的
  Ed25519 key strict 验签，签名覆盖 exact slot generation/sequence/bounds/key id/bundle
  digest。更新顺序固定为 inactive bundle→flush→完整 header→flush→boot-control candidate
  state→flush；选择只在两个独立验证成功的候选间执行。QEMU M1 没有硬件 monotonic
  counter，因此只宣称 signed integrity + persistent best-effort rollback floor，明确不承诺
  抵抗离线整盘 replay。header/roster/signature/receipt 门已经在下一项闭合；boot-control
  exact encoding 与 protected-range authority 由 D123 固定，不再等待普通 STORE-1 superblock
  替它决定启动布局。
- **Progress（2026-08-24，outer authentication mechanism）**：
  `shared::boot_slot` 已实现 4096-byte header 的 exact parser、bounded/unique trust roster、
  Ed25519 `verify_strict`、domain-separated bundle BLAKE3-256、inner sequence/length 对账与
  authenticity receipt 铸造。crypto 由 `boot-auth` optional feature 隔离，只在 HiveBase
  consumer build 启用；普通 ABI/shared consumer 不承担该依赖。host 对抗测试与 HiveBase
  RISC-V/no_std cross build 已通过。仍未实现 raw block reader、machine key roster 注入、
  A/B boot-control state/selector 或 generation bind；这些缺口不能用测试 key/内存 bytes
  桥接 production runtime。
- **Decision（2026-08-25，D123 protected boot store）**：HiveBase machine generation 内嵌
  exact `BootMachinePolicy`，只从 D121 已发现 block resources 中按 canonical resource digest
  唯一选择 boot device，并绑定 logical block size、双 control page、A/B ranges、trust roster、
  attempt ceiling 与 policy digest；disk/slot/枚举顺序不得选择或扩张这些事实。boot-control v1
  固定为两个 4096-byte canonical full-state page，inactive full write + durable flush 是唯一提交点；
  恢复只取唯一最高 valid record generation，同 generation/双坏/policy mismatch 均 recovery。
  HiveBase 独占 protected reader/control authority，普通 block/VFS 永远排除 protected ranges；
  driver 已运行时的 candidate/accept/fail 写入必须先 quiesce并归还 exact device lease，不允许双
  queue owner，也不新增 ABI HandleType。当前实施顺序为 `wire decoder -> policy/selector/source
  authority -> exact DTB block adapter -> source gateway/inventory bind`，任一 host fixture不能
  提前宣称 raw production boot。
- **Decision（2026-08-25，D125 machine-generation manifest/default workspace）**：formal boot
  工件在构建期只消费唯一 canonical `MachineGenerationManifest`；它固定 exact platform resource
  descriptor/digest、logical block size、双 control page、A/B protected slot、attempt ceiling、
  policy epoch与Ed25519 public trust roster，并同时驱动嵌入HiveBase的typed policy和raw image
  provisioning。signing private key只由外部builder handle持有且必须与roster对账，不得进入仓库、
  manifest或工件。host builder与HiveBase共用一份canonical resource digest纯机制；runtime仍以
  D121/D124事实独立复核。M1 production默认一个normal workspace，SYSTEM boot workspace不计作
  第二个；旧guest/workspace A/B只属测试，不能写死进manifest、BootServiceSet、bootstrap ABI或
  scheduler。这里的A/B boot slot与workspace无关。
- **Progress（2026-08-25，control/policy/source mechanism）**：`shared::boot_control` 已固定
  4096-byte v1 canonical encoder/decoder、CRC32C/marker/reserved/identity/in-flight 门和严格双页
  newest selection；HiveBase `boot_store` 已实现 exact machine policy/device geometry admission、
  policy-bound page recovery、A/B authenticity reconciliation、Candidate budget/LastGood fallback、
  inactive full-page write+flush 线性点，以及 success/rollback 分型、失败保留 lease、exact retry
  的 source closure authority。v1 固定一 attempt 一 lease 且
  `source_lease_epoch = boot_attempt`。host authority fixture、shared corruption tests 与 HiveBase
  RISC-V/no_std cross check 已通过。真实 DTB resource digest producer与boot-reserved queue backing
  已接线；selected-source reservation与policy-bound reader现已由下述切片接入D123/D124生产类型
  边界，policy-bound writer机制也已由下述切片完成，但尚未由完整启动编排调用。SoS private
  gateway与 inventory
  Bound/Frozen仍未接线，因此这里仍只是production-shaped mechanism，不是raw production boot。
- **Decision（2026-08-25，D124 modern boot transport）**：production boot block adapter只接受
  VirtIO MMIO `Version == 2`，不实现 Version=1/fallback/双 dispatcher。设备必须提供
  `VERSION_1 | BLK_SIZE | FLUSH`且非 RO；M1 固定 queue 0、8-entry split ring与 direct
  descriptors，不协商 MQ/packed/indirect/event-index。resource selector digest只绑定稳定
  D121 topology/MMIO/interrupt事实，capacity/logical block/features/queue ceiling作为本次
  config fact另行准入。新的 C3 QEMU harness强制 `virtio-mmio.force-legacy=false`；旧
  `crates/virtio-blk`/`run.sh` legacy路径冻结到 C7删除，不能桥接新 authority或充当 D124证据。
- **Progress（2026-08-25，D124 config/activation mechanism）**：HiveBase 新增独立
  modern-only boot block transport：只含 MMIO v2 registers，执行 reset/status、mandatory feature
  negotiation、stable `ConfigGeneration` snapshot、512-sector到 logical-block checked换算、queue 0
  的 8-entry split-ring address/Ready与 DRIVER_OK门；legacy register与 fallback在类型和代码中均
  不存在。`BootBlockResourceFact` 只能由这条成功路径产生并绑定 exact
  `PhysicalDeviceId/resource_revision`、稳定 resource digest与动态 config。device inventory现在
  保留 exact DTB byte range，并以 MMIO/resource kind/解析后的 interrupt-controller identity
  生成不含 NodeId/raw phandle/capacity/features的 canonical digest。host对抗 fixture与HiveBase
  RISC-V/no_std check已通过。
- **Progress（2026-08-25，bootstrap device owner）**：`PhysicalRecord` 的单一 owner真值已从
  `Option<DeviceLeaseId>` 收口为分型 `Unleased | BootstrapPrepared | BootstrapOwned |
  BootstrapQuarantined | DriverLeased`。exact digest唯一选择与 pinned queue epoch先提交
  `BootstrapPrepared`，随后才允许触碰 MMIO；激活成功绑定 config fact后进入 Owned，任一正式
  driver lease/remove在 bootstrap态都拒绝。激活失败仅在 reset成功后回到 Unleased，reset不确定
  则 Quarantined；Owned对象意外 drop不清 authority，避免双 owner。旧`abort_unissued`已由下述
  request-aware quiesce transaction删除。host owner/config/store/platform fixture 23/23与HiveBase
  RISC-V/no_std check通过（该计数是当时切片证据，不覆盖后续quiesce新增用例）。
- **Progress（2026-08-25，D124 transport-local request journal）**：modern adapter已直接替换旧三散地址layout，
  持有一个exact 8KiB、CPU/device address分离的move-only queue reservation；按VirtIO 1.4
  修正 available/used allocation为 `6+2q`/`6+8q`。单 in-flight非阻塞 journal已实现 READ/WRITE
  三descriptor、无data FLUSH两descriptor、QueueNotify、16-bit idx wrap、release/acquire DMA barrier、
  exact head/status/used.len/request/queue epoch核对、4096-byte private bounce与 mismatch poison。
  unexpected Drop始终保留并推进exact physical owner到`BootstrapQuarantined`，best-effort reset
  不再被解释成closure receipt。
  polling/IRQ仍是同一`poll_completion`之上的策略，不形成双状态机。isolated host对抗fixture
  10/10与HiveBase RISC-V/no_std check通过。queue producer、quiesce、source seal与driver handoff
  已由下述切片接线；policy-bounded reader/writer已直接收窄该journal，但仍缺private gateway与
  启动编排，这些闭合前不得触发
  raw boot I/O。
- **Progress（2026-08-28，D124 shared direct request mechanism）**：单个modern READ/WRITE/FLUSH的
  checked geometry、logical-LBA到512-byte sector换算、固定direct descriptor plan与used-entry/status
  shape校验已从HiveBase journal抽入唯一`virtio-block-core`，HiveBase改为直接消费该plan，不再保留第二份
  request wire算法。FLUSH保持`0 -> 2`固定槽位，成功completion要求exact writable length；typed
  `IOERR/UNSUPP`仍要求非零且不超过writable上限。core不持request id、queue epoch、journal、DMA
  ownership、fence或capability；因此本切片既不开放Device trap，也不产生可Ready的Native block artifact。
  下一步仍是由正式BootGeneration profile、SYSTEM MM DMA window、Device/interrupt authority与lifecycle
  closure共同构造真实driver root，不能把共享wire机制当成driver接线完成。
- **Decision（2026-08-25，D124 boot-reserved memory authority）**：D121 `FrameLedger`保持唯一
  HPA容量真值；其上新增的boot reservation层只管理typed lifecycle，不形成第二allocator。
  exact 8KiB queue view内部独占一个2MiB backing extent，未暴露尾部保持HiveBase-private；selected
  source使用独立slot/owner/epoch并按authenticated identity的exact bundle length建立view、内部extent
  向上取整。旧`REGION_*`、裸`alloc_frame`、D122 heap、普通workspace DMA pin与
  `BootMemoryHandoff`均禁止作为producer。production `BootVirtqueueMemory`只消费move-only reservation
  token；reset安全关闭后scrub+exact release，任何不确定性同时quarantine device与backing。
  raw slot顺序固定为authenticated header selection -> source reserve -> durable InFlight -> payload
  read/hash/inner verify，磁盘自报长度不能直接成为无界allocation authority。不做raw构造器、legacy
  fallback或双轨兼容。
- **Progress（2026-08-25，D124 reservation producer）**：HiveBase已在`frames::init`之后由decision hart
  一次性准入QEMU `virt`的HS-Bare/coherent-no-IOMMU memory profile；只有该profile可把opaque
  `BootFrameLease`转换为分离的CPU-private mapping与device DMA address。`FrameLedger`现以
  `Free | LegacyRuntime | Boot | Quarantined`分型保存每个2MiB extent owner；boot lease不可复制，
  caller不能用地址、range或epoch重新拼出release authority，legacy free/mark路径也不能释放boot或
  quarantined owner。production queue构造器只接受`BootQueueReservation`，raw pointer构造器仅存在于
  `cfg(test)`；queue关闭失败返回独立`BootMemoryQuarantined`，device authority据此保持physical owner
  `BootstrapQuarantined`而不回到`Unleased`。source的独立slot/epoch、exact byte view、extent-rounded
  backing与policy-bound reader已由下述切片接入D123 seal/closure；完整启动编排仍未接线。ledger 9/9、transport 10/10、HiveBase RISC-V/no_std、formal
  ABI/ELF与architecture-debt gates均通过，`raw_hpa_gpa`保持610/610。
- **Progress（2026-08-25，D123 staged slot authentication）**：已删除选择前同时接收header+整包的
  `authenticate_slot`路径。shared机制现在分为`authenticate_boot_slot_header`与
  `verify_boot_slot_payload`：第一阶段只接受exact 4KiB canonical header、physical slot capacity与
  machine roster，严格验证Ed25519后由HiveBase包成attempt-bound `AuthenticatedBootSlot`；control
  reconciliation、Candidate/LastGood选择和durable InFlight只接受该类型。第二阶段只有在authority
  已提交同一InFlight后才接受selected source bytes，核对exact length、BLAKE3 digest与inner sequence，
  随后才生成`VerifiedBootSlot`/authenticity receipt。`BootSourceBufferSeal`与source lease mint现在要求
  该payload-verified事实，不能由仅含header identity的对象伪造；authenticated header另绑定exact
  machine policy digest与本次`BootBlockResourceFact`，不能跨policy/device authority重放。shared
  boot-auth 39/39、boot-store authority 9/9与HiveBase cross check通过。source token move与seal已由
  下述切片接线；policy-bound reader/writer也已完成production类型收窄，但private gateway/启动编排未闭合前
  本机制仍不宣称完整raw boot已接线。
- **Progress（2026-08-25，D124 request-aware quiesce）**：已删除Idle-only
  `abort_unissued`路径并实现唯一`BootstrapOwned -> BootstrapQuiescing -> Quiesced`事务。physical
  owner先进入Quiescing，transport随后禁止新submit；Pending/Completed工作仍只能按原request id
  poll/copy/retire，journal非Idle或Faulted不能生成回执。正式finish执行modern reset、确认
  `QueueReady == 0`、清空并复查polling interrupt status、DMA closure barrier与exact queue backing
  close，回执联合核对physical device、resource revision/digest、queue reservation epoch与last
  retired request id。具体线性化点为“仍持有backing的transport proposal -> physical owner exact
  preflight/frozen commit token -> queue scrub/release -> 不可失败owner commit”，避免先释放backing后
  owner核对失败而无法联合quarantine；错配与未知interrupt bit均fail-closed。`Quiesced(source-open)`
  阻断通用driver，D123 source-closure专用handoff已由下述切片接线。isolated transport 12/12、
  device owner 4/4与HiveBase RISC-V/no_std check通过。
- **Progress（2026-08-25，D123/D124 sealed source ownership）**：`BootSourceBufferSeal`不再接受
  caller-supplied resource digest或无backing的生产形态；唯一constructor消费payload-verified slot、
  move-only `BootSourceReservation`与exact `BootstrapQuiescedReceipt`，核对bundle length后把source
  `Prepared -> Sealed`，mutable view永久消失，source lease实际持有extent owner。materialized与
  rollback closure均先联合预检FrameLedger exact boot extent和physical
  `Quiesced(source-open)`，之后只由boot-private handoff owner消费SoS exact resident/rollback
  request；成功后的scrub/release和
  `Quiesced(source-closed)`提交不可失败，失败前不释放任一authority。通用driver lease只接受
  `Unleased | BootstrapSourceClosed`，因此source-open不能抢先handoff，source-closed后无需兼容旁路。
  Prepared source意外Drop可scrub/release；Sealed/Leased source意外Drop只quarantine，不能把对象销毁
  冒充SoS borrow closure。
  frame ledger 9/9、boot-store 9/9与HiveBase RISC-V/no_std check通过；policy-bound reader见下述
  切片，private gateway/启动编排未接线前不宣称raw production boot。
- **Progress（2026-08-25，D123 policy-bound protected reader）**：已新增D123 policy到D124
  request journal的唯一typed投影（writer切片按下述决策将对象定名为`PolicyBoundBootStoreIo`）：
  设备层不再接受裸
  LBA/block count，只消费字段私有的`AuthorizedBootRead`；可生成的plan仅为exact双control page、
  双slot header与durable `CommittedBootAttempt`所选payload。每个move-only ticket在poll/copy/retire
  后复核request id、queue epoch、kind、LBA、blocks与transfer bytes。payload以最多4KiB chunk读取，
  末块只把signed prefix从private scratch复制进source，磁盘tail不可见。source allocator已删除
  裸长度入口，只消费`PreparedBootAttempt`从authenticated header铸造的一次性permit；production
  payload verifier只接受实际reservation，`VerifiedBootSlot`绑定其reservation epoch，seal拒绝
  “验证A后封存同长度B”。isolated boot-store 10/10与HiveBase RISC-V/no_std check通过。当前剩余
  BOOT-1边界是HiveBase private gateway/启动编排和inventory
  `Bound/Frozen`；这些完成前仍不得宣称raw production boot。
- **Decision（2026-08-25，D123 protected writer transaction）**：最终I/O owner收口为同一
  `PolicyBoundBootStoreIo`，读取、control WRITE/FLUSH、selected payload读取与quiesce不得拆成双
  adapter。删除production `BootControlCommitIo`泛型注入点；裸transport write/flush保持模块私有。
  commit按`WritePending -> FlushReady -> FlushPending -> DurableReceipt -> authority commit`非阻塞
  推进：只写authority固定的opposite inactive 4096-byte canonical page，WRITE exact completion
  retire后才能铸造同queue FLUSH authorization；durability receipt绑定resource/policy/full-page
  domain digest、base/target generation、queue epoch与write/flush request id。只有该receipt全等复核
  才产生`CommittedBootAttempt`。错误或Drop保持旧内存authority并fail-closed保留/隔离owner，后续由
  双页recovery判断持久事实；不提供blocking busy-loop、caller成功回调或兼容重试入口。该事务现已
  由下述代码切片实现，后续才接private gateway/启动编排。
- **Progress（2026-08-25，D123 policy-bound protected writer）**：最终owner已直接定名
  `PolicyBoundBootStoreIo`，旧reader类型与production `BootControlCommitIo`泛型入口均删除且无兼容
  alias。`PreparedBootAttempt`先重验canonical page、base/opposite target、record generation、
  InFlight、policy/resource并生成domain-separated commit digest；只有typed
  `AuthorizedBootControlWrite`可进入D124，WRITE exact completion retire后才产生move-only flush
  authorization，FLUSH exact completion再产生durability receipt。authority与I/O owner在事务期间
  同时锁定commit digest，拒绝READ、第二commit与quiesce；receipt联合核对same queue epoch、连续
  write/flush request id与commit digest后，本地尾提交才同时更新control state并解锁。completed
  transaction的幂等查询仍复核final state、policy/resource、queue epoch和receipt，不能跨authority/
  adapter重放。底层raw read/write/flush全部降为transport模块私有。isolated boot-store 11/11、
  production transaction fixture与HiveBase RISC-V/no_std检查通过；借现有test-only std支架验证的
  RISC-V test-module compile也通过。剩余BOOT-1
  阻塞仅为private gateway/真实启动编排和inventory `Bound/Frozen`，未闭合前不宣称raw NORMAL boot。
- **Decision（2026-08-25，boot-private handoff/inventory linearization）**：bundle 不含
  `BootGenerationId`；SoS 在完整语义验证后本地铸造 opaque generation，随后经专用
  `BootPrivateHandoff` 提交 exact source/policy/inventory binding，使唯一 D121 inventory
  `Discovered -> Bound`。handoff 不复用六寄存器 device gateway：使用与磁盘双页control state分型的
  canonical 4096-byte kernel-only `BootPrivateHandoffPage`、临时只读 VU-invisible source aperture
  与独立 VS private ecall doorbell；
  wire不携带HPA/GPA/host pointer，也不新增Native HandleType。ledger顺序增加
  `BlueprintDerived -> InventoryBound -> CapacityReserved`。全部root resident后，source release与
  resource/accounting reconciliation在HiveBase同一事务提交，联合产生source release和
  `InventoryFrozenReceipt`；SoS同时核对后才进入`RootsMaterialized`，PM handoff再次硬门同一Frozen
  receipt。在`RootViewsUnpublished` adoption之前的source/inventory rollback只产生source rollback +
  InventoryFailed，不得Frozen；该早期失败语义不覆盖后续D90 root-view rollback。`BootSourceLeaseAuthority`
  由该gateway owner独占，production删除泛型`BootSourceReclaimer`/callback注入和任何raw release
  入口；不保留旧gateway分支、alias或双轨兼容。
- **Progress（2026-08-25，D123 private source/control aperture）**：QEMU `virt` 的私有
  bootstrap mapping profile 已固定成一份 authority-free 编译契约：source window 为
  `0xC000_0000..0xC400_0000`，独立 control backing 从 `0xC400_0000` 起占一个 2MiB extent，数值
  不进入 handoff page、Native ABI 或 bundle。D121 `FrameLedger` 新增分型 `Handoff` lease，mailbox
  reservation 与 queue/source 的 backing、epoch、owner 全部分离；只允许整张 4096-byte page 的
  volatile snapshot/writeback，不向 Rust 调用方暴露可能被 guest mapping 并发修改的 slice。
  HiveBase 新的 move-only G-stage table owner 只接受 exact boot workspace、16KiB Sv39x4 root 与一张
  独占 L1 table；prepare 先证明 root branch/L1 全空且 table/source/control backing 不重叠，commit
  先写 source `R+NX` 与 control `RW+NX` leaf，最后发布 root branch 并执行 `hfence.gvma`。source
  close 再逐项重验整条 branch，先清全部 source leaf并 fence，control leaf继续存活；trap provenance
  同时核对 workspace、root 和当前完整 PTE 事实，不能只相信调用方给出的 root 数字。live map
  异常 Drop 会撤销整个专用 branch但不生成 closure receipt，因此 source 仍只能由后续 composite
  owner正式关闭或隔离。当前private handoff阶段把该boot workspace固定在decision hart；M1验收前仍须
  实现residency集与remote fence回执并让同一normal workspace覆盖全部enabled hart，不能把本地fence
  冒充全机撤销。shared
  45/45、HiveBase bare-metal cross check 与 RISC-V test-module typecheck、
  architecture-debt gate均通过，`raw_hpa_gpa`保持610/610。这里尚未接 SoS `U=0` VS-stage branch、
  private ecall trap、交替 mailbox owner、`Discovered -> Bound -> Frozen | Failed` 或
  `SourceReleasePending`恢复闭环，所以不能据此宣称 raw boot 已经可以启动。
- **Decision（2026-08-25，D123 terminal receipt）**：除 `SourcePresented` 外，HiveBase success
  response 的 `receipt_digest` 固定为对 canonical 4096-byte response 做域分离 BLAKE3-256，其中
  message/receipt两个摘要字段同时清零；最终 message digest 再覆盖已填入的receipt。Bind response
  使用 Bound transition sequence，materialized/rollback terminal response严格使用`Bound+1`并继续携带
  原binding digest。inventory终态保存分型`InventoryFrozenReceipt | InventoryFailedReceipt`而不是
  bool；driver核对Frozen中的operation floor，SoS只有提交同一terminal response解析出的Frozen receipt
  才能进入`RootsMaterialized`，PM preflight再次硬门该receipt。不保留旧generic source-release
  callback、任意nonzero receipt digest或`leases_allowed` bool旁路。
- **Progress（2026-08-25，typed inventory terminal receipts）**：shared handoff 现已按上述
  domain 对完整 canonical response 重算 success receipt；SoS 与 HiveBase 分别只从摘要验证后的
  terminal response 构造 `BootInventoryFrozenReceipt | BootInventoryFailedReceipt` 与
  `InventoryFrozenReceipt | InventoryFailedReceipt`。BootGeneration ledger 删除 generic
  source-release gateway 与 bare acknowledgment，`SourceReleasePending` 只有提交 exact Frozen
  terminal 才能进入 `RootsMaterialized`，rollback 也必须同时提交 exact cleanup receipt 与 Failed
  terminal；PM preflight 和正式 device gateway 再次核对同一 Frozen/floor。HiveBase source closure
  已拆成无副作用 preflight 与不可失败 commit，为后续唯一 composite owner 固定提交顺序；这里没有
  保留旧 callback、bool、alias 或 terminal outcome 转换。当前仍缺交替 mailbox/session owner、
  private ecall trap 与 SoS `U=0` 映射，因而仍不得宣称 raw production boot 已闭合。
- **Progress（2026-08-25，unique boot-private handoff owner）**：HiveBase 已新增唯一 move-only
  composite owner，同时持有 exact mailbox reservation、source aperture map、source lease authority
  与有界 session tombstone；没有 generic callback、trait adapter 或第二 release 入口。它只在
  decision hart、exact SYSTEM boot workspace/hgatp、当前完整 G-stage PTE 与 source/control backing
  全部匹配时处理 Exchange。协议固定 `SourcePresented(seq=1) -> Bind(seq=2) -> terminal(seq=3)`；
  request 绑定上一 response，response 绑定本次 request，bit-exact retry 返回保存的逐字相同 response，
  不同 request 或 success/rollback 交叉重放失败闭合。成功 terminal 在零 mutation preflight 全过后，
  依次不可失败地撤 source aperture并本地 `hfence.gvma`、scrub/release source和boot reader、提交
  resource operation floor、`Bound -> Frozen`，最后写完整 response；rollback 同样先撤 aperture和
  source，再提交 `Bound -> Failed`，不产生 floor/Frozen。SoS 终态 parser 也不再只接收
  `Bound + response`，而是同时核对 digest-verified terminal request/response，完整证明
  `Bound response -> terminal request -> terminal response` 相关链。HiveBase bare-metal cross check、
  RISC-V test-module typecheck 与 SoS 私有回执测试通过。剩余 production 阻塞是 owner 的静态启动
  构造/保存、独立 private ecall trap dispatch，以及 SoS bootstrap root 的 `U=0` control/source
  映射；这些接线完成前仍不得宣称 raw boot 或普通 driver 已可启动。
- **Progress（2026-08-25，formal private doorbell boundary）**：HiveBase 已为上述 move-only owner
  增加 one-shot decision-hart 安装槽和正式 dispatcher，只接受
  `BootPrivateHandoffFunction::Exchange` 且 `a0..a5` 全零，成功返回也固定六个零；第二 owner、未知 FID、
  任一寄存器 payload、非 decision hart 或未安装状态全部失败闭合。dispatcher 的 workspace/hgatp
  只能由未来 C3 已停止的 boot-workspace trap execution fact 传入，现有
  `hs_trap_handle -> GuestContext/run_rotation` 没有增加 `SBH1` 分支，也没有 device gateway fallback；
  这是刻意拒绝兼容桥，不是遗漏接线。下一切片必须先产生正式 boot workspace/root owner 与 SoS
  bootstrap `U=0` private mapping，再由新 trap route 调用该 dispatcher。
- **Decision（2026-08-25，raw-slot SoS kernel bootstrap）**：boot bundle v1 原位收紧为全局
  恰好一份 `KernelBootstrapPlan + KernelImageBytes`；缺少该 pair 的旧 v1 bytes 直接失败，不新增
  v2 fallback、legacy parser或machine-image kernel旁路。kernel bytes是Native ELF builder产生的
  load-ready、position-independent page template，HiveBase不解析ELF；独立
  `KernelBootstrapAbiRevision=1` 固定RV64 VS-Bare entry、寄存器、stack、private window和首次Sv39
  root。D121 `FrameLedger`仍是唯一HPA authority，typed boot workspace分别记账kernel resident、
  G-stage tables、stack/guard与VS bootstrap page tables。HiveBase持有唯一
  `KernelBootstrapReceipt/ExecutionRecord`，kernel不进入`BootRootMaterializer`；SoS从同一source
  独立重算kernel pair，并把object digest与SYSTEM root-set digest组合成terminal operation digest。
  新SBH1 trap route只消费该execution record，旧`GuestContext/run_rotation`不得接收。formal kernel
  与旧QEMU binary可作为两个Git工件在C7前并存，但不能在同一release image/dispatcher中运行期切换。
  实施顺序固定为`shared kernel schema -> HiveBase typed workspace/materializer -> formal SoS entry/root
  -> execution-record-only trap -> terminal composite digest -> modern QEMU test generation`。
- **Decision（2026-08-25，D126 bootstrap entry placement registers）**：原`a1..a7=0`契约在
  HiveBase独立随机选择三组placement时无法让VS-Bare SoS定位`BootstrapPageTables`，因此原位修正
  ABI v1且不保留旧入口。`a1/a2/a3`分别为live execution record导出的image/stack/VS-table group
  base，`a4=KernelBootstrapAbiRevision=1`；`a5`为v1 exact-zero feature bitmap，`a6/a7`为future
  canonical extension descriptor base/bytes且v1 exact zero。完整八word image纳入receipt digest，
  SoS结合signed plan与当前PC/SP复核后才能发布首个PTE。坐标不是authority，不进入bundle、handoff
  wire、Native ABI、IPC或VU；未来启用预留必须先新增ABI revision和descriptor契约。
- **Progress（2026-08-25，D126 entry-image producer）**：shared新增authority-free八word typed
  image并拒绝零/未对齐/重复base、错误revision、未知feature及非零extension；HiveBase在terminal
  preflight从exact group placements构造该值，把全部words纳入kernel receipt digest并逐字写入
  record-owned trap frame。formal SoS尚未实现plan/PC/SP/window consumer，因此本切片只闭合producer，
  不能把entry-state可生成描述成首个`vsatp`已经建立。
- **Progress（2026-08-25，D126 formal entry consumer mechanism）**：此前三组placement window只
  存在于HiveBase私有常量，无法满足SoS独立复核；现已原位收进D125唯一machine manifest与policy
  digest，HiveBase/SoS消费同一typed profile。SoS新增两阶段consumer：先从digest-verified
  `SourcePresented`重算bundle/object/kernel binding并核对PC/SP、Bare/interrupt/trap CSR、三组base、
  window/alignment/guard、source/control与exact table capacity，随后才允许在HiveBase-owned全零arena
  建立4KiB、U=0、W^X的identity bootstrap root。失败时`vsatp`仍为Bare；普通AddressSpace不继承
  private branch。packaging同时新增canonical kernel-plan writer纯机制。该机制切片当时尚未包含
  formal ELF调用与CSR提交；完成状态由下一条进展取代。
- **Progress（2026-08-25，formal SoS ET_DYN/root publication）**：新增RV64IMAC integer-lp64 PIC
  custom target；formal gate固定以带rust-src的nightly重建`core/compiler_builtins`，标准none-elf
  预编译sysroot产生绝对重定位时直接失败，不回退固定地址。独立`_start`在修改前核验zero-register
  契约，复制first PC/SP与VS CSR，调用D126 consumer，完整PTE后经release fence/`sfence.vma`一次
  写`vsatp`，并以publish-marker-last登记root/table/kernel-binding fact。canonical offline ELF
  builder当时已把小型ET_DYN转换为page template与canonical plan，且ELF/输出均零runtime
  relocation、无import/W+X/page alias。Gate 1接入完整production graph后，Rust vtable与exact profile
  静态指针产生了合法的`R_RISCV_RELATIVE`，证明“formal kernel永远零relocation”不能扩展到真实内核。
  当前原位hard-cut为kernel-only sealed self-relocation：仅允许最多4096项、symbol 0/type 3、offset
  递增唯一且8字节对齐、target位于RW+NX image、addend指向image的记录；`_start`从当前PC推导base，
  首读table前先在assembly拒绝非零`satp/sie/stvec/sscratch`及非 exact RV64 `vsstatus=2<<32`，首写前全量验证，随后不可失败
  应用；Rust在root fact/Gate 1前逐项复核live target，并以formal-private线性proof阻止内部旁路。
  HiveBase的mapping content fact明确只覆盖pre-entry canonical source image；现有kernel binding+group base
  已唯一封闭重定位结果，不复制第二份relocation digest或terminal wire字段。linker保留的
  `.got[0] = _DYNAMIC`只作exact-gated inert metadata，运行时不得修正或消费；移除无用dynamic/GOT
  metadata另列构建整洁项。v1 formal build固定`-z norelro`且producer拒绝`PT_GNU_RELRO`；真正RELRO
  必须以后与relocation后`.got` PTE降权和loader policy提升一起提交，不能接受未兑现header。
  HiveBase不解析/应用，普通SYSTEM root仍全部拒绝。entry、
  kernel builder与formal ELF门完成前该项重新记为未闭合，禁止以host/cross绿色冒充page template出口。
- **Progress（2026-08-28，formal virtual-hart domain）**：formal root 激活后、唯一 runtime
  发布前，consumer 把已经 D126 复核的 nonzero `decision_vhart` 收缩为 ABI v1 exact 单位
  `schedulable_harts`并一次安装进 VM authority；0/超出63/重入都 fail closed。该集合来自
  HiveBase live execution record，BootGeneration 只能绑定、不能扩大。这一切片仍未创建
  BootGeneration/Process/Running Thread，也未开放 bulk IPC；下一生产步是 formal scheduler 用该
  domain 执行唯一 `switch_address_space` composite。
- **Progress（2026-08-26，SoS boot-private client mechanism）**：SoS侧已补齐唯一private handoff
  client：从digest-verified `SourcePresented` snapshot与本地`BootGenerationId`生成canonical
  `BindGeneration`，Bound receipt必须同时全等匹配presentation/request/response三页、两段message-digest
  correlation、handoff/inventory sequence与完整source/policy/resource provenance；terminal request只能从
  exact Bound receipt生成`CommitMaterialized(root-set+operation digest)`或
  `CommitRolledBack(cleanup digest)`。RV64 transport不接收address/workspace/transport参数，只写固定
  kernel-only control aperture，以`fence rw,rw -> exact-zero SBH1 Exchange -> fence rw,rw`转移mailbox
  ownership并回读digest-verified response；没有普通IPC、device gateway、Native `HandleType`或第二
  dispatcher。该client尚未被formal entry调用：在真实C3 `BootRootPolicy`、signed SYSTEM root producer
  与完整materializer rollback/terminal caller闭合前，formal ELF仍停在root fact，不能为了测试doorbell
  而提前把inventory留在Bound。
- **Progress（2026-08-25，kernel schema/SoS binding slice）**：`shared::boot_bundle` 已把 v1
  object set 原位收紧为全局 exact 一份 kind 5 `KernelBootstrapPlan` 与 kind 6
  `KernelImageBytes`，旧 object floor、缺失或重复 pair 全部失败；`shared::boot_kernel` 已实现
  authority-free canonical decoder，核对 exact revision、三 placement group、source packing、W^X、
  entry、stack/guard 与 bootstrap page-table arena。SoS semantic gate 从同一 authenticated source
  独立验证 kernel pair，把 exact object identity 归一化进 `BootGenerationBlueprint`，并将
  `local generation + kernel binding + root-set` 组合为 terminal operation digest；source-release
  receipt 已直接采用该 operation identity，不保留旧 root-set getter/alias。该切片提交点仍未实现 HiveBase
  typed kernel backing/G-stage 物化、`KernelBootstrapExecutionRecord`、formal entry 或 terminal 时对
  live execution record 的独立核对，因此本切片不能被解释为 raw-slot kernel 已可执行。
- **Progress（2026-08-25，HiveBase kernel workspace/materializer slice）**：D121
  `FrameLedger` 已增加四类不兼容的 kernel boot lease 与 class-local ordinal，同代多 extent 可以
  物理分散但 exact release identity 不放宽；HiveBase kernel materializer 已从 live sealed source
  重算 bundle/object digest，完成 machine-policy placement、全量 capacity preflight、整 extent
  清零、逐 4KiB copy/zero 回读、mapping content fact 与 Sv39x4 4KiB leaf。G-stage lower tables
  完整写入后才发布 root，guard/private branch 保持 absent；所有 backing 仍由唯一 FrameLedger
  计费，没有第二 allocator。`PreparedKernelHandoff` 把 kernel backing 与 private aperture 合成
  唯一提交边界，失败严格先撤 aperture 再 scrub/release，成功才生成 HiveBase-private
  `KernelBootstrapReceipt/ExecutionRecord`；发布后的异常析构只 quarantine。boot-private terminal
  现在要求 live/entered record 与 Bound source/inventory/operation floor 全等，并从请求中独立取得
  canonical root-set，以 `local generation + record kernel binding + root-set` 重算 operation digest；
  rollback root-set 固定为零。该切片提交点尚未完成的是 production raw-slot orchestration、formal VS-Bare
  assembly entry、execution-record-only SBH1 trap 与 modern QEMU test generation，因此仍不得声称
  raw-slot kernel 已经可启动。
- **Progress（2026-08-25，formal kernel entry/trap slice）**：HiveBase 已增加仅从 live
  `KernelBootstrapExecutionRecord` 派生的一次性 VS-Bare entry 和 record-embedded HS-private trap
  frame；entry exact 设置 pc/sp/a0、零化其余寄存器与 VS CSR，写入带 VMID 的 Sv39x4 `hgatp` 后
  执行 `hfence.gvma`，并在首条指令前单向标记 Entered。新 trap entry 不使用 `GuestContext`、
  `CURRENT_GUESTS`、`HOST_FRAMES` 或 rotation code，只接受来自 exact workspace/root/decision hart
  的 `scause=10 + SBH1 Exchange`，其他 trap 全部 fail closed。该切片提交时 production startup 尚未
  调用 raw-slot reader→materializer→composite owner→formal entry；后述 decision-hart orchestration
  已接通这条代码链，但 formal SoS image 仍未由 test BootGeneration 生成，因此仍不是运行时双
  dispatcher 或可启动证据。
- **Progress（2026-08-25，decision-hart raw boot orchestration）**：HiveBase 新增独立 formal
  build入口与唯一 typed orchestrator；整次QEMU attempt共用deadline，严格执行双control恢复与header
  认证、source预留、durable InFlight、selected payload分块读取/验证、request-aware quiesce、source
  seal/lease、kernel materialization、private composite owner和record-derived entry。错误只触发现有
  move-only backing/device/kernel owner的scrub/reclaim或quarantine，不伪造rollback receipt，也不进入
  `GuestContext/scenario/run_rotation/read_boot_mode`。静态 formal gate与RISC-V/no_std cross build覆盖该
  边界。SYSTEM boot workspace使用machine-local保留slot 0且不计作normal workspace；production默认
  仍只由assembler建立一个normal workspace，A/B workspace只属测试。
- **Progress（2026-08-25，separate formal C3 artifact）**：canonical test source同时由`packaging`
  host validator与feature-gated `boot-formal-c3`编译；其QEMU resource descriptor来自实际DTB，resource
  digest由D121共享算法复核，仓库只保存public test root，private signing key继续作为外部builder输入。
  `hivebase/formal-boot`以compile-time artifact边界移除legacy trap router和scenario入口，最终ELF门对
  `scenario/run_rotation/read_boot_mode/mode_*` symbols与VERIFY/NORMAL strings归零；默认`boot`不编译或
  回退到该test roster。
- **Progress（2026-08-25，protected C3 raw image builder）**：`packaging`新增
  `build-c3-raw-image`，直接消费上述同一typed source、canonical bundle与外部Ed25519 PKCS#8 DER
  private key；host与HiveBase共用machine-policy digest算法。builder严格对账manifest/bundle/key/
  slot容量，生成并回读验证slot A header/payload与初始canonical control record，slot B和第二control
  page保持invalid，全程no-clobber并在同目录durable publish。输出不含workspace topology；production
  默认一个normal workspace的事实仍由assembler后续事务建立，不能从A/B boot slot派生。完整raw
  image round-trip/拒绝覆盖测试已通过。本历史切片当时仍缺signed formal SoS bundle producer；
  2026-08-31 exact-six host闭包已取代该缺口，C3 QEMU production generation仍未验证。
- **Progress（2026-08-25，canonical BootBundle writer mechanism）**：`packaging`新增host-only
  authority-free writer，从调用方显式给出的generation sequence、typed root records、dependency
  indices与typed object bytes生成唯一little-endian tables、4096-byte payload alignment、8-byte
  object packing及domain-separated digests；完成后立即经shared parser回读并逐object重算。writer
  不规定wire未要求的语义object排序，不签名、不铸造generation/authority、不生成root/kernel fixture，
  也不包含workspace topology。raw-image测试已改为消费该writer，删除第二份手写bundle encoder。
  本历史切片当时尚未组装真实formal SoS kernel与SYSTEM root artifacts；该组装现已由
  2026-08-31 exact-six opaque assembly闭合。
- **Progress（2026-08-26，canonical root-object writers）**：`packaging`已补齐与
  `shared::boot_root`唯一decoder对偶的三类host-only writer：从显式typed输入生成
  `RootImagePlan`、`ExecutionContext`、`InitialHandlePlan`的唯一little-endian、zero-reserved wire，并在
  返回任何bytes前用shared decoder重新验证完整mapping/W^X/source packing/stack guard、SYSTEM identity与
  handle order/source-kind shape；mapping/handle count先按schema ceiling拒绝，不能以超大host allocation
  绕过。writer只序列化调用方已决定的role/workspace/package/grant事实，不选择BootServiceSet、不签名、
  不把测试fixture铸成authority。这些当时尚未完成的真实Native root producer、C3 SYSTEM
  artifacts、exact `BootRootPolicy`与signed host bundle已由2026-08-31 exact-six闭包取代；runtime可达性仍另行验收。
- **Progress（2026-08-26，closed-world Native root ELF producer）**：`packaging`已把formal kernel
  与BootServiceSet root共同的RV64 `ET_DYN`结构解析/page-template算法收敛为单一无authority
  host模块，并以显式admission policy分型：普通root固定`NoRelocations`，formal kernel只接受
  D126定义的canonical kernel-only self-relative表；两者都拒绝fixed-address、import、W+X、page alias及
  各自loader policy未定义的program header。LLD为无import PIE生成的只读metadata-only `PT_DYNAMIC`只接受exact
  无运行期行为tag集合。新增root producer从已选择的package digest、image object index与有界
  stack policy生成`RootImagePlan + RootImageBytes`，固定当前Kernel/Trap/Startup/Loader revisions、
  canonical source packing、独立双guard stack group与无TLS形态，并经shared decoder回读；root还要求
  exact non-executable `PT_GNU_STACK`。ABI预留只保留数值域/zero语义/revision入口，当前未知tag/header
  仍fail closed，不产生占位对象。该producer不选择root roster/workspace/grants、不签名，也尚未提供
  ScriptOS root custom target/真实SYSTEM service ELF；C3 `BootRootPolicy`、完整root artifacts与signed
  `BootBundleSpec`仍是后续闭环。
- **Progress（2026-08-26，root artifact host entry；2026-08-27收口）**：authority-free
  `build_root_elf_artifact` library仍显式消费已由trusted producer选定的exact package
  revision、ELF、bundle-local image object index、page-multiple stack和EntryContract，不选择包或root。对
  closed-world SYSTEM root，公开host入口现收窄为`build-system-root-artifact` CLI；它不再
  接受手工package/Entry/Ready digest，而是按shared中的exact root semantic contract和实际ELF
  bytes派生PackageRevision，并从实际Native build inputs另行生成signed provenance。plan/image仍使用
  no-clobber、逐文件durable写入；第二个输出
  失败回滚本次新建的第一个。两个路径不冒充跨文件原子publication，最终generation
  仍须由bundle producer联合摘要对账后发布。ABI预留纪律仍是当前zero/unknown/fail-closed；
  启用新语义必须提升revision并定义schema、owner、rights、digest与测试。
- **Decision（2026-08-30修正，C3/C4 root policy hard cut）**：C3 test generation的exact
  canonical root顺序只是
  `PM -> MM -> {block driver, virtio-rng driver} -> {raw-store, Entropy}`；direct edges为
  `MM<-PM`、`block<-MM`、`rng<-MM`、`raw-store<-block`、`Entropy<-rng`。
  Entropy Ready允许Unseeded。C3 raw-store只mount/recovery，authorized domain与put staging均为零；
  C3不建立normal workspace。该exact六根roster必须作为D125同一typed manifest的
  BootRootPolicy profile进入machine-policy digest与bundle producer，不能成为kernel常量、
  目录扫描结果或signed bundle自批权限。
  C4使用新machine generation，在六根后原子加入Package Store、Identity、Credential、
  bootstrap assembler，同时加入raw-store四domain/staging、`BootstrapPackageCatalog` digest和
  默认 normal workspace 的装配输入，形成exact十根profile。按 2026-09-07 的 D125/D128
  修正，C4 只做无用户准备，首次用户执行在 C5；不存在optional root、dummy role或C3/C4
  兼容分支。两个generation都按`root artifacts -> manifest/policy -> formal kernel ->
  bundle/signature/raw image`闭合，避免policy/hash自引用。
- **Decision（2026-08-31，exact-six generated source与host闭包）**：C3 profile的唯一持久源固定为
  仓库内受审阅的`machines/qemu-virt-m1-c3-exact-seven-profile.rs`。生成器只能消费按
  `PM/MM/block/rng/raw-store/Entropy`顺序构造的六个完整artifact并运行现有profile verifier，不能接收
  裸role/dependency/digest/profile列表；machine source直接include该文件并恢复唯一无参`manifest()`，
  删除调用方传入任意typed profile的过渡入口。object layout固定为每root四对象
  `plan/context/handle/image = 4*i+{0,1,2,3}`、kernel pair=`24/25`，flattened dependencies固定为
  `[0,1,1,2,3]`；plan内image index不得在bundle阶段重写。构建门按`六root ELF -> 生成并逐字节核对
  checked-in profile -> formal HiveBase/SoS -> formal kernel artifact -> 同一host进程重建root artifacts、
  组装并回读6/5/26 bundle -> 签名与raw image原子publish`执行。正式raw builder不再接受外部bundle
  path，不新增partial-bundle/cache/runtime parser；任一profile/kernel/object mismatch必须在读取boot私钥、
  创建临时image或写最终路径前失败。
- **Progress（2026-08-31，exact-six host闭包完成）**：上述接口漂移与外部bundle旁路已删除。
  仓库已有受审阅checked source，machine只公开无参`manifest()`/
  `kernel_bootstrap_policy()`；`C3BootBundleAssembly`只能由六个opaque artifacts与固定kernel pair
  构造，raw production API只接受该opaque assembly。builder在读boot key或创建输出前
  重验manifest/profile/bundle/header/generation/geometry/slot capacity，并以artifact内部派生的
  provenance key-id拒绝boot/provenance密钥角色混用；这些key-id不进bundle或manifest。
  后续formal coordinator构造`ManifestBootRootPolicy`时，`trust_policy_epoch`必须来自已认证
  private handoff并与machine `machine_policy_epoch`全等，不得使用detached provenance epoch
  或调用方自报值。
  raw与raw-store的共用`AtomicNewFile`已对相对输出显式同步`.`目录；hard-link后的
  directory sync失败只在`unlink(final)+rollback fsync`全部成功时返回确定回滚，
  否则返回typed `PublishIndeterminate`并要求隔离exact output path，不再伪造“输出必定不存在”。
  formal gate在formal HiveBase/SoS编译前逐字节核对profile source，并只在全部其他门
  通过后调用raw builder。当前环境缺外部boot signing key，所以完整key-backed脚本
  未运行；下一实现边界是formal-c3 production runtime对该generation的materialize/
  StartCommit与QEMU raw-slot证据，不再扩展host builder。
- **Debt（2026-08-31，stale temporary artifact分类）**：`AtomicNewFile::create`仍使用
  `<output>.<pid>.tmp`命名并把该临时文件的`AlreadyExists`映射为“最终输出已存在”。这不会覆盖
  或发布错误内容，但crash后残留或PID复用会让重试得到错误诊断。在进入可发布release
  tooling前改为不可猜测/不复用的同目录临时名，并以独立typed `TemporaryArtifactExists`
  报告；不在本C3 runtime关键路径上继续扩展host helper。
- **Progress（2026-08-24，root-plan pre-schema audit）**：持久 root 子格式落盘前发现并
  收口两个实现阻塞：BootServiceSet root 的执行主体必须是 typed
  `BootRoot(local BootGenerationId, RootRoleId)`，不能借保留 UserId；PM/MM 的初始 seal
  必须使用 `BootWired` pager mode，不能引用尚未启动的 MM/endpoint。对应
  LaunchAuthority scope 收窄为 exact role，boot stack/全部可达页完整 Wired 并进入
  bounded resident ledger；MM StartCommit 后先保持 `StartedNotReady`，typed handoff 与
  materializer retirement 在 MM Ready 的同一提交点完成。下一代码切片先使 lifecycle/
  MappingSet/StartFact 的 subject 与 pager 联合真实可表达，再固定三种子格式；禁止把
  旧 `root:bool` 或伪 PagerBinding 编进 v1。
- **Progress（2026-08-24，root-plan semantic gate，历史首版）**：当时 v1 的 `RootImagePlan`、
  `ExecutionContext`、`InitialHandlePlan` 已固定为 canonical little-endian 子格式并由
  `shared::boot_root` 唯一解析。root executable 在 slot 中是完成 eager relocation/RELRO/W^X
  的 Native RV64 load-ready page template，boot 路径不解析 ELF；全部 mapping/stack Wired，
  package/role 交叉绑定，磁盘只保存 symbolic grant intent。SoS `boot_generation` 在 outer
  authenticity/object digest 后再执行 exact PM StartPermit 集、endpoint provider/client 与
  StartAfter 祖先校验，并要求 `BootRootPolicy` 独立批准完整 root set/handle plan、loader、
  SYSTEM workspace 与 identity/charge profile，签名不被当作资源授权。成功只产生 borrowed
  `SemanticallyVerifiedBootBundle`；随后只把 provenance、root/DAG/object/package digest 与
  checked mapping/handle/resident/endpoint 最小需求归一化为不含 bytes/offset/handle 的
  `BootGenerationBlueprint`，供全量 capacity preflight 与 source 释放后的运行期审计使用；
  它不能在 reader 撤销后独立物化 root。新增 `BootGenerationMaterializationSource` 把
  blueprint 与 exact semantically-verified bytes 的 borrow 绑定，页复制/seal 完成并产生
  source-epoch-bound resident receipt 前必须保持 HiveBase read-only/DMA-quiesced source
  lease，禁止释放后按 disk offset 或 QEMU loader 二次取像。blueprint 本身不预留
  page-table/VA 或任何 authority。raw reader/source lease/selector、最终随机 placement 后的 resident/
  PTE/handle 全量 reservation、root materializer、local generation/object mint 与 PM-only
  atomic publication 尚未完成，因而 BOOT-1 仍为 `ACTIVE`。
- **Progress（2026-08-26，EntryContract/StartupData root-plan v2，历史状态）**：当时未激活的
  `RootImagePlan v1`由`SOSRIMG2`取代；2026-08-29的SystemSecret裁决又以v3/magic3取代v2，
  实现切片只保留v3 decoder。v2当时的header tail固定exact
  StartupData mapping/offset/bytes 与 headless `NoEnvironment`；root artifact builder 把 canonical
  `SOSSTRT1` StartupData 作为 signed RootImageBytes 中的独立 RO+NX sealed page。共享 authority-free
  decoder 固定 128-byte header、64KiB/256 argv ceilings、nonzero EntryContractId 与 EnvBlock reference
  schema；semantic verifier 在 seal 前解析 bytes。InitialLayoutSeal digest 已推进 v3 并绑定 startup
  ABI/range，StartCommit 重验 sealed mapping/PTE 后在首次 TrapFrame 原子发布 `a0/a1/a2`。初始
  capability 仍只存在于 fresh Process HandleTable；不增加 InitialHandleVector，静态 slot 首次
  generation 为 1，失败 staging 不得推进。该切片只闭合 entry input/发布事实，尚不声明真实
  SYSTEM root custom-target artifact、machine manifest、signed bundle/raw/QEMU generation 完成。
  BootRootPolicy image gate 同时接收已解析 StartupData header，必须批准每个 root 的 exact
  EntryContractId；该身份进入 blueprint，并把 `BootRootInput` digest 直接推进 v3，不依赖“nonzero
  即授权”或只靠 RootImageBytesDigest 的间接可审计性。
- **Progress（2026-08-27，ScriptOS Native Rust target/entry proof）**：formal SoS kernel 与
  Native VU 工件已收敛到唯一 `targets/scriptos-rv64.json`，原 kernel-specific 文件名直接删除；两者
  只由 linker/entry/offline admission 分型。新增无权威 `runtime-native`：唯一 `_start` 保留
  `sp/tp/a0..a2`、PC-relative 建立 `gp`，在调用应用入口前按 shared decoder 把 process-lifetime
  immutable range收束为 `StartupContext`，不创建 CRT stack、env shadow或handle vector。formal gate
  以普通 test PackageRevision `scriptos-native-contract-probe` 验证 Rust custom target产出zero-based、
  relocation-free、无INTERP/W+X的ET_DYN。probe不进入C3 root roster，也不冒充PM/MM等
  SYSTEM服务；root artifact builder的真实SYSTEM证据已由下一项PM工件取代，不再给probe
  手工填充package digest。
- **Progress（2026-08-27，首个真实SYSTEM root package/PM artifact）**：新的
  `scriptos-system-services` 与冻结的legacy `sos-services` 分离；第一个PM root只做有界
  BootServiceSet choreography。它验证exact EntryContract，发布`PM BootCoordinator ReadyContract
  v1`，使用fresh dense table中的ProcessSelf、root 1..5 StartPermit和BootMonotonicClock，按canonical
  root order等待`CommitEligible | Terminal`、StartCommit并Close observation。它不发布伪
  lifecycle Endpoint，不获得ambient HiveBase gateway，不接管workspace assembly，也不复用PID/
  Message/scenario runtime。pre-Ready失败走ReadyFailed，post-Ready失败只声明ProcessExit，等未来
  generation router执行PM-loss。

  `packaging` 新增closed-world SYSTEM root artifact所需的PackageRevision producer（不是Package Store
  runtime/codec）：2026-08-30的D92-B hard cut后，domain-separated BLAKE3 v2同时绑定raw ELF、
  Entry/Ready contract、Kernel/Trap/Startup/loader revisions与显式零canonical requirement count；当前
  root loader拒绝runtime import/relocation，不再接受exact dependency binding输入。role/index/generation/object ordinal/stack/grants仍属于
  deployment policy，不污染package identity。formal gate现从同一份实际构建参数生成PM ELF与
  revision/root plan/image，并检查ET_DYN、entry 0、RVC、无relocation/INTERP/W+X及legacy symbols/strings。
  该切片只形成第一个真实root artifact；exact六根C3集合未完成前，PM仍不进入
  `MachineGenerationManifest`/signed bundle/raw image，production legacy trap/router也不接线。下一实现
  对象为SYSTEM MM的私有registry import adapter。
- **Progress（2026-08-27，2026-08-30按D92-B修正PackageRevision/dependency分界）**：closed-world producer 已删除
  `NativeBuildContractDigest`对PackageRevision的污染；revision现只绑定raw ELF、canonical Native RV64
  semantic profile、Kernel/Trap/Startup/loader/Entry/Ready contract与canonical dependency requirements；
  当前SYSTEM root requirement set固定为空，exact provider binding归PackageInstance/AssemblyRevision。
  `BuildProvenanceAttestation v1.1`另以512-byte canonical detached对象绑定exact revision、source/compiler/
  target spec/Cargo/codegen/linker/environment/builder、trust-policy epoch与policy-selected Ed25519 key；shared
  parser/strict verifier、CLI三输出no-clobber rollback和formal PM/MM producer均已接线。identity corpus证明
  同bytes/同semantic contract/同requirements/不同provenance保持同revision但attestation不同；旧公式/decoder不存在。
  Package Store完整多attestation admission/revocation与供应链reconciliation仍按PKG-1边界实现。
- **Progress（2026-08-27，manifest-backed BootServiceSet policy mechanism）**：新增无权威
  `BootServiceSetPolicyProfile`，在构造时固定canonical root order/role/direct dependency、唯一PM/MM、
  四类object/package digest、EntryContract/ABI/SYSTEM context revisions、launch window及按exact
  `(InitialHandlePlanDigest, record index)`排列的deadline/publication profile。formal SoS的
  `ManifestBootRootPolicy`逐项exact-or-reject，并额外约束只有EndpointProvider可取得endpoint profile、
  只有HiveBaseGateway/BootMonotonicClock可取得machine-facet profile；完整signed intent仍只由canonical
  plan decoder验证，不在manifest复制。本历史切片当时profile尚未并入C3
  `MachineGenerationManifest`；2026-08-31 checked source已以exact六个真实SYSTEM service artifacts完成
  并入，不使用Native probe或虚构digest。
- **Progress（2026-08-27，boot driver Device intent/policy split）**：真实block/rng root产物的
  前置审计发现旧InitialHandlePlan无法表达Device需求，而C3 roster又没有可先于driver运行的通用
  resource service；生成只会报Ready的ELF会伪造可用服务。未投产的handle子格式已直接升级为
  `SOSIHPL2`、不保留v1 decoder，新增`Device` symbolic intent：disk只固定resource key、Device v1
  interface、exact rights/budget且禁止delegation，不携带PhysicalDeviceId/lease/address。D125
  `MachineDevicePolicyProfile`按exact plan digest/record index独立固定platform-resource digest、
  class/isolation/rights/activation revision并进入profile digest；SoS semantic proof exact-or-reject，
  每个boot-critical driver root最多一条Device。共享/SoS host tests已闭合shape、profile错挂、resource
  digest与rights漂移。该历史revision随后已由D127的`SOSIHPL3`直接取代，当前不存在v2 decoder。
  正式producer仍保持fail closed：下一切片必须让source关闭后的唯一
  BootGeneration owner联合Frozen inventory、private HiveBase gateway、DeviceAuthority、target
  BootStaged table与StartCommit完成lease/Device/handle/D90发布；不得回退为post-Ready activation、
  ambient gateway或固定MMIO。普通post-boot driver继续走resource-service activation。
- **Progress（2026-08-27，boot Device stable-object seam）**：对抗检查修正了“source closure绑定
  InitialHandleTableSnapshot、但Device只能closure后租用”的顺序矛盾。定稿为DeviceAuthority在closure前
  仅预留最终Device slot/generation，以无physical id/lease/binding且不可用的`BootReserved`状态进入
  BootStaged table并绑定snapshot；Frozen后private gateway新增read-only digest resolution，StartCommit
  将同一slot原地激活为Live，ObjectRef/grant/table identity均不变。HiveBase resolver只在resource
  operation floor已提交后工作，零/缺失/重复digest fail closed且不产生lease；kernel要求response回显
  exact digest并核对class/isolation/interface。当前host机制tests已覆盖reservation、snapshot bind、错配
  resolution、原地激活与未发布rollback的generation推进；统一gateway recovery及BootMaterializer/
  BootObjectRouter的后续接线见下面两个Progress项。
- **Progress（2026-08-27，boot Device exact-operation recovery）**：boot与post-boot activation现复用
  同一个可由本代持久resource-operation floor初始化的单调allocator；boot composite在首个有副作用的
  gateway调用前把operation与exact `PhysicalDeviceResolution`一起exact-idempotently绑定到
  `BootReserved`，恢复不能用新resolution改写旧attempt。gateway的reconciliation从永久全局
  bool收窄为exact pending operation：不同operation零调用拒绝，同一operation可重放幂等prepare/read/abort；
  `ProviderDead`保留reservation/operation并阻止Device slot回收，只有已确认无live lease或HiveBase对同一
  operation证明exact abort terminal时才能清除。host tests覆盖稳定ObjectRef跨歧义重试、不同operation
  拒绝、同operation+resolution恢复和resolution fact drift的exact abort。下一步仍是把reservation producer、table
  snapshot bind、Frozen后activation及D90 publication接入唯一BootMaterializer/BootObjectRouter。
- **Progress（2026-08-27，boot Device producer/start composite）**：typed materializer现在从semantic
  approval向唯一DeviceAuthority预留`BootReserved`对象，将exact ObjectRef/grant放入BootStaged table并
  反向绑定actual table snapshot；BootObjectRouter、整代rollback、PM child sweep都显式路由Device，不存在
  generic object fallback。source closure后的post-MM StartCommit在所有本地fallible preflight完成后才调用
  private gateway，精确激活同一slot，并在不可失败publication half先固定内部Process/D90 device reclaim
  obligation，再清除boot provenance、提交provider/facet/ledger与production Process/Thread。HS已成功但本地publication未完成时，Live
  record保留reservation并拒绝retain/release；相同StartPermit重试完成发布，Close/PM sweep不得抢先释放。
  reservation额外绑定boot attempt/physical slot generation/trust-policy epoch/interface id，并在lease前把
  generation/root/driver/context/table身份与ledger admission全等重查；恢复重试中的任何本地preflight漂移也
  返回reconciliation required，不得进入generic StartFailed cleanup。
  `BootDeviceAuthorityUnavailable`临时门与错误类型已删除，不保留兼容分支。该切片闭合的是新BootGeneration
  mechanism；legacy runtime仍不能构造这组authority，production切换继续受C3 test generation与C7原子
  cutover约束。
- **Progress（2026-08-27，typed Native trap client）**：`runtime-native`新增唯一无权威trap
  client；CapInvoke/WaitControl/CurrentExecution只接受`shared::kernel_abi` typed request，并在形成
  `a0..a7`前重新经同一decoder回读。返回值区分canonical KernelStatus、未知status和“失败但a1..a3
  非零”的边界破坏；不提供任意call number/register的raw helper。普通Native contract probe已实际
  链入Yield ecall，formal custom-target/ELF gate因而同时证明客户端寄存器桥可构建。该切片不新增
  BootRoot Ready或PM协议；这些必须先固定正式schema，不能从服务内联汇编旁路。
- **Progress（2026-08-27，StartPermit typed commit boundary）**：LaunchAuthority/StartPermit
  的三个 operation number 已从 kernel 私有常量上提为 `shared::kernel_abi` 的 ABI v4 唯一定义，
  不保留内核侧第二份公开编号。shared decoder 现在按 exact target type/op 先验证 Blocking、zero
  inline、有限 nonzero-epoch deadline、descriptor presence 与 control attachment count；lifecycle
  route 在读取 descriptor 或触发 terminal start failure 前再次验证同一 shape，并以同一
  kernel-owned `now` 拒绝旧 ClockEpoch/已过期调用。control count 与 descriptor count 不一致不再被
  忽略。`runtime-native`关闭公开的 generic CapInvoke/WaitControl/CurrentExecution constructor，新增
  typed `StartCommit`/`Close(StartPermit)` 与非权威 `StartCommitResult`；zero lifecycle epoch、zero
  commit sequence、dirty result word 一律视为 ABI 边界破坏。该切片只闭合 PM 所需提交调用面，尚未
  形成 PM service artifact 或 production boot router；后者仍必须由真实 BootGeneration/lifecycle/
  machine-facet composite 接线。
- **Progress（2026-08-27，BootServiceSet generic-route fail-closed）**：对抗审计发现公开
  StartPrepare 若接受 BootRoot scope 会绕过 all-root capacity/source/rollback transaction；普通
  lifecycle-only Stage/Commit/Close 若接受 boot issuer，又会分别绕过 signed InitialHandlePlan、
  BootGeneration DAG/readiness/producer 联合提交与整代失败传播。authority 层现按不可伪造
  `IssuerClass/PermitIssuer` 重复分流：StartPrepare 只接受 Assembler；Prepared BootServiceSet
  permit 在后三条普通入口一律无副作用
  `OperationDenied`，只允许 crate-private boot preflight/commit 进入后续唯一 production composite；
  不以 generic dispatcher 作为 C3 之前的桥。host test 固定拒绝后 caller handle、目标 draft/table
  逐字不变。Consumed 幂等观察与 post-commit observation close 不重演 generation mutation。
- **Progress（2026-08-27，post-MM root start identity）**：审计发现 PM/MM StartCommit composite
  仍从 `BootRootMaterializer` 的 move-only draft 取身份，而 MM Ready 联合提交按 D115 必须永久
  retire 并清空该 journal；若照此延伸，其余 root 将没有合法启动见证。当前先完成第一段收口：
  `BootRootStartPlan` 增加 resident receipt 已固定的 exact InitialHandleTable snapshot，PM/MM lifecycle
  preflight 改由 ledger plan 驱动，并逐字段重查 Process/Thread/StartPermit/LaunchAuthority/
  AddressSpace/context/role/lifecycle/layout seal/table；materializer 不再是 StartCommit identity authority。
  下一原子切片必须让 post-MM composite 从 exact BootStaged table 与 Endpoint/publication-permit/
  machine-facet authorities 自描述地形成 auxiliary plans，随后才接 production trap；不得延寿
  materializer journal或新增用户可见 BootControl handle。
- **Progress（2026-08-27，post-MM self-describing StartCommit composite）**：新增无持久状态的
  kernel-private post-MM root composite。ABI-facing admission 只接受 PM table 已解析的 exact
  StartPermit；ledger 反查 generation-local root，不接收 VU 自报 root index/generation。lifecycle
  preflight 现从 exact BootStaged table 保存完整 object sequence；provider Endpoint 与
  PublicationPermitArena 的 Prepared provider set、Clock/HiveBaseGateway 与 machine-facet Prepared
  root set 必须分别全等。成功联合提交 producer、ledger started/Terminal readiness 后才发布 Process/
  Thread；后置拒绝先 abort publication permits/BootStaged references并形成 D90 StartFailed，再整代
  Unhealthy。新增三-root host closed loop 证明 PM、MM、registry handoff/materializer Retired 后，第三
  root 仍可只凭 permit 启动并发布 Endpoint/Clock；重复提交由 ledger 拒绝。production trap/容量与
  PM D90 closure 仍是后续切片，不以 generic route 代替。
- **Progress（2026-08-27，post-MM BootServiceSet Close mechanism）**：新增 exact permit-only
  abandonment composite。ledger 反查尚未启动 root且不要求 DAG eligible；lifecycle 的 typed
  BootStaged abort token保存并在 commit重查完整 object sequence；Endpoint publication permits/
  machine facets 与 target table producer set 必须全等后，才可逆序 cleanup、解除 PM pin、提交
  D90 StartFailed，并把 generation 置 Unhealthy、所有尚未启动 permit 发布 Terminal。普通 Close
  仍拒绝 Prepared BootServiceSet permit；普通 D90 coordinator closure 也显式拒绝 boot child，
  不再依赖 source-table rollback 偶然失败。三-root host closed loop 已覆盖 MM handoff/materializer
  Retired 后 Close、Endpoint/facet 释放、StartFailed、Unhealthy 与 Terminal observation。formal
  trap 的 raw observation removal 仍待接线；PM-loss 不得循环调用单-root Close，以免错误首因覆盖
  PM TerminationFact。
- **Progress（2026-08-27，generation-wide PM-loss transaction）**：新增无持久 authority 的 PM
  退出 composite。ledger 从 exact started PM 派生 canonical unstarted-root set；lifecycle 对每个
  Prepared child 的 BootStaged cleanup、PM table `Published + CoordinatorPinned` observation、PM
  consumed StartPermit/LaunchAuthority/LaunchOperation/StartFact 与 WaitCore freeze 做全量 preflight，
  并拒绝混入 ordinary Prepared permit。producer set 仍要求 Endpoint publication permits、machine
  facets 与 target table 全等。commit 先撤 child producers并形成各自 D90 StartFailed，再提交 PM
  D90，最后由 ledger 原子发布 `PmLost`/Terminal；若 generation 已 Unhealthy则保留原 first-failure，
  只记录 PM exact termination。generic D90 现在对所有 BootServiceSet/BootRoot Live process无副作用
  `OperationDenied`，关闭“最后一个 child 终态后直接退出”的旁路。host closed loop 覆盖 Active 下
  child cleanup/Terminal wake/PmLost，以及 root failure 后 PM exit 不覆盖首因。production formal
  trap 仍缺真实 boot authority statics/router，接线前 BootRoot exit继续 fail closed。
- **Progress（2026-08-27，generation-aware started-root D90）**：补齐 generic BootRoot拒绝后的
  non-PM合法路径。ledger由 exact Process派生已启动 root-loss plan；lifecycle重查 consumed
  StartPermit/LaunchAuthority/LaunchOperation/StartFact，预检 ordinary coordinator child closure、
  WaitCore freeze与退出转换，并继续拒绝 BootServiceSet Prepared child。commit顺序为 ordinary child
  abort -> root D90 -> ledger RootLost/Terminal。ledger termination audit从单 first-root fact + PM fact
  收敛为 canonical per-root数组；Active首死决定 immutable unhealthy cause，already-Unhealthy后续死亡
  只追加 exact fact。相同 ExitOperation/cause/actor/status精确幂等，字段漂移拒绝；D90 freeze不冒充
  Endpoint/machine/mapping typed reclaim已完成。三-root closed loop覆盖 service首次 fault、MM随后退出
  不覆盖首因和 exact retry。production router/statics仍待 C3 接线。
- **Progress（2026-08-27，ordinary BootRoot ReadyFailed transaction）**：补齐普通 post-MM service
  的 typed 初始化失败闭环。Native ABI v4.1 `current_execution operation=4` 固定
  `status + nonzero failure_digest`，不复用 caller-reported ProcessExit reason；kernel从 current Live
  StartFact派生 root identity，并固定 `ProcessSelf + InitializationFailed`。联合事务先完成D90 freeze，
  再以同一TerminationFact提交ledger `RootReadyFailed`与所有未启动permit Terminal；generic RootLost
  明确拒绝InitializationFailed，raw failure receipt降为test-only。ready failure audit收敛为canonical
  per-root数组，exact重试返回同一事实，换digest/exit拒绝。PM child sweep与SYSTEM MM
  registry/materializer/handoff closure仍是不同后续事务；MM Ready前的generic RootLost也已硬拒绝，
  防止冻结进程却泄漏Armed handoff。production boot router未接线前ABI无副作用
  `UnsupportedOperation`，不增加兼容fallback。
- **Progress（2026-08-27，PM ReadyFailed logical transaction）**：对抗审计确认 PM 尚未 Ready 时
  SYSTEM MM 必然尚未启动，materializer仍是resident registry/layout journal唯一owner，因此 PM
  ReadyFailed不能伪装成post-MM PM-loss。新增materializer-only入口与
  `PmReadyFailurePending`：从exact Live StartFact固定`ProcessSelf + InitializationFailed`，一次预检/
  提交全部未启动child table、Endpoint permit、machine facet和MM的exact Prepared
  `BootMemoryHandoff`，先产生child StartFailed并退回handoff，再freeze PM并以同一failure receipt写
  `RootReadyFailed`/Terminal。generic PM-loss继续拒绝InitializationFailed；exact重试只接受相同
  exit/status/digest。当前完成的是逻辑失败线性化和唯一物理cleanup owner，尚未冒充完成PM live
  attachment、AddressSpace/resident/backing scrub或LaunchAuthority回收；这些必须从pending journal
  单调续跑到Retired后，production PM ReadyFailed router才可接线。
- **Decision correction（2026-08-27，SYSTEM MM initialization pending）**：SYSTEM MM已StartCommit但
  首次Ready前报告初始化失败时，不再终止BootGeneration。kernel从exact Live StartFact派生身份，只把
  structured stage/status/failure digest/BootMonotonic/有界重试摘要写入同一root ledger的latest diagnostic；状态保持
  `StartedNotReady/MMInitializationPending`，其余permit继续pending，MM Process、Armed handoff、
  import window、materializer registry与Endpoint均不改变。同一MM撤销自己的candidate import后，按
  BootServiceSet有界CPU/时间预算与退避重试；预算窗口耗尽只停止主动执行。MM真正D90/fault或HiveBase
  明确取消本代时，才由HiveBase授权generation teardown，kernel复用各authority的typed D90/IPC/VM/
  resident/Device/handoff closure；不在同一BootGeneration替换MM。
- **Progress（2026-08-27，MM initialization diagnostics mechanism）**：已删除被否决的
  `BootMemoryHandoff::Failed`、failure fact/release receipt、ledger MM `RootReadyFailed/Unhealthy`
  分支、materializer九个`MmReadyFailure*`阶段、`BootFailedGenerationCleanupReceipt`、duplicate
  cleanup driver及相应root-by-root测试。kernel-private composite现在只接受exact Live MM
  `PreparedBootRootReady`，从materializer重取唯一handoff并要求其仍为同一`Armed + StartFact`，时间
  只能由trusted `BootMonotonicSource`取得；ledger在原slot保存完整StartFact/handoff、latest
  stage/status/digest、首末时间和饱和计数。相同连续report精确幂等，不同report替换latest；整个过程
  不改BootGeneration health、Process、handoff、materializer或permit，且诊断存在时仍可走同一成功
  import/Ready事务并封存诊断。ordinary root/PM ReadyFailed、真正MM process loss、
  `TerminalRollback`机械删除态与各authority已有typed teardown原语只保留其通用职责。shared/runtime
  的MM-specific `a1.high32=stage` wire已固定；production failure-report router仍保持fail closed，待
  current-execution身份、trusted clock与有界boot diagnostic projection在同一composite接线后再开放。
- **Progress（2026-08-27，post-materializer launch identity correction）**：root resident receipt
  新增显式 LaunchOperationId，并与原有 exact LaunchAuthority 一起进入 root-set digest；ledger
  root-start plan携带二者，lifecycle要求当前 permit slot authority/operation全等，StartFact launch
  也必须匹配。此前只从 permit槽接受“某个同 role authority/operation”的间接信任已删除；
  LaunchOperation仍以各 root独立 LaunchAuthority为去重域，不误升为全局数字。无旧 receipt兼容。
- **Progress（2026-08-24，generation ledger mechanism）**：新增 typed
  `BootBundleSourceLeaseReceipt` 与单 generation `BootGenerationLedger`。materialization source
  已改为 non-Clone owned borrow，authenticity/source receipt 必须 exact attempt/slot/length/digest
  全等；短生命周期 `BootGenerationMaterialization<'source, 'ledger>` 独占 source borrow 与
  ledger mutation，resident receipt 后长期 ledger 不再携带 buffer lifetime。ledger 按
  `BlueprintDerived -> InventoryBound -> RootViewsUnpublished -> CapacityReserved ->
  RootReceiptsComplete -> SourceReleasePending -> RootsMaterialized -> PmHandoffSealed ->
  Active | Unhealthy` 单调推进；`RootViewsUnpublished -> RootViewsRollbackPending -> InventoryBound`
  是唯一尚未发布view的回滚支路，不能借`SourceReleasePending`表达view adoption或unpublished rollback。
  逐 root 回执绑定完整 runtime identity/
  context/layout/resident facts，PM handoff digest 绑定 exact PM table 与 non-PM permit set，
  StartCommit 预检 plan 绑定 prepared lifecycle epoch 与 ledger transition sequence；Ready 成功/
  失败分别消费 typed exact receipt，重试 exact 幂等；StartFailed 与 root death 只消费分别绑定
  prepared/start lifecycle epoch、AS、context 的 exact `TerminationFact` 并单调 unhealthy。
  ledger 保留已消费 source epoch 高水位，rollback 不允许旧 lease 重放；任何
  pre-publication abort 都要求 exact rollback/source-release receipt 并推进 local generation
  id。该切片只闭合账本/receipt/排序机制；capacity/materialization/rollback/Ready receipt
  producer 仍须由真实 lifecycle/MM/page/object authority composite 接线，特别是当前
  crate-private rollback constructor 不能证明生产 PTE/page 已清理。未接线前不得把 host
  fixture 当作启动完成证据。无权威 `layout-core` 已解决 boot 代码不能反向依赖 VU MM
  service crate 的层次问题；kernel-private `boot_layout` 已实现 exact generation/role/AS/
  layout-generation 域、approved 或显式 degraded entropy decision、placement-group 整组
  随机化、最大 alignment、相对 offset、双 guard 和 canonical placement digest，并重新校验
  source bytes digest/页分类计数。signed `InitialSpTopOffset` 只作为上界，machine policy
  固定非零 padding window，最终 16-byte-aligned `InitialSpOffset` 由同一 stream 选择；
  unavailable/retired entropy 不会被隐式转成 degraded。该输出只是 unpublished placement plan，不能构造 capacity/
  materialization receipt。真实 boot entropy producer、MemoryObject/MappingRecord/seal、
  resident backing/copy-zero/PTE composite 以及 MM Ready 联合提交时的 resident/layout accounting typed
  handoff 仍属于 root materializer 缺口，不能因为 placement 已存在就标记 BOOT-1 完成。
  lifecycle 已提供 production `abort_building_address_space`：先全量 preflight MappingRecord/PTE、
  resident attachment 与 ASID，再不可失败释放 leaf、resident 引用、页表根和 ASID并推进
  AddressSpace generation；seal 后状态仍只能走 D90。真实 `ResidentPageAuthority` 与初始
  PTE 发布之间的 prepared attach/copy-zero-seal composite 尚未接线，测试 lifecycle adapter
  不得充当该生产事务。
  已确认最终 bootstrap ownership：唯一 single-generation kernel-private
  `BootRootMaterializer` 在 MM Ready 前持有可移交 registry；M1 每个 RootImageMapping 恰好
  一个 MemoryObject、不跨 root 去重。exact 实施顺序固定为
  `joint capacity reservation -> per-mapping object/security-scope registry ->
  backing copy/zero/verify/seal -> resident prepare + MappingRecord/PTE -> rollback journal ->
  all-root receipt -> PM-first -> MM StartedNotReady -> BootMemoryHandoff import/commit ->
  materializer retirement + MM Ready`。handoff permit 只进入 exact MM sealed initial table；
  commit 同时转移 namespace high-water/layout/resident accounting并最后发布 Ready。任何阶段
  不得增加 kernel fallback registry、PM 代理、先 Ready 后补账或双 dispatcher。
- **Progress（2026-08-24，handoff intent 与 object 基数门）**：boot root v1 已加入 canonical
  `BootHandleSourceKind::BootMemoryHandoff=7` intent，所有非 slot 字段必须为零；SoS semantic
  gate 要求 bundle
  全局恰有一条、拒绝 PM/重复，并强制 machine `BootRootPolicy` 明确批准 exact MM role。
  blueprint 固定 `mm_root_index`，`memory_objects` 由 `mapping_records` 一对一导出；capacity
  receipt 从“非零即可”收紧为 exact equality，过量预留也不能冒充一对一对象 registry。
  该切片仍只声明 signed intent/容量下界，尚未铸造运行期 handoff permit、MemoryObject 或
  MM import receipt；不得把 schema 通过解释为 materializer/handoff 已完成。
- **Progress（2026-08-24，boot object-domain registry）**：kernel-private
  `BootRootMaterializer` 已加入单 generation、原地初始化的 object-domain registry。它只从
  持有 exact source lease 的 `BootGenerationMaterialization` 内部按 root index 取得 source，
  effect-free prepare 可以乱序，MemoryObject/MappingId/SecurityScope 的 commit 则严格按
  root index、mapping index 单调铸造。M1 对每条 RootImageMapping 恰好建立一个对象、每个
  root 一个独立 security scope，并固定 source slice/zero-fill、kind/share、workspace 与
  ChargeOwner；容量不足、跨 root layout、身份漂移和乱序 commit 均在产生对象前拒绝，
  pre-handoff abort 只提供整代逆序回滚。该模块刻意不能签发联合 capacity、resident、PTE、
  InitialLayoutSeal 或 handoff receipt；下一切片必须先把 HiveBase backing、真实
  `ResidentPageAuthority`、MappingRecord/VS PTE 与 lifecycle reservation 纳入同一 composite，
  不能把 object-domain complete 解释成 `RootsMaterialized`。
- **Progress（2026-08-25，boot resident/PTE 事务定稿）**：撤回“单 mapping range
  effect-free preflight 后立即逐页重新 prepare/commit”作为 production boot composite 的方案；
  duplicate ResidentPage 等对抗输入会使第二页在已发布第一条 attachment 后失效，这种路径
  不能靠 `expect` 冒充不可失败提交。最终 capacity 不增加 count authority，而是逐页真实占住
  lifecycle `PreparedMappingSlot`、resident `Reserved` slot、VM page-table path 和
  `PreparedLeafReservation`；跨 root/mapping 的后续 reservation 直接看见前序槽状态，因此天然
  累加并阻止普通分配偷走容量。全部 non-Copy token 原地保存在唯一
  `BootRootMaterializer` 的 fixed-capacity journal。resident 正式加入
  `Reserved -> Materializing -> Live`，只允许 trusted content gateway 的一次性 typed receipt
  证明 zero/copy/tail-zero/digest/write-window revoke；SealedImage 不得伪造 Private 或直接构造
  VerifiedImmutable。全代 commit 固定 resident attachment→leaf owner/ledger→PTE `V` last，
  全页完成后 MappingRecord 才 Prepared→Live；pre-publication abort 消费 exact reservation
  token 逆序恢复，RootsMaterialized 后 rollback 则先全量准备 exact unmap/release，再完成
  shootdown、resident release、scrub/recycle。当前只保留 `ResidentPageAuthority` 内 effect-free
  install 计划拆分作为机械原语；下一切片依次实现三域真实槽 reservation、typed content gate、
  materializer journal 与失败注入，不再保留单-range boot helper 或第二套兼容路径。
- **Progress（2026-08-25，真实 capacity journal）**：lifecycle canonical mapping slot、
  `ResidentPageAuthority::Reserved` 与 VM path/leaf-ledger 已成为三类真实 reservation；production
  boot 不再保留 slice immediate-map 入口。`BootRootMaterializer` 现以正式 profile 上限原地持有
  mapping/resident/leaf 三组 non-`Copy` token，并把 exact source-lease epoch、root/mapping/page
  ordinal、GVA 与 capacity 时使用的 placement digest 固定在同一代 journal。capacity commit 严格
  root/mapping/page canonical；任一 authority 中途拒绝后 materializer 进入 terminal failed phase，
  不能换槽重试，只能按 leaf→resident→mapping→object 逆序整代回滚。host 证据覆盖 page profile
  不足、第二个 root 中途 Resident slot 耗尽、失败后禁止重试、11 个已占页与 4 个 mapping token
  精确归还，以及 capacity/object 阶段 layout drift 拒绝。当前 journal 只闭合
  `CapacityReserved`；下一切片必须在同一数组中继续完成 object→MappingRecord 绑定、backing/content
  receipt、resident install + prepared PTE、全代发布和 live rollback，不能把 object registry complete
  或 capacity 回滚当作 `RootsMaterialized`。
- **Progress（2026-08-25，object→MappingRecord 绑定）**：object registry complete 后，
  materializer 由每个 exact BootMemoryObjectRecord 生成唯一 MappingRecord，固定 object/scope/
  workspace/charge、最终 R/W/X、alignment、双 guard 与 FullyMapped BootWired population。全批次先在
  lifecycle 中 effect-free 校验；planned overlap 只在同一 AddressSpace 内比较，不把不同 root 的
  相同 GVA 错当全局冲突。全部通过后才消费原 mapping-slot token 进入 RecordPrepared；此时
  MappingRecord 仍不进入正式 mapping set。abort 已能在撤销所有 leaf/resident capacity 后消费
  `PreparedInitialMapping`，且要求 prepared/live page count 都为零。下一切片从 backing/content
  gateway 开始，不能绕回调用方自报 ResidentPageSource。
- **Progress（2026-08-25，backing/content/install prepared）**：加入 kernel-private
  `BootResidentGateway` 契约；它是未来 authenticated HiveBase/content transport 的 trusted
  接口，不是已经接通的 production 服务。materializer 逐页派生 identity/workspace/object-page/
  final policy，请求 fresh backing，并在 resident preflight 前先把 external receipt 收进 journal；
  因 GPA alias 等拒绝的 receipt 仍能由 exact gateway abort 消费，不会遗失外部 effect。全部
  backing 进入正式 `Materializing` 后，gateway 才从仍受 source lease 保护的 exact root slice
  执行 copy/zero/digest/seal；VM leaf 先绑定 resolved page，resident 再消费一次性 content receipt
  进入 `OwnedInitialized`/`VerifiedImmutable`，随后 resident install 与 prepared PTE 一起入 journal，
  MappingRecord 只推进 prepared-page count，仍不发布 attachment/PTE `V`/Live record。scrub receipt
  改为 preflight 借用、commit 线性消费，回滚可按 Capacity/Acquired/Materializing/VM-bound/Live/
  InstallPrepared 各 phase 恢复；gateway 暂时失败时已清理计数与 digest 在 materializer 内单调累计，
  重入完成后的 receipt 仍覆盖整代。host 证据覆盖 sealed/private/zero 三类内容、duplicate GPA 的
  unbound-backing abort、12 页 InstallPrepared 逆序 scrub/recycle，以及第三次 scrub 失败、重试后
  仍报告完整 12 页/4 mapping/4 object。下一切片才允许执行 resident attachment→leaf owner/PTE V
  last→MappingRecord Live 的不可失败发布，并必须同时补全 live rollback；当前仍不是
  `RootsMaterialized`。
- **Progress（2026-08-25，published resident roots + live rollback）**：VM sparse leaf ledger 正式
  加入 Live→`Retiring`→Live/Removed 状态与 non-`Copy` `PreparedPageUnmap`；prepare 同时
  固定 root/VA/PTE 原文/ResidentPage generation/leaf slot，普通 unmap 也复用该 primitive，
  abort 不做 shootdown，commit 先撤 PTE/parent、完成 exact-hart closure，再归还 owner 与
  空页表路径。lifecycle 同时提供 exact canonical-slot `PreparedInitialMappingRemoval`，
  construction/removal 两种 reservation 双向互斥，整条 mapping 的全部 page-unmap 准备完
  才允许提交，最后一页撤下前 Live MappingRecord 不离开正式 set。materializer
  已以 journal 中的 exact `object_slot` 按 canonical 顺序完成 resident attachment→leaf owner/
  PTE `V` last→MappingRecord Live 发布，提交半段不再分配、查找或 prepare。live rollback
  先全代准备 mapping removal + PTE unmap + resident release，任一失败完整退回 Published；
  开始撤 PTE 后则单向进入 Detached，scrub 失败在 exact 页重入，不重建任何
  authority token。host 证据覆盖后续 root record 漂移时前缀预留全退、12 页全部
  detach 后第 3 次 scrub 失败以及重试后完整 12 页/4 mapping/4 object digest。
  当前边界只到 `PagesPublished`；下一切片是对每个 AddressSpace 建立 exact
  `InitialLayoutSeal`、联合 root materialization receipt 并关闭 source lease，完成前仍不是
  `RootsMaterialized`。
- **Progress（2026-08-25，generation-wide InitialLayoutSeal）**：materializer 已加入
  `PagesPublished -> LayoutsSealed` 整代 barrier。它先用 journal 的 exact MappingRecord 对全部
  Building AddressSpace 做 record/PTE 核对，再批量取得 lifecycle 的 effect-free
  `PreparedInitialLayoutSeal`，全批成功后才不可失败提交；MappingSetDigest 只由 lifecycle 重算，
  boot caller 无法自报。M1 seal 将 local BootGenerationId 绑定为 seal generation 与 root-scoped
  LaunchOperationId，将 authenticated bundle generation_sequence 绑定为 AssemblyRevision，并固定
  exact BootWired generation/role、layout generation 与 entropy quality。sealed rollback 先全批
  核对并撤 seal，再复用既有 mapping/PTE/resident live cleanup；prepare 失败会完整 abort removal
  prefix 并恢复所有 exact seal，PTE detach 后则保持单向清理。host 证据覆盖后 root MappingRecord
  漂移时 seal 零提交、修复后两 root 同时 sealed，以及 sealed rollback 遇第 3 次 scrub 失败后续跑
  到完整 12 页/4 mapping/4 object 回执。当前边界是 `LayoutsSealed`；下一切片必须把 actual
  Process/Thread/LaunchAuthority/StartPermit/InitialHandleTable draft 纳入同一 materializer journal，
  生成联合 root receipt 并消费 source lease，完成前仍不是 `RootsMaterialized`。
- **Progress（2026-08-25，boot identity/deadline policy projection）**：
  `PackageInstanceId` 已定稿为 `(ExecutionSubject, WorkspaceId)` 域内身份，不再要求机器全局
  唯一；materializer 在 canonical root lifecycle capacity 成功后，使用 actual reserved
  Process 与 signed SYSTEM workspace 铸造 generation-local package id，object/charge context
  不再接受调用方传入的伪 Process/任意 package。`BootRootPolicy` 同时必须为每个 root 返回
  非零相对 `launch_timeout_ticks`，该值进入 blueprint 与当时的 `BootRootInput v2` digest；后续 sealed
  draft gate 只能从 trusted BootMonotonic snapshot checked-add 出绝对 deadline。当前代码已闭合
  semantic projection 与真实 context 铸造，尚未提交 `BootReserved -> Prepared` lifecycle draft，
  因而仍不能声称 root receipt/StartPermit 已形成。
- **Progress（2026-08-25，sealed root lifecycle draft）**：在 `LayoutsSealed` 后以单一 trusted
  BootMonotonic snapshot 做全 root effect-free preflight，再一次性提交 exact
  `AddressSpace/Process/Thread/StartPermit/LaunchAuthority` draft；禁止 RawHandle、伪 caller
  table 和逐 root 可观察中间态。实现同时包含 prepublication handback：先恢复 sealed
  AS 并把 Process 送入 `StartFailed(address_space=None)`，再经正式 D90 finalize/关闭 idle
  authority，最后才允许 materializer page rollback。clock unavailable、absolute-deadline
  overflow 与任一 root lifecycle preflight 失败均为整代零修改；D90 已完成后的 retry 复用
  exact completion，不能重复回收。forward path 与 rollback path 已在同一 materializer journal
  闭合，当前正式边界为 `LaunchDraftsPrepared`，仍没有 InitialHandleTable snapshot、逐 root/
  联合 materialization receipt 或 source-release ack，因此仍不是 `RootsMaterialized`。
- **Goal（typed boot InitialHandle staging）**：从 signed `InitialHandlePlan` 和 actual
  object registry 产生各 object authority 的 typed reservation，全 root effect-free preflight
  后才把 reservation 线性移入各 draft 已占住的唯一 InitialHandleTable；不得经过 caller raw
  handle、PM 临时 table 或 generic grant。必须同时交付 staged handle 的逆序 abort/reclaim，形成
  非零 `HandleTableSnapshotId` 并把 exact snapshot 与 prepared lifecycle epoch 固定进后续 root
  materialization receipt。
- **Progress（2026-08-25，source-free BootStaged table mechanism）**：capability table 已加入
  kernel-private `BootStaged` 状态，明确不含伪 source slot/generation；typed producer token 只能在
  whole-root preflight 后进入目标 production table，普通 raw resolve/IPC/Close 不可见。
  lifecycle 已提供 boot-only prepare/commit/snapshot/abort gate，严格绑定 exact draft Process/
  StartPermit/LaunchAuthority budget；`HandleTableSnapshot v2` 覆盖 BootStaged object/grant/operation，
  零 snapshot 拒绝。rollback 必须先撤全部 BootStaged references 并把 staged budget 归零，之后
  launch handback/D90 才接受 quiescent table。host 证据覆盖无 source table staging、猜测 raw
  不可见、错误 count 零修改、exact abort release 与正式 publish。下一步仍需把 ProcessSelf、
  RootStartPermit、Endpoint pair、HiveBase facet、BootMonotonic 与 BootMemoryHandoff 各自的 typed
  producer 接到唯一 materializer journal；机制完成不等于 producer/receipt 闭环。
- **Progress（2026-08-25，BootMemoryHandoff 渐进绑定 authority）**：Native ABI v4.1 的
  `HandleType::BootMemoryHandoff=32` 已落到 generation-local 单槽线性对象：mint 先固定 exact
  generation/MM role/MM Process/prepared lifecycle epoch/registry snapshot，BootStaged 提交后再以
  exact target table 计算出的 `HandleTableSnapshotId` 推进为 Prepared；StartCommit 前的 arm plan
  明确不含 sequence，只有不可失败提交刚形成的完整 `StartFact` 能把它推进为 Armed，sequence
  只是该 fact 的一个字段。wrong/unarmed/stale generation/替换 StartFact 任一字段均 fail-closed，
  retain 与所有普通 meta/transfer
  路径拒绝；authority 保留 boot-generation high-water，release 后也不能为同一/旧 generation
  重铸替代 object。窄 `BootObjectRouter` 只把 tag 32 送到该 authority，其它 object 仍由已有 typed
  composite 解释。当前尚未把该 authority 接入完整 signed producer graph，也尚未实现 boot-only
  `StartCommit + handoff arm + ledger root-start` 联合提交，不能据此声称 MM 已 StartedNotReady。
- **Progress（2026-08-25，semantic grant approval proof 定稿）**：`InitialHandlePlan` 已明确
  是 assembler 生成的 exact 系统计划，不是运行时可降级协商的请求。受保护 source transaction
  内的 `SemanticallyVerifiedBootBundle` 为每条完整 `InitialHandleIntent` 保存 machine-approved
  grant template；machine policy 以 `trust_policy_epoch`、root index/role、handle index、
  plan digest、`grant_policy_revision`、target/source/interface 完整 intent、rights、operation
  budget、delegation depth 为完整 request，返回非零有限 relative BootMonotonic window。
  与 materialization source 合成的短期 approval 另绑定 exact boot attempt、physical slot
  generation 与 source lease epoch。该 template 只存活于短验证
  事务；实际 object authority 最终绑定 exact ObjectRef/current RevocationStamp，形成
  `GrantCeiling`，再由 `InitialGrantDigest`/root receipt 接替，不能变成长久 receipt、ledger
  状态或 capability。
  exact-or-reject 是正式不变量：rights、budget、depth 必须逐字段被 machine policy 完整批准，
  不允许 staging/StartCommit 静默缩权、截断预算、降低深度或改换 resource/interface；
  `allows_handle_plan`、bundle 签名或 role allowlist 不足以铸造 handle。materializer 禁止重新
  求值可变 policy，避免 TOCTOU；它只使用固定 template 和一次 trusted clock snapshot，
  对每条 relative window checked-add 生成 absolute deadline。zero/infinite window、epoch
  漂移、overflow、intent/template 不等均导致整代零修改失败并要求 assembler 重生成；
  RootStartPermit/BootMemoryHandoff 即使 wire rights/budget/depth 为零仍须有限 deadline。
  semantic proof 已由下述 typed producer composite 消费；剩余工作是 machine facets、
  StartCommit composite 与 receipts。
- **Progress（2026-08-25，generation-local deadline projection）**：materializer 现在保存并
  exact 重查 source lease 的 boot attempt、physical slot generation 与 epoch，不再只按相同
  bundle/epoch 接受 transaction。`LayoutsSealed -> LaunchDraftsPrepared` 的同一次 trusted
  BootMonotonic snapshot 会在首个 lifecycle mutation 前预计算全 root LaunchAuthority 与全部
  initial-handle absolute deadline；任一 handle checked-add overflow 保持所有 AddressSpace 为
  `InitialLayoutSealed`。每槽 deadline 只存在 materializer 短期 journal，后续 producer 不得重采
  时钟。下述 typed producer composite 已把这些 deadline 与 actual ObjectRef/current
  RevocationStamp 合成为 `GrantCeiling`。
- **Progress（2026-08-25，typed producer composite）**：唯一 materializer journal 现在先创建完整
  provider Endpoint/publication-permit graph，再按 canonical `(root_index,handle_index)` 产生
  ProcessSelf、RootStartPermit、共享 provider/client Endpoint 与 generation-local BootMemoryHandoff。
  target tables 在全 root effect-free preflight 前保持为空；成功后一次提交 BootStaged sets、记录
  actual 非零 `HandleTableSnapshotId` 并把 MM handoff 绑定到其 exact snapshot。失败路径先预检所有
  table/permit/lifecycle observation，再按 permit 与 handles 的严格逆序回收；同代不可重试，随后才
  放行既有 page/layout/launch handback。host 证据覆盖同一 Endpoint ObjectRef、unpublished 状态、
  publication permit、两张非零 snapshot、handoff Prepared，以及 staging 后整代逆序回滚；另覆盖
  publication-permit capacity failure 不遗留 Endpoint/WaitSource/handle。
- **Progress（2026-08-25，machine-facet producers）**：semantic proof 已为 exact
  HiveBaseGateway/BootMonotonicClock request 冻结非零 operation-set/facet-policy profile；唯一
  `BootMachineFacetAuthority` 再将其绑定到 BootGeneration、bundle、boot attempt/physical slot/
  source lease、root role/index、actual Process/LifecycleEpoch、plan/handle index、interface 与同一次
  ClockEpoch。gateway 与 clock
  分别使用 `HandleType::HiveBaseGateway`/`Clock` 和独立 revocation domain，不映射 Endpoint 或
  well-known object；每 intent 一个 root-bound、non-retainable view。typed producer composite 已把
  两类 view 纳入 canonical staging 与 exact reverse rollback，host 证据覆盖异型对象、不同撤销域、
  malformed binding 零修改、retain 拒绝以及 table abort 后 stale generation。PM-first production
  composite 已在 exact StartFact 形成后、首 Thread Ready 前把 PM 所持 view 从 Prepared 激活，
  binding/lifecycle/table 任一漂移均在 mutation 前拒绝；其它 root 复用同一 activation primitive。
- **Progress（2026-08-25，首个 typed producer）**：materializer 已把 exact semantic approval、
  预计算 deadline、signed rights/budget/depth、actual registry receipt 与 MM root draft 交给专属
  `BootMemoryHandoffAuthority`，由其唯一 mint/current-revocation 路径形成
  `GrantCeiling -> PreparedBootInitialHandle`。未 staging token 现在可以线性交回原 authority；
  handoff 归还后推进 object generation，且同一 BootGeneration 不可重铸。后续 composite 已接入
  Process/StartPermit、Endpoint graph 与 machine facets；所有 source kind 均无 generic fallback。
- **Decision（2026-08-25，lifecycle observation authority）**：`ProcessSelf` 固定为目标 root
  自己的 exact Process observation，stamp 绑定 Process generation/LifecycleEpoch，释放不控制
  Process 寿命。`RootStartPermit` 在 lifecycle 内采用
  `BootUnissued -> BootReserved(exact PM Process) -> BootPublished(exact PM Process)` 线性观察
  状态；其 stamp 绑定 source permit 的 LaunchAuthority generation/current revocation epoch。
  producer/prepublication rollback 只把 Reserved 退回 Unissued，随后整代 handback 才终止 draft；
  PM table 发布后最后 observation 丢失才必须 terminal-abort 未提交 root。实现不得用一个普通
  no-op `ObjectAccess::release` 同时解释这两个阶段。typed producer 与 exact reverse rollback 已
  接入；PM-first StartCommit 现于 RawHandle 发布前把整组 non-PM observations 原子推进为
  `BootPublished(owner=PM)` 并 coordinator-pin，失败则在任何发布前退回 Unissued。
- **Decision（2026-08-25，boot Endpoint graph）**：每个 generation-local `resource_key` 只创建
  一个 unpublished Endpoint；provider intent 消费首 reference，client intents 对同一 ObjectRef
  逐项 retain，失败时严格逆序 release。signed `resource_units` 是 per-object runtime FIFO ceiling，
  不得只做 capacity hint。Endpoint revocation stamp 由 authority 从 actual generation 铸造；
  publication 的 provider/package/workspace 从 exact draft 派生，interface 来自 provider intent，
  operation-set/invocation-policy/trampoline 由 machine policy 对完整 request 返回并冻结在 semantic
  proof。root materialization 只构造 Unpublished graph；provider StartCommit composite 才执行
  effect-free publication preflight 和不可失败 publish。PM-first composite 已接入该 gate：Endpoint
  publication 在 PM Process/首 Thread 可调度前提交；后续 root 沿用同一 provider-scoped primitive。
- **Progress（2026-08-25，boot publication authority）**：现有 `PublicationPermitArena` 已增加
  BootServiceSet 密封路径：它直接从 move-only unpublished lifecycle draft 派生 exact Process、
  package、workspace 与 BootGeneration issuer，不构造 synthetic Live caller；machine profile、actual
  Endpoint 与 provider 被一次性 permit 持有。prepublication abort 必须按 exact permit generation/
  Endpoint/provider 回收并推进 generation。canonical Endpoint graph producer 已创建并持有这些
  permit，graph/staging 失败时与 Endpoint references 一起严格逆序撤销。
- **Progress（2026-08-25，source-release 线性化纠正）**：ledger 不再在最后一份逐 root
  receipt 入账时提前标记 `RootsMaterialized`。正式顺序固定为
  `CapacityReserved -> RootReceiptsComplete -> SourceReleasePending -> RootsMaterialized`：
  联合 resident receipt 持久化并消费 Rust source borrow 后只进入 pending；HiveBase 必须按 exact
  `(generation, source epoch, bundle digest, root-set digest)` 持久幂等撤销 lease，SoS 收到同时
  绑定 boot attempt/physical slot generation 的 release receipt以及同一generation的
  `InventoryFrozenReceipt` 后才允许进入 `RootsMaterialized`；PM handoff还要再次重查该Frozen事实。
  ledger 可在 pending 状态恢复同一联合回执；错误 ack 零修改，
  exact ack 重放幂等。下一切片的真实 materializer bridge 必须逐页核对 actual live facts、拒绝
  零 InitialHandleTable snapshot，并产生这些回执；手工 fixture 仍不能冒充生产闭环。
- **Progress（2026-08-25，actual resident receipt/source closure bridge）**：唯一
  `BootRootMaterializer` 现在会在 `InitialHandlesStaged` 后重查完整 object registry、每条 live
  MappingRecord、每页 canonical identity/ResidentPage/GPA authority fact、backing/content operation、
  content digest/policy/seal epoch、最终 placement/InitialLayoutSeal、actual Process/Thread/AS/
  LaunchAuthority/StartPermit/BoundExecutionContext/LifecycleEpoch 与非零 InitialHandleTable snapshot；
  全部通过后才在 `BootGenerationMaterialization` 的独占 borrow 内原子登记 capacity/root/joint
  receipts 并消费 source borrow，失败不留下 ledger 前缀。capacity receipt 已删除无法由现有
  authority 证明的 page-table-page/audit 常量：VM path 由 exact leaf reservation 证明，持久 audit
  capacity 留给 AUDIT-1。HiveBase 正常 release 只能经 private gateway，失败保持可恢复 pending；
  generation rollback 则必须先完成 materializer scrub/D90/reclaim，以 actual cleanup receipt
  铸造 `BootGenerationRollbackReceipt`，再取得独立、绑定 rollback digest 的持久 source rollback
  receipt，二者核对后才清 ledger。host 证据覆盖 bridge 幂等、source-release 失败/错误 ack、
  rollback gateway 失败后 pending 不丢失及 exact 重试。不得再保留手工 production receipt producer
  或 raw ack 路径。
- **Progress（2026-08-25，PM-first source-less StartCommit composite）**：boot StartCommit 不再借用
  普通 StartStageHandles 的 source-table transaction；lifecycle 直接对 exact root BootStaged table
  重查 authority deadline/ABI、InitialLayoutSeal/PTE、production reservation、每条 typed grant/current
  revocation 与 canonical InitialGrantDigest。ledger 的 PM table snapshot 还与 PM root materialization
  receipt 全等绑定，不能只报 nonzero digest。成功提交依次执行 PM child-permit
  `BootReserved -> BootPublished + CoordinatorPinned`、整表 RawHandle publication、StartFact/AS/permit、
  provider Endpoint publication、machine-facet activation、`PmHandoffSealed -> Active`、Process Live，
  并把 initial Thread Ready/真实 scheduler enqueue 保持为最后一个外部可见 mutation。普通
  StartCommit 同步改为 Process Live 先于 Thread Ready，消除 ready queue 指向 Reserved Process 的
  窗口。PM 任一 preflight 失败时，先全量准备 table/permit/lifecycle cleanup，再不可失败撤销
  provider publication permits、逆序归还 BootStaged references、发布 D90 StartFailed fact，并从
  `RootsMaterialized` 直接进入 Unhealthy；不伪造从未发生的 PM handoff、endpoint、facet、StartFact
  或 started bit。host 证据同时覆盖成功顺序与 deadline terminal failure。
- **Decision（2026-08-25，non-PM/MM StartCommit gate）**：普通 BootRoot Ready 只能由 exact Live
  StartFact 派生，调用者不得自报 root/process/sequence；它必须全等重查 role/context/AS/lifecycle/
  InitialLayoutSeal/start sequence，并硬拒绝 SYSTEM MM。MM Ready 只属于后续 handoff ownership
  transfer。MM StartCommit 先以 ledger Active + exact PM coordinator + direct Ready dependency mask
  作为无副作用 admission；只有该门通过后，lifecycle/PM pinned permit/BootStaged table、唯一
  Prepared handoff、Endpoint/facet 与 ledger 才进入同一 all-preflight/infallible-commit transaction。
  成功时 Armed handoff与 root-start ledger 均先于 Process Live/Thread Ready；失败时逆序回收 typed
  table、解除 PM permit pin并用 D90 StartFailed 单调置 generation Unhealthy。禁止 raw Ready receipt
  producer、MM 走普通 Ready、依赖未满足即 terminal-abort，或在 MM StartCommit 时提前消费
  materializer/发布 MM Ready。
- **Progress（2026-08-25，SYSTEM MM StartedNotReady）**：ordinary BootRoot Ready 已收束为从
  kernel-owned StartFact 派生的入口，重查 exact role/context/AS/lifecycle/InitialLayoutSeal/start
  sequence，raw receipt constructor 只留 test build，并硬拒绝 MM。MM StartCommit production
  composite 已先执行 ledger Active/coordinator/DAG Ready admission，再联合 preflight lifecycle、
  PM table 中唯一 pinned permit、MM BootStaged grants、Prepared BootMemoryHandoff、provider
  Endpoint、machine facets 与 ledger sequence；不可失败提交先发布 table/StartFact、Armed handoff/
  auxiliary authorities/started bit，再发布 Process Live，Thread Ready 最后。lifecycle draft validator
  同步修复了旧的矛盾约束：只接受 `None + Unissued/Reserved` 或
  `Some(owner) + Published(owner)`，不再把合法 PM-owned permit 误判 stale。host 证据覆盖 dependency
  未 Ready 时 MM/hand-off 零修改、PM typed Ready 后成功 Armed，以及 deadline 漂移时 handoff
  release、PM permit unpin、MM D90 StartFailed 和 generation Unhealthy。下一切片只处理 MM 私有
  import receipt + handoff consume + materializer ownership transfer/retirement + MM Ready 的第二线性化点；
  下列 progress 记录该线性化点的实现。正式 boot orchestrator/current-execution trap route 仍随 C3
  production entry 接线，但不得因此恢复 raw Ready receipt 或第二条 non-PM StartCommit 路径。
- **Decision（2026-08-25，MM boot import trust boundary）**：MM import 不新增 ABI
  `HandleType` 或可序列化 receipt。kernel-private `BootMemoryImportGateway` 以实现关联的 move-only
  prepared receipt 承载 SYSTEM MM 私有 staging；kernel 只给出 canonical borrowed snapshot，
  handoff authority 从 exact Armed object/StartFact/table/registry/transfer/ready contract 派生 import
  operation digest，MM 不得自报或选择 identity。materializer/handoff/ledger 的全部 preflight 必须
  先完成，gateway `prepare_import` 是关闭window前最后一个可失败点；其成功后先执行exact window
  close/fence，再允许HiveBase scrub/revoke的exact-idempotent重试。全部scrub receipts消费后按
  `MM registry commit -> materializer Retired -> handoff Committed -> ledger fact -> MM Ready`
  不可失败提交。prepare失败三方零修改且staging已撤销；关闭后scrub失败则保持window不可重开、MM
  NotReady的安全中间态。Retired materializer永久拒绝查询、
  rollback、重导出与再次 import。提交重试只能等值观测 handoff/ledger committed fact，不能重跑
  import 或重铸同代 handoff；33–63 boot/system ABI tag 继续保留，不为内部 plan/receipt 消耗。
- **Progress（2026-08-25，SYSTEM MM boot registry handoff）**：kernel-private
  `BootMemoryImportGateway` 与唯一 materializer composite 已形成 host closed loop。materializer 逐项
  核对完整 root lifecycle/context/layout/table、registry namespace high-water、每个 MemoryObject/
  MappingRecord/AddressSpace 和每页 resident/content/seal/accounting fact，形成 transfer digest；
  handoff authority 绑定完整 `StartFact` 并派生 import operation digest，ledger 再对 exact MM root
  receipt/StartFact/ABI/sequence 做独立 preflight。gateway prepare是关闭window前最后一个可失败点；
  失败证据覆盖staging自撤销、三方零修改与MM not Ready。目标成功路径还必须先关闭temporary import
  window并完成exact fence，再完成可重试的HiveBase scrub/revoke与全批resident recycle，之后依次commit
  MM registry、原地清除materializer全部typed shadow journal并Retired、
  永久提交one-shot handoff、保存ledger fact/digest，最后发布MM Ready；ordinary Ready仍拒绝MM，
  Committed handoff与Retired materializer均不可重放。
  当前边界是 production kernel primitive + exhaustive fixture adapter；SYSTEM MM 的真实私有 registry
  adapter 与 current-execution trap wiring 仍属于 C3，不能把 host fixture 计作服务接线完成。
- **Decision（2026-08-27，MM bootstrap import window）**：保留canonical stream schema、encoder、
  authority-free verifier与transfer digest，但transport改为handoff-owned、bounded、sealed、exact-MM-only
  `RO+NX` temporary mapping。`BootMemoryHandoff`只保留`ImportWindowDescribe(1)`，返回system-selected
  GVA/exact bytes/schema；MM直接顺序解析window并构造final private registry，不再逐三个word trap读取。
  window不进入被导入registry的语义集合，却必须进入boot PTE/resident/source closure；MM bootstrap固定在
  decision hart，Ready composite或authorized teardown在释放source/materializer前关闭mapping并完成fence。
- **Progress（2026-08-27，MM bootstrap wire/window consumer cutover）**：Native ABI、shared decoder、
  runtime typed wrapper与SYSTEM MM artifact已直接切到唯一`ImportWindowDescribe(1)`；旧
  `SnapshotDescribe/SnapshotRead` operation 2、kernel per-chunk read seam、三-word collector与
  286,736-byte serialized staging BSS已删除，不保留decoder/fallback。该历史v3阶段的closed-world ceiling由
  `24 + 16*(3+16) + 128*(3+52) + 1024*(3+24)`唯一计算为35,016 words / 280,128 bytes，
  只作为window/parser profile边界。MM现在只借用kernel描述的page-aligned exact window，先检查
  profile byte ceiling/schema/range再运行canonical stream verifier；不得拿借用view发布Ready。MM failure wire已
  同步实现`a1.high32=MmInitializationFailureStage`与defined non-Success `KernelStatus`校验；production
  router仍无副作用fail closed，不回落到ordinary terminal ReadyFailed。
- **Debt baseline（2026-08-27，sealed import window authority；由后续progress持续收缩）**：sealed transport、
  pre-seal binding、system-selected layout reservation、RO+NX PTE、partial-build rollback与Ready close/scrub
  已进入kernel authority闭环。剩余生产债务收束为：`BootMemoryHandoff` cap/current-execution dispatch、SYSTEM MM
  production registry adapter与Ready/failure route、machine/HiveBase gateway wiring、MM在StartedNotReady期间
  D90/代级放弃时把Armed/Closing window纳入同一terminal composite，以及当时未完成的
  root production owner/wiring。本记录中“十根”的旧估算已被2026-08-30的C3 exact六根hard cut取代。完成前
  production router继续fail closed；host fixture不得冒充服务接线。
- **Progress（2026-08-27，production boot subgraph/Describe）**：既有
  `BootRootMaterializer + BootMemoryHandoffAuthority + import-window journal`已经作为一个 opaque、原地初始化的
  boot 子状态纳入唯一`ProductionRuntimeAuthority`；该封装不新增authority，也不暴露whole-owner、raw token
  或第二份registry。formal `BootMemoryHandoff::ImportWindowDescribe` route已经联合Active ledger、current Live
  MM StartFact、Process-local exact type-32 grant/revocation与materializer的MmStarted/registry/Armed/window
  全等复核，按current BootMonotonic snapshot检查有限grant，成功只返回GVA/exact bytes/schema。当前旧启动路径
  不会合成或初始化该子状态，所以该operation在真实BootGeneration producer接入前保持`WrongState`；这不是
  兼容旁路。production HiveBase scrub gateway、resident authority和MM private-registry adapter进入同一闭包
  以前，`BootRootReady`与MM initialization diagnostics继续无副作用拒绝；不得以fixture、synthetic
  materializer、Describe成功或ordinary Ready helper作阶段桥。
- **Architecture correction（2026-08-27，production MM Ready adapter/retry）**：SYSTEM MM最终
  private registry在独立VU地址空间内，kernel不得跨地址空间取得Rust引用、写其phase或复制第二份registry。
  exact current MM的`BootRootReady`是trusted/fail-stop Candidate声明；kernel-private import adapter只把它与
  authority-derived late facts绑定为move-only plan，`commit_import`提交的是所有权事实而不是用户内存写。
  MM在成功返回后发布本地Active latch，之前到达的runtime请求只能排队/重试。lost-success重试必须由outer
  router在进入Retired materializer前，从live MM table唯一type-32/type-20 object、完整StartFact、Committed
  handoff、Active control与ledger双摘要/ready-contract做等值观察，返回零新wake；不得重跑gateway、scrub或
  materializer composite，也不能因首次grant deadline已经过去而否定已提交历史。
- **Progress（2026-08-27，committed MM Ready observation）**：上述lost-success分流已进入
  production `current_execution` route。实现从current MM live table去重解析type-32/type-20 object，随后以
  handoff、MemoryControl与ledger三方保存的完整StartFact/registry/import/ready facts做只读全等观察；精确重试
  返回原health且接口不持有WaitCore，因而不能产生第二批wake。Armed/未初始化状态仍映射到无副作用
  `UnsupportedOperation`，不会在真实HiveBase/resident/MM adapter闭合前开放首次Ready。
- **Next gate（production MM Ready owners）**：先把唯一`ResidentPageAuthority`作为
  `ProductionRuntimeAuthority`长期字段接入，并以不依赖随机性的boot-bound integrity domain初始化；其安全
  边界仍是private constructor + generational authority lookup，随机数不能成为本地handle安全前提。随后实现
  formal boot-workspace owner上的真实HiveBase backing/content/scrub gateway facet与有界operation ledger，最后
  接无registry镜像的MM Candidate adapter及上述exact retry分流。三者与opaque boot子状态、ledger/lifecycle/
  waits/MemoryControl必须在一个Ready调用期闭包内；任何fixture receipt、固定GPA、legacy workspace allocator或
  只实现success path的gateway均不得开启production `BootRootReady`。
- **Resident owner initialization contract（2026-08-27；2026-08-28物理初始化修正）**：每个 boot
  artifact 的唯一 runtime init 只原地发布未初始化storage；首个
  authenticated BootGeneration以kernel binding/bundle/boot attempt/physical slot/source epoch/trust epoch/
  generation sequence及kernel generation派生公开可复算但domain-separated的integrity key，在同一初始化门中
  先完成materializer初始化所需的effect-free transaction/static-ceiling校验，再原地构造materializer与唯一resident arena并最后发布标记。
  M1 profile固定1024 resident slots、每页16 exact attachments，同时受1024 global VM leaf ceiling约束；均不进
  ABI。owner跨Ready长期存活；未来同一kernel incarnation的generation重建必须复用它，禁止live状态rekey、
  第二arena或legacy常量初始化。
- **Progress（2026-08-27，production resident owner storage）**：唯一长期resident arena已作为
  `ProductionRuntimeAuthority`同级字段接入，artifact init只写uninitialized wrapper；materializer初始化API已改为
  同时接收该storage，从authenticated transaction事实派生integrity domain，先完成全部可失败初始化校验，再
  原地写1024×16 profile并最后发布两个marker。resident handle内部字段已从MAC/authenticator旧命名统一为
  integrity tag；host 405 tests、RISC-V cross/ELF/debt门通过，production kernel `.bss`为4,808,752 bytes，
  仍在现有32MiB guest image region内。正式BootGeneration producer尚未调用该初始化门，真实HiveBase gateway
  也尚未实现，因此首次`BootRootReady`继续fail closed。
- **Architecture gate（2026-08-27，formal resident gateway）**：gateway定稿为现有formal
  boot-workspace owner的`SBH1::ResidentExchange`函数面，不新增authority、普通SBI或第二extension。M1在进入
  SoS前从D121取得两个typed 2MiB extents，清零并在source/control同一private G-stage branch中发布连续4MiB
  resident arena；whole extents与kernel incarnation同寿命，1024个4KiB slot按exact operation细分，HPA永不
  交给SoS。control backing的第二个4KiB page作为唯一`U=0,RW,NX` scratch数据面，HiveBase经HS mapping完成
  copy/zero/digest/seal并在响应前擦除scratch。per-slot ledger区分semantic/transport，支持Acquire/Initialize/
  Seal/Scrub/AbortAcquire完全等值重试与terminal tombstone；content失败保留原backing，scrub必须晚于VS PTE/
  all-hart fence/attachment closure。generation admission必须按actual schema size联合证明`semantic pages +
  transport pages <= 1024`及同一global leaf ceiling；1024 semantic codec records不是额外物理额度。实现顺序固定为：shared authority-free codec与host state model → D121
  resident extent owner/private G-stage预发布 → HiveBase bounded operation ledger与SBH1 dispatch → SoS production
  adapter/materializer接线 → MM Candidate/Ready联合闭包。不得用固定HPA、HPA=GPA、control mailbox重映射、
  per-page legacy allocator、fixture receipt或只含success path的adapter缩短路径。
- **Progress（2026-08-27，resident/transport联合admission）**：production materializer初始化现在先按
  authenticated blueprint的actual root/object/semantic-page counts重算canonical stream pages，并在任何
  materializer/resident marker发布前证明semantic与transport合计同时落入1024 resident slot和1024 VM leaf
  ceilings。最大schema形态下959+65通过、960+65拒绝；运行中晚失败不再承担这项静态容量发现。
- **Progress（2026-08-27，resident gateway wire v1）**：`shared`已增加独立4096-byte authority-free
  `BootResidentGatewayPage` codec，并把`SBH1::ResidentExchange=1`与handoff function 0分流。v1严格编码
  semantic/transport identity、Acquire/Initialize/Seal/Scrub/AbortAcquire、monotonic operation、request
  correlation、operation-specific result和完整success receipt digest；所有unused/reserved字段fail closed，
  HPA不入wire。exact offsets与retry/状态语义已固化到versioned interface spec。HiveBase D121 extent owner、
  bounded slot ledger与dispatch仍是下一切片，不能用codec test声称production backing已经可用。
- **Progress（2026-08-27，resident arena D121/G-stage预发布）**：formal raw boot现在先以
  `FormalResidentArena` purpose取得一个覆盖两个连续2MiB frame的exact 4MiB D121 lease，完整清零后才把
  move-only owner交给既有`BootPrivateApertureMap`。该map在source/control同一private root branch内，从
  `0xC4200000`连续发布两个`RW+NX` megapage leaf；source terminal closure只撤source leaf，control与resident
  继续存活。`KernelBootstrapReceipt v3`把resident reservation epoch、HiveBase内部backing位置、guest base/
  bytes与完整G-stage table digest一起绑定，SoS仍只能观察后续gateway返回的guest地址和typed receipt。
  prepublication失败会scrub并归还exact lease；published owner只有在整条private branch撤销、完成
  `hfence.gvma`并清空table后才能scrub/release，脱离该closure proof的析构一律quarantine。formal host/cross/
  ELF/debt门及HiveBase RISC-V test type-check通过。当前完成的是物理owner与翻译生命周期，bounded
  per-slot operation ledger和`SBH1::ResidentExchange`生产dispatch仍是下一切片，不能据此开放Ready。
- **Progress（2026-08-27，HiveBase resident ledger/dispatch）**：现有formal boot-workspace composite
  owner已经接入唯一production `SBH1::ResidentExchange=1`路径；function 0/1继续共用control backing但按
  codec和状态机严格分流，`a0..a5`非零、非decision hart、非current workspace/hgatp、非Bound session或
  source/control/resident/G-stage事实失配均fail closed。HiveBase静态区原地初始化1024-slot有界ledger，owner
  只持move-only lease；每slot保存Acquire/Initialize/terminal与一条rejection tombstone，operation id全session
  单调，同id异digest Conflict，generation复用后旧operation Stale。生产data plane已完成exact 4KiB GPA派生、
  HS-owned zero/copy/scrub、transport scratch tail/digest校验后必擦除、semantic bundle/root/plan/image digest与
  source range重算、当时的import v2 header/actual counts/binding/AddressSpace/transfer aggregate三方核对；sealed content
  与whole-window seal以各自operation id作为epoch，不新增计数authority。authority-free scratch/content digest
  算法和failure reason已写入versioned wire spec；host隔离harness覆盖exact retry、同id冲突、一次content拒绝后
  纠正、scrub/abort、代际Stale、transport Seal及authenticated semantic copy/zero，RISC-V production tests
  type-check通过。该节点只完成HiveBase一侧，不能单独开放production Ready。
- **Progress（2026-08-27，SoS resident adapter/materializer boundary）**：resident wire v1直接修订为
  `body=280/canonical=408`，在offset 400加入仅`Acquire(Semantic)` success可携带的packed HiveBase
  `WorkspaceResourceIdentity`；该身份来自authenticated trap provenance并被message/receipt digest覆盖，不能以
  SoS WorkspaceId或默认workspace代填，transport及request/error保持0。SoS新增kernel-private production
  adapter，使用一个原地4KiB work page完成canonical exchange与scratch复用，严格核对完整request correlation后
  才调用既有semantic/transport backing、content、seal与scrub typed constructors。1024-slot有界correlation
  record只保存wire重建所需identity/acquire operation/BackingLive|ContentLive|Terminal，不拥有page或frame；它把
  materializer统一的cleanup请求机械翻译为content前`AbortAcquire`、content后`Scrub`，从而闭合拒绝/rollback而
  不新增第二套authority。单条pending canonical request保证结构化失败重试复用exact operation；任何transport/
  digest/correlation/import invariant失配会quarantine整个Bound adapter，禁止带不确定外部effect继续。
  production boot aggregate将adapter与materializer/handoff置于同一发布标记，并要求
  exact InventoryBound先与transaction source/blueprint全等且记录进D114 ledger；正式BootGeneration producer
  现已调用该初始化门（见下条），workspace charge与MM Candidate/首次Ready composite仍是后续门，故NORMAL继续fail closed。
- **Progress（2026-08-27，formal BootGeneration producer begin/bind/init）**：唯一 production-shaped
  producer 现从 digest-verified `SourcePresented` 快照派生 authenticity receipt 与 source lease，调用方
  不能另供独立 lease。顺序固定为独立 bundle/semantic 验证 → `ledger.begin` 铸造 local `BootGenerationId` →
  先把 presented page 拷出 mailbox 再 `BindGeneration` → `initialize_materializer` 记录 InventoryBound
  并原地发布 materializer/resident/gateway。返回仍持有 source borrow 的 live transaction，供后续页复制；
  capacity/Frozen/PM StartCommit 不在本切片。host 证据覆盖成功绑定、digest/policy 在 begin 前拒绝、
  bind 失败使 generation Busy、错相关 Bound 响应、同一 owner 二次初始化。未把 producer 接入
  `formal-c3`：该 binary 在 vsatp 后只完成自己的 formal Process/Thread publication storage 与唯一 owner
  原地初始化，随后仍 `fail()`；ledger 保持 Empty，scheduler current 保持无 Running Thread。下一切片必须从
  这个 exact owner 调用 begin composite，不能复制 owner 字段、回接 legacy table 或用静态实例化伪称启动完成。
  PLIC/IMSIC
  与 Device trap 继续关闭。Device wait 若随 Frozen 发布，必须先把 `PRODUCTION_WAIT_SOURCES` 与
  `ObjectAuthority::WaitObjectAccess` 纳入同一 owner 核算，不得先开中断路径。
- **Progress（2026-08-27，production resident commit + Frozen）**：`commit_production_residents`
  在已发布 materializer 上按 canonical 顺序走完 lifecycle/page capacity、object mint、backing/content、
  launch draft 与 initial-handle staging，再 `commit_resident_receipts` 把 ledger 推到
  `SourceReleasePending`。2026-08-28 已收紧生产入口：resident exchange只能取同一
  `ProductionBootGenerationState` 中与materializer一起原地发布的owner；boot layout显式固定为
  pre-Entropy-service `DegradedNoEntropy`；ClockEpoch只能从exact InventoryBound的durable boot attempt
  checked-u32导出，ticks读取HiveBase已授权给formal VS的machine counter view。可替换
  gateway/entropy/clock的版本只在host test编译，不能被生产orchestrator调用，也不把VU Clock提前开放。
  `freeze_production_inventory` 是唯一
  Bound→Frozen 客户端，只消费 ledger 已提交的 resident-set digest。host 证据覆盖成功进入
  `RootsMaterialized`、未发布 materializer 拒绝 commit、无 resident set 拒绝 Frozen。未接线
  `formal-c3`。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production PM-first StartCommit）**：`BootMachineFacetAuthority` 收进
  `ProductionBootGenerationState`（随 `boot` 进入 unique owner，不在 `proc.rs` 再开一份）。
  `commit_production_residents` 改为使用该内部 facet owner。`start_production_pm` 是 Frozen 后
  唯一 PM StartCommit：preflight 全部完成后才发布 PM table/endpoint/facet 与 Process Live，
  ledger `RootsMaterialized → Active`。host 证据覆盖 PM Live、Endpoint publication、facet
  start-sequence、handoff/MemoryControl 仍为 Prepared、Frozen 前拒绝、重复 StartCommit 拒绝。
  未调用 `start_mm`，未发布 PM Ready，未接线 `formal-c3`。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production PM Ready + MM StartCommit）**：`publish_production_boot_root_ready`
  是 ordinary BootRoot Ready 的唯一 production 联合门：lifecycle 用 Live StartFact 做预检，ledger
  提交 Ready 位并线性化 wait；SYSTEM MM 仍被该门排除。`start_production_mm` 在 PM Ready 之后才通过
  ledger DAG，把 BootMemoryHandoff Armed 并把 materializer 推到 `MmStarted`；MemoryControl 保持
  Prepared。host 证据覆盖 PM 未 Live 时 Ready/start 拒绝、PM 未 Ready 时 `DependencyNotReady`、
  ordinary Ready 拒绝 MM、成功 Armed、MemoryControl 仍 Prepared、重复 start_mm 拒绝。未做 MM
  Ready、未接线 `formal-c3`。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production MM Ready + MemoryControl Active）**：`commit_production_mm_ready`
  是 Armed MM 上唯一的 first Ready 联合提交。live MM table 选出唯一 BootMemoryHandoff；identity 仍来自
  lifecycle StartFact。kernel-private `ProductionBootMemoryImportGateway` 只提交所有权事实，不把 registry
  写入 MM 地址空间；HiveBase scrub 仍由调用方注入的 resident gateway 承担。顺序固定为关闭 window/scrub →
  import commit → materializer Retired → handoff Committed → MemoryControl Active → ledger Ready。host
  证据覆盖 Armed 前 lost-success 为 WrongState、PM 不能走 MM Ready、零 digest 拒绝、成功 Active 且
  `ready_mask=0b11`、lost-success 等值观察、ordinary Ready 仍拒绝 MM、Retired 后重复 first-commit 拒绝。
  未接线 `formal-c3` / production trap first-commit。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production post-MM Device root StartCommit）**：`start_production_post_mm_root`
  是 MM Ready / materializer Retired 后唯一的 production post-MM StartCommit。ABI 只接受 PM table 已解析
  的 exact StartPermit；ledger DAG 要求 MM Ready。成功时把 BootReserved Device 原地激活为 Live，发布
  driver Endpoint/facet 与 Process，`requires_device_reclaim` 进入 D90。host 证据覆盖 Frozen 后未 Active
  拒绝、MM 未 Ready 时 `DependencyNotReady`、成功 `started_mask=0b111` 且 `ready_mask` 仍为 `0b011`、
  Device binding Live、重复 StartCommit 拒绝。未调用 ordinary Ready，未做 MM layout/MapMmio，未接线
  `formal-c3`。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production SOSMMDLY layout via MM Endpoint）**：三 root production fixture 现为
  MM 发布 DeviceLayout provider Endpoint、为 block driver 安装指向该 provider 的 client。
  `project_production_mm_device_layout` 是 MM Ready 后唯一的 kernel 投影入口：只接受 MM live table
  的 unique MemoryControl，并要求 ledger Active fact；禁止把 MM 自己的 AddressSpace 当 target。
  host 证据覆盖 driver 不能直接 Project、SOSMMDLY Reserve Start/Receive 成功、投影后 Observe 为
  `DeviceReserved`、Reply 带回 reservation/GVA、`ready_mask` 仍为 `0b011`。未做 MapMmio、未 Ready
  driver、未接线 `formal-c3`。Device trap/PLIC 继续关闭。
- **Progress（2026-08-27，production DeviceHandle MapMmio from layout reservation）**：三 root
  production Device 现进入 `ObjectAuthority`（1 attachment），StartCommit 的 gateway session 与
  ledger operation namespace 收进 `DeviceGenerationOwner`。`map_production_device_mmio` 是该 owner
  上唯一的 Device v1 MapMmio 入口：descriptor 必须引用已投影的 exact reservation，成功后 layout
  Observe 为 `DeviceLive`。host 证据覆盖 SOSMMDLY 投影后 MapMmio 成功 echo mapping key/GVA、
  `ready_mask` 仍为 `0b011`。未开 Device trap、未做 DMA/interrupt、未 Ready driver、未接线
  `formal-c3`。
- **Progress（2026-08-27，production Device interrupt WaitSource）**：post-MM Device StartCommit
  在 `activate_boot_reserved_device` 成功后、Process Live 前 arm 唯一 interrupt WaitSource；
  等值 `AlreadyCompleted` 视为 lost-success，其它错误 terminal-fail 该 root。
  `PRODUCTION_WAIT_SOURCES` 现为 Endpoint + Invocation + non-PM StartPermit + Device 槽；
  `ObjectAuthority::WaitObjectAccess` 只把 `HandleType::Device` 交给
  `interrupt_wait_source`，控制 Buffer 仍结构化拒绝。三 root fixture 的 Device grant 现含
  CONTROL；host 证据覆盖 Frozen/BootReserved wait 为 `StalePermit`、Live 后无 CONTROL 的 InterruptPending 为
  `OperationDenied`、有 CONTROL 解析到同一 source、MapMmio 后 source 仍在、`ready_mask`
  仍为 `0b011`。未开 Device trap/PLIC、未做 DMA pin/bind、未 Ready driver、未接线
  `formal-c3`。
- **Progress（2026-08-27，production-shaped MM-backed DMA pin/bind；2026-08-28审计修正）**：Buffer arena 现区分 control
  snapshot 与 DMA window；后者保存完整 `PinnedDmaBufferReceipt`，绑定 exact MemoryObject window、
  custodian、Workspace、SecurityScope、kind、方向与 live `DmaPinId`，不能当 descriptor bytes 读。
  mint 与每次 BindDma 都必须把该完整 observation 与当前 pin ledger 全等复核，不能只检查非零 pin id。
  `DeviceGenerationOwner` 把 DMA private transport 与 operation namespace 拆成可同时
  借用的 view，从而在同一 owner 上跑 `pin_dma_buffer` 与 Device v1 BindDma。三 root
  production fixture 绑定 generation-local DMA control page；host 证据覆盖 SYSTEM MM
  bounce pin、`Buffer.BindDma` 投影、BindDma 成功 echo、control Buffer 拒绝充当 DMA
  window、`ready_mask` 仍为 `0b011`。未开 Device trap/PLIC、未做 interrupt delivery、
  未 Ready driver、未接线 `formal-c3`。
- **Progress（2026-08-27，production interrupt claim delivery/ack）**：三 root production
  Device 的 WaitSource 现由 generation owner 经 private function 22 读入 HS claim，把
  claim sequence 发布为 `InterruptPending` ReadinessSeq；Native AcknowledgeInterrupt
  只接受 Blocking + word0=observed sequence + 零 deadline，不要求 CONTROL grant 仍有效，
  经 function 23 complete 后只清 level。host 证据覆盖 Live 后 ack-before-claim 为
  `StalePermit`、publish 后 snapshot `(1, InterruptPending)`、等值重读 already_published、
  ack 成功 echo sequence 且 snapshot `(1, 0)`、`ready_mask` 仍为 `0b011`。未开 Device
  trap/PLIC/VSEIP、未 Ready driver、未接线 `formal-c3`。
- **Progress（2026-08-27，production Device stop/reset WaitSource teardown）**：post-MM
  Device Live 后，`begin_production_device_lifecycle_revoke` 在同一 generation owner 上
  发布 Terminal 并 BeginRevoke；`finish_production_device_lifecycle_revoke` 是 function 24
  的唯一 production 客户端，成功后销毁 WaitSource、facet 回到 Unarmed、Device Revoked。
  host 证据覆盖 finish-before-begin 为 `StalePermit`、Terminal snapshot
  `(u64::MAX, Terminal)`、Closing 后面 Native ack 为 `ProviderDead`、finish 后 source
  `StaleHandle`、InterruptPending resolve 为 `UnsupportedOperation`、D90
  `finish_driver_revoke` 计 1、`ready_mask` 仍为 `0b011`。未开 Device trap/PLIC、未 Ready
  driver、未接线 `formal-c3`。Live MMIO/DMA 仍须先 unmap，不能跳过 attachment 闭包。
- **Progress（2026-08-27，DeviceGenerationOwner unique-bind mechanism；2026-08-28生产所有权收口）**：同一
  BootGeneration的`DeviceGenerationOwnerSlot`已收束为`Vacant → Armed → Live`并进入唯一
  `ProductionRuntimeAuthority`。artifact init的`Vacant`不含任何authority或占位页；Frozen inventory后才把
  ledger一次签发的operation namespace、唯一private session和绑定exact generation的固定DMA page token一起
  安装为`Armed`。post-MM StartCommit失败保留原值，且只有本次确实发布Device才不可失败转`Live`；普通service
  root不会提前激活。旧的三个外部`Option`、事后`bind_production_device_generation_owner`及永久
  `ProviderDead`占位模型均已删除，不保留兼容入口。owner保存BootGenerationId并在任何pin/Buffer/HS副作用前
  拒绝跨代`MmDmaPinPlan`。host证据覆盖一次arm、失败保持、Device成功消费、无Device启动事实、二次arm拒绝和
  跨代DMA拒绝；未开Device trap/PLIC、未Ready driver、未接线formal raw BootGeneration producer。
- **Progress（2026-08-27，production-shaped post-MM StartCommit consumes Device owner；
  2026-08-28时序修正）**：`start_production_post_mm_root`只从`Armed/Live`槽借用同一
  operation/session。WrongPhase、DependencyNotReady或Device reconciliation失败都保留exact Armed值；成功
  结果现在显式携带“本次是否实际发布Device”这一内部事实，只有该事实为真才把Armed不可失败转Live。无Device
  的post-MM root不会误消费owner，已Live的后续Device StartCommit复用同一session，同root重复仍由ledger返回
  `RootAlreadyStarted`。MapMmio/DMA/interrupt/stop只接受`get_mut()`取得的Live owner。未开Device trap/PLIC、
  未Ready driver、未接线formal-c3；Live MMIO/DMA仍须先unmap。
- **Progress（2026-08-27，production Live MMIO/DMA unmap before stop）**：BeginRevoke 会把
  generation transport journal 占成 Stop 直到 function 24，因此 Native UnmapMmio 与
  lifecycle DMA unmap 必须在 Idle 时、BeginRevoke 之前完成；function 24 仍要求
  attachment ledger 为空。Native UnmapMmio 走同一 `map_production_device_mmio`
  dispatch；DMA 解绑不是 VU UnbindDma，而是 `unmap_production_device_dma`。host 证据
  覆盖 MapMmio+BindDma 后 function 24 为 `StalePermit`、UnmapMmio echo mapping key 且
  Observe 为 `Released`、仍留 DMA 时 function 24 拒绝、unmap 后 begin/function 24/
  `finish_driver_revoke` 成功、`ready_mask` 仍为 `0b011`。未开 Device trap/PLIC、未 Ready
  driver、未接线`formal-c3`。真实production DMA page token与generation owner槽随后已接入聚合体，但formal
  raw producer尚未驱动它，因而本条机制仍不可达。

- **Audit correction（2026-08-28，production reachability）**：本节 2026-08-27 新增的
  begin/bind/resident/PM/MM/post-MM/Device composite 均已通过 host closed loop，但全仓 caller 审计只发现
  `boot_generation.rs` 测试调用；它们尚不是 `formal-c3` 或 legacy NORMAL 的可达 producer。进度文字中的
  “production”只表示输入、身份与事务形状按最终生产契约构造，不表示运行时已接线。正式接线必须同时
  从唯一runtime owner与真实machine facet取得所有authority，不能逐项开放或用假global/占位page过渡。
  resident commit的caller-injected gateway/entropy/clock已按上一条收口；尚未完成的是让raw entry从唯一
  production owner推进begin/bind/resident全链、从Frozen ledger把真实pre-bound DMA control token安装为
  `Armed`，再完成PM/MM并由首个实际Device StartCommit转`Live`。三态owner机制和aggregate字段已经完成，尚缺
  formal raw producer对整条顺序的真实驱动；完成前仍保持fail closed。
- **Progress（2026-08-27，formal BootMonotonic internal source）**：M1固定
  `ClockEpoch = checked_u32(durable boot_attempt)`，复用HiveBase已经通过boot-control WRITE+FLUSH提交的
  machine-generation序列，不新增clock counter、SBI function或wire字段。`u32::MAX`是最后可启动attempt；
  HiveBase在下一次slot认证/source handoff前拒绝overflow，SoS InventoryBound再次拒绝越界attempt，禁止截断、
  取模或hash造成旧deadline复活。formal trap只在exact InventoryBound存在时把HiveBase通过`hcounteren.TM`
  授予的machine ticks与该epoch组成snapshot；fixed epoch migration scaffold已删除。旧ABI进程在formal wait为空时
  仍可处于pre-generation迁移世界，但任一formal wait与epoch缺失并存都panic fail closed。同attempt内counter
  连续性失证必须终止generation并用新durable attempt重启。该节点只闭合kernel内部时间源；root-bound Clock
  facet的mint/activation仍必须随完整BootGeneration producer提交，不能提前开放VU Clock。
- **Progress（2026-08-27，sealed import window mechanism）**：已增加唯一kernel-private
  `BootImportWindowAuthority` journal，并在同一个`ResidentPageAuthority`中加入与MemoryObject claims完全
  分型的transport reserved/materializing/live状态；transport不能取得普通install handle、fault或DMA
  入口。AddressSpace seal升级为v4：semantic MappingSet之外只允许exact projection range的完整`RO+NX`
  leaf，projection绑定generation/role/GVA/exact bytes/schema/source lease+seal/transfer digest；Ready close
  先全批prepare并可abort，再逐页clear PTE、完成exact resident-hart fence并关闭mechanical open bit；只有
  进入不可重开的Closing后才导出exact scrub request。全部HiveBase scrub receipts预检通过后，以move-only
  closure fact统一消费attachment并recycle backing；错误receipt原样返还供exact-idempotent重试，immutable
  seal保留历史。host闭环已覆盖两页尾页、错transfer digest、错handoff、late StartFact binding、close
  prepare abort、每页translation closure、错scrub operation零修改、Describe幂等身份与close后不可重放。
- **Architecture correction（2026-08-27，pre-seal/late-bound split）**：旧目标文字要求窗口在
  InitialLayoutSeal/StartCommit前seal，同时又让bytes包含完整InitialLayoutSeal、InitialHandleTable、handoff
  与StartFact sequence，形成不可实现的时间循环。定稿改为两层：pre-seal substrate stream只含当时已经
  authoritative且不依赖transport projection的memory事实；window seed/projection进入InitialLayoutSeal v5；
  StartCommit再由Armed handoff fact追加绑定完整执行/table/handoff身份。不得预留sequence、启动后改写sealed
  页或把late fact重新塞回stream。
- **Progress（2026-08-27，pre-seal substrate与Ready closure，历史v3阶段）**：shared storage interface已直接推进到
  `SOSMMI3`/revision 3：header/root/object/page分别为24/16/52/24 words，record prefix固定3 words，旧revision
  不保留decoder。`BootRootMaterializer`现从当前registry/layout/resident facts同步生成canonical bytes，逐页写入
  与semantic resident完全分型的transport backing，tail-zero后整窗seal；boot layout使用同一
  `VirtualLayoutRegistry`在exact MM AddressSpace选择非重叠range并把projection纳入InitialLayoutSeal v5。
  backing receipt验证失败原样归还trusted gateway，VM/content重试不二次分配；Building/PagesLive/Sealed均有
  terminal-only typed close，先撤销非live tail，再清PTE/fence、scrub与推进resident generation。
  Ready composite保存exact move-only MM staging plan，scrub失败停在不可重开的Closing并等值重试，只有Closed
  才不可失败地依次commit MM registry、retire materializer、consume handoff、记录ledger并发布Ready。host闭环
  已用shared authority-free verifier解析真实fixture写出的v3 bytes并覆盖尾页清零、partial-build rollback、
  scrub失败恢复与布局digest；remaining debt仅为上一条列出的production wiring/StartedNotReady terminal composite。
- **Architecture correction / Progress（2026-08-27，generation-scoped LayoutWindow）**：旧
  `MemoryControl::Project`只核对canonical、initial mapping/guard overlap与device reservation overlap，因而
  SYSTEM MM一旦出错就能把device range投影到本AddressSpace未获装配批准的任意空闲用户地址。现固定每个
  AddressSpace恰有一个`LayoutWindow=[start,end)`：assembler/BootGeneration policy选择，boot layout plan与
  `InitialLayoutSeal v5`保存，seal gate验证全部初始mapping及guard在界内，kernel对每次runtime projection
  再做同一机械边界检查。它不是mapping、capability或独立device aperture；MM仍在同一
  `VirtualLayoutRegistry`中管理所有空洞。该历史阶段SYSTEM MM import storage推进`SOSMMI3`/revision 3，root record
  增加layout generation与窗口并与每条object mapping交叉验证，不保留v2 decoder；closed-world ceiling随之
  变为35,016 words / 280,128 bytes。
- **Progress（2026-08-27，SYSTEM MM initial layout registry）**：SYSTEM MM Candidate现在为每个root保存
  exact AddressSpace identity/layout generation/LayoutWindow，并把全部initial MappingRecord以真实
  base/size/alignment/双guard导入同一个authority-owned layout index。shared v3 verifier同步拒绝零/小于页
  alignment、非2次幂与base未对齐；Candidate发布前先用`layout-core`重建并验证全部root，失败保持Vacant。
  当前M1 generation-wide runtime reservation budget为32，per-root mechanism backing按8条initial加最坏分布
  32条runtime配置为40；kernel device projection ledger从同一shared profile取值。这些值不是ABI，且不能被
  解释为每root各有32份额度。该切片尚未建立runtime counter、代际reservation transaction或driver
  Endpoint；前两项的后续完成状态见下一条，Endpoint完成前仍不得用空槽或kernel overlap检查冒充MM placement。
- **Progress（2026-08-27，SYSTEM MM runtime layout ledger）**：host-pure private registry现使用整代唯一
  32-slot ledger，reservation直接采用`slot:32 + generation:32`，并绑定BootGeneration、AddressSpace/layout
  generation、exact device region、writable ceiling与MM单调operation。事务固定为
  `Vacant -> Projecting -> Reserved -> ReleasePending -> Vacant/Retired`：Projecting占用带一页双侧guard的
  SYSTEM-MM range但不发布给driver，只有MemoryControl Project成功才不可失败commit；仅明确pre-mutation
  failure可abort，同一generation复用。释放必须先观察kernel Released，再进入无abort的ReleasePending，
  kernel ack成功后才删除本地range并推进generation；最近release tombstone独立于新slot状态保留。
  generation-wide exhaustion、abort slot复用、ack后generation推进及旧release对新generation的幂等观察已有
  host tests。后续切片已闭合driver Endpoint的caller/target授权、request-operation幂等账、启动期显式
  `DegradedNoEntropy` placement与串行receive/reply adapter；adapter以Observe-first恢复Project结果，并只在
  kernel Released后进入本地ReleasePending/ack。剩余生产门是signed BootGeneration的五槽initial-handle/
  Endpoint publication/driver invocation policy，以及下一次MemoryControl activation前对kernel projection
  namespace的全终态reset/handoff。approved runtime entropy是新reservation的后续增强，不再是启动可达性的
  依赖；上述production gate完成前driver仍不能到达该ledger。
- **Progress（2026-08-27，SYSTEM MM MemoryControl descriptor lifecycle）**：不新增Buffer服务或裸指针
  旁路；现有`ProcessSelf::SnapshotControlBuffer`已由production current-AS uaccess实现，MM在自身resident
  private bytes中编码descriptor后一次性快照。runtime typed client现验证返回的exact Buffer type/byte count/
  reserved word，并提供只适用于Buffer的canonical Close；临时Buffer identity不进入MemoryControl幂等键。
  该阶段最初以`mm-v2.1`/DeviceLayout两operation完成layout路径；2026-08-28已由下述无兼容切片原位取代。
  当前`mm-v3.1` closed-world MM initial table固定slot 0 ProcessSelf、slot 1 BootMemoryHandoff、slot 2
  MemoryControl、slot 3 BootMonotonic Clock、slot 4 DriverMemory provider Endpoint，均为generation 1；这是
  SYSTEM MM PackageRevision/BootGeneration契约而非全局ABI槽位。memory-manager现已用该机制实际驱动runtime
  layout ledger，并保证任何control success/failure在解释前先typed Close临时Buffer；但正式signed
  InitialHandlePlan、Endpoint publication和driver invocation policy producer仍未完成，所以生产路径继续
  fail closed。approved runtime entropy不是该接线的启动前置门。
- **Historical progress（2026-08-27，已由2026-08-28 DriverMemory切片取代）**：最初的driver→MM
  device-layout接口以`SOSMMDLY/v1`独立Endpoint验证了
  revision 1，Reserve/Release各只用两个inline word，不接收PID/Process/AddressSpace或caller自报身份，也不为
  小控制请求引入Buffer。target由kernel-minted、direct non-delegated current_sender的BootGeneration/root/
  workspace/package在import registry中唯一解析；request id在exact Process generation内严格单调并定义
  reservation完整生命周期，Projecting/Reserved/release tombstone均按同key恢复，字段漂移和跨Process重放拒绝。
  provider status与transport KernelStatus分域，失败inline必须清零。shared authority-free wire decoder/client
  response verifier已成为后续Endpoint adapter与boot invocation policy的共同契约。SYSTEM MM registry现从
  active import root/object set复核kernel-minted caller，首个合法调用绑定exact Process generation，以per-root
  high-water、Projecting/Reserved、单槽retryable-abort和terminal release tombstone实现有界exact-idempotent
  request ledger；typed ledger error到provider status的映射不污染transport KernelStatus。为解除
  block/virtio-rng driver先于Entropy Service `CryptoReady`取布局的启动环，registry现由authority state内部
  派生domain-separated确定性stream，保存`entropy_quality = 0`与binding digest，明确作为
  `DegradedNoEntropy`而非ASLR声明；caller不能提交seed或quality，exact abort重试保持同一binding，不同request
  域分离。approved Entropy provider integration只影响后续新reservation，不再阻塞基本接口可达性。
  当时的`mm-v2.1` artifact接入唯一串行wait/receive/reply loop：Ready前验证Clock、ProcessSelf Snapshot/Close与
  provider Endpoint wait，Ready后Reserve先Observe再Project，Release先Observe且只对Released执行ack；
  noncanonical boundary与Buffer Close失败均fail-stop。C3 producer现已生成canonical五槽
  InitialHandlePlan、BootObject digest以及同digest/record index绑定的五条QEMU machine handle policy；
  ProcessSelf exact v1、Clock facet、slot 4 Receive/WaitReceive publication、4-entry queue和Reserve/Release
  complete direct-Start rule set均有host闭环，且不把部署grant塞进PackageRevision。2026-08-28的首个
  MM-backed Buffer裁决已经取代“直接生成driver artifact”的顺序：必须先把该旧两operation provider原子
  升级为下述DriverMemory/mm-v3.1/MemoryControl v2，并形成可签名的DMA window profile；随后才能在block与
  virtio-rng两个真实driver artifact中加入direct client intent和专用ZeroedPrivate mapping，再把
  PM/MM/driver子图并入最终六根C3 profile。前一项随后已经完成；在exact六根profile进入machine-policy digest、signed bundle与raw
  image以前，adapter虽存在但接口仍不可达。
- **Progress（2026-08-28，PM canonical initial-handle artifact）**：QEMU C3 machine source与host producer
  随C3 exact六根hard cut收缩为exact七槽表：slot 0为ProcessSelf，slot 1..5为root index
  1..5的RootStartPermit，slot 6为BootMonotonic Clock；canonical plan bytes、BootObject digest以及七条
  machine handle policy同次返回。全部record绑定同一非零plan digest、稠密record index与有限
  generation-lifetime deadline，只有clock record挂与MM共用的BootMonotonic `MachineFacet`，其余
  publication均为None；host测试同时证明PM/MM plan digest不同。该切片没有把
  `BootServiceSetPolicyProfile`并入`MachineGenerationManifest`，没有生成缺失的其余root artifacts，也没有
  接通raw producer或PM production activation，因此生产路径继续fail closed。
- **Decision（2026-08-28，首个MM-backed DMA Buffer闭包）**：不新增Buffer服务、DmaHandle、boot-only
  layout handle或caller page-list入口。尚未production-reachable的`SOSMMDLY/v1`原位由
  `SOSMMDRV/v1` DriverMemory Endpoint取代：Reserve/Release继续处理MMIO虚拟布局，新增
  `AcquirePinnedDmaWindow(request_id,DmaWindowProfileKey)`。每个profile在exact root/package/
  RootImagePlan下绑定一个完整、独立、RW+NX、无source的`ZeroedPrivate` mapping以及page count、
  `DriverPrivateBounce` kind、方向、charge和Buffer grant，并进入`BootServiceSetPolicyProfile`；driver不能
  提交VA/GPA/HPA、MemoryObject、page list、pin id或rights。SYSTEM MM从authenticated sender/import registry
  定位mapping，使用同一root-pinned MemoryControl v2的`PublishPinnedDmaWindow`联合resident ledger、exact
  DeviceGenerationOwner与HiveBase backing pin，在MM table铸造depth=1的DmaWindow Buffer，再经普通IPC
  result attachment以`DelegateExact`交给driver。wire不重填machine-owned grant ceiling；kernel原样继承
  rights/absolute deadline/budget/revocation并只把depth减为0。MM保留provider reference，相同request重试只转交同一object，不产生
  第二pin；v1不开放Release/Unpin/Unbind，D90按queue/interrupt reset→device unmap→backing unpin→resident
  detach逆序回收。
- **Progress（2026-08-28，DriverMemory/mm-v3.1/MemoryControl v2 schema cutover）**：shared ABI、runtime typed
  client、SYSTEM MM artifact、Entry/Ready contract、C3 machine handle policy、producer selector与host/RV64
  fixtures已经整提交形态推进到`mm-v3.1 + SOSMMDRV/v1 + MemoryControl v2`；旧`mm-v2.1` selector、
  `SOSMMDLY` InterfaceId/operation set、decoder、alias和双provider均不存在。DriverMemory policy canonical
  rule set为Reserve/Release/Acquire三项direct Start；普通result envelope保持两个inline word，所以Acquire
  success固定`[gva,length] + exact one Buffer attachment`，request id只由invocation/MM ledger绑定，不扩张
  IPC ABI。`BootServiceSetPolicy v4`新增按key严格递增、mapping index不重复的
  `MachineDriverDmaWindowProfile`，只允许exact一个Device publication的非PM/非MM root，并把kind、方向、
  page count与Buffer budget/deadline纳入policy digest；root/package/plan/charge由外层唯一绑定，不重复成
  第二权威。SYSTEM MM现在具有typed Acquire producer，但production kernel op5仍返回
  `UnsupportedOperation`且完整root图未物化，明确证明联合pin/publish route未原子开放时不可达。host shared/packaging/
  system-services/kernel tests、RV64 cross、ELF和architecture-debt门通过。
- **Progress（2026-08-28，driver DMA boot semantic closure）**：唯一`verify_boot_root_plans`语义门现已把
  machine DMA profile与canonical `RootImagePlan`、`InitialHandlePlan`和Endpoint graph交叉核验：mapping必须
  是完整RW+NX、无source/guard的`ZeroedPrivate`且page count全等，不能复用entry/stack/TLS/startup/env；
  同root实际plan必须恰有一个Invoke-only、non-delegated DriverMemory client及一个含`Device.BindDma`的
  Device，client必须指向唯一SYSTEM MM，provider contract与传递StartAfter ancestry继续由通用Endpoint
  graph证明。验证结果不把完整profile复制进高频Copy blueprint，而以profile count +
  `ScriptOS DriverDmaWindowPolicy v1` set digest固化，并进入`BootRootInput v4`；该“source释放后再回借resolver”
  结论已由上文D127 ownership correction取代，完整集合必须在source释放前移入MemoryControl。对抗测试覆盖mapping size漂移、非DMA mapping、缺client和缺Device，
  kernel 441 tests通过。
- **Progress（2026-08-28，DMA pin/Buffer publication线性化）**：删除“先发布live pin receipt、再另行mint
  Buffer”的生产形状，只保留一个由generation-local `DeviceGenerationOwner`持有的publication composite。
  它先按exact `DmaPinId`占用kernel-private、无ObjectRef的Buffer reservation，再跨HiveBase完成recoverable
  backing pin；uncertain outcome保留resident/pin operation/Buffer reservation供同键重试，terminal
  zero-effect才联合abort，pin成功后才不可失败地发布唯一DmaWindow object。幂等身份已补齐
  `BootGeneration + target Process + request_id + DmaWindowProfileKey`，并继续绑定完整MemoryObject window与
  resident generations；相同物理mapping的不同请求不能互相恢复。host对抗测试覆盖capacity不可被control
  Buffer窃取、commit lost-success返回同一object、身份漂移拒绝和terminal abort恢复原slot generation。
  当时MemoryControl op5仍保持`UnsupportedOperation`；该历史缺口由上文D127 ownership correction切片以
  Active journal、active root/imported mapping与resident facts、唯一target Device和MM HandleTable grant
  的联合门取代，完成后才进入D90逆序回收。
- **Progress（2026-08-28，opaque DMA grant转交与provider幂等恢复）**：Native attachment新增独立
  `DelegateExact=3`，canonical wire除source handle/mode外的restriction字段必须全0；kernel从source
  `GrantCeiling`逐字继承rights、absolute deadline、operation budget与revocation，只消耗一层depth，source
  保留。它不fallback到普通Delegate，也不增加grant inspection/profile复制接口。SYSTEM MM Acquire现只从
  kernel-minted sender和active import registry导出target Process/AddressSpace，调用MemoryControl op5后用
  `DelegateExact` result descriptor回复。对抗复核同时修正op5 lost-success：首次提交只签发一个MM source
  handle；相同键重试返回同一raw handle和原grant，不再次retain/issue，也不以新`now + window`滚动续期；
  source缺失、重复、漂移或过期fail closed。formal production op5/raw generation仍未开放，因而本切片只
  闭合公开ABI、kernel transaction和SYSTEM MM consumer，不改变C3可达性里程碑。
- **Progress（2026-08-28，Native driver wire client）**：`runtime-native`现在只通过typed helper构造
  `SOSMMDRV/v1` Reserve/Release/Acquire direct Start、Device v1 MapMmio/UnmapMmio，并对layout成功echo及
  Acquire的exact Buffer attachment/GVA/length执行canonical回验；
  没有开放arbitrary CapInvoke、物理地址字段或把request/reservation当authority。该切片只闭合真实driver的
  wire消费端，不改变production Device trap仍为`UnsupportedOperation`，也不产生可Ready的driver artifact。
  该等待条件随后已满足，block/rng artifacts均已生成；它们仍必须与唯一DeviceGenerationOwner、初始
  Device/Buffer handles和trap route在完整六根C3 profile中整提交，不得先发布只会映射MMIO却
  无法安全完成I/O或中断清理的假Ready root。
- **Progress（2026-08-28，SOSBLOCK/v1正式数据面wire）**：block resource接口不新增handle或第二套IPC。
  shared现固定direct non-delegated Start的Read/Write/Flush：Read/Write分别携带`[LBA, nonzero u32
  block_count]`、一个`buffer_offset` descriptor word和exact一枚Invocation-scoped Borrow Buffer；Read精确请求
  `Buffer.Read|Write`并要求sealed `WriteTransferred`（RISC-V RW leaf不可表达write-only），Write只请求
  `Buffer.Read`并要求sealed `ReadBorrowed`；bulk outer gate新增child grant rights与sealed mapping access精确
  相等检查，阻止rights=0或夹带BindDma却仍发布RO/RW PTE；Flush
  严格零inline/descriptor/attachment。queue/request epoch、capacity、authorized length、custody、GVA、
  DMA address与adapter transfer id均不入wire；其中VU事实只由kernel-minted caller、live Buffer binding和
  block queue联合产生，physical DeviceLease epoch始终留在kernel/HiveBase Device authority。Reply固定
  scalar-free/attachment-free，Buffer由原Invocation custody事务归还；
  Success/DeviceError只来自exact Pending completion，Cancelled/CompletionUnknown只来自reset authority。
  `runtime-native`已有typed Start/Reply构造，`scriptos-system-services`只在trusted adapter呈示
  `BoundBufferWindow`后才进入既有LBA/window/credit ledger，对抗tests覆盖delegation、identity drift、错误shape、
  Flush混淆和结果side channel。后续切片已经把production-shaped Endpoint–Buffer adapter、真实
  queue/interrupt/DMA执行与block artifact闭合；完整BootGeneration producer和formal trap原子开放仍未完成，
  因此不改变DEV-1/C3可达性，也不允许用raw handle或fixture window冒充授权。
- **Progress（2026-08-28，C3 block root initial-handle contract）**：第三个canonical root现固定
  `EntryContract=SOS.BLK.BOOT.v1`及连续五槽`ProcessSelf / SOSBLOCK provider / BootMonotonic /
  Device / SOSMMDRV client`；machine source以两个不同symbolic key分别绑定service provider和QEMU
  boot block resource，Endpoint policy只允许direct Start的Read/Write/Flush exact shape，Device policy
  exact绑定`BOOT_BLOCK_RESOURCE_DIGEST + Block + NoIommuBounce + known rights`，packaging从同一typed
  输入生成canonical InitialHandlePlan及plan-digest-bound publication profiles。shared ReadyContract同时
  绑定provider/client rights与时限、Device/Clock、queue size 8、4096-byte传输和2页profile-key-1
  `DriverPrivateBounce/Bidirectional`约束；runtime-native新增只接受Device exact readiness mask的typed
  Wait结果，interrupt ack仍重呈同一Device+sequence。本切片没有虚构DMA `mapping_index`；随后完成的
  ELF/DMA producer gate已经提供唯一派生机制；后续真实block binary与主循环已消费该契约。完整root package
  尚未进入production BootGeneration，formal route仍未开放，因而不改变C3 production reachability。
- **Progress（2026-08-28，C3 block ELF/DMA producer gate）**：SYSTEM root producer新增唯一`block-v1.1`
  selector并绑定既定Entry/Ready contract；driver专用linker以独立PHDR生成exact 8KiB、zero-file-byte、
  RW+NX `PT_LOAD`，并用全局absolute `__scriptos_driver_dma_start`标出起点。root admission只有在该marker
  恰好命中唯一同形mapping时才导出`driver_dma_mapping_index`，缺symbol、错误页数、与普通bss合并或第二个
  同形mapping均fail closed。QEMU C3 machine source只以这个producer结果构造profile-key-1、2页、
  DriverPrivateBounce/Bidirectional且有限Buffer grant的profile；最终BootGeneration verifier仍会再次把它
  与签名plan交叉核验。后续切片已经补齐真实block binary、queue/interrupt主循环及formal artifact消费；
  仍缺完整BootGeneration package消费和formal route，因而不改变production reachability。
- **Progress（2026-08-28，block dispatch线性化补口）**：真实driver接线前的对抗复核发现原
  `BlockQueue::submit`会立刻把request视为可能已触达device，导致submit后最终Buffer revalidation失败的
  未发布Write只能经reset误报`CompletionUnknown`。queue现明确拆成`Staged -> Dispatched`：Staged只保留
  credit和exact request，可在descriptor/`avail.idx`发布前用exact ticket无副作用撤回；driver必须先
  `mark_dispatched`再以release fence发布`avail.idx`，此后只允许device completion或已确认hardware reset
  终结。reset对防御性Staged残留只产生Cancelled，只有Dispatched Write/Flush保留unknown effect。该修正
  不新增ABI/object或production route，只把数据面journal的真实副作用线性点补齐。
- **Decision / Progress（2026-08-28，normal block suffix与真实block root artifact）**：D123的普通块
  排除从文字不变量落实为唯一typed路径。M1 manifest取两个control page和A/B slot的最高end LBA，将此前
  整个prefix（含gap）计为SYSTEM reserved；Machine/Boot Device policy与digest新增
  `normal_block_start_lba + logical_block_bytes`，不接受非Block携带值或Block缺值。Device live record只
  保留这两个运行期字段，boot reservation在Process publication后照常释放。Device v1 append-only新增
  `DescribeBlockNamespace=5/Control`：仅exact live driver、零shape、有限同epoch deadline可读取
  `[start, block_bytes, 0]`，不返回capacity、lease或protected range。真实`scriptos-block`在Ready前把该
  block size与modern VirtIO config相等核对、要求`capacity>start`，对外只建立`capacity-start`的queue，
  Read/Write在normal LBA验界后checked-add start，Flush保持无LBA。

  真实root现完成MM Reserve→Device Map、MM pinned DMA→Device Bind、Version=2 feature/queue activation、
  Ready、受信raw-store caller校验、Buffer双次revalidation、bounce/direct descriptor、
  `Staged->Dispatched->completion/reset`、Device Wait/interrupt Ack及scalar-free Reply闭环。专用linker输出唯一
  8KiB zero-file-byte RW+NX DMA `PT_LOAD`；formal ABI脚本以该linker独立cross build，并让`block-v1.1`
  producer实际生成plan/image/provenance。这个driver是获准直接MMIO的immutable SYSTEM TCB；suffix约束防止
  普通API误触protected prefix，不声称能沙箱恶意授权driver。剩余C3门是让完整BootGeneration producer消费
  第三root package，并与Device/Endpoint/interrupt production route原子开放；在此前QEMU中仍没有可宣称的
  第三root Ready。
- **Decision / Progress（2026-08-28，真实virtio-rng root artifact）**：第四个canonical root现固定
  `EntryContract=SOS.RNG.BOOT.v1`与dense五槽`ProcessSelf / SOSENTSR provider / BootMonotonic /
  entropy Device / SOSMMDRV client`，仅StartAfter SYSTEM MM。machine source分别绑定exact QEMU entropy
  resource、direct `FillBatch` Endpoint policy和从root ELF唯一DMA mapping派生的profile-key-1两页
  `DriverPrivateBounce/DeviceWrites` profile；它不把PhysicalDeviceId、DeviceLease或lease epoch交给VU。
  shared `SOSENTSR/v1`只接受零inline、一个offset word和一个`Borrow + Read|Write` Buffer（RISC-V没有
  write-only user leaf，grant必须与实际RW mapping全等），success reply只带
  nonzero `source_epoch + batch_sequence`，失败reply必须`[0,0]`，delegation/caller drift/错误handle与结果
  side channel均fail closed。

  新`scriptos-rng`经MM Reserve→Device Map、MM AcquirePinnedDmaWindow→Device Bind、modern VirtIO
  Version=2 queue activation后才Ready；专用DMA页对Entropy Service不可见。对抗复核按VirtIO规范修正了
  “一次必须填满4096字节”的错误假设：driver读取每个used length，在同一deadline内对未填suffix继续提交，
  仅累计满4096字节且调用方Buffer dispatch前后/发布前观察全等才整批复制。零长度、越界used entry、
  timeout、transport reset或Buffer drift整批丢弃；reset推进source epoch，partial bytes和成功sequence均不
  发布。driver不执行health/reseed、不记entropy bits且不宣称`CryptoReady`。

  block/rng共用的modern MMIO reset、feature、split-queue与interrupt纯机制从block专属实现提取到无权威
  `virtio-mmio-core`；block config/geometry/request/completion仍只在`virtio-block-core`。formal verifier现
  cross build `scriptos-rng`并让`rng-v1.1` producer实际生成plan/image/provenance，host/shared/runtime/
  packaging/system-services与两个VirtIO core回归均通过。exact六根host profile/bundle/raw已后续闭合；
  formal production trap/materialize/StartCommit仍未切换，不允许以rng单root或host artifact
  旁路声称C3 production可达。
- **Decision（2026-08-28，SystemMemory/mm-v4.1与non-DMA Endpoint bulk profile）**：尚未production-reachable的
  `mm-v3.1 + SOSMMDRV/v1`直接由`mm-v4.1 + SOSMMPRO/v1`取代，不保留selector、InterfaceId、decoder或package
  兼容分支。前三项device-layout/DMA operation保持语义，append operation 4
  `AcquireBulkBufferWindow(request_id,BulkBufferProfileKey)`；它从
  `MachineBulkBufferWindowProfile`重建owner完整ZeroedPrivate mapping、exact Endpoint client/provider、
  fixed ReadBorrowed/WriteTransferred、page/byte/grant ceiling，并返回普通Buffer，绝不产生pin、Device
  attachment或BindDma right。DMA与non-DMA Endpoint bulk仍为两类profile；raw-store的block读/写必须是两条不同
  mapping/profile。该裁决不新增HandleType、VolumeHandle、Buffer服务或boot临时Buffer源。当前权威文档
  已更新，shared/runtime/MM/machine producer/kernel composite尚未改名/实现，债务必须以一个closed-world
  原子切片归零后才可进入raw-store root。
- **Progress（2026-08-28，SystemMemory/mm-v4.1 schema与boot语义门）**：旧代码名、selector、InterfaceId与
  operation set已整提交形态切到`mm-v4.1 + SOSMMPRO/v1`；ReadyContract和machine Endpoint policy绑定四项
  direct Start，shared/runtime typed request/reply严格区分DMA与non-DMA Endpoint bulk success。MemoryControl直接
  推进为v3/六项rights并新增六字descriptor的op6；SYSTEM MM仍是唯一provider placement owner，调用应用只
  提交profile key。`BootServiceSetPolicy v5`现纳入canonical `MachineBulkBufferWindowProfile`，语义门验证
  owner完整RW+NX ZeroedPrivate mapping、与DMA/其它bulk不重叠、exact非SystemMemory Endpoint client及
  provider ancestry，并把count/`ScriptOS BulkBufferWindowPolicy v1` digest写入`BootRootInput v6`。host
  shared/runtime/system-services/packaging与kernel 469项测试通过。当前active import schema尚未携带profile的
  provider target projection，故MM op4返回`Unavailable`、kernel canonical op6返回
  `UnsupportedOperation`且零副作用；下一切片必须扩展sealed import/registry并接入现有bulk
  projection/custody composite，禁止用静态resolver或caller自报地址绕过。
- **Progress / Architecture correction（2026-08-28，sealed bulk target import，历史状态）**：当时storage已直接推进为
  `SOSMMI4`/revision 4，不保留v3 decoder。header word 4高32位增加actual bulk-profile count，root/object/page
  之后追加16-word canonical profile record；它绑定owner root/mapping/MemoryObject、profile key/mode/budget、
  exact Endpoint client target slot、InitialHandlePlan派生的provider root及其exact AddressSpace/layout
  generation/LayoutWindow和完整policy-set digest；target slot是sealed HandleTable身份，不是handle record ordinal。
  materialization source只在source lease存活期持有有界profile projection，writer从已发布object/layout事实构造
  identity并纳入同一transfer digest；MM Candidate复制并索引这些记录，authenticated caller只能用profile key
  解析owner/provider，不能提交任何地址或对象。codec ceiling同步为37,448 words / 299,584 bytes，actual-count
  resident admission仍独立计算。由此“缺少provider target import”的债务已关闭；剩余阻塞当时是SYSTEM MM在provider
  layout中的generation-local reservation/idempotence ledger和MemoryControl op6 composite。
  同时纠正旧文字：op6 provisioning只发布latent provider MappingRecord reservation与Buffer，不能提前安装
  provider PTE；owner限权与provider PTE只在后续Endpoint invocation custody事务内原子生效，否则会绕过IPC授权。
- **Progress（2026-08-28，non-DMA Endpoint bulk provider reservation ledger）**：SYSTEM MM没有新增第二套allocator；
  Device与BulkBuffer直接共用generation-local 32-slot `VirtualLayoutReservationId` namespace。record显式固定
  purpose，owner root持有request high-water，bulk `Shared` range与双侧一页guard登记在sealed profile指定的
  provider layout；同request换operation/profile/identity/shape全部stale。状态只允许
  `Vacant -> Projecting -> Reserved`，definitive zero-effect失败才恢复owner high-water并释放range，ambiguous
  结果保持exact token；Reserved同时保存首次op6返回的MM-local Buffer handle。Device Observe/Release路径拒绝
  bulk purpose，M1只由generation teardown回收。host回归已覆盖稀疏target slot、跨purpose/profile重放、
  exact abort重试、provider/owner AddressSpace分离与单handle重放；该切片结束时公开AcquireBulk仍返回Unavailable，
  当时production MemoryControl op6尚未完成lifecycle/Endpoint/Buffer联合发布，不能提前占用provider range。
- **Progress / Architecture correction（2026-08-28，MemoryControl op6 kernel composite）**：kernel-private
  production-shaped op6现已闭合profile target与联合发布机制。materializer在initial producer gate把每项
  `(owner root, profile key, target slot)`绑定到exact initial Endpoint ObjectRef，按mint时声明总数和canonical
  顺序暂存在唯一MemoryControl Prepared journal；Ready把binding digest与registry/StartFact/control epoch一起
  激活并写入BootGeneration ledger。op6每次从owner当前slot重读Occupied Endpoint/Invoke grant并要求ObjectRef
  与初始generation全等，因而Close后复用同slot不能重定向machine profile；provider继续从该exact Endpoint
  live route派生，不复制route权威。普通/initial MappingId限制在`(0,2^32)`，runtime provider MappingId精确等于
  `VirtualLayoutReservationId.raw()`；provider record新增`CustodyLatent` population，表示range已保留但无PTE，
  InitialLayoutSeal明确拒绝它。首次事务在任何effect前预检两侧StartFact、profile/resident/layout/Endpoint、
  MM HandleTable和Buffer容量，随后只走invisible Buffer reserve → latent projection → Buffer Live → local handle；
  失败原子归还，lost-success按generation/owner/request定位原Buffer并全等核对profile、route、reservation/GVA及
  首次absolute grant后返回唯一原handle。host机制测试覆盖exact endpoint generation/digest、slot复用可见性、
  MappingId分域、latent record拒绝premapped provider和request恢复。公开op6仍不开放：下一门是把production
  Endpoint、resident、lifecycle、Buffer、MemoryControl owner以一个短生命aggregate接入formal trap，再让MM
  op4从`Unavailable`切到同一闭环；不得新增bridge、第二dispatcher或兼容路径。
- **Architecture correction（2026-08-28，non-DMA Endpoint bulk runtime policy ownership）**：审阅production aggregate
  后确认其中不存在且不应新增长期`BootRootPolicy` resolver；上一条“runtime内既有policy”的前提错误。完整已
  验证`MachineBulkBufferWindowProfile`只在source lease期由materialization source持有，因此现有
  MemoryControl Prepared journal必须在materializer retirement前接收完整typed profile、owner root的
  policy-set digest与exact initial Endpoint ObjectRef，而不是只保留key/slot/Endpoint。Ready按root复算集合digest
  并激活后，MemoryControl成为这些规范化不可变事实的唯一受信运行期所有者；MM registry仍是不受信投影。
  op6据此删除运行期`BootRootPolicy`参数。该修正不新增对象、store、bridge或ABI实体；完成journal修正、
  production trap联合借用和SYSTEM MM恢复闭环前，公开AcquireBulk继续fail closed。
- **Architecture correction（2026-08-31，non-DMA Endpoint bulk production route audit）**：上一条不能再表述为
  “已经完成”。当前代码里，MemoryControl journal确已保存完整typed profile、per-root policy-set digest与exact
  initial Endpoint `ObjectRef`，kernel-private `dispatch_bulk_memory_control` 也已存在；但 active formal
  trap 仍没有把 `MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW` 接到 SYSTEM MM current path。
  现有 MM active `Receive/Reply` 只覆盖旧的 `ReserveDeviceLayout` 零attachment闭环：
  `validate_formal_active_mm_received_invocation` 仍只接受 `MmSystemMemoryRequest::Reserve`，
  `validate_formal_active_mm_reply_request` 仍要求 `attachment_count == 0`，而 `AcquireBulkBufferWindow`
  所需的 result attachment 语义尚未进入同一条 active transport。换言之，`SnapshotControlBuffer` mechanism、
  typed `Close(Buffer)` 和 kernel-private op6 composite 已分别存在，但它们还没有在 SYSTEM MM 的
  `Receive -> SnapshotControlBuffer -> MemoryControl op6 -> Close(Buffer) -> ReplyCommit(DelegateExact)`
  当前代闭环里连成唯一 production path；`AcquireBulk` 继续 fail closed 仍是正确状态。这里继续遵守B3b2b/
  B3b2c的切片边界：B3b2b只开放op4 zero-request-attachment与exact one-`DelegateExact` result attachment的
  active transport和result custody，B3b2c才接入MM内部SnapshotControlBuffer、MemoryControl op6与typed
  Buffer Close连续性；两项均闭合前不得宣称production route完成，也不能把host机制测试、独立service adapter
  或artifact通过写成端到端证据。
- **Decision（2026-08-27，Native DMA/interrupt最小对象集）**：不新增DmaHandle、InterruptHandle或第二套
  event core。Device v1追加`BindDma=3`与`AcknowledgeInterrupt=4`；Bind只接受exact 40-byte control
  descriptor，其中的local BufferHandle必须解析为SYSTEM MM已经完成live pin且授予`Buffer.BindDma`的
  MM-backed window，VU不能提交pin id/page list/GPA/HPA。Device本身以唯一WaitSource发布
  `InterruptPending|Terminal`，ack只消费Wait观察到的exact sequence，physical source是否已清由HiveBase
  backend验证。M1不开放VU Unbind/Reset；退出/revoke统一由lifecycle执行queue/interrupt/reset → DMA unmap →
  backing unpin逆序闭包。private gateway为backing、binding、interrupt、terminal stop在既有0..=11后预留
  12..=24；多页backing只经每BootGeneration一个U=0、VU不可映射的4KiB control page传输，页地址由owner
  预绑定且HPA不入wire。下一实现顺序固定为：authority-free control-page codec与对抗校验 → 不可达private
  DMA transport → interrupt claim/WaitSource机制 → lifecycle stop/release → 最终BootGeneration原子接线；
  任一前置切片都不单独开放production Device trap。
- **Progress（2026-08-27，Native DMA wire与control-page codec）**：shared ABI已固定Buffer
  `Read/Write/BindDma`位、Device `BindDma/AcknowledgeInterrupt`编号、40-byte bind descriptor及
  interrupt readiness mask，runtime只提供typed request/result回验。private gateway编号已append到24，
  authority-free 4KiB DMA control-page codec已拒绝错误version/shape/phase、零digest、重复page或operation、
  隐藏record/tail bytes及backing/phase漂移。新增function在production HiveBase dispatcher和现有fixture中
  仍统一`WrongState`，尚无BootGeneration page owner、真实backing transport、interrupt claim route、
  MM-backed Buffer producer或Device Ready；因此本切片不改变production reachability。
- **Progress（2026-08-27，private DMA transport mechanism）**：HiveBase现有pin/binding authority已由
  不可达的generic private dispatcher闭合function 12–21，backing prepare/commit/abort经唯一control page，
  unpin/release与binding prepare/commit/abort/unmap/release经exact register receipt和既有tombstone恢复。
  `DeviceGenerationOwner`直接实现kernel内部DMA gateway trait，只保存一个generation-local transport journal；
  畸形或丢失response后只允许同一request重试，terminal/commit完成后才scrub control page。MMIO的
  `reconciliation_operation`与private transport journal双向互斥，不能在同一owner中并存两条不确定事务。该机制已有shared、
  HiveBase authority fixture与kernel hostile-wire host证据。后续切片已接入formal HiveBase dispatcher并把
  BootGeneration control token纳入SoS aggregate三态owner；production Device trap仍fail closed的原因现已
  收缩为formal raw producer、初始handle、op5/Device route与driver artifact尚未原子可达。
- **Progress（2026-08-28，formal HiveBase DMA backing/binding endpoint）**：boot-private control backing
  现固定前三个4KiB页分别为SBH1 mailbox、resident scratch和generation-local DMA control；formal VS
  bootstrap只映射这三页为U=0/RW/NX，第三页之后保持unmapped。HiveBase唯一formal owner现直接持有bounded
  backing-pin与binding ledger，并在Frozen inventory和exact trap provenance下把function 12–21接到真实
  resident arena：prepare以resource workspace、GPA和Acquire operation重解ContentLive semantic页，Prepared/
  Live pin硬阻断Scrub与reuse，exact unpin后才解除。QEMU NoIommu backend只接受连续
  DriverPrivateBounce并从HS-owned arena backing生成binding-scoped device address；IOMMU不得走该路径。
  formal host/cross/ELF/debt门通过且债务未增长。随后SoS production已按上一条把generation page token、
  gateway session和operation namespace纳入唯一aggregate三态owner；MemoryControl op5、Native Device trap、
  driver artifact和Ready仍fail closed，下一门是让formal raw BootGeneration producer实际驱动Frozen arm与
  PM/MM/Device启动链，而不是再造fixture、占位owner或第二套dispatcher。
- **Progress（2026-08-27，interrupt claim/WaitSource mechanism）**：shared新增opaque generational
  `DeviceInterruptRouteId`与exact claim grant，普通claim拒绝0和`u64::MAX`。HiveBase现按每个live physical
  lease至多一个route保存独立route epoch、单调claim sequence、`Claimed/Delivered` pending和最后一个completion
  tombstone；function 22/23由不可达private dispatcher实现严格零槽、Busy、六元组和exact-idempotent完成语义，
  pending claim禁止lease先进入Revoking。kernel把MMIO/DMA/interrupt统一收束进同一个generation-local transport
  journal；Device内部可预装唯一WaitSource，首次claim绑定route，HS claim sequence直接成为ReadinessSeq，ack只
  清level而不递增。读取或完成回复损坏均保留原journal，同tuple重试不会重复wake/complete；route、lease、epoch、
  sequence、reserved word漂移全部fail closed。shared 88项、kernel 414项host测试以及formal host/cross/ELF/debt
  门已通过。该切片仍没有PLIC/IMSIC backend、VSEIP注入、VS external trap、Terminal/detach/reset闭包和
  BootGeneration初始Device wait publication；production function 22/23与Native wait/ack继续关闭。其后的
  lifecycle stop/release闭包见下一条，仍不能直接跳到driver artifact或trap可达性。
- **Decision / Progress（2026-08-27，Device lifecycle stop/release）**：Device Terminal不使用普通claim的
  `N+1`，而是一次推进到保留值`ReadinessSeq=u64::MAX`与唯一`Terminal` level；等值重试不重复wake，
  后续hardware claim在数值上不可接续。唯一revoke前缀在同一个kernel gate内完成全部本地preflight、
  Terminal publication/registration终结、interrupt facet `Armed -> Closing`与exact exit/revoke operation
  固化；之后Native wait/ack关闭。HiveBase允许这一受信路径把带pending claim的lease推进到Revoking，
  但只有private function 24可以通过不可失败backend commit完成queue/device quiesce、reset、route detach、
  遗留claim消费与physical lease terminal release。function 24 request固定为
  `[physical,lease,lease_epoch,resource_revision,operation,0]`，回复丢失从Released tombstone恢复同一grant。
  kernel取得并全等验证grant以后，才在不可失败本地commit中销毁无registration的WaitSource、推进source
  generation、把facet变回Unarmed并发布Device Revoked。任何不确定结果保留Closing/Revoking和同一generation
  transport journal；不增加reset handle、stop receipt对象或兼容路径。本决定仍是production-unreachable
  mechanism。实现已在WaitCore加入exact-idempotent Terminal publish与terminal-source destroy preflight，Device
  加入Closing facet，generation owner以同一`Stop` journal串行BeginRevoke/function 24，HiveBase以fallible
  preflight + infallible commit消费遗留claim、detach route并生成Released tombstone。host测试覆盖Terminal重试、
  普通claim不可接续、function 24脏回复、Native ack关闭和source generation推进；formal host/cross/ELF/debt门
  通过。真实platform backend、BootGeneration owner publication和trap cutover完成前function 22–24继续fail closed。
  Device 独立机制到此结束；后续 host composite 已让 `PRODUCTION_WAIT_SOURCES` 计入四个 Device
  WaitSource，并使 `ObjectAuthority` 委派 exact Device wait。`DeviceGenerationOwnerSlot`与真实预绑定DMA page
  token现已成为`ProductionRuntimeAuthority`字段，但formal raw producer和初始Device handle仍须整提交时一次
  收口；不能据此单独开放PLIC/IMSIC或Device trap。
- **Progress（2026-08-27，SYSTEM MM最终private registry Candidate）**：shared verifier现把通过canonical
  stream校验的header/root/object/page投影为不含borrow/capability的owned records，并新增root/object/page
  跨记录identity、range、source/content policy、resident uniqueness与namespace high-water闭环。SYSTEM MM
  artifact在BootWired静态零页中先完整preflight actual counts与record提取，再原地填充有界initialized prefix，
  最后一次发布Candidate；不保留window pointer、不复制serialized ceiling，也不在bootstrap stack构造最大值。
  Candidate形成前的immutable parse/build失败保持Vacant；形成后任何Ready普通错误都保留同一Candidate与
  ready-contract digest，yield后等值重试，因为错误面不能证明window仍为Armed而非已进入不可重开的Closing。
  lost success同样由exact-idempotent重试恢复。host证据覆盖source buffer释放后的record所有权、容量失败零修改、
  Candidate单调激活与真实kernel stream；formal cross/ELF gate中的MM artifact为448-byte plan、270,336-byte
  image。剩余C3债务是把该真实adapter接入production current-execution/handoff/HiveBase composite、闭合
  MM D90/代取消的Armed/Closing terminal回收，并与现有C3根收进唯一runtime aggregate；在唯一owner/statics到位前
  production router继续fail closed，不能用host fixture或fake global冒充接线。
- **Progress（2026-08-25，boot root lifecycle 容量前置）**：actual root lifecycle capacity
  已进入唯一 `BootRootMaterializer` journal，且成为 mapping/resident/page reservation 的硬前置。
  materializer 先按 canonical root index 接管 exact Building AddressSpace，再由 lifecycle 同时
  占住真实 Process、首 Thread、StartPermit、LaunchAuthority、kernel-minted LifecycleEpoch、
  quiescent 且足够大的唯一 InitialHandleTable 与 production Process/Thread reservation；全部 root
  成功后才允许进入原有 mapping/page capacity。新 `BootReserved` 状态不产生 RawHandle、
  ProcessHandle 或 synthetic caller/PM table，普通 lifecycle query/Stage/Commit/exit 一律
  fail-closed。任一后续 root 容量不足使整代 terminal-failed，rollback 在页→mapping→object
  清理后逆序消费 exact root launch token，再释放已清空的 Building AddressSpace；可失败 abort
  preflight 会把 move-only token 原样退回 journal。rollback receipt 现记录 actual root-launch 与
  AddressSpace 释放计数，digest 绑定四类对象、LifecycleEpoch 和 AS identity。host 证据覆盖第二
  root lifecycle 容量不足发生在任何 mapping/resident 发布前、失败后禁止重试、一个 launch
  reservation 与两个已接管 AddressSpace 精确归还，以及 abort preflight 失败后 exact token
  可重试。当前仍未把 `BootReserved` 原子推进为 sealed lifecycle draft/InitialHandleTable snapshot；
  下一切片只能在同一 journal 中完成该转换、失败时按 D90 语义 handback，再构造真实逐 root/
  联合 materialization receipt，不能增加普通 StartPrepare 旁路或第二张 handle table。
- **Progress（2026-08-21，M1 形态重置）**：D114 已恢复 PM-first：BootGeneration bundle/RootImagePlan 来自 raw disk 受保护 boot slot，kernel verifier 准备 pager-exempt Wired roots 但只先提交 PM；PM initial table 持有其余 exact StartPermits 并按 DAG消费。root 数量不硬编码，QEMU loader 不再提供 bytes。M1 root terminal failure使generation unhealthy→受控重启；SYSTEM MM只有在`MmStarted + exact Armed`的首次Ready前窗口才允许以可恢复初始化报告保持pending，`MmStartFailed`不属于该窗口。原地replacement/role lease/multi-generation后置。
- **Depends on**：LIFE-1、MM-1、HiveBase boot-only block reader。
- **Goal**：实现受限 boot-only raw-slot 读取、bundle 验证、BootGenerationId、PM genesis commit、任意有界 RootProcessSpec 的 Wired AddressSpace/stack、PM initial StartPermit set 和 exact StartAfter DAG；BOOT-1 只实现角色无关机制，不实现各 root 服务。C3集成exact `PM/MM/block/rng/raw-store/Entropy`六根bundle；C4以新generation原子加入Package/Identity/Credential/assembler与catalog，完成无用户准备；C5加入交互Terminal Provider后通过真实 enrollment/admission 启动首个 normal 用户程序。正式 block driver Ready 后撤销 boot reader。
- **Required gates**：T3–T6；boot reader越界/写普通区域失败、缺失/重复kernel pair与错误bootstrap
  ABI失败、kernel mapping overlap/alias/W+X/错误entry/guard失败、只先PM、root permit不可改写/重复、
  role数非固定、kernel/root image或grant不可替换、QEMU loader bytes缺失仍从raw slot启动、正式driver
  后boot reader失效、PM/root death使generation unhealthy、persistent store失败进入显式recovery。
- **Deletes**：PM 扫描镜像/目录、固定 PID 启动表、runtime NORMAL/VERIFY 选择。

### STORE-1 persistent raw store 与 BootSession

- **Status**：`ACTIVE`
- **Architecture**：`docs/architecture/storage/persistent-raw-store.md`；线级格式为
  `docs/interfaces/storage-formats/raw-store-v1.1.md`。
- **Evidence limit**：2026-08-23 撤回的旧 `DiskBackend` 仅保留 host 去重/分区/重挂载机制证据；当前正式 RawStore 另有 typed block data plane、mount/BootSession recovery、durable Receipt 与 Ready/Receive owner 接线，并有受限 C4 signed guest 出口及指定 Package/assembler consumer 证据。该证据不覆盖普通用户闭环、Grow、受权 Close、持续清理/物理回收或真实硬件掉电持久性；STORE-1 保持 `ACTIVE`，不标 `VERIFIED`。
- **Profile hard cut（2026-08-30）**：C3 raw-store只mount/recovery，canonical caller binding为空，
  ObjectPut staging slot/page count为零，ELF只保留read/write两块exact bulk mapping。十项
  `SOSRAWST/v1`格式、operation-id/Receipt和mount core可保留为无权威机制，但C3 resolver
  对所有caller恒返回`NotAuthorized`，业务handler与staging均不可达。C4必须以新
  raw-store PackageRevision/ReadyContract/RootImagePlan与exact十根generation原子加入
  Package/Identity/Credential/assembler四domain和四槽staging。下文2026-08-29历史记录中的
  “C3四domain”、“mapping 5 staging”及对应image/revision只是被本hard cut取代的中间证据，
  不是当前C3生产契约；不得因为保留这些历史将Package candidate计为完成。
- **Progress（2026-08-23，生产接入撤回）**：按用户裁决撤回 37e2bb1 的 raw virtio DiskBackend 生产接入（service-store/service-blk 接线与 run.sh 第二台 lore raw 盘），`pid_message_ipc` 债务回落至基线；lore raw disk 仅保留 host 侧机制证据（lore-store host tests），正式路径（EndpointHandle + DeviceHandle/BufferHandle）完成前不再进入生产 QEMU 服务链。
- **Decision（2026-08-28，raw-store v1 authority/format/root closure）**：NORMAL绝不自动format未知介质；
  raw store只消费block provider发布的normal namespace，且只能通过只对exact raw-store root开放的
  `DescribeNamespace`取得`[capacity_blocks,logical_block_bytes]`，不接触physical start、Device或boot
  protected prefix。disk v1固定4 KiB page、1 MiB对齐segment arena、双anchor、authenticated COW
  allocation/object/ref/receipt trees、两次Flush提交与durable Open/RecoveredOpen/Closed BootSession；
  object上限256 KiB、chunk上限64 KiB。旧`DiskBackend`的autoformat/half claim/512-byte superblock/
  RAM index不进入生产格式。raw-store root经SystemMemory的两条独立
  `MachineBulkBufferWindowProfile`取得block-read WriteTransferred与block-write ReadBorrowed Buffer；
  不新增VolumeHandle、Buffer服务或DMA旁路。实现门按Block Describe、mm-v4.1 bulk profile/composite、
  pure raw format core、离线provisioning、真实root/artifact与掉电矩阵推进；首门完成状态见下一条。
- **Progress（2026-08-28，Block DescribeNamespace）**：`SOSBLOCK/v1` append operation 4已完成
  authority-free request/typed reply、runtime Start/Reply、machine rule、ReadyContract与真实block root接线。
  exact raw-store caller通过后，driver在Endpoint–Buffer adapter、queue credit和VirtIO descriptor之前返回
  Ready时封存的`normal_capacity_blocks + logical_block_bytes`；失败reply保持全零，I/O reply继续scalar-free，
  且I/O adapter显式拒绝Describe。raw-store client artifact尚未存在，因此本切片只闭合provider；当时的
  下一门是SystemMemory/mm-v4.1 bulk profile与两枚directional Buffer，其完成状态见下一条。
- **Progress（2026-08-28，raw-store mount admission core）**：mm-v4.1两枚directional
  Buffer及其production MemoryControl联合发布门已经闭合；下一原子切片不直接接raw BootGeneration，也不
  复用legacy `DiskBackend`。先在authority-free共享格式核心中实现namespace geometry、Anchor A/B exact
  codec/唯一最高generation选择，以及`8192..1 MiB`保留前缀的有序流式全零证明。该核心只返回已验证数据
  fact，不选择设备、不执行I/O、不自动format、不发布Ready。B+tree/transaction/object closure、offline
  provisioning与root I/O state machine继续作为后续独立切片，禁止用“anchor可解析”冒充mount完成。shared
  core现已实现上述strict codec/selection/stream verifier并覆盖overflow、CRC/padding/marker、pointer越界、
  半root pair、session漂移、双anchor歧义/历史倒退与保留区缺口。下一子切片先闭合四棵tree的单页
  envelope、digest trailer、固定entry/key/value shape；再以selected anchor为根完成跨页closure和transaction
  对账，不能让一个局部有效page自行成为reachable事实。单页子切片现已完成：shared core严格验证96-byte
  header、页尾digest、zero tail、level/entry容量、internal child、全零导航保留区以及四类key/value固定布局，
  并拒绝错误kind、重复/倒序key、self child、record page count和receipt reserved漂移；下一门收束为
  anchor-rooted bounded tree walk与transaction binding。tree walk不建立容量相关visited set，而以strict
  level下降、separator=child exact max、互斥key range、nonempty page和internal child全序证明cycle/alias
  不可成立；v1最大49 fanout/level 7导出337项固定pending上限。该walker现已完成并覆盖错序重试零推进、
  two-leaf正向closure、重复child alias与separator range漂移。transaction的文档前置审计发现
  “完整proposed anchor digest”与anchor内transaction digest构成不可计算哈希环，且无leaf清单的Merkle
  root没有恢复价值；v1已改为绑定目标A/B槽的non-circular proposed-anchor intent digest，以及count+严格
  offset升序pair的流式canonical write-set digest，不新增manifest实体。该624-byte transaction page的
  authority-free exact parser、八类session transition、selected-anchor binding与write-set verifier现已完成，
  并覆盖摘要环消除、目标slot域分离、proposed fact漂移、hidden tail、重复pair零推进和全部operation transition；
  object前置审计同时发现普通page pointer仍可占用每个segment的generation-header页，以及raw payload与
  metadata digest trailer冲突；已恢复为segment第0页只可隐式定位、普通data page从1开始，payload digest
  外置且覆盖完整4096 bytes。object v1同时固定为2144-byte header（96-byte facts + 64 digest槽）、连续且
  不跨segment的1..64 payload pages、offset由index推导、末页zero tail与只覆盖真实bytes的RawObjectId；
  authority-free header/record verifier现已实现，覆盖empty object、跨segment、unused digest、错offset重试、
  末页脏tail与whole-id漂移。allocation前置审计又固定96-byte immutable segment-generation header，区分
  root-reachable `live_pages`与包含header/未回收垃圾的物理`charged_pages`，anchor charge必须是全tree
  checked总和。实现连续index门时发现little-endian整数不能使用raw 40-byte lexicographic comparator；v1已
  固定四类tree-specific tuple order，并统一页内/separator/walker range。segment header parser与leaf局部
  计数门现已完成；root walker也改为签发不可由局部parser构造的walked-page fact。allocation inventory
  closure现已用固定41项journal闭合完整index/header/charge并绑定selected root；下一门是按segment反向核对
  四tree/object/transaction actual live pages与leaf声明，再完成receipt/ref/object关系及write-set diff。
  对抗性审计进一步固定了这一门不能只比总数：raw-store必须使用按committed segment checked分配、每segment
  不超过512 bytes的private physical-page ledger，区分page role及current/base claim，拒绝跨root alias并
  允许同generation write-once COW page的exact snapshot共享。非formatter generation必须遍历last
  transaction的base trees；`live_pages`是current roots/object records/transaction与base tree pages的并集，
  base-only object record不形成旧snapshot。write-set精确等于current-only tree pages、current/base object
  entry merge得到的新record pages与本generation新header，禁止另建持久manifest或概率集合。
  ledger第一实现切片已把allocation verifier改为消费exact segment-count caller scratch和selected-root全部
  internal/leaf walked pages，逐段闭合header generation、实际claim与live count；重复页、scratch漂移、
  tree/header generation漂移失败。第二切片已要求current Allocation closure先完成，再以selected-anchor
  binder的transaction fact固定base roots；current/base四类tree只接受walker fact并逐root核对page/leaf
  closure，同kind COW页只计一次，不同role alias失败。第三切片已让Object walker签发root-bound entry，逐项
  绑定strict header并原子登记header/payload slots为ObjectRecord/current；current tree关闭且entry/header
  计数全等才关闭current-record阶段，payload内容保留按需验证。第四切片已用至多两张leaf、16 KiB固定scratch
  对current/base Object entry做线性merge；exact既有record补base位，new保持current-only，base-only不计live，
  merged位和三类计数拒绝跳过/重放。第五切片已从这个完成态ledger按物理offset重建canonical write-set：
  新segment header消费inventory digest，current-only tree按exact kind/offset/generation重读，new record只重读
  header并从认证digest表原子加入payload pairs；不增manifest、不读取payload内容，错误request与count不足均
  零推进，最终仍与selected transaction count/digest全等。第六切片已实现Ref/Object悬空关系：root-bound
  Ref entry逐项驱动current Object closure上的最多八层exact digest lookup，ledger按typed Ref key严格升序和
  actual leaf entry count拒绝悬空、跳过、重放与跨root fact，不建立全量反向索引。formatter generation 1可
  完成physical-page closure。第七切片已闭合Receipt/transaction exact关系：root-bound Receipt fact只能在
  current tree关闭后与selected transaction的domain、operation id、request digest、business kind及current
  anchor generation全等消费；系统事务只允许current/base Receipt root不变，provider结果语义不下沉到格式
  core。第八切片已用唯一final finish门把write-set closure、全部关系门与逐段live/charge exact联合成普通
  generation physical closure：它重绑store/generation/transaction/write-set全部identity，checked charge与
  anchor bytes全等，成功后清空segment scratch；formatter沿同一fact shape使用全零transaction/write-set pair
  但保持独立入口。至此authority-free mount admission格式核心闭合。第九切片已新增独立host-only
  `provision-raw-store`：它生成standalone normal-namespace generation 1，支持multi-leaf/internal Allocation
  tree，逐段从实际page布局导出header/live/charge，以全零inactive anchor/reserved prefix起步，并在同目录临时
  文件上重新走完整shared formatter closure后才sync/不覆盖发布。boot raw builder、legacy lore store与NORMAL
  autoformat均未接入。第十切片已固定`SOSRAWST/v1`九个direct Start request的exact inline/descriptor/
  attachment shape、domain不入payload与CAS create canonical规则，并生成canonical root index 4的五槽
  `ProcessSelf / provider / BootMonotonic / block client / SystemMemory client` InitialHandlePlan及machine
  publication policy。两个独立bulk profile只接受从root plan导出的不同mapping index，分别把block-read
  Buffer设为`WriteTransferred`、block-write Buffer设为`ReadBorrowed`。第十一切片已增加独立raw-store
  linker与Native root package：offline producer只接受两个唯一absolute marker各自命中不同的exact一页
  `ZeroedPrivate RW+NX` load mapping，formal ABI门实际构建ELF、检查marker并经`raw-store-v1.1` package/
  provenance producer重验。第十二切片已把真实entry接到BootMonotonic、SYSTEM MM与block Endpoint：它用
  两个stable request id取得profile 1/2的typed BulkBufferWindow，逐项核对返回Buffer的owner GVA和exact一页
  长度，再发起scalar-free `DescribeNamespace`并以`RawStoreGeometry`关闭块大小、容量overflow与16 MiB下限。
  MM Pending/调用deadline/clock epoch换代只重试原request；任何错误reply kind、GVA/长度漂移、provider拒绝或
  noncanonical结果都在Ready前失败。为保持正式Native ELF零重定位，双Buffer对象是ELF-local symbol，offline
  package只依赖linker发布的absolute markers；完整formal ABI/cross/ELF/debt门已验证System V PIE、无runtime
  relocation和双mapping `3,4`。第十三切片已完成第一段真实mount读取：root将4 KiB绝对offset按live
  logical block size checked换算为LBA/count，每页用read Buffer的canonical Borrow descriptor执行Start，只有
  terminal typed Success、TakeResult、Close与`WriteTransferred` custody归还后才观察owner bytes；调用
  timeout/cancel/QueueExhausted只在归还后重试同一只读页。Anchor A/B分别复制到两个独立栈页后执行strict
  newest selection，`8192..1 MiB`再按254个递增4 KiB读取流式完成全零证明。第十三切片结束时entry仍明确
  提交typed `MountClosureUnavailable`，尚未读取selected transaction或完成physical-page closure。
  第十四切片把真实读取推进到Allocation inventory与selected
  transaction binding：M1 package将1 GiB committed capacity、1023个segment entry及实际静态ledger字节数
  纳入ReadyContract，超过上限以`ResourceExhausted`失败；这只是当前BootGeneration的private-scratch机制
  上限，不是格式/ABI/workspace容量上限。root以静态337项walker串行读取selected Allocation tree，每个leaf
  立即驱动全部segment header read，并在tree/index/store/generation/digest/live/charge完整闭合后返回持有exact
  segment-prefix scratch的physical ledger。generation 1经独立formatter finish关闭；普通generation再读取并
  绑定last transaction，且只有Allocation closure关闭后才将transaction登记进同一ledger。当前root随后仍以
  `MountClosureUnavailable`失败并scrub ledger。第十五切片继续使用同一ledger关闭base Allocation与Object
  current/base集合：base Allocation异根才重走tree，同根直接把current claim升级为共享；Object异根使用两枚
  固定337项walker和`RawStoreObjectMergeVerifier`的双leaf窗口交错推进，同根只读一次，空root不伪造closure。
  每个current entry在existing/new分类后读取并strict解析exact object header，用同一fact同时登记连续
  header/payload物理槽与merge归属；不预读payload内容，也不建立全量对象索引。current header计数、两侧tree
  closure、逐段generation/live预算及merge closure全部闭合后，root仍以`MountClosureUnavailable`失败并scrub
  ledger。第十六切片关闭Ref/Receipt关系：current Ref walker用一页4 KiB稳定副本保留leaf facts，每条Ref都从
  已闭合current Object root启动最多八层exact digest lookup，只有全部object id存在且entry数与tree closure
  全等才关闭ref-binding；base Ref异根只补physical union，同根不重读。current Receipt walker同样只保留一页
  和唯一matching entry，业务transaction必须在完整tree closure后由ledger重核domain/operation/request/
  generation以及current/base root变化；非业务transaction保持root不变，异根不会被receipt entry洗白。base
  Receipt异根也完整遍历。第十七切片直接用同一ledger驱动canonical write-set replay：按segment/offset严格
  升序加入本generation的segment header、current-only tree页和new object record；tree/header逐页重读，new
  record的payload pair来自再次认证的header digest table，payload bytes仍按架构留到真实对象读取时校验。
  replay与selected transaction的count/digest全等后，消费ledger的`finish_generation`再次核对全部关系门及
  逐段live/charged exact并签发唯一physical closure；formatter则走独立零write-set finish。当前root只在此后
  以`MountClosureUnavailable`失败；剩余闭包是durable BootSession recovery、服务状态owner与Ready发布，
  physical closure本身不授权读写或挂载。第十八切片进一步把finish结果收束为
  `RawStoreAdmittedGeneration`：可复制closure留作data fact，owner继续独占并在drop时scrub同一segment
  ledger，使下一代allocation COW必须消费已验证的generation/charge/current-base归属，而不能先丢弃事实再
  建第二套全盘恢复路径；root与离线formatter producer均已切到该类型。第十九切片在同一authority-free
  shared core中加入BootSession authoring：只能从该owner机械选择Open/RecoverOpen，checked递增generation、
  session与unclean facts，以proposed generation作为内部operation id并由base anchor/proposed intent派生
  request digest；完整Allocation tree COW保留既有charge、排除旧transaction live claim并加入新tree/
  transaction，必要时生成Free→Active的新segment header。API将严格offset升序write-set页、独立transaction
  页与exact inactive anchor分成三个阶段，离线formatter对16/64 MiB单leaf/多leaf镜像重新构造、复算write-set
  并完成新anchor/transaction binding。该切片不持有block authority且未改变production failure：下一切片
  才在真实root中按`write-set + transaction -> Flush -> inactive anchor -> Flush`接入Write/Flush和durable
  receipt，在此之前仍必须返回`MountClosureUnavailable`。第二十切片完成这条真实block执行路径：M1
  1023-segment ceiling机械导出并纳入Ready contract的exact 26项authoring scratch；root用profile 2
  ReadBorrowed Buffer逐页写严格有序write-set与transaction，第一次Flush成功后才写inactive anchor，第二次
  Flush是唯一磁盘线性化点。只有provider明确QueueExhausted/Cancelled才重试，CompletionUnknown及所有其他
  不确定终结均fail closed；若descriptor snapshot关闭失败但Invocation已创建，仍先settle/TakeResult/Close
  该调用，禁止遗失可能的设备效果。正式Native package保持零重定位和mapping 3/4，镜像增至552960 bytes，
  formal host/cross/ELF/debt门通过。第二十切片结束时在第二次Flush后仍刻意报告
  `MountClosureUnavailable`：base ledger尚未
  原子晋升为proposed service owner，所以下一切片必须先闭合这一内存线性化点，再发布Ready/进入只读服务；
  不得直接拿旧owner或authoring plan冒充mounted generation。第二十一切片已经闭合该内存线性化点：
  `RawStoreAdmittedGeneration`被BootSession plan线性消费，不能在提交侧保留第二个base owner；第二次Flush
  typed success以后，root才消费plan并对proposed anchor/transaction/write-set与逐segment fact/claims执行
  完整预检，随后原地更新同一ledger并返回新generation owner。错误路径消费唯一owner并scrub完整scratch，
  不会留下half-promoted ledger；成功路径的live/charged、current/base tree和active anchor转换已有Open与
  RecoverOpen host test，且额外覆盖损坏transaction导致的失败原子清理；离线formatter verifier也在16/64
  MiB单leaf/多leaf镜像上消费同一纯晋升算法并重核anchor/transaction/write-set identity。该纯方法不证明
  I/O，正式调用位置仍被锁在第二次Flush之后。formal host/cross/ELF/debt门通过，Native package为561152
  bytes，mapping仍为`3,4`。当前production只剩长期service state与Ready发布未闭合，因此晋升成功后改为
  typed `ServiceUnavailable`。对抗复核同时确认不能在这里只接四条只读operation就发布Ready：现有
  ReadyContract和machine Endpoint policy已经绑定当时定义的九条operation，caller→StoreDomain、domain charge、
  对象/Ref运行时读取及五条mutation均未实现，永久返回`Unavailable`不构成服务就绪。第二十二切片已经固定
  初始九条operation的provider status、request-bound success reply、Session/Ref exact observation wire和Native
  typed reply commit；reply schema revision与两个observation size进入ReadyContract digest，未知status、失败
  scalar/attachment、CAS sequence跳跃、read under/over-report及observation漂移均有fail-closed反例。formal
  host/cross/ELF/debt门通过，Native package revision为
  `fec62b809f15d329023fc98b316ba4ac9a79d5446ec13568b9b86b82040d5c70`、image为561152 bytes、mapping仍为
  `3,4`。后续继续闭合只读data plane与mutation，全部装入同一个promoted owner以后才一次提交Ready。禁止
  增加临时read-only interface/opset、兼容分支或第二套mount owner。
- **Decision（2026-08-29，StoreDomain/charge与对象释放闭包）**：对抗审计确认九条接口无法同时实现
  Package Store GC与真实`domain_charged_bytes`：ObjectPut可永久增加domain占用，却没有解除占用的持久操作。
  raw-store v1因此在首次Ready前直接定稿为十条operation，追加`ReleaseObject`，不保留九条兼容opset。
  base StoreDomain只用低63位；Ref tree高位内部namespace保存
  `(base_domain|2^63, exact object id) -> (same object id, fixed marker 1)`claim，复用现有Ref tree而不
  新增第五棵树。ObjectPut按domain幂等建立claim；ReadObject与RefCAS都要求同域claim；Release对该domain
  business Ref做有界扫描并且只在无引用时删除claim，任何反向缓存都不成为持久authority，
  domain logical charge按distinct claim的`record_pages*4096`计算，跨domain物理去重不免除logical charge。
  C4 caller mapping固定Package/Identity/Credential/bootstrap assembler到持久domain 1/2/3/4，并与policy
  revision、role顺序一起进入ReadyContract；resolver核对当前BootGeneration和SYSTEM workspace，绝不把
  RootRoleId直接当domain。Session继续报告全局physical charge，DescribeCapacity只报告调用domain logical
  charge；物理GC须等所有claim和current/base/in-flight引用消失。第二十三切片已经落typed domain policy、
  claim canonical marker、第十条request/reply/transaction/receipt与唯一十项operation常量；
  C3继续使用空binding和零staging，上述四项exact mapping只能随C4新raw-store revision生效；
  ReadyContract和QEMU machine Endpoint policy由测试逐项全等，拒绝再次出现“Ready声明十项、机器只准九项”
  的漂移；Receipt parser同时拒绝未知status、失败非零result和operation-specific成功结果漂移。shared 173、
  packaging 32、runtime-native 3、system-services 22项host测试及formal host/cross/ELF/
  debt门通过；Native package revision为
  `752b5119352070cb54a0e95d50a1eb4ba24a2d254302ad1e7113cc611db04b1f`、image仍为561152 bytes、mapping仍为
  `3,4`。下一切片必须先给mount ledger补business Ref→同域claim关系与按claim重算logical charge，再进入
  Object/Ref运行时walker；这两项未闭合前继续保持`ServiceUnavailable`。
- **Decision（2026-08-29，selected transaction exact identity）**：只读对抗复核确认final physical closure
  的内容检查成立，但ledger只保存`selected_transaction=true`，write-set和finish再次接受调用方传入的
  `RawStoreSelectedTransaction`，类型层没有直接证明它就是ledger此前消费的页。下一独立切片删除该冗余布尔
  状态，改为保存exact transaction offset/page digest；首次observe、BootSession durable promotion、write-set
  rescan、Receipt关系和final closure都必须读写/核对同一pair，并新增换绑负例。这个修正不引入新状态机或
  第二份manifest，也不与claim关系实现混做。第二十四切片已经删除bool并完成上述pair的全路径接线；负例
  构造同anchor但改变request digest并重算page digest的第二张合法transaction page，Receipt、write-set与final
  closure均拒绝换绑，BootSession durable promotion也断言原子替换为新pair。shared 173、packaging 32、
  system-services 22项host测试及formal host/cross/ELF/debt门通过；Native package revision为
  `55dc0a07dee322c42f38d474fbafec1c58474b0b8060e2ac68023706e2144796`、image为565248 bytes、mapping仍为
  `3,4`。下一独立切片回到business Ref→同域claim关系与logical charge重建。
- **Decision / Progress（2026-08-29，Ref/claim关系与logical charge closure）**：mount不建立第五棵树或
  持久charge索引。current Ref tree先完成anchor-rooted closure，随后第二遍按canonical key扫描；每个
  business Ref用同一closed Ref root对`(base_domain|2^63, object_id)`执行最多八页的exact lookup，每个
  internal claim则命中closed current Object root并按`record_pages*4096`一次计费。ledger拒绝缺claim、
  跨domain claim、claim/object漂移、重复/漏项及分类计数漂移；`RawStoreRefRelationClosure`绑定store、anchor
  generation、committed capacity、Object/Ref roots、business/claim counts与全domain logical charge总和。
  per-domain分布继续由Ref root承诺，`DescribeCapacity`后续按调用domain的连续claim range重算，可丢弃缓存
  不具authority。formatter产生空relation closure，Open/RecoverOpen durable promotion保留roots/counts/
  charge但更新generation。第二十五切片已接入production raw-store root的双遍扫描与typed Ref lookup；shared
  174、packaging 32、runtime-native 3、system-services 22项host测试及formal host/cross/ELF/debt门通过，
  Native package revision为
  `48a6b245b111b36d4a2aedff8491504dd6982eb72e13a898defb15d9922f24a5`、image为573440 bytes、mapping仍为
  `3,4`。下一切片进入长期generation owner和按需Object/Ref读取，不提前发布Ready。
- **Verification（2026-08-29，provisioner边界复核）**：只读审计提出的page尾越界风险经源码复核为误报：
  `data_page_offset`自`0083613b`起已经对`offset + 4096 <= committed`使用checked门，不只检查起点。本轮不
  改生产算法，只补exact fixture锁定首个data page、segment最后一页整页贴边、少一byte、跨segment和u64
  overflow；同时以`41 * 49^7`锁定v1最大八层Allocation tree恰好接受，增加一个segment必须返回
  `TreeTooDeep`。这两项保持为provisioner测试证据，不进入mount authority或格式字段。
- **Decision / Progress（2026-08-29，按需读取的完整认证与零部分发布）**：长期generation owner保留mount时已关闭的
  current Object/Ref tree closure，运行时lookup不能只凭root pair补造缺失page/leaf/key-range的临时fact。
  `ReadObjectRange`先证明caller domain的exact internal claim，再绑定current Object entry与header；即使只读
  一个区间也验证最多256 KiB的全部payload、zero tail和whole-object id，只将命中的最多64 KiB写入provider
  private staging scratch。全部成功并重新核对caller Buffer local window以后才一次复制，失败不得产生部分
  client-visible bytes。`ReadRef`只把同一current Ref closure中的exact低63位business Ref转成observation，
  internal claim不外泄。shared core现已让physical ledger保存closed tree closure并在BootSession晋升中保留
  Object/Ref closure；`RawStoreObjectRangeVerifier`联合relation、domain claim、Object entry/header和全量
  payload验证，仅暴露借用的staged prefix且drop清零，late-page corruption、跨页range、EOF零复制、超限与
  domain/root漂移均有负例；business Ref binding也保存store/generation/root/domain identity。formal shared
  177、packaging 33、runtime-native 3、system-services 22项测试及host/cross/ELF/debt门通过；Native package
  revision为`5d5efab34838752aaf04afdbedf9b9847ccab0b37fa9a70a08d1dc01dbcabfdc`、image为573440 bytes、
  mapping仍为`3,4`。本机制切片仍不接caller Buffer或发布Ready；十项operation继续要求由同一个长期owner
  一次切换。
- **Decision（2026-08-29，per-domain charge连续区间）**：`DescribeCapacity`不建立第五棵charge tree，也不
  每次重走全部Ref。它从closed current Ref closure对`domain|2^63`下界做唯一root-to-leaf descent，只沿
  root-bound parent cursor读取该domain的连续claim区间，越过domain立即结束；空区间charge为0。每个
  claim用current Object closure exact lookup并按`record_pages*4096`累加。扫描claim集合与完成Object绑定
  集合分别做canonical digest，finish要求count/digest全等，防止调用层跳项或跨domain补项。leaf view借用
  provider-private稳定4 KiB副本；任何未来缓存都必须绑定store/generation/Object+Ref roots/domain/claim-set
  digest，且不成为authority或Release判定来源。本切片仍只补pure core，不接Buffer/Reply或Ready。
- **Progress（2026-08-29，per-domain charge pure core）**：shared core已实现上述lower-bound descent、连续
  authenticated successor traversal、claim/Object双digest闭合与checked charge累加，并保留绑定store/generation/capacity/
  Object+Ref roots/domain的closure；覆盖跨leaf同domain、下一domain停止、错误page不推进、错误Object root
  可重试、漏绑claim拒绝、domain不存在与empty relation等测试。formal ABI门通过（shared 179、packaging 33、
  runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `e9340169643f738beb503238b72c925c5462bb64db2d9dfd98c48fcc3cc5d5b9`、image为573440 bytes、mapping仍为
  `3,4`。尚未接生产`DescribeCapacity` Buffer/Reply与Ready publication，这些必须和mutation owner一起闭合。
- **Decision（2026-08-29，mutation admission与receipt high-water）**：raw-store v1的Receipt tree对每个
  base domain只保留latest terminal entry；它既是去除无界历史的格式约束，也是该domain唯一durable
  operation high-water。每个mutation在任何Buffer/COW/I/O以前，必须从长期owner保存的closed current
  Receipt closure执行`(domain,1)` lower-bound认证查找：无项或id更大为Fresh，id更小为Stale，id相等只有
  kind与canonical request digest全等才Replay，否则拒绝。digest绑定store/domain/kind/operation id与完整
  语义字段，但ObjectPut chunk边界和Buffer handle不入摘要。RAM active table只负责每domain单in-flight互斥；
  不得替代Receipt裁决。
- **Progress（2026-08-29，durable mutation admission pure core）**：Receipt格式门现在拒绝同一domain在
  单leaf或相邻leaf重复出现，并只允许三类可持久terminal status；admitted generation只从自身保存的current
  Receipt closure创建私有verifier。三类mutation request已按canonical little-endian语义字段形成域分离
  digest，lower-bound查找给出Fresh/Replay/Stale且拒绝store/session/root/generation/page漂移；Replay返回的
  terminal entry仍只是已认证事实，不是新的写authority。覆盖摘要语义漂移、空树、错误root/page、同页/跨页
  重复domain及完整三态测试。formal ABI门通过（shared 182、packaging 33、runtime-native 3、system-services
  22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `46f6605a5f6e54cea93aa0aa03d0e990189d46a2a2c4619469bb852ea0ecd0ef`、image为573440 bytes、mapping仍为
  `3,4`。下一切片才建立caller-owned scratch上的canonical COW authoring与Receipt latest replacement；本切片
  仍未接生产receive loop、Buffer或Ready publication。
- **Architecture correction（2026-08-29，删除leaf cross-Merkle edge）**：COW前置复核确认，把right sibling
  offset/digest写入leaf并纳入page digest，会使目标leaf换址后连锁改写全部前驱leaf，与点COW目标冲突；该边
  也与internal root对全部leaf的认证重复。由于不保留旧格式，raw-store v1把tree header `40..80`固定为全零
  reserved，完整walk只使用internal child DAG。范围扫描改为最多七项的root-bound parent frame：保存exact
  parent offset/digest、level、已选child index与child pair，leaf耗尽后重读最近可前进的parent，再沿下一child
  的最左路径下降；不缓存页、不接受调用方提供的next pointer。先完成parser/walker/provisioner与domain-charge
  cursor的一致切换，再实现path-copy/split COW，禁止暂时保留两套leaf导航规则。
- **Progress（2026-08-29，root-bound successor cursor cutover）**：shared parser现将tree header `40..80`
  统一解释为reserved并拒绝非零值，full-tree walker只依赖internal child DAG；BootSession Allocation author与
  host provisioner不再生成cross-leaf edge。domain-charge verifier用最多七项private frame保存exact parent/
  selected-child identity，在leaf边界重读parent；覆盖两层树内同parent前进、child耗尽后回退grandparent、
  下一branch最左下降、错误后继页零推进和旧导航字段拒绝。formal ABI门通过（shared 182、packaging 33、
  runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `3c67cc8a491f9159597e62371632e4a287ffa2fd83de70c3925427c4c83a7340`、image降为569344 bytes、mapping仍为
  `3,4`。旧leaf导航格式不兼容也不保留读取分支；下一切片可以在单一Merkle DAG上实现path-copy/split COW。
- **Architecture correction（2026-08-29，Fresh admission exact binding）**：COW前置复核发现公开
  `Fresh`标签不足以约束下一步写入。mutation admission现必须返回字段不可由调用方构造的typed fact，绑定
  store id、anchor generation、committed capacity、current Receipt root与完整canonical intent；后续author
  只能同时线性消费同一`RawStoreAdmittedGeneration`并逐字段核对该fact。Replay/Stale不产生写规划fact，
  active RAM mutex也不能补造。该修正与path-copy author一并进入下一pure-core门。
- **Progress（2026-08-29，Fresh admission exact fact）**：shared core已把`Fresh`收束为私有字段的
  `RawStoreFreshMutation`，由同一个Receipt root-bound verifier在空树、domain不存在与latest id较小三条路径
  统一生成，精确绑定store/generation/capacity/root/intent；覆盖字段绑定、空root与三态回归。formal ABI门
  通过（shared 182、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store
  SYSTEM revision为`4db76cd083254a951a7221317729a720322d56424c3730461b3a8b0ec3ee7307`、image为
  569344 bytes、mapping仍为`3,4`。本切片不生成COW placement、不接block I/O或Ready；下一author必须同时消费
  admitted owner与exact Fresh fact，不能恢复成caller-supplied布尔许可。
- **Decision（2026-08-29，Receipt COW source与admission共用一次下降）**：不建立第二套“查找后再读路径”
  verifier。non-empty Receipt root的admission无论目标domain是否落在closure key range内，都下降到实际目标叶，
  将最多8个exact authenticated page复制进caller-owned scratch，并保存private leaf lower-bound index与
  insert/replace判定；每层复核parent-derived child offset/digest、level和separator range。Fresh结果借用该路径，
  Replay/Stale清除路径；后续author不得接受caller-supplied path/offset/index。空root产生零页路径。
- **Progress（2026-08-29，bounded Receipt COW source capture）**：shared mutation admission已按上述单次下降
  契约切换，公开scratch上限为8页；覆盖两层树中间domain插入、latest entry替换、错误child零推进、short
  scratch拒绝、空root以及Fresh/Replay/Stale回归。formal ABI门通过（shared 183、packaging 33、
  runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `ab72541c90fa473b1e9a24ef45e2b48e1ba7a7cea9f937863828780bf3e88444`、image为569344 bytes、mapping仍为
  `3,4`。当前仍不分配新page、不渲染replacement/split page、不更新Allocation tree/transaction/anchor；
  下一pure-core切片从该私有路径推导canonical path-copy/split输出。
- **Decision（2026-08-29，typed Receipt terminal与pre-placement shape）**：Receipt author不接受raw
  provider status/result words。Fresh path只接受ObjectPut New/Deduplicated、RefCAS nonzero new sequence、
  ObjectRelease aligned domain charge及后两者的NotFound/Conflict，并由core派生next generation与线级结果。
  placement前从leaf向root计算split；39项leaf固定20/19、50项internal固定25/25，root split新增一级，level 7
  overflow无副作用拒绝。shape只记录私有path、terminal、split bits/page count/root level，不携带物理authority。
- **Progress（2026-08-29，Receipt COW terminal/shape pure core）**：shared已实现operation/terminal闭集、result
  canonical复用验证、insert/replace计数和最大17页的split传播上界；覆盖两层无split、满38项leaf append形成
  3页新root、replacement不split、durable failure零result及错误terminal/零sequence拒绝。formal ABI门通过
  （shared 184、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store
  SYSTEM revision为`8fdc00dc32f6c3247e222ac3311dffceb20206373ba3b2f39c6bfb5d97d96814`、image为
  569344 bytes、mapping仍为`3,4`。尚未分配offset、渲染新页或联动Allocation tree；下一切片由整事务owner
  消费shape并确定所有business tree placement。
- **Progress（2026-08-29，shared单特性测试cfg收口）**：`system_boot`中仅属于`boot-handoff`的
  raw-store boot-domain断言已精确回收到该feature域；`raw-store-format`单特性158项、
  `boot-handoff,raw-store-format`组合171项均通过。该修复没有改变storage格式、运行时设计或生产符号。
- **Progress（2026-08-29，owner-derived Receipt COW layout）**：shared core现从exact admitted owner、
  authenticated Fresh path与terminal shape派生最多17项bottom-up Receipt page layout；offset只来自当前
  allocation cursor，跨segment跳过header，Active沿用generation，Free仅允许data page 1并使用`g+1`。
  renderer从旧entry、typed terminal和已完成的child digest重建每个页，再经strict parser复验；错误会清零
  整个metadata scratch。覆盖empty root、两层replace、满38项leaf形成20/19+new root、free-segment activation、
  occupied slot、owner mismatch和short scratch。layout不预留磁盘、不消费owner且不能单独Write；下一切片仍须
  由完整business mutation plan线性消费owner，复核layout并继续放置operation-specific trees、Allocation与
  transaction。formal ABI门通过（shared 188、packaging 33、runtime-native 3、system-services 22、kernel
  475，debt未增长）；raw-store SYSTEM revision为
  `e5019bfecd9ca214736b74e2f680b754fcc8300a55c4436d2c4be1ade87cd7a5`、image为569344 bytes、mapping仍为
  `3,4`。
- **Progress（2026-08-29，Receipt-only durable failure generation）**：shared core已把RefCAS/ObjectRelease
  的NotFound/Conflict闭合为第一个完整business generation plan：线性消费exact owner与Receipt layout，重查
  fresh/root/offset/segment/digest，继续生成全量Allocation COW、带真实domain/operation/request的transaction
  和inactive anchor，并把write set、transaction、anchor保持为两次Flush协议的三个独立阶段。planning的
  scratch/capacity失败清零Allocation metadata并返回原owner；只有受信runtime确认第二次Flush成功后才可调用
  authority-free promotion。promotion保持Object/Ref与logical relation不变，把旧current Receipt/Allocation
  降为base、删除旧transaction claim并登记新代；覆盖空Receipt首写、同domain high-water replacement、
  owner-preserving scratch失败、write-set replay、transaction/anchor binding和base/current claim轮转。成功型
  Object/Ref/object-record COW与生产Block endpoint/Flush接线仍是后续独立切片，不能由本计划冒充。formal ABI
  门通过（shared 188、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store
  SYSTEM revision为`16504cd1263d9cc858424eaac2c40e57e257a6596561e1c8bab54de517ace659`、image为
  573440 bytes、mapping仍为`3,4`。
- **Progress（2026-08-29，single production generation writer）**：BootSession与Receipt-only plan已实现
  同一authority-free durable-generation表面；raw-store root原有两次Flush写入函数已泛化为唯一production
  writer，仍严格区分ordered write set、transaction与inactive anchor三阶段。后续success plan只能接入这条
  writer，不得复制Flush/anchor publication控制流。该切片不改变mount/format语义，也尚未发布Ready或接收
  business invocation。formal ABI门通过（shared 188、packaging 33、runtime-native 3、system-services 22、
  kernel 475，debt未增长）；raw-store SYSTEM revision为
  `9291f343e4e8c1cf4317f95d8feaebd4cfaafa4a19fd2eeb73dce2f4f348f8de`、image仍为573440 bytes、mapping仍为
  `3,4`。
- **Decision（2026-08-29，RefCAS sequence与ABA闭包）**：Ref tree不保存零object tombstone，但也不采用
  `expected+1`这种删除后会丢失high-water的局部计数。每次成功RefCAS把proposed anchor generation同时写成
  business Ref sequence和Receipt `result1`，回复要求两个word逐字相等且严格大于request expected sequence；
  mount关系闭包拒绝任何大于current anchor generation的business sequence。这样删除后重建同key/同object仍
  获得全局更高sequence，不产生ABA，也不增加第五棵sequence tree。`expected=(ZERO,0),desired=ZERO`因无状态
  变化直接作为非canonical请求拒绝；Receipt terminal不再接受调用层选择new sequence。下一RefCAS author必须
  从exact proposed generation派生结果，并在成功前同时证明desired nonzero object的current Object entry与
  同base-domain direct claim。
- **Progress（2026-08-29，authenticated RefCAS match source）**：shared新增完整语义的typed RefCAS intent，
  wire request与Receipt mutation digest由同一fact派生；exact admitted owner对current Ref root执行一次有界
  root-to-leaf descent，同时保留成功COW路径并直接分类compare/create、NotFound与Conflict，失败路径清零。
  非零desired只有同时绑定同generation/current roots下的same-domain internal claim和Object entry后才成为
  authorable source；tombstone反向要求两者都缺省。覆盖exact replacement、wrong-domain claim、Conflict、
  NotFound、tombstone和empty-root create；本切片仍不决定Ref delete/split shape、不分配page或执行I/O。
  formal ABI门通过（shared 189、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`95a835538b7a392130364b0e8c514853db998491e00d166f7372d3ba7562920b`、image仍为
  573440 bytes、mapping仍为`3,4`。
- **Progress（2026-08-29，canonical Ref COW shape）**：authorable Ref source现能在任何placement前推导唯一
  sparse B+tree shape。leaf/internal统一49项上限，50项固定25/25并逐层split；tombstone删除entry，空层以
  0-page removal向上传播，非root unary internal保留，最终unary root直接collapse到sole child，empty root
  使用zero pair。shape按old path level编码0/1/2页输出并单列Empty/Replaced/Collapsed/Split root disposition，
  root split额外计一张new root；覆盖普通replace/delete、满leaf split和删除sole leaf后的root collapse。
  formal ABI门通过（shared 190、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`877a0871f8de4d897a0c791b1775351b14b184b937a2388857797eb587cd91a6`、image仍为
  573440 bytes、mapping仍为`3,4`。当前仍不分配offset、不渲染页；下一切片从同一admitted owner派生
  bottom-up Ref layout并与Receipt layout合并进入完整RefCAS generation。
- **Progress（2026-08-29，Receipt-prefixed Ref COW layout）**：shared core现只从同一owner验证过的
  RefCAS-success Receipt layout继续分配Ref页，拒绝caller-supplied start cursor。renderer覆盖replace、50项
  leaf固定25/25 split、new root、zero-page root collapse与last-leaf empty；new closure按实际旧path/new pages
  重建page/leaf计数与边界。对“删除全局最左leaf后提升未读取sibling”这一盲区，新增仅在必要时出现的exact
  sibling leftmost descent：父separator只作为subtree pair来源，first key必须读到leaf并绑定store/base
  generation/current Ref root/subtree identity，不能猜测。raw-store单feature shared 166项通过；尚未把Ref/Receipt layouts与
  Allocation、transaction、anchor合成线性消费owner的完整RefCAS generation，亦未开放生产写盘入口。formal
  ABI门通过（shared 192、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`ac1978be836ae51519f9e16b7ee9c7b9624de7700346d705121c0dcb758e5c7d`、image仍为
  573440 bytes、mapping仍为`3,4`。
- **Progress（2026-08-29，complete durable RefCAS generation）**：shared core已把RefCAS success的Receipt与
  Ref layouts合成一个线性消费admitted owner的完整generation plan；Allocation从Ref next cursor继续派生，
  ordered write set统一包含新segment header、Receipt、0到17张Ref页与Allocation，transaction同时绑定new
  Receipt/Ref roots并继续复用唯一production two-Flush writer表面。第二次Flush后的promotion按create/delete/
  replace更新business Ref数，以proposed anchor generation作为唯一new sequence，保持Object root/object record、
  internal claim和logical charge不变；last-leaf tombstone的zero-page Ref结果仍提交完整一代。对抗性复核同时修正
  COW physical claim轮转：只把旧Receipt/Ref source path降为base，new root仍引用的旧sibling/subtree保持
  `current|base`，root collapse复用的旧child不会被误判为垃圾。覆盖Ref replace完整write-set/transaction/promotion、
  empty delete、旧Ref path降级以及两层Receipt未改sibling保留。raw-store单feature 166项通过；formal ABI门通过
  （shared 192、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM
  revision为`55105724be62eebec51f0a4ed534a67d494f7e5afa87f76d800df27531438183`、image仍为573440 bytes、
  mapping仍为`3,4`。ObjectRelease success、ObjectPut及read path/生产service loop仍是后续独立切片。
- **Progress（2026-08-29，ObjectRelease authority closure）**：shared core以一套受认证的Ref-domain range
  cursor分别完成internal claim精确下降、business Ref完整不存在证明与domain charge全量重算。typed release
  intent固定目标ObjectId；只有exact internal claim命中才保留COW source path，NotFound会清零已读scratch；
  任一business Ref仍指向目标时拒绝释放；每条internal claim都必须绑定现有Object record后，组合authority才会
  从record charge派生新的domain/global charge。该authority同时绑定store/base generation、Receipt/Ref/Object
  roots、domain与target，调用方不能自报absence、charge或删除路径。raw-store单feature shared 167项通过；
  formal ABI门通过（shared 193、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`36a3979d3f30503320d6a7109c212d96cce1875ac77c7abf50cae311fda519cc`、image仍为
  573440 bytes、mapping仍为`3,4`。本切片只闭合成功路径的授权事实；下一切片复用同一Ref COW算法派生
  claim删除、Receipt/Allocation与完整generation，不增加第二套树更新实现。
- **Progress（2026-08-29，complete durable ObjectRelease generation）**：Ref COW source现是内部sum type，
  RefCAS与ObjectRelease保留各自typed authorization proof，只在exact edit facts闭合后汇入同一个
  `RawStoreRefMutationPlan`；没有复制第二套split/collapse、placement、Allocation、transaction、two-Flush
  或promotion算法。ObjectRelease success Receipt terminal必须逐字等于authority派生的new domain charge，
  错误但page-aligned的caller值也会在I/O前拒绝。成功代按Receipt/Ref/Allocation有序写集提交，只删除目标
  internal claim；promotion令claim count减一、business Ref count不变，采用派生的new global logical charge，
  Object root/object record事实保持不变，exact旧Ref path降为base。覆盖完整write-set/transaction、terminal
  mismatch、计数/charge、Object-root保留与旧页轮转。raw-store单feature shared 167项通过；formal ABI门通过
  （shared 193、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM
  revision为`32573bf262e9ed58cf4a5a71f175f2099f34ab205a9c06cee5ce00da3ea8a17b`、image仍为573440 bytes、
  mapping仍为`3,4`。ObjectPut、read path与生产service loop仍是后续独立切片。
- **Progress（2026-08-29，typed ObjectPut commit payload）**：ObjectPut不再让公共generic intent constructor
  成为语义入口；Begin request可生成同时保留expected ObjectId、total bytes与Receipt identity的typed intent，
  Commit/Abort/Chunk不能重新生成。shared commit verifier只接受typed intent与exact immutable staged page
  slice：zero-byte对象要求一张全零页，其他对象要求exact ceil页数且最多64页；逐页复核zero tail和payload
  digest，并按exact used bytes复算whole-object ID。成功fact继续借用同一组bytes，不能把摘要证明与另一组
  payload拼接，也不携带placement/Write authority。覆盖跨页对象、空对象、脏tail、短页集合与错误whole ID。
  raw-store单feature shared 168项通过；formal ABI门通过（shared 194、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `6bfeaaff54cda293e515af942265481639b95669829f7c0f7387038f930dad3a`、image仍为573440 bytes、mapping仍为
  `3,4`。下一切片闭合current Object存在/缺失与domain claim存在/缺失的四态授权，再分别派生Deduplicated或
  New的Object/Ref COW；staging custody、chunk retry与生产service loop不混入本切片。
- **Progress（2026-08-29，ObjectPut existing-claim dedup authority）**：先关闭四态中的唯一无树变化分支：
  typed verified payload必须同时绑定current generation relation、同domain exact internal claim、同ObjectId的
  exact Object entry与完整读回验证的object-record closure；store/root、payload/record/header identity、claim
  sequence、created generation以及committed-capacity/segment边界任一漂移都拒绝。该不可伪造source明确只允许
  `Deduplicated`且logical charge不变，不能替代“Object存在但claim缺失”的Ref insert。此切片尚不生成Receipt、
  Allocation、transaction或anchor；下一切片先让该source进入无Object/Ref变化的完整durable generation，再处理
  其余三态，避免把四态授权、Object COW和生产staging owner混成一个提交。raw-store单feature shared 168项通过；
  formal ABI门通过（shared 194、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`23a01481c4ddb1dbf400755f38eaa6e4c9753c10fa08925b327ccf8c53500adc`、image仍为
  573440 bytes、mapping仍为`3,4`。
- **Progress（2026-08-29，ObjectPut existing-claim durable generation）**：原先只容纳RefCAS/ObjectRelease
  terminal failure的完整plan已按真实作用改名并收束为`RawStoreReceiptOnlyPlan`，仍只保留一套Receipt、
  Allocation、transaction、anchor、promotion与durable-generation writer。private source严格区分失败终态与
  ObjectPut existing-claim authorization；后者消费前一切片的typed proof并密封intent、current relation、claim、
  Object entry、完整record与charge，裸`ObjectPutDeduplicated` Receipt仍在I/O前拒绝。成功generation保持
  Object/Ref roots、business/claim计数与logical charge逐字不变，只推进Receipt high-water和物理Allocation；
  promotion再次重验同一source并按current/base规则保留Object、Ref和record pages。覆盖短scratch owner返回、
  裸terminal拒绝、完整write set/transaction、Deduplicated result以及promotion后relation与page claims不漂移。
  raw-store单feature shared 169项通过；formal ABI门通过（shared 195、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `e866abd7c10893f049b21fdc681c60b4f21ab0961044bb4d18e5eba4f79d6766`、image仍为573440 bytes、mapping仍为
  `3,4`。其余三种Object/claim状态、staging custody、chunk retry与生产service loop仍是独立后续切片。
- **Progress（2026-08-29，ObjectPut existing-object claim insert）**：关闭“全局Object已存在、调用domain claim
  缺失”状态。admitted generation新增ObjectPut专用claim verifier，从current Ref root认证下降并直接分类
  `Insert/AlreadyClaimed`；absence保留exact root-to-leaf pages与lower-bound insertion index，exact canonical claim
  则清除scratch并回到上一切片的Receipt-only授权，错误value/sequence不伪装成absence。insert path必须继续与
  verified staged payload、同代Object entry及完整record closure联合，record charge与new global logical charge
  均由core派生。授权后汇入既有Ref COW和`RawStoreRefMutationPlan`，不构造假RefCAS、不复制tree/Allocation/
  transaction/two-Flush算法；成功Receipt仍为`Deduplicated`，但claim count加一、logical charge增加exact record
  charge，Object root/object records/business Ref count保持不变。覆盖空Ref首次claim、非空tree authenticated
  absence、exact presence分类/scratch清除、完整write set与promotion。raw-store单feature shared 171项通过；
  formal ABI门通过（shared 197、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；
  raw-store SYSTEM revision为`319bc07d3bd942ef1c34d429497bc0b7bb7b5d468c86456825252be4159072b3`、image仍为
  573440 bytes、mapping仍为`3,4`。剩余Object缺失分支需要Object record+Object tree+Ref claim同代COW；staging
  custody、chunk retry、read path与生产service loop仍分别处理。
- **Progress（2026-08-29，ObjectPut dual-absence authorization）**：ObjectPut对current Object root新增专用
  authenticated lower-bound verifier，直接分类`Insert/Existing`；absence保留Object COW所需exact path/index，
  exact entry清除scratch并继续既有record验证，payload length漂移直接判完整性错误。New authorization必须同时
  消费同一typed intent、verified staged pages、Object absence path和domain-claim absence path，并逐字绑定同一
  store/generation/Object+Ref roots，派生exact record/global logical charge；它继续借用staged bytes供未来record
  author使用，不携带placement/Write authority。“Object缺失、claim存在”在类型上没有成功入口，且应已被mount
  claim-to-Object闭包拒绝。覆盖非空Object tree absence、exact presence/scratch清除与dual-absence payload retention。
  此切片只关闭New的不可伪造source，不提前实现Object tree/record layout；下一切片以该source实现Object COW与
  record placement，再与既有Receipt/Ref/Allocation/two-Flush协议组成完整durable generation。raw-store单feature
  shared 172项通过；formal ABI门通过（shared 198、packaging 33、runtime-native 3、system-services 22、kernel
  475，debt未增长）；raw-store SYSTEM revision为
  `42f1dc6a320a7c9519f05494a4c0e6e06165c0d59530cc091d34ad5a2cfb155e`、image仍为573440 bytes、mapping仍为
  `3,4`。
- **Progress（2026-08-29，ObjectPut New immutable-record layout）**：dual-absence source现可与同一owner
  派生的`ObjectPutNew` Receipt layout联合，生成继续持有exact staged pages与两条absence path的typed record
  layout。record固定为Receipt后的第一段operation-specific数据，header+payload必须连续留在单一segment；尾部
  不足时直接对齐下一segment data page 1，被跳过slot保持unclaimed/unwritten，不伪造padding charge或write-set
  page。Active/Free generation、occupied slot、committed capacity和proposed anchor generation均在I/O前核对；
  header绑定exact ObjectId/长度/页数/逐页digest，header与payload renderer只能重放仍被同一layout借用的原始
  verified bytes。覆盖Receipt落在data page 254、两页record整体进入下一segment、尾部零claim、Free generation
  激活、header strict parse及无下一segment时容量失败。该layout仍无Write authority；下一切片实现Object
  insertion COW并将record/Object/Ref接入唯一generation page plan，不能提前写record或发布Object root。
  raw-store单feature shared 173项通过；formal ABI门通过（shared 199、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `41c1281cb5baacfcb6b00ead4cfb6dcdf24fd2d1ddec1af1d4f36a61cab7a425`、image仍为573440 bytes、mapping仍为
  `3,4`。
- **Progress（2026-08-29，ObjectPut New Object insertion COW）**：immutable-record layout现成为Object COW
  shape的唯一source，并继续持有dual-absence authority；Object mutation只允许insert，不存在replace/delete
  构造路径。shape从exact old path计算逐层split与最大17页上界；Object leaf 41、internal 49，满leaf插入固定
  21/21并在root split时追加唯一高一级root。layout从record next cursor继续放置leaf/parent/root，每页的offset、
  segment generation、entry/child pointer和digest均由core重建并交strict parser复验；new closure只由base
  closure、old authenticated path和actual authored pages派生。覆盖空root单leaf、新entry逐字段绑定record，
  以及满41项leaf的21/21+root split、目标Object只出现一次。该layout仍线性拥有record与claim path，无Write
  authority；下一切片用其中的exact claim-absence path生成Ref claim COW，再统一扩展generation page plan、
  Allocation/transaction/anchor与promotion。raw-store单feature shared 174项通过；formal ABI门通过（shared 200、
  packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `46b6339494f4072c9bad9896fe4394d429713360c22967743658cd06aedc300d`、image仍为573440 bytes、mapping仍为
  `3,4`。
- **Progress（2026-08-29，ObjectPut New claim COW composition）**：Object layout现只能整体消费为
  Object+Ref composite shape；claim absence不会作为独立公共authority重新导出。私有projection复用唯一Ref
  COW算法，terminal固定`ObjectPutNew`，claim entry固定为domain-internal key、同一ObjectId和sequence 1；Ref
  authored页从Object next cursor继续，canonical前缀因此关闭为`Receipt -> record -> Object -> Ref`。组合时再次
  重验同一admitted owner、Receipt、record和Object layout，覆盖空Object/Ref首次插入、逐字段claim绑定以及跨
  segment连续cursor。该组合仍无Write authority；下一切片统一扩展generation page plan、Allocation/
  transaction/anchor、physical claims与promotion。raw-store单feature shared 174项通过；formal ABI门通过（shared
  200、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `8c64b7cf09f25c1a7f657364cded898af00516a21c6c0b48b140f9597aa22428`、image仍为573440 bytes、mapping仍为
  `3,4`。
- **Progress（2026-08-29，complete durable ObjectPut New generation）**：唯一generation page plan已扩展
  whole record、Object COW及old Object replaced path，New plan以offset顺序合并segment header、Receipt、record、
  Object、Ref、Allocation并生成transaction/inactive anchor。Allocation claims令old Object path降为base、保留
  untouched Object页current|base，新record为current|merged、新Object/Ref页为current；write-set digest逐页从
  owner-held staging与authored metadata重算。promotion原子发布四root，Object record total/new各加一、claim加一、
  business Ref不变、logical charge按record pages增加，并保存old current trees为base。覆盖Free segment激活下的
  7页ordered write set、transaction四root、完整promotion，以及满Object leaf split时old path降级和41->42 record
  closure。raw-store单feature shared 174项通过；formal ABI门通过（shared 200、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `5cb643f73188dd1071410fe1c6784940bce51b23cf1b2e1d6e4a6c0285265231`、image为581632 bytes、mapping为
  `3,4`。
- **Decision / Progress（2026-08-29，ObjectPut staging custody与bounded retry）**：M1长期service owner为最多16个
  boot-sealed base domain各持有一枚256 KiB private staging slot；table绑定exact mounted store id并单调保存
  每个live slot见过的generation floor。slot bytes与metadata由显式arena/table owner联合管理，不能用裸BSS、
  caller Buffer或未引用磁盘页代替custody。状态固定为
  `Empty -> Staging -> CommitPrepared -> DurableReplay`，同domain只允许一条stream，不能跨domain抢slot。
  Chunk只允许从accepted prefix追加；已落在prefix内的范围必须与staged bytes逐字相同才作为幂等retry，部分
  overlap和gap拒绝，因此无需保存无界chunk journal。Commit ticket冻结exact intent/pages，只有两次Flush及
  generation promotion完成后才scrub bytes并保存durable terminal；Block Write前的planning失败才可退回
  Staging。Abort易失stream返回`[0,0]`，已耐久operation返回原generation/disposition且不删除对象；这项线级
  修正直接替换尚未Ready的reply schema，不保留旧分支。shared core现已实现const-bounded arena/table、
  Begin-only Fresh fact及path scrub、append/exact-retry判定、commit freeze/resume ticket、durable terminal replay
  与完整slot/owner scrub；覆盖跨页5000-byte payload、旧范围重试、内容漂移、partial overlap、跨domain隔离、
  invalid payload仍可Abort、durable Abort及重启后Receipt replay。raw-store单feature shared 178项通过；formal
  ABI门通过（shared 204、packaging 33、runtime-native 3、system-services 22、kernel 475，debt未增长）；raw-store
  SYSTEM revision为`da8cfbe97d8be24050f34c6313b43994f209726e7d4346d1091f612fd6c77f54`、image为
  581632 bytes、mapping为`3,4`。caller Buffer双重window重查、Commit current Receipt readmission及生产receive
  loop仍是后续接线，不由pure table冒充Ready。
- **Progress（2026-08-29，raw-store request-bound Buffer window）**：shared wire core现把完整canonical request与
  kernel-minted `BufferLocalWindowObservation`联合为私有构造且不可复制的`RawStoreBoundBufferWindow`，逐项绑定exact
  provider-local Buffer handle、原request、baseline GVA/length/access、checked local address与本次最大transfer
  bytes。Session/Object/Ref输出只接受exact RW，ObjectPut Chunk输入只接受exact RO；scalar request、范围越界、
  地址overflow和access不匹配在fact产生前拒绝。后续revalidation消费旧fact，只在fresh observation与baseline
  逐字段全等时返还，不能用新值刷新或在失败后继续使用旧GVA；该fact仍不持有Invocation、Buffer或copy authority。生产root中的receive identity保留、Chunk
  私有snapshot copy前后重查、只读结果发布前的唯一终查仍为后续接线；结果复制后不得增加可能失败的第二次
  Buffer检查，下一步只能提交typed Reply。不能据此发布Ready。raw-store单feature
  shared 179项通过；formal ABI门通过（shared 205、packaging 33、runtime-native 3、system-services 22、kernel
  475，debt未增长）；raw-store SYSTEM revision为
  `23ad0b753999b3c7713fb60a97f2e920530ba71e1ce260a88ee48bbef2ff208a`、image为581632 bytes、mapping为`3,4`。
- **Progress（2026-08-29，ObjectPut Commit current Receipt re-admission）**：Commit不从request重建expected
  ObjectId/length，也不再只接收可复制Fresh fact。stream table先按domain/operation取回live slot保存的exact
  typed intent，再只消费对current Receipt root完成的`RawStoreMutationAdmission`。Fresh prepared值联合线性持有
  verified staged pages、exact Receipt COW path与一次性ticket，后续plan不能把payload与另一代Receipt path拼接；
  Replay核对原terminal、拒绝generation倒退、scrub staging并安装DurableReplay；Stale scrub并删除已经不可能
  commit的volatile stream。CommitPrepared或durable identity漂移fail closed。弱`prepare_commit(FreshMutation)`
  入口已直接删除，不保留兼容分支；生产root仍须实际驱动Receipt page reads与四态Object/claim walker。raw-store
  单feature shared 180项通过；formal ABI门通过（shared 206、packaging 33、runtime-native 3、system-services 22、
  kernel 475，debt未增长）；raw-store SYSTEM revision为
  `b044f7bdfbc64c3c22046901aba3518c039b81ef178ff18f74390b176522d647`、image为581632 bytes、mapping为`3,4`。
- **Progress（2026-08-29，raw-store production ObjectPut staging mapping）**：当前四个boot-sealed base domain各取得
  一枚64页slot，正式root因此只保留exact 256页/1 MiB staging，而不按通用16-domain上限预留4 MiB；每slot页数
  与总页数都进入ReadyContract。raw-store package强制第三条独立`ZeroedPrivate RW+NX` mapping与两条一页bulk
  mapping共同出现，缺失、别名或大小漂移均拒绝；staging不属于MM bulk/DMA profile，也不产生新Handle。linker以
  exact `NOLOAD`段保留这片空间，root用RISC-V PC-relative `lla`取得PIE-relative地址，避免`#[used]`引入GNU
  retain OSABI，也避免默认可见extern经GOT取得未重定位link address。BootSession第二次Flush与promotion完成后，
  root才以唯一可变页slice、mounted store id和canonical domain bindings构造arena/table；receive loop闭合前仍返回
  `ServiceUnavailable`，不冒充Ready。formal ABI门通过（shared 206、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `51788c1ef406fa06f87ba13962950f5f68ccb0795c51df513e1c12c86b97d82d`、plan为640 bytes、image为
  581632 bytes、bulk mapping为`3,4`、staging mapping为`5`。
- **Progress（2026-08-29，ProcessSelf v2.1 sealed boot-context observation）**：为使raw-store的
  caller→StoreDomain resolver不再依赖StartupData、environment、payload、机器常量或首个caller，Native ABI
  直接把尚未发布的ProcessSelf revision 1替换为v2.1：保留bit0 `SnapshotControlBuffer`，新增独立bit1
  `DescribeBootContext`。production route只在Active generation内接受当前Live BootRoot自己的exact handle，
  从同一StartFact/BootServiceSet返回authority-free `(BootGenerationId, RootRoleId, SYSTEM WorkspaceId)`；User、
  foreign/stale Process、另一代与Unhealthy全部无副作用拒绝。InitialHandlePlan允许known-rights非空子集，
  machine policy只给raw-store两项rights，PM/MM/block/rng仍为snapshot-only；相应root policy revision与
  raw-store ReadyContract vocabulary一并提升。正式raw-store entry已在Buffer、mount owner与Receive之前取得并
  核对raw-store role；下一生产切片必须把generation/workspace保存进唯一长期owner，再只与Receive信封中的
  kernel-authenticated origin联合解析domain。当前仍不发布Ready。
- **Progress（2026-08-29，single long-lived raw-store owner）**：正式root已在BootSession第二次Flush及
  generation promotion之后，把promoted `RawStoreAdmittedGeneration`、ProcessSelf返回的sealed boot
  context、live geometry、read/write Buffer、exact四槽staging arena与stream table一次性装入唯一不可复制
  `RawStoreServiceOwner`。构造重核raw-store role、Buffer type/非别名、logical block size和committed-capacity
  上界；失败依赖现有Drop语义清空segment ledger、stream metadata与staging bytes，不留下半安装状态。
  future Receive的domain投影只存在为`owner.resolve_domain(kernel-authenticated origin)`，不接受StartupData、
  env或payload选择器。该owner已经在正式Native ELF构建路径中形成，但十项dispatch/Buffer custody/reply联合
  门尚未完成，所以entry继续提交typed `ServiceUnavailable`，不提前Ready或处理业务调用。
- **Progress（2026-08-29，runtime authenticated read core）**：长期owner内部已接入从promoted generation
  重建canonical Session observation、同域business Ref exact lookup、同域claim连续区间扫描与逐claim Object
  绑定；range leaf在复用read Buffer前复制到owner独占且当时idle的4 KiB write Buffer，避免借用页被嵌套Object
  lookup覆盖。运行期block Read使用Receive传入的同一absolute deadline，连descriptor snapshot也不得重新 mint
  更晚deadline；只读QueueExhausted只在该deadline内重试，Cancel/deadline/epoch失效返回`Cancelled`，设备不可用
  在caller Buffer尚未改变时返回`Unavailable`，认证闭包或owner漂移则走ProcessExitDeclare fail-stop。该切片尚未
  接Receive、caller Buffer copy、ReadObjectRange和六条mutation，entry继续保持`ServiceUnavailable`；这些owner
  method不能被文档冒充为已发布服务或Ready。formal ABI门通过（shared 207、packaging 33、runtime-native 3、
  system-services 22、kernel 475，debt未增长）；raw-store SYSTEM revision为
  `b8c2b310efff1096c0d97e3df930f875f50794608ba44dd22b18ff2862a140cc`、image仍为581632 bytes、bulk mapping为
  `3,4`、staging mapping为`5`。
- **Progress（2026-08-29，read result custody与四项只读内部dispatch）**：长期owner新增exact 64 KiB
  provider-private transfer scratch，位于普通private BSS并与四枚ObjectPut staging slot、两张block bulk mapping
  分离；它不新增Handle、mapping或磁盘格式，互斥操作可顺序复用，range verifier、操作终结和owner析构都清零
  暂存字节。内部只读dispatch已经
  绑定`DescribeSession / ReadObjectRange / ReadRef / DescribeCapacity`：前三项从原request与kernel-minted
  local-window observation生成不可复制bound fact；Object range先完成同域claim、Object/header、全部payload
  digest、zero tail与whole-object id验证，结果只留在owner scratch；发布前消费旧fact并用同一absolute deadline
  全等重查，然后在Endpoint custody内一次复制。复制后不再执行可失败的Buffer检查，下一步只能是typed Reply，
  避免把已经改变caller bytes的路径降格成零副作用失败。该dispatch尚未接Receive/Reply terminal state machine，
  六条mutation仍未装入总dispatch，正式entry仍提交`ServiceUnavailable`且没有Ready；源码中的dead-code warning
  正是当前不可达边界证据，不得把本切片表述为可用read-only服务。formal host/cross/ELF/debt门通过且债务未增长；
  未发布代码不改变formal raw-store package identity，当前revision仍为
  `b8c2b310efff1096c0d97e3df930f875f50794608ba44dd22b18ff2862a140cc`、image为581632 bytes、bulk mapping为
  `3,4`、staging mapping为`5`。
- **Progress（2026-08-29，ObjectPut volatile stream内部dispatch）**：同一长期owner的非耐久内部dispatch已经
  接入`BeginObjectPut / WriteObjectChunk / AbortObjectPut`。Begin从canonical request生成并保留exact typed
  ObjectPut intent，使用transfer scratch前八页对current Receipt root做authenticated high-water下降；Fresh才
  建立或重放同一Staging流，Replay只从Receipt安装DurableReplay且不恢复payload，Stale返回`StaleOperation`。
  任一ordinary block read失败都会先丢弃verifier并清零path，不能把半条认证路径留到下一调用。Chunk先绑定
  exact RO caller window，在复制前后以原absolute deadline逐字段重查，把至多64 KiB snapshot交给stream table
  以后无论append、exact retry或拒绝都清零；只有第二次重查成功后才能推进accepted prefix。Abort只关闭并清零
  Staging，或重放原Durable terminal；CommitPrepared拒绝Chunk/Abort。`Conflict / NotFound / InvalidRequest /
  ResourceExhausted`只由明确的stream分类产生，policy/arena/intent/generation drift仍fail-stop。Commit、RefCAS、
  Release、Receive/Reply terminal loop和Ready仍未接，entry继续`ServiceUnavailable`；下一切片必须闭合Commit的
  current Receipt readmission、四态Object/claim验证和durable generation计划，不能先开放部分服务。
  formal门通过（shared 207、packaging 33、runtime-native 3、system-services 22、kernel 476，debt未增长）；
  由于整段dispatch仍不可达，raw-store package identity保持
  `b8c2b310efff1096c0d97e3df930f875f50794608ba44dd22b18ff2862a140cc`、image 581632 bytes、bulk mapping
  `3,4`、staging mapping `5`，这不能作为运行覆盖证据。
- **Progress（2026-08-29，ObjectPut Commit线性owner与mutation scratch foundation）**：长期owner已把
  admitted generation收紧为稳定态必为`Some`的私有线性空槽，预留唯一`take/restore`事务缝；
  None不是可对外观察或可重挂载的service态，后续Fresh plan只能在最后的owner-consuming边界取走，
  pre-I/O失败须从typed planning failure原样收回。同一owner新增独立普通BSS的exact mutation scratch：
  Receipt/Object/claim三条各8页path，Receipt/Object/Ref三类各最多17页authoring metadata；
  Allocation继续复用已有scratch，不借用transfer scratch、其他domain staging、block mapping，不新增Handle或
  持久格式。scratch在owner构造入口的任何可失败检查之前与Drop时整体scrub；后续Commit接线还必须对每个ordinary
  pre-I/O早退显式丢弃verifier并清理已访问scratch。本切片只安装该基础边界，Commit仍返回
  `Unavailable`，没有Receive/Ready或新的运行覆盖声明；formal host/cross/ELF/debt门通过且债务未增长。
- **Progress（2026-08-29，Commit current Receipt readmission）**：内部`CommitObjectPut`已只从active stream
  取回exact typed intent，使用独立mutation scratch的Receipt path对current admitted generation做完整
  authenticated high-water下降，所有Block Read继承同一invocation absolute deadline。Replay仅从当前
  Receipt安装DurableReplay并返回exact committed reply；Stale清理已不可提交的volatile stream并返回
  `StaleOperation`；Fresh已能冻结verified payload、Receipt COW path和exact ticket，但本原子切片在任何
  Block Write之前显式丢弃borrowed facts、scrub scratch并用ticket退回Staging，仍返回`Unavailable`。
  verifier构造、步进、consume、finish与ordinary block-read的每个退出都在返回或fail-stop之前显式
  scrub，不假设no-unwind的`ProcessExitDeclare -> entry_contract_failure`会运行Rust Drop。mounted owner全程仍为
  `Some`，Object/claim四态、generation plan、Write/Flush、Receive/Ready都未提前接入；formal host/cross/ELF/debt
  门通过且债务未增长。
- **Progress（2026-08-29，Commit Fresh Object/claim四态闭包）**：Fresh Receipt admission后已用同一
  admitted generation和exact typed ObjectPut intent，分别对current Object key与该domain的internal claim做
  authenticated lower-bound下降。Object与claim的absence都是保留exact path和insertion index的正面证据，
  existing结果则在返回entry前清理该path。`Existing + AlreadyClaimed`和`Existing + Insert`均会
  读回exact Object header，先与Object leaf的offset/digest/id/length/page count绑定，再用稳定header逐页
  验证全部payload digest、zero tail与whole-object id，最后分别形成deduplicated或claim-insert
  authorization；`Insert + Insert`形成dual-absence New authorization；`Insert + AlreadyClaimed`为与
  mount relation closure矛盾的完整性错误，没有修复分支。三种合法authorization在本pre-I/O切片中都立即
  释放，整体scrub mutation scratch并用exact ticket恢复Staging，Commit仍返回`Unavailable`。唯一私有
  `Provider | Integrity`分类只用于把helper结果带回持有全部跨verifier borrow的caller：前者在无Block
  Write时scrub后resume并返回原status，后者scrub后fail-stop且不resume。实现没有为scratch清理新增
  raw pointer或unsafe；plan/COW authoring、Write/Flush、promotion、Receive/Ready仍未接入。formal host/cross/ELF/debt
  与system-services 22项测试通过，债务未增长。
- **Progress（2026-08-29，Existing Object + AlreadyClaimed耐久提交）**：Fresh四态中的
  `Existing + AlreadyClaimed`已消费完整record验证得到的typed deduplicated authorization，经Receipt terminal
  shape、Receipt COW layout与`RawStoreReceiptOnlyPlan`关闭一代；只有在完整plan形成前后才把长期mounted owner
  从`Some`短暂取为`None`。BootSession与运行期mutation现在共用唯一durable-generation writer，物理顺序固定为
  ordered write set、transaction、第一次Flush、inactive anchor、第二次Flush；第二次Flush以前禁止promotion。
  运行期writer把第一次成功Write作为不可逆边界：首笔Write只有typed `Cancelled/Unavailable`可凭
  `recover_before_device_effect`取回原owner，随后按“恢复mounted空槽、清全部authoring/mutation scratch、凭exact
  ticket退回Staging”的顺序返回普通失败；`QueueExhausted`只携带原operation deadline重试。任一成功Write之后的
  provider/transport/protocol失败、`DeviceError/CompletionUnknown`、Flush失败或无法规范收割Invocation都fail-stop，
  不恢复旧owner。operation deadline本身不滚动；第一次deadline/clock终态后只允许一次有界cleanup/reap grace
  收割同一已取消Invocation，晚到envelope不重新暴露成业务Success或QueueExhausted，grace再次失败即退出。
  mutation使用的block-read core也不再深层no-unwind：普通provider终态与integrity/transport损坏会返回最外层
  Commit owner，先释放跨verifier borrow并整体scrub scratch，再resume或fail-stop。第二次Flush成功后才
  `promote_after_durable`、装回新owner、scrub、`finish_durable(Deduplicated)`并形成committed reply。
  `Existing + Insert`与`Insert + Insert`仍保持零Write的`Unavailable`退回，Receive/Reply terminal loop与Ready仍未
  接入；`target_os = "scriptos"`路径因此只有cross-build与结构审计，尚无production-shaped QEMU状态矩阵覆盖，
  不能表述为已发布服务。shared raw-store-format 181项、system-services lib 22项及formal host/cross/ELF/debt门
  全部通过，债务未增长；当前raw-store SYSTEM revision为
  `bb16e694ed0d788a04844b87e78df2348c16ffb4c340ef937a78f8b746559163`、image 581632 bytes、bulk mapping
  `3,4`、staging mapping `5`。
- **Progress（2026-08-29，Existing Object + Insert claim耐久提交）**：Fresh四态中的
  `Existing + Insert`不再以零Write的`Unavailable`退回。实现先完成`ObjectPutDeduplicated` Receipt layout，再从
  typed claim-insert authorization派生Ref shape；insert必须得到`begin_left_boundary_verification = None`，随后按
  Receipt的next cursor形成Ref layout并线性消费mounted owner进入`RawStoreRefMutationPlan`。完整一代继续复用唯一
  durable-generation writer，顺序严格为`Receipt -> Ref -> Allocation -> transaction -> Flush -> inactive anchor ->
  Flush`；promotion只新增该domain的一项internal claim、claim count与完整record charge，Object root、object
  record count及business Ref数保持不变，结果仍固定为`Deduplicated`。只有typed
  `InvalidAllocationCursor`可在零I/O下恢复owner/ticket并返回`ResourceExhausted`；其余layout/planning漂移、首个
  成功Write后的任何不确定失败及promotion/owner槽异常全部fail-stop。Existing两分支现在共用一个私有runtime
  plan executor和一个结果finalizer：generation只从promotion后的新owner读取，disposition在plan-specific helper
  内绑定进commit outcome，finalizer不能再接受游离标量改写durable事实；所有terminal路径均先整体scrub mutation
  scratch，再执行exact ticket的finish或pre-I/O resume。`Insert + Insert`仍保持零Write的`Unavailable`退回，
  Receive/Reply terminal loop与Ready亦未接入，所以这仍是custom target可编译、shared语义测试覆盖而生产不可达的
  实现缝，不是已发布服务；raw-store SYSTEM revision/image仍为
  `bb16e694ed0d788a04844b87e78df2348c16ffb4c340ef937a78f8b746559163` / 581632 bytes，恰好反映未被root入口引用的
  代码尚未进入最终镜像。shared raw-store-format 181项、system-services lib 22项及formal host/cross/ELF/debt门
  全部通过，债务未增长；独立对抗审计无P0/P1，生产控制流回归覆盖留给Receive/test BootGeneration切片闭合。
- **Progress（2026-08-29，Insert Object + Insert claim耐久提交）**：Fresh四态中的唯一New分支已消费
  dual-absence authorization和仍由exact commit ticket持有的verified staging payload，按
  `ObjectPutNew Receipt -> immutable record -> Object COW -> internal-claim Ref COW -> Allocation -> transaction ->
  Flush -> inactive anchor -> Flush`形成并提交同一代；record、Object root或claim root中的任一片段都没有独立
  Write入口。mounted owner只在全部authority-free layout完成后被线性取走，pre-I/O planning或首笔Write明确
  `Cancelled/Unavailable`时恢复同一owner并保留Staging供原operation重试；首个成功Write后的失败继续fail-stop。
  每一placement/complete-plan阶段仍只有`InvalidAllocationCursor`能以`ResourceExhausted`普通返回，其余根、计数、
  digest、segment状态或write-set漂移均为完整性失败。第二次Flush后promotion从新owner取得generation，并由
  plan-specific helper把结果绑定为`New`；它精确令Object record与internal claim各加一、global logical charge增加
  实际record页charge，business Ref数不变。既有New promotion测试已补为同一用例直接断言这三个聚合不变量，
  同时保留Object root、record count与physical claim检查。至此Fresh的三种合法状态均已有同一writer/finalizer
  的耐久接线，`Insert Object + AlreadyClaimed`仍是无修复分支的完整性错误；但Receive/Reply terminal loop与Ready
  尚未接入，所以全部runtime commit helper仍不进入最终root镜像。formal host/cross/ELF/debt门与shared 181项测试
  通过、独立对抗审计无P0/P1；raw-store SYSTEM revision/image保持
  `bb16e694ed0d788a04844b87e78df2348c16ffb4c340ef937a78f8b746559163` / 581632 bytes。
- **Decision / Progress（2026-08-29，operation-neutral runtime executor与direct Receipt replay）**：唯一
  runtime durable-generation executor不再携带ObjectPut专属ticket/disposition字段；它现只消费完整plan、原
  deadline与不透明operation-local context，零设备效果时从plan恢复exact mounted owner并原样返回context，
  第二次Flush成功后则只从promoted owner读取generation。三条ObjectPut路径仍由各自helper绑定
  `(ticket, New|Deduplicated)`，统一finalizer只在writer返回后解释该context；没有复制第二条Write/Flush/anchor
  控制流，也没有让caller提交generation或result scalar。shared reply core同时新增RefCAS与ObjectRelease两条
  typed Receipt replay validator：它们核对exact mutation identity、拒绝未来generation，只接受Success或耐久
  NotFound/Conflict的canonical result shape；失败reply保持零scalar且不重读business tree。默认不启用
  raw-store-format的shared build、raw-store-format 182项测试、system-services 22项及formal host/cross/ELF/debt
  门全部通过。公开shared语义表面的变化使raw-store SYSTEM revision更新为
  `0224120b45108401ee0f344b40dcde9c7988879264c5dcb62b01db20c55f22a2`，image仍为581632 bytes、bulk/staging
  mapping仍为`3,4`/`5`；RefCAS/Release dispatch仍返回`Unavailable`且root入口仍fail-before-Ready，因此revision
  变化不是生产可达性证据。下一切片先复用同一mutation-admission下降并闭合RefCAS的耐久
  NotFound/Conflict，再单独接desired claim/Object authorization与success Ref COW。
- **Progress（2026-08-29，RefCAS durable terminal failures）**：production owner现复用唯一Receipt mutation
  admission walker，并以typed RefCAS intent驱动当前Ref tree的authenticated match。Replay只校验Receipt中的exact
  intent、generation与canonical terminal shape，不重读business tree；Stale直接返回`StaleOperation`；Fresh下只有
  authenticated `NotFound`/`Conflict`进入Receipt-only generation，沿同一operation-neutral writer完成write-set、
  transaction、两次Flush、inactive anchor与promotion，durable失败Receipt保持零result scalar。首次成功Write前的
  provider失败恢复exact mounted owner，完整性漂移或未知设备效果仍fail-stop；所有分支都在普通返回前scrub
  Receipt/Ref path scratch，可能线性移走owner的提交终结器还会显式断言mounted owner已恢复或完成promotion。
  `Ready`仍丢弃两条path并以零写入返回`Unavailable`，因此本切片没有
  提前接desired claim/Object authorization、success Ref COW、Release或Ready发布。raw-store-format 182项、
  system-services 22项及formal host/cross/ELF/debt门通过；root入口仍fail-before-Ready，未可达代码被消除，
  raw-store SYSTEM revision/image因此仍为
  `0224120b45108401ee0f344b40dcde9c7988879264c5dcb62b01db20c55f22a2` / 581632 bytes，bulk/staging mapping仍为
  `3,4`/`5`，不得把该结果表述为已发布服务。
- **Progress（2026-08-29，complete internal RefCAS generation）**：production owner中的RefCAS已闭合
  Replay、Stale、耐久NotFound/Conflict以及create/replace/tombstone success。nonzero desired从同一admitted
  generation的current Ref/Object closures取得exact internal claim与Object fact；lookup保留Present、
  AuthenticatedAbsent、ProviderFailure、IntegrityFailure四态，closure/root不一致或verifier无fact提前结束不会降格
  为absence。claim或Object缺失先销毁success source，再沿Fresh Receipt path提交耐久NotFound；ZERO desired只接受
  `None/None`授权。success依次形成Receipt layout、按core要求实际读取leftmost subtree签发boundary fact、形成Ref
  layout，再线性take owner进入`plan_ref_mutation`和唯一two-Flush executor；finalizer只从promoted owner取generation，
  并令reply的anchor generation与new sequence完全相等。runtime同时抽出无权威的generic Ref-mutation commit glue，
  既有ObjectPut claim-insert改为复用它，没有复制writer或扩大shared ABI。raw-store-format 182项、system-services
  22项及formal host/cross/ELF/debt门通过，独立对抗审计无P0/P1/P2；root仍fail-before-Ready，故没有运行时集成
  证据，raw-store SYSTEM revision/image仍为
  `0224120b45108401ee0f344b40dcde9c7988879264c5dcb62b01db20c55f22a2` / 581632 bytes，bulk/staging mapping仍为
  `3,4`/`5`。Release与Ready publication均未进入本切片。
- **Progress（2026-08-29，complete internal ObjectRelease generation）**：production owner现从decoded
  `ReleaseObject`与provider-selected domain直接派生typed intent，并先完成Receipt admission。Replay只校验
  exact durable Receipt，Stale零写返回；Fresh先取得exact internal-claim delete path，claim缺失提交耐久
  `NotFound`，随后完整扫描同一base domain的business Ref range，只有full-scan closure发现引用时才提交耐久
  `Conflict`。未引用路径继续核对同代exact Object，并对该domain的全部internal claim逐项绑定current Object以
  重算logical charge；每个claim leaf先复制到owner-private write-side页，嵌套Object lookup才允许复用read-side
  页，没有新增scratch、cache或反向索引。claim存在但Object缺失、任一closure/root/generation/value漂移均保持
  完整性失败。shared `authorize`一次消费claim path、Object、reference closure与charge closure，success charge
  只能由其派生；随后复用唯一Ref-mutation layout、left-boundary verifier、generation writer、two-Flush与promotion，
  只删除internal claim并更新claim/global/domain charge，Object root、Object entry与record physical claims保持
  不变。shared raw-store-format 182项、system-services 22项及formal host/cross/ELF/debt门通过，独立对抗审计无
  P0/P1/P2。新增公开typed intent projection使raw-store SYSTEM revision更新为
  `78dbf92a1d3bb5811f2041f96b225411aa843671e06bebb1e6c4ad38bbf693b5`；image仍为581632 bytes，bulk/staging
  mapping仍为`3,4`/`5`。root仍fail-before-Ready，Receive/Reply与运行时fault-injection尚未接入，因此这只是
  internal production-owner闭环，不是已发布服务；后续入口切片必须覆盖Replay/Stale/NotFound/Conflict/success
  以及首笔Write、两次Flush各故障点。
- **Progress（2026-08-29，raw-store Ready/Receive/Reply production publication）**：晋升后的唯一
  `RawStoreServiceOwner`现在被`publish_ready_and_serve`线性消费。全部可失败初始化都留在Ready以前；Ready失败先
  drop并scrub完整owner，成功后下一条控制流只能进入串行
  `wait -> Receive -> identity/domain -> decode -> dispatch -> Reply`循环，不分配第二份运行时状态、不重新mount、
  不安装兼容dispatcher。wait/Receive使用短控制面deadline；Receive成功后十条operation、下游block调用、
  Buffer观察与终查只继承信封中的同一absolute deadline。exact Reply handle与kernel-decoded envelope保留在同一
  帧，`origin == current_sender`及sealed boot-context domain解析先于request decode和任何业务副作用；known
  malformed request只允许`InvalidRequest/NotAuthorized`零标量窄拒绝，unknown operation fail-stop。正常结果
  使用与client decode相同的完整request关系验证器，补上ReadObjectRange等operation-specific success约束；Reply
  的deadline/cancel/stale/already-completed终态不回滚durable generation或已经完成的Buffer copy。kernel同时把
  `BootRootReady`收束为唯一生产composite：sealed Live `StartFact`与Active BootGeneration exact root事实只读
  分类ordinary/MM，ordinary发布Ready并交付`WakeBatch`，MM只观察已提交事实，首次MM Ready仍明确fail closed，
  不存在错误码探测、role硬编码或ordinary fallback。最终验证为runtime-native 3、shared raw-store-format 182、
  system-services 22、kernel 476、packaging 33项测试通过；formal host/cross/ELF/debt门通过，raw-store SYSTEM
  revision=`825092741a3db76a9ba98d80bb8799ee803b85d425bf5da2663eead57c485c43`、plan 640 bytes、
  image 987136 bytes、bulk/staging mapping=`3,4`/`5`，十二类debt均未增长。剩余边界不是第二条服务入口：正式
  BootGeneration producer、resident materialization、MM首次Ready及test BootGeneration尚未把该root带到真实
  QEMU请求/持久故障矩阵；后续结构化覆盖还须包含terminated root、lifecycle epoch漂移与ordinary Ready
  `WakeBatch`交付反例。因此STORE-1仍不能标记为可使用或VERIFIED。
- **Progress（2026-08-30，pre-effect recovery API收束）**：shared三类planning-failure wrapper已经删除裸
  `into_admitted_generation`，只保留线性消费的`recover_before_device_effect`；root同时删除未使用的
  `take_mounted/restore_mounted`，`commit_terminal_failure`只接收一份`RawStoreMutationTerminal`并把它同时
  用作Receipt语义与outcome context。该切片没有改writer、接新operation或扩大恢复条件。提交区间
  `1781677..77ad131`经独立对抗复核无P0/P1，shared raw-store-format 186项与system-services 22项重新通过。
  当前P2只剩system-services生产bin缺少直接host fixture：后续独立测试应覆盖RefCAS/ObjectRelease replay等价、
  first-device-effect前provider failure恢复exact mounted owner、fatal分支fail-stop及所有普通返回的mounted-slot
  完整性；不能为了fixture再造第二个service owner或writer。
- **Depends on**：DEV-1、BOOT-1。
- **Goal**：raw store 承载 immutable object bytes、上层服务的journals/refs与BootSession；workspace文件语义
  由VFS/assembler等上层编码，不进入raw store权威；
  它消费 DEV-1 发布的 exact device/capacity fact，不以分区表、静态常量或 workspace
  quota 猜物理设备容量。RAM backend 仅显式 recovery/test，不能静默 NORMAL fallback。
- **Required gates**：T1–T6；不同设备容量下挂载范围不越界且能识别全部normal逻辑容量；
  断电点、anchor选择、未引用尾部、corruption、两StoreDomain隔离、flush/barrier、open/closed
  session、重挂载对象与引用一致。

### RNG-1 SYSTEM Entropy Service 与 QEMU approved source

- **Status**：`ACTIVE`
- **Depends on**：IPC-1、AUTH-1、BOOT-1、DEV-1。
- **Goal**：实现 single logical authority、approved source ingest、Unseeded/DegradedNoEntropy/CryptoReady/ReseedRequired、non-idempotent RandomFill 与 Native/WASI adapter；M1 必须把授权 virtio-rng driver 接成首个 approved source并执行有界 source-health policy，使首用户 enrollment/credential rotation 可在 CryptoReady 下完成。无 source 仍允许不需要安全随机的 recovery/base mechanisms 运行，但不得用固定 seed、时钟或 PID 降级 enrollment。
- **Required gates**：T1–T6；无 source、卡死/常量/重放 source、CryptoReady 前 enrollment 拒绝、reply丢失、source epoch/gap fresh state rebuild、source provider death同一BootGeneration不可恢复且下一BootGeneration fresh seed、clone/rollback不复制流、request flood、VERIFY deterministic provider与NORMAL隔离。
- **M1 boundary**：实现 service state、受控 virtio-rng source、Native consumer 与 Identity/Credential enrollment；WASI adapter 随 WASM-1 验收，不作为 M1 门。
- **Architecture**：[`time-and-entropy.md`](../../../docs/architecture/kernel/time-and-entropy.md) §2.23 / D109；
  exact业务wire与定量profile为
  [`RandomInterface v1.1`](../../../docs/interfaces/service-protocols/random-interface-v1.1.md)。
- **Decision（2026-08-29，RandomInterface/DRBG/secret-memory 定稿）**：production固定
  HMAC_DRBG-SHA-256/256-bit strength，两个连续4096-byte approved batch完成首seed；64KiB请求，
  65,536次Generate/64MiB/600秒/clock epoch任一先到即hard reseed，queue 16、per-origin 1、QEMU
  Random/source call ceiling分别250ms/100ms，service-owned首次seed/source-gap attempt为400ms，Random CPU
  ceiling 50ms，4KiB为operation budget unit。RandomFill不在Unseeded/Degraded内现场串行seed。
  source profile固定为machine-sealed `VirtioRngConditionedV1=1`；source epoch/gap以两批重新Instantiate并
  保持OutputSequence单调，同健康epoch普通reseed为一批。conditioned-source screen保留最近八项digest，
  只检测sequence、短周期重复与明显卡死，不宣称SP800-90B验证；
  VERIFY deterministic provider为独立package/assembly且无production signing/enrollment capability。
  RandomFill只接受offset 0、exact page-rounded、预先全窗清零的dedicated
  `WriteTransferred Buffer + invocation Borrow(Read|Write)`，non-idempotent且reply
  丢失不得重放；operation policy新增closed
  `RestoreOnProviderReplyElseRevoke` disposition，Published后的non-Reply terminal不恢复owner。
  InvocationPolicyRuleProfile保持304 bytes，以byte 11编码`NoBulk=0/ReturnOnAnyTerminal=1/
  RestoreOnProviderReplyElseRevoke=2`、bytes12..15为零，并无兼容提升PolicySet/InvocationGrant domain到v2；
  non-NoBulk规则的唯一Buffer policy必须exact Borrow，Return允许ReadBorrowed/WriteTransferred，Restore只允许
  WriteTransferred。disposition进入InvocationPolicyDecision、v2 grant中maximum delegation depth之后且在
  PolicySetDigest之前，并在attachment Prepare写入linear custody journal；publication只推进相位，
  Published后的所有terminal path只读该值。terminal prepare到首个mapping effect前仍是可撤销短事务：
  任一preflight失败必须联合撤销Invocation token、Buffer `Terminating(action)`、VM/resident reservation与
  result staging，恢复`Pending + Published`；mapping commit开始后才进入不可失败尾段并固定action。该边界
  必须有“及时Reply预检失败、重试时deadline已胜出并选择RevokeOwner”的回归证据。
  实现顺序固定为三个不可混合的切片：先把现有Reply/cancel/deadline/provider-death restore收束到唯一
  action-bound terminal engine且保持仅`RestoreOwner`可达；再实现不可达的`RevokeOwner`完整清理闭环；
  最后才原子切入D125 schema/admission与production terminal selector。第二切片必须包含
  provider PTE撤销、owner不恢复、resident typed `BulkRevoked` custody、runtime `BulkRevoked`逐页journal、
  exact HiveBase scrub receipt消费、最后`Released(Bulk)`以及SYSTEM MM release acknowledgement；仅设置
  Buffer `terminal_revoked`、仅删除handle或留下无页身份的摘要都不满足出口。第三切片不得保留旧return
  fallback、双domain、runtime switch或可seal但不能在所有terminal cause执行的半条policy。
  RootImagePlan无兼容升v3并显式携带`MemorySecurityClass`；SystemSecret贯穿
  mapping/resident/MM/import/digest与snapshot/bulk/DMA/export gates，不新增重复machine profile。
  `LayoutMappingSet v6`在canonical MappingRecord编码class；`SOSMMI5`的object payload word46编码class，
  整个u64只允许0/1且其余保留word仍为零；`ResidentPageClaims`加入class，private integrity domain无兼容升
  `ScriptOS ResidentPageHandle v2`；materializer先mint并封存class，SOSMMI writer后序列化，MM只构造candidate
  并在Ready/import与既有resident逐页全等核对。BootRootPolicy在全部plan/StartupDataHeader/handle/Endpoint
  graph与DMA/non-DMA Endpoint bulk slices解析后、任何blueprint/source projection发布前，以一次
  authority-free联合门验证EntryContract和NORMAL exact-one Random/Source graph及Entropy exact tuple。
  该切片以ABI v5 domain为输入，再精确推进`BootRootObjectSet v2->v3`、
  `BootMemoryObjectRegistry v2->v3`、`BootCapacityJournal v3->v4`、
  `BootRootMaterialization v3->v4`、`BootMaterializerRollback v1->v2`、
  `BootResidentRootSet v2->v3`、`BootMmHandoffCommit v2->v3`、`BootMmMemoryControl v3->v4`与
  `BootMemoryImportOperation v2->v3`；不得复用ABI v5刚使用的domain。
  Entropy source scratch只有一条对exact rng provider的machine-approved WriteTransferred例外。
- **Implementation boundary（2026-08-29；2026-08-30修正接线门）**：先独立完成ABI v5身份链；
  再做shared RandomInterface codec/runtime wrapper；再做无权威no_std DRBG/health core；随后可以构建
  **不可达的**Entropy ELF/五槽handle plan/secret mapping/Ready contract。离线artifact和policy schema
  不拥有resident backing，也不产生运行时secret，因此无需等待D90；但在generic D90仍可由raw enum
  receipt代签、SystemSecret逐页scrub/recycle和typed final closure尚未闭合时，该artifact不得进入
  generation-ready signed bundle、不得materialize/StartCommit、不得发布Endpoint。class传播、codec或
  artifact可构建均不能冒充production Ready。
- **Progress（2026-08-29，RandomInterface codec/runtime切片完成）**：新增唯一
  `shared::random_service` canonical codec与Native typed Invoke/ReplyCommit wrapper；request只接受direct
  `Own`语义、exact v5 received identity、DescribeState零payload或RandomFill的`1..=65536` length、closed
  quality、offset 0与一枚Buffer，descriptor固定Borrow(Read|Write)。reply与exact request operation绑定，
  五态/profile/epoch/sequence关系、scalar-free failure、transport/delivery和零result attachment均失败闭合；
  hostile tests覆盖caller generation、Endpoint generation/epoch、reserved bits、未知值与operation错配。
  该切片没有DRBG、additional-input hash、bulk authority、SystemSecret、root artifact或production Endpoint。
- **Progress（2026-08-29，`entropy-core`切片完成）**：新增唯一authority-free、no-heap、no_std
  crate，使用RustCrypto `hmac 0.13 + sha2 0.11 + zeroize 1.9`且关闭default features；实现不可Clone/Copy/
  Debug/serialize的HMAC_DRBG state、exact §1/§6.1域编码、4096-byte conditioned-source screen、epoch/
  sequence/gap/quarantine/last-eight digest ring、production hard-reseed预算与独立deterministic test core。
  source screen/候选DRBG替换必须失败原子，Generate effect无rollback；counter exhaustion为Process
  fail-stop，不得降格成provider failure。验收至少包含NIST CAVP SHA-256/no-PR reseed KAT、公开test seed
  可复现与domain drift、constant/低distinct/four-word/ring duplicate、old/repeat/gap/higher epoch、provider
  lost、65,536次/64MiB/6,000,000,000 ticks/clock epoch、所有counter边界和dropped receipt。该crate不得接
  Endpoint/Buffer/Clock handle、VA/GPA、Ready、quota、custody或scrub；当前仍未创建production root。
  正式验证入口已同时覆盖host KAT、标准RV64 no_std dependency closure与exact ScriptOS custom target，
  不能再以单独开发者命令形成未受主门约束的绿色证据。
- **Progress（2026-08-31，`scriptos-entropy`服务与完整离线artifact）**：Entropy专用linker已经把
  state/source/control落为三个互不重叠、exact 4KiB、zero-file-byte、RW+NX的真实`PT_LOAD`并导出exact
  PIE相对符号；三页由linker直接以NOLOAD保留，不使用`#[used]`/`SHF_GNU_RETAIN` carrier，实际ELF因此保持
  当前closed-world producer要求的System V OSABI 0、五个`PT_LOAD`且无relocation，并已由真实producer接受。
  state页可容纳`MaybeUninit<ProductionEntropyCore>`且编译期固定尺寸，producer只从这些
  ELF mapping重分类state/source/stack为`SystemSecret`、control为`Ordinary`，没有追加synthetic mapping。
  canonical Entry/Ready digest、仅RNG direct依赖、五槽InitialHandlePlan、source bulk profile、deadline、
  budget与QEMU machine facts由`shared::system_boot`和machine input唯一给出；专用
  `build_entropy_root_artifact`形成包含PackageRevision、RootImagePlan/Image、ExecutionContext、
  InitialHandlePlan和signed BuildProvenance的无权威完整artifact；formal门验证custom target、ELF形状和
  legacy符号归零。production binary校验EntryContract/BootContext，向SYSTEM MM取得exact source
  bulk window，原地初始化`ProductionEntropyCore`，以canonical digest报告`Ready(Unseeded)`，然后同时
  服务source retry/reseed与Random provider Endpoint；pre-Ready失败才走typed ReadyFailed，post-Ready失败走D90。
  ABI v5的policy rule当前只支持静态`operation_units`，因此M1 RandomFill按64KiB上限固定保守准入16单位；
  length仍由typed codec/provider验证。按4KiB页数动态计费需要后续policy schema升版，不为Entropy增加
  kernel业务特判，也不阻塞本轮artifact或后续最小服务闭环。
  本切片没有把generic `build-system-root-artifact`/`SystemRootPackagePolicy`扩展成Entropy分支；Entropy仍由
  自己的complete producer与exact-six profile compiler消费。D90/SystemSecret closure机制已有production route，
  exact checked profile、machine-policy digest与host bundle/raw image已后续闭合，但formal-c3 production
  materialize/StartCommit尚未原子接线，因而这些已实现的service/artifact仍不等于generation reachable。deterministic provider继续是不同
  PackageRevision/AssemblyRevision。

### IDENTITY-1 本机用户、凭据、认证与单 workspace admission

- **Status**：`ACTIVE`（仅C4 root/控制面恢复；C5可信首用户与登录集成尚未开窗）
- **Stage boundary**：C4 空库时保持无用户，已有记录只恢复，不签发用户 admission；
  C5 才经 trusted local seat 完成 enrollment、正常 authentication/admission 和初始 membership。
  不把本任务的完整 Required gates 全部设为 C4 出口。
- **Depends on**：STORE-1、RNG-1、BOOT-1、AUTH-1、IPC-1、LIFE-1。
- **Architecture**：`docs/architecture/system-services/identity-and-credentials.md` §2.25 / D117–D120、D128。
- **Goal**：在 SYSTEM control workspace 实现分离的 Identity/Credential roots；固定稳定不复用 UserId、UserRecord/CredentialRecord journal、SecretBufferHandle、memory-hard password verifier 规格、typed AuthenticatedSession/WorkspaceAdmission handles、单 workspace direct User membership、disable/rotate/revoke 和 store-empty + trusted local seat + CryptoReady 的首用户 bootstrap。IDENTITY-1 提供 exact admission→LaunchAuthority 的消费者契约；bootstrap assembler 内的 `InteractiveActivationLoop` 消费它，首用户完成后也返回正常登录，不新增 login root。真实 terminal 登录到普通 shell 的集成证据在 C5 由 ASM/TERM/SHELL 共同给出。
- **Required gates**：T1–T6；store→Identity→Credential StartAfter 无循环、无默认/空密码、secret 只能以 `SecretBufferHandle` Move 给 Credential 且不进入 argv/env/log/scrollback/dump、unknown-user与bad-password等价失败、KDF 并发/限速耗尽、bootstrap并发/ACK丢失且不自动登录、credential/identity root死亡恢复、旧service epoch session、rename/tombstone/同名重建、disable/revoke 与 admission 消费竞争、snapshot/rollback/clone不复活凭据或复制membership、固定UserId/可编辑passwd-shadow debt归零。
- **M1 boundary**：一个本地 UserId、一个 normal workspace 和 direct User grants 必须真实可用；多用户完整对象 enforcement、跨 workspace 创建事务、group CRUD/派生授权属于 IDENTITY-2。

### PKG-1 SYSTEM Package Store

- **Status**：`ACTIVE`（C4 无用户 Package Store/catalog 恢复、只读服务与 assembler 准备已通过原出口；C5 用户 staging、Promote 与装配执行仍待实施）
- **Depends on**：C3 exact七根出口、STORE-1、MM-1/2、AUTH-1、IPC-1、LIFE-1、BOOT-1；
  typed D90 published/unpublished final closure必须已取代raw reclaim bool路径。
- **Architecture**：`docs/architecture/storage/immutable-package-store.md` §2.12、D92、D125。
- **Goal**：C4 闭合 SYSTEM Package Store 的包/catalog 验证、ready receipt 与 bootstrap assembler
  装配输入准备；C5 在真实用户 admission 后补齐 workspace staging→SYSTEM immutable PackageRevision
  promote→用户装配/执行的可用路径。Package Store不获得
  raw-store、MM或provenance的ambient authority，用户不可登录、挂载或遍历全局池。
- **C4 atomic boundary**：Package Store、Identity、Credential、bootstrap assembler四root、raw-store
  四domain/put staging、`BootstrapPackageCatalog` exact digest和默认 normal workspace 装配输入
  在一个无兼容的 exact 十一根generation中同时加入。C4 不要求用户 staging/授权启动，
  也不发布用户 admission；这部分在 C5 集成。禁止optional root、dummy role、C3 future
  binding或resource-only过渡manifest。
- **Design gates**：① 将已确认的D92-B固化为唯一ordinary DependencyRequirements schema、
  PackageRevision preimage与canonical正反corpus，exact binding只进入PackageInstance/AssemblyRevision；
  ② 定义唯一`MachineGenerationManifest`中独立的
  provenance roster/epoch，并证明boot signing key与provenance key不可互换；③ 固定
  full Native-capable manifest的其余字段、first-published-wins和reply-loss recovery。
  这些门完成前不实现Package root artifact、policy page或runtime state core。
- **Independent verified fact（不计作PKG-1进度）**：`verify_build_provenance_attestation`
  成功值已收紧为字段私有、无Clone/Copy/constructor/decoder/serializer的
  `VerifiedBuildProvenanceFact`，绑定exact attestation digest、verified payload、命中的signing
  key、expected PackageRevision与trust-policy epoch；公开可构造payload不再能代签“已经验签”。
  该typed verifier不决定C4 provenance roster/epoch的manifest schema，也不证明Package Store
  codec、root artifact或runtime adapter已完成。
- **Confirmed cross-task fact（2026-08-30，STORE-1 raw mutation sequence hard-cut）**：raw-store Fresh统一收紧为
  `domain_high_water < operation_id <= current_anchor_generation + 1`，durable Receipt统一要求
  `operation_id <= receipt.anchor_generation`；mutation-id policy revision进入ReadyContract。任何未来
  C4 caller只能在自己独占、串行的raw domain中从DescribeSession或最近durable reply的
  actual anchor checked加一取号；不新增持久cursor/lease或第十一项operation。Begin/Chunk不推进
  high-water，volatile Abort可复用候选；同一root内unknown completion仍fail-stop，下一BootGeneration只能从
  mounted object/ref/journal语义事实恢复并重新seed，不能猜旧易失cursor。这条不证明任何
  Package codec、journal、runtime adapter或root artifact已获批准。
- **Required gates**：设计门先以ADR/canonical corpus闭合；必须证明同一PackageRevision可被两个
  合法exact provider closure装配，二者保持相同self revision/provenance但产生不同PackageInstance、
  AssemblyRevision、ActionHandle、NativeLoadPlan与binding-sensitive cache entry。随后运行时通过T1–T6，覆盖
  caller/Buffer权威不可转发、canonical PackageRevision preimage、provenance验证、部分下载/取消、
  hash/signature mismatch、重复promote与reply-loss exact recovery、same operation字段漂移拒绝、
  durable object与revision publication的first-published-wins、每个持久崩溃点恢复、损坏fail closed、
  跨workspace信息隐藏、catalog缺失/错digest失败及默认仅一normal workspace。定量对象/
  chunk/buffer上限只能由完成设计门后的同canonical schema派生，不在candidate阶段预置。
- **M1 boundary**：完成最小可恢复publication、direct lookup、bootstrap catalog和assembler
  consumer；sealed code cache、全局搜索/浏览、完整GC/跨版本引用回收、多transaction并发与完整
  供应链reconciliation后置。
- **Deletes**：FAT `/disk/bin`、固定 cache/QEMU loader 作为 executable source。

### ASM-1 AssemblyRevision、NamespaceRevision 与 ActionHandle

- **Status**：`ACTIVE`（仅C4无用户装配输入准备；C5用户Head/启动尚未开窗）
- **Depends on**：PKG-1、LIFE-1、IPC-1；normal 用户 launch integration 另依赖 IDENTITY-1。
- **Goal**：实现 Actions、PackageInstances、ContentBindings、ServiceBindings、StateBindings、CapabilityPolicy、AssemblyHead journal/CAS 和增量 reconciliation。
- **Required gates**：T1–T6；多版本 direct binding、同一PackageRevision在两个合法exact closure下产生不同PackageInstance/AssemblyRevision/ActionHandle、old ActionHandle pin、provider death/rebind、HeadCommitted 前后 crash、single writer、inspect 脱敏、assembler recovery/death journal replay。
- **Deferred（D71，2026-09-07）**：无需包装二进制的直接 RPC action 保留为长期目标；
  参数/结果、stdio、取消/completion 与授权契约先设计，再开 M1 后 consumer 切片，不计入当前 ASM-1 M1 出口。
- **Deletes**：平面四字节注册名、运行期同名 lookup、PM `/bin`/provider 策略、路径选镜像。

### NATIVE-1 ScriptOS Native ELF、NativeLoadPlan 与 Rust custom target

C4 只构建/验证普通 Native artifact、依赖 corpus 与装配输入；首次普通用户 StartCommit/执行
在 C5 的真实 admission 路径验收。C4 的 host/ELF checkpoint 不代签此运行证据。

- **Status**：`ACTIVE`（仅C4普通工件/catalog消费；C5用户装载/执行尚未开窗）
- **Depends on**：ABI-5、MM-2、PKG-1、ASM-1、LIFE-1；正式 Native runtime heap 依赖 MEM-HEAP-1 的 M1 切片（D122），纯 target/ELF codec 不因此等待 heap runtime。
- **Goal**：提供 Rust custom target、linker policy、CRT/`_start`、panic/allocator、StartupData/EnvBlock parser、最小 libOS 和 package builder；输出真实 `ET_DYN` PIE/PIC、`NT_SOS_ABI/IMPORTS`、content/runtime-semantic PackageRevision inputs与detached signed BuildProvenanceAttestation，先跑通 single-member LoadPlan，再以真实 `/deps` 多 ELF corpus 完成 edge-bound eager relocation、GOT/PLT、TLS/RELRO；StartCommit 前 exact ABI/InitialThreadPlan 核对。
- **Required gates**：T1–T5；hello/coreutils 由 SDK 从零构建、malformed ELF corpus、segment/relocation overflow、ASLR 多次启动、W^X/text relocation、unknown note、dependency/version/symbol mismatch、两个版本并存、同一PackageRevision在两个合法exact closure下得到不同NativeLoadPlan/closure digest/cache entry、至少一个超出纯 `R_RISCV_RELATIVE` 的真实依赖调用、old kernel revision拒绝、无 runtime path/SONAME 搜索。
- **Native identification gate**：临时§81按授权修订：ordinary v1固定OSABI/ABIVERSION=0/0，
  以必需`NT_SOS_ABI/IMPORTS`与manifest全等核对表达ScriptOS身份，不为header标记维护LLVM分支。
  C3仍是缺少ordinary notes/promote的pre-v1输入。custom target/linker、producer、完整Native
  semantic profile与正反corpus必须按同一契约闭合；不接受0/3双值、GNU retain漂移或签名后改头。
- **Deletes**：`--oformat=binary` flat app、固定 VA image、PM copy image、QEMU loader app source。

### WASM-1 Core bring-up 与 Component/WIT 正式路径

- **Status**：`TODO`
- **Depends on**：ASM-1、LIFE-1、IPC-1、PAGER-1。
- **Goal**：先用真实 Rust Core target 验证一进程一实例，再固定 Component Model/WIT/`wasm32-wasip2` profile；adapter 只映射当前 Process 已持有 handles。
- **Required gates**：T1–T5；validator corpus、start/instantiate side effect 后 trap进入 D90、host-call wait/cancel、memory.grow commitment、WASI random/stdio/clock 无 ambient fallback、Native/WASM EntryContract 等价选择且不静默换轨。
- **Deletes**：手写 131-byte fixture 作为正式 ABI、import 直接绑定旧 syscall、共享 runtime 进程承载互不信任应用。

## 10. P4：VFS、namespace 与持久数据语义

### VFS-1 typed file/directory/object handle

- **Status**：`TODO`
- **Depends on**：IPC-1、AUTH-1、ASM-1、PAGER-1。
- **Goal**：保留现有 `FileSystem/Inode` backend 价值，但公共接口改为 NamespaceHandle/DirectoryHandle/FileHandle；open 一次绑定 exact object/generation/rights，后续 I/O 不重复路径鉴权。
- **Required gates**：T1–T5；NotVisible、handle revoke、rename/open 竞态、provider crash、partial I/O、read-only FileRevision mapping、无 PID/HPA/path ambient authority。

### VFS-2 原生 namespace 与 data/safe/tmp/mnt

- **Status**：`TODO`
- **Depends on**：VFS-1、ASM-1、PKG-1。
- **Goal**：assembler 构造 `/bin ActionView`、package-local `/app`、direct `/deps`、`/data/<username>`/`@workspace`、package-private `/safe`、activation `/tmp`、capability `/mnt`。
- **Required gates**：T1–T6；多用户不可见、DataGrant synthetic view、safe CoW migration+rollback、tmp 清理、mnt owner/charge不转移、普通应用不能遍历 Assembly/Package Store。

### VFS-3 capability-scoped symlink

- **Status**：`TODO`
- **Depends on**：VFS-1、VFS-2。
- **Goal**：实现 D108 `TargetText + ResolutionRoot`、Follow/NoFollow、readlink、bounded expansion、directory revision validation。
- **Required gates**：T1–T5；绝对/`..` 逃逸、窄 grant 委托、link swap TOCTOU、自环/互环/超长、dangling、package undeclared `/deps`、`/bin` action伪造、backend NotSupported。
- **Deferred**：hardlink、普通应用动态 mount、shared-writable file mapping。

### VFS-4 容量、revision 与 durable file boundary

- **Status**：`TODO`
- **Depends on**：STORE-1、VFS-1/2。
- **Goal**：消费 DEV-1/STORE-1 的可信 physical capacity fact，实现 thin-provisioned
  quota/reservation、system/others/own 脱敏统计、statfs 可再分配量、file/data/safe
  revision commit、D99 所需 flush receipt。M1 只要求识别容量和报告当前 grant；向用户
  提供 workspace 扩容选择及修改 grant 的事务后置。
- **Required gates**：T1–T6；quota 并发、共享包逻辑/物理计费、other workspace隐藏、write crash points、rollback、flush unsupported/failed。

## 11. P5：workspace env、stdio、terminal、focus 与 shell

C5 的 M1 交互闭包只接受一条顺序：

```text
InteractiveGateReady
  -> trusted login -> authentication -> exact workspace admission
  -> assembly/namespace/env prepared -> detached TerminalSession
  -> shell StartCommit -> ControllerReady -> local seat attach
```

这不是新的 task 或服务，而是 IDENTITY-1、ASM-1、ENV-1、STREAM-1、TERM-1 与 SHELL-1
共同交付的集成事务。PM 直启 shell、默认 UserId、raw getchar、shell Live 后直接抢 UART、
以及 shell exit 推导 machine shutdown，都必须在 C5/C7 对应删除门归零。

### ENV-1 Workspace Environment Service

- **Status**：`TODO`
- **Depends on**：AUTH-1、IPC-1、STORE-1、ASM-1。
- **Architecture**：`docs/architecture/system-services/workspace-environment.md` §2.22.1 / D116。
- **Goal**：在 SYSTEM control workspace 实现统一 Environment Service；按 WorkspaceGeneration 管 immutable base revision、session branch、scoped EnvViewHandle 和 canonical read-only EnvBlock。`export` 更新 session branch，显式 workspace-env CAS commit 更新 base；服务以 `NoEnvironment` EntryContract 自举。
- **Required gates**：T1–T6；并发 revision conflict、stale workspace/EnvView、key allowlist、非法编码/重复 key/size ceiling、shell handoff 后 branch 保留、已有进程 snapshot 不变、service crash 后已有 getenv 可读/新 required-env launch fail-closed、snapshot/clone/rollback exact revision。
- **Deletes**：assembler/shell 自报 env 字符串作为启动权威、ConfigView 占位服务、env 文件绕过服务写入、env 中的 cwd/stdio/identity/secret 授权。

### STREAM-1 EntryContract handles、EnvBlock 与 ByteChannel

- **Status**：`TODO`
- **Depends on**：LIFE-1、ASM-1、ENV-1、WAIT-1、VFS-1。
- **Goal**：在已固定的 StartupData v1.1/首次寄存器发布之上，完成 exact EnvBlock content schema、
  EntryContract 固定 slot/type/interface 与显式 initial handles；只使用 Process 的唯一 HandleTable，
  不增加 InitialHandleVector。实现 ByteSource/Sink、credit/backpressure、partial I/O、last-writer EOF、
  all-reader BrokenStream、AtomicWriteLimit；文件与匿名 channel 使用同一 stream contract。
- **Required gates**：T1–T5；launch escrow/abort、handle table full、writer leak、reader close、partial pipeline launch、shell crash、真实并发 pipeline、CompletionRecord status。
- **Deletes**：隐式 fd 继承、raw UART stdio、W-block capture/status、`/tmp/.pipe` 顺序模拟。

### TERM-1 SYSTEM Terminal Provider 与 TerminalSession

- **Status**：`TODO`
- **Depends on**：STREAM-1、BOOT-1、DEV-1；M1 trusted login integration 另依赖 IDENTITY-1。
- **Goal**：M1 先完成单 local InteractiveSeat、绑定 exact `(UserId, WorkspaceGeneration)` 的单 TerminalSession、UART adapter、cooked/raw profile、输入/输出 backpressure、presentation state、有界 scrollback和 escape/trusted-overlay 分域；实现 `TrustedPresentation <-> TerminalSession(exact generation)` 的互斥 SeatMode，只有 shell `ControllerReady` 后才 attach。后续再扩展多 session/controller handoff。
- **Required gates**：T1–T5；任一时刻一个 input consumer、trusted ingress 残留 scrub/丢弃并记 gap、旧 trusted-input generation 失效、ready/attach 前 shell 读不到输入、detach 不 EOF、后台输出不串线、scrollback truncation marker、output flood backpressure、clipboard/file escape拒绝、provider crash SessionLost、失败/exit 回到 trusted presentation。

### FOCUS-1 HiveBase WorkspaceFocusOperation

- **Status**：`TODO`
- **Depends on**：TERM-1、WAIT-1、ASM-1、IDENTITY-2。
- **Goal**：把 M1 provider-local seat attach 推广为多 workspace `TerminalSession(A) <-> TerminalSession(B)`：复用仍满足 freshness 的窄 workspace-entry auth state，但对 target exact generation fresh admission；随后以 FocusEpoch 唯一提交、one-shot SeatBindingPermit 和分离的 Seat/Foreground/Controller epoch 同时切换 scheduler/seat，commit window input fail-closed。任何 membership、resource handle 或 process context 都不从 A 转移到 B。
- **Required gates**：T3–T5；同一 UserId 有/无 B membership、认证状态有效/过期/撤销、既有 B session reattach 仍 fresh admission、A↔B 往返、旧 batch、并发/重放、target death、commit 前/后 provider crash、freeze timeout、shutdown 竞争、`exit` 与跨 workspace `logout` 分离。
- **Deletes**：workspace syscall passthrough、shell轮询前台 id、UART 当前 PID 路由。

### SHELL-1 InteractiveShellEntryContract-v1.1

- **Status**：`TODO`
- **Depends on（M1）**：IDENTITY-1、ASM-1、ENV-1、STREAM-1、TERM-1、VFS-2/3；完整多 workspace 形态再依赖 FOCUS-1。
- **Goal**：shell 是普通 Action。M1 实现单 session REPL、StartupData/initial handles 校验后的最小 `ControllerReady`、ActionHandle lookup、argv/quoting、cwd、session env `export`、显式 workspace env commit、退出码、重定向、并发 bounded pipeline、CompletionRecord 与 coreutils；普通 `exit` 关闭当前用户激活并回到 trusted login，不触发 shutdown。完整形态再实现 ControllerLease/Handoff、foreground exact ProcessHandle set、controller-loss恢复并用至少两个 shell package 验证兼容。
- **Required gates**：M1 T3–T4：真实 credential→admission→shell StartCommit→ControllerReady→seat attach 命令闭环，StartCommit 前失败无进程发布，StartCommit 后 ready/attach 失败由 D90 停止 exact shell/BoundToLauncher 并关闭 session；export/新进程 snapshot、cwd/symlink、stdin/out/err重定向、三段并发 pipeline、部分 stage 启动失败、Ctrl-C typed stop、shell crash/exit 后 channel/child/session 收口并恢复 trusted login、无固定 PID/process group/signal；完整 T5 再覆盖多 TerminalSession、nested handoff、old lease 和 workspace A↔B。

## 12. P6：workspace stop 与整机 power

### POWER-1 MachineShutdownOperation 与 MachinePowerControl

- **Status**：`TODO`
- **Depends on**：AUTH-1、WAIT-1、HiveBase BootMonotonic。
- **Goal**：只有 HiveBase 接受 poweroff/reboot，CAS `Running -> ShutdownCommitted`，关闭全机 admission，形成 exact operation/epoch/deadline。
- **Required gates**：T3–T5；未授权/陈旧/重复请求、poweroff/reboot竞争、普通 guest SRST拒绝、deadline forced escalation。

### POWER-2 WorkspaceCloseEpoch 与依赖 drain

- **Status**：`TODO`
- **Depends on**：POWER-1、LIFE-1、ASM-1、BOOT-1、TERM-1。
- **Goal**：assembler drain 普通 provider，PM 停 root restart并执行 D90，kernel发布 KernelQuiesced，SYSTEM control workspace最后退出。
- **Required gates**：T3–T5；provider拒绝停止、PM/MM/assembler crash、receipt缺失、多 workspace并行、restart不得借整机 reset shortcut。

### POWER-3 clean/unclean durable boundary 与 ResetCommit

- **Status**：`TODO`
- **Depends on**：POWER-2、STORE-1、VFS-4。
- **Goal**：BootSessionOpen/Closed、store settle、block flush/barrier、opaque durable receipt、HiveBase ResetCommitted 后不再进入 guest。
- **Required gates**：T3–T6；每个持久 crash point、flush失败、SBI返回、unclean next boot recovery、poweroff/reboot共路。
- **Deletes**：shell exit 推导关机、PM 固定 shutdown cascade、guest kernel直接 SRST、伪造 clean。

## 13. P7：剩余安全与资源服务

### IDENTITY-2 跨 workspace membership/create 与 group principals

- **Status**：`TODO`
- **Depends on**：IDENTITY-1、ASM-1、VFS-1/2、STORE-1，以及 HiveBase workspace draft/commit/tombstone lifecycle。
- **Architecture**：`docs/architecture/system-services/identity-and-credentials.md` §2.25.5–9 / D119–D120。
- **Goal**：完成 WorkspaceCreatePermit → HiveBase invisible Draft → Membership/Assembly prepared receipts → WorkspaceCreatedFact 的唯一提交事务和幂等恢复；实现多 User direct membership/revocation，并提供只含 UserId、认证 epoch/freshness 与允许 operation ceiling 的窄 workspace-entry auth view，供 FOCUS-1 对每个 target generation 重新 admission，不把完整 credential session 或 source workspace authority传递过去。其后按独立可验收切片加入稳定 GroupId、扁平 User→Group、group-derived Grant/DataGrant/workspace membership、VFS group owner/DefaultCreateGroup，最后按 Linux personality 的真实需求提供 adapter-local uid/gid mapping。
- **Required gates**：T1–T6；pre/post-commit每个崩溃点、reply丢失不创建B2、receipt跨generation/digest伪造、同一 User 对 A/B 的 admission 独立、旧/撤销 auth view 或旧 B generation reattach 失败、clone不复制成员/group、rollback不恢复撤销、parent不继承权限、账户disable与既有进程策略、GroupId同名重建/epoch失效、非成员DefaultCreateGroup、无group password/nesting/core numeric gid。
- **Deferred**：group nesting、跨设备身份联邦、账户恢复介质、设备根密钥与凭据 at-rest encryption必须先有独立ADR。

### AUDIT-1 安全审计与资源归因

- **Status**：`TODO`
- **Depends on**：AUTH-1、IPC-1、ASM-1、STORE-1。
- **Goal**：typed action/IPC/CAP/package/namespace/device/workspace operation 的 bounded audit；保留 origin/current provider/charge，默认不记录 payload/文件/按键。
- **Required gates**：T1–T6；buffer pressure fail-closed policy、SYSTEM reserve、hash-chain batch、privacy redaction、fast/slow path同一事件语义。

### DEV-2 完整设备/driver 生命周期

- **Status**：`TODO`
- **Depends on**：DEV-1、LIFE-1、POWER-2。
- **Goal**：driver publish/revoke/restart、IOMMU domain或bounce contract、hot unplug、DMA teardown receipt、设备审计与治理规范。
- **Note**：此前用户决定暂缓深入设计；实现前若出现影响安全边界的新选择，必须先更新对应架构正文，并在需要记录取舍时新增 ADR，不能由实现任务私自发明。

### NET-1 网络渠道与跨边界 transport

- **Status**：`TODO`
- **Depends on**：IPC-1、DEV-1、RNG-1、AUDIT-1。
- **Goal**：保留统一 Channel 性能接口，但真实网络使用 typed endpoint/buffer、authenticated gateway、deadline/replay/idempotency；lore server 同步使用 quarantine/SyncPolicy。
- **Deferred**：自研无服务器组网、PBFT/aware、UB 网络。只有架构触发条件满足后再立项。

每 workspace 选择 kernel 版本/外来 guest OS（D77）与直接 RPC 命令（D71）已于 2026-09-07
确认继续保留，M1 后置。它们的设计触发条件见 `docs/roadmap/deferred/index.md`；当前不新建
loader/Action 变体或占位任务。已确认目标不等于完整启动/调用契约已经定稿。

## 14. P8：最终收敛

### FINAL-1 删除 POC 兼容面

- **Status**：`TODO`
- **Depends on（C7/M1）**：M1 对应替代切片已 IMPLEMENTED，C6 的适用 test-generation
  验收、覆盖映射、删除清单和回滚演练通过；不以前置 VERIFIED 要求提前删除旧路径，也不等待 M1 外 P7/WASM/FOCUS。
- **Completion**：C7 原子删除后从正式启动路径复验 M1 并记录切片完成；FINAL-1 的完整
  VERIFIED 仍须下面全部 Required gates。长期全矩阵在对应后置功能可用后收敛，不阻塞 M1 删除。
- **Required removals**：
  - `SYSCALL_PRINT..SYSCALL_WORKSPACE`、40-byte Message、旧 Error；
  - PID send/recv/watch/process_create/map_block/workspace passthrough；
  - flat app、QEMU loader executable、FAT `/disk/bin` 启动；
  - 全 VU cache/RAM disk/MMIO writable mapping；
  - RAM/device 分散 DTB 解析、固定 RAM fallback/ceiling、固定启动 hart 集或静默截断、固定 virtio slot 与
    block capacity；
  - PM/assembler/VFS/store/shell 中场景编排和固定 PID；
  - raw getchar/print/time、W-block argv/status/capture、`/tmp/.pipe`；
  - guest kernel/PM 直接 SRST；
  - crate README、注释和测试说明中与新 `docs/architecture/` 权威正文冲突的旧权威文字。
- **Required gates**：T0–T6；debt scan 归零；全量 source/manifest/doc audit；所有正式路径都有正向、负向、故障和恢复证据。

### FINAL-2 权威文档与可复现手册

- **Status**：`TODO`
- **Goal**：`docs/architecture/` 只承载目标语义，`docs/decisions/` 记录 ADR，本 PLAN 只保留当前状态；ABI/VFS/WIT/device 等定量规范各有唯一文件；README 只导航；构建/运行/恢复步骤从 clean checkout 可复现。
- **Required gates**：全链接无死链；每项架构不变量能映射到代码 owner、测试和运行证据；正式文档直接包含实现所需语义，不依赖外部历史材料补足。

> 原 `docs/PLAN.md` §15「当前执行窗口」已迁至 [`roadmap/milestones/closed-world-cutover.md`](milestones/closed-world-cutover.md)。

## 16. 每个任务的交付模板

开始任务前必须写清：

1. 引用的架构章节/ADR；
2. 当前代码事实和 Atlas/源码影响半径；
3. 唯一权威、输入、输出、状态和线性化点；
4. 允许改动的模块和明确不改的边界；
5. 正常路径、对抗路径、故障/恢复路径；
6. 将被删除的旧实现；
7. T0–T6 中实际需要的 gates；
8. 可观察的完成证据。

任务完成时必须回填：实现文件、测试名/命令、QEMU/恢复证据、仍存在的限制和 debt scan 变化。不要继续把数百行逐次调试记录写进本计划；真正影响架构的结论进入对应架构正文，取舍进入 ADR，ABI 数值进入对应规格，普通调试过程留在 Git commit/issue。


### 2026-09-08 Native6 / Audit七根生产接线 checkpoint（2.7/2.8未完成）

AuditStream33采用exact Drain/Wait wire，非转移/复制/Restrict对象；唯一观察权在Audit的
StartCommit不可失败尾段安装admission/source并绑定exact StartFact，死亡只撤销观察权。
Drain直接复制656字节到Audit私有spool，完整copy成功后消费source；保留其他control入口480字节。
Audit ELF为6 code + 1 rodata + 328 spool + 1 startup + 16 stack = 352页；整个generation
40个MemoryObject、829 semantic页、24,797 import words即49页，合计878/1024，余146页。

实际镜像检查补获Audit BootClock初始策略漏MachineFacet的问题；已修复且正式门直接认证并
校验真实raw bundle的kernel root语义。PM在MM启动后的首个阻塞许可由block改为Audit，MM Ready
仍切回PM并唤醒exact Audit permit；未放宽为任意root，未修改通用拓扑或调度策略。

正式门`audit-seven-v3/formal.log`通过shared239/kernel882/packaging67/runtime-native25/
system-services6/security11/entropy21/layout9，以及独立真实raw语义测试。37条runtime ROOT
全部≤24,576 bytes，MM first Ready恰为24,576，bootstrap为59,712；均未提高预算。
身份及完整输入保存在该目录`sha256.txt`和`audit-seven-v3-runtime/run.py`：

- kernel `e5fc30f0adcab4dcccd9535344d8c457a4299b78f7b647673350ea6394ef88ef`；
- profile `7bb316bec279b12e4d26809f305cbbbd682ceb9c80469755f6c7a9240af0adb3`；
- raw `a24725257322ec421f84bb6f28a5f80c8167227fcb363bd44852c7d0e902064a`。

QEMU trace：MM Ready trap16、Audit Start18/Ready24、空Drain25/Wait27；六次成功Drain为
72/120/153/183/208/218，逐次返回[656,0,0]；七根均StartCommit，block/rng已Ready。
Entropy MM op4的四次请求立即DeadlineExceeded，237末次后238 ReadyFailed(ResourceExhausted)，
239在Unhealthy后的Audit trap停机。此证据不冒充mount/CryptoReady、跨64记录或完整D90收尾；
精确容量failure、copy故障、消费者退出及2.4整代收尾继续分别闭合。运行副本已删除，输入raw保留。

### 2026-09-08 Entropy source生产接线 checkpoint（WaitMany待接入）

MM启动请求改用已有1M-tick上限；source Buffer寿命独立绑定ReadyContract v3和grant revision2。
共同launch授权采用有限30秒/epoch4。FillBatch生产Start、bulk publication、Receive双重校验及
canonical Reply只开放Entropy→RNG，复用现有ReturnOnAnyTerminal，不新增IPC状态或公开wire。

v5真实MM op6/Reply/Entropy TakeResult均成功，随后owner-side Describe返回WrongState22；
consumer改用MM exact窗口与成功TakeResult的terminal归还事实，保留provider-only观察权限。
v6正式host/cross/ELF/debt/signed raw门通过，kernel885；37个runtime ROOT保持原24KiB门，
InvokeStart23,936、Reply23,280、MM first Ready24,576，SoS入口59,712/65,536，HS122,896/131,072。
实际resident仍为878/1024页。冻结工件及输入见`audit-seven-v6/sha256.txt`、
`audit-seven-v6-runtime/run.py`和`observations.json`：

- kernel `0e78a23868f1ce39393a6789027b5b8b70784d67249ae8001d6fe4a29f51f9b5`；
- profile `5e8d04a2b87369e2de06f3594da6481629b623bbc0afba0c1bf4f56a8fecc21c`；
- raw `fdc52a0adf6eab74bda71b8821403abc4db536379774e490c48fe8a327db30c5`。

v6 trace203提交Entropy Ready，208创建FillBatch；211的双目标WaitMany返回InvalidDescriptor11。
213真实Cancel成功，215使用fresh cleanup deadline的Wait超过原Invocation grant并失败，216
Entropy ProcessExit后恢复MM，217被Unhealthy terminal-only门拒绝。WaitMany沿既有同一WaitCore
契约接入；grant清理与整代收尾债务分别处理，不用此记录代签D90资源闭包或CryptoReady。


### 2026-09-08 Entropy WaitMany生产checkpoint

双目标WaitMany复用ordinary Invocation wait与唯一WaitCore；附加证明只记录原spec Buffer、
两个wire spec及本地Random Endpoint授权，不缓存ready状态，也不增加另一套调度/队列。
commit重验Buffer内容与capability/route后，交给既有poll/register/recheck，保留单winner和原user key。
两个新增测试覆盖精确Entropy形状，以及真实Invocation terminal/反向Endpoint入队的阻塞唤醒、
双ready即时首spec选择与结果单次提取；机制fixture不冒充RNG生产身份证明。

v7完整正式门通过：kernel887，37个runtime ROOT均不超过24,576 bytes；Wait入口23,712，
ordinary Invocation wait23,600，SoS入口59,712，HS122,896；resident仍为878/1024页。
证据位于`audit-seven-v7/sha256.txt`、`audit-seven-v7-runtime/trace.live`和
`audit-seven-v7-milestones/trace.live`：

- kernel `12878fa7a5848a1b9a20196969f7252adb6da9fcfa54012f8e3ec7f2656af7f1`；
- profile `5e8d04a2b87369e2de06f3594da6481629b623bbc0afba0c1bf4f56a8fecc21c`；
- raw `0c489933b19d90958bbb72a6174b61ac16e26de6543d739ab47973d7ad9936ff`。

实际trap211的WaitMany阻塞并切换MM，随后Audit完成第5次Drain；RNG首次Receive230返回
OperationDenied7，231声明退出，232下一RawStore trap被Unhealthy guard停机。共享active-provider
分类仍只包含MM/Block，精确定位为进入RNG descriptor/bulk/provenance检查之前的拒绝；下一切片
补齐该分类。低干扰milestones同样观察Audit/block/rng/Entropy Ready、5次Drain及同一停机位置，
CryptoReady=false。不能用本checkpoint代签两批FillBatch、mount、跨64记录或D90资源闭包。


### 2026-09-08 RNG provider入口与RawStore mount checkpoint

v8仅补共享active-provider分类的RNG项；全部身份/Ready门保留。完整正式门通过，kernel887，
37个runtime ROOT及SoS/HS栈预算不变。冻结工件`audit-seven-v8/sha256.txt`：

- kernel `ec3adcf84d1afde1711f896aef12585860b036dc3923f1236833c815f6947282`；
- raw `4168de09be3876f1271812d7e1887a234cebe5d5d73fbdb1667f775113bbd633`；
- provisioned `162df7fe40b9ba8d3a27efc7c0647f3ccf232d8b700fd3919e1a2ae73b3ce608`。

完整trace230 RNG Receive成功，231 provider Describe返回OperationDenied7，232成功Reply
Unavailable5；Entropy245 TakeResult和246 Close成功，后续实际retry8159 Receive、8161失败Reply、
8169 TakeResult、8170 Close再次完成。source附件预算0不能通过Describe cost1门，provider-only
journal检查无须放宽。RawStore8135真实Ready；8179是idle supervisor timer进入统一trap入口后
被调试脚本的VU-only cause筛选主动截停，不是guest fatal/Unhealthy证据。

独立低干扰`audit-seven-v8-milestones/trace.live`观察RawStore Ready时Drain=300，随后总计421条
656-byte Drain成功；root indexes2/3/4/5/6均成功Ready，CryptoReady=false。取得mount/跨64证据后
由host SIGINT停止observer并清理QEMU；不能写成观察目标全部达成。PM/MM沿前缀既有证据。
2.2/2.3/2.4/2.7/2.8保持未完成，source成功两批与CryptoReady继续验证。


### 2026-09-08 FillBatch预算对齐与CryptoReady checkpoint

FillBatch descriptor及RNG source attachment policy使用现有operation budget1，RNG ReadyContract
v3同时绑定此成本；Entropy ReadyContract v3已覆盖同值，不再升版。provider-only Published custody
和grant权限检查保留，真实Native/profile重生。shared240/kernel887及完整正式门通过；37个runtime
ROOT仍≤24,576，Wait23,712/ordinary Invocation wait23,600，SoS59,712/HS122,896。
资源诊断为40 MemoryObjects、829 semantic+49 import=878/1024页，146页余量，未扩池。

冻结`audit-seven-v9/sha256.txt`及resident-budget记录精确输入：

- kernel `ad1a772618f9af9110805323c9faf675672041c72bf3e758da17941bbb0b0bc0`；
- profile `92640565eea80c0b0bfe576079bc6f5b447247dc2c7132afc62025748300671e`；
- raw `04187b5f2d519cfdf25fd1058aca2ad469febe86798e2d63e3257133c0dbf2d6`；
- provisioned `024d907a8085e446ba4247a2418ab9eabeafc4bb6c1e0e6d0147f9111e101edf`。

`audit-seven-v9-milestones/trace.live`实测Entropy CryptoReady(state3)时Drain=7，RawStore Ready时
Drain=301，全部目标到达后正常停止observer。Crypto断点绑定Entropy ELF SHA，重新核对ecall
0x42fe及状态写入后的0xc738，只读取状态字节，不读取熵或密钥材料。
精简`audit-seven-v9-source-proof2/trace.live`补证RNG同一4096-byte RW窗口两批Describe成功，
Reply epoch/sequence依次1/1、1/2且提交成功；Entropy两次TakeResult返回48-byte envelope、Close
成功，随后同一状态进入CryptoReady。首次source-proof因GDB的只读pending属性命名冲突停止，
属于observer错误，未算功能证据；修正只改observer属性名，guest工件未变。

详细`audit-seven-v9-runtime/trace.live`另保留延迟风险：253第一批真实Success Reply，268
Entropy TakeResult却因原Invocation grant到期返回DeadlineExceeded8，269 Close返回OperationDenied7，
270退出，271下一Audit trap触发Unhealthy guard停机。此结果不撤销低干扰正常运行的成功事实，
也不能被成功结果掩盖；终局读取/清理授权寿命作为下一独立切片。2.2/2.3/2.4/2.7/2.8仍不勾选，
故障copyout/source保留、容量first-failure、D90及PM整代teardown尚未闭合。


### 2026-09-08 最后Invocation observer释放与Unhealthy Close checkpoint

formal split Close改用当前本地slot、完整StartFact与terminal current-root proof，不再依赖存活的
provider/Endpoint policy。最后observer先预检并释放精确published result reservations，一次性放弃
未领取结果后关闭handle；非最后observer不消费结果，Pending Close不取消调用。Unhealthy仅新增
canonical Invocation Close的入口/回复边，其余ordinary操作仍被拒绝。

真实Move result夹具覆盖Close-before-Reply与Reply-before-Close，缺失reservation、prepare/drop、
table漂移及过期/撤销grant下释放保持既有检查。shared240/kernel887与完整正式门通过，37个runtime
ROOT未扩预算；Close从24,144降至18,096 bytes，ordinary cap为24,032，SoS59,712/HS122,896。
实际resident仍为829+49=878/1024页。OpenSpec strict通过。

冻结`audit-seven-v10/sha256.txt`：

- kernel `5613f1743ec1db6559c3a7d3c013f167dd1952bda1921b69373422fd0855f229`；
- profile `92640565eea80c0b0bfe576079bc6f5b447247dc2c7132afc62025748300671e`；
- raw `34953c5f240fe6bcf5d3fcb6387f1d10ce86c087f59193f7ee84665717e9012c`；
- provisioned `89c4254145704c907d38f14a33dde8798f5c7d51a539958621a9a095c4cfc418`。

`audit-seven-v10-runtime/trace.live`实测MM Take201/Close202、source Take250/Close251和
Take302/Close303均成功，RawStore Ready在8168提交。8184是supervisor idle timer，触及observer
的VU-only cause过滤边界；不是guest fatal，也不作为Unhealthy证据。

负向夹具按原始日志分别留存，未把未到达的Close写成成功：

- `audit-seven-v10-provider-death-close`在注入前、Drain6后Audit trap停机，未到mount/CryptoReady；
- `audit-seven-v10-provider-death-close2`在首批RNG Reply前注入真实ProcessExitDeclare，进入退出
  入口后RawStore先调度，其普通调用被Unhealthy guard拒绝；
- `audit-seven-v10-provider-death-close3`显式注入先调度的RawStore/Audit退出，三次实际terminal
  入口通过到后续调度；随后PM的ecall `0xa14440a0`被Unhealthy入口拒绝，Entropy未获执行Close。

该夹具只改guest ecall请求，不改内核或ledger；额外root退出属于负向场景，不代表正常收尾。
PM Unhealthy入口属于2.4独立闭环，不能继续通过observer跳过它取得虚假成功。当前仅证明Close
机制、正式栈门与正常Close回归；Unhealthy Close返回和D90完整资源释放证据仍待2.4接通后补齐。
2.2/2.3/2.4/2.7/2.8均不勾选。


### 2026-09-08 Cancel精确deadline仲裁checkpoint

Invocation authority的Cancel prepare复用既有deadline_result；now等于operation deadline时，
grant虽仍有效，终局已按Deadline处理，不能提交Cancelled。IPC split revalidate接受同一私有
prepare产生的Cancel/Deadline cause，bulk层原本已按token cause选取清理，无新增路径或token。

13项定向Cancel测试与完整正式门通过：kernel888，37 runtime ROOT仍≤24,576 bytes，Cancel
21,968、Close18,096、ordinary cap24,032；SoS59,712/HS122,896。authority新测试覆盖精确/晚于
deadline及epoch mismatch、prepare/drop零effect和终局不可变；真实IPC fixture同时覆盖正常Cancel
和精确deadline，包括snapshot漂移拒绝、split preterminal/terminal与队列引用释放。第一次新增
fixture超过原4对象容量已拆成独立单对象case，未扩大生产容量或测试policy。

冻结`audit-seven-v11/sha256.txt`：

- kernel `b6e80f921507249b25d4047569c725bb60edd1324ec70fb84648a5fc25f55206`；
- profile `92640565eea80c0b0bfe576079bc6f5b447247dc2c7132afc62025748300671e`；
- raw `1570a01bffcf079e08e27e764c6fac82ee64c840e4d700000d84f28f306102ca`；
- provisioned `cc5fde5729cade5ae115828c5663f6e834a1b2300d121d5af756d40245b21a3c`。

`audit-seven-v11-source-proof/trace.live`和`observations.json`实测六次RNG窗口Describe成功、两批
Reply(epoch/sequence1/1、1/2)、Entropy两次48-byte TakeResult与Close成功；CryptoReady在Drain7，
RawStore Ready在Drain301。全部目标到达后停止observer，未读熵或密钥内容。resident诊断仍为
829+49=878/1024页，boot prefix与签名输入一致。此为正常路径回归，不声称实际Cancel trap恰好
命中deadline；精确tick仲裁由authority/真实IPC测试验证。

2.2/2.3/2.4/2.7/2.8保持未完成。v10注入暴露的PM Unhealthy入口、Invocation观察授权寿命、
copyout/source保留与容量first-failure仍是独立后续切片；不以本次正常启动通过代签故障闭包。


### 2026-09-08 Invocation观察期限与延迟TakeResult checkpoint

共同Start producer固定observation deadline为Endpoint grant期限，DelegatedCall再取已核验
parent Reply grant的同epoch交集；PreparedCallerInvocation将其原位带到两个实际handle mint，
operation deadline仍唯一约束终局竞争。现有Wait/Cancel/TakeResult grant checks不变，Close
释放语义不变；不重读源handle来延长或收窄既有观察权。Send不签发观察handle，摘要中的对应
值确定为operation deadline。InvocationGrant domain升v3并承诺该值，policyset仍v2，无wire扩展。

73项IPC测试与完整正式门通过：kernel889、37 runtime ROOT全部≤24,576 bytes。Start23,968、
ordinary cap24,064、Cancel21,968、Close18,096；SoS59,712/HS122,896。实际resident仍为
829+49=878/1024页。真实Invoke/Wait/Cancel/TakeResult夹具覆盖operation到期后观察、source
Close/Restrict不追溯、grant inclusive边界、过期仍拒绝、一次性消费；delegated真实调用测试覆盖
Endpoint/Reply两个上界先后取交集以及parent Reply已消费后的child读取。原revocation和result
attachment delivery回归保持通过。当前正式C3仅OwnCall，独立bulk delegated接缝债务见临时§27。

冻结`audit-seven-v12/sha256.txt`：

- kernel `22e38e2bf829adf9bd6408c5150bd86f2131991ee80c182c86d9d3c503e8259b`；
- profile `92640565eea80c0b0bfe576079bc6f5b447247dc2c7132afc62025748300671e`；
- raw `c6dc0ba2aa17f2fe3dacbec9d3646f965acebd5f8835ef0ee0b4f2c4ececfa59`；
- provisioned `01053756b3e99c25040baac302915e2a3f57ebae08afbb2206aa65af2ee7b0f1`。

`audit-seven-v12-late-take2/trace.live`与`observations.json`记录实际延迟：第一笔source
Invocation `0x3000001000007`的operation deadline为466,836,450/epoch1；RNG先完成Success Reply，
observer在原TakeResult之前注入canonical zero-spec SleepUntil(467,086,450)。该真实sleep返回
DeadlineExceeded后，恢复原同handle的TakeResult，实际返回Success/48 bytes，随后Close成功。
第二笔Reply/TakeResult/Close同样成功；RawStore Ready时Drain300，CryptoReady时Drain301。
不改kernel/ledger/grant或读秘密payload，延迟期间仅使用既有用户态sleep请求。

首次`audit-seven-v12-late-take`虽完成CryptoReady/mount，但rewind PC后未保留第一笔Take的
返回断点，错误把第二笔结果标成late success。其OBSERVER-LIMITATION明确撤销这个标志的证据
资格；修正observer后只认late-take2精确handle的返回，guest镜像不变。

§25的期限分层已落实；没有承诺超过source grant期限也能读取。2.2/2.3/2.4/2.7/2.8仍未完成：
Audit copyout/source保留、精确容量first-failure及PM整代teardown继续分开处理。barrier之后不再
运行用户Close，剩余引用由D90关闭，不能用这次Active延迟读取代签Unhealthy资源闭包。


### 2026-09-08 Audit Drain preflight拒绝与source保留 checkpoint

冻结v12的`audit-seven-v12-drain-reject/trace.live`及`observations.json`记录了两次真实失败，
kernel/boot/profile/provisioned raw身份与上一checkpoint相同，无代码或页表修改。Audit首次
WaitOne返回`[0,0,1,4294967296]`，即sequence1/READABLE1。在首条Drain成功前，observer仅改
用户请求寄存器，先把656-byte目标设为未映射VA1，再设为Audit自身RX代码地址0x9a5a4bcc；
两次均实际返回`[12,0,0,0]`。每次失败后调用原Clock::Now取得新期限，再调用同AuditStream的
WaitOne，返回均与基线完全一致，期间没有成功Drain。恢复原请求后返回`[0,656,0,0]`，输出
记录revision1/length656/EventId(1,1)，成功分支计数第一次增至1。

后续RNG两批Reply(1/1、1/2)、Entropy两次TakeResult/Close通过；CryptoReady在Drain6，
RawStore Ready在Drain301。所有目标到达后停止observer，未见formal stop/fatal；输入SHA与
trace摘要已核验，运行raw副本已删除。保留run.py/observe.py/trace.gdb用于复现。

没有新增生产机制，也没有重复构建未变化的kernel；沿用v12的kernel889/完整正式门结果。
此处证明完整range/权限preflight失败不会消费source，不能代签验证后发生的部分store fault。
partial-copy故障、Audit死亡/D90、精确容量first-failure及PM整代teardown仍保持未完成。


### 2026-09-08 Audit capacity首因生产接线 checkpoint

§21已接入唯一Invocation create：合法source/readiness下，仅下一条capacity+1产生私有字段的
AuditCapacityFailure。事实通过caller-owned临时Option沿bulk/NoBulk prepare传给formal失败
分支，所有入口先清空；前置拒绝、未绑定、source异常、非法sequence和并发slot不足不误标。
公开状态仍为AuditUnavailable，失败create不改变slot/source/charge/queue/handle或累计sequence。

ledger首因改为Root/AuditCapacity，后者不占root termination slot。current root、实际admission、
generation/policy generation及完整WaitCore批次重验后，同gate提交Unhealthy和未启动StartPermit
Terminal，实际交付future wakes，再用既有ordinary terminal身份完成本次失败回复。后续普通
调用仍拒绝；真实D90只追加root事实并保留首因，不扩大PM终止入口。

28项release定向测试与完整正式门通过，kernel897（896常规+1实际signed raw语义检查）。
覆盖累计N+1与并发槽位区别、错误输出复用清空、IPC policy前置拒绝、wait漂移零effect、首因
与wake、exact重放拒绝及后续root loss不覆盖。首轮正式门发现MM首次Ready因健康结果增大
超出32 bytes；结果改用既有同trap scratch后，第二轮全部37 runtime ROOT≤24,576：
MM首次Ready24,208、Start24,032、ordinary cap24,128、Close18,096、PM Start24,496；
SoS59,712/HS122,896。未扩大预算或增加长期暂存区，物化仍为829+49=878/1024页。

冻结`audit-seven-v13/sha256.txt`：

- kernel `9654d60f5cddb27e1628b2aab2cce96eb7f3fdc9bba969a0f4262f1ac9eb233e`；
- profile `92640565eea80c0b0bfe576079bc6f5b447247dc2c7132afc62025748300671e`；
- raw `a2f79f8c91c02c2d7c5785b8b137fa924b3c160590952a3f598694fe8e5f0e9b`；
- provisioned `3f23578c37036a4a54bf0a3317393a9911cafa7d66df2d58d56cb1e7aff1bcab`。

`audit-seven-v13-source-proof/observations.json`记录RNG两批Reply(1/1、1/2)、Entropy两次
TakeResult/Close、CryptoReady在Drain6、RawStore Ready在Drain301。正常运行未触发容量分支；
真实累计耗尽另由下面的专项运行证明，不能用正常回归或host测试代签。2.2/2.3/2.4/2.7/2.8保持未完成。

`audit-seven-v13-capacity-proof/trace.live`与`observations.json`使用同一冻结镜像，只从Block
第一笔原生MM Start的自然返回开始注入真实Cancel/Close/Yield/Clock及新deadline Start循环。
Yield允许MM丢弃已终局队列项、Audit消费记录。实际完成2,046轮Cancel/Close、2,046条Drain，
随后在`formal_handle_audit_capacity_failure`观察到`[1,2048,2049]`。该字段读取依据冻结kernel
反汇编：a4保存fact地址，三个u64位于0/8/16，并以kernel SHA固定这个观察约定。
同一Start的用户返回PC为0xa76a53ea，实际结果`[20,0,0,0]`；没有提前拒绝、formal stop/fatal
或observer异常。这个返回只能来自容量事务成功提交及future wake交付后的终局回复分支。

本次不修改kernel/ledger/PTE或返回状态，也不从循环数推断累计额度；其他root同样消耗准入。
在容量回复处停止observer，运行副本已删除，输入/trace摘要已核验。它证明容量失败分支及
一次真实回复，不证明压力下的正常启动或后续PM整代收尾；partial-store fault和D90仍待完成。


### 2026-10-06：SYSTEM 九根组合制品

原 B1 2.2 的 [SYSTEM 九根组合制品入口](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-nine-artifacts.md)已按原 owner 生产 canonical PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler 九份完整 artifact，固定3..35对象与实际roles1,2,3,4,5,6,7,8,11；同一deployment/Catalog/完整RawProfile及独立trust roster/epoch逐项复验，Block/RNG复用同一C4 MM v3/DMA合同并拒绝M1缺feature。九实际RV64 ELF、45二进制parts与9facts、packaging166/16 ignored和显式actual1通过；typed pre-kernel source编译运行核36对象摘要及九PackageRevision/Ready。静态mapped7741440B含SystemSecret3215360B，另Package2MiB持续heap与Assembler192KiB临时heap；显式memory fixture不是资源freeze。此片不交付NORMAL四根、完整唯一provisioning、两kernel/source/handoff、ordinary authority/transport、seed failure或guest，2.2/2.3/2.5及F1/F2/BP3保持开放。


### 2026-10-06：初始 root 内存预检

原 B1 2.3 的[初始 root 内存预检](../c5-normal-workspace-runtime/evidence/20261006-b1-initial-root-memory-preflight.md)现由原 RootImagePlanView 向 kernel C4 与 approved M1 source encoder 提供同一三维页用量；输出 source 前按已批准每根上限及实际 workspace 总量拒绝超限。guard 只计 virtual，全部 mapped 页计 resident，非 SealedImage 页计 preserve；不合计 child ceilings 或增加预算。SYSTEM9/NORMAL4 的每根/每维与 workspace 边界、重叠 ceilings 已测；packaging167/16 ignored、shared240/356、kernel1048/1144通过。固定九实际 plan 回读总1908/1606/1890页，Audit352 resident、Raw850 preserve/950 resident均拒绝旧 fixture。动态heap、kernel/页表/handoff、唯一双VM provisioning与物理资源freeze尚未闭合，2.2/2.3/2.5仍开放。

### 2026-10-06：M1 protected control 与 source 校验前置

原 B1 2.3 的[M1 protected control 与 source 校验前置](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-protected-control.md)在原 boot-store 内从完整 Manifest 明确选择 M1，绑定两侧 placement、topology/workspace 与原物理资源/roster；v2 当前策略恢复、严格 header 验签、Candidate/LastGood/attempt 及 committed InFlight 后 exact source 校验复用原 owner。两种格式共用原 D124 WRITE→retire→same-queue FLUSH 票据，提交值只能由其完成路径产生；payload 仅返回 view。host 直接编译原 boot-store/boot-block，M1 配置35、默认25用例通过，其中3个 scripted adapter 用例执行实际 begin/poll 状态机，覆盖7类失败和queue回执拒绝；真实RV64 formal-boot+c4 release lib构建通过。初始SBI host recipe、脚手架编译及fixture attempt错误保全。该片没有激活原raw-boot M1入口，没有两kernel pair核对、immutable parent/two local loans、private handoff、资源freeze或设备/guest持久性验收；2.2/2.3/2.5仍开放。

### 2026-10-06：M1 source 读取与父 source 封存前置

原 B1 2.3 的[M1 source 读取、kernel pair 与父 source 封存](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-parent.md)复用原 D124 读取和 D121 reservation/FrameLedger：allocation capability 固定 v1/M1 两种上限，M1 父 envelope 可超过单 bundle 的64MiB；两种 payload 票据均绑定 source reservation epoch，M1 再绑定当前 committed InFlight、完整 policy/resource 与 queue epoch。同一 Manifest 投影两侧 kernel revision/对象索引/plan/image digest，核实际 pair 和 image mapping 后消费 reservation 与 quiesce receipt，封存并持有在原 source owner 的 M1 状态；旧 v1 lease/closure API 拒绝该状态。原模块 host enabled128/default114通过，16个两侧 canonical 重新签名反例、2个真实host backing/ledger生命周期用例及1个原读→seal→retain集成覆盖失效票据、5类读取失败与signed prefix；真实RV64 formal+c4 release库和default check通过。host设备完成/quiesce是scripted事实、根对象是model，未证明设备持久性或DMA/guest。尚无两侧local loans/typed terminal、parent合法关闭、private handoff、raw-boot M1入口、实际双kernel工件/producer或资源freeze；B1 2.2/2.3/2.5保持开放。

### 2026-10-06：4KiB source mapper 与原页表 owner 前置

原 B1 2.3 的[4KiB source mapper 与原页表 owner](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-aperture.md)已统一原 private aperture 的 source 叶粒度：HPA/window 要求4KiB对齐，原 kernel G-stage plan 预留32个L0页（128KiB），逐页核同一原extent的连续性与空表，最坏175页仍受原1个2MiB extent上限约束。prepare无发布，commit核owned/disjoint table和backing后先填L0再填L1、最后发布root；source close完整预检后清L1/L0并沿原单决策hart fence，control/resident保留，Drop先撤root/fence再清表。原模块host enabled141/default127、268 executions/142 distinct以及真实RV64 formal+c4 release库/default check通过；新增3个mapper用例覆盖1/511/512/513/16384页、表页别名、active/unused损坏与close拒绝无部分清理。host使用真实aligned表数组与synthetic HPA，不证明硬件TLB；native kernel owner只交叉编译。M1两侧exact local capability/loan/terminal和原parent合法关闭仍未接线，当前生产source capability仍来自整份reservation，因此本片不能声称实际M1 header/peer隔离、private handoff、资源freeze或guest；2.2/2.3/2.5保持开放。

### 2026-10-06：canonical M1 双bundle backing推导前置

原 B1 2.3 的[canonical M1 双bundle backing推导](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-local-source-bounds.md)在原sealed reservation和M1 parent中复用原BootSourceApertureBacking：只接受同一CPU parent指针/长度的实际M1 parser view，固定SYSTEM offset4096、normal起点为SYSTEM 4KiB取整end、normal exactend为parent visible；单bundle rounded window不超过64MiB、完整rounded end不超原parent backing，HPA偏移checked并继承同一parent epoch。SYSTEM尾部是canonical zero padding，normal最后一页进入已scrub且sealed后不可写的parent tail；wrapper从已核两kernel pair的authenticated seal重parse并核stored epoch。原host enabled142/default128（270 executions/143 distinct）、真实RV64 formal+c4 release库/default check通过。新增原reservation用真实host aligned bytes/ledger检查Prepared/foreign同值view/stale authority拒绝、实际prefix与zero tail及Drop quarantine；原signed9/4 scripted-reader集成核wrapper/retain后同一两backing。输出是copyable placement事实，固定顺序不是VM loan身份，未发布M1映射、改变loan状态、mint terminal或释放parent；old v1 lease/closure API继续拒绝M1。完整VM/workspace/attempt/source/local身份、borrow/typed success/rollback/fence联合提交、Unused abort、parent合法关闭、设备gate、native M1 handoff、完整producer/资源freeze/guest仍开放，2.2/2.3/2.5不勾选。

### 2026-10-06：M1 local source 完整身份与 mapper 关闭事实

原 B1 2.3 的[M1 local source 完整身份与 mapper 关闭事实](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-source-identity.md)将source规格九元组作为authority-free数据投影，经原committed attempt、physical slot generation及sealed parent epoch派生，嵌入原opaque局部BootSourceApertureBacking；两侧canonical bounds/outer与local digest、VM kind和logical workspace均来自同一authenticated parser view。原mapper close preflight捕获完整source capability、physical WorkspaceResourceIdentity与hgatp root，commit在首个PTE store前逐项核对并重新validate live mapping；closed fact保留这些身份，只撤本地source映射/fence，control/resident与peer表不受影响。旧v1 BootPrivatePresentation拒绝M1-tagged mapping，不能以局部mapper fact触发整父source关闭。原host enabled143/default129及shared source2测试通过（274 executions/146 distinct），真实RV64 formal+c4 release库/default check通过；反例包括同parent epoch/HPA/length/local digest替换semantic tag、foreign预检、错physical workspace/root且无PTE effect，signed9/4 scripted-reader集成核committed seal至backing与retain身份链。本片只绑定local identity和mapping removal事实，没有唯一Borrowed loan、kernel/inventory联合typed terminal、Unused abort或parent release；logical manifest workspace到physical workspace/VMID的approved native route仍未消费，未发布M1 native execution/private handoff、完整producer/资源freeze/guest，2.2/2.3/2.5保持开放。

### 2026-10-06：M1 private handoff v2 局部身份合同与原消费者

原 B1 2.3 的[M1 private handoff v2 完整局部身份传输与消费](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-private-handoff.md)把同一 authority-free 九元组迁到无 feature 条件的原 shared receipt 合同；页采用 SOSBHP02/version 2、480-byte body 和 v2 Page/Receipt/InventoryBound domain，追加完整 120-byte canonical 局部身份。原 SourcePresented/Bound/Frozen/Failed 请求、响应、回执和 SoS ledger 比较完整身份及原 correlation，拒绝合法但不同 VM/workspace/outer digest/offset 的串线和 Some→None 降级；M1 success 数据回执保留 exact resident rootset，原 materializer cleanup→rollback ledger 保留身份且 v3 digest seed 绑定它。单 bundle 明确采用 None/zero 扩展，v1 wire 不回退解码；D123 已同步。原 committed sealed parent 可投影两份局部 presentation 数据，但没有生产 publisher 调用或 Borrowed 授权；独立 host seal 投影测试和原 session/SoS client/ledger fixture 测试不能合称真实 producer 通路。当前两处 single-kernel native entry 在 PTE admission 前拒绝 Some。五套测试配置共 1989 executions，两个 RV64 formal+c4 库 build、SoS formal bin check 和两侧 default check 均通过；全部十项最终控制 exit 0。logical workspace→physical workspace/VMID native route、唯一 local loan、双 VM 原 inventory/kernel/resident/source 联合 terminal、Unused abort 和 parent release 仍开放；完整 producer、native execution/资源 freeze/guest 未交付，2.2/2.3/2.5 不勾选。

### 2026-10-06：B1 2.3 SourcePresented authenticity consumer 修复

原 B1 2.3 的[SourcePresented authenticity consumer 修复](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-authenticity.md)补齐 f90bae33 的确定遗漏：原真实性 helper 对 M1 Some 使用既有 from_m1_local 构造器，保留完整九元组、原 trust epoch/generation；None 仍走原单 bundle 构造器。原 source-lease 纯比较接收真实性 receipt，两处既有 caller 均仍从已 verified semantic 取 receipt，不改变语义校验、完整 tuple 比较或 native Some 准入门。真实调用原两种 helper 与原 predicate 的定向测试覆盖 SYSTEM/normal、None/None、双向 Some/None 及相同 epoch/local digest 下 workspace、outer digest、VM kind+合法 offset、normal offset 漂移；红控制真实 5 tests 中 2 fail，修复后 formal+C4/default 5+5 与旧 semantic/native gate 1+1 全部通过（12 executions/7 distinct），三项 SoS RV64 控制通过。首次不存在 feature gate 导致只跑两项旧测试的 exit 0 不计为红证据，原日志和两阶段源码均保留。fixture 页不证明 protected physical provenance 或真实 M1 producer/native execution；唯一 loan、双 VM terminal、Unused abort 和 parent release 尚未接线，2.2/2.3/2.5 继续开放。

### 2026-10-06：B1 本地 kernel 编译消费前置

原 B1 2.3 的[M1 本地 kernel 编译消费前置](../c5-normal-workspace-runtime/evidence/20261006-b1-m1-local-compiler.md)沿原正式 SoS entry 引入一个不可变编译输入：两个 thin bin 共用原 entry ABI、relocation、bootstrap 与 runtime body，SingleKernel 保留 full policy/None，M1 只消费早期本地 epoch、VM/workspace、root/grant/memory、placement 与 stack/table 尺寸。复用原逐对象真实性校验、root policy 与 effect-free planner，拒绝身份、epoch、对象字节、固定索引、尺寸及 live entry/placement 漂移；合法 M1 在返回 Prepared/PTE permission 前明确 NativeNotAdmitted，原 terminal loop 的 a0 仅保留拒绝诊断。synthetic 9/4 source 经原 emitter 生成，两份实际 ScriptOS Native SoS ELF 经原 ELF producer 得到真实 revision/plan/image，再核本地输入字节与实际 mapping 容量；release 反汇编确认 entry 实际调用 consumer。formal-M1/default bootstrap 14/10 与 packaging7通过（31 executions/21 distinct），两份 M1 与旧 C3 release ELF 构建通过，缺编译输入拒绝。开发夹具与 copy-stage 错误保留但不计最终控制；测试窗口32MiB/table256KiB是合成编译事实，不改正式容量。唯一 provisioning→emitter/build/完整批准 driver、实际 NORMAL4 producer、protected native route/loan/双 VM terminal/parent release、完整资源freeze与guest仍开放，2.2/2.3/2.5不勾选。

### 2026-10-06：原 kernel receipt 完整身份消费

原 B1 2.3 的[原 kernel receipt 完整身份消费修复](../c5-normal-workspace-runtime/evidence/20261006-b1-kernel-receipt-identity.md)关闭 kernel receipt 未消费完整 M1 身份的确定遗漏：同一 lease tuple 进入原 receipt/v4 摘要、Bound matcher 全等核 Some/None 与九元组，原 finalizer 核 mapper 同一 source capability；现行 single-kernel prepare 在 payload 解释前拒绝 Some。固定旧 matcher 两侧反例均真实失败，修复后 default4/C4原模块148通过（152 executions/148 distinct），两项实际 ScriptOS Native 库控制通过。host 精确 receipt/pure planner 提取与原 mapper 使用 shape/硬件 adapters，不能当 Native owner 或 guest execution；完整 rlib/98 raw.d/110 repo inputs 与 locked deps 保全。仅关闭窄 receipt 子项，正向 authenticated M1 planner/physical route/actual pair、loan/原 composite terminal/parent release、完整 producer/资源freeze/guest 与 2.2/2.3/2.5继续开放。

### 2026-10-18：ordinary PM 空 Receive 的 Wait 前进条件

沿原C5 handoff第7项修复健康PM空Receive持续Yield而无法进入idle资源driver的确定路径。
PM持原Endpoint sequence，no-custody Receive后原WaitOne/fresh deadline，formal PM路由
复用机器批准的provider/表/source/health/VM联合叶；Native20/原权限/容量不变。
同源formal1550/default1171、PM18/18/11、C4/RV64 check及Kernel/PM实际emitted通过；
PM mock server、role/source route projection与真实IPC lost-wake两交错是分层有限证据，
未执行同一真实PM-current Runtime的Wait→VM→idle reclaim整链，不能签Guest或完整机器53门。
`ORDINARY-LIVE-PM-RECLAIM-PROGRESS-01`的active bounded progress及
`ORDINARY-DYNAMIC-COMPLETION-ACK-01`的权限/read/DeathJournal/exact ACK继续开放；
精确源、失败与成本见[C5 PM Endpoint Wait](../c5-native-application-launch/evidence/20261018-ordinary-pm-idle-wait.md)。
完整M1、F1/F2/typed应用Ready和生产transport仍未完成。


### 2026-10-18：普通 PM target capability 前置交付

沿C5 handoff第7项复用原PM sealed身份和原unique普通Prepared Permit，首次派生精确
Process generation的CoordinateReclaim-only本地观察。原Permit槽缓存唯一raw/PM incarnation，
跨提交、失败、原D130 closure/MC退役与target槽复用重放；通用Restrict/Duplicate/transfer
拒绝，typed Close不接触目标lifetime。Native ABI当前21，原Shared及Native签名fixture和
machine catalog按原producer重建，未放宽decoder。有限机制测试不证明真实PM-current
trap/Guest，PM server尚未消费新cap；CompletionRecord/DeathJournal先接收再exact ACK、
有界主动ProgressReclaim、完整13根资源53门与Guest/F1/F2/M1继续开放。
单C4 feature的既有assembler测试cfg缺陷另记工程债，保留失败不拼称全绿。
详见[C5本片证据](../c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md)。
