//! `wasi_demo` —— 纯标准 WASI Preview 1 (`wasi_snapshot_preview1`) 来宾二进制（Phase 2.4b A4）。
//!
//! 零 `sos-app` / `env.*` 导入：仅依赖标准 `wasi_snapshot_preview1` 接口与 `_start` 入口，
//! 由 `crates/boot/run.sh` 使用 `wasm32v1-none` 编译并同时：
//! 1. 放入 `/mnt/disk/wasi_demo.wasm` 供双轨透明执行与安全沙盒验收；
//! 2. 作为可选第三方兼容包（`community/wasi-demo 1.0`）登记于 `packages.manifest`（默认不激活）。

#![cfg_attr(target_arch = "wasm32", no_std)]
#![cfg_attr(target_arch = "wasm32", no_main)]

#[cfg(target_arch = "wasm32")]
mod wasi_guest {
    use core::cell::UnsafeCell;
    use core::panic::PanicInfo;

    #[repr(C)]
    struct Iovec {
        ptr: *const u8,
        len: u32,
    }

    #[repr(C)]
    struct MutIovec {
        ptr: *mut u8,
        len: u32,
    }

    const OFLAGS_CREAT: u32 = 1 << 0;
    const OFLAGS_TRUNC: u32 = 1 << 3;
    const RIGHT_FD_READ: u64 = 1 << 1;
    const RIGHT_FD_WRITE: u64 = 1 << 6;
    const CLOCKID_MONOTONIC: u32 = 1;
    const PREOPEN_FD: u32 = 3;

    #[link(wasm_import_module = "wasi_snapshot_preview1")]
    extern "C" {
        fn args_sizes_get(argc: *mut u32, argv_buf_size: *mut u32) -> u32;
        fn args_get(argv: *mut u32, argv_buf: *mut u8) -> u32;
        fn environ_sizes_get(envc: *mut u32, env_buf_size: *mut u32) -> u32;
        fn environ_get(env: *mut u32, env_buf: *mut u8) -> u32;
        fn fd_write(fd: u32, iovs: *const Iovec, iovs_len: u32, nwritten: *mut u32) -> u32;
        fn fd_read(fd: u32, iovs: *const MutIovec, iovs_len: u32, nread: *mut u32) -> u32;
        fn fd_seek(fd: u32, offset: i64, whence: u32, newoffset: *mut u64) -> u32;
        fn fd_tell(fd: u32, offset: *mut u64) -> u32;
        fn fd_close(fd: u32) -> u32;
        fn fd_fdstat_get(fd: u32, stat: *mut u8) -> u32;
        fn fd_filestat_get(fd: u32, buf: *mut u8) -> u32;
        fn fd_prestat_get(fd: u32, buf: *mut u8) -> u32;
        fn fd_prestat_dir_name(fd: u32, path: *mut u8, path_len: u32) -> u32;
        fn path_open(
            dirfd: u32,
            dirflags: u32,
            path: *const u8,
            path_len: u32,
            oflags: u32,
            fs_rights_base: u64,
            fs_rights_inh: u64,
            fdflags: u32,
            opened_fd: *mut u32,
        ) -> u32;
        fn clock_time_get(clock_id: u32, precision: u64, time: *mut u64) -> u32;
        fn sched_yield() -> u32;
        fn proc_exit(code: u32) -> !;
    }

    struct Scratch {
        argv_ptrs: [u32; 16],
        argv_buf: [u8; 1024],
        env_ptrs: [u32; 16],
        env_buf: [u8; 1024],
        io_buf: [u8; 4096],
    }

    struct ScratchCell(UnsafeCell<Scratch>);
    unsafe impl Sync for ScratchCell {}

    static SCRATCH: ScratchCell = ScratchCell(UnsafeCell::new(Scratch {
        argv_ptrs: [0; 16],
        argv_buf: [0; 1024],
        env_ptrs: [0; 16],
        env_buf: [0; 1024],
        io_buf: [0; 4096],
    }));

    fn write_stdout(bytes: &[u8]) {
        let iov = Iovec {
            ptr: bytes.as_ptr(),
            len: bytes.len() as u32,
        };
        let mut nwritten = 0u32;
        unsafe {
            let _ = fd_write(1, &iov, 1, &mut nwritten);
        }
    }

    fn write_dec(mut n: u32) {
        let mut buf = [0u8; 10];
        let mut i = buf.len();
        loop {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        write_stdout(&buf[i..]);
    }

    fn cstr_slice(ptr: u32, base: *const u8, limit: usize) -> &'static [u8] {
        let base_addr = base as usize;
        let addr = ptr as usize;
        if addr < base_addr || addr >= base_addr + limit {
            return b"";
        }
        let max_len = (base_addr + limit) - addr;
        let p = addr as *const u8;
        let mut len = 0usize;
        while len < max_len {
            if unsafe { *p.add(len) } == 0 {
                break;
            }
            len += 1;
        }
        unsafe { core::slice::from_raw_parts(p, len) }
    }

    fn parse_u32(s: &[u8]) -> Option<u32> {
        if s.is_empty() {
            return None;
        }
        let mut acc = 0u32;
        for &b in s {
            if !(b'0'..=b'9').contains(&b) {
                return None;
            }
            acc = acc.checked_mul(10)?.checked_add((b - b'0') as u32)?;
        }
        Some(acc)
    }

    fn verify_preopen() -> Result<u32, u32> {
        let mut prestat = [0u8; 8];
        let err = unsafe { fd_prestat_get(PREOPEN_FD, prestat.as_mut_ptr()) };
        if err != 0 {
            return Err(err);
        }
        let name_len = u32::from_le_bytes([prestat[4], prestat[5], prestat[6], prestat[7]]);
        let mut name_buf = [0u8; 16];
        let cap = (name_len as usize).min(name_buf.len()).max(1);
        let err = unsafe { fd_prestat_dir_name(PREOPEN_FD, name_buf.as_mut_ptr(), cap as u32) };
        if err != 0 {
            return Err(err);
        }
        let mut stat = [0u8; 24];
        let err = unsafe { fd_fdstat_get(PREOPEN_FD, stat.as_mut_ptr()) };
        if err != 0 {
            return Err(err);
        }
        Ok(PREOPEN_FD)
    }

    fn mode_greet(name: &[u8], scratch: &mut Scratch) -> u32 {
        let mut envc = 0u32;
        let mut env_buf_size = 0u32;
        let err = unsafe { environ_sizes_get(&mut envc, &mut env_buf_size) };
        if err == 0 && (envc as usize) <= scratch.env_ptrs.len() && (env_buf_size as usize) <= scratch.env_buf.len() {
            let _ = unsafe { environ_get(scratch.env_ptrs.as_mut_ptr(), scratch.env_buf.as_mut_ptr()) };
        }
        let mut t1 = 0u64;
        let mut t2 = 0u64;
        let e1 = unsafe { clock_time_get(CLOCKID_MONOTONIC, 0, &mut t1) };
        let ey = unsafe { sched_yield() };
        let e2 = unsafe { clock_time_get(CLOCKID_MONOTONIC, 0, &mut t2) };

        write_stdout(b"wasi: hello ");
        write_stdout(name);
        if e1 == 0 && ey == 0 && e2 == 0 && t1 > 0 && t2 >= t1 {
            write_stdout(b" (clock>0)\n");
            0
        } else {
            write_stdout(b" (clock=0)\n");
            1
        }
    }

    fn mode_stdin(scratch: &mut Scratch) -> u32 {
        let mut total = 0usize;
        while total < scratch.io_buf.len() {
            let iov = MutIovec {
                ptr: unsafe { scratch.io_buf.as_mut_ptr().add(total) },
                len: (scratch.io_buf.len() - total) as u32,
            };
            let mut nread = 0u32;
            let err = unsafe { fd_read(0, &iov, 1, &mut nread) };
            if err != 0 {
                write_stdout(b"wasi-stdin: err=");
                write_dec(err);
                write_stdout(b"\n");
                return 1;
            }
            if nread == 0 {
                break;
            }
            total += nread as usize;
        }
        write_stdout(b"wasi-stdin: ");
        write_stdout(&scratch.io_buf[..total]);
        if total == 0 || scratch.io_buf[total - 1] != b'\n' {
            write_stdout(b"\n");
        }
        0
    }

    fn mode_cat(rel_path: &[u8], scratch: &mut Scratch) -> u32 {
        let dirfd = match verify_preopen() {
            Ok(fd) => fd,
            Err(err) => {
                write_stdout(b"wasi-cat: err=");
                write_dec(err);
                write_stdout(b"\n");
                return 1;
            }
        };
        let mut fd = 0u32;
        let err = unsafe {
            path_open(
                dirfd,
                0,
                rel_path.as_ptr(),
                rel_path.len() as u32,
                0,
                RIGHT_FD_READ,
                0,
                0,
                &mut fd,
            )
        };
        if err != 0 {
            write_stdout(b"wasi-cat: err=");
            write_dec(err);
            write_stdout(b"\n");
            return 1;
        }
        loop {
            let iov = MutIovec {
                ptr: scratch.io_buf.as_mut_ptr(),
                len: scratch.io_buf.len() as u32,
            };
            let mut nread = 0u32;
            let rerr = unsafe { fd_read(fd, &iov, 1, &mut nread) };
            if rerr != 0 {
                let _ = unsafe { fd_close(fd) };
                write_stdout(b"wasi-cat: err=");
                write_dec(rerr);
                write_stdout(b"\n");
                return 1;
            }
            if nread == 0 {
                break;
            }
            write_stdout(&scratch.io_buf[..nread as usize]);
        }
        let _ = unsafe { fd_close(fd) };
        0
    }

    fn mode_write(rel_path: &[u8], payload: &[u8]) -> u32 {
        let dirfd = match verify_preopen() {
            Ok(fd) => fd,
            Err(err) => {
                write_stdout(b"wasi-write: err=");
                write_dec(err);
                write_stdout(b"\n");
                return 1;
            }
        };
        let mut fd = 0u32;
        let err = unsafe {
            path_open(
                dirfd,
                0,
                rel_path.as_ptr(),
                rel_path.len() as u32,
                OFLAGS_CREAT | OFLAGS_TRUNC,
                RIGHT_FD_WRITE | RIGHT_FD_READ,
                0,
                0,
                &mut fd,
            )
        };
        if err != 0 {
            write_stdout(b"wasi-write: err=");
            write_dec(err);
            write_stdout(b"\n");
            return 1;
        }
        let iov = Iovec {
            ptr: payload.as_ptr(),
            len: payload.len() as u32,
        };
        let mut nwritten = 0u32;
        let werr = unsafe { fd_write(fd, &iov, 1, &mut nwritten) };
        let cerr = unsafe { fd_close(fd) };
        if werr != 0 {
            write_stdout(b"wasi-write: err=");
            write_dec(werr);
            write_stdout(b"\n");
            return 1;
        }
        if cerr != 0 {
            write_stdout(b"wasi-write: err=");
            write_dec(cerr);
            write_stdout(b"\n");
            return 1;
        }
        write_stdout(b"wasi-write: ok\n");
        0
    }

    fn mode_stream40k(rel_path: &[u8], scratch: &mut Scratch) -> u32 {
        let dirfd = match verify_preopen() {
            Ok(fd) => fd,
            Err(err) => {
                write_stdout(b"wasi-stream40k: err=");
                write_dec(err);
                write_stdout(b"\n");
                return 1;
            }
        };
        let mut fd = 0u32;
        let err = unsafe {
            path_open(
                dirfd,
                0,
                rel_path.as_ptr(),
                rel_path.len() as u32,
                OFLAGS_CREAT | OFLAGS_TRUNC,
                RIGHT_FD_WRITE | RIGHT_FD_READ,
                0,
                0,
                &mut fd,
            )
        };
        if err != 0 {
            write_stdout(b"wasi-stream40k: open err=");
            write_dec(err);
            write_stdout(b"\n");
            return 1;
        }
        for chunk in 0..10u8 {
            scratch.io_buf.fill(b'A' + chunk);
            let iov = Iovec {
                ptr: scratch.io_buf.as_ptr(),
                len: 4096,
            };
            let mut nw = 0u32;
            let werr = unsafe { fd_write(fd, &iov, 1, &mut nw) };
            if werr != 0 || nw != 4096 {
                let _ = unsafe { fd_close(fd) };
                write_stdout(b"wasi-stream40k: write err\n");
                return 1;
            }
        }
        let mut fstat = [0u8; 64];
        if unsafe { fd_filestat_get(fd, fstat.as_mut_ptr()) } != 0 {
            let _ = unsafe { fd_close(fd) };
            write_stdout(b"wasi-stream40k: filestat err\n");
            return 1;
        }
        let sz = u64::from_le_bytes([
            fstat[32], fstat[33], fstat[34], fstat[35], fstat[36], fstat[37], fstat[38], fstat[39],
        ]);
        let mut new_off = 0u64;
        let mut told = 0u64;
        if sz != 40_960
            || unsafe { fd_seek(fd, 5 * 4096 - 2, 0, &mut new_off) } != 0
            || new_off != 20_478
            || unsafe { fd_tell(fd, &mut told) } != 0
            || told != 20_478
        {
            let _ = unsafe { fd_close(fd) };
            write_stdout(b"wasi-stream40k: seek/size err\n");
            return 1;
        }
        let riov = MutIovec {
            ptr: scratch.io_buf.as_mut_ptr(),
            len: 4,
        };
        let mut nr = 0u32;
        let rerr = unsafe { fd_read(fd, &riov, 1, &mut nr) };
        let cerr = unsafe { fd_close(fd) };
        if rerr != 0 || cerr != 0 || nr != 4 || &scratch.io_buf[..4] != b"EEFF" {
            write_stdout(b"wasi-stream40k: verify err\n");
            return 1;
        }
        write_stdout(b"wasi-stream40k: ok 40960B EEFF\n");
        0
    }

    #[no_mangle]
    pub extern "C" fn _start() -> ! {
        // SAFETY: 单线程 WASI 来宾实例独占静态暂存缓冲。
        let scratch = unsafe { &mut *SCRATCH.0.get() };
        let mut argc = 0u32;
        let mut argv_buf_size = 0u32;
        let err = unsafe { args_sizes_get(&mut argc, &mut argv_buf_size) };
        if err != 0
            || (argc as usize) > scratch.argv_ptrs.len()
            || (argv_buf_size as usize) > scratch.argv_buf.len()
        {
            write_stdout(b"wasi_demo: args error\n");
            unsafe { proc_exit(2) };
        }
        let err = unsafe { args_get(scratch.argv_ptrs.as_mut_ptr(), scratch.argv_buf.as_mut_ptr()) };
        if err != 0 {
            write_stdout(b"wasi_demo: args_get error\n");
            unsafe { proc_exit(2) };
        }

        let argc = argc as usize;
        let arg = |idx: usize, s: &Scratch| -> &'static [u8] {
            if idx < argc {
                cstr_slice(s.argv_ptrs[idx], s.argv_buf.as_ptr(), s.argv_buf.len())
            } else {
                b""
            }
        };

        let mode = arg(1, scratch);
        let status = if mode == b"greet" {
            let name = arg(2, scratch);
            mode_greet(if name.is_empty() { b"guest" } else { name }, scratch)
        } else if mode == b"stdin" {
            mode_stdin(scratch)
        } else if mode == b"cat" {
            let path = arg(2, scratch);
            if path.is_empty() {
                write_stdout(b"wasi-cat: usage: cat <rel-path>\n");
                2
            } else {
                mode_cat(path, scratch)
            }
        } else if mode == b"write" {
            let path = arg(2, scratch);
            let payload = arg(3, scratch);
            if path.is_empty() {
                write_stdout(b"wasi-write: usage: write <rel-path> <text>\n");
                2
            } else {
                mode_write(path, payload)
            }
        } else if mode == b"stream40k" {
            let path = arg(2, scratch);
            if path.is_empty() {
                write_stdout(b"wasi-stream40k: usage: stream40k <rel-path>\n");
                2
            } else {
                mode_stream40k(path, scratch)
            }
        } else if mode == b"exit" {
            parse_u32(arg(2, scratch)).unwrap_or(1)
        } else {
            write_stdout(b"wasi_demo: usage: greet|stdin|cat|write|stream40k|exit\n");
            2
        };

        unsafe { proc_exit(status) }
    }

    #[panic_handler]
    fn panic(_: &PanicInfo<'_>) -> ! {
        core::arch::wasm32::unreachable()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
