//! ScriptOS 双轨 Rust 应用的启动环境、标准流、文件访问、调度与 Workspace 邮箱。
#![no_std]

pub mod coro;
pub mod fs;
mod scheduling;
mod startup;
mod stdin;
mod stdout;
pub mod sync;
pub mod thread;
mod workspace;
pub use startup::{arg, var};
pub use scheduling::{monotonic_ticks, yield_now, yield_wait};
pub use stdin::read;
#[cfg(any(not(target_os = "none"), target_arch = "riscv64"))]
pub use stdin::stdin_is_present;
pub use stdout::is_stdout_captured;
pub use workspace::{ws_recv, ws_send};
pub use shared::{Error as WorkspaceError, WS_FRAME_MAX};

/// 将 `write!` 和 `writeln!` 的格式化文本发送到应用标准输出。
pub struct Stdout;

impl core::fmt::Write for Stdout {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        write(text.as_bytes());
        Ok(())
    }
}

#[doc(hidden)]
pub trait ExitStatus {
    fn code(self) -> u32;
}

impl ExitStatus for () {
    fn code(self) -> u32 {
        0
    }
}

impl ExitStatus for u32 {
    fn code(self) -> u32 {
        self
    }
}

/// 将无参函数注册为原生 PIE 或 WASM 入口。返回 `()` 表示成功，也可返回 u32 退出码。
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[cfg(all(target_arch = "riscv64", target_os = "none"))]
        #[export_name = "_start"]
        pub extern "C" fn __sos_entry() -> ! {
            $crate::exit_with_status($crate::ExitStatus::code($main()))
        }

        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        #[export_name = "run"]
        pub extern "C" fn __sos_entry() -> u32 {
            $crate::ExitStatus::code($main())
        }
    };
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[doc(hidden)]
pub use sos_services::syscall::process_exit_with_status as exit_with_status;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
fn print_byte(byte: u8) {
    unsafe {
        core::arch::asm!(
            "ecall", in("a7") shared::SYSCALL_PRINT, in("a0") byte as usize,
            out("t1") _, options(nostack, preserves_flags),
        );
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
#[inline]
fn print_byte(byte: u8) {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn print(byte: i32);
    }
    unsafe { print(i32::from(byte)) };
}

/// 原生系统工具可据启动页选择前台预览或完整的捕获输出（[`is_stdout_captured`] 别名）。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn stdout_is_captured() -> bool {
    is_stdout_captured()
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
static STDOUT_PIPE_BROKEN: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// 查询内核流式输出管道是否已因下游关闭而断管（`Error::BrokenPipe`）。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
pub fn is_stdout_broken_pipe() -> bool {
    STDOUT_PIPE_BROKEN.load(core::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(all(target_arch = "riscv64", target_os = "none")))]
#[inline]
pub fn is_stdout_broken_pipe() -> bool {
    false
}

/// 按原顺序输出字节，调用方决定何时换行。
/// 当启动页绑定了内核流式输出管道时直接分片阻塞写入（无 16 KiB 上限，读端关闭后静默停写）。
#[cfg(all(
    target_os = "none",
    any(target_arch = "riscv64", target_arch = "wasm32")
))]
#[inline]
pub fn write(bytes: &[u8]) {
    #[cfg(target_arch = "riscv64")]
    {
        let pipe_id = crate::stdout::stdout_pipe_id();
        if pipe_id != 0 {
            if bytes.is_empty() || is_stdout_broken_pipe() {
                return;
            }
            let mut off = 0usize;
            while off < bytes.len() {
                let (err, written) =
                    sos_services::syscall::pipe_write(pipe_id as usize, &bytes[off..]);
                if err != shared::Error::Success || written == 0 {
                    if err == shared::Error::BrokenPipe {
                        STDOUT_PIPE_BROKEN.store(true, core::sync::atomic::Ordering::Relaxed);
                    }
                    break;
                }
                off += written;
            }
            return;
        }
        use shared::stdout;
        if stdout_is_captured() {
            unsafe { &mut *(stdout::NATIVE_VA as *mut stdout::Output) }.append(bytes);
            return;
        }
    }
    for &byte in bytes {
        print_byte(byte);
    }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { core::arch::asm!("unimp", options(noreturn, nostack)) }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

#[cfg(not(target_os = "none"))]
extern crate std;

/// 宿主构建把同一示例的输出写到标准输出。
#[cfg(not(target_os = "none"))]
pub fn write(bytes: &[u8]) {
    use std::io::Write;
    std::io::stdout().lock().write_all(bytes).expect("stdout");
}
