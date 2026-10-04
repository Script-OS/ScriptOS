# C7 M1 单一正式 runtime 原子切换 — 设计

## Status

PROPOSED；现有权威继续有效。建议在对应架构/规格门关闭前不能作为生产实现授权。

## Context
权威：[D112及C7门](../poc-to-target-cutover/milestones/closed-world-cutover.md)、[实现纪律](../../dev/implementation-guidelines.md)、[M1](../../../docs/roadmap/milestones/m1.md)。
入口：C6全绿、覆盖无缺口、回滚排练通过、exact删除清单与待提交内容一致。不能以前置VERIFIED制造“先删旧才能切换”的环。

## Decisions
- 默认release只接受formal cap_invoke/wait_control/current_execution、exact machine generation、正式root/user闭包；不能同时保留legacy dispatcher或runtime selector。
- 删除旧syscall0–12、40-byte Message/PID路由、fixed映射/flat app loader、FAT executable、QEMU loader executable authority、普通VU共享cache/MMIO、raw getchar/time/workspace passthrough、W-block、临时文件pipe、guest/PM SRST、NORMAL/VERIFY场景与固定PID策略。
- 删除分散DTB解析、固定RAM/hart/virtio/capacity假设，保留唯一inventory消费链。不能仅删符号改名，实际authority/可达性必须归零。
- frozen POC由Git历史保存；旧harness在C6已有替代覆盖后删除或移出正式构建入口。不要在release保留兼容分支作为回滚方式。
- 相同切换同步README、默认run/build、provisioning/boot key输入、安装/恢复说明。签名private key不写入仓库，操作步骤引用既有安全输入接口。
- 一次可构建release观察必须原子；可以预排多commit合并，但不能留下两种权限世界混合的可交付节点。失败回退整个变更到C6锚点，修复后重排练。
- 从正式默认入口复验十二项及适用T0–T4/T6/资源矩阵；所有M1 debt为0。M1完成与长期任务VERIFIED分别回填，不在所有checkbox完成时自动archive umbrella。

## Validation
真实clean checkout构建、provision/reboot、登录应用/持久关机、故障恢复；检查最终ELF/可达路由没有legacy/scenario；debt --expect-zero对M1删除范围闭合，不豁免仍可达旧路径。若脚本含M1外项，先按既定scope明确分类，不用改baseline让失败变绿。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出K1, K2, K3的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
