# Implementation Plan: 有界异步审计

> 状态：A1 local window / typed wire 有限实施已复审；A2–A4 runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。实际进展投影到当前tasks，并在plan回填证据；不能以本地窗口代签持续持久交付。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/system-services/src/bin/audit.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/system-services/src/bin/raw-store.rs`
- `crates/shared/src/audit_record.rs`
- `crates/shared/src/raw_store_service.rs`
- `crates/sos-kernel/src/ipc.rs`
- `docs/interfaces/kernel-abi/audit-record-v1.1.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/audit_checkpoint.rs`
- `docs/interfaces/service-protocols/audit-checkpoint-v1.0.md`

## Ordered slices

### A1 — 闭合前缀规格与kernel窗口

| 项目 | 合同 |
|---|---|
| 前置 | D136/D139；不依赖B runtime |
| 交付与提交点 | 在既有AuditStream中加入有界Pending/TerminalUndelivered/Delivered/Withdrawn-before-dispatch状态；固定ReadProgress/SealPrefix/AcknowledgePrefix的stream、generation、cut、counts、唯一in-flight及重放检查。先在现有ABI注册处查空位，版本化唯一shared codec，绑定唯一Audit consumer；不新建receipt handle或kernel摘要。 |
| 拒绝/失败/恢复 | 越过Pending/未交付Terminal拒绝；同cut重复ack不退款；错代、未来cut、第二in-flight拒绝；未dispatch撤回计数不能产生假的Terminal。 |
| 必须验收 | T1交错完成/withdraw/drain/seal/ack模型验证窗口守恒、最大已读ID不能代替闭合前缀；现有Drain/Wait丢唤醒及D90记录回归。 |
| 交接给 | A2、A3；B3的双方独立audit准入 |

当前Git `2c4ec4dc` 的本地窗口与typed wire已通过[独立复审](../poc-to-target-cutover/reviews/20261005-a1-closed-prefix-review.md)：两轮host合计1227次执行/1192个唯一身份。Root未复跑RV64/profile/stack或signed guest，实际formal工件与栈只转引实施方收据，原架构债务门仍拒绝。A2持久批次、A3持续压力/实测资源及A4实际交互/关机consumer仍未交付。

### A2 — Audit持久批次与恢复

| 项目 | 合同 |
|---|---|
| 前置 | A1；现有raw durable Object/Head/receipt |
| 交付与提交点 | Audit自己的domain存不可变批次和Head，含stream/cut/counts/前批引用。一次一批：Drain→seal→写对象→CAS Head durable→exact ack；复用raw原operation查询，不建跨服务事务。恢复最后合法Head后创建新stream。 |
| 拒绝/失败/恢复 | Head未发布的对象不算checkpoint；durable后ack丢失不使批次丢失；raw未知效果停止当前写路径，下代恢复；不回放业务或推算精确丢失条数。 |
| 必须验收 | T1每个持久边界恢复/重复ack；T3 SYSTEM真实raw写入并回读，T6 Head前后强停重启；记录业务成功可早于durable。 |
| 交接给 | A3/A4；BP4交互前置与I2业务cut |

生产接线前置：当前 `audit.rs` 只把记录 Drain 到易失 spool，尚未消费 A1 的 ReadProgress/SealPrefix/AcknowledgePrefix；其启动合同只交付 AuditStream 与时钟。现有 C3 raw domain binding 为空，C4 四个 binding 仅属 Package/Identity/Credential/assembler。A2 须在同一 machine-approved 启动画像中给 SYSTEM Audit 唯一 raw domain、endpoint 与 ObjectPut/ReadRef/ReadObjectRange/RefCAS 所需最小 operation mask，再让 Audit 按原 operation ID/请求意图完成批次对象、Head CAS、exact ack 与恢复；不能借用别的 root 的 domain 或把无授权 codec 当作持久 sink。此授权/consumer 接线属于 A2 原任务，保持 2.2 未完成。

### A3 — 有限资源及压力暂停闭环

| 项目 | 合同 |
|---|---|
| 前置 | A1/A2；B3接入时追加normal→SYSTEM实际路径 |
| 交付与提交点 | profile列有限窗口/Drain spool/batch/raw bytes和普通高低水位、维护/终止预留。普通新业务暂停返回结构化不可准入，已有业务继续终结；维护路径只消费有界保留，不绕审计。按实际持久链计算每轮净额度与存储增长。 |
| 拒绝/失败/恢复 | 满盘保持暂停或显式停止；Audit本地根死亡按根失败合同；不得靠覆盖记录、超时退款、无界队列或全机共享计数继续。 |
| 必须验收 | T1压力边界及恢复；T2真实栈/页；T3超过一个完整窗口的持续业务、high-water暂停仍可落盘/终结、低水位恢复；normal/SYSTEM分别对账；不以一批成功证明持续运行。 |
| 交接给 | B4/BP4/D4；J资源矩阵 |

### A4 — 启动与关机checkpoint consumer

| 项目 | 合同 |
|---|---|
| 前置 | A2/A3；SYSTEM阶段可先行，normal阶段依赖B4 |
| 交付与提交点 | 定义异步checkpoint触发与状态观察：先接受/终结触发Invocation再推进启动cut，后续观察在cut后。Terminal核两侧startup cut与sink，关机固定已终结的业务cut；维护后缀不无限追写。 |
| 拒绝/失败/恢复 | 旧代/旧cut不能开交互门；Pending业务未终结不能伪seal；sink失效关闭依赖准入，原业务结果不撤销；不能同步等自己的Terminal。 |
| 必须验收 | T3无用户启动门及真实登录前查询；T4缺一侧checkpoint拒绝、长期调用不误判；与I2联验raw Close前业务cut完成。 |
| 交接给 | D4、I2、J1 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
