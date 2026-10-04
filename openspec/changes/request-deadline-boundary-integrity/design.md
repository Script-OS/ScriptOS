## Context

`validate_start_operation_request` 被 ordinary Prepare/Stage/Commit 共同使用。生产 MM 与 post-MM StartCommit 另有 final authority gate；Buffer、MemoryControl、Device 等有限请求入口也存在相同 `< now` 比较。WaitCore、Invocation terminal deadline 与生产普通 IPC admission 已有 `now >= deadline` 语义。它们不能因共用 Deadline 表示就与 grant ceiling 混为一谈。

## Goals / Non-Goals

让同一有限请求在截止 tick 前获准、截止 tick 及以后拒绝；epoch/shape 错误保留既有优先顺序。目标是消除 request-side 规则漂移，不改变授权有效期、scope、预算、取消/回收状态机或启动窗口，不增加公共能力。

## Decisions

1. 先逐入口确认比较对象是当前调用的请求 deadline；不能凭变量名或单个比较符批量替换。包括 ordinary validator、production MM/post-MM Commit、自描述/control Buffer、MemoryControl、Device 与 bulk custody 的机制 gate；任何已通过上层 gate 的 helper 仍须按自身调用契约核对。
2. same epoch 的有限请求仅在 `now.ticks < deadline.ticks` 获准；等号返回原 `DeadlineExceeded`。schema、clock epoch 和 deadline 的规范性检查仍先完成；meta Close/ClockNow 等 canonical 零期限不套用此规则。若复用纯校验 helper，只用于消除已确认重复，不引入新 authority 或独立时钟快照。
3. ordinary expired Prepare 不消费 AS、launch id、draft budget 或结果槽；expired Stage 不改变既有 staging、pin 或 retain；expired Commit 保留原 Prepared permit、escrow 和 reservation，随后以合法新请求可继续 Commit/Close。Consumed replay 同样先按本次调用 schema/deadline 通过门，不能把成功缓存当作无限请求权限。
4. grant/LaunchAuthority ceiling 继续按其独立契约处理；真实 authority/revocation/seal 失效仍在 exact permit 后触发 terminal abort。request 拒绝不得伪装成 authority 失效。所有 mutation 后的 infallible tail、provider terminal replay 和有限 cancellation/reap 顺序保持原 owner。

## Risks / Trade-offs

现有 formal route fixture 的 deadline 恰好等于 now，实施时必须将正常成功场景改为未来 deadline，并增加独立等号拒绝及前后状态观察；不能删除该测试来掩盖行为变化。扩大检查范围只为同一请求规则，不顺带重写 IPC/Device/MemoryControl 的其它机制。host route 通过不证明真实 BootMonotonic、scheduler 或硬件执行；适用运行门由实际改动范围决定。

## Implementation and evidence

有限请求准入在 lifecycle 的 ordinary Start、Process/Buffer 本地操作，production MM/post-MM StartCommit，Buffer 的 snapshot/bulk custody、MemoryControl 与 Device 的本地入口均按同 epoch 且 `now < deadline` 判断。bulk custody 发布前的最后 fallible gate 同步拒绝等号。LaunchAuthority/grant ceiling、Wait immediate terminal 和 canonical 零 deadline meta 操作保留原语义。原正常 Start fixture 改用未来期限，另以等号、过期及错 epoch 请求检查 Prepare/Stage/Commit 的零效果与后续成功。完整执行结果见[验证记录](evidence/results.md)。
