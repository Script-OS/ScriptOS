# M1 双 VM boot source v2.0

> 状态：B1 线级规格，已有 shared 无权威 source/slot/control codec，**尚无生产
> producer/consumer 或运行验收**。本格式只供 D139 的一台
> SYSTEM VM 与一台预配置 normal VM 使用。旧 [boot slot v1.1](boot-slot-v1.1.md) 的
> 十一 root 健康解释不能用于本格式；实施时须以新 machine generation 硬切，不能在同一
> header 下尝试 v1 fallback。每个 VM 内的 canonical root/object 编码仍使用
> [BootBundle v1.1](boot-bundle-v1.1.md)，其 parser 不因此取得签名或启动权威。
> 2026-10-05 补充无环构建与 topology v3 的实际 kernel pair 批准；该补充尚未实现，旧局部
> topology v2 证据只证明当时值层合同，不覆盖本次新增批准。

## 1. 唯一选择与信任边界

每个 A/B 物理槽只放一份 M1 source；一个 source 按固定顺序包含 SYSTEM 和 normal
两份完整 BootBundle。槽签名覆盖整个 source 的 domain-separated digest，boot-control
的 LastGood/Candidate/InFlight 身份只指向这份完整 source。选择、回滚和 boot attempt
不能分别为两 VM 取槽：SYSTEM 来自 A、normal 来自 B 的组合没有合法身份。

新 machine-policy digest 必须在原 machine generation preimage 中绑定
`M1BootTopologyPolicyProfile::policy_digest()`、两个 workspace identity、两份稳定
kernel revision、各自 root/内存画像、受限 raw caller-domain roster，以及实际 protected
slot/resource 上限。slot/source 中随版本变化的 generation sequence、local bundle digest
和 source digest 不进入稳定 machine-policy digest；它们由本次签名槽核 exact 值。
磁盘自报的 workspace ID、topology digest 或签名 key ID 都不得扩张 machine policy。

M1 topology policy 摘要域推进为 `ScriptOS M1BootTopologyPolicy v3\0`。摘要先按 SYSTEM、
normal 顺序纳入 `VM kind:u8 || kernel_revision_digest:32 || kernel_plan_object_index:u32-le
|| kernel_plan_object_digest:32 || kernel_image_object_index:u32-le || kernel_image_object_digest:32
|| root_set_policy_digest:32 || role_count:u32-le || role_bytes`；再纳入 raw caller binding 数量
`9:u32-le`，并按固定的
SYSTEM Package、Identity、Credential、assembler、Audit，normal assembler、Audit、
VFS、Environment 顺序，对每项编码 `caller:u8 || domain:u64-le || operation_mask:u16-le`。
caller byte 为 `1..=9`；每个 domain 必须是不同的合法非零 caller domain，每个 mask
非零且只包含 raw-store 当前十个 operation 的位。这个顺序仅是机器策略摘要的 canonical
编码，不是运行时 role 索引；具体 domain 号和允许的 operation 子集由机器画像批准。
该值层合同本身不铸造服务身份、raw handle 或 Receive 授权，生产 consumer 必须核对真实
主体和 grant。

启动选择顺序仍为：HiveBase 验当前 machine policy/resource 与 trust roster，认证完整
slot header，按控制页 durable 提交本次 InFlight，再在已验证的受保护槽范围读 exact
source、重算 source 与两份 local digest，并验证两份 bundle 的 canonical layout 和
同一 generation sequence。随后在**任何 boot 设备授予 SYSTEM block driver 之前**，
完成两份 kernel plan/bytes 的 machine-policy 比对和物化所需字节的有界 immutable source
lease。SYSTEM 先启动；normal 可延后启动，但不得重新读取已交设备或从普通包补 seed。
HiveBase 不解释普通 root 权限和服务 DAG；每个 kernel 只能用自己的私有 handoff 核对
本地 bundle、M1 角色/画像、初始 grants、Foundation/seed Ready 与失败边界。

### 1.1 无环构建与局部批准输入

`kernel_revision_digest` 沿用现有 kernel artifact producer 的 exact 算法：
`BLAKE3-256("ScriptOS KernelElfPageTemplate v1\0" || stack_bytes:u64-le ||
page_table_bytes:u64-le || complete_kernel_ELF_bytes)`。对象索引不进入此 revision；
本次 local bundle/object 与 kernel binding 仍由签名 source 和私有启动回执另行核对。
完整 machine/topology policy 依赖两个最终 ELF，因此不能再作为这两个 ELF 的编译输入。

M1 的构建顺序为：真实 root artifacts → 受审阅的两 VM 局部 root/bootstrap 输入 → 两 kernel
ELF → exact kernel revisions → 唯一完整 machine manifest → HiveBase/boot 与两 local bundle、
source/raw。局部输入只含本 VM 实际消费的角色、workspace identity、root/grant/内存与 kernel
placement 等事实，不含自身或 peer ELF revision、完整 topology/machine digest，或任何由后继
工件派生的值。早期局部投影和后期完整 manifest 必须来自同一 provisioning source 并严格对账；
不增第二份运行时 policy、独立手填 revision 或旧格式兼容路径。

host 的 approved source 编码入口必须同时消费 SYSTEM 九根、normal 四根的完整 detached
build provenance，按各侧 canonical local root index 一一核对；缺失或多余证明拒绝。证明的
PackageRevision 必须与已核对的实际 root plan/context 和同一 Manifest 批准值一致，epoch 和
trusted key roster 只从该 Manifest 的 provenance policy 取得，并执行原严格验签。证明本身
不绑定 workspace；两 VM 使用同一 PackageRevision 时可复用同一有效证明，VM/context 的
批准仍由 bundle 核对门负责。detached 证明不加入 source 字节或改变 package identity；
本 host 门不代替真实工件 producer、boot 签名、私有 source lease 或运行授权。

HiveBase 在私有 execution/handoff 发布前按完整 manifest 比对实际 kernel revision、plan/image、
source、VM/workspace、attempt/lease。SoS 只从该 VM 的受保护 handoff 接收完整 machine/topology
绑定事实，独立复核自己编译的局部批准输入、实际 source/plan/image 和 exact VM/workspace/
attempt/lease，再沿本地回执保持同一完整 identity。普通 payload 的同值字段不能代替私有
handoff 的 owner、trap provenance 或授权；仅移除旧入口的 machine digest 比较不完成迁移。

完整 topology 的每 VM 批准须在同一个 `M1WorkspaceBootPolicyProfile` 中绑定真实 producer
派生的 revision 与 plan/image 两个非零 object digest，以及固定的局部 object 索引。索引来自
canonical 四 object/root 的本地布局：`plan_index = 4 * local_root_count`，`image_index =
plan_index + 1`，SYSTEM 为 36/37，normal 为 16/17；不重新编号或借另一 VM 的局部索引。
object digest 复用 `boot_object_digest` 的 kind/length/exact bytes 算法，分别使用
`KernelBootstrapPlan` 与 `KernelImageBytes`；不增加第二个摘要算法或审批实体。
source/runtime 不携带原始完整 ELF，不能由 header 声明的 revision 单独证明归一化 pair
与该 ELF 的关系。host 在生成批准及签名前从同一真实 ELF/构建参数重建并核对整组；HiveBase
在物化前重算实际 pair digests 并与批准索引/revision 全等，SoS 再核对应的私有 handoff。
仅验证 bundle 内部 object digest 自一致不等于 machine approval。

相同 ELF、stack/page-table 参数与固定局部索引确定同一 pair；仅换 generation sequence 会改变
bundle/source/kernel binding，不改变上述稳定批准。这不撤销 §1 的稳定/逐代分层。更换 kernel
ELF 或批准 layout 本来就需要新 machine generation。v3 只推进尚未生产的 topology policy 摘要
合同；source/slot/control v2 字节布局不变，旧 v2 topology 的局部 codec 证据保留原范围，
不能代签 v3 批准。生产工件只接受本代完整 policy，不探测旧摘要或旧健康解释。

B1 2.2/2.3 验收须保留实际构建依赖和 exact 工件：改变已批准 revision 或真实 ELF 任一侧而
不更新另一侧必须在物化前拒绝；跨 VM 的局部输入、source 或 handoff 不可互换；改变 bundle
generation sequence 不应改变同一组工件的稳定 machine policy。不能使用占位 revision、ELF
摘要排除区或二次构建后忽略不匹配来闭合。当前 codec/host fixture 不证明此工件门已通过。

### 1.2 完整 M1 machine-generation preimage

M1 使用同一 provisioning owner 产生的 `MachineGenerationManifest::new_m1`。它的完整
machine policy 在两份 kernel ELF 完成后才构造；完整 topology、任一侧最终 revision 或
machine digest 不得进入 SoS 编译输入。旧 `SingleKernel` 构造的 `SOS.boot-machine-policy.v5\0`
preimage 和字节顺序保持不变。M1 分支使用 `SOS.boot-machine-policy.v6\0`，其后紧接
`tag:u8=2`，再按以下顺序编码：

1. 共同字段：`machine_policy_epoch:u64-le`、`block_resource_digest:32`、
   `logical_block_bytes:u32-le`；control page 0、control page 1、A slot、B slot 的
   `(start_lba:u64-le, block_count:u64-le)`。
2. SYSTEM 的三个 kernel placement windows，然后 normal 的三个 windows；每个 window 为
   `(start:u64-le, end:u64-le)`。
3. SYSTEM device aperture `(start:u64-le,end:u64-le)`、
   `candidate_attempt_ceiling:u32-le`、`trusted_key_count:u32-le`，再逐项编码
   `key_id:32 || public_key:32`。
4. 既有 provenance component：`epoch:u64-le || key_count:u32-le || reserved:u32-le=0`，
   然后按 key ID 严格递增编码每项 `key_id:32 || public_key:32`；再接唯一
   `M1BootTopologyPolicyProfile` v3 digest、最后的 104-byte canonical `CatalogBinding`。

M1 topology digest 固定 SYSTEM/normal 顺序，包含两侧 workspace/root policy、已批准的
kernel revision、plan/image object 索引及 digest、roles 和 raw caller bindings。generation
sequence、source digest、local bundle digest不属于稳定 machine-policy preimage，仍由签名
slot/source 与启动回执核对。这里不改变任一 bundle/object digest 算法。

SYSTEM 与 normal 位于不同 VM，二者 GPA placement windows 可以重叠。SYSTEM aperture 只按
SYSTEM kernel windows 检查；这不放宽 HPA reservation、物理 backing 或 owner 排他规则。
`MachineGenerationManifest::boot_service_set_policy()` 与
`kernel_bootstrap_profile()` 对 M1 返回 `None`；旧 C3/C4 root-set、placement、image 与
formal entry 消费者必须用原错误路径拒绝 M1，不能默取 SYSTEM profile。现有
`M1BootSourcePolicy::from_manifest(manifest, generation_sequence)` 是 source parser 使用的
既有投影：从该 manifest 取 topology digest、两侧 workspace ID 与受保护 slot 总容量，再
接收当前 generation sequence。它不新增 DTO，不验签，也不授予读盘或启动权限。

Machine manifest 对槽容量按分支校验：旧 `SingleKernel` 使用 `BOOT_SLOT_BUNDLE_OFFSET` 与
单 bundle `MAX_BOOT_BUNDLE_BYTES`；M1 使用 source slot offset 4096 和
`MAX_M1_BOOT_SOURCE_BYTES`，其中上界为
`2 * MAX_BOOT_BUNDLE_BYTES + 8191`，并要求至少容纳 4096-byte source header block。M1 的
source parser 再按 `4096 + exact_source_bytes` 检查真实受保护槽总容量。不得先用旧单 bundle
上界拒绝合法的双 bundle source，也不得把格式上限当作当前机器槽的可用容量；例如本机
QEMU 每个 protected slot 的 32 MiB 限制仍更窄。

## 2. Slot v2 header 与 control

槽仍有 4096-byte header block，source 固定从槽内 offset 4096 开始。v2 header 沿用
v1 的 256-byte 字段位置、Ed25519 strict signature over `[0,128)`、reserved/zero
规则、A/B 写入与 Flush 顺序，但作以下**成组**更换：

| offset | bytes | v2 字段 | 唯一规则 |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSSLOT2` |
| 8 | 2 | version | `2` |
| 32 | 8 | generation_sequence | 非零，等于 source 和两份 local bundle |
| 40 | 8 | source_offset | `4096` |
| 48 | 8 | source_bytes | exact source 长度，checked end 不越机器批准的 slot |
| 96 | 32 | source_digest | 下述 v2 digest，非零 |

其它字段、物理槽代际、签名 key 和零保留区位置与 v1 header 一致。v2 不以
`BootBundle v1` digest domain 签整个 source。exact source digest 为：

```text
BLAKE3-256("ScriptOS M1BootSource v2\0" || source_bytes:u64-le || exact_source_bytes)
```

boot-control 保留原两个 4096-byte 页及 64-byte slot identity 布局、CRC、commit marker、
LastGood/Candidate/InFlight 原操作语义，但 magic/version 硬切为 `SOSBCTL2`/`2`；
identity 的 bytes/digest 在 v2 下始终表示**完整 source**。其长度上界由 v2 格式上界
与 machine slot 共同收窄，不能继续以单 bundle 的 64 MiB ceiling 判断，也不能把
v1 control identity 指向 v2 slot。control 中的 machine-policy epoch/digest 必须等于
本代新 policy，任何旧 control/slot 混合均在副作用前拒绝。
shared codec 在 slot header、control identity 和 source parser 复用同一个最大 source
长度 `2 × MAX_BOOT_BUNDLE_BYTES + 8191`，并在 slot/control 的 machine-supplied
容量内检查 `4096 + source_bytes`；最短完整 source 必须至少有 4096-byte envelope
header。control 页仍只提供 CRC/commit marker 完整性，不能代替签名槽、当前机器策略
或启动 attempt 的私有授权。两页恢复选择必须先用当前 machine-policy epoch/digest
和 Candidate attempt ceiling 逐页过滤，再在可接受页中选唯一最高 record generation；
较新的旧策略页不得遮蔽较旧的当前策略页；同策略同代际双页仍拒绝。shared 的
`select_for_policy` 只执行此数据过滤与选择，参数须来自已准入的机器策略，不能由
控制页自报。

## 3. Source v2 canonical bytes

全部整数 little-endian。source 恰为 header、zero padding、SYSTEM bundle、zero padding、
normal bundle；无其它条目或尾部。header 192 bytes；SYSTEM 起点固定 4096，normal
起点为 SYSTEM bundle exact end 向上对齐到 4096，source exact end 是 normal bundle
exact end。两份 bundle 各自不超过其 v1 64 MiB 格式上限；总长度经 checked arithmetic
且必须装进**本机器**的 protected slot。现有 QEMU profile 每槽只有 32 MiB，producer
须按两份真实 ELF/plan 总量预检，不能把格式上界当作已通过的资源预算。

| offset | bytes | 字段 | v2 规则 |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSM1SRC` |
| 8 | 2 | version | `2` |
| 10 | 2 | header_bytes | `192` |
| 12 | 4 | flags | `0` |
| 16 | 8 | source_bytes | 等于收到的 exact slice 长度 |
| 24 | 8 | generation_sequence | 非零，与签名槽相等 |
| 32 | 32 | topology_policy_digest | 等于本代 machine-approved M1 topology digest，非零 |
| 64 | 8 | system_workspace_id | 等于本代 SYSTEM profile 的 exact ID，非零 |
| 72 | 8 | normal_workspace_id | 等于本代 normal profile 的 exact ID，非零且不同 |
| 80 | 8 | system_offset | `4096` |
| 88 | 8 | system_bytes | exact SYSTEM BootBundle 长度，非零 |
| 96 | 32 | system_digest | BootBundle v1 domain-separated digest，非零 |
| 128 | 8 | normal_offset | `align_up(system_offset + system_bytes, 4096)` |
| 136 | 8 | normal_bytes | exact normal BootBundle 长度，非零 |
| 144 | 32 | normal_digest | BootBundle v1 domain-separated digest，非零 |
| 176 | 16 | reserved | 全零 |

`[192,4096)` 与两 bundle 间隙全部为零；任何溢出、重叠、别名、非 canonical
padding、隐藏尾部、未知 flags/version、零 digest、重复 workspace ID 或 digest 不符
均拒绝整个 source。两份 local bundle 各自必须通过原 strict parser 的唯一 PM genesis、
唯一 kernel pair、对象/依赖/序号检查；同一 role ID 在不同 VM 的局部命名空间可重复，
但不能借表索引跨 VM 引用对象或依赖。source 顶层的 VM 顺序和 workspace ID 还须由
签名 machine profile 逐项核对，不能以等值 digest 代替 VM kind/身份检查。

每份局部 bundle 的 PM Entry/Ready 使用既有 PM contract；其 RootImageBytes 中的
StartupData v2 必须为 `NoEnvironment`、无 provisioning、**恰好一个** argv：SYSTEM
为字节串 `system`，normal 为 `normal`。它仅选择同一个 M1 PM ELF 的本地协调窗口，
不是 VM 身份或授权来源。初始 handle plan 的 slot 0 为 `ProcessSelf`，slot
`1..root_count-1` 为依序指向本地 root index 的预封 `RootStartPermit`，slot
`root_count` 为 `BootMonotonicClock`；SYSTEM 的 `root_count=9`，normal 为 `4`。
完整机器 profile、局部 bundle 和 PM 消费端须对同一 VM kind、StartupData 与 grant
窗口全等核对；缺失/未知/多余 argv、旧 C3/C4 grant 数或跨本地 root 引用在 PM 获得
任何 permit 前拒绝。两份 PM 的原 ELF/package identity 可以相同，但包含 argv 的
RootImageBytes digest 按 VM 各自批准。旧 C4 无 argv 的 PM Entry 只属于历史 generation。

QEMU 的 M1 PM 机器输入在 `machines/qemu-virt-m1-c3.rs` 明确分配
`grant_policy_revision=4`，两侧都使用有限的 `12000 * 10_000_000` ticks launch
window，以及逐 handle 的 `u64::MAX / 2` ticks deadline window。它们是本机器的
批准值，不是 source v2 的通用默认值；producer 与 profile projection 必须逐项
全等核对，不接受调用方提供的 revision、timeout 或 publication 覆盖。只有本地
clock slot 发布既有 BootMonotonicClock machine facet，其余 slot 不发布 facet；
ProcessSelf 的 snapshot 权限和 clock 的 ReadNow 权限各使用既有 operation budget
`1`。这些值的完整双 VM 资源与 guest 验收仍归 B1，不以 host artifact 成功替代。

### 3.1 QEMU 本地 MM 合同

QEMU 的早期机器语义输入在 `shared::system_boot` 中把本地 RootRoleId、MM 操作子集
和 exact client Endpoint 放在同一条 `M1MmClientContract` 中。RootRoleId 沿机器语义
角色分配，assembler 为 `11`；它不等于 M1BootEntryRole 的摘要 byte，也不等于本地
root index。SYSTEM 的角色顺序为 `[1,2,3,4,5,6,7,8,11]`，normal 为 `[1,2,3,11]`。

| 角色 | SYSTEM index | normal index | MM client slot | SystemMemory operations |
|---|---:|---:|---:|---|
| PM/MM/Audit | 0/1/2 | 0/1/2 | 无 | 无 |
| block/rng | 3/4 | 无 | 4 | ReserveDeviceLayout、AcquirePinnedDmaWindow |
| raw/Entropy | 5/6 | 无 | 4 | AcquireBulkBufferWindow |
| Package | 7 | 无 | 4 | AcquireBulkBufferWindow、Reserve/Commit/Decommit/ReleaseAnonymous |
| assembler | 8 | 3 | 4 | AcquireBulkBufferWindow、Reserve/Commit/Decommit/ReleaseAnonymous |

Package 的 retained catalog heap、assembler 的 preparation heap 及它们既有的 typed
bulk client 是本表的消费者依据；不因此完成新 ordinary launch 或 assembler 主链。
normal 的 Endpoint 只指本 VM 的 MM，不取得 SYSTEM MM、Device 或 MemoryControl。
操作子集从同一 typed 表派生，禁止截取旧 C3/C4 表或从请求 payload 选择表。

MM Ready 使用独立域 `ScriptOS M1 Local MM BootRegistry ReadyContract v1\0`，在既有
MM contract 的逐 index role/operation、五个自身 handle、import/interface 与
MemoryControl vocabulary 后，追加 `u8(system)` 和每条 client Endpoint 的 little-endian raw u64
（无 client 编为 INVALID/0）。它显式采用现有 import schema 6、SystemMemory v3 和
MemoryControl v4；摘要不随 Cargo feature 选择旧七/十一根语义。MM 的五 grant 形状
保持 ProcessSelf、BootMemoryHandoff、MemoryControl、Clock、provider Endpoint，沿
本机器显式 revision 5 和逐 record policy；local index 1 的 image object 固定为 7。
StartupData 仍为 NoEnvironment、无 provisioning、零 argv。两侧 Ready 不同，包含
Ready 的 package revision 分别批准。

M1 MM Entry 先沿 kernel 的 ImportWindowDescribe 验证 stream 并 stage 到原 owned
registry；初始表 trap preflight/Ready 前按完整 root count、逐 index 和 exact role
核对本地表，随后返回同源 operations/Ready。请求仍经原 Active、direct Receive、
origin/current sender、generation/workspace/package 身份门，不凭 role byte 或 argv
授权。完整 machine producer 与本地 kernel adapter 必须在实际批准的局部输入中消费
同一表；当前局部 MM artifact/Entry 交付不表示旧 kernel 已切换，也不完成资源/guest
或 seed failure 验收。

## 4. 消费与 lease 闭包

HiveBase 仅在**完整 source**验签、digest、两 bundle canonical、machine topology
及两份 kernel plan/bytes 比对成功后，铸造 attempt/slot/source digest 绑定的私有
authenticity 与 source lease facts。该 source 由 HiveBase 唯一持有，普通 VU 不可映射，
DMA 已 quiesce，且两个带 VM kind、workspace ID、local digest/bounds 的只读借用都指向
同一已认证不可变字节；任何普通 IPC 中的同值结构都不是 lease。一个 VM 的 resident
回执不能撤销另一 VM 尚未使用的来源。v1 的 `CommitMaterialized` 将**整份** source
物理关闭并与唯一 `InventoryFrozen` 联合提交，不能直接复用作 M1 的本地 terminal。
M1 **成功**的本地 resident terminal 在同一个不可失败提交中只关闭该 VM 的 source
aperture/借用、撤销该 VM 的 G-stage 映射并完成 fence，同时提交该 VM 的
`Bound -> Frozen` 和 exact local release ack；不 scrub/释放 HiveBase 仍持有的父 backing。
该 VM 只有收到本地 release ack 与 Frozen 双收据并核对 resident、VM kind、workspace
ID、local digest 后才能推进 `RootsMaterialized`、交 PM。SYSTEM 的 PM 不等待 normal 物化。
**失败**的本地 cleanup terminal 先以原 rollback receipt 证明本地页/authority 已关闭，
再取得 local rollback ack 与 `BootInventoryFailedReceipt`；它只清理该 VM 的 ledger，
不得进入 Frozen、`RootsMaterialized` 或 PM handoff。
每个本地借用以 `(boot_attempt, physical_slot_generation, source_lease_epoch,
source_digest, VM kind, workspace ID, local offset, local bytes, local digest)` 为不可混用的
身份；父 lease 只由 HiveBase 保管。每个 VM 的状态从 `Unused` 至多一次进入 `Borrowed`，
再由对应 kernel 的 exact success 或 rollback closure 进入带结果的 `Closed`。整代启动
失败时，尚为 `Unused` 的 normal 借用由 HiveBase 在原 attempt 失败清理中关闭；这只
产生 unused-abort 的父 source 清理事实，不产生本地 Frozen、`RootsMaterialized`、
`BootInventoryFailedReceipt` 或伪 kernel 回执。父 lease 仅在两项均到达各自合法终态、
全部 reader 和 DMA 均已关闭后
才物理释放或 scrub；此动作不补造第二份本地 Frozen。local terminal 的幂等键至少
包含上述借用身份、本地 BootGenerationId、exact resident `operation_digest` 与 root-set
digest，或 exact rollback digest 与零 root-set 字段；父释放另以 attempt/source epoch/
outer digest 和两项 typed local closure
digest 为幂等键。同值重试查询原 outcome，不产生第二借用或第二次释放。
中途失败必须保留唯一回收 owner，并按原 attempt/epoch/VM kind/local digest 继续或
fail-stop；不能重新读盘补造 normal 回执或以 SYSTEM 的回执释放 normal 字节。

SoS 两个 kernel 各自铸造本地 BootGenerationId，绑定 machine topology、workspace
identity、outer source 与 local bundle digest、source epoch。仅前三项 PM/MM/Audit 属
Foundation health closure；其余固定 seed 的预封 StartPermit 必须在本地 Audit collecting
Ready 后按 machine 依赖消费。seed 死亡停止对应就绪/上层图，不写 Foundation root 死亡；
普通 package launch 不得构造 seed。具体 owner 表、grants、Ready/D90 与双 VM 内存
预检是 B1 2.3 的生产 consumer 门，本规格本身不声称通过。

Candidate 只有在**同一 source identity** 的 SYSTEM/normal 两套本地成功 closure、
两侧 machine-required Foundation 与固定 seed Ready、原持久 store recovery 完成且 durable
boot acceptance receipt 提交后才可提升 LastGood。单侧 `Frozen`、SYSTEM FoundationReady、
父 source 释放、或某个 loader 的配置 `last-usable` 均不能单独提升；失败仍按原 InFlight/
attempt 处理。B1 生产 consumer 须将 exact required Ready 集合与持久验收点实现并验证，
不得沿用旧十一 root mask 的健康解释。

## 5. 实施与拒绝语料

同一代 producer/consumer 必须同时切换 machine-policy preimage、slot/control/source
parser 与签名器、A/B 选择、boot source buffer/lease、两 kernel handoff 和本地分类消费。
先以无权威 codec/negative corpus 验证错版本、旧 v1 十一 root header、混搭 A/B、
错 topology/ID/序号、交换两 bundle、单份损坏、长度/算术/零 padding、超机器 slot、
重复借用或提前释放；再以真实工件和故障点证明同一源两 VM 的 owner/资源闭包。
编码和 host 验证不能代替签名 raw、两 kernel、guest Ready 或同盘重启。
