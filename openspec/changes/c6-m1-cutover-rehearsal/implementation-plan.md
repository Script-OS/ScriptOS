# Implementation Plan: M1完整验收与切换排练

> 状态：DESIGN HANDOFF READY / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。当前只交付架构和实施方案；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/boot/run.sh`（既有语义/模块入口；不代表目标已实现）
- `crates/boot/verify-normal.sh`
- `crates/boot/verify-formal-c4-qemu.py`
- `crates/boot/test-formal-c4-verdict.py`
- `crates/packaging/src/bin/provision-raw-store.rs`
- `openspec/dev/testing.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/boot/verify-formal-m1-qemu.py`
- `crates/boot/test-formal-m1-verdict.py`
- `openspec/changes/c6-m1-cutover-rehearsal/acceptance.md`
- `openspec/changes/c6-m1-cutover-rehearsal/deletion-manifest.md`

## Ordered slices

### J1 — 统一artifact与D111十二项验收

| 项目 | 合同 |
|---|---|
| 前置 | A–I对应guest出口、BP5恢复；原审计债务首consumer门关闭 |
| 交付与提交点 | 固定同一Git/toolchain/ELF/profile/manifest/trust/raw/QEMU/harness身份，外部M1 harness消费公开typed结果。逐项记录M1-01..12及T0/T1/T2/T3/T4/T6来源，真实enroll→shell→包/文件/env/pipeline→snapshot/fork/rollback→power→原盘重启。新的harness是计划交付，不伪称当前已有命令。 |
| 拒绝/失败/恢复 | 旧C4/host模型不可替代真实用户执行；不得注入UserId/session、放宽判定或拼跨输入日志；unknown/timeout不是预期失败结果。 |
| 必须验收 | harness本身正反verdict测试；完整guest无注入主链及每实际commit边界故障；外部host离线恢复坏图后真实开机；保留每次失败与退出码。 |
| 交接给 | J2/J3、K1候选输入 |

### J2 — 真实资源与故障矩阵

| 项目 | 合同 |
|---|---|
| 前置 | J1；B4/A3/E4/F5实际预算 |
| 交付与提交点 | 同一build按D121矩阵运行min-supported/256MiB/512MiB/1GiB、smp1/2/4及block容量；低于支持minimum结构化拒绝。记录enabled/online/schedulable集合、normal每hart负载、两kernel/HS帧集合、Audit/transport/IO reserve、raw范围和满盘。 |
| 拒绝/失败/恢复 | 不改guest常量/扩大栈/删hart让case通过；数字来自实际工件，未测列明未测；无熵只拒secure新操作，不伪造entropy。 |
| 必须验收 | T2全部真实ELF栈/页及同构建身份；T3资源组合；T4Foundation/upper/provider/peer/app失败分层、容量/无熵；T6各格式Head/选定分支/Closed恢复。 |
| 交接给 | J3、K2正式复验 |

### J3 — 删除清单与Git回退排练

| 项目 | 合同 |
|---|---|
| 前置 | J1/J2全适用项通过 |
| 交付与提交点 | 生成旧断言→保留/等价迁移/新合同取代/删除的逐行表，列exact文件/符号与替代证据，确认旧POC冻结对照。形成C6可复现Git锚点，预演完整C7改动回退并clean checkout复验；证据从target移到可留存位置。 |
| 拒绝/失败/恢复 | 没有替代证据的旧不变量不能因难测删除；不能留下feature/legacy bridge回退；用户秘密与signing key不进入归档。 |
| 必须验收 | clean checkout执行同一门，验证证据包可独立提取、日志/artifact引用有效，记录真实C6 commit与候选删除清单hash。 |
| 交接给 | K1；没有未来commit占位值冒充证据 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
