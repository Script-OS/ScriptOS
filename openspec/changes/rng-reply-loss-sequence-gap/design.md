## 公开源码事实

- `rng-driver.rs` 的 `serve` 在 `execute` 成功后推进 `batch_sequence`，再 `commit_reply`。后者容忍 `Cancelled/DeadlineExceeded/StaleHandle/AlreadyCompleted`，不把 delivery 事实返回序号 owner；这些状态不能全部推定为成功交付或未交付。
- transport reset 才推进 source epoch 并将 sequence 清零。健康 driver 不因首项回复未被 consumer 观察而自动换 epoch。
- `entropy-core` 的 `SourceScreen` 在 Uninitialized 或更高 epoch 首次观察要求 sequence 1。同 epoch 的已知 baseline 允许 forward gap，重新建立 provisional seed。
- 首次非法序号将 epoch quarantine；同 epoch 后续批次不能解除真正 health failure 的 quarantine。
- RandomInterface v1.1 的 Source screen 同时包含 first=1 和 lost-reply forward gap 恢复条款。

## 待固定的不变量

要从目标和约束决定首个实际观察能否成为 provisional baseline；不能以 ReplyCommit 成功等同 consumer 已观察，也不能凭空代签丢失事件。核对两个连续、当前批准 source、相同 epoch、确切 next sequence 与健康筛选是否足以形成原 seed 证明，再决定最小转换。

必须覆盖最初 epoch 与更高 epoch 首项丢失、已知 baseline gap、重复/回退/零/溢出、真正 health failure 后同 epoch 禁止恢复。任何合法 gap 都只能形成 provisional，不得单批 CryptoReady。不得仅为掩盖 consumer 不一致而重置设备或创建第二个随机源。

## 证据边界

reviewer v182 是完整公开源码复核，保留在 `f1-assembly-head-entropy-contract-review-v182-retention-v1`；receipt 31,543 bytes，SHA256 `c257eebaa63b720c3f62e0d7781175604a124b64c3a8781810321e873667cfe1`。这不证明某个实际 source batch、sample 或重启因果。实施与 Host/Native/Guest 证据仍开放。
