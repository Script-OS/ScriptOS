# Tasks: 正式runtime切换与M1复验

> 当前窗口只完成设计交接；以下勾选不代表wire、代码、资源预算、guest或M1完成。未来实施步骤在[implementation-plan.md](implementation-plan.md)，领取前投影当前切片并检查umbrella phase。不得因本文件设计清单已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐3个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. 原启动回滚的独立修复前置

- [ ] 2.1 修复原materializer对AuditStream producer/BootStaged回滚的typed preflight：`preflight_complete_initial_handle_cleanup`必须沿原InvocationArena核Minted/Prepared stream，不误交EndpointAuthority；保留Active/stale拒绝、整图preflight-before-mutation、逆序producer return与原BootObjectRouter release。覆盖mint后后续producer失败、全部producer prepared abort、含stream的BootStaged abort及Active/stale时全图零修改。源码审查与最小范围见[登记](../poc-to-target-cutover/reviews/20261011-boot-audit-stream-rollback.md)。不改ABI/profile/预算或另加owner registry，不混入C5 task2.1u的LA/permit机制；正常SYSTEM9成功证据继续有效，失败路径及完整M1尚未验收。
