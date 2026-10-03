## Context

`RandomQuality::DeterministicTest` 是合法 wire 枚举，不能把 profile 不匹配当成保留值错误。当前 typed decode 完成后进入生产 provider；拒绝本身已成立，偏差仅在 provider status。没有证明 C4 原 signed input 下可产生这项调用。

## Goals / Non-Goals

对齐既有 status 分类并验证拒绝的零效果。不开普通客户端，不修改算法、重播种、caller domain、Buffer policy、ABI、RootImagePlan 或任何数值上限。

## Decisions

1. 未定义 quality、保留位、长度和 shape 错误继续由 canonical decoder 拒绝为 `InvalidRequest`；已定义但不匹配 production profile 的 quality 返回 `NotAuthorized`。
2. 使用当前拒绝位置，保持发生在 Buffer Describe、清窗和 DRBG Generate 前。成功分支、counter 与 receipt 顺序不改。
3. 回归须实际执行 typed request/生产拒绝行为，区分 decoder 和 provider 层；静态 `include_str` 不能单独作为运行验收。若只能在隔离 harness 执行，明确记录其入口、调用者与 guest 限制，不添加公开 helper 或新 authority 只为测试。

## Risks / Trade-offs

不能因为状态码修正而扩大 deterministic provider 的 NORMAL 准入，也不能把已有40项 host tests 宣称为此偏差已经修复。新的 independent entropy/consumer 问题另立项。
