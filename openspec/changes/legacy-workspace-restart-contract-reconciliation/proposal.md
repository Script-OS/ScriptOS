# restart 的 first-fit 说明与实际接口一致

## Why

workspace 逐项审计 W22 确认旧合同过度承诺：shared syscall 文档称 restart 保证同一区域，workspace 注释还称 first-fit 新 id 等于原 id。实际接口明确返回新 id，消费者也查询该返回值；低槽/低区域存在空洞时，generic create 会选择更早的空闲位置。

同源隔离观察：先创建 2/3，再 destroy 2、restart 3，成功返回 id 2，HPA 从 0x8e400000 变为 0x8e200000。这是原 first-fit 行为，不能把只含 ws 2 的 fixture 地址复用推广成所有 restart 的保证。见[逐项审计](../poc-to-target-cutover/reviews/20261003-workspace-focus-membership.md)。

## What Changes

将旧 shared/HS 注释限定为目标在位时先 destroy、再调用通用 first-fit create；调用者使用回复的新 id。目标销毁后 create 可能因资源不足返回 NoSpace，且不会恢复原目标。同 id/同 HPA 只是特定受控 fixture 的观察，非一般保证。本 change 已完成注释同步；运行行为未变。

## Capabilities

`skip_specs: true`。仅对账现有接口说明，不增加公共规格副本或兼容义务。

## Impact

同步 crates/shared/src/lib.rs 与 crates/hivebase/src/workspace.rs 的相关说明，并限定 run.sh 的判定注释。没有改变 selector、地址分配、wire、旧 fixture 判定值，也没有引入地址保留机制。FOCUS/IDENTITY/正式 restart 仍按原任务。
