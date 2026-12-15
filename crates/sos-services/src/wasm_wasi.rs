//! 纯 `no_std` WASI Preview 1 (`wasi_snapshot_preview1`) 沙盒适配层（Phase 2.4b A4）。
//!
//! 设计原则：
//! - 作为 `service-exec` 中面向标准 WASI Preview 1 模块的可选用户态兼容适配器，完全复用现有
//!   `AppHost`（`print` / `vfs` / `monotonic_ticks` / `yield_now`）、`startup` 快照与 `stdin`；
//! - `sos-kernel`、`hivebase`、`lore-store` 与 `service-vfs` 零改动；
//! - 所有文件访问受限于 preopen 根目录（`fd == 3`，`"/"`），严格拒绝 `..` 路径穿越、NUL 字节、
//!   超长路径与前导 `/` 越权路径，全部 VFS 错误（`ERR_CAP_DENIED` / `ERR_ROFS` / `ERR_NOENT` /
//!   `ERR_ISDIR`）无损映射为标准 WASI errno；
//! - 零堆分配：打开文件暂存缓冲集中于调用方提供的 `WasiScratch`（在 `service-exec` 中落于
//!   `EXEC_W_VA` 独立偏移，不占执行器 16 KiB 栈也不写只读缓存映像）。

use crate::vfs_protocol::{
    ERR_BADF, ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_MFILE,
    ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_NOTEMPTY, ERR_ROFS, ERR_STORE,
    ERR_SUCCESS, ERR_XDEV,
};
use crate::wasm::{AppHost, Error};
use shared::{app_fs, startup};

// ---- WASI Preview 1 标准错误码（errno）----
pub const WASI_ESUCCESS: u32 = 0;
pub const WASI_EACCES: u32 = 2;
pub const WASI_EBADF: u32 = 8;
pub const WASI_EEXIST: u32 = 20;
pub const WASI_EFAULT: u32 = 21;
pub const WASI_EINVAL: u32 = 28;
pub const WASI_EIO: u32 = 29;
pub const WASI_EISDIR: u32 = 31;
pub const WASI_EMFILE: u32 = 33;
pub const WASI_ENAMETOOLONG: u32 = 37;
pub const WASI_ENFILE: u32 = 41;
pub const WASI_ENOENT: u32 = 44;
pub const WASI_ENOSPC: u32 = 51;
pub const WASI_ENOTDIR: u32 = 54;
pub const WASI_ENOTEMPTY: u32 = 55;
pub const WASI_EROFS: u32 = 69;
pub const WASI_EXDEV: u32 = 75;

// ---- WASI Preview 1 文件类型、预打开、标志与权限常量 ----
pub const WASI_FILETYPE_CHARACTER_DEVICE: u8 = 2;
pub const WASI_FILETYPE_DIRECTORY: u8 = 3;
pub const WASI_FILETYPE_REGULAR_FILE: u8 = 4;

pub const WASI_PREOPENTYPE_DIR: u8 = 0;

pub const WASI_OFLAGS_CREAT: u32 = 1 << 0;
pub const WASI_OFLAGS_DIRECTORY: u32 = 1 << 1;
pub const WASI_OFLAGS_EXCL: u32 = 1 << 2;
pub const WASI_OFLAGS_TRUNC: u32 = 1 << 3;

pub const WASI_RIGHT_FD_READ: u64 = 1 << 1;
pub const WASI_RIGHT_FD_WRITE: u64 = 1 << 6;
pub const WASI_RIGHT_PATH_OPEN: u64 = 1 << 13;

pub const WASI_CLOCKID_REALTIME: u32 = 0;
pub const WASI_CLOCKID_MONOTONIC: u32 = 1;

/// 预打开根目录句柄（`0=stdin`, `1=stdout`, `2=stderr`, `3="/"`）。
pub const WASI_PREOPEN_FD: u32 = 3;
/// 动态打开文件的起始句柄号（`4..=7`）。
pub const WASI_FD_BASE: u32 = 4;
/// 同时打开的常规文件槽数上限。
pub const MAX_OPEN_FDS: usize = 4;
/// 单个 WASI 打开文件的线性暂存缓冲大小（4 KiB）。
pub const WASI_FD_BUF_MAX: usize = 4096;
/// 规范化后绝对路径缓冲上限（`normalize_wasi_path` 额外要求 `< 120`）。
pub const WASI_PATH_MAX: usize = app_fs::PATH_MAX;
const WASI_REL_PATH_LIMIT: usize = 120;
const WASI_ENV_MAX_COUNT: usize = 16;
const WASI_ARGV0: &[u8] = b"wasi";

/// 单个打开文件句柄的状态槽。
pub struct WasiFdSlot {
    pub open: bool,
    pub readable: bool,
    pub writable: bool,
    pub dirty: bool,
    pub path: [u8; WASI_PATH_MAX],
    pub path_len: usize,
    pub buf: [u8; WASI_FD_BUF_MAX],
    pub len: usize,
    pub pos: usize,
}

impl WasiFdSlot {
    pub const fn new() -> Self {
        Self {
            open: false,
            readable: false,
            writable: false,
            dirty: false,
            path: [0; WASI_PATH_MAX],
            path_len: 0,
            buf: [0; WASI_FD_BUF_MAX],
            len: 0,
            pos: 0,
        }
    }

    pub fn reset(&mut self) {
        self.open = false;
        self.readable = false;
        self.writable = false;
        self.dirty = false;
        self.path_len = 0;
        self.len = 0;
        self.pos = 0;
    }
}

impl Default for WasiFdSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// 调用方持有的 WASI 文件句柄暂存区（4 × 4 KiB 缓冲，共 ~17 KiB）。
pub struct WasiScratch {
    pub fds: [WasiFdSlot; MAX_OPEN_FDS],
}

impl WasiScratch {
    pub const fn new() -> Self {
        Self {
            fds: [const { WasiFdSlot::new() }; MAX_OPEN_FDS],
        }
    }

    /// 每次启动新模块前复位所有句柄元数据，防止复用内存池残留状态泄漏。
    pub fn reset(&mut self) {
        for slot in self.fds.iter_mut() {
            slot.reset();
        }
    }
}

impl Default for WasiScratch {
    fn default() -> Self {
        Self::new()
    }
}

/// 已绑定的 `wasi_snapshot_preview1` 导入函数种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasiFn {
    ArgsSizesGet,
    ArgsGet,
    EnvironSizesGet,
    EnvironGet,
    FdWrite,
    FdRead,
    FdClose,
    FdFdstatGet,
    FdPrestatGet,
    FdPrestatDirName,
    PathOpen,
    ClockTimeGet,
    SchedYield,
    ProcExit,
}

/// WASI 宿主调用的执行结果：常规返回或 `proc_exit` 干净退出。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasiOutcome {
    Continue(Option<u64>),
    Exit(u32),
}

/// 按 WASI Preview 1 规范严格校验导入名与参数/返回类型签名。
pub fn bind_import(field: &[u8], params: &[u8], results: &[u8]) -> Option<WasiFn> {
    const I32: u8 = 0x7F;
    const I64: u8 = 0x7E;
    match (field, params, results) {
        (b"args_sizes_get", [I32, I32], [I32]) => Some(WasiFn::ArgsSizesGet),
        (b"args_get", [I32, I32], [I32]) => Some(WasiFn::ArgsGet),
        (b"environ_sizes_get", [I32, I32], [I32]) => Some(WasiFn::EnvironSizesGet),
        (b"environ_get", [I32, I32], [I32]) => Some(WasiFn::EnvironGet),
        (b"fd_write", [I32, I32, I32, I32], [I32]) => Some(WasiFn::FdWrite),
        (b"fd_read", [I32, I32, I32, I32], [I32]) => Some(WasiFn::FdRead),
        (b"fd_close", [I32], [I32]) => Some(WasiFn::FdClose),
        (b"fd_fdstat_get", [I32, I32], [I32]) => Some(WasiFn::FdFdstatGet),
        (b"fd_prestat_get", [I32, I32], [I32]) => Some(WasiFn::FdPrestatGet),
        (b"fd_prestat_dir_name", [I32, I32, I32], [I32]) => Some(WasiFn::FdPrestatDirName),
        (b"path_open", [I32, I32, I32, I32, I32, I64, I64, I32, I32], [I32]) => {
            Some(WasiFn::PathOpen)
        }
        (b"clock_time_get", [I32, I64, I32], [I32]) => Some(WasiFn::ClockTimeGet),
        (b"sched_yield", [], [I32]) => Some(WasiFn::SchedYield),
        (b"proc_exit", [I32], []) => Some(WasiFn::ProcExit),
        _ => None,
    }
}

/// 将 ScriptOS VFS 错误码无损映射为标准 WASI errno。
pub const fn vfs_err_to_wasi(err: u32) -> u32 {
    match err {
        ERR_SUCCESS => WASI_ESUCCESS,
        ERR_NOENT => WASI_ENOENT,
        ERR_ISDIR => WASI_EISDIR,
        ERR_NOTDIR => WASI_ENOTDIR,
        ERR_EXISTS => WASI_EEXIST,
        ERR_NOSPC => WASI_ENOSPC,
        ERR_BADPATH | ERR_INVALID_ARG => WASI_EINVAL,
        ERR_CAP_DENIED => WASI_EACCES,
        ERR_STORE => WASI_EIO,
        ERR_NAMETOOLONG => WASI_ENAMETOOLONG,
        ERR_ROFS => WASI_EROFS,
        ERR_NOTEMPTY => WASI_ENOTEMPTY,
        ERR_XDEV => WASI_EXDEV,
        ERR_BADF => WASI_EBADF,
        ERR_MFILE => WASI_EMFILE,
        _ => WASI_EIO,
    }
}

/// 将相对 preopen `"/"` 的 WASI 路径规范化为 ScriptOS 绝对 VFS 路径。
///
/// 严格安全边界：
/// - 拒绝空路径、含 NUL、非法 UTF-8 或长度 `>= 120`（`WASI_EINVAL`）；
/// - 拒绝以 `/` 开头的绝对路径或任意 `..` 目录穿越分量（`WASI_EACCES`）；
/// - 规范化后若退化为根目录（如 `.`），返回 `WASI_EISDIR`。
pub fn normalize_wasi_path(raw: &[u8], out: &mut [u8; WASI_PATH_MAX]) -> Result<usize, u32> {
    if raw.is_empty() || raw.len() >= WASI_REL_PATH_LIMIT || raw.contains(&0) {
        return Err(WASI_EINVAL);
    }
    if core::str::from_utf8(raw).is_err() {
        return Err(WASI_EINVAL);
    }
    if raw[0] == b'/' {
        return Err(WASI_EACCES);
    }
    let mut pos = 0usize;
    for comp in raw.split(|&b| b == b'/') {
        if comp.is_empty() || comp == b"." {
            continue;
        }
        if comp == b".." {
            return Err(WASI_EACCES);
        }
        let need = pos
            .checked_add(1)
            .and_then(|v| v.checked_add(comp.len()))
            .ok_or(WASI_EINVAL)?;
        if need >= WASI_REL_PATH_LIMIT || need > out.len() {
            return Err(WASI_EINVAL);
        }
        out[pos] = b'/';
        pos += 1;
        out[pos..pos + comp.len()].copy_from_slice(comp);
        pos += comp.len();
    }
    if pos == 0 {
        return Err(WASI_EISDIR);
    }
    Ok(pos)
}

#[inline]
fn sext32(v: u32) -> u64 {
    (v as i32 as i64) as u64
}

fn mem_slice(mem: &[u8], ptr: u32, len: usize) -> Option<&[u8]> {
    let start = ptr as usize;
    let end = start.checked_add(len)?;
    mem.get(start..end)
}

fn mem_slice_mut(mem: &mut [u8], ptr: u32, len: usize) -> Option<&mut [u8]> {
    let start = ptr as usize;
    let end = start.checked_add(len)?;
    mem.get_mut(start..end)
}

fn write_u32(mem: &mut [u8], ptr: u32, val: u32) -> bool {
    match mem_slice_mut(mem, ptr, 4) {
        Some(dst) => {
            dst.copy_from_slice(&val.to_le_bytes());
            true
        }
        None => false,
    }
}

fn write_u64(mem: &mut [u8], ptr: u32, val: u64) -> bool {
    match mem_slice_mut(mem, ptr, 8) {
        Some(dst) => {
            dst.copy_from_slice(&val.to_le_bytes());
            true
        }
        None => false,
    }
}

fn read_iov(mem: &[u8], iovs_ptr: u32, index: usize) -> Option<(u32, usize)> {
    let off = (iovs_ptr as usize).checked_add(index.checked_mul(8)?)?;
    let entry = mem.get(off..off.checked_add(8)?)?;
    let buf_ptr = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
    let buf_len = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]) as usize;
    Some((buf_ptr, buf_len))
}

fn validate_iovs(mem: &[u8], iovs_ptr: u32, iovs_len: u32) -> Result<usize, u32> {
    let count = iovs_len as usize;
    let table_bytes = count.checked_mul(8).ok_or(WASI_EFAULT)?;
    if mem_slice(mem, iovs_ptr, table_bytes).is_none() {
        return Err(WASI_EFAULT);
    }
    let mut total = 0usize;
    for i in 0..count {
        let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).ok_or(WASI_EFAULT)?;
        if mem_slice(mem, buf_ptr, buf_len).is_none() {
            return Err(WASI_EFAULT);
        }
        total = total.checked_add(buf_len).ok_or(WASI_EINVAL)?;
    }
    Ok(total)
}

/// 枚举 `startup` 中的 `KEY=VALUE` 环境变量条目（严格有界，不越界）。
fn collect_env<'a>(
    page: &'a [u8; startup::SIZE],
    out: &mut [&'a [u8]; WASI_ENV_MAX_COUNT],
) -> usize {
    let env_area = &page[startup::ARGV_SIZE..startup::SIZE];
    let declared = u32::from_le_bytes([env_area[0], env_area[1], env_area[2], env_area[3]]) as usize;
    let max_n = declared.min(WASI_ENV_MAX_COUNT);
    let mut pos = 4usize;
    let mut count = 0usize;
    while count < max_n && pos < env_area.len() {
        let rest = &env_area[pos..];
        let Some(nul) = rest.iter().position(|&b| b == 0) else {
            break;
        };
        if nul == 0 {
            break;
        }
        out[count] = &rest[..nul];
        count += 1;
        pos += nul + 1;
    }
    count
}

fn flush_slot(
    slot: &mut WasiFdSlot,
    vfs: &mut dyn FnMut(u8, &[u8], &mut [u8]) -> Result<usize, u32>,
) -> Result<(), u32> {
    if !slot.open || !slot.writable || !slot.dirty {
        return Ok(());
    }
    let path = &slot.path[..slot.path_len];
    match vfs(app_fs::WRITE, path, &mut slot.buf[..slot.len]) {
        Ok(_) => {
            slot.dirty = false;
            Ok(())
        }
        Err(err) => Err(vfs_err_to_wasi(err)),
    }
}

/// 进程正常退出或 `proc_exit` 前落盘所有脏可写句柄。
pub fn flush_all(
    scratch: &mut WasiScratch,
    vfs: &mut dyn FnMut(u8, &[u8], &mut [u8]) -> Result<usize, u32>,
) {
    for slot in scratch.fds.iter_mut() {
        let _ = flush_slot(slot, vfs);
    }
}

fn slot_mut(scratch: &mut WasiScratch, fd: u32) -> Option<&mut WasiFdSlot> {
    let idx = fd.checked_sub(WASI_FD_BASE)? as usize;
    let slot = scratch.fds.get_mut(idx)?;
    slot.open.then_some(slot)
}

/// 执行单次 `wasi_snapshot_preview1` 宿主调用。
pub fn call(
    func: WasiFn,
    args: &[u64],
    mem: &mut [u8],
    startup_page: &[u8; startup::SIZE],
    input: &mut &[u8],
    scratch: &mut WasiScratch,
    host: &mut AppHost<'_>,
) -> Result<WasiOutcome, Error> {
    let errno = match func {
        WasiFn::ArgsSizesGet => {
            let argc_ptr = args[0] as u32;
            let buf_size_ptr = args[1] as u32;
            if mem_slice(mem, argc_ptr, 4).is_none() || mem_slice(mem, buf_size_ptr, 4).is_none() {
                WASI_EFAULT
            } else {
                let mut argc = 1u32; // argv[0] = "wasi"
                let mut buf_size = (WASI_ARGV0.len() + 1) as u32;
                let mut i = 0usize;
                while let Some(arg) = startup::arg(startup_page, i) {
                    argc += 1;
                    buf_size += (arg.len() + 1) as u32;
                    i += 1;
                }
                write_u32(mem, argc_ptr, argc);
                write_u32(mem, buf_size_ptr, buf_size);
                WASI_ESUCCESS
            }
        }
        WasiFn::ArgsGet => {
            let argv_ptr = args[0] as u32;
            let argv_buf_ptr = args[1] as u32;
            let mut argc = 1usize;
            let mut buf_size = WASI_ARGV0.len() + 1;
            let mut i = 0usize;
            while let Some(arg) = startup::arg(startup_page, i) {
                argc += 1;
                buf_size += arg.len() + 1;
                i += 1;
            }
            let ptr_table_bytes = argc * 4;
            if mem_slice(mem, argv_ptr, ptr_table_bytes).is_none()
                || mem_slice(mem, argv_buf_ptr, buf_size).is_none()
            {
                WASI_EFAULT
            } else {
                let mut cur = argv_buf_ptr;
                // argv[0]
                write_u32(mem, argv_ptr, cur);
                if let Some(dst) = mem_slice_mut(mem, cur, WASI_ARGV0.len() + 1) {
                    dst[..WASI_ARGV0.len()].copy_from_slice(WASI_ARGV0);
                    dst[WASI_ARGV0.len()] = 0;
                }
                cur += (WASI_ARGV0.len() + 1) as u32;
                // argv[1..]
                let mut idx = 0usize;
                while let Some(arg) = startup::arg(startup_page, idx) {
                    write_u32(mem, argv_ptr + ((idx + 1) * 4) as u32, cur);
                    if let Some(dst) = mem_slice_mut(mem, cur, arg.len() + 1) {
                        dst[..arg.len()].copy_from_slice(arg);
                        dst[arg.len()] = 0;
                    }
                    cur += (arg.len() + 1) as u32;
                    idx += 1;
                }
                WASI_ESUCCESS
            }
        }
        WasiFn::EnvironSizesGet => {
            let envc_ptr = args[0] as u32;
            let buf_size_ptr = args[1] as u32;
            if mem_slice(mem, envc_ptr, 4).is_none() || mem_slice(mem, buf_size_ptr, 4).is_none() {
                WASI_EFAULT
            } else {
                let mut entries: [&[u8]; WASI_ENV_MAX_COUNT] = [&[]; WASI_ENV_MAX_COUNT];
                let envc = collect_env(startup_page, &mut entries);
                let buf_size: usize = entries[..envc].iter().map(|e| e.len() + 1).sum();
                write_u32(mem, envc_ptr, envc as u32);
                write_u32(mem, buf_size_ptr, buf_size as u32);
                WASI_ESUCCESS
            }
        }
        WasiFn::EnvironGet => {
            let env_ptr = args[0] as u32;
            let env_buf_ptr = args[1] as u32;
            let mut entries: [&[u8]; WASI_ENV_MAX_COUNT] = [&[]; WASI_ENV_MAX_COUNT];
            let envc = collect_env(startup_page, &mut entries);
            let buf_size: usize = entries[..envc].iter().map(|e| e.len() + 1).sum();
            if mem_slice(mem, env_ptr, envc * 4).is_none()
                || mem_slice(mem, env_buf_ptr, buf_size).is_none()
            {
                WASI_EFAULT
            } else {
                let mut cur = env_buf_ptr;
                for (i, entry) in entries[..envc].iter().enumerate() {
                    write_u32(mem, env_ptr + (i * 4) as u32, cur);
                    if let Some(dst) = mem_slice_mut(mem, cur, entry.len() + 1) {
                        dst[..entry.len()].copy_from_slice(entry);
                        dst[entry.len()] = 0;
                    }
                    cur += (entry.len() + 1) as u32;
                }
                WASI_ESUCCESS
            }
        }
        WasiFn::FdWrite => {
            let fd = args[0] as u32;
            let iovs_ptr = args[1] as u32;
            let iovs_len = args[2] as u32;
            let nwritten_ptr = args[3] as u32;
            if mem_slice(mem, nwritten_ptr, 4).is_none() {
                WASI_EFAULT
            } else {
                match validate_iovs(mem, iovs_ptr, iovs_len) {
                    Err(e) => e,
                    Ok(total_len) => {
                        if fd == 1 || fd == 2 {
                            for i in 0..iovs_len as usize {
                                let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                if let Some(bytes) = mem_slice(mem, buf_ptr, buf_len) {
                                    for &b in bytes {
                                        (host.print)(b);
                                    }
                                }
                            }
                            write_u32(mem, nwritten_ptr, total_len as u32);
                            WASI_ESUCCESS
                        } else if let Some(slot) = slot_mut(scratch, fd) {
                            if !slot.writable {
                                WASI_EACCES
                            } else if slot.pos.saturating_add(total_len) > WASI_FD_BUF_MAX {
                                WASI_ENOSPC
                            } else {
                                let prev_pos = slot.pos;
                                let prev_len = slot.len;
                                for i in 0..iovs_len as usize {
                                    let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                    if buf_len > 0 {
                                        let bytes = mem_slice(mem, buf_ptr, buf_len).unwrap();
                                        slot.buf[slot.pos..slot.pos + buf_len]
                                            .copy_from_slice(bytes);
                                        slot.pos += buf_len;
                                        if slot.pos > slot.len {
                                            slot.len = slot.pos;
                                        }
                                    }
                                }
                                slot.dirty = true;
                                match flush_slot(slot, host.vfs) {
                                    Ok(()) => {
                                        write_u32(mem, nwritten_ptr, total_len as u32);
                                        WASI_ESUCCESS
                                    }
                                    Err(e) => {
                                        slot.pos = prev_pos;
                                        slot.len = prev_len;
                                        slot.dirty = false;
                                        e
                                    }
                                }
                            }
                        } else {
                            WASI_EBADF
                        }
                    }
                }
            }
        }
        WasiFn::FdRead => {
            let fd = args[0] as u32;
            let iovs_ptr = args[1] as u32;
            let iovs_len = args[2] as u32;
            let nread_ptr = args[3] as u32;
            if mem_slice(mem, nread_ptr, 4).is_none() {
                WASI_EFAULT
            } else {
                match validate_iovs(mem, iovs_ptr, iovs_len) {
                    Err(e) => e,
                    Ok(_) => {
                        if fd == 0 {
                            let mut total = 0usize;
                            for i in 0..iovs_len as usize {
                                let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                let n = input.len().min(buf_len);
                                if n > 0 {
                                    let (chunk, rest) = input.split_at(n);
                                    mem_slice_mut(mem, buf_ptr, n)
                                        .unwrap()
                                        .copy_from_slice(chunk);
                                    *input = rest;
                                    total += n;
                                }
                            }
                            write_u32(mem, nread_ptr, total as u32);
                            WASI_ESUCCESS
                        } else if let Some(slot) = slot_mut(scratch, fd) {
                            if !slot.readable {
                                WASI_EACCES
                            } else {
                                let mut total = 0usize;
                                for i in 0..iovs_len as usize {
                                    let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                    let rem = slot.len.saturating_sub(slot.pos);
                                    let n = rem.min(buf_len);
                                    if n > 0 {
                                        mem_slice_mut(mem, buf_ptr, n)
                                            .unwrap()
                                            .copy_from_slice(&slot.buf[slot.pos..slot.pos + n]);
                                        slot.pos += n;
                                        total += n;
                                    }
                                }
                                write_u32(mem, nread_ptr, total as u32);
                                WASI_ESUCCESS
                            }
                        } else {
                            WASI_EBADF
                        }
                    }
                }
            }
        }
        WasiFn::FdClose => {
            let fd = args[0] as u32;
            if let Some(slot) = slot_mut(scratch, fd) {
                let res = flush_slot(slot, host.vfs);
                slot.reset();
                match res {
                    Ok(()) => WASI_ESUCCESS,
                    Err(e) => e,
                }
            } else {
                WASI_EBADF
            }
        }
        WasiFn::FdFdstatGet => {
            let fd = args[0] as u32;
            let stat_ptr = args[1] as u32;
            if mem_slice(mem, stat_ptr, 24).is_none() {
                WASI_EFAULT
            } else {
                let meta = match fd {
                    0 => Some((WASI_FILETYPE_CHARACTER_DEVICE, WASI_RIGHT_FD_READ, 0u64)),
                    1 | 2 => Some((WASI_FILETYPE_CHARACTER_DEVICE, WASI_RIGHT_FD_WRITE, 0u64)),
                    WASI_PREOPEN_FD => Some((
                        WASI_FILETYPE_DIRECTORY,
                        WASI_RIGHT_PATH_OPEN | WASI_RIGHT_FD_READ | WASI_RIGHT_FD_WRITE,
                        WASI_RIGHT_FD_READ | WASI_RIGHT_FD_WRITE,
                    )),
                    _ => slot_mut(scratch, fd).map(|s| {
                        let mut rights = 0u64;
                        if s.readable {
                            rights |= WASI_RIGHT_FD_READ;
                        }
                        if s.writable {
                            rights |= WASI_RIGHT_FD_WRITE;
                        }
                        (WASI_FILETYPE_REGULAR_FILE, rights, 0u64)
                    }),
                };
                match meta {
                    Some((ft, r_base, r_inh)) => {
                        let dst = mem_slice_mut(mem, stat_ptr, 24).unwrap();
                        dst.fill(0);
                        dst[0] = ft;
                        dst[8..16].copy_from_slice(&r_base.to_le_bytes());
                        dst[16..24].copy_from_slice(&r_inh.to_le_bytes());
                        WASI_ESUCCESS
                    }
                    None => WASI_EBADF,
                }
            }
        }
        WasiFn::FdPrestatGet => {
            let fd = args[0] as u32;
            let buf_ptr = args[1] as u32;
            if fd != WASI_PREOPEN_FD {
                WASI_EBADF
            } else if let Some(dst) = mem_slice_mut(mem, buf_ptr, 8) {
                dst.fill(0);
                dst[0] = WASI_PREOPENTYPE_DIR;
                dst[4..8].copy_from_slice(&1u32.to_le_bytes()); // "/"
                WASI_ESUCCESS
            } else {
                WASI_EFAULT
            }
        }
        WasiFn::FdPrestatDirName => {
            let fd = args[0] as u32;
            let path_ptr = args[1] as u32;
            let path_len = args[2] as u32 as usize;
            if fd != WASI_PREOPEN_FD {
                WASI_EBADF
            } else if path_len < 1 {
                WASI_EINVAL
            } else if let Some(dst) = mem_slice_mut(mem, path_ptr, path_len) {
                dst[0] = b'/';
                WASI_ESUCCESS
            } else {
                WASI_EFAULT
            }
        }
        WasiFn::PathOpen => {
            let dirfd = args[0] as u32;
            let _dirflags = args[1] as u32;
            let path_ptr = args[2] as u32;
            let path_len = args[3] as u32 as usize;
            let oflags = args[4] as u32;
            let rights_base = args[5];
            let _rights_inh = args[6];
            let _fdflags = args[7] as u32;
            let opened_fd_ptr = args[8] as u32;

            if mem_slice(mem, opened_fd_ptr, 4).is_none() {
                WASI_EFAULT
            } else if dirfd != WASI_PREOPEN_FD {
                WASI_EBADF
            } else if oflags & WASI_OFLAGS_DIRECTORY != 0 {
                WASI_EISDIR
            } else if let Some(raw_path) = mem_slice(mem, path_ptr, path_len) {
                let mut norm = [0u8; WASI_PATH_MAX];
                match normalize_wasi_path(raw_path, &mut norm) {
                    Err(e) => e,
                    Ok(norm_len) => {
                        let path = &norm[..norm_len];
                        let free_idx = scratch.fds.iter().position(|s| !s.open);
                        match free_idx {
                            None => WASI_ENFILE,
                            Some(idx) => {
                                let is_creat = (oflags & WASI_OFLAGS_CREAT) != 0;
                                let is_excl = (oflags & WASI_OFLAGS_EXCL) != 0;
                                let is_trunc = (oflags & WASI_OFLAGS_TRUNC) != 0;
                                let want_write = (rights_base & WASI_RIGHT_FD_WRITE) != 0
                                    || is_creat
                                    || is_trunc;
                                let want_read =
                                    (rights_base & WASI_RIGHT_FD_READ) != 0 || !want_write;

                                let slot = &mut scratch.fds[idx];
                                slot.reset();

                                let open_res = if want_write && (is_creat || is_trunc) {
                                    if is_creat && is_excl {
                                        match (host.vfs)(app_fs::READ, path, &mut slot.buf) {
                                            Ok(_) => Err(WASI_EEXIST),
                                            Err(ERR_NOENT) => {
                                                match (host.vfs)(app_fs::WRITE, path, &mut []) {
                                                    Ok(_) => Ok(0usize),
                                                    Err(e) => Err(vfs_err_to_wasi(e)),
                                                }
                                            }
                                            Err(e) => Err(vfs_err_to_wasi(e)),
                                        }
                                    } else if is_trunc {
                                        // 立即截断并验证写权限（只读挂载立即返回 EROFS，缺权限返回 EACCES）。
                                        match (host.vfs)(app_fs::WRITE, path, &mut []) {
                                            Ok(_) => Ok(0usize),
                                            Err(e) => Err(vfs_err_to_wasi(e)),
                                        }
                                    } else {
                                        // CREAT 但不 TRUNC：存在则加载现有内容，不存在则创建空文件。
                                        match (host.vfs)(app_fs::READ, path, &mut slot.buf) {
                                            Ok(n) => Ok(n),
                                            Err(ERR_NOENT) => {
                                                match (host.vfs)(app_fs::WRITE, path, &mut []) {
                                                    Ok(_) => Ok(0usize),
                                                    Err(e) => Err(vfs_err_to_wasi(e)),
                                                }
                                            }
                                            Err(e) => Err(vfs_err_to_wasi(e)),
                                        }
                                    }
                                } else {
                                    match (host.vfs)(app_fs::READ, path, &mut slot.buf) {
                                        Ok(n) => Ok(n),
                                        Err(e) => Err(vfs_err_to_wasi(e)),
                                    }
                                };

                                match open_res {
                                    Ok(n) => {
                                        slot.open = true;
                                        slot.readable = want_read;
                                        slot.writable = want_write;
                                        slot.dirty = false;
                                        slot.path[..norm_len].copy_from_slice(path);
                                        slot.path_len = norm_len;
                                        slot.len = n;
                                        slot.pos = 0;
                                        write_u32(mem, opened_fd_ptr, WASI_FD_BASE + idx as u32);
                                        WASI_ESUCCESS
                                    }
                                    Err(e) => {
                                        slot.reset();
                                        e
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                WASI_EFAULT
            }
        }
        WasiFn::ClockTimeGet => {
            let clock_id = args[0] as u32;
            let _precision = args[1];
            let time_ptr = args[2] as u32;
            if mem_slice(mem, time_ptr, 8).is_none() {
                WASI_EFAULT
            } else if clock_id != WASI_CLOCKID_REALTIME && clock_id != WASI_CLOCKID_MONOTONIC {
                WASI_EINVAL
            } else {
                // QEMU virt CLINT = 10 MHz => 1 tick = 100 ns。
                let ns = (host.monotonic_ticks)().saturating_mul(100);
                write_u64(mem, time_ptr, ns);
                WASI_ESUCCESS
            }
        }
        WasiFn::SchedYield => {
            (host.yield_now)();
            WASI_ESUCCESS
        }
        WasiFn::ProcExit => {
            let code = args[0] as u32;
            flush_all(scratch, host.vfs);
            return Ok(WasiOutcome::Exit(code));
        }
    };
    Ok(WasiOutcome::Continue(Some(sext32(errno))))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::wasm::{self, AppHost, Execution};
    use std::collections::BTreeMap;
    use std::{vec, vec::Vec};

    fn push_u32_leb(out: &mut Vec<u8>, mut v: u32) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn push_i64_leb(out: &mut Vec<u8>, mut v: i64) {
        loop {
            let mut b = (v as u8) & 0x7F;
            v >>= 7;
            let done = (v == 0 && (b & 0x40) == 0) || (v == -1 && (b & 0x40) != 0);
            if !done {
                b |= 0x80;
            }
            out.push(b);
            if done {
                break;
            }
        }
    }

    fn push_section(module: &mut Vec<u8>, id: u8, payload: &[u8]) {
        module.push(id);
        push_u32_leb(module, payload.len() as u32);
        module.extend_from_slice(payload);
    }

    fn build_wasi_module(
        types: &[(&[u8], &[u8])],
        imports: &[(&[u8], usize)],
        start_type: usize,
        body: &[u8],
        data: &[(u32, &[u8])],
    ) -> Vec<u8> {
        let mut m = b"\0asm\x01\0\0\0".to_vec();
        // Type section
        let mut tsec = Vec::new();
        push_u32_leb(&mut tsec, types.len() as u32);
        for (params, results) in types {
            tsec.push(0x60);
            push_u32_leb(&mut tsec, params.len() as u32);
            tsec.extend_from_slice(params);
            push_u32_leb(&mut tsec, results.len() as u32);
            tsec.extend_from_slice(results);
        }
        push_section(&mut m, 1, &tsec);
        // Import section
        let mut isec = Vec::new();
        push_u32_leb(&mut isec, imports.len() as u32);
        for (field, ty_idx) in imports {
            let mod_name = b"wasi_snapshot_preview1";
            push_u32_leb(&mut isec, mod_name.len() as u32);
            isec.extend_from_slice(mod_name);
            push_u32_leb(&mut isec, field.len() as u32);
            isec.extend_from_slice(field);
            isec.push(0); // func
            push_u32_leb(&mut isec, *ty_idx as u32);
        }
        push_section(&mut m, 2, &isec);
        // Function section (1 func = _start)
        let mut fsec = vec![1];
        push_u32_leb(&mut fsec, start_type as u32);
        push_section(&mut m, 3, &fsec);
        // Memory section (1 page = 64 KiB)
        push_section(&mut m, 5, &[1, 0, 1]);
        // Export section ("_start" -> func idx = imports.len())
        let mut esec = Vec::new();
        esec.push(1);
        esec.push(6);
        esec.extend_from_slice(b"_start");
        esec.push(0);
        push_u32_leb(&mut esec, imports.len() as u32);
        push_section(&mut m, 7, &esec);
        // Code section
        let mut csec = vec![1];
        push_u32_leb(&mut csec, body.len() as u32);
        csec.extend_from_slice(body);
        push_section(&mut m, 10, &csec);
        // Data section
        if !data.is_empty() {
            let mut dsec = Vec::new();
            push_u32_leb(&mut dsec, data.len() as u32);
            for (addr, bytes) in data {
                dsec.push(0); // mem 0
                dsec.push(0x41); // i32.const
                push_i64_leb(&mut dsec, *addr as i64);
                dsec.push(0x0B);
                push_u32_leb(&mut dsec, bytes.len() as u32);
                dsec.extend_from_slice(bytes);
            }
            push_section(&mut m, 11, &dsec);
        }
        m
    }

    fn make_startup(args: &[&[u8]], env: &[(&[u8], &[u8])]) -> [u8; startup::SIZE] {
        let mut page = [0u8; startup::SIZE];
        page[..4].copy_from_slice(&(args.len() as u32).to_le_bytes());
        let mut pos = 4 + 4 * args.len();
        for (i, arg) in args.iter().enumerate() {
            let ptr = (startup::NATIVE_VA + pos) as u32;
            page[4 + i * 4..8 + i * 4].copy_from_slice(&ptr.to_le_bytes());
            page[pos..pos + arg.len()].copy_from_slice(arg);
            pos += arg.len() + 1;
        }
        let env_dst = &mut page[startup::ARGV_SIZE..startup::SIZE];
        env_dst[..4].copy_from_slice(&(env.len() as u32).to_le_bytes());
        let mut epos = 4usize;
        for (k, v) in env {
            env_dst[epos..epos + k.len()].copy_from_slice(k);
            epos += k.len();
            env_dst[epos] = b'=';
            epos += 1;
            env_dst[epos..epos + v.len()].copy_from_slice(v);
            epos += v.len();
            env_dst[epos] = 0;
            epos += 1;
        }
        page
    }

    #[test]
    fn path_normalization_blocks_traversal_and_absolute_escapes() {
        let mut out = [0u8; WASI_PATH_MAX];
        let n = normalize_wasi_path(b"data/note.txt", &mut out).unwrap();
        assert_eq!(&out[..n], b"/data/note.txt");
        let n2 = normalize_wasi_path(b"./tmp//sub/./x.txt", &mut out).unwrap();
        assert_eq!(&out[..n2], b"/tmp/sub/x.txt");

        assert_eq!(normalize_wasi_path(b"../etc/passwd", &mut out), Err(WASI_EACCES));
        assert_eq!(normalize_wasi_path(b"tmp/../safe/key.txt", &mut out), Err(WASI_EACCES));
        assert_eq!(normalize_wasi_path(b"/etc/passwd", &mut out), Err(WASI_EACCES));
        assert_eq!(normalize_wasi_path(b"", &mut out), Err(WASI_EINVAL));
        assert_eq!(normalize_wasi_path(b"bad\0path", &mut out), Err(WASI_EINVAL));
        assert_eq!(normalize_wasi_path(b".", &mut out), Err(WASI_EISDIR));
        let long = [b'a'; 120];
        assert_eq!(normalize_wasi_path(&long, &mut out), Err(WASI_EINVAL));
    }

    #[test]
    fn wasi_start_stdout_args_env_clock_yield_and_proc_exit_42() {
        // Types:
        // 0: () -> ()                  [_start]
        // 1: (i32, i32) -> (i32)       [args_sizes_get, args_get, environ_sizes_get, environ_get]
        // 2: (i32, i32, i32, i32)->i32 [fd_write]
        // 3: (i32, i64, i32) -> (i32)  [clock_time_get]
        // 4: () -> (i32)               [sched_yield]
        // 5: (i32) -> ()               [proc_exit]
        let types: &[(&[u8], &[u8])] = &[
            (&[], &[]),
            (&[0x7F, 0x7F], &[0x7F]),
            (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            (&[0x7F, 0x7E, 0x7F], &[0x7F]),
            (&[], &[0x7F]),
            (&[0x7F], &[]),
        ];
        let imports: &[(&[u8], usize)] = &[
            (b"args_sizes_get", 1),    // 0
            (b"args_get", 1),          // 1
            (b"environ_sizes_get", 1), // 2
            (b"environ_get", 1),       // 3
            (b"fd_write", 2),          // 4
            (b"clock_time_get", 3),    // 5
            (b"sched_yield", 4),       // 6
            (b"proc_exit", 5),         // 7
        ];
        // Data: @16 = "HI!", @0 = ciovec { ptr: 16, len: 3 }
        let mut iov = [0u8; 8];
        iov[0..4].copy_from_slice(&16u32.to_le_bytes());
        iov[4..8].copy_from_slice(&3u32.to_le_bytes());

        let push_c32 = |b: &mut Vec<u8>, v: i32| {
            b.push(0x41);
            push_i64_leb(b, i64::from(v));
        };

        let mut body = vec![0]; // 0 locals
        // args_sizes_get(64, 68) -> drop
        push_c32(&mut body, 64);
        push_c32(&mut body, 68);
        body.extend_from_slice(&[0x10, 0, 0x1A]);
        // args_get(128, 256) -> drop
        push_c32(&mut body, 128);
        push_c32(&mut body, 256);
        body.extend_from_slice(&[0x10, 1, 0x1A]);
        // environ_sizes_get(72, 76) -> drop
        push_c32(&mut body, 72);
        push_c32(&mut body, 76);
        body.extend_from_slice(&[0x10, 2, 0x1A]);
        // environ_get(512, 640) -> drop
        push_c32(&mut body, 512);
        push_c32(&mut body, 640);
        body.extend_from_slice(&[0x10, 3, 0x1A]);
        // clock_time_get(MONOTONIC=1, 0, 80) -> drop
        push_c32(&mut body, 1);
        body.extend_from_slice(&[0x42, 0]);
        push_c32(&mut body, 80);
        body.extend_from_slice(&[0x10, 5, 0x1A]);
        // sched_yield() -> drop
        body.extend_from_slice(&[0x10, 6, 0x1A]);
        // fd_write(1, 0, 1, 96) -> drop
        push_c32(&mut body, 1);
        push_c32(&mut body, 0);
        push_c32(&mut body, 1);
        push_c32(&mut body, 96);
        body.extend_from_slice(&[0x10, 4, 0x1A]);
        // proc_exit(42); unreachable (must never trap!)
        push_c32(&mut body, 42);
        body.extend_from_slice(&[0x10, 7, 0x00, 0x0B]);

        let bytes = build_wasi_module(types, imports, 0, &body, &[(0, &iov), (16, b"HI!")]);
        let module = wasm::parse(&bytes).unwrap();
        let startup_page = make_startup(&[b"greet", b"world"], &[(b"MODE", b"wasi")]);

        let mut vs = [0u64; 64];
        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let mut out = Vec::new();
        let mut yielded = 0usize;

        let exec = wasm::run_app_with_wasi(
            &module,
            &bytes,
            &mut vs,
            &mut mem,
            &startup_page,
            &[],
            &mut scratch,
            AppHost {
                vfs: &mut |_, _, _| panic!("unexpected vfs"),
                print: &mut |b| out.push(b),
                monotonic_ticks: &mut || 123_456,
                yield_now: &mut || yielded += 1,
                ws_send: &mut |_, _| panic!("unexpected ws_send"),
                ws_recv: &mut |_| panic!("unexpected ws_recv"),
            },
        )
        .unwrap();

        assert_eq!(exec.status, 42);
        assert_eq!(out, b"HI!");
        assert_eq!(yielded, 1);
        // args_sizes_get: argc = 3 ("wasi", "greet", "world"), buf = 5 + 6 + 6 = 17
        assert_eq!(u32::from_le_bytes(mem[64..68].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(mem[68..72].try_into().unwrap()), 17);
        assert_eq!(&mem[256..273], b"wasi\0greet\0world\0");
        // environ_sizes_get: envc = 1 ("MODE=wasi\0")
        assert_eq!(u32::from_le_bytes(mem[72..76].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(mem[76..80].try_into().unwrap()), 10);
        assert_eq!(&mem[640..650], b"MODE=wasi\0");
        // clock_time_get: 123_456 * 100 ns
        assert_eq!(u64::from_le_bytes(mem[80..88].try_into().unwrap()), 12_345_600);
        // fd_write nwritten = 3
        assert_eq!(u32::from_le_bytes(mem[96..100].try_into().unwrap()), 3);
    }

    #[test]
    fn wasi_stdin_echo_to_stdout() {
        let types: &[(&[u8], &[u8])] = &[
            (&[], &[]),
            (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        ];
        let imports: &[(&[u8], usize)] = &[
            (b"fd_read", 1),  // 0
            (b"fd_write", 1), // 1
        ];
        // iov at @0: ptr=64, len=32; nread at @16; write iov at @32: ptr=64, len=nread
        let mut riov = [0u8; 8];
        riov[0..4].copy_from_slice(&64u32.to_le_bytes());
        riov[4..8].copy_from_slice(&32u32.to_le_bytes());

        let push_c32 = |b: &mut Vec<u8>, v: i32| {
            b.push(0x41);
            push_i64_leb(b, i64::from(v));
        };

        let mut body = vec![0];
        // fd_read(0, 0, 1, 16) -> drop
        push_c32(&mut body, 0);
        push_c32(&mut body, 0);
        push_c32(&mut body, 1);
        push_c32(&mut body, 16);
        body.extend_from_slice(&[0x10, 0, 0x1A]);
        // iov_write.ptr = 64, iov_write.len = load32(16)
        push_c32(&mut body, 32);
        push_c32(&mut body, 64);
        body.extend_from_slice(&[0x36, 2, 0]);
        push_c32(&mut body, 36);
        push_c32(&mut body, 16);
        body.extend_from_slice(&[0x28, 2, 0, 0x36, 2, 0]);
        // fd_write(1, 32, 1, 20) -> drop
        push_c32(&mut body, 1);
        push_c32(&mut body, 32);
        push_c32(&mut body, 1);
        push_c32(&mut body, 20);
        body.extend_from_slice(&[0x10, 1, 0x1A]);
        body.push(0x0B);

        let bytes = build_wasi_module(types, imports, 0, &body, &[(0, &riov)]);
        let module = wasm::parse(&bytes).unwrap();
        let mut vs = [0u64; 64];
        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let mut out = Vec::new();

        let exec = wasm::run_app_with_wasi(
            &module,
            &bytes,
            &mut vs,
            &mut mem,
            &[0; startup::SIZE],
            b"hello-stdin!",
            &mut scratch,
            AppHost {
                vfs: &mut |_, _, _| panic!("unexpected vfs"),
                print: &mut |b| out.push(b),
                monotonic_ticks: &mut || 1,
                yield_now: &mut || {},
                ws_send: &mut |_, _| panic!("unexpected ws_send"),
                ws_recv: &mut |_| panic!("unexpected ws_recv"),
            },
        )
        .unwrap();
        assert_eq!(exec, Execution { instructions: exec.instructions, status: 0 });
        assert_eq!(out, b"hello-stdin!");
    }

    #[test]
    fn wasi_preopen_path_open_read_write_and_adversarial_confinement() {
        let mut files: BTreeMap<Vec<u8>, Vec<u8>> = BTreeMap::new();
        files.insert(b"/data/note.txt".to_vec(), b"initial-note".to_vec());

        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let startup_page = [0u8; startup::SIZE];
        let mut stdin: &[u8] = &[];
        let mut out = Vec::new();
        let mut vfs = |op: u8, path: &[u8], data: &mut [u8]| -> Result<usize, u32> {
            if path.starts_with(b"/trash/") {
                return if op == app_fs::WRITE {
                    Err(ERR_ROFS)
                } else {
                    Err(ERR_NOENT)
                };
            }
            if path.starts_with(b"/safe/") {
                return Err(ERR_CAP_DENIED);
            }
            match op {
                app_fs::READ => match files.get(path) {
                    Some(content) => {
                        if content.len() > data.len() {
                            return Err(ERR_NOSPC);
                        }
                        data[..content.len()].copy_from_slice(content);
                        Ok(content.len())
                    }
                    None => Err(ERR_NOENT),
                },
                app_fs::WRITE => {
                    files.insert(path.to_vec(), data.to_vec());
                    Ok(data.len())
                }
                _ => Err(ERR_INVALID_ARG),
            }
        };
        let mut host = AppHost {
            vfs: &mut vfs,
            print: &mut |b| out.push(b),
            monotonic_ticks: &mut || 10,
            yield_now: &mut || {},
            ws_send: &mut |_, _| Ok(()),
            ws_recv: &mut |_| Err(shared::Error::NoData),
        };

        let mut invoke = |func: WasiFn,
                      args: &[u64],
                      mem: &mut [u8],
                      scratch: &mut WasiScratch,
                      host: &mut AppHost<'_>|
         -> u32 {
            match call(func, args, mem, &startup_page, &mut stdin, scratch, host).unwrap() {
                WasiOutcome::Continue(Some(v)) => v as u32,
                other => panic!("unexpected outcome {other:?}"),
            }
        };

        // 1. Prestat discovery on fd=3 and EBADF on fd=4.
        assert_eq!(invoke(WasiFn::FdPrestatGet, &[3, 0], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(mem[0], WASI_PREOPENTYPE_DIR);
        assert_eq!(u32::from_le_bytes(mem[4..8].try_into().unwrap()), 1);
        assert_eq!(invoke(WasiFn::FdPrestatDirName, &[3, 16, 1], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(mem[16], b'/');
        assert_eq!(invoke(WasiFn::FdPrestatGet, &[4, 0], &mut mem, &mut scratch, &mut host), WASI_EBADF);

        // 2. fdstat on stdin/stdout/preopen/invalid.
        assert_eq!(invoke(WasiFn::FdFdstatGet, &[3, 32], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(mem[32], WASI_FILETYPE_DIRECTORY);
        assert_eq!(invoke(WasiFn::FdFdstatGet, &[9, 32], &mut mem, &mut scratch, &mut host), WASI_EBADF);

        // 3. Open & read data/note.txt via path_open + fd_read + fd_close.
        mem[100..113].copy_from_slice(b"data/note.txt");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[3, 0, 100, 13, 0, WASI_RIGHT_FD_READ, 0, 0, 200],
                &mut mem,
                &mut scratch,
                &mut host
            ),
            WASI_ESUCCESS
        );
        let rfd = u32::from_le_bytes(mem[200..204].try_into().unwrap());
        assert_eq!(rfd, 4);
        assert_eq!(invoke(WasiFn::FdFdstatGet, &[rfd as u64, 32], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(mem[32], WASI_FILETYPE_REGULAR_FILE);

        mem[240..244].copy_from_slice(&300u32.to_le_bytes());
        mem[244..248].copy_from_slice(&32u32.to_le_bytes());
        assert_eq!(invoke(WasiFn::FdRead, &[rfd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(u32::from_le_bytes(mem[250..254].try_into().unwrap()), 12);
        assert_eq!(&mem[300..312], b"initial-note");
        assert_eq!(invoke(WasiFn::FdClose, &[rfd as u64], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(invoke(WasiFn::FdClose, &[rfd as u64], &mut mem, &mut scratch, &mut host), WASI_EBADF);

        // 4. Create & write tmp/new.txt via path_open(CREAT|TRUNC) + fd_write + fd_close.
        mem[100..111].copy_from_slice(b"tmp/new.txt");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[
                    3,
                    0,
                    100,
                    11,
                    (WASI_OFLAGS_CREAT | WASI_OFLAGS_TRUNC) as u64,
                    WASI_RIGHT_FD_WRITE,
                    0,
                    0,
                    200,
                ],
                &mut mem,
                &mut scratch,
                &mut host
            ),
            WASI_ESUCCESS
        );
        let wfd = u32::from_le_bytes(mem[200..204].try_into().unwrap());
        mem[400..407].copy_from_slice(b"written");
        mem[240..244].copy_from_slice(&400u32.to_le_bytes());
        mem[244..248].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(invoke(WasiFn::FdWrite, &[wfd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);
        assert_eq!(invoke(WasiFn::FdClose, &[wfd as u64], &mut mem, &mut scratch, &mut host), WASI_ESUCCESS);

        // 5. Adversarial checks:
        // (a) Traversal ../etc/passwd -> EACCES
        mem[100..113].copy_from_slice(b"../etc/passwd");
        assert_eq!(
            invoke(WasiFn::PathOpen, &[3, 0, 100, 13, 0, WASI_RIGHT_FD_READ, 0, 0, 200], &mut mem, &mut scratch, &mut host),
            WASI_EACCES
        );
        // (b) Write to read-only /trash -> EROFS
        mem[100..112].copy_from_slice(b"trash/ws/foo");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[3, 0, 100, 12, (WASI_OFLAGS_CREAT | WASI_OFLAGS_TRUNC) as u64, WASI_RIGHT_FD_WRITE, 0, 0, 200],
                &mut mem,
                &mut scratch,
                &mut host
            ),
            WASI_EROFS
        );
        // (c) Read /safe without CAP -> EACCES
        mem[100..112].copy_from_slice(b"safe/key.txt");
        assert_eq!(
            invoke(WasiFn::PathOpen, &[3, 0, 100, 12, 0, WASI_RIGHT_FD_READ, 0, 0, 200], &mut mem, &mut scratch, &mut host),
            WASI_EACCES
        );
        // (d) OOB iov pointer -> EFAULT (zero panic, zero stdout side effect)
        assert_eq!(invoke(WasiFn::FdWrite, &[1, 65532, 1, 250], &mut mem, &mut scratch, &mut host), WASI_EFAULT);
        mem[240..244].copy_from_slice(&65530u32.to_le_bytes());
        mem[244..248].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(invoke(WasiFn::FdWrite, &[1, 240, 1, 250], &mut mem, &mut scratch, &mut host), WASI_EFAULT);
        // Verify no stdout side effect and written file persisted in VFS backend.
        drop(host);
        assert!(out.is_empty());
        assert_eq!(files.get(&b"/tmp/new.txt"[..]).map(Vec::as_slice), Some(&b"written"[..]));
    }
}
