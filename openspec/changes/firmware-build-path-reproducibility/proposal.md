## Why

当前 M1 原固件构建在固定源码、补丁、锁和工具链下产出 `7eac2952…`，被旧 `e176b0bb…` 摘要门拒绝。历史摘要首次写入 `678032a`，未保留足以复现当次环境的记录；当前脚本保留 rust-src 绝对路径，并未覆盖实际项目 CARGO_HOME。

独立功能review另确认[最终发布失败仍报告成功](review-20261013.md)，并入原构建失败传播范围。

## What Changes

- 为原 RustSBI 构建确定完整、稳定的源码与依赖路径映射，保留源码 commit、工具链、target、唯一补丁及依赖锁。
- 用两组不同源码/cache 绝对路径的干净构建，检验固件字节一致，并保留实际环境摘要。
- 旧摘要继续拒绝不匹配产物；仅在新候选完成构建与平台验证后同步更新原脚本与验收记录。

## Capabilities

`skip_specs: true`：本项是既有构建工具的可复现性修复，不增加 SBI、runtime、授权或接口语义。遵循 [构建治理](../../dev/build-and-toolchain.md)与 [D57](../../../docs/decisions/D056-scheduling-multihart.md)。

## Impact

范围限于 `crates/boot/build-fw.sh`、构建说明和必要回归。承接当前唯一 `C5-FIRST-USER-ACTIVATION` 的实际 M1 验证前置，不重开历史 cutover，不改变任何栈预算或整机准入门。
