# Process 观察句柄的 D90 最终关闭

## Why

[Startup 退出合同](../../../docs/architecture/execution/startup-and-exit.md)要求 finalization 对 exact HandleTable 全量预检、实际关闭，并生成绑定 Process/Exit/pre-post snapshot/actual count 的 closure fact。StartPrepare 合法返回另一个 Process 的私有观察句柄；其生命周期属于 lifecycle slot，观察句柄不拥有 target 的资源。

固定提交 `d99e55c13daf916e0ce52a4a7bff77aa9c297351` 的 published D90 final-handle gate 只接受与退出者相同的 Process，其他 Process 返回 `UnsupportedOperation`。隔离 host 观察使用实际 StartPrepare 产生零权利的 child ProcessHandle，实际 Close child StartPermit 并确认 StartFailed；父进程完成原 D90 freeze、D130 和六页 scrub 后，真实 published final-release prepare 仍拒绝，未提交 completion。显式 Close 该观察句柄后，相同回收链路成功。见[独立审计](../poc-to-target-cutover/reviews/20261006-d90-process-observation-review.md)。确认等级为 P2；普通 assembler/PM guest 接线仍未验收。

## What Changes

在原 published D90 final-handle gate 中允许合法 foreign Process table observation 按 exact 本地槽和快照关闭，沿原 commit 尾段记录实际 closed count，不释放或改变被观察 Process 的生命周期。保持所有其他 typed obligations 的检查和失败原子性。

## Capabilities

`skip_specs: true`；修复既有关闭合同，不新增 Process 类型、引用账本、owner、wire operation 或兼容路径。不改变当前 ABI；Native ProcessSelf 新 operation 的 ABI 12 切片独立验收。

## Impact

限定 `crates/sos-kernel/src/lifecycle.rs` 的 published final-handle gate 与有意义的生命周期回归；只有 exact table plan 的不变量确需调整时才触及 capability 模块。独立于已完成的 StartPermit 终态观察修复、在建 ProcessSelf 和启动 OwnCall descriptor 项目。不实现普通 launch/PM consumer，不关闭 C5/C7、登录、shell、`/app`、`/deps`。
