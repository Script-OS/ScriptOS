## Context

README 已描述 H2 core 与 H3/H4 backing 状态机，但当前消费者段仍停留在早期接线前。当前 Package 的单 Thread 全局 allocator 与 assembler scratch 生命周期都复用原 NativeHeap/AnonymousMemory，控制区为 wired/static BSS，payload 来自 MM。既有 C4 exit 只覆盖受限根服务。

## Goals / Non-Goals

使 README 的当前事实与已存在消费者、授权和实际 host 大小一致。不得借状态同步改变实现，或宣告完整 allocator hardening/pressure、multi-Thread、普通应用和 H4 硬件回收已完成。

## Decisions

1. 在当前消费者段引用 Package 与 assembler 的实际用途和原 C4 出口；区分 legacy committed caller arena 与正式 MM-backed heap。
2. 当前 host 大小使用本轮测试输出1136/176，并注明 host 口径；保留 Page9304/Heap912，不能据此修改 guest 预算。旧 RV64 5872-byte 编译探针只保留为历史证据，不冒充本轮复验。
3. 保留未知请求、quarantine、非递归慢路径及全部剩余 H3–H6 门。Package 的 runtime-local owner/incarnation 与确定 seed 不冒充 kernel Thread identity 或 H6 安全随机种子。

## Risks / Trade-offs

局部 host fixtures 使用 fake MM/内存映射，不验证真实 TrapCall、PTE/TLB、scrub 或 D90。状态文案必须同时指出本轮 host、原 C4 验收和剩余普通用户门，避免将 consumer 存在折算成全任务 VERIFIED。
