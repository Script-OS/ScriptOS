//! Decoupled 5-Object VFS Core (`SuperBlock`, `MountNamespace`, `Dentry`, `Inode`, `OpenFile`).
//!
//! Modeled after Linux VFS (`super_block`, `mnt_namespace`/`vfsmount`, `dentry`, `inode`, `file`)
//! and modern Rust user-space capability filesystems (Asterinas / Fuchsia VFS):
//! - **`superblock`** ([`FileSystem`], [`FsFlags`], [`StatFs`]): volume identity, flags, capacity.
//! - **`inode`** ([`Inode`], [`NodeKind`], [`NodeMeta`], [`DirEntry`], [`VfsError`]): stateless
//!   metadata, directory namespace mutations (`lookup`/`create`/`unlink`/`rmdir`/`rename`/`readdir`),
//!   and random-access byte operations (`read_at`/`write_at`/`truncate`/`fsync`).
//! - **`dentry`** ([`Dentry`], [`validate_abs_path`], [`walk_fs`]): canonical path validation and
//!   component traversal.
//! - **`subtree`** ([`SubtreeFs`], [`SyntheticRootFs`]): Linux `MS_BIND`-style subtree bind-mounts
//!   and synthetic mountpoint container views.
//! - **`namespace`** ([`MountNamespace`], [`VfsMount`]): per-principal mount table, automatic
//!   child-mountpoint projection, centralized `EROFS` / `EXDEV` / confined-fence enforcement.
//! - **`file`** ([`OpenFile`], [`OpenFlags`], [`SeekWhence`], [`FdTable`]): stateful open file
//!   descriptions with cursors and per-process file descriptor lifecycle management.

pub mod dentry;
pub mod file;
pub mod inode;
pub mod namespace;
pub mod subtree;
pub mod superblock;

pub use dentry::{
    join_path, parent_and_name, strip_mount, validate_abs_path, validate_component, walk_fs,
    Dentry, VFS_PATH_MAX,
};
pub use file::{
    FdTable, OpenFile, OpenFlags, SeekWhence, FIRST_USER_FD, MAX_FDS_PER_PROC, MAX_VFS_PROCS,
};
pub use inode::{DirEntry, Inode, InodeRef, NodeKind, NodeMeta, VfsError};
pub use namespace::{MountNamespace, ResolvedMount, VfsMount};
pub use subtree::{SubtreeFs, SyntheticRootFs};
pub use superblock::{FileSystem, FsFlags, FsRef, StatFs};

/// Format one VFS directory listing line: `name` + optional `'/'` + `'\n'`.
pub fn format_dirent(name: &str, kind: NodeKind, out: &mut alloc::string::String) {
    out.push_str(name);
    if kind == NodeKind::Dir {
        out.push('/');
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use alloc::rc::Rc;
    use alloc::vec::Vec;

    use super::*;
    use crate::fs_impls::ramfs::RamFs;

    #[test]
    fn mount_namespace_projects_child_mounts_and_enforces_ro_and_exdev() {
        let root_fs = Rc::new(RamFs::new());
        let tmp_fs = Rc::new(RamFs::new());
        let ro_bin = Rc::new(RamFs::new());
        ro_bin
            .root_inode()
            .create("ls", NodeKind::File, 10)
            .unwrap()
            .write_at(0, b"ELF", 10)
            .unwrap();

        let mut ns = MountNamespace::new(VfsError::BadPath);
        ns.mount("/", root_fs.clone(), FsFlags::empty()).unwrap();
        ns.mount("/tmp", tmp_fs.clone(), FsFlags::empty()).unwrap();
        ns.mount("/bin", ro_bin, FsFlags::RDONLY).unwrap();
        ns.mount(
            "/mnt",
            Rc::new(SyntheticRootFs::new("mntfs", 0x5000)),
            FsFlags::RDONLY,
        )
        .unwrap();
        let disk_fs = Rc::new(RamFs::new());
        ns.mount("/mnt/disk", disk_fs, FsFlags::empty()).unwrap();

        // Root readdir automatically projects `/tmp`, `/bin`, `/mnt` as directories.
        ns.mkdir("/data", 11).unwrap();
        let root_entries: Vec<alloc::string::String> =
            ns.readdir("/").unwrap().into_iter().map(|e| e.name).collect();
        for expected in ["data", "tmp", "bin", "mnt"] {
            assert!(
                root_entries.iter().any(|n| n == expected),
                "missing {expected} in {root_entries:?}"
            );
        }

        // `/mnt` synthesizes `disk` from `/mnt/disk` sub-mount and blocks writes to `/mnt/x`.
        let mnt_entries = ns.readdir("/mnt").unwrap();
        assert_eq!(mnt_entries.len(), 1);
        assert_eq!(mnt_entries[0].name, "disk");
        assert_eq!(mnt_entries[0].kind, NodeKind::Dir);
        assert_eq!(
            ns.write_path("/mnt/x", 0, false, true, b"no", 12),
            Err(VfsError::ReadOnly)
        );
        assert_eq!(
            ns.write_path("/bin/ls", 0, false, true, b"no", 12),
            Err(VfsError::ReadOnly)
        );

        // Within-mount rename succeeds; cross-mount rename returns CrossDevice (`EXDEV`).
        ns.write_path("/tmp/a.txt", 0, false, true, b"payload", 20)
            .unwrap();
        ns.rename("/tmp/a.txt", "/tmp/b.txt", 21).unwrap();
        assert_eq!(ns.stat("/tmp/a.txt"), Err(VfsError::NotFound));
        assert_eq!(ns.stat("/tmp/b.txt").unwrap().size, 7);
        assert_eq!(
            ns.rename("/tmp/b.txt", "/data/b.txt", 22),
            Err(VfsError::CrossDevice)
        );
    }

    #[test]
    fn confined_7_root_namespace_fences_unmounted_paths_and_lazy_bind_mounts() {
        let lore_backing = Rc::new(RamFs::new());
        let pkg_tmp = Rc::new(RamFs::new());

        let mut pkg_ns = MountNamespace::new(VfsError::PermissionDenied);
        pkg_ns
            .mount(
                "/data",
                Rc::new(SubtreeFs::new(
                    lore_backing.clone(),
                    "/data",
                    FsFlags::empty(),
                    true,
                )),
                FsFlags::empty(),
            )
            .unwrap();
        pkg_ns
            .mount(
                "/safe/vault",
                Rc::new(SubtreeFs::new(
                    lore_backing.clone(),
                    "/pkg/vault",
                    FsFlags::empty(),
                    true,
                )),
                FsFlags::empty(),
            )
            .unwrap();
        pkg_ns
            .mount("/tmp/vault", pkg_tmp, FsFlags::empty())
            .unwrap();

        // Reading unmounted paths (`/`, `/bin/ls`, `/pkg/sum`, `/safe`, `/safe/peer`, `/trash`)
        // strictly hits the namespace confinement fence (`PermissionDenied`).
        for forbidden in [
            "/",
            "/escape.txt",
            "/bin/ls",
            "/pkg/sum",
            "/safe",
            "/safe/peer/key",
            "/tmp/peer/x",
            "/trash",
            "/shadow",
        ] {
            assert_eq!(
                pkg_ns.stat(forbidden),
                Err(VfsError::PermissionDenied),
                "expected fence on {forbidden}"
            );
        }

        // Lazy bind-mount returns NotFound before materialization without dirtying backing tree.
        assert_eq!(pkg_ns.stat("/safe/vault/key"), Err(VfsError::NotFound));
        assert_eq!(lore_backing.root_inode().readdir(0).unwrap().len(), 0);

        // First write materializes `/pkg/vault/key` in backing store cleanly.
        pkg_ns
            .write_path("/safe/vault/key", 0, false, true, b"secret", 50)
            .unwrap();
        let mut out = [0u8; 16];
        let n = walk_fs(lore_backing.as_ref(), "/pkg/vault/key")
            .unwrap()
            .read_at(0, &mut out)
            .unwrap();
        assert_eq!(&out[..n], b"secret");

        // Subtree rename across root & nested dir inside the same bind-mount works cleanly.
        pkg_ns.mkdir("/safe/vault/sub", 51).unwrap();
        pkg_ns
            .rename("/safe/vault/key", "/safe/vault/sub/moved", 52)
            .unwrap();
        let n2 = pkg_ns.read_at("/safe/vault/sub/moved", 0, &mut out).unwrap();
        assert_eq!(&out[..n2], b"secret");
    }

    #[test]
    fn open_file_cursors_flags_and_pid_fd_cleanup() {
        let mut ns = MountNamespace::new(VfsError::BadPath);
        ns.mount("/", Rc::new(RamFs::new()), FsFlags::empty())
            .unwrap();
        let mut fds = FdTable::new();

        // O_CREAT | O_EXCL | O_RDWR
        let f = ns
            .open(
                "/log.bin",
                OpenFlags::RDWR
                    .union(OpenFlags::CREAT)
                    .union(OpenFlags::EXCL),
                false,
                100,
            )
            .unwrap();
        assert_eq!(
            ns.open(
                "/log.bin",
                OpenFlags::RDWR
                    .union(OpenFlags::CREAT)
                    .union(OpenFlags::EXCL),
                false,
                101,
            )
            .err(),
            Some(VfsError::AlreadyExists)
        );
        let fd = fds.insert(9, f).unwrap();
        assert_eq!(fd, FIRST_USER_FD);

        {
            let of = fds.get_mut(9, fd).unwrap();
            assert_eq!(of.write(b"hello ", 102).unwrap(), 6);
            assert_eq!(of.write(b"world", 103).unwrap(), 5);
            assert_eq!(of.offset(), 11);
            assert_eq!(of.seek(-5, SeekWhence::End).unwrap(), 6);
            let mut buf = [0u8; 5];
            assert_eq!(of.read(&mut buf).unwrap(), 5);
            assert_eq!(&buf, b"world");
        }

        // Append handle always writes at EOF regardless of seek position.
        let app = ns
            .open(
                "/log.bin",
                OpenFlags::WRONLY.union(OpenFlags::APPEND),
                false,
                104,
            )
            .unwrap();
        let fd2 = fds.insert(9, app).unwrap();
        {
            let of2 = fds.get_mut(9, fd2).unwrap();
            of2.seek(0, SeekWhence::Set).unwrap();
            of2.write(b"!", 105).unwrap();
        }
        let mut all = [0u8; 16];
        assert_eq!(ns.read_at("/log.bin", 0, &mut all).unwrap(), 12);
        assert_eq!(&all[..12], b"hello world!");

        // Deterministic PID exit cleanup reclaims all descriptors of pid 9 without touching pid 10.
        let other = ns.open("/log.bin", OpenFlags::RDONLY, false, 106).unwrap();
        let fd_p10 = fds.insert(10, other).unwrap();
        assert_eq!(fds.close_pid(9), 2);
        assert_eq!(fds.open_count(9), 0);
        assert!(fds.get(9, fd).is_err());
        assert!(fds.get(10, fd_p10).is_ok());
    }
}
