# 保留 DTB 拓扑身份并接纳所有 IRQ-bearing 节点

## Why

审计 I08/I09/I14 确认 P2：finalize_node 将 ResourceKind::Empty 直接跳过，classify 又没有把 interrupt 属性纳入 resource-bearing 条件。因此 unknown compatible、无 reg 的 IRQ 节点连 node/interrupt 都不保留，也不会进入 phandle 校验。相同 early return 还丢弃根和 cpus 等拓扑记录，子资源 parent ID 无对应 node。

有效/未知 parent 的 IRQ-only fixtures 均 parse Ok 且 interrupts=0；补 reg 后，有效 counterpart 保留 interrupt，未知 parent 则 UnknownInterruptParent。合法最小树有两个悬空 parent 记录，真实 QEMU DTB 有18个。D121 明确要求纯拓扑 identity/解析关系保留，以及 interrupt-bearing 节点不能消失。

原始缺口证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-platform-inventory.md)与其冻结输入/原始观察；修复及验证见[实施证据](evidence.md)。此项已实施。

## What Changes

原唯一 inventory 保留 bounded topology identity/parent closure；以全部已声明资源事实决定 resource-bearing，并使 IRQ-only 未知节点显式 Unsupported 或结构化拒绝。禁止用 Empty/纯拓扑跳过其 IRQ 与引用检查。

## Capabilities

`skip_specs: true`。恢复已确认 D121 及现有 parser 的语义，不发明新的平台机制。

## Impact

限定原 parser/inventory 和必要消费者契约；不新增 crate、资源服务、第二清单或固定扫描路径。
