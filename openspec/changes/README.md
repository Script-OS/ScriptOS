# changes/ — 活跃变更索引

OpenSpec 工作流：`proposal.md`（why/what）→ `design.md`（how）→ `tasks.md`（执行清单）→ 实现 → archive。
已完成 change 归档至 `changes/archive/`（CLI `openspec archive`）。

## 活跃 change

| Change | 定位 | 状态 |
|---|---|---|
| [`poc-to-target-cutover/`](poc-to-target-cutover/proposal.md) | **实施程序总纲（umbrella）**：POC → 目标架构，一次 runtime cutover。`plan.md` 逐字继承原 `docs/PLAN.md`（任务规格 P0–P8 + 全局任务状态账本 §2）；`milestones/closed-world-cutover.md` 为当前执行窗口（C1–C7 与 phase 游标）。 | C3 ACTIVE（见 closed-world §15.2.1） |

## 为什么 plan.md 是一个 umbrella change 而不是按 P0–P8 拆成九个

- 「一次 runtime cutover」（D112）：P0–P8 共享一个原子切换终点，closed-world 文档明确警告各阶段是构建/证据里程碑、**不是可独立部署的 runtime 版本**；按阶段拆 change 会暗示可独立交付。
- §0–§5（当前结论、完成的定义十六条、基线、模块边界、依赖主链）与 §2 全局任务账本是跨阶段共享上下文，拆散会丢失跨阶段依赖视图。
- 阶段窗口成熟时，**可以从 plan.md 对应章节再 propose 独立 change**（例如 C3 六根、C7 cutover rehearsal），并在 archive 时回链本 umbrella。

## 里程碑事实的位置

- M1 范围裁决（D111 验收集/明确不验收/任务归属）与演进触发条件属于**事实**，不在 changes 内维护：见 `docs/roadmap/milestones/m1.md` 与 `docs/roadmap/deferred/index.md`。
