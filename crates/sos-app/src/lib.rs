//! ScriptOS 双轨 Rust 应用的启动环境、标准流、文件访问、调度与 Workspace 邮箱。
#![no_std]

pub mod fs;
mod scheduling;
mod startup;
mod stdin;
mod workspace;
pub use startup::{arg, var};
pub use scheduling::{monotonic_ticks, yield_now, yield_wait};
pub use stdin::read;
#[cfg(any(not(target_os = "none"), target_arch = "riscv64"))]
pub use stdin::stdin_is_present;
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

/// 原生系统工具可据启动页选择前台预览或完整的捕获输出。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn stdout_is_captured() -> bool {
    use shared::{startup, stdout};
    let flags = unsafe {
        core::ptr::read((startup::NATIVE_VA + stdout::STARTUP_FLAGS_OFF) as *const u32)
    };
    flags & stdout::CAPTURE != 0
}

/// 按原顺序输出字节，调用方决定何时换行。
#[cfg(all(
    target_os = "none",
    any(target_arch = "riscv64", target_arch = "wasm32")
))]
#[inline]
pub fn write(bytes: &[u8]) {
    #[cfg(target_arch = "riscv64")]
    {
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
