# 分层结构与全局机制总览（原 §2.1、§2.5、§2.6）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.1 分层结构

```
┌──────────────────────────────────────────────────────────────────┐
│ userland: workspace set                                          │
│   one abstraction; isolation is an attribute                     │
│   vm workspace: VS guest; sandbox workspace: process group       │
│   apps use libos/service adapters                                │
├──────────────────────────────────────────────────────────────────┤
│ SoS system layer                                                 │
│   each SoS VM: local PM / MM / Audit; normal ws providers       │
│   SYSTEM control ws: Package/Identity/Credential/Terminal etc.   │
│   VS microkernel: IPC, scheduling, paging, interrupts            │
├──────────────────────────────────────────────────────────────────┤
│ HiveBase-H: hypervisor substrate                                 │
│   HPA frames, G-stage maps, workspace/resource ledger            │
│   DeviceHandle, MMIO/DMA ownership, sealed-object mapping        │
├──────────────────────────────────────────────────────────────────┤
│ HiveBase-M: boot/trap layer                                      │
│   BootROM handoff, M-mode trap, enter HiveBase-H in HS           │
└──────────────────────────────────────────────────────────────────┘
```

图中的 VS microkernel 不常驻内存策略。唯一 bootstrap 例外是 single-generation、
kernel-private、无普通 trap/IPC 创建入口的 `BootRootMaterializer`：SYSTEM MM 尚未 Ready 时
它只为 authenticated BootServiceSet 的 unpublished `BootWired` roots 暂存对象/layout/
resident accounting。SYSTEM MM 用 sealed `BootMemoryHandoff` permit 原子接管并发布 Ready
后，该 materializer 永久退役；因此每个 SoS 内核实例仍只有一个本地运行期 SYSTEM MM，不存在隐藏内核 MM
或双 registry。权威状态机见
[`memory-service.md` §2.19](../system-services/memory-service.md)。

[D132](../../decisions/D132-local-sos-authority.md)确认当前只处理本机 VM/GuestOS 形态：每个 SoS
实例有自己的 PM/MM/Audit，管理本内核对象；HiveBase 统一物理资源与虚拟化职责。SYSTEM control
VM 和唯一 normal VM 各自建立本地根，机器级服务通过本机受保护调用边界访问。远程 workspace
不进入当前设计与验收；下文网络/分布式仍为后续方向。

**二进制来源与 `/bin` 权威（D66/D67）**：`crates/apps` 是 ScriptOS 自有应用的源码仓库，不是运行时安装树。NORMAL 环境中的二进制权威来源是 persistent raw store 内经 Package Store 校验的不可变 `PackageRevision`；FAT `/disk/bin`、QEMU `-device loader` 和固定 cache 区只能是迁移期载体，不得成为目标启动或 exec 权威。`/bin` 是 assembler 从当前 `AssemblyRevision` 生成的只读 action 投影，不存放或复制二进制字节。

**shell 与验证边界（D66）**：交互 shell 是由 assembler action 启动的普通用户态包。NORMAL boot 的环境激活、默认 action 选择和 exec 编排全部属于 assembler；PM 不再持有 `/bin`、应用目录或启动策略。VERIFY 场景必须迁出生产服务实现，作为外部/专用测试 harness 驱动同一公开契约，不保留生产服务中的 VERIFY 分支。

启动链：`BootROM → stage0 → HiveBase(M) → HiveBase-H(HS) → authenticated raw slot → HiveBase
materializes load-ready SoS kernel/G-stage workspace → SoS Kernel(VS Bare → Sv39)`。SoS kernel不由
QEMU loader或`BootRootMaterializer`创建；后者只在SoS运行后物化SYSTEM VU roots。
四级特权（RISC-V H 扩展）：VU-0 / VS-1 / HS-1 / M-3。
**资源治理语义（设计方向，`docs/architecture/foundations/philosophy.md` §2.8 E1）**：sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 有权在空闲时冻结/缩减 workspace 资源投入远程计算；B2 已实现静态配额。**第一刀动态化 = MEM-1/5/6（2026-08-18）**：动态 guest 可 `ws grow`/`ws shrink` 相邻 2MiB（op 7/9）并用 `ws quota` 查 size（op 8）；kernel A / B2 仍静态。完整 sudo 鉴权 / 冻结 / 非相邻仍为下一层。

## 2.5 内核机制

- **极简微内核**（VS 模式特权组件仅）：IPC + 调度 + 分页 + 中断。其余全部用户态服务。
- **内存三层职责**（D13；完整对象、commitment 与 pager 契约见 `docs/architecture/system-services/memory-service.md` §2.19 / D93–D98）：
  - HiveBase：G 阶段页表（hgatp，workspace GPA 窗口 ↔ HPA 帧）+ 物理帧池 + 配额。
  - SoS 内核：VS 级 satp（进程 GVA ↔ GPA；分页原语，不含分配策略）。
  - 每个 SoS 实例的 SYSTEM Memory Manager：本内核 `MemoryObject`、`MappingRecord`、commitment、页驻留/回收策略与 VS fault 解析权威；它通过 typed grant 请求 HiveBase 兑现本 workspace 资源，不把“申请哪块 HPA”的策略塞进内核。
  - 内存属性正交描述：`Reclaim = DropAndReload(BackingRevision) | Preserve`、`Mobility = Movable | Pinned`、`Residency = Pageable | Wired`，并分开 `SecurityScope`、`ChargeOwner` 与 lifecycle attachments。包/只读文件页可重建；heap/stack 为 Preserve+Movable；pager-critical 工作集为 Wired；DMA 至少为 Wired+Pinned。
  - G 阶段默认按 2MiB workspace extent 管理，VS 进程页从正式独立地址空间起使用 4KiB；对齐的 2MiB VS leaf 只是可拆分优化。HiveBase 决定物理放置与 hotplug，MM 决定分配/回收，内核只执行已经授权的映射与 fault 派发。
- **IPC/RPC**：完整权威契约见 `docs/architecture/kernel/ipc.md` §2.16。IPC 管理服务只负责 endpoint 建立、注册事实与受控解析；assembler 持有 `InterfaceId -> provider` 的装配权威；微内核持有不可伪造 handle、可信调用上下文、路由、调度交接、队列和映射机制。稳态调用使用激活期签发的 `EndpointHandle`，不按 PID 或字符串重新发现服务。IPC 执行资源使用弹性普通池和内核专有紧急回收池；耗尽只允许**有界回收与重试**，失败归因初始调用者并返回结构化错误，禁止无限回收直到成功。provider 死亡使对应 endpoint epoch 失效；assembler 根据死亡事实执行依赖撤出或 reconciliation，PM 不持装配策略。
- **Native 陷入 ABI**：正式 VU→VS 边界只保留 `cap_invoke`、`wait_control` 和 `current_execution` 三类逻辑入口；文件、terminal、进程编排、内存策略、workspace、随机数和设备业务都经 typed provider，不成为 syscall。kernel object 与用户态 endpoint 共用 capability invocation 语义，但由 target handle type/revision 分开 operation schema。完整契约见 `docs/architecture/kernel/faults-and-interrupts.md` §2.24 / D110。
- **调度**：内核仅本地 CPU 调度（时间片轮转、idle 常驻）；异构算子队列（CPU/GPU 队列、负载评估）作为**用户态计算调度服务，设计后置**；本地队列是基础，分布式调度后续加入。**多 hart 调度演进（D56–D64，用户确认 2026-08-17）见 `docs/architecture/kernel/process-thread-and-scheduling.md` §2.9**——HS 层 guest 调度机制（pick_next 决策点/central→DSQ 形态）与多 hart 规则 R1–R11 为当前权威。

## 2.6 网络与分布式

- **网络渠道统一抽象：纳入 POC**。任何物理连接（以太网/wifi/蓝牙/i2c…）都是"网络渠道"，只分速率不分协议；OS 提供统一接口，应用只看网络性能指标。其他 OS 中表现为 tun 设备。
- **分布式推进顺序**：
  1. 跨 PC workspace 同步：直接部署 **lore server**（POC 第二阶段）。
  2. 自研组网（wireguard + PBFT 改进、无服务器、异构设备互联）：**独立实验线**（全 Rust），成熟后并入 HiveBase 网络栈；长期愿景，不阻塞主线。实验线范围（`docs/architecture/foundations/philosophy.md` §2.8 E8）：设备入网双向认证（"好心人网络" + 物理 PIN）、网络能力播报与网关选举、同账号设备注意力机制。
  3. UB 网络（整个网络视为一台大计算机、网络内存≈Cache）：设计方向，后置。
- 存储一致性设计方向：按延迟分层存储、数据冗余、节点掉线本地可用、数据分叉由修订链解决。
