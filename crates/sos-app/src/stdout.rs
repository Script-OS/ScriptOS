//! 标准输出捕获状态查询：判断当前输出是否正被管道或重定向捕获。

/// 返回当前进程的标准输出是否正被 Shell 管道/重定向捕获。
///
/// - `riscv64` 原生应用：读取启动页 `startup::NATIVE_VA + stdout::STARTUP_FLAGS_OFF` 的 `CAPTURE` 标志位；
/// - `wasm32` / 宿主构建：固定返回 `false`。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
pub fn is_stdout_captured() -> bool {
    use shared::{startup, stdout};
    let flags = unsafe {
        core::ptr::read((startup::NATIVE_VA + stdout::STARTUP_FLAGS_OFF) as *const u32)
    };
    flags & stdout::CAPTURE != 0
}

/// 宿主与 WASM 构建返回 `false`。
#[cfg(not(all(target_arch = "riscv64", target_os = "none")))]
#[inline]
pub fn is_stdout_captured() -> bool {
    false
}
