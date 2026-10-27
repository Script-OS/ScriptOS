# Kernel bootstrap placement registers 与扩展预留（D126）

> 状态：**已确认**（2026-08-25）。本决策原位修正尚未发布的
> [`KernelBootstrapAbiRevision=1`](../interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md)，不保留旧
> `a1..a7=0` 入口。raw-slot kernel bootstrap 总体边界见
> [`D123`](D123-boot-store-control-authority.md)。

## 问题

HiveBase 按 machine policy 独立选择 image、stack 与 VS bootstrap page-table 三个 placement-group
base。SoS 第一次执行时仍为 VS Bare：当前 `pc`/`sp`最多帮助反推image/stack，既不能可靠表达未来
可变stack padding，也完全不能定位随机放置的`BootstrapPageTables` arena。若仍令`a1..a7=0`，SoS
没有足够信息建立第一份`vsatp`；格式合法的bundle也不可能按权威启动状态机执行。

## 决策

bootstrap ABI v1.1 的首次整数寄存器映像固定为：

| register | exact v1 value |
|---|---|
| `a0` | decision vHart |
| `a1` | image placement-group base GPA |
| `a2` | stack placement-group base GPA |
| `a3` | VS page-table placement-group base GPA |
| `a4` | `KernelBootstrapAbiRevision=1` |
| `a5` | feature bitmap `0` |
| `a6` | extension descriptor base `0` |
| `a7` | extension descriptor bytes `0` |

`a1..a3`只能从live `KernelBootstrapExecutionRecord`中已经验证的final placements产生。HiveBase把
八个words、entry/SP、逐mapping facts、machine windows与backing identity共同纳入receipt digest，
随后一次性初始化record-owned trap frame；调用方、磁盘、bundle、DTB和环境不能提供或覆盖这些值。

SoS 把寄存器视为非权威execution coordinates。它必须从exact authenticated source重读signed
`KernelBootstrapPlan`，以三组base重算全部final GPA，核对当前PC、SP、mapping permissions、guard、
arena size及machine-private source/control profile，再建立第一份VS页表。任一不一致在PTE publication
和private doorbell以前fail closed。

首次 VS 进入的 `vsstatus` 必须精确为
`0x0000000200000000`（`2 << 32`）：RV64 的 `UXL=2` 表示 VU XLEN=64，其余位全部为零。
`UXL` 是 WARL 字段，具体实现可以把它做成 `hstatus.VSXL` 的只读副本，因此字面值零不是本
ABI 的 RV64 入口状态。其余 bootstrap CSR `satp`、`sie`、`stvec` 与 `sscratch` 仍必须精确为零；
在 VS 上下文中分别对应 VS 可见的 `vsatp`、`vsie`、`vstvec` 与 `vsscratch`。
这是 2026-09-07 用户确认的 RV64 规范对齐修正；依据
[RISC-V Hypervisor 规范的 vsstatus 定义](https://docs.riscv.org/reference/isa/priv/hypervisor)，
不接受旧零值，也不通过掩码忽略未知状态位。HiveBase 同时显式设置 `hstatus.VSXL=2`。

2026-09-08运行期补充：首次进入固定VS；后续物理中断可能打断VS或VU，不能把首次入口的
`SPP=1`固定值沿用于每次恢复。formal HS入口在恢复host continuation之前检查硬件
`hstatus.SPV=1`，把此次硬件`sstatus.SPP`保存到record-owned frame；返回时以该位构造
`sstatus.SPP`和`hstatus.SPVP`，维持`SPV=1, VSXL=2`及既有HS中断使能策略。
该位只取自HS trap硬件状态，不能从guest可写的`vsstatus.SPP`推断。SoS对意外VS来源的普通
trap拒绝不变。依据[RISC-V H规范§14.1.6.4](https://docs.riscv.org/reference/isa/v20260120/priv/hypervisor.html)，
HS SRET由SPV和SPP共同决定返回身份；这是既有隔离语义修复，不增加公开ABI或grant。

v1 plan没有第二套bootstrap virtual-address字段，因此首个Sv39 root固定把plan final GPA作为同值GVA
映射；这样`vsatp`提交前后的PC/SP连续，source保持D123固定GPA/GVA，control三页使用下述共享supervisor alias。该恒等只发生在
kernel-private映射，不表示GPA=HPA，也不规定普通用户布局；普通root只继承下述封存的supervisor branch。

## 扩展纪律

`a5..a7`在v1是must-be-zero，不是未定义scratch。保留`feature bitmap + descriptor base/bytes`形态，
只为未来新revision避免再次挤压入口寄存器；当前不因此增加descriptor page、HandleType、wire object或
第二authority。未来若启用，必须先定义新的ABI revision、canonical descriptor schema、只读owner/
mapping、长度上限和digest绑定；v1 kernel必须拒绝任一非零值，不能忽略未知feature继续运行。

这些GPA仅存在于HiveBase→SoS的首次机器入口，不进入BootPrivateHandoffPage、Native ABI、普通IPC、
InitialHandleTable或VU可见内存。它们不改变M1 production默认一个normal workspace的拓扑；SYSTEM boot
workspace仍只是不可见的启动域，A/B仍只表示protected boot slots或显式test generation。

## 实施与验证

1. shared authority-free类型统一编码/验证八个entry words；
2. HiveBase receipt保存该typed image，digest覆盖全部words，trap frame逐字发布；
3. formal SoS entry在写PTE前完成plan/PC/SP/window交叉核验；
4. host测试拒绝零/未对齐/重复group base、错误revision、未知feature和非零extension；
5. final ELF/QEMU测试证明错误entry image不能到达private BindGeneration。

formal ABI v1 还把已验证的 decision vHart 收窄为 `1..=63` 的 `u8`，这项检查
必须在写第一个 PTE 前完成。通用 `KernelBootstrapEntryRegisters` 只表达 machine entry
字面形状，不因此暗中收紧成 formal VM 位图策略。

`PreparedFormalBootstrap` 是一次性的本地 prepared state，不得 `Copy`。它被
`commit_page_tables(self, ...)` 消费后，唯一 `BootstrapVsRootReceipt` 必须同时封闭：

- 已提交的 root GPA/`vsatp`、table pages/bytes 与 table digest；
- 与该次 commit 同源的 `kernel_binding_digest` 与三个 placement group bases；
- kernel image/private、bootstrap stack 与 bootstrap page-table arena 所在的唯一
  supervisor L2 branch：exact L2 index、root entry、subtree/table digest 以及
  `U=0`、W^X 权限边界；
- 写 PTE 前已经缩窄完成的 formal decision vHart。

root fact 与 formal runtime owner 只能从这份 receipt 取上述事实，不得在消费
prepared state 前把 digest/base 复制成并行 locals，也不得再从另一份 registers 追加 vHart。
该 receipt 是 kernel-private non-authoritative typed fact，不新增 capability 或第二个 aggregate digest。

`supervisor_subtree_digest`按canonical DFS只覆盖slot 1可达的page-table结构：domain separator、
`kernel_binding_digest`、bootstrap root GPA、arena base/bytes、L2 index与exact root entry，随后按
`(level, GVA prefix, table GPA)`顺序写入每个reachable table的完整512个PTE。验证同时要求所有table
GPA位于本次arena、无alias/cycle、non-leaf只有`V`与PPN、leaf全部`U=0`且W^X，并与plan中落入slot 1
的image/private/stack/page-table ranges及下述三页control alias逐页全等；slot 0、slot 2与slot 3都不能进入该digest。这个digest
只是现有receipt字段，不授权普通VM遍历或释放external table。

formal runtime只把receipt投影成一次性的`BootstrapSupervisorBranchSeal`并交给`VmCore`采用；adopt
要求本地pool没有任何allocated root、ASID或hart residency。之后root allocation自动安装exact entry，
普通VM操作在下降table以前拒绝该slot，D130只验证/跳过，final release只detach entry。subtree owner是
kernel incarnation，所以不新增per-root refcount；kernel teardown必须先证明所有AddressSpace均已释放。
完整subtree digest在建表时验证，并在`VmCore`唯一一次adopt时再次验证。adopt后，slot 1的页表树由
kernel incarnation独占；虽仍可经supervisor RW alias访问，但没有合法生产写入路径。运行期只重查各root
中的exact supervisor entry，并在实际用户映射操作中验证本地PTE、range与owner，不重复遍历或hash整棵
external subtree。任意内核内存破坏也能同时改变页表与digest，因此运行期重复hash不构成独立安全边界。

这条 supervisor branch 不是“把 bootstrap root 整棵复制给进程”。C3 machine generation 固定按
Sv39 lower-half L2 slot 分区：slot 0（`0x0000_0000..0x4000_0000`）保留机器 aperture，slot 1
（`0x4000_0000..0x8000_0000`）容纳三个 kernel placement group 与三页control alias，组成唯一共享 supervisor subtree，
slot 2（`0x8000_0000..0xC000_0000`）是全部普通 root 的唯一 `LayoutWindow`，slot 3 从
`0xC000_0000` 起容纳 D123 source/control、resident scratch 与 DMA control 等 boot-private
aperture。四者都按左闭右开解释；任何 root、mapping 或随机 padding 跨 slot 即拒绝整个 generation。
旧 exact-six 的 slot 1 用户窗口必须随 machine-policy digest、六个 root profile 与 generated source
一次 hard-cut 到 slot 2，不保留旧窗口兼容值。

2026-09-07 补充裁决：MM Ready 收尾及运行期 gateway 在当前进程页表下执行，因此 mailbox、scratch、
DMA transport 三页纳入共享 supervisor branch。其 GPA 仍为 `0xC400_0000/+4096/+8192`，
HiveBase backing/owner 不变；VS Bare 入口按原 GPA 读取初始 handoff，首次建立 bootstrap root 时
直接以 `0x7FE0_0000/+4096/+8192` GVA 映射这三页，权限固定 `U=0,RW,NX`。不建立原
control GPA identity leaf，也不映射 source window、其余 control backing 或 resident arena 到普通 root。
三组 kernel placement windows 必须避开该三页 GVA 范围，alias 纳入建表及adopt时验证的subtree digest，
不新增 per-root owner、第二个共享分支或同步 gateway 页表切换状态。普通进程 root 中的这些
kernel mapping 不属于用户 LayoutWindow，VU 和普通 mapping API 均不可访问或变更。

普通 `AddressSpace` 只借用 receipt 封存的这一个 immutable subtree；root entry 以外的 bootstrap
分支一律不继承。借用期间 subtree backing 仍由 kernel incarnation
拥有，普通 map/unmap/protect、MM、fault 与 D130 resident walk 都不能进入；最后一个 AddressSpace
只断开自己的 root entry，不递归释放 bootstrap page-table arena。这样 `switch_address_space` 写入用户
`satp` 后，kernel code、runtime private data与kernel stack仍可按原权限执行，但 VU 永远不能读取这些页。

当前shared/HiveBase producer、SoS authority-free consumer mechanism及独立formal SoS ELF入口已经能建立
bootstrap root：consumer从
digest-verified `SourcePresented`重算bundle/object/kernel binding，验证machine-policy digest、
PC/SP/全部v1 entry寄存器、`satp/sie/stvec/sscratch`及精确的 `vsstatus`、placement/guard与精确arena容量，再在
HiveBase-owned zero arena中建立U=0、W^X的bootstrap root；kernel/source恒等映射，control使用固定alias。supervisor subtree seal、slot 2
用户窗口hard-cut、`VmCore` external subtree ownership、D130 detach与普通AddressSpace接线仍是Gate 2
前置实现，不得把bootstrap root本身冒充这些出口。formal ELF由PIC custom target与重建sysroot生成
zero-based ET_DYN；Gate 1接入完整production graph后已经暴露Rust静态指针表产生的relative relocation，
因此正式契约采用kernel-only self-relocation：`_start`从当前PC推导base，对sealed、无symbol、
RW-target-only的canonical `R_RISCV_RELATIVE`表先全量验证再应用；首读table前必须已在assembly拒绝
非零`satp/sie/stvec/sscratch`或不等于 `0x0000000200000000` 的 `vsstatus`，Rust在root fact和Gate 1前逐项复核live target并产生私有线性
proof。linker保留的`.got[0] = _DYNAMIC`只允许作为exact-gated inert metadata，不是隐式relocation。
当前v1 formal kernel构建必须显式`-z norelro`，producer继续拒绝`PT_GNU_RELRO`；在entry尚未完成
relocation后`.got` PTE降权以前，不能把未兑现的RELRO声明当作可忽略metadata。
HiveBase和普通root都不获得
relocation路径。在entry、builder与最终ELF门完成前，离线builder仍应保持红色，不得声称已生成合规
page template。入口
以release fence和`sfence.vma`一次提交`vsatp`，随后发布exact root fact。source/control branch不会
进入普通AddressSpace。完整BootServiceSet QEMU端到端证据仍是后续项目。
