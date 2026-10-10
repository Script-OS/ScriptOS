# Tasks: 正式runtime切换与M1复验

> 本change包含设计交接及有限的原启动回滚修复；勾选仅代表对应项写明的范围与证据。完整正式runtime切换、Guest、C7与M1仍开放。后续实施步骤在[implementation-plan.md](implementation-plan.md)，领取前投影当前切片并检查umbrella phase。不得因设计清单或有限修复已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐3个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. 原启动回滚的独立修复前置

- [x] 2.1 修复原materializer对AuditStream producer/BootStaged回滚的typed preflight：`preflight_complete_initial_handle_cleanup`沿同一原InvocationArena核Minted/Prepared stream；保留Active/stale拒绝、整图preflight-before-mutation、逆序producer return与原BootObjectRouter release。真实authenticated synthetic M1-local Host fixture覆盖mint后后续producer失败、全部producer prepared abort、含stream的BootStaged abort及Active/stale整图零修改；三个正向用例继续原published-page rollback。Host2377/0/8、同649源Native67原20calls/17binaries、Native13及两侧kernel53/HS13原门通过，独立v216接受有限修复；原cache读完后清理2.69GB，667原保留文件pre/post完整不变，见[实施证据](evidence/20261011-audit-stream-rollback.md)与[登记](../poc-to-target-cutover/reviews/20261011-boot-audit-stream-rollback.md)。不改ABI/profile/预算或另加owner registry，不混入C5 task2.1u的LA/permit机制；正常SYSTEM9成功证据继续有效，生产Guest失败路径和完整C7/F1/F2/M1仍开放。
