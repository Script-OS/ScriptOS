## Context

D131 的 codec、投影、内部等待源和公开 typed stream 分切片交付。record 文档保存了 codec 阶段的入口说明；当前 Native ABI v10.0 继承 v9.1 的 AuditStream/33，正式 Audit root 持有唯一 stream，Drain 成功 copyout 后才消费 Terminal capsule。C3/C4 已有验收，C5 持久交付仍待设计与实施。

## Goals / Non-Goals

使读者能区分当前接线、历史切片与各类证据。只修状态及证据说明，不改变 wire、校验规则、权限、容量、资源预算、Rust 代码或历史 task 完成记录；不以本轮 host 结果代签实际 RV64 copyout、fault、签名镜像或持久存储。

## Decisions

开头引用 Native ABI v10.0 的继承规则及 v9.1 AuditStream 条款，明确 v5 reserved-tag 禁止属于当时 codec 切片。末段引用原 tasks 2.7/2.8 和 C4 出口，说明 codec/只读投影、arena/source host 机制、真实 guest 交付与故障证据各自的证明范围。保留生产交付须遵守 exact current authority、typed uaccess、copyout 后消费和既有栈门的要求，不把独立 codec 测试当完整启动证明。

本轮静态复核 formal Drain/Wait 接线及已有验收引用；不重跑 host、signer 或 guest 测试。2026-10-03 原审计中记录的 host 结果和 C4 guest 结果仍分别属于其原验收，不作为本轮新验收。D131 和 boot-audit-design 中有日期的历史记录保留。AUDIT-1 全覆盖、durable checkpoint、自身投递会计和普通用户激活继续由原任务/C5 项目承担；D136/D139 的语义设计已固定不等于运行交付完成。

## Risks / Trade-offs

不得全仓替换 v5/v9.1 数字或重写带日期 checkpoint。仅根据已有证据更新当前入口，不能把此前 C4 的结果解释为无限期运行、断电恢复、普通应用审计或本轮重新通过正式启动门。
