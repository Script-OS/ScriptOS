# Block `Unavailable` 效果合同核对（2026-10-05）

本项只同步 [Device §6.1](../../../../docs/architecture/system-services/device-and-resource.md) 与 [RawStore §6](../../../../docs/architecture/storage/persistent-raw-store.md) 的合同措辞。规范要求是：已撤回的 `Staged` Write 可证明零设备效果；已进入 `Dispatched` 的 Write 不能仅凭复核失败、`Unavailable` 数值或未收到 `Success` 恢复原 owner。Read 的 caller copy 资格是另一件事；Flush 非 Success 不授予恢复。原 status 编码、deadline、双 Flush 和 fail-stop 规则未变。

## 源码边界

- [BlockQueue](../../../../crates/system-services/src/device_data.rs) 的 `withdraw_staged` 只接受 `Staged`，`mark_dispatched` 在发布前推进状态；reset 对已分发 Write/Flush 保留效果未知。[正式 driver](../../../../crates/system-services/src/bin/block-driver.rs) 在 preflight/首次复核失败时撤回并返回 `Unavailable`，而 `mark_dispatched`/发布/完成后仍有复核错误改写为 `Unavailable` 的源码分支。
- [BlockEndpointAdapter](../../../../crates/system-services/src/device_data.rs) 将新观察与原请求/Buffer 关联比较。[kernel Buffer](../../../../crates/sos-kernel/src/buffer.rs) 的 `describe_local_bulk_window` 只读固定 Published binding，terminal-revoked 时拒绝；[Invocation](../../../../crates/sos-kernel/src/invocation.rs) 的 `prepare_reply` 在过期时选择 transport deadline。这些静态限制没有构成所有后置复核失败均不可交付的证明。
- [RawStore executor](../../../../crates/system-services/src/bin/raw-store.rs) 的 `write_runtime_page` 在尚无已知 Write Success 时按 `Cancelled`/`Unavailable` 分类为可恢复普通失败；已有 Write Success、其他失败及 Flush 非 Success 则 fatal。它没有独立的设备发布阶段观察。因此合同上的恢复前提依赖 provider 对状态来源的保证，不能由 consumer 的状态匹配自证。

## 证据层级和未结论

[RawStore 执行器复审](../../poc-to-target-cutover/reviews/20261004-raw-store-executor.md) RE05 的七项 host tests 将零 I/O 的 `Unavailable` 注入首笔 Write，验证 consumer 分类；RE16–RE18 静态核对了 driver、Buffer 和 Reply 接缝。[Block 审计](../../poc-to-target-cutover/reviews/20261003-block-data-plane.md) B20 将有效 Reply 可达性列为待证。上述宿主 fixture 不运行真实 Buffer custody、IPC、设备或掉电路径。本轮未新增运行测试，也未证明效果不明的 `Unavailable` 已能到达有效 RawStore Invocation，故不宣称已修复运行时分支或出现新的生产可达缺陷。若真实可达，另立实现项并取得真实 transport/device 证据。
