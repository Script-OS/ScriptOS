# 设计：保留 finalized observation 的 Commit 重放

## 修复前状态机事实

1. `start_commit_preflight` 先用 `locate_permit` 核 exact ObjectRef generation，再调用 `source.preflight_pin_start_permit` 核调用者表中的唯一 exact Occupied observation。该方法名含 pin，实际预检不要求 terminal observation 的 mobility 仍为 CoordinatorPinned（`lifecycle.rs:15736–15743`, `capability.rs:642`）。
2. 普通 `Consumed` 已返回 `CommitPlanInner::AlreadyCommitted(fact)`；该 plan 在 `commit_start` 中直接返回缓存 fact，不重新发布（`15761–15765`, `16067–16069`）。修复前的偏离点是 `target_finalized: true` 的更早分支返回 `StalePermit`（`15757–15760`）。这些行号对应保留的 Source64 red 源码。
3. typed D90 final release 会先释放 thread/process 资源、记录 completion，再调用 `recycle_permits_of`，最后将 Process 槽推进到下一 generation（`19565–19590`）。`release_threads` 将已 Frozen 的目标 thread 槽推进到下一 generation 或 Retired（`20638–20659`）。
4. 对 `Consumed { observation_open: true, target_finalized: false }`，`recycle_permits_of` 恢复一次 authority draft，并保留 permit 为 `Consumed { observation_open: true, target_finalized: true }`；Close 时 exact observation 变 closed 并才回收 permit generation（`20694–20720`, `20665–20692`）。

## 改动边界

在 exact permit/table pin 已核验后，`Consumed` 一律产生原 `AlreadyCommitted(fact)`。不要绕过 `locate_permit` 或 `preflight_pin_start_permit`，也不要把 `Aborted`、Close 后 recycled/stale generation 映射为成功。重放不得重复 authority refund、slot publication、ready queue publication、object retain/release 或增加 `start_commit_sequence`。

## 回归测试

复用 `retained_permit_typed_completion_case`，其真实 `finish_published_observation_holder` 执行 typed D90 prepare、revalidate、commit 与 final release（调用点 `lifecycle.rs:41268`；helper `40824` 起）。只在 `!close_before` 路径、D90 后 exact Close 前重放：返回原 `StartFact`；process/thread 已处于下一 generation 的 Vacant 状态；source snapshot、`start_commit_sequence`、authority usage 及 `FakeObjects` retain/release 计数不变；permit 仍为同一个 open/finalized `Consumed`。随后走已有 exact Close，再确认旧 ObjectRef/raw generation stale、permit slot 只推进一次。

现有 helper 覆盖 typed completion 两侧的 ACK 顺序、foreign failed/live child、process-self、以及 Completed/Reused observer 分支（测试调用点 `41556–41593`）。新断言放在 ACK 和可能的 slot reuse 之前，因此不对其之后的 Process 槽状态作错误假设。该 fixture 使用 `NoopPublication`：它可以检查 lifecycle slots、commit sequence 和 handle table，却不单独暴露生产 scheduler queue 计数；不要声称测试有独立队列遥测。

外部 UNRUN 候选：`/Users/lordcasser/workspace/scriptos-evidence/audit-durable-20261008-v1/consumed-permit-finalized-replay-test-candidate-v1/`。它尚未由实现 owner 应用、编译或运行。

## 不在本 change 内

不变更 ABI 14/v13 规范合同，不接入 F1/MM Prepared/普通 Native launch，不扩大 D90、completion、permit ownership 或调度器接口。Native/guest 状态、压力、容量和 M1 结论均不属于此回归的证据。

## 前序观察保留项目

前序 `start-permit-terminal-observation-lifetime` 保留 bounded terminal slot 的方案继续使用。其当前 design 将完成后的观察限定为 Move/Close，误把查询原 StartFact 与重新获取启动权混为一谈；本片修正该当前表述。其历史 evidence 和当时测试结果不改写。BootRoot 的 `observe_boot_root_start_commit` / `retained_boot_root_start_fact` 已允许观察跨 target/authority 回收，普通路径只需复用已有 cached fact。
