# BootService bundle v1.1

> 状态：**versioned normative specification**。本文固定 persistent raw boot slot 中
> `BootServiceSet` 的 canonical **内层**编码。外层 slot 的签名、key roster、A/B durable
> commit 与 rollback floor 由 [`boot-slot-v1.1.md`](boot-slot-v1.1.md) 固定；实现不得因为
> 内层 digest 通过就宣称 bundle 已认证。
>
> 当前边界（2026-08-30）：§2.6 固定的RootImagePlan v3/SystemSecret与KernelABIRevision 5已经完成
> closed-world格式硬切。Rust producer/decoder只接受v3，五个已构建root也已用显式
> `MemorySecurityClass::Ordinary`重建；v1/v2 plan不保留decoder。这个事实只证明格式和当前五份
> 普通artifact闭合。另有一份固定ReadyFailed、未进入roster的Entropy SystemSecret哨兵artifact，只证明
> 专用ELF/plan/machine-policy静态形态。C3的目标是PM/MM/block/virtio-rng/raw-store/Entropy exact六根，
> 但当前仍须先闭合D90 production closure与Entropy真实Ready/service loop，再形成六根aggregate、signed
> bundle与runtime；不能把哨兵计为已Ready。Package Store/Identity/Credential/bootstrap assembler只在C4
> 的新generation中与前六根原子形成exact十根并闭合首个普通workspace。

发布名遵循 [`../versioning.md`](../versioning.md)。header `version = 1` 与 digest domain
中的 `v1` 都表示 major family 1；本次命名为 v1.1 不改变 bundle bytes。

唯一 Rust wire source 为 `crates/shared/src/boot_bundle.rs`；SoS 的真实性/对象完整性
consumer 为 `crates/sos-kernel/src/boot_generation.rs`。两者都不是 slot 签名权威。

## 1. 信任与状态边界

启动链必须严格分为四步：

```text
raw slot bytes
  -> HiveBase slot bounds + authenticity/rollback verification
  -> read-only boot source lease + BootBundleAuthenticityReceipt(exact digest/attempt/slot/trust)
  -> HiveBase canonical KernelBootstrapPlan verification + exact kernel materialization
  -> decision-hart-pinned SoS kernel entry from the same signed source
  -> SoS canonical structure/object/root-plan verification + local BootGenerationId mint
  -> private inventory Bind(exact generation + source/policy/inventory provenance)
  -> bounded capacity preflight + resident root materialization receipt
  -> source release/boot reader closure + complete authority reconciliation + inventory Frozen
  -> PM-first local BootGeneration publication
```

- bundle 中不存在可自行声明 authority 的 `BootGenerationId`。header 的
  `generation_sequence` 是被签名的 rollback-policy 输入；它不是 handle，也不能单独防止
  回滚。
- `BootGenerationId` 由 SoS generation authority 在真实性与全部语义验证通过后铸造，
  并永久绑定 receipt 的完整 256-bit bundle digest。内核现有 `u64` 值只是 boot attempt
  内的 opaque generational identity，不是 digest 截断值，也不得从磁盘字段直接构造。
- `BootBundleAuthenticityReceipt` 只能从 HiveBase→SoS 的认证私有 handoff 消费；VU bytes、
  Native ABI、普通 IPC 或一个同值 Rust struct 都不能铸造 receipt。
- bundle 全局必须恰有一份 `KernelBootstrapPlan` 和一份 `KernelImageBytes`。HiveBase 只解释
  这两个对象的 canonical load-ready/W^X/bootstrap 语义，并以 machine policy 物化当前 SoS
  kernel；`RootProcessSpec`、initial grant 和服务 DAG 仍只由已经运行的 SoS 解释。SoS 随后对
  exact same source 独立重算 kernel pair 与全部 root 语义，不能因为 HiveBase 已启动 kernel
  就跳过 bundle/object digest 或 policy 绑定。
- authenticity receipt 不是 immutable-memory lease。HiveBase 必须让 exact bundle source 在
  SoS root 物化期间保持 boot-only/read-only、普通 VU 不可见且不受设备 DMA 写入；SoS 以
  借用的 `BootGenerationMaterializationSource` 从这些 exact bytes 复制并 seal。blueprint
  不含 bytes/offset，绝不能在 source 释放后触发二次 disk/package/QEMU-loader 读取。
- 私有 handoff 另行铸造 `BootBundleSourceLeaseReceipt(boot_attempt,
  physical_slot_generation, source_lease_epoch, bundle_bytes, bundle_digest)`；其中 epoch 是
  HiveBase runtime lease identity，不写入本格式。SoS 要求它与 authenticity receipt 的其它
  四项全等。Rust materialization source 不实现 Clone/Copy，由短生命周期
  `BootGenerationMaterialization<'source, 'ledger>` 事务独占；事务成功产生 resident receipt
  后消费 source 并结束，长期 ledger 不携带 source lifetime，buffer 才能真实回收。这只能
  防普通内存生命周期错误，DMA/read-only 性仍必须由 HiveBase lease authority 保证。
  SoS 在 boot attempt 内保留已消费 epoch 的单调高水位；pre-publication rollback 不回退它，
  后续 begin 拒绝 `epoch <= high_water` 并把未消费 source 返还给 handoff owner。
- 全部 Wired root 的 page/PTE/layout/object identity 联合提交并产生绑定 source epoch 与
  bundle/root digest 的 resident materialization receipt 后，HiveBase 才可撤销 source lease
  和 boot reader。中途失败先撤销未发布 materialization 并 scrub 私有页，不能以重新 hash
  当前磁盘内容补造回执。
- HiveBase 只认证 exact slot/range/bytes 与 machine trust/rollback policy；SoS 才解释
  `RootProcessSpec`、对象类型、DAG、ABI、布局与 initial grants。语义验证失败发生在 `Bound`
  以前；绑定后的物化/closure/reconciliation失败则使同一 inventory 进入 `Failed(reason)`。
  只有 exact `Frozen` receipt 才允许 PM handoff 或普通 driver/lease。

## 2. 基本编码

- 全部整数为 little-endian unsigned integer；不允许 native-layout transmute。
- v1 只接受本文定义的 exact `version/size/flags`；unknown flag、非零 reserved、额外尾部、
  表重排和非 canonical padding 全部拒绝。ScriptOS 不为旧格式保留兼容 parser。
- 所有 checked arithmetic 在形成 slice 前完成。v1 M1 ceiling：bundle ≤ 64 MiB、root
  1..=16、dependency ≤ 64、object 6..=64。六个对象的下界来自至少一个 root 所需的三种
  plan、一份 `RootImageBytes` 与全局唯一 kernel pair；不能通过 kernel/root object alias 降低。
- metadata 表 8-byte 对齐，payload 起点 4096-byte 对齐；canonical padding 必须全零。

### 2.1 Header（96 bytes）

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSBNDL1` |
| 8 | 2 | version | `1` |
| 10 | 2 | header_bytes | `96` |
| 12 | 4 | flags | `0` |
| 16 | 8 | bundle_bytes | 必须等于收到的 exact byte slice 长度 |
| 24 | 8 | generation_sequence | 非零；只作为已认证 rollback 输入 |
| 32 | 4 | root_count | `1..=16` |
| 36 | 4 | dependency_count | `0..=64` |
| 40 | 4 | object_count | `6..=64` |
| 44 | 4 | reserved | `0` |
| 48 | 8 | root_table_offset | canonical 值 `96` |
| 56 | 8 | dependency_table_offset | root table exact end |
| 64 | 8 | object_table_offset | dependency table exact end |
| 72 | 8 | payload_offset | object table end 向上对齐到 4096 |
| 80 | 8 | payload_bytes | `bundle_bytes - payload_offset`，非零 |
| 88 | 8 | reserved | `0` |

### 2.2 RootProcessSpec record（64 bytes）

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | root_role_id | generation 内唯一、非零；不是路径/包名/PID |
| 8 | 4 | flags | bit0=`PM_GENESIS`；其它 bit 必须 0 |
| 12 | 4 | kernel_abi_revision | 必须由 SoS 与当前 exact ABI 核对 |
| 16 | 4 | root_image_plan_object | 必须引用 `RootImagePlan` object |
| 20 | 4 | execution_context_object | 必须引用 `ExecutionContext` object |
| 24 | 4 | initial_handle_plan_object | 必须引用 `InitialHandlePlan` object |
| 28 | 4 | first_dependency | 本 root 在 dependency table 的 canonical 起点 |
| 32 | 4 | dependency_count | 本 root 的 `StartAfter` 项数 |
| 36 | 28 | reserved | 全零 |

root table 必须恰有一个 `PM_GENESIS`。PM 的 dependency_count 必须为 0；其它 root 即使
没有服务依赖，也只能在 PM 已 StartCommit 后由 PM 持有的 exact permit 启动。role ID、
object index 和依赖均不允许靠字符串或表外 fallback 解析。

### 2.3 Dependency record（8 bytes）

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 4 | depends_on_root_index | root table index；不得指向自身、越界或在同一 root 内重复 |
| 4 | 4 | reserved | `0` |

各 root 的 `[first_dependency, count)` 必须按 root table 顺序无空洞、无重叠地覆盖整个
dependency table；完整 `StartAfter` 图必须无环。表顺序不是调度策略，只是 canonical
编码。

### 2.4 Object record（64 bytes）

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 2 | kind | `1=RootImagePlan`、`2=ExecutionContext`、`3=InitialHandlePlan`、`4=RootImageBytes`、`5=KernelBootstrapPlan`、`6=KernelImageBytes` |
| 2 | 2 | flags | `0` |
| 4 | 4 | reserved | `0` |
| 8 | 8 | offset | 位于 payload；8-byte 对齐 |
| 16 | 8 | bytes | 非零，checked end 不越 bundle |
| 24 | 32 | object_digest | 下述 domain-separated BLAKE3-256；不得全零 |
| 56 | 8 | reserved | `0` |

object records 必须按 offset 严格递增。第一个对象从 `payload_offset` 开始；后续对象从
前一对象 end 向上对齐到 8 bytes 后开始；对象间及末尾对齐 padding 全零，最后一个对象的
aligned end 必须恰等于 `bundle_bytes`。因此同一语义只有一个 canonical byte image，不能
用重叠、别名、隐藏尾部或 parser 差异制造 polyglot bundle。

object digest 的 exact 输入为：

```text
BLAKE3-256(
  "ScriptOS BootObject v1\0" ||
  kind:u16-le || bytes:u64-le || exact_object_bytes
)
```

object table 中必须恰有一个 kind 5 与一个 kind 6；`KernelBootstrapPlan` 只能引用该
`KernelImageBytes`，root plan 只能引用 kind 4，任何 kernel/root 交叉引用或同 index alias 都失败。
每个 root 引用的三种 plan object 必须与字段规定的 kind 完全一致。root 对象的唯一
Rust decoder source 为 `crates/shared/src/boot_root.rs`，kernel 对象的唯一 decoder source 为
`crates/shared/src/boot_kernel.rs`；下列 schema 与 cross-object
语义全部通过才产生 `SemanticallyVerifiedBootBundle`。该值仍**不能**自行产生
StartPermit、`BootGenerationId` 或 inventory binding：resident/handle/object capacity
必须先由真实 authority 全量 preflight，实际对象 generation 与 InitialGrantDigest 也只能
在不可失败 commit 中铸造。

### 2.5 KernelBootstrapPlan object

SoS kernel 的构建输入可以是 ScriptOS Native ELF。进入slot的是position-independent page template；
HiveBase不解析ELF、不查symbol也不应用relocation。kernel image可保留一张由image digest覆盖、由
formal `_start`在任何Rust前应用的canonical `R_RISCV_RELATIVE`表；它只修正kernel内部静态指针，
不解析依赖、不绑定外部symbol，也不授权普通root使用runtime relocation。builder必须证明所有
source-bearing mapping在任意获准group base下仍保持正确相对引用。

当前canonical offline builder只接受ELF64 little-endian、RISC-V integer `lp64`、zero-based
`ET_DYN`，entry必须落在唯一RX load segment；拒绝`ET_EXEC`、imports、symbol relocation及除
`symbol=0, R_RISCV_RELATIVE`以外的任意section/dynamic relocation。允许表必须不超过4096项、24字节
定长、offset严格递增且8字节对齐，target完整落在RW+NX image mapping，addend指向某个image mapping，
无重复或溢出；否则拒绝。builder同时拒绝未知ELF flags、W+X、非R load、
非power-of-two/page alignment、file/memory越界以及
page-normalized segment overlap。每个`PT_LOAD`归一化成完整4KiB页：R/RX成为`SealedImage`，
有file bytes的RW成为`PrivateImage`并规范化BSS/tail为零，纯RW NOBITS成为`ZeroedPrivate`；source
records按mapping顺序无缝打包。stack与page-table arena由显式builder policy追加，不能从ELF猜测。
ELF必须以唯一global absolute `SOS_BOOTSTRAP_MIN_STACK_BYTES`声明page-aligned nonzero最小stack；
builder policy只能选择不小于该值的实际stack，不能把调用方偏好覆盖为更小值。该symbol只供离线
producer消费，不进入page template、bootstrap ABI或运行时symbol lookup。

producer与entry必须解释同一组边界，不能分别相信section name和linker symbol。formal kernel因此必须
唯一提供`__formal_image_start/end`、`__formal_rela_dyn_start/end`、`__formal_got_start/end`和
`__formal_data_start/end`；它们分别与zero entry/完整load-image上界、唯一`.rela.dyn`、唯一`.got`和
唯一`.data`的address/end精确相等。非空表只允许一个raw `SHT_RELA` section，`sh_entsize=24`且
link/info符合canonical dynamic-symbol表；任何其它或空的`SHT_REL/SHT_RELA/SHT_RELR`、PLT relocation
section都失败关闭。`.rela.dyn/.got/.data`的section file offset与virtual address还必须落在同一个
合规`PT_LOAD`，并满足`sh_offset - p_offset == sh_addr - p_vaddr`；只分别证明file range和VA range
“都在某段内”会形成host验证字节与entry实际读取字节的双视图，禁止进入page template。空RELA表仍
必须保留同一组exact bounds且start=end，不提供省略symbols的兼容形态。

所有formal image、RELA、GOT与data linker bounds的起止值都必须8-byte aligned；RELA长度还必须为
24-byte整倍数。offline producer必须执行与formal entry相同的边界检查，避免生成入口必拒绝的
page template；空RELA仍要求其相等的start/end符合对齐条件。

formal linker保留的`.got[0] = _DYNAMIC`不是canonical self-relocation记录，只允许作为inert loader
metadata留在page template。producer必须精确核对该槽等于link-time `_DYNAMIC`、没有relocation target
指向它，并拒绝`DT_NEEDED`、`DT_PLTGOT`、PLT/JMPREL、TEXTREL及任何动态loader消费者。`_start`不得
修正或读取该槽；除sealed RELA表列出的target以外，builder与运行时都不得隐式修补其它地址字。
v1 formal link contract固定`-z norelro`，producer拒绝`PT_GNU_RELRO`；只有同时实现relocation后的
`.got` PTE降权并提升loader policy，才可以重新声明RELRO。
builder输出后立即以shared decoder交叉验证plan/image长度，CLI用create-new写两个结果，第二个写入
失败时撤回第一个，禁止静默覆盖已有artifact。

header 为 128 bytes，随后紧接 `mapping_count` 个 64-byte records；object 长度必须恰为
`128 + count*64`：

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSKERN1` |
| 8 | 2 | version | `1` |
| 10 | 2 | header_bytes | `128` |
| 12 | 4 | flags | exact `POSITION_INDEPENDENT=bit0 | LOAD_READY=bit1 | WIRED_ONLY=bit2` |
| 16 | 2 | mapping_record_bytes | `64` |
| 18 | 2 | execution_class | `1=NativeRv64Integer` |
| 20 | 4 | kernel_abi_revision | exact `1=ScriptOsKernelImageAbiRevision` |
| 24 | 4 | bootstrap_abi_revision | exact `1=KernelBootstrapAbiRevision`；机器状态见 [`kernel-bootstrap-abi-v1.1.md`](../kernel-abi/kernel-bootstrap-abi-v1.1.md) |
| 28 | 4 | loader_policy_revision | exact `1=HiveBaseKernelLoaderPolicyRevision` |
| 32 | 4 | mapping_count | `4..=12` |
| 36 | 4 | kernel_image_bytes_object | 引用全局唯一 `KernelImageBytes` |
| 40 | 4 | entry_mapping_index | 指向 RX `SealedImage` |
| 44 | 4 | stack_mapping_index | 指向唯一 `BootstrapStack` |
| 48 | 4 | page_table_mapping_index | 指向唯一 `BootstrapPageTables` |
| 52 | 4 | placement_group_count | exact `3`：kernel image / stack / VS page tables |
| 56 | 8 | entry_offset | 位于 entry mapping，至少 2-byte aligned |
| 64 | 8 | initial_sp_top_offset | exact等于stack `memory_bytes`；HiveBase从其下方选择v1 nonzero padding |
| 72 | 8 | reserved | `0` |
| 80 | 32 | kernel_revision_digest | nonzero，标识 exact kernel build/toolchain policy output |
| 112 | 16 | reserved | 全 `0` |

mapping record 与 root plan 同样为 64 bytes，但使用独立 kind：

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 2 | kind | `1=SealedImage`、`2=PrivateImage`、`3=ZeroedPrivate`、`4=BootstrapStack`、`5=BootstrapPageTables` |
| 2 | 2 | final_permissions | bit0 R、bit1 W、bit2 X；其它 0，W+X 永禁 |
| 4 | 4 | placement_group | image kinds 必须为 0，stack=1，page tables=2 |
| 8 | 8 | relative_offset | page aligned；stack exact等于`guard_low_bytes`，page tables为0 |
| 16 | 8 | memory_bytes | nonzero、4KiB multiple |
| 24 | 8 | alignment | power-of-two，至少 4KiB；group base按组内最大 alignment选择 |
| 32 | 8 | source_offset | image kinds 在 `KernelImageBytes` 内的 canonical packed offset；zero/stack/page tables为0 |
| 40 | 8 | source_bytes | source kind exact等于 memory_bytes；其它为0 |
| 48 | 8 | guard_low_bytes | 只有 stack 非零，至少4KiB |
| 56 | 8 | guard_high_bytes | 只有 stack 非零，至少4KiB |

全部 `SealedImage/PrivateImage/ZeroedPrivate` 位于 placement group 0 并按 relative offset 严格
递增、互不重叠；这组保存 kernel 内部相对布局。`SealedImage` 只允许 R 或 RX，至少一条 RX；
`PrivateImage` exact RW、从 source 私有复制；`ZeroedPrivate` exact RW、无 source；两者至少存在
一条，确保kernel可写状态不与sealed image混用。唯一 stack
exact RW+NX并带双 guard；唯一 page-table arena exact RW+NX、无 source/guard且只能用来建立
bootstrap `satp`。source-bearing records 按 record 顺序无 gap/overlap 覆盖完整
`KernelImageBytes`；这些 bytes 已是 page-complete template，builder 必须把所有 padding/tail
规范化为零；object digest 覆盖这些 exact bytes，HiveBase 只逐字复制计划声明的完整 source，
不能把未声明 host 内存当作 tail，也不凭缺失的段元数据重新猜测哪些字节属于 padding。任何
mapping 都不能覆盖 D123 private source/control window、另一个 placement group 或 machine-reserved
virtual/guest-physical range。

`KernelImageBytes` object长度必须nonzero且为4KiB multiple。stack `memory_bytes` 至少4KiB，
`initial_sp_top_offset`必须等于其长度；loader policy v1在 `{16, 32, ..., 256}` 中选择实际SP
padding，保证`actual_sp`仍位于可用stack并16-byte aligned。entropy不可用时选固定16并产生
`DegradedNoEntropy`，不能使用0或伪造随机receipt。guard范围参与placement overlap检查，且在
VS Bare阶段就必须没有G-stage leaf，不能等SoS建立`vsatp`后才补guard。

HiveBase 从 machine policy 批准的窗口为三个 group 选择最终 GPA，再从 D121 exact typed
extent leases选择 HPA，允许 GPA 连续而 HPA 分散。entropy 不可用时只能产生显式
`DegradedNoEntropy` placement receipt；不能假装随机。kernel resident/G-stage/entry/SP 的
唯一 `KernelBootstrapReceipt` 保存在 HiveBase，不进入 Native ABI，也不由 SoS materializer重建。
三个窗口来自D125同一machine manifest并进入policy digest，不由本格式携带。v1 plan没有bootstrap
GVA字段，SoS首个Sv39 root只能把每个final GPA同值映射为GVA；这不要求或暗示HPA恒等。
bundle仍不携带最终group base；HiveBase只在bootstrap ABI v1.1首次入口以execution-record-derived
`a1/a2/a3`传给SoS，并把完整entry register image纳入receipt digest。SoS须以本plan重新计算所有
final mapping并核对，不能把寄存器坐标当作绕过plan或placement window的authority。

SoS 归一化的 kernel binding 与成功 terminal operation 使用固定域分离：

```text
kernel_binding_digest = BLAKE3-256(
  "ScriptOS KernelBootstrapBinding v1\0" ||
  bundle_digest ||
  kernel_plan_object_index:u32le || kernel_plan_object_digest ||
  kernel_image_object_index:u32le || kernel_image_object_digest ||
  kernel_revision_digest ||
  kernel_abi_revision:u32le || bootstrap_abi_revision:u32le || loader_policy_revision:u32le
)

materialized_operation_digest = BLAKE3-256(
  "ScriptOS BootGenerationMaterialized v1\0" ||
  local_boot_generation_id:u64le || kernel_binding_digest || root_set_digest
)
```

`BootGenerationMaterialized v1`只封装已经换域的opaque root-set digest，外层canonical bytes没有新增
class/context字段，因此保持v1；这不能作为漏升`ResidentPageHandle`、root-set或其它直接编码新事实之
child domain的理由。

HiveBase不解释SYSTEM root receipt内容，但必须以同一bundle digest/kernel object digest核对仍live的
`KernelBootstrapExecutionRecord`，并把exact `materialized_operation_digest`写入source-release与
InventoryFrozen terminal receipt。这样kernel pair被bundle、execution provenance与terminal三重绑定，
而不会把HiveBase receipt本身暴露给SoS或线级ABI。

### 2.6 RootImagePlan object

v3 root executable plan 的持久来源可以由 ScriptOS Native ELF 工具链生成，但进入 slot 的
不是待解析 ELF，而是已完成依赖选择、eager relocation、RELRO 与最终 W^X 决策的
load-ready page template。HiveBase/SoS 不解析 ELF、symbol、SONAME 或 relocation；bundle
builder 必须拒绝仍需运行期 text relocation、lazy binding 或依赖搜索的输入。普通应用仍走
Package Store/assembler 的完整 NativeLoadPlan。

目标 closed-world root offline producer 固定输出
`KernelABIRevision=14 + TrapAbiClass=ScriptOsNative + StartupAbiRevision=2 +
RootLoaderPolicyRevision=1`。它与 kernel producer 共用同一 RV64 `ET_DYN`、zero-based、page-complete、
无 import、W^X/page-alias 等结构校验器，但必须选择普通 root 的 `NoRelocations` admission policy；
KernelABIRevision依据[kernel ABI v14.0](../kernel-abi/native-abi-v14.0.md)精确检查，与§2.5的formal kernel image ABI及bootstrap ABI revision分别独立；
只有 formal kernel producer 可以选择上一节封闭定义的 kernel-only canonical self-relative policy。
root 另外要求唯一 non-executable `PT_GNU_STACK`，并把
stack 与双 guard 作为独立 placement group 加入 plan。loader policy v1 只接受 `PT_LOAD`、规范
`PT_PHDR`、非 loader-authority 的只读 `PT_NOTE`、上述 `PT_GNU_STACK`，以及只含唯一
`HASH/STRTAB/SYMTAB/STRSZ/SYMENT/GNU_HASH/FLAGS_1(PIE)/NULL` 的只读 metadata-only
`PT_DYNAMIC`；后者不会被任何 boot consumer 解析。`DT_NEEDED`、relocation/init/fini/search
等运行期 dynamic tag、`PT_INTERP/PT_TLS`、其它 GNU/OS-specific/unknown program header 一律
失败关闭。因此当前SYSTEM root的canonical `DependencyRequirementCount`固定为零；StartAfter表只表达
BootGeneration服务启动DAG，不能伪装成package dependency。未来需要 TLS、动态成员或新的
loader-critical header 时必须提升 loader policy/relevant ABI revision并定义对应 mapping、owner 与
验证规则，同时把exact member graph纳入BootGeneration/root input，不能在 v1 中把未知 header 当作
可忽略预留，也不能把provider binding塞回PackageRevision。离线 ELF 容器、符号表和 note 语义不进入
slot；若 note bytes 同时落在已接受的 `PT_LOAD`，它们只作为 sealed page content 被复制，boot 路径
仍不解析。最终签名与启动权威只来自 canonical plan/image objects及其 object/package digest。

RootImagePlan v3 header 为 128 bytes，随后紧接 `mapping_count` 个 64-byte records；object
长度必须恰为 `128 + count*64`，无尾部：

| offset | bytes | field | v3 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSRIMG3` |
| 8 | 2 | version | `3` |
| 10 | 2 | header_bytes | `128` |
| 12 | 4 | flags | exact `WIRED_ONLY=bit0`；其它 bit 0 |
| 16 | 2 | mapping_record_bytes | `64` |
| 18 | 2 | execution_class | `1=NativeRv64Integer` |
| 20 | 4 | kernel_abi_revision | exact current revision |
| 24 | 2 | trap_abi_class | `1=ScriptOsNative` |
| 26 | 2 | startup_abi_revision | nonzero exact supported revision |
| 28 | 4 | loader_policy_revision | nonzero；构建器/loader policy identity |
| 32 | 4 | mapping_count | `2..=8` |
| 36 | 4 | root_image_bytes_object | 引用 `RootImageBytes` object |
| 40 | 4 | entry_mapping_index | 本 plan record index |
| 44 | 4 | stack_mapping_index | 本 plan record index |
| 48 | 4 | tls_mapping_index | record index；无 TLS 为 `0xffff_ffff` |
| 52 | 4 | placement_group_count | `1..=mapping_count` |
| 56 | 8 | entry_offset | 位于 exact RX entry mapping，2-byte aligned |
| 64 | 8 | initial_sp_top_offset | 位于完整 RW+NX stack mapping、16-byte aligned 的最高允许起始点；不是最终 SP。genesis sealer 必须按 machine policy 从其下方有界 16-byte padding 窗口选择 exact offset，并把结果写入 InitialThreadPlan/InitialLayoutSeal |
| 72 | 8 | tls_offset | 无 TLS 必须 0；否则位于 exact RW+NX TLS mapping |
| 80 | 32 | package_revision_digest | nonzero；与 ExecutionContext exact match |
| 112 | 4 | startup_mapping_index | exact RO+NX `SealedImage` record；不得与 entry/stack/TLS 相同 |
| 116 | 4 | env_mapping_index | C3 headless root 必须 `0xffff_ffff` |
| 120 | 4 | startup_data_offset | StartupData 在 startup mapping 内的相对 offset |
| 124 | 4 | startup_data_bytes | `128..=65536`，完整位于 startup mapping |

mapping record：

| offset | bytes | field | v3 rule |
|---:|---:|---|---|
| 0 | 2 | kind | `1=SealedImage`、`2=PrivateImage`、`3=ZeroedPrivate`、`4=Stack` |
| 2 | 2 | permissions_and_class | low octet：bit0 R、bit1 W、bit2 X、bits3..7为0；high octet：`MemorySecurityClass`，`0=Ordinary,1=SystemSecret`，`2..255`拒绝；W+X永禁 |
| 4 | 4 | placement_group | dense `0..group_count-1` |
| 8 | 8 | relative_offset | page aligned；相对该随机 placement group reservation start |
| 16 | 8 | memory_bytes | nonzero、4KiB multiple |
| 24 | 8 | alignment | power-of-two，至少 4KiB；relative_offset 必须同样对齐 |
| 32 | 8 | source_offset | 在 `RootImageBytes` 内；无 source kind 必须 0 |
| 40 | 8 | source_bytes | image kind 必须等于 memory_bytes；其它 kind 必须 0 |
| 48 | 8 | guard_low_bytes | page multiple |
| 56 | 8 | guard_high_bytes | page multiple |

records 按 `(placement_group, relative_offset)` 严格排序，group id dense；每个 group 的
第一条 reservation start（`relative_offset-guard_low`）必须为 0，所有 mapping+guard
reservation 互不重叠。除 Stack 外 guard 必须为 0。`SealedImage` 只允许 R 或 RX，source
page 经复制/校验后 seal 才能发布 X；`PrivateImage` 只允许 R 或 RW；`ZeroedPrivate` 只允许 R 或 RW 且整段由 boot
resident authority 清零。`Stack` 必须是所在 group 的唯一 record、exact RW+NX、双侧
guard 各至少一页、source=0，整个 stack 初始 fully mapped；v3 不允许在 MM Ready 前以
DownwardStack fault 补页。

`MemorySecurityClass`是mapping语义，不是额外permission或capability。`SystemSecret`只允许
zero-backed `ZeroedPrivate`或`Stack`、exact RW+NX、`Private + Preserve + Wired`；不得用于有source的
image mapping。它必须进入plan/object/layout/resident/MM-import/materialization digests，并在
snapshot、bulk、DMA、debug/export与D90 scrub gate机械核对。某个root是否必须使用该class、是否要求其
全部writable private mapping均为secret，以及唯一允许的typed transfer例外，由
`MachineBootRootProfile`对exact plan digest批准后再由root semantic verifier检查。该verifier必须接收
完整authority-free `RootImagePlanView`，不能沿用只接收header的`allows_image_plan`形态；它还要与同root
handle plan及DMA/bulk profile联合检查exact mapping index/class/shape。bundle本身不能只靠置bit获得额外
权限。

Entropy root的exact shape不是“所有writable都secret”的模糊规则：唯一Stack为SystemSecret；两条各一页
SystemSecret ZeroedPrivate分别是machine bulk profile点名的source scratch与唯一剩余的DRBG state；一条
一页Ordinary ZeroedPrivate是control scratch；sealed image/startup均Ordinary；不得有TLS/env、writable
PrivateImage、额外ZeroedPrivate或DMA profile。唯一secret bulk还必须与exact SOSENTSR client、canonical
rng provider、direct/nondelegated WriteTransferred policy联合全等。

v3不另加caller可选的`Preserve`/`Wired`字段：header的`WIRED_ONLY`机械派生全部root mapping为Wired；
`SystemSecret` class机械派生`Private + Preserve`，而`Ordinary`继续按kind/content policy决定Private与
Preserve。materializer必须把这些派生值锁入object policy和后续MM import，producer或caller不得提供第二份
可分歧标志。

class的运行时传播使用无兼容格式提升：`LayoutMappingSet v6`在每条canonical MappingRecord的share mode
之后编码`MemorySecurityClass:u8`，digest域为`ScriptOS LayoutMappingSet v6\0`；`SOSMMI5`保持52-word
object payload，在word 46用整个`u64`编码`0=Ordinary,1=SystemSecret`且高56位必须为零，words 47..51仍必须为零，并提升stream
revision/magic与transfer digest domain。所有直接重新编码完整MappingRecord、BoundExecutionContext或
root object/materialization receipt的domain都必须同步换版；旧`LayoutMappingSet v5`、`SOSMMI4` decoder
与旧domain在同一切片删除，不能以reserved word为理由保留双义解释。

`ResidentPageClaims`必须包含class；private integrity tag在share mode之后编码这枚closed `u8`并把domain
从`ScriptOS ResidentPageHandle v1\0`无兼容提升为`ScriptOS ResidentPageHandle v2\0`。mint、install、
resolve、attachment、release和scrub必须逐次与exact MappingRecord/MemoryObject class全等。SOSMMI5 page
payload不重复class：materializer先从已认证plan/binding/object取得class并mint resident，writer随后才将
同一class写入object word 46。page record的exact root/mapping locator只经registry唯一mapping-to-object
binding找到object；MM decoder仅为private Candidate派生class，Ready/import composite再与既有
ResidentPageAuthority逐页全等核对，绝不mint或改写resident authority。任何查找失败或不一致都拒绝。

所有有 source 的 records 按 record 顺序无 gap/overlap 地覆盖 exact `RootImageBytes`
对象：首个 source_offset=0，后一个紧接前一个 end，最后 end 等于 object bytes。这样
不能用未引用 tail、别名 source 或同一页多重解释隐藏输入。`entry/stack/tls` index/kind/
权限/offset 必须匹配上述规则。`startup_mapping_index` 指向的 source range 必须由共享
StartupData v2 decoder 回读，revision/total bytes/EntryContractId/NoEnvironment 全部合法；C3
不接受 EnvironmentPresent root。结构合法只证明 EntryContractId nonzero；SoS semantic verifier必须先
解析全部root的完整RootImagePlanView、InitialHandlePlanView、resolved Endpoint graph以及每root的DMA/
non-DMA Endpoint bulk slices，然后在任何blueprint/source projection发布前，把这些authority-free views与
经`validate_image_bytes`得到的exact StartupDataHeader一次性交给BootRootPolicy联合审批；startup revision、
NoEnvironment和EntryContractId继续与MachineBootRootProfile exact compare。NORMAL C3认证graph必须有且
仅有一个`SOSRANDM` provider，同一root必须恰有一个direct/nondelegated `SOSENTSR` client指向canonical
rng provider；孤立、缺失或重复的任一侧都整代拒绝。该门随后识别同一Entropy root，不硬编码root
index/role；VERIFY deterministic provider属于另一test BootGeneration/profile。批准值随后才可
投影进BootRootBlueprint/BootRootInput v6。只交plan header或在handle/provider graph尚未解析时先批准image
均不合法。RootImagePlan v1/v2 从未production激活，consumer 不保留旧
magic/version
分支。每 root 的 mapping/resident 总量还要在物化前与
BootGeneration resident ledger 联合核算，wire ceiling 不是资源授权。

### 2.7 ExecutionContext object

object 长度 exact 128 bytes：

| offset | bytes | field | v1 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSXCTX1` |
| 8 | 2 | version | `1` |
| 10 | 2 | context_bytes | `128` |
| 12 | 4 | flags | exact `SYSTEM_ROOT=bit0` |
| 16 | 8 | root_role_id | 必须等于 RootProcessSpec role |
| 24 | 8 | system_workspace_id | nonzero persistent SYSTEM workspace identity |
| 32 | 4 | workspace_generation | nonzero |
| 36 | 4 | identity_policy_revision | nonzero |
| 40 | 4 | charge_policy_revision | nonzero；只选择可信 policy，不自行授予 quota |
| 44 | 4 | reserved | 0 |
| 48 | 32 | package_revision_digest | nonzero，等于 RootImagePlan 字段 |
| 80 | 48 | reserved | 全 0 |

这里故意没有 UserId、BootGenerationId、PackageInstanceId 或 ProcessId。SoS 在全部语义
通过后把 local `BootGenerationId + root_role_id` 组合成不可登录
`ExecutionSubject::BootRoot`，并铸造其余 generational identities；磁盘整数不能直接变成
运行期 handle/identity。SYSTEM workspace/policy 字段仍必须被 machine boot policy 接受，
签名本身不等于无限资源授权。

同样地，bundle 不保存绝对启动 deadline。machine `BootRootPolicy` 在语义验证时为每个
exact root 批准一个非零、有限的 `launch_timeout_ticks`，该相对值进入本地
`BootGenerationBlueprint` 和 root input digest。materializer 随后只从受信
BootMonotonic gateway 取得一次 exact `(ticks, clock_epoch)`，以 checked-add 生成各 root
LaunchAuthority 的绝对 deadline；溢出、时钟 epoch 变化或缺少 policy 输出都使整代失败。
磁盘 timestamp、PM 自报 `now` 或“bootstrap 永不过期”都不能替代这条链。

### 2.8 InitialHandlePlan object

该对象描述 signed **grant intents**，不是 RawHandle/ObjectRef 表。当前子格式直接使用 v5；旧 `SOSIHPL1` 至 `SOSIHPL4` 均拒绝，不保留兼容分支。header 64 bytes，随后
`entry_count` 个 64-byte records，object 长度 exact，无尾部：

| offset | bytes | field | v5 rule |
|---:|---:|---|---|
| 0 | 8 | magic | ASCII `SOSIHPL5` |
| 8 | 2 | version | `5` |
| 10 | 2 | header_bytes | `64` |
| 12 | 4 | flags | `0` |
| 16 | 2 | record_bytes | `64` |
| 18 | 2 | reserved | `0` |
| 20 | 4 | entry_count | `0..=32` |
| 24 | 4 | grant_policy_revision | nonzero exact machine/kernel profile |
| 28 | 36 | reserved | 全 0 |

record：

| offset | bytes | field | v5 rule |
|---:|---:|---|---|
| 0 | 4 | target_slot | `<32`，records 严格递增 |
| 4 | 2 | source_kind | 见下表 |
| 6 | 2 | flags | `0` |
| 8 | 8 | resource_key | generation-local symbolic key；按 kind 约束 |
| 16 | 4 | source_root_index | root table index；不适用时 `0xffff_ffff` |
| 20 | 4 | interface_revision | interface source nonzero；StartPermit 为 0 |
| 24 | 8 | rights | 只在 exact kind/interface domain 内解释 |
| 32 | 8 | operation_budget | finite ceiling；StartPermit 为 0 |
| 40 | 1 | delegation_depth | `0..=8`；线性/机器 gateway 必须 0 |
| 41 | 3 | reserved | 全 0 |
| 44 | 4 | resource_units | Endpoint queue entries `1..=64`；其它 kind 0 |
| 48 | 16 | interface_id | 两个 u64 LE；interface source nonzero，StartPermit 全 0 |

`source_kind` 是封闭集合：

| value | kind | cross-object rule |
|---:|---|---|
| 1 | ProcessSelf | 当前 Process observation；无 source root/resource key；interface 必须是 Native ABI `ProcessSelf v2.1` exact id/revision，rights 必须是 known-rights `0x3` 的非空 exact 子集，budget nonzero、delegation/units为0；machine policy逐root审批精确子集，当前raw-store为bit0|bit1，其余已定义root为bit0 |
| 2 | RootStartPermit | 只允许 PM plan；source_root 指向一个 non-PM root，且每个 non-PM 恰有一条 |
| 3 | EndpointProvider | source_root 必须是当前 root；resource key 全 bundle 唯一 provider |
| 4 | EndpointClient | 指向同一 local bundle 内的 exact provider root/key；interface/revision/queue units 必须一致 |
| 5 | HiveBaseGateway | 无 source root；nonzero resource key 只选择 machine gateway facet 需求，禁止 Delegate/Borrow/Duplicate，不能直接成为底层 authority |
| 6 | BootMonotonicClock | 无 source root/resource key；只能声明 Clock v1 exact interface/revision 与 `ReadNow` bit0，generation-scoped ClockEpoch 由实际 boot snapshot 绑定而非磁盘提供 |
| 7 | BootMemoryHandoff | 只允许 exact SYSTEM MM root；无 source root/resource/interface/rights/budget/delegation/units。bundle 全局恰有一条，kernel 从该 signed intent 铸造绑定本地 generation/process/start sequence/snapshot digest 的线性 permit |
| 8 | Device | 只允许 machine policy 明确批准的 boot driver root；`resource_key` 是 generation-local symbolic request，不是 PhysicalDeviceId/MMIO/LBA；无 source root，interface 必须是 Device v1，rights 是 `MapMmio/BindDma/Control` 的非空 exact 子集，budget nonzero，delegation/units 为 0 |
| 9 | MemoryControl | 只允许 exact SYSTEM MM root；无 source root/resource key，interface 必须是 MemoryControl v3，rights 必须是六项 v3 operation 的完整集合，budget nonzero，delegation/units 为 0。bundle 全局恰有一条，且必须与唯一 BootMemoryHandoff 位于同一 root；它只声明 Prepared runtime control object 的需求，不携带 registry/control epoch |
| 10 | AuditStream | 原本地 generation-scoped AuditStream intent；无 source root/resource key，exact AuditStream interface/revision/known rights，budget nonzero、delegation/units0；不携带运行对象或 source 身份 |
| 11 | M1SystemEndpointClient | 同一 machine-approved M1 parent 的 SYSTEM typed Package/Raw provider symbolic key；source_root_index 必须为 NO_ROOT_INDEX，Invoke-only、budget nonzero、delegation0、queue1..64；仅允许 NORMAL Audit→Raw、Assembler→Package/Raw |

kind11 的机器 `PeerEndpoint { operation_mask:u16 }` 按原 exact plan digest/index 批准并进入原 service-set digest（tag4+LE mask）。pre-ELF 输入保留 mask；不包含最终 ELF revision、topology digest 或 runtime incarnation。approved source encoder 对两侧真实 bundles 的 canonical provider slot、role/key/interface/queue/rights 和原 OwnCall/Start rules逐项对账，Raw subset 另受原 topology caller mask 限制。SoS 在原 authenticated NORMAL source/workspace 与 source-lifetime proof 中冻结该 subset；原 C4/M1 materializer 已沿同源批准准备 receiver-local initial Endpoint，并交给原 BootStaged/Start 分类与 typed rollback。它不要求 peer provider pre-Ready/Frozen，也不产生 local provider route、FIFO、WaitSource 或 publication authority。实际 export 激活、Ready/Live、保护通道与调用准入继续原 B3，详见[初始 import 合约与准备](../kernel-abi/local-workspace-channel-v1.0.md#7-m1-初始-peer-import-的静态准入)。

当前 kernel/machine `BootRootPolicy` 必须审批完整 root role/StartAfter 集与每个完整
InitialHandlePlan，因而既核对 `grant_policy_revision, root, kind, interface, rights, budget,
depth`，也能拒绝缺少必需 root 或必需 grant 的集合；同一 policy 还必须审批 RootImagePlan
的 loader/startup/trap profile 以及 ExecutionContext 的 SYSTEM workspace、identity/charge
policy revision。generic parser 不因 bundle 已签名就承认未知、不完整或多余的 loader、
workspace、accounting profile、rights 或 gateway facet。local Endpoint provider
必须唯一，kind4 client 必须找到 exact local provider；非 PM local client 的 provider 必须位于其 StartAfter
祖先中，避免 consumer 在 provider 可用前被 PM 合法提交。唯一后续 sink 例外是当前批准的 SYSTEM
Audit v2：exact role/index/EntryContract、五项初始句柄中的 Raw slot 3、RawStore provider role/index、
interface/revision/queue 与 Invoke-only、nondelegated grant 必须全等；此边不阻塞 collecting Ready。
其 MM slot 4 仍必须满足普通 StartAfter 祖先条件，Raw 调用仍要求原 Published/Live provider。
PM 可以预持有尚未 Ready root
的 client observation，但调用仍由 endpoint publication epoch fail closed。

MemoryControl 不新增 machine publication profile：它必须使用 `publication=None`，并复用 machine
policy 已选出的唯一 memory-handoff recipient 作为 exact MM root。semantic verifier独立检查全局唯一、
同 root 与完整v3 interface/right shape；signed budget仍由该root/handle index的
`MachineInitialHandlePolicy`给出有限 deadline window。磁盘不能借 `resource_key`、source root 或
publication payload 选择另一个 MM/control provider。

对 `HiveBaseGateway`/`BootMonotonicClock`，machine policy 还必须针对完整 grant request 返回
非零 `operation_set_id + facet_policy_id`。该 profile 只说明 machine-local 操作与策略版本，
不包含 ObjectRef、ClockEpoch、Process、LifecycleEpoch 或 source lease，也不能被保存为长期
capability。materializer 必须把它与 actual BootGeneration/root Process、prepared lifecycle、
plan digest、boot attempt/physical slot/source lease epoch 和同一次 trusted clock snapshot 合成
一个独立 root-bound view。相同 `resource_key` 不是共享对象键：不同 root 若获批准，仍得到不同
ObjectRef 和 owner binding。
缺少 profile、零字段或试图从 bundle 提供实际 machine epoch 都使整个 generation fail closed。
`BootMonotonicClock` 还要求 operation-set 精确等于 Clock v1 的
`0x534f_5343_4c4b_0001`；“任意非零”只适用于尚由各自接口规格解释的 machine facet，不能作为
Clock 的兼容通配。未知 Clock interface/revision/right 在 authority-free plan decoder 阶段拒绝，
错误 operation-set 在 semantic verifier 阶段拒绝，mint authority 仍做最后一次相同复核。

`Device` 还必须取得 machine-owned `MachineDevicePolicyProfile`。该 profile 按 exact
`(InitialHandlePlanDigest, record index)` 固定 nonzero platform-resource digest、DeviceClass、允许的
isolation、与 signed intent 全等的 rights，以及 nonzero activation policy revision。磁盘不能写入
`PhysicalDeviceId`、lease id、MMIO/GPA/HPA、interrupt 或 DMA address；SoS 只能在 D121 Frozen inventory
中把该 resource digest解析成唯一 physical resource，再由 authenticated kernel→HiveBase gateway
取得 exact lease。零匹配、多匹配、class/isolation/rights 漂移都使整个 root StartCommit 失败关闭。
Boot-critical root 每个 Process 最多声明一个 Device；多物理设备使用不同 driver root/role，普通
post-boot driver仍走 resource-service activation，不把 boot profile扩张成通用设备发现协议。
SoS在source closure前仅据此向DeviceAuthority预留最终Device ObjectRef，并把该object放入BootStaged
table；预留态不含物理id/lease且不可调用。table snapshot封存后，HiveBase只在Frozen inventory中按
profile digest唯一解析物理资源，StartCommit原地激活同一object generation。因而该disk格式既不需要
占位HandleType，也不能授权closure后替换table entry。

boot-critical driver若要在Ready前取得第一份DMA ring/bounce Buffer，还必须由machine-owned
`MachineDriverDmaWindowProfile`批准。profile不增加BootObject或InitialHandle source kind，而是在exact
root policy内按nonzero `DmaWindowProfileKey`固定一个完整mapping index、page count、
`DriverPrivateBounce` kind、允许方向和Buffer budget/deadline。root/package、RootImagePlan digest与charge
policy已由外层root profile唯一绑定，不在子profile重复；v1的实例上限固有为每个profile一个DmaWindow object。
目标mapping必须是该plan中独立、完整、RW+NX、无source的`ZeroedPrivate`，不能是stack/TLS/startup/env，
不能与另一profile重复，也不能只圈普通BSS的子range。semantic verifier从canonical RootImagePlan重算这些
事实；磁盘或driver request都不能提供MemoryObject、VA/GPA/HPA、resident page、pin id或Buffer rights。

该profile随`BootServiceSetPolicyProfile`进入machine-policy digest，并只允许存在于同时持有exact
SystemMemory Endpoint client与包含`Device.BindDma` ceiling的唯一Device intent之root；provider必须位于其
StartAfter ancestry。profile本身
不是handle或pin permit，只有SYSTEM MM根据authenticated sender调用MemoryControl v3以后，kernel才能把
对应imported mapping投影为live MM-backed Buffer。缺profile、key重复、mapping形态漂移、client/provider
不匹配或试图批准非`DriverPrivateBounce`都使generation在任何pin/Buffer effect前fail closed。

SoS语义验证成功后不会把完整profile复制进高频Copy的root blueprint。blueprint只保留canonical profile
count与domain-separated set digest；`BootRootInput v6`再把DMA与non-DMA Endpoint bulk两组count/digest事实和
root/plan/package/handle digest联合绑定。完整DMA profile仅在source-lease-scoped semantic result中暂存；
materializer取得全部初始ObjectRef后，必须在释放source以前把profile、set digest与exact初始Device
ObjectRef移动进MemoryControl Prepared journal。source释放后的pin事务只能从Active MemoryControl读取该
封存集合，不能从BootBundle、driver payload、普通IPC或再次调用machine-policy resolver恢复/替代。

non-DMA Endpoint bulk同样不增加BootObject或InitialHandle source kind。这里的non-DMA不等于
`MemorySecurityClass::Ordinary`：默认profile只接受Ordinary，唯一SystemSecret例外由Entropy联合门按exact
source scratch批准。machine-owned
`MachineBulkBufferWindowProfile`按nonzero `BulkBufferProfileKey`固定owner完整`ZeroedPrivate` mapping、
page count、同root InitialHandlePlan中的exact Endpoint client target slot、`ReadBorrowed`或
`WriteTransferred` mode以及Buffer budget/deadline。owner mapping必须满足与DMA window相同的整页RW+NX、
零source、非stack/TLS/startup/env条件，且不能与DMA或另一bulk profile复用；client必须是Invoke-only、
nondelegated、非SystemMemory的EndpointClient，并通过通用Endpoint graph证明唯一provider和StartAfter
ancestry，或满足上文 exact SYSTEM Audit v2 的 post-Ready Raw sink edge。
这里的target slot是进程sealed HandleTable中的本地身份，不是handle record ordinal；稀疏
InitialHandlePlan仍必须按slot解析。PM与SYSTEM MM不能持有bulk profile；普通root无需Device。完整集合只
来自受信machine policy，blueprint仅保存count与`ScriptOS BulkBufferWindowPolicy v1` digest；在source lease
存活期，目标materialization transaction把该已验证投影封入当前唯一`SOSMMI5`，供SYSTEM MM closure后恢复target；
`SOSMMI4` decoder已经删除，不能作为普通class或迁移输入重新引入。
任何磁盘字段、caller payload或
SystemMemory request都不能提交provider Process/AddressSpace、GVA、mode、rights或profile bytes。

#### 2.8.1 machine grant proof 与 exact-or-reject

`InitialHandlePlan` 是 assembler 已经完成装配的 exact 系统计划。它不是运行时协商
“尽量给一个较小权限”的请求，也不是允许 kernel 根据当前资源状况自行降级的 hint。语义
验证通过后，SoS 只在受保护的 source transaction 内产生内部
`SemanticallyVerifiedBootBundle`，并为每条完整 `InitialHandleIntent` 携带一份
machine-approved grant template。该 template 必须同时绑定：

- `trust_policy_epoch`、`grant_policy_revision` 与批准该 intent 的 machine policy 身份；
- canonical `root_index`、root role、handle index、target slot，以及 source kind、source root、resource
  key、interface/revision 的完整 intent；
- signed plan digest，以及 target/source/object domain 的完整交叉绑定；
- 被批准的 rights、`operation_budget`、`delegation_depth`，和由 policy 产生的非零、有限
relative BootMonotonic window。

machine policy 必须以以上完整字段组成的 request 为输入；kernel 不能先用较弱的
role/revision/intent 查询获得 window，再事后把 bundle、plan 或 handle index 贴到结果上。
semantic 结果与受保护 source lease 合成后，短期 approval 还要绑定 exact
`boot_attempt`、physical slot generation 和 `source_lease_epoch`，防止相同 bundle bytes 的
并存 source transaction 互换批准事实。

该内部值是 source transaction 的短期验证事实，不是长期 receipt、capability 或 ledger
状态；它不能在 source lease 释放后单独存活或铸造对象。进入实际 staging 后，object
authority 必须把 exact ObjectRef、当前 `RevocationStamp`、实际 generation 与该 policy
template 合成为 `GrantCeiling`；`InitialGrantDigest` 和 root materialization receipt
随后接替 template，成为 source release 前后可审计的实际授权事实。只有这条链完整，才可
把对应 grant 放进 `BootStaged`。

这里的批准是 exact-or-reject：signed record 中的 rights、`operation_budget` 与
`delegation_depth` 必须逐字段被 machine policy 完整批准，不能在 staging 或 StartCommit
时静默取交集、截断预算、降低深度或替换 resource/interface。任何 intent 未获完整批准、
policy epoch/revision 不一致、relative window 为零/无限/溢出，或 template 与 canonical
intent 不全等，都使整个 BootGeneration 零修改失败；assembler 必须重新生成装配图和签名
plan。一个布尔 `allows_handle_plan`、bundle 签名或“这个 root 已被允许启动”都不足以证明
可以铸造某条 handle。

runtime 禁止在 staging 时重新读取或重新求值可变 policy：那会让验证结果与实际 grant
之间形成 TOCTOU。`SemanticallyVerifiedBootBundle` 固定的 trust epoch、policy revision
和完整 intent 是唯一进入物化的批准输入；运行时只验证它们与 exact authority/object
事实相等，不做降级协商。RootStartPermit 与 BootMemoryHandoff 即使其 wire 上的
rights、budget、depth 全为零，也必须拥有 policy 产生的有限 relative deadline，不能借此
获得无限期的 bootstrap authority。

`BootMemoryHandoff` intent 只声明 MM root 必须接收该 system handle；磁盘不携带
MemoryObjectId、registry snapshot、prepared receipt 或 permit identity。machine policy 必须
把它与 exact SYSTEM MM role 对应；semantic verifier 还必须拒绝零条、多条、出现在 PM/
其它 root 或与另一 intent target slot 重叠的形态。该 handle 进入 MM sealed initial table
digest，但只在 MM `StartedNotReady` 后可消费；PM 和其它 root 永远不得得到它。

RootStartPermit 不从磁盘携带 runtime ObjectRef：boot transaction 为每个 non-PM root
铸造一个 exact linear permit，并把它 Move 到 PM 的目标 slot。其它 intents 同样在全量
capacity/policy preflight 后才生成 runtime object generation、deadline/revocation stamp 与
GrantCeiling。plan object digest 固定 intent，StartFact 的 `InitialGrantDigest` 固定实际
target/object generation 和 grant；两者都必须进入 BootGeneration 审计绑定，任一不同都
不能复用同一个已验证 generation。

这里的 Move 是 authority ownership transfer，不表示磁盘 plan 或 materializer 可以复制
permit。lifecycle 只允许同代 PM draft 对一个 non-PM source draft 建立唯一
`BootReserved(exact PM Process)` observation；PM StartCommit 与目标 table 发布同一线性点才把它
推进为 `BootPublished`。全代发布前撤销 staging 必须退回 `BootUnissued`，再由整代 launch
handback 终止 draft；不得把预发布退回误解释为最后公开 observation 丢失。发布后才适用
“最后 observation 消失即 terminal abort 尚未提交 root”的规则。其 revocation stamp 绑定
source permit 保存的 exact LaunchAuthority generation/current epoch，而不是固定零 stamp。

`ProcessSelf` 同样不携带 ObjectRef；materializer 只能选择目标 root 自己的 exact Process，
并以该 Process generation/LifecycleEpoch 的 current stamp 合成 grant。ProcessSelf 是不拥有
Process 寿命的 observation，释放它不会触发退出；它也不能借 `source_root_index` 指向另一个
Process。

Endpoint `resource_key` 只命名本 BootGeneration 内的一个连接对象，不是 provider/client 各自的
对象 id。provider record 产生唯一 unpublished Endpoint 与首个 reference，所有 client records
必须解析到该 exact ObjectRef 并分别 retain；不同 target handle 可以拥有不同 grant bounds，
但不能改变 endpoint identity、interface/revision、source root、queue units 或 revocation stamp。
`resource_units` 直接成为该对象的实际有界 FIFO capacity（`1..=64`，同时不得超过 kernel arena
上限），不能退化成“预留时看过、运行时仍使用全局最大值”的计数。

boot bytes 不编码 runtime `EndpointPublication` 的 Process/package/workspace，也不编码
`RevocationStamp`。前者的身份部分由 provider root draft 派生；operation-set、invocation-policy、
完整 canonical invocation rule set 与 trampoline 由 machine policy 对完整 provider
`BootInitialHandleGrantRequest` 返回非零 profile，
并与 semantic approval 一起冻结；后者由 EndpointAuthority 从实际 Endpoint generation 铸造。
规则使用跨层共享的 authority-free schema，machine profile 的完整内容进入
BootServiceSet policy digest；磁盘不得为它供值。这些 profile 事实不是 capability，也不能
脱离 source transaction复用。Endpoint 在 source release
前可以保持 Unpublished；provider StartCommit 时才由 boot composite 原子发布。缺少 profile、
rule set 为空/非 canonical/不合法、provider/client profile 交叉绑定不一致或 publication
preflight 失败都不能降级为一个“默认 operation set”。materializer 必须先在
exact BootGeneration registry 中原子安装整份 profile 并取得 `PolicySetSeal`，然后才能把该
seal 与 Endpoint/provider/draft 一起密封进 publication permit；裸 ID permit 无效。

实现必须先完成整张 provider graph，再按 canonical root/record 顺序产生 handles；不能在看到
client record 时临时另建 Endpoint。provider intent 的创建 reference 直接转移给 provider target
slot，client intent 各自 retain；因此成功 staging 后没有 materializer 额外持有的“隐藏 provider
reference”。失败回滚先撤 publication permits，再按 target 的逆序释放 handle references，尚未
转移给 handle 的 provider reference 最后释放。任一失败都会终止该 generation 的 producer
尝试，assembler 必须提交新 generation；尤其不能因 BootMemoryHandoff 具有 generation high-water
而在同代重铸替代对象。

RootImagePlan 不序列化 MemoryObject。M1 materializer 必须为每个 mapping record 恰好
铸造一个本地 MemoryObject，因此 capacity reservation 的 `memory_objects` 必须 exact 等于
全部 root 的 `mapping_records`，不能只检查 nonzero。对象 slot/generation、
SecurityScopeId、MappingId、resident page identity 和 namespace high-water 都是本次 boot
transaction 的本地事实，由 `BootMemoryHandoff` 转交给 SYSTEM MM；不得写回 bundle、从
mapping index 直接借用或用 object digest 截断生成。InitialLayoutSeal 是不可变启动历史，
handoff 只转移后续管理权，不得重写 seal 或保留并行可写 registry。

## 3. Bundle receipt digest

HiveBase authenticity receipt 必须绑定 exact canonical bundle digest：

```text
BLAKE3-256(
  "ScriptOS BootBundle v1\0" ||
  bundle_bytes:u64-le || exact_bundle_bytes
)
```

receipt 还至少绑定 nonzero machine boot-attempt identity、physical slot generation、
trust-policy epoch、header `generation_sequence` 和 exact byte count。SoS 必须重算 digest、
constant-time 比较并核对 sequence/length；但这一步只能证明“收到的 bytes 与 HiveBase
认证的是同一份”，不能替代 HiveBase 对外层签名/rollback policy 的验证。

## 4. 失败原子性与验收

parser/verifier 必须覆盖 truncated/overflow、ceiling、unknown/reserved、错 canonical
offset/padding、object overlap/gap/type/digest、缺失/重复 kernel pair、kernel/root 交叉引用、
kernel mapping overlap/alias/W+X/错误 entry/stack/page-table arena、duplicate role、零/多 PM、
dependency self/duplicate/cycle、receipt digest/sequence/length mismatch。任何错误不得部分发布
kernel/root、铸造 permit、推进 inventory state 或留下可复用 reservation。旧 v1 bundle 缺少
kernel pair 的明确失败用例是 required gate，不允许测试 builder 静默补对象后把旧 bytes 解释成功。
