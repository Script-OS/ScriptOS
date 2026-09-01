# BuildProvenanceAttestation v1.1

> 状态：**versioned normative specification**。Rust 单一 wire source 是
> `crates/shared/src/build_provenance.rs`；host producer 是
> `crates/packaging/src/system_root_package.rs`。本格式只证明构建来源，不是 package、启动或执行
> capability。

发布名遵循 [`../versioning.md`](../versioning.md)。attestation `version = 1` 和其自身既有
domain `v1` 表示 major family 1；本次命名为 v1.1 不改变attestation签名或digest输入。
下节SYSTEM root PackageRevision是被签名的外部opaque identity，其domain已独立升为v2。

## 1. PackageRevision 与 provenance 分域

closed-world Native SYSTEM root 的 `PackageRevision` 使用 domain-separated BLAKE3。输入按下列
顺序编码；整数均为 little-endian：

```text
"ScriptOS SYSTEM Root PackageRevision v2\0"
SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID[32]
KernelABIRevision:u32
TrapAbiClass:u32
StartupAbiRevision:u32
RootLoaderPolicyRevision:u32
EntryContractId[16]
ReadyContractDigest[32]
DependencyRequirementCount:u32 = 0
RawElfByteLength:u64
RawElfExactBytes[RawElfByteLength]
```

当前RootLoaderPolicy v1拒绝`DT_NEEDED`、import与relocation，所以closed-world SYSTEM root的
canonical dependency requirement set固定为空；零count仍显式编码，避免“字段缺席”形成另一套公式。
exact StartAfter/root closure属于BootGeneration，不进入PackageRevision。将来若root loader允许动态成员，
必须提升loader policy并把exact graph纳入BootGeneration/root input，而不是恢复v1的provider-binding特例。

当前 target semantic profile 的32-byte id 是 ASCII `SOS.Native.RV64IMAC.lp64.v1` 后跟五个零字节；
它固定 RV64IMAC、integer LP64 及当前 Native loader/调用约定语义。原始 target JSON、compiler、
Cargo、flags、linker 和environment不进入上述公式。改变这些构建事实但不改变raw ELF/运行语义时，
PackageRevision必须保持不变。普通package的canonical DependencyRequirements schema与corpus由C4
PKG-1硬切实现；exact provider revision/export始终只进入PackageInstance/AssemblyRevision。

PackageRevision domain从v1升到v2会重建全部root revision、plan/bundle引用及attestation，但下节
attestation仍把revision当opaque exact self digest，因此`SOSPROV1`、512-byte wire、signature domain
与`version = 1`均不提升；producer必须对新的v2 revision重新签名，不能沿用旧attestation。

## 2. canonical attestation

每个 attestation 恰为 512 bytes。签名算法固定 Ed25519；签名覆盖 `[0,384)`，signature 位于
`[384,448)`，其余保留字节必须为零。

| offset | bytes | 字段 |
|---:|---:|---|
| 0 | 8 | magic `SOSPROV1` |
| 8 | 2 | version = 1 |
| 10 | 2 | total bytes = 512 |
| 12 | 2 | signature algorithm = 1 (Ed25519) |
| 14 | 2 | flags = 0 |
| 16 | 8 | nonzero TrustPolicyEpoch |
| 24 | 32 | exact PackageRevision digest |
| 56 | 32 | source revision digest |
| 88 | 32 | source content digest |
| 120 | 32 | compiler/toolchain identity document digest |
| 152 | 32 | raw custom target spec digest |
| 184 | 32 | exact Cargo/build-std invocation digest |
| 216 | 32 | complete codegen/link flags digest |
| 248 | 32 | linker script digest |
| 280 | 32 | declared build-environment input-set digest |
| 312 | 32 | builder identity |
| 344 | 32 | provenance signing key id |
| 376 | 8 | reserved = 0 |
| 384 | 64 | Ed25519 signature over bytes `[0,384)` |
| 448 | 64 | reserved = 0 |

所有 identity/digest/signature 字段均不得全零。build-input digest 使用：

```text
BLAKE3("ScriptOS Build Provenance Input v1\0"
       || LabelLength:u64 || LabelBytes
       || InputLength:u64 || ExactInputBytes)
```

label 分别为 `compiler`、`target-spec`、`cargo`、`codegen`、`linker-script`。signing key id
为 `BLAKE3("ScriptOS Build Provenance KeyId v1\0" || Ed25519PublicKey[32])`。source、environment
和 builder digest 标识 producer 外部的 immutable record；producer 不用随意字符串替代这些身份。

## 3. 验证与信任

解析成功只证明 canonical shape。Package Store或 bootstrap admission 必须从当前受信 policy取得：

- expected PackageRevision；
- exact TrustPolicyEpoch；
- 有界且 key id 唯一的 trusted provenance key roster。

consumer 先逐字段重查 revision/epoch，再由 key id 选择 policy 中的公钥并执行 strict Ed25519
verification。attestation 自带的 key id不能选择或扩充 trust roster。未知key、重复 roster key、错误
epoch/revision、nonzero reserved、任何 payload/signature 漂移均 fail closed。

不同 builder/key/provenance 可以多对一支持同一 PackageRevision。attestation 不进入 RootImagePlan、
不改变 package revision、不替换 raw ELF或生成新的 executable bytes，也不能作为 StartPermit、grant
或执行授权。信任策略撤销某份 attestation 时，只改变 admission 结论，不改写已有内容身份。

## 4. producer 输出边界

`build-system-root-artifact` 必须输出 pairwise-distinct 的 plan、image 和 provenance 三个 no-clobber
文件。任一后续输出失败时回收本次已经创建的前序输出；这只是 builder failure-atomic 边界，不是
跨文件 publication transaction。bundle/Package Store producer必须重新解析三者，并以当前 policy
验证 attestation 后才可发布 generation/package ready fact。
