//! `shared` —— 跨 crate 公共契约（syscall ABI、错误语义）。
//!
//! 占位 crate：Task A 仅初始化 workspace 骨架，本 crate **不定义**任何公共 API。
//! 契约 owner 是 Task C（`sos-kernel`），内容与维护由 Task C 负责，
//! 其他任务需要改契约时必须停止并反馈，见 `docs/PLAN.md` §1。
