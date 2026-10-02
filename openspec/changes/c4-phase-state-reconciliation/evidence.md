# Evidence

本 change 只同步当前执行状态与证据边界。正式签名链 `formal-abi-attempt4` 为 RC=0；`qemu-capacity-new` 和同盘 `qemu-capacity-restart` 的 post-commit 验收均通过。新盘原 mount 已观测 Open gen19 → RecoverOpen gen20 → preparation Head seq22，并验证 Identity empty recovery。

同盘重启后，raw-ready 与 assembler-ready 两个原 mount observation 均完成。`store-capacity-restart-after-assembler/comparison.json` 对两阶段及新盘基线断言通过：preparation Head 元数据/bytes、Object root、Ref root 不变；anchor generation、session sequence、unclean recovery count 分别精确递增 1；最后事务为 RecoverOpen；Identity 仍为空。原始日志和 observation 归档于 [`c4-runtime-acceptance-evidence/evidence/20261002.tar.gz`](../c4-runtime-acceptance-evidence/evidence/20261002.tar.gz)，当前工作树对应输入位于 `target/c4-audit-20261002/`。

故障矩阵、实际满盘 commit、C4 phase exit 与 C5 apply 均未完成。本证据不把成功启动/恢复扩展解释为上述门已通过。
