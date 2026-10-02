# changes/ — 活跃变更索引

OpenSpec 工作流：`proposal.md`（why/what）→ `design.md`（how）→ `tasks.md`（执行清单）→ 实现 → archive。
已完成 change 归档至 `changes/archive/`（CLI `openspec archive`）。

## 活跃 change

| Change | 定位 | 状态 |
|---|---|---|
| [`poc-to-target-cutover/`](poc-to-target-cutover/proposal.md) | **实施程序总纲（umbrella）**：`plan.md` 由原 `docs/PLAN.md` 迁入并持续维护，保存 P0–P8 长期规格和 §2 当前状态；`tasks.md` 投影唯一 ActiveBatch。 | `C4-ELEVEN-ROOT-PREPARATION` ACTIVE：C3 已 exit；C4 审计修复与补验收仍进行，exit 未达，C5 apply 未开。以下修复子 change 属于同一 C4 batch，不是第二主线。 |

当前 C4 修复子 change（均属于 umbrella 的同一 ActiveBatch）：

| Change | 范围 | 状态 |
|---|---|---|
| [`c4-formal-gate-clean-checkout/`](c4-formal-gate-clean-checkout/proposal.md) | 正式门证明文件的 clean-checkout 交付 | ACTIVE repair |
| [`c4-package-history-closure/`](c4-package-history-closure/proposal.md) | Package catalog 外历史 publication 完整闭包 | ACTIVE repair |
| [`c4-runtime-acceptance-evidence/`](c4-runtime-acceptance-evidence/proposal.md) | 同链 C4 成功与故障验收补证 | ACTIVE repair |
| [`c4-phase-state-reconciliation/`](c4-phase-state-reconciliation/proposal.md) | 当前状态权威同步 | ACTIVE repair |
| [`c4-raw-capacity-classification/`](c4-raw-capacity-classification/proposal.md) | raw ObjectPut 容量耗尽错误分类 | ACTIVE repair |

## 为什么 plan.md 是一个 umbrella change 而不是按 P0–P8 拆成九个

- 「一次 runtime cutover」（D112）：C1–C6 的 M1 替代切片共享 C7 原子切换，阶段是构建/证据里程碑，**不是可独立部署的 runtime 版本**。P0–P8 还保存 M1 后任务，不能把全部长期功能误设为 C7 前置。
- §0–§5（当前结论、完成的定义十六条、基线、模块边界、依赖主链）与 §2 全局任务账本是跨阶段共享上下文，拆散会丢失跨阶段依赖视图。
- 阶段窗口成熟时，**可以从 plan.md 对应章节再 propose 独立 change**（例如 C3 六根、C7 cutover rehearsal），并在 archive 时回链本 umbrella。
- 当前 tasks 清单完成后更新下一窗口，不自动归档 umbrella。C7/M1 是中间交付；归档须满足 plan §1 完整目标与 FINAL-2，并迁移仍有效的入口、修复引用。

## 里程碑事实的位置

- M1 范围裁决（D111 验收集/明确不验收/任务归属）与演进触发条件属于**事实**，不在 changes 内维护：见 `docs/roadmap/milestones/m1.md` 与 `docs/roadmap/deferred/index.md`。
