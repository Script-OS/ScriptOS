# 设备与资源服务

> 2026-09-09 当前阶段：D131 的 C3 七根已验收；C4 十一根无用户准备进入实施，
> 见[实施窗口](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
> 下文带日期的六根、未接线与不可达记录保留历史含义，不覆盖当前阶段结论。

> D131启动收集补充（2026-09-08）：block/rng在Ready前申请MMIO layout与DMA window时，
> 每个原MM request最多4次attempt（含首次），最多3次yield/retry。仍只重试既有Pending/
> Cancelled/deadline/ClockEpoch结果，request id与profile不变；每次沿用原有限window，
> 总次数不随重读Clock重置。耗尽以当前stage的ResourceExhausted/ReadyFailed终止root，
> 不代替未完成的设备/D90清理。两服务ReadyContract换v2并编码attempt ceiling；
> 运行期I/O deadline、未知副作用与精确journal恢复规则不变。

> 状态：**权威设备资源契约**。本章固定 D72/D87/D121 在 HiveBase、微内核、SYSTEM
> driver/resource service 与普通 workspace 之间的职责、DeviceHandle、MMIO/DMA
> 映射和撤销事务。IPC 通用 handle/Buffer 语义见
> [`kernel/ipc.md`](../kernel/ipc.md) §2.16，内存 pin/attachment 语义见
> [`memory-service.md`](memory-service.md)，实施顺序见
> [`openspec/changes/poc-to-target-cutover/plan.md`](../../../openspec/changes/poc-to-target-cutover/plan.md) DEV-1/DEV-2。

## 1. 正式安全不变量

1. 物理设备、MMIO window、interrupt source、DMA address domain 和设备复位能力的
   最终 owner 是 HiveBase。VS 内核只持有 HiveBase 已盖章 lease 的本地投影，不能扫描
   全局 MMIO 后自行认领设备。
2. 只有绑定到 exact live driver Process、WorkspaceGeneration、AddressSpace generation
   和 device lease epoch 的 `DeviceHandle` 才能请求 writable MMIO 或 DMA binding。
   普通应用、Credential/Entropy/Terminal/VFS/Package 服务只获得 driver 发布的 typed
   Endpoint/ByteSource/ByteSink/Buffer 接口，不获得 DeviceHandle。
3. 裸 HPA/GPA/IOVA/VA、virtio queue index、LBA 和文件路径都不是授权。地址只能在
   DeviceHandle 已通过校验、资源映射已经提交后作为该 mapping/binding 的执行数据返回
   给 exact driver；之后的每次 teardown 仍按 attachment id/epoch 核对，不能拿地址反查
   或复活授权。
4. MMIO 不能通过普通 pager `InstallPage`、File mapping 或 anonymous mapping 安装；
   必须走本章的 device mapping transaction。普通 VU 不存在全局 U=1 RW MMIO、整盘
   RAM disk 或共享 DMA window。
5. DMA page 必须 `Wired+Pinned` 并登记 exact device attachment。无 IOMMU 时，只有
   SYSTEM driver 自己的 ring/bounce page 可以直接 DMA；client Buffer 与 bounce 之间
   必须显式复制/所有权转换，普通 workspace page 不得直接交给设备。
6. driver death、lease revoke、reset、hot unplug 与 queue/source epoch 变化都会先阻止
   新操作，再终结旧完成。没有 quiesce/reset 与 DMA teardown receipt 时，page、I/O
   address、interrupt route、MMIO window 和 device slot 都不得复用；无法确认停止 DMA
   的设备进入 Quarantined，而不是乐观释放。

SYSTEM 身份本身不绕过这些规则。授权判断使用内核盖章 `SealedCaller`、本地
generational handle、HiveBase receipt 与当前 epoch，绝不相信调用 payload 中自报的
PID/UserId/WorkspaceId/package/device id。

## 2. 权威分层与唯一真值

| 层 | 拥有的真值 | 明确不拥有 |
|---|---|---|
| HiveBase | PhysicalDeviceId/generation、resource revision、WorkspaceResourceIdentity、MMIO/IRQ 实体、G-stage/IOMMU 或 no-IOMMU 隔离、PhysicalDeviceLease、硬件 quiesce/reset/teardown receipt | 内核 Process/AddressSpace 身份、driver 业务协议、LBA 调度、文件/包语义、client Buffer ownership |
| 微内核 | per-Process `DeviceHandle`、exact driver binding、MMIO/DMA attachment 账本、VS PTE/AS generation 联合门、handle revocation、driver death 与 D90 receipt gate | 枚举策略、块缓存、virtio descriptor 策略、熵健康判断、终端行规程 |
| SYSTEM resource/driver service | 设备类协议、queue credit、request/completion epoch、LBA/range 检查、bounce copy、错误恢复、向 client 发布窄接口 | 物理资源 owner、任意 HPA 映射、替 client 铸造内核身份 |
| 普通 client | 自己获得授权的 Endpoint/Buffer window 与 request id | DeviceHandle、MMIO、整盘、ring、DMA address、interrupt source |

设备协议不能塞进 VFS 来冒充授权；`/dev` 风格名称若以后提供，只能是 namespace
中的接口链接，解析结果仍是 typed Endpoint/handle。微内核也不解析 virtio block、
UART 或 RNG 的业务 descriptor；这些属于各 driver/resource service。

### 2.1 DTB resource inventory 与设备自描述

HiveBase 在 machine boot attempt 中只解析一次 DTB，形成与 RAM/hart 共用的平台资源
清单；boot-only block reader 可消费 `Discovered` resource 读取 raw boot bundle。bundle 不含
`BootGenerationId`：SoS 完成语义验证并铸造本地 opaque generation 后，才经 boot-private
handoff 把 exact generation/source/policy provenance 绑定为 `Bound`；全部 root resident、source
exact closure 与 authority/accounting 对账完成后才进入 `Frozen`。硬件事实从发现起不可变，
绑定不重解析 DTB；普通 driver、lease、PM handoff 和对 VU 发布 handle 只能消费 Frozen inventory。
完整平台契约见 [`platforms/qemu/index.md`](../../platforms/qemu/index.md)。
设备 authority 不再扫描固定 virtio aperture 或把扫描顺序当 PhysicalDeviceId。每个
enabled 节点先完成 bus address translation，再以 exact DTB node、compatible、MMIO
window、IRQ/interrupt parent 和 BootGeneration/resource revision 登记；随后 driver 才从
设备 config space 读取 device id/features/queue ceiling 等内部事实。

`reg` 的 exact byte window 是资源所有权边界，4KiB PTE 只是映射粒度。若窗口所在页与
另一 resource/security owner 相交，HiveBase 不得把该页直接 grant 给 driver；节点保持
HiveBaseOwned 并经窄 adapter 服务，或结构化返回 `MmioIsolationConflict`。禁止以页向外
取整暗中扩张 DeviceLease。

节点必须归为 `FirmwareOwned | HiveBaseOwned | DriverAvailable | Unsupported(reason) |
Failed(reason) | Disabled` 之一。M1 支持集中的 UART、全部 virtio-blk 和 virtio-rng 节点
若没有实际 driver/lease/data-plane 消费路径，启动或验收失败；未知 compatible 可以
结构化 Unsupported，但不能静默跳过。多个同类节点各有独立 generational resource
identity；不能用“找到了第一个 block device”代表全部资源已经纳管。

`virtio-mmio` transport 的 config `device_id == 0` 是“窗口已声明但未装设备”，不是解析
失败：节点/MMIO/IRQ 归为 `HiveBaseOwned(UnpopulatedTransport)`，不铸造 PhysicalDeviceId
也不启动 driver。device id 非零后才把 device class/config revision 绑定到该 exact node；
禁止因为 QEMU 常见有 8 个 transport 就恢复固定 8-slot 扫描。

D123 在这份清单之上增加的是 machine policy selection，不是第二份设备数据库：HiveBase
内嵌的 `BootMachinePolicy` 以 canonical resource digest 唯一匹配一个已发现 block resource，
再对账设备报告的 logical block size/capacity 与 exact protected ranges。零匹配、多匹配、
capacity/range mismatch 都使 boot attempt 失败；不得退回“第一个 block device”。boot reader
在 `Discovered` 阶段拥有该设备的排他 bootstrap lease；SoS 的本地 generation bind 只推进到
`Bound`。停止 queue/DMA、关闭 exact source、完成全部资源分类/账本对账并提交 `Frozen` 后，才可
PM handoff或向正式 driver授予 lease。

D124 进一步固定 production bootstrap transport 只接受 VirtIO MMIO `Version == 2`：必须提供
`VERSION_1 | BLK_SIZE | FLUSH`、不得是 RO，使用 queue 0 的 8-entry split ring，不协商 MQ、
packed ring、indirect descriptor或 event index。resource digest只绑定稳定的 DTB topology/MMIO/
interrupt事实；capacity、logical block size、offered features和 queue ceiling作为本次 config fact
另行核对。旧 Version=1 `GuestPageSize/QueuePFN` 实现不进入该 authority，也不存在运行时 fallback。
这里的 interrupt parent是解析后的 controller compatible/MMIO identity，不是可能随无关 DTB
节点变化的 raw phandle编号；parser-local NodeId同样不进入 machine policy selector。
PhysicalDevice authority 必须在第一次 status write前把 owner从 `Unleased`提交为
`BootstrapPrepared`；成功 negotiation/queue activation才进入 `BootstrapOwned`。这两个状态及
任何 reset不确定形成的 `BootstrapQuarantined` 都必须使普通 driver lease/remove返回 busy。
adapter对象被 drop或 inventory Frozen都不能隐式清 owner；只有 exact reset/request/DMA closure
回执才能进入 `Quiesced(source-open)`。该状态仍不放行通用`prepare_lease`：D123 seal必须move
quiesce receipt与exact source reservation；source closure在调用SoS前联合预检backing/device，
成功后以不可失败本地提交推进`Quiesced(source-closed)`。只有source-closed状态可进入普通driver
lease，防止绕过仍被SoS借用的启动源。
transport-local adapter意外Drop必须把 exact owner推进为`BootstrapQuarantined`；其中的
best-effort reset只能减少继续DMA的风险，不能释放queue/source reservation或充当closure receipt。
旧`abort_unissued`已删除，不作为Idle快捷路径保留。正式`BootstrapQuiescing` transaction先在唯一
physical owner记录中禁止新请求；Pending/Completed请求仍只能按原journal完成、复制和retire，随后
reset并确认`QueueReady == 0`，清空polling interrupt status，执行DMA closure barrier。physical
authority预检exact owner后，以冻结的PLIC binding关闭启动期锁存的pending：decision hart的
全局`sstatus.SIE`及整个S-context enable bank必须为零；设备ISR归零后，只临时启用该source，以非零priority
claim exact ID，在source仍enabled时complete，随后恢复disabled与原priority并复核pending/ISR归零。
不改threshold，不claim其他source；任一异常保留queue backing并quarantine。PLIC closure成功后关闭exact
queue reservation，最后才以resource/device revision/queue epoch/request high-water联合事实推进
`Quiesced`。线性化顺序固定为：transport在仍持有queue backing时生成closure proposal，physical
authority预检并冻结exact commit token，随后scrub/release queue，最后执行不可失败的owner commit；
禁止先释放backing再运行可能失败的owner核对。任一字段不符或未知interrupt status都只能留在
Quiescing/Quarantined。

bootstrap request engine固定为单 in-flight、非阻塞 journal，而不是第二套 scheduler：READ/WRITE
为 header+data+status三段，FLUSH为无data的 header+status两段。现代 split-ring即使不协商
event-index也必须按 `6+2q`/`6+8q`保留完整 available/used allocation。journal在发布
`avail.idx`和观察`used.idx`后分别执行DMA release/acquire barrier，并以 free-running 16-bit idx、
exact descriptor head、status、`used.len`和 queue reservation epoch对账。polling或 IRQ只决定何时
再次调用同一个 `poll_completion`，不得产生两套 completion authority。authority-free的checked
LBA/byte换算、固定`0 -> 1 -> 2`或`0 -> 2` direct descriptor plan和used-entry/status shape校验只在
`virtio-block-core`实现一次；modern MMIO reset、feature negotiation、split-queue activation与interrupt
closure则由block/rng共同消费唯一`virtio-mmio-core`。两个core都不保存request id、queue epoch、journal、
DMA ownership或任何capability。
HiveBase与未来Native driver分别在自己的authority层提交descriptor、执行fence并保留请求生命周期。

D123 policy reader 是该 journal 之上的唯一 protected READ producer。transport 的 production
入口不接受裸 LBA/block count，只接受由 exact machine policy生成的 typed plan；plan只能表示双
control page、双 canonical slot header，或 durable InFlight 已选择的 payload chunk。source
reservation同样只能消费已认证 header 所铸造的 move-only exact-length permit，不能由调用方传入
`usize`。payload末块的逻辑块对齐 tail只存在于private bounce/scratch，不能复制进source。真实性
事实必须绑定实际 reservation epoch，seal时与被move的reservation复核，避免“验证A、封存同长度B”。
这些都是 HiveBase 内部收窄，不新增ABI对象，也不向普通driver、VU或Package Store暴露protected
namespace。

同一个policy-bound boot I/O owner也承担protected control writer；不得为了写control page新建第二
adapter或queue。writer只消费authority固定的opposite inactive 4096-byte page，先取得exact WRITE
completion，再由该completion铸造同queue FLUSH authorization。只有FLUSH completion产生的typed
durability receipt可提交内存control state；WRITE完成、best-effort reset或caller回调成功均不够。
semantic write/flush阶段只持有typed ticket，不复制transport request journal。任一步不确定都保持
旧control authority并quarantine/保留physical owner，等待下次双页recovery，而不是开放裸
write/flush重试入口。

普通 block grant 的合法 LBA namespace 必须从设备 capacity 中排除 D123 的两个 control page
和 A/B slot；不能把完整 capacity 直接交给 VU 后只依赖 driver 自律。M1不向driver投影四段稀疏
range，而是由canonical machine manifest取所有protected range的最高end LBA，将此前整个prefix
（包括对齐gap）计作SYSTEM reserved，只导出其后的一个连续normal-data suffix。machine Device
publication policy把`normal_block_start_lba + logical_block_bytes`绑定进policy digest；BootGeneration
reservation核对后，内核只把这两个运行期事实保留在live Device record，Process StartCommit仍按原
事务释放其余boot reservation事实。

Device v1的`DescribeBlockNamespace=5`是这个投影的唯一Native读取路径：要求exact live Block
Device、绑定driver、Control right、零payload/descriptor和有限同epoch deadline，返回
`[physical_start_lba, logical_block_bytes, 0]`。它不返回capacity或physical lease，也不允许driver、
DTB外字段或磁盘内容重述range。driver在Ready前必须把block bytes与一次稳定VirtIO config相等核对，
证明`physical_capacity > start`，再以`physical_capacity-start`建立对外queue容量；每个Read/Write
先按normal容量验界，再checked-add start生成transport LBA，Flush不携带LBA。任何mismatch、溢出或
空suffix都使root Ready失败。

该约束防止普通block API误触protected prefix，但不把已经获准直接映射MMIO的恶意driver变成
沙箱：M1的immutable、机器策略授权SYSTEM block driver属于设备data-plane TCB。正式安全不变量仍是
只有被授权driver/resource service能够取得可写MMIO与块数据面；普通VU、raw-store和Package Store只
见到更窄Endpoint，不能取得DeviceHandle。运行期 protected boot mutation 是同一
physical-device state machine 上的罕见独占操作：停止新提交、quiesce/reset、
撤销 interrupt/DMA attachment、归还 exact lease，HiveBase 完成有界写+flush，再以新 operation
重新授予 driver。任何时刻最多一个 queue owner；protected operation 不新增 Native ABI
HandleType，也不向 Package Store暴露 LBA/key/control bytes。

## 3. DeviceHandle 对象与激活事务

Native ABI v5.1 固定 `Device` type tag 19；18 已保留给 `EnvView`。一个 DeviceHandle
解析到内核 Device authority 中的 `(slot, object_generation)`，live record 至少固定：

```text
DeviceBinding
  PhysicalDeviceId(slot, generation)
  HiveBaseDeviceLeaseId(slot, generation)
  lease_epoch
  resource_revision
  device_class
  isolation_mode = IommuDomain | NoIommuBounce
  hivebase_workspace = WorkspaceResourceIdentity(slot, generation)
  driver = exact Process ObjectRef
  driver_lifecycle_epoch
  os_workspace
  address_space generation
  interface_revision
  revocation_epoch
```

`DeviceHandle` 是 driver-local capability：允许同进程 Close/Restrict/Duplicate，但禁止
作为普通 Invocation request/result attachment 跨进程 Borrow/Move/Delegate/DelegateExact。resource
service 也不能先把 handle 交给 assembler 再让不确定的进程认领。

普通post-boot driver使用下面的resource-service activation。BootServiceSet中的boot-critical
block/virtio-rng driver不能使用这条路径：C3 root DAG里不存在一个可在它们之前安全运行、又另行持有
machine device policy的resource service；让driver先Ready再等待activation还会发布一个实际不可服务的
provider。它们改由当前 `SOSIHPL3 Device` intent声明symbolic需求，D125 machine profile独立批准exact
platform-resource digest/class/isolation/rights。source关闭前，现有DeviceAuthority只预留最终
`HandleType::Device`的exact object slot/generation，并把它作为`BootReserved`对象放入driver的
BootStaged table；该状态没有PhysicalDeviceId/lease/binding，不能执行任何设备操作，也不能retain。
table snapshot随后同时绑定到Device reservation与root materialization receipt。

source关闭且inventory Frozen后，唯一BootGeneration owner通过私有read-only gateway按resource digest
取得唯一`PhysicalDeviceResolution`，再在对应driver StartCommit中联合执行lease、同一Device slot的
`BootReserved -> Live`、D90标记和table publication，最后才发布Process/Thread。Device ObjectRef、grant与
sealed table snapshot全程不变；磁盘与driver都不能选择PhysicalDeviceId。任一gateway/local preflight失败均不得
发布Process、Device或半张table，ambiguous HS commit仍按同一operation id reconciliation。该例外复用
DeviceAuthority与gateway状态机，不创造第二类DeviceHandle、VU activation permit或固定MMIO旁路。
每个boot root最多声明一条Device publication，PM genesis与SYSTEM MM root均不得声明Device；需要多个
boot-critical physical device时必须拆成多个driver root，避免一个root把设备组合变成隐含的启动策略。
未发布reservation回滚时由typed producer release推进Device object generation；已经取得HS lease但尚未
完成本地原地激活的模糊结果必须保留operation/reservation进入reconciliation，不能把slot恢复成Vacant。

Boot producer不能通过generic object arena处理Device。materializer从authenticated intent和D125 profile
构造`BootDeviceReservationSpec`，DeviceAuthority铸造exact ObjectRef/revocation；table staging后再把
actual `HandleTableSnapshotId`反向绑定到reservation。此后所有Boot table rollback和PM child sweep都经
显式持有DeviceAuthority的`BootObjectRouter`路由，避免同一个type tag在不同authority中被误解析。resident
receipt中的device count来自实际producer object集合，必须与blueprint requirement全等，不能直接相信声明值。
reservation的source身份不是只有bundle digest/source epoch，还包括boot attempt、physical slot generation、
trust-policy epoch和Device interface id；这些字段在任何lease mutation前与ledger root plan的generation、
root index/role、driver/lifecycle、workspace、AddressSpace和table snapshot一起重查。

HS grant成功到Process publication之间允许存在一个可恢复的短窗口，但不允许把它解释成普通Live对象。
DeviceAuthority在Live record中暂存boot provenance：这一状态拒绝retain/release，generic table cleanup也必须
先发现它并停止。exact StartCommit retry读取相同reservation，确认Device已经原地Live后不再申请lease；随后
在不可失败本地半段先固定内核Process Live fact并置D90 device reclaim obligation，才清除boot provenance，
再提交Endpoint/machine facet/root ledger，production Process与Thread publication仍是最后可见点。也就是说，外部lease一旦可能存在，终止路径不能
抢先回收table；先完成同一operation的reconciliation和publication，之后才走普通D90 revoke/reclaim。
如果恢复时其他本地preflight已经失败，也保持同样的安全侧结果：保留owner并返回reconciliation required，
不能调用generic StartFailed cleanup。要把这种root真正终止，必须先增加并完成exact Device revoke闭包；
当前阶段选择保留资源而不是错误释放。

boot与post-boot activation必须共享同一个由本代持久resource-operation floor初始化的单调operation
命名空间，不能各自从1开始，也不能让root、driver或resource service提供operation id。boot composite
在第一次会改变HiveBase lease状态的调用之前，先把新铸造的operation与本次exact
`PhysicalDeviceResolution`一起绑定到`BootReserved` reservation；同值重试幂等，不同值或不同resolution
不能覆盖尚未闭合的尝试。read-only `ResolveResource`不形成lease，但只在新attempt尚未建立时用于选择
resolution；attempt一旦绑定，恢复必须使用保存的physical id/resource revision/class/isolation/interface，
不能用后来重新解析的结果改写旧operation的含义。

唯一counter归 `BootGenerationLedger` 模块签发的 `DeviceGatewayOperationAuthority` 所有，而不归
DeviceHandle、activation permit arena、MMIO adapter或MM pin authority所有。它只消费exact
`InventoryFrozenReceipt`中的inclusive floor且每代最多签发一次；activation permit arena只管理permit
slot/generation。取号本身没有副作用，也不授权gateway调用；每个事务必须先完成全部本地preflight，
再把号固化到自己的Prepared/reconciliation record，之后才可触碰HiveBase。发生重试时从record取回
同号，绝不再次mint。当前boot、post-start activation、MMIO map/unmap、DMA backing
pin/unpin、Device-domain DMA bind/unbind和per-Device revoke机制均已按这条边界接线。一个driver
持有多个Device时，每个physical lease各取一个不同operation；driver级D90 receipt只聚合终态，
不建立第二套序号。

gateway reconciliation不是一个永久关闭所有设备激活的全局bool，而是exact operation owner。若prepare/
commit后的完整grant读取或exact abort结果不确定，gateway与reservation同时保留同一operation；其他
operation零副作用拒绝，恢复任务只可用该operation重发幂等prepare/read/abort。恢复结果只有三类：

1. 同一operation与保存的resolution返回已经提交的完整grant：继续原StartCommit，不创建第二个lease
   或Device；
2. 同一operation仍处prepared：继续commit/read，或用exact lease+operation完成abort；
3. HiveBase返回`StalePermit`，且其协议语义证明该operation的exact abort已terminal、也不存在由新owner
   占有的live lease：两侧才可清除旧operation，之后从共同单调命名空间铸造新值重试。

普通shape/policy/resolution错误或已确认成功的abort都证明没有live lease，允许清除该attempt；
`ProviderDead`、无法解码lease identity、abort失败或任何歧义结果都不允许清除、回收reservation或推进
Device object generation。operation只是恢复关联键，不是capability；它既不授权设备使用，也不能代替
ObjectRef、grant、revocation或D90 reclaim obligation。

普通resource-service activation步骤为：

1. driver 由正常 StartCommit 启动，尚不能触碰设备并等待 activation；
2. resource service 根据 sealed package/assembly policy 选择 exact live driver，并向内核
   提交只含 PhysicalDeviceId/interface/rights ceiling 的一次性 activation permit；
3. 内核从当前 live `SealedCaller` 得到 Process、OS Workspace、lifecycle epoch 与
   AddressSpace generation；这些内核对象身份不能由 HiveBase 或调用 payload代签；
4. 内核自身通过只对 VS supervisor 开放的受信 gateway 请求物理 lease。HiveBase 从当前
   guest 上下文推导 `WorkspaceResourceIdentity`，返回只描述 physical device、lease、
   resource revision、isolation 与 window ceiling 的 `PhysicalDeviceLeaseGrant`，其中不含
   Process、UserId、package 或 AddressSpace；
5. 内核在一个 activation gate 中联结 activation permit、`SealedCaller`、当前
   AddressSpace 与 HiveBase grant，铸造 Device object，并安装首个 DeviceHandle；
6. handle 发布后，lifecycle 同时标记该 Process 需要 Device reclaim receipt；任何一步
   失败都不发布半个 handle，HiveBase lease 必须 abort/revoke。

activation permit 是内核私有、generational、one-shot 的 policy fact，不是
DeviceHandle，也不进入 Native ABI。它至少固定以下事实：

```text
ResourceServicePrincipal
  exact Process ObjectRef + lifecycle epoch
  package instance + OS workspace + StartCommit issuer
  device-policy revision
DriverPrincipal
  exact Process ObjectRef + lifecycle epoch
  OS workspace + AddressSpace generation
PhysicalDeviceId + interface revision
DeviceHandle GrantCeiling + revocation stamp
kernel-minted DeviceGatewayOperationId
```

permit 不得携带 lease id、HPA/GPA、MMIO address、IOVA、HandleTable slot 或调用方自报的
workspace。gateway operation id 由内核单调铸造，resource service 不能指定或重放。
Device interface revision 1 只接受本章定义的三个 rights bit，至少一个 bit 必须存在，
delegation depth 必须为零；same-process Restrict/Duplicate 仍可继续收窄，但普通 IPC
attachment 永远不能把 DeviceHandle 送出 driver Process。

只有已经通过 SYSTEM resource-service Endpoint policy 的可信内核 adapter 才能 seal
permit。seal 同时观察 resource service 和 driver 的 live StartCommit principal；普通
CapInvoke descriptor、Buffer 内容、环境变量或“由 Assembler 启动”这一单独事实都不足以
铸造 permit。resource service/driver 任一 lifecycle epoch、policy revision 或 revocation
epoch 漂移，prepared permit 都必须失效。

permit 状态单向推进：

```text
Vacant(generation)
  -- trusted policy seal --> Prepared(exact principals, policy, grant, gateway operation)
  -- generation exhausted --> Retired
Prepared
  -- activation commit --> Consumed(exact Device ObjectRef + driver-local RawHandle + lease epoch)
  -- policy/lifecycle terminal invalidation --> Aborted
Consumed / Aborted
  -- close observation --> Vacant(next generation) | Retired
```

重复消费同一 Consumed permit 返回原结果，不得再次申请物理 lease或签发第二个 handle；
伪造 slot/generation、换 driver、换 physical device 或换 resource service 都是 stale/denied。
close 只释放 permit 观察状态，不撤销已经成功激活的设备；设备撤销必须走第 7 节。

activation 的线性化顺序必须是：

1. 在独占 activation/lifecycle gate 内重查 permit、resource service 与 driver 的 live
   principal；
2. 无副作用预检 exact Device object slot、物理设备冲突、driver HandleTable slot、grant
   deadline/revocation 和 D90 标记能力；这一步失败不得调用 HiveBase；
3. 使用 permit 内 kernel-minted operation id 调用 authenticated gateway。Prepare/Commit
   重试必须返回同一 lease；响应含糊时先读 current lease fact，不能另起 operation；
4. gateway 返回完整且已校验的 grant 后，构造内核私有 `DeviceLeaseReceipt`。从这一点起
   本地只允许执行预检已经证明不会失败的提交：Device slot 发布、首个 driver-local
   handle 发布、`device_reclaim_required=true` 和 permit Consumed 必须位于同一 gate；
5. gateway 在 commit 后读取 header/window 失败时，必须用 exact lease+operation 取消这次
   尚未产生 G-stage/IOMMU attachment 的激活，或把 generation 标为 unhealthy 交给启动
   reconciliation；绝不能返回普通错误并留下无人持有的 live lease；
6. kernel 在 HS commit 后、本地 commit 前崩溃时，下一 BootGeneration 只能查询并撤销
   orphan lease。不能从旧 permit/grant bytes 重建 DeviceHandle。

这里的“原子”是跨层事务的可恢复原子性，不是假设 VS 与 HS 有共同内存事务。正常返回
路径在 HS commit 后没有本地可失败步骤；crash window 由 operation id 和 reconciliation
闭合。M1多hart调度接线必须用同一可睡眠的activation gate保持上述预检事实，不能在
跨层调用期间持有会阻断 HiveBase completion 的自旋锁。

这不是环境变量、启动参数或 well-known slot。BootServiceSet合并进StartCommit的专用路径仍必须
保留同一exact binding/receipt，并由signed intent、machine profile、Frozen inventory、exact
BootRoot StartFact和目标fresh HandleTable共同验证；不能把该路径泛化为普通InitialHandle staging的
宽松例外。

对象 generation 与 lease/revocation epoch 分工不同：generation 防 slot ABA；lease
epoch 区分物理资源重新分配；revocation epoch 使旧 grant 失效。三者都不回绕；任一
耗尽即退役对应对象/lease。

Device interface revision 1 的 rights domain 已固定为：bit0 `MapMmio`、bit1
`BindDma`、bit2 `Control`。Native MMIO operation schema 已在下节固定，kernel也已有尚不可达的
typed generation-owner adapter；production trap尚未激活Device provider operation。在BootGeneration
owner、初始Device/Buffer handles与SYSTEM driver能一次发布前，不得增加接收raw address/pin字段的临时
wire，也不得把host mechanism误报为可调用路径。type tag和schema稳定不等于operation已经可达。

### 3.1 HiveBase gateway 的认证与重放边界

gateway 是 VS kernel→HS 的私有机制 ABI，不是 Native ABI、SBI personality 或可转交
Endpoint。VU ecall 先由 VS 捕获，普通进程没有绕过内核直接调用它的路径。formal
raw-kernel路径不从寄存器或legacy `GuestContext`推测主体：HS先验证`scause=10`、
exact `sepc`、当前`hgatp`、decision hart以及record-embedded workspace/root，再由已安装的
`BootPrivateHandoffOwner`/`BootWorkspaceGStageOwner`给出`WorkspaceResourceIdentity`。冻结的legacy
router只保留lease回归面，不能到达新G-stage MMIO backend。两条路径都拒绝guest参数自报
workspace、root、VMID、hart mask或物理地址。gateway request只携带generational
resource/lease/aperture id、operation id、window index和范围等机械字段，不携带PID、
AddressSpace、HPA或可由VU选择的GPA。

私有extension当前的append-only function号为`0..=11`：`PrepareLease/CommitLease/AbortLease/
ReadLiveGrant/ReadWindow/BeginRevoke/ResolveResource`使用`0..=6`，`PrepareMmio/CommitMmio/
AbortMmio/UnmapMmio/ReleaseMmio`使用`7..=11`。未知function、超范围缩窄、非零reserved
register和非canonical bool均在HS第一个副作用前拒绝；后续语义只能追加新function，不重解释已有
编号。MMIO prepare的六字参数严格为`lease, window_index, window_offset, length,
writable, operation`；workspace和GPA由HS权威派生。prepare只返回opaque aperture，commit才返回
`aperture + lease/epoch + workspace + operation + GPA/page-count/RW`。unmap receipt绑定mapping与更大的
unmap operation，release必须回传exact receipt tuple。这些语义能完整放入寄存器，因此MMIO不新增
control page；后续页集DMA必须用独立的受保护control object，不得把HPA/GPA列表硬塞进寄存器或复用
boot source mailbox。

### 3.2 Native Device CapInvoke v1

Device interface v1 的provider operation从低位独立编号：`1 = MapMmio`、`2 = UnmapMmio`；`0`与
其它未定义编号均无副作用返回`UnsupportedOperation`，`0xffff_ff00..=0xffff_ffff`继续只属于通用
meta operation。这里不建立旧编号、raw syscall或SBI personality的兼容解释；以后只能在同一
Device interface revision内追加不重解释既有字段的新operation，破坏形状的变化必须推进interface
revision。

`MapMmio`只接受`Blocking + inline_count=0 + attachment_count=0`以及一个exact 56-byte immutable
Buffer descriptor。descriptor按little-endian固定为：

| offset | field | 约束 |
|---:|---|---|
| 0 | `interface_revision: u32` | 必须等于Device v1 |
| 4 | `descriptor_bytes: u16` | 必须等于56 |
| 6 | `window_index: u16` | 只在当前lease/resource revision内解释 |
| 8 | `flags: u32` | 当前只定义bit0 `Writable`，其余为0 |
| 12 | `reserved: u32` | 必须为0 |
| 16 | `mapping_key: u64` | 非零、driver选择的幂等关联键，不是capability或gateway operation |
| 24 | `layout_reservation: u64` | exact SYSTEM MM `VirtualLayoutReservationId`；非零、一次消费、不是capability |
| 32 | `window_offset: u64` | 4KiB对齐、checked落在授权window内 |
| 40 | `gva: u64` | 必须等于该 layout reservation 中由 SYSTEM MM 固定的目标虚拟地址 |
| 48 | `length: u64` | 非零、4KiB对齐、checked且与 layout reservation/本代mapping ceiling全等 |

descriptor handle必须是调用进程表内具有`Buffer.Read`的immutable Buffer；kernel先验证exact长度、
revocation/deadline和全部canonical字段，再一次复制到kernel-owned typed request，跨HiveBase调用期间
不再读取调用方Buffer。AddressSpace、driver、workspace、lease/epoch都从live DeviceHandle与
`SealedCaller`派生，descriptor中不允许出现这些identity，也不允许出现guest/host物理地址、aperture或gateway
operation。`layout_reservation`只定位 SYSTEM MM 已登记的虚拟区间，不授予Device或物理映射权；kernel
必须重查 exact AddressSpace generation、GVA/length/perms 与 reservation 尚未消费。没有该 reservation、
reservation 漂移或已 terminal 的请求必须在 Device/VS/HS 任一副作用前拒绝。

成功`MapMmio`返回`[mapping_key, gva, length]`。同一Device上的相同key与完全相同descriptor若已经
Prepared，必须复用原journal/operation完成恢复；若已经Live，直接返回同一成功事实且不再次消耗grant
budget。相同key但任一字段漂移返回`StalePermit`。`DeviceAttachmentId`、`DeviceApertureId`、lease和
gateway operation均不进入Native ABI。每个Device generation只接受严格递增的新key；terminal abort、
完成unmap或本地journal回收都不会允许旧key再次创建映射。这个单调高水位使bounded tombstone被更高key
复用后仍能拒绝ABA，而不需要建立第二个无界历史表。

`UnmapMmio`只接受`Blocking + inline_count=1 + attachment_count=0 + descriptor=INVALID`，inline word0
是原`mapping_key`、word1必须为0。它是已有映射的必要teardown，不再次消费`MapMmio` budget；仍要求
target是当前driver自己的exact DeviceHandle、caller lifecycle/AddressSpace匹配。成功返回
`[mapping_key, 0, 0]`。terminal release后kernel保留bounded Released tombstone，使回复丢失后的同key
重试得到同一成功；只有后续更高key的attachment复用该slot时旧key才结构化变陈旧。未知key不能被“幂等
成功”掩盖。

Map调用使用当前BootMonotonic epoch中的非零absolute deadline做进入事务前的尝试门；deadline到期后
不得开始新副作用，但已经固化的跨层journal仍只能按原operation恢复。Unmap使用canonical zero deadline，
避免过期grant/deadline阻断安全teardown；transport自身的硬件超时与fail-stop仍由kernel/HiveBase
composite控制，不由VU伪造取消。

Native runtime只提供这份schema的typed construction：`Device::MapMmio`必须传入DeviceHandle、immutable
descriptor Buffer与finite deadline；`Device::UnmapMmio`只传DeviceHandle与nonzero mapping key。成功结果
也必须逐字回验为`[mapping_key,gva,length]`或`[mapping_key,0,0]`，不能忽略noncanonical尾字，也不能把返回
值扩张解释为aperture、lease或物理地址。SYSTEM MM SystemMemory client同样只能以direct reply-bearing
`Start`发送canonical两字请求，后续wait/take-result仍使用普通InvocationHandle；layout reserve/release
不携带attachment，AcquirePinnedDmaWindow success则必须TakeResult取得exact Delegate Buffer；runtime helper不融合这三步，
不把request id或reservation升级为capability。typed construction可用不等于production Device route已经开放。

同一BootGeneration只能有一个`DeviceGenerationOwnerSlot`，其状态严格为`Vacant → Armed → Live`。
`Vacant`只是production aggregate内的空槽，不含page token、session或operation authority，因而不能作为
占位owner使用。inventory Frozen以后，kernel从同一ledger一次性签发唯一
`DeviceGatewayOperationAuthority`，建立唯一private gateway session，并以本代`BootGenerationId`创建固定
第三control page的move-only token；三者必须一次放入`Armed`。签发后不得丢弃、重发或用另一session补洞。

`Armed`只允许post-MM StartCommit composite借用operation/session完成boot Device activation，普通Device、
MMIO、DMA、interrupt和stop入口都不能取得owner。只有本次成功StartCommit实际发布了一个Device，槽才在
同一kernel gate中不可失败地转为`Live`；不含Device的post-MM service root不会提前消费这次转换。
`Live` owner显式保存本代`BootGenerationId`，后续SYSTEM MM提交的`MmDmaPinPlan`必须与之全等，跨代plan在
Buffer reservation、resident pin或HS调用前返回`StalePermit`。owner随后move持有唯一operation namespace、
同一private gateway session和DMA page token；lease、MMIO、DMA、interrupt与stop共享一个quarantine域，
不能各实例化带局部`quarantined`状态的wrapper。formal trap router、真实driver和初始handle尚未整提交前，
Native `Device=19`非meta operation继续返回`UnsupportedOperation`。

### 3.3 Native DMA bind 与 interrupt wait

Device v1继续复用现有`DeviceHandle`和`BufferHandle`，不增加`DmaHandle`、`InterruptHandle`、event fd
或第二套wait入口。operation追加为`3 = BindDma`、`4 = AcknowledgeInterrupt`；M1不提供普通VU可调用的
`UnbindDma/Reset/CompleteInterrupt`旁路。DMA解绑、设备reset和physical interrupt completion都是当前
Device generation的资源闭包，只能由Device/lifecycle composite消费可信HS事实完成。

`BindDma`只接受`Blocking + inline_count=0 + attachment_count=0`、一个finite BootMonotonic deadline和
一个exact 40-byte immutable control Buffer。descriptor固定为：

| offset | field | 约束 |
|---:|---|---|
| 0 | `interface_revision: u32` | 必须等于Device v1 |
| 4 | `descriptor_bytes: u16` | 必须等于40 |
| 6 | `direction: u8` | `DeviceReads=1`、`DeviceWrites=2`、`Bidirectional=3` |
| 7 | `flags: u8` | 当前必须为0 |
| 8 | `binding_key: u64` | 非零、当前Device generation内严格递增的幂等键 |
| 16 | `buffer_handle: u64` | 当前Process本地exact `BufferHandle`，不是transfer attachment |
| 24 | `buffer_offset: u64` | 4KiB对齐，checked落在Buffer授权window内 |
| 32 | `length: u64` | 非零、4KiB对齐，checked落在Buffer授权window内 |

`a6`中的control Buffer只承载这40 bytes，不能自己充当DMA backing。`buffer_handle`必须在同一次trap内从
当前driver的HandleTable解析为具有`Buffer.BindDma` right的MM-backed Buffer window；由
`ProcessSelf::SnapshotControlBuffer`生成的immutable control snapshot永远没有该right，也没有
MemoryObject/pin事实。kernel随后从Buffer object内部解析SYSTEM MM已经提交的exact live `DmaPinId`，
重查MemoryObject generation、custodian、workspace、SecurityScope、window、pin epoch、kind和direction，
而不是从descriptor接受pin id、page list、GPA/HPA、IOVA或“已经Pinned”的布尔声明。

成功返回`[binding_key, device_address, length]`。`device_address`只在该exact Device DMA attachment存续期
供driver填写硬件descriptor，不是物理地址、capability或可转授handle。相同key与相同Buffer/pin/window/
direction在Prepared、Live或回复丢失恢复时必须返回同一结果，不重复pin、binding或operation；相同key
字段漂移返回`StalePermit`。新key严格递增，旧key在attachment terminal后也不得复活。一个pin在M1仍只
允许一个Device use；no-IOMMU仍只允许`DriverPrivateBounce`，普通client/transferred Buffer不能通过
换一个binding key绕过。

Device自身是interrupt completion的WaitSource。interest mask固定为bit0 `InterruptPending`、bit1
`Terminal`，其余位拒绝；等待bit0要求Device `Control` right，Terminal只表达该Device generation不可再
服务，不能代替D90 reclaim receipt。physical interrupt到达时，HiveBase只按D121 Frozen inventory中的
exact interrupt parent/source和当前lease生成一个非零、单调的claim sequence，并保持source claimed/
masked；kernel核对Device/lease/epoch后把同一sequence发布到Device WaitSource。多个硬件原因可以在一个
pending claim内合并，具体原因仍由driver读取设备自己的ISR/config/used ring判断，kernel不复制一套
virtio业务状态。

`AcknowledgeInterrupt`只接受`Blocking + inline_count=1 + attachment_count=0 + descriptor=INVALID +
canonical zero deadline`，word0是调用方从Wait结果观察到的nonzero readiness sequence，word1为0。
它与`UnmapMmio`一样是exact owner的必要closure：仍要求当前driver、live DeviceHandle和pending claim
全等，但不因原`Control` grant随后到期/撤销而把已claim的物理中断永久卡住。kernel不能相信driver声称
“ISR已经清空”；HiveBase backend必须实际确认device interrupt status无未知位且source可安全complete，
然后才exact-idempotent完成PLIC/source claim。成功返回`[sequence,0,0]`。错sequence、错Device、旧lease/
source epoch或仍asserted的device status都不清readiness；响应不确定保留同一claim供原sequence重试。
完成并unmask后若设备立即再次assert，必须产生更高sequence的新事件，不能把它并入已经确认的旧事件。

driver退出或Device revoke先封闭新BindDma和新interrupt delivery；pending wait以Terminal唤醒。Device wait
source只有在HS interrupt detach、全部wait registration终结并且D90快照已记录后才能destroy和复用。
driver进程自行Close handle、退出、清PTE、写virtio status=0或读取ISR中的任一单独动作，都不是DMA/
interrupt已经关闭的可信证据。

Live阶段的`ReadinessSeq`就是HS为该route签发的claim sequence，不再维护第二个kernel interrupt计数器。
第一次claim必须为1，后续claim必须与当前source sequence严格相邻；ack只把readiness level从
`InterruptPending`清为0，不推进sequence。这样ack后立即重新assert的设备只能产生`N+1`，而不会因为
“清level”先消耗一个sequence。`u64::MAX`不分配给普通claim，它是该Device generation唯一的Terminal
sequence；terminal publish直接把source推进到`(u64::MAX, Terminal)`，不使用`N+1`，等值重试不重复wake。
这同时使任何后续普通claim在类型和数值上都不可能接到Terminal之后。普通sequence耗尽时，HiveBase保持
source claimed/masked并隔离route；后续只能由受信reset/detach闭包终结。Terminal发布以后Native wait/ack
关闭，遗留claim也由同一闭包消费，不能靠driver伪造一次普通ack绕过reset。

### 3.4 private DMA/interrupt transport

private gateway在既有append-only `0..=11`之后预留`12..=24`，不重解释MMIO编号：

| function | 语义 |
|---:|---|
| 12–16 | `Prepare/Commit/AbortDmaBacking`、`Unpin/ReleaseDmaBacking` |
| 17–21 | `Prepare/Commit/AbortDmaBinding`、`Unmap/ReleaseDmaBinding` |
| 22–23 | `ReadInterruptClaim`、`CompleteInterruptClaim` |
| 24 | `StopAndReleaseDevice` |
| 25 | `QuiesceDevice` |

只有`PrepareDmaBacking`携带最多16个page record，不能塞入六个SBI参数。每个BootGeneration因此预留一个
4KiB、U=0、VU永不映射的DMA control page；它由同一`DeviceGenerationOwner`串行借用，不是Native
Buffer、boot source mailbox或第二个gateway session。canonical request区只包含version/length/phase、
exact workspace identity、pin operation、page count、kind/direction、page-set digest以及按resident顺序的
`(GPA, backing_operation)`记录；未使用record和页尾全部为0。HPA不进入control page。kernel写完并执行
release fence后发起function 12；HiveBase先一次复制到private fixed array，验证完整shape、context派生的
workspace/root/hgatp、GPA live backing与digest，再产生response并执行release fence。kernel在ecall返回后
以acquire fence读取，并对原journal逐项全等复核。页的地址由BootGeneration owner预绑定，SBI参数不得
携带caller选择的control GPA/HPA。

control page同时只允许一个request phase；operation一旦可能到达HS，timeout、畸形response和未知phase
都保留原Prepared pin与同一page ownership，整条Device generation进入reconciliation/fail-closed，不能
清页后换号。exact terminal abort/release或成功提交后才scrub整页并归还空闲phase。其余DMA function只
携带opaque backing/binding/lease、checked range、direction和operation；HS仍从ledger重新解析workspace、
page set与device domain，不能把寄存器回显当权威。

12–21的register/page wire固定如下；表中`args`是`a0..a5`，response是status之后的`a1..a7`，未列槽必须
为0。workspace永远由停止的formal trap context派生，不占wire字段：

| function | request | success/terminal response |
|---:|---|---|
| 12 `PrepareDmaBacking` | `args=[0;6]`；page=`Request` | page=`Prepared(backing)`、`Committed(backing)`或`TerminalAborted(backing)` |
| 13/14 `Commit/AbortDmaBacking` | `args=[backing,pin_operation,0,0,0,0]`；page必须是同一`Prepared` | page=`Committed`或`TerminalAborted` |
| 15 `UnpinDmaBacking` | `args=[backing,pin_operation,unpin_operation,0,0,0]` | `[backing,pin_operation,unpin_operation,page_set_digest[0..4]]` |
| 16 `ReleaseDmaBacking` | 同上；HS从自己的Unpinned tombstone重建grant | 全0 |
| 17 `PrepareDmaBinding` | `[lease,backing,offset,length,direction,operation]` | Prepared只返回`binding`；AlreadyCommitted返回下述live grant |
| 18/19 `Commit/AbortDmaBinding` | `[binding,mapping_operation,0,0,0,0]` | commit live grant；abort全0 |
| 20 `UnmapDmaBinding` | `[binding,unmap_operation,0,0,0,0]` | `[binding,lease,lease_epoch,backing,mapping_operation,unmap_operation,0]` |
| 21 `ReleaseDmaBinding` | `args`恰为上述receipt的前6项 | 全0 |

binding live grant固定为
`[binding,lease,lease_epoch,backing,mapping_operation,device_address,0]`。offset/length/direction/workspace不靠
压缩或弱hash回显：kernel只从自己保留的exact mapping journal重建完整grant，并要求返回的binding、lease、
epoch、backing和operation全等；HiveBase同一operation tombstone则负责证明该journal的其余字段没有漂移。
backing pin/unpin之所以分别使用page与register，是因为32-byte page-set digest加页记录不能安全塞入寄存器，
而unpin只需由HS既有backing tombstone回显exact digest。不能为了追求统一wire再增加第二个control page。

formal M1实现把这页放在boot-private 2MiB control backing的第三个4KiB页：第一页仍是
SBH1 mailbox，第二页仍是resident import scratch，第三页才是DMA control。G-stage继续持有整个typed
backing，VS bootstrap只发布这三个`U=0,RW,NX`页，后续页不映射；因此固定地址既不扩张成一块内核通用
RAM，也不能被VU页表继承。HiveBase的formal owner直接持有bounded backing-pin/binding ledgers，function
12–21只有在同一inventory已Frozen且trap workspace/root/hart provenance全等时才进入这些ledger。

physical backing backend只接受resident ledger中`ContentLive`的semantic页，并全等检查
`WorkspaceResourceIdentity + GPA + Acquire backing_operation`；页进入Prepared或Live pin后，resident
Scrub/reuse必须失败，直到exact unpin commit。当前QEMU machine的`NoIommuBounce` backend进一步要求
`DriverPrivateBounce`、同workspace、方向不扩张和连续resident GPA，随后从HiveBase持有的连续arena backing
计算page-aligned `DmaDeviceAddress`。该数值只是exact binding generation的descriptor execution value，
不是HPA capability；它不能授权映射、pin或跨binding重放。IOMMU模式尚未实现时不得复用这个backend。

SoS端现已把上述三态槽作为`ProductionRuntimeAuthority`的长期字段，并提供真实RISC-V固定页token：token
没有地址输入或复制接口，只能volatile读写/擦除formal bootstrap已映射的第三页；非RISC-V production类型
保持`ProviderDead`，host测试不得冒充机器页。Frozen ledger的一次性签发与`Armed`安装已有production-shaped
证据，Device root StartCommit失败保持同一`Armed`值，成功且确实发布Device后才转`Live`。这仍不开放Native
Device trap：formal raw BootGeneration producer、MemoryControl op5 route、初始Device/Buffer handles、真实
driver artifact与Ready必须继续整提交。完整DMA profile及其exact初始Device身份不由该槽保存：materializer
在boot source释放前把它们封存进同代MemoryControl Prepared journal，Ready后op5把Active journal与`Live`
owner联合。任一侧尚未到达、generation不等或Device ObjectRef漂移时，VU `BindDma`仍必须fail closed。

`DeviceGenerationOwner`内部最多一个`Idle | Backing | BackingClosure | Binding |
BindingClosure | InterruptRead | InterruptCompletion | Stop`transport journal。它不是第二份资源权威，只保存恢复同一
次同步gateway调用所需的request/receipt事实。任一调用一旦可能进入HS，在收到并全等验证
Success/TerminalAborted以前都不得回Idle；这期间不同operation、MMIO新工作、DMA新工作和另一条interrupt
claim都返回`ProviderDead`。control page写入后执行release fence，读取前执行acquire fence；success/terminal
response被本地ledger消费并完成scrub后，page才可借给下一事务。反向也一样：既有MMIO session只要仍保留
`reconciliation_operation`，12–24就不得开始或恢复另一条private事务。这里的互斥边界是整个generation
owner，而不是某个wire子协议；MMIO、DMA和interrupt不能各自维持一条不确定事务。

Stop 恢复选择必须先消费这个 journal 的原 request/begun，并联合 Device binding、driver/exit、
原 ledger/Life Term 与 IPC closure 重验；后来低序根的回收不能抢先启动另一条 revoke。Begin 的
transport/journal 准入在 local preview、mint、Terminal/Revoking 和 wake effects 前完成。Release
重试仍要求原 driver 的 window/quiesce/attachment/pin 已闭合，再走 exact Device stop/source-destroy
门；后来其它根的资源延后到原 journal 消费以后，不增加 cursor 或放宽 foreign request 拒绝。

VS restore/idle 的 SEIE 必须同时观察原 Device pending claim 与该 transport journal；Live owner
非 Idle 或 gateway 仍需 reconciliation 时不得准入新的外部 interrupt。原 Active resource progress
返回 pending 后，先扫描独立 Ready 与处理到期 Wait，再以原 idle 栈重置循环重试；不得在没有有限
deadline 时仅屏蔽 SEIE 后 WFI。journal 被原操作消费以后才重新开启 ingress，不增加缓存 mask。

physical external interrupt不直接变成VU trap或普通IPC message。HiveBase先在per-generation bounded
claim ledger记录`PhysicalDeviceId + lease/epoch + source identity/epoch + sequence`，再只向该workspace
当前formal generation的exact decision hart注入VSEIP。VS external trap通过function 22读取此前formal
physical ingress已认证并保存到claim ledger的exact claim并发布唯一WaitSource；VU不能调用private
extension，也不能选择source/PLIC id。function 23只消费
exact claim tuple；重复同tuple返回原完成结果，不同tuple拒绝。无法验证device status、PLIC complete、
route detach或hardware reset时进入Quarantined，相关DMA backing、interrupt source和Device slot均不得
复用。多hart fanout不属于M1；未来若扩展，必须增加per-hart pending/observation事实，不能复用当前
单decision-hart、单generation-owner journal语义。

D121 Frozen以后也不能在每次SEIP或function 22/23时重新解释DTB。HiveBase在inventory adoption时从同一个
已验证拓扑中展开一个私有physical interrupt binding：parent controller compatible hash与exact MMIO
range、decision hart、该hart唯一的S-external context ordinal、device source id、device自身的exact MMIO
range及该device的
`resource_digest`。当前QEMU PLIC backend只接受controller自己的`interrupts-extended`中由CPU-local
interrupt-controller phandle反查到decision hart、且cause恰为9的唯一tuple；缺失、重复、错误hart/cause、
controller范围不足或source/controller digest漂移都在任何route和硬件写入前拒绝。这个binding不是shared
ABI、capability或第二个owner，也不进入VU可见handle/claim wire。

`prepare_lease`仍是route物理含义的唯一冻结点：它在签发`route + route_epoch`时把上述binding复制进
现有`InterruptLeaseState`。此后claim、complete、reply-loss replay与stop只消费route中冻结的副本，不再
按裸source扫描后回查一份可能出现不同解释的inventory；`resource_digest`负责设备/controller/source的
稳定身份，`decision hart + S-context ordinal`负责本次HiveBase执行域，`route_epoch + claim_sequence`
负责事务代际。允许动态重派生会使同一个opaque route在两次重试间指向不同controller/context，因而禁止。
这个freeze point不是hardware enable提交点；PLIC priority/context/source activation的外部可观察线性点
必须属于`commit_lease`复合事务，并且在同一HS gate内紧接现有Prepared→Live authority提交。

QEMU PLIC route activation不得拆成“先把lease标成Live，再尝试配置硬件”。`commit_lease`先以冻结binding
产生短生命`PreparedRouteActivation`，纯读取并核对exact controller/context/source、source enable为零、
device InterruptStatus为零、PLIC pending无该source以及priority/threshold可按M1 profile配置；任一未知或
stale状态都保留Prepared lease并使本generation失败，不能回落到无中断driver。所有检查完成后，commit在
source仍disabled时不可失败地写priority=1、threshold=0，最后以source enable位的RMW作为route对硬件可见的
线性点，并立即把同一LeaseSlot推进为Live。decision-hart gate内HS nested interrupt保持关闭；enable以后
authority提交不得再返回普通错误。相同CommitLease丢回复后只从同一Live lease返回原grant，不重配第二次。

M1同一个formal generation在HiveBase中最多保留一个未完成physical claim。HS SEIP处理器在读取claim
register前要联合预检全部live frozen routes并证明当前没有旧pending；claim返回零或不属于唯一live binding
都fail closed。非零claim read是不可回退的物理线性点，其后只允许不可失败地关闭该source enable、暂时关闭
HS SEIE、记录同一个claim并以bit-level RMW设置VSEIP。未完成fn23以前不再次读取PLIC claim；其它设备的
pending留在controller，避免单一generation owner同时持有两条read/completion journal。

function 23的preflight必须证明同一Delivered claim、source仍disabled、HS external ingress仍关闭，并从
冻结device MMIO range读取VirtIO InterruptStatus为零。commit在HS external ingress仍关闭时，先RMW
恢复exact source enable，I/O fence后写exact PLIC completion，再以fence确认顺序并不可失败地记录
`last_completed`、清旧VSEIP和恢复HS SEIE。PLIC规范会忽略disabled source的completion，因此enable
不能延后到completion之后；此窗口内全局SIE仍关闭，不允许新HS claim重入。若这时另一个物理中断到达，HS可以记录下一条
claim并重新设置VSEIP；VS正在完成旧Ack的trap gate仍保持VS interrupt关闭，所以新claim在kernel完成
Device pending/WaitCore清理以前不可被观察。still-asserted、未知status或身份漂移不得complete/unmask，
原claim和mask保持可重试；相同fn23丢回复从`last_completed`返回原成功，不重复写controller completion。

M1每个physical lease最多一个interrupt route。`DeviceInterruptRouteId`是private gateway中的opaque
generational identity，不是PLIC/IMSIC source number；`route_epoch`由HiveBase在lease创建时单调分配，不能
由kernel或VU猜测。function 22/23的wire固定如下：

| function | request | success response |
|---:|---|---|
| 22 `ReadInterruptClaim` | `args=[0;6]` | `[route,physical_device,lease,lease_epoch,route_epoch,claim_sequence,0]` |
| 23 `CompleteInterruptClaim` | `args=[route,physical_device,lease,lease_epoch,route_epoch,claim_sequence]` | 全0 |

function 25与24只属于已经持有exact D90/revoke journal的generation owner。request固定为
`[physical_device,lease,lease_epoch,resource_revision,revoke_operation,0]`；success固定返回
`[physical_device,lease,lease_epoch,resource_revision,revoke_operation,0,0]`。HiveBase必须从自己的
Revoking lease重新核对全部字段和当前workspace，不能把register echo当事实。function 24不能在任何
MMIO aperture、DMA binding或未终结的queue use仍存在时成功。硬件quiesce必须可以在这些attachment
仍被保留时独立完成，随后才有依据解绑DMA；不能等计数归零后才第一次确认设备停止。见§7的分层顺序。
零attachment时，function 24复用同一revoke operation已有的quiesce事实；尚未quiesce则先完成这一阶段，
再生成stopped fact并terminal release physical lease。成功quiesce不重复reset；回复丢失后从Released
tombstone返回同一grant。可失败的reset/观测保留原Revoking owner与全部资源，不承诺硬件未变化；
一旦开始消费物理claim的不可失败尾段，就必须在同一gate内记录quiesce事实，不能回到普通错误返回。

function 25/24 在原 Revoking lease、workspace、完整 request 与物理 owner 全等后，若 VirtIO
reset timeout、QueueReady 未清或 reset 后 InterruptStatus 仍非零，返回 `ResetPending=7`
加全零 payload。它保留同一 revoke operation、claim 和全部 attachment，不铸造 quiesced/stopped/
released grant。wrong hart、SIE、tuple 或阶段仍返回原拒绝状态，不能借 WrongState 表示 pending。
kernel 只在已准入 transport 和原 exact Stop journal 的 begun 阶段消费 ResetPending 为 WouldBlock；
其它 function、payload 非零、foreign journal 或 quarantine 不得获得该重试分类。原 Begin/Quiesce/
Release 的 unknown status 或 malformed success 同样保留 exact Stop/request，不提交完成事实。
Active seed 的终态 wake 必须先在原 future wake 预检后提交，再进行可失败 HS exchange；pending
返回允许 idle 继续选择独立存活者，下一次仍由同一 journal 推进，不增加清理 owner 或释放配额。

function 25使用上述相同request/response布局，但返回独立的`PhysicalDeviceQuiescedGrant`。
它允许attachment仍存在；kernel将exact grant写入原Revoking slot之后才清空Stop journal。
相应根的D90与IPC完成后，正式idle路径逐设备调用它，QEMU backend以完整VirtIO reset读回和PLIC
claim closure证明静止；不铸造driver reclaim receipt。fn24仍需全部attachment计数归零。
PLIC尾段隔离目标source后claim/complete，恢复其它source enable与非本设备claim的CSR状态。
BeginRevoke到quiesce期间HS仍可保留Revoking route的物理claim，供静止尾段消费。

function 22没有pending claim时只允许返回`Busy`加全零payload，且不改变ledger；第一次成功读取把HS claim从
`Claimed`变成`Delivered`，回复丢失后相同workspace重读仍返回同一tuple，不跳到另一个设备。kernel只有在
Device binding、route、WaitSource next sequence和claim全部全等并已发布readiness后，才结束自己的read
journal。function 23在backend确认设备状态无未知/仍asserted原因并完成controller claim后写入terminal
completion tombstone；回复丢失用同一六元组重试成功，不同tuple拒绝。新硬件claim可以在旧completion
tombstone存在时到达，但同一kernel generation owner没有结束旧completion journal以前不得读取或完成它。

VSEIP在旧claim完成以前按level持续成立。VS的active restore与resumable idle不得因为route已安装就静态
打开SEIE，而应从原Device pending和唯一generation transport owner联合导出：pending存在、Live journal
非Idle或gateway仍需reconciliation时关闭SEIE，原操作消费这些阻塞事实后才重新开启；idle的STIE与
WaitCore deadline门保持原投影。普通formal trap entry在进入Rust以前必须显式写`sie=0`，
Ack trap从function 23返回后也继续在VS interrupt关闭的同一gate内清Device pending、消费exact readiness并
结束completion journal，最后才安装新的动态mask。Active resource pending先给Ready target和到期Wait调度
机会，再重置原idle栈重试，不进入WFI。仅有Device pending、没有Ready target且没有有限deadline时，仍禁止
进入STIE-only的永久WFI；没有任何ingress阻塞且无deadline时可以等待下一次external progress。这只是现有事实的
machine投影，不形成新的scheduler状态或第二份pending真相。

VS侧delivery不得继续沿用“Device先改WaitCore、随后再用可失败函数清transport journal”的顺序。读取
function 22后，唯一generation owner保留既有`InterruptRead` journal，并在不新建另一种token的情况下
对`BootGenerationId + claim + InterruptRead journal`做全等预检；Device authority再产生短生命
`PreparedDeviceInterruptPublication`，全等绑定`Device + WaitSource + route + claim`及
`Fresh | AlreadyPublished`模式。Fresh还必须固定修改前的`(sequence-1, level=0)`和`pending=None`，
AlreadyPublished只接受同一claim已经对应`(sequence, InterruptPending)`，并且不得再生成wake。二者都不是
长期对象或新authority；其中真正可消费的publication token不可复制，owner journal仍是既有恢复真值。

Fresh路径随后直接复用WaitCore的`PreparedReadinessBatch`和FormalPublicationState的
`PreparedFormalFutureWakeBatch`完成整批预演。所有可失败检查结束后，在同一个不可分mutation gate内先
固化`claim -> Device pending`和route，再以WaitCore exact readiness batch commit作为VU可见线性点；
其后只允许不可失败地提交future wake并清除同一个owner read journal，任何不变量漂移只能fail-stop，
不能返回一个看似可重试的业务错误。禁止先清read journal再补pending/readiness，也禁止先公开readiness
sequence再补claim→pending绑定。若中断已发布而
journal清除/回复尚未完成，重试只能进入AlreadyPublished、返回同一claim且产生零个新wake。这样
Invocation wait与Device wait仍各有自己的短生命token，interrupt delivery也没有长成第二套wait状态机。

active VU收到`interrupt|9`时不产生Native reply、不推进`sepc`、不把current Thread改成Waiting，也不在
本次trap里强制抢占；它只允许提交上述Device/WaitCore/future-wake事实，current继续保持Running，直到后续
显式Yield或既定scheduler决策。resumable idle收到external trap时才允许在同一份future-wake preview中选择
canonical最低Ready slot，预演AddressSpace切换，并在publication提交后恢复目标Thread。

pending claim存在时，普通ack路径不能先把lease推进到Revoking，否则会关闭function 23并把controller claim
永久卡住；lifecycle路径则必须先在同一个kernel mutation gate发布Terminal并把interrupt facet从Armed推进到
Closing，再固化exact revoke operation，然后才允许HiveBase `Live -> Revoking`。此时function 23有意关闭，
受信恢复路径是function 25/24的reset/detach composite，它必须消费遗留claim。无pending同样不等于route已经
detach。kernel只有在function 24返回exact Released grant后才能销毁已经没有registration的WaitSource、把facet
变回Unarmed并发布Device `Revoked`；任一步未知都保留Closing/Revoking和同一transport journal重试。

当前production formal调用图已经接通QEMU PLIC claim/mask、向exact decision hart注入与清除VSEIP、
function 22/23、VS external trap publication、Native Device wait/ack及function 24的受信revoke尾；这些路径
仅属于formal boot-kernel artifact，不包括迁移期`hivebase::trap::run_guest`或旧guest rotation。它们通过
host行为测试和RV64 cross build仍不等于真实external interrupt已经端到端可达：外部签名raw slot、live DTB、
exact block/rng transport及QEMU PLIC/virtio设备必须由B3d harness共同验证。在该证据出现以前只能称
production call graph reachable，不能称exact-six QEMU闭环完成。

`PhysicalDeviceLeaseGrant` 只是一次已认证 gateway 往返产生的事实，不因其线级字段可复制
就自动成为 capability。内核不得提供“从任意 Buffer 解码 grant 后 mint Device”的入口；
只有持有当前 gateway call context 的 production composite 能把 grant 封装为内核私有
`DeviceLeaseReceipt`。grant 至少绑定：

```text
PhysicalDeviceId + resource_generation
HiveBaseDeviceLeaseId + lease_epoch
WorkspaceResourceIdentity + workspace_generation
resource_revision + device_class + isolation_mode
interface_revision + bounded window descriptors
```

Acquire/Prepare/Commit/Abort/Revoke 全部带 generational operation identity，重复同一操作返回
原事实，陈旧 generation/epoch 拒绝。HiveBase 重启或 workspace generation 改变后旧 grant
不能重新导入；内核重启后的 reconciliation 只能查询当前 lease 状态并完成 abort/revoke，
不能凭持久化的 grant bytes 复活 DeviceHandle。资源服务拥有“谁可以申请”的策略权威，
HiveBase拥有“资源是否存在、可否租用和如何隔离”的物理权威，内核拥有“调用者和本地对象
是否精确匹配”的机械权威；任一项不能替另外两项签字。

## 4. MMIO mapping transaction

driver 先通过 SYSTEM MM 为目标 AddressSpace 申请 device virtual-range reservation，再通过
DeviceHandle 指定 `window_index、layout reservation、window offset、长度、所需属性`。window index
只在当前 lease/resource revision 内有意义；最终 GVA 只能取自 exact reservation。调用不得携带
HPA/GPA，也不得请求超出 HiveBase receipt ceiling 的子窗口。

当前M1的driver必须直接调用`SOSMMPRO/v1` Endpoint；请求不携带PID、Process或AddressSpace selector，
SYSTEM MM从kernel-minted current_sender BootGeneration/root/workspace/package事实解析driver自己的exact
AddressSpace。v1禁止delegation和resource-service代调。Reserve/Release共用driver单调request id定义同一
reservation生命周期，回复丢失只能重放同key同字段；完整inline wire、provider status与recovery规则见
[`memory-service.md` §SystemMemory Endpoint v1.1](memory-service.md#systemmemory-endpoint-v11)。这条Endpoint
client由BootGeneration直接装入exact driver InitialHandleTable且禁止跨Process transfer/delegation；MM在首个
合法调用上绑定exact Process generation。该Endpoint capability只允许发起machine policy列出的布局/DMA
window请求，本身不授予Device、MMIO、pin或MemoryControl；Acquire成功后另行Delegate的Buffer也只授予
`BindDma`，仍须与exact DeviceHandle联合提交。

boot-critical block与virtio-rng driver可能早于Entropy Service `CryptoReady`申请该布局。此时SYSTEM MM
必须把reservation明确标为`DegradedNoEntropy`，用绑定active BootGeneration、exact driver/request/spec和
target AddressSpace generation的domain-separated确定性stream选址；这保证可复现和跨domain分离，不声称
地址不可预测，也不阻塞最小系统启动。driver不能提供seed或quality。approved entropy接入后只影响新建
reservation，已经发布的地址与quality不得原地改变；capability、guard、W^X及四方提交规则不因降级而变化。

正式提交联合以下四个 authority：

1. SYSTEM MM 的 `VirtualLayoutRegistry`预留exact GVA/length/perms，并在AddressSpace mechanism中
   建立generation-qualified kernel projection，返回`VirtualLayoutReservationId`；它不授权任何物理资源；
2. Device authority 预留 exact window attachment，并重查 handle、driver、lease、
   lifecycle/revocation epoch；
3. AddressSpace authority 消费并重查该 layout reservation，再预留 device-only PTE owner；普通
   `MappingRecord<MemoryObject>`/fault path不能代替device记录，但kernel本地overlap检查也不能代替MM reservation；
4. HiveBase 以 lease/window 和内部 aperture reservation 预留 exact G-stage/MMIO
   resource mapping；返回的是 opaque aperture/page-span fact，不向 VU 暴露物理地址；

第1项的生产入口由D127 `MemoryControl` capability承担，不是kernel对SYSTEM role的环境特判。
该root-pinned handle只存在于exact MM initial table并在联合Ready激活；`Project`调用仍由MM选择GVA，
kernel只做generation/range/guard/overlap机械核对。Ready前、MM Revoking、错误caller/epoch或把handle
转交driver的尝试必须在projection mutation前失败。DeviceHandle不能调用MemoryControl，
MemoryControl也不授予window/aperture，因此四个authority没有合并。

SYSTEM MM在Project前先建立不对driver可见的Projecting记录，并以系统认可的entropy在唯一LayoutWindow内
选择带双侧guard的range；只有Project成功才发布Reserved。释放时kernel Released先发生，MM再进入
ReleasePending并完成ack，最后才删除本地range。任何不明确回复都保守保留原reservation，不允许另选GVA
旁路恢复。这个本地事务的完整状态和重试规则见
[`memory-service.md` §2.19](memory-service.md)。

成功提交联合固定VS PTE、G-stage mapping、TLB shootdown所需事实和
`DeviceMmioAttachment(device, lease_epoch, window, AS generation, GVA, length,
VirtualLayoutReservationId, DeviceApertureId, mapping_operation, unmap_operation?)`。Live MMIO attachment
若缺layout reservation、aperture或mapping operation即为不完整状态；只携带lease的generic commit receipt
不能发布它。

跨MM/VS/HS无法靠一条CPU指令原子提交，因此线性化顺序固定为：SYSTEM MM registry与kernel-projected
layout reservation先提交 → 内核Device/AddressSpace均prepare成功 → kernel从代际authority mint并把mapping operation固化进Prepared
attachment → HiveBase prepare → HiveBase commit G-stage（对 VU 仍不可达）→ 内核
不可失败地发布VS device PTE → Device attachment commit并把projected reservation推进为DeviceLive。
MM把返回receipt收敛进自己的registry；回复丢失时从projection reconcile，期间区间仍保持reserved。
最后一步前发生 crash 时，
reconciliation 按 operation id 撤销“G-stage live、VS unpublished”的孤儿 aperture；禁止
为此保留双运行时或让普通 pager补映射。只有gateway明确证明exact operation已
terminal abort的Prepare失败才能恢复为本地零副作用；transport error不等于该证明。
VS PTE 发布以后不得
以普通错误返回“只映射了一层”。需要撤销时
顺序相反：先禁止新访问并冻结 driver，AddressSpace对exact owner/perms做无副作用
preflight，再把exact unmap operation固化进Live
attachment，清 VS PTE，完成 `sfence.vma`，撤销 G-stage mapping 并完成 `hfence.gvma`，最后消费
HiveBase unmap receipt、删除 attachment并把kernel-projected
layout reservation推进为`Released`；SYSTEM MM观察该terminal fact后才可复用区间。设备属性页永远
不可 executable，也不进入 page cache、CoW、swap 或 file-backed pager。

mapping operation一旦发送给gateway，未取得exact terminal abort前，generic local abort不得
删除它。transport/commit/abort结果不确定或HS返回畸形committed grant时，内核只释放
可重建的AddressSpace Prepared leaf reservation，保留未发布的Prepared MMIO attachment及
exact operation。同一driver/device/request重入时重建VS reservation，用原operation读回
AlreadyCommitted grant或终结abort；不得另建attachment。unmap失败时则保留
`LiveMmio(unmap_operation) + VsDetached`，重试exact unmap/release receipt。operation id耗尽不回绕，
返回resource exhausted并保持安全侧阻塞。

driver revoke不是擦除上述journal的捷径。每个Device的revoke begin在取号或改变Device状态前，
必须检查该Device的全部Prepared MMIO/DMA owner；不论是否已经持有gateway operation，都由原map
composite终结，revoke一律不代为删除。尤其Prepared DMA同时在pin authority中有paired use，Device
authority单边清理会制造可提前unpin的悬空事实。存在Prepared owner时本次begin零副作用失败；
原事务完成或取得exact terminal abort后再重试。driver突然死亡的D90清理也不得降低这条边界。

四个authority及其G-stage mechanism的可观察状态和线性化点固定如下：

| owner/mechanism | prepare 后 | map commit 后 | VS-first revoke 后 | terminal receipt 后 |
|---|---|---|---|---|
| SYSTEM MM layout + kernel projection | `DeviceReserved(reservation, AS generation, GVA, length, perms)` | `DeviceLive(reservation, attachment)`，仍阻止普通 placement复用 | `DeviceClosing(reservation, attachment)` | `Released`；MM观察terminal fact后才可复用区间 |
| Device | `PreparedMmio(mapping_operation, aperture?)`；不确定结果保留 | `LiveMmio(aperture, mapping_operation, unmap=None)` | `LiveMmio(..., unmap_operation)`，防止 handle/lease 提前复用 | attachment generation 推进 |
| AddressSpace | `Prepared(device-only leaf owner)`，PTE V=0 | `Live(device-only PTE)`，R、按授权 W、恒 NX | `VsDetached`，PTE 已清且 `sfence.vma` 已完成 | record 删除，D90 才可回收 AS |
| HiveBase aperture | `Prepared`，私有 HPA/GPA 与 G-stage 资源已预留但未发布 | `Live`，G-stage 已发布并 `hfence.gvma` | `Unmapped`，G-stage 已清且保留 exact receipt | `Released` 幂等 tombstone，后续更高 operation 才可复用 slot |
| G-stage backend | unpublished reservation | valid PTE | PTE clear + `hfence.gvma` | 无硬件引用 |

`Released` 与“projection 槽已空闲”不是同一状态。SYSTEM MM 必须以 exact
`(VirtualLayoutReservationId, AddressSpace generation)`观察并确认 terminal fact；kernel 只在该
acknowledgement 后把同一 registry slot 推进到下一 generation或在 generation 耗尽时退役。ack 回复
丢失时，空闲/退役 projection 槽只保留一份不再阻塞资源的 last-release identity tombstone，以便相同
旧 generation 与 AddressSpace 幂等成功、错误 AddressSpace 仍失败；旧 generation 不能再次投影。在
acknowledgement 前，普通 placement
和 D90 都继续被该 reservation 阻塞。尚未消费的 `DeviceReserved` 只能由 SYSTEM MM 显式取消并先进入
`Released`，Device/driver 失败路径不得代签释放。

观察/确认同样走MemoryControl v3，而不是读取kernel内部表或相信Device provider回报。`Observe`在
Prepared/DeviceLive/DeviceClosing时返回exact attachment+mapping identity，在DeviceReserved/Released
时返回零identity；ack后同generation丢回复重试由last-release tombstone精确成功。错误AddressSpace、
reservation generation或control epoch都失败，不得因为raw slot相同而命中。

AddressSpace 的 device ledger 与 `MappingRecord<MemoryObject>`/ResidentPage ledger 是两个
所有权域。普通 `unmap/protect/query_resident` 遇到 device owner 必须
`OperationDenied`；device revoke 必须同时匹配 attachment slot+generation 和 MappingId。
设备 record 只允许在 `Live` AddressSpace 新增，在 `Live/Frozen` 都可撤销。D90 必须先查
device ledger，而不是只遍历页表：`VsDetached` 已经没有 PTE，却仍代表尚未消费的 HS
receipt；遗漏这一检查会让旧 GPA/AS generation 在 HS 未闭合时被复用。

当前 C2 profile 在 kernel 内有 32 个同时跟踪的 device PTE mapping record，单次事务最多
16 个 4KiB 页；它们是 BootGeneration 联合核算的实现 ceiling，不是 ABI。扩大时必须同时
核算 VS leaf ledger、HiveBase aperture 数、G-stage 页表 reservation 和 trap 栈预算。
HiveBase GPA first-fit 只在同一 `WorkspaceResourceIdentity` 内判重，不同 workspace 的
G-stage 地址空间可复用同一 GPA 数值；HPA 始终只存在于 HiveBase private record/backend。
map/unmap operation 具有 per-lease 单调 floor，重复当前 operation 只能返回原事实，低于
floor 的旧操作失败。HS 返回别名 VS 页表池、错 workspace/lease/epoch、错长度/属性或错
operation 的“成功”grant 时，kernel 不尝试把它当普通解析错误回滚，而是保持 HS orphan
可 reconciliation、隔离该 gateway generation，并确保 VS PTE/Device attachment 未发布。

SYSTEM workspace的GPA allocator不能再由Device模块保存一份临时常量。D125
`MachineGenerationManifest`固定exact `KernelDeviceApertureProfile`并将start/end纳入machine-policy
digest；当前C3值是`0x2000_0000..0x2020_0000`。可见aperture最多2MiB、完整落在一张4KiB L0 table，
但实现所有权按它所在的整个1GiB Sv39x4 root branch隔离：三组kernel placement windows、boot-private
branch和Device branch必须互不共享root slot。这个1GiB只表示页表所有权边界，不表示给driver分配了
1GiB可见空间；first-fit仍只能使用manifest批准的exact 2MiB范围。该值也不是HPA，VU请求和shared
grant都不得携带宿主MMIO地址。

raw boot的G-stage extent在发布formal kernel前必须额外预留一张Device L1与一张Device L0。
materializer先验证root slot与两张table全零，再由move-only `DeviceGStageTableTarget`按“child first、
root last”安装唯一空拓扑；target与boot-private aperture、kernel execution backing一起进入同一
composite owner。最终kernel receipt要绑定machine aperture、实际L1/L0 HPA和安装完boot-private/
Device拓扑后的完整G-stage table digest。target没有wire constructor、普通IPC入口或从裸地址恢复的
路径；backend构造失败必须归还target与shootdown authority，不能丢失唯一表所有者。

正式4KiB backend只接受target profile内、页对齐、最多16页的exact mapping。leaf恒NX，读权限固定，
写权限只有grant批准时才设置；host range不得别名root/L1/L0 backing。每次操作除检查本次range外，
还要验证专用L1除唯一L0链接外全零，并验证整张L0的每个valid leaf都能由本地aperture ledger唯一解释。
发现未登记PTE、拓扑漂移或错workspace时返回错误并保留现场，禁止把异常leaf清零后继续。

PTE mutation还必须联合一份generation-scoped G-stage shootdown authority。它的`prepare`在任何PTE
变化前一次预留exact residency set中全部hart的mailbox/ack或等价resume barrier；失败零副作用。
`commit`只在PTE store release-visible后执行，必须不可失败，并保证目标hart在完成对应
`HFENCE.GVMA`前不能恢复该workspace。旧best-effort remote-fence loop、本地decision-hart fence、
发送后不等待确认或在commit阶段临时分配资源都不满足此契约。map与unmap都遵循
`shootdown prepare -> PTE effect -> release fence -> shootdown commit`；预构造的unmap receipt只能在线性点
之后发布或返回。

HiveBase已经把既有单一`RFENCE_BUSY`与per-hart request slot扩展成私有G-stage transport，未新增第二套
IPI/RPC系统。Device prepare取得一份不可复制的`PreparedGStageShootdown`：全局gate与exact remote
slot先进入`Reserved`，目标hart此时看不到请求；abort只允许发生在PTE effect之前，并按exact reservation
sequence清理。commit把`Reserved`一次发布为`Requested`，本地与远端都执行VMID-scoped
`HFENCE.GVMA`并等齐ACK；PTE effect之后发生slot不一致、sequence耗尽或ACK缺失时保留gate/现场并
fail-stop，不能向调用者返回可恢复错误。HFENCE.GVMA的`rs1`使用`GPA >> 2`、`rs2`使用exact VMID；
每个4KiB页单独fence，与Device单次最多16页的上限一致。旧SBI RFENCE与这条路径只共享同一gate/slot，
不承担G-stage residency推导，也没有被包装成“看似不可失败”的commit。

transport token本身不是generation authority。formal boot composite现在把Device table target与唯一
`GenerationGStageShootdownAuthority`直接构造成`BootWorkspaceGStageOwner`；authority只从opaque kernel
bootstrap receipt与machine inventory取得
`workspace + root generation + hgatp root + VMID + schedulable/active/resident hart set`。formal entry
只从manifest指定且已经online的decision hart开始，不要求A/B或第二workspace；但D121要求M1验收前把
同一normal workspace的schedulable route扩展到machine inventory中的全部enabled hart。首次formal entry
先prepare one-shot activation；kernel execution record成功进入Entered后，
authority对exact VMID执行本地全GPA closure并登记`active=resident=decision_hart`，汇编随后才发布hgatp。
旧`hfence.gvma x0,x0`已从entry删除，不能以刷新全部VMID代替身份绑定。

Device map/unmap只有在root已经发布、workspace/root匹配且没有pending mutation时才能从`resident_harts`
派生transport target；调用者、Device grant与普通IPC都没有hart mask入口。pending保存单调generation
operation、active/resident快照与range；commit/abort必须exact匹配，成功commit后执行`resident=active`。
M1 scheduler必须在同一owner补齐“进入hart先做VMID closure再登记active+resident；切出先离开旧hgatp
再只清active；pending期间禁止两者”的调度接线，不能新增第二份residency表。当前single-decision-hart
owner只证明Device leaf target的本地机制，属于尚未满足D121的migration debt；formal private transport也已把
lease/resolve与MMIO `7..=11`号operation接入同一owner。SoS侧register adapter会重建typed grant/
receipt并逐字核对；成功回复畸形、未知status或错误回复携带非零保留字时，保留可解码的exact aperture并
隔离整个transport generation。但Native
Device CapInvoke尚未把`Device=19`、Buffer descriptor、live caller和这个adapter组成production mutation
gate，DMA/interrupt/queue/reset的私有编码也未开放，因此仍不宣称用户可达的production MMIO已完成。

`runtime-native`已经补齐上述既定wire的窄客户端，但它只消除了真实driver手写寄存器图的风险。block/
virtio-rng在发布Ready前仍必须具备DMA pin/bind、interrupt delivery、queue quiesce/reset和
DeviceGenerationOwner整提交，不能把“MMIO客户端已存在”记作可服务driver。

## 5. DMA、Buffer 与 no-IOMMU bounce

MM-backed Buffer 是 MemoryObject 的 exact window；当前内核 inline `BufferArena` 仅供
不可变控制 descriptor，绝不能被当作 DMA page。MM 为 bulk Buffer 产生的 pin receipt
必须固定 object/page generation、window、owner/security scope、`Wired+Pinned`、
读写方向和 pin epoch。Device authority 只接受该 receipt，不接受 caller 自报物理页。
这里的“接受”不是检查 receipt 字段后直接建立 attachment：Device composite 必须通过
`DmaPinId` 向 live pin authority 重新解析 exact claims，原子保留该 pin 的单一 device-use
槽，并在最终发布前再次确认 pin 仍为 Live。receipt 是缓存观察，不是离线授权；旧 receipt
不能在 unpin/slot reuse 后重放。完整 pin authority、resident backing 与逆序 unpin 契约见
[`memory-service.md`](memory-service.md)“DMA pin 的联合权威与线性化”。

M1 boot-critical driver的第一份Buffer不走通用匿名分配，也不从control Buffer升级。block/rng package
必须各自留出machine policy批准的完整`ZeroedPrivate`专用mapping；driver StartCommit以后、Ready以前，
它以nonzero request id和`DmaWindowProfileKey`调用SystemMemory `AcquirePinnedDmaWindow`。SYSTEM MM从
authenticated sender和import registry定位exact mapping，MemoryControl v3再联合resident authority、
本代唯一DeviceGenerationOwner、target driver/device与HiveBase backing pin铸造DmaWindow Buffer。reply只Delegate
`Buffer.BindDma`，不传pin id、page list或物理地址。provider保留同一object reference用于result丢失重试，
所以相同request不会创建第二pin；旧`SOSMMDLY/v1`、caller自报BSS range、boot-private queue backing和
control snapshot都不能作为替代路径。

pin与Buffer publication不能拆成“先拿receipt、稍后有空再mint object”两步。kernel在任何HiveBase effect
以前先以exact `DmaPinId`预留一个不可见Buffer槽；这个槽没有可猜测的handle，也不能被普通control Buffer
占用。gateway不确定时pin/resident/operation和Buffer reservation一起保留，exact request恢复同一组事实；
只有terminal zero-effect才一起abort。pin变成Live以后，预留槽在同一kernel gate不可失败地变成
DmaWindow object。请求身份至少绑定`BootGeneration、target Process、request_id、profile_key`，所以相同
物理mapping但不同request/profile不能被错误折叠。plan还必须把target Device lease的
`WorkspaceResourceIdentity`与每个resident backing的同一身份全等绑定；OS `WorkspaceId`相等不能替代这项
HS代际检查。旧的独立`mint_dma_window(receipt)`入口不存在。

DMA attach 的可恢复提交顺序固定为：

1. pin authority 解析 live pin，核对 Device request 的子 window/方向/kind，并预留唯一
   device-use；
2. Device authority 预留 exact attachment，核对 live driver、lease/revocation/isolation；
3. HiveBase 对 exact lease + backing pin 建立 no-IOMMU bounce 或 IOMMU domain binding，
   返回 generational binding/operation fact；物理地址不进入 caller request；
4. kernel 验证 grant 与 pin/device/lease/window/direction 全等后，先不可失败地发布
   Device attachment，再把 pin-use 提交为 Attached。任何本地 fallible capacity 检查必须
   在 HiveBase commit 前结束；HS 已提交而本地未发布的 crash window 由 operation id
   reconciliation 清理。

这里必须区分两组相邻但不同的事务。第一组是SYSTEM MM建立/解除physical backing pin：本地
pin slot与resident page reservations全部成功后，kernel从本代唯一operation authority取号并在
第一次HiveBase调用前写入Prepared pin journal。prepare/commit/abort不确定或畸形committed grant
只会隔离gateway并保留journal；重试恢复同一resident witness与operation。只有exact terminal abort
能释放Prepared reservation。backing unpin则在确认零device-use后取号并写入Revoking，HS unpin、
resident detach或terminal release任一步失败都从Revoking/BackingDetached重用同号。

第二组是把已经live的backing pin绑定到某个Device lease/domain。它需要独立的mapping operation、
`DmaDeviceBindingId`和unmap operation，不能复用backing pin/unpin的operation，也不能把前一组完成
写成device已经能够DMA。这组事务联合三份不能互相替代的权威：HiveBase的device-domain binding、
kernel Device attachment和kernel pin-use。shared私有gateway契约固定以下跨层事实：

- `DmaDeviceBindingGrant`绑定exact `DmaDeviceBindingId`、Device lease/epoch、
  `WorkspaceResourceIdentity`、backing pin及其整页子范围、方向、mapping operation和
  `DmaDeviceAddress`；
- `DmaDeviceUnmapReceipt`绑定同一binding/lease/backing/mapping operation以及严格更大的
  unmap operation；
- `DmaDeviceAddress`必须页对齐且与长度相加不溢出；零地址本身是合法IOVA，不能被当作“无binding”
  sentinel。它只是exact binding存续期内写入设备descriptor
  的执行值，不是HPA/GPA、handle或可转授capability；binding终结后立即失效。

HiveBase使用bounded binding ledger，单向状态是`Prepared -> Live -> Unmapped -> Released`，
失败支路只有`Prepared -> Aborted`。prepare同时live-resolve exact Device lease与backing pin，
核对workspace、subrange和方向，再由私有backend建立IOMMU或bounce placement。prepare成功后才把
binding use登记到backing pin；只要状态仍为Prepared、Live或Unmapped，backing unpin都必须失败。
`Released`或`Aborted`保留generational tombstone供同operation幂等观察，只有更高generation才能复用
slot。map/unmap还共同推进该Device lease的gateway operation high-watermark，旧operation不能借
slot复用复活。PhysicalDevice lease另保留active DMA binding计数，从HS prepare登记到Aborted或
Released才扣除；`record_hardware_stopped`和lease release都要求计数为零，因而即使上层revoke
composite出错，也不能绕过binding ledger提前复用物理设备。

kernel composite先对live pin预留exact pin-use，再预留Device attachment。所有本地容量、driver、
lease、workspace、range、direction和no-IOMMU kind检查完成后，才从本代唯一operation authority
取mapping号并写入Prepared attachment。gateway不确定时，这两个journal共同保留；同一请求重入
会重建move-only pin-use观察并取回原attachment/operation。已经跨层后，generic abort和driver revoke
都不能擦除journal；只有gateway证明exact terminal abort且不存在HS binding，专用终结路径才在同一
mutation gate释放attachment与pin-use。committed grant必须与本地lease/workspace/backing subrange/
direction/operation逐项全等，否则隔离binding并保留journal，而不是把HS orphan伪装成零副作用失败。

普通 `DeviceAttachmentCommitReceipt` 不能让 Prepared DMA 变 Live；DMA 必须先绑定 exact
HiveBase DMA grant。detach必须先取得不可由VU导入的`DmaDeviceQuiesceReceipt`；它绑定exact
Device、lease/epoch、binding、pin与非零completion sequence，代表对应queue已停止新submit、
interrupt/completion已排空且device-side ownership barrier完成。正式receipt仅由原Device
Revoking slot保存的fn25 grant与exact LiveDma attachment私有派生；completion sequence沿用该
lease/revoke operation的稳定编号，不由外层填写，也不是随后unmap的operation。kernel把这份quiesce sequence和
新铸造的unmap operation固化到Live attachment后，先对Device detach与pin-use detach同时做无副作用
preflight，再调用HiveBase unmap。只有exact unmap receipt和terminal release均成功，才在同一kernel
mutation gate不可失败地删除两份本地事实。transport或release回复丢失时，Live attachment、pin-use、
quiesce sequence与同一unmap operation全部保留；HiveBase的Unmapped/Released tombstone必须对相同
receipt exact-idempotent，对不同identity拒绝。只有pin已无device-use、且HiveBase binding已Released，
SYSTEM MM才能启动memory-service中的backing unpin事务。

有 IOMMU 时，HiveBase 把 exact pinned pages 附着到该 DeviceLease 的 domain，返回
`DmaDeviceBindingId + device-visible IOVA`；backend必须为请求的整段subrange提供连续IOVA，
但物理页仍可离散。无IOMMU时，kernel和HiveBase双重拒绝`TransferredBuffer`直接绑定；只有
`DriverPrivateBounce`可以进入backend，而且backend还必须证明该range属于exact workspace、物理固定、
设备可达且形成隔离的连续device window，无法证明就结构化拒绝，绝不退化为回显resident GPA/HPA。
M1数据路径因此固定为：

```text
client Buffer (never DMA)
  -> driver validates ownership/range and copies
SYSTEM driver-owned Wired+Pinned bounce/ring
  -> exact DeviceDmaAttachment
physical device
```

设备写入 bounce 时，client 不能观察半完成数据；完成并验证 descriptor/status 后，
driver 才把结果复制到 WriteTransferred/CallerOwned client Buffer 并发布 completion。
跨 security scope 复用 bounce 必须在旧 DMA attachment、queue completion 与 CPU mapping
都结束后清零。queue/ring/bounce page 可由同一 SYSTEM driver 长期持有，但每次请求仍有
request generation/epoch，不能用“page 没换”接受旧 completion。

DMA detach 顺序为：停止新提交 → quiesce/reset device queue并取得typed receipt → 固化unmap
operation → 撤销IOMMU/device mapping并消费HS release → 同门删除DeviceDmaAttachment与pin-use →
MM backing unpin → 必要时scrub/release。
清 PTE 或杀死 driver 本身都不构成 DMA 已停止的证据。

## 6. block、UART 与 entropy 的窄数据面

### 6.1 block

Block resource service 向 client 发布版本化 block interface，而不是 DeviceHandle。每个
request 固定 `queue_epoch、request_id、operation、LBA、block_count、Buffer window、
ownership direction`。在占用 credit 或复制到 bounce 前，服务必须用 checked
arithmetic 验证：

```text
block_count > 0
LBA + block_count 不溢出
LBA + block_count <= capacity_blocks
buffer_offset + block_count * logical_block_size 不溢出且位于授权 window
```

`capacity_blocks`、`logical_block_size` 和必要 feature 是 driver 从当前 virtio config
读取、并绑定到 exact PhysicalDeviceId/lease epoch/resource revision 的可信事实；它们
不能来自 DTB 重复字段、RAM disk 常量、partition table、workspace quota 或服务配置。
设备报告的完整合法 LBA 区间都必须进入 block 数据面；QEMU backing image size 改变时，
重启后的新 BootGeneration 应得到新的 capacity fact，不需要同步修改 OS 常量。

VirtIO block 的 config `capacity` 恒以 512-byte sector计数；ScriptOS 发布的
`capacity_blocks` 按已协商 `blk_size` 换算，并要求总 bytes 可整除。boot adapter 与正式
driver都必须在 `ConfigGeneration` 不变的一次快照内读取 capacity/`blk_size`，不得把一半旧
config和一半新 config组合成 resource fact。D124 boot adapter必须执行成功的
`VIRTIO_BLK_T_FLUSH` 才能提交 boot-control；正式 driver的持久语义也不能把普通 write
completion冒充 durable flush。

这项 M1 要求只闭合**物理容量识别与完整 LBA 范围消费**。把新增物理余量授予某个
workspace、展示扩容选择并事务化修改 quota/grant 是独立的容量策略，后置于 M1；运行中
disk resize、自动扩容和既有持久格式迁移也不由 block driver 暗中执行。

queue credit与单次transfer bytes都必须有界；`Read`/`Write`携带exact Buffer window，且服务在占用
credit前按已批准`maximum_transfer_bytes`复核`block_count * logical_block_size`，不能只依赖Endpoint
外层budget或Buffer碰巧较小。`Flush`不携带Buffer或LBA但同样
占用一个credit并绑定request/queue epoch；禁止以零长度I/O或空handle伪装flush。物理DeviceLease epoch
只存在于kernel/HiveBase Device authority，VU既不能读取也不能在本地ticket中复制或自报。耗尽返回
结构化 backpressure，不覆盖 in-flight descriptor。完成只
接受当前queue epoch下仍Pending的exact request id；对应Device Wait/Ack、MMIO和DMA操作同时由kernel对
隐藏的exact DeviceLease重查。重复完成返回
AlreadyCompleted，旧 epoch completion 只清理/审计，绝不写 client Buffer。driver transport
reset/restart 必须在受信硬件 reset 成功后推进 queue epoch，但同一次 PhysicalDeviceLease 仍保持
原 lease epoch；VU ledger不保存该epoch，queue epoch也不能冒充lease replacement。reset
transaction 把结果未知的非幂等 write 标为明确的
`CompletionUnknown`，pending flush同样标记`CompletionUnknown`，不能自动重放。pending read可由
本地reset transaction终结为`Cancelled`；这两个reset-only结果不能由driver completion payload自报。

#### Block resource Endpoint v1

block数据面使用普通Endpoint/Invocation/Buffer，不新增BlockHandle、RequestHandle或第二套队列对象。
接口身份固定为：

```text
InterfaceId      [0x534f_5342_4c4f_434b, 0x0000_0000_0000_0001] # SOSBLOCK namespace
InterfaceRevision 2
OperationSetId    0x534f_5342_4c4b_0002
Read              OperationId(1)
Write             OperationId(2)
Flush             OperationId(3)
DescribeNamespace OperationId(4)
```

`DescribeNamespace`是normal namespace的窄provider observation，不是另一个Device config接口。请求固定为
零inline、零descriptor、零attachment；machine policy只把它发布给exact raw-store root。成功回复固定为
`[normal_capacity_blocks, logical_block_bytes]`，两者均非零，且block bytes只能是
512/1024/2048/4096。它不返回physical start LBA、PhysicalDeviceId、DeviceLease、lease epoch、protected
prefix或原始VirtIO sector capacity。driver只能从Ready前核对过的一次稳定config与D123 normal suffix派生
该值；同一provider generation内几何变化必须fail-stop，不能滚动回复。

#### C3 block driver root deployment contract

七根canonical前缀中block driver的root index为3，direct dependency为Audit（root index 2），
MM（root index 1）位于其StartAfter ancestry。它的 EntryContract 固定为 `SOS.BLK.BOOT.v1`，initial HandleTable 必须
按下列五项从 slot 0 起连续物化；slot 是这个 package/EntryContract 的私有启动 ABI，不是所有
driver 共用的全局 fd 表：

| slot | handle | source | exact contract |
|---:|---|---|---|
| 0 | ProcessSelf | 当前 root | ProcessSelf v2.1，只授予 `SnapshotControlBuffer` bit0 |
| 1 | block provider Endpoint | 当前 root | `SOSBLOCK/v2`，只含 Receive/WaitReceive |
| 2 | BootMonotonic Clock | machine facet | Clock v1，只含 ReadNow |
| 3 | Device | Frozen HiveBase inventory | QEMU boot block resource，Block、NoIommuBounce，MapMmio/BindDma/Control |
| 4 | SystemMemory client Endpoint | MM root | `SOSMMPRO/v1`，只含 Invoke |

Endpoint provider 与 Device 使用两个不同 symbolic resource key；前者标识 bundle 内唯一
`SOSBLOCK/v2` provider，后者只供 machine policy 把 signed intent exact-or-reject 地绑定到
`BOOT_BLOCK_RESOURCE_DIGEST`，二者不得因都指向“块设备”而混成一个命名权威。SystemMemory
client 必须精确指向 MM root 已发布的 provider key、interface revision 和 queue units，不能运行期
按名字搜索 MM，也不能由 driver payload 自报 source root。

machine invocation policy 只接受 direct、non-delegated、reply-bearing `Start`。Read/Write 的
transport shape 精确为 2 inline words、1 descriptor word和1枚 Borrow Buffer；Read/Write 的最大 child
rights 均为 `Read|Write`；Flush与DescribeNamespace精确为全零shape。四个operation的
`operation_units=1`、per-origin outstanding ceiling=1，资源 reservation 分别绑定最大 4096-byte
I/O、一个queue entry或零字节geometry observation；这不是物理 queue depth，也不能被 payload 放大。provider Endpoint 的
有界 queue units、每次调用时限和 BootGeneration-lifetime handle deadline属于 machine policy，
不由 service 在 Ready 时协商。

C3 M1 设备契约要求 `VIRTIO_F_VERSION_1 | VIRTIO_BLK_F_BLK_SIZE |
VIRTIO_BLK_F_FLUSH`，拒绝 `VIRTIO_BLK_F_RO`，选择一个 queue size 8 的 split virtqueue，并为
`DriverPrivateBounce/Bidirectional`预留一个 profile key 1、2页（8KiB）的 boot-resident DMA
window，单次传输上限4096 bytes。这里的页数和profile key只是package/machine allowlist事实；
具体 `mapping_index` 必须在真实 block ELF 经唯一 root producer 得出最终 `RootImagePlan` 后绑定，
不得先假定某个 `.bss` mapping 或为方便测试硬编码 index。该mapping必须是独占、Wired、private、
zero-initialized、不可与普通data/stack/其他mapping别名的完整 PT_LOAD；这要求真实driver linker
layout提供可验证的专用segment，而不是把任意全局数组称作“DMA区”。

block ReadyContract 的摘要必须绑定上述五个canonical handle、两个service interface/opset、
provider/client rights与时限、Device/Clock revision和rights、queue/DMA/feature/transfer ceilings。
但摘要不是初始化成功的替代品：root只能在MMIO映射、DMA acquire+bind、feature negotiation、
queue初始化、interrupt Wait/Ack路径、首轮config快照和D90逆序清理责任全部建立后提交 Ready。
Native runtime 提供的typed Device Wait只解码`InterruptPending|Terminal`及sequence观察；ack仍须
重新呈示同一Device handle和观察到的exact sequence，Wait结果本身不是中断capability。

四项operation都只能由sealed policy允许为direct、non-delegated、reply-bearing `Start`。调用者身份只取
kernel-minted `ReceivedCallerIdentity`；request中没有PID、Process、Workspace、package或“代表谁调用”字段。
provider必须在占用credit前用自身assembly/resource policy校验origin，不得把raw handle、CallId或
request payload当身份。

`Read`和`Write`的canonical request形状固定为：

```text
inline_words[0]      LBA: u64
inline_words[1]      block_count: nonzero u32（高32位必须为0）
descriptor_words[0]  buffer_offset: u64
attachment[0]        exact one Buffer, TransferMode::Borrow
```

`Read`表示设备向client Buffer写入，因此attachment精确请求`Buffer.Read | Buffer.Write`；RISC-V没有
可用的write-only leaf，`WriteTransferred`的provider mapping是RW，grant必须如实覆盖实际可访问集合。
`Write`表示设备从client Buffer读取，但同样以`WriteTransferred`独占转交原页，attachment也精确请求
`Buffer.Read | Buffer.Write`。业务只读取输入不改变RW provider mapping的实际权限；owner在原Invocation
完成收取并成功Close前不得访问该页。attachment的absolute deadline与Invocation deadline相同，operation
budget为1、delegation depth为0。这里的`Borrow`只描述Invocation lifetime，不能被解释成普通共享映射：
SYSTEM MM预先封入两个Buffer generation的`WriteTransferred`决定provider PTE权限。IPC bulk
outer gate还必须要求child grant rights与sealed mapping access精确相等；只有maximum-rights policy不够，
因为把request rights收窄为0却仍发布RO/RW PTE会使capability事实与真实访问不一致。
形状与operation不匹配、rights缺失或夹带`BindDma`、`Move/Delegate`、Send、第二枚bulk Buffer都必须在handle/PTE/credit
effect前拒绝。

`Flush`的canonical request严格为零inline、零descriptor word、零attachment；它没有LBA和Buffer，仍占用
一个queue credit。零长度Read/Write不能冒充Flush，带空Buffer的Flush也不是另一个合法编码。
`DescribeNamespace`使用相同零shape，但由不同OperationId和只对raw-store发布的machine rule区分；它不进入
virtqueue、不占用block request credit，也不能被普通block client探测。

caller提交的control Buffer只承载上述一个offset word与一条Borrow attachment记录。Receive后，client侧
raw Buffer handle已经转换成provider table中的Invocation-scoped local handle；两者数值没有跨进程相等
语义，也不能持久化后重放。wire尤其不允许声明下列事实：

- `queue_epoch`与`request_id`；Device lease epoch则完全不进入VU数据面；
- Buffer authorized length、custody mode、provider GVA或mapping generation；
- capacity、logical block size、PhysicalDeviceId、DMA address或bounce placement；
- adapter-local `BufferTransferId`。

前两类VU事实的唯一组合点是受信Endpoint–Buffer adapter；physical Device identity/lease继续只由kernel
Device authority在每次Device操作与terminal closure中组合。固定顺序是：

1. 解码canonical envelope并认证kernel-minted origin；
2. 对信封中的exact provider-local Buffer handle执行Native ABI v5.1
   `Buffer::DescribeLocalWindow(OperationId=1)`；kernel在同一formal runtime gate核对`Buffer.Read` grant、
   deadline/revocation、当前Live provider Process/AddressSpace与`Published` custody，并只返回kernel-minted
   GVA、window length和`RO(0x1)|RW(0x3)`观察；请求没有任何字段可以覆盖这些值；
3. adapter把同一Invocation/Buffer attachment、观察结果与自己的live transfer ledger绑定，生成不可授权的
   `BufferTransferId + BoundBufferWindow`投影；`BoundBufferWindow`的length/custody只能从kernel观察派生，
   不能由service自报。Read只接受RW/`WriteTransferred`，Write只接受RO/`ReadBorrowed`，不匹配时在queue
   credit前返回InvalidRequest；随后块队列才执行LBA、乘法、offset/window与credit检查；
4. 每次bounce copy或completion重新经同一live transfer关联定位mapping，不能因先前保存了GVA或长度就跳过
   Invocation/custody检查；
5. device completion只可把Pending ticket推进为Success或DeviceError；reset authority才可产生Cancelled或
   CompletionUnknown；
6. provider以原ReplyHandle提交scalar-free、attachment-free结果。kernel先按IPC唯一事务撤provider mapping、
   归还resident/owner mapping并关闭BorrowScope，随后才发布Invocation terminal。

provider本地的正式相关机制是固定容量`BlockEndpointAdapter<N>`，不是hash map、CallId capability或第二套
IPC队列。它在caller已经通过resource policy认证后，消费完整Received信封和第一次
`DescribeLocalWindow`观察；slot正文绑定`(call slot,generation,audit trace epoch,sequence)`、provider-local
Buffer raw generation、原Invocation deadline、完整canonical `BlockRequest`与GVA/length/access观察，再生成
`BufferTransferId(slot,generation)`。同一call或同一Buffer handle已有live关联时拒绝，adapter容量不足在
queue前返回QueueExhausted。transfer预留与`BlockQueue::submit`属于一个service-local原子门：LBA/window/
credit拒绝时恢复同一不可见generation，只有queue成功才发布Active关联；Flush没有Buffer，因此不占
transfer slot。`submit`只把queue slot推进到`Staged`，此时descriptor和`avail.idx`均不得对设备可见；
最终Buffer revalidation、bounce准备或transport preflight若失败，可用exact ticket执行
`withdraw_staged`并无副作用归还credit。驱动必须在发布`avail.idx`之前先执行`mark_dispatched`；一旦进入
`Dispatched`，即使尚未观察到completion也不得再撤回，只能由正常completion或已确认的hardware reset
终结。这样未发布且已撤回的Write可以准确返回`Unavailable`并保证零设备效果，不会被伪报为
`CompletionUnknown`；reset碰到仍为`Staged`的防御性残留时只产生`Cancelled`，只有已`Dispatched`的
Write/Flush才保留unknown effect。`Unavailable`数值本身不携带发布阶段：RawStore只可在provider明确保证
Write没有发布设备效果时凭该结果恢复原owner，不能把“没有收到Success”当作零效果证明。

driver准备每次copy、bounce或completion前，必须用queue中原request的transfer id取回exact BufferHandle和
原deadline，重新调用`DescribeLocalWindow`，然后把fresh observation交回adapter逐字段比较。GVA、length或
access任一漂移都不得用fresh值覆盖baseline继续执行；slot越界、generation旧值，或LBA、
block count、buffer offset、operation/window任一不匹配同样是StaleTransfer。发布前的复核失败可撤回
`Staged`并返回零效果的`Unavailable`。发布后的Read即使复核失败也不能向caller copy；这不等于磁盘Write
没有效果。已`Dispatched`的Write即使在completion后复核失败，也不能用`Unavailable`授予RawStore零效果恢复；若现有状态
无法表达复核失败与可能已发生的效果，provider必须沿原效果未知/fail-stop边界终结，不能提交可恢复的
普通回复。Flush没有Buffer复核，非Success也不授予恢复。device completion只把queue推进Completed，不释放transfer；reset产生的
Cancelled/CompletionUnknown request也继续保留关联，直到相应Reply terminal事务成功后才
`release_after_terminal`并推进slot generation。当前该host/cross mechanism尚未持有ReplyHandle，也不代替
caller resource-policy认证；production block root必须把这两个真实事实接入同一runtime gate，不能用
“已经有call identity字段”冒充认证或terminal receipt。

provider status固定为`Success=0、InvalidRequest=1、NotAuthorized=2、QueueExhausted=3、DeviceError=4、
Cancelled=5、CompletionUnknown=6、Unavailable=7`。reply的两个inline word必须全0，不能返回Buffer、ticket、
LBA或“实际字节数”作为第二权威；该规则适用于Read/Write/Flush以及DescribeNamespace失败。
DescribeNamespace成功是唯一例外，必须由独立typed decoder只接受上述两个geometry word且无attachment。
exact Invocation已经是client侧唯一相关对象。transport/delivery
KernelStatus仍与provider status分域，不能把ProviderDead、DeadlineExceeded或attachment delivery失败伪装成
设备业务错误。

截至2026-08-28，shared authority-free codec、C3 root/slot/ReadyContract常量与对抗解码已包含四项operation；
machine Endpoint policy追加零shape Describe规则，runtime有typed Start与独立typed geometry Reply，真实block
driver在caller认证后、adapter/queue/virtqueue之前直接从Ready时封存的normal capacity与block bytes回复。
I/O adapter明确拒绝Describe，因此它不可能误占queue credit或产生descriptor。raw-store initial client
artifact尚未形成，故该operation仍不能据此宣称production BootGeneration中已有调用方可达。
machine source和packaging已能从同一typed输入生成exact五项InitialHandlePlan及其Endpoint/Clock/Device
publication policy，`runtime-native`提供typed Read/Write/Flush/Describe Start、分型Reply和Device Wait/Ack
构造，`scriptos-system-services`只在受信adapter呈示`BoundBufferWindow`后才把wire转换成既有block queue
request。root producer的`block-v1.1` admission现要求driver linker给出唯一8KiB、zero-file-byte、RW+NX
专用`PT_LOAD`及exact absolute start marker，并导出mapping index；QEMU C3 machine source只从该index构造
profile-key-1、两页、DriverPrivateBounce/Bidirectional profile，不接受越界index。真实
`scriptos-block` binary已经消费这个闭包：它经MM服务取得MMIO reservation与exact两页pinned DMA
window，经Device Map/Bind后激活modern VirtIO queue，查询上述normal suffix，随后才提交Ready；单
in-flight循环已经把Endpoint caller、Buffer revalidation、bounce、descriptor发布、Wait/Ack、used/status
核对和reset结果接入同一状态机。formal verifier会交叉构建普通Native ELF与driver linker ELF，并让
`block-v1.1` producer实际生成plan/image/provenance。仍未完成的是完整BootGeneration producer对第三root
package的消费和formal production trap可达性；因此当前证明的是可验收artifact与root机制，不是QEMU中的
第三root已经启动，更不能用host fixture替代Device/Endpoint authority。

### 6.2 UART/console

UART driver 持 DeviceHandle，Terminal Provider 只获得 ByteSource/ByteSink 或更窄的
seat interface。控制台输入携带 source/session epoch；切 workspace、driver restart 或
seat rebind 后的旧字节不能注入新 session。console emergency path 只供 kernel/HiveBase
诊断，不是普通 shell 的 raw getchar 旁路。

### 6.3 virtio-rng

virtio-rng driver 是直接持有DeviceHandle和pinned DMA window的SYSTEM TCB；Entropy Service不获得
DeviceHandle、PhysicalDeviceId、DeviceLease、lease epoch、MMIO地址、DMA地址或reset权。C3使用pull
接口：rng root发布唯一`SOSENTSR/v1` provider Endpoint，后启动的Entropy root只获得指向该exact
Endpoint的Invoke client。调用者身份由kernel盖章；driver只接受本BootServiceSet中exact Entropy
`RootRoleId`，并要求`origin == current_sender`、direct Own Start、无delegation。普通应用不能通过
payload伪造source identity，也不能把另一条Endpoint的结果送入该source ledger。

接口revision 1只有`FillBatch=1`。请求没有inline payload，descriptor中只有一个Buffer offset和一个
`Borrow + Read|Write` Buffer attachment，固定请求4096字节。RISC-V没有合法的write-only user leaf，bulk
IPC又要求child grant与sealed mapping access全等，所以RW是当前ISA上最窄可表达的可写窗口；接口语义仍只
允许driver写入结果，不能把Read权解释成另一个读取operation。reply不返回Buffer、
Device事实或健康分数：成功固定为`Success + [source_epoch,batch_sequence]`，两项都必须nonzero；所有失败
固定为`[0,0]`。source epoch在driver实例内从1开始，每次已确认的transport reset后严格增加，sequence在
新epoch从1重新开始并在每个完整batch后增加。Endpoint/Process generation来自capability graph与IPC
audit，不复制进业务payload；物理lease始终只在Device/HiveBase账本中。Entropy Service用exact client
Endpoint、reply epoch和严格递增sequence做本地重放/换代判断，不接受调用者自报driver或lease epoch。

启动与Ready边界固定为：SYSTEM MM Reserve device layout → Device MapMmio → SYSTEM MM
AcquirePinnedDmaWindow(profile-key 1) → Device BindDma(`DeviceWrites`) → modern VirtIO reset/
feature negotiation/queue activation → BootRoot Ready。initial handle table是dense五槽：
`ProcessSelf / SOSENTSR provider / BootMonotonic Clock / entropy Device / SOSMMPRO client`。专用driver
mapping固定两页RW+NX、`ZeroedPrivate + DriverPrivateBounce`；第一页保存queue，第二页保存私有sample。
DMA页绝不直接映射给Entropy Service，driver只在设备完成后从私有sample复制到调用方Buffer。

VirtIO entropy设备允许一次completion只填充descriptor前缀，所以driver必须读取used length。每个
device-writable descriptor只覆盖尚未填充的suffix；`used_id != 0`、`used_len == 0`或
`used_len > remaining`都使当前transport reset、整批丢弃且返回`DeviceError`。合法partial completion在
同一Invocation deadline内累计，只有恰好收齐4096字节并第三次确认调用方Buffer的GVA/length/access与
dispatch前观察全等后，才把整批复制到client并回复成功。deadline/clock epoch失败、transport drift、
Buffer observation漂移或reset都不得复制partial bytes，也不得推进成功sequence。

rng driver只证明“样本来自该generation授权的设备路径”，不做continuous/randomness health test，不给
样本记entropy bits，也不发布`CryptoReady`。重复块、全零、启动样本、reseed阈值、降级状态与consumer
admission全部由Entropy Service按[`time-and-entropy.md`](../kernel/time-and-entropy.md)处理。driver Ready
因此只表示Device/MMIO/DMA/interrupt/queue和provider Endpoint均可工作，不表示系统已有安全随机数。

截至2026-08-28，`scriptos-rng`已经以ScriptOS Native custom target构建真实RV64 ET_DYN，专用linker和
`rng-v1.1` producer共同验证唯一8KiB DMA `PT_LOAD`并生成plan/image/provenance；shared wire、typed runtime
client/reply、machine handle/Endpoint/Device/DMA policy及partial-completion hostile tests均已落地。它仍只
是不可达root artifact：C3 exact六根profile尚未在D90 production closure与Entropy真实Ready/service loop
之后原子进入`MachineGenerationManifest`、signed bundle、raw image和formal trap route，当前QEMU不能
宣称第四root已Ready。Package Store/Identity/Credential/bootstrap assembler只在C4的新exact十根
generation中加入，不是C3的占位依赖。禁止为单独演示rng而增加旁路、占位Entropy root、物理lease payload
或第二套dispatcher。

## 7. revoke、driver death 与 D90

Device lifecycle 为单向状态机：

```text
Vacant -> Live -> Revoking -> Revoked -> Vacant(next generation)
                         \-> Quarantined
```

- revoke operation来自本BootGeneration唯一`DeviceGatewayOperationAuthority`；`Live -> Revoking`
  发生在首次HiveBase effect之前，绑定exact Device、driver exit、physical lease generation/epoch和
  一个per-Device operation。一个driver的多个Device不得共用同号；
- `Live -> Revoking` 推进revocation epoch并拒绝新MMIO/DMA/interrupt/queue建立；已有Live
  attachment仍可携带更高operation走逆序unmap。Prepared owner必须先由原事务终结，revoke不清理；
- 对带WaitSource的Device，进入这一转换的唯一前缀是：对全部本地fallible检查做preflight，以
  `(u64::MAX, Terminal)`一次发布并终结全部registration，把facet推进为Closing，再在Device slot内固化
  exact exit/revoke operation。已经Waiting的Thread只wake一次；仍Registering的Thread由自己的commit路径
  观察Terminal。此后新的wait、claim publication和Native ack全部拒绝；
- Revoking 期间逐项消费 MMIO unmap、DMA quiesce/unpin、interrupt detach 和 hardware
  reset receipt；任一陈旧或错设备 receipt 均拒绝；
- **quiesce与release分开（2026-09-08）**：driver被冻结并关闭新提交后，HiveBase在原
  `Revoking` lease内记录同一revoke operation的硬件静止事实。此时允许MMIO/DMA attachment
  计数非零，physical owner、DMA backing与pin全部留存；成功事实只证明queue/reset/IRQ闭合，
  不产生stopped/released grant。原operation成功重试不重复硬件，错误身份在触碰backend前拒绝。
  之后逐项解绑，全部计数归零才进入`Revoked -> Released`。不增加独立quiesce authority或进度游标。
  backend的可失败阶段可以做可重试reset和完成观测，但不得消费物理claim或释放资源；不可失败
  尾段完成route/claim关闭后，同门记录quiesce。超时或未知结果保留原owner，禁止把写入reset命令
  当成DMA已停止。正式fn25已接入QEMU reset/PLIC与kernel grant记录；fn24复用同一backend。全设备静止后，每轮逐项解绑原DMA/MMIO
  attachment。整代退出还须先terminal revoke原DmaWindow，再在解绑后完成原custodian pin的
  backing unpin/release及resident DMA attachment移除，随后才执行fn24和driver级receipt。
- HiveBase lease同时统计Prepared/Live/Unmapped的MMIO aperture与DMA binding；两类计数、interrupt/
  queue use均为零且平台backend已quiesce/reset，才能产生stopped grant。terminal release进入绑定
  exact lease/epoch/resource revision/revoke operation的`Released`幂等墓碑，并返回不同于stopped fact的
  `PhysicalDeviceReleasedGrant`；回复丢失用同tuple重试；
- kernel本地attachment为零、验证stopped grant且HiveBase terminal release成功后，单个Device才进入
  `Revoked`。对带interrupt facet的Device，kernel还必须先核对source仍为exact Terminal snapshot且registration
  已清空，在同一不可失败本地commit中销毁source、推进其generation并把facet变为Unarmed。kernel只把
  `PhysicalDeviceReleasedGrant`联结成`DeviceReleasedReceipt`，不能把较早的stopped grant代签为释放完成。
  全部属于该driver的Device都到达这个终态后，Device authority才生成opaque
  `DriverDeviceReclaimReceipt`；receipt没有可伪造或复用的driver级revoke sequence；
- 正式lifecycle消费driver receipt时，由ObjectAuthority联合核对原pin journal和Buffer arena：
  同custodian不得残留Prepared/Live/Revoking/BackingDetached pin或非terminal DmaWindow。
  terminal Buffer只保留已有引用，后续MM provisioning/driver HandleTable关闭负责释放，不能
  强制清空引用来伪造资源闭包。pin归属沿用`PinnedDmaBufferReceipt.custodian`，Device use解绑后
  仍可恢复；不增加driver到pin的第二份映射。
- lifecycle 只接受 receipt 中 exact Process/exit operation，然后才允许记录
  Device reclaim domain；记录与 Device authority 消费同一 receipt 处于一个外层 gate，
  receipt 未被消费前，即使最后一个 DeviceHandle 已 Close，object slot 也不得复用。PM
  不能根据“driver 已死”或空 payload 代签；
- D90 finalize 必须同时具备 HandleTable、AddressSpace、按需 IPC 和按需 Device receipt。
  DeviceHandle 的最后 Close 只释放内核引用，不替代硬件 teardown；
- 无法安全 reset/quiesce 时进入 Quarantined，相关 pinned page、address 与 device slot
  一并隔离，系统可以终结进程但不能把资源发给下一 driver。

正常 Close、driver 自愿停止、provider crash、workspace restart 和 hot unplug 都复用
同一事务。machine 全局 shutdown 可在所有 workspace freeze 后使用平台 reset 作为最终
终止手段，但不能把这个 shortcut 用于运行中的 workspace/driver restart。

## 8. 对抗性验收与当前迁移边界

DEV-1 至少覆盖：DTB 中每个 supported enabled 设备都有唯一分类与消费对象；多个
virtio-blk 节点逐个绑定各自 config capacity；普通 VU 无 DeviceHandle 时 MMIO/整盘失败；错 driver/cross-workspace/
stale generation/lease epoch 失败；DeviceHandle 不能经普通 IPC 转交；MMIO window 越界
或重叠失败；非 Pinned、错 owner、越 Buffer window、方向不符的 DMA 失败；no-IOMMU
client page 直 DMA 失败；queue exhaustion、越界 LBA、重复/陈旧 completion 失败；driver
death/revoke 等待 exact teardown receipt；UART source epoch 与 virtio-rng source epoch
不可伪造。

当前 POC 的 HiveBase 2MiB 全设备映射、VS 内核给全部 VU 的 U=1 RW MMIO、caller 自报
DMA GPA/HPA、独立 DTB 解析、固定 virtio aperture/slot 扫描与固定 RAM disk 都是 C7
一次切换时删除的迁移债务。DEV-1
在此之前建立 closed-world target authority 和测试，不为旧路径增加 bridge、双 dispatcher
或“临时可信”豁免；债务计数只能下降不能上升。

2026-10-19 源码现状核对：生产初始化在 Frozen inventory 后已调用
`arm_production_device_generation`，沿原 `Vacant → Armed` 槽保留唯一 operation authority、
session 与 control token；arm 本身不启动 root、开放 trap 或标记 driver Ready。
原 resumable idle 与 RV terminal idle 均已调用资源 pipeline 中的 Device progress。
这些现有调用路径不等于实际 HS Stop/IRQ/DMA、adapter 与独立 Ready 公平进展的联合运行证据；
DEV-1 和既有 Device retry 验收保持开放。下述带日期的“未 arm/不可达”描述保留历史含义，
不能作为当前缺少 arm 或 idle 接线的结论；本次只校正状态描述，不变更设备授权或验收契约。

截至 2026-08-26，closed-world host mechanism 已实现 `Device=19` 解码、exact
driver/lease/AS binding、MMIO/DMA generational attachment prepare/commit/abort/detach、
no-IOMMU bounce 限制、driver revoke/stop/reclaim receipt、提前 Close 不复用、D90 联合
receipt gate、per-Device中央operation journal、Revoking期既有attachment解绑、HiveBase
MMIO/DMA双use计数与exact-idempotent physical lease release墓碑，以及正式
`scriptos-system-services` 中唯一的 block
LBA/buffer/credit/completion epoch，以及真实rng root自己的source epoch/sequence；冻结的 legacy
`sos-services` 不再导出这份状态机。block request 以封闭类型区分 Read/Write/Flush，
reset-only Cancelled/CompletionUnknown 不能由 driver completion 伪造，BufferTransferId
只关联 adapter 已保留的 live Buffer attachment而不单独授权。现代VirtIO MMIO Version=2的
reset/feature negotiation/split-queue activation/interrupt closure纯机制只有`virtio-mmio-core`一份；
block config、checked geometry、descriptor plan与completion shape继续只在`virtio-block-core`。
这些core不持Device/MMIO/DMA/interrupt/LBA authority，不保存
queue/request epoch或journal，也不向冻结的
Version=1 `virtio-blk`提供兼容重导出。physical grant 与 kernel driver binding 已拆为不同权威事实：HiveBase bounded
lease authority、authenticated VS→HS gateway transport、kernel one-shot activation permit、
live `SealedCaller`/AddressSpace 联结、失败回滚与幂等 consumed result 已有 host/cross
mechanism；gateway rollback 不能确认时整条 gateway generation fail-closed，禁止继续发放
lease。device-only VS PTE owner、AddressSpace
`DeviceReserved/Prepared/DeviceLive/DeviceClosing/Released` projection ledger、HiveBase
bounded GPA aperture authority 和G-stage map/reverse mechanism也已形成host/cross
机制，包含 HS 已提交重建、VS-first 后 HS 失败重试、恶意 GPA alias 隔离测试。DMA pin
正式契约已经收束为 SYSTEM MM policy、ResidentPage exact page set、HiveBase physical
backing pin 与 Device attachment 四份真值；receipt 必须 live-resolve，不能自证。bounded
kernel pin/resident recycle ledger、HiveBase backing-pin authority、opaque shared grant 和
可重试 pin/unpin composite 已有 host/cross 证据；pin/unpin已接入代际operation authority，
不确定commit与malformed HS grant会保留exact Prepared journal，HS terminal release失败保留
kernel tombstone且不发生pin ABA。Device-domain DMA binding也已有shared opaque grant/address/
unmap receipt、HiveBase bounded `Prepared/Live/Unmapped/Released` ledger和kernel三权威map/unmap
composite：不确定map保留attachment+pin-use+同operation，typed quiesce与unmap operation在HS调用前
持久化，terminal release后两份本地事实同门不可失败删除；no-IOMMU在kernel和HiveBase都只接受
driver-private bounce。Device revoke host composite也已取消本地sequence和多lease共用operation，
并在HS stable release之后才发布本地Revoked事实。当前不可达候选已直接切换为exact 56-byte descriptor，
Map/Unmap typed adapter、单调mapping-key高水位、Released tombstone以及move持有operation namespace与
private session的`DeviceGenerationOwner`已有host证据；同key Live/Released重试都不会重复触发gateway，
driver身份还额外绑定StartFact lifecycle epoch与AddressSpace。descriptor中的非零
`VirtualLayoutReservationId`现在必须全等消费SYSTEM MM已投影的AddressSpace generation、GVA、length与
permissions；projection随Map/Unmap推进并在MM acknowledgement前持续阻止D90/ABA。48-byte decoder已删除。
该owner仍故意尚不可从production trap到达。production aggregate现已有`Vacant → Armed → Live`槽，可从
Frozen ledger一次持续持有唯一operation authority、session与control token；当前缺失的是formal raw producer
真正驱动这次arm以及后续PM/MM/Device StartCommit，而不是再定义一份owner。formal raw-boot owner现已
持有manifest-bound Device GPA profile与预留L1/L0 target，代码也已有尚不可达的真实4KiB leaf
backend、generation-scoped residency/shootdown authority与formal private MMIO transport；但
IOMMU-or-bounce implementation、production SYSTEM resource-service/Memory/Buffer Endpoint adapter、
interrupt route，以及BootGeneration owner/初始handle/trap adapter的原子可达切换仍未接线。这些缺口
存在时 DEV-1 只能是 `ACTIVE`，不能标为 VERIFIED。

D121 inventory/consumer 切片随后已把 RAM/hart/device 的平台输入收束为同一个
`PlatformInventory`，并以局部构建、完整验证、一次发布的方式进入 `Discovered`。device
authority 只按 inventory exact node 建立 UART/virtio physical records，空 virtio transport
保留事实但不生成 PhysicalDevice；gateway 在 `Frozen` 前统一返回 WrongState。这个切片
没有改变上一段的完成判定：BootGeneration bind/freeze的production owner接线、unknown nonzero device 的显式
最终分类、config/resource revision、正式 G-stage/backend pin transport、interrupt route 和
SYSTEM Endpoint/Buffer adapter 仍缺失；新 MMIO authority 不接旧 2MiB runtime，旧 VU
全局 MMIO 映射仍只由冻结回归路径持有并等待 C7 删除。
