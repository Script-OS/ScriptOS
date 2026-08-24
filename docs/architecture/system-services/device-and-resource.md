# 设备与资源服务

> 状态：**权威设备资源契约**。本章固定 D72/D87/D121 在 HiveBase、微内核、SYSTEM
> driver/resource service 与普通 workspace 之间的职责、DeviceHandle、MMIO/DMA
> 映射和撤销事务。IPC 通用 handle/Buffer 语义见
> [`kernel/ipc.md`](../kernel/ipc.md) §2.16，内存 pin/attachment 语义见
> [`memory-service.md`](memory-service.md)，实施顺序见
> [`roadmap/plan.md`](../../roadmap/plan.md) DEV-1/DEV-2。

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

HiveBase 在 BootGeneration 开始时只解析一次 DTB，形成与 RAM/hart 共用的不可变平台
资源清单；完整平台契约见 [`platforms/qemu/index.md`](../../platforms/qemu/index.md)。
设备 authority 不再扫描固定 virtio aperture 或把扫描顺序当 PhysicalDeviceId。每个
enabled 节点先完成 bus address translation，再以 exact DTB node、compatible、MMIO
window、IRQ/interrupt parent 和 BootGeneration/resource revision 登记；随后 driver 才从
设备 config space 读取 device id/features/queue ceiling 等内部事实。

节点必须归为 `FirmwareOwned | HiveBaseOwned | DriverAvailable | Unsupported(reason) |
Failed(reason) | Disabled` 之一。M1 支持集中的 UART、全部 virtio-blk 和 virtio-rng 节点
若没有实际 driver/lease/data-plane 消费路径，启动或验收失败；未知 compatible 可以
结构化 Unsupported，但不能静默跳过。多个同类节点各有独立 generational resource
identity；不能用“找到了第一个 block device”代表全部资源已经纳管。

## 3. DeviceHandle 对象与激活事务

Native ABI v1 固定 `Device` type tag 19；18 已保留给 `EnvView`。一个 DeviceHandle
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
作为普通 Invocation request/result attachment 跨进程 Borrow/Move/Delegate。resource
service 也不能先把 handle 交给 assembler 再让不确定的进程认领。M1 使用 post-start
activation：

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
闭合。未来多 hart 实现必须用同一可睡眠的 activation gate 保持上述预检事实，不能在
跨层调用期间持有会阻断 HiveBase completion 的自旋锁。

这不是环境变量、启动参数或 well-known slot。后续若把 device activation 合并进
StartCommit，也必须保留同一 exact binding/receipt，并形成一个新的联合提交协议；不能
给现有 InitialHandle staging 增加一条无法验证目标 driver 的宽松例外。

对象 generation 与 lease/revocation epoch 分工不同：generation 防 slot ABA；lease
epoch 区分物理资源重新分配；revocation epoch 使旧 grant 失效。三者都不回绕；任一
耗尽即退役对应对象/lease。

Device interface revision 1 的 rights domain 已固定为：bit0 `MapMmio`、bit1
`BindDma`、bit2 `Control`。当前只实现内核 authority API，尚未激活 Device target 的
Native CapInvoke operation schema；在 HiveBase/G-stage、AddressSpace/PTE 与 MM pin
能够组成同一 production composite 前，不得先增加一个接收 raw address/pin 字段的临时
wire。type tag 的稳定不等于未定义 operation 已经可调用。

### 3.1 HiveBase gateway 的认证与重放边界

gateway 是 VS kernel→HS 的私有机制 ABI，不是 Native ABI、SBI personality 或可转交
Endpoint。VU ecall 先由 VS 捕获，普通进程没有绕过内核直接调用它的路径；HS 仍必须验证
trap 来源为当前 live guest，并从 `GuestContext -> WorkspaceResourceIdentity` 自行取主体，
拒绝 guest 参数自报 workspace。gateway request 只携带 generational resource/lease id、
operation id、window index 和范围等机械字段，不携带 PID、AddressSpace 或物理地址。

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

driver 通过 DeviceHandle 指定 `window_index、目标 GVA、长度、所需属性`。window index
只在当前 lease/resource revision 内有意义。调用不得携带 HPA/GPA，也不得请求超出
HiveBase receipt ceiling 的子窗口。

正式提交至少联合以下四个 authority：

1. Device authority 预留 exact window attachment，并重查 handle、driver、lease、
   lifecycle/revocation epoch；
2. AddressSpace authority 预留不重叠 GVA 和 device-only PTE owner；普通
   `MappingRecord<MemoryObject>`/fault path 不能代替该记录；
3. HiveBase 以 lease/window 和内部 aperture reservation 预留 exact G-stage/MMIO
   resource mapping；返回的是 opaque aperture/page-span fact，不向 VU 暴露物理地址；
4. 成功提交 VS PTE、G-stage mapping、TLB shootdown 所需事实和
   `DeviceMmioAttachment(device, lease_epoch, window, AS generation, GVA, length)`。

跨 VS/HS 无法靠一条 CPU 指令原子提交，因此线性化顺序固定为：内核 Device/AddressSpace
均 prepare 成功 → HiveBase prepare → HiveBase commit G-stage（对 VU 仍不可达）→ 内核
不可失败地发布 VS device PTE → Device attachment commit。最后一步前发生 crash 时，
reconciliation 按 operation id 撤销“G-stage live、VS unpublished”的孤儿 aperture；禁止
为此保留双运行时或让普通 pager补映射。Prepare 失败必须零副作用；VS PTE 发布以后不得
以普通错误返回“只映射了一层”。需要撤销时
顺序相反：先禁止新访问并冻结 driver，清 VS PTE，完成 `sfence.vma`，撤销 G-stage
mapping 并完成 `hfence.gvma`，最后消费 HiveBase unmap receipt、删除 attachment。设备
属性页永远不可 executable，也不进入 page cache、CoW、swap 或 file-backed pager。

## 5. DMA、Buffer 与 no-IOMMU bounce

MM-backed Buffer 是 MemoryObject 的 exact window；当前内核 inline `BufferArena` 仅供
不可变控制 descriptor，绝不能被当作 DMA page。MM 为 bulk Buffer 产生的 pin receipt
必须固定 object/page generation、window、owner/security scope、`Wired+Pinned`、
读写方向和 pin epoch。Device authority 只接受该 receipt，不接受 caller 自报物理页。

有 IOMMU 时，HiveBase 把 exact pinned pages 附着到该 DeviceLease 的 domain，返回
`DmaBindingId + device-visible IOVA`；IOVA 只是 binding 存续期内的执行数据。无 IOMMU
的 M1 路径固定为：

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

DMA detach 顺序为：停止新提交 → quiesce/reset device queue → 确认设备不再访问 →
撤销 IOMMU/device mapping → 删除 DeviceDmaAttachment → MM unpin → 必要时 scrub/release。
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

这项 M1 要求只闭合**物理容量识别与完整 LBA 范围消费**。把新增物理余量授予某个
workspace、展示扩容选择并事务化修改 quota/grant 是独立的容量策略，后置于 M1；运行中
disk resize、自动扩容和既有持久格式迁移也不由 block driver 暗中执行。

queue credit 有界；耗尽返回结构化 backpressure，不覆盖 in-flight descriptor。完成只
接受当前 DeviceLease/queue epoch 下仍 Pending 的 exact request id；重复完成返回
AlreadyCompleted，旧 epoch completion 只清理/审计，绝不写 client Buffer。driver
reset/restart 必须推进 queue epoch，并把结果未知的非幂等 write 标为明确的
`CompletionUnknown`，不能自动重放。

### 6.2 UART/console

UART driver 持 DeviceHandle，Terminal Provider 只获得 ByteSource/ByteSink 或更窄的
seat interface。控制台输入携带 source/session epoch；切 workspace、driver restart 或
seat rebind 后的旧字节不能注入新 session。console emergency path 只供 kernel/HiveBase
诊断，不是普通 shell 的 raw getchar 旁路。

### 6.3 virtio-rng

virtio-rng driver 持 DeviceHandle，Entropy Service 只获得 source-ingest endpoint 和
sample Buffer。每个 batch 绑定 exact source id、DeviceLease epoch、source epoch 与健康
检查序号；旧 source epoch、普通应用提交字节或未授权 provider 一律不能增加已认可熵
计数。设备授权只证明来源路径，CryptoReady 仍由 Entropy Service 的独立 health/reseed
policy 决定。

## 7. revoke、driver death 与 D90

Device lifecycle 为单向状态机：

```text
Vacant -> Live -> Revoking -> Revoked -> Vacant(next generation)
                         \-> Quarantined
```

- `Live -> Revoking` 是 revoke 线性化点：推进/终结 revocation epoch、拒绝新
  MMIO/DMA/interrupt/queue 操作，并绑定 exact driver exit/revoke operation；
- Revoking 期间逐项消费 MMIO unmap、DMA quiesce/unpin、interrupt detach 和 hardware
  reset receipt；任一陈旧或错设备 receipt 均拒绝；
- 全部 attachment 为零且 HiveBase 确认硬件停止后才能生成 typed
  `DriverDeviceReclaimReceipt`；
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

截至 2026-08-24，closed-world host mechanism 已实现 `Device=19` 解码、exact
driver/lease/AS binding、MMIO/DMA generational attachment prepare/commit/abort/detach、
no-IOMMU bounce 限制、driver revoke/stop/reclaim receipt、提前 Close 不复用、D90 联合
receipt gate，以及 service 层 block LBA/buffer/credit/completion epoch 和 UART/RNG source
epoch。下一切片按 §3.1 把物理 grant 与内核 driver binding 拆成不同权威事实，并实现
HiveBase bounded lease authority；真实 gateway transport、device-only PTE/G-stage mapping、MM-backed
Buffer pin、interrupt route 与 production CapInvoke adapter 仍未接线；这些缺口存在时
DEV-1 只能是 `ACTIVE`，不能标为 VERIFIED。
