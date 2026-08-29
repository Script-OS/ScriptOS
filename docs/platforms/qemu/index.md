# QEMU `virt` 平台资源契约

> 状态：**权威平台契约**（D121/D124）。本文定义 QEMU 侧必须提供什么、ScriptOS 如何把
> DTB 与设备自描述转换为启动资源事实，以及 M1 必须覆盖的资源矩阵。地址空间所有权见
> [`architecture/kernel/address-space-and-memory.md`](../../architecture/kernel/address-space-and-memory.md)，
> 设备 lease/data plane 见
> [`architecture/system-services/device-and-resource.md`](../../architecture/system-services/device-and-resource.md)。

## 1. 平台边界

QEMU 只负责按命令行创建硬件资源，并提供与实际 machine 配置一致的 DTB。正式启动
不再要求操作者同步维护 ScriptOS 内存大小、hart 数、virtio slot、磁盘容量或 workspace
固定地址配置。QEMU 命令行中的 `-m`、`-smp`、block image size 和已实例化设备是
平台输入，不是 OS 内部配置的另一份来源。

外部 harness 必须验证 QEMU allocation 与导出 DTB 一致；不一致是平台装配失败，
ScriptOS 不得用固定 fallback 猜出另一套资源。OS 内部以收到的 DTB 拓扑和设备自身
config 为权威事实。

production boot block path 还必须显式配置
`-global virtio-mmio.force-legacy=false`。ScriptOS 只接受 MMIO `Version == 2`，具体 feature、
queue与 flush 契约见 D124。旧 `run.sh` 的 Version=1 设备/断言在 C7 前仅作为冻结回归证据，
不接入新的 D121/D123 authority；新的 C3 test BootGeneration独立建立现代设备证据。

ScriptOS 的“自适应”只指**启动期发现、完整消费、BootGeneration 内冻结**：

> 对目标平台支持且 `status` 缺省或为 `"okay"` 的每项 DTB 资源，ScriptOS 必须把它登记为
> 唯一、可信、可追踪的资源对象并提供实际消费路径。资源只能被明确保留、成功纳管，
> 或以结构化原因拒绝；不得静默忽略、按固定地址猜测、截断容量或等待人工同步配置。

它不包括 CPU/RAM/device 热插拔、运行中磁盘 resize、workspace 自动扩容或一般意义的
autoscaling。

## 2. 唯一启动资源清单

HiveBase 在 machine boot attempt 开始时解析一次 DTB，完成 parent bus address
translation，形成平台资源清单。清单先处于 `Discovered`，使 boot-only reader 能以 exact
block resource 读取受保护 raw boot slot；bundle 验证成功后再绑定 exact
`BootGenerationId`，完成 authority 对账并 `Frozen`。硬件事实从发现起不可变，绑定过程
不得重解析 DTB 或改变集合。这一顺序避免“先知道 BootGenerationId 才能发现磁盘、又要先
发现磁盘才能读取 BootGenerationId”的循环；它仍是一份清单，而不是 bootstrap 与
production 两份资源数据库。

清单是 HiveBase 现有 resource authority 的内部事实，不新增服务、crate 或对 VU 开放的
裸硬件数据库。内存、hart 调度、interrupt route 与设备 lease 必须引用清单中的
generational resource identity；各模块独立重解析 DTB、固定扫描 aperture 或另存一份
容量表都属于迁移债务。普通 driver/服务和 workspace lease 只能消费 `Frozen` inventory；
boot-only reader 是唯一允许消费 `Discovered` block resource 的窄权限路径。

每个 enabled resource-bearing DTB 节点至少保留 node identity、compatible、status、
translated ranges、interrupt specifier/parent 和 BootGeneration/resource revision，并得到
以下一种分类：

```text
Disabled
FirmwareOwned(mechanism)
HiveBaseOwned(resource identity)
DriverAvailable(device class, resource identity)
Unsupported(reason)
Failed(reason)
```

`status` 明确存在且不为 `"okay"` 的节点可归为 Disabled。未知 compatible 必须显式 Unsupported；对
M1 支持集出现 Unsupported/Failed 直接使该启动或验收用例失败。固件/SBI 持有 timer、
IPI 或部分 interrupt 机制时仍登记为 FirmwareOwned，而不是从清单消失。
根、bus container、`aliases`、`chosen`、CPU map 等纯拓扑/描述节点仍参与 translation 与
引用校验，但不伪造 resource object；声明 `reg`、interrupt、hart、memory、
reserved-memory 或支持集 compatible 的节点不能用“纯拓扑”名义跳过分类。

实现可以为 M1 平台 profile 使用有界 inventory storage，但容量是启动 admission budget，
不是“只看前 N 个”的设备模型。解析前或发布前必须证明全部 node/range/hart/device/IRQ
都可表示；不足时整个 boot attempt 以 `ResourceBudgetExceeded` 失败，不能部分发布、静默
截断或用遍历顺序覆盖旧记录。

## 3. DTB 与设备自描述的权威边界

| 事实 | 唯一来源 | 消费者 |
|---|---|---|
| enabled hart 集与 hart id | DTB CPU nodes/status | HiveBase/SoS scheduler bring-up |
| RAM 与 reserved-memory ranges | DTB memory/reserved-memory nodes | HPA ledger、boot reserve、workspace extent pool |
| MMIO window、IRQ、interrupt parent、UART/virtio 节点 | DTB node/reg/interrupts/compatible | HiveBase device resource authority |
| virtio device id、features、queue ceiling | virtio config space | exact driver binding |
| block capacity、logical block size | virtio-blk config space | block driver/service、storage capacity ledger |

DTB 不需要复制 block capacity；设备内部容量也不能覆盖 DTB 对 MMIO/IRQ 实体的描述。
清单把两类事实绑定到同一个 physical device/resource revision，并在枚举失败、device id
不符或容量非法时结构化失败。

## 4. M1 支持资源集

### 4.1 RAM

所有 enabled memory node 的全部 `reg` range 都进入同一 HPA 账本，支持多 node、多
range 和显式 reserved-memory。账本必须满足集合等式：

```text
all DTB RAM
  = firmware/DTB reserved
  + HiveBase/boot-source/kernel-workspace/page-table/recovery reserved
  + workspace extent pool
  + alignment tails
```

右侧各集合互不重叠，并且没有无法解释的空洞。每个 free range 必须能进入实际分配与
回收路径；固定 256MiB fallback、单一 base/size、固定 `REGION_*`、静默 1GiB ceiling
或 loader 地址表都不能成为生产权威。装配期镜像在迁移完成前可以作为 discovered
reserved range 登记，但 C7 后 QEMU loader bytes 必须删除。

### 4.2 CPU/hart

M1 的平台 profile 支持 `-smp 1/2/4`。DTB enabled hart 必须全部 online，并成为同一个
normal workspace 的可调度 vCPU；“使用”表示任意 hart 能获得 Thread，而非要求它始终
busy。每 hart current/timer/kernel stack、IPI、remote wake、G/VS-stage TLB shootdown
与停止确认是该消费路径的组成部分。

M1 仍只要求单 normal workspace、每进程一个 Thread。多 workspace 公平/focus 竞争、
每进程多 Thread、S3 工作窃取、亲和和异构调度继续后置；它们不能成为忽略 enabled
hart 的理由。

### 4.3 设备

M1 支持集为平台 interrupt/timer/IPI 机制、UART、所有配置的 virtio-blk 和
virtio-rng。每个设备按 DTB exact MMIO/IRQ resource 登记，driver 通过
PhysicalDeviceId/lease/DeviceHandle 获得窗口；禁止固定 virtio base + 固定 slot count
探测。多个 block 节点必须分别登记并读取各自 capacity。

inventory 保留 exact MMIO byte window；映射层按 4KiB 页授权。窗口向页边界取整后若与
另一 resource/security owner 相交，禁止直接映射给 driver：必须继续由 HiveBase 通过窄
adapter 暴露，或以 `MmioIsolationConflict` 失败。页粒度不能扩大调用方的设备所有权。

QEMU `virt` 会在 DTB 中声明若干 `virtio-mmio` transport window，即使其中没有实例化
device；config `device_id == 0` 表示 unpopulated transport，不表示 DTB 节点可消失。
inventory 必须把该 exact node/MMIO/IRQ 分类为
`HiveBaseOwned(UnpopulatedTransport)`，但不生成 PhysicalDeviceId、不启动 driver，也不把
它计入“全部受支持 device 已消费”。device id 非零时才把 transport fact 与设备
self-description 绑定。固定读取 8 个槽仍被禁止；节点数量和地址只来自 DTB。

virtio-net 等 M1 外设备不进入最小 production 装配；若测试 DTB 中存在，仍必须显式
列为 Unsupported 或由相应后续 driver 纳管，不能静默跳过。

## 5. 磁盘容量边界

M1 的磁盘目标是**识别并提供完整物理容量的数据面**：

1. 枚举全部受支持 block device；
2. 从 virtio config 读取实际 `capacity_blocks`、logical block size 和必要 features；
3. 把这些事实绑定到当前 device/resource revision，发布给 block service 和 storage
   capacity ledger；
4. 对每个请求使用 checked arithmetic 验证完整合法 LBA 区间，并能访问设备首部、
   中部和最后一个合法 LBA；末尾后一块必须结构化拒绝。

这不等于动态扩容。M1 不自动改变 workspace quota/grant，不在运行中扩大 filesystem，
也不承诺现有持久镜像发现 backing file 变大后自动迁移。用户可见的后续能力是：OS 已
识别物理余量，向用户提供 workspace 扩容选择，再以独立事务修改 grant。该选择与
事务不属于 M1 最小可用里程碑。

## 6. M1 外部验收矩阵

使用同一构建、同一 boot bundle、无 OS 内部尺寸改动覆盖：

| 轴 | 最小用例 | 必须观察 |
|---|---|---|
| RAM | verified boot profile 发布的最小支持值、256MiB、512MiB、1GiB | DTB range 与分类集合相等；能分配/回收旧固定边界之外的 frame；低于 profile minimum 结构化拒绝 |
| hart | `-smp 1/2/4` | DTB enabled = online = schedulable；remote wake/shootdown 可完成 |
| block | 至少三种 image size；另加多盘用例 | config capacity = published capacity；专用 scratch 盘的首/中/末合法 LBA 可达，越界拒绝 |
| 组合 | 一个最大支持组合 | 三类资源同时对账，无 hidden fallback |

外部 harness 应取得 QEMU 导出的 DTB，比较 BootGeneration resource inventory 与各
authority 的 `reserved/managed/rejected` 集合。测试按各轴边界加一个组合上界即可，
不要求完整笛卡尔积；任何 supported enabled resource 未分类或未消费都失败。

QEMU `virt` 的常见 DTB 可能只给出一个 memory node/range，因此 T1/T2 还必须使用 parser
fixture 覆盖多 node、多 `reg` tuple、reserved-memory、嵌套 bus `ranges` translation、
重叠、整数溢出和 inventory capacity exhaustion。单 range QEMU 绿灯不能把 parser 的
输入集合重新收窄为单 range。

## 7. 当前实现边界与迁移删除项

### 7.1 当前实现边界（2026-08-24）

当前 C2/C3 mechanism 切片已经实现 single-pass、bounded、publish-after-validation 的 FDT parser 与
`Discovered` runtime slot；RAM、hart 与 physical-device authority 都消费同一个
`PlatformInventory`，不再各自解析 DTB。parser fixture 覆盖多 memory node/range、
memreserve、嵌套 bus translation、稀疏 hart、interrupt/phandle、重复/重叠/溢出、
budget exhaustion、共享 MMIO 页冲突和空 virtio transport。

RAM consumer 已把所有 enabled RAM range 投影到 2MiB 稀疏 HPA ledger。冻结 POC 的
boot/image/page-table/high-guard 区域作为显式 reservation 叠加；reservation 与 runtime
allocation 分离，普通 free 不能释放系统保留 extent。当前 C2 profile 的表上限是 512 个
extent（1GiB）；这是可结构化拒绝的 profile ceiling，不是静默截断。resource-only QEMU
已证明 512MiB/1GiB 下旧 `0x90000000` 边界以上的 frame 可分配并完整恢复，host fixture
另证 multi-range。旧 `REGION_*` allocator 尚未退役，只作为 ledger 上的冻结窗口适配器，
所以非固定 GPA grow 与正式 workspace commitment 仍未成立。

hart consumer 已从 exact enabled set 派生启动、IPI、RPC、stop quorum 与同步 remote
fence request/ACK；init hart 不固定为 0。`-smp 1/2/4` resource harness 已同时证明
`enabled == online == exact translation ack == exact I-cache ack`。VS kernel 使用标准 SBI
RFENCE，HiveBase 在选定 hgatp/VMID 下执行 `HFENCE.VVMA`，ACK 前不返回。secondary 目前
仍停靠在 HiveBase 证明路径，尚未成为 normal workspace Thread 的调度执行者；route 也仍是
C2 的 DTB enabled identity route，尚未由 BootGeneration 绑定 per-workspace vCPU/VMID。
因此当前证据只能写成“remote closure transport 已完成”，不能写成“全部 hart 已
schedulable”。

physical-device authority 已从 exact inventory node 建立 UART/virtio resource identity，
`device_id == 0` 不生成 PhysicalDevice，且 gateway 在 inventory `Frozen` 前拒绝 lease。
device-only VS PTE、bounded GPA aperture 与四权威 MMIO composite 已有 host/cross 机制，
但刻意不桥接当前 2MiB 全局 MMIO runtime。C3 的 BootGeneration bind/freeze、unknown
nonzero device 的最终分类、block/rng config self-description、正式 4KiB G-stage
backend/SBI gateway、MM pin、interrupt route 与 SYSTEM data plane 尚未接通。
boot block transport-local层已具备 D124 的 Version=2 mandatory-feature negotiation、stable config
snapshot、8-entry modern split-ring activation与单 in-flight READ/WRITE/FLUSH journal。queue/source
均由opaque FrameLedger lease支持，policy-bounded reader/writer、request-aware quiesce/source seal、
private source/control aperture、typed terminal receipt与one-shot SBH1 dispatcher机制已经存在。
但当前正式启动尚未构造raw-slot kernel的typed workspace/G-stage root，也没有bootstrap ABI v1.1
entry、execution-record-only trap route或modern QEMU BootGeneration harness；因此这些机制仍不是
production raw boot闭环。旧legacy harness不计入该进度，也不能为新路径提供bridge。

QEMU M1 的 boot reservation profile由唯一 HPA ledger在旧 workspace allocation之前扣账：8KiB
queue view内部独占一个2MiB extent，selected source另用独立owner/epoch并按 exact bundle bytes向上
取整，formal kernel workspace还必须以独立typed leases覆盖kernel resident、G-stage tables、stack
与VS page tables。HS当前为Bare，所以reservation authority可分别发布数值相同的CPU-private base与device DMA
base；这是platform adapter明确给出的两个字段，不是transport对VA=HPA的推断。正式代码不得从
`REGION_*`、裸`alloc_frame`或固定HPA常量构造queue/source/kernel workspace。资源不足结构化进入recovery；不得退回
legacy transport、缩短source或覆盖仍被旧owner占用的extent。
profile只在decision hart、inventory存在enabled RAM与VirtIO MMIO resource且HS `satp=0`时一次性
准入。numeric equality只在该profile内部转换；queue transport没有接受physical address的production
构造器。queue close/reset状态不一致时返回`BootMemoryQuarantined`并保持physical owner隔离，不能把
普通`ResourceBusy`解释成可重新租用。
完整 D121 集合对账和 normal workspace matrix 仍分别属于 C3/C6。

### 7.2 C7 迁移删除项

- `ram::discover` 与 `device::discover` 各自解析/解释平台事实；
- 单 memory base/size、固定 256MiB fallback、固定 region 或容量 ceiling；
- `MAX_HARTS` 或启动参数与 DTB hart 集不一致时仍继续运行；
- 固定 virtio-mmio base/slot count 扫描、按扫描顺序赋设备身份；
- RAM disk、固定 block size、partition math 或 workspace quota 反向充当设备容量；
- 为某组 `-m/-smp/image size` 手工改 Rust 常量或服务配置。
