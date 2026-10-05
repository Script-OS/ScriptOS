# MachineGenerationManifest、信任根注入与默认单 workspace（D125）

> **后续收敛（2026-10-03，D139）**：[D139](D139-m1-runtime-composition.md)与[M1组成合同](../architecture/lifecycle/m1-runtime-composition.md)固定本地单assembler、Foundation/WorkspaceSeed阶段、普通可替换loader、assembler配置持久owner及Terminal login-control。D114/D115的一次性物化扩展到固定seed但仍在MM Ready后永久退役；旧generation的exact roster/wire/验证证据不改写成新代已实现。D128安全激活顺序保留，交互门由Terminal发布。

> **2026-10-03作用域澄清**：[D132](D132-local-sos-authority.md)确认本机每个SoS实例各有PM/MM/Audit。
> 本文C3/C4 exact roster只描述SYSTEM boot VM；normal VM是另一kernel实例，须有自己的经验证根集合和预算。
> 唯一normal workspace约束保持，远程workspace不进入当前M1。

> **2026-09-08目标更新**：[D131](D131-startup-audit-collection.md)依据用户授权加入独立Audit root，
> C3改为七根、C4改为十一根。本文带日期的exact-six生成源、对象索引及实测状态保留为历史实现证据；
> 新generation的canonical顺序/依赖/对象索引以D131为准，不能继续按旧六根目标验收。

> 状态：**已确认**（2026-08-25）。受保护 boot store 与 raw-slot 启动事务见
> [`D123`](D123-boot-store-control-authority.md)，平台资源摘要见
> [`D121`](D121-dtb-resource-adaptation.md)，production block transport 见
> [`D124`](D124-modern-virtio-boot-block.md)，实施状态见
> [`plan.md` 的 BOOT-1](../../openspec/changes/poc-to-target-cutover/plan.md)。

## 当前实施状态（2026-09-13，临时§268）

当前唯一来源是`machines/qemu-virt-m1-c3.rs`及其`qemu-virt-m1-profile.rs`投影：
machine epoch 6、唯一v5摘要、十一根/十二边/46对象、必选独立CatalogBinding。A/B各32MiB，
normal namespace从LBA 133120开始；正式host authoring固定96MiB，原发布事务同时写入
31MiB已验证普通存储区。普通包不进入BootBundle，catalog不授予身份或能力。

原QEMU入口门已以同一签名盘、HS和kernel通过；十一根Ready/持久恢复/无用户准备的完整
运行出口仍待5.7/5.8验收。下文带旧日期的六根/七根、旧对象索引、旧版本和“当前”实测句子
均保留当时证据含义，不能作为本代输入。后文运行期内存部分已更新本代实际额度和准入。

### MachineGenerationManifest 的 M1 变体（2026-10-06）

`MachineGenerationManifest` 现区分 private `SingleKernel` 与 `M1` profile。原
`SingleKernel` 构造与 `SOS.boot-machine-policy.v5\0` preimage 字节顺序保持不变；它仍只表达
一个 BootServiceSet 与一组 kernel placement。M1 使用 `new_m1`，以同一 machine owner 提供
双 VM topology 和 SYSTEM、normal 两组 local kernel placement。M1 是 v6 machine generation，
不从旧 `boot_service_set_policy()` 或 `kernel_bootstrap_profile()` getter 合成、选择或默认
SYSTEM。M1 manifest 在两个 ELF 构建完成后生成，不得进入 SoS 编译输入；早期 local source
继续只投影本 VM 实际消费的输入。

M1 的稳定 preimage 精确为：`SOS.boot-machine-policy.v6\0`，随后 `tag:u8=2`；接着复用原
v5 的共同字段及顺序：`machine_policy_epoch:u64-le`、`block_resource_digest:32`、
`logical_block_bytes:u32-le`、control page 0/1 与 A/B slot 的 `(start_lba:u64-le,
block_count:u64-le)`，然后按 **SYSTEM 三 placement windows、normal 三 placement
windows** 编码各自 `(start:u64-le,end:u64-le)`。接下来是 SYSTEM device aperture 的
`start/end:u64-le`、`candidate_attempt_ceiling:u32-le`、`trusted_key_count:u32-le` 与每项
`key_id:32 || public_key:32`、原 provenance preimage component、唯一
`M1BootTopologyPolicyProfile` v3 digest，最后是原 104-byte `CatalogBinding`。source 的
generation sequence 不进入该稳定摘要；它仍是签名 source/slot 的逐代字段。

旧 `SingleKernel` preimage 不加 tag、不改 v5 的字段顺序。M1 的 normal GPA placement 与
SYSTEM GPA placement 可以重叠，因为它们属于不同 VM；SYSTEM aperture 只与 SYSTEM 的
kernel windows 校验。此点不改变各自映射背后的 HPA reservation、owner 排他或物理资源准入。
M1 topology 同时持有两侧 root/profile 与 kernel pair 批准；不能把旧单一 BootServiceSet
当作统一 M1 healthy root set。旧 C3/C4 root、placement、bundle/image 消费者遇到 M1 必须
通过 `None`/既有错误路径拒绝，不能取 SYSTEM 一侧作为默认值。

这段描述的是 shared machine-generation 编码合同，不代表 machine manifest producer、HiveBase
双侧 ELF 对账、私有 handoff 或 SoS 双侧 consumer 已完成；B1 任务保持开放。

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
- `SingleKernel` profile 中 kernel image、bootstrap stack与VS page-table arena的三组exact
  machine placement windows；M1 profile 分别保存 SYSTEM 与 normal 各三组windows；
- `SingleKernel` 的 SYSTEM workspace，或 M1 SYSTEM VM 的exact Device guest-physical aperture。
  当前C3 profile要求该可见range为4KiB
  对齐、非空、不超过2MiB且完整落在同一Sv39x4 L0 table；其所在1GiB root branch由Device独占，
  不能与同一 SYSTEM kernel 的placement window或boot-private branch共享；
- candidate attempt ceiling；
- 有界、key-id 与 public key 均唯一的 Ed25519 trust roster，其中每项只有 opaque `key_id`
  与 public key。相同 public key 不能以不同 key-id 重复出现，避免外部 signing key 对应多个
  slot identity；
- 独立provenance trust epoch与按派生key ID排序的完整公钥roster；
- 根工件生成前固定的`bootstrap_catalog: CatalogBinding`，104-byte canonical编码位于v5 preimage末尾；
- `SingleKernel` profile 使用 exact BootServiceSet policy；M1 profile 使用双 VM topology 与
  每 VM 的 local root/profile/kernel pair approval，不以一个根集合代替两侧。前者的字段为
  canonical root顺序、generation-local nonzero
  `RootRoleId`、唯一PM genesis、direct `StartAfter` mask、每个root的四类object/package digest、
  SYSTEM ExecutionContext与ABI/loader/grant revisions、有限launch/initial-grant window、唯一MM
  handoff recipient、每个root唯一的`LayoutWindow=[start,end)`与nonzero/16-byte-aligned最大stack
  random padding，以及每条完整InitialHandle intent对应的endpoint/machine-facet profile。

`LayoutWindow`是逐root的BootGeneration policy事实，不是formal kernel常量、QEMU地址惯例或
materializer调用方参数。它必须与该root的其它machine profile字段一起进入
`BootServiceSetPolicyDigest`，semantic verifier在受保护source仍被借用时将它规范化进
source-independent root blueprint，随后`BootRootMaterializer`只能消费该blueprint中的exact窗口。
不同root可以使用不同窗口；当前C3即使选择同值，也不得把“当前全等”固化成单一全局policy。
窗口必须位于同一canonical Sv39 user half、页对齐、非空，并能容纳signed RootImagePlan的全部
mapping/guard；最大stack random padding必须非零且16-byte aligned。任一缺失、漂移、越界或
无法容纳都在任何AddressSpace/PTE/object mutation前拒绝。SYSTEM MM接管时获得的仍是seal固定的
同一窗口，不能从machine profile、bundle或运行时服务再选择第二份值。

root/topology policy 是同一 machine-generation manifest 的一部分，不是 signed bundle 自己声明的
“允许列表”。`SingleKernel` 纳入其 BootServiceSet digest；M1 纳入唯一 topology v3 digest。对应
摘要必须进入 machine-policy digest，使host provisioner、HiveBase handoff 与formal SoS consumer
对同一 profile 对账。运行时的bundle digest、boot attempt、slot/source
epoch属于本次受保护事务的correlation fact，不能编译进profile；root plan/context/handle/image object
digest可以编译进profile，因为这些对象不包含formal kernel bytes或machine-policy digest，不产生
hash自引用。formal kernel自身的object/image digest不得反向进入它内嵌的machine policy。

builder 必须先对 canonical manifest 做完整静态校验，再生成 HiveBase 消费的 typed immutable policy；
HiveBase 启动时仍须使用 D121 inventory 与 D124 device config 独立复核 exact resource identity、logical
block size、capacity 和所有 protected ranges。构建期通过不替代运行期交叉核对，任一不一致都在任何
protected I/O 前进入 recovery。

## 单一输入、三个构建消费方

同一份 manifest 必须同时驱动：

1. formal boot/HiveBase 工件中的不可变 machine policy；
2. raw image builder 的 protected-range 布局、初始 canonical boot-control page 和 A/B slot
   placement；`SingleKernel` 同一source也供formal SoS kernel编译取得placement与exact
   BootRootPolicy profile。M1 的两个 SoS 则编译消费同一 provisioning source 的早期本地投影，
   完整 manifest 不进入两个 ELF；
3. signed BootBundle producer对root顺序、依赖、object引用和package digest的构建期对账。producer
   只能序列化manifest已经决定的事实，不能从目录扫描、文件名或运行时服务发现补选root。

各消费方不得各自维护 LBA、kernel windows、policy epoch、key roster 或 resource digest 常量。raw image
builder 可以另外取得外部 signing-key handle 和已经由锁定工具链生成的 root/kernel ELF，但不能接受一份
脱离本次 artifact/profile 对账的外部 bundle 作为正式输入。它必须证明私钥对应 manifest roster 中 exact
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

C3/C4 的闭包构建顺序固定为：先由已锁定toolchain/package source生成不含machine policy的root
artifacts；再把其canonical object/package digests写入唯一typed manifest并生成BootRootPolicy；随后
构建内嵌该policy的formal SoS kernel；最后才组装包含kernel pair与root objects的bundle、签名并
发布raw image。禁止先构建kernel、再让kernel image digest参与自身policy，或在签名后回填root
policy字段。

### M1 两 kernel 的无环构建边界（2026-10-05）

[M1 source v2](../interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)
要求完整 machine policy 批准两份 exact kernel revision。现有 revision 由完整 ELF 与 bootstrap
stack/page-table 大小派生，因此 M1 不能继续把含这些 revision 的完整 manifest 编入 SoS ELF。
这一补充替代 M1 的旧构建顺序；上面的 C3/C4 工件及其历史证据保持原语义。

唯一 provisioning source 先生成并审阅两 VM 的局部 root/bootstrap 输入，再构建两个 SoS kernel
工件，随后从最终 ELF 派生 revision、生成完整 M1 manifest，最后构建内嵌该 manifest 的
HiveBase/boot 与 signed source/raw。SoS 的不可变局部输入只包含本 VM 的角色、workspace、
root/grant/内存与 kernel placement 等实际消费事实；不得含自身或 peer 最终 ELF 的 revision、
完整 topology/machine digest，或任何依赖这些后继工件的值。它是同一来源的受审阅投影，
不另设可由磁盘、环境变量或普通 IPC 替换的 policy 来源。

后置完整 manifest 的 M1 topology 同时批准各 VM 的 revision、固定局部 plan/image 索引及两个
实际 object digest，复用现有 object hash，不把含 generation sequence 的 bundle/binding digest
纳入稳定 policy。原始 ELF 不在线上；仅比 plan header 自报 revision 不能证明实际 pair 来源。
host 由同一真实 ELF/构建参数重建并核对整组，HiveBase 在物化前核对批准与实际 pair。
相同 ELF/参数/局部 layout 的双序号 Candidate/LastGood 仍共享稳定 policy。

HiveBase 用完整 manifest 核准两份实际 kernel plan/image、签名槽及 source，并把 exact
machine/topology、VM/workspace、attempt 和 source lease 绑定到私有 execution/handoff。
SoS 从自己的受保护 handoff 核对局部批准输入和实际 source/plan/image；完整 machine identity
作为已由 HiveBase 批准的绑定事实沿本地 receipt 保持一致，不再由内嵌自身 revision 的 manifest
重新计算。修改正式入口的旧 full-digest 比较必须同时交付这些局部比较、私有 trap/VM provenance
和回执关联；单独删比较、相信普通同值 payload 或保留 v1 fallback 都不满足此边界。

不得用零/占位 revision、截去或回填 ELF 字段、忽略第二次构建不一致来消除循环。
原 B1 2.2/2.3 必须交付真实工件的无环依赖、逐字节生成对账、错误批准/串 VM 拒绝与原资源门；
本次只固定构建合同，尚未实现 M1 producer/consumer。

## C3 exact-six generated source 与原子构建闭包（2026-08-31）

C3 的 exact-six root policy 以仓库内固定路径
`machines/qemu-virt-m1-c3-exact-seven-profile.rs` 保存。它是 manifest compiler 从六个完整 root artifact
确定性生成、供审阅并与 machine generation 同一提交更新的 typed Rust source，不是手写 digest 表、
临时环境变量指向的任意文件、bundle parser 输出或运行时配置。生成器只能按
`PM / MM / block / rng / raw-store / Entropy` 顺序接收六个完整 artifact，逐个运行现有 artifact
semantic/profile verifier，再经 `BootServiceSetPolicyProfile::new` 联合验证；不得接受调用方直接提交
role、dependency、object digest 或任意 profile 数组。

同一 `BootServiceSet` 的六个 root 必须绑定同一个 exact SYSTEM `WorkspaceGeneration`，即
`system_workspace_id` 与 `workspace_generation` 全部一致；`identity_policy_revision` 与
`charge_policy_revision` 仍是逐 root 的受验证策略事实，不因共享 SYSTEM workspace 而被强制合并。

六个 root 在 artifact 生成前即固定全局 object layout：root `i` 的 plan/context/handle/image 分别为
`4*i + {0,1,2,3}`，因此六个 image object 固定为 `3/7/11/15/19/23`；formal kernel plan/image 固定为
`24/25`。plan 中的 image object index 是 package artifact 身份的一部分，bundle assembler 不得重写、
去重或别名化。direct dependency mask 只能从已验证 profile 按低 bit 到高 bit展开；C3 flattened
dependency table 固定为 `[0, 1, 1, 2, 3]`，不能由调用方另传一张 dependency vector。

`machines/qemu-virt-m1-c3.rs` 必须直接包含上述固定 generated source，并由它构造唯一无参
`manifest()` 与 `kernel_bootstrap_policy()`；不得保留“调用方传入任意 typed profile”的第二条生产
构造路径。generated source 不包含 provenance attestation、签名私钥、bundle bytes、formal kernel
digest 或运行时 receipt。CI/正式构建先重新生成到临时文件并与仓库版本逐字节比较；不一致表示 root
artifact 与 machine generation 漂移，必须在编译 formal target 之前失败，而不是自动采用未审阅输出。

当前仓库已经落地该门：受审阅的
`machines/qemu-virt-m1-c3-exact-seven-profile.rs` 已存在，`machines/qemu-virt-m1-c3.rs`
只直接包含它并公开唯一无参 `manifest()` / `kernel_bootstrap_policy()`。
`c3_profile` emitter 的临时输出必须与固定 source 逐字节相等，外部 profile、manifest
或运行时选择都不再是 production 构造面。这一 byte-compare 只证明 root
semantic/machine profile 闭包；detached BuildProvenance 在六个 artifact producer 中独立构造和验证，
不进入 generated source、machine-policy digest 或 bundle，因此不得把 profile byte-compare
误写成对 compiler/target/Cargo/codegen/linker 原文或 provenance key 的证明。

formal `ManifestBootRootPolicy` 的 `trust_policy_epoch` 只能从 digest-verified boot private
handoff 中的 `BootBundleAuthenticityReceipt` 派生，并与唯一machine manifest的
`machine_policy_epoch` 全等；它不是 detached BuildProvenance 的 trust-policy epoch。两个epoch
属于不同签名域，不得硬编码测试值、由调用方自报或交叉代用。

正式闭包按下列顺序执行，不能合并或倒置线性点：

1. 构建六个 ScriptOS Native root ELF；
2. 以固定全局 object index 生成六个完整 root artifact，验证并生成/核对 exact-six typed source；
3. 由同一 machine source 构建 formal HiveBase 与内嵌 exact BootRootPolicy 的 formal SoS；
4. 从 formal SoS ELF 生成 kernel plan/image，并用同组六个 root ELF 重建 root artifacts；重建结果必须与
   已编译的 exact-six profile 全等；
5. 在一个 host 进程内按 exact `6 roots / 5 dependencies / 26 objects` 构造 `BootBundleSpec`，调用唯一
   canonical encoder并立即用 shared decoder和现有root/kernel parser回读对账；provenance不进入bundle；
6. 只有上述所有检查成功后才读取外部 boot signing key、签名slot header并创建raw image临时文件；
   hard-link publication之前的任一失败不得创建、覆盖或修改最终输出。

raw image的持久发布语义不伪造“全部失败都能证明输出不存在”。临时文件先完整
`fsync`，再以no-clobber hard link建立最终名称，并对最终输出所在目录执行`fsync`；
相对路径的空parent按当前目录`.`处理，不得跳过目录持久化。hard link之后首次目录
sync失败时，只有`unlink(final) + rollback directory fsync`都成功，才能返回“已确定回滚”的
普通I/O失败；任一回滚步骤失败必须返回typed `PublishIndeterminate`，调用方必须隔离并验证
exact output path，不得盲目重试或覆盖。

因此正式 `build-c3-raw-image` 不再以外部 bundle path 作为production输入，也不需要partial-bundle、
root-set wire cache或runtime profile parser。root artifacts 可以在第2步与第4步由同一锁定输入确定性
重建；profile digest会拒绝中途ELF或policy漂移。formal kernel只在profile固定后构建，其digest仅进入
随后生成的kernel pair与signed bundle，不反向进入machine-policy digest，整个哈希图保持无环。

当前 `packaging::raw_image` 只向 C3 production 路径提供
`write_exact_six_c3_raw_image(&C3BootBundleAssembly, ...)`。`C3BootBundleAssembly` 没有公开
constructor，只能由六个已验证 root artifact、formal kernel artifact 和无参 machine manifest
在同一 host 进程内构造；旧 `RawImageBuildSpec` / `bundle_path` 入口已删除。raw writer
在读取 boot signing key 和创建输出前重验 machine-policy digest、bundle digest/header、
generation、image geometry 和 slot capacity，且拒绝 boot key 与任一 root detached provenance
signing key 同角色。provenance key-id 只作为 opaque assembly 内部的有界角色隔离事实，
不写入 bundle、manifest 或 generated source。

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
Device aperture字段曾把digest domain推进为v2；BootServiceSet policy正式进入manifest后再无兼容推进为
`SOS.boot-machine-policy.v3\0`。2026-09-09再将独立provenance epoch/roster纳入同一manifest，
无兼容推进至`SOS.boot-machine-policy.v4\0`：在原boot roster之后、BootServiceSet digest之前
编码epoch u64LE、count u32LE、reserved u32LE=0与完整key ID/public key pairs。
不保留旧摘要计算、旧constructor或运行时选择。
C4把独立CatalogBinding接到同一字段顺序之后，无兼容推进至
`SOS.boot-machine-policy.v5\0`；§268已完成唯一manifest及host/HS/SoS联合切换，
不保留v4/v5运行期探测。CatalogBinding是必选输入，不是handle、UserId或启动许可。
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

**当前 host 闭包状态（2026-08-31）**：`build-c3-profile-source` 已从同一组六根 ELF
确定性重建完整 artifacts 并与受审阅 source 逐字节对账；
`build-c3-raw-image` 随后在同一 host 进程内重建六根、从 formal SoS ELF 形成固定
`24/25` kernel pair、组装并回读 exact `6/5/26` bundle，最后才读取外部 boot
signing key 并进入 raw-slot 签名/发布。输出仍使用 no-clobber、file sync、同目录
publish 和 directory sync，不包含 workspace topology，不会从 A/B boot slot 推导 A/B workspace。

formal gate 已把“六根构建→profile byte-compare”放在 machine-bound formal HiveBase/SoS
构建之前，并在最终调用上述 raw builder。本开发环境没有
`SCRIPTOS_C3_BOOT_SIGNING_KEY`，因此只完成了 host/cross/focused 机制验证，未实际
运行外部密钥支持的最终 signed raw-image gate；该边界必须保持显式失败，不得误报全门已绿。
同时，formal-c3 production runtime 仍未从 raw slot 完成 BootGeneration materialization、
PM-first/StartCommit 和 QEMU 启动证据；host 构建闭包已实现不等于 generation reachable。

同crate现也提供canonical `KernelBootstrapPlan` writer机制：它保持调用方mapping顺序、填充exact v1
revision/flags并立即经shared decoder回读；它不解析ELF、不完成relocation、不选择placement，也不把
任意bytes升级为正式kernel pair。

## C3 headless BootServiceSet profile（2026-08-30 修正）

当前仓库的C3 test machine generation固定下面的canonical root顺序和direct
`StartAfter` edges。数值role id只在该generation中稳定，以`root_index + 1`分配；
kernel只消费manifest记录，不包含这张角色表或固定root count。依赖是Ready gate；
`Entropy`可以以`Unseeded`发布Ready。C3只建立machine substrate，不建立normal workspace。

| index | RootRoleId | root | direct StartAfter |
|---:|---:|---|---|
| 0 | 1 | PM | — |
| 1 | 2 | SYSTEM MM | PM |
| 2 | 3 | block driver | SYSTEM MM |
| 3 | 4 | virtio-rng driver | SYSTEM MM |
| 4 | 5 | raw-store | block driver |
| 5 | 6 | Entropy Service | virtio-rng driver |

该exact六根profile是headless C3闭包。raw-store在C3中只做mount/recovery：没有
authorized client domain，没有ObjectPut stream，也没有provider-private put staging。
Package Store、Identity、Credential、bootstrap assembler、Terminal Provider、Workspace Environment
Service和shell都不属于C3；不得用optional record、disabled root、dummy role或预编译
future binding把它们塞进本表。SYSTEM boot workspace仍是machine-local slot 0且不计作
normal workspace。

C4是一个新machine generation的无兼容hard cut。按D131在七根之后按exact顺序
原子加入`Package Store / Identity Service / Credential Service / bootstrap assembler`，
direct edges分别为`Package<-raw-store`、`Identity<-raw-store`、
`Credential<-Identity+Entropy`、`assembler<-Package+Identity`，形成exact十一根profile。
新profile同时引入四个protected raw-store domain及其bounded put staging、canonical
`BootstrapPackageCatalog`的exact digest及默认 normal workspace 的装配输入。catalog只携带
bootstrap assembler要评估的PackageRevision/action seed，不携带capability或AssemblyRevision；
Package Store验证catalog receipt后，assembler才可以验证并准备后续装配输入。
缺失或错配必须使C4失败，不能从FAT、boot bundle普通应用或RAM store补
executable source旁路。

**2026-09-07 用户裁决（收窄 C4 出口，保留 M1 目标；root数已由D131改为十一）**：C4 只完成无用户
准备；不发布用户 admission，不激活 normal 用户环境，不以普通 StartCommit 启动首个用户程序。
Identity/Credential 可以恢复控制面状态，空库保持无用户；首用户 enrollment、初始 membership、
正常 authentication/admission 与首次用户执行统一在 C5 的可信终端路径闭合。C5 以包含 Terminal
Provider 的新 exact generation 消费同样受验证的包/装配输入，不继承 C4 的运行期 handle、permit
或身份。C4 的冷启动出口因此不依赖未来终端或预置账号。该裁决取代此前“C4 十根同时闭合首个
normal workspace/首执行”的阶段要求，不增加 root、login service 或兼容分支；权威运行语义见
`architecture/lifecycle/boot-and-initialization.md` 与 D128。

C4的D92分界已于2026-08-30按方案B硬裁决：PackageRevision固定self content、runtime semantic
contracts与canonical requirements，exact provider revision/export只由PackageInstance/AssemblyRevision
固定。实现前仍必须完成ordinary requirement schema与canonical corpus，不能由局部producer自造codec。
独立provenance roster/epoch形状于2026-09-09固定；§268已连同CatalogBinding进入唯一manifest v5，
详见[machine provenance设计](../../openspec/changes/poc-to-target-cutover/machine-provenance-design.md)。
boot签名与provenance签名各自命中对应roster；root发布验签，target认证同一policy与内容，
不新增attestation bundle object、policy page或运行期authority。C4设计门已完成，当前按tasks §5
实施；host工件通过不能代替实际服务消费或用户admission证据。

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
machine-policy digest。当前 exact-six checked source 已经把六个真实 C3 SYSTEM root artifact
的 object/package/profile 事实并入唯一 machine manifest，不使用 Native probe、dummy root
或 optional role。host builder 也已具备使用该 manifest 构造并回读 formal kernel pair、exact
bundle 和 raw image 的唯一路径，focused fixture证据已通过；本环境仍未使用外部boot key
运行完整exact门。尚未闭合的是 production raw-slot orchestrator 对这份 generation 的
materialize/StartCommit 以及 QEMU 端到端证据；在那之前 D125 只能记为 host
generation binding 完成，不能记为 production reachable。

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
C3 raw-store不得具有provider-private ObjectPut staging mapping；其authorized client domain和
staging page count均为零，resolver对所有caller恒为未授权。C4必须使用新的raw-store
PackageRevision、ReadyContract和RootImagePlan原子引入四个boot-sealed base domain及每domain
64页的bounded staging；届时exact staging mapping与domain order一起进入新machine profile。
不得在C3中保留隐藏capacity、dummy domain或future role binding。
PM/MM root不得携带上述profile，driver root必须恰有一个Device publication。mapping实际形态与Endpoint
client/provider ancestry现由SoS semantic verifier对canonical RootImagePlan和handle plan交叉核验：要求
完整RW+NX `ZeroedPrivate` mapping、exact page count、非stack/TLS/startup/env、唯一non-delegated
SystemMemory Invoke client、含`Device.BindDma`的Device，并复用通用Endpoint graph证明provider位于
StartAfter ancestry。验证结果以profile count + domain-separated set digest进入`BootRootBlueprint`和
`BootRootInput v6`，完整profile不复制为第二份kernel policy；运行期只能由受信machine resolver重新呈示并
复算全等。
PM、MM、block、rng与raw-store已有五份按当前ABI v5/RootImagePlan v3重建的源代码/产物形态；
ABI v4和RootImagePlan v1/v2 decoder已删除，五份plan中的mapping均显式为Ordinary。Entropy也已
形成包含SystemSecret state/source/stack、Ordinary control、五槽grant、source bulk profile和signed provenance的
完整artifact，并有真实`Ready(Unseeded)`/source/reseed/Random provider生产循环。exact六根
checked profile、machine-policy digest、formal kernel pair、bundle 与 raw image 的 host 生成/对账路径已闭合；
外部 boot key 支持的完整 formal gate、production materialize/StartCommit 和 QEMU raw-slot
运行证据仍缺，因此C3 production boot仍不可宣称任何post-MM Device root可达。
Package、Identity、Credential、assembler只能在后续C4十根
generation中原子加入。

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

这一局部producer仍不单独写入`MachineGenerationManifest`。完整六根C3 profile进入前，formal verifier只
构建和验收不可达root产物；禁止临时把rng root接入旧runtime、添加占位Entropy root或为测试开放第二条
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

三块provider-private writable区域不能由host producer在ELF之外凭空追加。Entropy专用linker必须分别
导出`__scriptos_entropy_state_start`、`__scriptos_entropy_source_scratch_start`与
`__scriptos_entropy_control_start`，并把它们放入三个互不重叠、各恰一页、zero-file-byte、RW+NX的
独立`PT_LOAD`；Native代码只通过这些PIE相对符号取得地址。artifact producer必须像driver/raw-store
producer一样从真实ELF符号反查exact mapping，拒绝缺失、重复、别名、错误大小/权限/alignment或额外
writable `PT_LOAD`，随后只把state/source两页和stack重新分类为`SystemSecret`，control保持
`Ordinary`。禁止生成没有ELF符号可达性的synthetic mapping。五槽intent、Endpoint/facet publication、
bulk profile与root policy继续落在既有`shared::system_boot`/machine input及
`MachineBootRootProfile`中；不得为Entropy再定义一份平行machine-root policy schema。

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

terminal action 的选择不早于 Invocation terminal 事务获胜。`PreparedInvocationTerminal` 与 Buffer
`Terminating(action)` 在首个 mapping effect 前只是同一短事务内的可撤销 reservation；任一 VM、resident、
execution-view 或 result-staging preflight 失败，都必须把它们联合撤回到 `Invocation::Pending +
BulkCustody::Published`，不得留下 action 高水位。只有 mapping commit 开始后的不可失败尾段才固定 action；
因此一次及时 Reply 的失败预检不能阻止后续 deadline 重新选择 `RevokeOwner`。

RootImagePlan直接无兼容推进为v3/magic3，64-byte mapping record不扩长：permissions `u16`低octet的
bits0..2继续表示RWX且bits3..7为零，高octet编码闭集`MemorySecurityClass`，`0=Ordinary`、
`1=SystemSecret`、`2..255`拒绝。ELF/plan只声明
需求；`MachineBootRootProfile.root_image_plan_digest`对完整plan exact批准，root semantic verifier再
要求Entropy的stack、DRBG state/provisional digest与source scratch均为SystemSecret；sealed RX/RO、
只读StartupData与一页只承载Receive/result/descriptor的exact control scratch为Ordinary；初始
RootImagePlan除此之外不得有额外writable mapping。invocation期间的caller Ordinary bulk projection不属于
初始plan。SystemSecret boot mapping只允许zero-backed
`ZeroedPrivate`或`Stack`、RW+NX、Preserve+Wired并受明确SYSTEM charge；禁止file backing及未获联合门批准的DMA（C4 block窄例外见本文末）、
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
Ordinary fallback或第二份MappingRecord class字段。该状态不解除Entropy/SystemSecret production
loop、D90 typed final closure、唯一runtime aggregate和exact六根C3 generation的后续门。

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
non-DMA Endpoint bulk、DMA和未来debug/content-export默认在产生Buffer/pin/handle前拒绝SystemSecret；
C4 block仅按本文末的原binding联合门批准Secret DMA，不改变其它默认拒绝；
默认bulk只接受Ordinary；Entropy exact source scratch和本文末C4 raw→block、Credential→raw窗口由各自窄联合门
批准。当前D90
仍缺generic typed AddressSpace reclaim与exact逐页scrub/recycle receipt的全部生产证据；该债务清零前
Entropy/Credential artifact可以进入受审阅的host profile/bundle，但不得在production runtime
materialize、StartCommit或发布Endpoint。不能增加secret专用reclaim旁路。

D109还要求先将Native ABI无兼容推进至v5：StartCommit全链保留`WorkspaceGeneration`，
`ReceivedInvocationEnvelope v2`增加received Endpoint ObjectRef/Epoch。Entropy package只编译ABI v5；
不得从v4信封、InitialHandle槽位或payload猜这些domain事实。完整算法、health、reseed、quota和
NORMAL/VERIFY隔离见RandomInterface规格。

## C4实施投影（2026-09-09，临时§137）

C3出口和4.1–4.5设计门完成，当前按[十一根实施设计](../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)
及tasks §5实现。D131七根后按Package、Identity、Credential、assembler顺序加入，
四个raw domain分别为1/2/3/4；roles为8/9/10/11，两个编号域不得混用。
按既有四object/root加kernel pair规则推得46 objects、kernel indices 44/45和12条依赖；
完整拓扑见实施设计，生产值仍由唯一profile派生，不另建kernel角色表。

Catalog expected commitment及selector来自同一machine provisioning source，普通包位于
原raw namespace，不进入BootBundle。5.1必须固定交付wire与root工件→manifest→kernel
无环构建；5.6前必须齐备真实Entry/Ready、InitialHandlePlan、handle/publication policy、
grant revision及容量，不用拓扑表代签这些契约。C4只准备默认normal输入，不假造UserId
或已激活Assembly；本条是实施裁决，尚无十一根运行证据。本文旧日期表保留历史含义。


C4临时§161补充存储中转裁决：原Secret默认拒绝门继续适用；在十一根一次投影时，增加
machine联合验证的exact SYSTEM block两页DriverPrivateBounce和raw/block独占中转，
不开放generic Secret DMA/bulk。class必须贯穿原mapping、pin plan、receipt与重验，回收
沿原D90，不建立secret旁路。raw到block读写统一使用WriteTransferred/RW，公开descriptor
仍为Ordinary；具体边界见上述实施设计及临时§161。临时§162已实现block classified工件、Ready v3和
boot/MM/live Device的窄DMA门：原binding捕获class并纳入runtime digest v2，pin与重验只能
消费该绑定，Secret要求live Block Device。临时§164已接入raw read/write/private scratch/stack分类
以及原raw→block两profile的boot/MM Secret联合门：exact raw Entry/角色、block直接依赖、完整两profile
与RW独占模式、预算、live endpoint/owner mapping一起重验；错class/空集合不退回Ordinary。
原Secret memory保持Private，WriteTransferred仅表示Buffer custody。临时§165接入Credential两窗口：
raw读取页为Secret，Identity响应页为Ordinary，两者均为一页RW/NX、WriteTransferred。boot与producer
共用state/raw/Identity/stack分类检查，MM按exact root/Entry、完整profile集合和对应provider route重验；
不能把raw窗口降级为Ordinary后退回generic路径。Credential仅直接依赖Entropy和Identity，raw通过
Identity的祖先依赖保证先启动。§268已联合四domain/四slot、十一根投影与签名盘，
实际QEMU入口通过；十一根Ready与存储端到端闭包仍需服务运行证据。

### 2026-09-13：C4 运行期内存 policy 输入

依据已确认的[运行期内存准入分工](../../openspec/changes/poc-to-target-cutover/runtime-memory-admission-design.md)，C4 的同一 BootServiceSet policy 必须显式给出 workspace 的 virtual/preserve/resident 页 ceiling、machine/workspace/pager/reclaim 四类可靠容量保底，以及完整 root 顺序下每项 RootRoleId 和三类子 ceiling。workspace identity/generation 与 machine epoch 复用原 profile/manifest 字段，不增 UserId、第二份 workspace 身份或独立策略来源。

页数统一以 4KiB 计量，零表示拒绝，不设无限哨兵；页数到字节及 reserve 合计须无溢出。子 ceiling 逐维不超过父 ceiling，virtual ceiling 还受原 LayoutWindow 限制；子 ceiling 可以重叠，不预留其和。四类 reserve 是互斥预算类别；实际 backing/元数据/extent 对齐成本与可兑现容量由资源 owner 对 InventoryFrozen/FrameLedger 核算，静态 policy 不签发 receipt。

完整内存组件使用 `ScriptOS BootServiceSetPolicy v7\0`：保留原 v6 全部字段顺序，在末尾依次追加 workspace 的 virtual/preserve/resident u64LE、machine/workspace/pager/reclaim reserve u64LE，再按原 root 顺序追加 RootRoleId u64LE 与 virtual/preserve/resident u64LE。root 数量复用前部 count；组件必须恰好覆盖相同 root 数量和角色。该摘要仍在同一 machine preimage 的 BootServiceSet digest 位置，C4 外层继续使用含 CatalogBinding 的 v5。C4 摘要入口同时核对十一根 count/role/PM/MM 与直接依赖表，拒绝缺少组件或非 C4 roster 的 profile。

当前实现证据（§268）：唯一QEMU profile的workspace virtual/preserve/resident为
4096/2048/2048页，十一根各1024/1024/1024页，四类reserve各512页。它们是显式部署额度
与可靠容量保底，不是最低消费量或静态分配承诺。原HS BootMachinePolicy在C4构建中接原
WorkspaceMemoryJournal；真实QEMU入口已完成全部启动claim。默认未选C4的HS仍拒绝
带runtime memory组件的profile；一个工件只接受自己编译的导入契约，没有运行期选择。
匿名Preserve仍先预留resident/VM metadata才向HS作承诺，未知结果不退款；不能由上述
ceiling反推一次请求一定成功，也不新增全局ceiling必须小于metadata数组的限制。

### C4 内存导入契约（2026-09-13，实施接线）

`c4-memory-import` 在构建期选中 SOSMMI6，默认冻结 C3 仍只编译 SOSMMI5。一个工件只接受所选 revision；不存在根据 wire 版本或 root 数量选择另一 decoder 的行为。C4 的 semantic verifier 从同一受信 BootServiceSet policy 复制额度与身份，经原 blueprint/materializer 写入 sealed import window；SYSTEM MM stage 原 registry 后保留这些事实，不能从 catalog 或新默认常量补齐。HS已沿原owner/journal接通C4，默认未选C4的拒绝门继续保留。

SOSMMI6 header 保留原 24 words（word22/23 仍必须为零），再追加 machine-policy epoch、SYSTEM workspace ID、workspace generation 各一 word，完整 BootServiceSet policy digest 四 words，workspace virtual/preserve/resident 各一 word，machine/workspace/pager/reclaim reserve 各一 word，共 38 words。root payload 保留原16words后追加三类子额度，共19words。所有 word 为 u64LE，workspace generation 高32位必须为零；magic 为 `SOSMMI6\0`、schema revision 为6，transfer digest 域为 `ScriptOS Boot Memory Import Substrate Stream v6\0`。新字段同时进入原 registry/handoff 绑定，避免只更新 transport 而未更新 Ready 所消费的语义快照。

producer 在对象生成前校验每root初始 virtual（含guard）、Preserve（private image/zero/stack）和 resident 实际需求及整个workspace的合计；ceiling本身的子项和仍可超过父ceiling。MM沿同一stream核对身份和初始占用，额度不足不得stage半个registry。导入不等于HS可靠容量准入，也不授权恢复reserve消费。

C4 使用 `ScriptOS BootMemoryObjectRegistry v4\0` 与 `ScriptOS BootRootInput v7\0`，分别将完整 policy 和 root ceiling 绑定到原交接/启动摘要；C3 仍为原 v3/v6。消费端编译期核对 shared revision，Cargo feature 合并只启用共享 wire 而未启用 kernel/MM 本地准入时必须编译失败。MM 只从内核控制的精确 sealed BootMemoryHandoff 读取该快照；policy digest 是原受信生产链的绑定事实，不是可由客户端提交的独立批准凭据，也不在 MM 内嵌第二份 machine policy。
