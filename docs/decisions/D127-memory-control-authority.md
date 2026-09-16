# SYSTEM MM 运行期内存控制权威（D127）

> 状态：**已确认**（2026-08-27；2026-08-28无兼容推进至MemoryControl v2/SystemMemory）。本决策直接取代“受信 SYSTEM MM adapter”作为
> 未具名环境特权的过渡表述。它不改变 D115 的一次性 `BootMemoryHandoff`，也不把
> SYSTEM 角色名、裸 `AddressSpaceId` 或 MM 自己的 Endpoint 提升为内核授权。

## 问题

SYSTEM MM 在 `BootMemoryHandoff + Ready` 后拥有 `MemoryObject`、`MappingRecord`、
`VirtualLayoutRegistry` 与 resident accounting 的策略真值，但 VS PTE、AddressSpace generation、
device-only leaf owner 与 D90 gate 仍属于内核。两者之间必须存在一个正式、可错型拒绝、可随 MM
代际撤销的控制入口。

当前实现已经有 `project_device_layout_reservation`、取消未消费 reservation 与 release
acknowledgement 等机械状态机，却只把调用方写成 crate-private “trusted SYSTEM MM adapter”。
这不能证明生产调用来自 exact MM，也无法回答 MM Ready 以前、MM 死亡以后、旧 generation
重放或 handle 转移时应发生什么。以下替代都不成立：

- `BootMemoryHandoff` 是一次所有权移交；Ready 后复用它会把 one-shot bootstrap authority 变成
  隐藏的常驻 MM API；
- `AddressSpaceHandle` 在 `StartPrepare` 中以唯一 Move 归入目标 Process，不能再复制给 MM；
- `ProcessSelf`、BootRoot role 或“调用者是 SYSTEM”只是环境身份，不是 capability；
- Endpoint 请求只证明调用了某个 provider，不赋予 provider 修改内核 AddressSpace 的权力；
- `VirtualLayoutReservationId`、GVA 和 `AddressSpaceId` 都只是选择器，不能自证来源。

## 决策

Native kernel ABI 直接推进到 **v4**，从通用核心保留区分配
`HandleType::MemoryControl = 20`。v1–v3 从未成为 production contract，不保留旧 decoder、旧
BootGeneration 或运行时 compatibility branch。

`MemoryControl` 是唯一 SYSTEM MM runtime kernel-control capability。它不是 MemoryObject、
AddressSpace、pager Endpoint、数据 Buffer 或通用“内核管理员”句柄。它只授权其 interface revision
明确定义的机械 operation；新增 operation 必须先给出输入 scope、状态机、失败原子性与恢复契约，
不能把未知 operation 解释为任意 map/protect。

### 铸造、绑定与激活

Boot initial-handle storage schema 直接推进为无兼容 decoder 的 `SOSIHPL3`，并增加
`BootHandleSourceKind::MemoryControl = 9`。每个
BootGeneration 必须恰好有一个该 intent，并且它与唯一 `BootMemoryHandoff` 位于同一 exact root；
machine policy 还必须确认该 root 是本 generation 的 SYSTEM MM。普通包、assembler、PM、Device
service 与用户进程不能请求或铸造该 source kind。

materializer 只建立 `Prepared` control object，并把唯一 raw handle 安装进 exact MM sealed
InitialHandleTable。binding 至少固定：

```text
MemoryControlBinding
  BootGenerationId
  root index + RootRoleId
  MM Process ObjectRef + LifecycleEpoch
  MM AddressSpaceId
  InitialHandleTableSnapshotId
  MemoryControlEpoch
  imported registry digest
  state = Prepared | Active | Revoking | Retired
```

`Prepared` handle 在 MM Ready 前只能被内核识别并返回 `WrongState`；它不能执行任何 runtime
memory mutation。D115 的联合 MM Ready gate 在 registry commit、materializer retirement、
`BootMemoryHandoff` consume、ledger fact 都已不可失败提交后，绑定 exact registry digest/epoch，
把 control object 推进为 `Active`，最后发布 MM Ready。当前 M1 没有原地 MM replacement，故
`MemoryControlEpoch` 由 kernel-owned、单调推进的 MemoryControl object generation 派生，调用方不提交
epoch；它与 pager policy 的 `PagerEpoch` 是不同编号域，未来 replacement 必须由新的 kernel transaction
同时推进所需代际，不能把二者按数值相等解释。任一前置失败保留同一 Prepared object 和同一 handle
供 exact retry，不能另铸一个 authority。

Ready 的 ledger 事实同时保存 handoff digest 与 MemoryControl activation digest；后者覆盖 exact control
ObjectRef、BootGeneration/root/role、完整 StartFact、InitialHandleTable snapshot、registry digest 与
MemoryControlEpoch。丢回复观察必须同时匹配两份事实，不能只看到 handoff 已 Committed 就推断 runtime
control 已 Active。

该 handle 是 root-pinned、不可复制、不可 Restrict、不可 Move/Delegate/DelegateExact/Borrow，也不接受普通
meta Close。MM 主动结束仍走 `ProcessExitDeclare`；MM 死亡或 generation teardown 由专用
generation-aware MM D90 gate 从 live handle table解析唯一 root-pinned MemoryControl，并在 lifecycle
freeze前把 authority推进为 `Revoking`。普通 started-root D90 必须拒绝 SYSTEM MM，不能留下一个仍
Active 的 control authority。随后先拒绝新 operation，再完成 pager/device/layout closure，最后
`Retired`。M1 不支持原地 MM replacement；未来 replacement 必须取得新的 object generation 与
MemoryControlEpoch，旧 handle 永久 stale。

正式全根退出的最终 gate 在首个 final effect 前核对 ledger 原 activation fact、完整 MM
TerminationFact、Revoking binding 与 canonical DMA/Bulk profiles；只有原全部 root 的
Completion/双方 ack 提交后，才在同一不可失败尾部清 profile journal 并置既有 Retired。
MM 关表仍只释放 observation，不能直接代签 pager/device/layout closure。ledger/handoff 的
历史事实保留，不把 control 退役扩展为 guest 重初始化或同代 MM replacement；见临时评审§53。

PM 在 MM 已 StartCommit 但尚未联合 Ready 时死亡，仍同时存在 Armed handoff、Prepared
MemoryControl、import window 与 materializer ownership graph；普通 PM child sweep 必须 fail closed，
不得发布一个泄漏上述权威的伪终态。正式恢复路径必须另以 materializer-aware generation teardown一次
关闭该图，不能循环调用普通 root exit。

### v2 operation 集

MemoryControl interface v2闭合既有device virtual-layout projection和machine-approved boot-resident
pinned DMA window publication，不顺带开放普通map/protect/page-in。五个operation为：

1. `ProjectDeviceLayoutReservation`：把 MM 已在 `VirtualLayoutRegistry` 选择的 exact
   `AddressSpaceId + VirtualLayoutReservationId + GVA + length + permission ceiling` 投影到内核；
2. `CancelUnconsumedDeviceLayoutReservation`：只把 exact `DeviceReserved` 推进到 `Released`；
3. `ObserveDeviceLayoutReservation`：无副作用返回 projection 的 exact phase，以及存在时的
   `DeviceAttachmentId + DeviceMappingId`，用于丢回复和 crash reconciliation；
4. `AcknowledgeDeviceLayoutRelease`：只确认 exact `Released` terminal fact，随后才允许 projection
   slot 进入下一 generation 或永久 retire。
5. `PublishPinnedDmaWindow`：只接受target AddressSpace/Process generation、nonzero request id和
   `DmaWindowProfileKey`四个selector；SYSTEM MM与kernel从sealed profile/import registry/resident ledger/
   generation-wide Device owner重建其余事实，调用方不得提交地址、页、MemoryObject、pin id或rights。

所有调用都必须从当前 Process 的 handle table 解析 exact `MemoryControl`，再与 kernel-sealed
current caller、Live StartFact、MM root binding、LifecycleEpoch、BootGeneration、control epoch 和
target AddressSpace generation 全等复核。payload 中的 process/root/workspace/role 不参与授权。

`Project` 只能机械核对页对齐、checked range、权限上限、AddressSpace phase、初始 mapping/guard 与
既有 device reservation overlap；它不选择 GVA，也不授权 MMIO。后续 Device transaction仍必须同时
消费 exact DeviceHandle、driver identity、HiveBase lease/aperture 与该 reservation。相反，Device
失败也无权替 MM 释放 placement。

`Project`、`Cancel`、`Acknowledge` 对同一 exact identity 幂等；不同 generation、AddressSpace、
range、permissions 或 terminal fact 一律失败且零副作用。`Observe` 是 observation，不是 receipt 或
capability。它不能返回 HPA/GPA，也不能把已经释放的 attachment 复活。

### mm-v4.1 service adapter与恢复线性点

SYSTEM MM package契约直接推进到`mm-v4.1`：slot 0 ProcessSelf、slot 1 BootMemoryHandoff、slot 2
MemoryControl、slot 3 BootMonotonic Clock、slot 4 SystemMemory provider Endpoint，五者generation均为1。
Endpoint只带Receive/WaitReceive；ReadyContract digest绑定五个raw handle、SystemMemory interface/revision/
operation-set、Reserve/Release/AcquirePinnedDmaWindow/AcquireBulkBufferWindow四项operation、provider rights与
有限receive window。MM在Ready前必须实际验证Clock、
ProcessSelf Snapshot/Buffer Close和Endpoint wait facet；发现pre-Ready request或任何非canonical结果都以
`RuntimeContract`阶段保持not Ready。MemoryControl仍到Ready composite才从Prepared激活，不能加入这次
预调用。该槽表是root package与signed BootGeneration计划的联合事实，不是全局ABI固定槽。

SystemMemory Endpoint adapter不是第二个内存权威。它只负责把kernel-minted direct caller facts、MM私有
layout ledger与本决策的MemoryControl capability串成一条恢复事务：

```text
Reserve:
  local Projecting -> Observe
    absent(StalePermit) -> Project -> local Reserved
    DeviceReserved/Prepared/Live/Closing -> local Reserved
    Released -> local Reserved -> ReleasePending -> Ack -> local tombstone

Release:
  local record/tombstone -> Observe
    DeviceReserved -> Cancel -> Observe again
    Prepared/Live/Closing -> Pending
    Released -> local ReleasePending -> Ack -> local tombstone
```

因此`StalePermit`只在Observe中表示“无exact kernel projection”；不能把Project紧接Observe-absent后返回的
`StalePermit/AlreadyCompleted`解释为普通业务失败，那是两个authority已经分歧，必须保留Projecting并
fail-stop。每次调用都从MM resident private words新建immutable control Buffer，并在解释结果前typed Close；
Close失败、success shape畸形或未知status不能abort/换reservation。只有kernel明确报告mutation前失败时，
Projecting才可走本地abort；ReleasePending没有abort边。Reply terminal race只允许丢弃exact
DeadlineExceeded/Cancelled/StaleHandle/AlreadyCompleted观察，不改变已经完成的内部提交。

Acquire采用相同authenticated sender与request ledger；当前wire/artifact已完成，但provider在production
owner与联合MemoryControl route安装前返回`Unavailable`，kernel op5在canonical descriptor校验后返回
`UnsupportedOperation`，两处均无pin或Buffer副作用。底层pin/publish机制已经把resident reservation、
HiveBase operation journal和不可见Buffer slot reservation合成一个恢复事务；它以
`BootGeneration/target Process/request id/profile key`为请求身份，成功前不发布Buffer object，terminal
abort才释放预留，lost-success只返回同一个object。这个机制不是新的ambient mint入口，旧的receipt后置
mint路径已经删除。Boot semantic gate已经把exact mapping、SystemMemory
client、Device BindDma ceiling和StartAfter ancestry交叉验证，并将profile count/set digest写入
`BootRootInput v4`；op5联合入口必须从受信machine resolver重取profile集合并复算该digest，不能信任request
中的key以外事实。当前kernel-private入口已经遵守这项约束；formal route不能在owner缺失时改用另一份
profile或静态常量旁路。

AcquireBulk采用同一认证与幂等骨架，但不调用MemoryControl的DMA operation，也不产生pin、Device
attachment或`BindDma` grant。`BulkBufferProfileKey`只选择machine-sealed
`MachineBulkBufferWindowProfile`：它绑定owner完整`ZeroedPrivate` mapping、exact Endpoint client/provider、
固定`ReadBorrowed`或`WriteTransferred`、page/byte ceiling与grant。MM从active import registry和Endpoint
graph重建全部事实，通过kernel-private bulk composite建立exact provider projection并铸造普通Buffer；
相同key重放返回同一object，任何GVA、page list、provider、access或rights自报都拒绝。raw-store必须以
两条profile分别取得block-read与block-write Buffer，不能复用DMA profile或把一枚RW Buffer运行时换向。

kernel-private op5联合入口现已完成这次重取与复算，并在同一短事务中重解Active、started-not-Ready
BootRoot、exact InitialLayoutSeal/MappingRecord、逐页resident/source lease、唯一target Device、OS/HS
workspace与MM HandleTable容量。容量、policy或identity失败均早于HiveBase pin；相同请求重放只增加同一
Buffer object的本地引用，不产生第二pin，不同request id即使指向同一mapping也拒绝合并。formal trap仍
保持`UnsupportedOperation`。这里不能把剩余工作简化成“给空runtime补一个`DeviceGenerationOwner`
字段”：当前`formal-c3`只建立bootstrap fact与Empty ledger，尚未消费真实raw BootGeneration，因此根本
不存在可以合法绑定owner、machine resolver或DMA control page的generation。production可达性的唯一顺序
是：真实raw entry在同一`ProductionRuntimeAuthority`完成generation begin/bind/materialize，PM-first与
SYSTEM MM Ready成功，首个post-MM Device root StartCommit使用本代已经用过的gateway session，并把ledger
operation namespace、同一份受信machine-policy resolver和预绑定DMA control page一起move进generation
owner，随后才在同一runtime gate开放op5。不存在独立的owner初始化阶段，也不能把host-testable
composite、空ledger上的预装owner或静态profile常量当成ambient production入口。

该adapter存在于artifact不构成生产可达性证明。BootGeneration producer还必须签名上述五槽
InitialHandlePlan、slot 4 publication policy与每个授权driver的direct Start grant；缺任一项时router继续
fail closed。下一MemoryControl activation前还必须证明上一epoch projection namespace全终态并完成
reset/handoff，不能靠本地slot看似为空就从generation 1重新开始。

### ABI 与存储 revision

增加 type tag 会改变 handle decoder，故必须提升 Native kernel ABI，而不是在 v3 下偷偷解释保留值。
Boot initial-handle source kind 属于独立 storage schema，也必须提升其格式 revision；两个编号域不能
直接 cast。ScriptOS 不提供 v3→v4 shim：boot verifier、shared decoder、runtime-native、kernel ELF
常量、正式文档与 test BootGeneration 必须原子切换。

## 安全与故障结论

- compromise/buggy MM 仍按 TCB fail-stop 模型处理，但它不能凭角色名、伪造 caller 字段或把 control
  handle 转交 driver 来扩大入口；
- `MemoryControl` 不替代 DeviceHandle、LaunchAuthority、FaultReply、charge plan 或
  `BootMemoryHandoff`，因此不会合并四个既有 authority domain；
- reply 丢失只允许 exact-idempotent replay/Observe，不允许另取 reservation、operation 或 handle；
- MM Ready 前、MM 已 Revoking、旧 epoch、错误 owner、未知 operation 与 malformed descriptor 全部在
 任何 AddressSpace/PTE/projection mutation 前拒绝。

## 实施顺序

1. 文档、ADR 与 PLAN 先固定 v4/type/source/interface/state machine；
2. shared/runtime 实现 exact decoder、typed constructors 与 revision/ELF assertion；
3. kernel 增加 bounded `MemoryControlAuthority`，先用 host mechanism test连接现有 projection ledger；
4. BootGeneration/materializer 生产者和 MM Ready composite 原子安装/激活唯一 handle；
5. production trap 只在上述 owner 全部存在后开放 v1 operations，再接 SYSTEM MM client；
6. 删除 crate-private ambient adapter；C3 运行证据必须覆盖 Ready 前拒绝、错误 caller/epoch、重放、
   Map/Unmap丢回复reconcile、MM death 与 D90 gate。

### 2026-09-13：匿名内存准入的记账分工

用户已确认[运行期内存准入设计](../../openspec/changes/poc-to-target-cutover/runtime-memory-admission-design.md)：HiveBase 独占 workspace 额度与可靠容量实际账，SYSTEM MM 独占逻辑子额度账。kernel 继续机械重验 exact Active MemoryControl、目标 lifecycle、PTE/fault/attachments；method OperationId 不作为幂等请求号。新增匿名操作必须明确修订接口并接入原 generation owner，不能从 boot handoff 或设备预留入口取得运行期授权。未知提交结果保留原 journal，只在明确 terminal abort 后恢复尚未提交的额度。


### 2026-09-13：C4 v4 journal 与确定拒绝

原 MemoryControl 增加固定 128 项 anonymous operation journal。Minted 时从 sealed import
绑定 policy/workspace identity、完整 transfer digest 和 ordinary object/mapping 高水位；
Active 后不能换绑。新请求先取得 journal 容量，再预留原 lifecycle 槽。终态保留至本代
关闭，未提交的 Prepare 结果未知时禁止后来的新 Prepare 越过，避免 HS 高水位使旧请求
永久 stale。父额度仍只在 HS，kernel journal 不复制额度或页分配状态。

退款依据分两类：确认的原 HS Abort；或者证明 Prepare 没有建立记录，并由原 kernel
journal 永久关闭该 operation 的重发。首次 NotSent 只证明首次没有发送，后续 NotSent
不能覆盖 Unknown。HS Prepare 先查 exact operation，才检查 journal/quota/物理容量，
所以该动作的 ResourceExhausted 可证明原记录不存在；generic Stale 同时编码绑定漂移，
不能当作不存在。这个顺序已有 HS 原模块的满 journal 反例保护。

Commit 意图在进入 gateway 前固定。目标退出后，已经可能发送的 Commit 继续按原
StartFact/physical workspace 收敛；迟到的成功只完成 PTE-free 占位。若尚未发送 Commit，
退出使原 Prepared 转入 Abort。MM 自身进入 Revoking 后保留全部 operation 记录，H4
必须在原 generation teardown 中关闭它们，不能用关表或重建 MM 代替。

固定 C3 v3 与固定 C4 v4 工件契约由各自 producer/validator 选择，C4 MM Ready 推进为 v7。
内核正式 op7 已接线；MM service 事务适配、fault/resident、H4 和 Native heap 仍是后续闭环。

### 2026-09-13：MM 服务恢复与请求期限

MM 服务从原 admission journal 派生不可变 op7 descriptor，收到 Prepared 后先验证
本地原 slot/epoch，再发送 Commit。只有关联正确的 kernel terminal 能改变子账终态；
Aborted 的拒绝原因持久保留，重试不换答案。最早 pending operation 未收敛时，后续
operation 不得进入 kernel，包含旧请求因 snapshot 失败尚未被 kernel 记录的情形。

RPC deadline 界定本次交付与调用尝试，不撤销已受理的资源操作。原 MM Endpoint 等待
循环用自身 grant 下的新有限 deadline 有界恢复同一 operation，不依赖客户端再次请求。
不确定结果继续保留费用；目标退出不覆盖 kernel 中已经可能发送的 Commit 意图。
当前只接通 Reserve/Preserve admission，尚未开放匿名client授权、fault/resident和H4。

### 2026-09-13：Preserve 元数据随原事务保留

原 op7 在 HS Prepare 前占住原 resident identity/首次 attachment 与 VM path/leaf 槽。
容量不足先在本地拒绝并回滚本次前缀；跨调用保留的状态在原 owner 内，MemoryControl
journal 继续独占请求、目标与恢复意图。VM 不发布 PTE，也不向服务返回物理地址。
Unknown 不能退款；确认原 Abort 或证明 Prepare absent 才归还元数据。恢复已可能发送
的 Commit 时，即使 target 已退出也保持原容量，直到后续 H4/整代终结真正关闭。
实际 resident 额度、HS 物化和 fault 接线仍属于 H3 后续条件，不能将保留容量记作 Resident。

### 2026-09-13：resident 额度的兑现上界

HS/MM 各自在原 Prepare 中检查实际 Resident 加未物化 runtime Preserve 的上界；HS
覆盖 workspace，MM 限于 exact requester 子账。由原 journal 派生，不增加计数器或
把预留标作 Resident。exact replay先返回，Prepared/Committed继续保留，terminal
Abort才排除。runtime物化接线必须按原事实去掉已经成为Resident的部分，避免双算。

运行期物化补充（2026-09-13，review §240）：原HS extent记录中的4KiB resident位图是
物化事实来源，原私有G-stage owner只消费其只读投影核对实际PTE。首次暴露whole2MiB
前整段清零，后续新页单页清零，exact replay保留内容；HFENCE后才记实际Resident与
返回GPA/lease epoch。Prepare时保留的原extent索引同时是既有private_mid中的GPA槽，
不新增地址权威；父resident headroom排除这些已物化位，避免双计费。私有gateway v2
的Materialize不进入Native op7；kernel原resident/VM与MM子账、fault和H4仍是开放门。


原页身份消费补充（2026-09-13，review §241）：kernel 从原 Active Control、当前完整
StartFact 与 Committed Preserve journal 解析触碰页，再由原 adapter 校验 HS 单页回复。
同一 runtime gate 内只消费已经保留的 ResidentPageId，不在成功回复后分配新槽。Live
重试要求原 GPA/lease/claims/operation/workspace 不变，既有授权 epoch、内容和 attachment
保持；source 为 HS 已清零的 OwnedInitialized，不伪造 boot seal。来源随 Live/Detached/
BulkRevoked 保留，D130 摘要绑定来源与 physical workspace。旧泛用 scrub receipt 不能
回收 Anonymous，仍需 H4 原 commitment/lease closure。此方法尚未接 formal fault；
VM retained leaf、ServicePager/动态 view、MM 子 Resident 与匿名授权出口继续留待联合闭合。

### 2026-09-13：live Decommit 与确切结算

Native ABI9 在同一 op7 增加 Decommit method，新 OperationId 固定 exact 页范围。原 journal
承载范围锁和 CommitPending；整段 live PTE/TLB/fault/install/attachment 预检、关闭后才请求
HS Commit。关闭前出现 Pending fault 就明确 Abort；关闭后未知结果必须恢复原 Commit。
原 Preserve 保存已完成 discard 计数，当前页来源仍由原 resident 槽唯一定位，原 key 不改写。
D90 先恢复 Decommit，再释放剩余 source，最后 Virtual。MM 只按 kernel 已关闭的 mapped
attachment 数一次退还 resident；HS 已物化但未安装的页不属于这个子账计数。详细状态与
证据见 OpenSpec review §253；有界终态 ACK、whole-reservation live Release、Native heap 和
真实跨层执行仍未完成，anonymous client grants 与 HS 十一根整代 guard 保持关闭。
