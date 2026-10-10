# Evidence

当前判定：2026-10-03 C4 phase exit 已达，C5 仅进入待裁决设计门。完整输入与层级见 [出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。下文初始同步保留 2026-10-02 的证据边界。

本 change 只同步当前执行状态与证据边界。正式签名链 `formal-abi-attempt4` 为 RC=0；`qemu-capacity-new` 和同盘 `qemu-capacity-restart` 的 post-commit 验收均通过。新盘原 mount 已观测 Open gen19 → RecoverOpen gen20 → preparation Head seq22，并验证 Identity empty recovery。

同盘重启后，raw-ready 与 assembler-ready 两个原 mount observation 均完成。`store-capacity-restart-after-assembler/comparison.json` 对两阶段及新盘基线断言通过：preparation Head 元数据/bytes、Object root、Ref root 不变；anchor generation、session sequence、unclean recovery count 分别精确递增 1；最后事务为 RecoverOpen；Identity 仍为空。原始日志和 observation 归档于 [`c4-runtime-acceptance-evidence/evidence/20261002.tar.gz`](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c4-runtime-acceptance-evidence/evidence/20261002.tar.gz)，当前工作树对应输入位于 `target/c4-audit-20261002/`。

故障矩阵、实际满盘 commit、C4 phase exit 与 C5 apply 均未完成。本证据不把成功启动/恢复扩展解释为上述门已通过。

## 2026-10-03 联合出口

上述内容保留当时输入。最新 C4 修复、最终 clean-checkout gate、同链正常/故障与证据归档全部通过；当前结论见 [出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。完整 ELF 哈希不同仅为非加载符号元数据，三方 PT_LOAD 相同另有原始比较；不将不同 raw 输入误标为同一个镜像。C5 仅进入待裁决设计门，apply 未开。
