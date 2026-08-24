# QEMU `virt` 平台资源契约

> 状态：**权威平台契约**（D121）。本文定义 QEMU 侧必须提供什么、ScriptOS 如何把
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

ScriptOS 的“自适应”只指**启动期发现、完整消费、BootGeneration 内冻结**：

> 对目标平台支持且 `status` 缺省或为 `"okay"` 的每项 DTB 资源，ScriptOS 必须把它登记为
> 唯一、可信、可追踪的资源对象并提供实际消费路径。资源只能被明确保留、成功纳管，
> 或以结构化原因拒绝；不得静默忽略、按固定地址猜测、截断容量或等待人工同步配置。

它不包括 CPU/RAM/device 热插拔、运行中磁盘 resize、workspace 自动扩容或一般意义的
autoscaling。

## 2. 唯一启动资源清单

HiveBase 在 BootGeneration 开始时解析一次 DTB，完成 parent bus address translation，
形成不可变的平台资源清单。它是 HiveBase 现有资源 authority 的内部事实，不新增服务、
crate 或对 VU 开放的裸硬件数据库。内存、hart 调度、interrupt route 与设备 lease 必须
引用清单中的 generational resource identity；各模块独立重解析 DTB、固定扫描 aperture
或另存一份容量表都属于迁移债务。

每个 DTB 节点至少保留 node identity、compatible、status、translated ranges、interrupt
specifier/parent 和 BootGeneration/resource revision，并得到以下一种分类：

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
  + HiveBase/boot/page-table/recovery reserved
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
| RAM | 最小支持值、256MiB、512MiB、1GiB | DTB range 与分类集合相等；能分配/回收旧固定边界之外的 frame |
| hart | `-smp 1/2/4` | DTB enabled = online = schedulable；remote wake/shootdown 可完成 |
| block | 至少三种 image size；另加多盘用例 | config capacity = published capacity；专用 scratch 盘的首/中/末合法 LBA 可达，越界拒绝 |
| 组合 | 一个最大支持组合 | 三类资源同时对账，无 hidden fallback |

外部 harness 应取得 QEMU 导出的 DTB，比较 BootGeneration resource inventory 与各
authority 的 `reserved/managed/rejected` 集合。测试按各轴边界加一个组合上界即可，
不要求完整笛卡尔积；任何 supported enabled resource 未分类或未消费都失败。

## 7. 迁移删除项

- `ram::discover` 与 `device::discover` 各自解析/解释平台事实；
- 单 memory base/size、固定 256MiB fallback、固定 region 或容量 ceiling；
- `MAX_HARTS` 或启动参数与 DTB hart 集不一致时仍继续运行；
- 固定 virtio-mmio base/slot count 扫描、按扫描顺序赋设备身份；
- RAM disk、固定 block size、partition math 或 workspace quota 反向充当设备容量；
- 为某组 `-m/-smp/image size` 手工改 Rust 常量或服务配置。
