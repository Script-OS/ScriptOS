## Why

2026-10-02 审查基线 `939306ef` 的正式 ABI 门依赖未提交文件：`verify-formal-abi.sh:217` 调用 `test-formal-native-sort-bounds.py`，`:2559` 调用 `formal-native-sort-bounds.py`，但 `git ls-tree HEAD` 两项均为空。当前工作目录通过不能证明干净检出通过；CI 或另一开发者检出该提交后会缺少必须的证明输入。这是 P1 构建交付缺陷。

## What Changes

- 审核并将两份现有 Python 工具随门禁纳入版本控制，保持 source fingerprint 和未知递归 fail-closed。
- 在不携带未追踪文件的检出中核验门禁依赖完整性与 sort 证明。
- 回填完整正式门的 exact commit、工具链及产物身份。

本 change 仅立项，尚未执行实现、暂存或提交。

## Capabilities

无新增或变更的系统能力需求；属于工具交付修复，`skip_specs: true`。栈预算和证明规则仍由原权威持有。

## Impact

仅涉及 `crates/boot/` 两份 Python 文件和门禁交付核验；不改变 runtime、ABI、机器策略或栈容量。关联 umbrella 的 tasks 5.6/5.9。详细审查见 [review.md](../c4-runtime-acceptance-evidence/review.md)。
