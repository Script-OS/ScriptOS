//! Path facade over inode `lookup`. Full rules land in FS-VFS.

use super::file_system::FileSystem;
use super::inode::{InodeRef, VfsError};

/// Longest-prefix strip. `"/tmp/a"` + `"/tmp"` → `"/a"`.
/// `"/tmpfoo"` + `"/tmp"` → `None`. Root mount `"/"` keeps the abs path.
pub fn strip_mount<'a>(abs: &'a str, mount: &str) -> Option<&'a str> {
    if mount == "/" {
        return if abs.starts_with('/') {
            Some(abs)
        } else {
            None
        };
    }
    if abs == mount {
        return Some("/");
    }
    let rest = abs.strip_prefix(mount)?;
    if rest.starts_with('/') {
        Some(rest)
    } else {
        None
    }
}

/// Walk `rel` from `fs.root_inode()` via `lookup`.
///
/// Rel must be absolute inside the mount (`"/"` or `"/a/b"`).
/// Rejects `""`, `.`, `..`, empty components, trailing `/` (except root).
pub fn walk(fs: &dyn FileSystem, rel: &str) -> Result<InodeRef, VfsError> {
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
    for comp in rel[1..].split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(VfsError::BadPath);
        }
        cur = cur.lookup(comp)?;
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::strip_mount;

    #[test]
    fn strip_tmp_prefix() {
        assert_eq!(strip_mount("/tmp", "/tmp"), Some("/"));
        assert_eq!(strip_mount("/tmp/a", "/tmp"), Some("/a"));
        assert_eq!(strip_mount("/tmp/a/b", "/tmp"), Some("/a/b"));
        assert_eq!(strip_mount("/tmpfoo", "/tmp"), None);
        assert_eq!(strip_mount("/bin", "/tmp"), None);
        assert_eq!(strip_mount("/", "/"), Some("/"));
    }
}
