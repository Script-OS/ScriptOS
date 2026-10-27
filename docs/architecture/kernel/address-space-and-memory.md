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
`ResidentPageAuthority` 保存 backing identity/source、`MemorySecurityClass` 与 exact
`(AddressSpace generation, MappingId/epoch, GVA, ChargeOwner)` attachment；
`ResidentPageHandle` 只是带 page generation、authorization epoch 和 kernel-private integrity tag 的短期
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

handoff snapshot通过只映射给exact MM的temporary `RO+NX` import window传输。该projection进入
AddressSpace/PTE/resident机械账本和`InitialLayoutSeal v5`的独立transport digest，但不进入被导入的
VirtualLayoutRegistry语义集合。Ready/terminal teardown在释放source前必须先清PTE并完成exact
resident-hart fence；窗口关闭前MM固定在decision hart，不能把它变成普通共享mapping或跨进程Buffer。
transport page在同一个`ResidentPageAuthority`中使用专用identity/state，不具有MemoryObject claims、普通
install handle、fault或DMA入口；PTE close返回的move-only closure fact是scrub/recycle的必要输入，因而
仅有HiveBase scrub receipt不能提前释放backing。scrub gateway只允许在整窗PTE/fence关闭后运行；失败时
AddressSpace保持window mechanical closed、resident identity保持live并等待exact-idempotent重试，不允许
重映射恢复读取。immutable seal保留历史projection，Ready只关闭独立的mechanical open状态，不改写启动历史。

同一seal还固定唯一`LayoutWindow=[start,end)`。它是该AddressSpace所有初始与运行期用户布局的机械
边界，不是映射或第二套reservation。seal时kernel验证每条MappingRecord连同guard均在窗口内；之后
`MemoryControl`只接受完全位于该窗口内的SYSTEM MM projection。仅凭目标range canonical、当前PTE为空或
未与初始mapping重叠，都不足以越过该边界。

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
[`kernel-bootstrap-abi-v1.1.md`](../../interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md)。

formal boot workspace 的长期 resident arena同样遵守这条边界。C3由HiveBase在进入SoS前取得两个
typed 2MiB extents（4MiB），主线C4取得七个（14MiB）；Native18 M1候选取得八个（16MiB），
其物理账、布局、metadata、栈和恢复仍须完整重验。各profile在source/control所属private G-stage branch中发布连续 RWX megapage，
由SoS VS-stage PTE强制普通用户映射的W^X/NX；这是
kernel incarnation级物理池，不是用户映射。SoS只按4KiB resident slot取得GPA/operation receipt，HPA与
whole-extent lease始终留在HiveBase。content bytes由HiveBase的HS mapping写入；动态import bytes只经过
control backing中独立的第二个4KiB scratch page，该页在VS-stage为`U=0,RW,NX`且永不进入普通
AddressSpace。单页回收只在VS PTE、TLB与attachment闭合后scrub并推进operation；whole extent到formal
kernel teardown才在撤销private branch和G-stage fence后release，失败则quarantine。
C3 4MiB pool与1024个global VS leaf都是共享总额；主线C4物理槽为3584、独立global VS leaf为4096，
Native18 M1候选物理槽为4096且leaf仍为4096。boot semantic页和temporary import transport页必须按actual
stream尺寸合并admit并同时满足两上限，不能分别占满任一上限后才在运行期发现耗尽。

### 2.10.0 普通 AddressSpace 继承一个受封 supervisor branch

普通AddressSpace不能只有`PTE_U=1`的应用leaf。RISC-V写入目标`satp`后，下一条S-mode指令、trap
入口、kernel runtime private state和当前Thread的kernel stack仍必须可达；否则硬件切换本身就会把
kernel执行路径切断。legacy页表里存在kernel恒等区不能作为formal机制证据，普通resident mapping也
不能因为“只有kernel会访问”而继续置`PTE_U`。

M1固定复用formal bootstrap root中已经验证的一个supervisor L2 subtree。C3不允许实现自行挑选
空洞：D125/D126 machine profile固定slot 1（`0x4000_0000..0x8000_0000`）只放kernel
image/private、bootstrap stack和bootstrap page-table arena，slot 2
（`0x8000_0000..0xC000_0000`）只作全部普通root的用户`LayoutWindow`，D123 source/control、resident
scratch与DMA control从slot 3起始。旧exact-six把用户窗口也放在slot 1，必须先随machine-policy
digest与全部root profile一次迁移；迁移前禁止安装shared branch或进入Gate 2。
`BootstrapVsRootReceipt`封闭exact L2 index、root entry、subtree/table digest、
`kernel_binding_digest`与`U=0`、W^X权限；`VmCore`在创建任何AddressSpace前只接受这份一次性
kernel-private seal。

此后每个AddressSpace root只安装一个相同的external subtree entry：

1. 用户`LayoutWindow`、初始layout与运行期MM请求都必须避开该L2 slot；普通map/unmap/protect、
   user-range query、fault与Device mapping在看到这个slot时结构化拒绝；
2. subtree页表和backing由kernel incarnation拥有，不计入进程的`ResidentPageId`、MemoryObject、
   user leaf attachment或`InitialLayoutSeal`，也不对VU/MM暴露句柄；
3. `switch_address_space` preflight必须重查目标root仍持有exact sealed entry。硬件`satp`切换后继续
   执行同一kernel code，再按现有不可失败尾部更新VM active/resident-hart ledger；
4. D130只遍历并回收本AddressSpace拥有的user/device leaf。final release在active hart归零后验证并
   断开supervisor entry，再释放本地root/ASID；不得递归清理或释放共享bootstrap subtree；
5. bootstrap kernel root与subtree backing活到kernel incarnation终止。任何AddressSpace尚存时，
   HiveBase和SoS都不得回收或替换它。

实现上不为这份kernel-incarnation级视图增加per-AddressSpace owner或引用计数。formal bootstrap从
`BootstrapVsRootReceipt`投影一份不可复制的`BootstrapSupervisorBranchSeal`；它只封闭source
bootstrap root、L2 index、exact non-leaf entry、reachable subtree digest、table-arena边界和
`kernel_binding_digest`，不是Handle、capability或新authority。`VmCore`只允许采用一次，并且adopt
preflight必须证明页表池尚无allocated root、ASID binding、leaf attachment与active/resident hart；这样不需要给已存在
root补写branch，也不存在部分安装回滚。adopt后每次`alloc_root`在发布root identity以前不可失败地写入
同一entry；未采用seal的普通机制测试仍不能被当作C3 production root证据。

`VmCore`把该slot当作opaque external entry，而不是把bootstrap table页伪造成自己pool中的`TableRef`。
所有按GVA进入的map/query/protect/unmap、fault与device入口必须先检查L2 index，在调用`child_index`、
创建中间表或查询leaf attachment以前返回专用reserved-range错误；任何内部walk若在其它slot遇到pool
外child仍是`Corrupt`。只读用户页查询只核对root的exact entry及本地用户PTE/attachment，不进入external
subtree，也不为每个uaccess页重算其digest。完整subtree digest在建表时验证，并在`VmCore`唯一一次adopt
时再次验证；adopt后页表树由kernel incarnation独占，没有合法生产写入路径。运行期的页表变更、发布及
scheduler/teardown门核对root的exact entry，并验证实际本地路径、PTE与owner，不重算external subtree
digest。同一独占mutation gate内，prepare完成本地路径检查后，commit/abort只复核prepared token绑定的
本地路径、PTE和attachment。D130的count/hash/retire/clear和整树membership按canonical L2顺序遍历时，在
该slot只核对entry与seal完全相同后跳过，不读取external child、不生成`ResidentPageId`或leaf owner。
`free_root`同样先证明AddressSpace inactive、entry exact和本地leaf已闭合，再断开该root entry，完成
whole-root shootdown，最后只递归释放其余local table页与ASID。seal的owner活到kernel incarnation结束，
所以这里不需要也不允许“最后一个进程替subtree free backing”的引用计数。

bootstrap arena作为slot 1中的RW+NX leaf alias不是Sv39 recursive mapping：硬件页表下降仍只沿non-leaf
entry，data alias不会被自动解释为下一层。该alias供kernel-private bootstrap代码在建表时写入页表；
adopt后没有合法生产路径再写slot 1页表树。普通VM API不能取得其裸地址或进入该slot，subtree页表页
由kernel incarnation独占且不得进入D130。运行期复验各root的exact entry和受操作影响的本地用户PTE、
range与owner即可；重复对整棵external subtree做hash不会提供独立于内核内存完整性的安全边界。

这里没有增加第二个页表authority：seal只是一份不可变的kernel执行视图，实际AddressSpace root、ASID、
user PTE和D130仍由同一个`VmCore`管理。当前不采用KPTI式双页trampoline，因为它会要求把VM硬件切换与
active ledger改成新的两阶段提交；这项安全硬化可以后置，但必须单独设计，不能偷偷改变本节原子顺序。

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

权限变更遵守同一纪律。`prepare_protect_resident_4k`必须在改写PTE以前核对exact root、VA、
PTE原文、可选的exact `ResidentPageId`和leaf-ledger槽，并把attachment暂置`Retiring`；这样
Buffer custody等多页事务可以先完成整批owner/provider/resident/capacity预检，再产生第一项
PTE effect。abort只恢复attachment状态，不需要shootdown；commit改写权限、完成exact-hart
shootdown，若新增X再完成I-cache closure，最后才解除`Retiring`。ordinary `protect_4k`也只能
复用这条线性primitive。不存在一条“单页较简单，所以直接改PTE”的旁路。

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
- AddressSpace 以同一个有界 runtime layout ledger 保存 SYSTEM MM reservation 的 kernel projection；
  Device 与 MM-backed Buffer 共用 `VirtualLayoutReservationId(slot,generation)` 名字空间，不能各自
  维护数组或把同一 identity 按另一用途解释。Device 状态固定为
  `DeviceReserved -> Prepared -> DeviceLive -> DeviceClosing -> Released`。`Released` 只证明
  Device attachment、VS PTE 与 HS aperture 已终止；SYSTEM MM 对 exact slot+generation 确认后
  才推进 projection generation 并允许复用。D90 在遍历 resident leaf 前必须证明当前 AS
  generation 不存在上述任一状态；`DeviceClosing/Released` 已无 PTE，单靠页表扫描无法发现。

  bulk Buffer projection 先绑定 exact invisible Buffer generation、owner MappingRecord window 与
  provider MappingRecord，进入 `BulkReserved`。runtime mapping ledger 只保存
  `BulkReserved <-> BulkPublished`：前者表示 provider PTE 不存在、owner 保持原 ceiling，后者绑定 exact
  Buffer/Invocation/operation sequence、mode、实际页数和 canonical resident-set digest。短生命
  Returning/Restored 只存在于 move-only VM token 与 Buffer custody journal，不能再复制一份长期 ledger
  状态。任一 bulk 状态同时阻止 owner 和 provider D90 reclaim，不能只按 provider range 查询。Device 与
  bulk 在同一 AddressSpace 的投影区间必须互斥。

该分域不是第二份设备策略权威：SYSTEM MM 独占 placement policy 与
`VirtualLayoutRegistry`，Device authority 保存 driver/lease/window 与 attachment，AddressSpace
runtime ledger 只保存 MM reservation 的代际/用途投影及 PTE 撤销所需派生事实，HiveBase 独占 HPA/G-stage
事实。四者只能由 device mapping composite 按
[`device-and-resource.md` §4](../system-services/device-and-resource.md) 的顺序联合推进。

### 2.10.3 exact-hart translation 与 I-cache closure

跨 hart 页表一致性不是“广播一次 IPI”或“本地执行一次 `sfence.vma`”。内核必须保存
AddressSpace 的 exact virtual-hart 使用事实，HiveBase 必须把已验证的 virtual-hart route
转换为 host hart 请求，并且只有在每个目标执行 fence 并发布 ACK 后才允许 mutation 事务
继续。三层权威固定如下：

| 事实/动作 | 唯一权威 | 禁止替代 |
|---|---|---|
| 经 HiveBase execution record 导入的 `schedulable_harts`、每 hart 当前 ASID、每 ASID 的 `active_harts/resident_harts` | sos-kernel | BootGeneration/MM/PM/调用 payload 临时提供或扩大 mask |
| workspace vCPU → host hart route、当前 VMID/hgatp、目标 hart fence/ACK | HiveBase | 内核把 virtual mask 当 HPA/host hart mask |
| MappingRecord、page attachment、是否需要改 PTE | SYSTEM MM + kernel typed primitive | HiveBase 猜测进程地址空间 |

`active_harts` 表示此刻可能使用目标 `satp` 的 hart；`resident_harts` 表示从上一次成功
shootdown 后可能仍缓存该 ASID translation 的 hart。调度切出只能清 `active`，不能清
`resident`。一次成功 shootdown 后，`resident = active`；未收到全部 ACK 时两者均不得被
伪装成已闭合。状态顺序是：

1. HiveBase 是 workspace vCPU→host hart route 的唯一权威。formal bootstrap 在全部
   machine-policy/signed-plan/entry 复核通过后，才把 execution record 的 route 一次导入为
   sos-kernel immutable `schedulable_harts`。ABI v1 只表达 exact `decision_vhart` 的单位集合；零/超出
   0..63、二次安装、domain 外 hart 都失败。BootGeneration 可绑定该 ceiling，不能创造或
   扩大它；未来多 vCPU 必须由新 bootstrap ABI revision 的 canonical route descriptor 表达。
2. 调度切换必须是一个持有唯一 scheduler/VM gate 的 composite，不存在独立公开的
   activate/deactivate 半边。composite 先核对该 hart 的当前 ASID 与 old exact generation，
   再对 target hart 完成目标 ASID 的全量 translation closure 和 `fence.i`。首次执行也
   必须 `fence.i`：executable mapping 可能在该 hart inactive 时安装，I-cache 不以“从未
   active 于此 ASID”自动证明新鲜。
3. 上述 closure 成功后，composite 不可失败地写目标 `satp`，随即以一个提交点把
   `hart_active_asid` 和两个 ASID 的 active set 从 old 改为 target；旧 `resident` 保留，目标
   `resident` 加入该 hart。硬件写入后禁止任何新的 Result/分配/IPC 步骤，避免硬件真值与
   ledger 分裂。退出可以先冻结 AddressSpace，但 Frozen 只允许作为 old 切到
   kernel/另一 Live target，绝不允许作为 target 重新切入。
4. map/unmap/protect 先完成全部可失败 preflight，再以 PTE/parent 的最终写作为发布点，
   随后对 mutation 前捕获的 exact `resident_harts` 发 ASID+range RFENCE。invalid→valid
   也必须 fence，因为 RISC-V 允许缓存失败的页表遍历。只有全部 ACK 后才能把 inactive
   resident 位清掉、归还 leaf attachment/page/table storage；获得 X 权限还要对剩余
   active set 完成 `fence.i`。
5. D90/reclaim 在 AddressSpace 仍 active 时结构化拒绝。清完 leaf 后，root/ASID 复用前
   再做 exact resident 全量 closure；任何 RFENCE 失败都使本 runtime generation
   fail-stop，不能释放 backing、回滚为“未发 fence”或重试覆盖旧请求。

跨两个 AddressSpace 的 Buffer custody 不能把上述规则解释成“分别修改两边页表，各自
shootdown 一次”。即使每个单页 primitive 都正确，provider 若在多页 PTE 顺序提交期间继续
执行，仍可在 Invocation 尚未发布时观察到部分窗口；owner 的其它执行 hart 也可能在降权完成前
继续写入。因此第一个 PTE effect 以前，kernel runtime 必须取得一份同时覆盖 exact owner 与
provider AddressSpace generation 的短生命联合 mutation lease：

1. lease identity 固定 exact `Buffer ObjectRef`、`Invocation ObjectRef` 和单调 operation
   sequence；两个 AddressSpace 按 canonical slot 顺序在同一 kernel mutation gate 内占用，
   调用 payload 不能提交锁、hart mask、root 或 ASID；
2. M1 单 hart publication 只在 owner 的 `active_harts` **恰好**等于 current trap hart、provider
   `active_harts = 0` 时成功。原 return 路径使用下列三种受信投影：正常 Reply 是 provider exact current
   trap hart + owner inactive；caller cancel 是 owner exact current trap hart + provider inactive；
   deadline/provider-death/D90 的后台 terminal cleanup 要求两侧都 inactive。`current_hart/current_space`
   或 quiescent 事实来自 trap frame/调度器/lifecycle，不来自 descriptor；它们必须先被 lifecycle 收束为
   私有字段的 opaque execution projection，mapping/IPC 入口不接受裸 hart 号，也没有 production
   constructor 可供普通模块代签。普通 Current 的当前执行者不属于两参与
   AddressSpace、任一 peer 还有其它 active hart、或 quiescent 声明与两侧 VM active set 不符时返回
   `WouldBlock`，所有已 prepare 的 leaf/capacity token effect-free abort；

   上述普通 Current 的 production constructor 只接受 scheduler 一次观察得到的
   `CurrentHartExecutionProjection{CurrentExecutionProjection, virtual_hart}`。lifecycle 随后反查 exact Live
   Process、Ready/Running 对应 Thread owner、AddressSpace generation/root/ASID、编码后的 `satp`，并要求 VM
   ledger 对该 root 的 `active_harts` 恰为 `1 << virtual_hart`，才生成上述 opaque projection。formal
   publication 已具备这份强观察；legacy/no-scheduler 返回 `None`。outer prepare 仅在确实发现 bulk attachment
   后要求它，所以普通 control/capability 调用不会被无关的 cross-AS scheduler 门阻塞。

   同 gate 的 terminal-only projection 另按
   [startup-and-exit.md §D90](../execution/startup-and-exit.md) 联合实际 current/VM 与原 exact Term：
   第三方 current 要求两参与 AS inactive；current 是 Live peer 时，只准另一侧 exact 已终止 target
   Frozen 且 active0。它同 gate prepare/revalidate，不接收 client hart mask，也不能用于 ordinary
   Published-only publication/terminal 入口。普通 Current 仍拒 Frozen、原全局 inactive driver保持；
   此机制不代签新的 IPC caller、survivor wakes 或未来 SMP rendezvous验收。
3. lease 存续期间，两侧新的 scheduler activate/deactivate、page fault/install、map/unmap/protect、
   device projection 变更和 D90 freeze/reclaim 都必须结构化拒绝。顺序写入多页 PTE 可以发生，
   但没有任一用户执行上下文能够观察中间态；
4. outer transaction 完成 owner restriction/removal、exact-hart closure、resident attachment
   转移、provider PTE 发布、Buffer journal 翻转和 Invocation/handle 可见性以后，才可释放 lease。
   若第一项 PTE effect 之后出现无法确认的 fence/teardown 结果，必须保持 lease 对应的
   Closing/Revoked 隔离事实并 fail-stop，不能释放 lease 后把调用伪装成普通失败；
5. SMP 不能沿用“等 provider 自然 inactive”的可用性限制。扩展时要保持同一个 lease 语义，
   以 scheduler rendezvous 把两个 exact active set 带到安全点并冻结新进入，再执行同一提交；
   rendezvous 完成前不产生 PTE effect。不得以全局自旋锁、广播请求已发送或删掉 lease 来冒充
   执行闭包。

当前 kernel mechanism 已用唯一 `switch_address_space` composite 线性化
target closure、硬件 `satp` 边与 old→target active 归属，并保存 per-AddressSpace lease ledger；
M1 bulk prepare 会核对 exact VM
`active_harts`，并在 lease 期间关闭 scheduler、D90 和 device mapping 入口。runtime layout ledger 已统一
Device/Bulk slot generation；多页 composite 先为全部 owner/provider leaf 与 resident attachment 完成
effect-free prepare，再按“全部 owner 限权/撤销 -> 全部 resident attachment 转移 -> 全部 provider PTE
发布”的顺序不可失败提交，return 按完全逆序闭合。publication/return receipt 绑定 canonical page order、
exact ResidentPageId、两侧 GVA、Buffer/Invocation/operation 与 mapping generations。execution lease 被作为
move-only token交回 outer gate，在 provider request BorrowScope 可见或 return 时该 scope 已撤下、owner
冻结已解除以前不能释放。
当前仍未接入 IPC outer HandleTable/Invocation visibility，因此 formal bulk attachment 继续 fail closed；
不能把独立 mechanism test 解释为生产数据面已开放。

VS kernel 使用标准 [SBI RFENCE extension](https://docs.riscv.org/reference/sbi/v3.0/ext-rfence.html)：remote FENCE.I、remote SFENCE.VMA 与 remote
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
closure 机制，不能写成 normal workspace 已可在全部 hart 调度。formal bootstrap v1 已把
execution record 的 exact 单一 decision vHart 在 runtime 可见前导入 VM domain；这不等于已有
Running Thread 或调度闭环。C3 formal RFENCE 从同一 entered record 的 receipt 取 vHart、
decision host hart 与 hgatp/VMID，将合法 virtual mask/base 译成该唯一 host target，再复用原
RFENCE gate/slot/ACK。all-available 也只选择此绑定，不能扩大到 DTB enabled hart 集；
guest 收到标准 SBI success/error 与零 value，host ACK mask 不外传。
这条固定单 hart SYSTEM route 不代表多 workspace 或多 hart 生产调度完成；扩展前仍须让
可能并发的 workspace 持有不可冲突的 VMID，并闭合各自 route 与正式 trap scheduler。
VMID=0 与 central single-running-guest 只属于冻结 POC 边界。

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

BootWired root 已 StartCommit 且真正进入 D90 后，`InitialLayoutSeal` 既不能继续充当可执行布局，也不能
为了回收而降级成普通 `Building`。内核保留 `TerminalRollback` 作为同一 AddressSpace 生命周期中的
不可逆机械删除门；它不是新策略 owner，普通 map/protect/reseal/start 全部拒绝，只允许 canonical
initial mapping 的 exact removal、shootdown closure 与最终 D90 reclaim。

MM 的一次初始化失败报告不会进入该状态。只有 exact Process 已 freeze，且 HiveBase 已授权本代 terminal
teardown 时，generation-scoped kernel composite 才能在首个 mutation 前预检 Process/ExitOperation、
AddressSpace/BootGeneration/RootRole/seal、PTE/resident 与 device ledger，再提交
`TerminalRollback`。materializer只提供仍持有的 dense boot journal，不能自主冻结 PM、选择整代清理
时机或成为 AddressSpace reclaim authority。

页回滚必须复用 §2.10.1/§2.10.3 的 removal primitive：prepare 全部成功前不清 PTE；提交后只向前
完成 detach、exact-hart shootdown、backing scrub 与 typed receipt。失败不得恢复执行或把状态退回
`Frozen/DraftBound`。页表根、ASID、HandleTable、Process/Thread 与 LaunchAuthority 仍由各自 D90 gate
在真实资源动作旁写入 completion；任何聚合 coordinator 都不能代签。HiveBase 只有在全部 typed
terminal receipts 与 generation ledger 全等后才能复用 workspace/G-stage 资源。

D130进一步把这一原则统一到所有AddressSpace：boot materializer的dense journal只提供expected-set
等值约束，不拥有删除权；普通D90和已发布BootRoot rollback都由同一个kernel-local
lifecycle/VM/resident/HiveBase composite推进。全地址空间prepare固定全部resident leaf与attachment后才允许
首个PTE effect；detach以后以page authority中的exact teardown key保存恢复真值。zero-reference page必须
消费HiveBase scrub receipt并推进resident generation；仍有其它合法`ReadBorrowed` attachment的page只移除
本AS引用、保留原claims并记录`RetainedShared`，不得误擦除。Private、WriteTransferred和SystemSecret不能用共享
保留完成。只有空root、ASID与旧AddressSpace generation真实回收后，private typed receipt才能在同一本地
gate写入lifecycle；raw `ReclaimDomain`/布尔代签全部删除。完整字段、失败状态与实现顺序见
[`D130-address-space-reclaim.md`](../../decisions/D130-address-space-reclaim.md)。

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；把 G-stage fault 当普通进程 page-in；因一个获授权的 4KiB sealed page 就给 workspace 暴露包含其他安全域数据的整块 2MiB leaf；PT-1 就改 `-device loader` 地址。
