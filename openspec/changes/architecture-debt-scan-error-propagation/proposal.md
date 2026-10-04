# 架构债务扫描错误传播

## Why

`crates/boot/check-architecture-debt.sh` 对每类执行 `rg ... 2>/dev/null || true`，丢失扫描退出状态；空stdout随后计为0。隔离复制原脚本的七次宿主对照确认：`rg` 对全部12类返回2时，default和`--expect-zero`仍返回0，后者打印`architecture debt is zero`。真实不可读fixture的`rg`也返回2，证明这种错误不是“无匹配”的同义词。当前正式verifier以`set -eu`直接调用该门，但子脚本假成功使调用方无法拒绝不完整扫描。

这是扫描失败的错误处理缺陷，不是当前847/819、626/610真实超限的解释，也不是需要提高baseline的理由。完整输入、argv、原日志与边界见[本轮审计](../poc-to-target-cutover/reviews/20261005-architecture-debt-gate.md)。

## What Changes

在既有脚本内区分成功有匹配、正常无匹配和扫描执行失败。任一类别未完成扫描时，必须保留可定位的错误并使整个门非零退出；不以空或部分stdout签收该类别为CLEARED、不打印整体通过/归零结语。沿用已有参数、模式、12类pattern、扫描范围和monotonic baseline，修复仅限错误传播。

已修复扫描状态传播；宿主 shim、真实不可读文件以及真实 default/details 结果见[验证记录](evidence/scan-error-propagation.md)。未修改 baseline、pattern、scope 或正式启动实现。

## Capabilities

`skip_specs: true`；落实P0-C/C6/C7既有债务门，不增加运行时对象、capability或服务。不得借本项改profile、消除真实债务或授C5 apply。

## Impact

改动限于`crates/boot/check-architecture-debt.sh`及必要的外部宿主验证/本change收据。当前正式门的超限、checked profile整代同步、新盘/重启与普通登录/shell/app-deps仍由各原项目负责。
