## Why

Native anonymous-memory client 在收到 canonical provider `Pending` 后关闭原 Invocation，直接重新进入 Clock/Start。MM 的即时回复可以让调用者与 MM 持续互相唤醒，重试没有显式让其他 Ready 线程获得运行机会。

原 Native57 的同盘诊断确认 Package 的同一 Reserve 请求收到 Pending，25 次 MM Prepare 执行到了原 ELF 的 fault-key-unarmed 分支。该事实不证明 Entropy 未安装 key 的深层原因，也不证明 Yield 足以恢复启动。

## What Changes

仅 explicit provider Pending 进入原 Invocation 的 ClosePending；成功关闭后，用独立一次 poll 执行既有 CurrentExecution Yield，再进入原 Clock。保留原请求、high-water、query guard、outer deadline、错误与不确定结果语义。原业务轮询上限不变。

本有限 change 验收客户端状态机与 RV64 编译。C5 Assembly 2.1h 的新签名输入、首次启动、同盘重启和实际 NoChange 仍在该原任务验收。DegradedNoEntropy 本地内存契约冲突独立记录和处理。

## Capabilities

`skip_specs: true`。复用已有 Native ABI Yield 与 MM Pending，不改变 wire 或 authority；权威入口为 kernel 调度章节、Native ABI 接口索引及现有 MM 请求协议。

## Impact

仅 `crates/runtime-native/src/memory.rs` 与其测试。没有新公共对象、heap allocation、sleep/deadline 或熵策略。
