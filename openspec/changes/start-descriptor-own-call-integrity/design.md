## Context

Target invariant：InvocationDescriptor 是共享字节结构；允许某个结构字段存在，不代表每个 operation 都接受其语义。DELEGATED/context 仅由 InvokeStart 通过真实 Reply/Invocation owner 认证，启动请求是持有 exact LaunchAuthority/StartPermit 的 OwnCall。

Current implementation evidence：固定 0dff 下生产 parser 的五处 consumer 中，InvokeStart 消费 context，Reply result 与 MM exact result 明确拒绝 context；StartPrepare 与 StartStageHandles 未读取它。共享 header 只验证 Reply raw 的类型/编码，不证明该 raw 在当前本地表存在。1 项隔离 host 观察已确认两个启动路由会忽略一个不存在的 context，正常完成原启动事务。

Migration debt：ABI 12 target-self common 来源已在 `4662704f` 沿原 F1 4.1 局部交付，新增 operation 独立在 mutation 前拒绝 delegated context；正式 assembler/普通应用 consumer 仍未接线，不能把 host launch router 的成功解释成 guest 可达。此 change 只修已存在的两个 consumer，不扩展其 runtime 接线。

## Goals / Non-Goals

在原 effect-free descriptor 校验阶段将非 OwnCall 请求返回 `InvalidDescriptor`，使失败保留调用前的 HandleTable、AddressSpace、permit/coordinator 与 authority 计账。合法 OwnCall 保留原行为；有效与无效 Reply context 在这些 operation 中都应拒绝。

不解析或消费启动请求携带的 Reply，不借用 parent identity，不增加第二套 CallContext、descriptor 或启动状态。不改变普通 IPC 的委托语义，不重构 lifecycle 大文件，不开放正式消费者。

## Decisions

1. 原共享 parser 继续检查 byte shape、exact ABI、Buffer grant，并保留 optional parent；operation owner 在调用 `start_prepare`/`start_stage_handles` 之前 SHALL 拒绝 `delegation_parent().is_some()`。flags=0/context非零已由共享 header 拒绝，不重复造编码规则。
2. 校验只能在首个 owner mutation 前执行。StartPrepare 拒绝不得 Move AddressSpace、消耗 draft、安装观察句柄或创建 Prepared；Stage 拒绝不得改变先前成功 staging、source raw/generation、coordinator pin、Delegate references 或 staged budget，也不触发 terminal abort。
3. flags=0/context=0 的控制输入继续沿原事务；InvokeStart 的真实 delegated parent 校验、Reply/MM result 的显式拒绝继续由原 owner 持有。Restrict/Duplicate 使用自己的 GrantRestriction codec，不套用 InvocationDescriptor 规则。
4. 当前 target-self 新 operation 在原 F1 合同中独立固定 OwnCall 输入并验收；若实施时仍未落实，须明确记录原 task 的依赖。禁止为了关闭此 change 把其 Assembly/Namespace/MM Prepared/runtime 未完成范围合并进来。

## Risks / Trade-offs

纯 shape parser 无法证明 operation 授权；全局拒绝 DELEGATED 会破坏合法 IPC，解析 parent 则会误造启动委托语义。两个启动路由均须覆盖，不能只在 runtime wrapper 限制，而留 direct kernel route 接受。现状观察断言错误输入成功，实施回归必须反转为拒绝并验证状态不变；不能原样合入作成功测试。

## Validation

固定 source 与唯一 ABI，分别经真实 descriptor reader/launch router 覆盖两个 operation：OwnCall 成功控制；DELEGATED 指向不存在、stale、以及真实本地 Reply 的拒绝；已有 staging 后的拒绝保持全部原状态。保留正常 Commit/Abort/Close/D90 回归和 InvokeStart delegated 控制。执行适用 host 与实际 kernel binary cross gate，记录命令、输入、exit、失败尝试和专属 Cargo 清理。strict 与引用检查通过后回填审计和原 LIFE-1 证据，不改变 C5/C7 状态。
