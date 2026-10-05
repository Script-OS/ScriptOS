# B1 M1 control 当前策略逐页选择：局部收据

2026-10-05。shared v2 control 将原无条件 `select_newest` 收紧为 `select_for_policy`：每页先通过 v2 wire/capacity 检查，再与调用方给定的当前 machine-policy epoch、digest、Candidate attempt ceiling 比对，最后只在可接受页中选择唯一最高 record generation。调用方必须从已准入的机器策略提供这些值；此方法不校验签名槽、不提交 durable InFlight，也不签发启动权限。

定向测试覆盖新旧策略页同时存在时保留当前策略页、摘要不符、尝试次数超 ceiling、双页同代际、单页损坏及双页不可接受。packaging 的 signed-header/control identity 联合测试改用当前策略选择，继续验证完整 source identity 与槽头字段一致。生产 HiveBase 仍运行 C4 v1；B1 2.2/2.3 的新 manifest、同队列 WRITE/FLUSH、双 VM source lease 与 Candidate 验收仍开放。

验证：`CARGO_TARGET_DIR=/tmp/scriptos-m1-control-policy cargo test -p shared --lib --features boot-handoff m1_boot_control --offline --quiet`，6 通过；同一专用 target 的 `cargo test -p packaging --lib m1_boot_source --offline --quiet`，4 通过；修改过的 Rust 源文件 `rustfmt --check`、`git diff --check` 与 `openspec validate c5-normal-workspace-runtime --strict` 均通过。专用 Cargo target 测试后清理。
