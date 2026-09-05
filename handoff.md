# HANDOFF — docs/openspec-migration 分支交接（临时文档，接手后可删）

> 生成：2026-09-06。本文档是**临时交接材料**，不属于正式文档体系；接手 agent 完成接手后应删除本文件并提交。
> 正式入口：`docs/index.md`（事实文档导航）、`openspec/project.md`（开发过程上下文）。

## 1. 这条分支做了什么

**基线**：main @ `36a8a03`（开工前已确认干净、与 origin/main 同步）。
**分支**：`docs/openspec-migration`，4 个提交，工作树干净，**尚未 push**：

| 提交 | 内容 |
|---|---|
| `2b83a10` | openspec init 脚手架（`openspec/config.yaml` spec-driven schema + `.zcode/` skills/commands） |
| `d3fc56f` | 结构迁移：开发过程文档 → openspec，docs 只留事实（详见 §2） |
| `05d9011` | archive 意图账本（随后一个提交又将其 untrack，净效果 = 不入库，见 §4） |
| `56d51a7` | archive 与正式文档完全隔离（删除全部引用 + untrack 账本） |

## 2. 最终文档格局（权威映射）

**`docs/` = 事实**（面向人类开发者）：`architecture/`、`interfaces/`、`platforms/`、`reference/`、`decisions/`（ADR）、`operations/`、`roadmap/`（只留粗粒度里程碑事实：`milestones/m1.md` = D111 范围裁决、`deferred/` = 演进触发条件/原架构手册 §6）、`index.md`（导航，已重写）。

**`openspec/` = 开发过程**（CLI openspec 1.11.0，spec-driven schema，zh-CN）：

| 路径 | 内容 | 来源 |
|---|---|---|
| `openspec/project.md` | 项目上下文、文档分离约定、工作流 | 新写（指针式，不承载事实） |
| `openspec/dev/*.md` ×6 | 实现纪律/构建/测试/调试/新增服务/接口变更 | `git mv docs/development/*`（逐字） |
| `openspec/specs/README.md` | 规格单一权威规则：能力需求 = docs/architecture + interfaces，spec 目录刻意为空 | 新写 |
| `openspec/changes/poc-to-target-cutover/proposal.md` `design.md` `tasks.md` | umbrella change 工件（`.openspec.yaml` 设 `skip_specs: true`） | 新写（指针式） |
| `…/poc-to-target-cutover/plan.md` | **实施任务单一权威**（原 PLAN 5915 行逐字，含 §2 任务状态账本） | `git mv docs/roadmap/plan.md` |
| `…/poc-to-target-cutover/milestones/closed-world-cutover.md` | 当前执行窗口 C1–C7 + phase 游标 | `git mv docs/roadmap/milestones/closed-world-cutover.md` |
| `openspec/changes/README.md` | change 索引 + 「为什么不按 P0–P8 拆九个 change」的理由 | 新写 |

**为什么是 umbrella 而不是九个 change**：P0–P8 共享一个原子 cutover 终点（D112 警告各阶段不是可独立部署 runtime）；§0–§5 与任务账本是跨阶段上下文。阶段开窗时可再从 plan 对应章节单独 propose。

**为何 m1/deferred 留在 docs**：两者是裁决性/事实性内容（D111 载体、原架构 §6），被 decisions/architecture 直接引用；用户确认「roadmap 颗粒度粗的保留到 docs」。

## 3. 已完成的验证（接手时可复跑）

- `git diff main` = 51 files，+2567/−61：全部为纯重命名（git mv）+ 路径改写 + 新 openspec 工件；**被移文件 diff 只含链接/显示文本行**；`m1.md`、`deferred/index.md` 与 main 逐字节一致。
- 全仓 md 相对链接检查全绿（脚本：遍历 `](path)` 解析存在性；`.rs` 内 rustdoc 链接为误报）。
- `openspec validate poc-to-target-cutover` = valid；`openspec status` = 3/3 artifacts（specs skipped）。
- `git grep docs/archive` 在跟踪文件中零命中（archive 与正式文档完全隔离，见 §4）。

## 4. 治理红线（用户明确要求，接手后必须遵守）

1. **`docs/` 只维护事实**：事实接口 + 事实架构 + ADR + 粗粒度里程碑事实。开发过程文档一律进 `openspec/`。
2. **`docs/archive/` 是本地参考区（.gitignore 整目录排除）**：仅供参考和理解原始意图，**不得以任何形式出现在正式项目的任何文档中**（不链接、不引用、不入库）。违规先例已在 `56d51a7` 清除。
3. **单一权威**：架构语义 = `docs/architecture/`；定量 ABI = `docs/interfaces/`；决策 = `docs/decisions/`；任务 = `openspec/changes/poc-to-target-cutover/plan.md`。openspec change 不得发明架构（先 ADR/正文，再任务）。

## 5. 遗留事项（按优先级）

1. **分支未 push、未合并**：等用户 review 后 push/发 PR。合并方式建议 squash 或普通 merge 均可（git mv 历史保留在 rename 检测中）。
2. **27 条未吸收意图待裁决**：见 `docs/archive/intent-ledger.md` §A（本地文件，不入库）。每条需要用户决定「立项 → 进 architecture/ADR + plan 任务」或「明确否决 → 记录取代/放弃理由」。**接手 agent 不得代用户做这些架构决定。**
3. **25 条部分吸收/静默取代待回写**：账本 §B。最要紧三条：E2 指令执行注册表状态过时（`philosophy.md:13`）；「运行时内核更新」被取代未记账（`faults-and-interrupts.md:297`）；「HiveBase 具备包管理器功能」等静默取代无说明行。回写 = 更新 `docs/architecture/` 对应正文（这是事实文档，允许改）。
4. **账本 §C**：archive/README.md 旧吸收表 12 处错误/失效指针——原文按治理一字不改，账本已取代其状态标注（本地生效）。
5. **`docs/archive/README.md` 顶部横幅**：本地已加 2026-09-06 横幅指向账本（该文件不入库，改动仅本地存在）。
6. **本 handoff.md 为临时文件**：完成交接后删除。

## 6. 给接手 agent 的操作要点

- openspec CLI 路径：`/Users/lordcasser/Library/npm-global/bin/openspec`（不在默认 PATH）。
- 常用：`openspec status --change poc-to-target-cutover`、`openspec validate poc-to-target-cutover`、`openspec instructions <artifact> --change poc-to-target-cutover --json`；工作流 skills 在 `.zcode/skills/openspec-*`（propose/apply/archive/sync/update/explore）。
- 任务状态真值 = `plan.md` §2 账本；`tasks.md` 只是阶段级索引，两者漂移时以 §2 为准并回填。
- 当前执行窗口事实（2026-08-29 游标）：C1 EXIT / C2 EXIT / **C3 ACTIVE**（D90 production closure / exact six-root bundle gated），见 closed-world §15.2.1。
- 改动事实文档时遵守 `docs/architecture/index.md` §7 维护规则（ADR + 正文原子更新；PLAN 不得自创架构）。
