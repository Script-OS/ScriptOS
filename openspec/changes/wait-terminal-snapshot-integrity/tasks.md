## 1. 审计与提案

- [x] 1.1 核对 Terminal 保留值、ordinary publication、exact replay、detach/destroy 权威及真实调用者。
- [x] 1.2 在隔离 worktree 复现 direct/batch ordinary MAX 占用与合法 Terminal 被 ACK 清 level；执行 wait 模块测试并保全原日志。
- [x] 1.3 交付限定修正范围、证据和 umbrella 当前审计记录，保持主线实现未变。

## 2. 机制修正（已实施）

- [x] 2.1 统一 direct/preflight/batch/after-freeze revalidation 的普通序号边界，拒绝进入 MAX；保留合法 MAX-1。
- [x] 2.2 让 ordinary exact ACK 对 MAX 零副作用拒绝，核对 Device/Audit caller 的失败约定与提交尾段。
- [x] 2.3 将隔离观察改为期望行为回归：检查 source、WaitEntry、registration、wakes 完整零效果；验证合法 Terminal 后 retry、destroy 与 generation 顺序。
- [x] 2.4 执行相关 host 回归、适用格式/构建门与 OpenSpec strict validation；按真实执行层级记录结果并清理专属 Cargo 缓存，不借用旧 QEMU 代签修改后行为。记录见 [evidence/results.md](evidence/results.md)。
