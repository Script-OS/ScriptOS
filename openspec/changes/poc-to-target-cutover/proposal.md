# Proposal: poc-to-target-cutover

> 本 change 是**实施程序总纲**（umbrella）：把现有 POC 迁移到目标架构，以一次 runtime cutover 收束。
> 目标架构与安全不变量的单一权威在 `docs/architecture/`；线级 ABI 在 `docs/interfaces/`；
> 完整任务规格与任务状态账本在本目录 [`plan.md`](plan.md)（由原 `docs/PLAN.md` 迁入并持续维护）；
> 当前执行窗口在 [`milestones/closed-world-cutover.md`](milestones/closed-world-cutover.md)。
> [`tasks.md`](tasks.md) 投影唯一当前 `C5-FIRST-USER-ACTIVATION` ActiveBatch；C3/C4 phase exit 已达，C4 审计修复与联合验收见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。D136/D139已固定durable Audit/self-accounting与M1组成；A1有限实施已复审，C1局部机制host复审完成、源码与实施收据随后独立提交。登录、shell和`/app`、`/deps`仍为实施目标；C5出口、C7/M1及长期任务后置门保留。
> 当前窗口完成不代表 umbrella 完成；归档须满足 plan §1 完整目标与 FINAL-2，并迁移入口引用。
> 本 change 不创建 openspec spec delta：能力需求以 `docs/architecture` + `docs/interfaces` 为单一权威（`.openspec.yaml` 已设 `skip_specs: true`）。

## Why

当前系统是一套能启动、可运行多个 VU 服务、能验证 lore/FAT/virtio/命令行机制的 POC，但其运行时主干（syscall 0–12 永久追加、PID 寻址 Message、well-known PID、固定 2MiB 槽、QEMU loader、PM 内嵌 VERIFY 场景）不是目标 ABI，不能继续向上追加正式功能（见 [`plan.md`](plan.md) §0「当前结论」）。

## What Changes

- 2026-10-03按用户要求展开[M1端到端设计与实施changes](m1-e2e-plan.md)。[架构裁决记录](m1-architecture-decisions.md)已由D132–D139收敛，逐片实施状态见plan §2及各change的tasks；本次设计发布不表示C5出口或C7生产切换完成。
- **增量构建、一次 runtime cutover**（D112）：在 production runtime 之外固定 formal ABI、kernel mechanism、服务、SDK 与测试；新闭包只在 host/cross tests 与独立 test BootGeneration 中运行。
- **Closed-world 构建阶段 C1–C7**：机制闭包 → 资源与内存机制闭包 → 六根 substrate → 十根 machine generation 与无用户准备 → 首次用户执行与交互闭包 → cutover rehearsal → 原子 production cutover（阶段定义与前置门见 [`milestones/closed-world-cutover.md`](milestones/closed-world-cutover.md) §15.1/§15.2）。
  2026-09-07 的十根 C4 裁决保留为历史 checkpoint；当前 C3 七根与 C4 十一根均已达 phase exit，C4 仍是无用户准备。首次用户执行在 C5 的 trusted enrollment/admission 路径验收，见 D125/D128 与[当前 phase 游标](milestones/closed-world-cutover.md#1521-当前-phase-游标2026-10-03)及[C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。
- **原子切换删除旧世界**：同一变更启用 formal ABI 0/1/2 与新 BootGeneration，删除旧 0–12/PID Message/固定映射/QEMU loader/VERIFY production path（C7 删除清单见 closed-world §15.6）。
- **任务体系 P0–P8**：权威重置 → formal ABI 与微内核主干 → DTB/内存/pager/设备 → 可信启动/熵/身份/包/装配/双轨执行 → VFS → env/stdio/terminal/shell → workspace stop/power → 剩余安全与资源服务 → 最终收敛（任务规格见 [`plan.md`](plan.md) §6–§14）。
- M1 范围裁决（哪些任务进 M1、十二条件验收集）见 `docs/roadmap/milestones/m1.md`（D111）；本 change 不复制其内容。

## Capabilities

本 change 声明 `skip_specs: true`：它不改变任何 spec 级行为需求——目标行为需求由 `docs/architecture/`（权威正文）与 `docs/interfaces/`（定量规格）持有，实施不得借本 change 另立第二需求来源。未来若某阶段任务需要沉淀新的可测试需求规格，应按 OpenSpec 工作流单独 propose，并先完成对应 ADR/权威正文更新。

## Impact

- 受影响代码：`crates/`（sos-kernel、sos-services、hivebase、boot、shared 等，模块边界见 [`plan.md`](plan.md) §4）；C7 将原子删除大量旧路径符号（清单见 closed-world §15.6）。
- 受影响文档：`docs/architecture/` 与 `docs/decisions/` 随决策原子更新；实现事实由各 crate README 记录。
- 回滚策略见 closed-world §15.7（正常回滚目标 = C6 全绿节点；灾难恢复基线 = P0 修复提交 `c581511`）。
