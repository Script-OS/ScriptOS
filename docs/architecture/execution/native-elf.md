# 双轨执行与 Native ELF 装载契约（原 §2.18 主干）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.18 双轨一等执行 ABI、启动事务与装载契约（D92）

这一节同时回答三件事：ScriptOS 执行什么格式、一个执行对象怎样从装配图变成可调度进程，以及二进制能够声明什么、不能决定什么。三者不能拆开各自实现，否则很容易重新出现“文件路径选镜像、loader 临时找依赖、PM 先运行再补授权”的多重权威。

### 2.18.1 Native ELF 与 WASM 都是一等公民

ScriptOS 正式采用双轨执行模型。`ScriptOS Native ELF` 和 `WASM Component` 都可以成为普通 action、用户应用、系统服务或资源服务的正式 `ExecutableObject`，具有相同的 package、assembly、namespace、CAP、IPC、审计、资源计费和 D90 生命周期地位。格式本身不产生信任等级：Native ELF 不因直接执行机器码获得 SYSTEM、MMIO、DMA、裸资源或更宽 CAP；WASM 也不因线性内存边界省略独立 ProcessId、地址空间或退出事务。Native 的 VU→VS 边界由 `docs/architecture/kernel/faults-and-interrupts.md` §2.24 / D110 的 exact KernelABIRevision 与三类逻辑 trap 固定；WASM adapter 使用同一 handles/服务语义，不建立第二套系统调用模型。

| 术语 | 含义 | 权威地位 |
|---|---|---|
| ScriptOS Native ELF | 目标 ISA 机器码，遵守 ScriptOS Native ABI、ELF 装载与 capability 边界 | 一等公民；同一入口存在合规机器原生变体时默认优先 |
| WASM Component | Component Model/WIT 描述的可移植应用对象 | 一等公民；可移植、跨 ISA、受控 runtime 路径 |
| WASM Core module | `wasm32v1-none` 等 Core Wasm 对象 | bring-up、底层模块和 VERIFY 可用；不等于完整应用 ABI |
| Linux ELF | 依赖 Linux UAPI、initial stack、syscall、signal、thread 与 VFS 语义的 ELF | 只进入长期兼容路线；当前不可执行 |

同一 `Entrypoint` 可以由一个包发布多个等价 executable variant，但每个 variant 必须声明相同的 `EntryContractId`，不能只因为名字相同就认为行为相同。assembler 在生成 `AssemblyRevision` 时按以下默认顺序选择一次：

1. 当前 ISA 存在经 Package Store 校验、满足 entry contract、依赖、ABI 和 workspace policy 的 Native ELF 时，选择 Native ELF；
2. 不存在合规 native variant，或者 assembly policy 明确要求可移植/跨 ISA/WASM runtime profile 时，选择 WASM；
3. 将选中的 object、runtime/loader、依赖、namespace 和初始 grants 一并锁入 PackageInstance、ActionHandle 与后续启动事务。

选择结果不是启动时的“fallback 顺序”。Native 启动失败后禁止在同一个 LaunchOperation 中静默改跑 WASM，反之亦然；这会改变代码身份、性能、故障原因和审计事实。需要改选格式时必须由 assembler 生成新的 AssemblyRevision 或新的显式 LaunchOperation。一个包可以只提供 Native、只提供 WASM，或同时提供两者；“一等公民”表示两条路径都有完整契约，不表示所有包必须双发。

machine generation、workspace boot generation、SoS kernel、WASM runtime 和最小启动服务天然依赖 ISA 原生可信链。Rust custom target 一旦能够稳定生成满足本节约束的系统二进制，ScriptOS 自有系统程序和同时提供双变体的普通入口都默认优先 Native ELF。WASM 保留为正式路径，而不是 native 失败后的临时兜底。

### 2.18.2 ExecutableObject 声明需求，AssemblyRevision 固定结果

`ExecutableObject` 仍是 PackageRevision 的内容特征，不增加第二套包实体。manifest 对每个 executable variant 至少固定：

```text
ExecutableObject
├── ObjectHash
├── Format                  WasmComponent | WasmCore | NativeElf
├── TargetProfile           exact versioned ISA/WASM profile
├── EntryContractId
├── Entrypoint
├── RequiredFeatureSet
├── AbiRequirement          Native/WIT/Startup ABI requirement
├── DependencyRequirements
├── RuntimeBinding          exact runtime/loader requirement
└── DerivedArtifactPolicy   validation/AOT/load cache policy
```

二进制和 package manifest 负责声明“我需要什么”；assembler 负责在当前 workspace 中选择“这次实际绑定什么”。对象格式、目标 profile、runtime/loader 和依赖都必须来自经 Package Store 校验的声明，再由 assembler 固定到 `AssemblyRevision`。禁止根据扩展名、magic、ELF `EI_OSABI`、导出函数名、环境变量或调用者 payload 猜测执行 ABI。

`ActionHandle` 固定的不是一个路径或一段 bytes，而是：

```text
(AssemblyRevision,
 PackageInstance,
 Entrypoint,
 ExecutableObject,
 RuntimeOrLoader,
 ExactDependencyBindings,
 NamespaceRevision,
 InitialGrantPolicy)
```

因此 `/bin/<alias>` lookup 与真正 launch 之间即使发生包更新，已经签发的 handle 仍指向原来的完整闭包；已运行进程也不会被隐式换掉 `/app`、`/deps`、runtime 或 Native 共享对象。

### 2.18.6 Native ELF、`/app`、`/deps` 与 NativeLoadPlan

ScriptOS Native ELF 是正式一等执行格式。Rust custom target、SDK 和 linker policy 由项目自己定义；
研究型项目不承担旧 ABI 兼容。每个不可变包必须同时具有确定的运行身份与可审计构建provenance，
但二者分层：PackageRevision只绑定前一组运行语义，signed `BuildProvenanceAttestation`绑定后一组
实际构建过程。

进入PackageRevision的运行语义至少包括：

```text
TargetSemanticProfileId / ISA feature set
ScriptOS Native ABI revision
KernelABIRevision / TrapAbiClass
Startup ABI revision
Link/load policy revision
EntryContractId / service ReadyContract digest
Canonical DependencyRequirements
```

compiler/toolchain identity、source revision、原始custom target spec、Cargo/build-std、完整codegen/link
flags、linker script与构建环境只进入signed provenance。loader不能相信ELF自报toolchain字符串；普通
包由Package Store从manifest、exact self objects和canonical requirements重算revision并验证attestation。
满足requirements的exact provider revision/export选择不进入consumer PackageRevision，而由assembler
唯一锁入PackageInstance/AssemblyRevision。bootstrap SYSTEM root在
Package Store可用前由[`immutable-package-store.md` §2.12.5](../storage/immutable-package-store.md)的
offline producer完成同一revision重算并输出detached signed provenance。

closed-world目标工具链以同一custom target产出真实SYSTEM root：`scriptos-pm`对应`pm-v1.1`，
`scriptos-mm`对应`mm-v4.1`，block driver对应`block-v1.1`，virtio-rng driver对应`rng-v1.1`；旧`mm-v2.1/mm-v3.1`已
删除且没有alias。所有root都必须是
zero-entry、无 interpreter、无 runtime
relocation、无 W+X `PT_LOAD` 的 RV64 ET_DYN；MM 使用 handoff-owned `RO+NX` import window顺序解析
import stream，只为有界parser scratch与最终private registry预留BootWired内存，不再为最大serialized
stream固定预留整份`.bss`。`block-v1.1`与`rng-v1.1`都必须使用driver linker产生一个与普通`.bss`分离的8KiB
zero-file-byte RW+NX `PT_LOAD`；离线producer以唯一absolute marker核验其起点并导出mapping index，不能
从“第N个可写段”或手填常量猜测DMA profile。marker与section table都是构建证据，运行时只相信签名plan
及machine profile的交叉验证。root producer分别把 raw ELF 与 exact
contract生成 canonical PackageRevision/RootImagePlan/RootImageBytes；PM/MM package 不得互换 entry/
Ready contract，两个driver package也不得互换Device class、DMA direction或Ready contract。当前
C3已按D131包含PM/MM/Audit/block/virtio-rng/raw-store/Entropy七根；真实ELF、plan/image与
provenance可由formal verifier重建，signed raw七根Ready、raw-store mount和Entropy CryptoReady
已有test BootGeneration运行证据，具体工件与故障边界见plan当前快照。
C4 raw-store producer只接受原Entry的六个PT_LOAD：RX、R、Ordinary data/control，以及三个以absolute
marker标识的无文件RW/NX段。read/write各一页，第三段容纳原transfer/mutation scratch；三段与服务栈
均为SystemSecret，startup保持Ordinary。第三段容量来自真实ELF，不能额外添加未声明的可写段。
零初始化存储不等于Rust值初始化，含非零哨兵的mutation scratch由入口通过MaybeUninit完成构造。

Package Store/Identity/Credential/bootstrap assembler只在C4的新generation中与这七根原子形成
exact十一根，完成无用户的包/装配输入准备；首次普通用户Native执行在C5经真实admission后
验收（D125/D128/D131）。旧
`sos-services`、Native probe 或 A/B workspace测试程序不得冒充任一 root。

主 executable 位于当前 PackageInstance 的 `/app` 投影；直接 RuntimeCode dependency 通过 `/deps/<alias>` 投影。`/deps` 只显示 consumer 直接声明并获 export 的内容，传递依赖仍由 assembler 的 exact binding graph 私下提供给 loader。文件树可见性不是执行授权：普通 read grant 不能自行 `mmap(PROT_EXEC)`，只有 ActionHandle 锁定的 load plan 可以请求从 sealed object 建立 RX 映射。

正式 Native 对象使用位置无关形态：主程序为 `ET_DYN` PIE，进程内依赖为 `ET_DYN` PIC；禁止 text relocation、长期 RWX 和未声明的 executable mapping。RuntimeCode 一旦映射到同一地址空间，就共享宿主 ProcessId、CAP、safe、审计身份和 fault domain。不可信插件或需要独立授权的组件必须成为 provider process，通过 typed IPC 交互。

Native ELF 从安装到执行的正常路径为：

1. Package Store 在 quarantine/promote 阶段解析每个 ELF，校验 ELF header、program headers、entry、segment bounds/alignment、R/W/X、TLS、BSS、RELRO、dynamic section、symbol/version table 和 relocation policy；
2. Package Store 生成规范化、sealed 的单对象 ELF metadata；原始 ELF 仍是不可变权威；
3. assembler 根据当前 AssemblyRevision 解析每个依赖槽位到 exact PackageRevision/RuntimeCode export，不在运行期按路径或 SONAME 搜索；
4. Package Store 按 assembler 给出的 exact binding graph 物化并 seal `NativeLoadPlan`，但不能自行改选版本或 provider；
5. 启动事务在 Draft 进程中按 plan 映射主 ELF 和完整依赖闭包，写入进程私有 GOT/TLS/data，执行 eager relocation，随后 revoke write、完成 RELRO 和 RX/RO/RW 最终权限；
6. 所有映射、StartupBlock、初始 handles 和首线程 entry 上下文固定后才允许 StartCommit。

`NativeLoadPlan` 是从 ELF 和 AssemblyRevision 派生的装载权威，至少固定：

```text
NativeLoadPlan
├── RootElfObjectHash
├── MemberElfObjectHashes
├── DependencyEdgeBindings
├── PlacementConstraints
├── SegmentMappingsAndFinalPermissions
├── EntryRva
├── RelocationBindings
├── GotPltInitialization
├── TlsLayout
├── RelroRanges
├── KernelABIRevision
├── TrapAbiClass
├── StartupAbiId
├── LoaderPolicyRevision
└── SourceAssemblyRevision
```

每个成员内部仍保持 ELF `PT_LOAD.p_vaddr` 的相对关系；不同 ELF 之间的布局不是由各自 header 天然给出的。NativeLoadPlan 只固定对齐、重定位范围和必要 placement constraints，SYSTEM MM 在每个 AddressSpace 中生成 `ResolvedNativeLayout`：

```text
actual address = per-process randomized object base + segment offset
```

调用跳转正确性来自确定的 symbol binding 和 relocation，不是简单把库“放得足够近”。group/member placement 由 SYSTEM MM 按进程独立随机化；无 approved entropy 时只能在 InitialLayoutSeal 中显式记录 DegradedNoEntropy，不能把确定性 base 冒充安全状态或永久 ABI。纯 PIC RX 页可以跨进程共享，GOT、TLS、可写数据和需要 base relocation 的页保持进程私有。

### 2.18.7 Native 依赖版本、符号绑定和多版本

ELF 可以而且必须声明需求，最终结果仍由系统装配。这里要分开四个经常被压成一个“版本号”的概念：

| 维度 | 例子 | 作用 |
|---|---|---|
| PackageVersion | `render@1.4.2` | provider 的发布版本 |
| VersionConstraint | `>=1.3.0,<2.0.0` | consumer 可接受的包版本集合 |
| AbiContractId | `script.render.native/3` | 调用约定、数据布局和导出契约 |
| RevisionPin / provider PackageRevision | exact revision digest | pin是consumer requirement；最终exact provider binding由assembler写入AssemblyRevision |

前三者写入ELF/manifest requirement；第四项默认由assembler选择，consumer也可以用`RevisionPin`
要求精确构建。pin仍然只是约束：系统要么把该revision锁入AssemblyRevision，要么报告依赖不可满足，
ELF自己不能完成选择。consumer自身PackageRevision另由self content、runtime semantic contract与整组
canonical requirements共同决定，不包含这次装配最终选择的provider。

标准 `DT_NEEDED` 保留为 ELF 链接槽位和局部 SONAME，标准 symbol version table 保留逐符号 ABI 需求；ScriptOS 的 `NT_SOS_IMPORTS` 为每个槽位补充完整约束：

```text
ImportRequirement
├── DependencySlotId
├── ProviderId
├── PackageVersionConstraint
├── AbiContractId
├── DtNeededOrdinal
├── SymbolVersionSetDigest
├── OptionalRevisionPin
└── RequirementFlags
```

assembler 只能选择同时满足以下条件的候选：

```text
ProviderId matches
and PackageVersion satisfies VersionConstraint
and AbiContractId matches
and every required symbol version exists
and target/toolchain/load policy is compatible
and workspace policy allows the binding
and RevisionPin matches when present
```

选择失败必须在 `Resolved` 之前返回 `DependencyVersionUnsatisfied`、`AbiContractMismatch`、`RequiredSymbolVersionMissing`、`RevisionPinUnavailable` 或 `DependencyPolicyDenied`，不能留到第一次函数调用时才失败。

符号解析按依赖边而不是进程全局模糊搜索：先查当前 ELF 自身，再查该 ELF 声明的 exact direct bindings；consumer 若直接使用一个符号，就必须直接声明依赖。这样 `A@1.1` 和 `A@1.2` 可以在同一进程的不同依赖分支并存，不因相同 SONAME/符号名互相截获。第一阶段正式禁止 `LD_LIBRARY_PATH`、`LD_PRELOAD`、以 `RPATH/RUNPATH` 选择包、lazy binding、隐式 symbol interposition 和任意 `dlopen`。将来若引入 live dynamic load，必须单独定义 assembler 授权、attachment、版本更新和失败原子性，不能复用 Linux 环境搜索语义。

ELF 的 Native RuntimeCode requirement 与 Package Manifest 中同一 dependency slot 必须一致；Package Manifest 可以额外声明资源、服务和可选内容依赖，但不能对同一 native slot 给出另一套约束并让系统静默求交集。理想实现由同一构建依赖描述同时生成 manifest 和 ELF note，Package Store 在 promote 时交叉校验，不一致直接拒绝。

2026-09-09内容表采用[package-content-requirements v1.0](../../interfaces/storage-formats/package-content-requirements-v1.0.md)：
PackageId/版本/ABI/symbol/pin是manifest与ELF共用的核心约束，`DtNeededOrdinal`只在每个ELF
的note映射中出现。同包多个ELF复用slot时核心约束必须逐字相等，不能静默求交；不同需求用
不同slot。内容表不承载进程外ServiceRequirements。完整note外层与symbol投影仍在C4 Native门。

临时§81进一步固定首个跨包symbol profile的最小边界：undefined imports必须具有标准symbol
version，VERNEED.vn_file必须唯一对应当前ELF的一条DT_NEEDED。无版本跨包undefined、weak
undefined及重复DT_NEEDED名拒绝；不以全进程搜索补齐。自身内部符号不因此强制版本化。
notes外层已由native-notes v1固定；临时§82进一步固定
[symbol projection与dynamic核对](../../interfaces/storage-formats/native-symbol-requirements-v1.0.md)。
该步骤只核对显式direct provider的符号，不代签AbiContract、relocation或完整package闭包。

Rust 没有稳定的跨编译器 Rust ABI。跨包 RuntimeCode 若暴露稳定 C ABI 或明确版本化的 ScriptOS Native ABI，可以使用版本范围、AbiContractId 和 symbol version；若直接暴露 Rust 类型、trait、泛型布局或 Rust calling convention，则必须把相应canonical Rust ABI semantic profile与必要的revision pin写入consumer requirements，assembler再把满足它的exact provider PackageRevision锁入PackageInstance/AssemblyRevision，并在provenance中记录actual toolchain；无法形成稳定semantic profile时必须静态链接进主ELF。

### 2.18.8 ScriptOS ELF 扩展规则

ELF 中的信息按三个消费平面划分：section table 服务构建/包工具，program header/dynamic/note 服务 Package Store 与 LoadPlan，运行中进程只消费已经解析的 StartupBlock 和 initial handles。section header 可以被 strip，因此任何启动必需信息都不能只存在自定义 section 中。

Native ELF v1 采用最小扩展：

| ELF 位置 | ScriptOS 规则 |
|---|---|
| `EI_OSABI` | v1固定`ELFOSABI_NONE(0)`；不分配私有OSABI字节，ScriptOS身份由必需note与manifest全等核对 |
| `EI_ABIVERSION` | v1固定0；schema/ABI epoch与完整身份在note中 |
| `e_machine` | 始终表达真实 ISA；RISC-V 使用 `EM_RISCV`，ScriptOS 不是新机器类型 |
| `e_flags` | 保留 processor psABI 语义；v1 不塞 package、permission 或重复 OS 标志 |
| `PT_NOTE`/`SHT_NOTE` | 承载必须由 loader 看见的 `.note.scriptos.*` |
| 普通非 alloc section | 可承载 build/provenance/debug 元数据，但不是启动权威 |
| OS-specific `PT/SHT/DT` 和 flag 范围 | v1 预留；只有标准 ELF 无法表达真实装载语义时才分配 |

2026-09-09按用户授权采用临时§81的修订：不再以分配专用OSABI字节作为NATIVE-1前提。
gABI允许0表示未指定，并将64–255的解释交给processor psABI；它不是任意OS的私有编号池。
当前方案不重定义OS-specific ELF字段，使用标准厂商note已能完整承载身份，无需仅为一个标记
维护LLVM分支。OSABI 0不声明Linux兼容，也不能独自识别ScriptOS程序。

C3 closed-world SYSTEM root继续使用producer锁定的0/0头；它没有完整ordinary notes与
promote验证，仍是pre-v1输入，不能因此计为普通Native闭环。ordinary producer必须拒绝缺note、
重复note和note/manifest不一致；custom target/linker产物、validator、semantic profile及corpus
按这个完整契约一起闭合。linker直接产出canonical header，禁止接受0/3双口径、依赖
`SHF_GNU_RETAIN`改变OSABI或在签名后改写。以后若确需改变ELF字段解释，再单独裁决编号与工具链。

依据：[gABI ELF identification](https://gabi.xinuos.com/elf/02-eheader.html#elf-identification)。
两种note的有界descriptor现见[native-notes v1.0](../../interfaces/storage-formats/native-notes-v1.0.md)；
descriptor/manifest核对不代替目标语义、符号、重定位或provider闭包验证。
普通Native当前支持集合见[native-semantic-profile v1](../../interfaces/storage-formats/native-semantic-profile-v1.0.md)：
复用既有RV64目标身份，逐对象联合full self、固定ABI/loader要求和program-header attributes检查。
EagerPic.NoTls是已有实现的版本化支持集，不代签后续TLS、完整装配/NativeLoadPlan或用户启动。

一个标准 `PT_NOTE` 至少包含：

- `NT_SOS_ABI`：note schema、NativeAbiId、KernelABIRevision requirement、TrapAbiClass、StartupAbiId、SDK/host interface set、对象角色、link model 和 dependency contract digest；
- `NT_SOS_IMPORTS`：§2.18.7 的 dependency slot、版本、ABI、symbol-version 和 revision-pin requirements。

完整 Package Manifest 不复制进单个 ELF：一个包可能包含多个 ELF/WASM、资源、服务接口和 state schema，`PT_SOS_MANIFEST` 会制造两份包权威。也不定义 `SHT_SOS_CAPABILITY`：ELF 最多声明自己需要某个 interface/ABI，实际 capability 只能由 AssemblyRevision/LaunchOperation policy 通过 StartCommit 安装进当前 HandleTable。任何 ELF 字段、note、section、symbol 或 path 都不能扩大权限。

当前不分配 `PT_SOS_*`、`SHT_SOS_*` 或 `DT_SOS_*`。只有未来出现一种标准 `PT_LOAD/PT_TLS/PT_NOTE/PT_DYNAMIC` 和外部 NativeLoadPlan 都无法表达、且忽略后会破坏装载正确性或安全边界的新行为，才允许通过新 ADR 分配 OS-specific 编号。metadata 使用标准 `PT_NOTE/SHT_NOTE/SHT_PROGBITS` 即可，不因为编号范围存在就创造新类型。

Package Store 对扩展采用 fail-closed：未知 note schema major、未知 mandatory feature、未知 OS-specific program header、未知且 `SHF_ALLOC` 的 loader-critical section 一律拒绝；未知 optional note 字段或非 alloc 诊断 section 可以忽略/保存。note descriptor 使用有界、版本化的确定二进制表，所有 offset/count/length 必须校验，不把 JSON 或不受限对象图放进高信任解析路径。原始 ELF 只在 quarantine/promote 阶段深解析，启动时使用已经规范化、sealed 的 metadata/NativeLoadPlan，微内核永远不解析 ELF。

`PT_DYNAMIC` 可以继续使用标准 `DT_NEEDED`、`DT_SONAME`、`DT_RELA/DT_RELR`、symbol versions 和 eager binding 标志，但 `DT_NEEDED/SONAME` 只是局部链接身份，不是 PackageId；`RPATH/RUNPATH` 不参与装配。Native ELF v1 拒绝 `PT_INTERP`，loader 由 assembler 锁定，不允许 ELF 内路径选择另一个解释器。

### 2.18.9 派生产物不是新的二进制权威

Package Store 中的原始 ELF/WASM 对象和 manifest 是持久权威。WASM validator IR、component adapter、预解码、JIT/AOT native image，以及 Native ELF metadata、NativeLoadPlan、预重定位 segment template 都是可驱逐派生物。只依赖self object的metadata可以按PackageRevision与validator/schema revision缓存；任何受provider选择影响的AOT、预重定位或NativeLoadPlan都必须绑定exact member object set、slot bindings、ABI/symbol resolution、runtime/loader、target/features、policy组成的dependency-closure digest，并记录SourceAssemblyRevision。裸PackageRevision不能命中binding-sensitive cache；同一PackageRevision在两个合法exact binding下必须形成不同cache entry。

派生代码只有在生成者受信、校验完成、write 权撤销并 seal 后才能 RX 映射。cache miss、驱逐或校验失败只能重新生成，或者回到该 executable profile 明确允许的解释执行；不能把派生 native bytes 反向提升为新的 PackageRevision 身份。JIT 若存在必须遵守 write -> seal -> execute，禁止长期 RWX；AOT/JIT/load-plan 生成组件也不能因能生成机器码而获得包选择、CAP 扩权或任意进程映射权。

当前host前置实现`packaging::native_load_plan::NativeLoadPlan`从同一checked Native装配和
实际ELF生成source-bound计划内容，固定完整profile、段/RELRO及direct provider-relative
重定位；每成员base仍是外部placement输入。SOSNLDP1及内容cache key见
[临时§128设计](../../../openspec/changes/poc-to-target-cutover/assembly-identity-design.md#nativeloadplan静态内容与实际地址临时128)。
它不建立persistent cache或sealed装载权威；发布来源、当前admission、MM资源/地址布局、
安装封页及普通用户StartCommit仍按上述运行门验收。

### 2.18.10 Linux ELF、当前 POC 与取代关系

Package Store 可以把 Linux ELF 当普通不可变 bytes/resource 保存，但不得把它 promote 为当前 ScriptOS Entrypoint。能解析 `PT_LOAD`、能生成 flat image、或者 Rust 能编译 `riscv64gc-unknown-linux-musl`，都不等于支持 Linux ABI。重新立项至少要求以下语义形成可测试契约：

- process/thread/task、wait、futex、signal/exception 和 assembler-authoritative exec；
- 4KiB VM/page fault、`mmap`/`mprotect`/`brk`、TLS 和动态 loader；
- fd/open-file-description、目录、poll/epoll、socket、时钟和 Linux initial stack/auxv；
- `/proc`、`/dev`、FHS 合成视图不泄漏其他 workspace/HiveBase 状态；
- Linux PID/`fork/clone/execve` 不取代或绕过 ScriptOS ProcessId、assembler 和 D90；
- foreign syscall/exception route 保留内核盖章 caller、generation、sequence 和防重放回复。

条件满足后，Linux 语义仍由 sandbox 内用户态 personality/libOS 提供；微内核不内置 Linux syscall 表、VFS 或 signal policy。起步范围应从版本化静态 musl profile 开始，再单独决定动态 musl、glibc 和 container。

D92 取代 D91 的“WASM 是普通应用默认、Native ELF 仅实验路径”优先级，但保留 D91 已确认的 WASM 一进程一身份、Component/WIT 方向、派生缓存非权威和 Linux 用户态兼容边界。D92 同时恢复并重构 D19 的“原生优先”方向：现在的原生对象必须是经 Package Store 校验、由 assembler 装配、遵守统一启动/D90 事务的 ScriptOS Native ELF，不是旧 POC 的 flat blob。

当前 `--oformat=binary` 平铺 RISC-V app、固定 VA/argv 区、PM 直接物化镜像，以及手写 131-byte WASM/MVP 解释器只保留 bring-up/VERIFY 证据。它们不能继续定义 Native ELF、WASM、启动 ABI 或 executable selection。实现迁移应先让 single-member NativeLoadPlan 跑通，再扩展多 ELF `/deps`、版本约束和 edge-bound relocation；WASM 则先跑通真实 Rust Core target，再进入正式 Component/WIT profile。两条路径最终都必须经过同一 ActionHandle、LaunchOperation、StartCommit、typed host/service interface 和 D90。
