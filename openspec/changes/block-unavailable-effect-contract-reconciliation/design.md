## Context

RawStore 唯一 commit executor 在首笔 Write 的 `Cancelled`/`Unavailable` 上恢复 plan owner，其合法性依赖 provider 对设备效果的保证。共享 Block adapter 只维护 exact request/buffer 关联；效果阶段由实际 queue/driver 持有，adapter 的错误分类不能独立签发零效果证明。

## Goals / Non-Goals

统一现有状态含义，使未来 driver 和 consumer 可以从相同合同判断何时恢复、何时终止。不给文档推论补造 authority，不改 provider 编码、不实现新的 I/O 或错误通道，不把本项扩大成 Buffer/D90、DMA 屏障或 RawStore 回收项目。

## Decisions

1. 以 Device 已有 Staged/Dispatched 效果分界和 RawStore 已有“provider 明确保证未发布效果”前提共同约束措辞；不能把一次完成后的观察失败当作设备效果未发生的证据。
2. 未发布 Write 的确切撤回可以保持 `Unavailable`；已发布 Write 的不确定效果不能用该状态授予原 owner 恢复。Read 失败是否阻止向 caller copy 与磁盘 Write 效果是不同事实。Flush 的非 Success 沿现有 fatal 规则，不授予恢复。
3. 当前后置复核分支的有效 Reply 可达性保持待证。文档必须区分规范要求、源码分支和真实运行证据，不把固定 binding 或 deadline 仲裁的静态阅读升级成完整不可达证明。
4. 原 `QueueExhausted` 只重试同 request/deadline；transport、malformed、cleanup、DeviceError/CompletionUnknown 和已有 Write 后的失败仍终止。不能以新状态或第二份 writer 绕开既有 owner。

## Validation

核对两段权威正文、Block execute、adapter revalidation、Buffer Published binding、Invocation Reply 仲裁和 RawStore executor，检查 operation/phase 的措辞闭合。运行 OpenSpec strict 与链接/diff 检查。本项无需新增模拟测试；既有 7 项执行器宿主观察作为分类证据，不能代替真实 IPC、设备或掉电验收。
