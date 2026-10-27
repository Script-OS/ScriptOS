# BP3：Stop 已知拒绝后的原 token 重试

正式 `service-loader` 先将节点置为 `StopPending`，再调用 Namespace StopNode。原路径在已知 `Unavailable` 后仍只等待 PM Completion；若 PM 的 Stop 因 deadline 过期而零效果拒绝，节点会永久停在该状态。现在 `LoaderRun` 只给原 `StopPending` 增加一位 retry 状态：下一轮先观察原 owner 已确认的 Completion；仍无 Completion 时，对同一节点和 epoch 重发 StopNode，复用原本地 stop token，不占用 `MAX_NODES * 2` 操作数组的新槽。成功 Stop 后关闭 retry，只等 PM 的持久 Completion；未知调用结果仍由现有 `ControlClient` 保留原调用。

验证：`cargo test -p scriptos-system-services --features c4-memory-import,package-verification --lib service_loader:: --quiet` 与 `--features m1-audit-durable,package-verification` 各 11 passed、0 failed。新增定向测试实际覆盖已知拒绝、同 token 重试、重复拒绝、Completion 抢先到达和最终停止。正式 RV64 `scriptos-service-loader` 使用现有 notes 的 `cargo check` 通过；首次 check 因未提供 `SCRIPTOS_LOADER_NOTES_S` 编译输入而失败，补齐原构建输入后通过。`git diff --check` 通过。

这关闭的是 BP3 的一个实际失败路径。未运行新的 Guest Stop/死亡注入，也未证明完整失败矩阵或 M1。
