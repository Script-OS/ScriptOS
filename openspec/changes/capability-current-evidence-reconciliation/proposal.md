# Capability 当前证据同步

## Why

[IPC 正文 AUTH-1](../../../docs/architecture/kernel/ipc.md)仍把 Buffer production object 输入、D90 引用回收和 Native VU 接线写成当前缺失；同章随后又描述 `ObjectAuthority::install_live`、真实 D90 `close_all` 和正式 trap 接入。当前 C4 对实际 SYSTEM roots、MM-backed 数据面、provider 退出与整代 D90/D130 已有真实验收。这些没有日期的现在时混入第一机制切片说明，会把历史限制当成下一阶段仍需从零补建的 authority。

`GrantCeiling` 本身仍不是完整 D70 Grant；通用用户授权、DataGrant 与 AUTH-1 全部后置验收并未由 C4 证明。修正当前证据不能把它们标为完成。

同章 §2.16.3 机制切片结尾仍无日期地称 production composite arena、BootGeneration 的 immutable operation-policy registry 和 provider-death IPC receipt 缺失，并把正式 trap/首个 typed operation 接入写为未来条件。IPC 生命周期逐项审计确认，当前受限正式路径已组合现有 Endpoint/Invocation/Reply arenas，按当前代 registry 校验操作，并由原 D90 消费 exact provider receipt；这些事实与完整通用 delegation/provenance 的剩余目标须分开。同因旧现在时纳入本项，不另立重复 change。

## What Changes

立项限定文档修正：为 AUTH-1、meta dispatcher 与 §2.16.3 composite IPC 的第一机制切片限制标明历史范围，并引用当前受限正式对象/释放路由和 C4 验收。明确“generic meta helper 只处理 meta operation”“legacy create 的空表”“generic Blocking helper 的 host 机制”和“受限 formal runtime 已运行”分别是哪一条路径，保留当前真正未完成的门。

已按审计完成权威正文的当前证据同步；实现、授权、deadline、委托与 revocation 语义未修改。此项不重开 C4，也不开 C5 apply。实施核对见[当前证据](evidence/20261005-current-evidence.md)。

## Capabilities

`skip_specs: true`；同步既有事实和证据，不新增机制或重复规格权威。

## Impact

已修改 `docs/architecture/kernel/ipc.md` AUTH-1 的 object/production/退出状态段、generic meta dispatcher 的证据段，以及 §2.16.3 机制切片结尾的 composite/registry/receipt 与正式接入状态。带日期的历史 checkpoint 保留，AUTH-1/IPC-1 长期状态不凭 host test 数量勾选。证据见[授权链审计](../poc-to-target-cutover/reviews/20261003-capability-authority.md)与[IPC 生命周期审计](../poc-to-target-cutover/reviews/20261003-ipc-lifecycle.md)。Wait/Native 其它已立项文档问题仍由原 change 持有。
