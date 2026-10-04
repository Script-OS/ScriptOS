# Native uaccess 范围与消费者说明同步

## Why

[IPC CurrentUserRangePermit 段](../../../docs/architecture/kernel/ipc.md)把同一种 permit 的“当前 ABI 上限”统称为 480 bytes；现行 [Native ABI 的 AuditStream v1 条款](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)已明确 AuditDrain 使用固定 656-byte typed Write permit，共用相同两页证明但不扩大 ProcessSelf/descriptor 上限。未限定的全局表述会把已规定的专用入口误判成非法扩界。

`uaccess.rs` 的完整 `copy_to_current_user` 注释仍说供 Receive/TakeResult 且 production 不可达；实际两者使用同 permit 的分段发布 helper，完整 helper 已被正式 AuditDrain 调用。应说明真实消费者与各自提交顺序，不能把过期注释当授权门。

## What Changes

同步文档及源码注释：区分通用控制/IPC 上限和 AuditDrain 固定例外，保留最多两页、exact current identity、resident/type/permission 证明；说明完整/分段 copy helper 的真实使用范围。Receive/TakeResult、FaultReceive 与 AuditDrain 分别遵守原有事务边界，不统一为新协议。

本项已同步权威正文与实际 helper 注释；执行逻辑、ABI、预算、C4 出口与 C5 apply 状态均不变。见[证据](evidence.md)。

## Capabilities

`skip_specs: true`；已有规范和消费者事实的同步，不创建第二份规格或新 uaccess authority。

## Impact

修改 `docs/architecture/kernel/ipc.md` 的 permit 范围说明及 `crates/sos-kernel/src/uaccess.rs` 的过期 helper 注释，不改变函数或比较逻辑。证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-native-uaccess.md)与[实施记录](evidence.md)。其它 AUTH-1、Native 当前状态、WAIT-1 或 bulk 接线的文档项仍由原 change/任务持有，不并入此项。
