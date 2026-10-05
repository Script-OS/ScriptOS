# Implementation Plan: RawStore 有限空间回收

> 状态：HANDOFF COMPLETE / 1.2 详细规格未完成。本文完成后续实施交接，不表示任何回收运行时已实现。C5 为 M1 后置；物理空间未真实回收前不报告容量退款。
> 权威：[RawStore 架构](../../../docs/architecture/storage/persistent-raw-store.md)、[RawStore v1.1 格式](../../../docs/interfaces/storage-formats/raw-store-v1.1.md)、[容量核算](../../../docs/architecture/storage/capacity-accounting.md)、[D129](../../../docs/decisions/D129-interface-versioning.md)、[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)。本 change 的候选语义与 Receipt 格式门见 [design](design.md)。

## Scope and current facts

维护仍由原 RawStore owner 持有。上层只通过原 Ref/ObjectRelease 语义表达保留关系；raw 不解释 VFS、snapshot 或业务树。M1 继续逻辑删除与满盘明确拒绝，不能以 fork、ReleaseObject 或 detached record 代签物理回收。

当前格式定义 transaction operation 7 `CleanSegment`、8 `ReclaimSegment`，Allocation entry 也能编码 `Cleaning`；shared parser 接受这些 operation 值。但这是格式解析/closure能力，不是生产 authoring、状态转换、victim 选择、reader pin、跨 domain claim 闭包、空间退款或设备运行证据。特别是 mount 关系门要求系统事务 current/base Receipt root 逐字相同。因此搬迁含当前 Receipt tree 页的 victim 会被拒绝；只挑不含 Receipt 页的 victim 不构成有限空间回收的完整策略。

当前可复用的既有实现入口：

- `crates/shared/src/raw_store.rs`：格式事实、typed admission、COW authoring、physical ledger 与格式测试。当前测试覆盖部分 authoring/closure，不代表 Clean/Reclaim 实现。
- `crates/system-services/src/bin/raw-store.rs`：唯一 runtime owner 与 block I/O/Flush/anchor 顺序；实现切片需在此闭合真实owner控制流，不向caller开放 offset/free 标记。
- `crates/packaging/src/raw_store_mount.rs`：mount 选择与格式关系门；与 shared parser 的任何变化必须在同一代格式闭合。
- `docs/architecture/storage/persistent-raw-store.md`、`docs/interfaces/storage-formats/raw-store-v1.1.md`：实施语义 authority。新增机制或改变 v1.1 mandatory closure 时，先修正文与 ADR，并按 D129 确定版本代际。

## Ordered implementation slices

以下均为未实施任务。除 1.2 的决策门外，前项完成且有证据后才可领取后项。

### 1.2 — 唯一格式与状态机规格（当前开放）

已按[设计中的格式裁决](design.md#interface--format-gate)确认 v1.1 的 operation/closure 不能表达纯物理 Receipt tree 迁移，选择下一 major `raw-store-v2.1` 硬切：沿用原 owner 的 `CleanSegment`，以完整 authenticated base/current Receipt entry 字节相等证明纯物理重排，不产生业务 receipt；其它系统事务的 Receipt root 仍须精确不变。[单 victim 分批进度与事务目标绑定](design.md#12-维护进度与目标绑定2026-10-05-部分裁决)也已部分裁决。它们尚未成为已发布格式。必须继续证明新旧 root、Allocation/physical ledger 和 write-set 如何一同闭合，并给出掉电后可确定前进或停止的恢复规则；同代更新权威架构、格式与 mount/shared/runtime 合同。此门未关闭前，不开始生产回收 authoring。

同一规格必须唯一固定：全域无 claim 的证明输入及 closure；Object index removal 与物理 record 生命周期；Clean 的 root/Allocation 转换、Reclaim 的独立提交时机及 segment generation 语义；current/base/in-flight transaction 与 reader pin/epoch 的保留边界；maintenance admission、唯一writer与有限窗口；最坏搬迁所需 reserve 及其来源；progress/journal 的持久恢复；每个 Write、Flush、anchor 与 reclaim 边界的 unknown/failure/replay 矩阵；logical charge 与 physical charge 的不同退款点。不得把 reserved 字段当作现成 wire 语义，也不新增 owner、反向索引或后台 GC 服务来绕过原 owner。

**交付门**：权威文档给出可实现且互相一致的状态转换、字段/闭包、错误语义及 crash matrix；shared parser、mount 与 runtime owner 的职责边界明确；架构审查确认该格式可处理 Receipt 页，或发布新 major 格式。仅有 transaction enum 或状态值不通过此门。

### 1.3 — Claim 闭包与 Object removal

由 authenticated roots 证明所有 domain 不再持有 object claim，且业务 Ref closure 已允许原 owner 删除最后 claim。将对象从 COW Object index 移除时保留仍受 current/base/reader 保护的物理记录；逻辑 charge 只在原 claim transaction 提交时更新。缺少任一 domain 的认证闭包、共享 claim、损坏记录或未知效果时拒绝回收并保持旧根有效。

**验收**：共享/最后一个 claim、Ref 尚有引用、跨 domain claim、NotFound/Conflict、损坏或缺失 closure、当前及旧 base 同页等 host 核心矩阵；独立 cross 构建覆盖正式 shared/runtime target。host 通过只证明纯核心观察。

### 1.4 — 有限 live 迁移与 Clean 提交

在有限 maintenance window 内收紧新 mutation admission、settle 在途事务并执行既定 reader 策略。对 victim 中每个仍 live 的 object/metadata 页复制并完整验证内容身份和授权关系；写入 COW roots、transaction，按原 raw commit 顺序完成 data/write-set → Flush → inactive anchor → Flush。只有明确 durable 的第二次 Flush 才发布新根和 promotion。每轮 CPU、页数、I/O 和总 reserve 有界；预算不足返回结构化结果，不借未来释放空间预付本轮迁移。

**验收**：全 live/部分 live、迁移中的 Object/Ref/Allocation/Receipt metadata、reserve 正好够与不足、每个 write/flush/anchor 前后故障；提交前旧地址可读，提交后新根保持相同对象身份；host 与 cross 分别报告。

### 1.5 — 延后 Reclaim 与 segment 复用

在 current/base/in-flight transaction 和 reader 都不再引用旧 offset 后，独立提交 Reclaim，才能将旧 segment 记为 Free 并减少 physical charged。generation 只在 Free→Active 的新 header 激活时按权威格式递增；Cleaning→Free 与 activation 不混为一笔退款。用 exact offset、digest 与 segment generation 防 ABA。失败、旧 reader 与复用竞争均保持拒绝或可恢复状态，不能提前宣布可分配空间。

**验收**：reader 跨 Clean、base anchor 留旧页、Reclaim 后旧 generation 访问拒绝、Free→Active header、capacity/charge 一致；分别覆盖 Reclaim 各持久点的掉电恢复与重放。

### 1.6 — 真实 consumer、多轮回收与同盘重启

经真实 VFS/snapshot 路径执行写入、fork/修改、删除最后保留、回收、再写入与重启；从公开容量/对象接口确认物理可再分配页确实增加且保留对象可读。经历断电的盘镜像原样重启，核对无重复退款、无丢失对象、无旧代 alias；无法恢复时明确 fail-stop/诊断。形成不限单 victim 的多轮回收证据及实际 profile/reserve 上界。

## Evidence tiers and acceptance

四种证据回答不同问题，必须分开记录日期、命令/输入、退出码、原始日志或镜像摘要及观察接口。上一级证据不能被下一级替代，任一未运行都标 `NOT RUN`。

| 层级 | 能证明 | 必须包含 | 不能代签 |
|---|---|---|---|
| Host | shared codec、claim/ledger/authoring 确定性与失败矩阵 | 稳定 host 工具链；定向 raw-store 核心/service/mount 测试的实际命令、case 数及结果 | 正式 RV64 编译、设备行为、guest consumer、真实断电恢复 |
| Cross | 本次完整改动可由正式 ScriptOS RV64 工具链构建、target/layout 契约成立 | 仓库固定 `nightly-2026-07-20 + rust-src + targets/scriptos-rv64.json + build-std`；具体 root/profile 构建命令、ELF/布局核验与摘要 | host 测试语义、QEMU 已运行、persistent I/O/掉电恢复 |
| Guest / QEMU | 正式 RawStore root 在测试 BootGeneration/AssemblyRevision 中，经公开 block 接口执行并观察真实生命周期 | 实际 machine profile、guest image 与原始 stdout/公开观测；对象身份、Ref/claim、容量、满盘拒写及多轮回收结果 | 设备掉电时序；单次正常 shutdown 不是断电恢复 |
| 掉电恢复 | 原盘镜像在每个持久边界被强制终止后，重新启动可从已认证 roots/journal 唯一恢复或 fail-stop | 每个故障注入点、原镜像 hash、终止阶段、原盘重启命令、公开观察结果；unknown write 必须按 block provider typed 结果区分 | 仅有 host 模型、cross build、guest 正常重启或日志字符串 |

此 plan 当前**没有任何上述回收证据**。历史 raw-store host tests 的证据可说明既有 core 局部行为；当前代码审计说明 operation parser 已知这些数字。二者都不表示 1.2 或 1.3–1.6 完成。只有各完整 slice 的证据回填本计划并同步 tasks 后才勾选实现任务；2.1 仅表示文档交接已完整区分上述证据等级。

## Current status and evidence

- 1.1 D137 范围选择：已记录于 [tasks](tasks.md)。
- 1.2 格式/架构门：OPEN；已选择 next-major `CleanSegment` 的 Receipt 内容等价证明和单 victim 分批进度方向，详见 [design](design.md#interface--format-gate)，但完整 wire/closure、reserve、恢复与 crash matrix 未完成。不得宣称 1.2 完成，不开始依赖它的回收生产实现。
- 1.3–1.6：NOT STARTED；无 Clean/Reclaim 生产运行、cross build、guest 回收或掉电恢复证据。
- 2.1 文档交接：本 plan 固定唯一事实入口、实施顺序、1.2 阻塞点与 host/cross/guest/掉电恢复证据边界；tasks 对应项仅据此完成。
