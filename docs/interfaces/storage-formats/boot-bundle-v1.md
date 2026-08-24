# BootService bundle v1

> 状态：**versioned normative specification**。本文固定 persistent raw boot slot 中
> `BootServiceSet` 的 canonical **内层**编码。外层 slot 的签名、key roster、A/B durable
> commit 与 rollback floor 由 [`boot-slot-v1.md`](boot-slot-v1.md) 固定；实现不得因为
> 内层 digest 通过就宣称 bundle 已认证。

唯一 Rust wire source 为 `crates/shared/src/boot_bundle.rs`；SoS 的真实性/对象完整性
consumer 为 `crates/sos-kernel/src/boot_generation.rs`。两者都不是 slot 签名权威。

## 1. 信任与状态边界

启动链必须严格分为四步：

```text
raw slot bytes
  -> HiveBase slot bounds + authenticity/rollback verification
  -> BootBundleAuthenticityReceipt(exact bytes digest + boot attempt/slot/trust facts)
  -> SoS canonical structure/object/root-plan verification
  -> local BootGenerationId + inventory Bound/Frozen
```

- bundle 中不存在可自行声明 authority 的 `BootGenerationId`。header 的
  `generation_sequence` 是被签名的 rollback-policy 输入；它不是 handle，也不能单独防止
  回滚。
- `BootGenerationId` 由 SoS generation authority 在真实性与全部语义验证通过后铸造，
  并永久绑定 receipt 的完整 256-bit bundle digest。内核现有 `u64` 值只是 boot attempt
  内的 opaque generational identity，不是 digest 截断值，也不得从磁盘字段直接构造。
- `BootBundleAuthenticityReceipt` 只能从 HiveBase→SoS 的认证私有 handoff 消费；VU bytes、
  Native ABI、普通 IPC 或一个同值 Rust struct 都不能铸造 receipt。
- HiveBase 只认证 exact slot/range/bytes 与 machine trust/rollback policy；SoS 才解释
  `RootProcessSpec`、对象类型、DAG、ABI、布局与 initial grants。任一层失败都保持 inventory
  未 `Bound`，普通 driver/lease 继续 fail closed。

## 2. 基本编码

- 全部整数为 little-endian unsigned integer；不允许 native-layout transmute。
- v1 只接受本文定义的 exact `version/size/flags`；unknown flag、非零 reserved、额外尾部、
  表重排和非 canonical padding 全部拒绝。ScriptOS 不为旧格式保留兼容 parser。
- 所有 checked arithmetic 在形成 slice 前完成。v1 M1 ceiling：bundle ≤ 64 MiB、root
  1..=16、dependency ≤ 64、object 3..=64。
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
| 40 | 4 | object_count | `3..=64` |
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
| 0 | 2 | kind | `1=RootImagePlan`、`2=ExecutionContext`、`3=InitialHandlePlan`、`4=RootImageBytes` |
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

每个 root 引用的三种 plan object 必须与字段规定的 kind 完全一致。`RootImagePlan`
内部对 `RootImageBytes`、Wired mappings、entry/SP/guard 和 pager-exempt closure 的定量
编码在接入 StartCommit 前另行固定；`ExecutionContext` 与 `InitialHandlePlan` 也必须有
各自 versioned schema。仅通过本文件的结构/object hash 门只产生
`StructurallyVerifiedBootBundle`，**不能**产生 StartPermit、`BootGenerationId` 或
inventory binding。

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
offset/padding、object overlap/gap/type/digest、duplicate role、零/多 PM、dependency
self/duplicate/cycle、receipt digest/sequence/length mismatch。任何错误不得部分发布 root、
铸造 permit、推进 inventory state 或留下可复用 reservation。
