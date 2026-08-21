//! SYSTEM 边界的 POC 占位。当前类型仍只表达“普通用户不能构造 SYSTEM”；
//! 目标架构已由 docs/decisions/index.md D68/D77 取代 D12，允许 immutable
//! generation 启动受信任的运行期 SYSTEM 服务，但不允许用户进入或替换该控制域。
//!
//! B2 只做**类型级不可构造 + 场景 DENIED 诊断**：
//! `SystemGate` 的唯一字段是无人居住类型 `Infallible`，任何代码路径
//! （包括本 crate 内部）都无法构造出实例——不存在「打印 DENIED 但实际有
//! 进入路径」的可能。`acquire_system()` 是唯一的获取入口，恒返回 Err。

use crate::console::putstr;

/// SYSTEM 获取被拒绝（D12：正常运行无 SYSTEM 路径）。
#[derive(Debug)]
pub struct SystemDenied;

/// SYSTEM gate：类型级不可构造（Infallible 字段 ⇒ 无居民）。
pub struct SystemGate {
    _never: core::convert::Infallible,
}

/// 请求进入 SYSTEM：永远拒绝。开机路径（boot-only）在 Task C/D 之前不存在，
/// 本函数即 B2 的全部 SYSTEM 边界语义。
pub fn acquire_system() -> Result<SystemGate, SystemDenied> {
    putstr("[hivebase] SYSTEM entry: DENIED (boot-only, D12)\n");
    Err(SystemDenied)
}
