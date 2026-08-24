# 页表与物理内存所有权（原 §2.10）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.10 页表与物理内存所有权（D65/D121；粒度与 fault 语义由 D93–D98 收束）

> 目标：QEMU 只指定这块「硬件」有多少 RAM，并在 DTB 中如实描述全部 memory
> ranges；虚实转换、帧分配、workspace 窗口全部由 ScriptOS 自管。不是移植 Linux mm，
> 也不是 mimalloc。完整平台输入与验收矩阵见
> [`platforms/qemu/index.md`](../../platforms/qemu/index.md)。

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
6. **装配镜像先保留**：`-device loader` 写入的 HPA 在发现后记 reserved，PT-1/2 不搬。
   运行期装载（cache / vfs 物化）走帧池；C7 删除 loader 后，对应 reserve 也必须从
   正式 BootGeneration 输入推导，不能留下空洞常量。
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

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；把 G-stage fault 当普通进程 page-in；因一个获授权的 4KiB sealed page 就给 workspace 暴露包含其他安全域数据的整块 2MiB leaf；PT-1 就改 `-device loader` 地址。
