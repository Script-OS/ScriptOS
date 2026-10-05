# Tasks: 普通SYSTEM与用户Native启动

> 当前窗口只完成设计交接；以下勾选不代表wire、代码、资源预算、guest或M1完成。未来实施步骤在[implementation-plan.md](implementation-plan.md)，领取前投影当前切片并检查umbrella phase。不得因本文件设计清单已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐5个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. F1 implementation prerequisites

- [ ] 2.1 与 BP1 共用一个可持久重建的 exact ordinary target 引用合同：从已批准的不可变 Assembly 和 checked deployment 导出，不把 PackageManifest Entry、host 组合 instance 序号或名称当作独立启动权；覆盖普通 SYSTEM 与 User 两类目标并分别认证其机器 scoped grant / admission 来源。更新 BP1 node 与 BP2 选择记录后，由实际 launch consumer 核对同一目标。当前 User-only `NativeAction` 绑定不足以代表 SYSTEM 服务，见[BP1 开放项](../c5-service-startup-blueprint/tasks.md)。
