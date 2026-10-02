## 1. 审计与提案

- [x] 1.1 交叉核对 WAIT-1 当前状态、exact freeze、正式 PM/MM commit 和 C4 验收范围，区分静态事实与实际测试。
- [x] 1.2 核对 §2.21.4 恢复时 repoll 与 exact terminal-result、whole-batch、ABI snapshot 的冲突，交付限定文档提案。

## 2. 文档修正（尚未实施）

- [ ] 2.1 同步 WAIT-1 已接入的受限 formal 事实及历史证据，保留普通 WaitMany、AtomicWait、SMP 和 C5 未完成门。
- [ ] 2.2 让恢复步骤与既有 winning observation/精确结果交付一致；保留 typed operation 状态重查与 fault-safe copyout，语义仍有冲突则先裁决。
- [ ] 2.3 核对链接、OpenSpec strict validation 和变更范围，确认没有修改实现、ABI、预算或 phase 状态。
