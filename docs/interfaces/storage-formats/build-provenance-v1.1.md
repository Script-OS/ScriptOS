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

## 5. Ordinary Native内容与构建观察接线

ordinary包复用同一512-byte attestation，不复用SYSTEM root的revision preimage。
`packaging::native_elf::verify_package_provenance`接收canonical manifest、完整self对象slice、
attestation，以及调用方当前policy给出的epoch和trusted keys。先执行联合self内容检查，再
从同一manifest计算ordinary revision作为expected值；调用者不能另传一个expected digest。
因此改写包版本、对象hash或契约后，旧attestation不能继续支持新revision。

返回值复用VerifiedBuildProvenanceFact，表示exact revision/epoch下的签名结果，不是ordinary
promote或root admission标记。SYSTEM root仍走自己的preimage及admission链；该fact不能脱离
expected revision被当作跨域执行权威。attestation的key id和旁边的public key文件都无权扩充
当前roster，是否信任由外部policy决定。

唯一`MachineGenerationManifest`现将独立provenance epoch与roster作为必需输入：
epoch非零、1–8项key ID排序且唯一的有效公钥，并拒绝与boot roster同public key或同key ID。
其80–528-byte规范分量进入唯一完整`SOS.boot-machine-policy.v5\0`摘要；v5继续绑定已有有序
policy字段、provenance分量、BootServiceSet policy digest及必需的104-byte CatalogBinding，
不接受v3/v4 fallback，完整域定义见[machine provenance设计](../../../openspec/changes/poc-to-target-cutover/machine-provenance-design.md)。
host发布逐root验签，formal target核对相同policy与exact内容。BootBundle不承载detached attestation，不能把
boot认证描述成target再次验provenance。完整消费边界见[machine provenance设计](../../../openspec/changes/poc-to-target-cutover/machine-provenance-design.md)。

原始target/Cargo输入不必都来自Rust：C/assembly Native对象可由clang/lld构建。为避免用
捏造命令或全零digest表达未使用步骤，纯clang corpus采用以下外部input records。
它们仍使用上述既定label/length/raw-bytes摘要域；不修改512-byte wire，也不改C3 root记录。

未用Cargo/build-std编译被打包的Native代码时，cargo记录exact bytes为：

```text
ScriptOS Cargo Input v1
mode=not-used
```

以上包含末尾LF，不把host包装工具本身由Cargo编译说成目标ELF的Cargo编译。host协调器source
作为source snapshot辅助材料保留；本corpus没有宣称归档全部host依赖或证明hermetic build。
确实使用Cargo/build-std的生产路径继续记录实际完整invocation，不允许用这个absence记录隐藏它。

纯clang target记录（包括末尾LF）为：

```text
ScriptOS Clang Target Input v1
triple=riscv64-unknown-elf
march=rv64imac
mabi=lp64
```

这是实际target选项记录，不伪称custom Rust target JSON，也不是准入后的TargetSemanticProfile。
将来新增target必须据实际调用固定对应内容，不能把任意未知文本当已支持的semantic profile。
codegen记录保存每次实际调用的cwd、执行路径和完整argv，包括assembler/linker/strip步骤；
compiler记录保存观察到的工具版本和可执行文件BLAKE3。执行路径保留ld.lld这个driver名字，
不能为记录canonical path而改成generic lld并改变实际argv[0]。

临时§87将native-content consumer换为实际Rust Startup入口后，该corpus采用组合输入记录：
target-spec先标明provider的clang target选项，随后保留consumer原始custom target JSON；
cargo以`mode=build`记录实际nightly cargo/rustc路径、完整argv、cwd、RUSTFLAGS和输出目录，
不能继续使用`mode=not-used`。compiler同时绑定Rust和LLVM工具观察；codegen包含Cargo调用
与后续所有LLVM调用。外部lld采用默认layout，额外的image-relative gp定义与实际版本脚本
明确写入linker输入。记录仍是同一label/length/raw-byte域中的不透明输入，不新增attestation格式。
Rust consumer/entry源文及本地runtime-native/shared/workspace Cargo输入的hash清单进入snapshot；
不宣称归档toolchain-owned build-std源码或全部环境配置。运行期StartupData及QEMU物化镜像
在签名后生成，属于测试输入，不混入PackageRevision或替代实际source/codegen记录。

无custom layout linker script时，linker记录明确声明lld默认布局及其exact版本化工具身份，
并保留实际answer.map版本脚本全文。它不声称使用了不存在的自定义layout script。
source/environment/builder记录仍是该builder声明的immutable对象；当前corpus用各记录完整
bytes的BLAKE3作为其identity。source index按文件名排序，source archive保存name长度/bytes
及content长度/bytes，签名同时绑定两者。environment明确列出观察范围，不采集全部环境变量。

`build-native-content-corpus`要求显式外部PKCS#8 DER provenance key，只向新目录写public key、
记录和六份detached attestation；私钥不进入source snapshot或工件。fixture的public key只由
测试代码显式选入测试roster，不自动成为SYSTEM/ordinary生产trust policy。

真实签名证明受信签名者认证这些记录，不能独自证明所有构建声明真实、SDK/profile/Startup已
实现、provider闭包合法或包已发布。当前六组full/stripped corpus均通过支持profile gate，当前
provenance验证覆盖六份签名；C4 tasks 4.2/4.3的host验收已完成。它们仍不证明实际MM安装/封页、
ordinary StartCommit、Namespace/VFS及`/app`/`/deps`运行期、用户登录/terminal/shell；C5 Audit、
D130与identity admission前置条件仍有效。两个独立构建可以生成相同self字节、不同环境/命令记录及不同attestation而支持同一
ordinary PackageRevision，完整证据见`crates/packaging/tests/fixtures/native-provenance`。
