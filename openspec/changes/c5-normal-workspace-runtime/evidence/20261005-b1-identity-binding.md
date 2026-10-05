# B1 M1 control / slot 完整身份对照：局部收据

2026-10-05。`M1SourceIdentity::matches_slot_header` 在 caller 已完成槽头验签、且已按
machine-approved 物理槽范围定位之后，核 control identity 与槽头的 physical slot、
physical slot generation、generation sequence、**完整 source** 长度和 digest。该方法
只返回数据比较结果，不验证机器 epoch/digest、header 签名、source payload，也不提交
durable InFlight 或签发启动权限；这些仍由 HiveBase 同一生产 gate 执行。

packaging 联合测试从 canonical 双 bundle source 预备签名槽头和 exact identity，编码
`SOSBCTL2` 候选页，经双页选择器读回，再把候选 identity 与已验签槽头比对。正例通过；
改错物理槽、槽代际、generation sequence、source 长度、source digest 各自拒绝，避免
后续 consumer 只核局部 bundle 或部分控制字段。此用例不模拟写盘、Flush、boot attempt
或两个 VM 的 local loan。

验证：`CARGO_TARGET_DIR=/tmp/scriptos-m1-identity-bind cargo test -p packaging --lib m1_boot_source --offline --quiet`，4 通过；`cargo test -p shared --lib --features boot-handoff --offline --quiet`，265 通过；两份修改过的 Rust 源文件 `rustfmt --check`、`git diff --check` 与 `openspec validate c5-normal-workspace-runtime --strict` 均通过。专用 Cargo target 测试后清理。B1 2.2/2.3 仍开放。
