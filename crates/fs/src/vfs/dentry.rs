//! VFS `Dentry` & canonical path resolution (`link_path_walk` equivalent).
//!
//! Centralizes path syntax validation, mount prefix stripping, parent/leaf splitting,
//! and component-by-component directory traversal so concrete filesystems and IPC handlers
//! never duplicate string parsing rules.

use alloc::string::String;

use super::inode::{InodeRef, NodeKind, VfsError};
use super::superblock::{FileSystem, FsFlags};

/// Default maximum canonical VFS path length in bytes.
pub const VFS_PATH_MAX: usize = 128;

/// Resolved directory entry binding a canonical path, mount context, and live `InodeRef`.
#[derive(Clone)]
pub struct Dentry {
    pub mount_id: u16,
    pub mount_flags: FsFlags,
    pub abs_path: String,
    pub rel_path: String,
    pub inode: InodeRef,
}

impl Dentry {
    #[inline]
    pub fn is_readonly(&self) -> bool {
        self.mount_flags.contains(FsFlags::RDONLY)
    }
}

/// Validate a canonical absolute VFS path:
/// - Must start with `'/'` and contain no NUL bytes;
/// - Length must not exceed `max_len` (`VfsError::NameTooLong`);
/// - Must not end with `'/'` unless `path == "/"`;
/// - Must contain no empty (`"//"`), `"."`, or `".."` components (`VfsError::BadPath`).
pub fn validate_abs_path(path: &str, max_len: usize) -> Result<(), VfsError> {
    if path.is_empty() || !path.starts_with('/') || path.as_bytes().contains(&0) {
        return Err(VfsError::BadPath);
    }
    if path.len() > max_len {
        return Err(VfsError::NameTooLong);
    }
    if path == "/" {
        return Ok(());
    }
    if path.ends_with('/') {
        return Err(VfsError::BadPath);
    }
    for comp in path[1..].split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(VfsError::BadPath);
        }
    }
    Ok(())
}

/// Validate a single directory entry component name.
#[inline]
pub fn validate_component(name: &str) -> Result<(), VfsError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.as_bytes().contains(&0)
    {
        return Err(VfsError::BadPath);
    }
    Ok(())
}

/// Strip `mountpoint` prefix from canonical `abs`, returning a mount-relative absolute path
/// (`"/"` or `"/a/b"`), or `None` if `abs` does not lie under `mountpoint` on a `/` boundary.
pub fn strip_mount<'a>(abs: &'a str, mountpoint: &str) -> Option<&'a str> {
    if mountpoint == "/" {
        return if abs.starts_with('/') {
            Some(abs)
        } else {
            None
        };
    }
    if abs == mountpoint {
        return Some("/");
    }
    let rest = abs.strip_prefix(mountpoint)?;
    if rest.starts_with('/') {
        Some(rest)
    } else {
        None
    }
}

/// Split a mount-relative or canonical absolute path (`"/a/b"`) into `(parent, leaf_name)`.
/// Returns `None` for `"/"` or non-absolute paths.
pub fn parent_and_name(path: &str) -> Option<(&str, &str)> {
    if path == "/" || !path.starts_with('/') {
        return None;
    }
    match path.rfind('/') {
        Some(0) => Some(("/", &path[1..])),
        Some(idx) => Some((&path[..idx], &path[idx + 1..])),
        None => None,
    }
}

/// Join a canonical absolute directory path (`"/"` or `"/a"`) with a single component or
/// mount-relative path (`"b"` or `"/b/c"`).
pub fn join_path(base: &str, suffix: &str) -> String {
    let trimmed = suffix.strip_prefix('/').unwrap_or(suffix);
    if trimmed.is_empty() {
        return String::from(base);
    }
    if base == "/" {
        alloc::format!("/{trimmed}")
    } else {
        alloc::format!("{base}/{trimmed}")
    }
}

/// Walk mount-relative path `rel` (`"/"` or `"/a/b"`) inside a single `FileSystem` via `lookup`.
pub fn walk_fs(fs: &dyn FileSystem, rel: &str) -> Result<InodeRef, VfsError> {
    if rel.is_empty() || !rel.starts_with('/') {
        return Err(VfsError::BadPath);
    }
    if rel != "/" && rel.ends_with('/') {
        return Err(VfsError::BadPath);
    }
    let mut cur = fs.root_inode();
    if rel == "/" {
        return Ok(cur);
    }
    let comps: alloc::vec::Vec<&str> = rel[1..].split('/').collect();
    for (idx, comp) in comps.iter().enumerate() {
        validate_component(comp)?;
        if idx > 0 && cur.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        cur = cur.lookup(comp)?;
    }
    Ok(cur)
}
