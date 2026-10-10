# ScriptOS — OpenSpec 项目上下文

> 本文件是由 `openspec/config.yaml` 要求工作流读取的项目上下文；CLI 的 contextFiles 不会自动包含所有项目文档。**它不承载架构事实**：目标语义、安全不变量与状态机由 `docs/architecture/` 持有，定量 ABI 由 `docs/interfaces/` 持有，决策与取代链由 `docs/decisions/` 持有。冲突时回查相应权威，不得在本目录再造事实。

## 项目一句话

从零设计的操作系统研究项目：Workspace 为核心抽象、HiveBase 为虚拟化资源底座、极简微内核、一切皆服务/皆包，RISC-V + QEMU 起步，全 Rust。权威定位与章节地图见 [`docs/architecture/index.md`](../docs/architecture/index.md)。

## 文档分离约定（2026-09-06 起）

| 位置 | 内容 | 性质 |
|---|---|---|
| `docs/architecture/`、`docs/interfaces/`、`docs/decisions/`、`docs/reference/`、`docs/platforms/`、`docs/operations/`、`docs/roadmap/` | 事实架构、事实接口、ADR、索引、平台约束、使用手册、粗粒度里程碑事实（M1 范围 D111、演进触发条件） | **事实**，面向人类开发者理解项目 |
| `openspec/dev/` | 实现纪律、构建/工具链、测试、调试、新增服务、接口变更手册 | **开发过程** |
| `openspec/changes/` | 活跃变更（proposal/design/tasks）与实施计划 backlog | **开发过程** |

- 能力需求的**单一权威**是 `docs/architecture` + `docs/interfaces`；`openspec/specs/` 不复制其内容（规则见 [`specs/README.md`](specs/README.md)）。
- 实施任务的单一权威是 [`changes/poc-to-target-cutover/plan.md`](changes/poc-to-target-cutover/plan.md)（由原 `docs/PLAN.md` 迁入并持续维护）。
- 新架构决策流程不变：先更新 `docs/architecture/` 正文 + `docs/decisions/` ADR，再改实现；PLAN 只能引用已确认 ADR/正文拆解任务（`docs/architecture/index.md` §7）。

## 技术栈与工具链

- 全 Rust；目标平台 riscv64（QEMU，H 扩展）；构建入口与 QEMU 运行资源见 [`dev/build-and-toolchain.md`](dev/build-and-toolchain.md)。
- 测试判定、flake 处理与证据保全见 [`dev/testing.md`](dev/testing.md)。
- 架构债务门：`crates/boot/check-architecture-debt.sh`；formal ABI 门：`crates/boot/verify-formal-abi.sh`（根 `README.md`「维护规则」）。

## 开发工作流（OpenSpec）

1. **propose**：新 change（proposal/design/tasks）。涉及新机制时，先在 `docs/architecture/` + ADR 落定语义，change 只拆解任务，不得发明架构。
2. **apply**：先读 plan §2 当前状态、closed-world phase 游标和 M1 归属，再执行 tasks 中当前窗口的切片；实现纪律全量遵守 [`dev/implementation-guidelines.md`](dev/implementation-guidelines.md)。切片勾选与 plan 证据同次回填；完整任务的 `VERIFIED` 仍由 §6–§14 Required gates 决定，不能把 C1/C2 phase exit 重开为另一条 runtime。
3. **archive**：普通 change 在其目标收敛后归档。当前 umbrella 保存完整长期计划，窗口清单完成或 C7/M1 完成均不是其归档门；必须等 plan §1 全部目标与 FINAL-2 完成，并在归档时迁移仍有效的入口、修复引用。架构性结论回写正文与 ADR，Git 只保存简洁验收结论；原始调试记录临时放在 `target/evidence/` 或 `/tmp`，按 [`dev/testing.md`](dev/testing.md) §6 及时清理。只允许在本项目和 `/tmp` 下创建目录，不在其他路径建立证据或构建目录。
4. 当前唯一 ActiveBatch：[`changes/poc-to-target-cutover/`](changes/poc-to-target-cutover/proposal.md) 的 `C5-FIRST-USER-ACTIVATION`。C3/C4 phase exit 已达；C4 修复与验收子 change 已完成，见 [`changes/README.md`](changes/README.md)。D132–D139已固定M1语义，[46切片设计交接](changes/poc-to-target-cutover/m1-implementation-handoff.md)已完成。A1 local window/typed wire已有限实施；C1局部机制已获host复审，源码与实施收据独立提交。其余相关wire、真实预算与consumer逐片交付，C5出口及C7生产切换未完成，不能用C4无用户preparation代替登录、shell或普通`/app`、`/deps`激活。
