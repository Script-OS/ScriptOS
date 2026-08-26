# DTB 驱动的平台资源自适应（D121）

> 状态：**已确认**（2026-08-24）。本 ADR 收束 QEMU 平台、内存、hart、设备和
> M1 验收对“自适应”的共同含义；架构正文见
> [`platforms/qemu/index.md`](../platforms/qemu/index.md)、
> [`architecture/kernel/address-space-and-memory.md`](../architecture/kernel/address-space-and-memory.md)
> 与
> [`architecture/system-services/device-and-resource.md`](../architecture/system-services/device-and-resource.md)。

## D121：启动期 DTB 资源全集是唯一平台拓扑输入

ScriptOS 在 QEMU `virt` 上采用**启动期静态发现并冻结**的资源模型：QEMU 只分配
硬件资源并提供与实际配置一致的 DTB；HiveBase 在每次 machine boot attempt 中只解析
一次 DTB，形成一份平台资源清单。之后内存、调度和设备权威都消费同一清单，
不得各自扫描固定地址、猜测槽位或维护互相矛盾的容量表。
QEMU allocation 与导出 DTB 的一致性由外部 harness 验证；不一致时失败，不在 OS 内
启用 fallback。

资源清单的形成顺序固定为：

```text
Building(machine boot attempt)
  -- one DTB parse + topology validation --> Discovered(immutable hardware facts)
  -- authenticated source + SoS semantic verification/local generation mint
  -- private exact generation binding --> Bound(exact local BootGenerationId)
  -- resident roots + source closure + authority/accounting reconciliation --> Frozen
  -- any failure --> Failed(reason)
```

受保护 raw boot bundle 只携带已认证的 `generation_sequence`、bundle digest 与 root/object
语义输入，**不包含** `BootGenerationId`。HiveBase 只认证 machine trust、slot、attempt、source
lease 与 exact bytes；SoS 在完整 canonical/对象/root-plan/ABI/DAG 语义验证通过后，由本地
generation authority 铸造 opaque `BootGenerationId`。磁盘整数、sequence、digest 截断值和
HiveBase 自选计数都不能成为该 identity。

`Bound` 只能消费 boot-private handoff 上的一次 exact generation-binding request。该请求必须
联合绑定本地 `BootGenerationId`、boot attempt、physical slot generation、source lease epoch、
bundle digest、machine policy/resource digest 与当前 immutable inventory digest；HiveBase
逐项重查后才把已发现的硬件事实、资源 identity 和 operation-id floor 绑定到该 generation。
绑定不重新解析 DTB、不改变资源集合，也不授权普通 driver。任一字段错配使本次 inventory
进入 `Failed(reason)`，不得以同值普通 IPC/Rust struct 或另一 source 重试拼接。

`resource_operation_floor` 是该 BootGeneration 第一个合法的 device/resource operation id
（inclusive floor），不是 boot request id、bundle 字段或调用方选择值。HiveBase 在仍为
`Discovered`、普通 lease 全关闭时，从唯一 physical-resource authority 保存的全部 terminal/live
operation 高水位取 checked `max + 1`；`Bound` 固定该值，`Frozen` 联合提交时再次证明高水位没有
越过它并将其激活。SoS 的 resource operation allocator 必须从 exact floor 开始，HiveBase 对小于
floor 的请求统一按 stale 拒绝。floor 或高水位耗尽使本次 inventory terminal Failed，禁止回绕、
重置为1或另建序号服务。

SoS 侧这份命名空间固定由 `BootGenerationLedger` 模块内的
`DeviceGatewayOperationAuthority` 表达。ledger 只有在提交 exact
`InventoryFrozenReceipt` 后才能签发一次；第二次签发、`SourceReleasePending` 前提前签发、zero floor
和耗尽后回绕都失败。authority不是Handle、不可复制，也没有production raw-floor构造器；boot
activation、post-start activation、MMIO map/unmap与DMA backing pin/unpin已经共同从它取号。
Device-domain DMA bind/unbind也已在首次跨层副作用前把新号写入Prepared/Live attachment，重试读取
原号；backing pin/unpin、binding map/unmap是同一命名空间中的四个不同identity，不能互相复用。
Device revoke同样按每个physical lease独立取号并先写入`Revoking` journal；driver级D90聚合不再有
局部counter或共享sequence。CapInvoke payload、resource service和局部arena均不能提供operation。
production stop/reset transport完成前Device operation入口继续关闭。

MMIO journal的线性化点不是HS grant返回之后才记号。mapping operation必须在首次
gateway prepare之前写入Prepared attachment；unmap operation必须在VS-first detach之前
写入Live attachment，但只能在AddressSpace已完成effect-free owner/perms preflight之后取号。
不确定的prepare/commit/abort/unmap/release都保留这个exact owner。只有受信
gateway证明exact terminal abort，或unmap receipt已terminal release，才能删除journal并推进
attachment generation；通用local abort无权擦除可能已跨层的operation。per-Device revoke begin
也必须先零副作用检查全部Prepared owner；发现任一owner就拒绝，不取号、不改Device状态，且不因
owner尚未越过gateway就由Device authority单边清理。

DMA backing pin使用同一条规则但journal owner不是Device attachment。SYSTEM MM plan、pin slot和
ResidentPage exact reservations全部成功后，`DmaPinAuthority`才取号并将其固化为Prepared pin的
`pin_operation`。transport/commit/abort不确定或畸形committed grant时，Prepared pin与resident
reservation一起保留；exact retry由ResidentPage authority重建move-only witness并复用原号。
generic local abort只接受尚无operation的纯本地pin；已跨层pin只能由受信gateway的exact terminal
abort终结。backing unpin在零device-use的effect-free preflight后取号并进入Revoking，后续
unpin/release重试从Revoking或BackingDetached读取同号，不接受caller参数。

Device-domain DMA binding的journal owner是Device attachment与pin-use二元组。mapping operation在
两份本地reservation完成后写入Prepared attachment，HiveBase再把exact Device lease与backing pin
联结为generational binding；不确定结果保留二元组，只有exact terminal abort可同时清除。unmap必须
先绑定typed device quiesce sequence，再把新号写入Live attachment；HS unmap/release完成后两份本地
use才在同一mutation gate删除。release回复丢失时仍用原号和HiveBase exact-idempotent tombstone恢复。

`Frozen` 是该 machine boot attempt 的资源发布线性化点，只能在以下事实全部成立后提交：同一
generation 的全部 root 已形成联合 resident materialization receipt；HiveBase 已 exact-idempotent
关闭并回收同一 source lease/boot reader；`BootMachinePolicy`、唯一 block resource与动态 geometry、
protected range 排除、FrameLedger queue/source accounting、resource classifications、operation-id
floor 和所有 authority admission 均已对账。`Frozen` 之前普通 driver/服务启动、workspace resource
lease、对 VU 发布 handle以及 PM handoff一律 fail closed；PM 不是 bootstrap 例外。这是一份清单的
单向状态，不是 bootstrap inventory 与 production inventory 两份数据库。

“使用 DTB 定义的所有资源”固定为下面的不变量：

> 对目标平台支持且 `status` 缺省或为 `"okay"` 的每项 DTB 资源，ScriptOS 必须把它登记为
> 唯一、可信、可追踪的资源对象并提供实际消费路径。资源只能被明确保留、成功纳管，
> 或以结构化原因拒绝；不得静默忽略、按固定地址猜测、截断容量或等待人工同步配置。

具体边界如下：

1. **DTB 的权威范围**：CPU/hart、memory range、reserved-memory、MMIO window、IRQ、
   interrupt controller、timer/IPI、UART 和 virtio-mmio 节点的存在性、拓扑、地址及状态。
   `reg` 中的 parent bus translation 必须完成后才能形成资源范围。
2. **设备自描述的权威范围**：virtio config space 中的 device id、features、queue
   ceiling、block capacity 和 logical block size。DTB 不重复这些设备内部事实；资源清单
   记录 DTB 节点与设备 config/resource revision 的绑定。
3. **启动期而非热插拔**：资源清单在 BootGeneration 内不可变。CPU/RAM/device live
   hotplug、运行中磁盘 resize 和跨 generation 在线重配置不属于本决策。
4. **一份清单而非新服务**：清单是 HiveBase 现有启动/资源权威的内部事实，不新增
   crate、SYSTEM service 或第二个资源数据库。各模块独立重解析 DTB 是迁移债务。
5. **有界但不静默截断**：HiveBase 可以使用由已验证平台/boot profile 给出的有界表，
   但必须在写入任何 authority 前预检 node/range/hart/device/IRQ 容量。预算不足使本次
   inventory 进入 `Failed(ResourceBudgetExceeded { class, required, ceiling })`；不能忽略
   尾部节点、以“只支持前 N 个”继续启动，或让多个资源别名到同一 slot。

## 资源类的 M1 消费语义

- **内存**：所有 enabled memory node 的全部 `reg` ranges 都进入统一 HPA 账本；
  `DTB RAM = firmware/DTB reserved + HiveBase/boot/page-table/recovery reserved +
  workspace extent pool + alignment tails`。集合必须无重叠、无无法解释的缺口；多 node、
  多 range 是正式输入。固定 256MiB fallback、单一 `RamMap`、固定 REGION 边界和静默
  1GiB 截断均不成立。
- **CPU**：QEMU `-smp 1/2/4` 中 DTB 标记 enabled 的全部 hart 都必须 online，并能
  调度同一个 normal workspace 的 Thread。这里的“使用”是可被调度，不要求每个时刻
  都忙；每 hart current/timer/stack、IPI、remote wake 和 TLB shootdown 是基本资源消费
  路径。shootdown 必须是 kernel exact active/resident virtual-hart ledger → HiveBase
  workspace route → 每目标 `HFENCE.VVMA`/`fence.i` ACK 的同步闭包；只发 IPI、本地 fence
  或把 caller mask 直接当 host-hart authority 都不成立。C2 的 identity route/parked-hart
  QEMU 证明只验 transport；C3 绑定 BootGeneration route/VMID 并接正式 scheduler 后，才
  能宣称全部 hart schedulable。多 workspace 公平性、每进程多 Thread、工作窃取和亲和
  策略仍可后置。
- **设备**：HiveBase 按 DTB 节点登记 exact MMIO/IRQ resource；driver 只消费该资源的
  lease/handle，不再扫描固定 virtio aperture 或固定槽数。M1 必须覆盖 UART、
  virtio-blk 和 virtio-rng；未知或尚未支持的 compatible 必须显式列为
  `Unsupported`，不能消失。M1 装配不配置没有消费路径的可选设备。
  QEMU `virt` 可声明 device id 为 0 的空 `virtio-mmio` transport window；该 DTB 节点及
  MMIO/IRQ 仍登记为 `HiveBaseOwned(UnpopulatedTransport)`，但不生成 PhysicalDeviceId、
  不要求 driver，也不算 supported device。之后读取到非零 device id 才按 exact
  transport node 形成 device self-description；不得把 device id 0 当作“节点不存在”。
- **中断、timer 与 IPI**：若由固件/SBI 持有，清单仍登记为 `FirmwareOwned` 并记录
  对上层提供的机制；“固件代管”不是未发现。

每个 enabled **resource-bearing 节点**必须得到 `FirmwareOwned | HiveBaseOwned | DriverAvailable |
Unsupported(reason) | Failed(reason) | Disabled` 中的一个分类。对 M1 支持集出现
`Unsupported`/`Failed` 是验收失败；未知扩展节点可以结构化拒绝，但不得让系统基于
猜测继续运行。纯拓扑/描述节点（例如根、bus container、`aliases`、`chosen`、CPU map）
保留其 node identity 与解析关系，用于地址翻译和引用校验，但不为满足分类表而伪造资源
对象；一旦节点声明 `reg`、interrupt、hart、memory、reserved-memory 或支持集
compatible，就进入上述 resource-bearing 规则。

MMIO 的资源事实保留 DTB 的 exact byte window；VS/G-stage 映射仍以 4KiB 页为粒度。
不足一页的窗口只有在其向外取整后的全部页不与另一 resource/security owner 相交时才可
直接授予 driver；否则该节点保持 HiveBaseOwned 并只能通过更窄 adapter 暴露，或以
`MmioIsolationConflict` 拒绝启动，不能借页粒度把相邻设备寄存器一起授权。

## 磁盘容量与 workspace 容量严格分开

M1 的“使用全部磁盘容量”只指：发现全部受支持 block 设备，读取并验证设备报告的
实际容量/逻辑块大小，让 block service 对完整合法 LBA 区间提供越界检查和 I/O 路径，
并把可信 physical capacity fact 提供给存储容量账本。QEMU 改变镜像大小后，OS 不需要
同步修改常量或分区大小才能识别设备容量。

它**不表示**自动扩大 workspace quota/grant、自动消费新增空间、运行中 resize，或替
现有持久镜像决定文件系统迁移策略。workspace 只获得“容量已识别、当前 grant 是多少”
的事实；由用户选择扩容、再以事务改变 grant 的能力后置，且不是 M1 最小可用门。

## 验收与取代关系

同一构建和 boot image 至少覆盖：

- `-m` 的最小支持值、256MiB、512MiB、1GiB；逐 range 对账并能从超过旧固定边界的
  frame 完成分配/回收。最小支持值不是源码 fallback：它由已验证 boot profile 对
  firmware/HiveBase/bootstrap、root Wired plans、最小 workspace commitment 与对齐尾部
  做 checked sum 后发布；实际 DTB RAM 低于该值时结构化拒绝该 generation；
- host/cross fixture 另外覆盖多 memory node、多 `reg` tuple、reserved-memory、bus
  `ranges` translation、重叠/溢出/表容量耗尽；QEMU 单 range 不能替代这些输入形态；
- `-smp 1/2/4`；enabled hart 集与 online/schedulable hart 集相等；
- 多个 block image size；driver 报告的 capacity 与 virtio config 一致，专用 scratch
  盘的首个、中间和最后一个合法 LBA 可达，末尾后一块结构化拒绝；
- 外部 harness 比较 QEMU 导出的 DTB、BootGeneration resource inventory 和各 authority
  的已消费/保留集合；允许按轴覆盖加一个组合上界用例，不要求完整笛卡尔积。

D121 取代 D58 的 `guest:hart 1:1 + guest 单 vCPU` 目标限制，以及 D63/M1 中把正式
验收固定在 `-smp 1` 的结论；旧形态只保留为 POC 历史。D65 的两级翻译与三层内存
权威继续有效，但“QEMU 只声明 RAM”扩展为“QEMU 只声明平台资源，DTB 与设备
self-description 提供唯一硬件事实”。D111 的 M1 从单 hart 修正为单 normal workspace
在 DTB 定义的 1/2/4 hart 上运行；完整 T5 多 Thread/多 workspace 竞争仍不属于 M1。
