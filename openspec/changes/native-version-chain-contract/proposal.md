# Native version chain contract reconciliation

## Why

`native-symbol-requirements-v1.0.md` 把下一个 Verneed/Verdef header 当作当前 auxiliary chain 的结束边界。这与已采用的标准版本结构、[多 import 设计](../poc-to-target-cutover/native-code-closure-design.md#验收)、当前 parser 和真实 LLVM fixture 相冲突。实际 `e.elf` 是 H0,H1,A0,A1；按现有文字重写 parser 会错误拒绝已验收的合法普通包输入。

## What Changes

先立项修正文档中的范围约束：`vn_next/vd_next` 定位下一个 header，auxiliary chain 由自己的 offset/count 定位；两类版本链的全部 header/aux 原始范围必须互不重叠。保留唯一 file-backed 范围、checked arithmetic、前向 4-byte 对齐、计数、终止、版本/hash/flag/index 与当前容量门。

本 change 是审计提案，当前只交付反例、既有测试复验及修正范围；尚未修改接口正文或实现。它不改变 provider 选择、profile 支持集、身份算法、ABI 或 C5 apply 状态。

## Capabilities

`skip_specs: true`。不复制能力规格；修正既有规则的错误表述，依据仍是权威 Native 架构及标准格式。本提案不能作为新增 parser 行为的实施授权。

## Impact

拟修改 `docs/interfaces/storage-formats/native-symbol-requirements-v1.0.md` 的版本链范围条款。现有 `native_dynamic` 测试已覆盖真实 grouped/interleaved 正例与 overlap/alias/termination 负例。证据见 [本轮 Native 审计](../poc-to-target-cutover/reviews/20261003-native-load-path.md)。
