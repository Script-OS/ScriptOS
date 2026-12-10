//! 工作区 VFS。路径为绝对 UTF-8 字节串，错误值沿用 VFS 错误码。

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;
    use shared::app_fs::NO_SPACE;
    use std::{
        env, process,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn whole_results_fit_or_leave_the_destination_intact() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(std::format!("scriptos-fs-{}-{nonce}", process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("data");
        let path = file.as_os_str().as_encoded_bytes();
        let directory = dir.as_os_str().as_encoded_bytes();
        let mut out = [0xa5; 8];
        assert_eq!(write(path, b"a\0b"), Ok(3));
        assert_eq!(read(path, &mut out[..2]), Err(NO_SPACE));
        assert_eq!(list(directory, &mut out[..2]), Err(NO_SPACE));
        assert_eq!(out, [0xa5; 8]);
        assert_eq!(read(path, &mut out), Ok(3));
        assert_eq!(&out[..3], b"a\0b");
        assert_eq!(list(directory, &mut out), Ok(5));
        assert_eq!(&out[..5], b"data\n");
        assert_eq!(write(path, b""), Ok(0));
        assert_eq!(read(path, &mut []), Ok(0));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn sync_class_prefix_and_override_on_host() {
        assert_eq!(get_sync_class(b"/data/doc.txt"), Ok(false));
        assert_eq!(set_sync_class(b"/data/cache", true), Ok(()));
        assert_eq!(get_sync_class(b"/data/cache"), Ok(true));
        assert_eq!(get_sync_class(b"/data/cache/draft.tmp"), Ok(true));
        assert_eq!(get_sync_class(b"/data/cache2/doc.txt"), Ok(false));
        assert_eq!(set_sync_class(b"/data/cache/keep.txt", false), Ok(()));
        assert_eq!(get_sync_class(b"/data/cache/keep.txt"), Ok(false));
        assert_eq!(get_sync_class(b"/data/cache/other.tmp"), Ok(true));
        assert_eq!(
            set_sync_class(b"relative/bad", true),
            Err(shared::app_fs::BAD_PATH)
        );
    }
}

/// 读取整个文件。缓冲区不足时返回空间不足，保留调用方缓冲区的原内容。
#[inline]
pub fn read(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
    platform::read(path, out)
}

/// 创建或替换文件，空切片写出零字节文件。
#[inline]
pub fn write(path: &[u8], bytes: &[u8]) -> Result<usize, u32> {
    platform::write(path, bytes)
}

/// 将目录条目逐行写入缓冲区，目录名附 `/`。返回完整结果的字节数。
#[inline]
pub fn list(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
    platform::list(path, out)
}

/// 设置路径的同步分类标记：`local_only = true` 表示仅保留本地，不纳入离线归档与跨节点同步。
#[inline]
pub fn set_sync_class(path: &[u8], local_only: bool) -> Result<(), u32> {
    platform::set_sync_class(path, local_only)
}

/// 查询路径生效的同步分类：`true` 表示 `LocalOnly`，`false` 表示 `Sync`（默认）。
#[inline]
pub fn get_sync_class(path: &[u8]) -> Result<bool, u32> {
    platform::get_sync_class(path)
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
mod platform {
    use sos_services::app_vfs::Client;

    static mut CLIENT: Client = Client::new();

    // 每个前台应用实例只有一条执行线程，每次调用返回后归还借用。
    pub(super) fn read(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        unsafe { (&mut *(&raw mut CLIENT)).read(path, out) }
    }
    pub(super) fn write(path: &[u8], bytes: &[u8]) -> Result<usize, u32> {
        unsafe { (&mut *(&raw mut CLIENT)).write(path, bytes) }
    }
    pub(super) fn list(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        unsafe { (&mut *(&raw mut CLIENT)).list(path, out) }
    }
    pub(super) fn set_sync_class(path: &[u8], local_only: bool) -> Result<(), u32> {
        unsafe { (&mut *(&raw mut CLIENT)).set_sync_class(path, local_only) }
    }
    pub(super) fn get_sync_class(path: &[u8]) -> Result<bool, u32> {
        unsafe { (&mut *(&raw mut CLIENT)).get_sync_class(path) }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
mod platform {
    use shared::app_fs::{
        GET_SYNC_CLASS, LIST, READ, SET_SYNC_CLASS, SYNC_CLASS_LOCAL_ONLY, SYNC_CLASS_SYNC, WRITE,
    };

    #[link(wasm_import_module = "env")]
    extern "C" {
        fn vfs(op: u32, path: *const u8, path_len: usize, data: usize, len: usize) -> i32;
    }

    fn request(op: u8, path: &[u8], data: usize, len: usize) -> Result<usize, u32> {
        let result = unsafe { vfs(u32::from(op), path.as_ptr(), path.len(), data, len) };
        if result < 0 {
            Err(result.unsigned_abs())
        } else {
            Ok(result as usize)
        }
    }
    pub(super) fn read(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        request(READ, path, out.as_mut_ptr() as usize, out.len())
    }
    pub(super) fn write(path: &[u8], bytes: &[u8]) -> Result<usize, u32> {
        request(WRITE, path, bytes.as_ptr() as usize, bytes.len())
    }
    pub(super) fn list(path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        request(LIST, path, out.as_mut_ptr() as usize, out.len())
    }
    pub(super) fn set_sync_class(path: &[u8], local_only: bool) -> Result<(), u32> {
        let flag = [if local_only {
            SYNC_CLASS_LOCAL_ONLY as u8
        } else {
            SYNC_CLASS_SYNC as u8
        }];
        request(SET_SYNC_CLASS, path, flag.as_ptr() as usize, flag.len())?;
        Ok(())
    }
    pub(super) fn get_sync_class(path: &[u8]) -> Result<bool, u32> {
        Ok(request(GET_SYNC_CLASS, path, 0, 0)? != 0)
    }
}

#[cfg(not(target_os = "none"))]
mod platform {
    use shared::app_fs::{self, CAPACITY, NO_SPACE};
    use std::{cell::RefCell, fs, io, path::Path, string::String, vec::Vec};

    std::thread_local! {
        static HOST_SYNC_MARKERS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    }

    fn normalize_host_path(bytes: &[u8]) -> Result<String, u32> {
        app_fs::check_path(bytes)?;
        let s = core::str::from_utf8(bytes).map_err(|_| app_fs::BAD_PATH)?;
        let trimmed = if s.len() > 1 {
            s.strip_suffix('/').unwrap_or(s)
        } else {
            s
        };
        Ok(String::from(trimmed))
    }

    pub(super) fn set_sync_class(name: &[u8], local_only: bool) -> Result<(), u32> {
        let norm = normalize_host_path(name)?;
        HOST_SYNC_MARKERS.with(|cell| {
            let mut list = cell.borrow_mut();
            match list.binary_search_by(|(p, _)| p.as_str().cmp(norm.as_str())) {
                Ok(idx) => list[idx].1 = local_only,
                Err(idx) => list.insert(idx, (norm, local_only)),
            }
        });
        Ok(())
    }

    pub(super) fn get_sync_class(name: &[u8]) -> Result<bool, u32> {
        let norm = normalize_host_path(name)?;
        Ok(HOST_SYNC_MARKERS.with(|cell| {
            let list = cell.borrow();
            let mut best_len = 0usize;
            let mut best_val = false;
            for (rule, val) in list.iter() {
                let matches = if rule == "/" {
                    norm.starts_with('/')
                } else {
                    norm == *rule
                        || (norm.len() > rule.len()
                            && norm.starts_with(rule.as_str())
                            && norm.as_bytes()[rule.len()] == b'/')
                };
                if matches && rule.len() >= best_len {
                    best_len = rule.len();
                    best_val = *val;
                }
            }
            best_val
        }))
    }

    fn path(bytes: &[u8]) -> Result<&Path, u32> {
        app_fs::check_path(bytes)?;
        Ok(Path::new(
            core::str::from_utf8(bytes).map_err(|_| app_fs::BAD_PATH)?,
        ))
    }
    fn code(err: io::Error) -> u32 {
        use io::ErrorKind::*;
        match err.kind() {
            NotFound => 1,
            IsADirectory => 2,
            NotADirectory => 3,
            AlreadyExists => 4,
            StorageFull => NO_SPACE,
            PermissionDenied => 7,
            ReadOnlyFilesystem => 11,
            _ => 9,
        }
    }
    fn deliver(bytes: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        let n = bytes.len();
        if n > CAPACITY {
            return Err(NO_SPACE);
        }
        out.get_mut(..n).ok_or(NO_SPACE)?.copy_from_slice(bytes);
        Ok(n)
    }
    pub(super) fn read(name: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        use io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path(name)?)
            .map_err(code)?
            .take(CAPACITY as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(code)?;
        if bytes.len() > CAPACITY {
            return Err(app_fs::NAME_TOO_LONG);
        }
        deliver(&bytes, out)
    }
    pub(super) fn write(name: &[u8], bytes: &[u8]) -> Result<usize, u32> {
        let path = path(name)?;
        if bytes.len() > CAPACITY {
            return Err(NO_SPACE);
        }
        fs::write(path, bytes).map_err(code)?;
        Ok(bytes.len())
    }
    pub(super) fn list(name: &[u8], out: &mut [u8]) -> Result<usize, u32> {
        let mut bytes = Vec::new();
        for entry in fs::read_dir(path(name)?).map_err(code)? {
            let entry = entry.map_err(code)?;
            bytes.extend_from_slice(entry.file_name().as_encoded_bytes());
            if entry.file_type().map_err(code)?.is_dir() {
                bytes.push(b'/');
            }
            bytes.push(b'\n');
            if bytes.len() > out.len() || bytes.len() > CAPACITY {
                return Err(NO_SPACE);
            }
        }
        deliver(&bytes, out)
    }
}
