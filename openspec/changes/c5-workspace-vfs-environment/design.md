# C5 typed VFS、持久数据与 Workspace Environment — 设计

## Status

PROPOSED；现有权威继续有效。建议在对应架构/规格门关闭前不能作为生产实现授权。

## Context
权威：[namespace](../../../docs/architecture/storage/namespace-layout.md)、[symlink](../../../docs/architecture/system-services/filesystem-and-namespace.md)、[data/safe](../../../docs/architecture/workspace/app-deps-safe-data.md)、[env](../../../docs/architecture/system-services/workspace-environment.md)、[容量](../../../docs/architecture/storage/capacity-accounting.md)。
B固定owner/transport，D提供真实User。normal VFS/Environment分别持本地raw域，以SYSTEM身份普通启动；NoEnvironment服务不能依赖自身env。
Environment启动节点与[D3服务蓝图](../c5-service-startup-blueprint/design.md)联合固定；其SYSTEM普通启动必须可在用户登录前完成，用户data/env投影仍按真实admission准备。

## Decisions
- Namespace从同一checked Assembly派生七根；data到exact UserId/subtree，safe到workspace/User/Package/branch，tmp到activation，mnt无binding不可见。用户名只作显示；/bin返回Action，不返回ELF。
- open绑定exact object/generation/rights和grant lineage；后续I/O重查撤销。rename不改变已打开对象，unlink只去名字；既有handle寿命与释放在wire明确，不以路径存在授权。
- create/rename/unlink/write在同owner树/Head内原子；跨owner rename在M1拒绝。逐chunk写可partial；metadata提交与durable分开，原store receipt才证明durable。
- 持久file chunks/tree revision/owner Head复用raw ObjectPut/Ref CAS。operation固定caller/token/candidate；unknown保留原状态、恢复核完整闭包；RAM树不冒充磁盘提交。
- D133已确认存储CoW原则。D139选择[路径复制B+树、extent共享与小文件内联](../c5-workspace-revision-projection/cow-storage-design.md)：4KiB节点payload、≤256-byte inline、≤64KiB extent、4KiB部分更新；无独立pack/在线CDC。写/rename/unlink成功须Head durable，reader pin与分支引用保留到合法结束。在线小写不得靠整文件扫描或整树复制实现，Package现有256KiB存储映射不随本项改变。
- resolver包含ResolutionRoot、final Follow/NoFollow、目录revision重验和累计path/follow/retry预算。绝对路径/..不逃授权；link不扩大DataGrant、补deps或伪造Action。
- safe每branch一write lease；升级撤旧writer，迁移新revision后与Assembly联合激活。最小同schema/显式迁移，不支持拒绝；持久结构共享不等于VM CoW。
- Environment独占base Head/session branch；export只改branch，显式CAS改base；NoEnvironment与合法空EnvBlock不同。服务签EnvView，assembler核allowlist/限额，MM映射RO+NX。
- 运行getenv只读已固定EnvBlock；后续修订不改旧页。服务死后已有getenv可读，新required-env launch fail-closed。cwd/identity/stdio/secret不得来自env权限。
- 容量取可信device/resource事实，区分system/others/own；可分配受grant/reserve/commitment/物理余量约束。包物理归system、reference逻辑量归使用方；盘更大不自动加grant。
- normal VFS访问SYSTEM raw/Package经B受限通道，本地Environment通过局部typed handles消费；VFS不取得整盘/其他domain权，也不以Environment为自身启动前置。

## Interface Gate
固定VFS schema/name bytes/enum continuation、ObjectRef/epoch/revoke、flags、partial/durable结果和resolver预算；file/tree/head格式；Env operations/View/Block canonical bytes与key/value/总量上限。复用StartupData v2，不造InitialHandleVector。

## Validation
真实读写/rename/unlink/同盘重启；old handle/revoke；同名新用户、safe跨包拒绝；link环/TOCTOU/越界；partial/满盘/receipt丢失；env CAS conflict/旧snapshot不变；容量脱敏。每持久点中断后执行原mount和owner恢复，不只decode fixture。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出E1, E2, E3, E4的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
