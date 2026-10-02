# Capability 当前证据同步

## Why

[IPC 正文 AUTH-1](../../../docs/architecture/kernel/ipc.md)仍把 Buffer production object 输入、D90 引用回收和 Native VU 接线写成当前缺失；同章随后又描述 `ObjectAuthority::install_live`、真实 D90 `close_all` 和正式 trap 接入。当前 C4 对实际 SYSTEM roots、MM-backed 数据面、provider 退出与整代 D90/D130 已有真实验收。这些没有日期的现在时混入第一机制切片说明，会把历史限制当成下一阶段仍需从零补建的 authority。

`GrantCeiling` 本身仍不是完整 D70 Grant；通用用户授权、DataGrant 与 AUTH-1 全部后置验收并未由 C4 证明。修正当前证据不能把它们标为完成。

## What Changes

立项限定文档修正：为 AUTH-1 与 meta dispatcher 的第一机制切片限制标明历史范围，并引用当前受限正式对象/释放路由和 C4 验收。明确“generic meta helper 只处理 meta operation”“legacy create 的空表”和“受限 formal runtime 已运行”分别是哪一条路径，保留当前真正未完成的门。

当前仅交付提案与审计；权威正文和实现未修改。此项不重开 C4、不开 C5 apply，不修改授权、deadline、委托或 revocation 语义。

## Capabilities

`skip_specs: true`；同步既有事实和证据，不新增机制或重复规格权威。

## Impact

拟修改 `docs/architecture/kernel/ipc.md` AUTH-1 的 object/production/退出状态段和 generic meta dispatcher 的证据段。实施计划中已经明确带日期的历史 checkpoint 保留，AUTH-1 长期状态不凭 host test 数量勾选。证据见[本轮逐项审计](../poc-to-target-cutover/reviews/20261003-capability-authority.md)。Wait/Native 其它已立项文档问题仍由原 change 持有。
