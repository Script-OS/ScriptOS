# Boot store 机器策略、control state 与受保护 I/O 权威（D123）

> 状态：**已确认**（2026-08-25）。线级格式见
> [`boot-slot-v1.1.md`](../interfaces/storage-formats/boot-slot-v1.1.md)，启动事务见
> [`startup-and-exit.md` §2.18.5](../architecture/execution/startup-and-exit.md#2185-bootgeneration-物化事务与-pm-first-线性化)，
> production boot block transport 见 [`D124`](D124-modern-virtio-boot-block.md)，
> machine-generation provisioning 与默认单 workspace 见
> [`D125`](D125-machine-generation-manifest.md)，
> 实施状态见 [`plan.md` 的 BOOT-1](../../openspec/changes/poc-to-target-cutover/plan.md)。

> M1 双 VM 的后继规格见 [boot source v2.0](../interfaces/storage-formats/m1-boot-source-v2.0.md)。
> 本文以下 v1 `CommitMaterialized` 与 source release/Frozen 联合提交只适用于单份
> SYSTEM bundle；后继 M1 仅在本 VM **成功 resident closure** 时联合关闭借用/aperture
> 并取得本地 Frozen 后交 PM。失败 rollback 只取得分型 Failed receipt 并清 ledger，
> 未借用的 normal 只可随整代失败作 unused abort；两者都不能伪造 Frozen。
> 父 immutable backing 要留到 normal 借用也关闭。SYSTEM PM 不等待父 backing 物理释放。

## D123：boot store 不是普通 block namespace

ScriptOS 的 raw store 可以同时承载 boot、SYSTEM metadata 与普通持久对象，但能够决定
machine generation 的字节必须位于用户不可见的 protected boot ranges。三项裁决如下。

1. HiveBase machine generation 内嵌一份 exact `BootMachinePolicy`。它绑定已发现 block
   resource 的 canonical resource digest、预期 logical block size、两个 control page、A/B
   slot range、trust roster、policy epoch、candidate attempt ceiling 与完整 policy digest。
   DTB 仍是硬件拓扑唯一来源，设备 config 仍是 block capacity/feature 唯一来源；policy
   只从这些已发现事实中选择一个 exact boot resource并收窄可访问范围。磁盘 superblock、
   slot header、扫描顺序和“第一个 block device”都不能选择设备、key 或扩大范围。

v1 boot adapter 只接受 512/1024/2048/4096-byte、2 的幂且能整除 control page 的 logical
block size；其他 geometry 必须由后续明确升级 policy/adapter profile，不能在运行时猜测换算。
2. boot-control v1 不是可变长日志，而是两个 4096-byte control page 交替保存完整状态。
   每次只覆盖较旧 page，写完整 page 后执行 durable flush；flush 成功是唯一提交点。恢复时
   只接受 canonical encoding、CRC32C、commit marker 与 policy digest 全部有效的 page，取
   唯一最高 `record_generation`。同 generation 不同内容、两页均坏、generation/attempt
   溢出都进入显式 recovery，不根据裸 slot sequence 猜测。
3. HiveBase 持有 protected boot-control authority。启动期 boot reader/control writer 只能
   访问 policy 中的 control/A/B ranges，只能写 boot-reserved buffer；selected source 在交给
   SoS 前必须停止 queue/DMA并形成只读、VU-invisible source lease。普通 block/VFS namespace
   永远排除全部 protected ranges。运行期 candidate install、last-good acceptance 或失败记录
   只能经窄化的 boot-control operation；若正式 driver 正持有设备，必须先完成 quiesce 与
   exact device-lease handback，再由同一 protected authority 执行，不能让 HiveBase 与 driver
   同时驱动一个 queue。该操作只走本决策定义的专用 boot-private handoff，不复用 device
   gateway，也不新增 Native ABI `HandleType`。

M1的普通空间投影固定为一个suffix，不把四段protected range原样交给driver。manifest取两页control
和A/B slot的最高end LBA，完整较低prefix（包含range之间的gap）统一计作SYSTEM reserved；live
VirtIO capacity必须严格大于这个起点。machine Device policy对`normal_block_start_lba`和
`logical_block_bytes`做digest绑定，内核在boot reservation释放前把这两个事实固化进live Device，
并只允许绑定driver以Device v1 `DescribeBlockNamespace`读取。driver对外LBA 0从该起点开始，容量是
live config capacity减起点。这里没有磁盘自报range、裸LBA授予或第二个volume对象；未来若需要多个
普通extent，应由明确的volume manager决策替换v1 suffix，不得静默扩展这条wire。

protected I/O 的最终 production owner 是一个 `PolicyBoundBootStoreIo`，它同时持有 exact admitted
machine policy 与唯一 D124 bootstrap adapter。reader 和 writer 不是两个 queue owner，也不能把
adapter 拆出后再由其它模块提交裸请求。底层 transport 的 raw `submit_read/write/flush` 只允许作为
模块私有机制；跨模块入口必须消费本节定义的 typed authorization。

## 状态与提交边界

control page 保存的是当前完整状态，而不是可独立重放的事件：

```text
BootControlState
├── record_generation + BootMachinePolicy digest/epoch
├── last_boot_attempt
├── LastGood?  = exact (slot, physical generation, sequence, bytes, digest)
├── Candidate? = exact identity + attempts_started
└── InFlight?  = exact boot_attempt + selected source + exact identity
```

选择固定为：分别严格认证 A/B；将 control state 中的 identity 与本次读取到的有效 slot
逐字段对账；未超预算的 valid Candidate 优先，否则选择 valid LastGood；无合法路径则
recovery。选择结果在对外产生 authenticity/source receipt 前，必须先把新的 boot attempt、
candidate attempt 和 exact InFlight 状态写入 inactive control page并 flush。断电留下的
InFlight 在下一次启动中按未完成 attempt 处理；旧启动的 acceptance receipt 不能关闭新
attempt。

一次 control 提交是短生命周期、非阻塞的持久事务，不是同步 trait 回调：

```text
PreparedBootAttempt
  -> WritePending(exact inactive page + request/queue epoch)
  -> FlushReady(exact WRITE completion retired)
  -> FlushPending(same queue, VIRTIO_BLK_T_FLUSH)
  -> DurableReceipt(write + flush + policy/page digest)
  -> BootControlAuthority committed
```

`PreparedBootAttempt` 私有绑定 base active page/generation、唯一 opposite target page、canonical
4096-byte full-state image、selected identity、exact resource与policy digest。authority 在发布
`WritePending` 前必须重查 base仍是当前 active；writer只能据此铸造
`AuthorizedBootControlWrite`，调用方不能传 target LBA或任意 bytes。WRITE completion只说明bounce
已经由设备消费，不能推进control authority；retire该completion后才能从它铸造一次性
`AuthorizedBootControlFlush`。同一queue的FLUSH exact completion产生的
`BootControlDurabilityReceipt`还要绑定write/flush request id、queue reservation epoch、base/target、
record generation与domain-separated full-page digest，authority全等核对后才更新内存state并返回
`CommittedBootAttempt`。

semantic commit transaction只记录上述阶段；descriptor/status/used-index仍只由D124唯一request
journal维护，不能再复制一套transport状态机。Pending由启动编排的deadline polling反复推进；事务
Drop、completion错配、IOERR、reset uncertainty或flush结果不确定均不得生成durability receipt。
在任何持久回执前authority保持旧state；一旦设备结果不再可证明，bootstrap owner与queue必须
fail-closed保留/隔离，后续只能按双页recovery判定磁盘事实，不能换bytes、换target或用测试/泛型IO
实现继续铸造生产提交。

Candidate 只有在 exact PM StartCommit、全部 required roots 的 Ready contract、persistent
store recovery 与 durable acceptance receipt 均完成后，才可原子提升为 LastGood并清除
Candidate/InFlight。失败只关闭同一 InFlight；candidate 的 attempt 已在启动前扣除，不得在
失败记录时重复计数。达到 ceiling 后只能回退仍然有效且 identity 不同的 LastGood；没有该
路径即 recovery。

CRC32C 与双页协议只防 torn write、随机损坏和正常写入路径的意外回退，不提供签名或硬件
anti-rollback。slot Ed25519 签名仍只证明 bundle 完整性；没有 platform monotonic counter 时，
离线回放整块 disk 仍超出 M1 保证。

## 设备所有权与内存边界

- `BootMachinePolicy` 的 resource selector 必须与 D121 inventory 中一个 exact block resource
  唯一匹配，再与设备报告的 capacity/logical block size 对账；零匹配、多匹配或任一 range
  越界/重叠都在任何 I/O 前失败。
- boot reader 使用独立、预留且有界的 queue/bounce/source storage。它不使用 D122 Native
  runtime heap，也不把 DMA/shared buffer 伪装成普通 anonymous heap page。
- protected reader 不接收裸 LBA、block count 或 caller 自报的 source 长度。它只消费
  `BootMachinePolicy` 与已认证/已提交的 attempt，因而只能生成两张 control page、两个 slot
  canonical header 和 durable InFlight 所选 payload 的 exact read plan。固定读取必须是完整
  4096 bytes；payload 按不超过 4096 bytes 的逻辑块对齐 transfer 读取，末块超出 signed
  `bundle_bytes` 的 tail 只能留在 private bounce/scratch，不能进入 source view。
- selected-source allocation 只能消费 `PreparedBootAttempt` 从已认证 header 长度铸造的一次性
  move-only permit；reservation authority 不提供 `prepare_source(usize)` 或其它裸长度入口。
  payload I/O 还必须持有 durable flush 后产生的 `CommittedBootAttempt`，故“认证 header 后预留
  容量”不等于“可以在 InFlight 前读取 payload”。
- authenticity receipt 只证明某次验证；source lease 继续绑定
  `(boot_attempt, physical_slot_generation, source_lease_epoch, bytes, digest)`。SoS 完成全部
  root 物化后，HiveBase 对 exact success/rollback key 幂等消费、停止 reader/DMA、scrub 或
  回收 source，再返回分型回执。
- `VerifiedBootSlot` 还必须绑定产生这次真实性事实的 exact boot-reservation epoch。seal 除了
  对账 length/digest/attempt，还要核对被 move 的 `BootSourceReservation` 正是该 epoch；禁止
  用 reservation A 验证后，把同长度但未验证的 reservation B 与真实性回执拼接。这里的内存
  reservation epoch 只防本次运行期 backing substitution，不替代持久的
  `source_lease_epoch = boot_attempt`。
- v1 每个已经 durable commit 的 `boot_attempt` 最多铸造一份 source lease，故固定
  `source_lease_epoch = boot_attempt`。它来自 HiveBase 双页 control authority而非 slot/disk
  payload，并随 attempt 跨掉电严格递增；同一 attempt 的 buffer 重读不得重铸 lease，确需
  重读必须先提交新的 attempt，不再额外维护一份来源不明的 persistent epoch ledger。
- source release 后 boot reader 的数据读取权永久关闭；后续正式 block driver 得到的是排除
  protected ranges 的 data-plane lease。罕见的 boot-control mutation 必须显式 quiesce并归还
  lease，完成后再重新授予，不能保留双 owner 或后台旁路。

## Raw-slot SoS kernel bootstrap

boot source 不能只保存 `BootServiceSet`。如果 SoS kernel 仍由 QEMU loader 或 HiveBase
machine image 中的一份隐式副本提供，那么 SoS 虽然可以验证用户态 root，却无法证明“当前
正在运行的 kernel”和同一个 signed generation 是一体的；更直接的问题是，SoS 尚未运行时
也没有主体可以解析 service root。因此 v1 raw bundle 全局必须恰好包含一组
`KernelBootstrapPlan + KernelImageBytes`，旧 bundle 缺少该组时直接拒绝，不新增 v2 fallback、
legacy parser 或 machine-image kernel 旁路。

`KernelImageBytes` 是 ScriptOS 工具链从 Native ELF 生成的 load-ready、position-independent
page template。ELF、section、symbol、SONAME 与依赖求解只存在于离线 builder；唯一保留的
kernel-internal `R_RISCV_RELATIVE`连续表已经由builder按D126验证并作为sealed image bytes交给
`_start`，HiveBase不解析或应用它。HiveBase也不把用户态 Native/WASM ABI 当成 kernel bootstrap ABI。
`KernelBootstrapPlan` 使用独立 `KernelBootstrapAbiRevision`，同时声明 exact kernel ABI、RV64
execution class、entry、stack、VS bootstrap page-table arena 和逐 mapping 的相对布局/W^X 约束。
全部 source-bearing kernel mapping、zero-private mapping、stack 与 VS page-table arena 都必须
由一个 canonical plan 完整覆盖；未引用 tail、非D126 canonical self-relative relocation、W+X、
segment alias、重叠或caller-selected address一律拒绝。

正式启动顺序固定为：

```text
authenticated raw slot + exact sealed source
  -> shared canonical bundle/kernel-plan parse
  -> BootMachinePolicy exact approval
  -> FrameLedger typed boot-workspace backing reservation
  -> copy/zero/verify/seal kernel mappings
  -> complete Sv39x4 G-stage root + VS-Bare entry/stack publication
  -> decision-hart-pinned SoS bootstrap execution
  -> SoS independently verifies the same source and BootServiceSet
  -> private Bind/materialize/source-close/Frozen
```

HiveBase 是 kernel resident backing、G-stage tables、entry/SP 和 stopped trap execution fact 的
唯一 bootstrap owner。D121 `FrameLedger` 仍是唯一 HPA 容量真值；实现可以在一个 exact
2MiB extent lease 内暴露有界 4KiB views，但不能形成通用第二 allocator。kernel resident、
G-stage tables、SoS bootstrap stack/VS page-table arena 必须分型记账，允许 GPA 连续而 HPA
extent 分散，不要求物理连续。旧 `alloc::pt_alloc`、固定 `KERNEL_GUEST_START`、legacy
`GuestContext`、`run_rotation` 和 QEMU loader 均不能成为 producer。

QEMU M1 loader policy v1通过D125唯一machine manifest把三组machine-approved guest-physical window固定为
`image=[0x4000_0000,0x6000_0000)`、`stack=[0x6000_0000,0x7000_0000)`、
`VS tables=[0x7000_0000,0x7800_0000)`；它们与 private source/control window 和普通 workspace
窗口分离并进入machine-policy digest。HiveBase与formal SoS都只能消费该typed profile，不能各自
手抄一份。group base只能由HiveBase placement stream在对应window内按plan最大alignment选择，
调用方与bundle都不能提供最终base。没有approved entropy时固定记录`DegradedNoEntropy`并采用
可复算的domain-separated stream，stack padding固定16；不能把bundle digest伪装成随机源。

M1 profile 的实现 ceiling 是 kernel resident 64个2MiB extent、stack 1个、VS bootstrap tables
2个、G-stage tables 1个；每个extent lease identity还包含class内`ordinal`，所以同一boot attempt
可以取得物理不相邻的多个exact extent而不放宽release匹配。ceiling是预发布capacity gate，不是
持久ABI；超过时在复制或页表发布前结构化失败。每个2MiB extent只暴露由plan/class/page-index
决定的4KiB view，未使用tail保持清零且仍由同一lease计费，禁止加入通用free-list。

materialization线性顺序固定为：完整source/kernel pair复核与placement/count preflight；一次性取得
全部四类extent；整extent清零；逐mapping copy/zero并回读形成**source-image content fact**；先写完整4KiB leaf与
中间表、最后发布Sv39x4 root entry；复核entry/SP/guard/private branch为空；最后才发布唯一
`KernelBootstrapReceipt/ExecutionRecord`。任一步在record发布前失败必须清零并归还全部exact lease；
record发布后的异常析构不能把仍可能被执行或翻译缓存引用的backing归还，只能隔离到整代失败回收。
private branch 的发布不能把上述失败规则拆开：`PreparedKernelExecution` 先保持可清零回收，只有
`PreparedKernelHandoff` 可以同时持有它和 live private aperture。该 composite owner 的失败析构
顺序固定为先撤销 aperture、再清零并归还 G-stage 与其他 extent；禁止把裸 table pointer 交给另一
owner 后独立释放 backing。inventory/source/control/receipt 全量预检成功后，才以不可失败提交把
两者转成 `BootPrivateHandoffOwner + KernelBootstrapExecutionRecord`。record 发布后同一 backing
改为 fail-closed quarantine 语义，不再回到 prepublication release 路径。

QEMU M1 的 SYSTEM boot workspace 使用 machine-local resource identity 的保留 slot 0、generation 1；
该 in-memory identity universe 每次 machine reboot 都重建，跨重启防重放由 machine policy、boot
attempt、source epoch、inventory/kernel receipts 完成，不能靠持久复用一个 workspace handle。
slot 0 永不分配给 normal workspace；默认唯一 normal workspace 由后续 assembler/workspace
authority 另行创建。这个内部 SYSTEM identity 既不计入用户可见 workspace 数量，也不表示 A/B 或
固定两个 normal workspace。SYSTEM workspace/vHart/VMID 是版本化 machine profile 的封闭事实；
raw-slot orchestrator 只提交 exact machine-policy digest 与 decision hart，不能由调用者传入另一
workspace identity。测试可以在 test generation 中建立 A/B workspace，但 production manifest、
bootstrap 状态机和 scheduler 均不得以两个 normal workspace 为前提。

SoS kernel 先以 VS Bare 进入；新的 formal entry 不重新使用 legacy 固定链接地址、内嵌 P1/P2
或 `copy_image`。HiveBase 只安装完整 G-stage execution root，SoS 随后从 plan 内独占、已清零的
`BootstrapPageTables` mapping 建立 bootstrap `satp`：kernel code/rodata/data/stack按 plan 权限映射，
source 固定 window 只以 `U=0` 挂入 bootstrap root。control 的三页固定 GPA 通过 D126 的
`0x7FE0_0000/+4096/+8192` supervisor alias 访问，并随唯一共享分支进入普通 root；原
source/control GPA 所在 private branch 不进入普通 AddressSpace，三页也不属于用户 layout。
由于v1 plan没有第二组virtual address，plan中的kernel映射以final GPA同值作为GVA；control alias
属于上述machine-private固定映射，不是plan扩展。kernel映射的恒等不
表示GPA=HPA，也不替代后续正式AddressSpace随机布局。
由于三组 placement base 只能由 HiveBase 选择，bootstrap ABI v1.1 以 `a1/a2/a3` 传入 exact
image/stack/VS-table group base，并以`a4=revision`、`a5..a7=0`保留未来扩展；这些值只来自live
execution record并进入receipt digest，不是bundle字段或authority。SoS必须在建立`vsatp`前结合signed
plan和当前PC/SP复核。
formal entry 和旧 `sos-kernel` regression binary 可以在 C7 前作为两个构建工件存在，但不能在
同一 release image、trap route 或 dispatcher 中出现 runtime switch；旧 binary 只由冻结 Git
回归 harness 使用并在 C7 原子删除。

formal entry工件由独立PIC custom target生成zero-based ET_DYN：入口先保存并核验D126机器状态，
再调用authority-free consumer、构建并提交bootstrap Sv39 root，最后发布kernel-private root fact。
完整production graph会产生Rust vtable与静态指针，因此kernel-only入口允许一张由签名image覆盖的
canonical `R_RISCV_RELATIVE`表；`_start`从当前PC推导base，在任何Rust/global解引用前先全量验证、
再不可失败应用。`packaging::kernel_elf`是唯一ELF-to-page-template producer，拒绝symbol/import/
其它relocation、fixed-address、W+X与page alias；HiveBase仍不解析或应用relocation。普通SYSTEM root
不继承这项例外。当前Gate 1 host/cross已通过，但上述self-relocation builder/entry/ELF门尚未落地，
因此formal page-template门仍应保持红色，不能把它表述为BootServiceSet执行或source closure已经完成。

上述source-image fact在HiveBase跳转前产生，规范上只证明未重定位page template；`_start`修改
`.got/.data`以后不得再把它称为live-memory digest。正式入口必须先在纯汇编中拒绝非零的
`satp/sie/stvec/sscratch`，并拒绝不等于 `0x0000000200000000`（`2 << 32`，RV64 `UXL=2`）的
VS 可见 `sstatus`/`vsstatus`；两遍验证/应用后由Rust逐项复核live target，并生成只能沿这条路径
构造的formal-private线性proof；没有该proof的`BootstrapVsRootReceipt`不得进入formal root publication
或Gate 1 runtime。现有`kernel_binding_digest + exact group bases`与sealed RELA表已经唯一决定期望结果，
因此不新增第二份relocation digest、terminal wire字段或持久状态。

当前工具链保留的`.got[0] = _DYNAMIC`只允许作为exact gate验证的inert loader metadata存在：它不是
relocation target，不能被运行时代码消费或修正；`DT_NEEDED`、`DT_PLTGOT`、PLT/JMPREL、TEXTREL和动态
loader路径仍全部拒绝。移除这组无用metadata可在独立构建整洁切片完成，不阻塞当前封闭入口。

kernel 不进入面向用户态 SYSTEM roots 的 `BootRootMaterializer`，否则 HiveBase 与 SoS 会同时
声称拥有同一 backing。HiveBase 保存唯一 `KernelBootstrapReceipt` 和 live boot execution record；
SoS 从 exact source 重算 kernel plan/image digest，并把二者纳入 `BootGenerationBlueprint`、
root-set operation digest 与 terminal Frozen 绑定。HiveBase terminal preflight 同时核对这些 digest
和仍 live 的 exact workspace/root/kernel receipt。这样替换 kernel 后不能重放旧 root receipt，
但 handoff wire、Native ABI和普通IPC仍不暴露HPA/GPA、页表地址或一个可转移的kernel capability；
只在首次VS-Bare机器入口出现的三组GPA坐标不属于wire object，且不会传给VU。

## Boot-private handoff 与 inventory 线性化

HiveBase 与 SoS 之间的 boot source、generation binding 和 source closure 使用一个专用
`BootPrivateHandoff`，不复用 D122/D126 的六寄存器 device gateway，也不新增 Native ABI
`HandleType`、syscall、Endpoint 或普通 IPC interface。唯一传输由三部分组成：

1. 一张 canonical 4096-byte `BootPrivateHandoffPage`。它与磁盘上双份持久
   `BootControlPage` 完全分型，不承载 candidate/LastGood/InFlight 持久状态，也不复用其
   encoder。handoff page 只映射到 SoS kernel 的 U=0 private
   bootstrap window，VU、PM 和普通 service 均不可见；全部整数为 little-endian，header/version/
   operation/status/page owner/request sequence 必须 exact，未使用 union 与 padding 全零。
2. 一个临时只读 source aperture。HiveBase 把 exact sealed source 映射到预留的 kernel-only
   bootstrap window；page tail 在映射前清零，只允许 `[0, bundle_bytes)` 进入 digest/decoder。
   wire 只命名 opaque source-window identity、长度、digest 与 lease epoch，不携带 HPA、GPA、
   host pointer或调用方选择的地址。实际 G-stage/VS placement 是 machine-generation 内部映射
   事实，不是 authority token。
3. 一个专用 VS-kernel→HiveBase private ecall doorbell。寄存器只选择 `Exchange`，全部语义从
   control page 读取；它使用与 device gateway 不同的 extension。HiveBase 必须同时核对 VS trap
   provenance、exact SYSTEM boot workspace、decision hart、control-page mapping identity 与当前
   handoff phase。VU ecall、普通 SBI caller、另一个 workspace 或错页一律拒绝且零修改。

QEMU `virt` 的 C3 test BootGeneration 使用一份**实现私有**的 bootstrap mapping profile：
source window 从 GPA/GVA `0xC000_0000` 起，ceiling 为 64MiB；handoff control backing 从
`0xC400_0000` 起，占一个独立的 2MiB HiveBase extent，但只有起始 4096 bytes 具有 control-page
语义。两者同属一个专用 Sv39x4 root branch 和独立 L1 table，不与旧 runtime、MMIO、package
cache、普通 workspace extent 或页表共享 backing/table。HiveBase 只映射实际 source extent：source
leaf 为 `R+NX`，control leaf 为 `RW+NX`；二者按 G-stage 要求设置 U/A，只有可写 control leaf
设置 D。SoS VS-stage 只在 bootstrap kernel root 中建立对应 `U=0` 映射，普通 AddressSpace root
不挂该 branch。source
closure 先撤销全部 source leaf并完成 `hfence.gvma`，control page 保留到 SoS 复制最终 response；
它不是 source lease，也不阻塞 `InventoryFrozen`。这些数值是同一 machine profile 内 HiveBase/SoS
的私有编译契约，不写入 handoff page、Native ABI、bundle 或任何 VU 可见对象，也不能被调用方用作
映射选择器。换平台或替换 boot workspace page-table owner 时可以整体替换该 profile，不能保留
legacy `GuestContext/run_rotation` bridge 或第二套地址兼容入口。

formal boot从manifest指定的唯一decision hart开始，不要求A/B或第二workspace。formal owner从kernel
bootstrap receipt与machine inventory构造generation-scoped G-stage residency，初始route只含该online
decision hart；第一次发布hgatp前先对exact
VMID做全GPA `hfence.gvma`，再登记`active=resident=decision_hart`。因此aperture存活期间的本地fence是
由exact residency推导出的完整closure，不是“当前大概只有一个hart”的假设，也不再用
`hfence.gvma x0,x0`刷新所有VMID掩盖身份缺失。D121同时要求M1验收前让同一normal workspace在全部
enabled hart上可调度，因此scheduler必须扩展同一owner的active/resident切换与pre-reserved remote ACK，
不能另建residency表，也不能在远端TLB仍可达时生成source-closure receipt。当前只含decision hart的route
是实现阶段证据，不是M1 profile允许长期保留的目标形态。

doorbell 的 exact transport 编码固定为 `a7 = 0x5342_4831`（`"SBH1"`）、`a6 = 0`
（`Exchange`）。调用与返回时 `a0..a5` 必须全零；成功返回只表示 HiveBase 已把同一页替换为一份
canonical、digest-valid、owner=HiveBase 的 response，语义成功/失败只读 page `status`。无法证明
caller、页映射或产生完整 canonical response 时不得借寄存器返回降级结果，而是使该 boot attempt
fail closed。后续版本若需要新语义只能新增已文档化 FID，不得复用 device gateway function 或把
HPA/GPA/window pointer 填入寄存器。

control page 是单 in-flight、交替所有权的 mailbox：HiveBase 以 `SourcePresented` 发布 exact
authenticity/source-lease/policy/resource/inventory facts；SoS acquire 后只能写下一条 canonical
request并 release-fence 后敲门；HiveBase 把整页复制到 private stack、验证 canonical encoding 和
domain-separated request digest 后才读语义字段，处理完成后写回同 sequence 的 response 并
release-fence。SoS acquire 后必须复核 sequence、operation、request digest 与 response identity。
任一 side 不得在对方拥有 page 时修改或观察半写字段；request/response mismatch 使 handoff
fail closed，不能退回寄存器参数或第二 mailbox。

private handoff page v2 使用下列 exact little-endian 布局；`body_bytes = 480`。v1 magic/version 直接拒绝，不提供回退解码。单 bundle 路径也使用 v2，只将局部身份扩展全置零：

| offset | bytes | field |
|---:|---:|---|
| 0 | 8 | magic = `SOSBHP02` |
| 8 | 2 | version = 2 |
| 10 | 2 | header_bytes = 128 |
| 12 | 4 | page_bytes = 4096 |
| 16 | 2 | owner：HiveBase=1 / SoS=2 |
| 18 | 2 | operation：SourcePresented=1 / BindGeneration=2 / CommitMaterialized=3 / CommitRolledBack=4 |
| 20 | 2 | status：Request/Success/InvalidRequest/Stale/WrongState/Conflict/Failed |
| 22 | 2 | flags = 0 |
| 24 | 8 | nonzero request sequence |
| 32 | 4 | body_bytes = 480 |
| 36 | 12 | reserved = 0 |
| 48 | 32 | correlation digest；request绑定前一响应，response绑定本次request |
| 80 | 32 | message integrity digest |
| 112 | 16 | reserved = 0 |
| 128 | 8×11 | boot attempt、physical slot generation、source lease epoch、bundle bytes、signed generation sequence、trust-policy epoch、source-window id/window bytes、local BootGenerationId、resource operation floor、inventory transition sequence |
| 216 | 8 | reserved = 0 |
| 224 | 32×7 | bundle、machine-policy、block-resource、inventory、binding、operation(root-set/rollback)、receipt digests |
| 448 | 8 | structured failure reason；成功/request时为0 |
| 456 | 32 | root-set digest；只在 CommitMaterialized request/response 中 nonzero |
| 488 | 120 | M1 local source identity；单 bundle 路径全部为零 |
| 608 | 3488 | reserved = 0 |

M1 扩展按以下顺序编码：boot attempt、physical slot generation、source lease epoch 三个
little-endian `u64`；32-byte outer source digest；VM kind 一个 byte（SYSTEM=1、normal=2）；
7-byte zero reserved；workspace ID、local offset、local bytes 三个 little-endian `u64`；
32-byte local bundle digest。不能省略任何字段或把 outer digest 当作 local digest。扩展中 attempt、
slot generation、lease epoch、local bytes/local digest 必须与页中对应公共字段相同，window ID
必须为同一 epoch，window bytes 必须为 local bytes 的 exact 4 KiB 上取整。

SourcePresented、BindGeneration 与两种 terminal 的请求、响应和保存的 Bound fact 都必须保留
同一完整扩展；改 VM/workspace/offset/outer digest 或将扩展降级为全零均属于另一身份。
它是受保护传输的来源事实，不自行授予 Borrowed、source 释放或 inventory mutation authority。
当前单 kernel native bootstrap 对 M1 扩展在首次 PTE mutation 前明确拒绝；双 VM native 消费者
须先接入 D125 的局部编译输入和原父 source owner，不能据 v2 codec 支持宣称运行闭环。

message digest 固定为
`BLAKE3-256("ScriptOS BootPrivateHandoffPage v2\0" || exact_page_with_80..112_zero)`；它是
无密钥的 torn-write/TOCTOU 检测与 correlation 输入，**不是调用者认证**。任何能够写页的主体都能
重算它；authority 必须来自 HiveBase 建立的 exact page/aperture mapping、VS trap provenance、
boot workspace/phase 与 decision-hart gate。decoder 必须区分 canonical parse 和 digest-verified
parse，不能使用 `authenticated` 命名把无密钥 hash 冒充身份认证。

除 `SourcePresented` 外，每个 HiveBase `Success` response 的 `receipt_digest` 也固定为唯一算法：

```text
BLAKE3-256(
  "ScriptOS BootPrivateHandoffReceipt v2\0" ||
  exact canonical 4096-byte response page，
  其中 message_digest[80..112] 与 receipt_digest[416..448] 同时置零
)
```

也就是说，receipt 绑定 owner/operation/status、handoff sequence、request correlation、完整 source/
policy/inventory identity、root-set/operation digest、transition sequence 与全部 canonical zero padding；然后最终
page 的 message digest 再把这个 receipt 一并覆盖。HiveBase 不能填任意 nonzero digest，SoS 也不能只
检查“非零”或重新拼一份字段相似的 source receipt。`BindGeneration` response 的
`inventory_transition_sequence` 是 `Bound` sequence；`CommitMaterialized`/`CommitRolledBack`
response 则必须是同一 Bound sequence 的严格 `checked_add(1)`。terminal response 继续携带原
`binding_digest`，因此同时绑定原 Bound sequence 与新的 terminal sequence；溢出直接 terminal
fail，不能 wrap、复用旧 sequence 或另开兼容计数器。

SoS 构造 terminal inventory receipt 时必须同时消费敲门前保留的 digest-verified terminal request
snapshot 与敲门后取得的 digest-verified response：request 必须以原 Bound response message digest
作 correlation，response 再以该 request message digest 作 correlation，且两者 sequence、operation、
root-set digest、operation digest、binding/source/policy/inventory facts 全等。只给 parser 一份 Bound receipt 加 final
response 无法证明 response 确实回答了本次 request，禁止把这种缺口包装成兼容重试或“上层已验证”。

v1 只有三种语义操作：

```text
SourcePresented(Discovered, exact authenticated lease)
  -> BindGeneration(local BootGenerationId + source/policy/inventory provenance)
  -> InventoryBoundReceipt
  -> CommitMaterialized(kernel-binding digest + root-set digest + resident receipt provenance)
  -> BootBundleSourceReleaseReceipt + InventoryFrozenReceipt

InventoryBoundReceipt
  -> CommitRolledBack(actual cleanup/rollback digest)
  -> BootBundleSourceRollbackReceipt + InventoryFailedReceipt
```

`BindGeneration` 只能在 SoS 已完成全部 bundle 语义验证并本地铸造 `BootGenerationId` 后发生；
HiveBase 不从 `generation_sequence`、bundle digest 或自己的 boot attempt 构造该 ID。binding key
至少覆盖 local generation、boot attempt、physical slot generation、source lease epoch、bundle
digest、machine policy/resource digest 与 immutable inventory digest。成功只推进
`Discovered -> Bound`，不关闭 source、不开放 driver，也不允许第二 generation 重绑。

`InventoryBoundReceipt.binding_digest` 的 canonical 算法固定为
`BLAKE3-256("ScriptOS InventoryBound v2\0" || fields)`，其中 `fields` 按下列顺序无 padding
连接：local generation、boot attempt、physical slot generation、source lease epoch 四个
little-endian `u64`，随后 bundle/machine-policy/block-resource/inventory 四个 32-byte digest，
最后 resource operation floor 与 inventory transition sequence 两个 little-endian `u64`。
最后再追加同样的 120-byte local identity 编码（单 bundle 路径追加 120-byte zero）。
该算法位于 shared authority-free handoff contract，HiveBase 与 SoS 必须各自从已持有的事实重算；
digest 相等只证明编码一致，不授予 inventory 或 source authority。

`CommitMaterialized` 只接受 SoS ledger 在 `SourceReleasePending` 恢复出的 exact resident request。
wire 同时携带 canonical `root_set_digest` 与最终 `operation_digest`；后者固定为
`BLAKE3(domain || local generation || kernel_binding_digest || root_set_digest)`。HiveBase 从自己仍
live 的 kernel execution record重建 `kernel_binding_digest`，以 Bound generation 与请求中的
`root_set_digest` 独立重算最终值，只接受 exact equality。只传最终摘要会让 HiveBase 无法证明
kernel binding 确实参与计算，禁止保留这种 opaque-trust 旁路。rollback 的 `root_set_digest` 必须为零，
其 `operation_digest` 仍只表示 actual cleanup/rollback digest。
M1 typed success source release 另外保留 exact root-set digest，并与本地 ledger 的 joint resident
receipt 比较；typed rollback 保留同一局部身份且 root-set 必须为零。原 materializer cleanup receipt
把局部身份带入 ledger，rollback digest 的 v3 seed 绑定 canonical local identity；单 bundle seed
显式编码全零扩展。仅相同 bundle digest/epoch 或相同 cleanup counts 不足以跨 workspace 复用。
HiveBase 必须在任何 mutation 前联合预检 source lease、`Bound` receipt、operation digest、仍 live
且全等的 kernel execution record、protected ranges、FrameLedger owner/accounting、resource
classifications 与 operation-id floor；随后在同一
不可拆分提交中关闭/scrub source、永久撤销 aperture和reader，推进 `Bound -> Frozen`，返回分型
source release 与 inventory freeze 回执。PM handoff 和普通 driver lease 都必须消费同一
`InventoryFrozenReceipt`；source closure 不能从另一入口发生，也不能在 closure 后补造 Frozen。

`CommitRolledBack` 只接受 SoS 已完成本地 journal scrub/D90/reclaim 后产生的 actual rollback
digest；成功关闭 source/aperture并使 inventory 进入 `Failed(reason)`，绝不产生 Frozen。三种操作
均由 HiveBase authority 持久保存 semantic key 与最终 response：exact retry 返回逐字相同结果，
相同 operation sequence但不同 digest、相同 generation但不同 source/root/rollback identity以及
success/rollback交叉重放全部拒绝。control-page sequence只防 mailbox ABA，不替代 authority 的
exact-idempotent tombstone。

HiveBase inventory 的终态本身必须保存分型回执，而不是只保存 `Frozen` bool 或通用错误码：成功态
保存 exact `InventoryFrozenReceipt(bound receipt + source release + aperture closure + operation floor +
terminal sequence + response receipt digest)`；回滚态保存 exact
`InventoryFailedReceipt(bound receipt + source rollback + aperture closure + terminal sequence + response
receipt digest)`。普通 driver gateway 必须取得并核对前者的 operation floor 后才可工作；SoS ledger
必须提交从同一 terminal response 解析出的 Frozen receipt 才能从 `SourceReleasePending` 进入
`RootsMaterialized`，PM StartCommit preflight 再次要求该 exact receipt仍在 ledger中。`bool
leases_allowed`、裸 source-release receipt或“phase 已经走到了”都不能替代这份联合事实。

`BootSourceLeaseAuthority` 只由这个 handoff owner 持有。production 删除可由任意调用者实现的
`BootSourceReclaimer`/泛型 callback 注入；gateway 从 canonical SoS request 派生 typed closure
plan，HiveBase 对自己持有的 source backing/device owner执行 preflight 与不可失败 commit。测试
fixture 可以驱动私有 owner，但不能实现另一种 production reclaimer、直接构造回执或暴露 raw
release方法。

## 实施顺序

0. 从 D125 唯一编译期 `MachineGenerationManifest` 生成 typed `BootMachinePolicy` 与 raw image
   protected layout；禁止测试 key/LBA、磁盘字段或 DTB 临时拼装 production policy；
1. 固定 authority-free control page decoder/encoder 与 host corruption/power-cut tests；
2. 实现 HiveBase policy validation、A/B selector、attempt transition 与 source-lease authority；
3. 从 D121 exact resource 和唯一 HPA ledger 分别建立 boot-only modern VirtIO adapter 与
   queue/source reservation authority；queue 的 8KiB transport view 和 source view 不共享
   backing、owner 或 epoch；
4. 先认证A/B canonical slot header：第一阶段API只能接收exact 4KiB header、physical slot
   capacity与machine roster，并产生attempt-bound `AuthenticatedBootSlot`；不得同时接收bundle slice，
   也不得提前生成`BootBundleAuthenticityReceipt`。再选择唯一identity，由 `PreparedBootAttempt`
   铸造一次性 exact-length allocation permit并保留 selected source，提交InFlight；只有
   `CommittedBootAttempt` 才能授权读取该 slot 的 payload。reader 的设备边界只接收由 policy
   生成的 typed read plan，不暴露裸 LBA。最后从同一 reservation 验证payload的exact length、
   digest与inner sequence，生成绑定 exact reservation epoch 的 `VerifiedBootSlot`；source
   seal/lease必须消费该payload-verified事实，未认证disk length不得直接驱动HPA allocation，
   已验证事实也不得与同长度的另一个 reservation 拼接。seal同时move exact D124 source
   reservation与physical quiesce receipt，
   从类型上永久删除mutable source view；source closure在调用SoS前联合预检backing owner与device
   `Quiesced(source-open)`，exact-idempotent回执成功后才以不可失败本地提交释放scrubbed backing并
   推进`Quiesced(source-closed)`；
5. 从 verified source 中全局唯一 kernel pair 生成 D121 typed boot-workspace reservation，完成
   load-ready kernel copy/zero/seal、Sv39x4 G-stage、stack/guard 与 VS bootstrap page-table arena；
   只从 exact `KernelBootstrapExecutionRecord` 以 bootstrap ABI v1.1 进入 SoS，不能经过旧
   `GuestContext/run_rotation`；
6. 实现唯一 `BootPrivateHandoffPage`/source aperture/doorbell，接 SoS generation bind、
   source-release/rollback 与 inventory `Discovered -> Bound -> Frozen | Failed`，同时删除泛型
   source reclaimer 注入；
7. C3 test BootGeneration 从 raw slot 启动，随后删除 QEMU loader/kernel/root bytes 权威。

任一较早机制测试都不能冒充第 7 步的 production boot 证据。

当前 decision-hart implementation 已把“消费一份已生成 manifest”到第 6 步串成唯一 typed
orchestration：整次 attempt 共用一个 QEMU profile deadline，依次读取/恢复双 control page、认证 A/B
slot header、预留 exact source、
提交 durable InFlight、分块读取并验证 payload、quiesce queue/DMA、seal/mint source lease、物化
kernel、发布 private handoff owner 并进入 record-derived formal entry。错误只沿各 move-only owner
既有的 scrub/reclaim 或 quarantine 路径收束，不生成伪 rollback receipt。C3 canonical typed source、
host validator 与独立 `boot-formal-c3` ELF 已接入；最终 ELF 门禁止 legacy
`scenario/run_rotation/read_boot_mode` symbols 与 VERIFY/NORMAL strings，默认 boot 不启用 test
roster。同源 raw image builder 也已接入：它用外部 PKCS#8 signing key 生成 slot A last-good、第二
control page/slot B invalid 的初始 no-clobber image，并以共享 policy digest 和 strict slot parser
回读自证；它不承载或创建 workspace 拓扑。但 signed formal SoS bundle producer 与 C3 QEMU
generation 尚未接入，所以仍未达到第 7 步，也不能宣称 raw production boot 已验证。
host侧canonical BootBundle writer已经消除另一份手写table/digest encoder，但它只编码显式typed
输入；在真实formal SoS kernel pair与SYSTEM roots producer接入以前不改变上述结论。
