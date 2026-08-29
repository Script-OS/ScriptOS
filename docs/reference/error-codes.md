# 错误码

> 状态：**索引页**。数值权威与语义权威分离，不复制数值。

- `KernelStatus` 数值（Success/UnknownKernelCall/InvalidHandle/StaleHandle/…/ClockEpochMismatch）：[`interfaces/kernel-abi/native-abi-v4.1.md`](../interfaces/kernel-abi/native-abi-v4.1.md) §7；Rust 定义 `crates/shared/src/kernel_abi.rs`
- transport/结构化错误语义（NotVisible/ProviderDead/ResourceExhausted/DeadlineExceeded/Cancelled/…）：[`architecture/kernel/ipc.md`](../architecture/kernel/ipc.md) §2.16.12
- identity/credential 结构化错误族（IdentityUnavailable/CredentialUnavailable、InvalidAuthentication、StaleAdmission、MembershipRevoked、BootstrapConsumed 等）的语义归属：[`architecture/system-services/identity-and-credentials.md`](../architecture/system-services/identity-and-credentials.md) §2.25；数值与匿名登录错误归并必须在 service protocol 规格固定，不能由 UI 按字符串猜测
- 错误不得退化为空结果、通用 NotFound、无限等待或静默重试：同 §2.16.12
