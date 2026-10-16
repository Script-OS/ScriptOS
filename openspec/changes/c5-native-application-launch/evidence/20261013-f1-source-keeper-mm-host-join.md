# F1 Source keeper 与活 MM 恢复：有限 Host 联验

本证据属于开放的 `2.1y.3a` 和 keeper 终态子项。新回归在
`objects_sealed_tests.rs::live_mm_recovery_joins_keeper_death_physical_close_and_business_ack`
用严格解析的单 Package root boot import 初始化原 `MmBootRegistry`，由其分配
virtual/cache operation、object、mapping 身份；同一身份进入原 kernel
`ObjectAuthority`、`HandleTable`、resident owner 和 WorkspaceMemory HS gateway。
gateway 下的 HS transport/物理页响应是 Host fixture；此测试未执行实际 HiveBase
WorkspaceMemoryJournal 或设备侧物理释放，kernel resident 与 MM journal 则使用原实现。
恢复轮询调用原 `MmBootRegistry::progress_pending_source`，回调只从这些实际
Source owner 的 state/identity 构造 typed observation，并沿原 gateway 执行 Close。
Host callback 与生产 `map_failure` 同样透传 `NotSent(status)`，只把
`Uncertain/Rejected` 映为重试性 `WouldBlock`；不会把永久拒绝伪装成等待。
测试未用第二套 Source/费用 journal。

观察到 keeper 死亡后仍有 consumer typed reference 时，两个 Source 的恢复 Query
按 `first, second, first, second` 公平交替；first 的 `WouldBlock` 不结算，原
resident page/backing 与 HS call 数保持。最后一个 typed Close 后，first 的 HS
Release 首次由模拟 transport 返回 unknown，原 journal 未结算；下一轮 kernel
在模拟 HS 成功响应后记录物理 Closed，原 MM journal 转为
`settled + awaits_terminal_ack`。kernel 已接受业务 ACK、回复丢失时，下一轮对
同一 identity 重放 ACK，MM 才记录 known ACK；second 一直保持 Building，未被
first 的等待或重放饿死。原 `mm_registry` 私有单元测试继续核账目数值、错误白名单
与 terminal fence；本 Host 联验没有读取私有费用字段，不代签同一测试的数值账。

输入 HEAD：`a01c8102cc292c41fb25ccb87862ab192694785e`；工具链
`rustc 1.99.0 (b940084d7 2026-09-28)`，`cargo +stable`，Host x86_64。
环境：`RUSTUP_HOME=$PWD/target/m1-tools/rustup`、
`CARGO_HOME=$PWD/target/m1-tools/cargo`、
`CARGO_TARGET_DIR=$PWD/target/m1-source-joint`、
`RUST_MIN_STACK=33554432`、`CARGO_INCREMENTAL=0`。

| 命令（共同使用上述环境） | 结果 | 原始日志 |
| --- | --- | --- |
| `cargo +stable test -p sos-kernel --features formal-m1 objects::sealed::tests:: --lib --no-fail-fast` | 15 passed，0 failed；精确错误映射修正后一次验收 | `target/evidence/m1-20261013/source-joint/kernel-sealed-tests.log`，SHA-256 `da578d810d34dbfa9b1aec65362205b36188bb4bdfffbf3137abf559f26d17fa` |
| `cargo +stable test -p scriptos-system-services --features c4-memory-import mm_registry::tests::source_ --lib --no-fail-fast` | 5 passed，0 failed；一次验收 | `target/evidence/m1-20261013/source-joint/mm-source-tests.log`，SHA-256 `b6ae7dd4c110cc7cfac78c6844033eda2af708fb516057a3d4a1aff65af6a47a` |
| `git diff --check` | exit 0 | 命令输出为空 |

开发中先后有一次借用生命周期编译失败、一次 import fixture `InvalidIdentity`、
一次两个 Source 共用 Host materialized HPA 的 `Uncertain`；分别修正闭包作用域、
Package role 编码、测试 HS 物理页区分后，最终验收首次通过。早期失败仅为测试
fixture/编译，未曾以重试掩盖语义失败。`rustfmt --check` 整个旧测试文件仍报告
既有未格式化段；新增 fixture 与联验函数分别与 `rustfmt --emit stdout` 逐字相同。

生产 `dispatch_source_memory_control_inner` 仅在 RV64 编译，此 Host 回调不执行
当前 MM grant、Reply/Invocation、Package caller 与 trap gate 的联合认证，也不证明
真实 Native/Guest 请求。原 MM `memory_usage` 对外私有，Host 联验只检查原 journal
`settled/awaits_terminal_ack`；数值 charge 仍由 MM 私有单元测试分别验。完整
keeper death→物理 Close→MM 单次退款/ACK 的生产 trap 与 Guest 联合门继续开放，
不勾选 `2.1y.3a`、F1/F2 或 M1。
