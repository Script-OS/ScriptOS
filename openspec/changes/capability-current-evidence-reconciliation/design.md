## Context

当前 authority 仍按 shared wire、security 纯规则、kernel HandleTable/object arenas、lifecycle/可信 CallContext 分层。`HandleTableSnapshotId`、`InitialGrantDigest` 和 `InvocationGrantDigest` 是证据，不代替当前 slot/right/revocation 检查；本项不把实现或测试反向定义为目标架构。

## Goals / Non-Goals

让读者能区分第一机制切片、legacy 路径、受限正式 runtime 与完整目标。只同步无日期的过期现在时，不调整安全语义、ABI、quota、支持集、C5 身份设计、通用 File/VFS 或跨 workspace grant。

## Decisions

1. 将“尚未接入 production object authority/没有实体输入”“D114/C3 尚不能铸造 Native 进程”等第一切片限制保留为明确历史，当前事实引用 `ObjectAuthority` 的 Buffer/Device 路由、IPC Endpoint/Invocation/Reply 路由、真实正式对象创建/关闭路径与 C4 出口输入。
2. 明确 `dispatch_cap_invoke` 是 generic meta mechanism helper，其非 meta 返回 UnsupportedOperation 仍成立；不能因此写成当前 formal IPC dispatcher 整体没有 operation consumer。legacy `create_process` 只产生空表的事实仍限于 legacy 路径，不能与 StartCommit/D90 的正式路径混为一谈。
3. `GrantCeiling` 的 rights/deadline/budget/depth/revocation 纯收窄规则保持；execution subject 来自 sealed lifecycle，dispatch context 来自当前 HandleTable 与 endpoint/parent authority。已有 CallContext/provenance 不等于所有 D70 授权政策完成；用户/DataGrant、普通应用、跨边界和多 hart 证据继续按原任务推进。
4. grant 截止 tick 当刻允许使用与 operation 到期使用 `now >= deadline` 的分层保持原文，不把两个不同期限改成统一比较符；Close 的 local release 不读取期限或使用授权，保留 typed terminal 特例。
5. 同步 §2.16.3 机制切片结尾的受限 composite IPC 状态：正式 Receive 使用现有 arenas 的有界 prepare/revalidate/commit、当前代 BootGeneration registry 提供已安装操作政策，D90 只消费 IPC authority 在资源闭包后出具的 exact provider receipt。引用受限 SYSTEM 路由与原 C3/C4 验收，不据此宣称完整通用 registry、Send/delegation 的全部正式支持或 ordinary 应用已运行。旧逐项 Receive 与 Blocking helper 的 host 路径保留其范围，不能替代正式批次事务或实际 trap 证据。

## Risks / Trade-offs

现有 host fixture 的 File/Directory ObjectRef 由 FakeObjects 支撑，不证明 production File arena/VFS 已实现；D90 无失败 hook 与实际 guest 资源关闭须分别引用原验收。本轮新增 Borrow scope 场景只补 mechanism 证据，不开新的生产测试入口。文档修正时不做全仓“未完成”替换，也不替换有日期旧报告。
