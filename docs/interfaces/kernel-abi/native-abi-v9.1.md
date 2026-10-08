# ScriptOS Native kernel ABI v9.1

> 本轮 live anonymous Decommit 硬切采用 `KernelABIRevision=9`。MemoryControl op7
> 新增 `Decommit=3`，完成观察携带精确 resident 退款数；descriptor 仍为15 words。
> Native requirement、装配、StartCommit与trap revision要求exact match；无协商回退。
> FaultReceive/FaultReply及BootInstallFaultReplyKey继承已完成的旧版语义。
> ProcessSelf、RandomInterface与StartupData保持各自独立版本。版本命名遵循
> [`../versioning.md`](../versioning.md)，v9.1 属于major family 9。

D109 在 v5 完成 WorkspaceGeneration 与 received Endpoint identity 的无兼容切换，v9 继承
这些语义。当前唯一可执行 wire 定义为 `crates/shared/src/kernel_abi.rs`，本文件固定对应寄存器、
保留位和失败行为；规格与实现发生冲突时须共同修正。

当前切换仍在生产集成验证中。Native wire 固定不等于七根 signed raw image 已成功运行，
验证结果记录在 `openspec/changes/poc-to-target-cutover/tasks.md`；不保留 v5 decoder 或协商回退。
ABI9 是 exact hard cut：旧Native ELF requirement与trap revision在准入或dispatch前拒绝，
不保留兼容分支。descriptor/observation的相同字节形状不代替外层revision验证；原操作在
同一ABI9 generation内仍按exact identity重放，不能因版本切换推断旧HS操作从未生效。

## 1. 版本和适用范围

| 字段 | v9 值 | 含义 |
|---|---:|---|
| `KernelABIRevision` | `9` | NativeLoadPlan、StartCommit 和启动描述必须 exact match |
| `TrapAbiClass` | `1` | `ScriptOsNative`；当前不启用 foreign/Linux route |
| XLEN | 64 | RV64；所有寄存器槽按无符号 64 bit 解释 |
| byte order | little-endian | descriptor 和 attachment 的整数编码 |

revision 不是 capability negotiation。应用不能靠探测未知 syscall 选择旧路径，也
不能请求“至少 revision 9”。assembler 先根据 ELF requirement 生成
NativeLoadPlan，内核在 StartCommit 再核对 exact revision；不匹配时进程没有任何
用户态执行机会。

ABI 可以为未来演进预留数值空间和结构位置，但预留本身不携带语义。当前 revision 中，
reserved bit/field 必须为零，reserved/unknown enum tag、call、operation、descriptor tail
必须失败关闭，producer 也不能构造“暂不使用”的占位对象。将来启用任一预留位置时，必须先
提升受影响的 ABI/Interface revision，固定唯一 schema、owner、rights、授权与撤销路径，将新
字段纳入 canonical digest/审计事实并补齐正反向测试；不能只在旧 decoder 中把某个保留值改成
可接受。预留区间不承诺未来一定使用，也不形成对当前二进制的后向兼容义务。

v9 只定义三种 `KernelCall`：

| `a7` | 名称 | 所有者 |
|---:|---|---|
| `0` | `cap_invoke` | typed handle dispatch、attachment 和 invocation commit |
| `1` | `wait_control` | 唯一 wait core、AtomicWait/AtomicWake |
| `2` | `current_execution` | Yield、ThreadExit、ProcessExitDeclare、BootRootReady、BootRootReadyFailed、BootInstallFaultReplyKey |

其他值必须无副作用返回 `UnknownKernelCall`。未知 call、未知 operation、错型
handle 是普通结构化失败，不是杀进程理由。

## 2. 通用 trap 契约

VU 用 `ecall` 进入 VS kernel：

- `a7` 是 call class，`a0..a6` 是该 class 的请求槽；所有未定义字段和高位必须
  为零。
- 成功或结构化失败返回时，只允许改写 `a0..a3`。`a4..a7`、`ra/sp/gp/tp`、
  `t0..t6`、`s0..s11` 和未被 ExecutionClass 声明为 clobbered 的扩展状态必须
  恢复为 trap 前值。
- `a0` 总是 `KernelStatus`。失败时 `a1..a3` 必须清零，不能泄漏上次调用、内核
  临时值或其他 Process 的结果。
- 返回 continuation 的 `sepc` 恰好推进 4 bytes。等待、抢占、direct handoff 和
  慢路径都恢复同一个 continuation，不能二次推进或重执行已经提交的 effect。
- trap entry 在把完整用户可见状态保存到当前 Thread 的 kernel-owned trap frame
  以前，不得借用其中任何寄存器。内核栈和 trap frame 都不放在用户栈。
- 返回前强制形成 VU `sstatus`：清除 supervisor privilege、SUM、MXR、内核
  interrupt 和未保存 extension state 的可注入位。v9 的确切 mask 与 frame
  布局由下一节固定。
- NativeLoadPlan 未声明 FPU/vector execution class 时，相应指令 fault；声明后必须
  按 Thread 所有权保存/恢复。v9 不允许“能执行但跨线程不保存”的中间状态。

### 2.1 RV64 integer trap frame 与 domain 切换

CORE-1 已经把历史 `ProcessContext` 拆开。汇编唯一可以读写的执行帧是：

```text
TrapFrame (repr(C), align 8, size 0x118)
├── regs[0..32)    @ 0x000..0x0ff   # 每槽 u64，regs[n] 对应 xn
├── sepc           @ 0x100          # u64
├── scause         @ 0x108          # u64，hardware trap fact
└── stval          @ 0x110          # u64，hardware trap fact
```

`satp`、Process identity、wait state、kernel stack pointer 都不在这个结构中。
当前执行状态由三个独立投影组成：

| symbol | 内容 | 所有者 |
|---|---|---|
| `CURRENT_CTX` | 当前 Thread 的 `TrapFrame *` | Thread scheduler |
| `CURRENT_ADDRESS_SPACE_SATP` | 当前 Process 的 Sv39 root | Process/AddressSpace |
| `CURRENT_KERNEL_STACK_TOP` | 当前 Thread 的 kernel stack top | Thread scheduler |

kernel stack 的大小是内核实现参数，不是应用可查询的 ABI。按 2026-09-08 用户裁决，M1
formal production 为每个 Thread 及 kernel idle domain 预留 256KiB、16-byte aligned 的独占
stack；其中 runtime call-depth/live-token 上限为 240KiB，入口、trap、uaccess 与未计入
handler root 的余量为 16KiB。该容量属于 formal M1 的资源预算，不构成应用可选择的 ABI，
也不要求为旧的单帧上限拆分调用链或压缩 scratch。legacy runtime 的迁移路径不能形成第二种
可选择 ABI。stack guard、demand growth 和真实 profile 仍须由实现单独证明，不能退回用户栈
处理 trap，也不能让两个可并发 Thread 共享一块活动 kernel stack。

D126 `SOS_BOOTSTRAP_MIN_STACK_BYTES = 64KiB` 是 HiveBase 交给 kernel ELF 一次使用的 bootstrap
input mapping，不是上述 Thread/idle stack，也不计入 240KiB/16KiB runtime 分区。release artifact
必须分别证明 64KiB bootstrap anchor 与 256KiB formal Thread/idle stack anchor；任一方存在都不能
代签另一方。formal dispatcher 及其 route handler 的 `.stack_sizes` 仍必须按真实 call path
核算；单个 frame 或源码中的 `size_of` 常量不能证明整条 trap 路径符合 240KiB runtime ceiling。

`sscratch` 是执行 domain 标志和受信入口栈指针；它不再保存 frame 指针。值
`1` 仍只保留给下面的 kernel-local uaccess fault marker：

1. VU 运行时，`sscratch = CURRENT_KERNEL_STACK_TOP`。U mode 不能写该 CSR，因此
   entry 的第一个可写目标只能是 scheduler 预先选定的 Thread kernel stack；
2. entry 以 `csrrw sp, sscratch, sp` 取得 stack top，在其顶部预留的 16 bytes
   中仅 spill `x5/t0` 和 user `sp`，然后立即写 `sscratch = 0`。这两次 store
   不访问尚未核对的 frame；
3. `t0` 获得了可用 scratch 后，必须先证明 `sstatus.SPP == 0`、
   `spill + 16 == CURRENT_KERNEL_STACK_TOP`，再加载并核对 nonzero/aligned
   `CURRENT_CTX`。只有全部通过后才能第一次写 `TrapFrame`；
4. `x6/t1` 与 `x7/t2` 在 frame store 前不得被借用。`sepc/scause/stval`
   直接读入 frame；严禁把任意 GPR 或 `stval` 轮换进 `sepc`/`stval`/
   `scause`/`sie`，这些 WARL/WLRL CSR 不是保真的 XLEN 临时槽；
5. kernel domain 中除窄 uaccess 指令外，任何进入 VS `stvec` 的异常或错误重入都看到
   `sscratch == 0`，并在触及用户 frame 前 fail-stop；不得按 `sepc`、用户寄存器值
   或未核对的 `SPP` 猜测来源；
6. 返回时先恢复 exact `CURRENT_CTX`/AddressSpace，再把 exact
   `CURRENT_KERNEL_STACK_TOP` 写回 `sscratch`，最后恢复整数寄存器并 `sret`。

这些 scheduler 投影在 formal kernel 中位于一个内联 runtime storage。汇编只能使用由 Rust
`offset_of!` 经 `global_asm const` 导出的 offset，并以 **direct PC-relative address** 取得
`storage + offset`；当前 RV64 形态固定为 `lla` 落成的 `AUIPC+ADDI`。禁止使用会在 PIE/ET_DYN
最终链接中变成 GOT load 的 `la symbol+offset`，也禁止在 GOT 已经取出字段值后再做一次 `ld`。
最终 ELF 门必须从 `FORMAL_RUNTIME_STORAGE` 与三个 ABS offset witness 动态重算 context、
current stack top 和 idle stack top 的精确地址，逐条解析全部七个 address-forming sequence；
只检查“看起来像 `AUIPC+(ADDI|LD)`”不构成证明。

terminal trap 不走第 6 项。同步 fatal fault 一旦完成 generation-aware D90，原
Thread、AddressSpace 与 fault domain 已经 Frozen；内核必须先切回由同一 bootstrap
receipt 固定的 kernel-idle `satp`、提交 VM active-hart 迁移并清空 exact current
publication，随后立即进入独立的 formal kernel-idle 尾段。该尾段把
`sscratch/sie` 保持为零，切换到现有 formal runtime storage 内、与任何 Process/Thread
都无所有权关系的 kernel-owned idle stack，再进入 `wfi` 循环；它没有 `sret`，也不能
复用刚被冻结 Thread 的 kernel stack。invariant breach 的 fail-stop 是另一条终态，
不能借 kernel-idle 尾段伪造一次成功的 D90/VM/current 提交。

这套顺序有一个不能省略的页表前提：每个可执行AddressSpace root都必须持有D126封存的exact
supervisor L2 branch，使trap code、formal runtime private data、`CURRENT_CTX`与kernel stack在目标
`satp`下仍以`U=0`、W^X可达。这个branch不属于用户layout，不包含D123 source/control，也不能由
`PagePerms`、MM或任意handle安装。`switch_address_space`在写硬件`satp`前重查exact root entry；
缺失或漂移时零修改拒绝。否则“`sscratch`里有frame指针”仍然只是一个不可解引用的数值，不能算trap
入口已经建立。

v9 当前唯一可运行的 execution class 是 `NativeRv74Integer`。每次返回都执行：

```text
sstatus &= !0x000c_6702  # clear SIE|SPP|VS[1:0]|FS[1:0]|SUM|MXR
sstatus |=  0x0000_0020  # set SPIE; sret 后 VU interrupt enable
```

也就是说，`tp` 作为 `x4` 正常保存/恢复，FPU/vector 则保持 Off。在引入完整的
per-Thread extension save area、dirty-state ownership 和 context-switch probe 前，
任何 FPU/vector 指令都必须 fault，不能只在某些 Thread 或某些切换路径上偶然可用。

`sscratch=1` 不表示第二种 trap domain，也不允许普通 kernel fault 恢复。它只在
fault-safe current-AddressSpace copy helper 的一条已知用户 load/store 指令执行前写入，
紧接该指令后清零；kernel destination/source 访问发生时 marker 必须已经为 0。SIE 在整个
窗口保持关闭。该 S-mode 分支必须先从 swap 后的 `sscratch` 恢复原 kernel `sp`，
且不得访问 `CURRENT_CTX`或伪装成 VU entry。trap entry 只负责识别并恢复 exact marker；公共
fixup 随后必须先证明 `SPP=1`，再依次证明 `scause` 恰为 load/store access fault 或
load/store page fault、`sepc` 恰为两个汇编 uaccess instruction label 之一，才可把 `sepc`
改写到同一 leaf helper 的失败尾段。失败尾段先清 SUM 与 `sscratch`，并恢复进入 helper 前
kernel-domain 的 `SIE=0/SPIE=0`。公共 leaf 必须在 marker 置位以前把外层 VU ecall 的 exact
`sepc/scause/stval` 保存到有界、16-byte 对齐的当前 kernel-stack frame，并让 success、exact-fault
和 invalid 三种返回共用同一恢复尾；只有三项 CSR 与原 `sp` 全部恢复后，Rust 才能解释业务结果。
这样一次可恢复的用户访存 fault 不会篡改随后用于 trap
postcondition 的硬件事实。错误 privilege、错误 cause、错误 PC、kernel buffer fault、helper
以外的 S-mode trap 或 marker 漂移仍走该 artifact 的确定性 fatal hook；不得以“uaccess 正在进行”
为由吞掉任意内核异常。

formal first-VU 闭世界路径已经为 exact current SYSTEM MM 的
`ProcessSelf::SnapshotControlBuffer` 开放这条窄分支；其它 S-mode trap 仍 fail-stop。后续
copyin/copyout 消费者只能复用同一个 permit、marker、SPP/cause/PC 与 outer-CSR 契约，不能再开一条
formal 专用 fixup 或按“root 是 BootWired”跳过 fault containment。

该协议不切换 `stvec`，不维护可序列化 exception table、全局 active flag、恢复栈或第二套
pager 状态。permit、SUM、marker 和 fault fixup 都只存活于同一次不可阻塞的 leaf copy；
handler 不派发 pager、不调度、不重试，也不把用户地址写入 Thread/Invocation journal。

可能挂起的 provider invocation 与 wait 必须提供 BootMonotonic 上的有限绝对 deadline。v9 没有“永不超时”
sentinel；`u64::MAX` 只是普通 tick 值，若超出调用者或平台可表达范围必须拒绝。
deadline 由 `ticks:u64 + clock_epoch:u32 + reserved:u32` 表示，reserved 必须为零。
相对 timeout、wall clock、错误 ClockEpoch 或比既有 grant/invocation ceiling 更晚的
deadline 都不能被静默修正。不会挂起的 kernel-intrinsic operation 必须使用各自 schema
规定的 exact zero 槽；`Reply.Commit` 的 `a2/a3` 特例见 §4.2.3，不能按 deadline 解码。

## 3. RawHandle

`RawHandle` 是 64 bit 不透明值：

```text
63                 48 47                 24 23                  0
+--------------------+----------------------+--------------------+
| type tag (16 bits) | generation (24 bits) | slot (24 bits)     |
+--------------------+----------------------+--------------------+
```

- raw `0` 无效；generation `0` 永不分配。
- slot 只在当前 Process 的 handle table 内有意义。知道其他 Process 的 raw 数值不
  会获得引用。
- close/revoke/reuse 推进 generation。24 bit generation 即将回绕时永久退役该
  slot，不能把回绕后的数值重新签发。
- type tag 是快速拒绝和 schema 选择依据，不替代 table 中 object kind、rights、
  object generation、endpoint epoch 和 revocation epoch 的核对。
- handle 值只能出现在 ABI 指定的 target/result/attachment 槽。provider payload
  中碰巧相同的整数永远不被解释为 handle。

v9 类型标签为：Endpoint 1、Reply 2、Invocation 3、Process 4、Thread 5、
Buffer 6、SharedRegion 7、Clock 8、StartPermit 9、HiveBaseGateway 10、
ByteSource 11、ByteSink 12、Namespace 13、Directory 14、File 15、
AddressSpace 16、LaunchAuthority 17、EnvView 18、Device 19、MemoryControl 20。21–31 保留给
内核核心类型；`BootMemoryHandoff` 固定为 32，`AuditStream` 固定为 33；34–63 保留给 boot/system
线性 authority 类型；64–65535 未分配。所有未分配或未知 tag 必须 fail closed，不能
按数值猜测 object kind、rights 或接口。EnvView 由 MM-1/LIFE-1/ENV-1 定义；Device
由 DEV-1 定义；MemoryControl 由 D127/MM-1 定义。新增 type tag 仍需要新的 ABI revision；同一 type 的 provider
interface 演进使用独立的 InterfaceRevision，不消耗 kernel ABI tag。

Device v1的MapMmio/UnmapMmio、BindDma、block namespace projection、interrupt wait/ack wire及其typed runtime result回验由
[`device-and-resource.md`](../../architecture/system-services/device-and-resource.md)
定义。runtime helper只构造已经定稿的CapInvoke schema；它不表示production trap已开放该operation，
也不授予MMIO、DMA或物理资源。

这里的 `HandleType::BootMemoryHandoff = 32` 只属于 Native generational handle 的
type-tag 编号域。boot bundle 中声明需求的
`BootHandleSourceKind::BootMemoryHandoff = 7` 属于独立 storage schema；两者必须由
trusted producer 显式解析和绑定，禁止因为名字相同就复用数值或直接 cast。

BootServiceSet 中 `BootMonotonicClock` intent 产生的对象使用既有 `HandleType::Clock=8`，
`HiveBaseGateway` intent 使用 `HandleType::HiveBaseGateway=10`；两者不消耗 34–63 的线性
authority 保留段，因为交给 VU 的只是 root-bound operation view，不是底层 machine authority。
它们仍由各自 `(HandleType, InterfaceRevision)` 解释操作和 rights，revocation domain 彼此独立。
M1 producer 拒绝 retain，因此 Duplicate/Delegate/Borrow 均失败；跨 Process Move 不能改变对象
保存的 exact owner Process/LifecycleEpoch。若未来确需暴露新的线性 machine authority，必须使用
34–63 中的新 tag 并提升 ABI revision，不能把未知保留 tag 偷换成 Clock/Gateway 的新语义。

BootMonotonic Clock v1 的 exact interface id 是
`[0x534f_5342_4d43_4c4b, 0x0000_0000_0000_0001]`，interface revision 是 1，
operation-set id 是 `0x534f_5343_4c4b_0001`。v1 只有 right bit0 `ReadNow` 与
`OperationId=1` 的 `Now`：

| target | operation | mode | deadline | inline/attachments/descriptor | success |
|---|---:|---|---|---|---|
| Clock | 1 (`Now`) | Blocking | exact zero | 全部为 0 | `a1=ticks`、`a2=ClockEpoch`、`a3=0` |

`Now` 自身不能先要求一个 future deadline，否则 runtime 在构造第一个 deadline
前会产生循环依赖；它仍必须重查 exact root-bound Clock handle、`ReadNow` grant、
revocation、operation budget、owner Process/LifecycleEpoch 与 active machine-facet binding。内核只能返回
与本次 grant 检查同一份受信 snapshot，不能先验权再重读另一个 epoch/tick。
未接入 HiveBase BootMonotonic producer 或未激活的 facet 一律无副作用拒绝，不得回退到
旧 time syscall、VU `rdtime`、wall clock 或固定 epoch。
Native runtime 必须把 success 收束为非零 `ClockEpoch` 的 typed instant；`a2` 超过 u32、
`a3 != 0` 或 zero epoch 都是 non-canonical success。相对 timeout 只允许对该 instant 做一次
checked-add，溢出时不产生 `AbsoluteDeadline`。

DeviceHandle 只允许在绑定的 driver Process 内使用。Close/Restrict/same-process
Duplicate 仍使用通用 meta operation；普通 Invocation request/result attachment 中的
Borrow/Move/Delegate/DelegateExact 一律在内核 handle reservation gate 拒绝。M1 由受信
HiveBase/resource gateway 在 driver StartCommit 之后完成 exact live-process activation，
不从 VU payload 解码 Device lease、MMIO physical address 或 DMA page receipt。MMIO 与
DMA 的具体联合事务及 driver death receipt 见
[`device-and-resource.md`](../../architecture/system-services/device-and-resource.md)。

Device v1 operation集合固定为：

| operation | id/right | mode/deadline | 输入 | success `a1..a3` |
|---|---:|---|---|---|
| `MapMmio` | 1 / MapMmio bit0 | Blocking / finite | exact 56-byte control Buffer | mapping key、GVA、length |
| `UnmapMmio` | 2 / ownership closure | Blocking / zero | inline mapping key | key、0、0 |
| `BindDma` | 3 / BindDma bit1 | Blocking / finite | exact 40-byte control Buffer，内含当前表的MM-backed BufferHandle | binding key、device address、length |
| `AcknowledgeInterrupt` | 4 / ownership closure | Blocking / zero | inline readiness sequence | sequence、0、0 |
| `DescribeBlockNamespace` | 5 / Control bit2 | Blocking / finite | 全零 | physical start LBA、logical block bytes、0 |

`DescribeBlockNamespace`只对exact live Block Device及其绑定driver开放。结果是machine manifest在
Device policy中认证并固化的只读几何投影，不是range capability、physical lease或可由磁盘/driver
声明的配置。M1只定义一个连续normal-data suffix：`a1`是全部protected boot ranges最高end LBA，
因此此前完整prefix（包括range之间的gap）都计为SYSTEM reserved；`a2`必须与同一次稳定VirtIO config
读到的logical block size相等。driver只有在`physical_capacity > a1`时才能Ready，对外capacity固定为
`physical_capacity-a1`，服务LBA 0固定翻译为physical `a1`。operation不返回physical capacity；capacity
仍是设备config事实。启动期临时Device reservation在Process publication后会释放，live Device只保留
这两个运行期字段，不能把整份boot provenance复制成长寿命影子状态。

Device WaitSource interest固定为`InterruptPending=bit0`、`Terminal=bit1`；等待前者要求Control bit2。
interrupt sequence来自Wait结果，不来自可写Buffer或driver自增计数。v1不定义普通VU可调用的UnbindDma、
Reset、PLIC claim/complete或raw interrupt operation；这些属于Device/lifecycle与HiveBase private closure。

所有 handle type 保留三个内核 meta operation：

| OperationId | operation |
|---:|---|
| `0xffff_ff00` | `Close` |
| `0xffff_ff01` | `Restrict` |
| `0xffff_ff02` | `Duplicate` |

provider/interface 不得使用 `0xffff_ff00..=0xffff_ffff`。Close 必须能在 provider
死亡或 object epoch 失效后本地完成；Restrict/Duplicate 只能收窄 rights、deadline
、operation budget 和 delegation，不能刷新 provenance 或 revocation epoch。

三个 meta operation 使用唯一 canonical shape：

| operation | mode | `a2..a5` | `a6` | success result |
|---|---|---|---|---|
| Close | Blocking | 全 0 | raw 0 | `a1..a3=0` |
| Restrict | Blocking | 全 0 | exact 32-byte `GrantRestriction` 的 BufferHandle | `a1..a3=0` |
| Duplicate | Blocking | 全 0 | exact 32-byte `GrantRestriction` 的 BufferHandle | `a1=new RawHandle`，`a2..a3=0` |

三者的 inline count 和 attachment count 都必须为 0。这里的 Blocking 只表示同一次
调用返回结果，不允许实现真的等待 provider。Close 没有 descriptor、没有 operation
deadline，内核只校验当前 Process 的 exact local slot/generation，然后原子摘除 entry；
它不能因为 provider 已死、object/revocation epoch 失效、grant deadline 过期或普通
IPC 资源耗尽而失败。对象的 kernel-local release hook 在同一提交点记录 release fact，
provider 业务清理只能随后异步发生。

线性 handle 可以保留 meta operation number 但拒绝不适用的操作：StartPermit 的
Restrict/Duplicate 永远返回 `OperationDenied`，它只能作为 exact-generation Move
attachment 转交唯一所有权；Close 的事务语义由本文件 §4.3 固定。LaunchAuthority 可以在
其 type-specific ceiling 内 Restrict/Delegate，但任何派生都只能收窄 workspace、
issuer class、ABI/execution class、deadline、revocation epoch 与 draft/resource budget。

`GrantRestriction` 固定 32 bytes：

```text
u64 rights
u64 deadline_ticks
u64 operation_budget_ceiling
u32 deadline_epoch
u8  delegation_depth
u8  reserved[3]                  # 全 0
```

BufferHandle 的授权窗口必须恰好覆盖这 32 bytes；它不是普通
`InvocationDescriptorHeader`，不能带尾随 word/attachment，也不能把调用 deadline
当成要写入 child grant 的 deadline。Restrict 原地替换 ceiling，raw handle 不变；
Duplicate 只有在新 local slot 和 kernel-local object reference 都已预留后才发布新
RawHandle。任一收窄检查失败时 parent 不变。

### 3.1 ProcessSelf v2.1：控制 Buffer 与 sealed Boot context

`ProcessSelf` v2.1 定义两条互不蕴含的窄 operation。right bit 0
`SnapshotControlBuffer`/`OperationId=1` 解决 descriptor 体系的引导闭环：调用方在尚无任何 BufferHandle 时，必须能把自己当前
AddressSpace 中的一小段普通内存固化成第一个不可变控制 Buffer；否则 Device、IPC、WaitMany
和 Restrict/Duplicate 都会循环依赖一个无法合法创建的 descriptor handle。right bit 1
`DescribeBootContext`/`OperationId=2` 只让 exact BootRoot 观察系统已经封存到自己
`StartFact` 中的启动域身份，供 provider 对 kernel-authenticated Receive caller 做域解析；它不创建
capability，也不开放一般 Process metadata 查询。

```text
InterfaceId       [0x534f_5350_524f_4353, 0x0000_0000_0000_0001]
InterfaceRevision 2
OperationSetId    0x534f_5350_5243_0002
rights            SnapshotControlBuffer=bit0；DescribeBootContext=bit1；known-rights=0x3
```

`InitialHandlePlan` 中的 `ProcessSelf` 必须逐项等于这组 v2 词汇，rights 必须是 known-rights 的
非空 exact 子集。machine policy再逐root批准精确子集：当前raw-store root取得bit0|bit1，PM、SYSTEM MM、
block与rng root只取得bit0；这不是所有BootRoot默认获得bit1的全局扩权。该 intent 仍只能解析为目标 root 自身的 exact Process observation；相同 HandleType、
相同 right bit但不同 InterfaceId 的声明必须在 canonical plan decoder 阶段拒绝，不能留到 trap route
再猜测接口含义。

| target | operation | mode | deadline | inline | attachment/descriptor | success |
|---|---:|---|---|---|---|---|
| Process | 1 (`SnapshotControlBuffer`) | Blocking | 有限 BootMonotonic | `local_va`,`bytes` | 0 / INVALID | `a1=BufferHandle`,`a2=bytes`,`a3=0` |
| Process | 2 (`DescribeBootContext`) | Blocking | 有限 BootMonotonic | 0 | 0 / INVALID | `a1=BootGenerationId`,`a2=RootRoleId`,`a3=SYSTEM WorkspaceId` |

`bytes` 必须为 `1..=480`，`local_va + bytes` 必须无溢出。target 必须是当前 Live Process 自己的
exact `ProcessSelf` handle，并具有 current lifecycle revocation、right bit 0、未到期 deadline 与
足够 operation budget；不能用另一个 Process handle读取其地址空间。内核在任何 object/handle
发布前，用当前 `StartFact` 中的 exact AddressSpace 校验完整 range 为 U=1、可读、resident、非
Device/MMIO、非 guard 且不会触发 pager。范围涉及的每个mapping都必须为`Ordinary`，跨页时
任一页为`SystemSecret`均返回`InvalidUserBuffer`，不得先复制再拒绝。随后才在一个受控
SUM/uaccess窗口中复制一次。这条class门只用于控制快照，不改变普通IPC结果copyout到秘密栈的语义。验证、复制、
对象容量或 HandleTable 容量任一步失败都不发布 Buffer；copy 期间出现异常返回
`InvalidUserBuffer`，绝不能把 kernel fault 交给用户 pager 后继续半个事务。

成功对象是 kernel-owned immutable control snapshot，revocation authority 从其 exact
`Buffer ObjectRef(slot,generation)` 派生，不能由调用方提供。返回的 local handle只有 Buffer v1
`Read`、继承本次请求的有限 deadline、delegation depth 0；D90 `close_all`在同一 object gate释放。
它不是 MM-backed shared/bulk Buffer，不可用于 DMA，不保存原 VA，也不保持对原 mapping 的引用；
调用返回后原内存可以立刻修改而不改变 snapshot。若需要大于 480 bytes、共享、可写转移或 DMA，
必须通过 SYSTEM MM/相应 provider 的 typed Endpoint 获取现有 MemoryObject 的受限 Buffer view。

`DescribeBootContext` 的 target同样必须是当前 Live Process 自己的exact `ProcessSelf` handle，并具有
current lifecycle revocation、right bit 1、未到期deadline与足够operation budget。内核只在
BootGeneration仍为`Active`时接受请求，并要求当前`StartFact`同时满足：subject是
`BootRoot(generation, role)`、issuer是同一generation的`BootServiceSet`、workspace是非零SYSTEM
workspace。User subject、foreign/stale Process、另一generation、`Unhealthy`以及任何pre-Active phase
全部无副作用拒绝。调用方没有字段可以自报generation、role或workspace。

成功的三个word只是authority-free即时观察：不包含Process/Thread/AddressSpace/ObjectRef、PackageRevision、
handle或用户身份，不能命名另一个root，也不创建或延长任何lease。raw-store必须在建立长期service owner、
接收业务调用或解析`StoreDomainId`之前取得并保存自己的这组sealed事实，再把它与每次Endpoint Receive提供的
`ReceivedCallerIdentity`联合核对。StartupData、environment、IPC payload、常量和“首个caller”都不是这组
身份的替代来源。

Buffer v1的right位固定为bit0 `Read`、bit1 `Write`、bit2 `BindDma`，其余位拒绝。`Write`只允许SYSTEM MM
在铸造MM-backed writable/bulk Buffer时按sealed access shape授予；它不等于control snapshot或任意
现有Buffer自动获得Write。`BindDma`同样只能由SYSTEM MM在live pin投影时授予，且不蕴含Read/Write；
需要组合权限时必须由同一个producer显式铸造，generic Restrict/Duplicate只能收窄，不能补位。

Buffer v1另外固定`OperationId=1 DescribeLocalWindow`，只观察一份已经由IPC/lifecycle/MM联合事务发布到
当前provider AddressSpace的non-DMA Endpoint bulk mapping：

| target | operation | mode | deadline | inline | attachment/descriptor | success |
|---|---:|---|---|---|---|---|
| Buffer | 1 (`DescribeLocalWindow`) | Blocking | 有限 BootMonotonic | 0 | 0 / INVALID | `a1=provider GVA`,`a2=length`,`a3=access` |

请求必须以当前provider表中的exact invocation-scoped BufferHandle发起，并通过`Buffer.Read`、current
revocation、operation budget和deadline校验。内核从当前Live `StartFact`取得provider Process与
AddressSpace，再要求Buffer custody恰好为`Published`、sealed provider与AddressSpace逐项相同；调用方没有
字段可以提交GVA、length、access、mapping generation或custody mode。control snapshot与DmaWindow返回
`UnsupportedOperation`，`CallerOwned/Prepared/Returning/Restored`返回`WrongState`，provider或AddressSpace
不匹配按`OperationDenied/StalePermit`关闭。

成功结果的GVA和length必须非零、4KiB对齐且无加法溢出；`access`只能是`Read(0x1)`或
`Read|Write(0x3)`，分别对应sealed `ReadBorrowed`与`WriteTransferred`。这三个word是当前映射的
authority-free观察，不创建、不延长也不retain mapping；Invocation terminal mapping closure一开始，缓存值
即失效，后续使用必须重新经adapter的live transfer关联检查。通用Received信封不扩张、不携带这组字段，
client提交的descriptor也不能声明它们。

这个本地 VA 只是与 AtomicWait 同类的“立即解析输入”，不是可序列化 capability。普通 provider、
IPC payload、磁盘 plan 和跨 workspace 协议仍不得传裸 VA/GPA/HPA。current execution 只能来自
scheduler publication 中 exact Running Thread、Live Process 和当前 `satp` 的内核投影，再与
`StartFact`、Live AddressSpace owner/ASID/root 逐项核对；wire 中没有、以后也不预留“调用者自报
AddressSpace/satp”的字段。完整 range 必须逐页命中 Live MappingRecord 正文与 resident user leaf，
满足本次 read/write 权限并拒绝 guard、Device/MMIO 和未提交的 stack reservation。当前 480-byte
ceiling 令一次访问最多跨两个 4KiB leaf，但两个 leaf 仍分别绑定 exact MappingId/generation 与
ResidentPageId，不能只检查首尾 PTE。

成功 preflight 产生的 kernel-local permit 不属于 ABI object：它不可 Clone/Copy/序列化，不占
HandleType，不形成长期 resident pin，也不产生 release receipt。permit 以 lifetime 借用 lifecycle
mutation gate，复制在同一 gate 内完成；单 hart 由 trap gate 保证，未来 SMP 必须以同一 runtime lock
保持等价原子性。SUM 只在 permit 覆盖的 exact range copy 期间打开，随后立即关闭。任何 copy fault
统一为 `InvalidUserBuffer`，不派发用户 pager；需要跨调用持有的内存必须改用 Buffer/MemoryObject。

production kernel 已包含按值消费 permit 的 from-user/to-user adapter 及上述 exact-PC fault fixup。
`ProcessSelf` 两条operation的production接线都只能借用同一Active-generation/current-self联合门：
`SnapshotControlBuffer`观察current Live StartFact、caller HandleTable与generation-local Buffer arena，
并核对uaccess permit的process/lifecycle epoch/AddressSpace后才复制和发布；`DescribeBootContext`从同一个
StartFact返回sealed BootRoot tuple且不发布对象。BootGeneration尚未Active或已Unhealthy时，两者都无副作用
返回`UnsupportedOperation`。这两条窄operation的闭合不
开放 Endpoint/Invocation/Reply；后者仍必须等待 immutable operation-policy registry 与 IPC owner 的
完整联合路由，不能因 leaf helper 已经存在就用 legacy usercopy、synthetic Buffer 或未绑定 generation
的 arena 提前开放。

## 4. `cap_invoke`

### 4.1 寄存器

| register | request |
|---|---|
| `a0` | target `RawHandle` |
| `a1` | `CapInvokeControl` |
| `a2` | absolute deadline ticks |
| `a3` | low 32: ClockEpoch；high 32: reserved=0 |
| `a4` | inline word 0，未使用时 0 |
| `a5` | inline word 1，未使用时 0 |
| `a6` | invocation descriptor 的 `BufferHandle`；无 descriptor 时 raw 0 |
| `a7` | `0` |

`CapInvokeControl` 从低位到高位是：

| bits | field | rule |
|---|---|---|
| 0..31 | `OperationId` | schema 由 target type/interface revision 决定 |
| 32..39 | `InvokeMode` | Blocking=0、Start=1、Send=2、Receive=3 |
| 40..47 | inline count | 0..2 |
| 48..55 | attachment count | 0..8 |
| 56..63 | flags | v9 必须为 0 |

target、control、deadline、两个 inline word 足以覆盖 common fast path。任何超出
inline 的 scalar word 或任何 handle attachment 都使用 `a6:BufferHandle`，不传裸
pointer。两个显式 copyout operation 是 `Endpoint.Receive` 与
`Invocation.TakeResult`：`a4/a5` 都是当前调用者 AddressSpace 中仅供本次内核调用
立即使用的 `local_va/capacity`，不是 payload、对象身份或可保存指针。
`Reply.Commit` 没有独立 deadline，它按 §4.2.3 将 `a2.low32` 解释为 provider status
并要求 `a3=0`。除此以外不能把 deadline 或保留槽重解释为 payload。attachment count 非零而 descriptor handle 为零、声明 count 不一致或
多余 inline 槽非零，都返回 `InvalidDescriptor`，不能猜测调用方意图。

返回时：`a0=KernelStatus`，成功后的 `a1..a3` 是 interface schema 声明的最多三个
inline result word。若其中某一槽是 returned handle，必须由内核先在 caller table
预留并安装后才发布 raw 值。更大结果由 operation 显式接受的可写 BufferHandle 或
异步调用的 `InvocationHandle.TakeResult` 交付，不能临时返回用户 pointer。

### 4.2 descriptor

`InvocationDescriptorHeader` 固定 32 bytes：

```text
u32 abi_revision       = 1
u16 header_bytes       = 32
u16 flags
u16 word_count         <= 16
u16 attachment_count   <= 8
u32 words_offset
u32 attachments_offset
u32 total_bytes
u32 context_handle_low
u32 context_handle_high
```

`flags` revision 9 只定义 bit 0 `DELEGATED`，其余位必须为 0。普通 OwnCall 要求
`flags=0` 且两个 context words 都为 0；`DELEGATED=1` 时两者按 little-endian 组合成一个
非零 local `ReplyHandle`，它必须具有 `REPLY_DELEGATE` 并绑定当前 provider 的 live、已
Receive、未 terminal parent Invocation。这个 handle 只授权派生 CallContext，不计入
attachment_count、不转移给 child，也不替代 endpoint target；同一 Reply object 的任何
duplicate alias 也不能同时出现在 attachment 中。revision 9 只允许
InvokeStart 使用 `DELEGATED`；同步runtime组合复用该Start建立的同一Invocation，
Send/Receive/meta operation 一律拒绝。

Reply interface revision 1 的 rights 固定为 bit 0 `REPLY_USE`、bit 1
`REPLY_DELEGATE`。Receive 只在当前 CallContext depth 小于继承的 policy ceiling 时签发
`REPLY_DELEGATE`；`REPLY_USE` 仍是唯一 terminal reply 权。Restrict 可以只保留
`REPLY_USE`，此后同一个 Reply object 仍可回复但不能派生 child；Duplicate 不重置 object-level
consumed 状态，也不能扩大被移除的 right。

revision 9 只接受唯一的紧凑布局，不接受等价但不同的 offset：

- `word_count == 0` 时 `words_offset = 0`，否则 `words_offset = 32`；
- `attachment_count == 0` 时 `attachments_offset = 0`，否则
  `attachments_offset = 32 + word_count * 8`；
- `total_bytes = 32 + word_count * 8 + attachment_count * 40`，且
  BufferHandle 的授权窗口长度必须恰好等于 `total_bytes`；
- 因而 revision 9 的 descriptor 最大为 `32 + 16*8 + 8*40 = 480`
  bytes。更大的数据必须作为 operation schema 声明的 typed BufferHandle 传递，不能
  扩大控制 descriptor。

紧跟 header 的内容依次是 `u64[word_count]` 和
`HandleAttachment[attachment_count]`。每个 attachment 固定 40 bytes：

```text
RawHandle handle
u64       rights
u64       deadline_ticks
u64       operation_budget_ceiling
u32       deadline_epoch
u8        transfer_mode       # Borrow=0, Move=1, Delegate=2, DelegateExact=3
u8        delegation_depth
u16       reserved            # 0
```

`DelegateExact`只解决provider刚从受信producer取得opaque grant、却没有第二份machine-policy
ceiling可供重填的转交场景。该mode要求`rights/deadline_ticks/operation_budget_ceiling/
deadline_epoch/delegation_depth`全部为0；这些0不是空grant，而是canonical“不得由wire提供restriction”
标记。kernel从source HandleTable读取exact `GrantCeiling`，保持rights、absolute deadline、operation
budget与revocation不变，只把delegation depth严格减1，并为target保留独立object reference。source
depth为0时拒绝。任何非零restriction字段、把该mode解释成Move/Borrow、或让interface policy未明确
允许的调用使用它，都必须在attachment effect前失败。普通`Delegate`继续要求wire逐字段提交可验证的
收窄值；二者不得互相fallback。

`operation_budget_ceiling` 只在 source handle 的 exact
`(HandleType, InterfaceRevision)` domain 内有意义。例如两个不同接口即使都使用数值
`64`，也不能相加、比较或互换；interface schema 必须定义单位、消耗点和返回未用
额度的规则。CPU 时间、物理内存、I/O bytes/queue entries 等多维资源仍由内核盖章
的 `CallContext/BudgetSet` 计量，不能压成 attachment 中这个标量，也不能靠把它设大
来突破 workspace/resource quota。

kernel 必须 checked-add/multiply 全部 offset、count、size 和 end，拒绝 gap、尾随
字节、区域换序、overlap、非规范空 offset 和整数回绕。header 中的 attachment count
必须和 control 一致；重复 source slot 必须拒绝，不能靠数组顺序决定哪个 Move
先发生。内核必须一次读取 exact immutable Buffer window，随后只使用复制到
kernel-owned fixed arrays 中的 scalar 和 attachment request；准备、排队或 Receive
期间不能再次读取调用者 buffer。

request attachment 使用三阶段事务：

1. **Prepare**：在 caller/provider authority gate 内验证全部 source、Grant 收窄、
   revocation/deadline、transfer mode 与 provider table 容量；为 provider 预留不可见
   slots。Move 暂存于可精确回滚的 escrow，Borrow/Delegate/DelegateExact 预留 exact object
   reference。任一失败恢复 caller 原 slot/generation，并撤销全部 reservation；
2. **Invoke publish**：InvocationHandle、Endpoint queue entry 与全部 attachment
   reservation 一次发布。此点推进所有 Move source generation，Move 所有权转归
   invocation reservation；Borrow/Delegate/DelegateExact source 仍可用。provider 的预留 slots
   仍不可解析，因此不能在 Receive 前越过 FIFO 观察附件；
3. **Receive delivery**：exact provider 成功领取该 request 时，才把全部 reserved
   slots 一次变为可解析 handle，并与不可变 request/CallerContext 一同返回。若
   invocation 在 Receive 前已经 terminal，内核释放 reservation：Move 不返还给
   sender，Borrow/Delegate/DelegateExact 的预留引用被释放，未公开 target slot 恢复原 generation。
   Receive 后 Move/Delegate/DelegateExact 按普通 target handle 生命周期存在；Borrow 在 invocation
   terminal 时按 BorrowScope 原子撤销并推进 target generation。

`Send` 没有 ReplyHandle，也会在 exact Receive delivery 点立刻 terminal。因此 Send
descriptor 只允许 `Move | Delegate | DelegateExact`，出现 `Borrow` 必须在任何 attachment reservation、
Move escrow、FIFO 或 audit effect 前返回 `InvalidDescriptor`。否则 Borrow 会在 Receive
返回前被终结，provider 得到一个尚未执行第一条指令就已经 stale 的伪交付。需要临时
借用的调用必须使用 `Start/Blocking Invoke`，由 Reply/cancel/deadline 提供可信
BorrowScope 终点。

因此“Invoke 已成功但之后取消/超时/provider death”不会伪装成发送失败并复活 Move，
也不会把尚未出队的附件提前暴露给 provider。任何阶段都不得出现“消息没有正式发布
但 source Move 已丢失”或“附件可见但可信 CallerContext 尚未交付”的半状态。

result attachment 复用同一 32-byte header/40-byte attachment record，但 revision 9
的 result descriptor 必须 `word_count=0`，且只允许 `Move | Delegate | DelegateExact`；`Borrow` 没有
跨 Reply 存续的可信 BorrowScope，必须拒绝。Reply 在 terminal 以前为 caller 预留全部
不可见 slots：若 `Success` 赢得唯一 terminal，才发布 reservation 并永久消费 Move；
若 deadline/cancel/provider death/AlreadyCompleted 先赢，Move exact raw generation
恢复、Delegate/DelegateExact retain 释放。当前正在消费的 ReplyHandle 不能同时作为 result source。

`InvocationHandle.TakeResult` 是 Invocation object 级 one-shot，不是 raw handle 级操作。
duplicate handles 共享同一消费位；一次成功 delivery，或一次因 child revocation/deadline
而发生的整组 release，都会使后续调用返回 `AlreadyCompleted`。后者必须把 immutable
terminal fact 与独立 `delivery_status` 一同返回，不能回写已经发布的 provider/transport
status。最后一个 InvocationHandle 在领取前 Close 时释放未领取 reservation，但不
Cancel invocation；caller 若在 Reply 前已无观察 handle，成功 result Move 仍先提交再
立即 release，绝不复活 provider source。通用 meta Close 和 Process finalization 也
必须遵循同一 abandon 规则。

#### 4.2.1 Endpoint Start/Send

Endpoint 的 `OperationId=0` 永久属于 transport `Receive`；provider operation 必须在
`1..=0xffff_feff` 内，并由 handle 绑定的 exact `(InterfaceId, InterfaceRevision,
OperationSetId)` 解释。v9 普通调用只开放两种 trap shape；另有 §6.2 的两个 fault intrinsic：

| mode | deadline | inline | descriptor | success |
|---|---|---|---|---|
| Start | 有限 BootMonotonic | `0..=2` words | 可选；attachment 非零时必须存在 | `a1=InvocationHandle`、`a2=a3=0` |
| Send | 有限 BootMonotonic | `0..=2` words | 可选；attachment 非零时必须存在 | `a1..a3=0` |

descriptor 存在时仍必须是 §4.2 的 exact immutable Buffer snapshot；control 中的
attachment count 必须与 header 相等。Start 成功只表示 Invocation 与 FIFO effect 已发布，
不是 provider 已执行；Send 成功也只表示 one-way request 已发布，它在 provider Receive
时才完成且不签发 caller InvocationHandle。两者都必须从当前 Live StartFact 取得 sealed
caller identity、exact HandleTable snapshot、grant 与 operation policy，不能从 payload
补用户、workspace、package 或 Process identity。

v9 不提供 Endpoint `Blocking` trap。完整同步调用由 runtime 组合
`Start -> wait(Invocation terminal) -> TakeResult`；这三步共享同一 Invocation、终局、审计和
attachment transaction。request operation deadline限定执行，观察grant限定Wait/Cancel/TakeResult
的使用期限。内核可以在将来优化为 direct handoff，但在有一个
能完整表达 result envelope、返回附件和中断恢复的新版 wire 以前，不能把只返回三个寄存器的
半实现叫作 Blocking，也不能让融合路径获得不同错误、重放 operation 或改变线性化点。

`OperationSetId`/`InvocationPolicyId` 不出现在调用方可填写的 wire 中，也不占用
`HandleType`：它们是 Endpoint publication 内当前 BootGeneration 的不透明 registry key，
不是 capability 或 content hash。publication permit 还必须绑定 kernel-computed 的完整
`PolicySetDigest`；每次 Start/Send lookup 返回的同一 digest 进入 invocation grant 与审计事实。
用户态即使从 Receive/audit 观察到这些 ID 或 digest，也只能把它们当不可伪造的身份投影，回填
这些字节不能选择策略、扩大 operation set 或恢复任何权利。

`PolicySetDigest`保持`ScriptOS InvocationPolicySet v2\0`。`InvocationGrantDigest`使用
`ScriptOS InvocationGrant v3\0`：在原operation deadline的`ticks:u64, clock_epoch:u32`
之后插入effective observation deadline的`ticks:u64, clock_epoch:u32`，再继续原Invocation
revocation及后续canonical字段。除此之外字段顺序不变；该digest布局变化不是公开wire扩展。

Start产生的InvocationHandle将Wait/Cancel/TakeResult grant deadline固定为Start时已核验的
exact Endpoint grant deadline，不复用request operation deadline。DelegatedCall再与已核验的
parent Reply grant deadline取交集，且两者ClockEpoch必须相同；source handle后续Close/Restrict
不回溯改变已mint grant。request operation deadline仍是Reply、expiry与Cancel terminal竞争的
唯一期限。Send没有观察handle，其InvocationGrant digest以operation deadline编码确定的
observation deadline值。该分层不增加wire字段或ABI revision。

#### 4.2.2 Endpoint Receive copyout 与可信请求信封

Receive 是 Endpoint transport operation，不占用 provider operation-set：

| target | operation | mode | deadline | inline | attachment/descriptor | success |
|---|---:|---|---|---|---|---|
| Endpoint | 0 | Receive | 有限 BootMonotonic | `local_va`,`capacity` | 0 / INVALID | `a1=ReplyHandle或0`,`a2=envelope_bytes`,`a3=0` |

`capacity` 必须在 `192..=400`，`local_va` 非零且 checked-add 不溢出。调用方通常提供
400-byte 对齐栈/arena 窗口；内核只写 exact `envelope_bytes`，其余容量保持不变。
队列为空时可以在不读取或固定该窗口的情况下返回 `WouldBlock`。存在 live queue head
后，内核先算出 exact envelope 长度，并以 current provider 的 live StartFact/
AddressSpace 验证完整目标 range 为 U=1、writable、resident、非 Device/guard，且本次
不会触发 pager；随后在 AddressSpace mutation gate 下取得短期不可序列化 copyout
permit。容量不足、映射错误、页非 resident、权限错误或 pin/预检失败均不弹出 FIFO、
不发布 Reply/attachment handle，也不写部分信封。

成功路径的提交顺序固定为：以move-only Receive token预留并验证Reply/attachment table slots、
FIFO prefix与联合readiness preview，并在kernel fixed array中生成exact envelope → 取得exact-length
copyout permit → 向同一用户窗口先写`revision=0`和其余body → 机械重验current execution、table、
Endpoint route及live Invocation → 原子提交联合WaitCore readiness、Reply/attachment handle、Received
事实与exact FIFO pop → 将实际WakeBatch与preview全等核对并发布scheduler wake → 以同一permit写入
canonical final revision → 返回用户态。final revision之前的copy/重验失败必须abort token，FIFO、
Reply、audit与wake均保持无effect；commit后的final revision故障是不可恢复的内核不变量破坏，必须
fail-stop，不能把已交付调用伪装成未接收。copyout permit只跨这一个短提交窗口，返回前释放；不能进入
Invocation、handle、恢复journal或任何跨进程接口。Blocking Receive的wait/wake只是在同一提交前增加
等待，不改变该顺序；WouldBlock不取得用户permit，但仍必须提交token内已经预检的terminal-prefix清理和
readiness wake，不能丢弃effectful cleanup。

请求信封 revision 2 使用 little-endian canonical layout，最大 400 bytes：

```text
offset size field
0      4    abi_revision = 2
4      2    header_bytes = 192
6      2    flags: bit0 EXPECTS_REPLY, bit1 DELEGATED; others 0
8      4    total_bytes = 192 + inline_count*8 + word_count*8 + attachment_count*8
12     4    provider interface_revision
16     4    provider OperationId
20     1    inline_count <= 2
21     1    descriptor_word_count <= 16
22     1    attachment_count <= 8
23     1    delegation_depth; nonzero iff DELEGATED
24     4    reserved = 0
28     4    deadline ClockEpoch
32     8    deadline ticks
40     4    CallId slot
44     4    CallId generation; nonzero
48     4    AuditTrace ClockEpoch
52     4    reserved = 0
56     8    AuditTrace sequence; nonzero
64     4    received Endpoint object slot
68     4    received Endpoint object generation; nonzero
72     8    received EndpointEpoch; nonzero
80     56   origin ReceivedCallerIdentity
136    56   current_sender ReceivedCallerIdentity
192    ...  u64 inline_words[inline_count]
...    ...  u64 descriptor_words[descriptor_word_count]
...    ...  RawHandle attachments[attachment_count]
```

每个 `ReceivedCallerIdentity` 固定 56 bytes：

```text
u32 process_object_slot
u32 process_object_generation
u8  subject_kind             # User=0, BootRoot=1
u8  issuer_kind              # Assembler=0, BootServiceSet=1
u8  reserved[2]              # bytes 10..12 = 0
u32 workspace_generation     # bytes 12..16, nonzero, little-endian
u64 subject_primary          # UserId 或 BootGenerationId
u64 subject_role             # User 为0；BootRoot 为RootRoleId
u64 workspace_id
u64 package_instance_id
u64 issuer_revision          # AssemblyRevision 或 BootGenerationId
```

User 必须与 Assembler issuer 配对且 `subject_role=0`；BootRoot 必须与
BootServiceSet issuer 配对，`subject_primary==issuer_revision` 且 role 非零。所有 identity
都来自 sealed CallContext，不从 caller descriptor、inline words、环境变量、PID 或 well-known
slot 补填。`process_object_slot/generation` 是内核对象观察值，不是 provider table 中的
RawHandle；整份信封也只是对本次调用的不可变观察，保存、转发或回送其 bytes 都不能获得
caller capability。跨服务 delegated call 会保留 `origin`，并把 `current_sender` 更新为
直接上游；服务做业务授权时必须明确选择所需身份，不能把 payload 中的自报用户覆盖它。

信封中的 attachment raw 值已经属于当前 provider HandleTable。Invoke 的 Borrow 一直有效到
exact terminal；Move/Delegate/DelegateExact 按普通 handle 生命周期存在。Send 因前述规则不可能携带
Borrow。信封 decoder 必须拒绝错误 revision/header/total、非零 reserved/未知 flag、错误
identity 配对、越界 count、无效或重复 attachment handle，以及尾随 bytes。

provider 的阻塞接收由 runtime 组合等待 Endpoint readiness 后执行一次 Receive。任何未来
fast path 只允许减少切换，不改变 CallId、deadline、ReplyHandle、cancel、资源归因和错误。

#### 4.2.3 Invocation Cancel/TakeResult 与 Reply Commit

Invocation 与 Reply 是 kernel-intrinsic IPC interface，不进入 provider operation set：

| target | operation | mode | `a2/a3` | `a4/a5` | attachment/descriptor | success |
|---|---:|---|---|---|---|---|
| Invocation | 1 (`Cancel`) | Blocking | 全 0 | 全 0 | 0 / INVALID | `a1..a3=0` |
| Invocation | 2 (`TakeResult`) | Receive | 全 0 | `local_va`,`capacity` | 0 / INVALID | `a1=envelope_bytes`,`a2=a3=0` |
| Reply | 1 (`Commit`) | Blocking | `a2.low32=provider_status`、其余 0 | 两个完整 inline result words | count / count非零时为 result descriptor | `a1..a3=0` |

Cancel 是一次立即 terminal 尝试：它没有独立 deadline，不关闭 InvocationHandle，也不消费
TakeResult right。若 Reply/deadline/provider death 已先赢得 terminal，返回结构化
`AlreadyCompleted`；取消成功后的不可变 `Cancelled` terminal fact 仍由 TakeResult 读取。
Endpoint v1 的 WaitOne mask 定义 bit0 `RequestAvailable` 与 bit1 `FaultAvailable`，Invocation v1只定义bit0
`Terminal`；未知bit必须在registration前拒绝。成功wait只返回readiness sequence/level，不能替代
随后Receive/TakeResult的authority recheck，wait timeout/cancel也不取消Invocation。

Wait、Cancel与TakeResult必须先通过InvocationHandle自身的effective observation deadline、
revocation与right检查；grant截止tick继续沿用inclusive许可。通过观察grant后，Cancel仍以
operation deadline仲裁：若仍Pending，`now >= operation deadline`必须生成Deadline terminal，
不能因观察grant仍有效而改成Cancelled；已提交的终局保持不变。Close不使用grant、没有deadline，即使观察grant已经
过期也必须完成exact local slot/generation释放；Unhealthy例外仍只开放既有Close路径。

TakeResult 只观察已经 terminal 的 Invocation；Pending 返回 `WouldBlock`，调用方必须使用
Invocation wait facet，不能让 TakeResult 在 trap 内保存用户 VA 后休眠。`capacity` 必须在
`48..=112`，local range 必须非零、checked-add 无溢出，并在 exact caller AddressSpace 中
满足 U=1、writable、resident、非Device/guard。kernel 先读取 immutable terminal fact、预检
全部 result child grant/target slot与本次不可失败 copyout，再一次提交 result consume、发布或
释放整组 reservation、编码信封并写入固定窗口。映射或容量失败不消费 TakeResult；child grant
失效则是一次成功的 TakeResult 事务，其失败只进入信封的 `delivery_status`，并永久释放整组
reservation。duplicate InvocationHandle 不能再次领取。

Reply.Commit 使用 Invocation 已密封的 deadline参加唯一 terminal 竞争，因此不接受第二个调用
deadline。为了保留无附件回复的寄存器 fast path，v9 明确把该 operation 的 `a2.low32` 解释为
`provider_status:u32`，要求 `a2.high32=0`、`a3=0`，并保留 `a4/a5` 为两个完整 u64 inline
result。result attachment count 为零时 descriptor 必须 INVALID；非零时 descriptor 必须
存在、`word_count=0` 且只含 exact count 个 `Move|Delegate|DelegateExact` attachment。该重解释只属于
`(HandleType::Reply, OperationId=1)`，其他 target/operation 仍把 `a2/a3` 当
AbsoluteDeadline。成功或已完成观察都会消费当前 one-shot ReplyHandle；伪造 provider、错误
Endpoint epoch或缺少 `REPLY_USE` 必须无 effect 保留 handle。

`InvocationResultEnvelope v1` 是 authority-free little-endian observation：

```text
offset size field
0      4    envelope_revision = 1
4      2    header_bytes = 48
6      2    flags = 0
8      4    total_bytes = 48 + delivered_attachment_count*8
12     4    transport KernelStatus
16     4    provider_status
20     4    delivery KernelStatus
24     1    result_attachment_count
25     1    delivered_attachment_count
26     2    reserved = 0
28     4    reserved = 0
32     8    inline result word 0
40     8    inline result word 1
48     ...  caller-local RawHandle attachments[delivered_attachment_count]
```

transport 非 Success 时 provider status、inline words 和 result attachment count 必须全零。
`WouldBlock` 与 `AlreadyCompleted` 是本次 TakeResult operation 的外层 KernelStatus，永远不能
伪装成已发布的 Invocation terminal transport。
delivery Success 时 delivered count 必须等于 immutable result count；delivery 失败时 result
count 必须非零、delivered count 必须为零。尾部 handle 必须可解码且互不重复。信封中的 raw
handle 只是本次提交已经发布到当前 caller HandleTable 的观察；保存或重放 bytes 不能恢复
Invocation consume right、重新安装 slot 或绕过 generation/revocation。

### 4.3 LaunchAuthority / StartPermit：StartCommit schema（v9，D113）

StartCommit 是 assembler 启动普通进程的唯一入口。它原子发布 Process 内部的
immutable ExecutionContext 与目标 HandleTable、AddressSpace 和初始 Thread；启动
审计使用 StartFact 中的 InitialGrantDigest，不建立一个会随动态 handle 变化而过期的
GrantSnapshot 授权对象。

wire 上使用两个不同 target type：长期 scoped `LaunchAuthority` 和一次线性
`StartPermit`。BootServiceSet root 的 permit 由 boot verifier 预先 seal 并放入 PM 的
InitialHandleTable，不开放另一套 root create operation。

| target type | OperationId | operation | mode |
|---|---:|---|---|
| LaunchAuthority | `0x0000_0001` | StartPrepare | Blocking |
| StartPermit | `0x0000_0001` | StartStageHandles | Blocking |
| StartPermit | `0x0000_0002` | StartCommit | Blocking |

同一个 OperationId 在不同 handle type 下属于不同 schema，不能经通用 opcode 路由。
三个 operation 的 `InvokeMode` 都必须是 Blocking、inline count 必须是 0，并携带非零
ClockEpoch 的有限 `AbsoluteDeadline`。`CapInvokeControl.attachment_count` 必须分别为
StartPrepare=1、StartStageHandles=descriptor 中的 exact `1..=8`、StartCommit=0；它不是
可以忽略的提示字段。shared decoder 必须先按 `(target type, OperationId)` 拒绝 mode、count、
deadline 与 descriptor presence 的非规范组合，kernel lifecycle route 再在读取任何 descriptor
或改变 authority 前重复验证，并对 request deadline 执行同 epoch/未过期检查。错误的 request
deadline 只拒绝本次调用，不得 terminalize 一个仍有效的 launch；LaunchAuthority 自身的 deadline、
revocation 与 ABI 失效则仍按下文的 terminal start failure 处理。

**StartPrepare** 使用 `a6` canonical invocation descriptor，`word_count=11`、
`attachment_count=1`：

| word | 内容 |
|---:|---|
| 0 | `package_instance_id:u64`，非零；由持有 LaunchAuthority 的 assembler 盖章 |
| 1 | `launch_operation_id:u64`，非零且在 authority scope 内唯一 |
| 2 | `assembly_revision_id:u64`，非零 |
| 3 | low 32: `KernelABIRevision`；high 32: `ExecutionClass` |
| 4 | `entry_mapping_id:u64` |
| 5 | `entry_offset:u64` |
| 6 | `stack_mapping_id:u64`；必须指向 exact `Stack` MappingRecord |
| 7 | `initial_sp_offset:u64` |
| 8 | `tls_mapping_id:u64`；无 TLS 时为 0 |
| 9 | `tls_offset:u64`；无 TLS 时为 0 |
| 10 | reserved=0 |

唯一 attachment 必须是 `Move(AddressSpaceHandle)`。AddressSpace 必须处于
`InitialLayoutSealed`/unbound，内部 seal 已固定同一 LaunchOperationId、
AssemblyRevision、NativeLoadPlan/MappingSet digest、InitialPagerMode、StartupData/EnvBlock
mapping、每条记录的初始 PTE population、随机布局 generation 和 entropy quality。
普通记录是 `FullyMapped`；向下增长栈是 `DownwardStack`，其 reservation、非空
`InitialCommittedRange` 与双侧永久 guard 都进入 MappingSet digest，但 seal 时只有
InitialCommittedRange 可以有 PTE。record 按 MappingId 升序 canonical 编码，kernel
对已安装集合重算 digest；服务提交值不匹配时 seal 原子失败。ExecutionSubject、
WorkspaceId、issuer class 与 authority generation 一律从 target LaunchAuthority 派生，
wire 不接受调用者自报；assembler authority 只能产生 User，BootServiceSet authority
只能产生 exact generation/role 的 BootRoot。

当前 C2 `MappingSetDigest` 的 canonical 字节格式为 BLAKE3-256；bounded 数组槽位不
参与编码，record 先按 `MappingId` 严格升序：

```text
domain                         "ScriptOS LayoutMappingSet v6\0"
record_count                   u32 LE
per record:
  mapping_id                   u64 LE
  mapping_generation           u32 LE
  memory_object_slot           u32 LE
  memory_object_generation     u32 LE
  object_page_base             u64 LE
  object_kind                  u8
  share_mode                   u8
  memory_security_class        u8       # Ordinary=0, SystemSecret=1；其它拒绝
  security_scope_id            u64 LE
  workspace_id                 u64 LE
  charge_subject_kind          u8       # User=0, BootRoot=1
  charge_subject_primary       u64 LE   # UserId 或 local BootGenerationId
  charge_subject_root_role     u64 LE   # User 必须 0；BootRoot 为 nonzero RootRoleId
  charge_workspace_id          u64 LE
  charge_package_instance_id   u64 LE
  read/write/execute/content_sealed 4 * u8
  base                         u64 LE
  size                         u64 LE
  population_kind              u8       # FullyMapped=0, DownwardStack=1
  initial_committed_size       u64 LE   # FullyMapped 必须编码 0
  alignment                    u64 LE
  guard_low_size               u64 LE
  guard_high_size              u64 LE
```

MemoryObject/page range、kind/share、security scope、workspace 与 `ChargeOwner` 因而
不能在 seal 后由 faulting process、handle transfer 或 D90 路径重报。后续增加新的
MappingRecord 授权字段时必须推进此 domain 版本；不得在 v6 下静默改变字节解释。
计费授权本身仍由 MM/HiveBase typed charge plan 决定，digest 只固定最终选择，不赋予
assembler 任意选择别人额度的权限。

> **当前硬切事实（2026-08-30）**：上述v6是唯一实现格式。class紧随`share_mode:u8`，是
> MappingObjectBinding保存并向MappingRecord视图投影的单一权威字段，不是caller可重复提交的标签。
> `Ordinary=0`、`SystemSecret=1`之外全部拒绝；没有Default、缺失值或unknown→Ordinary回退。
> 旧v5 digest只保留于Git历史，target runtime不接受。

`content_sealed` 表示 `SealedPackage` 的内容在 publication 前已经固定，不是“仅代码页”的
特例。任何 executable mapping 都必须 content-sealed；StartupData/EnvBlock 等 RO+NX sealed
mapping 同样必须为 true。该字段原实现名 `code_sealed` 已直接删除，不保留 alias；canonical
digest 中对应的单字节位置和值未改变。

内核机械核对 entry/stack/TLS 引用属于该 AddressSpace 当前 mapping generation，
authority scope/ABI/execution class 没有扩张，并预留 Process、Thread、结果 handle、
StartFact、ready node 和生命周期槽；随后才原子完成 AddressSpace `sealed-unbound ->
DraftBound`、分配 Draft Process/Thread、seal StartPermit，并在 caller table 安装：

```text
a1 = private ProcessHandle raw
a2 = StartPermit raw
a3 = 0
```

StartPrepare 返回前失败不留下 Process、permit 或半 transfer；成功后 AddressSpace 与
专属 stack/code mappings 已由 Draft Process 所有，后续 abort 经 D90 回收，不返还给
assembler。ProcessHandle 在 Live 前只允许状态查询/取消，不能注册服务或发布给普通
观察者。

**StartStageHandles** 使用 `a6` descriptor：`attachment_count = 1..=8`，
`word_count = attachment_count`；`words[i]` 是 `attachments[i]` 的目标 local slot
index，必须在本次和已有 staging 中唯一且小于实现上限。attachment 只允许
`Move | Delegate`，Borrow 拒绝。Move source `Occupied -> Escrowed`；Delegate retain
exact reference；target `Vacant -> Reserved`。可多次累积 staging；一次调用内任一
失败恢复该批全部 mutation，既有成功 staging 不变。控制本次 launch 的 exact
StartPermit 不得作为本次 InitialHandle attachment，否则唯一提交权会被锁进只有
StartCommit 后才可见的目标表；其它 launch 的 StartPermit 仍可 exact-generation
Move（例如 PM 的 root DAG permits）。第一批成功调用把控制 permit 绑定到调用方的
exact ProcessId + generation，并把 caller table 中该 permit 标成
`CoordinatorPinned`；失败调用不产生绑定。已绑定 permit 在 Commit/Abort 前经任意
attachment 再 Move 返回 `OperationDenied`，后续 Stage/Commit/Close 必须仍从同一
Process-local HandleTable 发起。Process generation 不匹配返回 `StalePermit`，不能按
local PID、表地址或角色名重绑定。Stage/Commit/Close 的最终 authority 入口
必须自行重查 exact local observation；只提供 authority-side ObjectRef 而当前表
不持有该 handle 时返回 `OperationDenied`，不得推进或中止 launch。成功返回累计
staged 数。

**StartCommit** 要求 `a6=0` 且无 inline word/attachment。所有容量和调度节点已经在
Prepare/Stage 预留，Commit 不分配内存、不调用 provider。内核在同一 lifecycle gate：

1. 重查 authority/permit/mapping/pager generation、revocation、deadline、ABI 和全部
   staged grants；
2. 校验 entry 位于获准 RX executable MappingRecord，SP 位于 exact RW+NX stack
   `InitialCommittedRange` 且对齐，reserved-but-uncommitted 与双 guard 未映射，code
   已 seal，整个 AddressSpace 无 W+X；
3. 安装尚不可见的目标 HandleTable，绑定 Process identity、AddressSpace 与 Thread；
4. 以 Process `Prepared -> Live` 为唯一线性化点发布 handles，Thread `New -> Ready`；
5. 记录 StartFact 并把 StartPermit `Prepared -> Consumed`。

成功返回 `a1=lifecycle_epoch:u64`、`a2=start_commit_sequence:u64`、`a3=0`。对
Consumed permit 重复 StartCommit 返回完全相同的结果；Aborted/Vacant/旧 generation
返回 `StalePermit`。无法定位有效 permit 的 wrong type/unknown operation/非法
descriptor 无副作用返回；定位成功后发现 authority、权限、撤销、seal 或关联
generation 已失效则属于 terminal start failure，原子执行
`Prepared -> Aborting -> Aborted` 与 StartFailed。所有应当可重试的资源压力必须在
Prepare 之前暴露，不能让 Commit 发布一半后返回 ResourceExhausted。

官方 Native runtime 不公开任意 `CapInvokeRequest -> TrapCall` 构造器；StartCommit 只能由
`start_commit(StartPermit, AbsoluteDeadline)` 形成，成功结果只能解码为两个非零字段的
`StartCommitResult`。该结果只是调用者观察，不是 capability、receipt 或 StartFact 替代物。
`Close(StartPermit)` 也有独立 typed wrapper，并要求 success 的 `a1..a3` 全零；普通 generic
Close wrapper 不得把 pre-commit abort 语义隐藏成无状态 table mutation。手写 `ecall` 仍会进入
shared decoder 与 lifecycle 的同一双重 fail-closed 校验，不因绕过 SDK 获得另一套 schema。

相同 operation number 不代表相同内部提交路径。公开 `StartPrepare` 只接受 assembler issuer；
BootServiceSet 的全量 Process/Thread/AddressSpace/permit 只能由 boot materialization transaction
统一预留和构造，不能从一个 BootRoot-scoped LaunchAuthority 逐个创建。普通 assembler permit 进入 lifecycle-only
Stage/Commit/Close；`PermitIssuer::BootServiceSet` 的 Prepared permit 在这三条普通 authority
入口一律无副作用返回 `OperationDenied`。boot initial table 已由 signed plan 完整 staging，不能再
追加 handle；boot StartCommit/预提交 Close 必须由 production composite 同时预检并提交 lifecycle、
BootGeneration ledger、StartPermit readiness 与 endpoint/machine/handoff producer。Consumed boot
permit 的重复 StartCommit 只可返回已经存在的 StartFact 观察，post-commit Close 只释放 observation；
二者都不能重演 generation mutation。在 composite router 接线前，合法 boot permit 也保持拒绝，
禁止用普通路由作为临时兼容桥。

MM Ready 后，BootServiceSet `StartCommit` 的 ABI 仍只携带 target StartPermit；PM 不提交
BootGenerationId、root index、role、依赖 mask 或 producer list。kernel 先由 caller table 解析并校验
exact handle/grant，再由 ledger resident receipt 反查 root。auxiliary producer 集合只能来自 target
BootStaged table 的 lifecycle preflight snapshot，并与 Endpoint publication-permit authority、machine-
facet authority 的 Prepared set 全等；materializer journal、StartupData 或 PM payload 不能充当索引。
联合成功结果仍复用普通 `StartCommitResult`，因为返回的是同一个 StartFact lifecycle epoch/sequence；
这不表示内部提交路径合并。

BootServiceSet `Close(StartPermit)` 的 wire 形状仍是 typed Close 且成功 `a1..a3=0`，但内部不是
普通 observation close。exact permit 经 ledger 反查未启动 root；kernel 联合撤销 Endpoint
publication permits、machine facets 与完整 BootStaged table，提交 D90 StartFailed，随后整代
Unhealthy 并发布所有未启动 permit 的 Terminal level，最后才能移除 caller 的 raw observation。
依赖尚未 Ready 不阻止 Close；已经 Started 的 permit 只允许 post-commit observation release，
不能倒退成 StartFailed。production composite 尚未接入 formal trap 时，Prepared boot Close 保持
`OperationDenied`，不得借 generic Close 获得部分成功。

BootServiceSet 的 SYSTEM MM initial table 可以含 `BootMemoryHandoff` typed handle；该
handle 仍经本 ABI 的 generational handle + `cap_invoke` 机制消费，但只有 signed boot intent
和 kernel-private materializer 能铸造，普通进程没有创建/复制/委托入口。其 prepared
receipt 不能由 PM 或普通 VU 自报。handoff 不修改 InitialLayoutSeal；seal 是启动历史，
提交只转移 MemoryObject/layout 的后续管理权并原子发布 MM Ready。

MM 私有 import receipt、materializer transfer plan 与 BootGeneration MM-ready plan 都是
kernel-private 短生命类型，不增加 Native ABI handle tag，也没有 wire constructor。ABI 只暴露
one-shot `BootMemoryHandoff` 和本代 `AuditStream` observation；34–63 的 boot/system 保留区不能为了 host
fixture 或内部 receipt 提前消耗。正式 trap route 只把当前执行身份、exact raw handoff handle 与
ready contract 输入私有 composite，不能接受用户提交 generation、Process、StartCommit sequence、
registry/transfer/import digest 等权威字段。

`BootMemoryHandoff` 的唯一 provider operation 仍走 `a7=0 cap_invoke`，不新增 logical call class：

| operation | id | canonical request | success `a1..a3` |
|---|---:|---|---|
| `ImportWindowDescribe` | 1 | Blocking；inline=0；attachment=0；deadline=(0,0)；descriptor=INVALID | `a1=window_gva u64`、`a2=exact_byte_count u64`、`a3.low32=schema_revision u32`、`a3.high32=0` |

`window_gva` 必须非零且页对齐，`exact_byte_count` 必须非零、落在 boot profile ceiling 内并由 checked
range 完整覆盖；schema revision 必须已知。返回地址是 kernel 已映射进当前 exact MM AddressSpace 的
只读观察结果，不是 caller 输入的 capability。operation 不产生 cursor、read receipt 或隐式进度；
完全相同的调用等值返回同一描述。import stream bytes 本身不是 capability。

kernel route 必须先从 caller 的 exact handle table 解析 type 32 object，再把当前 Live `StartFact` 与
handoff `Armed` binding、materializer generation/registry、temporary window mapping generation/range/
schema/digest 做全等复核。窗口必须是 sealed `RO+NX`、仅当前 MM 可见的 transport-only projection；
它不进入被导入 registry 的语义集合，也不可通过普通 meta Close/Restrict/Duplicate、IPC transfer或
其它 provider operation操纵。成功 Ready 或 authorized generation teardown关闭窗口后，Describe永久
不可再用；不允许保留 `SnapshotDescribe/SnapshotRead` decoder、第二个 Buffer transport或raw pointer
fallback。完整 stream revision/record schema 属于 boot-memory import storage interface，见
[`memory-service.md`](../../architecture/system-services/memory-service.md)，不得从 Rust struct layout推导。

#### AuditStream v1（D131）

`HandleType::AuditStream=33` 是本代唯一 Audit root 的观察能力，独立 storage 编号为
`BootHandleSourceKind::AuditStream=10`。InitialHandlePlan v4 使用 `source_root_index=NO_ROOT_INDEX`、
`resource_key=0`，exact interface/revision、rights=3、非零 operation budget、delegation depth=0、
resource units=0。generic parser 不解释 C3 的 root index；七根 producer 证明消费者为 Audit。

| 字段 | 值 |
|---|---|
| InterfaceId | `[0x534f_5341_5544_4954, 1]` |
| InterfaceRevision | `1` |
| OperationSetId | `0x534f_5341_5544_0001` |
| OperationId | `Drain=1` |
| rights | bit0 `Drain`，bit1 `Wait` |
| readiness | bit0 `Readable` |

Drain 使用 `a7=0`，`a0=AuditStream`，`a1=CapInvokeControl(1, Receive, inline=2, attachments=0)`，
`a2=a3=0`，`a4=current local VA`，`a5=656`，`a6=0`。它没有 deadline、descriptor、attachment 或
普通 Invocation。成功返回 `a0=Success,a1=656,a2=a3=0`；没有已终结记录返回 `WouldBlock`；所有
失败的 `a1..a3=0`，unknown operation 返回 `UnsupportedOperation`。普通 Close/Restrict/Duplicate
以及全部 IPC Move/Delegate/DelegateExact/Borrow 均拒绝。

kernel 先校验当前 Audit 的 exact StartFact、Active BootGeneration、初始表和 live grant，再取得
固定 656-byte current-user Write permit；checked canonical range、完整一至两页的 RW/U/resident
映射必须全部成立。它共用现有 uaccess 检查，不扩大 ProcessSelf/descriptor 的 480-byte 上限。
只选择最早的 Terminal event，跳过尚未终结的事件；完整 copy 成功后才消费对应记录。部分 copy
失败保留记录和 Readable，调用方只能在成功返回后计入一条已交付记录，不以 buffer 内容猜成功。
记录格式见 [`audit-record-v1.1.md`](audit-record-v1.1.md)。Drain 不返还累计 admission 额度。

Wait 使用既有 `WaitOne`，exact handle、interests=1、expected readiness sequence 和有限
BootMonotonic deadline；其余保留槽遵循 §5。成功沿用 sequence/level 返回格式，level=0 的
sequence-change 观察有效。第一条 Terminal 与 Invocation 终局共同发布 Readable；最后一条 Drain
清 level 而不增加 sequence。没有第二套等待源、轮询队列或 acknowledgement handle。

spool 真实物化后才 mint observation，初始表 staging 后绑定 snapshot；Audit StartCommit 的联合
preflight 取得唯一 WaitSource，提交尾段在发布 Runnable 前启用累计 admission。Audit 死亡仅撤销
用户 observation；source、未交付记录和累计额度留存本代至 reboot，以免阻断其余 D90 终结。
精确累计额度耗尽仍向失败的Start返回`AuditUnavailable`，同时将本代首次失败记为AuditCapacity；
它与临时并发capsule不足不同，不因Drain恢复额度，也不伪造root死亡。内核先联合提交未启动
StartPermit的Terminal及其wake，再以exact current-root终局证明完成本次回复；后续普通调用仍
受Unhealthy拒绝规则约束。该内部首因不增加公开wire字段或状态码。

#### MemoryControl v3（D127）

`MemoryControl=20` 是 exact SYSTEM MM 的 root-pinned runtime kernel-control capability；它与
one-shot `BootMemoryHandoff=32` 是两个对象。boot initial-handle storage schema 以独立的
`BootHandleSourceKind::MemoryControl=9` 声明它；两个编号域禁止 cast。每个 BootGeneration 恰好一个
MemoryControl intent，并与唯一 BootMemoryHandoff intent 位于同一 MM root。control object 在
materialization 时为 Prepared，只有 D115 联合 MM Ready 提交才能绑定 imported registry digest/
MemoryControlEpoch并推进 Active。若本代含bulk profile，materializer在source lease仍存活时把每个完整已
验证`MachineBulkBufferWindowProfile`、owner root的policy-set digest和machine target slot对应的exact
initial Endpoint ObjectRef，按canonical `(owner root, profile key)`顺序移交Prepared journal；其整组digest
与control activation一起进入ledger。Ready预检按root复算canonical policy-set digest；提交后该journal是
唯一受信运行期profile所有者，materializer retirement擦除临时source副本。Ready前调用返回`WrongState`，
不能把role check、MM registry或调用者重呈示的profile当临时授权。

MemoryControl handle 不能经普通 meta Close/Restrict/Duplicate 操纵，也不能作为 IPC attachment
Move/Delegate/DelegateExact/Borrow。MM 退出走 `ProcessExitDeclare`；generation teardown/replacement由内核先使其
Revoking、拒绝新 mutation，再完成 layout/pager/device closure。M1 不支持原地 replacement。

v3 interface固定，直接取代v2；不保留v1/v2 decoder或operation-set alias。v3没有把ordinary
bulk变成ambient map能力，只增加一条由SYSTEM MM提交已经选定之provider projection的联合发布操作：

```text
InterfaceId              [0x534f_534d_454d_4354, 0x0000_0000_0000_0003]
InterfaceRevision        3
OperationSetId           0x534f_534d_4354_0003
rights                   Project=bit0, Cancel=bit1, Observe=bit2, Acknowledge=bit3,
                         PublishPinnedDmaWindow=bit4, PublishBulkBufferWindow=bit5
known-rights mask        0x0000_0000_0000_003f
```

所有 operation 使用 `a7=0 cap_invoke`、Blocking、inline=0、attachment=0、有限
BootMonotonic deadline；`a6` 必须是 immutable BufferHandle，descriptor words 按 little-endian u64
解释，reserved bits必须为零。`AddressSpaceId` 编码固定为 `low32=slot, high32=generation`，两者都由
kernel结合当前 active MemoryControl重新核对；它不是 capability。

SYSTEM MM 不得直接把 provider/driver 的 Buffer 用作 `a6`。它在自己的 resident private range 中编码
descriptor，再通过 `ProcessSelf::SnapshotControlBuffer` 取得 caller-local immutable Buffer；success
必须返回 exact Buffer type、exact requested byte count 与零保留结果字。每次 MemoryControl 返回后，
caller 以 canonical zero-deadline `Close(Buffer)` 释放该本地 entry。descriptor 的语义重放按下表中的
reservation identity 与字段判断，临时descriptor Buffer handle不进入幂等键，也不得缓存、转移或作为结果返回。
当前权威`mm-v4.1` SYSTEM MM的sealed root-package/BootGeneration契约是
`ProcessSelf=slot 0`、`BootMemoryHandoff=slot 1`、`MemoryControl=slot 2`、
`BootMonotonic Clock=slot 3`、`SystemMemory provider Endpoint=slot 4`，五者generation均为1；它们不是
所有Native进程共享的ABI槽位。Endpoint只授予Receive/WaitReceive，并由sealed policy把provider侧调用面
限制为SystemMemory revision 1的Reserve/Release/AcquirePinnedDmaWindow/AcquireBulkBufferWindow direct
Start。MM ReadyContract digest绑定这五个raw
handle和完整interface/operation-set/provider-rights/receive-window词汇；Ready前以Clock、ProcessSelf
Snapshot/Close和Endpoint短wait完成`RuntimeContract`预检，但不得调用仍为Prepared的MemoryControl。

| operation | id/right | descriptor words | success `a1..a3` |
|---|---|---|---|
| `ProjectDeviceLayoutReservation` | 1/bit0 | 5 words：AS identity、`VirtualLayoutReservationId`、GVA、length、flags(bit0=writable) | 全零 |
| `CancelUnconsumedDeviceLayoutReservation` | 2/bit1 | 2 words：AS identity、reservation | 全零 |
| `ObserveDeviceLayoutReservation` | 3/bit2 | 2 words：AS identity、reservation | `a1=phase`、`a2=attachment identity`、`a3=DeviceMappingId` |
| `AcknowledgeDeviceLayoutRelease` | 4/bit3 | 2 words：AS identity、reservation | 全零 |
| `PublishPinnedDmaWindow` | 5/bit4 | 4 words：target AS identity、target Process identity、request id、`DmaWindowProfileKey` | `a1=provider-local BufferHandle`、`a2=GVA`、`a3=length` |
| `PublishBulkBufferWindow` | 6/bit5 | 6 words：owner AS identity、owner Process identity、request id、`BulkBufferProfileKey`、provider `VirtualLayoutReservationId`、provider GVA | `a1=provider-local BufferHandle`、`a2=owner GVA`、`a3=length` |

reservation 使用既有 nonzero `slot:32 + generation:32` 编码。Project 的 GVA/length必须4KiB对齐、
checked range完整，flags除bit0外为零；一次 operation 的 schema units定义为`length/4KiB`，不得超过
handle grant ceiling。其余三项 units=1。Project 对相同 identity/range/perms幂等；同reservation但
任一字段不同返回`AlreadyCompleted`或`StalePermit`且零副作用。

Observe 的 phase 稳定值为 `DeviceReserved=1, Prepared=2, DeviceLive=3, DeviceClosing=4,
Released=5`。`a2` 在存在 attachment 时编码`low32=slot, high32=generation`，`a3`为非零 mapping id；
DeviceReserved/Released 的 `a2=a3=0`。ack 后对旧 exact reservation 的观察仍从 last-release tombstone
返回 Released；错误 AddressSpace或generation返回 stale。Observation只是恢复信息，不是 capability、
terminal receipt或新授权，也不返回GPA/HPA。

`PublishPinnedDmaWindow`的target Process identity同样使用`low32=slot, high32=generation`，request id和
profile key都必须非零。kernel不把这四个word当authority：它从Active MemoryControl在boot source释放前
封存的canonical profile journal按exact target root/profile定位唯一完整`ZeroedPrivate` mapping，并重查
该journal绑定的初始Device ObjectRef仍是target table中唯一含`BindDma`的Device，再核对target Process/AddressSpace/
StartFact、imported MappingRecord、全部resident page、本代唯一`DeviceGenerationOwner`及target Device。profile固定
page count、direction、`DriverPrivateBounce` kind、quota/charge、Buffer deadline/budget；payload不能覆盖。
operation units等于profile page count，handle grant必须在任何resident reservation、HiveBase pin或Buffer
slot effect前完成budget与MM HandleTable容量预检。

同一`(BootGeneration,target Process,request id,profile key)`必须exact-idempotent：已经Live时返回同一个
Buffer ObjectRef对应的同一个MM本地handle/GVA/length，字段漂移返回stale且零副作用；gateway结果不确定时
保留同一pin/resident/operation journal并由同一调用重试，不能另铸造object。重试不得再次retain/issue
provider handle，也不得用新的`now + deadline window`重建或延长grant；唯一source handle缺失、重复或
ceiling漂移都视为authority state损坏。成功handle属于MM的provider-side provisioning reference，具有
仅用于IPC DelegateExact的depth=1 `Buffer.BindDma` grant；MM不能读取window，也不能以自己的Process调用
Device BindDma。MM通过SystemMemory Reply把它DelegateExact给exact sender，result cancel/未Take只释放
本次reservation，不销毁该pin或MM reference。

`PublishBulkBufferWindow`同样不接受调用应用提供的地址。应用对SystemMemory只提交nonzero request id和
`BulkBufferProfileKey`；SYSTEM MM从sealed machine profile与active import registry解析owner mapping、
exact Endpoint client target slot及其唯一live provider Process/AddressSpace，在provider的LayoutWindow中随机选择
runtime GVA，并先在自己的`VirtualLayoutRegistry`中封存nonzero reservation。随后v3 operation把exact
owner identity、request/profile和MM已经选定的provider reservation/GVA送入kernel。provider Process、
AddressSpace、mapping长度、owner mapping、Endpoint generation、custody mode和Buffer rights全部由kernel
从profile/handle graph重新派生，descriptor不能覆盖；provider reservation只能选择同一派生AddressSpace，
且必须是页对齐、完整落在其LayoutWindow、与已发布mapping/guard不相交的新generation-local identity。
这里的client selector是sealed HandleTable target slot，不是InitialHandlePlan中的record ordinal；kernel必须
从该slot解析exact live Endpoint generation，稀疏handle plan不能改变这个含义。slot本身不是稳定对象身份：
owner Close后可在同slot装入另一Endpoint。因此materializer必须在initial producer gate把完整已验证
profile、root policy-set digest和exact initial Endpoint ObjectRef一并移交MemoryControl，MM Ready把整组
binding digest并入Active MemoryControl/ledger；op6要求
当前slot为`Occupied`、含Invoke right且ObjectRef与初始generation全等。仅slot相同、local handle generation
推进并不构成新的路由权威：若合法重装的仍是同一Endpoint ObjectRef且grant/live route继续有效可以接受；
换成另一Endpoint generation或route事实不一致则返回stale，不能以新Endpoint继续旧profile。

kernel在同一短生命事务中联合核对owner已驻留页、provider layout、InitialHandleTable中的exact Endpoint
client、双方Live StartFact、provider Published/Ready 与profile digest。普通 owner 在 Ready 前初始化，
并满足 StartAfter ancestry；当前批准的 SYSTEM Audit v2 仅在 collecting Ready 后取得其 Raw sink
window。此例外由 retained SYSTEM source 与 exact root role/index/EntryContract 判定，Raw slot 3
必须是原已批准 post-Ready sink edge；其他 owner、旧 Audit 与 NORMAL 不继承该阶段例外。
owner/provider stale、Unhealthy、termination 或尚未 Ready 的 provider 均拒绝。
随后只建立latent provider MappingRecord
reservation，并铸造绑定该Endpoint generation和`ReadBorrowed`或`WriteTransferred` mode的普通Buffer。
provider record的population是`CustodyLatent`，明确表示range已经进入runtime layout ledger但当前没有PTE；
它不能出现在InitialLayoutSeal。其MappingId固定为`VirtualLayoutReservationId.raw()`并位于`[2^32,u64::MAX]`，
普通/initial MappingId只允许`(0,2^32)`，从而无需第二个allocator且重放可精确重建identity。
provisioning不得提前安装provider PTE；真正的owner限权/provider PTE publication属于后续exact Endpoint
invocation的bulk custody事务，否则provider可绕过调用授权直接访问数据。
任一步失败都不能留下单边mapping reservation、Buffer、handle或custody事实。相同
`(BootGeneration,owner Process,request id,profile key)`只恢复首次的reservation/GVA/ObjectRef/grant；换
reservation、provider GVA、profile字段或owner identity必须stale且零副作用。SYSTEM MM对同一请求不得因
回复丢失重新选址，也不得滚动延长deadline/budget。成功返回的MM-local handle只是一份depth=1
provisioning reference；MM通过SystemMemory Reply执行`DelegateExact`，不能读取/写入数据或改造grant。

首次调用在任何mutation前还必须预检MM HandleTable与Buffer arena容量；提交顺序只允许invisible Buffer
reservation、latent projection、Buffer Live、MM-local handle四步。projection失败归还同一个不可见Buffer
generation。恢复以`(BootGeneration, owner Process generation, request id)`先定位唯一Buffer，再以当前profile、
exact Endpoint route、provider reservation/GVA和owner页集重建完整binding；只在它与首次binding、唯一
MM-local handle、absolute grant deadline/budget/depth全部相等时返回原success。profile key虽不在查找前缀中，
却是完整binding的一部分，换key必然stale；这种安排既捕获同request字段漂移，也不新增平行request ledger。

这条operation的存在不让kernel选择地址，也不让SYSTEM MM凭空指定provider。SYSTEM MM是placement policy
owner，kernel是PTE、resident identity、Endpoint binding与Buffer custody的最终机械执行者；只有二者的
联合结果才能进入MM的generation-local Reserved record。Device与bulk共用同一
`VirtualLayoutReservationId` namespace，但purpose不可互换：Device Observe/Cancel/Acknowledge必须拒绝bulk
reservation，bulk在M1没有公开release operation。MM必须把首次op6成功返回的local BufferHandle与首次
reservation/GVA一起保存；后续exact重放不得再次占HandleTable slot，也不得用另一个等价handle替代。
事实全等时才线性化。若sealed policy target projection尚未进入MM import registry，operation必须
`WrongState`/fail closed，不能从静态machine table或调用者payload补出第二条旁路。

kernel route 必须先解析 caller table 中 exact type20 object，再全等验证 current sealed caller、Live
StartFact、MM Process/LifecycleEpoch/AddressSpace、BootGeneration、MemoryControlEpoch 与 Active state，
最后才解析 target identity并进入 AddressSpace projection gate。payload 不能自报MM/root/workspace。
Project只保存MM已选择的虚拟区间并做机械overlap/guard/phase核对，不选择GVA、不发布PTE、不授权
MMIO；Device Map仍需独立DeviceHandle、driver binding与HiveBase aperture。完整状态机见
[`memory-service.md`](../../architecture/system-services/memory-service.md) 与
[`device-and-resource.md`](../../architecture/system-services/device-and-resource.md)。

#### C4 MemoryControl v4：匿名事务

C4 使用固定 InterfaceId `[0x534f_534d_454d_4354,4]`、revision `4`、
OperationSetId `0x534f_534d_4354_0004`、known rights `0x7f`。operation 1–6 的
描述符不变，新增 `TransactAnonymous=7/right bit6`。固定 C3 工件仍绑定完整 v3 元组；
wire parser 可读两种完整 intent，machine admission 按本代签名契约选择，拒绝交叉元组。
C4 MM initial grant revision 为 5，ProcessSelf snapshot ceiling 为 120 bytes，
MemoryControl 单次 page-count ceiling 为 `2^26`；这不是另一份内存 quota。
C4 MM Ready v7 绑定这些固定 ABI facts，匿名 SystemMemory client subset 仍未授予。

op7 沿用 Blocking、零 inline/attachment、有限 deadline 和 immutable Buffer 的机制，
描述符恰好为 15 个 little-endian u64：

```text
0       nonzero operation_id（MM 原 journal 单调编号）
1..3    Process identity、AddressSpace identity、VirtualLayoutReservationId
4       object slot low32 / generation high32
5       ordinary mapping_id low32；high32 必须零
6       mapping_epoch low32；action bits32..39；method bits40..47；高16位零
7..10   GVA、length bytes、base_page、page_count
11..14  完整 sealed import transfer digest [32 bytes]
```

action 为 Prepare=1、Commit=2、Abort=3、Observe=4；method 为 Reserve=1、Preserve=2、Decommit=3。
Reserve 要求 base_page=0 且 page_count=length/4096；Preserve 与 Decommit 要求非空子范围包含于
原 length。Decommit 的 Prepare 会锁定 exact range，拒绝范围内的 Materialize 及实际 owner
重叠的 source Release。数据区与两侧各 4KiB guard 必须完整落入 Sv39 用户窗口。所有动作的
operation units 均为 page_count。descriptor 不携带 physical workspace、security scope、
class、ChargeOwner 或 lifecycle epoch；这些事实从原 boot/gateway/lifecycle owner 派生。

成功的 `a1..a3` 为 operation_id、原目标 lifecycle_epoch、packed state word。word2 为：

```text
bits 0..7     state：Prepared=1、Committed=2、Aborted=3
bits 8..15    reserved，必须为零
bits 16..47   refunded_resident_pages:u32
bits 48..63   rejection:KernelStatus:u16
```

前两者要求非零 epoch 和 Success rejection；Aborted 必须有非 Success rejection，本地预检未产生 projection
时 epoch 为零。`refunded_resident_pages` 只允许在 Committed 中非零，表示该 Decommit
范围内实际成功 Install 且已完成关闭的 resident 页数；Prepare、Abort 以及没有实际退还页的
Committed 必须为零。此处
Success 表示得到合法 journal 观察，只有 Committed 才表示该事务已提交；尚未安装匿名 PTE。
Decommit Commit 必须先完成 local VS/fault/attachment/TLB close，再提交 HS；HS 确认
Committed 后由 kernel 原 journal 发布完成观察及实际 mapped refund。未知结果返回 WouldBlock，保留完整请求、占位和原提交意图，不能退款。
改变 action 之外任一字段均不能
复用同一 operation_id；终态不重新发送。首次确定未发送、明确拒绝，或 HS Prepare 的特定
容量拒绝证明原记录不存在时，内核先关闭重发再释放未提交占位；普通 Stale 不是该证明。
目标退出前尚未决定 Commit 的事务转向原 Abort；Commit 可能已发送后必须恢复同一 Commit，
退出不能改写它。H4 关闭证明、resident/fault 和 Native heap consumer 仍未由本操作提供。

**StartFact 的 InitialLayoutSealDigest canonical 字节格式**（当前实现阶段）：

```text
domain                         "ScriptOS InitialLayoutSeal v5\0"
seal_generation                u64 LE
launch_operation_id            u64 LE
assembly_revision_id           u64 LE
mapping_set_digest             [u8; 32]
initial_pager_mode             u8       # BootWired=0, ServicePager=1
if BootWired:
  boot_generation_id           u64 LE
  root_role_id                 u64 LE
if ServicePager:
  pager_address_space_slot       u32 LE
  pager_address_space_generation u32 LE
  pager_endpoint_type            u16 LE
  pager_endpoint_slot            u32 LE
  pager_endpoint_generation      u32 LE
  pager_process_type             u16 LE
  pager_process_slot             u32 LE
  pager_process_generation       u32 LE
  pager_epoch                    u32 LE
  fault_budget_per_thread        u32 LE
  fault_budget_per_address_space u32 LE
startup_abi_revision           u16 LE  # exact Startup ABI revision
startup_mapping_id             u64 LE  # v5 必须 nonzero
startup_data_offset            u32 LE
startup_data_bytes             u32 LE  # 128..=65536，完整位于 startup mapping
env_mapping_id                 u64 LE  # None = 0
boot_import_window_present     u8      # 0=None, 1=Some；仅SYSTEM MM允许Some
if boot_import_window_present == 1:
  boot_generation_id           u64 LE
  root_role_id                 u64 LE
  window_gva                   u64 LE
  exact_byte_count             u64 LE
  schema_revision              u32 LE
  source_lease_epoch           u64 LE
  source_seal_epoch            u64 LE
  transfer_digest              [u8; 32]
layout_window_start            u64 LE  # page-aligned inclusive start
layout_window_end              u64 LE  # page-aligned exclusive end；同一Sv39 canonical half
layout_generation              u32 LE
entropy_quality                u32 LE
```

它与 `MappingSetDigest` 分层，后者只提交按 MappingId 升序编码的 records。v5 直接取代
旧v2/v3/v4，不保留 decoder；StartupData mapping 必须是同代、RO+NX、content-sealed、
`FullyMapped`，可选 EnvBlock mapping 必须满足相同属性且与 StartupData mapping 不同。
非SYSTEM MM root的`boot_import_window_present`必须为0；SYSTEM MM的Some值必须与sealed RO+NX
transport PTE、source seal和shared v3 verifier所得transfer digest全等。所有初始mapping及guard必须完整
位于LayoutWindow，后续MemoryControl projection也不得越界。未来增加NativeLoadPlanDigest时
必须再次推进domain版本；BootWired分支不编码任何伪Pager Endpoint/Process。

**StartFact 的 InitialGrantDigest canonical 字节格式**（D113，审计 only——不成为
handle、不做运行时授权判断）：`InitialGrantDigest` = domain-separated
BLAKE3-256，输入为域分离串后按目标 slot 升序排列的每条 staged grant 记录：

```text
domain  = "ScriptOS InitialGrantDigest v1\0"                       # 31 bytes
per record（目标 local slot 升序；无 staging 时只哈希 domain）：
  target_slot            u64 LE     # 目标 InitialHandleTable 的 local slot
  target_generation      u32 LE     # 该目标槽在 staging 预留时的 generation
  object_slot            u32 LE     # 被引用内核对象的 arena slot
  object_type            u16 LE     # HandleType tag（shared::kernel_abi）
  object_generation      u32 LE     # 被引用内核对象的 generation
  rights                 u64 LE
  deadline_ticks         u64 LE
  deadline_clock_epoch   u32 LE
  operation_budget       u64 LE
  delegation_depth       u8
  revocation_authority   u64 LE
  revocation_epoch       u64 LE
  transfer_mode          u8
```

`target_generation` 与 `object_slot`/`object_generation` 使 digest 携带 exact 目标
槽与对象身份：不同对象槽（同 type/generation/grant）或同一槽不同 generation 产生
不同 digest。实现（`sos-kernel` 的 `InitialGrantDigest` 计算）必须与本节逐字节
一致。

meta `Close(StartPermit)`：Commit 前执行幂等 abort——InitialHandle Move source 恢复
exact raw slot/generation，Delegate reservation release，目标 slots 从未发布，Draft
Process 进入 `StartFailed -> Reclaiming`；Commit 后只释放 permit observation，不影响
Live Process。Commit/Abort 已清空 staging，解除 `CoordinatorPinned`，但不复活启动权。
StartPermit 的 Restrict/Duplicate 一律拒绝。通用 HandleTable/meta Close 同样必须
`OperationDenied`；只有 lifecycle-aware route 可先提交 abort/terminal 状态，再机械
释放 observation。对 BootServiceSet permit，“lifecycle-aware”还不充分：必须进入上述
generation composite，不能只把目标 Process 改成 StartFailed 而遗漏 ledger unhealthy、其余
permit Terminal readiness 与 producer rollback。

协调者进入 D90 时，内核必须在 freeze 前对其 HandleTable 内可见、已发布 reservation
和 Move escrow 中的 StartPermit 做有界闭包预检，并与 wait freeze/退出转换一次提交。
Prepared child permits 在 mutation 前全部证明属于该 exact coordinator 且可完整回滚；
提交时先 terminal abort，再把恢复出的 handle 纳入 TerminationFact snapshot。任一预检
失败时协调者仍为 Live、wait 与全部 child launch 逐字不变。最后一个 Prepared permit
observation 因 Close、未交付 Move 或 table teardown 消失也等价于 terminal abort；
object release hook 必须进入 lifecycle gate，不能静默丢弃。

这条 generic closure 只接受 assembler issuer。若 current sealed caller 是 BootRoot，ABI operation
number 不变，但 kernel router 必须改走 BootGeneration composite；generic D90 即使当前表里已经
没有 Prepared child 也必须 `OperationDenied`，不能以“现在碰巧无需清理”为由漏记 root death。
PM route 一次派生并预检全代未启动 root：Prepared child 的 BootStaged/Endpoint publication-
permit/machine-facet producer set 与 PM table pinned observation 必须全等，ordinary Prepared permit
不得混入。commit 先 terminal-abort 全部 child，再冻结 PM，最后由 ledger 以 PM TerminationFact
提交 `PmLost` 与 Terminal readiness。generation 已 Unhealthy 时不得覆盖原 first-failure，只追加
PM termination audit fact。该 composite 不增加新的 wire operation、BootControl handle 或 PM
自报 generation/root 列表。

已启动 non-PM BootRoot 的同一 operation由 ledger按 exact Process反查 root，并在 lifecycle D90
前重查 consumed start identity、ordinary child closure与 WaitCore。commit后首次死亡写
`RootLost`并发布未启动 permit Terminal；generation 已 Unhealthy时只追加 canonical per-root
TerminationFact，不覆盖 first-failure，也不重复 readiness。相同 ExitOperation/cause/actor/status
重试返回同一事实，任一字段漂移为 AlreadyCompleted。root live attachment的 typed reclaim仍归
D90后续阶段，不能因 generation已记 RootLost就报告资源回收成功。

在 production IPC composite 尚未提供该 release hook 的当前阶段，Invoke request/
result attachment 必须以 `OperationDenied` 拒绝 StartPermit；仅 lifecycle-owned
InitialHandle transaction 可以执行终态前的线性 Move。

### 4.4 EntryContract v1.1 与 StartupData v2

首次 VU entry 使用唯一寄存器契约；它不是普通函数调用，也没有旧 CRT 分支：

| register | 初值 |
|---|---|
| `sepc` | 已验证 EntryMapping + EntryOffset |
| `sp` | 已 seal、16-byte aligned 的 InitialSp |
| `tp` | TLS thread pointer；无 TLS 为 0 |
| `a0` | StartupData 起始 VA |
| `a1` | StartupData exact canonical byte length |
| `a2` | low 32 = Startup ABI revision 2；high 32 = 0 |
| `a3..a7`、`ra`、其余 GPR | 0 |

`_start` 必须使用 PC-relative 序列自行建立 `gp`，系统不注入 linker global pointer。
StartupData 在首次 entry 前必须完整 resident、RO+NX、content-sealed，并由
InitialLayoutSeal v5 绑定 exact mapping/range/revision；EnvBlock 是另一块 RO+NX sealed
mapping。任何保留寄存器获得语义都必须提升 Startup ABI revision，不能用旧二进制探测。

StartupData v2 是 little-endian、4KiB-aligned mapping 中的 canonical byte sequence；总长度
`128..=65536` bytes。不保留 revision 1 decoder。header 后紧接 `argv_count` 个 8-byte
`(offset:u32,length:u32)` record，随后是无间隙 argv payload、可选 action-display payload，
以及可选 typed BootRoot provisioning 尾区。最多 256 个 argv，每项最多 4096 bytes；argv
和 display 必须是无 NUL 的 UTF-8。所有 offset 相对 StartupData 起点：

| offset | bytes | field | v2 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSSTRT1` |
| 8 | 2 | revision | `2` |
| 10 | 2 | header_bytes | `128` |
| 12 | 4 | flags | exact-one：bit0 `NoEnvironment` 或 bit1 `EnvironmentPresent` |
| 16 | 4 | total_bytes | 等于 `a1` 和 exact byte sequence length |
| 20 | 4 | argv_count | `0..=256` |
| 24 | 2 | argv_record_bytes | `8` |
| 26 | 2 | reserved | 0 |
| 28 | 4 | argv_records_offset | `128` |
| 32 | 4 | argv_payload_offset | `128 + argv_count*8` |
| 36 | 4 | argv_payload_bytes | records 指向的无间隙 payload 总长 |
| 40 | 16 | EntryContractId | nonzero 128-bit identifier；不是 capability |
| 56 | 8 | env_va | NoEnvironment 时 0；否则 4KiB aligned、nonzero |
| 64 | 4 | env_bytes | NoEnvironment 时 0；否则 `1..=256KiB` |
| 68 | 2 | env_abi_revision | NoEnvironment 时 0；否则 nonzero |
| 70 | 2 | reserved | 0 |
| 72 | 8 | env_revision | NoEnvironment 时 0；否则 nonzero |
| 80 | 32 | env_view_digest | NoEnvironment 时全 0；否则 nonzero |
| 112 | 4 | action_display_offset | 无 display 时 0；否则恰等于 argv payload end |
| 116 | 4 | action_display_bytes | 0 或延伸到 provisioning 起点（缺席时为 total_bytes）的 exact UTF-8 |
| 120 | 4 | provisioning_kind | `0` 缺席；`1` Package；`2` assembler；其它拒绝 |
| 124 | 2 | provisioning_offset | 缺席时 0；否则恰等于 argv/display 终点且 `>= 128` |
| 126 | 2 | provisioning_bytes | 缺席时 0；否则延伸到 total_bytes 的 typed 尾区长度 |

缺席 provisioning 要求 kind/offset/length 全 0，且 argv/display 终点等于 total_bytes。
Package 尾区 = 104-byte CatalogBinding ‖ provenance-trust preimage（LE epoch:u64、
count:u32、reserved:u32=0，随后 1..=8 组严格递增的 key-id/public-key，每组 64 bytes）。
assembler 尾区 = 104-byte CatalogBinding；Identity 所需 `expected_store` 取
`binding.store_id`，不另设第二个 store 字段。generic parser 只检查字节与长度公式，
不能由“有此字段”推导 BootRoot 权威。Package/assembler Entry 在核对自身
EntryContractId 后再取 typed view；其它 root 必须明确缺席。C4 SYSTEM root 仍要求
`argv_count=0` 与 `NoEnvironment`。selector 不得编入 ELF，也不得混入
PackageRevision、Ready digest 或 execution context。

保留位、padding、未知 flag、未知 kind 和 payload gap 一律拒绝。`NoEnvironment` 要求所有 env 字段为
零；`EnvironmentPresent` 要求它们全部良构，且 semantic producer 在 seal 前核对引用与
exact EnvBlock mapping。StartCommit 不解析任意用户地址：它只重验已经由 semantic gate、
sealed image content 和 InitialLayoutSeal 共同固定的 mapping/range/revision/PTE 事实。
BootServiceSet 的 semantic gate 还必须把解析后的 exact EntryContractId 交给
BootRootPolicy 审批；“格式合法且 nonzero”不等于 machine policy 允许该 root 使用它。

workspace env 不由 caller/assembler 拼成字符串表。assembler 提交 exact EnvViewHandle，
Workspace Environment Service 生成 canonical immutable EnvBlock，SYSTEM MM 映射进 Startup
Arena。libOS 的 `getenv()` 直接读该 mapping；EnvBlock 的内部 map encoding 由 ENV-1 的同一
生成源固定。env、argv、EntryContractId 和显示字段都不能提供 capability、身份、cwd、
namespace、stdio 或 secret。

初始 handles 只存在于目标 Process 的唯一 HandleTable，不增加 `InitialHandleVector`。
fresh table 的空槽 generation 从 1 开始；EntryContract 静态固定每个必需
`(target_slot, HandleType/interface)`，因此首次成功发布后的 raw handle 可由 slot/type/generation
机械形成。staging 失败不得推进目标 generation；猜中 raw 数值不产生 object reference，后续
close/reuse 仍按正常 generation 规则。任何初始 handle 只在同一 StartCommit 线性化点可见。

ordinary EntryContract 的完整结构由 [EntryContract v1](../../../openspec/changes/poc-to-target-cutover/entry-contract-design.md)
和 `shared::entry_contract` 固定：槽位声明、Endpoint 完整接口身份及环境键 allowlist。
16-byte ID 只是契约名；包内明确对象引用、完整描述 hash 和 Assembly 初始授权仍须联合
核对。codec 通过或 Startup header 的 ID/环境模式匹配，都不表示 initial CAP 已获授权；
这份普通进程描述也不替代 BootRootPolicy。

## 5. `wait_control`

### 5.1 寄存器和控制字

| register | request |
|---|---|
| `a0` | `WaitControlWord` |
| `a1` | absolute deadline ticks |
| `a2` | low 32: ClockEpoch；high 32: reserved=0 |
| `a3..a5` | operation-specific scalar，见下表 |
| `a6` | wait spec 数组的 `BufferHandle`；不需要时 raw 0 |
| `a7` | `1` |

`WaitControlWord`：bits 0..7 是 operation，8..15 是 spec count，16..31 flags=0，
32..63 reserved=0。operation 为 WaitMany=0、AtomicWait=1、AtomicWakeOne=2、
AtomicWakeN=3、WaitOne=4。最大 spec count 是 16。

| operation | spec count | `a3` | `a4` | `a5` | `a6` |
|---|---:|---|---|---|---|
| WaitMany | 0..16 | 0 | 0 | 0 | contiguous `WaitSpec[]`；count=0 时 raw 0 |
| AtomicWait | 0 | current local VA | expected value | width=4 或 8 | raw 0 |
| AtomicWakeOne | 0 | current local VA | 0 | width=4 或 8 | raw 0 |
| AtomicWakeN | 0 | current local VA | maximum wake count | width=4 或 8 | raw 0 |
| WaitOne | 0 | target `RawHandle` | low 32 = interests，high 32 = 0 | expected readiness sequence | raw 0 |

`WaitOne` 是单个 typed handle 的 canonical inline fast path；它不是第二套 wait
状态机。内核将其投影为 `user_key=0`、`spec_index=0` 的单项 `WaitSpec`，然后与
`WaitMany` 共用完全相同的 source resolve、第一次 poll、registration 预留、第二次
poll、deadline 与 terminal-CAS。`interests=0`、非法 target、非零 spec count、
`a4` 高 32 位或非零 `a6` 都必须在任何 registration 之前拒绝。

ABI 的 local VA 仅用于受限操作：AtomicWait/Wake 立即解析稳定同步对象身份；
ProcessSelf control snapshot、Receive/TakeResult 和 AuditStream Drain 在当前 AddressSpace 做有界、fault-safe copy，
地址不成为跨 Process authority。
AtomicWait/Wake 路径必须在当前
AddressSpace 中解析为 `MemoryObjectId + ObjectGeneration + ByteOffset +
SyncEpoch + MappingEpoch`，校验对齐、width、mapping right 和对象同步属性；VA
不保存为 wait key，也不能跨 Process 传递。unmap/CoW/revoke 后旧 key 的 wake 不
得命中新 mapping。

`WaitSpec` 固定 32 bytes：target RawHandle、interests u32、flags u32=0、expected
u64、user_key u64。BufferHandle 至少覆盖 `count * 32` bytes，kernel 只读取这个
有界前缀。count=0 表示 sleep-until deadline，不创建另一个 timer/sleep 对象。

`StartPermit` 的 v9 interest mask 只有 bit0 `CommitEligible` 和 bit1 `Terminal`。前者表示
BootGeneration ledger 中该 root 的 exact direct StartAfter mask 已全部 Ready；后者表示
permit 已 Commit/Abort，或 generation 已 Unhealthy。其它 bit 必须在任何 registration
之前返回 `InvalidDescriptor`。StartPermit 保持 rights=0：它是不可分割、不可委托的
线性观察，对其等待是持有该 exact observation 的内在操作，不增加可单独传递的
Wait right。`WaitSourceId` 始终是内核机制身份，不出现在 HandleTable/StartupData/receipt。
PM 通过普通 WaitMany 等待它，不存在 BootGeneration 专用 wait call。

WaitMany 成功时 `a1=user_key`、`a2=observed readiness sequence`，`a3.low32=spec index`、
`a3.high32=observed readiness level`。WaitOne 成功时 `a1=0`、`a2=observed readiness
sequence`、`a3.low32=0`、`a3.high32=observed readiness level`。level 与 sequence 必须来自
同一次 source snapshot；它是可立即变化的观察，不是 operation authority。sequence change
允许产生 readiness=0 的 spurious success，调用方必须携带新 sequence 重试；非零 level 也只能
用于选择下一次 typed operation，该 operation 仍自行重查 authority/state。

返回 level 是 wait API 可用性的必要部分：一个 interest mask 可以包含多个 bit，若只返回 sequence，
调用方无法区分哪个 predicate 成立，只能用有副作用 operation 猜状态或再阻塞一次。ABI v5 尚未
激活，因此本 schema 直接取代此前文档中的 zero/high-reserved 结果，不保留旧 decoder。对
StartPermit，level 只能包含 `CommitEligible|Terminal`；runtime typed result 拒绝未知 bit、非零
WaitOne spec index 或 dirty user key。Terminal 与 CommitEligible 若同时可见，协调者必须优先按
Terminal 处理，不能尝试复活/重复提交。
AtomicWait 被唤醒时 `a1..a3=0`；允许 spurious wake，调用方必须重读值。deadline、
cancel、revoke、provider death 和 readiness 以同一 WaitId terminal CAS 竞争，
失败状态的 `a1..a3` 仍全部为零。

## 6. `current_execution`

`a0` 是 operation，`a7=2`。其余寄存器按 operation 使用：

| operation | `a0` | `a1..a6` |
|---|---:|---|
| Yield | 0 | 全 0 |
| ThreadExit | 1 | `a1=application status u32`，其余 0 |
| ProcessExitDeclare | 2 | `a1=application status u32`，`a2=requested reason u32`，其余 0 |
| BootRootReady | 3 | `a1..a4=ready_contract_digest[0..32]` 按四个 little-endian u64 传输，`a5..a6=0` |
| BootRootReadyFailed | 4 | 普通root：`a1.low32=application status u32`,`a1.high32=0`；首次Ready前exact MM：`a1.low32=KernelStatus u32`,`a1.high32=MmInitializationFailureStage u32`；`a2..a5=failure_digest[0..32]`按四个little-endian u64传输，`a6=0` |
| BootInstallFaultReplyKey | 5 | `a1=source`，当前进程的 32-byte SystemSecret 输入地址；`a2..a6=0` |

除上述MM-specialized failure report外，status/reason的高32必须为0。Ready/ReadyFailed digest必须
非零；MM failure digest必须域分离绑定exact stage/status与有界detail digest，不能用opaque digest代替
结构化stage/status。MM v3 stage值固定为：

| value | stage |
|---:|---|
| 1 | `EntryContract` |
| 2 | `ImportWindowDescribe` |
| 3 | `ImportWindowVerify` |
| 4 | `CandidateRegistryBuild` |
| 5 | `RuntimeContract`（Clock、ProcessSelf control snapshot 与 SystemMemory provider Endpoint 的 pre-Ready 句柄/操作预检） |
| 6 | `ReadyPrepare` |

stage 0与其它值保留并拒绝；MM status也必须是已定义且非`Success`的`KernelStatus`。Ready可能已经提交后的boundary failure只能走`ProcessExitDeclare`，不得再报告
pending。digest 与失败 status/stage 是调用方
能提供的唯一接口状态载荷。generation、root index/role、Process/Thread、AddressSpace、lifecycle epoch、
InitialLayoutSeal digest 与 StartCommit sequence 全部必须由内核从当前 Live Process 的
exact `StartFact` 派生并与 BootGeneration ledger 全等核对；调用方不得提交或序列化
Ready receipt。SYSTEM MM 仍使用同一个 `BootRootReady` wire operation，但 production router 必须先按
kernel-sealed root identity 把它送入专用 MM composite；ordinary Ready helper 对 MM 必须返回
`OperationDenied`。只有 registry staging 已验证、materializer retirement 与 `BootMemoryHandoff`
consume 的联合线性化点可以发布 MM Ready，不能让同一请求回落到普通 helper。
完全相同的 digest 重试返回已提交结果；不同 digest 不得覆盖已有 Ready fact。

`BootRootReadyFailed` 必须先按 kernel-sealed root identity 分流。对普通 post-MM root，kernel 从
current Live `StartFact` 派生 exact root，固定 actor=`ProcessSelf`、cause=
`InitializationFailed`，在同一 gate 先完成 D90 freeze/TerminationFact，再记录
`RootReadyFailed`并 terminalize 尚未启动 permits。已经 Ready 的 root 必须拒绝失败声明。
完全相同的 `(status,failure_digest)` 重试返回原事实，任一字段漂移返回
`AlreadyCompleted/InvalidFailureFact`。PM 只能进入仍持有 pre-MM registry 的
materializer-aware composite：原子 sweep 未启动 child（包括退回 Prepared BootMemoryHandoff）、
提交 PM D90/RootReadyFailed，并把 materializer 留在可恢复的物理清理状态。

对首次 Ready 前的 SYSTEM MM，同一个 operation 是 nonterminal initialization-attempt report。kernel
仍派生 exact MM/StartFact/handoff身份，但只在当前 root ledger slot 更新 latest
`(stage,status,failure_digest,observed_at,first/last observation,retry_count)`；相同连续报告幂等合并，不同报告
替换 latest diagnosis。generation 保持 `StartedNotReady/MMInitializationPending`，MM Process、Armed
handoff、temporary import window、materializer registry、provider Endpoint 与其余 StartPermit 均不
改变；不得产生 D90/TerminationFact、handoff `Failed`、`RootReadyFailed/Unhealthy`或Terminal
readiness。Candidate 尚未封存时，MM 可以清理不完整前缀并按有界预算/退避重建；Candidate 封存后只
允许保留同一 Candidate 和 ready-contract digest 等值重试，不得依据普通错误重读可能已经永久关闭的
window。已Ready的MM必须拒绝该报告。
外部 ABI 不增加 retry handle、attempt id或cleanup receipt。专用 route 未完整接线时必须返回
`OperationDenied`，不能降级进入 ordinary service helper。production boot router
尚未接线时，该 operation 与 BootRootReady 一样无副作用返回 `UnsupportedOperation`。

Yield 可以在没有其他 Ready Thread 时立即成功返回。ThreadExit 和
ProcessExitDeclare 一旦接受就不返回；后者只做 D90 freeze commit、停止全部
Thread 并发布可信 TerminationFact，不等待 PM 批准，也不在 trap 中释放页表、
endpoint 或 Process slot。最终 Thread 的 `1 -> 0` 转换使用同一条 process
termination 路径。

调用方 status/reason 只是应用声明。硬件故障、controller kill、完整性破坏等
system cause 由内核当前路径盖章，不能通过 `a2` 伪造。若退出专用 reserve 损坏，
Process 保持 Frozen/ExitPending 并升级 workspace generation unhealthy，绝不能
返回用户态继续运行或只回收一半资源。

### 6.1 一次性 FaultReply 密钥装载

`BootInstallFaultReplyKey` 仅允许当前 Active BootGeneration 已 Ready 的 exact SYSTEM
Entropy root。内核从当前 Running Thread、Live StartFact、原 root receipt/started/ready journal
重查 generation、role、process、thread、AddressSpace、lifecycle epoch、launch、layout、context
与 start sequence。payload 不携带这些身份，也没有 target、length、quality 或随机字节。

`source` 非零、`source + 32` 不溢出，整个 Sv39 canonical range 必须命中当前私有
SystemSecret RW/NX resident mapping；跨页逐页核对。它是本次 trap 内同步读取的本地地址，
不创建 Buffer、handle、pin 或可转移 authority。内核在第一次 user read 前拒绝非 Entropy、
pre-Ready、stale、Unhealthy 和已 Armed 请求。uaccess fault 返回 `InvalidUserBuffer`，不触发 pager。

成功返回 `Success,0,0,0` 并将原 FaultDispatchAuthority 一次性从 Unarmed 推进 Armed；
全零输入返回 `InvalidDescriptor` 且保持 Unarmed；重复装载返回 `AlreadyCompleted`，不读 source。
服务和内核在返回/失败前清除各自的显式临时密钥缓冲区。服务只在同一生产 DRBG 的 CryptoReady
状态生成专用 domain 输出，提交失败后终止而不自动重试；没有新输出时的 reseed 继续原恢复流。
该操作不提供通用随机接口，BootRootReady 本身不证明 CryptoReady。细节见 D130-G 与
[`time-and-entropy.md`](../../architecture/kernel/time-and-entropy.md)。

### 6.2 ABI9 SYSTEM MM fault IPC

ABI9 将 page fault 的接收与回复固定为 SYSTEM MM 的 canonical Endpoint intrinsic。数值
`FaultReceive = 0xffff_ff10`、`FaultReply = 0xffff_ff11` 属于 Endpoint 的内在操作，不能
进入 provider operation namespace；只有当前 canonical Ready MM、并且 route/epoch 已由内核
绑定的 provider capability 才能使用。对应共享 codec 是
`crates/shared/src/fault_ipc.rs`；它只解析有界事实与 typed request，不把 opaque reply
capability 解释成普通 `ReplyHandle` 或独立授权。

两种调用均以 canonical MM Endpoint 为 `target`，attachment_count=0，deadline=(0,0)。
FaultReceive 使用 `Receive` mode、inline_count=2、inline=[local_va,192]、descriptor=INVALID；
FaultReply 使用 `Blocking` mode、inline_count=0、inline=[0,0]，descriptor 为 current-MM
持有的不可变 Control Buffer，必须有 Read 权限且精确长 48 bytes。

FaultReceive 的 copyout 是固定 **192 bytes** 的 `ReceivedFaultEnvelope`。其中 reply
capability 是固定 **24 bytes** 的 opaque MAC 表示，必须原样交付并由内核根据 live fault
槽、generation、route 和 epoch 重新验证。接收时先把 envelope body 写入当前 MM 的精确
copyout window，最后才发布 envelope revision；任何 copyout 或 revision 失败都不得把 fault
记录标记为 delivered，也不得消费 pending FaultWait。成功返回固定为
`[status=0, bytes=192, 0, 0]`。

Envelope 各整数均为 little-endian，布局如下；身份对均为 slot:u32 + generation:u32，
generation 非零，不能当作 RawHandle 使用。

| offset | bytes | 内容 |
| ---: | ---: | --- |
| 0 | 4 | revision=1 |
| 4 | 4 | total_bytes=192 |
| 8 | 1 | access：Execute=0、Read=1、Write=2 |
| 9 | 1 | kind：NotPresent=0、CowWrite=1、Permission=2、Tracking=3 |
| 10 | 6 | 必须为零 |
| 16 | 8 | FaultId 身份对 |
| 24 | 8 | Process 身份对 |
| 32 | 8 | LifecycleEpoch，非零 |
| 40 | 8 | Thread 身份对 |
| 48 | 8 | AddressSpace 身份对 |
| 56 | 4 | PagerEpoch，非零 |
| 60 | 4 | kernel view MappingEpoch，非零 |
| 64 | 8 | MappingId，非零 |
| 72 | 8 | FaultPageGva，4KiB 对齐且小于 2^38 |
| 80 | 8 | 原 InstructionPc，允许 0，不推进到下一条指令 |
| 88 | 40 | Origin owner |
| 128 | 40 | ChargeOwner |
| 168 | 24 | opaque FaultReply capability |

40-byte owner 的 offset 0 是 subject_kind:u32（User=0、BootRoot=1），offset 4..8
必须为零；offset 8、16、24、32 分别为 subject_id、subject_generation、workspace、
package_instance:u64。id/workspace/package 非零；User generation=0，BootRoot generation
非零。reply 的前 8 bytes 是同一 FaultId 身份对，后 16 bytes 是不透明 MAC。

FaultReply 从不可变的 current-MM Buffer snapshot 读取固定 **48 bytes** 的
`FaultReplyRequest`（六个 `u64` words）。descriptor 只包含 opaque reply capability、
expected mapping epoch 和 action；MM 不从 descriptor 选择 operation、resident 或 GPA，
kernel 只接受与当前 fault 记录完全匹配的 generation/epoch/page authorization。Reply
成功返回固定为 `[status=0, outcome, detail, 0]`：`outcome=1` 表示
`InstallAnonymous`、`2` 表示 `Reject`、`3` 表示 `Fail`、`4` 表示 `Cancel`；只有
`Fail` 使用 `detail=1`（BackingUnavailable）或 `2`（IntegrityViolation），其它 outcome
的 `detail` 必须为 0。除此之外不增加 success-ack numeric variant；重复 terminal 请求
仍返回 `AlreadyCompleted`，不得再次安装、唤醒或记账。

六个 descriptor words 的布局固定为：word0 低 32 位 revision=1、高 32 位 action
（InstallAnonymous=1、Reject=2、Fail=3、Cancel=4）；word1..3 为原 24-byte capability；
word4 低 32 位为非零 expected kernel view epoch、高 32 位为上述 detail；word5 必须为零。
MM layout generation 与 kernel view epoch 独立，不能把两者进行数值比较或转换。

Fault readiness 使用 Endpoint readiness 的第二个语义位：ordinary request available
保留 FIFO 位（`1 << 0`），fault available 使用 fault 位（`1 << 1`）。两者互不覆盖；
fault 位只能从尚未 delivered 且可交付的 live fault 记录派生，并与同一 WaitCore gate
一起预检、发布和唤醒。不能用普通 Invocation readiness、独立 WaitId 或 scheduler fault
queue 代替该来源。

Reply action 的 wire 语义固定如下：

- `InstallAnonymous`：MM registry 必须证明 exact committed Preserve；kernel 依据原
  journal 消费 Resident/VM 留位，联合提交 PTE、attachment、fence、FaultWait terminal
  与 Thread Ready，成功后 faulting PC 才能重执行。
- `Reject`：以 generation-aware 当前 fault terminal 记录拒绝原因，保持资源归属和 D90
  回收语义，不重新投递同一 fault。
- `Fail`：记录有界 backing/integrity failure 并推进 fault terminal；不得伪造安装成功、
  退款或进入无界重试。
- `Cancel`：由当前绑定 authority 在 D90 freeze 后消费该 fault，推进 cancelled terminal；
  不恢复原 PC，不把 Cancelled 记为 Installed。

终态路径按 fault target 的 root 身份分流。ordinary target 的 terminal reply 必须先完成
对应 D90 freeze/commit；该 root loss 会把 BootGeneration 标记为 `Unhealthy`，之后只允许
SYSTEM MM 的 terminal-only route 完成当前 fault reply，ordinary target 不得恢复到用户态。
PM target 提交 `PmTerminalOnly` 整代屏障，先冻结 PM 并终结其 fault，再把当前 MM 的
AddressSpace 切换到原 kernel idle；MM 的原 Thread 记录保留供整代 D90 冻结。该路径不再
返回任何用户态，也不以单个 fault 的成功 ack 代替整代屏障。
MM target 不能通过此 fault reply 路径自我处理；MM 只保留既有 terminal-only route。

C3、C4 MM 均等待两个 readiness 位并消费 fault。C3 的 fault 决策固定为 Reject；只有
C4 的 exact committed anonymous Preserve 可选择 InstallAnonymous。此运输通道不开放
新的匿名 client grant。

未定义的 action、descriptor tail、revision 或 reserved bits 必须 fail closed。intrinsic
只提供上述收发与线性化语义，不替代匿名 client 准入、完整回收或整代资源门。

## 7. KernelStatus

v9 的稳定值如下：

| value | status | boundary |
|---:|---|---|
| 0 | Success | transport/mechanism 成功；之后才解释 provider result |
| 1 | UnknownKernelCall | `a7` 未定义，无副作用 |
| 2 | InvalidHandle | raw 编码或 local slot 无效 |
| 3 | StaleHandle | generation/object epoch 已失效 |
| 4 | WrongHandleType | target/attachment type 不满足 schema |
| 5 | UnsupportedOperation | target 不支持 OperationId/mode |
| 6 | AbiRevisionMismatch | descriptor/operation revision 不匹配 |
| 7 | OperationDenied | rights、grant 或固定策略检查拒绝 |
| 8 | DeadlineExceeded | absolute deadline 已到或在提交竞争中获胜 |
| 9 | Cancelled | cancel terminal cause 获胜 |
| 10 | WouldBlock | 仅 schema 明确允许的非阻塞路径 |
| 11 | InvalidDescriptor | count/offset/alignment/reserved/overlap 错误 |
| 12 | InvalidUserBuffer | fault-safe uaccess 无法完成 |
| 13 | HandleTableFull | 目标 table slot 无法预留 |
| 14 | ResourceExhausted | 有界 pool/budget/reclaim 后仍不足 |
| 15 | ProcessExiting | D90 freeze 已阻止新工作 |
| 16 | ProviderDead | exact provider/endpoint epoch 已终止 |
| 17 | StalePermit | one-shot permit 的 generation/lifecycle 不再匹配 |
| 18 | AlreadyCompleted | permit/reply/invocation 已提交终态 |
| 19 | ClockEpochMismatch | deadline 属于旧或错误 BootMonotonic epoch |
| 20 | AuditUnavailable | operation 要求的有界安全审计 capsule 无法在 effect 前预留 |
| 21 | ReentrantCall | child 目标 provider 已存在于仍 Pending 的 exact-generation ancestry |
| 22 | WrongState | typed object存在，但尚未到达该operation要求的authority phase；典型例子是Prepared MemoryControl在MM Ready前被调用 |

provider 的 `NotFound`、文件错误、包解析失败、terminal profile 错误等不加入这个
表。它们只在 KernelStatus=Success 后按 interface revision 的 reply schema 解释。
内核不维护 errno，也不把不同层级失败压成一个通用负数。

## 8. 实现和验证门

当前 Rust 定义已经锁定 enum 值、handle roundtrip、invalid bits、控制字 ceiling、
reserved bits 和 wire size；ABI v5 identity/wire hard-cut gate已经完成。完整D110/ABI-5任务仍保持
`ACTIVE`，因为production runtime尚未激活；以下各门同时记录已闭合的机制证据和仍由C3/C7承担的激活边界：

1. CORE-1 已完成先保存后使用、`sstatus`、integer-only FPU/vector policy、
   `sscratch` nested-trap 规则和真实 QEMU roundtrip；x1–x31 canary 已在既有
   yield/schedule 路径逐字验证，且用户 `sp=0x202` 不可被误用为 kernel stack。
   剩余门是把 TrapFrame offset 从“Rust 编译期布局断言 + 汇编字面 offset”收束为
   同一生成源，并补 kernel synchronous fault、多 Thread 和多 hart nested/抢占
   负向测试。
2. 新 dispatcher 对 0/1/2 逐类验证全部保留位，未知值无副作用返回；旧 0–12
   dispatcher 在 runtime cutover 中整体删除。
3. AUTH-1 第一纵切已经提供真实 per-Process generational handle table、
   Close/Restrict/Duplicate 机制和 request Borrow/Move/Delegate/DelegateExact 三阶段 reservation，并通过 host/
   cross/QEMU 回归；40-byte attachment、interface-scoped operation budget 和 exact
   32-byte GrantRestriction 已固定并进入 Rust layout/decoder test。formal mechanism
   dispatcher 已经通过 typed BufferHandle 的 rights/deadline/revocation 与 exact
   window 读取 restriction，并调用带 object retain/release hook 的 meta operation；
   InitialHandleTable staging 已支持长期 Move|Delegate、拒绝 Borrow，并证明 commit
   前撤销/过期不发布、abort 恢复 Move exact generation 且 release Delegate。剩余门是把该
   dispatcher 接入 production 0/1/2 trap、建立 production Process-table/object
   authority、让至少一个 typed target 走通，并用 LaunchAuthority/typed StartPermit
   原子绑定可信 ExecutionContext、目标 HandleTable、AddressSpace 与初始 Thread，
   以 StartFact digest 记录初始 grants，而不是依赖 PID、payload 身份或启动时
   GrantSnapshot 作为运行期授权。
4. WAIT-1 的独立机制首切片已经证明 registration 后二次检查、固定容量预留、
   generational source/WaitId、唯一 terminal transition、source death 与 freeze 不
   重复 enqueue；formal prepare 也已通过 BufferHandle exact window 读取显式小端
   `WaitSpec`，逐项验证 local typed target、grant deadline/revocation 和 interface
   Wait right/interest，全部成功前不挂 registration。WaitCore 也已要求 exact
   Thread generation 先 bind，Registering/Waiting 只能在 freeze terminal 后 unbind，
   槽复用后的旧 key 返回 StaleHandle。WaitCore 也已从同一 entry 汇总最早 absolute
   deadline，并区分 Registering 到期（只存结果）与 Waiting 到期（唯一 WakeBatch），
   混合 ClockEpoch 先终止旧 wait 再重编程。对应的 AUTH/descriptor/attachment、
   Invocation/WAIT、Endpoint lifecycle/queue 与 composite
   Invoke/Receive/Reply/TakeResult 机制均已进入 kernel release test gate；手册不固化
   易过时的测试数目。
   Invocation 已绑定 exact caller/provider/Endpoint generation+epoch/deadline，以唯一
   terminal transition 处理 reply/cancel/timeout/provider death，并证明 Close 最后一个
   用户 handle 不暗中 Cancel。Endpoint 也已有 Unpublished/Published/Dead、epoch、
   publication reference、有界 FIFO、Receive+WaitReceive 鉴权和 provider-death drain；
   composite slow path 已进一步实现 Endpoint grant/policy 校验、不可变 request、
   caller InvocationHandle、queue-owned reference、provider ReplyHandle、object-level
   one-shot Reply，以及 descriptor→request Move/Borrow/Delegate/DelegateExact→Receive delivery→
   Reply/Cancel/deadline/provider-death cleanup，以及 result Move/Delegate/DelegateExact attachment
   与一次性 TakeResult。PublicationPermit 已密封 provider/endpoint/publication fact。
   CallContext 已固定 root SealedCaller、content-addressed HandleTable snapshot、exact
   invocation grant digest、delegation chain digest、完整 sealed charge owner 与不随
   Invocation 槽复用的 audit trace。DelegatedCall 由 local ReplyHandle 的独立
   `REPLY_DELEGATE` right 证明 parent，继承 origin/trace/charge owner，收窄 deadline、depth
   和 BudgetSet，并对 siblings 累计预留；Send、过深链和 active provider cycle 在 effect 前
   拒绝。固定成本 kernel audit capsule 已在 effect 前预留，每一跳取得独立 AuditEventId 并在
   terminal 后按 event sequence 排空；尚缺 AUDIT-1 drain consumer/SYSTEM
   reserve/hash-chain/持久化。固定维度 BudgetSet、
   actual operation-units handle check 与 per-origin/provider-policy reservation ledger 已
   完成；尚缺 scheduler/MM/device 实际消费和 workspace 全局 resource authority 接线。
   0/1/2 production trap 已接线，但 Endpoint/Invocation/Reply composite arena 和
   immutable operation-policy registry 仍因 D114/C3 输入未就绪而 fail closed。production Thread
   也已经在 Ready publish 前 bind，并在
   queue/handle/address-space teardown 前 freeze/detach/unbind；当前 source/
   registration 容量保持 0，不把旧 PID IPC 或不可变控制 Buffer 伪装为 typed
   source。真实 Buffer arena 已证明 exact window、对象 generation、引用计数与
   revocation，并走通 meta dispatcher，但尚未由 production authority 铸造 handle。
   剩余门是把 waitable Endpoint/Invocation arenas 与真实 policy registry 接入
   production composite authority/`wait_control`，并证明恢复时 copyout、
   AtomicWait mapping epoch、production timer 编程/ready-empty WFI 与跨 hart
   deadline/freeze 竞争。
5. 目标 RISC-V no_std check、QEMU trap roundtrip、恶意 descriptor fuzz、寄存器
   preservation probe 和 fast/slow 等价测试全部留下可复现证据。

在这些门完成前，文档中的数值已经是实现输入，但不能声称系统已经运行 Native
ABI v5。这个区分是有意的：先把契约变成可测试对象，再让 runtime 一次性切换，
不制造长期兼容层。
