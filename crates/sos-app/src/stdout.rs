//! 标准输出捕获与流式管道状态查询：判断当前输出是否正被管道或重定向捕获。

/// 返回当前进程绑定的内核流式标准输出管道 ID（`0` 表示未使用内核管道）。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
pub fn stdout_pipe_id() -> u32 {
    use shared::startup;
    unsafe { core::ptr::read((startup::NATIVE_VA + startup::STDOUT_PIPE_OFF) as *const u32) }
}

/// 返回当前进程的标准输出是否正被 Shell 管道或重定向捕获（含 16 KiB 静态捕获区与内核流式管道）。
///
/// - `riscv64` 原生应用：读取启动页 `CAPTURE` 标志位或非零 `stdout_pipe`；
/// - `wasm32` / 宿主构建：固定返回 `false`。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
pub fn is_stdout_captured() -> bool {
    use shared::{startup, stdout};
    if stdout_pipe_id() != 0 {
        return true;
    }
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
