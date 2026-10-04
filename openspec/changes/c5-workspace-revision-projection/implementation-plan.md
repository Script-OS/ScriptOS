# Implementation Plan: 静止快照、fork与rollback

> 状态：DESIGN HANDOFF READY / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。当前只交付架构和实施方案；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/apps/src/bin/snapshot.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/apps/src/bin/rollback.rs`
- `crates/system-services/src/bin/assembler.rs`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/workspace_revision.rs`
- `crates/system-services/src/workspace_revision_runtime.rs`
- `crates/apps/src/bin/fork.rs`
- `docs/interfaces/storage-formats/workspace-revision-v1.0.md`
- `docs/interfaces/service-protocols/workspace-revision-v1.0.md`

## Ordered slices

### H1 — 分支目录与单笔管理操作规格

| 项目 | 合同 |
|---|---|
| 前置 | D137/D139；E1与F1格式 |
| 交付与提交点 | assembler原控制域保存有界branch/snapshot目录：branch id、parent lineage、assembly/VFS data+safe/env tuple、管理operation状态。定义snapshot/fork/list/select/rollback/query，授权scope与当前会话检查。lineage不自动保留整个parent历史；强引用与历史摘要明确区分。 |
| 拒绝/失败/恢复 | fork不创建User/Workspace/membership、不得clone别名；目录满拒绝；tmp/runtime/session env/credentials明确排除；operation回复丢失按原id查。 |
| 必须验收 | T1codec、授权、目录CAS first-winner与幂等，格式的child closure都能从owner根枚举，不依赖raw解析。 |
| 交接给 | H2/H3 |

### H2 — 静止cut及snapshot/fork发布

| 项目 | 合同 |
|---|---|
| 前置 | H1、E2/E3/E4、F4；G命令不是核心前置 |
| 交付与提交点 | assembler一次仅一笔：停新launch/mutation、停writer用户应用并收尾、VFS/Env/Assembly各返回exact durable revision；保留完整引用后CAS目录。fork建立独立可写head且初值等父本选定tuple，不自动激活。服务持有operation，发起命令因停用户退出仍可在重登后查询。 |
| 拒绝/失败/恢复 | writer未停/有unknown写不得取cut；发布前失败不出现半分支；发布后回复丢失只查结果。保留父/旧reader，M1不物理回收也不声称fork零开销。 |
| 必须验收 | T1cut竞争与每CAS崩溃；T3父/子初始逐项一致、数据对象refs共享、后续独立写；T6原盘恢复两个分支。 |
| 交接给 | H3/H4、I2静止owner收尾 |

### H3 — 分支选择与干净rollback

| 项目 | 合同 |
|---|---|
| 前置 | H2、D4/G2入口 |
| 交付与提交点 | 关旧激活并D90；assembler journal先持久目标tuple与commit决定，各owner幂等切选定根，全部一致后才开放admission。决定前无可见选择改变，决定后重启只forward-complete或诊断停机。snapshot/rollback/fork普通Actions提供受权请求和operation查询。 |
| 拒绝/失败/恢复 | 不能读各domain latest拼混合状态；失败不恢复旧handles/session，必须重新登录；当前凭据/membership保持，错误目标/撤权拒绝。 |
| 必须验收 | T4每owner切换前后及最后barrier断电，观察无混合激活；T3 rollback后重新认证得预期数据/env/assembly；管理caller退出不丢决定。 |
| 交接给 | H4、J1/T6 |

### H4 — CoW成本、容量与边界验收

| 项目 | 合同 |
|---|---|
| 前置 | H2/H3、E4 |
| 交付与提交点 | 测初始/fork后/两侧小改/删除后的content、metadata、journal、保留与raw charged bytes；大文件随机小覆盖与大量inline小文件。只做M1逻辑分支删除/保留正确性，不实现cleaner或merge。 |
| 拒绝/失败/恢复 | 最后名字删除不释放live reader；父删除不伤子；raw满盘拒绝而不自动删历史或伪refund；fork深度不增加读父链。 |
| 必须验收 | T3同scope共享与权限，T6保留snapshot删除源后恢复；记录读写放大和容量上限实际值，不把benchmark推论写成已保证性能。 |
| 交接给 | J、后置H-R设计输入 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
