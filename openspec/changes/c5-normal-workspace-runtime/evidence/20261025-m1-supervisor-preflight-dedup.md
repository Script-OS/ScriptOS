# 同一 VM 预检内的 supervisor 子树重复检查

gen217 Guest 的公开 PC 曾位于 `BootstrapSupervisorBranchSeal::verify_live -> supervisor_branch_digest`。此项单独处理同一只读预检内的重复工作，不改变 bootstrap seal、摘要内容或 drift 拒绝语义。

- ASID 切换先验证一次共享 backing，再核 old/target 两根复制的 exact L2 entry；此前两根各自又重复验证同一 backing。
- formal supervisor range 保留 root entry 检查，由原 `seal.verify_range` 完成一次 live digest 和逐页权限检查；此前调用它前又验证了一次相同 digest。
- 原完整 `verify_root_supervisor_branch` 仍组合 live digest 与 root entry，供其余原调用路径使用。没有增加 cache、epoch、owner 或 runtime 状态。

原14项 `supervisor` 用例通过，覆盖摘要固定 preimage、范围拒绝、一次性 adoption、old→idle drift、ASID/leaf 变更前 drift、detach prepare/commit drift、共享范围与 D130 退役。日志：`/tmp/scriptos-m1-supervisor-preflight-dedup.log`。

gen218 完整 producer 57 calls、源码输入稳定、原13根 Native 栈门通过，产物 `/tmp/scriptos-m1-d3-gen218-output`。真实 Guest 再次越过 Audit WaitMany、ProbeReady、Session 与恢复读取，已确认实际 Package ELF。后续正在采其 Ready/Clock/Endpoint Wait 回执；不以本次去重替代整个 M1 验收。
