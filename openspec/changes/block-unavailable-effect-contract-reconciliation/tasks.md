## 1. 既有状态效果语义同步（PROPOSED；未实施）

- [ ] 1.1 对账 Device/RawStore、queue 的 Staged/Dispatched、adapter 与 actual driver、Buffer binding 和 Reply 仲裁；按 Read/Write/Flush 固定零效果、caller copy 与效果未知的边界，保持当前后置复核可达性待证。
- [ ] 1.2 仅澄清 Device §6.1 及必要 RawStore §6 引用，保留状态编码、原 deadline、双 Flush 和已有 write-effect 后终止规则；不改 Rust、ABI 或原 tasks，不宣称实际分支已修复。
- [ ] 1.3 检查最小 diff、引用与 OpenSpec strict，记录规范/静态/宿主/真实运行的证据边界；若确认新的有效调用可达缺陷，单独立项，不混入本次文档同步。
