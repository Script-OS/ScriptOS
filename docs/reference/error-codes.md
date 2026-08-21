# 错误码

> 状态：**索引槽位**。数值权威与语义权威分离，不复制数值。

- `KernelStatus` 数值（Success/UnknownKernelCall/InvalidHandle/StaleHandle/…/ClockEpochMismatch）：[`interfaces/kernel-abi/native-abi-v1.md`](../interfaces/kernel-abi/native-abi-v1.md) §7；Rust 定义 `crates/shared/src/kernel_abi.rs`
- transport/结构化错误语义（NotVisible/ProviderDead/ResourceExhausted/DeadlineExceeded/Cancelled/…）：[`architecture/kernel/ipc.md`](../architecture/kernel/ipc.md) §2.16.12
- 错误不得退化为空结果、通用 NotFound、无限等待或静默重试：同 §2.16.12

