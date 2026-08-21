# 页表与物理内存所有权（原 §2.10）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.10 页表与物理内存所有权（D65；粒度与 fault 语义由 D93–D98 收束）

> 目标：QEMU 只指定这块「硬件」有多少 RAM；虚实转换、帧分配、workspace 窗口全部由 ScriptOS 自管。不是移植 Linux mm，也不是 mimalloc。

**现状（要摆脱的写死）**：`run.sh -m 256M` 已给出 RAM，但系统把 `0x80000000..0x90000000` 与一批 HPA（内核 32MiB、B2、cache、ramdisk、MM 池 8×2MiB）写死在常量里。G 阶段几乎恒等（GPA=HPA，D28）；grow 只能吃紧邻空闲。换 `-m` 或非相邻空闲即失效。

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
5. **帧池来自发现的 RAM**：DTB `/memory` `reg` 减去保留（固件、HS、QEMU loader 镜像、MMIO）。页表页本身也从帧池出，淘汰写死 8 组 PT 池。
6. **装配镜像先保留**：`-device loader` 写入的 HPA 在发现后记 reserved，PT-1/2 不搬。运行期装载（cache / vfs 物化）走帧池。

**地址角色**（以后不再混用「物理」一词）：

```
QEMU -m N  ──►  Host RAM  ──►  HPA（真实机器页）
guest 以为的物理地址      ──►  GPA（workspace 窗口）
进程指针                  ──►  GVA（统一链接 0x40000000 + W 块 …）
```

**分批（PLAN Task PT；实现不得一次改完）**：

| 批 | 做什么 | 明确不做什么 |
|---|---|---|
| PT-1 | 发现 RAM（DTB `/memory` 或 opaque）；打印基址/长度；与现行 REGION_* 对照 | 不改任何映射 |
| PT-2 | HPA 帧池（2MiB）；现行静态区登记为 reserved；自由帧与 `region_alloc` 空闲同构 | 不改 hgatp 内容；不发帧 |
| PT-3 | 动态 guest 的 G 阶段按帧建映射（GPA 连续、HPA 可散）；grow 先紧邻、否则散帧 + `hfence.gvma` | 不改内核 satp；loader / id 0/1 仍恒等；create 默认 2MiB |
| PT-4 | 页表页从 2MiB 帧切组（64 组）；8 组写死池退役。slab 用 reserved 空隙帧，不抢自由 first-fit | 该 POC 批次当时不改 syscall 0–12；目标迁移仍由 D110 完全取代；不改 W1/C/D 起点 |
| PT-5 | 内核/MM 看见「GPA 区块」（`map_block` a2 / create 镜像源）；恒等窗口数值不变 | 仍是 2MiB POC，不冒充 `docs/architecture/system-services/memory-service.md` §2.19 的 4KiB VM/pager；不做换出；不改 MM 池地址 |

PT-1–PT-5 只负责先消除写死 HPA 和恒等 G-stage，不再决定目标进程页粒度。随后 4KiB VM/pager 迁移必须显式淘汰调用方传裸地址的 `map_block/unmap_block` ABI，不能把 2MiB block 包一层新名字后继续使用。

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；把 G-stage fault 当普通进程 page-in；因一个获授权的 4KiB sealed page 就给 workspace 暴露包含其他安全域数据的整块 2MiB leaf；PT-1 就改 `-device loader` 地址。

