# 启动 descriptor 的 OwnCall 边界

## Why

[Native ABI v9.1 §4.2](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md)规定 InvocationDescriptor 的 DELEGATED/context 只用于 InvokeStart；普通 OwnCall 必须 flags=0、context words=0。[D84](../../../docs/decisions/D066-ipc-and-original-design.md)要求调用来源由实际 kernel context 盖章，[D113](../../../docs/decisions/D113-startcommit-wire.md)要求启动沿原 scoped authority/permit 事务。

固定提交 `0dff401fa68cc0e6ddda9673c0fa545320ebfbbf` 的 StartPrepare、StartStageHandles 读取共享 descriptor 后，未检查 `delegation_parent`。共享 parser 合法保留该字段供 InvokeStart 使用；两个启动 consumer 却会静默忽略它。独立 host 观察只把原 end-to-end fixture 的两个 descriptor header 改成 DELEGATED，并填写从未安装的 Reply raw，原 Prepare、Stage、Commit 仍成功并进入 Live。证据见[审计报告](../poc-to-target-cutover/reviews/20261006-f1-process-self-precommit-review.md)。这是一项 P2 输入合同缺陷，尚未证明真实 VU 可达、身份改变或越权。

## What Changes

在原启动 descriptor consumer 的首个 mutation 前拒绝委托上下文，保留合法 OwnCall、原失败回收和 InvokeStart 的合法委托能力。实施时核对当前唯一 ABI，以及同时在建的 target-self operation；该 operation 的输入合同应自行明确 OwnCall，既有两个 consumer 的修正独立交付。

## Capabilities

`skip_specs: true`；修复既有规范的机械拒绝门，不新增 schema、operation、Reply/CallContext owner 或兼容分支。不因修复已禁止的输入另升 ABI；当前 ProcessSelf 新 operation 的 ABI 12 hard cut 属于原 F1 task 4.1。

## Impact

允许修改 `crates/sos-kernel/src/lifecycle.rs` 的两个原启动路由及定向测试；只有消除重复且维持 parser 职责需要时才调整 capability helper。共享 parser 仍须保留合法 context，不能全局禁止 InvokeStart 的 DELEGATED。不调整权威 scope、身份、预算上限、EntryContract、Assembly、Namespace、MM Prepared 或 formal runtime consumer；不把这项修正当登录、shell、`/app`、`/deps` 的验收。
