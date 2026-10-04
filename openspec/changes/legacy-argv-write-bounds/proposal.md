# 保留 argv 写入的终止符和容量一致性

## Why

命令前端审计 CF09/CF10 确认 P2：原 PM `argv_scan` 接受最后一个字符串未被 NUL 终止的源区，容量检查只计算 `4 + 4*argc + len`。`write_argv_block_at` 随后为最后一个字符串额外补 NUL，实际写入量比检查多一字节。

单参数、源长1016、全部非零时，扫描返回1，因为 `4 + 4 + 1016 = 1024`；写入实际1025字节，最后一字节落在 argv 区相对 offset1024，超出合法的0..1023。两个原函数体逐字提取，以安全 Vec/RefCell 替代 VA 原语的 host 观察记录了该字节写入；同长末尾有 NUL 的对照只写1024字节，较短源和空输入也单独记录。[逐项报告](../poc-to-target-cutover/reviews/20261004-command-frontend.md)明确这是原算法的 host seam 证据，不是 guest 内存故障或权限绕过。

## What Changes

在原 PM argv 扫描/写入边界按既有 NUL 分隔格式拒绝未终止源，并保证容量校验覆盖最终会写出的头、指针和全部终止符。越界或未终止输入沿原 `InvalidArg` 出口拒绝，拒绝后不发布 app argv、创建进程或发送 GO。

本项已按 [tasks](tasks.md) 完成原 PM 修复及 host 边界、交叉构建验证；尚无修复后的 guest 命令运行证据。只修正原源区校验与写入容量一致性，不新增 argv 格式、第二个 encoder、兼容分支或全局 buffer registry；读侧 Rust API 义务由[独立项目](../legacy-argv-rust-memory-boundary/proposal.md)处理。

## Capabilities

`skip_specs: true`。既有 `ARGV_MAX=1024`、`ARGC_MAX=16` 与 NUL 分隔源契约继续有效，格式见 [apps crate 说明](../../../crates/apps/COREUTILS.md)和原 `sos_services::shell_protocol`。本项不迁移成正式 StartupData v2。

## Impact

预计修改 `crates/sos-services/src/bin/service_pm.rs` 的原 `argv_scan`/`write_argv_block_at` 接缝及有意义的共享纯逻辑回归；逐个核对 CMD_EXEC、CMD_RUN 与 boot shell 的实际调用。合法 shell encoder 已写末尾 NUL，本观察不否定这些合法路径。固定共享块和旧 `/bin` 执行链仍只是 POC 实现，正式 C5 启动、shell 与 `/app`/`/deps` 运行验收不因此完成。
