# 旧 HS watchdog 遵守 idle-disarm 的可运行集合

## Why

`hivebase/src/sched.rs` 的队列快照和普通选取排除 `idle=true` 的guest，`idle_disarm`也明确使其不进入runnable集合。但是 `apply_starve` 只检查Ready，仍累加idle guest的skip计数，达到64后返回该handle；`rotate_to_next`随后把它标为Running。这使watchdog成为绕过idle-disarm的第二条调度入口。

原guest未调用该hook，本项不声称当前NORMAL或正式C4启动已经受影响。问题限定旧HS机制的有效idle状态及后续consumer；不把它当作正式kernel Wait、全部DTB hart或M1用户空闲已实现的证据。复现和边界见 [HS轮转/RPC审计](../poc-to-target-cutover/reviews/20261004-hs-rotation-rpc.md)。

## What Changes

让同一调度owner内的watchdog计数及强制选取遵守既有可运行资格，排除idle-disarmed、Dead/Done及其它不可选状态。保留普通eligible Ready的饥饿保护、RR/前台优先、原阈值和诊断；inactive时段不能继续积累可运行等待。

本项已在原 `sched` owner 实施，并完成 host 原模块轮转回归与 RV64 库构建。实际执行范围和未验收边界见[证据](evidence.md)。

## Capabilities

`skip_specs: true`；落实S1原idle/调度不变量，不增加guest ABI、状态类型、服务或调度策略。

## Impact

实现限于 `crates/hivebase/src/sched.rs` 的原watchdog与必要计数接缝。已核对context/workspace/rotation调用方；不实现UART唤醒、SMP调度、正式Wait/idle、power协议或C5 runtime。C7若按实证清单删除旧模块，不为保留此修复制造兼容路径。
