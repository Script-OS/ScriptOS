//! 本次启动的参数与导出环境。两个接口返回的字节归本次应用实例所有。

#[cfg(target_os = "none")]
use shared::startup::{self, ARGV_SIZE, SIZE};

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
fn snapshot() -> &'static [u8; SIZE] {
    // PM 在启动进程前初始化这张页，应用仅有读权限，映射保持到进程退出。
    unsafe { &*(startup::NATIVE_VA as *const [u8; SIZE]) }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
fn snapshot() -> &'static [u8; SIZE] {
    #[link(wasm_import_module = "env")]
    extern "C" {
        #[link_name = "startup"]
        fn copy_startup(dst: *mut u8);
    }
    static mut PAGE: [u8; SIZE] = [0; SIZE];
    static mut LOADED: bool = false;
    // 一个解释器实例只有一个执行线程。宿主在 import 返回前拷完，之后只读。
    unsafe {
        if !LOADED {
            copy_startup((&raw mut PAGE).cast::<u8>());
            LOADED = true;
        }
        &*(&raw const PAGE)
    }
}

/// 按零起始序号读取实参，序号 0 对应命令名之后的第一个词。
#[cfg(target_os = "none")]
#[inline]
pub fn arg(index: usize) -> Option<&'static [u8]> {
    startup::arg(snapshot(), index)
}

/// 读取导出变量。缺失返回 None，显式空值返回空切片。
#[cfg(target_os = "none")]
#[inline]
pub fn var(name: &[u8]) -> Option<&'static [u8]> {
    startup::env_get(&snapshot()[ARGV_SIZE..], name)
}

#[cfg(not(target_os = "none"))]
mod host {
    use std::{env, ffi::OsString, sync::OnceLock, vec::Vec};

    struct Context {
        arguments: Vec<OsString>,
        environment: Vec<(OsString, OsString)>,
    }

    fn snapshot() -> &'static Context {
        static CONTEXT: OnceLock<Context> = OnceLock::new();
        CONTEXT.get_or_init(|| Context {
            arguments: env::args_os().skip(1).collect(),
            environment: env::vars_os().collect(),
        })
    }

    pub fn arg(index: usize) -> Option<&'static [u8]> {
        Some(snapshot().arguments.get(index)?.as_encoded_bytes())
    }

    pub fn var(name: &[u8]) -> Option<&'static [u8]> {
        let (_, value) = snapshot()
            .environment
            .iter()
            .find(|(k, _)| k.as_encoded_bytes() == name)?;
        Some(value.as_encoded_bytes())
    }
}

#[cfg(not(target_os = "none"))]
pub use host::{arg, var};
