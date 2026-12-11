/// 返回当前进程绑定的内核流式标准输入管道 ID（`0` 表示未使用内核管道）。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[inline]
pub fn stdin_pipe_id() -> u32 {
    use shared::startup;
    unsafe { core::ptr::read((startup::NATIVE_VA + startup::STDIN_PIPE_OFF) as *const u32) }
}

/// 返回本次启动是否附带显式标准输入重定向或管道（即使输入长度为零字节）。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn stdin_is_present() -> bool {
    use shared::{startup, stdin, stdout};
    if stdin_pipe_id() != 0 {
        return true;
    }
    unsafe {
        let flags = core::ptr::read((startup::NATIVE_VA + stdout::STARTUP_FLAGS_OFF) as *const u32);
        let len = core::ptr::read((startup::NATIVE_VA + stdin::STARTUP_LEN_OFF) as *const u32);
        (flags & stdin::PRESENT) != 0 || len != 0
    }
}

#[cfg(not(target_os = "none"))]
pub fn stdin_is_present() -> bool {
    use std::io::IsTerminal;
    !std::io::stdin().is_terminal()
}

/// 从本次标准输入读取字节（优先走内核流式环形管道，阻塞等待直至收到数据或 EOF），
/// 返回实际写入 `out` 的数量。读到结尾或缓冲区为空时返回零。
#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn read(out: &mut [u8]) -> usize {
    use shared::{startup, stdin};
    if out.is_empty() {
        return 0;
    }
    let pipe_id = stdin_pipe_id();
    if pipe_id != 0 {
        let (err, count) = sos_services::syscall::pipe_read(pipe_id as usize, out);
        return if err == shared::Error::Success {
            count
        } else {
            0
        };
    }
    // 原生应用单线程运行，PM 在启动前写入长度并映射只读输入页。
    static mut POSITION: usize = 0;
    unsafe {
        let len = *((startup::NATIVE_VA + stdin::STARTUP_LEN_OFF) as *const u32) as usize;
        let count = out.len().min(len - POSITION);
        if count != 0 {
            core::ptr::copy_nonoverlapping(
                (stdin::NATIVE_VA + POSITION) as *const u8,
                out.as_mut_ptr(),
                count,
            );
            POSITION += count;
        }
        count
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
pub fn read(out: &mut [u8]) -> usize {
    #[link(wasm_import_module = "env")]
    extern "C" {
        #[link_name = "read"]
        fn read_input(dst: *mut u8, len: usize) -> usize;
    }
    unsafe { read_input(out.as_mut_ptr(), out.len()) }
}

#[cfg(not(target_os = "none"))]
pub fn read(out: &mut [u8]) -> usize {
    use std::io::Read;
    std::io::stdin().lock().read(out).expect("stdin")
}
