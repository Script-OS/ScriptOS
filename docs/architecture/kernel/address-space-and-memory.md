# 页表与物理内存所有权（原 §2.10）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.10 页表与物理内存所有权（D65/D121；粒度与 fault 语义由 D93–D98 收束）

> 目标：QEMU 只指定这块「硬件」有多少 RAM，并在 DTB 中如实描述全部 memory
> ranges；虚实转换、帧分配、workspace 窗口全部由 ScriptOS 自管。不是移植 Linux mm，
> 也不是 mimalloc。完整平台输入与验收矩阵见
> [`platforms/qemu/index.md`](../../platforms/qemu/index.md)。

这里的“不是 mimalloc”限定的是系统级 HPA/GPA/PTE/commitment 管理。Native 进程内部的
block allocator 可以吸收 mimalloc 的 page-local sharding、remote free、purge cadence 与
安全加固，但只能经 SYSTEM MM 的 `MemoryObject + MappingRecord` 请求 backing，不能成为
第二个页表或物理内存权威。完整 runtime heap 契约见
[`memory-service.md` §2.19.4](../system-services/memory-service.md)。

**现状（要摆脱的写死）**：`run.sh -m 256M` 已给出 RAM，但系统把 `0x80000000..0x90000000` 与一批 HPA（内核 32MiB、B2、cache、ramdisk、MM 池 8×2MiB）写死在常量里。G 阶段几乎恒等（GPA=HPA，D28）；grow 只能吃紧邻空闲。换 `-m` 或非相邻空闲即失效。

**D121 迁移现状（2026-08-24）**：RAM 硬件事实已不再由本模块独立解析或用
256MiB fallback 生成；single-pass `PlatformInventory` 的全部 enabled range 会进入一个
bounded 2MiB 稀疏 HPA ledger，firmware/DTB 与旧 boot/image/page-table 区按来源显式
reservation，runtime allocation 无法把 reserved extent 误释放。host fixture 已覆盖
multi-range，resource-only QEMU 已证明 512MiB/1GiB 的旧边界以上 frame 往返恢复。
但旧 `REGION_*` first-fit、固定 loader/image GPA 与恒等/偏移 G-stage 映射仍是该 ledger
上的冻结适配器，页表 slab 也仍占固定 reservation；因此“账本已能看见全部 RAM”不等于
“normal workspace 已能使用全部 RAM”。非相邻 grow、workspace commitment、4KiB backing
和 remote shootdown 仍按 MM-1/MM-2/PAGER-1 推进。

**硬件事实（RISC-V H-ext + Tolaria）**：

| 层 | CSR | 翻译 | 所有者 |
|---|---|---|---|
| VS | satp Sv39 | GVA → GPA | sos-kernel |
| HS | hgatp Sv39x4 | GPA → HPA | hivebase |
| M | 无客户页表 | — | rustsbi |

这是硬件两级翻译（Tolaria《内存虚拟化》的 EPT/NPT 对应物）。**禁止影子页表**（VMM 再维护一套 GVA→HPA）：H 扩展就是为了不做这个。改 PTE 后必须 `sfence.vma` / `hfence.gvma`（Tolaria《页表遍历与 TLB 一致性》：TLB 软件失效）。这里必须分开两类异常：VS `scause=12/13/15` 是进程 GVA→GPA fault，由内核派发给已绑定的 SYSTEM MM pager；HS `scause=20/21/23` 是 GPA→HPA 的 G-stage fault，正常已授权页面在安装 VS PTE 前就必须有 HiveBase backing，因此它默认表示 extent/grant/隔离不变量破坏，不能转发给普通 pager 临时补页。G 阶段叶 **U=1**（QEMU 11 平台事实，与 VS 的 U 位语义不同）。

**ScriptOS 独有点（相对 Linux / 相对影子页表）**：

1. **Workspace-first GPA**：一个 workspace 对内看见连续 GPA 窗口；HPA 帧可散布。grow = 再要帧并接到窗口高地址，不必 HPA 紧邻。这是 MEM-6 Deferred「非相邻 grow」的架构解，不是搬 guest。
2. **三层不合并**：HiveBase 不管「哪个进程该得哪页」；内核不管「哪帧空闲」；MM 不管 PTE 位。Linux 把三件事揉进一个 mm_struct——我们刻意拆开（D13）。
3. **没有 Linux VMA 语义包袱**：目标映射描述是 `docs/architecture/system-services/memory-service.md` §2.19 的 `MappingRecord`；MM 可以使用有界 interval index 实现查找，但不引入 Linux `vm_area_struct`/maple-tree 的文件、fork、signal 和兼容策略。现 POC 的进程区块表只是迁移载体。
4. **分层粒度而不是单一默认页**：HiveBase 继续以 2MiB extent 作为 workspace 物理分配、回收和 hotplug 的默认单位；一个 extent 内有 512 个 4KiB GPA 页。VS-stage 从正式进程 VM 起以 4KiB 为标准页，才能精确表达 ELF 段权限、WASM linear memory、stack guard/demand growth、CoW 和文件页。对齐且 512 页的 backing/权限/安全域完全一致时才允许合并为 2MiB VS leaf；任何子页权限、CoW、guard 或撤销差异都必须先拆回 4KiB。
5. **帧池来自唯一启动资源清单**：HiveBase 只解析一次 DTB；所有 enabled memory
   node 的全部 `reg` ranges 减去 firmware/DTB reserved、HiveBase/boot/page-table/
   recovery reserved 与 alignment tails 后，全部进入 workspace extent pool。页表页本身
   也从该账本出，淘汰写死 8 组 PT 池。内存模块不再独立重解析 DTB 或只接收一个
   base/size。
6. **正式 kernel 来自 raw slot**：C3 formal 路径由 HiveBase 从全局唯一
   `KernelBootstrapPlan + KernelImageBytes` 物化 SoS kernel；kernel resident、bootstrap stack、
   VS page-table arena 与 G-stage tables 都从 D121 typed boot-workspace leases 取得。现有
   `-device loader` HPA 只作为 C7 前旧 binary 的冻结回归 reservation，不得成为 formal
   producer；C7 删除 loader 时也必须删除对应 reserve，不能留下空洞常量。
7. **全集守恒**：`all DTB RAM = firmware/DTB reserved + HiveBase/boot/page-table/
   recovery reserved + workspace extent pool + alignment tails`，各集合无重叠且无无法解释
   的缺口。M1 正式支持多 node、多 range；固定 256MiB fallback、单 `RamMap`、固定
   `REGION_*` 或静默容量 ceiling 都是迁移债务。

VS PTE 中的 resident page 引用不得成为另一份所有权表。内核唯一
`ResidentPageAuthority` 保存 backing identity/source 与 exact
`(AddressSpace generation, MappingId/epoch, GVA, ChargeOwner)` attachment；
`ResidentPageHandle` 只是带 page generation、authorization epoch 和 MAC 的短期
install authorization。页必须在 PTE/TLB/attachment 全部闭合并取得 HiveBase exact
scrub receipt 后才能推进 generation 复用，generation 耗尽则永久退休。完整事务、
share-mode 与回收不变量见 [`memory-service.md` §2.19](../system-services/memory-service.md)。

唯一 bootstrap 例外是 SYSTEM MM 尚未 Ready 时的 kernel-private
`BootRootMaterializer`：它只为当前 generation 的 unpublished `BootWired` roots 暂存
MemoryObject/layout policy registry，并仍通过同一个 `ResidentPageAuthority` 与 VS PTE
primitive 安装机制状态，绝不建立 shadow page authority。SYSTEM MM 的 typed
`BootMemoryHandoff` 与 Ready 在同一提交点转移 registry/accounting 并永久退役该例外；
此后 kernel 只保留 PTE/resident attachment 等机制真值，不能据此重新作 object、layout、
commitment 或 pager 策略决定。完整所有权状态机见
[`startup-and-exit.md` §2.18.5](../execution/startup-and-exit.md) 与
[`memory-service.md` §2.19](../system-services/memory-service.md)。

SoS kernel 自身不是上述例外的一个 root。HiveBase 对 raw-slot kernel resident、boot workspace
G-stage root、bootstrap stack/guard 与 VS page-table arena保持唯一 owner，并保存不可转移的
`KernelBootstrapReceipt/ExecutionRecord`；`BootRootMaterializer` 只从已经运行的 SoS 内部建立
SYSTEM VU roots。两者只能通过 kernel plan/image digest 与 terminal generation receipt 绑定，
不能共享 MemoryObject registry、ResidentPageId 或 backing owner。

formal SoS 首次进入时 `vsatp=Bare`，只依赖完整 G-stage root；随后从 plan 独占且已清零的
`BootstrapPageTables` arena 建立第一份 Sv39 root。kernel image/private/stack按最终权限映射，
D123 source/control 固定 window 在 VS-stage 必须为 `U=0`，普通 AddressSpace 永不挂该 branch。
这里不改变上文“G-stage leaf U=1”的硬件要求：前者是 VS PTE 的用户可达位，后者是 H-extension
G-stage leaf 的合法翻译要求，二者不能混为同一安全位。完整机器入口见
[`kernel-bootstrap-abi-v1.md`](../../interfaces/kernel-abi/kernel-bootstrap-abi-v1.md)。

### 2.10.1 页表页、有效 leaf 与 ASID 必须分别计量

这三种资源没有可以互相替代的容量公式：

- 页表页预算约束能覆盖多少离散 GVA 区域；一个 L0 表既可能只有一个 leaf，也
  可能有 512 个 leaf；
- leaf attachment 预算约束同时 resident 的 PTE 数。只有有效 R/W/X PTE 才需要
  一个派生索引项，不能因为某页表页“可能成为 L0”就为其全部 512 个槽常驻
  `ResidentPageId`；
- ASID 是 16 位硬件命名空间，但系统只需稀疏记录当前 live AddressSpace。不能为
  全部 65536 个可能值常驻一张位图，也不能在 live ledger 满时覆盖旧 ASID。

M1 的静态 profile 分别是 240 个 Wired+Pinned 页表页、1024 个 leaf attachment
（4MiB resident PTE working set）和 256 个同时 live ASID。这些都是
BootGeneration profile 的实现 ceiling，不是 Native ABI，也不是长期容量承诺。C3
接入正式 ResidentPage/commitment authority 时必须按 root process closure、普通进程
额度、共享页 attachment 放大率和 recovery reserve 联合重算；不足只能在任何 PTE
leaf 发布前返回结构化 `ResourceExhausted`，不得临时扩大静态区、覆盖 live 记录或
退回裸地址路径。prepare 为了锁定 exact 位置，可以建立尚未发布且可逆的空页表
路径；这不属于 live mapping，但必须在同一 AddressSpace mutation gate 内由 commit
或 abort 收口，不能把 prepared state 留给下一次请求。

内核页表 primitive 使用有界稀疏 `LeafAttachment` 作为
`(page-table index, L0 slot) -> ResidentPageId` 的派生执行索引。它不保存 backing、
security scope、charge 或生命周期 claims，因而不是第二个 page authority；这些事实
仍只存在于 `ResidentPageAuthority`。安装顺序必须是 attachment 先写、PTE 的 V 位
最后发布；拆除顺序必须是 PTE/parent 先失效、完成 shootdown，再释放 attachment。
PTE 在位但索引缺失、同一位置有重复索引、非 leaf 位置存在索引或索引越界都属于
内核状态损坏，必须 fail closed。prepare 把 exact ledger slot 转换为
`Reserved`，因此可以同时持有多个目标位置不同的 prepared map；同一位置的第二次
prepare 必须结构化拒绝。commit 将 `Reserved` 转为 live attachment，再以 PTE 的 V
位作为最后发布点；abort 释放 reservation，并只裁剪仍为空且没有其它 live/reserved
attachment 的中间路径。plan 不可复制，commit/abort 都消费 plan，保证 exact 槽不会
被重放或争用。

已发布 leaf 的撤销也必须经过线性 prepare，不能从 `(root, VA)` 开始立即清
PTE。`prepare_unmap_resident_4k` 同时核对 exact `TableRef` generation、VA、PTE 原文、
`ResidentPageId` generation 和 sparse-ledger slot，然后只把 attachment 从 Live 转为
`Retiring`：

```text
Reserved(no PTE) -> Live(PTE V=1)
Live -> Retiring(PTE V=1, exact PreparedPageUnmap)
Retiring -> Live                         # abort，不需 shootdown
Retiring -> PTE/parent invalid
         -> exact-hart shootdown ACK
         -> attachment/table storage free # commit
```

`Retiring` 期间 query 仍把该页视为 live，因为硬件还能访问它；但 protect、第二次
unmap、device detach 或任何会改写同一 leaf 的路径必须 fail closed。整批撤销可以同时
预备同一张 L0 表中的多个 leaf；前面 token 提交时看见其它 `Retiring` attachment，
因而不会提前释放共享路径，只有最后一个 leaf 提交后才回收空 L0/L1 表。
ordinary `unmap_4k` 也必须复用这一 prepare/commit primitive，不保留另一条绕过
`Retiring` 的 immediate path。

### 2.10.2 Resident leaf 与 Device leaf 是不同所有权域

`LeafAttachment` 的 owner 是带 tag 的 `Resident(ResidentPageId)` 或
`Device(DevicePteOwner)`，不能用同一个 u64 命名空间猜测。`DevicePteOwner` 固定 exact
Device attachment slot/generation 与 MappingId；它不是 page handle，也不对应可释放 RAM。
因此：

- `query_resident`、普通 pager `unmap/protect` 遇到 Device owner 必须拒绝，不能把 MMIO
  GPA 当 ResidentPage 归还、换出或 CoW；
- device prepare 只预留 leaf path 与 owner slot，不接收 GPA、不置 PTE V；HiveBase
  aperture commit 后先验证全页 GPA 可编码且不别名页表池，再不可失败地逐页发布；
- device PTE 恒为 readable、按 Device grant 决定 writable、永远 NX；它不进入
  MappingRecord、page cache、file/anonymous pager、swap 或 resident charge；
- device unmap 必须 exact owner 全页 preflight，清 PTE/parent、完成 `sfence.vma` 后才释放
  leaf owner；错误 attachment generation 或 MappingId 无副作用；
- AddressSpace 另存 `Prepared/Live/VsDetached` device ledger。D90 在遍历 resident leaf 前
  必须先证明该 ledger 对当前 AS generation 为空；`VsDetached` 已无 PTE，单靠页表扫描
  无法发现尚未闭合的 HS aperture。

该分域不是第二份设备策略权威：Device authority 保存 driver/lease/window 与 attachment，
AddressSpace ledger 只保存 PTE 撤销所需的派生 owner/位置事实，HiveBase 独占 HPA/G-stage
事实。三者只能由 device mapping composite 按
[`device-and-resource.md` §4](../system-services/device-and-resource.md) 的顺序联合推进。

### 2.10.3 exact-hart translation 与 I-cache closure

跨 hart 页表一致性不是“广播一次 IPI”或“本地执行一次 `sfence.vma`”。内核必须保存
AddressSpace 的 exact virtual-hart 使用事实，HiveBase 必须把已验证的 virtual-hart route
转换为 host hart 请求，并且只有在每个目标执行 fence 并发布 ACK 后才允许 mutation 事务
继续。三层权威固定如下：

| 事实/动作 | 唯一权威 | 禁止替代 |
|---|---|---|
| `schedulable_harts`、每 hart 当前 ASID、每 ASID 的 `active_harts/resident_harts` | sos-kernel | MM/PM/调用 payload 临时提供 mask |
| workspace vCPU → host hart route、当前 VMID/hgatp、目标 hart fence/ACK | HiveBase | 内核把 virtual mask 当 HPA/host hart mask |
| MappingRecord、page attachment、是否需要改 PTE | SYSTEM MM + kernel typed primitive | HiveBase 猜测进程地址空间 |

`active_harts` 表示此刻可能使用目标 `satp` 的 hart；`resident_harts` 表示从上一次成功
shootdown 后可能仍缓存该 ASID translation 的 hart。调度切出只能清 `active`，不能清
`resident`。一次成功 shootdown 后，`resident = active`；未收到全部 ACK 时两者均不得被
伪装成已闭合。状态顺序是：

1. BootGeneration 一次安装 immutable `schedulable_harts`；零集合、二次安装、domain 外
   hart 都失败。这个输入不是用户可调用接口。
2. 调度切入 Live AddressSpace 时，先对进入 hart 完成该 ASID 的全量 translation closure
   和 `fence.i`，ACK 后登记 `active+resident`，最后才由 trap scheduler 发布目标 `satp`。
   首次执行也必须 `fence.i`：executable mapping 可能在该 hart inactive 时安装，I-cache
   不以“从未 active 于此 ASID”自动证明新鲜。
3. 调度切出先使硬件离开旧 `satp`，再清旧 ASID 的 `active`；`resident` 保留。退出事务
   可以先把当前 AddressSpace 冻结，再在同一 trap 的调度尾部执行这条 deactivation；
   Frozen 只允许切出，绝不允许重新切入。
4. map/unmap/protect 先完成全部可失败 preflight，再以 PTE/parent 的最终写作为发布点，
   随后对 mutation 前捕获的 exact `resident_harts` 发 ASID+range RFENCE。invalid→valid
   也必须 fence，因为 RISC-V 允许缓存失败的页表遍历。只有全部 ACK 后才能把 inactive
   resident 位清掉、归还 leaf attachment/page/table storage；获得 X 权限还要对剩余
   active set 完成 `fence.i`。
5. D90/reclaim 在 AddressSpace 仍 active 时结构化拒绝。清完 leaf 后，root/ASID 复用前
   再做 exact resident 全量 closure；任何 RFENCE 失败都使本 runtime generation
   fail-stop，不能释放 backing、回滚为“未发 fence”或重试覆盖旧请求。

VS kernel 使用标准 SBI RFENCE extension：remote FENCE.I、remote SFENCE.VMA 与 remote
SFENCE.VMA_ASID。HiveBase 只接受当前 workspace route 内的 virtual-hart mask/base；为每个
目标发布不可覆盖的 request slot，目标在选定请求的 hgatp/VMID 下执行 `HFENCE.VVMA`，
再以 release ACK 完成屏障。source 等齐 exact ACK set 后才返回 SBI success；非法 route/
hart 使用 `SBI_ERR_INVALID_PARAM`，溢出的 address range 使用
`SBI_ERR_INVALID_ADDRESS`，busy、槽冲突或 ACK 超时是执行失败。`hart_mask_base` 按 SBI
编码先生成 virtual-hart 集（包括 `base = ULONG_MAX` 的 all-available 形式），再经过 immutable
workspace route 翻译，绝不能直接解释成 host hart 权限；`size = ULONG_MAX` 和
`start = size = 0` 都是全地址空间 closure，其他非页对齐 byte range 必须覆盖其接触的全部
页面。超时后的槽与全局 owner 保持终态，禁止下一请求覆盖它并制造假成功。

当前 C2 resource harness 使用 DTB enabled identity route，secondary 虽仍停靠但会服务
RFENCE slot；`-smp 1/2/4` 已对账 exact translation/I-cache ACK。这只证明 transport 与
closure 机制，不能写成 normal workspace 已可在全部 hart 调度。C3 必须由 exact
BootGeneration 绑定 per-workspace vCPU route、为可能并发的 workspace 分配不可冲突的
VMID，并把上述 activate/deactivate 接到正式 trap scheduler；在这之前，VMID=0 与 central
single-running-guest 只是冻结 POC 边界，不得扩展为多 hart 生产调度。

**地址角色**（以后不再混用「物理」一词）：

```
QEMU -m N  ──►  Host RAM  ──►  HPA（真实机器页）
guest 以为的物理地址      ──►  GPA（workspace 窗口）
进程指针                  ──►  GVA（统一链接 0x40000000 + W 块 …）
```

**分批（PLAN Task PT；实现不得一次改完）**：

| 批 | 做什么 | 明确不做什么 |
|---|---|---|
| PT-1 | 从 BootGeneration 的唯一平台资源清单取得全部 DTB memory ranges；逐 range 打印/对账；与现行 REGION_* 对照 | 不改任何映射；不在内存模块第二次解析 DTB |
| PT-2 | HPA 帧池（2MiB）；现行静态区登记为 reserved；所有自由 range 与 `region_alloc` 空闲集合守恒 | 不改 hgatp 内容；不发帧 |
| PT-3 | 动态 guest 的 G 阶段按帧建映射（GPA 连续、HPA 可散）；grow 先紧邻、否则散帧 + `hfence.gvma` | 不改内核 satp；loader / id 0/1 仍恒等；create 默认 2MiB |
| PT-4 | 页表页从 2MiB 帧切组（64 组）；8 组写死池退役。slab 用 reserved 空隙帧，不抢自由 first-fit | 该 POC 批次当时不改 syscall 0–12；目标迁移仍由 D110 完全取代；不改 W1/C/D 起点 |
| PT-5 | 内核/MM 看见「GPA 区块」（`map_block` a2 / create 镜像源）；恒等窗口数值不变 | 仍是 2MiB POC，不冒充 `docs/architecture/system-services/memory-service.md` §2.19 的 4KiB VM/pager；不做换出；不改 MM 池地址 |

PT-1–PT-5 只负责先消除写死 HPA 和恒等 G-stage，不再决定目标进程页粒度。随后 4KiB VM/pager 迁移必须显式淘汰调用方传裸地址的 `map_block/unmap_block` ABI，不能把 2MiB block 包一层新名字后继续使用。

### 2.10.4 终止后的 sealed layout 只能进入 teardown-only 状态

BootWired root已经StartCommit且随后进入D90时，InitialLayoutSeal既不能继续充当可执行布局，也不能
为了方便回滚而降级成普通`Building`。后者会重新开放map/protect/reseal等构造能力，使一个已固定
TerminationFact的Process在物理清理期间获得第二套合法布局历史。内核因此保留显式
`TerminalRollback`状态；它不是新的策略owner，而是同一AddressSpace线性生命周期中不可逆的回收门。

进入该状态的唯一authority是持有整代dense journal的BootRootMaterializer。事务必须在首个mutation前
对canonical root-set全部完成以下effect-free检查：exact Process与ExitOperation已经进入D90；
TerminationFact指向同一AddressSpace；AddressSpace仍是该root的`DraftBound`或`Frozen`；BootGeneration、
RootRole和InitialLayoutSeal digest全等；全部MappingRecord与resident PTE一致；device mapping ledger
为空。全部token准备完成后才可不可失败地整批提交；中途准备失败只销毁未消费token，地址空间零修改。

`TerminalRollback`固定以下操作矩阵：

| 操作 | 结果 |
|---|---|
| 普通map/protect/unmap、reseal、StartCommit、activate | 结构化拒绝 |
| canonical initial mapping只读核对与exact removal reservation | 允许 |
| resident leaf `Live -> Retiring -> detached`及shootdown closure | 允许，必须复用§2.10.1/§2.10.3原语 |
| 状态重试 | 只读核对exact generation/process/exit/role/seal与空reservation |
| 最终D90 AddressSpace reclaim | 仅在全部mapping、reservation、PTE、resident/device attachment均为空后允许 |

leaf detach、RFENCE或scrub失败不回退到`Frozen`/`DraftBound`，因为IPC/provider和进程freeze已经提交，
恢复执行会复活已撤销的安全边界。materializer保留原dense journal和当前回收子阶段向前重试。这个状态
也不能被普通SYSTEM MM pager观察或驱动；它只为kernel-private generation cleanup提供最小的删除能力。
页回滚必须复用§2.10.1的exact removal primitive：全量prepare成功前不清任何PTE；提交时先逆序detach
leaf并消费resident attachment，再清MappingRecord；外部backing scrub/recycle按journal逆序、逐页可重试。
scrub失败时已经detached的页绝不能重新attach，尚未处理的页也不能丢失其backing operation。全部页、
mapping和memory object shadow清空只说明`MmReadyFailureMemoryReclaimed`，空页表root、ASID和AddressSpace
generation仍属于D90，必须等typed AddressSpace receipt后才可复用。

这里的“typed AddressSpace receipt”不是允许PM调用`record_reclaim_receipt(AddressSpace)`代签。失败
BootGeneration采用唯一same-gate finalizer：它在effect-free阶段证明`TerminalRollback`的mapping、
reservation、PTE、resident/device attachment全空，并预检页表根与ASID/TLB回收；commit才紧邻真实
页表根/ASID释放写入D90 AddressSpace completion bit。HandleTable completion同理，只能在同一commit中
紧邻exact table close写入。随后Process/Thread/publication和root LaunchAuthority一并终结；任一可失败
检查都必须发生在首次mutation之前。全代按root index逆序推进，已完成root只形成ledger identity与
`CompletionRecord`可重证的连续suffix，不允许caller自报或通过稀疏bitmap跳过中间root。

全部AddressSpace进入`Reclaimed`后仍须执行一次整代只读审计，不能以槽为空代替内存清理证明。最终
cleanup digest同时绑定blueprint的object/mapping/resident实际需求、回滚阶段累计的exact释放计数与
rollback digest、原object registry/root object-set、每个root的placement digest和
InitialLayoutSeal digest、InitialHandleTable snapshot，以及对应`CompletionRecord`中的HandleTable/
AddressSpace reclaim事实。ledger resident receipt中的`final_layout_digest`是seal digest；placement
digest是独立事实，两者不得互换。只有审计全等才可擦除materializer残留的布局、对象、页、initial-handle
历史并进入`Retired`；该cleanup receipt不恢复页、不持有source，也不能转换为prepublication rollback。

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；把 G-stage fault 当普通进程 page-in；因一个获授权的 4KiB sealed page 就给 workspace 暴露包含其他安全域数据的整块 2MiB leaf；PT-1 就改 `-device loader` 地址。
