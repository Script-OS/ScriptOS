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

v1 plan没有第二套bootstrap virtual-address字段，因此首个Sv39 root固定把plan final GPA作为同值GVA
映射；这样`vsatp`提交前后的PC/SP连续，source/control也保持D123固定GPA/GVA。该恒等只发生在
kernel-private bootstrap root，不表示GPA=HPA，也不能被普通AddressSpace或用户布局继承。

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

当前shared/HiveBase producer、SoS authority-free consumer mechanism及独立formal SoS ELF入口均已完成：consumer从
digest-verified `SourcePresented`重算bundle/object/kernel binding，验证machine-policy digest、
PC/SP/全部v1 entry寄存器、`satp/sstatus/sie/stvec/sscratch`、placement/guard与精确arena容量，再在
HiveBase-owned zero arena中建立U=0、W^X的identity bootstrap root。formal ELF由PIC custom target
与重建sysroot生成zero-based ET_DYN，离线builder已证明零relocation并生成page template/plan；入口
以release fence和`sfence.vma`一次提交`vsatp`，随后发布exact root fact。source/control branch不会
进入普通AddressSpace。`BindGeneration`、完整BootServiceSet启动与QEMU端到端证据仍是后续项目。
