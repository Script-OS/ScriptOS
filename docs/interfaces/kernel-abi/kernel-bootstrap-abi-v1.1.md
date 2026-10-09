# ScriptOS kernel bootstrap ABI v1.1

> 状态：**权威机器入口契约**。本文只定义 HiveBase 第一次进入 SoS kernel 时的执行状态，
> 不属于 Native VU ABI，不分配 `HandleType`，也不为旧 QEMU loader binary 提供兼容入口。

发布名遵循 [`../versioning.md`](../versioning.md)。`KernelBootstrapAbiRevision = 1` 表示 major
family 1；本次命名为 v1.1 不改变寄存器或 bundle bytes。

## 1. 适用边界

`KernelBootstrapAbiRevision = 1` 只接受
`ExecutionClass::NativeRv64Integer` 与 `ScriptOsKernelImageAbiRevision = 1`。输入镜像必须来自
[`boot-bundle-v1.1.md`](../storage-formats/boot-bundle-v1.1.md) 中全局唯一的
`KernelBootstrapPlan + KernelImageBytes`，并已经由 HiveBase 完成 copy/zero、digest、W^X、
G-stage 和 stack/guard 物化。ELF 只是离线 builder 输入；HiveBase不解析ELF、不查symbol、不执行
relocation或依赖搜索。formal kernel允许一个kernel-only的sealed self-relocation前导：`_start`在进入
任何Rust、建立`gp`或解引用静态指针以前，只消费链接器给出的canonical `Elf64_Rela`连续表，并且只
接受`symbol=0, type=R_RISCV_RELATIVE`。这不是Native VU loader、动态链接器或第二种bootstrap入口。

formal kernel 的权威构建输入为`targets/scriptos-rv64.json`：RV64IMAC、integer `lp64`、
medium code model、PIC。当前可复算门固定使用`nightly-2026-07-20 + rust-src`，通过`build-std`
重新构建PIC `core/compiler_builtins`并使用`panic=immediate-abort`。标准
`riscv64gc-unknown-none-elf`预编译`core`含绝对`R_RISCV_64`，即使本仓库crate加
`relocation-model=pic`也不能变成合规输入，因此不得以固定地址`ET_EXEC`、symbol relocation、
import或跳过sysroot重建作为fallback。
该ELF以global absolute `SOS_BOOTSTRAP_MIN_STACK_BYTES`声明启动路径最小stack，offline builder只可
选择不小于它的实际mapping；symbol不进入最终page template或运行时ABI。

self-relocation表和离线门必须同时满足：

1. image/RELA/GOT/data linker bounds的起止值全部8-byte aligned；RELA长度为24-byte整倍数，entry
   count不超过4096；空RELA仍要求aligned且相等的start/end；
2. 每项`r_info`只能是symbol 0与RISC-V type 3；`r_offset`严格递增、无重复、8字节对齐，完整8字节目标只能位于非execute的writable
   kernel image mapping；禁止写RX、RO、NOBITS外部、stack、page-table arena或boot-private aperture；
3. `r_addend`按无符号image-relative地址解释，必须指向某个kernel image mapping的memory范围；
   actual base、target和value的加法都不得溢出；
4. `_start`从当前PC/zero-entry `_start`推导actual image base，不能相信尚未独立复核的`a1`；先完整
   扫描并证明全部记录，再从头应用，第一条写之后不得出现普通可恢复失败；
5. `_start`在读取table以前直接读取并核对 VS 可见的 bootstrap CSR：`vsstatus` 必须为
   `0x0000000200000000`（`2 << 32`，`UXL=2` 即 VU XLEN=64，其余位全零），而 `satp`、`sie`、
   `stvec` 与 `sscratch` 必须全为零；这些检查不能延后到Rust，因为半完成的relocation区间不允许
   存在可达interrupt或trap入口。这里的 `sstatus`/`satp`/`sie`/`stvec`/`sscratch` 是 VS 模式下
   的 CSR 访问名称，分别对应 `vsstatus`/`vsatp`/`vsie`/`vstvec`/`vsscratch`；`UXL` 是 WARL，
   实现可以将其做成 `hstatus.VSXL` 的只读副本；
6. table自身位于sealed R+NX mapping并由`KernelImageBytes` digest覆盖。应用完成后执行release fence，
   才允许建立`gp`和调用Rust；Rust必须用同一table、actual base和链接器边界逐项复核live target恰为
   `base + addend`，并铸造只能由这条路径产生的formal-private线性relocation proof；
7. linker保留的`.got[0] = _DYNAMIC`不是relocation target，而是不可执行、不可读取为指针的inert
   loader metadata。offline gate必须核对该槽恰等于link-time `_DYNAMIC`，同时拒绝`DT_NEEDED`、
   `DT_PLTGOT`、PLT/JMPREL、TEXTREL及任何dynamic-loader消费者；运行时不得把它写零、加base或当作
   canonical RELA之外的第二条隐式relocation。v1也必须以`-z norelro`生成formal kernel，并拒绝
   `PT_GNU_RELRO`：当前入口没有在relocation后把`.got`的VS PTE降为只读，接受该header会伪造未兑现的
   安全属性。只有新的loader policy同时定义并实现降权线性化点时才能恢复RELRO；彻底移除这组无用
   metadata仍属于后续构建整洁项。

HiveBase在跳转以前逐mapping回读得到的`mapping_content_digest`只表示canonical
**source-image content**：它覆盖尚未应用relocation、但已经copy/zero/seal的page-template字节，不是
进入后可再次比较的live-memory digest。重定位后的完成事实不复制第二份同义digest；sealed
`kernel_binding_digest + exact image group base + canonical RELA table`已经唯一决定全部期望值。
`BootstrapVsRootReceipt`本身不能冒充这项证明，因为HiveBase在跳转前已经把execution record标为
`Entered`；只有上述Rust逐项复核产生的线性proof与该receipt合并后，formal root publication和Gate 1
runtime才可继续。HiveBase terminal仍以现有
`Entered KernelBootstrapExecutionRecord + kernel_binding_digest + root-set operation`闭合source，wire和
`materialized_operation_digest`不新增重复字段。

空表仍是同一契约的合法特例，不形成zero-relocation兼容分支。普通BootService root与Native VU ELF
不获得这项kernel入口特权，仍由各自producer拒绝所有未离线完成的runtime relocation。

旧 `crates/sos-kernel` QEMU loader 工件不是本 ABI 的另一个 revision。它只作为 C7 前冻结的 Git
回归资产存在，不能与本入口共享 release image、trap route、dispatcher 或运行期选择器。

## 2. 第一次进入时的机器状态

HiveBase 只允许 unique decision hart 从一份 live `KernelBootstrapExecutionRecord` 进入一次。
首次 instruction retirement 前必须满足：后续 formal quiescent handler 若要求清洁的完整
`vsstatus`，也必须保留这个 RV64 UXL 值；不能在启动通过后又以完整零值检查它。

| 状态 | v1 exact rule |
|---|---|
| privilege | VS-mode；不是 VU、HS 或旧 guest rotation context |
| `pc` | `entry_mapping.final_gpa + entry_offset`，位于 RX `SealedImage` |
| `sp` | 位于 `BootstrapStack` 可映射区，16-byte aligned；双 guard 在 G-stage 不可达 |
| `vsatp` | Bare (`MODE=0`) |
| `hgatp` | 指向本次 boot workspace 的完整 Sv39x4 root；VMID/root generation 与 execution record 全等 |
| `hstatus.VSXL` | `2`，明确选择 VS XLEN=64；首次进入与后续 VS return 均不得依赖写入保留编码 `0` 后的 WARL 回读结果 |
| `vsstatus` | v1 exact `0x0000000200000000` (`2 << 32`)：`UXL=2` 即 VU XLEN=64，其余位全零；因此 `SIE=0`、FP/vector Off，先前 privilege 状态不得泄漏 |
| `vsie` | v1 exact `0`；kernel 安装 trap state 前不存在已启用 VS interrupt |
| `vstvec`/`vsscratch` | `0`；kernel 在允许 VS interrupt/exception 前自行安装 |
| `a0` | nonzero virtual hart identity；必须等于 execution record 的 decision-vhart |
| `a1` | kernel image placement-group base GPA |
| `a2` | bootstrap stack placement-group base GPA |
| `a3` | VS bootstrap page-table placement-group base GPA |
| `a4` | exact `KernelBootstrapAbiRevision=1` |
| `a5` | entry feature bitmap；v1 exact `0` |
| `a6` | future canonical extension descriptor base；v1 exact `0` |
| `a7` | future canonical extension descriptor bytes；v1 exact `0` |
| `ra/gp/tp/t0..t6/s0..s11` | `0`；entry 自行建立 `gp/tp` 和保存区 |
| FP/vector state | Off；首次使用只能经正式 lazy-state 机制启用 |

`sp` 的实际 padding 由 HiveBase 在 plan 允许范围内选择并写入 receipt；entropy 不可用时只能
标记 `DegradedNoEntropy`，不能声称随机化。首次进入使用 VS Bare，因此 `pc/sp` 的数值是 GPA；
安全性来自 exact G-stage mapping，而不是恒等 HPA 或固定 machine address。

`a1..a3` 同样只是 execution-record-derived 的启动坐标，不是 capability、caller input 或 bundle
字段。HiveBase 必须从已经物化并完成窗口/对齐核验的三组 final placement生成它们，同时把八个
entry words按顺序纳入 `KernelBootstrapReceipt` digest。SoS 在写第一条 PTE 前必须从 signed plan
重算每条 mapping 的 final GPA，并核对当前 `pc`、`sp`、三组 base、stack padding边界和 machine-private
window；任一不一致 fail closed。

`a0` 是当次 workspace 的当前 virtual-hart 坐标，不是 host/physical hart id。v1 只支持
单 vCPU route：SoS 完成上述全部 entry/machine/plan 复核且激活 bootstrap root 后，必须在
runtime 对 trap/Process 可见前把 exact `1 << a0` 一次安装为 immutable
`schedulable_harts`。`a0=0`、`a0>=64`、二次安装都 fail closed。BootGeneration 可以绑定此
route，不能用 manifest 或 IPC payload 扩大它。未来多 vCPU 集合不得复用一个 `a0`
整数冒充 bitmask；必须由新 bootstrap ABI revision 启用 `a5..a7` 预留面中的 canonical
read-only route descriptor，并一并固定 HiveBase 路由、入口和 digest 契约。

`a5..a7` 是显式保留面，不是可忽略 scratch。v1 对任一非零值都拒绝。未来只有新的 bootstrap ABI
revision 才能定义 feature bit或`(extension_base, extension_bytes)`指向的 canonical read-only
descriptor，并同时固定其 schema、owner、映射和 digest；当前版本不分配 descriptor page，也不允许
通过这三个寄存器偷渡裸地址或可转移 authority。

HiveBase 的 entry assembly 只能接收 execution record 内嵌的 `BootKernelTrapFrame` 指针，不能接收
调用方提供的 pc、sp、VMID、virtual hart 或寄存器数组。首次进入前，generation 的 G-stage owner
核验 exact root/VMID/decision hart，完成该 VMID 的本地 `hfence.gvma` 并记录 active/resident hart；
随后汇编保存 decision hart 的 HS continuation、安装本 ABI 专用 `stvec`，才写入 exact
`hgatp(MODE=Sv39x4, VMID, root)`。汇编把 HS `sstatus` 收束为 `SPP=1, SIE=0, SPIE=1`；既有
`hstatus.SPV=1` 配合 `SPP=1` 使首次 `sret` 返回 VS，并允许此后接收 HS STIP。全部 VS CSR
和通用寄存器仍恢复为上表状态。这不是 guest `vsstatus`
的中断使能。execution record 在 `sret` 前已经从 Published 单向推进到 Entered；汇编错误、意外
返回或部分 CSR 写入都不能重新进入，也不能回退到 legacy guest。

上述首次进入的VS身份不能用于后续每一次trap恢复。物理中断可能打断VU代码；formal HS入口
须先检查硬件`hstatus.SPV=1`，在恢复host状态前保存硬件`sstatus.SPP`，返回时据此恢复VU/VS，
同时保留`hstatus.VSXL=2`。guest的`vsstatus.SPP`不表示被HS打断时的当前身份，不能用作该事实。
此运行期修正见D126；record-private保存字段不进入本公开bootstrap寄存器或wire。

## 3. 建立 SoS bootstrap root

本ABI的bootstrap stack下限固定为`SOS_BOOTSTRAP_MIN_STACK_BYTES = 64KiB`，只覆盖HiveBase进入kernel
ELF、建立第一份Sv39 root和初始化不移动runtime storage之前的调用链。它与Native ABI中每个formal
Thread及kernel idle domain使用的32KiB runtime stack是不同mapping、不同owner、不同验收门；bootstrap
完成以后不能把这64KiB继续当成trap overflow备用栈，也不能用它绕过runtime release stack gate。

formal entry 只能从 plan 中唯一 `BootstrapPageTables` arena 建立第一份 Sv39 root。它必须：

1. 以final GPA同值作为bootstrap GVA，只映射本 kernel plan 的 image/private/zero/stack 可用页，
   保持最终 R/W/X 与 W^X；该临时恒等不表示GPA=HPA；
2. 不映射 stack 两侧 guard；
3. 把 D123 source aperture 映射为 `R+NX+U=0`，control page 映射为 `RW+NX+U=0`；
4. 不把 source/control branch 复制进任何普通 `AddressSpace` root；
5. 证明 kernel image/private、bootstrap stack与bootstrap page-table arena恰好位于一个与
   source/control不同的L2 slot，并把该slot的exact root entry、subtree digest和
   `kernel_binding_digest`封进`BootstrapVsRootReceipt`，作为普通AddressSpace唯一可继承的
   supervisor branch seal；
6. 写完 PTE 后执行本 hart 的 `sfence.vma`，设置 exact Sv39 `vsatp`，再进入普通 kernel 初始化；
7. source release 后撤销 source 的 VS leaf 并与 HiveBase G-stage closure 一起完成，再继续使用
   control page取得 terminal response。

`BootstrapPageTables` 是有界的一次性 arena，不是第二个页表 allocator。kernel 必须把实际使用页、
root identity 与 seal digest登记进 bootstrap execution fact；未使用页保持清零，普通 runtime
页表随后只能从 D121/正式内存机制取得 backing。

supervisor branch seal只授权普通AddressSpace在自己的L2 root中安装一个exact external subtree entry，
不授权重编码leaf、复制private aperture或释放subtree backing。C3对此不是模糊的“不相交”要求：
kernel supervisor固定为L2 slot 1（`0x4000_0000..0x8000_0000`），全部普通root的
`LayoutWindow`固定为L2 slot 2（`0x8000_0000..0xC000_0000`），D123 private aperture从L2 slot 3
起始；旧exact-six slot 1用户窗口必须随machine generation原子删除。若placement、entry、窗口或
digest不完全相同，AddressSpace在任何用户PTE
写入前失败。这个共享branch是当前M1保持现有`switch_address_space`线性化顺序的必要条件：硬件
`satp`切换后，Rust/汇编kernel路径仍在同一`U=0`、W^X执行视图中，随后才能不可失败地更新VM
active/resident-hart账本。KPTI式最小trampoline若以后引入，必须另行重做这条线性化与trap gateway，
不能在本ABI下隐式假设已经存在。

formal ELF的`_start`先在修改前拒绝所有本应为零的整数寄存器、非零的`satp/sie/stvec/sscratch`以及
不等于`0x0000000200000000`的`vsstatus`，再把raw `a0..a7`与first PC/SP一次复制进kernel-stack内部snapshot，
随后按本节两遍规则完成唯一self-relocation，最后才建立`gp`并调用Rust。Rust在任何bootstrap PTE
写入前再次逐项核对sealed table与全部live target，并以不可伪造的formal-private线性proof把这次
核验接到root publication和Gate 1 runtime；该snapshot只是Rust调用边界，
不在线上传输、不占用future extension，也不能替代D126入口寄存器。PTE root提交后，kernel把exact
root、实际table页数、arena/table digest、三组base与kernel binding写入专属kernel-private fact，最后
经硬件`fence rw,rw`单写publish marker；entry还必须以signed plan证明整个fact slot位于
`PrivateImage/ZeroedPrivate`，不能只信任linker产生的地址；v1 reserved word非零同样失败。
此fact不是capability。当前formal ELF在这里停止，尚未发出`BindGeneration`。

三组machine windows必须来自D125同一`MachineGenerationManifest`并进入machine-policy digest；
HiveBase与SoS各自手抄窗口即为构建漂移。consumer必须在任何PTE写入前完成全部外部输入与精确页表
容量核验，且所有window必须落在Sv39 lower canonical identity范围。构建期间若内部不变量异常，必须
把整个arena恢复为全零；`vsatp`只在完整arena image、release fence和本hart `sfence.vma`之后一次发布。

## 4. `KernelBootstrapExecutionRecord`

该 record 只存在于 HiveBase，不在线上传输，也不能序列化为 capability。至少绑定：

- exact boot attempt、physical slot generation、source lease epoch、bundle digest；
- kernel plan/image object index、object digest 与 `kernel_revision_digest`；
- `KernelBootstrapAbiRevision`、kernel image ABI、loader policy revision；
- boot workspace identity/generation、G-stage root generation、VMID、decision hart/vhart；
- 每条 mapping 的最终 GPA、typed D121 backing lease identity、权限、content/zero/seal fact；
- actual entry、SP、stack guards、placement quality 与 bootstrap page-table arena；
- exact八个 entry register words，其中三组base必须与逐 mapping final GPA全等，reserved extension
  words必须符合当前revision；
- private source/control/resident-arena mapping identity以及唯一允许的 SBH1 trap route。

record 的构造是 HiveBase kernel 物化事务的最终提交点；任一 mapping、页表、entry/SP 或 trap
provenance 尚未闭合都不能发布。unexpected kernel return、错 hart trap、错 G-stage root、旧
`GuestContext` 或另一 workspace 发出 SBH1 时，boot attempt fail closed，不能转入 legacy handler。

正式 bootstrap trap frame 是 execution record 的 HS-private 内嵌状态，不是 `GuestContext`，不进入
ready queue，也没有 rotation 返回码。专用 trap entry 保存全部通用寄存器与 `sepc/vsstatus/vsatp/
vstvec/vsie/vsscratch/vsepc/vscause/vstval`，恢复 exact HS continuation 后只接受 `scause=10` 且 `a7=SBH1`；同时
核对 decision hart、当前 `hgatp`、record workspace/root 与 live FrameLedger owner。`SBH1`只允许
两个零寄存器payload的独立function：source handoff `Exchange=0`与resident gateway
`ResidentExchange=1`；后者的精确wire见
[`boot-resident-gateway-v1.1.md`](boot-resident-gateway-v1.1.md)。它们共享trap provenance但不共享codec或
状态机。成功写回 response 后 `sepc += 4` 并恢复同一kernel；其他 interrupt、exception、SBH1
function、错 root/hart 或 gateway error 全部使本次启动失败，且SBH1请求不得fallback到
`hs_trap_handle`、device gateway或`run_rotation`。独立Device extension仍按其自身私有gateway规格由同一
formal trap provenance校验。HS handler 期间 `sscratch=0` 且中断
关闭，handler 自身 fault 只能落入 fail-closed 路径，不能把 guest `t0` 误认成 frame pointer。

`vscause/vstval`保留该local最近一次VS trap的原值，不能用当前HS trap的`scause/stval`替代。
首次进入时二者为零，每次HS trap在恢复host continuation前保存，返回时从同一record恢复。
这两个HS-private字段不进入bootstrap寄存器或wire，不改变公开ABI revision；NORMAL activation、
resume目标和双VM状态隔离仍须沿原owner独立验收。

`scounteren/senvcfg`没有独立VS副本。原formal frame分别保留guest值和同一HS continuation的
值：首次entry保存HS值，共用restore以零值开始guest；HS trap先保存guest值，再恢复HS值，
随后才调用Rust handler。返回从同一record恢复guest值。二者不继承先前local或HS的U-mode
counter/environment设置；`hcounteren`的机器批准VS时间读取策略不变。字段仍为HS-private，
原偏移和576B对齐帧大小不变。依据[RISC-V H的CSR替换规则](https://github.com/riscv/riscv-isa-manual/blob/main/src/priv/hypervisor.adoc)。

## 5. SoS 的独立复核与终态绑定

进入后的 SoS 必须从 exact D123 source aperture 重新解析同一 v1 bundle，重算 kernel plan/image
object digest，并把二者纳入 `BootGenerationBlueprint` 与 root-set operation digest。HiveBase
terminal preflight 必须把该 digest 与仍 live 的 execution record、kernel receipt、source lease、
inventory binding 全等核对，随后才允许 source closure与 `Bound -> Frozen`。

`KernelBootstrapExecutionRecord` 和 `KernelBootstrapReceipt` 都不是
`BootRootMaterializer` 的输入或输出。后者只拥有 unpublished SYSTEM VU roots；kernel backing、
G-stage root和 bootstrap stack/page tables 从始至终由 HiveBase 持有，避免同一物理资源出现双 owner。

## 6. 必须拒绝

- 缺少或重复 kernel pair、错误 ABI/loader revision、非 RV64 execution class；
- fixed-address `ET_EXEC`、任何非canonical kernel-relative relocation、symbol/import relocation、
  未覆盖 source bytes、mapping overlap/alias/W+X；
- entry 不在 RX mapping、SP/guard/page-table arena 非 canonical；
- 从裸 HPA/GPA、旧 `alloc::pt_alloc`、`KERNEL_GUEST_START` 或 QEMU loader record 构造 entry；
- 在 VS `satp` 非 Bare、寄存器含未声明值或 execution record 不全等时进入；
- 三组 placement base、ABI revision、feature bitmap或extension reservation与live execution record/
  signed plan不一致；
- 把 private source/control 映射为 `U=1`，或复制进普通 AddressSpace；
- 把 SBH1 送入 `hs_trap_handle -> GuestContext/run_rotation` 或 device gateway；
- 失败后尝试旧 kernel image、旧 parser、第二 dispatcher 或 runtime compatibility switch。
