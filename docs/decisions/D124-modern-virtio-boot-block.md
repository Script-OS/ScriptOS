# 现代 VirtIO boot block adapter（D124）

> 状态：**已确认**（2026-08-25）。本文收口 D123 的 protected boot I/O 如何落到
> QEMU `virt` 的块设备。`boot-slot-v1.1`/`boot-control-v1.1` 中的 `v1` 是 ScriptOS 持久格式
> 版本，不是 VirtIO legacy transport。资源发现仍以
> [`D121`](D121-dtb-resource-adaptation.md) 为准，protected store authority 仍以
> [`D123`](D123-boot-store-control-authority.md) 为准。

## D124：production boot path 只实现现代 transport

ScriptOS 的 production boot block adapter 只接受 VirtIO MMIO `Version == 2`。它不实现
`Version == 1`，不读写 `GuestPageSize`、`QueueAlign`、`QueuePFN`，不提供 legacy fallback、
双 transport dispatcher、运行时兼容开关或“先试 modern、失败再试 legacy”的探测路径。
旧 `crates/virtio-blk` 与旧 QEMU harness 中的 Version=1 流只是在 C7 前冻结的 Git 回归证据，
不能接入 D121 resource fact、D123 protected authority、BootGeneration 或正式 block service；
C7 与旧 runtime 一起删除。

这不是“当前先不兼容”的临时裁剪，而是目标架构边界。将来接入真实平台时，如果平台没有
现代 VirtIO transport，应增加该平台自己的正式 driver/profile，而不是在本 adapter 内恢复
历史兼容分支。

现代 transport 的协议机制只有一份，位于无权威、`no_std` 的
`virtio-block-core`。它只处理 Version=2 身份检查、feature negotiation、稳定 geometry
snapshot、split-queue register publication、DRIVER_OK、reset、queue notify、interrupt closure，以及
单个 direct READ/WRITE/FLUSH 的 checked geometry、descriptor plan 与 completion shape；
输入只有调用方已选择的 policy、exact device-visible queue addresses和一个借用的MMIO register
adapter。它不发现设备、不映射MMIO、不分配或pin DMA、不持有DeviceHandle/PhysicalDeviceId、
不解释protected LBA，不保存queue/request epoch或journal，也不产生lease/quiesce/durability receipt。
传入core的地址只是wire value，不能反向证明调用方持有DMA mapping。HiveBase boot adapter与未来VU
block driver必须复用这份机制，各自在外层保留自己的Device、memory、interrupt、fence和request-lifetime
authority。冻结的`crates/virtio-blk`不重导出或调用该核心，避免把legacy runtime变成兼容入口。

## 1. 设备准入与 feature 契约

在任何 slot/control I/O 前，HiveBase 必须把一个 exact D121 transport resource 与以下 config
事实联合验证：

- magic 为 `0x74726976`，MMIO `Version == 2`，`DeviceID == 2`；
- `VIRTIO_F_VERSION_1`（bit 32）、`VIRTIO_BLK_F_BLK_SIZE`（bit 6）和
  `VIRTIO_BLK_F_FLUSH`（bit 9）全部由设备提供；
- `VIRTIO_BLK_F_RO`（bit 5）未提供，否则该设备不能承担 boot-control/candidate 写事务；
- queue 0 的 `QueueNumMax >= 8`；queue 0 是唯一使用的 queue；
- `blk_size` 是 512/1024/2048/4096，且 capacity（始终以 512-byte sector 表示）换算为
  bytes 后能被 `blk_size` 整除；换算和所有 LBA end 都使用 checked arithmetic；
- 读取 capacity 与 `blk_size` 时以 `ConfigGeneration` 前后相等为一次稳定快照；有界重试
  仍不能稳定则拒绝设备，不能混合两代字段。

adapter 只协商 `VERSION_1 | BLK_SIZE | FLUSH`。设备可以提供其它未知或后续 feature，driver
不选择它们；M1 不协商 `MQ`、packed ring、indirect descriptor 或 event index。feature negotiation
必须遵守 reset → ACKNOWLEDGE → DRIVER → write exact driver features → FEATURES_OK并回读确认 →
配置 queue → DRIVER_OK。任一步失败都 reset device并关闭本次 bootstrap ownership，不产生
可绑定到 `Bound` 的动态 `BootBlockResourceFact`、attempt receipt 或 source lease。D121 已从
DTB 发布的 `Discovered` hardware facts 保留为失败诊断事实，并随 inventory 进入
`Failed(reason)`；它们不得被解释成可用 production resource。

feature policy由调用方显式提供给共享核心：required/optional/forbidden三组必须互斥，queue size
必须是非零、至多32768的二次幂，且required必须包含`VERSION_1`。D124 boot profile的optional为空、
forbidden只含`RO`；因此设备额外提供的未知feature永远不会被意外协商。queue placement只接受
nonzero且分别满足descriptor 16-byte、driver ring 2-byte、device ring 4-byte对齐的设备地址；这些
检查还按actual queue size checked计算三段完整span（包含尾部event field）并拒绝任意重叠；它们只
证明wire形状，不把数值升级为DMA authority。

缺少 `FLUSH` 不是性能降级。D123 的 inactive control-page full write 只有在同一 queue 的
`VIRTIO_BLK_T_FLUSH` 成功完成后才形成 durable commit；没有该 feature，NORMAL boot 必须在
首个 protected I/O 前失败。read completion 不能冒充 write persistence，host page-cache 或
QEMU 进程仍存活也不能替代 flush 证明。

## 2. 有界 queue 与内存所有权

M1 adapter 使用 queue 0、8-entry split virtqueue，任一时刻至多一个 in-flight request。请求
journal 本身是非阻塞状态机：`submit(Staged) -> mark_dispatched -> publish avail.idx ->
QueueNotify(0) -> poll_completion -> retire`；timer deadline
polling或 IRQ wake 只是上层完成策略，不得复制 descriptor/request 状态机。READ/WRITE 各使用
三个 direct descriptor（16-byte request header、data、1-byte status）；FLUSH 的 `sector=0`且不带
data，只使用 header+status 两个 direct descriptor。不使用 indirect descriptor。ScriptOS 固定
descriptor 0为header、descriptor 1为READ/WRITE data、descriptor 2为status；FLUSH使用`0 -> 2`，
descriptor 1不进入该chain。core只给出这个形状，descriptor table写入、DMA fence、`avail.idx`发布、
request id与queue epoch仍由外层journal负责。

`Staged`是descriptor发布前唯一可撤回状态：最终Buffer mapping revalidation、bounce copy或transport
preflight失败时，exact ticket可无副作用归还credit。`mark_dispatched`必须早于`avail.idx`的release发布，
使设备最早可见请求时journal已经保守承认effect可能发生；此后禁止withdraw。已Dispatched的Write/Flush
在reset后才可产生`CompletionUnknown`，未发布请求不得因为queue内部缺少状态而被错误升级为未知持久化
效果。

queue、request与 bounce 固定来自一个 exact 8KiB、4KiB aligned 的 boot-reserved reservation：
descriptor table 为 128 bytes，available ring按现代 split-ring完整尺寸 `6 + 2*q = 22` bytes，
used ring为 `6 + 8*q = 70` bytes；即使不协商 `EVENT_IDX`，尾部 event字段也只是不解释，不能从
allocation中删掉。其后固定保存 header/status与 4096-byte bounce。CPU private mapping与
device-visible DMA address必须由 reservation authority分别给出，adapter不得假设 VA=HPA。
selected-source storage同样是显式 boot-reserved、固定上限、VU不可映射的内存；这些区域不使用
D122 Native runtime heap，也不借用普通 workspace Buffer。8KiB queue reservation不包含 selected
source；source必须是另一份 authority-issued reservation，持有独立 epoch/owner，不能隐含进 queue
layout token。

这两份 reservation 的容量根只能是 D121 的唯一 `FrameLedger`。M1 不为 boot I/O 新建第二套
HPA allocator，也不从旧 `REGION_*`、裸 `alloc_frame` 返回值、D122 Native heap、普通
workspace DMA pin 或 `BootMemoryHandoff` 拼接内存。由于当前 HPA 账本的 backing 粒度为 2MiB，
queue authority 内部独占一个 2MiB extent，但只向 adapter 暴露其中 exact 8KiB；其余尾部没有
CPU/VU/device 访问权，不进入 queue layout，也不能被另一分配者利用。安全关闭时 authority 先
scrub backing 再按 exact owner/epoch 归还整 extent；reset/DMA closure 不确定时整 extent 随 queue
一起 `Quarantined`，旧 `free_frame` 路径不得释放它。内部 2MiB charge 不能被误报为 queue 只消耗
8KiB，二者分别是物理 backing 账与 transport 可见 bytes。

selected source 使用独立 reservation slot、owner 与 epoch。它按 authenticated slot header 中的
exact `bundle_bytes` 建立 source-visible range，内部可向上取整为若干 2MiB extent；QEMU M1 在 HS
Bare profile 下要求形成连续 CPU-private range，未来平台可由 reservation authority 提供连续 CPU
mapping而使用非连续 HPA，但 parser/adapter不能自行推断。source 从 queue 的 private bounce 由 CPU
复制，设备从不直接获得 source range 的 descriptor；seal 前仍必须关闭 queue/DMA，是为了排除
晚到 completion 改写 bounce、reader重入或 owner交叉，而不是把 source伪装成 device DMA buffer。

queue reservation 的正式状态为：

```text
Vacant(next epoch)
  -> Prepared     # exact FrameLedger backing + CPU/DMA mapping 已保留，尚未触碰设备
  -> Live         # BootstrapPrepared owner 下 modern queue 已 Ready
  -> Quiescing
  -> Closed       # exact reset/DMA closure 后 scrub + backing release
Prepared -> Aborted   # 仅限未触碰设备，或 reset 已被正式确认
Prepared/Live/Quiescing -> Quarantined
```

token 是 move-only owner，不是可复制 mapping fact。`BootVirtqueueMemory` 必须持有该 token；raw
pointer、HPA、caller-supplied epoch 或仅含地址的结构都不能构造 production queue。device owner 与
queue owner 的组合接缝固定为：先 `Prepared` queue，再发布 `BootstrapPrepared` device owner，最后
触碰 MMIO；成功同时推进 queue `Live` 与 device `BootstrapOwned`。失败只有在 reset/QueueReady=0
确认后才可同时 abort/release，否则两者一起 quarantine，不能只清一侧。

reservation authority只允许decision/init hart修改。QEMU profile必须在D121 inventory已经确认
enabled RAM与VirtIO MMIO resource、且HS `satp=0`之后一次性准入；CPU mapping与DMA address只能由
这个profile从opaque `BootFrameLease`产生。lease本身不可复制，ledger之外没有以range/epoch释放
backing的接口。任一queue close、owner对账或release失败都进入分型`BootMemoryQuarantined`结果，
enclosing device authority必须保持`BootstrapQuarantined`，不得降格成普通busy后回到`Unleased`。

slot I/O 采用两阶段认证而不把磁盘长度升级为内存权威：先用 4096-byte bounce strict parse并验证
canonical header、roster签名、policy bounds，得到尚未证明 payload bytes 的
`AuthenticatedBootSlotHeader`；control reconciliation只在这类已认证 identity之间选择。随后才为
唯一 selected identity 的 exact `bundle_bytes` 保留 source、durable commit InFlight attempt，读取
payload并重算 digest/inner sequence，最终铸造 authenticity/source receipt。未认证 header 只能导致
有界拒绝，不能决定任意 allocation；payload校验失败必须 scrub/abort source并按同一 attempt记录失败。

该顺序由类型边界而非调用约定保证：source reservation authority 只接受
`PreparedBootAttempt` 铸造的 move-only exact-length permit，不存在裸 `usize` allocation API；
transport 只接受 D123 `PolicyBoundBootStoreIo` 生成的 `AuthorizedBootRead`，不暴露
`submit_read(lba, blocks)` 给其它 HiveBase 模块。reader 只能命名 control page、slot header 或
durable `CommittedBootAttempt` 所选 payload。每张 ticket 绑定 request id、queue reservation epoch、
kind、LBA、block count 与 transfer bytes，poll、copy、retire 后再次逐字段对账；错配保持 fail-closed，
不能发布 control/source bytes。

payload 每次最多把 4096-byte logical-block-aligned transfer 读入 queue private bounce，再经
caller-owned 4096-byte scratch 复制到 exact source offset。最后一个 transfer 可以覆盖签名长度后的
磁盘 tail，但只有 `min(remaining_bundle_bytes, 4096)` 的 signed prefix 能进入 source；tail 不得进入
source view、digest input或后续 seal。真实性验证的 production API 只接受实际
`BootSourceReservation`，并把其 reservation epoch写入 `VerifiedBootSlot`；seal 必须与被 move 的
reservation epoch全等，不能把对 A 的验证用于同长度 reservation B。

最终对象命名为 `PolicyBoundBootStoreIo`：同一个对象在读取完成后执行control WRITE/FLUSH，再读取
selected payload，最后进入quiesce；`reader`只是其读取阶段，不形成第二owner。control writer只接受
`PreparedBootAttempt` 中已经固定的inactive page bytes。transport的裸 `submit_write` 与
`submit_flush`保持模块私有，对外分别只接受 `AuthorizedBootControlWrite` 与前一WRITE completion
铸造的 `AuthorizedBootControlFlush`。两种ticket与READ一样绑定request id、queue epoch、kind、LBA、
blocks与exact byte count；FLUSH必须是同一queue、零LBA/零blocks/零data completion。

WRITE completion不能单独解释成持久化，也不能先修改HiveBase内存control state。唯一线性化顺序是：
提交canonical inactive full page -> exact WRITE completion并retire -> 提交
`VIRTIO_BLK_T_FLUSH` -> exact FLUSH completion并retire -> 生成绑定policy/resource/full-page digest与
两次request事实的durability receipt -> `BootControlAuthority`全等核对并提交内存state。上层只保存
semantic stage与typed ticket；descriptor chain、used index和device status仍只有transport journal
一份。启动编排负责以deadline重复poll，不允许新增blocking busy-loop或第二completion状态机。

如果WRITE/FLUSH尚未提交，请求失败保持旧authority state；如果设备可能已经接受WRITE或FLUSH但无法
生成exact completion，必须保留/隔离bootstrap owner并由后续双页recovery确定持久事实。事务Drop、
adapter Drop、best-effort reset、相同bytes重算digest或caller自报“flush完成”都不是durability
receipt。生产代码不保留可由任意实现注入成功的`BootControlCommitIo`泛型trait；内存fake只允许存在
于测试配置，不能成为NORMAL编译路径。

现代 MMIO queue 只写 `QueueDescLow/High`、`QueueDriverLow/High`、`QueueDeviceLow/High`、
`QueueNum` 与 `QueueReady`；传入设备的是 HiveBase 已登记的 exact host-physical DMA 地址。
在无 IOMMU 的 QEMU M1，bootstrap adapter 是这些页的唯一 owner，地址不得来自 disk、VU 或
caller 自报。descriptor/header/data/status与 available entry先写入，经 DMA release barrier 后
才允许增加 free-running 16-bit `avail.idx`，再经 barrier/notification suppression检查后写
`QueueNotify(0)`。观察到 `used.idx` 前进后必须经 DMA acquire barrier再读取 used element、status
和 read data。`avail.idx/used.idx` 自然按 16-bit wrap，ring slot才按 `% 8`选择。

completion必须同时核对当前 queue epoch、当前唯一 request、`used.id == descriptor head`、
`used.idx == last_seen_used + 1`、status与 `used.len`。READ成功的 `used.len`必须恰为
`data_len + 1`，WRITE/FLUSH成功必须恰为1；短写、超长、未知status、陈旧/重复或跳跃 completion
全部使 journal fail-closed，不能提交 control state、复制 source data或把 write解释为 durable。
这里的“成功长度必须 exact”是ScriptOS对固定 direct-descriptor boot profile的加严准入，不是把
VirtIO对一般 writable buffer的文字改写成新协议。若status是`IOERR`或`UNSUPP`，core只在
`used.len`非零且不超过本请求writable上限时返回对应typed device error；零长、超界或未知status仍是
completion shape错误。这样设备错误不会被误写成成功，畸形used entry也不能借错误status绕过边界检查。

由 logical LBA 到 VirtIO sector 的转换固定为：

```text
sector = logical_lba * (logical_block_bytes / 512)
sector_count = logical_block_count * (logical_block_bytes / 512)
```

两次乘法、byte length、buffer end 与 device capacity end 都必须 checked。adapter 不解释
partition、filesystem、workspace quota 或 slot bytes；它只能访问 D123 admitted policy 中的
两个 control page和 A/B slot ranges。

## 3. 资源 identity 与动态 config 分离

`BootMachinePolicy.block_resource_digest` 是稳定的 platform resource selector。canonical digest
绑定 D121 已翻译的 exact MMIO byte range、resource kind、解析后的 interrupt-controller稳定
资源身份/specifier与 schema
version；它不包含 capacity、`blk_size`、offered feature bits、queue ceiling或枚举序号。
这些动态 config 事实属于本次启动的 `BootBlockResourceFact`，在 selector 唯一匹配后另行对账。
因此更换 raw image 大小不会迫使重新构建 machine policy，同时把同一 transport 换成非 block、
legacy、read-only 或不支持 flush 的设备仍会在 I/O 前失败。

parser 的 `NodeId` 和 raw phandle数值都是本次 DTB 内部定位，不进入 stable resource digest；
interrupt parent先解析成其 compatible与 exact MMIO range，再进入 digest。runtime
`PhysicalDeviceId`/resource revision 仍绑定 exact node并负责本 generation 的 lease/ABA 防护。
零匹配和多匹配都失败，绝不退回固定 MMIO base、固定 8-slot 扫描或第一个 block device。

## 4. quiesce、handoff 与运行期写入

同一 `PhysicalDeviceId/resource_revision` 的 owner 状态固定为：

```text
Unleased
  -> BootstrapPrepared      # exact resource + pinned queue reservation已保留，尚未写 status
  -> BootstrapOwned         # modern negotiation/queue/DRIVER_OK完成
  -> BootstrapQuiescing     # 禁止新请求，等待 exact request/DMA journal闭合
  -> Quiesced               # reset + QueueReady=0 + interrupt/DMA撤销回执
  -> DriverLeased           # 正式 driver的新 lease/queue epoch
```

任一时刻只能存在一个 owner。进入 `BootstrapPrepared` 必须先写 device authority record，再触碰
MMIO；activation失败只有在 reset成功且 queue reservation可安全归还后才能回到 `Unleased`。
reset/DMA closure不确定时进入 fail-closed quarantine，不能清 owner字段后让正式 driver重用。
`DriverLeased` 只能从 exact `Quiesced` receipt与D123 source-closure事实联合推进，通用
`prepare_lease`在`Quiesced`仍返回busy；不能因为 inventory 已 Frozen、启动函数返回或仅完成
transport reset就推断 bootstrap owner与source borrow都已消失。

旧`abort_unissued`不保留。正式路径先原子推进physical owner到`BootstrapQuiescing`并永久停止新
submit；若journal为Pending/Completed，仍可通过同一个request id执行poll、READ copy与retire，
但不能提交第二个request。journal回到Idle后才允许reset并确认`QueueReady == 0`；bootstrap采用
未发布IRQ route的polling profile，仍须读取`InterruptStatus`、拒绝未知bit、ACK已知pending bit并
复查为零，再执行DMA acquire closure barrier与queue backing close。随后生成的receipt联合绑定
physical device/resource revision/resource digest、queue reservation epoch与last retired request id。
它先作为仍持有queue backing的closure proposal交physical authority预检；预检冻结exact commit
token后才允许scrub/release queue，之后的owner commit不可失败。不得先释放backing再执行可能失败的
owner核对，否则核对失败时已无法把device与backing一起quarantine。任一核对失败都不能推进
`Quiesced`。意外Drop可以best-effort reset，但必须把 exact physical owner
推进为`BootstrapQuarantined`；无论reset是否成功，Drop都不是quiesce receipt，不能释放
queue/source reservation或放行正式driver。

selected source 封存前，adapter 必须停止新提交、等待 exact in-flight request 结束、reset
device/queue、确认 `QueueReady == 0`，撤销 interrupt/DMA 写路径，然后才铸造
`BootSourceBufferSeal`。仅看到 used index 前进或 read status success 不足以证明 DMA 已停止。
seal不是地址/digest副本：它move exact `BootSourceReservation`与`BootstrapQuiescedReceipt`，把source
authority从`Prepared`推进`Sealed`并永久移除mutable bytes API；之后只向semantic verifier/
materializer提供只读borrow。release/rollback先在source仍Sealed时同时预检FrameLedger exact owner与
physical `Quiesced(source-open)`，再调用SoS exact-idempotent closure；成功后的scrub/extent release与
`source-closed` owner commit均不可失败。预检失败不调用SoS，SoS失败不释放backing或推进device。
Prepared source意外Drop可安全scrub/release；Sealed或Leased source的Drop绝不是borrow closure，必须
把exact extent推进Quarantined而不是自动释放，避免SoS仍读时backing被复用。

source closure 完成后，bootstrap adapter永久失去数据读取权，正式 block driver才可取得排除
protected ranges 的新 device lease。运行期 Candidate/accept/fail 写入复用 D123 的排他
handback 状态机：正式 driver quiesce并归还 exact lease后，HiveBase 重新建立同一现代 adapter
执行有界写+flush，再销毁 adapter并以新 epoch授予 driver。两套 queue 不能同时 Ready。

## 5. QEMU 与验收门

新的 C3 test BootGeneration 和最终 NORMAL harness 必须显式传入
`-global virtio-mmio.force-legacy=false`，并从导出 DTB 中选择 exact transport。旧 `run.sh` 在
C7 前保持冻结，不为新路径改造成桥接实现；它的 legacy 判定不能作为 D124 证据。

最小失败矩阵包括：Version 0/1/unknown、wrong device id、缺失任一 mandatory feature、RO、
queue ceiling < 8、config generation 不稳定、非法/不整除 block geometry、capacity/LBA overflow、
FEATURES_OK 被设备清除、queue address/ready 失败、used/status mismatch、FLUSH unsupported/IOERR、
reset/quiesce 超时和 source seal 前 DMA 未关闭。每项失败都不得留下 published resource fact、
InFlight durable state、source lease或可授予正式 driver 的半初始化 queue。这里的 published
resource fact 指可推进 `Bound/Frozen` 的动态 device binding；不可抹除已经由 D121 DTB parse
成立的 immutable `Discovered` 诊断事实。
