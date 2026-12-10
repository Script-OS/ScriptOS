//! 双轨 SDK 与 VFS 共用的文件操作与工作块约定。

pub const WORK_VA: usize = 0x7000_0000;
pub const PATH_MAX: usize = 128;
pub const CAPACITY: usize = 48 * 1024 - 512;
pub const LIST: u8 = 1;
pub const READ: u8 = 3;
pub const WRITE: u8 = 4;
pub const SET_SYNC_CLASS: u8 = 23;
pub const GET_SYNC_CLASS: u8 = 24;
pub const SYNC_CLASS_SYNC: u32 = 0;
pub const SYNC_CLASS_LOCAL_ONLY: u32 = 1;
pub const NO_SPACE: u32 = 5;
pub const BAD_PATH: u32 = 6;
pub const INVALID: u32 = 8;
pub const NAME_TOO_LONG: u32 = 10;

pub fn check_path(path: &[u8]) -> Result<(), u32> {
    if path.len() > PATH_MAX {
        return Err(NAME_TOO_LONG);
    }
    if !path.starts_with(b"/") || path.contains(&0) || core::str::from_utf8(path).is_err() {
        return Err(BAD_PATH);
    }
    Ok(())
}
