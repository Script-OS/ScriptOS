//! Static mount table helpers (D51). Dynamic mount stays Deferred.

use super::walk::strip_mount;

/// (prefix, backend name). Longest prefix wins: `/tmp` before `/`.
pub const STATIC_MOUNTS: &[(&str, &str)] = &[
    ("/tmp", "tmpfs"),
    ("/disk", "fatfs"),
    ("/bin", "binfs"),
    ("/pkg", "pkgfs"),
    ("/", "lorefs"),
];

/// Resolve `abs` to `(backend_name, mount_prefix, rel)`.
/// `rel` is mount-absolute (`"/"` or `"/a/b"`).
pub fn match_mount(abs: &str) -> Option<(&'static str, &'static str, &str)> {
    for &(prefix, name) in STATIC_MOUNTS {
        if let Some(rel) = strip_mount(abs, prefix) {
            return Some((name, prefix, rel));
        }
    }
    None
}

/// Split mount-absolute `rel` into `(parent, name)`. Root has no parent.
pub fn parent_and_name(rel: &str) -> Option<(&str, &str)> {
    if rel == "/" || !rel.starts_with('/') {
        return None;
    }
    match rel.rfind('/') {
        Some(0) => Some(("/", &rel[1..])),
        Some(i) => Some((&rel[..i], &rel[i + 1..])),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{match_mount, parent_and_name};

    #[test]
    fn longest_prefix() {
        let (n, p, r) = match_mount("/tmp/a").unwrap();
        assert_eq!((n, p, r), ("tmpfs", "/tmp", "/a"));
        let (n, p, r) = match_mount("/tmp").unwrap();
        assert_eq!((n, p, r), ("tmpfs", "/tmp", "/"));
        let (n, p, r) = match_mount("/disk/README.TXT").unwrap();
        assert_eq!((n, p, r), ("fatfs", "/disk", "/README.TXT"));
        let (n, p, r) = match_mount("/disk").unwrap();
        assert_eq!((n, p, r), ("fatfs", "/disk", "/"));
        assert_eq!(match_mount("/pkg/app"), Some(("pkgfs", "/pkg", "/app")));
        assert_eq!(match_mount("/pkgfoo"), Some(("lorefs", "/", "/pkgfoo")));
        let (n, p, r) = match_mount("/bin/ls").unwrap();
        assert_eq!((n, p, r), ("binfs", "/bin", "/ls"));
        assert_eq!(match_mount("/bin"), Some(("binfs", "/bin", "/")));
        assert_eq!(match_mount("/binary"), Some(("lorefs", "/", "/binary")));
        assert_eq!(match_mount("/disk/bin/ls"), Some(("fatfs", "/disk", "/bin/ls")));
        let (n, p, r) = match_mount("/").unwrap();
        assert_eq!((n, p, r), ("lorefs", "/", "/"));
        assert!(match_mount("rel").is_none());
    }

    #[test]
    fn parent_split() {
        assert_eq!(parent_and_name("/a/b"), Some(("/a", "b")));
        assert_eq!(parent_and_name("/a"), Some(("/", "a")));
        assert_eq!(parent_and_name("/"), None);
    }
}
