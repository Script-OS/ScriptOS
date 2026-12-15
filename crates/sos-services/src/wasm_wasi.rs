//! 纯 `no_std` WASI Preview 1 (`wasi_snapshot_preview1`) 有状态流式 VFS FD 沙盒适配层。
//!
//! 架构设计：
//! - 直接桥接 `service-vfs` 有状态 `OpenFile` / `FdTable`（[`WasiFdOps`]：`open` / `read_fd` /
//!   `write_fd` / `seek_fd` / `stat_fd` / `close`），彻底解除早期 4 KiB 内存暂存缓冲上限，
//!   原生支持 `> 32 KiB..384 KiB` 多帧流式文件读写、`fd_seek`、`fd_tell`、`fd_filestat_get` 与
//!   `O_APPEND`；
//! - 零堆分配：进程内 [`WasiScratch`] 仅保存 `MAX_OPEN_FDS = 8` 个轻量描述符映射槽（< 128 B），
//!   在 `run_app_with_wasi` 正常返回、`proc_exit` 或异常陷阱退出时通过 [`close_all`] 确定性关闭，
//!   同时由 `service-vfs` 的 `CMD_PROC_EXIT` 生命周期钩子提供进程级兜底回收；
//! - 所有路径严格经 [`normalize_wasi_path`] 约束在 preopen 根（`fd == 3`，`"/"`）之下，阻断 `..`
//!   穿越、前导 `/` 越权与 NUL 注入，并继续接受 `service-vfs` PEP 与七根空间围栏（`ADR-T2`）裁决。

use core::cell::RefCell;

use crate::vfs_protocol::{
    ERR_BADF, ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_MFILE,
    ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_NOTEMPTY, ERR_ROFS, ERR_STORE,
    ERR_SUCCESS, ERR_XDEV, FS_CONTENT_MAX, VFS_OPEN_APPEND, VFS_OPEN_CREAT, VFS_OPEN_EXCL,
    VFS_OPEN_RDONLY, VFS_OPEN_TRUNC, VFS_OPEN_WRONLY, VFS_SEEK_CUR, VFS_SEEK_END, VFS_SEEK_SET,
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
pub const WASI_ESPIPE: u32 = 70;
pub const WASI_EXDEV: u32 = 75;

// ---- WASI Preview 1 文件类型、预打开、标志与权限常量 ----
pub const WASI_FILETYPE_CHARACTER_DEVICE: u8 = 2;
pub const WASI_FILETYPE_DIRECTORY: u8 = 3;
pub const WASI_FILETYPE_REGULAR_FILE: u8 = 4;

pub const WASI_PREOPENTYPE_DIR: u8 = 0;

pub const WASI_FDFLAGS_APPEND: u32 = 1 << 0;

pub const WASI_OFLAGS_CREAT: u32 = 1 << 0;
pub const WASI_OFLAGS_DIRECTORY: u32 = 1 << 1;
pub const WASI_OFLAGS_EXCL: u32 = 1 << 2;
pub const WASI_OFLAGS_TRUNC: u32 = 1 << 3;

pub const WASI_RIGHT_FD_READ: u64 = 1 << 1;
pub const WASI_RIGHT_FD_SEEK: u64 = 1 << 2;
pub const WASI_RIGHT_FD_TELL: u64 = 1 << 5;
pub const WASI_RIGHT_FD_WRITE: u64 = 1 << 6;
pub const WASI_RIGHT_PATH_OPEN: u64 = 1 << 13;
pub const WASI_RIGHT_FD_FILESTAT_GET: u64 = 1 << 21;

pub const WASI_WHENCE_SET: u32 = 0;
pub const WASI_WHENCE_CUR: u32 = 1;
pub const WASI_WHENCE_END: u32 = 2;

pub const WASI_CLOCKID_REALTIME: u32 = 0;
pub const WASI_CLOCKID_MONOTONIC: u32 = 1;

/// 预打开根目录句柄（`0=stdin`, `1=stdout`, `2=stderr`, `3="/"`）。
pub const WASI_PREOPEN_FD: u32 = 3;
/// 动态打开文件的起始句柄号（`4..=11`）。
pub const WASI_FD_BASE: u32 = 4;
/// 同时打开的有状态 VFS 文件描述符槽数上限（与 `FdTable::MAX_FDS_PER_PROC` 对齐）。
pub const MAX_OPEN_FDS: usize = 8;
/// 规范化后绝对路径缓冲上限（`normalize_wasi_path` 额外要求 `< 120`）。
pub const WASI_PATH_MAX: usize = app_fs::PATH_MAX;
const WASI_REL_PATH_LIMIT: usize = 120;
const WASI_ENV_MAX_COUNT: usize = 16;
const WASI_ARGV0: &[u8] = b"wasi";
const VFS_NODE_KIND_DIR: u64 = 2;

/// 有状态 VFS 文件元数据快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WasiFileStat {
    pub kind: u64,
    pub size: u64,
    pub mtime: u64,
}

/// 面向 `wasi_snapshot_preview1` 的有状态 VFS 文件描述符后端接口。
pub trait WasiFdOps {
    fn open(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32>;
    fn close(&mut self, vfs_fd: u32) -> Result<(), u32>;
    fn read_fd(&mut self, vfs_fd: u32, out: &mut [u8]) -> Result<(usize, u64), u32>;
    fn write_fd(&mut self, vfs_fd: u32, data: &[u8]) -> Result<(usize, u64), u32>;
    fn seek_fd(&mut self, vfs_fd: u32, delta: i64, whence: u32) -> Result<u64, u32>;
    fn stat_fd(&mut self, vfs_fd: u32) -> Result<WasiFileStat, u32>;
}

impl<T: WasiFdOps> WasiFdOps for &RefCell<T> {
    fn open(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32> {
        self.borrow_mut().open(path, flags)
    }

    fn close(&mut self, vfs_fd: u32) -> Result<(), u32> {
        self.borrow_mut().close(vfs_fd)
    }

    fn read_fd(&mut self, vfs_fd: u32, out: &mut [u8]) -> Result<(usize, u64), u32> {
        self.borrow_mut().read_fd(vfs_fd, out)
    }

    fn write_fd(&mut self, vfs_fd: u32, data: &[u8]) -> Result<(usize, u64), u32> {
        self.borrow_mut().write_fd(vfs_fd, data)
    }

    fn seek_fd(&mut self, vfs_fd: u32, delta: i64, whence: u32) -> Result<u64, u32> {
        self.borrow_mut().seek_fd(vfs_fd, delta, whence)
    }

    fn stat_fd(&mut self, vfs_fd: u32) -> Result<WasiFileStat, u32> {
        self.borrow_mut().stat_fd(vfs_fd)
    }
}

/// 仅供纯 `env.*` 非 WASI 测试调用方使用的空后端。
pub struct NoWasiFds;

impl WasiFdOps for NoWasiFds {
    fn open(&mut self, _path: &[u8], _flags: u32) -> Result<(u32, u64), u32> {
        Err(ERR_BADF)
    }

    fn close(&mut self, _vfs_fd: u32) -> Result<(), u32> {
        Err(ERR_BADF)
    }

    fn read_fd(&mut self, _vfs_fd: u32, _out: &mut [u8]) -> Result<(usize, u64), u32> {
        Err(ERR_BADF)
    }

    fn write_fd(&mut self, _vfs_fd: u32, _data: &[u8]) -> Result<(usize, u64), u32> {
        Err(ERR_BADF)
    }

    fn seek_fd(&mut self, _vfs_fd: u32, _delta: i64, _whence: u32) -> Result<u64, u32> {
        Err(ERR_BADF)
    }

    fn stat_fd(&mut self, _vfs_fd: u32) -> Result<WasiFileStat, u32> {
        Err(ERR_BADF)
    }
}

/// 单个 WASI 打开句柄映射槽（直接指向 `service-vfs` 的有状态 `OpenFile` `vfs_fd`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WasiFdSlot {
    pub open: bool,
    pub readable: bool,
    pub writable: bool,
    pub append: bool,
    pub vfs_fd: u32,
}

impl WasiFdSlot {
    pub const fn new() -> Self {
        Self {
            open: false,
            readable: false,
            writable: false,
            append: false,
            vfs_fd: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

impl Default for WasiFdSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// 调用方持有的轻量 WASI 描述符表（零数据暂存缓冲，不限制单文件大小）。
pub struct WasiScratch {
    pub fds: [WasiFdSlot; MAX_OPEN_FDS],
}

impl WasiScratch {
    pub const fn new() -> Self {
        Self {
            fds: [const { WasiFdSlot::new() }; MAX_OPEN_FDS],
        }
    }

    /// 启动新模块前复位所有句柄槽位，防止内存池复用残留状态泄漏。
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
    FdSeek,
    FdTell,
    FdClose,
    FdFdstatGet,
    FdFilestatGet,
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
        (b"fd_seek", [I32, I64, I32, I32], [I32]) => Some(WasiFn::FdSeek),
        (b"fd_tell", [I32, I32], [I32]) => Some(WasiFn::FdTell),
        (b"fd_close", [I32], [I32]) => Some(WasiFn::FdClose),
        (b"fd_fdstat_get", [I32, I32], [I32]) => Some(WasiFn::FdFdstatGet),
        (b"fd_filestat_get", [I32, I32], [I32]) => Some(WasiFn::FdFilestatGet),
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

/// 模块正常退出、`proc_exit` 或异常陷阱退出时确定性关闭全部仍处于打开态的 VFS 描述符。
pub fn close_all(scratch: &mut WasiScratch, wasi_fds: &mut dyn WasiFdOps) {
    for slot in scratch.fds.iter_mut() {
        if slot.open {
            let vfs_fd = slot.vfs_fd;
            slot.reset();
            let _ = wasi_fds.close(vfs_fd);
        }
    }
}

fn slot_ref(scratch: &WasiScratch, fd: u32) -> Option<&WasiFdSlot> {
    let idx = fd.checked_sub(WASI_FD_BASE)? as usize;
    let slot = scratch.fds.get(idx)?;
    slot.open.then_some(slot)
}

fn slot_mut(scratch: &mut WasiScratch, fd: u32) -> Option<&mut WasiFdSlot> {
    let idx = fd.checked_sub(WASI_FD_BASE)? as usize;
    let slot = scratch.fds.get_mut(idx)?;
    slot.open.then_some(slot)
}

fn write_filestat(dst: &mut [u8], filetype: u8, size: u64, mtime_ticks: u64) {
    dst.fill(0);
    dst[16] = filetype;
    dst[24..32].copy_from_slice(&1u64.to_le_bytes()); // nlink = 1
    dst[32..40].copy_from_slice(&size.to_le_bytes());
    let mtime_ns = mtime_ticks.saturating_mul(100);
    dst[40..48].copy_from_slice(&mtime_ns.to_le_bytes());
    dst[48..56].copy_from_slice(&mtime_ns.to_le_bytes());
    dst[56..64].copy_from_slice(&mtime_ns.to_le_bytes());
}

/// 执行单次 `wasi_snapshot_preview1` 宿主调用。
#[allow(clippy::too_many_arguments)]
pub fn call(
    func: WasiFn,
    args: &[u64],
    mem: &mut [u8],
    startup_page: &[u8; startup::SIZE],
    input: &mut &[u8],
    scratch: &mut WasiScratch,
    wasi_fds: &mut dyn WasiFdOps,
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
            let mut n = 0usize;
            while let Some(arg) = startup::arg(startup_page, n) {
                argc += 1;
                buf_size += arg.len() + 1;
                n += 1;
            }
            if mem_slice(mem, argv_ptr, argc * 4).is_none()
                || mem_slice(mem, argv_buf_ptr, buf_size).is_none()
            {
                WASI_EFAULT
            } else {
                let mut cur_buf = argv_buf_ptr;
                write_u32(mem, argv_ptr, cur_buf);
                let dst0 = mem_slice_mut(mem, cur_buf, WASI_ARGV0.len() + 1).unwrap();
                dst0[..WASI_ARGV0.len()].copy_from_slice(WASI_ARGV0);
                dst0[WASI_ARGV0.len()] = 0;
                cur_buf += (WASI_ARGV0.len() + 1) as u32;

                for idx in 0..n {
                    let arg = startup::arg(startup_page, idx).unwrap();
                    write_u32(mem, argv_ptr + ((idx + 1) as u32) * 4, cur_buf);
                    let dst = mem_slice_mut(mem, cur_buf, arg.len() + 1).unwrap();
                    dst[..arg.len()].copy_from_slice(arg);
                    dst[arg.len()] = 0;
                    cur_buf += (arg.len() + 1) as u32;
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
                let count = collect_env(startup_page, &mut entries);
                let mut buf_size = 0u32;
                for item in &entries[..count] {
                    buf_size += (item.len() + 1) as u32;
                }
                write_u32(mem, envc_ptr, count as u32);
                write_u32(mem, buf_size_ptr, buf_size);
                WASI_ESUCCESS
            }
        }
        WasiFn::EnvironGet => {
            let env_ptr = args[0] as u32;
            let env_buf_ptr = args[1] as u32;
            let mut entries: [&[u8]; WASI_ENV_MAX_COUNT] = [&[]; WASI_ENV_MAX_COUNT];
            let count = collect_env(startup_page, &mut entries);
            let mut buf_size = 0usize;
            for item in &entries[..count] {
                buf_size += item.len() + 1;
            }
            if mem_slice(mem, env_ptr, count * 4).is_none()
                || mem_slice(mem, env_buf_ptr, buf_size).is_none()
            {
                WASI_EFAULT
            } else {
                let mut cur = env_buf_ptr;
                for (i, item) in entries[..count].iter().enumerate() {
                    write_u32(mem, env_ptr + (i as u32) * 4, cur);
                    let dst = mem_slice_mut(mem, cur, item.len() + 1).unwrap();
                    dst[..item.len()].copy_from_slice(item);
                    dst[item.len()] = 0;
                    cur += (item.len() + 1) as u32;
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
                        } else if let Some(slot) = slot_ref(scratch, fd).copied() {
                            if !slot.writable {
                                WASI_EACCES
                            } else if total_len == 0 {
                                write_u32(mem, nwritten_ptr, 0);
                                WASI_ESUCCESS
                            } else {
                                let mut written_total = 0usize;
                                let mut first_err: Option<u32> = None;
                                'iov_write: for i in 0..iovs_len as usize {
                                    let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                    let mut off = 0usize;
                                    while off < buf_len {
                                        let chunk_len = (buf_len - off).min(FS_CONTENT_MAX);
                                        let start = buf_ptr as usize + off;
                                        match wasi_fds.write_fd(
                                            slot.vfs_fd,
                                            &mem[start..start + chunk_len],
                                        ) {
                                            Ok((n, _)) => {
                                                written_total += n;
                                                off += n;
                                                if n < chunk_len {
                                                    break 'iov_write;
                                                }
                                            }
                                            Err(e) => {
                                                if written_total == 0 {
                                                    first_err = Some(vfs_err_to_wasi(e));
                                                }
                                                break 'iov_write;
                                            }
                                        }
                                    }
                                }
                                if let Some(err) = first_err {
                                    err
                                } else {
                                    write_u32(mem, nwritten_ptr, written_total as u32);
                                    WASI_ESUCCESS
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
                    Ok(total_len) => {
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
                        } else if let Some(slot) = slot_ref(scratch, fd).copied() {
                            if !slot.readable {
                                WASI_EACCES
                            } else if total_len == 0 {
                                write_u32(mem, nread_ptr, 0);
                                WASI_ESUCCESS
                            } else {
                                let mut read_total = 0usize;
                                let mut first_err: Option<u32> = None;
                                'iov_read: for i in 0..iovs_len as usize {
                                    let (buf_ptr, buf_len) = read_iov(mem, iovs_ptr, i).unwrap();
                                    let mut off = 0usize;
                                    while off < buf_len {
                                        let chunk_len = (buf_len - off).min(FS_CONTENT_MAX);
                                        let start = buf_ptr as usize + off;
                                        match wasi_fds.read_fd(
                                            slot.vfs_fd,
                                            &mut mem[start..start + chunk_len],
                                        ) {
                                            Ok((n, _)) => {
                                                read_total += n;
                                                off += n;
                                                if n < chunk_len {
                                                    break 'iov_read;
                                                }
                                            }
                                            Err(e) => {
                                                if read_total == 0 {
                                                    first_err = Some(vfs_err_to_wasi(e));
                                                }
                                                break 'iov_read;
                                            }
                                        }
                                    }
                                }
                                if let Some(err) = first_err {
                                    err
                                } else {
                                    write_u32(mem, nread_ptr, read_total as u32);
                                    WASI_ESUCCESS
                                }
                            }
                        } else {
                            WASI_EBADF
                        }
                    }
                }
            }
        }
        WasiFn::FdSeek => {
            let fd = args[0] as u32;
            let delta = args[1] as i64;
            let whence = args[2] as u32;
            let newoff_ptr = args[3] as u32;
            if mem_slice(mem, newoff_ptr, 8).is_none() {
                WASI_EFAULT
            } else if fd <= 2 {
                WASI_ESPIPE
            } else if let Some(slot) = slot_ref(scratch, fd).copied() {
                let vfs_whence = match whence {
                    WASI_WHENCE_SET => Some(VFS_SEEK_SET),
                    WASI_WHENCE_CUR => Some(VFS_SEEK_CUR),
                    WASI_WHENCE_END => Some(VFS_SEEK_END),
                    _ => None,
                };
                match vfs_whence {
                    None => WASI_EINVAL,
                    Some(w) => match wasi_fds.seek_fd(slot.vfs_fd, delta, w) {
                        Ok(newoff) => {
                            write_u64(mem, newoff_ptr, newoff);
                            WASI_ESUCCESS
                        }
                        Err(e) => vfs_err_to_wasi(e),
                    },
                }
            } else {
                WASI_EBADF
            }
        }
        WasiFn::FdTell => {
            let fd = args[0] as u32;
            let off_ptr = args[1] as u32;
            if mem_slice(mem, off_ptr, 8).is_none() {
                WASI_EFAULT
            } else if fd <= 2 {
                WASI_ESPIPE
            } else if let Some(slot) = slot_ref(scratch, fd).copied() {
                match wasi_fds.seek_fd(slot.vfs_fd, 0, VFS_SEEK_CUR) {
                    Ok(cur) => {
                        write_u64(mem, off_ptr, cur);
                        WASI_ESUCCESS
                    }
                    Err(e) => vfs_err_to_wasi(e),
                }
            } else {
                WASI_EBADF
            }
        }
        WasiFn::FdClose => {
            let fd = args[0] as u32;
            if let Some(slot) = slot_mut(scratch, fd) {
                let vfs_fd = slot.vfs_fd;
                slot.reset();
                match wasi_fds.close(vfs_fd) {
                    Ok(()) => WASI_ESUCCESS,
                    Err(e) => vfs_err_to_wasi(e),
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
                    0 => Some((WASI_FILETYPE_CHARACTER_DEVICE, 0u16, WASI_RIGHT_FD_READ, 0u64)),
                    1 | 2 => Some((WASI_FILETYPE_CHARACTER_DEVICE, 0u16, WASI_RIGHT_FD_WRITE, 0u64)),
                    WASI_PREOPEN_FD => Some((
                        WASI_FILETYPE_DIRECTORY,
                        0u16,
                        WASI_RIGHT_PATH_OPEN | WASI_RIGHT_FD_READ | WASI_RIGHT_FD_WRITE,
                        WASI_RIGHT_FD_READ
                            | WASI_RIGHT_FD_WRITE
                            | WASI_RIGHT_FD_SEEK
                            | WASI_RIGHT_FD_TELL
                            | WASI_RIGHT_FD_FILESTAT_GET,
                    )),
                    _ => slot_ref(scratch, fd).map(|s| {
                        let mut rights =
                            WASI_RIGHT_FD_SEEK | WASI_RIGHT_FD_TELL | WASI_RIGHT_FD_FILESTAT_GET;
                        if s.readable {
                            rights |= WASI_RIGHT_FD_READ;
                        }
                        if s.writable {
                            rights |= WASI_RIGHT_FD_WRITE;
                        }
                        let fdflags = if s.append {
                            WASI_FDFLAGS_APPEND as u16
                        } else {
                            0u16
                        };
                        (WASI_FILETYPE_REGULAR_FILE, fdflags, rights, 0u64)
                    }),
                };
                match meta {
                    Some((ft, fdflags, r_base, r_inh)) => {
                        let dst = mem_slice_mut(mem, stat_ptr, 24).unwrap();
                        dst.fill(0);
                        dst[0] = ft;
                        dst[2..4].copy_from_slice(&fdflags.to_le_bytes());
                        dst[8..16].copy_from_slice(&r_base.to_le_bytes());
                        dst[16..24].copy_from_slice(&r_inh.to_le_bytes());
                        WASI_ESUCCESS
                    }
                    None => WASI_EBADF,
                }
            }
        }
        WasiFn::FdFilestatGet => {
            let fd = args[0] as u32;
            let buf_ptr = args[1] as u32;
            if mem_slice(mem, buf_ptr, 64).is_none() {
                WASI_EFAULT
            } else {
                match fd {
                    0..=2 => {
                        let dst = mem_slice_mut(mem, buf_ptr, 64).unwrap();
                        write_filestat(dst, WASI_FILETYPE_CHARACTER_DEVICE, 0, 0);
                        WASI_ESUCCESS
                    }
                    WASI_PREOPEN_FD => {
                        let dst = mem_slice_mut(mem, buf_ptr, 64).unwrap();
                        write_filestat(dst, WASI_FILETYPE_DIRECTORY, 0, 0);
                        WASI_ESUCCESS
                    }
                    _ => match slot_ref(scratch, fd).copied() {
                        Some(slot) => match wasi_fds.stat_fd(slot.vfs_fd) {
                            Ok(st) => {
                                let ft = if st.kind == VFS_NODE_KIND_DIR {
                                    WASI_FILETYPE_DIRECTORY
                                } else {
                                    WASI_FILETYPE_REGULAR_FILE
                                };
                                let dst = mem_slice_mut(mem, buf_ptr, 64).unwrap();
                                write_filestat(dst, ft, st.size, st.mtime);
                                WASI_ESUCCESS
                            }
                            Err(e) => vfs_err_to_wasi(e),
                        },
                        None => WASI_EBADF,
                    },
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
            let fdflags = args[7] as u32;
            let opened_fd_ptr = args[8] as u32;

            if mem_slice(mem, opened_fd_ptr, 4).is_none() {
                WASI_EFAULT
            } else if dirfd != WASI_PREOPEN_FD {
                WASI_EBADF
            } else if (oflags & WASI_OFLAGS_DIRECTORY) != 0 {
                WASI_EISDIR
            } else if let Some(raw_path) = mem_slice(mem, path_ptr, path_len) {
                let mut norm = [0u8; WASI_PATH_MAX];
                match normalize_wasi_path(raw_path, &mut norm) {
                    Err(e) => e,
                    Ok(norm_len) => {
                        let path = &norm[..norm_len];
                        match scratch.fds.iter().position(|s| !s.open) {
                            None => WASI_ENFILE,
                            Some(idx) => {
                                let is_creat = (oflags & WASI_OFLAGS_CREAT) != 0;
                                let is_excl = (oflags & WASI_OFLAGS_EXCL) != 0;
                                let is_trunc = (oflags & WASI_OFLAGS_TRUNC) != 0;
                                let is_append = (fdflags & WASI_FDFLAGS_APPEND) != 0;
                                let want_write = (rights_base & WASI_RIGHT_FD_WRITE) != 0
                                    || is_creat
                                    || is_trunc
                                    || is_append;
                                let want_read =
                                    (rights_base & WASI_RIGHT_FD_READ) != 0 || !want_write;

                                let mut vfs_flags = 0u32;
                                if want_read {
                                    vfs_flags |= VFS_OPEN_RDONLY;
                                }
                                if want_write {
                                    vfs_flags |= VFS_OPEN_WRONLY;
                                }
                                if is_creat {
                                    vfs_flags |= VFS_OPEN_CREAT;
                                }
                                if is_excl {
                                    vfs_flags |= VFS_OPEN_EXCL;
                                }
                                if is_trunc {
                                    vfs_flags |= VFS_OPEN_TRUNC;
                                }
                                if is_append {
                                    vfs_flags |= VFS_OPEN_APPEND;
                                }

                                match wasi_fds.open(path, vfs_flags) {
                                    Ok((vfs_fd, _initial_size)) => {
                                        // Regular-file path_open rejects directories cleanly (`EISDIR`).
                                        if let Ok(st) = wasi_fds.stat_fd(vfs_fd) {
                                            if st.kind == VFS_NODE_KIND_DIR {
                                                let _ = wasi_fds.close(vfs_fd);
                                                return Ok(WasiOutcome::Continue(Some(sext32(
                                                    WASI_EISDIR,
                                                ))));
                                            }
                                        }
                                        let slot = &mut scratch.fds[idx];
                                        slot.open = true;
                                        slot.readable = want_read;
                                        slot.writable = want_write;
                                        slot.append = is_append;
                                        slot.vfs_fd = vfs_fd;
                                        write_u32(mem, opened_fd_ptr, WASI_FD_BASE + idx as u32);
                                        WASI_ESUCCESS
                                    }
                                    Err(e) => vfs_err_to_wasi(e),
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
            return Ok(WasiOutcome::Exit(args[0] as u32));
        }
    };
    Ok(WasiOutcome::Continue(Some(sext32(errno))))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::wasm::{self, Execution};
    use std::collections::BTreeMap;
    use std::vec;
    use std::vec::Vec;

    /// Host-side mock reproducing `service-vfs` stateful `OpenFile` / `FdTable` semantics.
    struct MockStatefulVfs {
        files: BTreeMap<Vec<u8>, (Vec<u8>, u64)>,
        open_fds: BTreeMap<u32, MockOpenFd>,
        next_fd: u32,
        now_ticks: u64,
    }

    struct MockOpenFd {
        path: Vec<u8>,
        flags: u32,
        cursor: u64,
    }

    impl MockStatefulVfs {
        fn new() -> Self {
            Self {
                files: BTreeMap::new(),
                open_fds: BTreeMap::new(),
                next_fd: 1,
                now_ticks: 5_000,
            }
        }

        fn insert_file(&mut self, path: &[u8], bytes: &[u8]) {
            self.files.insert(path.to_vec(), (bytes.to_vec(), self.now_ticks));
        }

        fn file_bytes(&self, path: &[u8]) -> Option<&[u8]> {
            self.files.get(path).map(|(b, _)| b.as_slice())
        }
    }

    impl WasiFdOps for MockStatefulVfs {
        fn open(&mut self, path: &[u8], flags: u32) -> Result<(u32, u64), u32> {
            if path.starts_with(b"/safe/") {
                return Err(ERR_CAP_DENIED);
            }
            let is_ro_mount = path.starts_with(b"/trash/") || path.starts_with(b"/bin/");
            let mutates = (flags & (VFS_OPEN_WRONLY | VFS_OPEN_CREAT | VFS_OPEN_TRUNC)) != 0;
            if is_ro_mount && mutates {
                return Err(ERR_ROFS);
            }
            let exists = self.files.contains_key(path);
            if exists && (flags & VFS_OPEN_CREAT) != 0 && (flags & VFS_OPEN_EXCL) != 0 {
                return Err(ERR_EXISTS);
            }
            if !exists {
                if (flags & VFS_OPEN_CREAT) == 0 {
                    return Err(ERR_NOENT);
                }
                self.files.insert(path.to_vec(), (Vec::new(), self.now_ticks));
            } else if (flags & VFS_OPEN_TRUNC) != 0 {
                if let Some((buf, mt)) = self.files.get_mut(path) {
                    buf.clear();
                    *mt = self.now_ticks;
                }
            }
            let size = self.files[path].0.len() as u64;
            let fd = self.next_fd;
            self.next_fd += 1;
            self.open_fds.insert(
                fd,
                MockOpenFd {
                    path: path.to_vec(),
                    flags,
                    cursor: 0,
                },
            );
            Ok((fd, size))
        }

        fn close(&mut self, vfs_fd: u32) -> Result<(), u32> {
            self.open_fds.remove(&vfs_fd).map(|_| ()).ok_or(ERR_BADF)
        }

        fn read_fd(&mut self, vfs_fd: u32, out: &mut [u8]) -> Result<(usize, u64), u32> {
            let of = self.open_fds.get_mut(&vfs_fd).ok_or(ERR_BADF)?;
            if (of.flags & VFS_OPEN_RDONLY) == 0 {
                return Err(ERR_BADF);
            }
            let (data, _) = self.files.get(&of.path).ok_or(ERR_NOENT)?;
            if of.cursor >= data.len() as u64 {
                return Ok((0, of.cursor));
            }
            let start = of.cursor as usize;
            let n = out.len().min(data.len() - start);
            out[..n].copy_from_slice(&data[start..start + n]);
            of.cursor += n as u64;
            Ok((n, of.cursor))
        }

        fn write_fd(&mut self, vfs_fd: u32, incoming: &[u8]) -> Result<(usize, u64), u32> {
            let of = self.open_fds.get_mut(&vfs_fd).ok_or(ERR_BADF)?;
            if (of.flags & VFS_OPEN_WRONLY) == 0 {
                return Err(ERR_BADF);
            }
            let (data, mt) = self.files.get_mut(&of.path).ok_or(ERR_NOENT)?;
            let pos = if (of.flags & VFS_OPEN_APPEND) != 0 {
                data.len()
            } else {
                of.cursor as usize
            };
            let end = pos + incoming.len();
            if end > data.len() {
                data.resize(end, 0);
            }
            data[pos..end].copy_from_slice(incoming);
            *mt = self.now_ticks;
            of.cursor = end as u64;
            Ok((incoming.len(), of.cursor))
        }

        fn seek_fd(&mut self, vfs_fd: u32, delta: i64, whence: u32) -> Result<u64, u32> {
            let of = self.open_fds.get_mut(&vfs_fd).ok_or(ERR_BADF)?;
            let size = self.files.get(&of.path).map(|(b, _)| b.len() as i128).unwrap_or(0);
            let base = match whence {
                VFS_SEEK_SET => 0i128,
                VFS_SEEK_CUR => of.cursor as i128,
                VFS_SEEK_END => size,
                _ => return Err(ERR_INVALID_ARG),
            };
            let next = base + i128::from(delta);
            if next < 0 {
                return Err(ERR_INVALID_ARG);
            }
            of.cursor = next as u64;
            Ok(of.cursor)
        }

        fn stat_fd(&mut self, vfs_fd: u32) -> Result<WasiFileStat, u32> {
            let of = self.open_fds.get(&vfs_fd).ok_or(ERR_BADF)?;
            let (data, mt) = self.files.get(&of.path).ok_or(ERR_NOENT)?;
            Ok(WasiFileStat {
                kind: 1,
                size: data.len() as u64,
                mtime: *mt,
            })
        }
    }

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
        let mut isec = Vec::new();
        push_u32_leb(&mut isec, imports.len() as u32);
        for (field, ty_idx) in imports {
            let mod_name = b"wasi_snapshot_preview1";
            push_u32_leb(&mut isec, mod_name.len() as u32);
            isec.extend_from_slice(mod_name);
            push_u32_leb(&mut isec, field.len() as u32);
            isec.extend_from_slice(field);
            isec.push(0);
            push_u32_leb(&mut isec, *ty_idx as u32);
        }
        push_section(&mut m, 2, &isec);
        let mut fsec = vec![1];
        push_u32_leb(&mut fsec, start_type as u32);
        push_section(&mut m, 3, &fsec);
        push_section(&mut m, 5, &[1, 0, 1]);
        let mut esec = Vec::new();
        esec.push(1);
        esec.push(6);
        esec.extend_from_slice(b"_start");
        esec.push(0);
        push_u32_leb(&mut esec, imports.len() as u32);
        push_section(&mut m, 7, &esec);
        let mut csec = vec![1];
        push_u32_leb(&mut csec, body.len() as u32);
        csec.extend_from_slice(body);
        push_section(&mut m, 10, &csec);
        if !data.is_empty() {
            let mut dsec = Vec::new();
            push_u32_leb(&mut dsec, data.len() as u32);
            for (addr, bytes) in data {
                dsec.push(0);
                dsec.push(0x41);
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
        let types: &[(&[u8], &[u8])] = &[
            (&[], &[]),
            (&[0x7F, 0x7F], &[0x7F]),
            (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            (&[0x7F, 0x7E, 0x7F], &[0x7F]),
            (&[], &[0x7F]),
            (&[0x7F], &[]),
        ];
        let imports: &[(&[u8], usize)] = &[
            (b"args_sizes_get", 1),
            (b"args_get", 1),
            (b"environ_sizes_get", 1),
            (b"environ_get", 1),
            (b"fd_write", 2),
            (b"clock_time_get", 3),
            (b"sched_yield", 4),
            (b"proc_exit", 5),
        ];
        let mut iov = [0u8; 8];
        iov[0..4].copy_from_slice(&16u32.to_le_bytes());
        iov[4..8].copy_from_slice(&3u32.to_le_bytes());

        let push_c32 = |b: &mut Vec<u8>, v: i32| {
            b.push(0x41);
            push_i64_leb(b, i64::from(v));
        };

        let mut body = vec![0];
        push_c32(&mut body, 64);
        push_c32(&mut body, 68);
        body.extend_from_slice(&[0x10, 0, 0x1A]);
        push_c32(&mut body, 128);
        push_c32(&mut body, 256);
        body.extend_from_slice(&[0x10, 1, 0x1A]);
        push_c32(&mut body, 72);
        push_c32(&mut body, 76);
        body.extend_from_slice(&[0x10, 2, 0x1A]);
        push_c32(&mut body, 512);
        push_c32(&mut body, 640);
        body.extend_from_slice(&[0x10, 3, 0x1A]);
        push_c32(&mut body, 1);
        body.extend_from_slice(&[0x42, 0]);
        push_c32(&mut body, 80);
        body.extend_from_slice(&[0x10, 5, 0x1A]);
        body.extend_from_slice(&[0x10, 6, 0x1A]);
        push_c32(&mut body, 1);
        push_c32(&mut body, 0);
        push_c32(&mut body, 1);
        push_c32(&mut body, 96);
        body.extend_from_slice(&[0x10, 4, 0x1A]);
        push_c32(&mut body, 42);
        body.extend_from_slice(&[0x10, 7, 0x00, 0x0B]);

        let bytes = build_wasi_module(types, imports, 0, &body, &[(0, &iov), (16, b"HI!")]);
        let module = wasm::parse(&bytes).unwrap();
        let startup_page = make_startup(&[b"greet", b"world"], &[(b"MODE", b"wasi")]);

        let mut vs = [0u64; 64];
        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let mut no_fds = NoWasiFds;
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
            &mut no_fds,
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
        assert_eq!(u32::from_le_bytes(mem[64..68].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(mem[68..72].try_into().unwrap()), 17);
        assert_eq!(&mem[256..273], b"wasi\0greet\0world\0");
        assert_eq!(u32::from_le_bytes(mem[72..76].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(mem[76..80].try_into().unwrap()), 10);
        assert_eq!(&mem[640..650], b"MODE=wasi\0");
        assert_eq!(u64::from_le_bytes(mem[80..88].try_into().unwrap()), 12_345_600);
        assert_eq!(u32::from_le_bytes(mem[96..100].try_into().unwrap()), 3);
    }

    #[test]
    fn wasi_stdin_echo_to_stdout() {
        let types: &[(&[u8], &[u8])] = &[(&[], &[]), (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F])];
        let imports: &[(&[u8], usize)] = &[(b"fd_read", 1), (b"fd_write", 1)];
        let mut riov = [0u8; 8];
        riov[0..4].copy_from_slice(&64u32.to_le_bytes());
        riov[4..8].copy_from_slice(&32u32.to_le_bytes());

        let push_c32 = |b: &mut Vec<u8>, v: i32| {
            b.push(0x41);
            push_i64_leb(b, i64::from(v));
        };

        let mut body = vec![0];
        push_c32(&mut body, 0);
        push_c32(&mut body, 0);
        push_c32(&mut body, 1);
        push_c32(&mut body, 16);
        body.extend_from_slice(&[0x10, 0, 0x1A]);
        push_c32(&mut body, 32);
        push_c32(&mut body, 64);
        body.extend_from_slice(&[0x36, 2, 0]);
        push_c32(&mut body, 36);
        push_c32(&mut body, 16);
        body.extend_from_slice(&[0x28, 2, 0, 0x36, 2, 0]);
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
        let mut no_fds = NoWasiFds;
        let mut out = Vec::new();

        let exec = wasm::run_app_with_wasi(
            &module,
            &bytes,
            &mut vs,
            &mut mem,
            &[0; startup::SIZE],
            b"hello-stdin!",
            &mut scratch,
            &mut no_fds,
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
        assert_eq!(
            exec,
            Execution {
                instructions: exec.instructions,
                status: 0,
            }
        );
        assert_eq!(out, b"hello-stdin!");
    }

    #[test]
    fn wasi_preopen_path_open_read_write_and_adversarial_confinement() {
        let mut mock_vfs = MockStatefulVfs::new();
        mock_vfs.insert_file(b"/data/note.txt", b"initial-note");

        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let startup_page = [0u8; startup::SIZE];
        let mut stdin: &[u8] = &[];
        let mut out = Vec::new();
        let mut host = AppHost {
            vfs: &mut |_, _, _| Err(ERR_INVALID_ARG),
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
                          wasi_fds: &mut MockStatefulVfs,
                          host: &mut AppHost<'_>|
         -> u32 {
            match call(
                func,
                args,
                mem,
                &startup_page,
                &mut stdin,
                scratch,
                wasi_fds,
                host,
            )
            .unwrap()
            {
                WasiOutcome::Continue(Some(v)) => v as u32,
                other => panic!("unexpected outcome {other:?}"),
            }
        };

        assert_eq!(
            invoke(WasiFn::FdPrestatGet, &[3, 0], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(mem[0], WASI_PREOPENTYPE_DIR);
        assert_eq!(u32::from_le_bytes(mem[4..8].try_into().unwrap()), 1);
        assert_eq!(
            invoke(WasiFn::FdPrestatDirName, &[3, 16, 1], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(mem[16], b'/');
        assert_eq!(
            invoke(WasiFn::FdPrestatGet, &[4, 0], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EBADF
        );

        assert_eq!(
            invoke(WasiFn::FdFdstatGet, &[3, 32], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(mem[32], WASI_FILETYPE_DIRECTORY);
        assert_eq!(
            invoke(WasiFn::FdFdstatGet, &[9, 32], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EBADF
        );

        mem[100..113].copy_from_slice(b"data/note.txt");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[3, 0, 100, 13, 0, WASI_RIGHT_FD_READ, 0, 0, 200],
                &mut mem,
                &mut scratch,
                &mut mock_vfs,
                &mut host
            ),
            WASI_ESUCCESS
        );
        let rfd = u32::from_le_bytes(mem[200..204].try_into().unwrap());
        assert_eq!(rfd, 4);

        mem[240..244].copy_from_slice(&300u32.to_le_bytes());
        mem[244..248].copy_from_slice(&32u32.to_le_bytes());
        assert_eq!(
            invoke(WasiFn::FdRead, &[rfd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(u32::from_le_bytes(mem[250..254].try_into().unwrap()), 12);
        assert_eq!(&mem[300..312], b"initial-note");
        assert_eq!(
            invoke(WasiFn::FdClose, &[rfd as u64], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(
            invoke(WasiFn::FdClose, &[rfd as u64], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EBADF
        );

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
                &mut mock_vfs,
                &mut host
            ),
            WASI_ESUCCESS
        );
        let wfd = u32::from_le_bytes(mem[200..204].try_into().unwrap());
        mem[400..407].copy_from_slice(b"written");
        mem[240..244].copy_from_slice(&400u32.to_le_bytes());
        mem[244..248].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(
            invoke(WasiFn::FdWrite, &[wfd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(
            invoke(WasiFn::FdClose, &[wfd as u64], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );

        mem[100..113].copy_from_slice(b"../etc/passwd");
        assert_eq!(
            invoke(WasiFn::PathOpen, &[3, 0, 100, 13, 0, WASI_RIGHT_FD_READ, 0, 0, 200], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EACCES
        );
        mem[100..112].copy_from_slice(b"trash/ws/foo");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[3, 0, 100, 12, (WASI_OFLAGS_CREAT | WASI_OFLAGS_TRUNC) as u64, WASI_RIGHT_FD_WRITE, 0, 0, 200],
                &mut mem,
                &mut scratch,
                &mut mock_vfs,
                &mut host
            ),
            WASI_EROFS
        );
        mem[100..112].copy_from_slice(b"safe/key.txt");
        assert_eq!(
            invoke(WasiFn::PathOpen, &[3, 0, 100, 12, 0, WASI_RIGHT_FD_READ, 0, 0, 200], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EACCES
        );
        assert_eq!(
            invoke(WasiFn::FdWrite, &[1, 65532, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EFAULT
        );
        mem[240..244].copy_from_slice(&65530u32.to_le_bytes());
        mem[244..248].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(
            invoke(WasiFn::FdWrite, &[1, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_EFAULT
        );
        drop(host);
        assert!(out.is_empty());
        assert_eq!(mock_vfs.file_bytes(b"/tmp/new.txt"), Some(&b"written"[..]));
    }

    #[test]
    fn wasi_stateful_streaming_40kib_seek_tell_filestat_append_and_close_all() {
        let mut mock_vfs = MockStatefulVfs::new();
        let mut mem = vec![0u8; 65536];
        let mut scratch = WasiScratch::new();
        let startup_page = [0u8; startup::SIZE];
        let mut stdin: &[u8] = &[];
        let mut host = AppHost {
            vfs: &mut |_, _, _| Err(ERR_INVALID_ARG),
            print: &mut |_| {},
            monotonic_ticks: &mut || 5_000,
            yield_now: &mut || {},
            ws_send: &mut |_, _| Ok(()),
            ws_recv: &mut |_| Err(shared::Error::NoData),
        };

        let mut invoke = |func: WasiFn,
                          args: &[u64],
                          mem: &mut [u8],
                          scratch: &mut WasiScratch,
                          wasi_fds: &mut MockStatefulVfs,
                          host: &mut AppHost<'_>|
         -> u32 {
            match call(
                func,
                args,
                mem,
                &startup_page,
                &mut stdin,
                scratch,
                wasi_fds,
                host,
            )
            .unwrap()
            {
                WasiOutcome::Continue(Some(v)) => v as u32,
                other => panic!("unexpected outcome {other:?}"),
            }
        };

        // `fd_seek` / `fd_tell` on stdio return `WASI_ESPIPE`.
        assert_eq!(
            invoke(WasiFn::FdSeek, &[1, 0, 0, 64], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESPIPE
        );
        assert_eq!(
            invoke(WasiFn::FdTell, &[0, 64], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESPIPE
        );

        // Open `data/big40k.bin` RW + CREAT + TRUNC and stream 10 × 4 KiB = 40,960 B (> 32 KiB, 10x old 4 KiB cap!).
        mem[100..115].copy_from_slice(b"data/big40k.bin");
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[
                    3,
                    0,
                    100,
                    15,
                    (WASI_OFLAGS_CREAT | WASI_OFLAGS_TRUNC) as u64,
                    WASI_RIGHT_FD_READ | WASI_RIGHT_FD_WRITE,
                    0,
                    0,
                    200,
                ],
                &mut mem,
                &mut scratch,
                &mut mock_vfs,
                &mut host,
            ),
            WASI_ESUCCESS
        );
        let fd = u32::from_le_bytes(mem[200..204].try_into().unwrap());

        for chunk_idx in 0..10u8 {
            mem[4096..8192].fill(b'A' + chunk_idx);
            mem[240..244].copy_from_slice(&4096u32.to_le_bytes());
            mem[244..248].copy_from_slice(&4096u32.to_le_bytes());
            assert_eq!(
                invoke(WasiFn::FdWrite, &[fd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
                WASI_ESUCCESS
            );
            assert_eq!(u32::from_le_bytes(mem[250..254].try_into().unwrap()), 4096);
        }

        // `fd_tell` == 40,960 and `fd_filestat_get` size == 40,960!
        assert_eq!(
            invoke(WasiFn::FdTell, &[fd as u64, 260], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(u64::from_le_bytes(mem[260..268].try_into().unwrap()), 40_960);

        assert_eq!(
            invoke(WasiFn::FdFilestatGet, &[fd as u64, 300], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(mem[300 + 16], WASI_FILETYPE_REGULAR_FILE);
        assert_eq!(u64::from_le_bytes(mem[300 + 32..300 + 40].try_into().unwrap()), 40_960);
        assert_eq!(u64::from_le_bytes(mem[300 + 48..300 + 56].try_into().unwrap()), 500_000);

        // `fd_seek(fd, 5 * 4096 - 2, WHENCE_SET)` -> spans chunk 4 ('E') and chunk 5 ('F')!
        assert_eq!(
            invoke(
                WasiFn::FdSeek,
                &[fd as u64, (5 * 4096 - 2) as u64, WASI_WHENCE_SET as u64, 260],
                &mut mem,
                &mut scratch,
                &mut mock_vfs,
                &mut host,
            ),
            WASI_ESUCCESS
        );
        assert_eq!(u64::from_le_bytes(mem[260..268].try_into().unwrap()), 20_478);

        mem[240..244].copy_from_slice(&9000u32.to_le_bytes());
        mem[244..248].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            invoke(WasiFn::FdRead, &[fd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(&mem[9000..9004], b"EEFF");

        // Open a second handle with `WASI_FDFLAGS_APPEND` and append 4 bytes at EOF regardless of seek 0.
        assert_eq!(
            invoke(
                WasiFn::PathOpen,
                &[
                    3,
                    0,
                    100,
                    15,
                    0,
                    WASI_RIGHT_FD_WRITE,
                    0,
                    WASI_FDFLAGS_APPEND as u64,
                    204,
                ],
                &mut mem,
                &mut scratch,
                &mut mock_vfs,
                &mut host,
            ),
            WASI_ESUCCESS
        );
        let afd = u32::from_le_bytes(mem[204..208].try_into().unwrap());
        mem[9100..9104].copy_from_slice(b"TAIL");
        mem[240..244].copy_from_slice(&9100u32.to_le_bytes());
        mem[244..248].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            invoke(WasiFn::FdWrite, &[afd as u64, 240, 1, 250], &mut mem, &mut scratch, &mut mock_vfs, &mut host),
            WASI_ESUCCESS
        );
        assert_eq!(mock_vfs.file_bytes(b"/data/big40k.bin").unwrap().len(), 40_964);
        assert_eq!(&mock_vfs.file_bytes(b"/data/big40k.bin").unwrap()[40_960..], b"TAIL");

        // Leave both `fd` and `afd` open and verify `close_all` deterministically closes all VFS descriptors!
        assert_eq!(mock_vfs.open_fds.len(), 2);
        close_all(&mut scratch, &mut mock_vfs);
        assert!(mock_vfs.open_fds.is_empty());
    }
}
