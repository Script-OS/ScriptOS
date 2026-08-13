//! `sos-kernel` —— SoS 极简微内核（VS 模式）。
//!
//! 占位 crate：Task A 仅初始化 workspace 骨架，本 crate 暂不定义任何公共 API。
//! 职责（IPC + 调度 + 分页 + 中断）与 `shared/` 公共契约由 Task C 定义并维护，
//! 见 `docs/PLAN.md` §3。
