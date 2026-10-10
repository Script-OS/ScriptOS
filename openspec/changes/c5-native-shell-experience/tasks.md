# Tasks: 普通shell与公开命令

> 当前窗口只完成设计交接；以下勾选不代表wire、代码、资源预算、guest或M1完成。未来实施步骤在[implementation-plan.md](implementation-plan.md)，领取前投影当前切片并检查umbrella phase。不得因本文件设计清单已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐3个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. G1交接顺序

- [x] 2.1 修正原G1与D4/F3的领取/验收顺序环：C4/F1/F2/E2/E3机制接口及D3 admission出口具备后，G1最小原shell consumer与D4/F3同批实现，由同一真实shell联合验收。原三份slice表和总handoff同源明确各自全部门保持；只关闭文档交接缺陷，不代表G1、D4或F3真实实现/联验完成。见[独立文档证据](evidence/20261010-g1-handoff-cycle.md)。
