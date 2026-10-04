## Context

`committed_bytes` 与 `resident_bytes` 的 `expect` 只适用于已经提交且具备聚合不变量的账本。`transition` 的 `next_ledger` 尚未检查 aggregate ceiling，不能先以这个前提调用观察器。各分账单独不溢出，也不推出其合计可表示。

## Decisions

1. 复用原 `transition` 的候选 snapshot 和 `OverCommitted`；两项 checked aggregate 先成立，再比较原 ceiling，最后一次发布账本和 region state。未知或不可表示的合计不能饱和、截断或 panic 后当作额度拒绝。
2. 不以限制 ceiling、调小机器预算或构建模式差异掩盖该边界；不增加并行计费表、状态、owner、public Result getter 或兼容分支。现有只读观察器能否保留 `expect` 以已提交状态不变量为依据。
3. 覆盖 Preserve 分账与 resident/cache 分账的两个边界，以及可接受边界与普通单分账拒绝。失败必须保留原 region state、ledger 全部计数与既有 pending token；增长 frontier 只能由原成功 materialization commit 推进。
4. 此项只修正现有纯机制的数值合同。生产 MM 的计费 journal 与该模型的统一/接线必须另作范围决策，不把本项改成普通内存服务或 kernel/HS 新策略。

## Validation

修复后运行 `scriptos-system-services` 的 17 个 `mm_core::tests`（14 个既有测试与 3 个新边界测试），以及 kernel host 栈增长闭环，均通过。新测试把原来触发 panic 的 Preserve aggregate 与 resident aggregate 变成 `OverCommitted` 且账本、region 保持原值，并覆盖整页可表示上界内的成功转换。没有用 `catch_unwind` 作为生产处理。

命令、结果与边界见本 change 的 [验证记录](evidence/results.md)。限定 host 测试不代签实际 backing、真实 MM IPC、hart fence、启动或 C5 登录/shell。
