# MemoryObject、commitment 与用户态 pager（原 §2.19）

> **M1目标补充（D139）**：每kernel有自己的MM。MM接管前一次物化的有界对象集含Foundation和固定WorkspaceSeed；seed只准备、OSReady后才执行，同样必须导入/回收。MM Ready后materializer永久退役，普通SYSTEM服务使用普通MM装载。下文C3/C4 exact roster与profile是既有代的规格/证据，新代按[M1组成合同](../lifecycle/m1-runtime-composition.md#2-三个启动阶段与第一个assembler)重建class、作用域、初始授权和预算；不得把未执行seed漏出handoff或全机共用一个MM。

> 2026-09-09 当前阶段：D131 的 C3 七根已验收；C4 十一根无用户准备进入实施，
> 见[实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
> 下文带日期的六根、未接线与不可达记录保留历史含义，不覆盖当前阶段结论。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.19 MemoryObject、commitment 与用户态 pager（D93–D98）

**作用域（D132，2026-10-03 用户确认）**：每个 SoS 内核实例拥有自己的本地 SYSTEM MM，
只管理本内核的 AddressSpace、MappingRecord、MemoryObject、commitment 与 VS fault。
本节“唯一 MM”、handoff 后唯一 registry 和 pager binding 均按该实例解释。HiveBase 继续统一
持有物理帧、G-stage 和全机资源，不由 SYSTEM control VM 的 MM 远程管理 normal VM 的虚拟内存。
历史 C3/C4 的 exact SYSTEM root/profile 和 wire 仍只证明该 SYSTEM 实例；normal VM 的本地
bootstrap、预算及实例标识必须另行固定，不能复制运行期 handle 或扩大既有 MemoryControl。
共享 sealed bytes 仍经 HiveBase 授权与目标侧重封，不能共享可变 registry。

这一节解决的不是“把 2MiB block 改成 4KiB block”这么简单。真正需要固定的是：内存的逻辑身份放在哪里、虚拟区间由谁解释、物理页由谁提供、一次 fault 能授权什么，以及 MM 自己死亡或缺页时系统还能不能闭合账本。正常路径和恶意路径必须使用同一组对象与 epoch，不能先实现一个裸地址 pager，再指望后续补权限。

### 2.19.1 最小对象模型：MemoryObject + MappingRecord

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

该投影必须保留MappingRecord的两侧永久guard及其摘要绑定。新Active/Reserved view的
占用区间包括data与guard，不能覆盖同AddressSpace中已有view的data或guard；两段完整
占用区间只可相邻，不可重叠。fault命中和PTE安装仍只使用data range，不能因为guard
进入排斥校验，就把它变成可派发给pager的预留增长页。

运行期安装必须在同一kernel mutation gate内联合核对两侧事实。FaultAuthority验证当前
Published view集合与exact owner；lifecycle验证sealed LayoutWindow、初始mapping及guard、
尚未acknowledge释放的runtime reservation，以及完整占用范围内每个4KiB PTE均为空。
ordinary dynamic view与device/bulk projection都执行这组检查，不能因安装先后顺序不同
而允许重叠。检查失败不取得mutation slot、不发布view或projection，也不改变PTE。
Device/bulk由MM registry保留的外围guard仍按其原协议管理；kernel不据此复制placement策略。

`MappingRecord.generation` 与 `KernelMappingView.epoch` 是两个不同事实，不能再复用同一个
`u32` 含糊解释。前者只说明 record 属于哪一代 sealed layout；后者才是 resident
attachment、fault reply、动态 revoke/reinstall 与 D130 teardown共同使用的实际 mapping
版本。`ResidentAttachment.mapping_epoch` 因此统一只保存 exact
`KernelMappingView.epoch`。初始 sealed mapping也不能把layout generation直接写进attachment：
同一个kernel aggregate必须先从已接受的`MappingRecord`机械注册initial view并分配非零epoch，
再以该epoch建立resident attachment和PTE。动态view沿用同一内核分配器；SYSTEM MM、assembler、
boot stream与普通调用方都不能自选epoch。没有exact view或epoch不相等时，页不能发布，D130也不能
把该attachment解释为合法剩余owner。这个顺序不把退出依赖交给SYSTEM MM：D90只读取内核已经保存的
view事实，不发pager RPC。

初始view登记不是一个可提前暴露的普通`install_view`调用。唯一fault owner为每个AddressSpace维护
`Vacant -> Staged -> Unpublished -> Published -> Frozen/released`注册相位。Staged输入必须是从已经接受的
MappingRecord机械投影、按MappingId严格升序的完整集合；所有range、重叠、W^X、object/share/class/
scope/workspace/ChargeOwner检查先完成，随后才为整组分配AS-local nonzero epoch。prepare token与后续
unpublished lease均为kernel-private、move-only并绑定exact AddressSpace generation、初始pager mode、
canonical view-set digest/count与每条已分配epoch；不存在从digest、record generation或数组ordinal
重新构造token的入口。Vacant槽保存的是`last-forbidden AddressSpace generation floor`，不是要求调用方
必须交出`floor + 1`：从未进入fault owner的失败generation可以跳过；Staged或Unpublished回滚把floor
保持在`current - 1`，因此当前代仍可重试、更高代也不被步数绑定，同时epoch分配器继续向前；D90
release才把当前generation推进为禁止再次登记的floor。由此既不把两个authority的分配步数错误耦合，
也不允许同一epoch获得ABA含义。

materializer只能携带token向同一个owner查询exact mapping view，再以该view准备resident attachment；
全部页/content/PTE reserve闭合后，view集合先提交为Unpublished，attachment与PTE才按同一epoch发布。
Unpublished不是fault路由：没有Thread可绑定，classify/dispatch拒绝。StartCommit的auxiliary commit在
Process/Thread进入production publication之前消费lease，把route推进Published并绑定exact Thread事实。
线性token/lease一旦交给commit或rollback就不能再由调用方恢复，因此`Staged -> Unpublished`、Staged
abort与Unpublished rollback都必须先在同一owner内核对exact identity/相位/epoch，再执行不可失败的消费；
内部错配属于kernel invariant failure，不能以普通错误返回并丢失唯一撤销权。`Unpublished -> Published`
还必须拆成同一独占mutation gate中的effect-free preflight与不可失败commit；commit重新核对exact lease、
prepared identity、相位、epoch集合和Thread槽，任何错配都必须在第一项publication mutation以前fail-stop。
StartCommit前失败按相反顺序清除PTE/attachment，再消费同一lease删除view；lease一旦发布就失去
prepublication rollback权，后续只能经过D90 freeze/release。abort/retry不得复用已经分配过的epoch，
即使先前view从未对VU可见，也不能让stale internal token获得ABA含义。

Staged token和Unpublished lease不得跟随相同事实产生两套长期journal。materializer只持有Staged token，
并在整代可失败页准备完成后、第一项attachment/PTE publication以前将其提交成lease；随后lease按root
index move进`BootGenerationLedger`。ledger只保存boot期间的线性所有权，不保存view副本，也没有从
root receipt、digest或layout generation重建lease的入口。PM、MM与post-MM root的StartCommit从这里取得
同一种lease；prepublication rollback也只能在PTE和attachment已经exact撤下以后从这里取回并消费。
materializer退休不影响尚未启动root的lease，root一旦Published则ledger槽必须为空。

`ResidentAttachment.mapping_epoch`从layout generation硬切到view epoch时，生产切换还必须同时改完所有
消费者：initial resident install、PM/MM/post-MM StartCommit、失败回滚、D130 remaining-owner观察与最终
fault-domain release。禁止在提交边界留下“新attachment + 旧reclaim比较”或“已Published但无release”的
状态。这个硬切不要求同时启用ServicePager dispatch；BootWired view不依赖reply key。

这里锁定的是AddressSpace的首次route和首Thread owner，不是把进程永久限制成单线程。后续Thread创建
可以走独立的短绑定门，但只允许`Published + ServicePager`，并且process、LifecycleEpoch、
FaultOrigin必须逐字段等于首次publish保存在AddressSpace中的owner identity；只有新的Thread identity可以
变化。BootWired不开放这条入口。这样多线程不需要重做initial view事务，也不能借后续bind绕过首发布。

### 2.19.2 四层权威不能合并

| 层 | 权威 | 收到什么 | 明确不能做什么 |
|---|---|---|---|
| HiveBase | HPA frame、2MiB workspace extent、G-stage、可靠性/hotplug、跨 workspace frame ownership | typed commitment/extent/sealed-map 请求 | 不解释 GVA、文件、ELF、stack 或进程策略 |
| SoS 微内核 | AddressSpace、VS PTE、trap、TLB/I-cache 同步、FaultWait、typed mapping/page handle 机械校验 | MM 已决定的 mapping/fault reply | 不选 backing、回收对象、求解包或扩张 commitment |
| SYSTEM MM | MemoryObject/MappingRecord、GVA 分配、commitment、fault 解析、匿名页和 file-backed VM 页驻留/回收 | 内核盖章 FaultContext、exact backing handles | 不写 HPA/G-stage/VS PTE，不把路径或 hash 当 capability |
| Backing provider | exact revision 的持久 bytes、校验和提交 | 被收窄到具体 revision/page 的 fill/read 请求 | 不决定进程 VA、PTE 权限或 workspace 包版本 |

MM 需要物理资源时，通过 authenticated typed gateway 请求 HiveBase 兑现已经批准的 workspace commitment；内核可以转发和盖章，但不能替 MM 选择对象或替 HiveBase 选择 HPA。HiveBase 返回的是带 workspace/extent/page generation 的 handle，地址数值只存在于受信任的派生表中，不作为公共 ABI 返回给调用者。

assembler/BootServiceSet 决定一个地址空间绑定哪个 pager、初始 executable mappings 和最大权限；PM 只保存进程生命周期/CAP 快照并协调 D90。普通应用不能因为持有文件 read grant 就创建 executable mapping，也不能把自有 pager endpoint 装进地址空间。

### 2.19.3 4KiB VS 页与 2MiB G-stage extent

目标页表采用“不同层解决不同问题”的粒度：

- HiveBase 默认以 2MiB extent 分配、回收、计入 workspace quota 和执行 hotplug；
- 一个 extent 内包含 512 个 4KiB GPA page slot，由 MM 管理逻辑分配；
- VS-stage 的标准进程页为 4KiB；ELF `PT_LOAD` 边界、RELRO、WASM linear memory、stack guard、CoW、file page 和不同 R/W/X 权限都按 4KiB 表达；
- 只有连续 512 页在 backing、security scope、sharing、lifecycle、权限和撤销行为上完全一致时，才允许合并为 2MiB VS huge leaf；任一子页需要 CoW、guard、权限收窄或撤销时，必须先原子拆分再生效。

G-stage 的“默认 2MiB”不等于“任何情况只能建 2MiB leaf”。普通 workspace 私有 extent 可以使用 2MiB G-stage leaf；跨 workspace 共享的 sealed 4KiB page 必须使用 4KiB G-stage leaf，或者整个 2MiB extent 的全部内容都属于完全相同的获授权可见集合。禁止因为 workspace 获得其中一个包页，就把同 extent 内属于别的包、用户或 workspace 的数据一起暴露给它。物理分配单位仍可保持 2MiB，这个例外改变的是映射/隔离粒度，不是让 VU 自己管理 HPA。

对 VM 级 workspace，G-stage 是真实安全边界；对同一 SoS kernel 内的轻量 sandbox workspace，2MiB extent 主要是 HiveBase 计费/放置容器，进程隔离仍由 4KiB VS PTE 和内核对象完成，不能假装它拥有一个独立 guest G-stage。反过来，运行完整外来 guest OS 的 VM workspace 自己处理其 VS page fault，SoS MM 不进入那个 guest 的进程页表；HiveBase 只继续执行 G-stage ownership/quota。D96 的 pager 协议只适用于 SoS 微内核管理的 VU AddressSpace。

一次 workspace grow 先由 HiveBase 把一个或多个 HPA extent 接到连续 GPA 窗口，再向 MM 发布可细分的 extent handle。第一次 4KiB fault 可以促使一个已承诺 extent 被实际物化，但 VS PTE 安装前目标 GPA 必须已经有 G-stage backing；正常执行不能依赖 `scause=20/21/23` 再补 HPA。G-stage fault 默认是 stale grant、错误 extent、隔离越界或 HiveBase 账本损坏，必须冻结相应 workspace generation 并审计。

workspace shrink 只从连续 GPA 窗口高端移除完整 extent。MM 必须先停止新分配，把 DropAndReload 页丢弃、把 Preserve+Movable 页迁到保留 extent，并证明 512 个 slot、页表引用、fault operation 和 device attachment 全部清空；存在 Pinned 页或无法迁移的 Wired 页时返回结构化 `ExtentBusy`，不能强拆。缩小 quota 还不得低于现有 PreserveCommitted、pager/reclaim reserve 和 pinned minima；物理 extent 归还也不自动撤销仍有效 commitment，二者必须分别提交并对账。

底层物理占用复用D121的唯一`FrameLedger`。现有`WorkspaceFrameLease`绑定资源账本的
`WorkspaceResourceIdentity`、machine ledger内不回绕的租约epoch和exact完整extent；与
boot/legacy owner互斥。release与quarantine都先核对全部frame，失败交还原线性lease，
quarantine不归还容量。该内部租约只证明物理占用，尚未接入运行期gateway；OperationId、
quota/Preserve receipt及映射、撤销和scrub证明仍由外层资源事务持有，不在每个frame复制。

现有formal resident arena已由原`BootResidentArenaReservation`持有该workspace lease；
资源身份取自已核验的machine profile，private aperture在发布前与source关闭后均重验
它和G-stage tables属于同一workspace。boot reservation epoch仍只绑定原启动journal，
不充当物理lease epoch。此接线沿用启动期获取权限，不开放Ready后的匿名分配入口。

撤销/迁移顺序也分层：VS PTE 修改后对相关 ASID/GVA 执行本地和跨 hart `sfence.vma`；G-stage 修改后对 VMID/GPA 执行 `hfence.gvma`。ASID/VMID generation 复用前必须完成对应全局失效。旧页只有在全部 hart 的失效确认、所有 mapping attachment 和 DMA/device attachment 都撤销后才能清零并重新分配。RX 页完成物化或 write→seal 后，还必须在可能执行它的 hart 上完成 `fence.i`/等价 I-cache 同步。

### 2.19.4 reservation、commitment 与 resident 是三笔账

内存可见量必须区分：

| 量 | 含义 | 是否保证保存内容 |
|---|---|---|
| VirtualReserved | 占用 GVA 区间和 MappingRecord 元数据 | 否 |
| PreserveCommitted | 系统已经承诺可以保存不可重建内容 | 是 |
| Resident | 当前已有 HPA backing 并可安装/已经安装 PTE | 取决于对象属性 |
| ReloadableResident | 当前驻留但可从 exact backing revision 重建的 cache | 不需要 Preserve 承诺 |

初期不提供通用 swap，也不允许匿名内存无担保 overcommit。MM 在让一段 Preserve 内存首次可写之前，必须以独立幂等请求 identity 经 exact Active MemoryControl 向 HiveBase/workspace resource ledger 取得 commitment receipt，联合扣 workspace 与逻辑子额度，再推进 `CommitCeiling`。接口 method 的 `kernel_abi::OperationId` 编号不是该请求 identity。MM/HiveBase 沿原 journal 联合提交；只在尚未提交且下层明确确认 terminal abort 后恢复额度。提交结果不明或回复丢失时保留原请求和扣账，通过 exact operation 观察终局；不能因 MM 更新失败就直接回滚 receipt。HiveBase 扣账失败则 mapping/grow 不可见。物理 extent 可以延迟到 fault 时物化，但是一旦 commitment 已返回成功，后续合法 fault 就不能再把普通 `NoMemory` 交给应用；无法兑现属于系统承诺破坏，应冻结并恢复 generation。

HiveBase 的全机 PreserveCommitted 总量必须小于可靠容量扣除 machine/workspace/pager/reclaim reserve 后的上限。尚未 resident 的 commitment 可以暂时由 DropAndReload cache 占用物理帧，但压力到来时必须先驱逐 cache 兑现承诺，不能再借给另一个不可回收 consumer。回收只允许丢弃 exact backing 可用的 clean page 或迁移 Movable page；没有 backing 的 Preserve 页不可因“系统紧张”被静默清空。新申请确实无未承诺额度时返回 ResourceExhausted，而不是随机杀死别的已承诺进程来伪装成功。

2026-09-13 已确认运行期权威分工：HiveBase 保存 workspace 额度与全机可靠容量实际账，SYSTEM MM 保存其下 user/package 或 BootRoot 逻辑额度账；workspace 观察只来自 HiveBase receipt。SYSTEM root 使用 machine-sealed BootServiceSet 的显式页额度，不补虚构 UserId，也不自行消费恢复 reserve。SYSTEM MM 的原 registry journal 绑定 caller Process/lifecycle、MemoryObject generation、MappingId/MappingEpoch、exact aligned range、逻辑子额度与请求终局；HiveBase 的同一 workspace owner journal 绑定 workspace 扣账、可靠容量、物理 lease 与 HS 操作终局。物理 FrameLedger 仍只记唯一 frame owner，不另记用户额度或 allocator block。MM prepare 子额度后，kernel 重验当前 handle/目标，HS prepare 父额度和可靠容量；全部可失败预检完成才沿原 journal 联合 commit，并在 commit 后发布可写范围。未知结果保留原记录，不能超时后另取预算。完整准入、取消和回收顺序见[运行期内存准入设计](../../../openspec/changes/poc-to-target-cutover/runtime-memory-admission-design.md)。

可靠容量以 InventoryFrozen 和唯一 FrameLedger 的实际占用为基础；boot Wired、root stack、页表、resident arena、未关闭 lease、隔离帧、恢复保底及其控制/元数据和 2MiB extent 对齐成本必须对账，同一页 commitment 与 resident 不重复扣容量。尚未实现可证明驱逐路径的 cache 不计为可兑现容量。四类 reserve 是互斥的受保护预算类别，普通 root 不能在请求中选择；具体容量与最小需求由本代工件和控制区测量证明。

owner 只能 decommit 自己的 exact private anonymous range。关闭整个 range 的新 fault/install，证明无 share、DMA、device 或生命周期外借，完成 PTE/TLB/attachment 关闭并消费 exact scrub/revoke receipt 后，才无失败地释放 commitment 并发布 VirtualReserved。关闭不完整时保留事务、额度和 backing；extent 归还另外等待其所有 4KiB slot 与关联 journal 闭合，按 D90 object/range bulk closure 执行。

具体对象按下面处理：

- Native heap/allocator 可以先 reserve GVA，但只有 commit 成功的页才能暴露为可写；扩张失败同步返回 `ResourceExhausted`。
- WASM `memory.grow` 只有在 MM commitment 成功后才更新可见 linear-memory size；失败保持旧 size，不留下半增长状态。
- stack 拥有 `ReservedLimit`、`CommittedFrontier` 和永久 guard。触及声明的下一增长带进入 MM 慢路径申请 commitment；失败产生 `StackLimitExceeded`。永久 guard 或越过 ReservedLimit 不是扩容请求，而是 MemoryViolation。
- 已 commit 但从未触碰的匿名页可以保持逻辑零、尚未 resident；首次物化后，在没有 swap/checkpoint backing 时不能被丢弃。
- sealed/file clean page 使用 `DropAndReload(exact revision)`，只占 resident/cache 额度，不冒充 Preserve commitment。

#### anonymous-zero 与向低地址增长的栈事务（PAGER-2 第一切片）

匿名页的“逻辑零”不是一张可被所有进程映射的全局零页，也不是 MM 在 reply
payload 中声称“已经清零”。每个首次物化的匿名对象页必须取得一个绑定 exact
`(MemoryObjectId, object_page_index, generation, SecurityScope)` 的 fresh、exclusive
resident page capability。该 capability 的 live page-authority 状态必须仍为
`FreshExclusiveUninitialized`；内核在唯一 install gate 内对完整 4KiB 页机械清零，
再把 page ref、charge 与 lifecycle attachment 提交，最后以 PTE `V` 位发布可见性。
零化失败、page capability 已被消费或 page 状态不再 fresh 时，PTE 不得发布。

已经保存过内容的匿名 resident page 重新安装时使用新的、绑定同一对象页的
`OwnedInitialized` capability，绝不能再次清零。fresh capability 在一次成功安装后
必须被 page authority 消费并推进 authorization epoch；把 `FreshAnonymousZero` 换成普通
`ExistingResident`、重放旧 fresh handle 或给 sealed/file page 请求匿名零化都必须
fail closed。这样“首次清零”和“保存既有 bytes”是 page authority 可机械区分的
两条路径，而不是信任 pager 自报。page generation 只在 backing 完成 scrub、旧
identity 销毁并复用 authority slot 时推进；authorization epoch 与 page generation
是两条独立单调轴，不能混为一个“版本号”。

ScriptOS M1 的用户栈固定向低地址增长，增长/commitment 量子为一页（4KiB）：

```text
GuardLow | Reserved-but-uncommitted | CommittedRange | GuardHigh
           ^ next growth page          ... initial SP ...
           CommittedFrontier
```

- `ReservedRange=[low, high)`；`GuardLow` 位于 low 以下，`GuardHigh` 位于 high
  以上，二者至少各一页、永久不建立 PTE，也不得被其他 MappingRecord 覆盖；
- `InitialCommittedRange=[frontier, high)` 非空，initial SP 必须位于该范围内并满足
  ABI 对齐；不同 Thread 的 reservation、两侧 guard 和活动 committed range 均不得
  重叠；
- fault 位于 committed range 的逻辑零页时只做 zero materialization，不改变
  frontier；只有 `frontier-4KiB` 这一页是合法的下一增长带，成功后 frontier 原子
  下移一页；命中 guard、低于下一增长页、越过 ReservedRange 或从非所属 Thread
  使用该 reservation 都是 `MemoryViolation`，不会用一次远距离 fault 隐式承诺
  中间所有页；
- Native toolchain/CRT 必须为可能跨页的大栈帧执行逐页 stack probing；不支持该
  契约的二进制由 NativeLoadPlan 拒绝，不能在 fault handler 中猜测它想跳过多少页；
- 下一增长页 commitment 额度不足返回 `StackLimitExceeded`，frontier、页状态、
  receipt 和 resident ref 全部保持原值。已经 PreserveCommitted 的合法逻辑零页
  无法物化则是 commitment invariant 破坏，进入 workspace freeze/recovery，不能
  降格为应用 OOM 或 `StackLimitExceeded`。

一次 anonymous/stack fault 使用单调 `MaterializationOperationId`，其事务顺序为：

1. MM 在 exact MappingRecord/MappingEpoch 下判定对象页、frontier、权限和
   lifecycle，合并同一对象页的并发 fault；
2. 若为栈增长，先从 HiveBase/workspace ledger prepare exact 4KiB Preserve
   commitment receipt；随后从 page authority prepare fresh exclusive page。任一步
   失败都取消已经取得的 prepare，尚不推进 frontier；
3. MM 在 recovery journal 写入 `MaterializationPrepared`，固定 operation、fault、
   mapping/object page、旧/新 frontier、receipt 与 resident handle，再回复
   `FreshAnonymousZero`；
4. kernel install prepare 重查 reply、mapping/object/page/security scope、fresh
   page generation、charge reserve、PTE 空位和 D90 gate。全部通过后，不可失败地
   清零整页、提交 attachment/charge、写 PTE（`V` 最后发布）、执行所需 fence，
   terminalize FaultWait 并唤醒 exact Thread；
5. MM 收到提交事实后把页记为 Resident；栈增长同时发布新 frontier，并将 journal
   记为 committed。ACK 丢失或任一方崩溃时按 operation id、kernel install oplog、
   PTE/page ref 和 commitment receipt 对账，禁止凭超时猜测回滚已经可见的页。

在 kernel install 线性化以前取消操作，可以释放 fresh page 并取消尚未发布的
commitment prepare；在线性化以后只能走正常 unmap/D90 + TLB closure + scrub，不能
把账本直接改回 VirtualReserved。`MaterializationPrepared` 是恢复事务相位，不是
第五种 commitment 状态；对外四笔账仍只有 VirtualReserved、PreserveCommitted、
Resident 与 ReloadableResident。

#### ResidentPage authority、attachment 与安全回收

`ResidentPageHandle` 是短生命周期 install authorization，不是 page 状态的副本，也
不是能自行证明 claims 的序列化结构。它只在kernel-private prepared transaction中携带opaque slot、
page generation、authorization epoch和authority integrity tag，不进入Native ABI、普通IPC payload或
VU可构造bytes；服务侧若需继续某次materialization，只能使用kernel table中另行保存的typed operation/
capability identity。以下事实只存在于内核唯一的live `ResidentPageAuthority` 中：

- exact `(MemoryObjectId, object_page_index, ShareMode, MemorySecurityClass, SecurityScope,
  WorkspaceId)`；
- `FreshExclusiveUninitialized | OwnedInitialized | VerifiedImmutable` source；
- 由 HiveBase typed backing receipt 解析得到的受信任 GPA 与 backing operation；
- private owner，以及每个 PTE 的 exact lifecycle attachment。

integrity tag以boot-bound、domain-separated kernel key绑定全部claims、slot、page generation与
authorization epoch。当前SystemSecret硬切已将该exact domain无兼容推进为
`ScriptOS ResidentPageHandle v2\0`，canonical顺序固定为slot、page generation、authorization epoch、
MemoryObject slot/generation、object page index、share mode、MemorySecurityClass、SecurityScope、
WorkspaceId、source；class紧随share编码一枚closed `u8`。mint、install、resolve、attachment、release和
scrub每一步都必须让resident claim与对应MappingRecord及MemoryObject的class全等，不能在页脱离原mapping
后按Ordinary解释。integrity tag只是内部错配检测，不是依赖随机秘密的公共bearer认证。真正授权来自private
constructor、唯一live authority lookup与generational state；无安全熵时本地handle安全性不下降。未来若
需要跨Native/IPC边界传递，只能包装成普通typed generational handle并由接收方HandleTable解析，不能序列化
该内部结构或把tag升级成自证token。MM不能修改对象页、workspace、share/source或安全域来获得另一张有效
capability；普通进程、provider 与公共 wire 永远看不到 GPA/HPA。GPA 的分配、唯一性与复用
由 HiveBase typed backing receipt 和其唯一 `FrameLedger` 负责：receipt 只会为原 workspace、
exact backing operation 与 page identity 返回由已持有 extent 派生的 GPA；lease 未按原关闭
顺序释放前不得复用。Kernel 按 receipt 绑定 request、page、operation、workspace、lease 与
resident identity，不再逐页扫描整个 resident pool 来重复验证 GPA 唯一性。

这个key绑定的是一次kernel boot incarnation，不是可随服务重启轮换的BootGeneration secret。首次正式
BootGeneration transaction以kernel binding digest、authenticated bundle digest、boot attempt、physical
slot generation、source lease epoch、trust-policy epoch、generation sequence与kernel-minted generation做
域分离派生；这些输入可以公开，tag的安全不依赖它们保密。production artifact的唯一runtime init只原地建立一个
uninitialized resident storage marker，不能用固定常量、legacy镜像地址、QEMU参数或伪随机数提前构造authority。
只有同一原子初始化门先完成初始化所需的transaction identity与静态capacity ceiling校验，才在最终静态存储中依次构造materializer和唯一
`ResidentPageAuthority`，最后发布二者可用标记；中途失败不得留下“resident已发布、materializer不存在”的
半初始化状态。

`ResidentPageAuthority`是`ProductionRuntimeAuthority`的长期同级owner，不属于boot materializer，也不随
materializer `Retired`而销毁。C3 build profile为1024个resident slots、1024个VM leaf attachments；主线C4
为3584个resident slots、4096个VM leaf attachments。Native18 M1候选profile为4096/4096，须重新通过整机资源、
布局、栈与恢复门才可交付，不能继承主线验收。每页最多16个exact PTE attachments；后者允许同一sealed页被M1最大16个boot roots各映射一次，而全局有效PTE仍受本构建的VM leaf
attachments的独立上限约束。这两个数都是kernel image/BSS与恢复预算共同验证的实现ceiling，不进入Native
ABI。超过任一上限必须在发布PTE前返回`ResourceExhausted`。未来若同一kernel boot incarnation支持服务
generation重建，必须复用原authority和key；只可通过page generation/boot identity区分新旧页面，禁止在仍有
live page时rekey或复制第二个arena。

page generation 表示 backing identity 的 ABA 边界；authorization epoch 表示同一
identity 上一次 install 授权的消费边界。每次 install 必须在 authority 内先原子占用
当前 authorization epoch：成功 commit 发布 attachment 并推进 epoch；PTE 可见性前
abort 只在确认 charge/page-ref/PTE 均未发布后释放占位，不推进 epoch。prepared token
不能被静默丢弃，也不能同时产生两个消费同一 epoch 的计划。generation 或 epoch 不
匹配、MAC 错误、旧 handle 重放、prepared 期间再次 authorize/prepare 均 fail closed。

每个 resident attachment 固定：

```text
(AddressSpaceId generation, MappingId, MappingEpoch, exact GVA, ChargeOwner)
```

unmap、mapping revoke 与 D90 只能用完全相同的 attachment prepare release，不能按
“页号引用计数减一”或“这个进程大概退出了”释放。`Private` 在首次成功发布时永久绑定
exact AddressSpace generation，普通 unmap 后也不解除；`ReadBorrowed` 只允许 RO 且
可有多个有界 attachment；`WriteTransferred` 同时只能有一个 attachment。跨地址空间
复用 private bytes 必须销毁旧 page identity，不能重新 mint 一个 handle 绕过 owner。

MM-backed Buffer custody是上述普通install规则之上的受信、短生命周期例外，不是把Private
page改名为Shared。publication prepare必须逐页证明当前只有Buffer声明的exact owner attachment，
没有同AS alias、其它AS attachment、DMA pin或并发install；任一额外alias都可能保留写权限，整批
事务必须在第一项PTE effect以前拒绝。ReadBorrowed commit保留owner attachment并增加exact RO
provider attachment；WriteTransferred commit在owner PTE撤销后把唯一attachment线性替换为provider。
两者都保存page-local custody journal并推进install authorization epoch，因此普通install、release、
pin、recycle和旧resident handle在custody期间全部fail closed。return在provider PTE撤销后执行逆变换：
ReadBorrowed删除provider attachment，WriteTransferred把同一槽替换回owner；随后owner PTE才可恢复。
这份journal不替代Buffer/Invocation相位，也不保存PTE真值，只阻止其它page-authority入口越过live
custody。

页回收顺序固定为：阻止新 install → 清 PTE → 完成所有 hart 的 TLB closure → 释放
全部 exact attachment → HiveBase 撤销旧 backing operation 并整页 scrub → 返回绑定
exact ResidentPageId generation 与旧 operation 的 `ScrubbedResidentReceipt` → kernel
authority 销毁 live claims/private owner 并推进 slot generation。缺少 scrub receipt、
operation/page generation 不匹配、仍有 attachment 或 install prepared 时均不得回收。
generation 耗尽的 slot 永久 `Retired`，禁止回绕后让旧 page id 重新有效。scrub 后同一
GPA 可以由新的 backing receipt 重新授权，但得到的是新 generation 的 identity。

上面的“释放全部 exact attachment”描述的是一个 resident page identity 被最终销毁的条件，
不是“任意一个 AddressSpace 退出都擦除它”。D130 对 whole-AddressSpace teardown作如下分型：

- composite先对该AddressSpace的全部leaf和alias做全量prepare，再清PTE、完成exact-hart
  fence并只释放该AddressSpace的attachments；
- 若某页由此变成zero-reference，它进入D90-detached状态，保存exact Process/Exit/
  AddressSpace、ResidentPageId、backing operation与claims digest。该状态拒绝新的install、
  DMA pin、bulk custody和普通unmap，直至HiveBase scrub receipt被消费并推进generation；
- 若页仍有其它AddressSpace的合法`ReadBorrowed` attachments，它保持Live，不得scrub，
  但本次reclaim fact必须绑定剩余attachment-set digest。`Private`与`WriteTransferred`不允许
  以此方式越过owner closure，`MemorySecurityClass::SystemSecret`更不得共享保留；
- Device leaf、live DMA pin和Buffer custody不是“剩余共享引用”。它们先走各自typed terminal
  closure，未闭合时whole-AddressSpace prepare返回结构化阻塞，不能删PTE后猜外部资源已停止。

这条路径由kernel-local lifecycle/VM/resident/HiveBase composite执行，不依赖SYSTEM MM RPC；
否则MM自身D90会递归等待自己。PM只推进exact ExitOperation并观察进度。opaque
`AddressSpaceReclaimReceipt`在actual root/ASID/AddressSpace generation回收后原地交给lifecycle，
不发送给PM或普通服务。其canonical digest分别固定退出前完整leaf/page set，以及detach后的每个
unique page disposition（`ScrubbedAndRecycled | RetainedShared`）和actual counts。实现契约见
[`D130-address-space-reclaim.md`](../../decisions/D130-address-space-reclaim.md)。

##### formal HiveBase resident gateway 与私有物理页池

生产 `BootResidentGateway` 不建立第二个物理内存分配器。它是现有 formal
boot-workspace composite owner 的一个私有函数面：同一 owner 已经持有停止的 kernel trap
provenance、唯一 G-stage root、source/control backing 与 D121 frame ledger lease，resident
backing/content/scrub 只能从这些 live facts 派生。wire 继续使用 `SBH1` extension，并以独立
`ResidentExchange` function 与 codec magic 分流；它不是普通 SBI、Native ABI、IPC provider 或新的
authority。VU、PM、MM 和 driver 都不能直接调用、构造或序列化 gateway receipt。

完整 FrameLedger owner 与闭合页表校验用于构造/发布、source closure、terminal 交接及真实 lease
释放或隔离边界。move-only owner 持续持有已发布的 boot backing；常规 trap 保留 hart、workspace、root、
control/source 与 execution phase 身份核对，并在实际映射操作前检查目标 lease 和 PTE，不逐次重扫
全 FrameLedger 或已经闭合的 source/control/resident 表。

各 build profile 在 source/control 所属的同一 boot-private G-stage root branch 内，为长期 resident
arena 保留连续 GPA 范围（C3 为4MiB、主线C4为14MiB、Native18 M1候选为16MiB）；它与 source、control、kernel placement 和 Device aperture 均不重叠，
并按 2MiB 对齐。该build profile定义
`BOOT_PRIVATE_RESIDENT_ARENA_BASE = BOOT_PRIVATE_CONTROL_WINDOW_BASE +
BOOT_PRIVATE_CONTROL_BACKING_BYTES`（当前为`0xC420_0000`），end在C3为`0xC460_0000`、主线C4为`0xC500_0000`、Native18 M1候选为`0xC520_0000`；这些常量不进入ABI。
HiveBase 在首次进入 SoS 前从唯一 D121 ledger 取得一个绑定machine-profile workspace、
覆盖C3两个、主线C4七个或Native18 M1候选八个连续2MiB frame的`WorkspaceFrameLease`，清零后以对应数量的 RWX G-stage megapage leaf
一次发布。原reservation持续持有完整extent lease，随formal kernel incarnation存活，
不在单页scrub时拆分、归还或重映射；未发布时可清零释放，已发布时必须等整个private
branch撤销及fence后才能清零释放，独立Drop只能隔离。`ResidentPageAuthority` 的 slot 与该 arena 的
4KiB page 一一对应（C3为1024、主线C4为3584、Native18 M1候选为4096）；semantic resident与temporary import transport必须共同计入本构建的物理槽，
不能先占满语义页、再在构造stream时额外申请transport页。generation admission须按actual
root/object/semantic-page counts计算exact stream bytes和向上取整的transport page count，并同时证明
`semantic pages + transport pages <= physical resident slots`以及对应VS leaf总数不超过独立global leaf ceiling。
C3/主线C4最大schema分别可描述1024/3584条semantic page record，Native18 M1候选为4096；但这只是codec上限，不表示最坏artifact可被物化；
C3在16 roots、128 objects的最坏元数据形态最多只能同时容纳959个semantic pages与65个transport pages。
只有 HiveBase 保存 HPA/extent owner；SoS semantic backing receipt只得到exact
`GPA + backing operation + HiveBase WorkspaceResourceIdentity`。最后一项来自formal trap provenance，按
`(slot,generation)`打包进Acquire success并由success receipt digest绑定；它与request中的SoS
`WorkspaceId`是两个namespace，不能相互代填。transport backing不进入普通workspace资源语义，因此其
resource-workspace result必须为0。固定的是 machine-private build profile 中的
GPA arena，不是调用方提交的 GPA，更不是 HPA=GPA、legacy allocator 或 Native ABI 承诺。未来 profile
扩容必须先核定 resident/VM/page-table/shootdown ceilings，按实际需求调整原 profile 并重新验证机器布局，不能靠运行时越界追加。

G-stage leaf 的 `U=1` 只是 RISC-V H-extension 合法翻译要求，不表示 VU 可访问。普通 VU 仍必须经过
SoS 管理的 4KiB VS-stage PTE。普通 resident pool 的 G-stage RWX 允许同一 backing pool 承载
代码和数据；MM 决定用户 mapping policy，SoS 的 VS PTE 与 resident attachment 机制强制用户
W^X/NX、alias 和撤销检查：RX 用户页不可写，RW+NX 用户页不可执行。HiveBase 不新增 resident
逐页执行权限状态；source/control、kernel image/private/stack 的独立 G-stage 权限不随之放宽。
未取得 exact `ResidentPageAuthority` install plan 的 GPA 不得进入任何用户 AddressSpace。arena 不提供永久 SoS 直映射。root image 的 zero/copy 与 import-window 写入由 HiveBase
通过 HS-owned extent mapping 完成，避免向 SoS 暴露 HPA 或可写全 arena。

动态生成的 import stream 使用 control backing 中与 4KiB handoff mailbox 分离的第二个 4KiB scratch
page，即`BOOT_PRIVATE_CONTROL_SCRATCH_BASE = BOOT_PRIVATE_CONTROL_WINDOW_BASE + 4096`
（当前为`0xC400_1000`）。第三页固定为同代DMA transport control page，地址为
`BOOT_PRIVATE_DMA_CONTROL_BASE = BOOT_PRIVATE_CONTROL_WINDOW_BASE + 8192`（当前为
`0xC400_2000`）。VS Bare入口仍按原GPA读取handoff；首次建立bootstrap root时，直接把mailbox、
scratch、DMA这三个exact page映射到kernel-only GVA `0x7FE0_0000`、`+4096`、`+8192`，
权限为VS `U=0,RW,NX`。原GPA不建立identity leaf，第三页之后到2MiB backing末尾保持VS
unmapped。这组三页的alias纳入D126 sealed supervisor branch的slot 1，
因此每个普通进程root都继承对应的U=0 kernel mapping。source window、原control GPA所在slot 3、其余
control backing仍不进入普通root；三页不进入用户layout，也不成为用户PTE。SoS resident gateway adapter先写完整scratch 4KiB
payload并tail-zero，release fence后提交绑定 request digest 的doorbell；HiveBase从自己的HS mapping
复制到exact resident page、计算content digest，再清零scratch并发布response。zero/copy/seal均不得让
调用者提供pointer、HPA、GPA或长度上限之外的bytes。该machine-private调用是同hart同步handoff：若trap
正常返回，adapter必须取得并验证完整response；若返回寄存器、correlation或canonical digest失配，则属于
provider invariant失败，boot attempt fail closed并保留/隔离whole owner，不能向materializer返回一个会丢失
外部backing所有权的普通可恢复错误。HiveBase ledger仍必须支持同一operation与完全相同request digest的
exact retry，用于边界恢复与确定性测试；残留scratch本身永远不是完成事实。

HiveBase 每个4KiB slot只保留一条有界线性记录，语义类严格区分普通resident与boot transport：

```text
Vacant
  -> BackingLive(operation, exact resident/transport identity, GPA)
  -> ContentLive(content operation, digest, owned | sealed)
  -> Scrubbed tombstone
  -> higher-generation Acquire -> BackingLive

BackingLive -> AbortAcquire -> Aborted tombstone
```

`ContentLive`另带一个只在HiveBase内部可见的`Unpinned | Prepared(pin) | Live(pin)`物理固定
子状态。DMA backing prepare必须从exact resource workspace、arena GPA和原Acquire operation重新解析
semantic slot，先全量验证页集再一次写入Prepared；commit/abort/unpin都是同一pin generation的机械
转换。Prepared或Live时`Scrub`、resident reuse和arena回收均返回WrongState，不能因为SoS已清PTE、
driver已退出或Device binding尚未发布就提前清零。transport slot不能被DMA pin，且pin grant仍不返回
HPA。该子状态只实现四方DMA事务中的HiveBase physical-backing一环；SYSTEM MM plan、kernel resident
attachment和Device-domain binding仍必须分别闭合。

`Acquire/Initialize/Seal/Scrub/AbortAcquire` 都以非零单调 operation id 和 canonical request digest
做 exact-idempotent 对账。同一 operation 的完全相同请求返回原 receipt；相同 id 但任一 generation、
identity、workspace、policy、source length/digest 或 backing operation 不同都 fail closed。Scrubbed/
aborted tombstone 至少保留到 SoS 消费 receipt 并开始该 slot 的更高 acquire；开始复用以后旧重试只能
返回 terminal stale，不能重新产生 receipt 或影响新 owner。operation id 耗尽使该 slot 永久 retired。

生产ledger直接内嵌于formal boot-workspace composite owner，本构建的C3 1024/主线C4 3584-slot backing storage（Native18 M1候选4096-slot）在HiveBase静态区
一次原地初始化，owner只持move-only独占lease；它不进入16KiB boot stack，也不是可独立安装、替换或跨
generation rekey的authority。operation id对整个Bound session全局单调。每slot只保留Acquire、Initialize、
terminal与一条当前generation rejection的有界记录，另有唯一whole-window Seal和global rejection记录；合法
adapter一次内容拒绝后可以用更高operation纠正，第二条不同的同作用域拒绝直接使boot attempt fail closed，
禁止用无界日志吸收恶意或失配kernel请求。

semantic Initialize不接受SoS提供的内容指针：HiveBase每次从仍live source lease重算完整bundle digest，解析
root与RootImagePlan，重算plan/image object digest，再由mapping kind、page index机械得到zero/copy policy、
exact source offset与source bytes。transport Acquire固定page index对应的stream offset/bytes；Initialize不得
改写这两个字段。Seal从resident page 0重读本构建选定的`SOSMMI5`（C3）或`SOSMMI6`（C4）header，核对generation/source epoch/bundle、
actual root/object/resident/bulk-profile counts与logical bytes，按同一binding和AddressSpace唯一收齐全部页
并重算aggregate。v4及更早decoder已经删除，不能把保留word全零解释成旧格式或普通class。成功
的sealed content与whole-window seal直接以各自operation id作为seal epoch，不再增加第二个epoch authority。

失败顺序是安全契约：acquire 后、resident bind 前的拒绝必须由 exact `AbortAcquire` 清零并关闭旧
operation；content拒绝保留`BackingLive`，原operation保持原拒绝，纠正只能用更高operation id绑定同一
backing/identity，不再分配第二页；PTE已发布后不得走
acquire abort，只能先完成 VS unmap、all-resident-hart fence 和 attachment closure，再请求 HiveBase
scrub。HiveBase scrub 只清 exact 4KiB page并撤销该 page operation，whole extent/G-stage mapping继续
由本 kernel incarnation持有。formal kernel shutdown或generation owner失效时，必须先撤销整个
boot-private G-stage branch并完成 generation shootdown，随后整 extent scrub并release；无法证明closure
则 quarantine，绝不能仅凭 Rust owner drop 归还物理内存。

职责仍然分离：page authority 只证明 backing identity/source 与 lifecycle 引用，不
拥有 workspace commitment/charge policy，也不自行验证 sealed/file bytes；前者必须
来自 SYSTEM MM + HiveBase ledger 的 typed commitment/charge plan，后者来自 exact
provider/seal receipt。最终 fault 安装必须把 page prepare、charge commit、整页清零或
verified fill、PTE 写入与 FaultWait terminalization 放在一个组合事务中，PTE `V` 是最
后的可见性发布点。当前 C2 host slice 已实现 opaque MAC authority、prepared/abort/
commit、exact attachment、scrub receipt 与代际回收；production HiveBase D121 arena、operation ledger、
`SBH1::ResidentExchange` dispatch以及SoS kernel-private typed adapter已经闭合。adapter与materializer共享
production boot aggregate的单一发布标记，并用有界correlation record把materializer的简化cleanup request
机械翻译为BackingLive的`AbortAcquire`或ContentLive的`Scrub`；它不成为第二个page authority。尚未闭合的是
正式BootGeneration producer、workspace charge receipt和production PTE/D90/Ready联合调用闭包，因此不能把
gateway可用描述为NORMAL已可用。

启动期也不得绕过同一边界。InitialLayout 的 `MappingRecord` 必须固定 exact
MemoryObject generation/object-page base、kind/share、SecurityScope、WorkspaceId 与
ChargeOwner；这些字段连同权限、population、guard与目标`MemorySecurityClass`进入
`LayoutMappingSet v6`
canonical digest。`KernelMappingView` 只能从该 record 机械投影，不能由 assembler
另填一份 claims。Building page prepare 根据 authority 的 live source 自行选择
fresh-zero 或 existing 路径，并复用 fault install 的 MAC/epoch/claims gate；它不伪造
一个不存在的 fault Thread。真正发布初始 PTE 前仍必须由后续 production composite
把 zero/verified-fill、charge、attachment 与 PTE `V` 合并为不可失败提交。

`Residency=Pageable` 只表示“在语义允许时可以不驻留”，不允许丢掉不可重建 bytes。无 swap 时，已经写过的 Preserve anonymous page 即使标记 Pageable，也只能迁移，不能 `Resident -> Absent`。`Wired` 表示必须保持驻留，但可以是 Movable；`Pinned` 表示物理位置不可移动，并隐含 Wired。pager-critical code/data 通常 Wired+Movable，DMA buffer 为 Wired+Pinned。

#### DMA pin 的联合权威与线性化

DMA pin 不是把 `Residency` 字段从 `Pageable` 改成 `Wired`，也不是由 driver
提交一段 VA/GPA 后让内核追认。一次 live pin 必须联合四份互不替代的真值：

1. SYSTEM MM 的一次性 `PinPlan` 固定 exact `MemoryObjectId + generation`、整页
   object window、custodian Process、OS Workspace、SecurityScope、buffer kind、允许的
   device read/write 方向以及 charge/quota 责任；
2. kernel `ResidentPageAuthority` 从自己的 live ledger 解析该 window 的每一个 exact
   `ResidentPageId + generation`，核对 object page index/workspace/security scope/source，
   并保留一份 pin attachment；`PinPlan` 自报的 page id 列表不可信；
3. HiveBase 从这些 resident backing 的 exact `WorkspaceResourceIdentity + GPA +
   backing operation` 解析私有 HPA backing，提交 generational backing-pin fact。同一
   resource workspace 内按 GPA 排斥重叠，跨 workspace 最终解析到同一 HPA 的别名由
   physical backend 拒绝。该 fact 使 backing 不参加迁移、回收、hot-unplug 或 scrub；
   grant 不向 VU 或 SYSTEM MM 返回 HPA；
4. kernel pin ledger 只有在前两项 prepare 和 HiveBase backing pin 都成功后才发布 live
   `DmaPinId`。Device authority 每次 prepare/commit 都重新解析这条 live record，而不是
   信任调用者保存的 receipt 副本。

C4存储中转的窄例外沿这四份真值实现。`MemoryControlDmaProfileBinding`在boot source仍存活时
从真实image mapping捕获`MemorySecurityClass`，与原完整profile集合、root角色、Entry和exact初始
Device一起核对；MM Ready封存的runtime DMA digest v2包含该class。production `MmDmaPinPlan`
只消费这份绑定，key/kind/direction由绑定派生，live mapping必须同class、同整页范围和custodian，
Secret还须核对live DeviceClass为Block。重复申请和结果重验重新走同一构造，不能由MM payload
提出新的class许可。普通pin继续使用Ordinary，Secret只接受唯一canonical SYSTEM block的两页
DriverPrivateBounce、Secret stack与原精确预算；没有DMA profile的Secret stack不因此被拒绝。
实际设备namespace/lease仍由原Device reservation和当前capability核验，既有resident/HS排他性
与D90 quiesce、unmap/unpin、scrub/quarantine均保留。raw中转分类和Secret bulk继续C4整代接线。

跨 kernel resident authority 与 HiveBase backing authority 的提交不能靠“函数返回错误”判断
是否零副作用。顺序固定为：SYSTEM MM plan、pin slot和全部resident page先完成本地reservation →
从本BootGeneration唯一`DeviceGatewayOperationAuthority`取号并写入Prepared pin journal →
第一次HiveBase prepare/commit → 核对完整grant → resident pin与kernel pin一并发布Live。
operation没有写入journal前，取号耗尽等本地失败可以完整abort；operation一旦可能送达HiveBase，
transport error、commit/abort结果不确定和畸形committed grant都必须保留同一Prepared pin及resident
reservation。重试从journal恢复exact operation和move-only resident witness，不重新预留页面、
不铸造新号。只有受信gateway证明该exact operation已经terminal abort且没有backing，才能释放
reservation并推进`DmaPinId` generation。`quarantine(backing)`只是隔离HS孤儿，不是这份证明。

`PinnedDmaBufferReceipt` 是 kernel-internal 的 opaque observation，不是 capability wire，
不提供“从 Buffer bytes 导入 receipt”的入口。它即使被可信内核代码复制，也必须通过
live `DmaPinId` 重查；unpin、pin generation 变化、custodian/Workspace/SecurityScope 漂移、
方向或 window 越界都会使旧 observation 失效。authority 内部保存 exact resident page
集合，因此无需把 page list、GPA 或 HPA 复制进 receipt。

SYSTEM MM只有在上述四权威事务已经发布Live以后，才能把该pin投影到同一custodian Process的
MM-backed `BufferHandle`。这不是把`DmaPinId`序列化进Buffer bytes：Buffer object内部保存exact
MemoryObject window与live pin关联，handle只授予接口域内的`Buffer.BindDma` right。control snapshot
Buffer、普通ReadBorrowed Buffer以及尚未完成backing pin的MemoryObject window都没有该right。Device
`BindDma`从当前HandleTable解析这份Buffer后仍须向pin authority live-resolve；Close/Restrict只影响
local handle引用和right ceiling，不能伪造pin、提前unpin或解除已经发布的Device attachment。

M1不向VU返回可调用的`Unpin`或`UnbindDma`机械入口。driver自愿退出、故障或workspace teardown都先由
lifecycle封闭Device并取得可信queue/interrupt/reset事实，再逆序完成device-domain unmap、backing unpin
和resident detach；SYSTEM MM只观察/协调整个事务，不能用一个陈旧BufferHandle要求内核跳过Device
closure。未来若允许live driver动态缩减长期DMA pool，也必须复用同一状态机并增加一次性MM policy
permit，不能把内部receipt直接公开成新capability。

physical backing pin发布Live以后仍不等于设备可以访问。Device-domain binding另有独立的
`DmaDeviceBindingId`、mapping/unmap operation和HiveBase ledger；kernel pin record把至多一个
Prepared或Attached device-use与exact `DeviceAttachmentId`绑定，HiveBase backing record同时把至多
一个Prepared/Live/Unmapped binding use与exact binding generation绑定。任意一侧的use仍存在时，
backing unpin都必须零副作用失败。解除顺序固定为typed device quiesce → HiveBase device-domain
unmap/release → kernel Device attachment与pin-use同门删除 → HiveBase physical backing unpin →
resident pin detach。不能只凭kernel已删除PTE/attachment、driver已经死亡或HS已经完成unmap中的任意
单一事实提前回收resident page。

pin 状态单向推进：

```text
Vacant(next generation)
  -> PreparedLocal(MM plan + exact resident reservations)
  -> PreparedGateway(exact pin operation + backing?)
  -> Live(HiveBase backing-pin id/epoch)
  -> Revoking(no new device attachment)
  -> BackingDetached(HiveBase unpin receipt consumed)
  -> Vacant(next generation) | Retired
PreparedLocal -> LocalAborted -> Vacant(next generation) | Retired
PreparedGateway -> ExactTerminalAborted -> Vacant(next generation) | Retired
```

当前 C2 closed-world slice 已实现上述 bounded kernel pin ledger、ResidentPage exact
reservation/recycle gate、HiveBase backing-pin authority、opaque shared grant 与可重试的
pin/unpin composite。backing pin与unpin都从同一代际operation authority取号并在首次跨层副作用前
固化；host测试覆盖不确定commit后同号恢复、malformed HS grant quarantine且保留journal、
exact terminal abort、单device-use、方向/window约束及terminal release失败后的同号tombstone重试。
后续Device-domain切片也已补齐shared grant、HiveBase bounded binding ledger以及可恢复map/unmap
composite：mapping不确定时保留Prepared attachment与pin-use，unmap/release不确定时保留Live
attachment、typed quiesce sequence、同一unmap operation与Attached pin-use；只有HS terminal release
后才同时删除两份本地use。尚缺的是把private gateway接到Frozen inventory下的正式
G-stage/IOMMU-or-bounce backend、SYSTEM MM/Buffer Endpoint与production runtime；因此
这里只是 C2 机制闭包证据，不是 NORMAL DMA 已可用。

纯本地prepare失败必须撤销全部尚未发布的resident reservation；已绑定gateway operation的
Prepared与Live以后都不能用普通abort。一个 M1 pin 同时只允许一个 live device attachment；需要把同一 bytes 交给另一
设备时必须建立新的、无重叠 pin，避免跨 device domain 共享不可追踪的 DMA ownership。
device detach 只把 pin 从 Attached 恢复为 Live，不等于 unpin。unpin 固定逆序为：设备
quiesce/reset receipt → device/IOMMU attachment 删除 → pin 阻止新 attachment → HiveBase
backing unpin/hfence receipt → resident pin attachment 删除 → SYSTEM MM 释放 quota/改变
mobility。任一 receipt 缺失时保持 Revoking/Quarantined，绝不释放页面。

resident page 的普通 PTE attachment 可以在 DMA pin 存续期被移除，但 page identity、
backing 与 bytes 仍不可回收；`prepare_recycle`、workspace shrink、extent migration 和
hardware hot-unplug 都必须把 live/prepared pin 视为 busy。反过来，仍有 CPU PTE 不妨碍
在硬件已经停止访问后解除 pin；是否继续 Wired/Pageable 由 SYSTEM MM 策略决定。pin
本身不授予 CPU read/write/execute，也不能扩大 MappingRecord 权限。

#### boot-reserved queue/source/kernel workspace memory

D123/D124 的 boot block queue、selected source 与 raw-slot SoS kernel workspace 是 SYSTEM MM
Ready 以前仅有的 HiveBase-private reservations。它们仍从 D121 的唯一 HPA ledger扣除 backing，
不建立第二套物理内存真值；但也不能套用 ordinary workspace `PinPlan`，因为它们没有 VU
MappingRecord、ResidentPage 或普通 Buffer custodian。queue 是
`Wired + Pinned + HiveBase-private + VU-unmapped` 的 device DMA owner，source 是
`Wired + HiveBase-private + VU-unmapped` 的 CPU-copy owner；kernel workspace再分型拥有
kernel resident、G-stage tables、bootstrap stack/guard 与 VS bootstrap page-table arena。source
不进入 VirtIO descriptor，也不能借 queue epoch证明自己的 lifetime；kernel workspace不能借
source lease或旧 workspace reservation证明 backing 存在。

当前 2MiB HPA extent 是内部 backing 粒度，不是公开 queue/kernel page 粒度。queue authority 独占一整个
extent、只暴露 exact 8KiB mapping，并把物理 charge 与 transport-visible bytes 分账；source按
authenticated selected identity 的 exact bytes 暴露，内部 extent向上取整。kernel workspace
authority从 typed extent leases 暴露有界4KiB page views，允许GPA连续而HPA extent分散，但不能
形成一个通用 suballocator；每个 view 必须在唯一 kernel materialization transaction 中归入 plan
mapping、stack、VS/G-stage page tables或 guard hole。legacy `free_frame`
只能释放 legacy owner，不能匹配 boot owner/generation；安全 close先 scrub再用 exact token归还，
DMA closure不确定则 backing保持 Quarantined直到重启/recovery authority处理。未来把 HPA ledger
细化到4KiB可以减少内部碎片，但不得改变 exact byte view、双 owner/epoch或关闭顺序。

这些 reservation 永不进入 `BootMemoryHandoff`。handoff只转移已物化 BootRoot 的
MemoryObject/layout/resident/accounting所有权给 SYSTEM MM；queue/source在 HiveBase 内分别经
device quiesce与source release closure结束，kernel workspace则由HiveBase持有到本次boot execution
终结或整代失败回收。把 boot queue/source/kernel snapshot塞进InitialHandleTable、MM registry、
BootRootMaterializer或普通 DMA pin，会同时制造第二 owner并倒置 MM Ready 依赖，必须拒绝。

HiveBase 根据 MM 已授权对象的机械属性选择介质：DropAndReload+Movable 优先进入可迁移/可热拔层；Preserve 在没有认证 secondary backing 时只能位于可靠内存；Pinned 不能落入待 hot-unplug extent。未来若引入 swap，必须另行固定 workspace-scoped encryption/authentication、MemoryObject/page generation、nonce、防重放、写入原子性和故障恢复；“有一个磁盘文件”不构成 Preserve 保证。

#### 每 AddressSpace 随机布局与系统管理的代码/栈（D115）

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
├── runtime projections（device / MM-backed Buffer / typed shared window）
└── guard / reserved gaps
```

`VirtualLayoutRegistry` 的**权威所有者**与它使用的**纯布局算法**必须分开理解。仓库中的
`layout-core` 是 `no_std`、无权威的机制 crate：它只实现 canonical/alignment/guard/
overlap 检查、域分离的确定性候选流、有界 placement，以及已获权威确认的exact reservation
导入/删除和槽复用；它不持有 AddressSpace、
MappingRecord、MemoryObject、commitment、charge、entropy receipt、页表或 seal，也不能判断
某组 entropy 是否获批。调用方必须先以自身 authority 固定 exact AddressSpace/generation、
允许窗口、区域约束和 entropy quality，再把算法结果登记为自己的事实。任何调用方都不得
因为复用了 `layout-core`，就声称取得 SYSTEM MM 的普通进程布局权威。尤其是
`release_exact`只回收算法容器的槽：调用前是否已经取得Mapping、device attachment、PTE和
HiveBase terminal事实，仍只能由SYSTEM MM自己的事务证明；该函数不能充当撤销回执。

每个 AddressSpace 只有一份 generation-qualified `LayoutWindow=[start,end)`。它由 assembler
或 BootGeneration policy 批准，进入 `InitialLayoutSeal v5`，并由 kernel 在 seal 时验证所有初始
MappingRecord 的完整 guard range 均位于窗口内。SYSTEM MM 接管 boot registry 时从 canonical import
stream v3 获得同一窗口和 layout generation；后续 code/heap/stack/shared/device placement 都只能在
这份窗口内登记。窗口本身不是 MappingRecord、capability 或预占的 device aperture；空洞能否分配仍由
同一 `VirtualLayoutRegistry` 的现存记录与策略决定。kernel 的 `MemoryControl::Project` 必须再次机械拒绝
任何越过 seal window 的 range，即使该 range 当前没有 PTE、没有与初始 mapping 重叠。禁止让 MM、kernel
或 machine profile 各自维护一份不相等的隐式用户地址上限。

运行期投影不因用途不同而获得第二套地址或 identity 权威。Device MMIO、MM-backed Buffer provider
window 和以后显式批准的 typed shared window 都必须由同一 per-AddressSpace
`VirtualLayoutRegistry` 选择区间，并消费同一个 generation-wide runtime reservation slot 数组。
`VirtualLayoutReservationId` 是 opaque `u64(slot+generation)`；同一 identity 只能有一个 purpose，
绝不能同时存在 `DeviceReserved` 与 `BulkReserved`，也不得新增 `BufferLayoutReservationId` 或另一份
平行数组。该整数不是 capability，不授予 PTE、MemoryObject、MMIO 或 Buffer 访问权。

`MappingId` 也只有一个编号域，但必须机械分区，避免 runtime projection 与初始/普通MM记录发生
同值碰撞：`0 < MappingId < 2^32`只属于assembler或SYSTEM MM提交并经kernel seal的普通记录；
runtime layout projection的`MappingId`固定等于exact `VirtualLayoutReservationId.raw()`，因此从
`2^32`开始。kernel不为runtime projection维护第二个mapping allocator，也不接受MM另报mapping id；
同一reservation的lost-success重放必然重建同一MappingId。普通mapping一旦越过`2^32`边界，或
runtime mapping不能由reservation精确反推，都必须在产生record前拒绝。

MMIO 的物理授权属于 Device/HiveBase，但它在用户 AddressSpace 中占用的虚拟区间不是布局例外。
driver 只能向 SYSTEM MM 提交长度、对齐、属性和可选 placement hint；SYSTEM MM 在上述唯一 registry
中选择并登记 exact GVA，再通过既有AddressSpace mechanism建立kernel-projected reservation。
只有同一current Process/AddressSpace、live DeviceHandle与kernel projection全等时才能消费。
M1中每个独立device window由MM策略强制保留一页低端guard和一页高端guard，driver不能在payload中
关闭或缩小；kernel projection只覆盖实际window，guard继续由MM的唯一registry占位。placement使用的
随机流必须来自MM认可的entropy来源，或明确记录为Degraded的系统策略，driver不能提交seed或quality。
reservation 至少绑定 exact AddressSpace generation、GVA/length、权限上限与一次消费状态；Device
transaction只能消费这个exact reservation，不能仅凭driver自报GVA或kernel对当前PTE做一次overlap检查
来补签布局权威。kernel projection只保存机械占位/消费状态，不复制MM placement policy；MM在Map结果
丢失时从它reconcile，区间始终保持reserved而不会被普通placement复用。AddressSpace/kernel仍负责机械核对reservation、
预留 device-only PTE owner 和提交/撤销页表。尚未发布设备映射的本地失败或 HiveBase exact terminal
abort 只把 projection 退回 `DeviceReserved`，不能替 MM 擅自释放 placement；MM 可显式取消未消费
reservation并令其进入 `Released`。正常 Unmap 必须把同一 reservation 推进到 `Released`；D90 在
`DeviceReserved/Prepared/DeviceLive/DeviceClosing/Released` 任一状态都拒绝复用 AddressSpace。
SYSTEM MM 观察 exact terminal fact并提交 acknowledgement 后，kernel才推进该slot generation并允许
复用区间；ack回复丢失后的同generation重试幂等成功。该 identity 不是新 handle、
不授权 MMIO/HPA/GPA，也不把普通 `MappingRecord<MemoryObject>` 冒充 device attachment。

整代退出时SYSTEM MM本身已Frozen，改由kernel在全D90/IPC/Device closure之后消费原projection
终态并执行同一release/ack。双方AddressSpace必须属于同代且Frozen、无active hart和mutation；
BulkRevoked先按原journal逐页scrub，未借出或已RestoreOwner的BulkReserved须验证CallerOwned
Buffer及provider无PTE/attachment，再terminal revoke其Buffer并release/ack。owner页面和剩余
引用分别交由D130、HandleTable关闭；不在kernel重建MM的placement registry。见D130与临时§43。

普通 MM-backed Buffer 使用同一 identity 空间，但投影内容不同：owner 侧必须已经存在一条 exact
`MappingRecord<MemoryObject>`；SYSTEM MM 为 exact provider AddressSpace 生成另一条覆盖 Buffer window
的 exact RO 或 RW / NX `MappingRecord`。该provider record的population必须是
`CustodyLatent`：runtime layout ledger已经保留整段range，但当前没有provider PTE，且它不能进入
`InitialLayoutSeal`。MemoryControl 在同一 Buffer provisioning 事务中将该 record 的派生 view
登记到 FaultDispatchAuthority，并由后者分配 AS-local epoch；重复请求重验同一 view。
BootWired 根只允许这条 CustodyLatent 登记路径，仍不启用缺页分派或普通动态 view 安装。
record的MappingId由reservation raw值精确派生。SYSTEM MM将唯一
`ReadBorrowed|WriteTransferred` access shape、owner
window、provider record、Endpoint publication 与一个尚不可见的 exact Buffer ObjectRef 一次绑定为
`BulkReserved`。provider record 的 object/page offset、
kind、security scope、workspace、content seal 和 charge 必须与 owner window 全等，MappingId/generation
独立；跨 AddressSpace 可以选择相同 GVA，地址唯一性从来不是全系统条件。Buffer 只允许整页、有限页数，
provider PTE 在 projection 时仍必须不存在。provider record 的 `write` 必须与该 generation 的 sealed
shape 完全一致：ReadBorrowed 为 RO，WriteTransferred 只有在 owner 与 provider record 都 writable 时
才可封入。调用者不能在 Invoke 时用 transfer mode 临场切换 shape。若同一 MemoryObject window 要给第二个 provider，MM 另铸
Buffer view并取得另一 runtime reservation，不能改写既有记录的 target。

kernel projection 的持久状态只使用 `BulkReserved <-> BulkPublished`。`BulkPublished` 绑定 exact
Buffer/Invocation/operation sequence、mode、actual page count 与 canonical resident-set digest；普通 return
在 provider closure 和 owner restoration 完成后回到同一 `BulkReserved`，不会释放 SYSTEM MM placement。
Returning/Restored 是短生命 custody/outer visibility 事务，不得写成 MM registry 的第三、第四份状态权威。

Buffer ObjectRef 必须先在 generation-local Buffer arena 中进入不可见 `BulkReserved` 槽，再由 kernel
projection绑定该 exact slot/generation；projection 成功以后 Buffer `Live` 提交不可失败。任何 HandleTable
之外的创建期检查失败都必须使两份 reservation 一并 effect-free abort；不能先公开一个没有 runtime
projection 的 Buffer，也不能让另一个 Buffer 消费该 projection。Buffer 进入 `Live` 后可以等待以后独立的
IPC invocation；该 invocation 自己的 HandleTable 容量、Endpoint policy、resident page、PTE path 和 outer
IPC 容量必须在它的 mapping/visibility commit 前完成预检，失败不销毁仍处于 caller-owned 的 Buffer。
projection 一旦存在，就同时阻止 owner/provider AddressSpace 的 D90 reclaim，直到 Buffer terminal
revocation、provider range release 与 SYSTEM MM ack 全部完成；一次普通 custody return 只恢复 caller
ownership，不释放仍由该 Buffer generation 持有的 projection。

MM本地reservation事务固定为：

```text
Vacant(next_generation)
  -> Projecting(exact region + MM-local operation)
  -> Reserved
  -> ReleasePending
  -> Vacant(next_generation + 1) | Retired
```

`Projecting`先占住同一个per-AddressSpace layout index和整代slot，但不能返回给driver。MM随后用exact
AddressSpace/reservation/GVA/length/writable调用MemoryControl：明确的pre-mutation失败才能abort并以同一
generation归还本地range；结果不明确时只能保留Projecting并重试/Observe，不能换地址或铸造新id。kernel
成功后MM本地commit不可失败，才把记录推进Reserved。每条记录还绑定BootGeneration、layout generation和
MM单调operation identity；后者是审计/相关性事实，不由driver选择，也不是capability。

释放方向没有对称abort：只有MemoryControl的exact Observe证明kernel已到Released，MM才进入
ReleasePending；随后先对kernel执行exact-idempotent acknowledgement，再不可失败地删除本地range、保存
last-release tombstone并推进slot generation。ack失败或回复不明保持ReleasePending，地址不能复用；ack成功
而本地提交前失去执行流则重放同一ack。最近一代tombstone在slot重新投入使用后仍保留，使上一代release
回复丢失不会因为新Projecting/Reserved而被误判成当前操作。更老代际由上层有界request-operation账本决定
是否仍在重试窗内，不能无限保留历史。

上述“通过 AddressSpace mechanism 建立 projection”不是环境内的 trusted function call。D127 固定
唯一正式入口为 root-pinned `MemoryControl` handle：BootGeneration 为 exact SYSTEM MM initial table
建立 Prepared object，D115 联合 Ready gate在接管registry后原子激活。`BootMemoryHandoff` 仍只消费
一次，不能在Ready后复用；SYSTEM role、ProcessSelf、MM Endpoint、裸 AddressSpaceId 或 reservation id
均不能代替control capability。handle不可Close/Restrict/transfer，MM死亡先使其Revoking并拒绝新操作。
当前 M1 的 MemoryControlEpoch由kernel-owned object generation派生，与PagerEpoch是不同编号域；调用方
不能提交或选择该epoch。Ready ledger同时保存handoff与control activation摘要，避免只提交一半权威。

closed-world SYSTEM MM package契约直接推进为`mm-v4.1`，不保留`mm-v1.1/mm-v2.1/mm-v3.1`兼容入口。它要求sealed
InitialHandlePlan安装五条连续、generation均为1的exact handle：slot 0=`ProcessSelf`，slot 1=one-shot
`BootMemoryHandoff`，slot 2=root-pinned `MemoryControl`，slot 3=`BootMonotonic Clock`，slot 4=
SystemMemory provider `Endpoint`。Endpoint只授予`Receive | WaitReceive`，不授予Invoke/Send；其sealed
invocation policy只接受本节revision 1的Reserve/Release/AcquirePinnedDmaWindow/AcquireBulkBufferWindow、direct Start、inline恰为2、零descriptor、零
attachment与零delegation。这里的槽位属于SYSTEM MM PackageRevision与BootGeneration联合装配契约，
不是Native ABI全局保留槽；MM不扫描类型、不接受argv/env提示，也不在运行时猜测槽位。

`mm-v4.1` ReadyContract digest同时绑定import schema revision、五个raw handle、SystemMemory InterfaceId/
InterfaceRevision/OperationSetId、四个operation id、provider rights与有限receive window。Candidate完成后，
MM在Ready前先用Clock构造有限deadline，以ProcessSelf对一字resident private memory执行一次
`SnapshotControlBuffer + Close(Buffer)`，再对slot 4执行一次短deadline的Endpoint wait。该wait只能以
`DeadlineExceeded`结束；若已经观察到request，说明StartAfter或invocation policy在MM Ready前错误开放，
MM以`RuntimeContract`阶段报告初始化失败且不dequeue。`MemoryControl`此时仍为Prepared，预检不得为了
“试一下handle”提前调用它；它只在同一个MM Ready composite中激活。上述任一typed shape、句柄或Close
失败都禁止Ready，不得退回旧三槽契约。

MemoryControl descriptor 只允许由 MM 自己生成。MM 先在当前已驻留的私有内存中编码 canonical words，
再以 slot 0 的 ProcessSelf 调用 `SnapshotControlBuffer`；kernel 在 current AddressSpace 内有界复制一次，
返回新的只读 Buffer handle。随后 MM 用该 handle 完成一次 exact MemoryControl 调用，并立即对本地
Buffer entry 执行 typed Close。driver 提交的 Buffer、共享可写页和直接 local pointer 都不能成为该
descriptor。MemoryControl 的重试 identity 是 AddressSpace + reservation + exact request fields，不是
临时 Buffer object identity；因此回复恢复时重新快照等值 bytes，不缓存或跨请求转移旧 Buffer。若 typed
success shape 或 Close 失败，MM request adapter 必须停止推进该请求并进入自身 unhealthy/恢复路径，不能
把可能泄漏的本地 handle 当成下一次调用的输入。

##### SystemMemory Endpoint v1.1

boot SYSTEM root到SYSTEM MM的policy-keyed memory projection使用同一个Endpoint interface，而不是调用
MemoryControl、提交AddressSpaceId或复用普通heap/pager operation。device layout、boot-resident DMA与
Endpoint-bound non-DMA bulk Buffer仍是三类分型对象；共用Endpoint只表示它们由同一MM identity/policy
ledger解析，不把reservation、pin和bulk custody合成同一生命周期：

```text
InterfaceId       [0x534f_534d_4d50_524f, 0x0000_0000_0000_0001] # SOSMMPRO/v1
InterfaceRevision 1
operation 1       ReserveDeviceLayout
operation 2       ReleaseDeviceLayout
operation 3       AcquirePinnedDmaWindow
operation 4       AcquireBulkBufferWindow
```

四项operation都只接受expects-reply、非delegated、`origin == current_sender`、inline=2、descriptor=0、
attachment=0 与有限 deadline。`Reserve` 的 word0 是 driver 在当前 exact Process generation 内严格单调的
nonzero request id；word1 的 low32 是 page count，bits32..39 是 alignment log2（当前只接受12..38），
bit40 是 writable ceiling，其余位必须为0。`Release` 的 word0 仍是创建该 reservation 的同一 request id，
word1 是 exact `VirtualLayoutReservationId`。成功 Reserve 返回`[reservation, gva]`，成功 Release返回
`[reservation, 0]`；失败不返回部分地址或reservation。

request id定义一条 reservation 的完整生命周期，不为release再创建第二个身份。MM以
`(BootGeneration, current_sender Process slot/generation, root role, workspace, package instance,
request id)`作为幂等键：同key同字段在Projecting时恢复同一MemoryControl事务，在Reserved时返回原成功；
同key字段漂移、低于high-water且已离开有界恢复窗的请求或跨Process重放均拒绝。Release只有在caller、key与
reservation三者全等时才进入；terminal tombstone使同一Release回复丢失后可等值成功。明确的
MemoryControl pre-mutation失败可以保留一个有界retryable-abort事实并重试同key，但不得让修改后的字段借旧key
重新选址；ambiguous结果始终保留Projecting并reconcile。

`AcquirePinnedDmaWindow`的word0同样是当前Process generation内严格单调的nonzero request id，word1是
nonzero `DmaWindowProfileKey`。key只是machine policy selector，不是handle、MemoryObject identity或pin
receipt。普通Endpoint的result envelope只有两个inline word；request id已经由exact invocation与MM request
ledger绑定，不能为了重复echo扩张通用IPC ABI。因此成功reply固定为`[gva, length]`，并恰好Delegate一个只授予
`Buffer.BindDma`的MM-backed Buffer；非Success reply的inline和attachment都必须为空。driver不能提交
VA/GPA/HPA、page list、MemoryObject、mapping、direction、pin id、Buffer slot或requested rights。

这个result attachment固定使用`DelegateExact`，不能让MM按profile key重新拼一份
rights/deadline/budget。op5在MM table中铸造的source grant本身已经是exact `Buffer.BindDma`、有限
deadline/budget、delegation depth 1；Reply gate只从source entry继承该ceiling并把depth减为0，MM保留
provider reference用于相同request恢复。descriptor中除source handle和`DelegateExact` mode外的grant
字段必须全0。完整machine profile在boot source存活期由semantic verifier规范化，再由materializer一次性
移动进MemoryControl Prepared journal；Ready后该journal是唯一runtime policy事实。MM只提交selector，既
不能扩大grant，也不必获得通用grant-inspection或machine-policy查询接口。

每个允许的key在同一root的`MachineDriverDmaWindowProfile`中固定一个完整的`ZeroedPrivate` mapping index、
page count、`DriverPrivateBounce` kind、允许方向与Buffer operation budget/deadline；profile嵌套于exact root，
所以root/package、RootImagePlan digest与charge policy由外层唯一绑定，不重复放入子profile。v1对每个profile
固有地只产生一个DmaWindow object，不再增加可漂移的instance-limit字段。完整profile作为
`BootServiceSetPolicyProfile`的一部分进入machine policy digest。这个mapping必须是独立、整页、RW+NX、
无source、非stack/TLS/startup/env的专用PT_LOAD；v1
只允许profile覆盖整个mapping，不能从普通BSS截取一段，也不能把同一mapping同时登记为其它DMA pool。
driver linker可以用symbol访问该页，provider仍返回最终GVA供启动时全等回验；symbol或返回地址都不构成
pin authority。

这条限制不是永久禁止动态DMA内存，而是把M1 boot-critical block/rng的第一块ring/bounce backing固定在
已经由BootRootMaterializer驻留、并由SYSTEM MM import registry接管的MemoryObject上。这样SYSTEM MM Ready后
不需要先存在普通anonymous allocation、pager或第二个resident gateway。普通post-boot driver的动态池必须
等runtime fresh-backing/commitment路径闭合后用新的SystemMemory revision替换v1，不能放宽v1让driver自报页。

MM收到Acquire后先从kernel-minted sender解析exact root/Process/AddressSpace，再以profile定位imported
MappingRecord和所有live resident pages；随后通过同一个root-pinned `MemoryControl`提交
`PublishPinnedDmaWindow`。kernel再次全等验证active generation、profile、driver StartFact、专用mapping、
resident identities、本代唯一`DeviceGenerationOwner`和target Device，完成backing pin后在generation-local Buffer arena铸造
唯一DmaWindow object，并把一个可Delegate、depth=1的provider-local handle原子装入MM table。MM不能读取
这份Buffer bytes，也不能把它用于自己的Device；它只保留一份provisioning reference，然后以IPC result
attachment的`DelegateExact`把同一object交给driver。使用DelegateExact而不是Move，使cancel、deadline、
caller table full或`TakeResult`失败只释放本次result reservation，MM仍能对相同request重放同一object；
字段漂移或换profile必须拒绝。

op5的lost-success恢复必须返回首次提交时的同一个MM local handle和逐字相同的source grant。kernel不得为
同一pin再次retain/issue table entry，也不得用重试时的`now + window`滚动延长absolute deadline；若唯一
source handle缺失、出现第二个同object handle、grant字段漂移或已经过期，一律stale/deadline失败而不是
重签。新的SystemMemory Invocation可以再次从这一个source形成depth=0 child，因此调用者在“先前结果其实
已Take、却错误地重新发起同request”时可能持有同object的多个local observation；它们共享同一object、
revocation与原absolute deadline，不产生第二个pin或续期。client应优先恢复原Invocation结果，不把重发
当作权限刷新。

v1不提供`ReleasePinnedDmaWindow`，也不把unpin/unbind/reset暴露给VU。driver Ready以后这块pool与exact
Process/Device generation同寿命；退出、fault或generation revoke先封闭新BindDma并撤销Buffer，再按
queue/interrupt reset → device-domain unmap → backing unpin → resident detach的既定逆序闭包回收，最后
释放MM保留的provisioning reference和driver全部local handles。MM request ledger、Buffer引用或driver
Close中的任一项都不能单独证明DMA已停止。

正式整代退出复用Buffer现有terminal revocation：全部D90与IPC闭合后，在硬件quiesce前使
该custodian的全部DmaWindow不可用，但保留引用计数。随后从原pin journal选择同BootGeneration、
同custodian的pin；Prepared或身份漂移不能被跳过，prepared/attached device use非零禁止unpin。
HS unpin成功后原resident DMA attachment被移除，pin保留BackingDetached直至HS release成功；
失败用原pin/unpin operation重试。Device完成凭据必须等待pin journal归零，terminal Buffer的
MM/driver引用则由后续D130及HandleTable闭包释放。

身份字段全部来自kernel-minted Receive envelope。当前M1只接受
`BootRoot + BootServiceSet`，并要求subject BootGeneration、issuer revision等于MM active generation；
root role在import registry中唯一，workspace/package必须与该root对象集合一致。请求payload不含Process、PID、
UserId、workspace、package、role或AddressSpace，MM从通过上述检查的root record取得exact target AddressSpace。
该Endpoint client只能由BootGeneration装入exact driver InitialHandleTable；同root必须恰有一个包含
`Device.BindDma` ceiling的Device publication，grant禁止跨Process
attachment transfer/delegation；持有该handle及其sealed invocation policy是第一道授权。MM接受该root的首个
合法调用时把layout ledger永久绑定到current_sender exact Process slot/generation，之后的Process漂移、错误
BootGeneration和跨root目标均拒绝。这个绑定不是payload自报的进程认领协议；Endpoint尚未按上述initial-table
契约发布时，handler与ledger必须保持不可达。当前禁止gateway/resource-service代调，未来若需要代理必须新建
显式delegation interface/policy revision，不能放宽v1的`origin == current_sender`。

provider status是service protocol而非KernelStatus：0 Success、1 InvalidRequest、2 NotAuthorized、
3 StaleRequest、4 Pending、5 CapacityExceeded、6 WrongPhase、7 Unavailable。非Success回复的全部inline word
必须为零且不能携带attachment；transport/delivery failure继续由InvocationResult envelope的KernelStatus表达，不能折叠为provider
status。MM Ready成功后由唯一bootstrap thread转入串行receive/reply循环；它只从kernel-minted Receive
envelope取得current_sender与deadline，结构损坏、缺Reply handle、未知kernel success shape或provider侧
Buffer Close失败均使MM fail-stop，不能伪装成client InvalidRequest。只有wire本身canonical而接口revision、
operation或参数不符合本节协议时，才回复`InvalidRequest`。Reply已经因deadline/cancel而terminal时，exact
`DeadlineExceeded/Cancelled/StaleHandle/AlreadyCompleted`允许丢弃本次回复观察；其它Reply失败仍是MM
边界故障。

Reserve adapter固定采用“本地Projecting后先Observe”的恢复顺序。`Observe`的exact `StalePermit`是kernel
尚无该projection的唯一证据，此时才允许发送Project；Project成功后本地commit不可失败。若Observe已经看到
DeviceReserved/Prepared/DeviceLive/DeviceClosing，说明先前Project结果丢失，本地直接提交同一个record并
返回原reservation，不能重投影或换GVA。若看到Released，则先把本地Projecting收敛为Reserved，再走同一
release/ack闭环删除它，并对这次陈旧Reserve返回WrongPhase。只有明确且位于mutation前的canonical失败可以
abort本地Projecting；`AlreadyCompleted/StalePermit`出现在“刚Observe为不存在”之后、noncanonical reply、
descriptor构造错误或Close失败都保留原恢复identity并fail-stop，不能通过另取slot掩盖分歧。

Release先以caller/request/reservation全等读取本地record或最近tombstone，再Observe kernel。DeviceReserved
只能先Cancel并再次Observe；Prepared/DeviceLive/DeviceClosing返回Pending，等待Device composite完成反向
撤销。只有Released允许本地进入ReleasePending，随后发送exact-idempotent AcknowledgeRelease；ack成功后
才不可失败地删除range、推进slot generation并返回Released。ack的可恢复失败保留ReleasePending供同一请求
重试。每次MemoryControl操作都从MM自己的resident words重新Snapshot一个immutable Buffer，并在解释操作
结果前typed Close；临时Buffer identity从不进入事务键。

`AcquireBulkBufferWindow`的word0同样是current Process generation内严格单调的request id，word1是
nonzero `BulkBufferProfileKey`。成功reply与DMA acquire一样固定为`[gva,length] + exact one Buffer`
attachment，但两个operation不能互换：bulk结果只带profile规定的`Buffer.Read`或
`Buffer.Read|Write`，绝不带`BindDma`；provider status、失败零shape和`DelegateExact` lost-reply
规则相同。

这条 Reply 必须区分控制面与数据面，字段名相同也不得合并解释。current Reply provider 是 SYSTEM MM；
operation 4 caller/Buffer owner 只允许对应 active boot policy 中的 raw-store 或 Entropy；
`BulkBufferBinding.provider` 则是 owner 的数据面 Endpoint 实际路由到的 block 或 rng Process。
因此完整授权同时绑定 `(MM SystemMemory route, owner request/profile, downstream data-plane route)`：
MM 从当前 Invocation 的 kernel-owned caller identity 解析 owner，不接受 payload 自报 root/workspace/provider；
以 `(generation, owner, request_id)` 从唯一 `ObjectAuthority` 解析 Buffer，并要求 current MM HandleTable 中只有
一枚 exact source handle；再用 active `MemoryControl` 的 `(owner_root_index, profile_key)` binding 重验 owner
mapping、Endpoint/publication/epoch、下游 provider、provider mapping、mode、长度、grant deadline 与 operation
budget。raw-store 的两个 profile 分别指向 block 的 read/write window，两者均为 `WriteTransferred`、RW
独占转交；Entropy 的唯一 SystemSecret profile 指向 rng 的 `WriteTransferred` source window。SYSTEM MM 不得
把自己写入 `BulkBufferBinding.provider`，也不得仅凭 Reply route 证明数据面 route。

成功只返回 `[owner_gva, length] + exact one Buffer`，source descriptor 必须为全零收窄字段的
`DelegateExact`；source grant 必须精确为 mode 对应的 `Read` 或 `Read|Write`、binding 的 absolute deadline、
profile operation budget 与 depth 1，交付给 owner 的 child 仅变为 depth 0。source custody 必须仍为
`CallerOwned` 且未绑定其它 Invocation。失败 provider status 固定零inline、零attachment；任一 duplicate
source、profile/route/grant/custody 漂移都在 Reply terminal effect 前失败。该例外只通过 IPC outer gate 的
短生命 exact projection 生效，不改变 generic Buffer transfer 的 fail-closed 默认值。

每个bulk key由同root的`MachineBulkBufferWindowProfile`固定owner完整`ZeroedPrivate` mapping index、
page count、InitialHandlePlan中的exact Endpoint client target slot、`ReadBorrowed`或`WriteTransferred`、
Buffer operation budget/deadline。owner mapping必须整页、RW+NX、无source、非stack/TLS/startup/env且被
profile完整覆盖；Endpoint client必须指向StartAfter ancestry中的唯一provider。caller不能提交provider、
GVA、page list、access mode或workspace。target slot是进程sealed HandleTable中的本地身份，不是
InitialHandlePlan record ordinal；handle intent可以稀疏占槽，任何把ordinal当slot的实现都必须拒绝。
“non-DMA”只描述数据面类型，不等于`MemorySecurityClass::Ordinary`：通用profile必须拒绝SystemSecret；
允许的例外由boot联合语义门逐项固定：Entropy source scratch全等匹配exact SOSENTSR client、
canonical rng provider和唯一一页SystemSecret mapping；raw到block则必须是canonical raw Entry/角色、
仅直接依赖block、无DMA及完整read/write两profile，exact SOSBLOCK/v2 client/queue/rights/depth和
预算均匹配。两类都使用direct/nondelegated WriteTransferred。raw两页、唯一private scratch与stack
必须保持Secret，空/部分profile或任一降级不能落回普通分支。runtime仍从原MemoryControl sealed
binding、live owner mapping及provider route重验同一事实，Secret provider memory保持Private，
WriteTransferred表示Buffer的独占custody。临时§165接入Credential原两项profile的联合门：
key 1/slot 2只允许到raw的一页Secret RW/NX；key 2/slot 4只允许到Identity的一页Ordinary RW/NX。
两项都是WriteTransferred，绑定原操作预算和deadline。boot与完整producer共用24页Secret state、
Secret stack、Secret raw页及Ordinary Identity页的检查，其它可写mapping拒绝。MM在原sealed
profile和live owner/provider重验中核对canonical root/role/Entry、完整set/count、6|8依赖与exact
route/interface/revision/opset；空集合、错class或错provider不得退回generic。四domain及十一根
整代运行仍待C4联合接线，该局部门不代表服务已经激活。

MM从active import registry解析owner Process/AddressSpace/MappingRecord与client Endpoint，再从live
provider Process/AddressSpace选择随机runtime projection，建立同一MemoryObject window的exact provider
MappingRecord，最后通过kernel-private bulk composite铸造一个永久绑定该Endpoint generation和transfer
mode的普通Buffer。这里不存在运行期第二个machine-policy resolver：boot verifier已经接受的完整
`MachineBulkBufferWindowProfile`在materializer仍持有source lease时，连同owner root的完整policy-set
digest和exact initial Endpoint ObjectRef一起移交唯一`MemoryControl` Prepared journal；MM Ready联合门验证
canonical集合后使其Active，materializer retirement同时擦除自己的临时副本。此后`MemoryControl`是这些
规范化不可变运行期策略事实的唯一受信所有者；SYSTEM MM private registry只是用于选址和服务恢复的投影，
不能反向定义或覆盖profile。

Buffer本身在调用间保持CallerOwned；每次Invocation的PTE restriction/provider publication/return仍由IPC
outer transaction完成。相同profile request重放返回同一Buffer object和原grant，不能再次建provider
mapping或滚动deadline。一个profile只铸造一个Buffer；需要双向协议时必须使用两个独立mapping/profile，
例如raw store为block-read和block-write各保留一个`WriteTransferred`窗口，两者不别名；不得把
同一generation运行时改mode。

这项扩展不新增HandleType、Buffer服务、Volume对象或InitialHandleSourceKind。它复用既有Buffer、SYSTEM
MM、Endpoint与bulk custody机制，但为DMA和non-DMA Endpoint bulk保留不同profile/operation/rights，从类型上阻止
raw-store Buffer被拿去BindDma，也阻止driver DMA pool被当作跨服务数据面。

**迁移事实（2026-08-28，已由mm-v4.1/SystemMemory裁决取代）**：artifact、shared wire、runtime client、
MM adapter、machine handle policy与C3 producer曾作为一个无兼容切片推进到
`mm-v3.1 + SOSMMDRV/v1 + MemoryControl v2`。当时ReadyContract绑定三个DriverMemory
operation，旧常量、decoder、selector和名称已删除；Acquire reply verifier严格要求`[gva,length]`与exact一个
Buffer attachment。该历史切片中SYSTEM MM对Acquire返回`Unavailable`，kernel对canonical
`PublishPinnedDmaWindow`返回`UnsupportedOperation`。后续权威实现不保留这个旁路状态：kernel-private联合
入口从Active MemoryControl读取封存的exact machine profile并复核blueprint digest，从Active ledger重解started-not-Ready root，核对InitialLayoutSeal、完整
RW+NX mapping、逐页resident/source lease、唯一Device与同一HiveBase workspace，并在任何pin effect前
确认MM HandleTable容量；成功后provider-local Buffer handle与pin同门发布。host production-shape证据已覆盖
容量耗尽、policy漂移、request-id漂移及同一请求重放。剩余缺口不是这些事实仍未校验，也不是可以在Empty
runtime上单独补装authority。`ProductionRuntimeAuthority`虽长期包含Device槽，artifact init只得到无权
`Vacant`；真实generation必须先以Frozen ledger一次装入operation/session/control token，再完成PM-first、
SYSTEM MM Ready并由首个实际发布Device的post-MM StartCommit转为`Live`。在boot source释放以前，materializer
还必须把每个DMA root的完整profile集合、集合digest和唯一初始Device ObjectRef写入同一MemoryControl
Prepared journal；Ready联合门验证journal数量、canonical顺序和digest后才激活。op5 trap route随后只联合
Active MemoryControl、Active ledger、started-not-Ready target、resident/object authority及`Live` owner；
它不再也不得回借已退休的boot policy resolver。不能从crate-private入口绕过MemoryControl，也没有空ledger
预装authority、静态profile旁路、第二套provider或兼容dispatcher。

DMA journal的canonical键为`(owner_root_index, DmaWindowProfileKey)`，必须严格递增；同一root的每一项必须
持有相同的nonzero policy-set digest与同一个exact Device ObjectRef。MemoryControl mint时封存全代DMA项数，
Ready preflight要求journal恰好填满该前缀、其余槽全空，并按root重建完整profile projection复算set digest；
缺项、子集、重复key、跨root拼接、Device generation漂移或字段漂移都在Active publication以前失败。
随后generation、registry digest、完整DMA journal digest、完整bulk journal digest、initial table snapshot与
MM StartFact一起进入ledger digest；历史pre-ABI-v5实现名为`BootMmMemoryControl v2`，ABI v5因StartFact
加入WorkspaceGeneration升为v3；当前SystemSecret硬切又因registry/class child升为v4。Prepared对象回滚会擦除两类journal；Active进入
Revoking后保留这些事实给D90精确回收，不允许用一次Close把它们改绑到下一代。
D130 最终 HandleTable 关闭可移除 Ready MM 的唯一 control observation，但须以 lifecycle 保存的
TerminationFact 核对该 Revoking 的 exact StartFact 身份，且排除 StartFailed。原 binding/profile
继续保留，use/retain 仍拒绝；这不代替 generation owner 回收，也不适用于未 Ready 的 Prepared control。

op5的错误顺序也是安全契约：先验证调用者的MemoryControl capability/grant、Active fact、descriptor、target
root、sealed profile、exact Device capability、mapping/resident与MM HandleTable容量，最后才观察
`DeviceGenerationOwnerSlot`并要求其为同代`Live`。因此无权调用者不能借返回码探测设备槽处于`Armed`还是
`Live`；`Vacant`/`Armed`只在完整授权请求已经通过本地零副作用预检后返回失败，且不得触发HS pin。

production device子状态的精确顺序为`Vacant → Armed → Live`。`Vacant`不持有任何DMA权限；Frozen inventory
后才从ledger一次性取得operation namespace，并与同代private session、固定第三页的move-only control token
一起进入`Armed`。无Device的post-MM root不会使其Live；首个实际发布Device的StartCommit成功后才不可失败
转换。`Live` owner保存exact `BootGenerationId`，所以op5生成的`MmDmaPinPlan`若来自另一代，会在Buffer/resident/
gateway任何副作用前被拒绝。当前缺口由此收缩为formal raw generation对该状态机的真实驱动、op5 trap route与
driver artifact/Ready的原子开放，不再是缺少production owner或control-page类型。

底层publication本身采用一个kernel-private `DmaReserved` Buffer槽。它在第一次HiveBase backing pin effect
以前占住容量，但不产生`ObjectRef`、reference count或HandleTable可见事实；因此gateway结果不确定时，控制
Buffer创建或另一个DMA请求不能偷走这块容量。恢复键必须全等包含
`BootGeneration + target Process + request_id + DmaWindowProfileKey`，并继续全等比较MemoryObject window、
OS workspace/security scope、HiveBase `WorkspaceResourceIdentity`、kind/direction与resident page
generations。相同键恢复同一个pin operation和
reserved slot；request或profile漂移不能借物理页相同而合并。只有HiveBase证明terminal zero-effect以后才能
同时释放resident pin journal与不可见Buffer reservation；pin提交成功后，kernel才在同一门内把预留槽
不可失败地翻成唯一DmaWindow object。旧的“先pin得到receipt、再另行mint Buffer”入口已经删除。

Boot语义门现已在释放source之前交叉解释exact `RootImagePlan`、`InitialHandlePlan`与machine profile：每个
profile必须覆盖完整RW+NX `ZeroedPrivate` mapping，page count全等，且不能指向entry/stack/TLS/startup/env；
同root实际plan必须恰有一个只授予Invoke、delegation depth为0的SystemMemory client和一个含
`Device.BindDma` ceiling的Device。client必须指向唯一SYSTEM MM root，通用Endpoint graph继续证明provider
interface/resource全等及传递StartAfter ancestry。任一漂移都在resident pin或Buffer effect前拒绝整个
generation。

验证后的`BootRootBlueprint`不复制整份machine profile：它只保存profile count与
`ScriptOS DriverDmaWindowPolicy v1`集合digest，并把它与non-DMA Endpoint bulk profile的count/
`ScriptOS BulkBufferWindowPolicy v1` digest共同纳入`BootRootInput v6`。non-DMA Endpoint bulk的完整typed profile
只在source lease仍存活的materialization source中短暂存在；materializer把它与owner root的policy-set
digest及exact initial Endpoint ObjectRef一次移交现有`MemoryControl` Prepared journal。Ready预检按root
重建canonical profile集合并复算blueprint digest，提交后journal成为唯一受信运行期策略所有者，随后
materializer retirement擦除source副本。op6直接从Active journal按key解析profile，不接受调用者、SYSTEM MM
registry、磁盘bundle或普通IPC重新呈示profile bytes，也不要求production aggregate再持有一个
`BootRootPolicy`。这既避免blueprint膨胀，也避免建立第二个可漂移的runtime policy store。driver DMA profile
的后续production接线仍按其独立op5门处理，不能借non-DMA Endpoint bulk journal旁路。

这仍不等于driver生产可达：C3 exact六根`BootServiceSetPolicyProfile`尚未在D90 production closure与
Entropy真实Ready/service loop之后形成完整aggregate，因而上述MM片段尚未进入唯一machine-policy digest、
signed bundle和raw image。每个授权driver
还必须在真实artifact中获得上述client/Device/mapping组合；下一次MemoryControl activation前的projection
namespace终态reset/handoff也仍需闭合。在这些事实进入真实generation
以前production router继续fail closed，host test或artifact内存在receive loop不能替代装配证据。

Package Store、Identity、Credential与bootstrap assembler只在C4的新exact十根generation中加入；它们不是
补齐C3 driver路径的占位依赖，也不能以可选root或兼容分支提前进入C3。

C3存在不可回避的启动依赖：block与virtio-rng driver本身可能先要取得device virtual layout，Entropy
Service才能通过后者达到`CryptoReady`。因此approved entropy不是SystemMemory Endpoint的启动前置门。
M1在SYSTEM Entropy尚未`CryptoReady`时明确采用`DegradedNoEntropy`：SYSTEM MM从active import的
generation/bundle/registry/transfer identity、exact requester Process/root/workspace/package、request、spec、
AddressSpace与layout generation派生domain-separated确定性placement stream，并把完整binding digest和
`entropy_quality = 0`保存在reservation/audit fact中。caller payload不得提交seed、purpose或quality；地址在
不同domain下发生变化也不构成ASLR不可预测性声明。guard、W^X、typed capability、caller认证和generation
检查继续是独立安全边界，不因熵降级而放宽。

当SYSTEM Entropy的版本化接口、quality/reseed policy和receipt schema完成后，新reservation才可消费
approved provider输出，并把exact EntropyEpoch、quality receipt与domain binding纳入同一事实。provider故障
不得在`CryptoReady`与`DegradedNoEntropy`间静默切换；既有reservation的地址、quality和binding在完整
Reserve/Release生命周期内保持不变。若调用开始时没有approved输出，必须显式记为降级；若调用选择了
approved输出但在提交前无法证明其receipt，则该请求保持Projecting/recovery或失败，不得改用确定性stream
重选地址。

MemoryControl v3开放`ProjectDeviceLayoutReservation / CancelUnconsumedDeviceLayoutReservation /
ObserveDeviceLayoutReservation / AcknowledgeDeviceLayoutRelease / PublishPinnedDmaWindow /
PublishBulkBufferWindow`。第五项只接受
active machine profile已经绑定的boot-resident专用mapping；它不是普通map/protect/page-in或匿名分配，
也不把“MemoryControl”解释成任意内核内存管理员。每次调用从current sealed caller、Live StartFact与
control binding复核exact MM Process/LifecycleEpoch/AddressSpace/BootGeneration/epoch；target AS与
reservation/Process/profile key只是选择器。Observe无副作用返回projection phase及存在时的attachment/mapping identity，
使Map/Unmap回复丢失可以按同一identity reconcile，而不另取reservation。具体wire见Native ABI v5.1；
boot source kind属于独立storage revision，不能与HandleType数值互换。

第六项是non-DMA Endpoint bulk的唯一kernel执行面，也不是让kernel代替MM选址。SYSTEM MM先从sealed
`MachineBulkBufferWindowProfile`和active import registry解析owner mapping、InitialHandlePlan中的exact
Endpoint client及唯一provider，再在provider LayoutWindow中选择并封存一个runtime
`VirtualLayoutReservationId + GVA`。它随后向MemoryControl提交owner AS/Process、request/profile key和这组
provider reservation/GVA；kernel重新派生provider identity、长度、mode与rights，联合resident、layout、
Endpoint generation和Buffer custody后一次发布latent provider MappingRecord reservation与普通Buffer。
provider PTE不能在provisioning时提前出现；只有后续exact Endpoint invocation的custody事务才按mode同步限制
owner并临时发布provider PTE。调用应用仍只向SystemMemory提交request id/profile
key，不能观察或指定provider projection。相同请求只恢复首次projection和Buffer；SYSTEM MM回复丢失时
不得换reservation/GVA。缺少sealed target projection import时整条操作fail closed，不能让kernel静态表、
普通IPC descriptor或调用者自报字段成为兼容旁路。

profile中的`endpoint_client_slot`不能单独成为长期授权事实。owner可以合法Close初始Endpoint并让同一
slot以更高local handle generation装入另一个Endpoint；若op6只按slot取当前对象，machine profile就会被
静默重定向。materializer因此在初始producer仍受控时解析该slot对应的exact initial Endpoint ObjectRef，
把`(owner root, complete typed profile, root policy-set digest, exact Endpoint ObjectRef)`按canonical顺序
暂存到唯一MemoryControl Prepared journal。journal声明的总数在mint时固定；缺项、重复、乱序、profile
字段漂移、root集合digest不符或超额都使Ready失败，
Prepared generation回滚则整体擦除。MM Ready的不可失败尾部把这组事实的域分离digest与registry digest、
StartFact和control epoch一起激活并写入BootGeneration ledger。op6每次仍从owner当前HandleTable的sealed
target slot取`Occupied Endpoint + Invoke grant`，但只有ObjectRef与初始generation全等才继续；关闭后复用
同一slot必然`StalePermit`。这里无需要求整个HandleTable永远等于initial snapshot，因而不妨碍其它合法
handle生命周期，也不会复制Endpoint route/provider权威；provider始终从这个exact Endpoint的live route派生。

op6的首次发布事务固定先完成全部可失败预检：active MemoryControl/ledger、Active journal内完整profile与
blueprint policy-set digest全等、exact Endpoint generation与grant、owner/provider Live StartFact、
owner全部boot-resident页、provider range/
guard/PTE空洞、MM HandleTable容量和Buffer arena容量。随后只允许
`invisible Buffer reserve -> latent runtime MappingRecord projection -> Buffer Live -> exact MM-local handle`
这一条不可失败提交尾；projection失败必须把invisible Buffer以同generation原样归还，不得留下range、
Buffer或handle的半边事实。恢复键为`(BootGeneration, owner Process generation, request id)`，再次调用要用
当前profile/route/reservation/GVA重建完整binding并与首次事实全等，还要找到唯一MM-local handle及首次
absolute deadline/budget/depth；缺失、重复、漂移或试图以`now + window`续期均是authority损坏，不得mint替代品。
joint composite现已存在于唯一`ProductionRuntimeAuthority`，并可在op6 transaction内短生命联合借用
Lifecycle、Endpoint/Wait、resident、Buffer和Active MemoryControl；它不再要求或持有第二个runtime policy
resolver。这里的“机制存在”不等于active formal dispatcher已经可达：后者必须先完成ordinary client与
SYSTEM MM provider的同一Invocation/Reply/Wait纵向闭环，再把exact current MM的op6请求接入该composite。
在这条B3b2调用链闭合以前，legacy `proc` router或host fixture可调用同一helper都不能代签formal runtime
可达。
SYSTEM MM的AcquireBulk adapter复用现有Projecting reservation，调用op6成功后不可失败地保存首次MM-local
Buffer handle，重放直接返回该handle；typed零副作用失败才释放本地placement，非canonical结果保持Projecting
并fail-stop。这里的“已接线”只表示完整authenticated BootGeneration一旦激活即可到达同一机制，不表示当前
尚未闭合的完整raw generation/root graph已经production-ready。

Device layout与bulk provider projection共用同一generation-local、32-slot
`VirtualLayoutReservationId` namespace和同一`VirtualLayoutRegistry`集合，不建立第二套bulk reservation
ledger。每条record显式区分`Device`或`BulkBuffer` purpose；相同owner requester/request id只能恢复首次
purpose和完整字段，换operation、profile、owner/provider identity或shape一律`StaleRequest`。request高水位
属于authenticated owner root，bulk range却登记在profile固定的provider AddressSpace；不得把provider
layout绑定成owner requester，也不得因两者分离而绕开owner的单调request序列。

bulk首次请求在provider `LayoutWindow`内按页对齐选择`Shared` region，并永久保留一页low guard与一页high
guard；guard只属于MM layout reservation，后续invocation-lifetime provider `MappingRecord`仍只描述中间
data range。MM本地状态只走`Vacant -> Projecting -> Reserved`：`Projecting`固定reservation/GVA和完整profile
target，op6 definitive zero-effect failure才可原样abort并恢复owner request高水位；ambiguous result必须以同一
tuple重试。op6成功后`Reserved`还必须保存首次返回的exact MM-local Buffer handle，lost reply只返回同一
handle/owner GVA/length。M1不向ordinary caller开放bulk Release；该reservation、Buffer provisioning
reference与region只由generation teardown终结，不能借Device Release/Observe路径删除或观察。

这里的 alignment 是每个 placement group 的真实最终 GVA 对齐，不只是“至少 4KiB”。
NativeLoadPlan 中同组 member 保持各自声明的相对 offset；因为所有 alignment 都是 2 的
幂且 relative offset 已按 member alignment 校验，sealer 必须以组内最大 alignment 选择
group base，再从该 base checked-add 每个 member offset。布局器若只按页粒度采样，或者
事后把某个 member 单独 round-up，都会分别破坏 ELF 对齐或组内调用/relocation 关系，必须
结构化失败而不是降级。

唯一的启动期例外是尚无 SYSTEM MM 可调用时的 BootServiceSet genesis layout sealer。
BootGeneration transaction 只能为本 generation 中、尚未发布的已签 `BootWired` 条目（Foundation及固定WorkspaceSeed）各维护一份
有界 registry；placement 流必须绑定 exact `(BootGenerationId, RootRoleId,
AddressSpaceId, LayoutGeneration)`。它不得暴露通用 map/layout API，也不得为普通进程或
MM Ready 后创建的 root 选址。approved boot entropy 存在时由 boot authority 提供并保存其
quality receipt；不存在时只允许显式 `DegradedNoEntropy` 的确定性 placement，且该降级必须
进入 InitialLayoutSeal/StartFact，不能由 `layout-core` 自行提升。

启动例外由唯一的 kernel-private `BootRootMaterializer` 承担，而不是由
`BootGenerationLedger`、PM 或一个隐藏的内核 MM 服务承担。它只允许一个 live generation，
不暴露普通 map/object API，并持有下列有界、可整体移交的状态：

```text
BootRootMaterializer(BootGenerationId)
├── BootMemoryObjectRegistry
│   └── BootMemoryObjectRecord[]
├── per-root VirtualLayoutRegistry snapshot
├── MappingRecord + mapping-generation snapshot
├── resident page/backing/attachment accounting
├── exact authority-slot reservations
└── embedded reverse-order BootPageJournal
```

这里的 `exact authority-slot reservations` 指真实占住 lifecycle mapping slot、resident page
slot、VM page-table path 与 leaf-ledger slot，不是独立的 count ledger。journal 只是
`BootRootMaterializer` 内部的 fixed-capacity linear-token storage，不拥有这些槽，也不产生第二
authority。每页的 prepared token 原地保存，commit/abort 时一次只取出一个；普通 mapping、
resident register 和 VM allocation 必须自动避开已经 reserved 的真实槽。

M1 中每个 `RootImageMapping` 恰好产生一个 MemoryObject；不跨 mapping/root 按 digest
去重，也不在 bootstrap 中建立共享 page cache。每条对象记录必须绑定 exact
`(BootGenerationId, RootRoleId, root_index, mapping_index, MemoryObjectId)`、本地
`SecurityScopeId`、SYSTEM workspace、`ChargeOwner`、对象 kind、页数、内容来源与最终
MappingId/generation。对象 slot/generation 由 materializer 的**可移交命名空间**单调铸造，
不得使用磁盘整数、数组 index、hash 截断或 GVA 充当对象身份。一个 root 使用一个本地铸造
的 security scope；M1 即使 package digest 相同也不允许另一 root 复用其 private/immutable
object 或 resident attachment。后续共享 sealed package pages 必须由 SYSTEM MM 在普通
Package Store 路径中显式建立，不改变 boot 对象的历史身份。

RootImageMapping 到对象语义的唯一 M1 映射为：

| RootImageMapping | MappingObjectKind | 初始内容与 share |
|---|---|---|
| `SealedImage` | `SealedPackage` | 从 exact borrowed RootImageBytes slice 复制、重算内容、关闭写窗口并成为 `VerifiedImmutable`; `ReadBorrowed`，但 M1 不跨 root attach |
| `PrivateImage` | `Anonymous` | 从 exact source slice 复制后成为 `OwnedInitialized`; `Private` |
| `ZeroedPrivate` | `Anonymous` | 对 fresh-exclusive backing 整页清零后成为 `OwnedInitialized`; `Private` |
| `Stack` | `Stack` | 完整 mapping 整页清零、双 guard 永不映射；`OwnedInitialized + Private` |

上述“不跨 root 共享”只约束 MM 接管前的 M1 bootstrap 物化；接管完成后，SYSTEM MM 可按
本章后述的普通 Package Store/page-cache 契约为新 mapping 建立 verified immutable page
共享，但不能追溯合并 boot object identity、改写 InitialLayoutSeal 或把共享 cache 变成新的
写入/commit 权威。

boot resident 页不能从 fresh backing 直接跳到最终 source。正式状态是
`Reserved -> Materializing -> Live`：`Materializing` 保存 exact backing operation 和最终
content/share policy，但此时不能 attach。HiveBase/content gateway 完成 zero/copy、page tail
zero、digest verify 和 write-window revoke 后，返回绑定 exact generation/source lease/
ResidentPage/MemoryObject/object-page/root-page 的一次性 `ResidentContentReceipt`；resident
authority 消费后才进入 `OwnedInitialized` 或 `VerifiedImmutable`。所以 SealedImage 可以把
最终目标固定为 `ReadBorrowed`，但不能先伪造 Private，也不能由普通调用点直接声明 backing
已经 VerifiedImmutable。

全代发布采用 prepared mapping、resident install 与 PTE token 的单一不可失败半段：resident
attachment 先于 leaf owner，PTE `V` 最后；一条 mapping 的全部页完成后 record 才从 Prepared
进入 Live，全部 mapping Live 后才 seal AddressSpace。任何 prepare failure 必须保证无 Live
record、无 attachment、无 PTE `V`，再按 journal 逆序撤销真实槽。详细 token/state/rollback
契约见 [`execution/startup-and-exit.md`](../execution/startup-and-exit.md) §2.18.5。

`BootMemoryHandoff` 是所有权转移，不是状态副本或审计 receipt。SYSTEM MM 先以
`BootWired` StartCommit 并进入 `StartedNotReady`，再用仅存在于其 sealed initial handle
table 的 one-shot handoff object 提交导入。该 object 在 StartCommit 前只固定 exact
`(generation, MM role/Process generation, prepared lifecycle epoch, InitialHandleTable snapshot,
materialization registry snapshot digest)`；成功 StartCommit 产生真实 `StartFact` 后，kernel 才在
同一 mutation gate 将它 armed 到 exact `start_commit_sequence`。禁止 assembler、PM、MM 或
materializer 预留、预测、自报该全局 sequence，也禁止把一个 unarmed object 当成可导入权威。

SYSTEM MM 先在自身私有、尚未发布的 staging registry 中准备 import 并取得
typed prepared receipt；kernel不直接修改该用户态staging。window close与scrub是同一授权操作的
安全前置阶段；它们完成后，handoff consumption与MM Ready必须在同一个最终kernel mutation gate中
以该receipt为前置条件提交：

```text
MM StartedNotReady
  -> handoff preflight
       # exact armed object/process/generation/StartFact sequence
       # registry/layout/resident digest and namespace high-water
       # MM import capacity and no prior imported generation
  -> MM prepares private import, still not discoverable as Ready
  -> effect-free whole-window close prepare
  -> close every temporary PTE and complete every exact fence
  -> Closing (PTE/fence已整窗关闭；MM remains not Ready; window cannot reopen)
  -> HiveBase scrub/revoke each exact backing operation (exact-idempotent retry)
  -> each page: preflight exact scrub + retirement + closed-page facts, then recycle that page
  -> Closed only after all pages are Recycled
  -> final infallible Ready commit
       1. MM registry becomes sole owner of exact imported registry state
       2. BootRootMaterializer state -> Transferred/Retired
       3. handoff permit -> Consumed
       4. MemoryControl Prepared -> Active with exact registry/StartFact/control epoch
       5. BootGeneration records handoff + control digests/sequence
       6. publish MM Ready
```

import stream 数据面是 handoff-owned、bounded、sealed、`RO+NX` 的 temporary import window。materializer
在 MM `InitialLayoutSeal` 前把 canonical substrate bytes 写入专用 boot transport backing，完成 tail-zero 与整窗 seal，再由
同一 boot layout/PTE/resident mechanism 把它只映射进 exact MM AddressSpace。GVA 由 boot layout 选择，
调用方不能提交地址；pre-seal binding 固定 generation/bundle/source epoch、exact MM role/AddressSpace、
schema、byte count、transfer digest 与每页 transport identity。handoff object generation、完整`StartFact`、
InitialHandleTable snapshot和registry digest在StartCommit auxiliary gate中追加绑定，绝不能被预猜进已seal
bytes。它不是普通 Buffer/MemoryObject，不可 Duplicate/Restrict/transfer/DMA，也不进入将被
导入的 MemoryObject/MappingRecord/VirtualLayoutRegistry 语义集合，避免 stream 描述自身；但其 backing、
PTE、resident attachment 和 fence obligation 必须进入 boot teardown 的机械 journal。
`InitialLayoutSeal v5`把layout window与transport window range/mapping generation/schema/transfer digest/source seal作为独立transport
projection纳入摘要，但canonical import stream显式排除该projection、完整InitialLayoutSeal及所有晚形成
执行事实；这样既能审计真实PTE，又不会让stream递归描述自身或预言StartCommit sequence。
MM在window关闭前只允许在decision hart运行，scheduler不得把该AddressSpace发布到其它hart；因此Ready
composite在清PTE后只需完成exact resident-hart fence。若未来放宽该限制，必须先引入resident hart集合
与remote ACK，不能把local fence冒充全机closure。

`ScrubbedResidentReceipt`表示擦除已经发生，绝不能在PTE仍可读时预取。Ready composite先为整窗所有页
effect-free准备unmap/retire token；任一失败全部abort回`Armed`。提交后整窗PTE和translation先永久关闭，
authority进入既有`Closing`（即window closed、awaiting scrub），此时MM仍为StartedNotReady且不能重开window。
HiveBase随后按exact `(ResidentPageId generation, backing operation)` scrub/revoke；失败保留原`Closing`进度并允许
exact-idempotent重试。每页将scrub receipt与原retirement及closed-page fact联合预检，成功即消费该页attachment
并推进其generation；尚未成功的页继续持有原token，已回收页不重发请求。全部页`Recycled`后window才`Closed`，
随后才能进入最终不可失败的registry/handoff/Ready提交。仅有scrub receipt或仅有PTE closure fact都不能
回收backing。

`BootMemoryHandoff::ImportWindowDescribe(1)` 是唯一数据面 operation：Blocking、零 inline、零
descriptor、零 attachment、零 deadline，成功返回 `(window_gva, exact_byte_count, schema_revision)`。
每次调用从当前执行 Process 的 sealed initial table 和 kernel-owned `StartFact` 解析 exact Armed
handoff并重查 window binding；完全相同的调用等值返回同一描述。不存在 cursor、per-chunk receipt、
普通 user pointer 输入或 `SnapshotRead`。MM 直接顺序读取这段 RO mapping，以有界 parser 和少量
BootWired scratch 校验 header/records/digest，并构造自己的最终 private candidate registry；不再为
serialized maximum 固定预留整份 286,736-byte `.bss`。

canonical stream 由 explicit little-endian `u64` header/root/object/page/bulk-profile records 构成，record ordinal
分别按 root index、object slot、resident journal index 递增。它覆盖 actual namespace high-water、
pre-seal root role/AddressSpace/semantic placement、MemoryObject/MappingRecord 与 resident/content/policy/
seal/accounting facts；完整InitialLayoutSeal、StartFact、InitialHandleTable与handoff identity属于late-bound
authority fact，不进入bytes。所有 reserved/padding 必须为零。`transfer_digest` 对除其自身字段外的全部 words
做域分离 BLAKE3-256。stream 只给 generation-qualified locator，不给 GPA/HPA/PTE pointer/backing/
rollback authority；也不含尚未发生的 ready-contract/import-operation digest。

storage revision由构建profile唯一选定：C3为`SOSMMI5\0`/revision 5，当前C4为`SOSMMI6\0`/revision 6；
每个parser只接受本构建的revision，不运行时协商或回退到另一版本。C3 header/root payload分别为24/16 words；
C4为38/19 words，其中header words 24–37编码14-word memory policy，root新增virtual/preserve/resident三项limits。
每条record先放`(tag, ordinal, payload_words)`三个words，object/page/bulk-profile payload在两版中均固定为
52/24/16 words。header依次绑定logical word count、actual root/object/resident/bulk-profile count、BootGeneration、
source lease epoch、bundle digest、object slot next/high-water、next MappingId、next SecurityScopeId、registry
digest与transfer digest；words 22–23必须为零。root payload绑定canonical root index/role、exact AddressSpace、
layout generation、唯一LayoutWindow、semantic placement digest、SecurityScope、连续object slot range与object-set digest。object payload同时编码
materializer的MemoryObject记录与lifecycle已接受的MappingRecord：generation/root/mapping identity、object与
mapping generation、workspace/scope/ChargeOwner、kind/share/RWX、page/range/alignment/guards、zero或root-image
source，以及MappingRecord的binding/population/content-seal/AddressSpace。v5/v6在object payload word 46
编码`MemorySecurityClass`（整个`u64`只能为`0=Ordinary`或`1=SystemSecret`，高56位必须为零），words
47–51仍必须为零；v4的46–51全零解释不保留。page payload不重复class：decoder必须用其exact
root/mapping locator经registry唯一的mapping-to-object binding查回已经校验的object word 46；不存在caller或
page record可重复提交的第二份object id。这里的时序不可反转：materializer先从已认证RootImagePlan经
MappingObjectBinding/MemoryObject取得class，并在首次mint时以ResidentPageHandle v2封存既有resident claim；
stream writer随后才把同一class写入object record，并让page record引用已经存在的resident。SYSTEM MM decoder
只为自己的private Candidate从object record派生page class；Ready/import composite再由kernel逐页把Candidate、
object/page locator与现有ResidentPageAuthority claim全等核对，绝不mint或改写resident authority。查找失败
或class不一致即拒绝，这不是省略resident claim。page payload绑定root/mapping/page ordinal、GVA、boot
resident identity、ResidentPageId、backing/content operation、
content digest、source/seal epoch及zero/copy-private/copy-sealed policy；word 23保留且必须为零。所有packed
identity均为`low32=slot/index, high32=generation/index`的字段特定解释，不能把一个packed word跨字段复用。
bulk-profile payload按`(owner root, profile key)`排序，保存语义门已经接受的owner mapping/profile/mode/budget、
exact Endpoint client target slot、由同一InitialHandlePlan派生的provider root，以及双方exact
MemoryObject/AddressSpace/layout generation/LayoutWindow；target slot不得被record ordinal替代；
每条记录还绑定该owner root完整policy-set digest。它只是generation-qualified projection，不是Buffer、mapping或
Endpoint capability；SYSTEM MM和kernel仍须在op6短事务中重查live对象及Endpoint generation。

closed-world codec的C3 profile是16 roots、128 objects、1024 resident page records和128 bulk-profile records，
序列化上限按schema公式`24 + 16*(3+16) + 128*(3+52) + 1024*(3+24) + 128*(3+16)`
得到37,448 words / 299,584 bytes。主线C4 resident record ceiling为3584，header/root长度为38/19，
对应`38 + 16*(3+19) + 128*(3+52) + 3584*(3+24) + 128*(3+16)`
=106,630 words / 853,040 bytes。Native18 M1候选仅将该record ceiling改为4096，
得到120,454 words / 963,632 bytes；实际派生数组、物理布局与producer须同源重新验证。这是SYSTEM MM package可解析的codec ceiling，不是Native ABI或已承诺的同时live页数。
主线C4物理resident arena为3584页，Native18 M1候选为4096页；VM leaf attachment ceiling均为4096；两者分别约束物理页和映射叶，不能互相代替。
BootGeneration admission还必须以本代actual counts计算exact stream bytes及向上取整的transport页数，
令semantic与transport合计满足本代物理resident及独立leaf峰值。尾页exact bytes之后必须全零。
kernel writer与MM parser都使用shared authority-free verifier及本构建选定的v5/v6 transfer-digest domain，
禁止各自维护第二份字段解释。

实现状态机把stream construction与late commit明确分开。materializer在`PagesPublished`后同步重算
registry/root/object/page事实，以有界cursor逐页申请transport resident、绑定Building AddressSpace的RO+NX
leaf、写canonical bytes和tail-zero、最后取得whole-window seal receipt；它不把borrowed encoder view交给
gateway长期保存。若backing receipt不匹配，receipt原样交回trusted gateway；若VM bind暂时失败，journal
保留已经取得的backing并只重试exact leaf。terminal rollback可以从Reserved、Materializing、
VmBoundMaterializing、PagesLive或Sealed继续：先撤销唯一non-live tail，再关闭live prefix PTE并完成fence，
最后凭exact scrub receipt推进resident generation。进入InitialLayoutSeal以后走sealed close gate；两条路径
最终都只能单调到Closed，不能重建可读window。

这里的 `typed prepared receipt` 不进入 Native ABI，也不占用新的 `HandleType`。kernel 只定义
私有 `BootMemoryImportGateway` 契约；具体 MM adapter 以自身不可复制的关联 receipt 保存已经完成
的 staging operation。真实 gateway 不负责跨地址空间写 MM 内存；它在 Ready composite 的最后可失败
点核对 exact trusted MM identity、同一 transfer stream、ready contract 与 authority-derived import
operation，并返回 kernel-local move-only commit plan。gateway 不获得 materializer journal、page/PTE
token、裸物理地址选择权或第二份 kernel registry；MM 返回一个相同 digest 不能替代 kernel 逐项重算。

这里的“MM adapter”不是一段能够从 kernel 取得 `&mut C3MmBootRegistry` 的跨地址空间调用。Candidate
必须在 SYSTEM MM 自己的最终 BootWired 内存中先完整封存；随后由 exact current MM 发出的
`BootRootReady` 本身构成可信、不可转交的 Candidate 声明。kernel-private adapter只把该声明与
kernel 已重算的 StartFact/handoff/table/registry/transfer/import-operation/ready-contract事实绑定成
move-only plan；`commit_import`表示所有权事实在线性化点转给该 MM Process，不写用户页，也不保留
Candidate bytes或对象索引的镜像。SYSTEM MM 属于 trusted/fail-stop TCB，因此 compromised MM 虚假声明
按服务失效处理，而不是为此引入跨地址空间 introspection、共享 Rust 对象或可伪造的序列化 receipt。

import operation digest 由 handoff authority 对 exact Armed object、MM Process/lifecycle epoch、
InitialHandleTable snapshot、真实 StartCommit sequence、registry/transfer digest 与 ready contract
做域分离派生。SYSTEM MM 把它作为私有 staging 的唯一幂等键，但不能选择或修改它。kernel 在
调用 gateway 前已经完成 handoff 与 generation-ledger 的所有可失败 preflight；因此
`prepare_import` 不接收 caller pointer/通用 Buffer，也不声称证明另一地址空间内某个 Rust container
的内部正确性；SYSTEM MM 的信任模型是 trusted/fail-stop。成功之后，`commit_import`、materializer retirement、handoff consume、ledger fact
记录和 Ready publish 必须全部不可失败。若 gateway 无法保证“失败无残留、成功可不可失败提交”，
则该实现不能进入 production adapter。

materializer retirement 不是单独改一个 phase：MM 私有 registry commit 后，kernel 必须原地清除
materializer 中 object/mapping/layout/resident/accounting、initial-handle 与 lifecycle-draft 的全部
typed shadow view及其 initialized-prefix 计数，再把 phase 置为 Retired。该清除不释放或改写 VM
PTE、resident attachment、Live Process/Thread 或已发布 Endpoint；这些机制真值继续由各自 kernel
authority 管理。其目的只是保证 MM registry 不会和 kernel 中另一份可解释策略的副本并存。

`Retired` 清除 lifecycle-draft shadow 不会转移或取消尚未启动 root 的启动权：resident closure 时
已经由 BootGeneration ledger 持久固定 exact root lifecycle identity 与 InitialHandleTable snapshot，
后续只派生一次调用期 plan，lifecycle 仍以自身 slot 真值复核。Endpoint publication permit 与
machine-facet Prepared state 也仍由各自 producer authority 持有；materializer journal 只服务
构造/rollback，不能为了后续 root 启动而越过 MM handoff 继续存活。由此 MM 接管内存 registry 与
BootServiceSet 后续启动编排彼此正交，不形成第二个内存 owner。

v1 private registry 使用 MM BootWired 零页中的有界、原地 initialized prefix，而不是保留 window
slice、复制整份 serialized ceiling，或在栈上构造最大临时值。它保存 canonical header 的 generation、
source lease、bundle/registry/transfer digest 与 namespace high-water，并按 root/object/page canonical
ordinal 保存 shared verifier 已解码的 owned records；任何 record 都不得保存 window pointer、PTE/HPA/GPA
或 kernel rollback token。Candidate同时为每个root建立exact
`(AddressSpace identity, layout generation, LayoutWindow)`索引，并把该root的每条初始MappingRecord按
真实base/size/alignment/双guard导入同一`VirtualLayoutRegistry`；shared v3 verifier和MM重建都拒绝
alignment小于4KiB、非2次幂、base未满足声明对齐、越窗或重叠，不能把“producer本来不会生成”当作
验证条件。构造先一次性检查 actual count与所有per-root布局能否完整重建，随后才不可失败地填充三个
record前缀和layout索引并封存 Candidate；解析、容量、record提取或布局重建失败都保持Vacant，不能发布
半 registry。这个 Candidate 已是 MM 最终容器，只是尚未获得运行期 owner 身份；Ready联合提交成功后
只把其本地 phase 从 Candidate 推到 Active，不再复制或重排 records。

当前closed-world package给整代保留32个post-import runtime layout reservation槽；每个root的mechanism
storage按“最多8条初始mapping + 最坏情况下整代32条runtime reservation都落在同一AddressSpace”配置为
40条。32/40只是SYSTEM MM package、BootGeneration admission与kernel device projection ledger共同推进的
M1实现profile，不进入Native ABI，也不允许每个root各自消费32条：运行期分配必须经过整代唯一计数器。
当前实现已经完成generation-wide slot、代际reservation、Projecting/Reserved/ReleasePending、
abort/ack后回收与最近tombstone；direct caller/target authorization、严格request ledger、启动所需的
`DegradedNoEntropy` domain-separated placement以及现有待替换的串行DeviceLayout receive/reply adapter均已进入
private registry/artifact路径。adapter以Observe-first恢复Project结果，以Released-first释放，并实际驱动
`SnapshotControlBuffer -> MemoryControl -> Close(Buffer)`。尚未闭合的是BootGeneration对五槽initial table、
provider Endpoint及driver invocation policy的正式签名生产，approved entropy provider也是后续增强。现有kernel projection slot还必须在下一次
MemoryControl activation前证明旧epoch全终态并建立新的epoch-local namespace；在这个reset/handoff gate
完成前，不得声称同一kernel生命周期内的第二个MM activation可从generation 1安全重启。仅仅看见本地
容器有空槽或host test通过不构成生产授权。

任何 preflight/import 失败都保持 MM not Ready，并且 materializer、Armed handoff 与 sealed window
仍是原 owner。parse/build 尚未封存时必须先清空不完整前缀，再按有界预算与退避重新解析整个 immutable
import stream；Candidate 一旦完整封存，则不能仅因 `BootRootReady` 返回普通错误而销毁、换 digest 或
重新读取 window。当前 wire 不暴露 window 仍为 Armed 还是已经进入不可重开的
`Closing`，而后者发生 scrub/revoke 暂时失败时必须依赖同一 Candidate 等值重试。
因此 Ready 已开始后只重放同一 ready-contract call，直到 exact-idempotent success 或 authorized
generation teardown；丢失成功返回同样按原请求重试。失败报告只更新 `MMInitializationPending` 的 latest stage/status/digest diagnostics，不把 generation 置
Unhealthy，也不部分提交某个 object。MM 真正 D90 或 HiveBase 明确放弃本代时，terminal teardown
必须关闭 window、handoff 与 materializer journal后才可复用 backing。提交
点之后禁止 materializer 查询、分配、释放或重新导出任何对象；SYSTEM MM 接收
MemoryObject namespace 的 live slots、retired slots/代际 high-water、layout registry、resident
accounting 与 rollback 已关闭事实，后续 fault、非关键 mapping 激活和 D90 回收只由它推进。
已经发布的 immutable InitialLayoutSeal 仍是启动历史事实，handoff 不得改写。

MM 本地 `Candidate -> Active` marker 是成功 syscall 返回后的私有可用性 latch，不是 kernel Ready
权威的第二个提交点。Candidate 在调用前已经包含最终 owned records，但在本地 marker 变为 Active 前
不得处理普通 runtime memory request；被 kernel Ready 唤醒而提前到达的请求只能保持排队/重试。若成功
返回丢失，MM 保留同一 Candidate并以同一 ready-contract 重试。kernel outer Ready route必须先识别
已经 Committed 的 handoff：从 current MM live table 重取唯一 type-32/type-20 object，以当前完整
StartFact取得 Committed handoff和Active MemoryControl事实，再与ledger保存的双摘要及ready-contract
全等观察并返回同一成功；该路径产生零新 wake、不得重新进入Retired materializer、再次调用gateway或
重新打开/擦除window。不同digest、不同object generation或不同StartFact一律作为冲突拒绝。

StartCommit 与 handoff consume 是两个不同的线性化点：前者只把 object 从 Prepared 推到 Armed
并发布 `StartedNotReady`，后者才把 Armed 推到 Consumed/Committed 并发布 MM Ready。两者之间
materializer 仍是唯一 owner；MM 只有不可复制的导入权，尚未拥有 registry。若 MM 在 Armed 后
死亡，generation 必须进入 unhealthy 并经 D90/typed cleanup 终结 object，不能重新铸造同
sequence 的替代 object，也不能让 PM 或 kernel shadow registry 接管。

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
├── Stack MappingId + MappingEpoch
├── ReservedRange + InitialCommittedRange
├── GuardLow + GuardHigh
├── InitialSpOffset
├── MaximumGrowth
├── provisional LaunchOperationId
└── bound ProcessId + ThreadId + LifecycleEpoch?
```

`ThreadStackReservation` 是 stack `MappingRecord` 的动态 pager 状态，不再另铸一个
与 `MappingId` 平行的裸 `StackReservationId`。它的 exact identity 是
`(AddressSpaceId, Stack MappingId, MappingEpoch)`；mapping kind/population、reserved
range、frontier 与双侧 guard 都由同一记录及其 pager ledger 固定。这样
StartPrepare/StartCommit、fault growth 与 D90 指向同一个对象，不存在两个数字命名同一
段 GVA 后发生漂移的空间。

栈始终 RW+NX，上下 guard range 永久不可映射；初始 SP 在 ABI 对齐下增加随机偏移。
镜像/RootImagePlan 只能声明 stack mapping 与 `InitialSpTopOffset` 上界，SYSTEM MM 或
genesis sealer 的 machine policy 声明必须保留的 padding window，再从与该 AddressSpace
同一域分离 stream 中选择非零 16-byte-aligned padding。最终 exact `InitialSpOffset` 才进入
InitialThreadPlan/InitialLayoutSeal；镜像不能把 top offset 冒充最终 SP，sealer 也不能因
窗口放不下而把 padding 静默降为 0。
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

#### Native runtime heap 与 mimalloc page-local sharding（D122）

ScriptOS 借鉴 mimalloc 的对象不是 SYSTEM MM、内核页表或 HiveBase 物理帧分配器，而是
**每个 Native 进程中的 block allocator**。mimalloc 提供 page-local free-list sharding、
有界慢路径、remote free、first-class heap、延迟 purge 与安全加固方面的算法参考；
ScriptOS 必须把这些机制重新落在自己的 `MemoryObject`、commitment、resident page、
workspace quota 和 D90 生命周期上。禁止直接把 mimalloc 的 OS page provider 当作第二个
MM，也禁止让 runtime allocator 持有 GPA/HPA、PTE 或 `ResidentPageAuthority`。
[mimalloc upstream](https://github.com/microsoft/mimalloc) 及其论文/实现只是算法输入，
不是 ScriptOS 的规范依赖；二者冲突时以本手册的 authority 和事务边界为准。
“Native runtime heap”表示 Native allocator 契约：Native ELF 应用/服务直接使用它，WASM
engine 也可以把普通 host-side bookkeeping 放入该 heap；WASM guest 可见的 linear memory
仍使用自己独立的 `MemoryObject`、visible-size 与 commitment 状态机，不能伪装成 malloc arena。

分层对应关系固定为：

| runtime allocator 概念 | ScriptOS 落点 | 权威边界 |
|---|---|---|
| first-class heap | 进程内的一个 runtime heap 实例 | 只是用户态 runtime 元数据，不是 kernel object |
| arena/segment | 一个 anonymous `MemoryObject + MappingRecord` 的 reserved range | SYSTEM MM 决定 GVA、commitment 与回收策略 |
| allocator page | `AllocationPage`，当前 profile 为 32KiB | 纯 allocator 管理单元，不是 ABI page size |
| block | `AllocationPage` 内的 allocation slot | 只对所属进程可见，系统各层不跟踪单个 block |
| commit/decommit | SYSTEM MM commitment/resident 事务 | runtime 只能请求，不能自行发布可写页或归还 backing |
| purge | empty `AllocationPage` 的跨层 decommit | MM 决策；kernel、page authority、HiveBase 机械闭合 |
| heap destroy | D90 中整段 heap 的 bulk closure | 不逐 block 析构，也不以泄漏元数据阻塞进程回收 |

`AllocationPage` 的 32KiB 只是 M1 调优 profile：一页包含 8 个 4KiB VS page；一个默认
2MiB HiveBase extent 包含 64 个 `AllocationPage`、共 512 个 VS page。该数值不得写进
Native ABI、package manifest 或公共 IPC。后续只能依据 ScriptOS workload 的碎片率、
working set、fault 与 purge 数据修改 profile，不能为了追随 mimalloc 的上游常量而改变。
每个 `AllocationPage` 必须按自身大小对齐，且不能跨 `MemoryObject`/MappingRecord 边界；
这样 pointer-to-page 才能在 checked range 内 O(1) 解析，MM decommit 也不会误伤相邻对象。

##### runtime heap 内部模型

一个 `AllocationPage` 只能服务一个 size class。早期迁移原型在同一 64KiB page 混入多个
class，并用全 heap 的每-class free list 找块；这种布局不满足下列结构。实施证据与
MM 接线状态见 MEM-HEAP-1，不由原型决定长期模型：

```text
Process runtime heap
├── heap identity / policy / security scope
├── class queue[]
│   ├── available AllocationPage[]
│   ├── full AllocationPage[]
│   └── empty-retained AllocationPage[]
└── AllocationPage
    ├── one size class
    ├── allocation free list
    ├── local deferred-free list
    ├── atomic remote-free list
    ├── allocation bitmap + generation/cookie
    └── owner ThreadId + OwnerEpoch
```

分配热路径只检查当前 Thread 的当前 page 与有界数量的 class candidate，不允许扫描整个
heap。释放发生在 owner Thread 时进入 local list；其他 Thread 释放时只用原子 CAS 发布到
remote list，不夺取 page ownership。allocation cadence 定期合并 local/remote list、更新
page 状态并执行有界维护，不能把全部整理成本推到一次偶然分配上。frontend 是 per-Thread
而不是 per-hart：Thread 可以跨 hart 调度，heap 正确性不能依赖它永远回到同一个 hart。

Thread 退出时，进程内 runtime heap controller 以 `OwnerEpoch` 接管该 Thread 的 page，
drain remote free，再把 page 重新归属或进入 empty-retained；这里不新增全局 allocator
service，也不允许遗留一个脱离 Process 生命周期的 abandoned-page authority。Process D90
freeze 后先禁止 heap 扩张与新 fault，再由 SYSTEM MM 按整段 mapping 回收；不要求遍历仍被
应用视为 live 的 block，也不能因 allocator 元数据损坏而让 Process slot 永久无法 finalize。

每个进程可以有 default heap，并可为有明确 lifetime 的 operation/scratch/system workload
创建少量 first-class heap，以获得 bulk destroy 和局部性；不能把“每个库、每次调用都新建
heap”作为默认抽象。一个 heap 的内部身份必须绑定 exact：

```text
(ProcessId generation, LifecycleEpoch, WorkspaceId, ChargeOwner,
 PackageInstance, SecurityScope, MemoryObjectId, MappingEpoch, HeapPolicy)
```

这些字段只存在于 runtime/MM 的受信控制面，不为其新增公共 `HandleType`。slow path 通过
调用者已经持有的 MM Endpoint capability 发起，并引用已有的 exact
`MemoryObjectId + ObjectGeneration + MappingId + MappingEpoch`；这些数字只是 live-record
locator，每次都必须结合 kernel-sealed caller Process/lifecycle 由 MM 重查，不能单独成为
capability。不能因为 allocator 需要快速定位 page，就在 ABI 中增加一个可被应用转交或
伪造语义的 `HeapHandle`。

超过普通 `AllocationPage` 服务上限的大对象使用独立、page-aligned range，仍属于同一个
heap `MemoryObject + MappingRecord` reserved arena；它不能塞入某个 size-class page，也不能
靠不可切分 first-fit block 长期吞掉相邻空间。large range 必须独立记录 requested/
committed/resident 大小，支持两侧 guard policy，并经相同 MM decommit/D90 closure 回收。

##### 元数据、安全与错误边界

目标实现不依赖用户指针前方的可写 in-band header 来决定该指针属于哪个 heap/class。
对连续 reserved arena，先以 checked range 计算
`(pointer - arena_base) / AllocationPageSize`，再查 out-of-band page descriptor；descriptor
保存 size class、owner epoch、allocation bitmap、generation/cookie 和 free-list root。
只有完成 arena 范围、block 对齐、slot index、bitmap 与 generation/cookie 检查后，才能读取
任何可被用户 bytes 覆盖的内容。foreign pointer、interior pointer、未分配 slot 和重复 free
必须 fail closed；禁止像当前原型一样先解引用 `ptr - header_size` 再判断它是否属于 arena。
descriptor/slab 自身来自 heap 创建时预留并 commit 的 control region，或由不依赖本 heap 的
runtime control storage 提供；它不能为登记新 page 再递归调用同一个 allocator。

安全 profile 至少包含 per-heap/per-page cookie、free-list pointer encoding、reuse 顺序
随机化、empty-page quarantine，以及对 large/sampled allocation 的 guard page。allocation
bitmap 可以可靠捕获同一 generation 内的 immediate double free；没有硬件 memory tagging
时，不得宣称它能普遍解决“地址已被重新分配后的 stale pointer ABA”。ASLR 和随机 reuse
只是利用缓解，不替代 capability、W^X/NX、guard、代际 identity 或语言内存安全。

跨 `SecurityScope` 复用 anonymous backing 前必须经过完整 scrub/revoke。保存密钥、凭据或
长期 secret 的内存仍必须使用本手册定义的 `SecretBufferHandle` 路径；“使用 hardened
runtime heap”不把普通进程地址空间升级为 secret authority，也不允许 allocator 自报清零
receipt。

##### MM 慢路径与递归禁令

runtime heap 的慢路径语义只有四类：reserve heap range、commit heap range、decommit empty
heap range、release heap range。它们都必须经已有 MM Endpoint capability，并在 exact
`MemoryObjectId + ObjectGeneration + MappingId + MappingEpoch` 下走 SYSTEM MM 的 typed
operation；具体 IPC wire 可合并进既有 MM 协议，不由本节另立一组 HandleType。MM 管理 arena
与 4KiB object page，不管理 malloc block、free-list 或 size class；kernel 只执行 PTE/TLB/
resident attachment 机制，不保存 allocator 元数据。

慢路径 IPC 的请求、reply、恢复记录和错误返回必须使用固定大小 inline storage、调用栈或
预留 control buffer，不得依赖正在扩张的同一个 heap，否则 OOM/fault 路径会递归进入
allocator。reserve 只建立 `VirtualReserved`；commit 成功以前，runtime 不能把对应 bytes
返回为可写 allocation。commit 后的首次触碰可以由正常 pager 物化 resident backing，但已
返回成功的 Preserve commitment 必须遵守本节前述“后续合法 fault 不得返回普通 OOM”的
系统承诺。

SYSTEM MM 的 bootstrap heap 是唯一启动例外：其初始 arena 必须由 BootGeneration 作为
`BootWired` root layout 完整物化，保证 MM 发布 Ready 前不会因 allocator slow path 再调用
尚未存在的 MM pager。完成 `BootMemoryHandoff + Ready` 后，MM 可以通过正式 commitment/
resident gateway 扩张自己的 heap；不得永久保留另一套 kernel bootstrap allocator 权威。

以下内存不得套用这套 Native block allocator：

- `BootRootMaterializer` 的 fixed-capacity array、linear token 与 journal；
- kernel 的 Process/Thread/Handle/PTE/ResidentPage typed generational arena；
- HiveBase 的 HPA extent ledger；它可以借鉴 sharding/locality/coalescing，但不知道 size class；
- SYSTEM MM 的 MappingRecord interval/range index；
- WASM linear memory，它保持独立 `MemoryObject`、visible-size 与 commitment 事务；
- shared buffer、device 与 DMA memory，它们必须通过 typed handle/pin 生命周期回收。

##### empty page purge 与跨层回收

最后一个 block 被释放只证明 runtime 语义上的 `AllocationPage` empty，不自动证明 8 个
4KiB backing 可以安全归还。page 先进入 `EmptyRetained`；SYSTEM MM 根据压力、working-set
和 typed monotonic purge policy 决定继续保留还是启动 decommit。不能让每个 runtime 用
不受控 wall-clock timer 独立决定系统物理回收。

发起请求前，runtime 必须把 page 从 available/empty-retained queue 原子摘除，进入内部
`DecommitPending`，关闭当前 `OwnerEpoch` 的新 allocation/remote-free publication，并 drain
已经发布的 remote list。只要 bitmap 仍有 live slot、remote list 未闭合或 owner epoch 发生
竞争，page 就退回原队列而不调用 MM。MM reply 成功前 descriptor 与 range 都保持 quarantine，
不得把同一 GVA 分给另一 size class；晚到的旧 generation/owner-epoch free 只能被拒绝，不能
重新打开一个已经 decommit 的 page。

empty anonymous page 的 decommit 是独立事务，不等同于“MM 声称数据可以丢”：

```text
Resident/PreserveCommitted
  -> DecommitPrepared
  -> clear exact PTEs + all-hart TLB closure
  -> close resident/lifecycle attachments and pending fault operations
  -> scrub/revoke backing and consume exact receipt
  -> release commitment
  -> VirtualReserved
```

每次操作复用系统通用 `OperationId`，并在 MM recovery journal 中固定 caller Process/
lifecycle、MemoryObject/Mapping generation、exact aligned range、旧 commitment、resident page
集合与预期 descriptor generation。线性化点是：PTE/TLB/attachment 已闭合且 exact scrub
receipt 已消费后，MM 将 commitment release 与 MappingRecord page-state 发布为
`VirtualReserved` 的不可失败提交。提交点以前崩溃只能保留/恢复原 commitment 与 backing；
提交点以后不得重新安装旧 page identity 或恢复旧 bytes。reply/ACK 丢失以同一 OperationId
重查 committed result，重复请求 exact-idempotent，不允许用新 OperationId 猜测旧操作失败。

prepare 必须验证整个 `AllocationPage` 的 decommit 请求属于 exact Process/lifecycle/
MemoryObject/mapping，且不存在共享 attachment、DMA pin、device access、
prepared install/fault、生命周期外借和不可迁移依赖。任何验证或 closure 失败都保持原状态，
不能部分释放 commitment 或让 runtime 复用仍映射的 page。runtime 只提供“无 live block”的
进程内 bookkeeping 和 decommit 意图；SYSTEM MM 不把它当作跨主体安全证明，只允许 owner
损失自己 exact private anonymous range 的内容。MM 决定 retain/decommit；kernel 完成
PTE/TLB；`ResidentPageAuthority` 闭合 exact attachment；HiveBase 完成 backing
scrub/revoke 和物理回收。
HS v6 的 CacheResident 沿同一 journal/FrameLedger 保留真实 backing，不计 Preserve；
它要求与原 VirtualReserve 全对象 range 全等，且该对象无其它 live backing owner。
实际 Materialize 后才记 resident；Seal 在全部页已物化、所有 extent/leaf 预检通过后
撤销 G-stage 写权并 fence，再发布 Sealed。内容校验与执行授权仍属于 Package/Native
producer。Sealed 重放保持原权限、数据、lease 和费用，不能 Abort/ACK/Decommit；
Release 必须先闭合 SoS 的实际 PTE/TLB/install/借用，再由 HS 全范围撤销、scrub 与
归还 lease，最后结算 resident。该 backend 不自动产生普通 SealedObject/IPC 引用，
普通 Package source、MM 接线与 Guest 验收仍按原 C5 `.3a` 推进。
HS 私有 [WorkspaceMemoryGateway](../../interfaces/kernel-abi/workspace-memory-gateway-v6.0.md)
的 Decommit 使用新 OperationId 和 exact 页范围，允许跨原 Preserve source；Prepare 在原
journal 固定范围锁，Commit 须等 SoS 完成关闭后才清零并返还。源 owner 全部释放后成为
Released，部分剩余则保留原 request；新 Commit 可占用洞。Release 绑定原 Committed
operation 全部字段，只选择它仍拥有的页，先检查所有涉及 extent，再执行真实
G-stage/fence/scrub、归还空 extent 的原 lease，最后发布 Released。其它 range 的 resident
与 commitment 保留；VirtualReserve 的释放须等原对象所有 Preserve 终结。Released 是
原 journal 内的幂等终态，不能被迟到的 Commit/Materialize 复活。SoS 在自己的关闭证明
完成之前不得发送 Release。Native ABI11 op7 只向匿名 client 公开 Reserve/Preserve/Decommit
以及 Reserve-only 的 public Release；Preserve source Release 仍是 D90/HS 私有路径，
Released 观察不进入 Native op7。
当前 live 实现复用原 kernel runtime gate：关闭前已有 Pending/Delivered fault 就明确 Abort；
整段 PTE/TLB/attachment 关闭后先保存 CommitPending，再请求 HS Commit。后来的 fault 仍
保留在原 FaultWait，Install 受范围锁阻挡。未知结果只恢复原 Commit，不解锁或提前退款。
原 Preserve 的 discarded_pages 只记已完成释放，当前 source 页数加完成数必须等于原
page_count；D90 先恢复 Decommit，再释放源剩余页，Virtual 最后关闭。
显式CommitResident只在整段attachment/PTE闭合的canonical Committed后，向MM原子增加该range的
resident页数；Prepare保留原Preserve/resident demand额度，未知或部分安装不宣称整段成功。
原operation重放不二次计费，同一Preserve的authenticated Fault Installed（包括未知提交期间补齐单页）
不再另加resident。kernel原Decommit记录关闭的mapped attachment数，exact HS Committed后随
ABI10完成观察返回，MM在原记录中一次结算；HS已物化但尚未安装的页不能冒充该退款。
新Decommit仍须等待原未知Commit闭合，fault重试推进原pending事务并重查Virtual；未确认Decommit
在固定期限内恢复，不能以旧source安装或提前退款。§253（2026-09-13）的“anonymous client grants
和 HS 十一根 guard 关闭”是当时 checkpoint，不是当前状态。当前 C4 roster 只向 Package
与 assembler 授予匿名四类操作；kernel op7 从原 Active MemoryControl 重验 descriptor、grant
及本代 BootRoot target，HS 私有 gateway 由 stopped workspace/Frozen owner 执行。C4 phase
exit 已有独立出口验收。本轮 host journal/codec 复验及这些既有记录的边界见[证据分层](../../../openspec/changes/anonymous-current-evidence-reconciliation/evidence/20261005-current-evidence.md)。
普通进程授权、完整 allocator empty/drain、有界终态 ACK、真实 Native transport 与完整 H4
仍须按原任务验证；真实 all-hart TLB/fence、aperture 与物理 backing 回收也没有由 host 证据代签。
把仍在使用的 private block 错报为空只会使该 Process 后续访问
失效或得到重新物化的零页，绝不能释放其他 Process、shared object 或 device 的 backing。

完整回收链为：

```text
last block free
  -> AllocationPage EmptyRetained
  -> pressure/purge policy selects page
  -> MM DecommitPrepared
  -> 8 x 4KiB PTE + TLB + resident + scrub closure
  -> AllocationPage ReservedUncommitted
  -> all 64 AllocationPages in a 2MiB extent are uncommitted and unattached
  -> HiveBase returns/coalesces the extent
```

这条链必须让 `requested bytes`、`allocated block bytes`、`PreserveCommitted bytes`、
`Resident bytes` 与 HiveBase extent bytes 分账可观察。只有 runtime empty 而 resident 未下降，
不算 purge 成功；只有 resident 下降但 commitment 未按策略释放，也不算完整 decommit。

##### 验收与调优边界

size-class table、`AllocationPage` 大小、retention 数量、purge delay 和 large-object threshold
均是 profile，不是架构常量。替换现有原型前后必须使用相同 ScriptOS workload 对账：

- requested/allocated/committed/resident/extent bytes，以及 internal/external fragmentation；
- alloc/free p50、p99、p999，bounded slow path 次数和 remote-free ratio；
- empty purge 后真实 resident/extent 下降、quota shrink 与 D90 bulk closure；
- foreign/interior pointer、double free、stale pointer、encoded-list/metadata corruption；
- multi-hart 竞争、Thread 迁移/退出、OwnerEpoch takeover 与 remote-free drain；
- last-free/remote-free/decommit 竞争、重复 OperationId、reply 丢失与恢复对账；
- MM/HiveBase failure injection，证明没有 partial commitment、PTE 或 backing release；
- allocator slow path 在 OOM、fault、日志与 IPC 中无递归；
- cross-security-scope reuse 完成 scrub，bootstrap MM heap 在 Ready 前绝不 fault。

只满足 host allocator benchmark 不构成系统验收。必须同时证明 authority 分层、事务回滚、
压力回收和生命周期闭合；否则即使单次 malloc 更快，也不能替换生产 runtime heap。

### 2.19.5 backing 与 page cache 只有一个提交权威

“单一 page-cache 权威”不是新增一个全机万能 cache daemon，而是同一 backing page 不能被两个服务各自维护成可独立提交、可独立 dirty 的副本：

| Backing | 持久/内容权威 | resident cache 权威 | MM 的角色 |
|---|---|---|---|
| Anonymous | MM 持有的 MemoryObject；初期无外部 backing | MM | commitment、zero/COW、驻留、迁移、回收 |
| Package/derived sealed object | SYSTEM Package Store + persistent raw store | Package Store sealed cache | 持有 mapping ref、计费引用并请求映射，不复制成第二份 cache |
| FileRevision | VFS/lore provider 的 exact immutable revision | MM 的 file-backed VM clean-page cache | 分配 resident page、让 provider 定向 fill、安装/驱逐 |

Package Store 继续是 D67/D68 的全局 sealed cache 权威。它导出的 `SealedObjectHandle` 固定对象 hash、range、最大权限和 seal generation；MM 只增加/移除某个 MappingRecord 的引用。纯 PIC/无进程私有 relocation 的 RX/RO 页可以共享；GOT、TLS、匿名 BSS、private relocation 和 writeable data 必须是进程私有对象。WASM AOT/JIT cache 与 Native 预重定位页只有在 source object、runtime/loader、target、policy 和 exact dependency-closure digest 全部固定且 write 已撤销后，才能成为同类 sealed cache。`PackageRevision`只固定requirements，不能单独作为AOT、预重定位或NativeLoadPlan的cache key；同一revision在两个合法provider binding下必须得到两个derived cache entry。

任何 cache eviction 都必须先阻止新 mapping/fault ref，再等待已有 MappingRecord、InstallPrepared 和 TLB 可达性全部释放；“对象 bytes 仍在磁盘”不允许绕过引用闭合提前复用 resident frame。多个 workspace/NUMA 域可以为了隔离或局部性保留同一 immutable revision 的多个 clean replica，但它们共享同一个内容/commit 权威，不得各自变成可写分叉。package cache 的物理成本仍按 D75 计入 system pool，workspace 只显示自身 reference/logical size，不能因多 workspace 引用重复宣称拥有同一物理页。

FileRevision mapping 固定 revision，不跟随路径 head 变化。MM 取得空白 page handle 后，只把一个被限制到 exact `(FileObjectHandle, RevisionId, page_index, length)` 的 fill window 交给 provider；provider 不能写邻页、改 PTE 或选择另一个 revision。fill 完成后撤销 provider write、校验长度/摘要并 seal，之后才允许映射。VFS/lore 可以缓存目录、metadata、压缩 chunk 或对象块，但不能再维护一份与 VM page 独立 dirty/writeback 的同页副本。

第一阶段只支持 read-only file mapping。`PrivateCow` 写入会在 MM 中创建带 CopyOrigin 的匿名 Preserve overlay，源 revision 仍只读；文件本身的修改继续走 VFS/lore 事务并产生新 revision。共享可写 file mapping、脏页 writeback、截断竞态和持久 commit 顺序必须另立 ADR，不能先做一个类似 `MAP_SHARED` 的接口再让 MM/VFS 同时声称权威。

内容 hash 相同也不自动授权物理共享。跨 workspace 的 package/public sealed page 可以经 HiveBase 重封 handle 只读共享；`/safe`、DataGrant 文件、密钥、用户私有匿名页和其他秘密数据默认禁止基于内容去重后跨 security scope 合并，避免 page-fault/cache timing 和“是否存在相同内容”的侧信道。存储层去重也不能改变 D75 的逻辑计费和脱敏统计。

### 2.19.6 PagerBinding 与可信 FaultContext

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

普通进程的 binding 来自 assembler 锁定的 LaunchOperation；bootstrap/root 地址空间来自 immutable BootServiceSet。应用不能通过 syscall、payload、环境变量或文件替换自己的 pager。endpoint 使用既有 typed IPC 机制，但直接保存在内核 AddressSpace 对象中，不经过 PID、字符串服务名或运行期 registry lookup；M1 复用 MM 的 SystemMemory Endpoint，fault 作为内核专有的 typed receive 来源；普通 SystemMemory Invocation 继续按原策略处理，不能生成 FaultContext。只有当前 pager holder 可以消费 fault 的一次性 reply。

`FaultDispatchAuthority`必须随唯一`ProductionRuntimeAuthority`原地构造，但其reply capability key初始
为`Unarmed`。view/epoch registry不依赖秘密，因此BootWired roots可以先完成上述初始view与Thread owner登记；
这种BootWired Thread状态不可派发，fault只形成bootstrap invariant failure。ServicePager route、
exact Thread绑定、view mutation与确定性匿名事务也不依赖key；`dispatchable`只表示已有合法route，
实际fault捕获、FaultContext MAC和reply仍要求key已经由approved boot entropy一次性装载。
全零、退化布局seed、bundle可见字段、SYSTEM MM自报bytes、测试常量和第二次装载均拒绝。

`Unarmed`期间，已驻留或显式CommitResident范围可继续运行。显式CommitResident必须在原Ready MM、
MemoryControl和Preserve Committed journal权限下，逐页完成initialized backing、exact resident
attachment与RW/NX PTE发布及translation closure后才返回成功；未知结果保留原operation与容量，
部分安装只在exact replay中补齐，不能代签退款。已有pending fault的安装重放仍需原MAC认证与一次性
terminal提交，显式安装不消费FaultWait。未驻留页或reserved stack增长实际触发fault时，未arm捕获门
拒绝且不创建Pending/FaultContext，随后走原formal terminal/D90/HS闭包；不排队等待Entropy。
这里不承诺无熵下需求分页或任意普通应用可用。普通Start初始PTE/权限/SP校验及未来F3仍由原任务验收。

启动时不能先依赖尚未运行的 MM。PM、MM、bootstrap assembler 和 pager-critical provider 先以 BootServiceSet 的 `WiredOnly` root 形态启动：其 `InitialLayoutSeal` 保存的是 typed `InitialPagerMode::BootWired(BootGenerationId, RootRoleId)`，不是指向虚构 MM/endpoint 的普通 PagerBinding。所有启动期可能触达的 code、rodata、private data、TLS、页表、kernel stack 与带双侧 guard 的完整初始用户 stack 都已经安装并计入 boot-reserved resident ledger；PagerReady 之前出现任何额外 VU fault 都是 generation/bootstrap 不变量破坏，必须使该 root/generation unhealthy，不能把 fault 排队等待尚不存在的 MM。

原 MM Ready 事务提交后，root 的非关键 mapping 才能通过正式事务激活
`InitialPagerMode::ServicePager(PagerBinding)`；这一步产生新的 MappingEpoch/attachment，
不能回写初始 seal 假装它启动时已经有 pager。MM 自己的 fault/recovery 路径始终留在
Wired 闭包中。这样不需要增加“给 pager 再配一个 pager”的递归层，也不会给
BootServiceSet 引入第二套 fault dispatcher。

这里改变的是原 AddressSpace 的当前 fault route。原 view 数组中初始 seal 固定的连续
前缀仍属于 BootWired，initial digest/count、页 epoch 和 attachment 不变；运行期不能
撤销这些 view，也不能把这些页的 fault 投递给 MM。动态 view 继续使用同一数组的后续
槽位和同一个 epoch 分配器。D90 关闭整个 owner 时才释放启动前缀。无须增加第二张
每页 pager policy 表，也不能把当前 route 当成初始 layout 的历史事实。

首次激活必须在原 runtime mutation gate 内重验 Armed、当前 Published owner 的完整
Process/LifecycleEpoch/BootRoot origin、原初始 digest、唯一首 Thread、当前完整 view set
及 next epoch。D130 reservation、pending fault、冻结或任一身份漂移都阻止提交。
相同 binding 重放只观察已完成，不能切换到另一 binding；当前 route 进入原 current-view
摘要，激活前准备的动态 mutation/reclaim token 不能沿用。生产组合层还须从 immutable
BootServiceSet 和原 Ready MM 取得 exact endpoint、独立 PagerEpoch 与 fault reserve，
联合新动态 mapping 提交；仅通过 PagerBinding 的字段合法性检查不构成授权。

首次激活的外层组合从原 BootGenerationLedger 的 Active MemoryControl fact 取得 MM，
同时重验健康代、完整 MM/target StartFact、当前 lifecycle、MM 的原唯一 control 观察权、
canonical provider capability 及 Published Endpoint route。grant deadline/revocation、
provider、package/workspace、interface/revision/opset 都必须匹配。Prepared 只保存临时
事实，提交前重新读取原 owner，并比较两份能力、完整 route（含 publication epoch/policy
seal）和 fault plan；一般 IPC 队列、HandleTable、Ready 账本均不由激活修改。

MM 必须 Ready，目标可以尚未 Ready：Package 需要先使用动态内存完成包验证，之后才能
发布 Ready。目标仍必须已 StartCommit 且完整身份一致。M1 MM 只有一个 Thread，禁止其
自身 AddressSpace 绑定自身 pager；MM 的新页需求必须走独立的 Wired 准入，不能递归缺页。
首个 PagerEpoch 固定从本 BootGeneration 的 1 开始，是独立生命周期域，不由
MemoryControlEpoch 或 Endpoint publication epoch 转换。MM 死亡走本代 D90，不原位替换。

FaultBudgetPolicy 的 per-Thread 上限为 1，per-AS ceiling 为原全局已保留 Thread 槽容量。
所有 AS 共同使用这些原 FaultWait 槽，因此这不是为每个 AS 额外保留同等数量，也不借用
Endpoint 普通 FIFO 的容量或 Invocation 额度。实际捕获仍受每个 Thread 的单槽和原 AS
pending 计数约束。原初始 Wired 前缀不变。外层授权与正式 capture、typed receive/reply、
FaultBlocked、动态 mapping/VM 联合提交组合，不能把独立激活暴露为公开操作。


同一 MM Endpoint 的 ordinary request 与 fault 共享原 WaitSource 和单调 sequence，各自
只更新自己负责的 readiness 位。入队、直接接收和批量接收必须在同一 gate 内读取原
source，以 `(current & !owned_mask) | owned_level` 计算提交后的完整位图，再进入原
WaitCore event preview/commit。批量接收的 prefix narrowing 只计算 FIFO 位，完整聚合
推迟到联合 wait preflight，防止重新写回过期的 fault level。整个 source 的死亡仍由原
D90 DestroySource 处理；Device/Invocation 的整来源 ack 不用于共享 Endpoint。

WaitResult 返回完整 source 位图，sequence 变化即使没有命中 interests 也会唤醒。因此
开通 fault 时须同时修改 canonical MM 的双 interest 等待、Native 解码与 typed receive。
普通 Endpoint 不能仅凭 Receive/WaitReceive 权限请求 fault。fault level 必须从原槽中
当前可交付、未 delivered 的记录派生，不能直接使用 pending 计数：Frozen、PagerDead、
D130 reservation 和已接收记录仍可占 pending。捕获、接收及这些状态变化的原组合事务
负责刷新该位，不能通过第二个队列或常驻就绪缓存保存一份副本。

临时§246（2026-09-13）只记录当时共享 WaitSource 的 ordinary 更新：enqueue、direct receive
和 bounded receive 保留其它 readiness 位，fault 位尚未发布，MM 双 interest/typed fault wire
未接通且 KernelABIRevision 为7。这是该日期的历史 checkpoint。

当前 Native ABI 为 [v14.0](../../interfaces/kernel-abi/native-abi-v14.0.md)（exact `KernelABIRevision=14`），未改条款经 v13.0、v12.0 继承 v11.1，保留 v9.1 §6.1/§6.2 的一次性
FaultReply key；FaultReceive 使用 v11.1 的 envelope revision 2，并增加普通 SYSTEM exact owner。受限正式 boot-root 路径已有 SoS trap handler
和 MM 双 interest、独立 FaultReceive/FaultReply consumer；`fault.rs` 仍持有唯一 FaultWait/view
authority。当前源码接线与 host 证据见[FaultDispatch 逐项审计](../../../openspec/changes/poc-to-target-cutover/reviews/20261003-fault-dispatch.md)，
原 C4 phase exit 见[C4 出口复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。
这些证据不等于普通进程 admission、pager replacement、深并发或完整 PAGER-1 已验收；该审计没有执行真实
RISC-V trap/uaccess copy、RFENCE 或正式 HS transport。C4 出口记录也不因本段同步而变成 fault-specific
硬件验收。完整目标仍由原 PAGER-1/H3 与后续用户闭环门推进。


匿名 Reserve 的 view 准入与发布（临时§247）：HS Prepare 前，内核同时占用原 lifecycle
runtime reservation 和原 fault view 槽。view 的 `Prepared` 状态占区间、guard、槽位和
AS-local epoch，参与当前 view set 的 count/digest，却不进入 fault 查找、PTE 安装、公开
view 观察或普通 revoke。初始 BootWired 前缀和 seal 不变。不以空闲数量快照代替实际预留，
也不跨 HS exchange 持有 AS mutation token。

原 HS journal 确认 Reserve Committed 后，正式 op7 返回 live 成功之前重验当前 Ready MM、
canonical Endpoint、完整 target StartFact 和原区间/PTE holes，在同一 runtime gate 内
联合首次 pager 激活与 Prepared→Reserved。view epoch 沿用 Prepare 消耗的值。后续映射
复用相同 pager，不要求其它 mapping 的 pending fault 清空。已有 Reserved 的 exact replay
允许该映射后来安装合法 PTE；新 Preserve 必须看到这个 exact published Reserved view，
否则在 HS 与 resident/VM 容量操作之前拒绝。

HS 结果不确定时保留双方原槽；明确 Abort 或从未发送的 Prepare 才释放 Prepared view 和
runtime reservation，已经消耗的 view epoch 不回退。HS 已 Committed 而本地发布失败时，
原 journal 和槽位继续保留，重试重新完成发布，不重新扣账或退款。目标已 Frozen 或进入
TerminalRollback 时，成功观察只表示原 HS commitment 已确认；不发布 view、不恢复线程，
交给 H4 回收。该路径不要求已退出目标重新具备 live StartFact，也不凭保留记录绕过 D130。

Reserve/Preserve/Decommit 继续使用原 MemoryControl op7 wire；Decommit method tag 为 3，
15-word descriptor 不变，Committed 结果的 packed observation 携带实际退还的 mapped resident
页数。其 Native ABI11 定量边界见 [`native-abi-v11.1.md`](../../interfaces/kernel-abi/native-abi-v11.1.md)。逐 fault 运输使用 ABI11 的独立 Endpoint intrinsic。未知结果不退款。旧 Native ELF/trap revision 拒绝；同一 ABI11 generation 内仍须恢复原事务。
匿名请求的更高 authenticated request id 即使被拒绝，也会退休较低终态回复的重放保证；
这不改变 C3 device/bulk/query 序列。MM 的 `retire_requested` 可标记仍存活的 Committed
Reserve，但 GC 继续保留其布局、fault routing 与 live fact。失败 Release 恢复原 Reserve
的 fault routing，清理失败 wrapper 也不能复活原 Reserve 的旧回复；新 Release 只清除
自己回复的退休位。D90 MemoryControl 回收先确认终态 HS ACK，再确认全部原始 operation
slot 已清空；未知 ACK 保持退出门。运输和安装机制不授予匿名 client 操作，也不替代完整 commitment、H4 回收和整代资源门。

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

内核态自身的 instruction/load/store fault 永远不能伪装成用户 fault 发给 VU MM，否则 MM 可以借内核 bug 改内核映射。公共 syscall/IPC 也不应长期直接解引用 pageable user pointer；优先使用 inline 参数和 typed BufferHandle。少量明确列举的current-Process control snapshot或启动期copyin/copyout必须在显式、可恢复的user-access边界内校验，失败返回`InvalidUserBuffer`，不能把supervisor fault的PC交给pager继续执行。

实际 Native fault 传输采用 canonical MM Endpoint 的内核 intrinsic（ABI10）。
FaultReceive 与普通 Receive 分开，输出固定可信 FaultContext，24-byte MAC 回复能力保留
原 FaultWait 的 slot/generation，不加入普通 ReplyHandleTable。输出 body 先复制，revision
最后发布；失败不消费 delivered，不推进轮转，不丢失原 trap 事实。Ready/Endpoint 能力、
目标完整 lifecycle、FaultWait、current resident output 和 WaitSource 都在同一 gate 内预检。

FaultBlocked 是原 Thread 的独立状态，不能借 WaitCore WaitId 表示，也不新增 fault 队列。
trap 保存原 PC，联合捕获和 MM fault readiness 后才离开 Running；安装成功恢复 Ready，
重试原 PC。D90 必须认识 FaultBlocked 并冻结原槽，不把它当缺失线程或普通 Waiting。

首个 Native 安装动作 InstallAnonymous 只表达 MM 对原 committed Preserve 的兑现决定。
回复能力已经固定 exact target/page，MM 不再把 resident id、GPA 或 HS operation 放入 wire；
kernel 从原 MemoryControl journal 机械取得这些事实，消费 HS zero receipt 和原预留的
resident/VM 槽。此动作不提供 kernel placement、quota 或 backing-provider 策略。其它
materialization 类型必须有自己的完整授权链后再加入 wire，不能提前建立占位 variant。
Reject 表示 pager 自己的策略拒绝，与内核直接分类的违规事实区分；Fail/Cancel/Reject
进入原 generation-aware D90，不通过恢复同一 fault PC 制造循环。任何下层未知结果都不
构成退款；原承诺和已初始化 backing 保留供同一 fault 重试或原 D90/H4 回收。

C3、C4 的 MM 都等待普通请求与 fault 两个位，消费一份 fault 后让普通请求获得一次
接收机会。C3 对 fault 固定返回 Reject；C4 只为原 Committed Preserve 的 exact owner、
lifecycle、mapping 和页范围选择 InstallAnonymous，且必须为 NotPresent 的 Read/Write。
MM 只在内核确认 Installed 后增加原 resident 子账；准入上限仍以原 boot 页数加所有
未 Aborted 的承诺范围计算，不能在实际 resident 增加后把同一承诺再次加入需求。

每份 delivered fault 的安装重试共享一个固定 BootMonotonic 期限。超期、时钟 epoch
失配或确定的 backing 容量失败转换为同一 capability 的 BackingUnavailable，原承诺
不退款。Install 转 Fail 时仅开启一次固定终态期限；终态不能完成时 MM 走既有 fatal
整代关闭，不能不断刷新期限、永久持有 fault。PM fault 的 terminal 先冻结原 PM，再
消费 fault，当前 MM 切到 kernel idle；其 Thread 记录只留待整代 D90，不再回用户态。

### 2.19.7 fault 解析、回复能力与唯一安装点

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

MM 收到 FaultContext 后按完整目标身份、`AddressSpaceId + MappingId + GVA` 查原权威
MappingRecord，并验证 lifecycle 与对象身份。FaultContext 的 MappingEpoch 是内核 view 的
AS-local epoch，作为不透明值绑定并回显给 reply；MM 从自己的原 registry 取得 sealed
layout generation，用于现有 op7/HS 请求。两者是不同代际域，不能数值比较或互相转换：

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

`Reject` 中的 reason 仍受来源约束：`SupervisorFault` 与 `SpaceUnbound` 是内核
陷入/配置面盖章的事实，前者永不派发，后者也不得归罪于进程；SYSTEM MM 即使
持有合法 one-shot reply 也不能声明这两类 reason，内核必须以
`OperationDenied` 拒绝且保持 FaultWait pending。pager 只能返回进程侧可归因的
`MemoryViolationReason`；reply capability 证明“谁可回复”，不赋予伪造内核事实
的权限。

fault 不能成为 confused-deputy 通道。MM page-in 使用的是 MemoryObject 内已经固定、被收窄到 exact revision/range 的 backing handle，不根据 faulting process 提供的 path、hash、provider name 或 payload 临时打开文件。faulting origin 也不会继承 MM/Package Store 的 SYSTEM 权限；下游 I/O 只拿完成该对象页所需的 fill capability。

内核对 `InstallPage` 只做机械校验：reply 一次性且未过期；process/lifecycle/pager/mapping epoch 全匹配；page handle 的 workspace、MemoryObject/page index、security scope、share mode 和 generation 与 KernelMappingView 一致；页大小/对齐/范围无溢出；FinalPermissions 不超过 mapping/object ceiling；X 只来自 NativeLoadPlan/WASM code-generation policy 允许的 sealed executable object；永远禁止 W+X；普通 file/data/anonymous page 不能靠 MM 回复升级为 executable；MMIO/DMA 必须走 D72 DeviceHandle 路径，不能借 page fault 安装。

真正的安装线性化点仍在内核：

1. 为 FaultId 占用预留 recovery/oplog 槽并把页引用、计费 token 和 D90 lifecycle attachment gate 置为 `InstallPrepared`；
2. freeze 与 install 在同一个 `(ProcessId, LifecycleEpoch)` 门竞争。install 先赢则该页成为必须回收的 attachment；freeze 先赢则 reply 返回 `Cancelled/StaleEpoch`；
3. 在 address-space mutation lock 下写 PTE，执行本地/远端 TLB 同步；RX 页完成 I-cache 同步；
4. 将 fault record 改为 Installed，消费一次性 reply，再把线程放回 Ready；
5. 中途崩溃时根据 InstallPrepared、PTE、page ref 和 oplog 选择幂等完成或回滚，不能出现“PTE 已可访问但页没有 owner/charge”的状态。

重复 reply 返回 `AlreadyCompleted`，过期 reply 返回 `StaleEpoch`，不得第二次映射或释放页。所有 range/end/page-index 运算必须 checked，拒绝非 canonical Sv39 地址、零长度绕回、跨用户/内核边界和对齐溢出。

### 2.19.8 预授权快路径只是 MM 的批量回复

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

### 2.19.9 CoW、共享内存与撤销

`SharedRegionHandle`/`BufferHandle` 是对现有 MemoryObject 的受限引用，不增加 `Shared` backing type。共享语义沿用 D87：ReadBorrowed 可以多方只读；WriteTransferred 同时只有一个写 owner；ExplicitMutable 只允许 AssemblyRevision/Grant 明确声明的同信任域，跨信任域默认拒绝。跨 workspace handle 必须由 HiveBase/gateway 重封并建立目标 workspace 的 G-stage mapping，不能传递原 GPA/HPA/VA 数值。

MM-backed bulk Buffer 的转移目标不能到 invocation 到达时才临时求解。SYSTEM MM 在铸造 Buffer 时，
必须把 exact MemoryObject window 与 caller mapping、允许的 Endpoint publication、provider Process/
AddressSpace 和 provider 侧 VirtualLayoutReservation 一次绑定。一份 Buffer generation 只允许一个
exact provider binding；同一 MemoryObject window 若要授权给多个 provider，MM 必须分别铸造多个受限
Buffer view，且每份 view 都占真实 mapping/attachment/accounting 容量。调用时不得按服务名或“当前
最新版”动态命中。M1 不提供任意进程间转发：attachment 的实际 provider 若不等于已绑定 target，
即使 raw handle、HandleType 和 rights 都合法也拒绝。

SYSTEM MM 是 placement/accounting 权威，kernel 是 live PTE、HandleTable、Invocation 与 shootdown
提交权威。两者的分工不是让 IPC 同步回调 MM：MM 先把 transfer reservation 与唯一 access shape sealed 进
Buffer fact；之后 kernel 的 production IPC gate 只接受 Invocation-scoped `Borrow` 并机械执行已经批准的
`CallerOwned -> ReadBorrowed/WriteTransferred -> Returned` 变换。ReadBorrowed 先将 owner mapping
降为 RO，WriteTransferred 先撤销 owner user mapping；两者都必须在 provider handle/request 可见以前
完成 all-hart shootdown。返回顺序相反：先撤 provider mapping并shootdown，再恢复 owner mapping，最后
撤下 provider BorrowScope并解除owner冻结；通用`Move`不参与这条可逆事务。MM checkpoint/reconciliation必须保存 logical Buffer/window/binding 和
custody operation high-water，但不能保存可重放的 live handle 或假定 PTE 已提交。

kernel custody ledger 的可恢复相位固定为 `CallerOwned -> Prepared -> Published -> Returning ->
Restored -> CallerOwned`，cleanup 不能证明时从任一在途相位进入外部可见的 `Revoked`。`Prepared` 同时
占住一个不可见 kernel reference，保证 owner/provider handle 在故障路径关闭后 journal 仍存在；
`Restored` 表示 provider PTE 已撤销、owner PTE 已恢复，但 provider BorrowScope/owner冻结尚未提交，不能提前释放该
reference。所有 object generation、route、mapping generation、revocation、deadline 和容量校验必须在
PTE mutation 前完成；同一 outer mutation gate 随后提交 PTE/TLB closure，再无失败地翻转 ledger。
return 路径也先预检 journal，提交 mapping closure，最后才撤下BorrowScope、解除冻结并释放内部 reference。receipt
只能由 lifecycle/VM gate 在逐页核对与 exact-hart shootdown 后形成，不能由普通 kernel 调用点、wire
字段或 Buffer bytes 构造。

provider 正常 Reply 的host-testable mechanism已形成这一顺序的唯一联合入口：ReplyHandle/result staging/Invocation terminal先只读
prepare，provider-current execution fact再驱动mapping return，之后才撤request BorrowScope、关闭custody并
发布terminal readiness；production trap dispatcher仍未接线。普通Reply、Cancel、deadline scan、provider death和Receive错误清扫若反查到exact
Invocation仍绑定bulk generation，必须在首个effect前fail closed；不得由generic IPC替SYSTEM MM/lifecycle
代签mapping closure。owner-current Cancel与exact deadline的host-testable mechanism已使用同一return
primitive；deadline的`Quiescent`投影只在独占lifecycle/VM gate内构造，且由VM active-set零值与双mutation
slot复核/占用，不接受外部bool或hart mask。provider-death/D90现也复用这一primitive：D90先冻结provider
AddressSpace，Endpoint单调进入Closing，之后每个短事务最多归还一份Invocation的bulk mapping。
quiescent mapping return接受exact Live或Frozen AddressSpace，但仍要求两侧VM active set都为零；Current
投影绝不接受Frozen。这样多个bulk Invocation不会为了同时占同一provider mutation slot而死锁，也不需要
增加即时unmap旁路。最终IPC receipt只有在全部Invocation terminal、request BorrowScope为空、bulk journal
已回CallerOwned且Closing Endpoint的FIFO reference全部释放后才能形成。当前这是host-testable D90
mechanism；production dispatcher/timer driver、D90 coordinator与scheduler rendezvous尚未接线，generic
bulk入口继续fail closed；这不是允许后台异步补偿的过渡语义。

return 的 mapping 顺序不因终止原因改变。正常 Reply 由 provider-current trap 执行，caller cancel 可由
owner-current trap 执行，deadline/provider death/D90 只有在 owner/provider 两侧都 inactive 时才能从
kernel quiescent gate 执行；三者都复用同一 provider-unmap/resident-return/owner-restore composite。
SYSTEM MM、PM 或调用 payload不能自报 current side/hart 或 quiescent，也不能以“terminal 必须尽快清理”
为理由绕过 active/resident-hart 检查。SMP 下条件不满足时进入 scheduler rendezvous，不能在仍运行的
AddressSpace 背后顺序改 PTE。

grant epoch 不是 PTE revoke receipt。Buffer custody journal 已进入 `Published/Returning/Restored` 后，普通 Buffer
revocation 入口不得单独成功；它必须让 terminal/D90 composite 先进入 Closing，撤销 provider mapping并
完成 shootdown。只有 `CallerOwned` 或尚未产生 mapping effect 的 `Prepared` 可以独立推进 grant epoch；
Prepared 的旧 stamp 随后必须在 publication preflight 被拒绝并走 effect-free abort。

跨 workspace binding 仍必须经过 HiveBase 对目标 workspace 的 G-stage resource re-seal；M1 的 block/
package pager-critical data plane先限制在SYSTEM control workspace，同 workspace也不因此获得
SharedMutable。若 cleanup 无法证明旧 mapping/TLB/DMA observation 已关闭，window进入Revoked或
Quarantined并保留commitment，不能清零后直接复用给另一方。

这里的MM-backed Buffer与最多480 bytes的kernel immutable control snapshot严格分型。后者只由
`ProcessSelf::SnapshotControlBuffer`从当前进程已存在、已resident的可读mapping一次复制，用于构造
typed调用descriptor；它不持有MemoryObject window、不能共享写、不能DMA，也不会请求MM扩张或
page-in。因此MM Endpoint不需要先创建一个Buffer才能让调用方获得“第一个Buffer”，而大块、共享、
可写转移、pin和DMA仍只能由MM基于exact MemoryObject/MappingRecord铸造，不能把control arena扩大成
第二套数据面。

PrivateCow 写 fault 的顺序是：保持源页 RO → MM 为该 private anonymous overlay 取得 Preserve commitment 和 exclusive zeroed destination → 从 exact source generation 复制 → 绑定目标 `(MemoryObjectId,page_index)` → 安装 W、非 X 的私有页。并发写 fault 由 MM 对对象页串行化或比较 generation；失败的重复物化只释放自己未发布的 destination，不能覆盖赢家或双重扣账。源页在 copy 完成前不能被驱逐/复用。

共享 mapping 的撤销不是“把 handle 表里一项删掉”就完成：先递增 region/mapping epoch 并禁止新 attachment，再把相关 MappingRecord 置 Closing，停止或同步访问线程，清 PTE，完成所有 hart 的 TLB shootdown，等待内核/driver/DMA in-flight attachment receipt，最后才释放 page ref。撤销只能阻止后续访问，无法抹除对方此前已经复制到私有内存或持久化的数据；上层授权 UI 和协议不能承诺不可能的“收回已读内容”。

一个 mutable page 从一个 security scope 转移到另一个 scope 前必须在旧 mapping/TLB/DMA 引用全部结束后清零。跨 workspace extent 由 HiveBase scrub；同 workspace 跨进程的新匿名页由内核在首次安装前从 exclusive fresh handle 机械清零，不能相信普通进程或仅凭 MM payload 声称“已经清过”。共享 RO sealed page 无需清零，但 exact revision/seal 必须仍有效。

### 2.19.10 pager-critical 闭包、启动与 MM 恢复

`Wired` 与 `Pinned` 必须分开。Wired 表示 fault 路径运行期间绝不能缺席，但仍可在受控 quiesce+remap 后迁移；Pinned 表示物理位置不能变，通常用于 DMA。assembler/BootServiceSet 从真实 page-in 调用图计算 pager-critical dependency closure，至少包括：

- 内核页表、FaultWait、fault dispatch、TLB shootdown 和 emergency record；
- MM 的 handler、MappingRecord/commitment 索引、fault stack 和恢复入口；
- typed IPC 的 endpoint/continuation/reserved queue 与有界 priority donation；
- page-in 所需的 Package Store/VFS object provider、block driver、最小 metadata 和受控 fill/bounce buffer；
- 对这些组件执行恢复和审计所需的最小状态。

闭包中的核心代码、栈、页表、队列和 metadata 在允许普通 pageable process StartCommit 前必须已经验证并 Wired。构图时如果“为了 page-in A 必须先 fault B，而 B 的 page-in 又需要 A 的 pageable state”，assembly/boot validation 直接失败。MM 自己可以有 pageable 的诊断或非关键功能，但所有会在 fault/recovery 调用链触达的状态必须在闭包内；不能用“MM 有另一个线程”掩盖同一地址空间的缺页循环。

pager IPC 不与普通消息争最后一个动态对象：每个 Thread 的 FaultWait 已预留，pager endpoint 有独立有界 reserve，faulting thread 向 MM 进行有界 direct handoff/priority inheritance，CPU/IO/内存成本仍归因 OriginExecutionContext。攻击者最多占用自己已获准创建的 thread/fault slots；队列拥塞时 fault 留在内核 Thread 状态并等待 pager pull，不能丢失、伪装为成功或无限创建新 envelope。普通 workload 不能消费 pager/reclaim reserve。

捕获只返回可观察的 FaultId，不提前交出 reply capability。原 FaultWait 保存原始 PC、
page GVA、access/kind、mapping/epoch 和 origin，并记录是否已经接收；不用普通 Invocation
对象替代它，也不另建一份 fault payload 队列。pager pull 从未接收槽轮转选择，读取 exact
view 的 ChargeOwner。view 的 pending 引用禁止其被撤销，不能按当前发送者重新归因。
收到下一次请求前，已经接收但尚未完成的 fault 继续占原 FaultWait 与 AS pending 预算。

接收使用原 runtime gate 下的 prepare/recheck/commit。外层先认证 Ready pager、typed
Endpoint 与接收输出范围，准备相应 readiness；任一预检或复制失败，原 fault 保持未接收。
提交才设置 delivered 并推进轮转游标，不重建 fault、不增加 pending，也不立即终结它。
旧 prepare、错误 endpoint/pager/PagerEpoch、冻结、pager death、D130 reservation 或
mapping 漂移都不能提交。仅持有内核局部 preview 中的 handle 不能 Reply，必须已完成接收；
reply MAC 固定捕获时的 PagerEpoch，并与当前 route epoch 再核对。真正的 Install/Cancel
仍经过原一次性 terminal 事务，不能把“成功接收”解释为缺页已解决。

MM 作为 BootServiceSet root role 必须有一份独立的 wired replacement budget。MM 死亡后不能先“找 MM 给新 MM 分内存”：旧实例先被 freeze，现有 PTE 和 page refs 保留；PM 按 exact RootProcessSpec 启动预留 replacement，assembler/boot recovery 推进 PagerEpoch。故障期间：

1. 已 resident 页继续执行；
2. 旧 FaultPermit 随 PagerEpoch 默认失效；
3. 新 mapping/commitment/page-in/permission change 暂停；
4. pending FaultWait 保留，不改投未经授权的 pager；
5. pager 自身旧资源在新 MM 完成对账后，才由 recovery-only 固定路径回收。

MM 的 RAM replacement policy 不是权威。低频 MemoryObject/MappingRecord/commitment mutation 只有在受保护、有界的 recovery journal 记录事实后才返回成功；MM 周期性把逻辑 checkpoint 提交到 SYSTEM state store，内核只保留 checkpoint 之后的 bounded mutation/fault oplog。每页是否 resident 可由 KernelMappingView/PTE、page-handle refs、Package Store sealed ledger 和 HiveBase extent ledger 交叉重建，不要求每次普通 fault 同步写磁盘。

新 MM 的 reconciliation 输入只有：BootServiceSet/AssemblyRevision、最近 checkpoint、内核 mapping/fault/oplog snapshot、HiveBase commitment/extent ledger、Package Store sealed refs 和 D90 lifecycle facts。它先冻结新 mutation，按 OperationId/epoch 去重，分类 live/pending/orphan attachments，确认 charge 与引用闭合，再 CAS 发布新的 pager-ready epoch。任一 PTE 找不到 page owner、一个 page generation 同时出现冲突 owner、commitment 小于已发布 Preserve、或 journal 缺口无法解释时，workspace generation 进入 unhealthy/restart，不能猜测归属继续运行。若 SoS kernel 与 MM 状态一起丢失，当前架构不承诺保活恢复，按 D77/D81 重启整个 workspace generation。

SYSTEM MM 属于 TCB，本设计按 fail-stop/buggy 服务防御，不声称容忍 Byzantine MM。typed page/mapping scope、W^X、workspace G-stage 和一次性 reply 可以限制一个被攻陷 MM 跨 workspace、映射设备或重放旧页，但不能保证它在自己被授权管理的同一 security scope 内仍作出正确分配。检测到 MM 自相矛盾、审计违规或完整性失败时必须撤销 pager epoch并进入 recovery，不能让另一个普通服务投票决定哪份映射是真的。

### 2.19.11 failure 语义与对抗性不变量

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
| remote translation/I-cache ACK 缺失、超时或 route 不匹配 | mutation generation fail-stop；PTE backing、attachment、页表页、ASID 均不得释放或复用 |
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
- **伪造 shootdown target**：MM/PM/用户 payload 不能给出 host hart mask；内核从
  AddressSpace active/resident ledger 形成 virtual target，HiveBase 再按 exact workspace
  route 执行并 ACK。切出只清 active，不清 resident。
- **executable stale cache**：安装 X 或从 W 切到 X 后同步当前 resident/active target；
  inactive hart 首次/再次切入还要 fence.i，不能以 ASID/TLB 已新鲜推导 I-cache 新鲜。
- **fault storm**：一线程一 FaultWait、创建线程先扣额度、pager queue/reserve 有界、成本归因 origin；随机地址在 KernelMappingView 外直接拒绝。
- **低内存递归**：pager-critical closure 和 replacement budget 不得从普通池临时借用；reclaim 有界，耗尽升级 recovery。
- **隐私侧信道**：秘密页不做跨 security-scope memory dedup；普通 fault audit 不向用户暴露其他 workspace 的 PC/GVA/cache 命中或物理共享事实。
- **审计耗尽**：mapping/fault 安装使用预留 fixed-size oplog；安全必要记录无槽时 fail closed。正常页访问内容、用户文件 bytes 和完整寄存器不进入审计；高频成功记录可以批量 hash-chain，但不能静默消失。
- **硬件错误/hot-unplug**：DropAndReload 页从 exact backing 重建；Preserve 页只有在有 replica/swap backing 时可恢复，否则相应 process/workspace unhealthy；Pinned extent 不参与拔出。

### 2.19.12 当前 POC 的保留证据与迁移边界

当前 `service-mm` 的 8×2MiB bitmap、well-known pid 2、调用方 payload 传 VA、返回名为 HPA 的裸 GPA、`map_block(sender, va, gpa, perm)`、固定 owner 表，以及内核把 VU load/store page fault 直接转死亡，只证明“分配策略可以在用户态、PTE 操作可以留在内核、fault 可以转换成单进程死亡”。它没有实现 MemoryObject、4KiB VM、commitment、PagerBinding、typed page handle、page cache 或恢复事务。当前 cache/RAM disk/MMIO 对全部 VU 的共享 U=1 映射还直接违反 D72/D94–D98，必须视为验证期债务。

迁移顺序由依赖关系决定，不要求一次重写全部实现：

1. 先提供 4KiB VS PTE、AddressSpace/ASID generation、跨 hart shootdown 和 typed page/mapping primitive；保留 PT-1–PT-5 的 2MiB G-stage extent。
2. 建立 MemoryObject/MappingRecord、workspace commitment ledger 与 D90 attachment gate，淘汰公共裸 GPA/HPA ABI。
3. 把 SYSTEM MM 最小闭包以 `BootWired` 启动；MM Ready 后为允许动态分页的 mapping 安装正式 `ServicePager(PagerBinding)`，所有可解决 fault 先走逐 fault IPC。
4. 依次贯通 anonymous zero/stack growth、Package Store sealed page、read-only FileRevision page-in，再做 PrivateCow 与显式共享/撤销。
5. 完成 MM checkpoint/recovery journal、pager restart 对账和故障注入后，才允许把 page fault 从“实验机制”提升为 NORMAL 依赖。
6. 只有基准证明逐 fault IPC 成为主要瓶颈，才实现 FaultPermit/page reserve/oplog 快路径；优化不得改变前五步的安全与失败语义。

在全部迁移完成前，现有 2MiB block 路径可以继续承载 VERIFY，但新增 Native ELF/WASM 正式 loader、stack growth 或 file mapping 不得继续扩展它并宣称符合目标 ABI。


### Native backing 实现进度（2026-09-13，review §255）

原Heap现有reserved构造与单pending页范围转换。空页先退出分配队列，未知MM结果下保留
原metadata与commitment观察；exact结果才完成或撤销，remote必须先经原32项有界collection。
NativeHeap通过C4 MM客户端接Reserve/Commit/Decommit/Release，没有新增HeapHandle或物理账。
客户端接续bootstrap的request high water，未知请求不能被更高ID替代；每次poll最多一条
syscall，Snapshot/Invocation关闭前不交付terminal。Unavailable可能表示MM未Active，不能
解释成撤销；相关语义债务另列OpenSpec，未知范围不得重用。

实测控制区Page9304、Heap912、NativeHeap1128、client168 bytes；实际RV64编译探针深度
5872/65536，实际C4 MM仍20544/65536。真实MM host组合覆盖260轮与丢回复/ACK，八项mutation
均被实际测试拒绝。探针没有SYSTEM授权且未启动；真实Package consumer、wired控制区入账、
匿名grant/正式kernel路由与跨层all-hart/scrub证据仍未完成，原预算和十一根guard保持不变。


### Package Native heap 接入（2026-09-13，review §256）

Package不再把最大154532-byte catalog放在静态BSS。初始Thread读取独立CatalogBinding，
以其长度选择1..3个原allocator控制页；wired BSS仍持有控制区和NativeHeap，payload由
MM Reserve/Commit提供。接续raw window的request1，未知操作保留原ID。当时helper最多64次
单syscall poll；当前终局收束上限见下节（2026-10-09修订）。确定失败或预算耗尽走
ReadyFailed/D90，不把超时当撤销。VerifiedCatalog一直借用
精确分配的字节，服务终止前不decommit/free。

C4 MM roster只给Package匿名四类操作，Ready v5/grant5与初始client revision3、机器
两word范围policy及kernel精确句柄/标量回复路径对齐。其他新增root只持bulk操作，完整
C4启动接线尚未完成。真实Package ELF调用深度43792/65536，LOAD按页从62降到35；
六mapping与256KiB Thread栈不变。实际wired准入、跨层缺页/all-hart/scrub、GlobalAlloc与
H5/H6继续验证，不能把offline producer测试视为已运行或已授权的Package。

### Native heap helper 的终局收束上限（2026-10-09，D122 补充）

本节取代上节历史实现的“最多64次单syscall poll”总上限。每次 allocation 或
finish-pending helper 最多执行64次普通poll，每次poll至多一条syscall；预算用尽后，
只允许额外执行一次原Invocation Close。因此每次helper的syscall总上限是65，
不得把额外一次用于Clock、Snapshot、Start、Wait、Take或更高request ID。

额外Close的资格由原AnonymousMemory的owned pending状态共同确定：原request及
Invocation仍由本client持有，phase为Close，descriptor已经关闭，已缓存经规范解码和
request匹配的确定reply，且没有poison。诊断step/phase、裸ID或外部观察不能授予资格。
Pending、未知效果、未完成Take或poison均没有额外调用机会，沿原预算失败路径处理。

Close成功后才经原NativeHeap Completed路径完成exact backing finish/abort；
finish-pending必须匹配进入helper时的原request。Close失败立即返回原错误，保留
原request、句柄及backing quarantine，不重试、刷新deadline、重放或凭超时撤销。
allocation尾部只可从已committed storage分配，不得prepare或begin新的Commit；即使
Reserve已经完成，尚需Commit也返回预算失败。Ready前后原失败出口、映射与quota权威
均不由本修订改变；实际Native资源门及运行恢复分别验收。

### Package query 的固定 MM 期限（2026-10-09，有限客户端切片）

Ready后的完整Package range验证与临时对象Drop共用原allocator；在进入该区间前，
唯一AnonymousMemory stream于idle绑定收到的同一absolute end。每次Clock核相同epoch；
业务Snapshot/Start/Wait的期限取原attempt上限与outer end的较小值，不能通过重试或下一
Commit重获完整窗口。已开始原Invocation的Cancel/reap只沿原request收束，期限最多为
固定outer end加原reap grace；后续Clock不滚动延长该上限。到期/错epoch仍保留原pending
request、句柄和backing quarantine，不能据此确定回退或改用更高ID。完整read及其局部
对象清理返回后，仅idle可清除绑定；Ready前无query的None仍沿原machine bootstrap policy。

此切片仅固定期限。当前Package Reply USE-only、MM Own请求拒绝delegated，外层query
在end前取消对新MM Start的约束尚未接通；不能把deadline绑定或late Describe当作该取消
准入的完成证据。原charge owner、quota、wire和未知custody的fail-stop保持；取消接线及
真实Native容量回退由[query-memory-lifecycle](../../../openspec/changes/package-query-memory-lifecycle/tasks.md)
的开放项各自验收。

### Package query 的确定容量拒绝（2026-10-09，2.1 实施切片）

原 driven heap helper 保留实际 allocation/heap/kernel 原因、Provider exact request/status
及 progress limit；ReadyFailed 原数字摘要只作诊断。原 Package allocator 仅在 Ready、
query deadline binding 已激活、唯一 MM stream 无 pending 且 active heap 无 backing
change 时，将 allocation 的 Exhausted/BackingUnavailable 或已完成 CommitAnonymous 的
CapacityExceeded 返回 null。后者必须先完成规范 reply、原 Invocation Close，并按同一
range/action abort 原 backing change。Reserve/Decommit/Release、未知结果、未完成 Close、
phase/identity/layout 错误继续走原失败出口，不能根据 ResourceExhausted 状态号恢复。

共享 checker 的13处 query 可达 Vec growth 均先 fallible reserve；Allocation 沿原
Native load/content/profile 错误链映射为 query Capacity，原格式/表长 Capacity 仍是内容
拒绝。临时表继续原 Drop 清理，private staging、末次 Ref、late Describe 和最终 copy
区间保持原语义。没有第二 allocator/verifier/MM stream 或新的 charge owner。

实际 host46 共394项通过，6真实 fixture 逐实际增长的114次失败注入及后续 checker
重用通过；当前 producer26、Native13/kernel51/bootstrap/HS 静态门通过且上限未提高。
这些记录不表示实际 Native query GlobalAlloc/receive wrapper 已运行，也不完成 caller
Buffer、真实 terminal/rollback/句柄和同 provider 后续服务的2.2验收；1.2b取消准入及2.3
guest门继续开放，见[有限证据](../../../openspec/changes/package-query-memory-lifecycle/evidence/20261009-query-capacity-refusal.md)。


Package query 内的新匿名 MM Start 使用 Native ABI v14.0 的 `OWN_GUARD`：同一
absolute end 与该次 ReceivedInvocation 的本地 ReplyHandle 一并绑定到原唯一
AnonymousMemory stream。Reserve/Release 也携带32-byte不可变 descriptor；Commit/Decommit
保留48-byte range descriptor。MM业务 codec仍解释为 Own，charge owner、预算、depth0和
独立 trace不变。guard不消费Reply、不增加授权，不建立delegated parent。

内核在原 Start prepare 与最后可回退准入门复核 exact Reply generation、USE grant、
Pending query、已 received 的完整 provider身份和期限；最后准入门只取一次当前clock样本，
全部检查通过后存入原Prepared token，连续mutation gate内的commit复用它。
Cancel先终局则abort原未发布Invocation；Start先commit则按原MM journal/reap完成，
取消不撤销已提交effect。Query结束的Drop清理同样受guard约束，Bootstrap仍不绑定。

此准入片不声明取消恢复可用：guard拒绝后仍保留原pending/quarantine/fatal行为。
整个request从未Start的退休、owned descriptor Close、exact本地cleanup及随后服务，
由package-query-memory-lifecycle的1.2c另行处理；当前Invocation INVALID或单次拒Start
均不能证明整个request没有effect。

### Package query 未开始请求的退休（2026-10-10，D122 补充）

1.2c 在原唯一 Pending 保留整个 request 的 sticky Start 历史：执行成功形状或歧义在
handle解码前标记可能effect，并跨Invocation Close/重试保留。只有规范Kernel拒绝保留
未开始；不能凭INVALID或一次拒绝退休旧unknown。原heap先核guarded query exact
Commit/Decommit的request/reservation/range/action与sole BackingChange，再核未开始、
Clock/Snapshot/Start、无Invocation/reply/poison。owned snapshot Close规范成功后consume
原Pending并abort同一本地预备改动；Close失败保留原custody，不发Decommit/Release或
构造MM reply。high_water不回退，MM原序列接受更高authenticated ID并拒绝旧ID。

普通poll及清理时的snapshot Close失败保存DescriptorClose typed cause，query driver
立即返回，不因其DeadlineExceeded status误作query准入失败、再试Close或退休；bootstrap
None仍沿原bounded retry policy。malformed Close继续poison，不能猜测句柄已释放。

仅实际退休后的AlreadyCompleted/DeadlineExceeded保持原typed cause，经Ready、query
binding与MM/local quiescent点返回null；epoch、身份、协议及旧unknown仍fatal。allocation
最多64普通poll及一次确定终局Invocation Close或未开始snapshot Close，两者互斥，总
syscall上限65；finish-pending合同不扩大，历史64/65call证据不追认新清理路径。

quiescent query Drop仅调用原allocator dealloc，保留committed backing、commitment与
resident供后续query复用，不发新的Decommit。query外原empty-page维护继续。失败query
不Describe/copy caller Buffer，原Reply.Commit的AlreadyCompleted/DeadlineExceeded是
terminal而非provider死亡。实际Native同provider恢复及句柄收束仍由2.2/2.3验收。
