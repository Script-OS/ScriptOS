# 包对象、Package Store 与不可变代际（原 §2.12）

> 2026-09-09 C4实施边界见[十一根实施设计](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
> Catalog与普通包沿原持久raw namespace供给；expected commitment/selector来自唯一machine
> provisioning source，磁盘自报值不生成expected。Package实际重验record/对象/当前trust后，
> assembler消费同代已授权、绑定exact revisions与原发布事实的结果；它不构成用户启动授权。
> [Catalog v1](../../interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)复用原dependency
> forest及action seed。C4 Package Entry 已接入独立 CatalogBinding、revision Ref、历史闭包与当前
> trust 校验；assembler 通过 Describe/Range 消费 receipt 与全文并持久 preparation。最终 C4
> phase exit 的 guest 范围见[验收复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。
> 该无用户准备不实现运行期用户 Promote、Assembly 激活、普通 `/app`/`/deps` 或用户执行授权。

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.12 包对象、Package Store 与不可变代际

### 2.12.1 包不是封闭的应用类型

`PackageId` 表示逻辑包身份，`PackageRevision` 表示由内容、运行语义和dependency requirements hash固定的不可变自身版本；`PackageInstanceId` 由PackageRevision、resolved DependencyBindings和realm policy确定。它不是机器全局 principal，只有和 exact `ExecutionSubject + WorkspaceId` 放在一起才有身份含义。普通 assembler 在自己的 workspace/subject 域中分配，BootServiceSet 则由 boot transaction 在 exact `(BootGenerationId, RootRoleId, SYSTEM WorkspaceId)` 域中按 canonical root 顺序本地铸造。两个域出现相同数值不表示同一个包实例，也不能只拿一个裸 `PackageInstanceId` 做授权、配额或审计关联。

Boot root 的 closed-world dependency/realm 事实由它的 `root_input_digest` 固定：其中已经包含 exact package revision、StartAfter、image/context/initial-handle plan。运行期 ID 只是在这些事实全部通过后分配的本地名字，不从磁盘整数产生，也不截断 digest。普通 workspace 仍使用 committed AssemblyRevision 中的 PackageRevision、DependencyBindings 与 realm policy；boot 的局部铸造不能变成绕过 assembler 的通用包注册入口。

包不使用“命令/图形应用/服务/资源包”互斥枚举，而由下列可组合内容特征描述：

| 特征 | 含义 |
|---|---|
| Entrypoint | 可由 action、服务启动或显式调用的入口 |
| ExecutableObject | ELF、WASM、脚本或其他 loader 支持的执行对象 |
| RuntimeCode | 动态库、模块、进程内插件 |
| Resource | UI、字体、模型、模板、本地化等不可变数据 |
| Metadata | 图标、许可证和展示信息；不是授权权威 |
| Export | 允许 consumer 从 `/deps` 看到的内容子集 |
| ProvidedInterface | 通过 InterfaceId 暴露的进程外服务；versioned contract 固定 operation/request/attachment 结构边界 |

独立系统命令只是“有 Entrypoint/ExecutableObject、没有自带资源树”的包形态；完整应用可以同时拥有入口、代码、资源、exports 和 provided interfaces。包形态不隐含信任等级或 SYSTEM 权限。manifest 可以保留任意生态内部布局，但必须为对象声明 hash、内容分类、loader/ABI、execute 权和 export contract；系统不得靠文件扩展名或固定路径猜测对象语义。

ProvidedInterface contract 是 PackageRevision 内容身份的一部分：改变 interface revision、
operation/mode/call-kind、request shape 或 attachment 结构上限都必须得到新的 revision。
它不携带部署权威；CPU/内存/I/O、outstanding、deadline、realm 与最终 delegation
ceiling 属于 AssemblyRevision 的 provider resource/capability policy。Assembler 只能从两者确定性
求交得到 exact effective invocation policy，无解则拒绝整个装配版本；运行时不再从包 manifest
或可变配置重算。完整安全与安装契约见
[`kernel/ipc.md`](../kernel/ipc.md) §2.16。

### 2.12.2 下载、提升、装配与多版本

包安装使用以下边界：

1. 普通 workspace 包管理器按该 workspace 的代理、网络和用户交互下载到 workspace staging；进度和临时空间计入该 workspace。
2. 包管理器把候选对象句柄、来源和期望 hash 交给 SYSTEM Package Store。
3. Package Store 独立读取、校验 hash/signature、解析内容分类并提升为 persistent raw store 中的不可变 PackageRevision；失败对象不能进入可执行池。
4. Package Store 返回 ready reference；assembler 与 workspace 持有者按策略生成新的 AssemblyRevision。
5. 新装配版本原子激活；成功后 staging 可回收。已有进程和 rollback references 继续固定旧对象。

普通包发布采用exact PackageRevision索引的first-published-wins：完整原始对象、manifest、
存储映射与本次准入证据先持久化，再由Package Store在自己的raw domain中以缺席CAS发布
指向完整发布记录的Ref。这个CAS的durable anchor是包发布线性点；单个raw ObjectPut、
host文件存在或回复发送都不能代替它。后到候选核对既有winner，不覆盖发布历史。
原raw层不理解包记录中的子引用，Package Store必须保留整个已发布闭包的持有关系。
发布历史不冻结当前trust policy，也不授予Assembly或启动权限。回复丢失由Package Store
自己的operation journal和索引恢复，不能依赖raw层仅保存最新一项的terminal receipt。
具体边界、定量格式和实施验收见[发布设计](../../../openspec/changes/poc-to-target-cutover/package-publication-design.md)。

原始包对象到raw-store的映射由[package object storage v1](../../interfaces/storage-formats/package-object-storage-v1.0.md)
固定：256KiB片段、4KiB顺序索引页及绑定完整ObjectHash/长度的根描述。shared校验器按
有界读取核对每个raw对象和完整原始摘要，分片不改变PackageRevision。该检查不证明
domain claim或durable publication。[package record v1](../../interfaces/storage-formats/package-record-v1.0.md)
现已固定完整manifest、所有对象映射、原policy快照及所选证明集合，Native host检查复用
原full-self/profile/当前provenance与逐映射完整读取。发布格式及原raw计划/页镜像恢复
已通过C4的4.4设计门；C4 Package Entry 已在 Ready 前恢复 publication journal、核全部历史成功闭包，并按独立 catalog binding 与 revision Ref 验证当前 Native winners 的对象、provenance 和 profile；assembler 对 receipt 与 catalog 全文重新核对后持久 preparation。最终 C4 phase exit 包含真实正常 Entry、同链新盘/重启及故障闭包，详见[验收复核](../../../openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md)。本出口无用户；运行期用户 staging/Promote、Assembly 激活和普通应用执行仍属后续门。候选要求policy快照匹配当前输入；
已发布记录按独立当前policy重验原证明，roster增补不会仅因快照不同而失效，撤销key或
epoch变化仍拒绝当前检查。历史发布结果保留，候选或当前检查成功都不代替启动授权。

operation/terminal现由[publication journal v1](../../interfaces/storage-formats/package-publication-journal-v1.0.md)
固定：单个Head、交替的Prepare/Terminal不可变链和caller持久重试token；Prepare记录原索引
缺席/已有winner，使相同candidate的Published与Existing仍可恢复区分。M1保留历史和全部
claims，预算不足的扫描不能报告缺席，容量不足不能伪造终局。codec与历史检查不提供当前
caller权限；原raw写入及挂载恢复验证仍待完成。

依赖的选择在装配版本生成时完成，运行期只映射已锁定结果；禁止在首次打开 `/deps` 文件或首次调用接口时静默重新做版本求解。PackageRevision中的requirements只定义可接受集合，不是已选择结果。optional requirement本身变化会产生新PackageRevision；同一requirements下的provider选择变化只产生新PackageInstance与AssemblyRevision。同一workspace内多个版本可以并存，各consumer的exact binding决定使用哪个版本。

因此PackageRevision本身不对某个候选provider revision持有强引用，也不能据此阻止其GC；exact依赖的
强引用与回收pin由live AssemblyRevision、PackageInstance、rollback/runtime references共同拥有。
Package Store只能按这些已提交引用维护refs/GC，不能把“满足过某项requirement”解释为永久依赖边。

内容依赖表的定量格式见[package-content-requirements v1.0](../../interfaces/storage-formats/package-content-requirements-v1.0.md)。
它只表达RuntimeCode/Resource的包内slot及logical PackageId约束；进程外ServiceRequirements保持
InterfaceId键域，其[服务表v1.0](../../interfaces/storage-formats/package-service-requirements-v1.0.md)
采用mandatory、exact revision与whole contract匹配，不绑定provider或deployment policy。
完整manifest外层、自身对象hash/revision及引用规则现由[package-manifest v2.0](../../interfaces/storage-formats/package-manifest-v2.0.md)固定，
设计边界见[C4设计稿](../../../openspec/changes/poc-to-target-cutover/package-manifest-design.md)。共享codec可核对完整
结构、原始对象hash与ProvidedInterface全文；真实provider行为、Native深验证与装配corpus尚未完成。Native DT_NEEDED必须有binding，只有Resource内容依赖可标optional；完整manifest
与PackageRevision preimage仍须C4设计门闭合，不能把该表parser当作包或ELF验证器。

### 2.12.3 Package Store 的信任边界

Package Store 是 dedicated SYSTEM control workspace 中的高信任 VU 服务。普通用户和普通 workspace 不能登录、替换、调试、挂载、遍历或观察其全局池；只通过受限的 stage/promote/reference/inspect-summary 协议交互。它不进入微内核，也不进入 HiveBase-H：

- HiveBase-H 只提供存储账本、配额、物理帧、sealed object handle 和 RO/RX 映射机制；
- SoS 微内核不理解包格式、版本或签名策略；
- Package Store 负责全局 pool/index/refs/GC 和 cache；
- assembler 负责某个 workspace 选择什么以及如何装配。

固定地址、固定大小、QEMU loader 预装的 package cache 只允许作为 POC 过渡。目标 cache 是动态 sealed cache：Package Store 获得已分配帧并写入，校验后 seal/revoke write，得到 `SealedObjectHandle`；assembler 只能请求把该 handle 以 RO/RX 映射给获授权 PackageInstance。cache 可驱逐，persistent raw store 始终是权威来源。

### 2.12.4 不可变系统代际

不可变更新分为两层：

- **machine generation**：firmware、HiveBase-H/M 和最小机器 bootstrap；只在 boot/single-user/recovery 中切换；
- **workspace boot generation**：SoS kernel、BootServiceSet、PM、最小 block/store client、bootstrap assembler，以及 SYSTEM control workspace 中的 bootstrap Package Store，签名且不可变；更新产生新 generation，经重启切换，旧 generation 保留用于 rollback。

运行期只允许用户态 package/assembly 重装配，不替换正在运行的 SoS kernel。bootstrap Package Store 可以在验证 persistent store 后把服务移交给受信任的较新 runtime Package Store，但移交双方、对象版本和恢复入口都属于 boot generation 契约。persistent store 不可用或校验失败时，系统进入显式 recovery workspace，不能静默退回 RAM store 并伪装成正常启动。

### 2.12.5 closed-world SYSTEM root 的包身份

boot bundle 中的 SYSTEM root 不能用“只要 nonzero”的占位值冒充 PackageRevision。在 bootstrap
Package Store 可运行以前，offline trusted producer 代行同一项纯内容身份工作：校验原始
ScriptOS Native ELF，从 canonical package facts 重算 revision，再用这个 revision 派生
`RootImagePlan + RootImageBytes`。SoS 仍然不解析 ELF 或包 manifest，只验证 signed plan 中的
revision 与 D125 profile、ExecutionContext 和其他 root input 全等。

closed-world producer 使用 domain-separated BLAKE3，从以下 canonical facts 重算
`PackageRevision`：

```text
raw ELF exact bytes + length
EntryContractId + ReadyContractDigest
TargetSemanticProfileId + required ISA features
KernelABIRevision + TrapAbiClass + StartupAbiRevision
RootLoaderPolicyRevision
canonical DependencyRequirements
```

ordinary requirement按`DependencySlotId`严格递增，至少固定provider identity、version constraint、
ABI contract、symbol-version set、optional revision pin和requirement flags；exact provider
PackageRevision/export graph不进入这个preimage。当前C3 SYSTEM root loader policy拒绝runtime import/
relocation，因此其canonical requirement set固定为空。closed-world producer使用
`ScriptOS SYSTEM Root PackageRevision v2\0`并显式编码零requirement count；旧v1公式、
`--dependency-binding`输入和exact-binding特例全部删除。

`TargetSemanticProfileId` 只规范化会改变调用约定、数据布局、指令要求或 loader行为的目标语义；
不得把 compiler identity、原始 target spec、Cargo 命令行或完整 flags 塞进该字段。原始 ELF 是包
内容权威；规范化的 load-ready image 是可从它重建并单独 seal 的派生对象，不得使两个原始包静默
合并身份。同bytes但semantic contract或canonical requirements不同必须得到不同revision；三者
均相同才必须得到同一revision，不因构建路径不同而破坏内容去重。

完整构建过程另形成可多对一绑定 PackageRevision 的 signed `BuildProvenanceAttestation`。其 canonical
payload 至少覆盖 exact PackageRevision、source revision/content digest、compiler/toolchain identity、
custom target spec digest、Cargo/build-std invocation、完整 codegen/link flags、linker script digest、
受声明的构建环境输入、builder identity 与 provenance schema；签名同时绑定 signing key id 与 trust
policy epoch。Package Store/admission policy 独立验证 attestation 的签名、信任域与策略要求。不同
attestation 可以支持或否定对同一 PackageRevision 的信任结论，但不得改变 revision、产生替代代码
bytes或充当执行capability。只有某项构建事实确实改变运行语义时，才把其canonical semantic id加入上
一公式；原始命令行仍只留在attestation。

root role/index、BootGeneration、root image object ordinal、stack size、deadline、placement 与 initial grants
属于部署或机器策略，不进入 PackageRevision；它们由 RootImagePlan、ExecutionContext、
D125 profile 和 `root_input_digest` 固定。这个分界使同一个 exact 包可被不同允许的部署
复用，又保证代码、接口、dependency requirement或Native运行语义契约任一漂移都得到新revision。
满足同一requirements的exact provider选择漂移则必须得到新的PackageInstance/AssemblyRevision，不能
伪装成PackageRevision变化或沿用旧ActionHandle/NativeLoadPlan。纯
静态链接的PM v1与MM v4.1都没有运行时PackageRevision dependency；Rust crate dependency已经
成为各自 exact ELF 内容，不伪造成 `/deps` 边。PM 的 package contract固定 entry/Ready vocabulary；
MM的package contract还通过shared boot-memory stream revision、supported import profile与
`MM_ENTRY_CONTRACT_ID` 固定其 bootstrap 行为。host producer只能选择canonical `pm-v1.1`或`mm-v4.1`；旧
`mm-v2.1` selector已经删除，不存在并存或alias。调用方不能手填
EntryContract/Ready digest；同一ELF以不同system-root contract生产时必须得到
不同 PackageRevision并在 admission 时按 exact role拒绝错配。

高层 producer 输出 `package_revision_digest + RootImagePlan + RootImageBytes`，并把 detached signed
`BuildProvenanceAttestation` 作为供应链对象单独交付；attestation不进入RootImagePlan、不新增可传递
package capability或第二种启动receipt。后续 manifest/profile producer从canonical plan回读revision；
Package Store从persistent manifest/content独立重算revision，再按当前admission policy独立验证一个或
多个attestation。v1 exact encoding、input digest与signature coverage由
[`build-provenance-v1.1.md`](../../interfaces/storage-formats/build-provenance-v1.1.md)唯一固定；当前
closed-world producer已经输出并自验该detached对象，旧的`NativeBuildContractDigest`不再进入
PackageRevision公式。


### C4离线初始包池（临时§139）

离线provisioner先验证catalog/所有Native对象/全部provenance与独立machine policy，再由
原raw ObjectPutNew/expected-absent RefCAS生成新normal namespace的Package domain 1。
原片段、索引页、record、catalog全保留claim；重复raw bytes只存一份，同revision不同完整
record作为含糊provisioning输入拒绝。离线过程没有服务Promote caller/token，不伪造空journal，
服务后续操作从自己的真实Prepare开始并观察已有revision winner。其authority是机器离线
provisioning，不是把host文件发布充作Endpoint的durable receipt。

文件在全部原mount闭包通过后才原子发布，失败不更新既有artifact。当前Close plan未实现，
新文件保留实际Open，首次runtime走RecoverOpen；不通过改anchor伪造Closed。详细输入交付
及阶段边界见[实施设计](../../../openspec/changes/poc-to-target-cutover/c4-implementation-design.md)。
