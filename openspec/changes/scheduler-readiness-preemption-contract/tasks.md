## 1. 文档同步（已完成，2026-10-04）

- [x] 1.1 对照现行源码、plan §389 与周边正文，固定四类选择的适用边和完整候选集合；保留长期调度目标。
- [x] 1.2 同步 §2.21.2 当前切片，明确受限 readiness preemption 例外，不改实现或长期公平性合同。
- [x] 1.3 限定核对 §2.21.8/WAIT-1 的抢占状态文字，与既有 wait 同步项分工；区分事件抢占和 timer/CPU quota 抢占。
- [x] 1.3a 同步 faults-and-interrupts §2.24.7.1 的 active external 调度段，消费同一批内选择规则，保留异步 frame/terminal-only 约束，不重选策略。
- [x] 1.4 检查 OpenSpec/链接、历史 checkpoint 和证据边界；确认 Rust/ABI/预算/启动工件、phase 和 C5 apply 未改。
