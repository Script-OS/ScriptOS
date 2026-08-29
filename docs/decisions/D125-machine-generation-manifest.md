# MachineGenerationManifest、信任根注入与默认单 workspace（D125）

> 状态：**已确认**（2026-08-25）。受保护 boot store 与 raw-slot 启动事务见
> [`D123`](D123-boot-store-control-authority.md)，平台资源摘要见
> [`D121`](D121-dtb-resource-adaptation.md)，production block transport 见
> [`D124`](D124-modern-virtio-boot-block.md)，实施状态见
> [`plan.md` 的 BOOT-1](../roadmap/plan.md)。

## D125：machine generation 的信任输入只能有一个编译期来源

`BootMachinePolicy` 不能从 raw disk、DTB、设备枚举顺序、环境变量、QEMU 命令行或测试 fixture
临时拼装。formal boot 工件必须在构建期消费唯一 canonical `MachineGenerationManifest`，并把由它
生成的不可变 typed policy 嵌入当前 machine generation。该 manifest 是 provisioning authority，
不是 VU 可读配置、磁盘 wire object、运行期服务或可热更新文件。

manifest 至少固定：

- nonzero machine-policy epoch；
- exact boot block resource 的 canonical platform descriptor，以及由唯一共享算法得到的
  `block_resource_digest`；
- expected logical block size；
- 两张 4096-byte boot-control page 的 exact block ranges；
- 两个等长 A/B protected boot slot 的 exact block ranges；
- kernel image、bootstrap stack与VS page-table arena的三组exact machine placement windows；
- SYSTEM workspace 的exact Device guest-physical aperture。当前C3 profile要求该可见range为4KiB
  对齐、非空、不超过2MiB且完整落在同一Sv39x4 L0 table；其所在1GiB root branch由Device独占，
  不能与任何kernel placement window或boot-private branch共享；
- candidate attempt ceiling；
- 有界、key-id 与 public key 均唯一的 Ed25519 trust roster，其中每项只有 opaque `key_id`
  与 public key。相同 public key 不能以不同 key-id 重复出现，避免外部 signing key 对应多个
  slot identity；
- exact BootServiceSet policy profile：canonical root顺序、generation-local nonzero
  `RootRoleId`、唯一PM genesis、direct `StartAfter` mask、每个root的四类object/package digest、
  SYSTEM ExecutionContext与ABI/loader/grant revisions、有限launch/initial-grant window、唯一MM
  handoff recipient，以及每条完整InitialHandle intent对应的endpoint/machine-facet profile。

root policy 是同一 machine-generation manifest 的一部分，不是 signed bundle 自己声明的
“允许列表”。其 canonical digest 必须进入 machine-policy digest，使host provisioner、HiveBase
handoff 与formal SoS consumer对同一 profile 对账。运行时的bundle digest、boot attempt、slot/source
epoch属于本次受保护事务的correlation fact，不能编译进profile；root plan/context/handle/image object
digest可以编译进profile，因为这些对象不包含formal kernel bytes或machine-policy digest，不产生
hash自引用。formal kernel自身的object/image digest不得反向进入它内嵌的machine policy。

builder 必须先对 canonical manifest 做完整静态校验，再生成 HiveBase 消费的 typed immutable policy；
HiveBase 启动时仍须使用 D121 inventory 与 D124 device config 独立复核 exact resource identity、logical
block size、capacity 和所有 protected ranges。构建期通过不替代运行期交叉核对，任一不一致都在任何
protected I/O 前进入 recovery。

## 单一输入、两个构建输出

同一份 manifest 必须同时驱动：

1. formal boot/HiveBase 工件中的不可变 machine policy；
2. raw image builder 的 protected-range 布局、初始 canonical boot-control page 和 A/B slot
   placement；同一source也供formal SoS kernel编译取得placement与exact BootRootPolicy profile；
3. signed BootBundle producer对root顺序、依赖、object引用和package digest的构建期对账。producer
   只能序列化manifest已经决定的事实，不能从目录扫描、文件名或运行时服务发现补选root。

各消费方不得各自维护 LBA、kernel windows、policy epoch、key roster 或 resource digest 常量。raw image builder
可以另外取得待签 bundle 与 signing-key handle，但必须证明该私钥对应 manifest roster 中 exact
public key/key id；签名私钥不得进入 manifest、仓库、生成的 Rust source、boot image、raw disk
metadata、日志或测试快照。

canonical platform resource digest 只保留一份 authority-free 纯机制。manifest compiler 与
HiveBase D121 inventory consumer调用同一机制；禁止 host builder 与 target runtime 各写一套 hash
字段顺序。manifest 保存用于复算的 stable descriptor，生成结果嵌入 exact digest；parser-local
NodeId、raw phandle、枚举序号、capacity、feature bits 与 queue ceiling仍不得进入 selector。

## 工件隔离与失败语义

- production formal generation、C3 test generation 与 recovery generation可以使用不同 manifest，
  但它们是不同构建工件；同一 release image 中不得按磁盘字段、启动字符或运行时 mode 切换 trust
  roster、protected ranges、legacy loader 或启动 dispatcher。
- C3 可以使用仓库明确标记的测试 public key和外部测试 signing key；该 manifest只生成测试工件，
  不能被 production artifact静默采用。
- manifest 缺失、非 canonical、字段溢出、range 重叠、key malformed/duplicate、builder 产物漂移、
  runtime DTB/device mismatch均 fail closed。不存在“选择第一块盘”“读取磁盘公钥”“默认 LBA”或
  legacy FAT/QEMU-loader fallback。
- machine policy 变更必须产生新 machine generation，并重新生成 formal boot 与 raw image
  provisioning 输出；不得只替换其中一个产物。

闭包构建顺序固定为：先由已锁定toolchain/package source生成不含machine policy的root
artifacts；再把其canonical object/package digests写入唯一typed manifest并生成BootRootPolicy；随后
构建内嵌该policy的formal SoS kernel；最后才组装包含kernel pair与root objects的bundle、签名并
发布raw image。禁止先构建kernel、再让kernel image digest参与自身policy，或在签名后回填root
policy字段。

## 默认单 workspace；A/B workspace 只属于测试

M1 production profile 在启动时默认只建立一个 normal workspace。SYSTEM boot workspace 是启动期
私有执行/交接域，不计作第二个用户 workspace；SoS bootstrap、PM first、root materialization 和
terminal/session初始化都不得硬编码 workspace A/B、两个 workspace slot或轮转次序。

旧 POC 中的 guest A/B、B2、双 workspace close-out、A↔B focus/terminal 切换只保留冻结回归或后续
T5/FOCUS-1 测试含义。需要测试多 workspace 时，由 test BootGeneration 的装配图、workspace create
事务和显式资源 grant增加实例；production默认、machine manifest、kernel bootstrap ABI、raw slot
格式和 `BootServiceSet` 都不能因此写死第二个 workspace。这里的 **A/B boot slot** 是持久启动更新
协议，与 A/B workspace 完全无关，仍由 D123 保留。

## 实施顺序

1. 固定 manifest source、builder validation 与 generated typed policy 边界；
2. 抽出并共用 canonical platform resource digest 纯机制，加入 host/target 对账 fixture；
3. 让 raw image builder 与 formal boot 工件只消费同一 manifest；
4. 以 manifest 构造 `BootMachinePolicy`，接入 D123/D124 raw-slot orchestrator；
5. 建立独立 C3 test generation，证明错误 manifest/resource/key/range全部在 I/O 或 entry 前拒绝；
6. C7 删除 legacy QEMU loader、运行时模式分支以及任何默认双 workspace producer。

在第 4–5 步完成前，production-shaped authority type、host fixture 或编译期测试 key均不能被描述为
raw production boot。

## 当前 C3 工件边界（2026-08-25）

仓库中的 canonical test source 是 `machines/qemu-virt-m1-c3.rs`。它保存当前 QEMU `virt` 实际
DTB 对应的 exact virtio-mmio/PLIC/interrupt descriptor、共享算法复算出的 resource digest、protected
ranges、三组kernel bootstrap placement windows、policy epoch、attempt ceiling 与一项 public test trust root；不包含 signing private key，且
其 A/B 只指 protected boot slot。`packaging` host validator 和 `boot-formal-c3` 直接编译同一文件，
没有第二份 LBA/key/resource 常量。

三组placement windows与Device aperture的exact start/end同样进入canonical machine-policy digest。
新增字段直接把digest domain推进为`SOS.boot-machine-policy.v2\0`，不保留v1兼容计算或运行时选择。
HiveBase placement owner与formal
SoS entry consumer只能从manifest取得同一typed profile，不能各自保留一份窗口常量；任何窗口变化都
必须产生新的machine generation、formal boot工件和raw image。该profile仍是编译期machine policy，
不会写入bundle、handoff page或成为调用方可选地址。

当前QEMU C3 Device aperture固定为`0x2000_0000..0x2020_0000`。这不是“把宿主MMIO映射到同地址”，
而是HiveBase为SYSTEM workspace预留的2MiB GPA命名空间；host physical window仍只存在于private
Device lease/backend record。`0x4000_0000`开始的kernel placement第一窗口与旧host fixture中曾使用的
同值Device GPA重叠，已明确禁止。raw boot必须从同一G-stage backing额外保留一张L1和一张L0 table，
在formal entry前把move-only table target交给唯一boot owner；未取得该target、页表不全零、root branch
冲突或最终table digest无法复算，都不得发布kernel execution record。

`boot-formal-c3` 只有显式 Cargo feature `formal-c3` 才能构建；该 feature 同时选择
`hivebase/formal-boot`，最终 ELF 不包含 legacy `scenario/run_rotation/read_boot_mode` symbols 或
VERIFY/NORMAL strings。默认 `boot` 工件不编译、选择或回退到 C3 trust roster。当前已完成 source、
host validation、typed target manifest、独立 formal ELF 与同源 raw image builder。

`build-c3-raw-image` 只接受一份已经 canonical 的 bundle、外部 Ed25519 PKCS#8 DER private key、
新输出路径与显式 block-aligned image size。它先验证 manifest/bundle/key roster/slot capacity，使用
与 HiveBase 相同的 canonical policy digest，生成并回读验证 slot A 的 signed header/payload，再写入
唯一初始 control record：record generation 1、slot A 为 last-good、无 candidate/in-flight；第二张
control page 与 slot B 保持全零 invalid。构建器通过同目录临时文件、file sync、no-clobber hard-link
与 directory sync 发布，任何已有输出都拒绝覆盖。这里不包含 workspace 数量、identity 或装配图；
因此该 builder 不会也不能创建 A/B workspace。

当前仍缺的是生成真实 signed formal SoS `BootBundle` 的 producer，以及使用上述 raw image 的 C3
QEMU raw-slot 端到端启动证据；production generation 也尚未指定自己的外部 trust input。因此一个
结构上可解析的测试 bundle 或 `boot-formal-c3` 可链接都不能被描述为可用系统启动。

`packaging`已经提供canonical BootBundle writer纯机制，raw-image builder测试也只经它生成结构输入；
该writer只编码调用方显式给出的typed roots/dependencies/objects并由shared parser回读，不选择实际
BootServiceSet、不把fixture变成PackageRevision，也不构成上述C3 producer完成证据。

同crate现也提供canonical `KernelBootstrapPlan` writer机制：它保持调用方mapping顺序、填充exact v1
revision/flags并立即经shared decoder回读；它不解析ELF、不完成relocation、不选择placement，也不把
任意bytes升级为正式kernel pair。

## C3 headless BootServiceSet profile（2026-08-26 定稿）

当前仓库的C3 test machine generation固定下面的canonical root顺序和direct `StartAfter` edges。
数值role id只在该generation中稳定，以`root_index + 1`分配；kernel只消费manifest记录，不包含这张
角色表或固定root count。依赖是Ready gate；`Entropy`可以以`Unseeded`发布Ready，`Credential`的
enrollment/rotation另在operation层等待`CryptoReady`，不能把两种状态混成启动环。

| index | RootRoleId | root | direct StartAfter |
|---:|---:|---|---|
| 0 | 1 | PM | — |
| 1 | 2 | SYSTEM MM | PM |
| 2 | 3 | block driver | SYSTEM MM |
| 3 | 4 | virtio-rng driver | SYSTEM MM |
| 4 | 5 | raw-store | block driver |
| 5 | 6 | Entropy Service | virtio-rng driver |
| 6 | 7 | Package Store | raw-store |
| 7 | 8 | Identity Service | raw-store |
| 8 | 9 | Credential Service | Identity Service、Entropy Service |
| 9 | 10 | bootstrap assembler | Package Store、Identity Service |

该profile是headless C3闭包。Terminal Provider、Workspace Environment Service和shell属于C5，
不得以可选空记录或disabled root塞进C3表。SYSTEM boot workspace仍是machine-local slot 0且不计作
normal workspace；bootstrap assembler在后续事务中默认只建立一个normal workspace。A/B workspace
只由专门测试装配图创建，与本表和A/B protected boot slot均无关。

## BootServiceSet policy profile 与 SoS exact adapter（2026-08-27）

`shared::boot_policy::BootServiceSetPolicyProfile` 是 D125 manifest compiler 输出中的无权威、
只读 typed profile。它不是 capability、签名载荷、运行时 receipt 或 VU 配置。其构造门必须一次性
拒绝空 root 集、超容量、重复 role、非拓扑顺序的 dependency bit、缺失/重复 PM genesis、缺失/重复
MM handoff recipient、PM 与 MM 为同一 root、零 digest/revision/window，以及非 dense 的初始句柄
policy 表。canonical root index 本身就是 profile 身份的一部分；不得在启动时按名称、磁盘顺序或
服务发现重新排序。

每个 root profile 精确绑定：

- `RootRoleId`、direct dependency mask、PM/MM 分型；
- `RootImagePlan`、`ExecutionContext`、`InitialHandlePlan`、`RootImageBytes` 四个 object digest，
  package revision digest 与 `EntryContractId`；
- execution/trap/startup/kernel/loader ABI revision，以及 SYSTEM workspace generation、identity、
  charge、grant policy revision；
- 有界 launch timeout；
- 按 canonical handle record index 排列的 initial-grant deadline，以及只有机器才能决定的 endpoint、
  machine-facet 或 boot-device publication profile。Device profile只保存platform-resource digest、
  class/isolation、exact rights和activation policy revision，不保存runtime PhysicalDeviceId/lease/address；
  每个boot-critical driver root最多一条Device intent。

initial-handle policy 的 key 是 exact `(InitialHandlePlanDigest, record index)`，而不是 target slot、
resource key 或裸句柄值。D127 随后以同样的无兼容原则将当前格式推进为 `SOSIHPL3` 并增加
root-pinned MemoryControl intent。完整 `InitialHandleIntent` 仍只存在于已认证、canonical bundle bytes 中，
由共享 decoder 和 SoS semantic verifier检查；machine profile不复制它。adapter必须额外核对 publication
shape：只有 `EndpointProvider` 可以持有 endpoint profile，只有 `HiveBaseGateway` 和
`BootMonotonicClock` 可以持有 machine-facet profile，只有 `Device` 可以持有 device profile，其余
source kind 必须为 `None`。因此机器侧
策略不能被错挂到一个语法有效但语义无关的 handle record。

`ManifestBootRootPolicy` 是 formal SoS 的 exact-or-reject adapter。它只回答“这份已经通过签名和
canonical decoder的声明是否等于本 generation 的编译期允许事实”，不 mint handle、endpoint、
facet、deadline authority、LaunchAuthority 或 StartPermit。它逐项核对 root order/DAG、四类 object
kind与digest、package/EntryContract/ABI、ExecutionContext、handle count/revision/publication shape，
并仅为 exact `(trust policy epoch, role, plan digest, grant revision, record index)` 返回 deadline或
publication参数。任何部分匹配都不得降级成默认策略。

profile canonical digest 使用独立域 `ScriptOS BootServiceSetPolicy v2\0`，按 root index 和 handle
record index编码上述全部字段。它最终必须作为同一 `MachineGenerationManifest` 的组成部分进入
machine-policy digest。目前仓库尚无十个真实 C3 SYSTEM service artifacts，所以
`machines/qemu-virt-m1-c3.rs` 暂不填写 root object/package digest，也不把测试 Native probe复制成
十个占位 root。现阶段完成的是可独立验证的 typed profile机制和formal SoS adapter；待真实 root
artifacts形成后，必须在一个原子切片中把 exact profile并入唯一 machine manifest、更新 machine-policy
digest、formal kernel、bundle producer与raw image，再宣称 D125 root policy production wiring完成。

block与virtio-rng driver的Device需求不能等到生成root ELF后再临时补权。当前
`InitialHandlePlan` 曾直接升级为无兼容decoder的 `SOSIHPL2`，以 `source_kind=Device` 保存symbolic
resource request；machine profile负责选择exact D121 resource digest。正式C3 producer只有在source
lease关闭、inventory Frozen且唯一BootGeneration owner能联合持有DeviceAuthority与private HiveBase
gateway后，才可把对应DeviceHandle纳入该driver的BootStaged/StartCommit事务。typed materializer现已
要求调用方显式交入DeviceAuthority，producer预留同一Device object、BootObjectRouter负责table rollback，
post-MM StartCommit再联合private gateway完成晚绑定；原capacity前
`BootDeviceAuthorityUnavailable`临时门已经删除，不保留旧错误或兼容路径。这里闭合的是新
BootGeneration机制，不代表legacy runtime获得了ambient device authority；后者仍必须等C7整提交切换，
不得回退为ambient gateway、固定MMIO地址或“先Ready后激活”的假driver。
Machine profile还必须在构造时拒绝PM genesis或SYSTEM MM root上的Device publication，并拒绝同一root
超过一条Device。该约束属于当前BootServiceSet machine-policy schema v4，不仅是SoS运行时检查；多设备以多个driver root
和显式DAG边表达。

这里的“纳入BootStaged”不等于提前租设备。source closure前由DeviceAuthority预留最终Device
ObjectRef并封存到table snapshot，reservation只绑定authenticated profile、root draft与grant；Frozen
后私有gateway才按profile digest返回唯一`PhysicalDeviceResolution`。StartCommit把同一object slot原地
激活为Live，所以D125/root receipt所绑定的table identity不会因晚绑定物理资源而变化。新增HandleType、
占位DeviceHandle或closure后改写sealed table都禁止。

## MM 五槽 producer 与机器策略分层（2026-08-28）

`ProcessSelf`当前直接使用v2.1 exact interface/revision/opset。signed `InitialHandlePlan`只允许声明
known-rights `0x3`的非空子集，machine policy再逐root批准exact rights：raw-store取得
`SnapshotControlBuffer|DescribeBootContext`，PM、SYSTEM MM、block与rng只取得
`SnapshotControlBuffer`。bit1不是boot root默认权利；增加或换绑它必须提升该root的
`grant_policy_revision`并重算完整plan/policy/ReadyContract。

closed-world package契约直接推进为`mm-v4.1`，不保留`mm-v3.1` selector、InterfaceId或兼容decoder。QEMU C3
machine source保存两类不同事实，但不把它们混成一个disk manifest：

- `MM_INITIAL_HANDLE_INTENTS`是将进入signed `InitialHandlePlan`的需求，固定dense slot 0..4、
  `grant_policy_revision=4`、exact interface/right/budget、SystemMemory symbolic resource key与4-entry provider
  queue。它不含ObjectRef、deadline absolute instant、EndpointEpoch或runtime authority；
- `mm_initial_handle_policies(plan_digest)`是machine-owned审批，只接受nonzero exact BootObject digest，按
  record index给出有限generation-lifetime grant window，并只给Clock挂BootMonotonic facet、给slot 4挂
  SystemMemory Endpoint profile。其余publication为None。

SystemMemory `SOSMMPRO/v1` policy set按canonical order完整包含ReserveDeviceLayout(1)、
ReleaseDeviceLayout(2)、AcquirePinnedDmaWindow(3)与AcquireBulkBufferWindow(4)。四者都是Own/direct Start，
inline恰为2，descriptor和attachment为0，最大delegation depth为0；每个origin最多一个outstanding，
maximum call为QEMU 10MHz BootMonotonic上的100ms，CPU reservation为25ms。这里的数值是当前machine
generation资源策略，不是Native ABI承诺；改变任一值都必须重新计算完整BootServiceSet policy digest并
生成新machine generation，不能由driver payload、MM配置或磁盘bundle单独放宽。

`packaging::c3_system_boot::build_mm_initial_handle_artifact`是当前最小真实producer：它用generic canonical
writer生成plan bytes，按`BootObjectKind::InitialHandlePlan`计算域分离digest，再立即生成上述五条machine
policy，避免bytes、digest与审批由三个调用点分别拼装。它不创建占位root、不签名bundle，也不提前把这段
局部闭环写进`MachineGenerationManifest`。`BootServiceSetPolicy`定义两类不可互换的profile：按key严格
递增、mapping index不重复的`MachineDriverDmaWindowProfile`，以及供非driver SYSTEM service取得
non-DMA Endpoint bulk投影的`MachineBulkBufferWindowProfile`；两者都把完整profile进入machine policy
digest。旧迁移记录中的`ordinary bulk`只表示“非DMA”，绝不表示`MemorySecurityClass::Ordinary`。后者绑定
exact owner root、完整独占`ZeroedPrivate` mapping、exact Endpoint client/provider generation、固定
`ReadBorrowed`或`WriteTransferred`方向、page/byte ceiling与grant；它不产生pin、DMA address或Device
attachment。raw-store root必须具有两条不同mapping/profile，分别服务block Read与Write，不能用一枚RW
Buffer或DMA profile兼任两个方向。调用wire只携带typed key，不接受GVA、page list、provider或rights自报。
raw-store还必须具有一条exact provider-private ObjectPut staging mapping；它不跨地址空间投影，所以不生成
第三条bulk profile或新Handle。当前generation固定四个boot-sealed base domain、每domain 64页，因而
`RootImagePlan`、ReadyContract与package producer必须共同绑定mapping index 5为exact 256页
`ZeroedPrivate RW+NX`，不能把通用16-domain上限解释成当前root的物理预留。
PM/MM root不得携带上述profile，driver root必须恰有一个Device publication。mapping实际形态与Endpoint
client/provider ancestry现由SoS semantic verifier对canonical RootImagePlan和handle plan交叉核验：要求
完整RW+NX `ZeroedPrivate` mapping、exact page count、非stack/TLS/startup/env、唯一non-delegated
SystemMemory Invoke client、含`Device.BindDma`的Device，并复用通用Endpoint graph证明provider位于
StartAfter ancestry。验证结果以profile count + domain-separated set digest进入`BootRootBlueprint`和
`BootRootInput v5`，完整profile不复制为第二份kernel policy；运行期只能由受信machine resolver重新呈示并
复算全等。
PM、MM、block、rng与raw-store已有五份按当前ABI v5/RootImagePlan v3重建的源代码/artifact形态；
ABI v4和RootImagePlan v1/v2 decoder已删除，五份plan中的mapping均显式为Ordinary。带SystemSecret
mapping的generation-ready artifact当前仍为零。同时还要完成Entropy、Package、Identity、Credential和assembler
五个root artifact，再把十root
profile、machine-policy digest、formal kernel、signed bundle和raw image一起生成并对账；缺一项时
production boot仍不可宣称任何post-MM Device root可达。

## virtio-rng 五槽 producer 与source信任边界（2026-08-28）

第四个canonical root的`InitialHandlePlan`固定为dense slot 0..4：`ProcessSelf / SOSENTSR provider /
BootMonotonic Clock / entropy Device / SOSMMPRO client`，direct `StartAfter`仅指向SYSTEM MM。machine-owned
Device profile绑定C3 exact entropy resource digest、`DeviceClass::Entropy + NoIommuBounce`与known rights；
DMA profile绑定从`rng-v1.1` ELF唯一8KiB DMA `PT_LOAD`导出的mapping index、profile-key 1、两页
`DriverPrivateBounce`和`DeviceWrites`。这些事实与block的Bidirectional profile不同，不能共用一个“通用
driver默认值”。

`SOSENTSR/v1 FillBatch`是driver作为provider、Entropy Service作为client的pull接口。它只允许direct Own
Start、一个`Borrow + Read|Write` Buffer、4096-byte budget、每origin一个outstanding和零delegation。RW
来自RISC-V可写leaf必然可读及bulk grant/mapping全等约束，不扩张为读取业务operation。业务reply
只有driver-local `source_epoch + batch_sequence`；PhysicalDeviceId、DeviceLease和lease epoch不能进入VU
payload或由Entropy Service自报。exact provider/Endpoint/Process generation由初始handle图、kernel IPC
identity和audit绑定，物理来源由driver的Device authority闭合。改变Buffer方向、batch大小、queue/DMA
形态、source sequence规则或Ready边界都会改变ReadyContract和完整machine-policy digest，必须生成新
machine generation，不允许运行时配置覆盖。

真实`scriptos-rng`只在MM Reserve/Map、AcquirePinnedDmaWindow、Device Bind、modern queue activation全部
成功后提交Ready。VirtIO允许partial completion，因此driver在同一deadline内按used length累计；仅完整
4096字节且调用方Buffer三次观察全等时才发布。任何零/越界completion、timeout、reset或Buffer drift都
整批丢弃，reset推进source epoch，不得用partial bytes或固定填充值降级。rng Ready只证明受权source路径，
不表示Entropy Service达到`CryptoReady`。

这一局部producer仍不单独写入`MachineGenerationManifest`。完整十root profile进入前，formal verifier只
构建和验收不可达artifact；禁止临时把rng root接入旧runtime、添加占位Entropy root或为测试开放第二条
Device/IPC route。

## Entropy root、RandomInterface 与 secret mapping（2026-08-29）

第六个canonical root的`InitialHandlePlan`固定为dense slot 0..4：`ProcessSelf / SOSENTSR client /
BootMonotonic Clock / SOSRANDM provider / SOSMMPRO client`。direct `StartAfter`只指向virtio-rng driver；
Random provider发布[`RandomInterface v1.1`](../interfaces/service-protocols/random-interface-v1.1.md)，
source client只调用前节的exact `SOSENTSR/v1`。slot 0的exact ProcessSelf grant必须包含
`DescribeBootContext`，只让服务观察本代BootGeneration/root role/SYSTEM workspace，不返回自身Process
ObjectRef。Entropy Ready使用ordinary BootRoot Ready composite，
其业务状态固定为`Unseeded, StateSequence=1, EntropyEpoch=0`；Ready只证明五槽、source scratch、
secret mappings、Random Endpoint和event loop已安装，不表示`CryptoReady`，也不把Credential enrollment
变成StartAfter循环。

Entropy DRBG state/counters/provisional digest恰为一页`ZeroedPrivate RW+NX`；source scratch另为一页
`ZeroedPrivate RW+NX`，经一条machine-approved
`WriteTransferred` bulk profile调用rng provider；wire attachment仍是invocation-scoped
`Borrow + Buffer.Read|Write`。scratch在每次Invoke前全页清零，owner在Receive前不可见，driver terminal
后恢复，Entropy ingest后再次全页清零。RandomFill caller只允许offset 0、exact page-rounded、传输前
全窗清零的dedicated `WriteTransferred Buffer + Borrow`，其owner mapping/profile属于各
consumer的装配，不是Entropy root的第二块全局output pool。M1 Random Endpoint queue为16、每origin一个
outstanding、单请求64KiB、4KiB operation unit（每次1..16）、QEMU 10MHz BootMonotonic下250ms Random
call/50ms CPU ceiling；每次source call仍沿用前节100ms ceiling，首次seed和source-gap重建由Ready后的
service-owned 400ms attempt主动执行，RandomFill不在Unseeded/Degraded状态内串行取两批。改变任一值都重算完整
machine-policy/ReadyContract digest。

production source profile固定为machine-owned
`SourceProfileId::VirtioRngConditionedV1 = 1:u32`。它是exact `SOSENTSR/v1` client、rng
PackageRevision与machine source policy tuple的确定性语义常量，现有profile/digest覆盖该tuple，不新增
第二份字段；它不进入reply，也不允许Entropy或调用者自报。同一
BootGeneration不做source provider live rebind；provider死亡使本代source不可用。source epoch提升或
sequence gap采用两批Instantiate重建并把EntropyEpoch从N推进到N+1，OutputSequence继续单调；同一健康
epoch的普通reseed只用下一批并同样推进epoch。

RandomFill operation policy另固定
`BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke`并进入PolicySetDigest：custody Published后只有
provider Reply terminal恢复owner；cancel/deadline/provider death/D90等non-Reply terminal撤销Buffer且不
恢复owner mapping。failure Reply只允许在生成前零写入或整个live window已清零后提交。目标
`InvocationPolicyRuleProfile`仍为304 bytes，byte 11编码closed
`NoBulk=0/ReturnOnAnyTerminal=1/RestoreOnProviderReplyElseRevoke=2`、bytes12..15为零；PolicySet与
InvocationGrant digest domain同步升v2。non-NoBulk rule只允许exact一枚Borrow Buffer policy；Return允许
ReadBorrowed/WriteTransferred，Restore只允许WriteTransferred，`Borrow|Move`等集合拒绝。disposition进入
`InvocationPolicyDecision`，在grant v2的maximum delegation depth之后、PolicySetDigest之前编码，并由
invocation-local sealed binding于Prepare时封入linear custody journal；publication只推进journal相位，
Published后的全部terminal path只读该sealed值。不新增HandleType或Random私有kernel入口；普通block/store policy
继续显式选择普通return语义，unknown或attachment/access-shape不匹配在Endpoint publication/首个PTE effect
前拒绝。

RootImagePlan直接无兼容推进为v3/magic3，64-byte mapping record不扩长：permissions `u16`低octet的
bits0..2继续表示RWX且bits3..7为零，高octet编码闭集`MemorySecurityClass`，`0=Ordinary`、
`1=SystemSecret`、`2..255`拒绝。ELF/plan只声明
需求；`MachineBootRootProfile.root_image_plan_digest`对完整plan exact批准，root semantic verifier再
要求Entropy的stack、DRBG state/provisional digest与source scratch均为SystemSecret；sealed RX/RO、
只读StartupData与一页只承载Receive/result/descriptor的exact control scratch为Ordinary；初始
RootImagePlan除此之外不得有额外writable mapping。invocation期间的caller Ordinary bulk projection不属于
初始plan。SystemSecret boot mapping只允许zero-backed
`ZeroedPrivate`或`Stack`、RW+NX、Preserve+Wired并受明确SYSTEM charge；禁止file backing、DMA、
ReadBorrowed/general bulk、snapshot/clone/lore/debug/export。唯一bulk例外是上述exact one-page source
scratch到exact rng provider的WriteTransferred调用，不能按role以外的普通profile复用。

class必须由materializer机械贯穿`MappingObjectBinding`、object/layout/import/resident/materialization
digest与D90，SYSTEM MM import和后续pager/install只能接受全等class。为避免改变旧格式解释，目标切片
同时无兼容推进`LayoutMappingSet v5 -> v6`与`SOSMMI4 -> SOSMMI5`：mapping-set record在share mode后
编码`MemorySecurityClass:u8`并换`ScriptOS LayoutMappingSet v6\0`域；MM import object payload word 46
整个`u64`只允许`0=Ordinary`或`1=SystemSecret`且高56位必须为零，words 47..51继续为零，stream
magic/revision与transfer digest同步提升。page payload不重复class：materializer必须先从已认证
RootImagePlan/MappingObjectBinding/MemoryObject取得class并mint ResidentPageAuthority，stream writer随后才把
同一class写入object word 46；page的exact root/mapping locator只经registry唯一binding找到object。MM decoder
仅为private Candidate派生class，Ready/import composite再与既有resident claim逐页全等核对，绝不mint或
改写resident authority；查找失败或class不一致即拒绝。exact domain切换固定为：
此切片以ABI v5切片已经完成为前置，不能复用其版本号。ABI v5先把
`BootRootObjectSet v1 -> v2`、`BootMemoryObjectRegistry v1 -> v2`、
`BootCapacityJournal v2 -> v3`、`BootRootMaterialization v2 -> v3`、
`BootResidentRootSet v1 -> v2`、`BootMmHandoffCommit v1 -> v2`、
`BootMmMemoryControl v2 -> v3`与`BootMemoryImportOperation v1 -> v2`；SystemSecret随后再把
`ScriptOS ResidentPageHandle v1 -> v2`、`BootRootObjectSet v2 -> v3`、
`BootMemoryObjectRegistry v2 -> v3`、`BootCapacityJournal v3 -> v4`、
`BootRootMaterialization v3 -> v4`、`BootMaterializerRollback v1 -> v2`、
`BootResidentRootSet v2 -> v3`、`BootMmHandoffCommit v2 -> v3`、
`BootMmMemoryControl v3 -> v4`与`BootMemoryImportOperation v2 -> v3`。前一组直接编码
BoundExecutionContext/StartFact或其updated child receipt；后一组直接编码class或其updated child receipt。
rollback domain不编码ExecutionContext，故只在真正加入class-bearing object cleanup时升一次。禁止在任何
已经使用的domain下增加字段，也禁止为了减少golden重生把两个切片伪装成同一次换版。
传递换域规则固定为：仍在同一authority receipt/composite语义内解释changed child receipt的domain必须随
child再升一次；只把child digest当作opaque identity转运、且自身canonical schema与校验语义未变的外层
envelope保持版本。因而Registry/ResidentSet/MM composites升版，而下述InitialLayoutSeal、PM handoff与
BootGenerationMaterialized保持不变；不能按“字段里只有32-byte digest”机械决定。
ResidentPageHandle v2的private integrity tag在share mode后编码class，并在mint/install/resolve/attachment/
release/scrub处与MappingRecord及MemoryObject全等重查。
`InitialLayoutSeal v5`只封装新的opaque MappingSetDigest且自身canonical字段不变，故保留版本；若实现把class
逐字段加入seal则必须改升v6，不能两种解释并存。PM handoff不编码context/class，保持原domain。
`BootGenerationMaterialized v1`同样只封装已经换域的root-set digest且自身canonical bytes不变，故不升版；
实现不得因此漏升上述直接编码class或updated child receipt的domain。
`SOSMMI5`的transfer domain逐字固定为
`ScriptOS Boot Memory Import Substrate Stream v5\0`，不能只改magic/revision而沿用v4 digest。

**实现状态（2026-08-30）**：本节class链已经按上述版本一次硬切完成。当前只接受
RootImagePlan v3、LayoutMappingSet v6、SOSMMI5及列出的新digest domain；不存在旧decoder、隐式
Ordinary fallback或第二份MappingRecord class字段。该状态不解除Entropy/SystemSecret artifact、
FaultDispatchAuthority统一view epoch、D130 RetainedShared proof和完整十root generation的后续门。

现有`BootRootPolicy::allows_image_plan(header, startup)`目标接口必须删除，并在既有semantic-verification
流程中以一次authority-free联合门替代。调用点固定在全部root的RootImagePlan、经
`validate_image_bytes`得到的exact `StartupDataHeader`、InitialHandlePlan、resolved Endpoint graph及本root
DMA/non-DMA Endpoint bulk slices都完成解析和交叉引用校验之后、任何blueprint或materialization source
projection发布之前；输入是完整`RootImagePlanView + StartupDataHeader + InitialHandlePlanView + resolved
Endpoint graph + root DMA/bulk slices`，并继续将startup revision/NoEnvironment/EntryContractId与
MachineBootRootProfile exact compare。NORMAL C3认证graph必须形成闭合bijection：全代exact一个
`SOSRANDM` provider，该root必须恰有一个direct/nondelegated `SOSENTSR` client指向canonical rng provider；
任何孤立、缺失或重复的SOSRANDM/SOSENTSR都整代拒绝。随后才对同一root逐条检查Entropy的exact mapping
tuple、唯一Ordinary control page和唯一SystemSecret source transfer例外，不让kernel硬编码root index/role
表。VERIFY deterministic provider属于另一test BootGeneration/profile，不放宽NORMAL规则。
exact plan digest证明machine profile批准bytes，但不能替代这道联合semantic check；它是现有
`BootRootPolicy`的无权威helper/方法，不新增长期authority或第二份machine profile。

Entropy tuple具体为：唯一Stack为SystemSecret；恰有两条各一页的SystemSecret `ZeroedPrivate RW+NX`
（一条被唯一bulk profile点名为source scratch，另一条即DRBG state/provisional ring）；恰有一条一页Ordinary
`ZeroedPrivate RW+NX` control scratch；全部SealedImage/StartupData为Ordinary；无TLS/env、PrivateImage writable
data、额外ZeroedPrivate或DMA profile。source bulk必须是direct、nondelegated、WriteTransferred、exact
`SOSENTSR/v1` client target到canonical rng provider；任何第二条secret transfer或ReadBorrowed都拒绝。

`ProcessSelf` control snapshot、
non-DMA Endpoint bulk、DMA和未来debug/content-export必须在产生Buffer/pin/handle前拒绝SystemSecret；
默认bulk只接受Ordinary，唯一例外是Entropy联合门批准的exact source scratch。当前D90
仍缺generic typed AddressSpace reclaim与exact逐页scrub/recycle receipt；该债务清零前Entropy/Credential
artifact即使能构建也保持不可达，不能增加secret专用reclaim旁路。

D109还要求先将Native ABI无兼容推进至v5：StartCommit全链保留`WorkspaceGeneration`，
`ReceivedInvocationEnvelope v2`增加received Endpoint ObjectRef/Epoch。Entropy package只编译ABI v5；
不得从v4信封、InitialHandle槽位或payload猜这些domain事实。完整算法、health、reseed、quota和
NORMAL/VERIFY隔离见RandomInterface规格。
