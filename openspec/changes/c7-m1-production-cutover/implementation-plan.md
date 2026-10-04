# Implementation Plan: 正式runtime切换与M1复验

> 状态：DESIGN HANDOFF READY / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。当前只交付架构和实施方案；实施时从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/boot/run.sh`（既有语义/模块入口；不代表目标已实现）
- `crates/boot/verify-normal.sh`
- `openspec/changes/poc-to-target-cutover/plan.md`
- `docs/roadmap/milestones/m1.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `openspec/changes/c7-m1-production-cutover/cutover-evidence.md`

## Ordered slices

### K1 — 按C6清单一次切换

| 项目 | 合同 |
|---|---|
| 前置 | J3冻结真实C6 commit与删除manifest；前置证据齐全 |
| 交付与提交点 | 以C6实证清单修改默认build/boot/test入口，使formal runtime唯一生产路径；删除旧0–12 Message/PID/W-block/FAT executable/QEMU loader authority及旧dispatcher、兼容feature、过时资产。删除exact范围由J3输出，不在现在臆造全仓路径。 |
| 拒绝/失败/恢复 | 不得让旧PM起新服务或两ABI并存；超出清单发现新债务则拆片记录；有失败回退整个Git变更，不加runtime兼容开关。 |
| 必须验收 | debt scan exact targets归零，链接/命令入口完整，cross/ELF门不因删除绕过；核diff每个旧断言有替代或明确退役依据。 |
| 交接给 | K2 |

### K2 — 正式唯一入口M1全复验

| 项目 | 合同 |
|---|---|
| 前置 | K1 |
| 交付与提交点 | 从clean checkout按正式默认命令重新执行J1/J2适用矩阵，不再用stage-only入口替代；重新固定Git/ELF/raw等身份并保留正常、对抗、同盘T6与受控reset证据。 |
| 拒绝/失败/恢复 | 任何能力仅test-generation可达而正式不可达则M1失败；不能复用删除前相同输出摘要当本轮结果。 |
| 必须验收 | D111十二项全部有正式路径可复现证据，production无VERIFY/测试权限旁路；失败按J3 Git锚点整体回退并重做受影响门。 |
| 交接给 | K3 |

### K3 — 里程碑证据与任务权威收口

| 项目 | 合同 |
|---|---|
| 前置 | K2全绿 |
| 交付与提交点 | 回填plan/phase/M1粗粒度事实与各change成果，写实际限制（单normal、单seat/Thread、无网络/GC、异步审计有界损失）。迁移仍有效待办与命令说明，证据归档后清理本轮独占target。 |
| 拒绝/失败/恢复 | M1/C7完成不代表umbrella或长期AUDIT/DEV/FOCUS/WASM/FINAL-2完成；不得提前archive umbrella或删除后续权威入口。 |
| 必须验收 | 文档/链接/OpenSpec strict与证据索引核验；核保留的二进制/磁盘不是未追踪临时路径唯一副本；报告真实完成与未达项。 |
| 交接给 | M1用户交付与后续独立项目 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
