## Why

2026-10-03 的正式 ABI 门在独立 PM fixture 上出现 264/265：`package_raw::durable_history_midstream_timeout_custody_and_budget_failures_revoke_observations` 因 `formatterOutputAlreadyExists` 失败。`package_raw_durable_tests::new_image` 以进程号和当前纳秒构造临时路径；同一宿主进程中的并行 Rust 测试若取得相同时间值，会争用同一路径。Raw-store formatter 正确使用 create-new 语义拒绝覆盖，因此这是测试 fixture 命名碰撞，不是格式化或持久存储故障。

## What Changes

- 在既有进程号和纳秒分量后增加仅用于宿主测试的单调原子序号，区分同一进程内并行 fixture。
- 保留 formatter 的 create-new/no-overwrite 语义；不重试、不等待，不更改 raw image 内容和生产代码。

## Capabilities

无新增系统 capability、架构语义、持久格式或接口，`skip_specs: true`。现有 formatter 对已存在目标拒绝覆盖的契约保持不变。

## Impact

仅涉及 `crates/system-services/src/package_raw_durable_tests.rs` 的 test-only fixture 路径和本 change 文档。不会改生产服务、RawStore image formatter、容量、wire、profile 或 C4 runtime 行为。该修复属于当前 C4 审计修复与补验收窗口。
