# Implementation Plan: VFS与环境持久化

> 状态：E1/E2存储核心、VFS rev2与E3 Native provider及消费链已合入；完整Namespace与联合Guest尚未验收。本文件是umbrella plan的逐片展开，不是第二份进度账本。从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/fs/src/vfs/file_system.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/fs/src/vfs/walk.rs`
- `crates/shared/src/environment_policy.rs`
- `docs/interfaces/storage-formats/assembly-data-grant-v1.0.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/vfs_service.rs`
- `crates/shared/src/vfs_revision.rs`
- `crates/system-services/src/bin/vfs.rs`
- `crates/system-services/src/bin/environment.rs`
- `crates/system-services/src/vfs_runtime.rs`
- `crates/system-services/src/environment_runtime.rs`
- `docs/interfaces/service-protocols/vfs-v1.0.md`
- `docs/interfaces/storage-formats/vfs-revision-v1.0.md`
- `docs/interfaces/service-protocols/environment-v1.0.md`

## Ordered slices

### E1 — CoW格式与typed VFS/Env codec

| 项目 | 合同 |
|---|---|
| 前置 | D133/D137/D139；原namespace/DataGrant/Env权威 |
| 交付与提交点 | 固定Directory name bytes→FileId、inode索引、extent三种B+树节点和分支Head tuple。4KiB metadata payload、≤256-byte inline、≤64KiB extent、4KiB部分更新；字段含schema/稳定scope/长度/校验/有界子refs，禁止BranchId迫使共享树重写。定义File/Directory读写/rename/unlink/遍历和Env base/session/view操作及界限。 |
| 拒绝/失败/恢复 | 坏节点/重叠extent/越界length/错scope/无授权拒绝；raw256KiB对象与64KiB读取限制逐项校验；不新增pack/在线CDC或物理collector。 |
| 必须验收 | T1codec双向/畸形/树split/路径复制/稀疏/truncate；计算record header+payload+路径最坏写放大，证明fork后读深度不随lineage增长。 |
| 交接给 | E2/E3、H1 |

E1/E2存储核心已接原 `vfs_revision` 格式：不可变B+树split/path-copy、相邻合并/root collapse、完整RawObjectId/scope/range检查，以及原branch Head CAS的create/read/write/rename/unlink/truncate。每个4KiB写单元只在Head durable后返回成功；unknown结果要求恢复，旧fork根与已打开FileId保持有效。Host定向4 PASS，实际RV64 lib check RC0（`vfs-service`）；`/tmp/scriptos-m1-vfs-core-test.log`、`/tmp/scriptos-m1-vfs-core-rv.log`。真实VFS Entry/provider、Raw8适配与File↔Byte调用已接入`crates/system-services/src/vfs_provider.rs`；E1/E2仍保持开放。

VFS rev2保留Directory原root/file的ResolutionRoot；`crates/system-services/src/vfs_provider.rs`逐段解析cwd、`.`、`..`与symlink，当前Head内查parent，窄root夹限，遍历复用`wire::STEPS`（64）。`crates/system-services/src/shell_runtime.rs`用实际cwd引用发未折叠lookup。`/app`、`/deps`已有retained immutable Namespace内容，`/bin`已有Action；完整七根仍缺checked Namespace→DataGrant/SafeStateBinding/activation tmp/显式mnt后端能力出口，不能据当前User data分支宣称同一namespace或Guest已完成。

### E2 — normal VFS普通服务与durable文件操作

| 项目 | 合同 |
|---|---|
| 前置 | E1、B3/B4、F2；无用户时NoEnvironment恢复，用户访问待D3 |
| 交付与提交点 | 独立raw domain恢复控制状态，admission后授权data/safe，tmp仅本次运行。不可变新节点/extent先存后CAS本branch Head；write/rename/unlink成功只在durable，large write回实际已提交长度；open handles绑定branch/FileId/grant，rename不换对象、unlink仅去名字。实现File↔ByteSource/Sink adapter。 |
| 拒绝/失败/恢复 | unknown写段不报成功或无effect；跨owner rename拒绝；close前旧handle继续合法访问，最后close无名称可达但不承诺物理refund；满盘拒写仍可读已提交状态。 |
| 必须验收 | T1路径预算/`.` `..`/symlink循环/逃逸/DataGrant；T3真实create/read/write/rename/unlink/stdio；T6每Head边界旧或新完整树；小修改记录共享对象和实际占用。 |
| 交接给 | D4 namespace、F4 /app/deps投影、G2/G3、H2 |

### E3 — Environment base/session/EnvBlock

| 项目 | 合同 |
|---|---|
| 前置 | E1、B3/B4、F2；真实User依赖D3 |
| 交付与提交点 | normal本地SYSTEM服务以NoEnvironment启动；raw域存base CAS，session export独立overlay，launch生成immutable RO EnvBlock。cwd/身份/stdio不由env推导，旧进程不追随新base；logout关闭overlay，fork只取已commit base。 |
| 拒绝/失败/恢复 | 越权key/字节总量/旧base CAS冲突拒绝；未知commit按原operation查，session结束不将overlay暗写base；零递归环境自举。 |
| 必须验收 | T1canonical bytes/限长/覆盖优先级；T3父shell export传新子而旧子不变、base显式commit/reload；T6base恢复、session消失。 |
| 交接给 | D4/F3/G2、H2 |

E3已合入真实NoEnvironment Native provider、原domain9单Head/base CAS、activation overlay和immutable EnvView对象，通用Reply UserScope及条件Mint复用原Invocation/LA owner。真实Raw CAS回复丢失恢复、overlay不恢复、旧view不变的Host用例1 PASS，Native Env及Kernel实际RV检查通过。NORMAL Source/机器批准与MM只读EnvBlock消费已接线（`crates/system-services/src/environment_launch.rs`、`mm_registry_ordinary.rs`、`mm_registry_ordinary_layout.rs`）；G2的同Session env/commit消费已合入。联合Guest未验收，E3保持开放。

### E4 — 容量与引用可达性公开consumer

| 项目 | 合同 |
|---|---|
| 前置 | E2/E3；原capacity合同 |
| 交付与提交点 | 提供caller授权范围的容量/逻辑量/保留量观察，不泄露别的User/Package；branch根、reader和操作候选均保留完整child closure。接大量小文件、随机小写、safe隔离与满盘profile；M1只累计实际物理占用。 |
| 拒绝/失败/恢复 | 逻辑unlink/fork删除不能伪报物理free；孤立候选保持或由后置回收处理，不复用raw offset；诊断不得从内容hash探测私密别域。 |
| 必须验收 | T3统计和raw committed事实对账；T4满盘旧数据可读、新write明确失败；T6旧reader/快照引用不损坏，记录而不声称清理性能。 |
| 交接给 | H、J1/J2；H-R后置输入 |

## Exit and evidence

原Raw owner的独立待办：Environment无base CAS的View Put可能在normal单独D90而SYSTEM Raw仍存活时留下未终局staging。全机Raw重建与base CAS原operation恢复已有路径；尚需在原Raw caller/pair teardown核对并补齐该暂存的清理，不能由Environment猜新anchor或增加另一份operation registry。本项不宣称已有终局证据，随M1原Raw生命周期单独处理。

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
