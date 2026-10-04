# 旧 VERIFY SRST 收口不得再次进入 Done guest

## Why

`hivebase/src/lib.rs::run_rotation` 在收到 SRST 后解除当前 guest 的 deadline 并将其标为 Done。NORMAL 分支随即全局收口；VERIFY 首次 SRST 创建 B workspace。B 已创建后的 SRST 分支却使用 `rotate_to_next(current).unwrap_or(current)`：若 A 已 Done、探针已 Dead、B 刚成为 Done，没有其他可运行 guest，`None` 会保留这个 Done 的 current，下一轮再次调用 `run_guest`。

原 `sched::rotate_to_next` 对没有其他 candidate 的 live current 恢复 Running，但不会恢复 Done；`trap::run_guest` 本身没有 terminal 状态守卫。原轮转函数与原完整 sched 模块的宿主接缝观察得到 A(Running)→WB(Running)→WB(Done)，在第三次 guest 进入请求时尚未调用 reset。它确认调用方请求进入 terminal guest，不是实际 guest/CSR 执行或 QEMU 故障复现；见[18项报告](../poc-to-target-cutover/reviews/20261004-hs-terminal-rotation.md)。

这是限定 P2 retained VERIFY 收口问题。NORMAL 关机控制组正确收口；正式 `formal-boot` 不编译这条轮转函数。本项不声称正式 ResetCommit、M1关机或用户登录失败。原审计阶段的问题已在旧轮转 owner 中修复；验证范围见[实施证据](evidence.md)。

## What Changes

在原轮转 owner 中让最后一个 guest 的 SRST 进入既有收口/reset 尾段；选择不存在时，不能把已 Done 的 current 当作可继续执行对象。继续区分单个可运行 guest 的 timer/STIP `None` 结果与 terminal 的无 candidate，保留首次 VERIFY B 启动、合法 successor 以及 B_READY 的有界收口。

不引入状态服务、第二个 ready queue、持久 cursor、公共选择结果类型或 idle consumer；不把 Done 重标为 Running 来绕过退出事实。修复前错误现状观察仅用于 review，实施回归必须断言不存在 Done guest 进入。

## Capabilities

`skip_specs: true`；落实既有[guest 四态不变量](../../../docs/architecture/kernel/process-thread-and-scheduling.md)与 `run_by_handle`/SRST 的 terminal 不再进入合同，不增加 ABI 或调度策略。

## Impact

实现限于 `crates/hivebase/src/lib.rs` 原 SRST 选择/收口接缝及必要回归；核对 `sched.rs`、`trap.rs` 和 `hs_entry.S` 的调用合同。已修复的 idle watchdog 不承担这条 caller 的 terminal 选择。原[boot HPA overlap](../legacy-boot-image-hpa-overlap/proposal.md)继续负责可运行保留启动链；本项不改变放置、MMIO、Workspace restart 或 C5 apply。C7若实证删除该旧路径，可以删除证据关闭债务，不为保留它制造兼容层。
