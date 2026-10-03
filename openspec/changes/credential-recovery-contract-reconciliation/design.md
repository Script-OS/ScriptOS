## Context

C4 Credential 是无 provider Endpoint 的恢复 consumer。它从独占 domain 3 的 Head 恢复 enrollment，向本代 Identity resolver 核来源，并在两个 MM 窗口、SystemSecret state/stack 中完成有界读取。该闭包没有执行 KDF、创建首用户或签发会话。

## Goals / Non-Goals

给后续实施者唯一的现行恢复合同和准确证据边界。本项只同步文档，不改变当前语义、仿真常量或用户激活路径。

## Decisions

1. Ready 摘要域同步为 `ScriptOS Credential Recovery ReadyContract v2\0`，引用 §160 的 Ordinary control staging 绑定；v2 不传播到 record/journal/Entry/grant 字段。
2. 业务 call 和同一 Invocation 的 cleanup grace 同步现行 100,000,000,000 ticks。idle sleep 保持 1,000,000，最多4次 Pending 重试仍绑定同一请求ID/原 deadline；不改真机时间策略。
3. 当前接线说明沿 §165 和最终 C4 出口核对：五槽无 provider/Entropy client、独立 raw/Identity profiles、Credential 专用 boot/MM gate、domain 3 只读来源和实际 Entry 恢复后 Ready。StartAfter 的 Entropy 依赖不等于持有 RandomFill handle。
4. 描述符仅含公开控制元数据，复用无 outstanding 的 Ordinary Identity 页；Snapshot 返回后立即擦整页再 Start。响应只有 Take/Close 与原 terminal 归还证明完成后才读取/擦除；未知 custody 不为擦除而触页。分类回收和本地 zeroize 分开陈述。
5. 原 C4 空库/根死亡证据保持其范围，不能代签 guest 非空 verifier、KDF、尝试限速、账户登录或 session/admission。保留 SystemSecret 状态/栈、中转数据与 D90 端到端要求；不把当前不承诺的磁盘离线保密或 anti-rollback 写成已实现。
6. 仅改 Credential 的明确当前段，不改历史 checkpoint、不删除真实 C5 剩余门；与 Identity 文档项按架构小节分工。

## Risks / Trade-offs

host scripted TrapCall 和 synthetic ELF 只能证明其局部规则。boot/MM/raw 专项在本次为源码核对，没有把其测试声明计入34项执行；需外部 formal ELF 的测试保持 ignored。文档同步必须保留这一分层。
