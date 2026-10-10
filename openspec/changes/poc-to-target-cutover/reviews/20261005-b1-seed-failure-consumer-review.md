# B1 seed 失败观察与 PM/kernel 消费前置

固定输入：`0b212e635141adf7ff806462520b706b70fc6a89`。该提交已修正 M1 的 seed wait-terminal 分支，PM 会跳过这个 seed 并继续有界观察，Foundation terminal 仍按根失败处理。本轮确认一个尚未闭合的相邻前置：seed 的 StartCommit 已认证目标失败若返回普通 KernelStatus，PM 当前仍无条件声明自身退出。原 [B1 2.3 的细分任务 2.5](../../c5-normal-workspace-runtime/tasks.md) 必须闭合这种目标终态与 PM 自身错误的区别；Root 只登记审计，不修改产品实现。

## task/spec 与实际分支

[D139 组成 §2.1](../../../../docs/architecture/lifecycle/m1-runtime-composition.md#21-有限自举seed复用一次性物化)只把 PM/MM/Audit 纳入 Foundation 健康闭包；seed 失败按依赖范围停止 workspace 就绪及上层图、保留诊断，不伪装成 Foundation 死亡。

| 边界 | 固定代码事实 | 审计结论 |
| --- | --- | --- |
| M1 wait terminal | `process-manager.rs:155` 按 `root_index >= M1_FOUNDATION_ROOT_COUNT` 跳过 seed；未发 Close。 | 7 个既有 M1 host tests 复验通过，包括两侧 seed terminal 与 Foundation terminal；这不证明 kernel 已有 seed 局部失败语义。 |
| M1 StartCommit error | `process-manager.rs:183–190` 对 StartCommit invoke/结果解码的所有错误调用 `fail_after_ready`；`:260` 发 PM 的 `process_exit_declare`。 | normal/system 的 seed3 反例均观察到 PM exit。错误 grant 或非 canonical 回复可属于 PM 自身故障；已认证目标 StartFailed 不能一律作同样解释。 |
| 目标失败返回真实存在 | `production_runtime.rs:3555` 在 exact 目标 StartFailed/rollback、Unhealthy first cause、termination status 核对后，返回非 PM/MM 目标的失败 status。 | 既有实际 kernel host fixture 耗尽 WaitCore source，产生目标 StartFailed 并返回 ResourceExhausted；本轮该 test 1/1。此为现有 C4 合同，不能冒充 M1 seed 分类已交付。 |
| 当前正式 PM Wait | `preflight_formal_active_pm_wait_into` 在 `production_runtime.rs:12736` 先取 Active-only exact target，并在 `:12757` 拒绝 `health.unhealthy.is_some()`；同时要求 PM/MM Ready、目标未启动/未 Ready 和既定 handoff/MM phase。 | 当前目标失败置 Unhealthy 后，不能直接再次 Wait 同一 permit 来查询终态。修复需要同一代合法终态观察合同，不能把 host mock 的 terminal 回复当成已接线的 formal Wait。 |
| 当前正式 PM Close | `production_runtime.rs:11860` 先用 ledger 的 Active-only `active_root_plan_for_permit` 取 exact target，再调用 lifecycle close。`lifecycle.rs:13997/15244` 要求 Consumed permit 和真实 Live Process。 | 失败未启动 seed、已终止目标不满足该路径。后续 observation release 支持 Aborted，不会绕过前面的 Live/Consumed 门。不能用 mock Close 成功证明实际消费完成。 |
| 当前 ledger 健康/依赖传播 | `commit_root_start_failed` 对任意 non-PM BootRoot 置全代 Unhealthy；其 failure readiness 覆盖所有未启动 permit。ReadyFailed/root-lost 的终态同样使用统一 BootRoot 健康解释。 | 固定源码没有已交付的 M1 seed 局部失败 consumer。当前旧 C4 行为符合其原合同；原 B1 必须在新代消费 machine-approved 分类，按依赖范围终态并保持原 owner 清理。 |

`preflight_permit_abandon_with_wait` 可以在 Active 下处理未启动根，但其 commit 仍使全代 Unhealthy；也不是 terminal seed 的局部观察 close。M1 的完整 classify/readiness/terminal close/D90 合同属于同一代 kernel consumer 前置，不能为了 PM 的局部 host 测试放宽旧 C4 的身份、生命周期或回收校验。

## 独立复验与输入范围

固定完整 638 个 Cargo/crates/machines Git 输入，顺序复用 Root 已完成 `/app`、`/deps` 复验的独占 target。所有产品库字节/mode 在前后核对；只在 PM 的副本 M1 test module 插入一个 characterization test。

1. 未改副本时精确运行 `production_post_mm_device_start_wait_source_capacity_is_terminal_before_hs`：1 passed、1029 filtered。它实际验证目标 ResourceExhausted→StartFailed→kernel 核对返回的关系及错误事实拒绝，未运行完整 kernel suite。
2. 运行 `scriptos-pm --features m1-boot` host tests：原 7 项加临时 1 项，共 8 passed。临时测试各用 normal/system 的有效 StartupData，先让 MM/Audit 两项 Foundation commit/close 成功，seed3 wait 为 commit-eligible，再返回 canonical `Kernel(ResourceExhausted)`；两次都捕捉到 PM 的 exit trap，未产生后续 seed 启动。

合计 9 个通过的 test functions，其中 1 个临时函数有两行反例。characterization 的通过表示成功复现当前不符合目标合同的退出行为，不是修复通过。mock 用 `catch_unwind` 捕捉预定停止 trap，stderr 中这些捕捉到的 panic 不是 OS guest 崩溃。

这个输入不证明只凭 ResourceExhausted 值就能识别目标失败。修复必须从原 kernel/StartPermit consumer 取得足够的已认证终态事实，区分协调器错误、未完成/未知结果与目标失败；不能一律吞掉 seed 错误、猜测 abort、重发启动、close 或提前退款。

证据见[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-seed-failure-consumer-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-seed-failure-consumer-20261005-manifest.json)。本轮没有真实 machine grant/root producer、M1 kernel seed 分类、RV64 重编或 guest/QEMU；未勾选 B1 2.2/2.3，也未声称整体启动/登录完成。实现方的[PM 片段 receipt](../../c5-normal-workspace-runtime/evidence/20261005-b1-pm-startup-selection.md)与原任务继续保留这个交接边界。
