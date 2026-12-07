//! Workspace 邮箱。每次调用收发一个完整二进制帧。

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub use sos_services::syscall::{ws_recv, ws_send};

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
mod wasm {
    use shared::{error_from_code, Error, WS_FRAME_MAX};

    #[link(wasm_import_module = "env")]
    extern "C" {
        #[link_name = "ws_send"]
        fn send(dst: u32, data: *const u8, len: usize) -> i32;
        #[link_name = "ws_recv"]
        fn recv(out: *mut u8) -> i32;
    }

    #[inline]
    pub fn ws_send(dst: u8, data: &[u8]) -> Result<(), Error> {
        let result = unsafe { send(u32::from(dst), data.as_ptr(), data.len()) };
        if result < 0 {
            Err(error_from_code(result.unsigned_abs() as usize))
        } else {
            Ok(())
        }
    }

    #[inline]
    pub fn ws_recv(out: &mut [u8; WS_FRAME_MAX]) -> Result<(u8, usize), Error> {
        let result = unsafe { recv(out.as_mut_ptr()) };
        if result < 0 {
            return Err(error_from_code(result.unsigned_abs() as usize));
        }
        Ok((result as u8, result as usize >> 8))
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
pub use wasm::{ws_recv, ws_send};

// 宿主进程不在 ScriptOS 工作区内，没有可收发的 Workspace 邮箱。
#[cfg(not(target_os = "none"))]
pub fn ws_send(_: u8, data: &[u8]) -> Result<(), shared::Error> {
    if (1..=shared::WS_FRAME_MAX).contains(&data.len()) {
        Err(shared::Error::NotFound)
    } else {
        Err(shared::Error::InvalidArg)
    }
}

#[cfg(not(target_os = "none"))]
pub fn ws_recv(_: &mut [u8; shared::WS_FRAME_MAX]) -> Result<(u8, usize), shared::Error> {
    Err(shared::Error::NotFound)
}
