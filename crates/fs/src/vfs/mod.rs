//! VFS contract (Asterinas `fs/vfs`).
//!
//! Swap-FS boundary: [`FileSystem`] + [`Inode`].
//!
//! Maps Linux VFS (Tolaria《Linux 文件系统》四对象) as:
//! `FileSystem` ≈ superblock, `Inode` = inode, `walk` = `link_path_walk`.
//! No `dentry` cache and no `file`/fd this wave (add when needed).

pub mod file_system;
pub mod inode;
pub mod mounts;
pub mod registry;
pub mod walk;

pub use file_system::{FileSystem, FsFlags};
pub use inode::{FileOps, Inode, InodeRef, NodeKind, NodeMeta, VfsError};
pub use mounts::{match_mount, parent_and_name, STATIC_MOUNTS};
pub use registry::{look_up, planned_names, register, DynFsType, FsProperties, FsType};
pub use walk::{strip_mount, walk};

/// Format one LS line: `name` + optional `'/'` + `'\n'`. Service facade only.
pub fn format_dirent(name: &str, kind: NodeKind, out: &mut alloc::string::String) {
    out.push_str(name);
    if kind == NodeKind::Dir {
        out.push('/');
    }
    out.push('\n');
}

pub(super) fn init() {
    registry::init();
}

#[cfg(test)]
mod fake_fs_tests {
    use alloc::collections::BTreeMap;
    use alloc::rc::Rc;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use super::*;

    struct FakeFs {
        /// path -> (is_dir, children names)
        tree: BTreeMap<&'static str, (bool, &'static [&'static str])>,
    }

    struct FakeNode {
        path: String,
        is_dir: bool,
        children: Vec<&'static str>,
        tree: BTreeMap<&'static str, (bool, &'static [&'static str])>,
    }

    impl FileOps for FakeNode {
        fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            let skip = offset as usize;
            Ok(self
                .children
                .iter()
                .skip(skip)
                .map(|n| {
                    let child = if self.path == "/" {
                        alloc::format!("/{n}")
                    } else {
                        alloc::format!("{}/{n}", self.path)
                    };
                    let is_dir = self.tree.get(child.as_str()).map(|x| x.0).unwrap_or(false);
                    (
                        (*n).to_string(),
                        if is_dir {
                            NodeKind::Dir
                        } else {
                            NodeKind::File
                        },
                    )
                })
                .collect())
        }
    }

    impl Inode for FakeNode {
        fn ino(&self) -> u64 {
            1
        }
        fn type_(&self) -> NodeKind {
            if self.is_dir {
                NodeKind::Dir
            } else {
                NodeKind::File
            }
        }
        fn size(&self) -> u64 {
            0
        }
        fn mtime(&self) -> u64 {
            0
        }
        fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
            if !self.is_dir {
                return Err(VfsError::NotADirectory);
            }
            if !self.children.iter().any(|c| *c == name) {
                return Err(VfsError::NotFound);
            }
            let child = if self.path == "/" {
                alloc::format!("/{name}")
            } else {
                alloc::format!("{}/{name}", self.path)
            };
            let (is_dir, kids) = *self.tree.get(child.as_str()).unwrap_or(&(false, &[][..]));
            Ok(Rc::new(FakeNode {
                path: child,
                is_dir,
                children: kids.to_vec(),
                tree: self.tree.clone(),
            }))
        }
    }

    impl FileSystem for FakeFs {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn root_inode(&self) -> InodeRef {
            let (is_dir, kids) = *self.tree.get("/").unwrap();
            Rc::new(FakeNode {
                path: "/".into(),
                is_dir,
                children: kids.to_vec(),
                tree: self.tree.clone(),
            })
        }
    }

    fn sample() -> FakeFs {
        let mut tree = BTreeMap::new();
        tree.insert("/", (true, &["bin", "note.txt"][..]));
        tree.insert("/bin", (true, &["ls"][..]));
        tree.insert("/bin/ls", (false, &[][..]));
        tree.insert("/note.txt", (false, &[][..]));
        FakeFs { tree }
    }

    #[test]
    fn walk_ok_and_reject_dotdot() {
        let fs = sample();
        assert_eq!(walk(&fs, "/").unwrap().type_(), NodeKind::Dir);
        assert_eq!(walk(&fs, "/bin/ls").unwrap().type_(), NodeKind::File);
        assert!(matches!(walk(&fs, "/nope"), Err(VfsError::NotFound)));
        assert!(matches!(walk(&fs, "/../x"), Err(VfsError::BadPath)));
        assert!(matches!(walk(&fs, "/bin/../ls"), Err(VfsError::BadPath)));
        assert!(matches!(walk(&fs, "/bin/"), Err(VfsError::BadPath)));
        assert!(matches!(walk(&fs, ""), Err(VfsError::BadPath)));
    }

    #[test]
    fn file_defaults_enotdir() {
        let fs = sample();
        let f = walk(&fs, "/note.txt").unwrap();
        assert!(matches!(f.lookup("x"), Err(VfsError::NotADirectory)));
        assert!(matches!(
            f.create("x", NodeKind::File),
            Err(VfsError::NotADirectory)
        ));
        assert!(matches!(f.readdir_at(0), Err(VfsError::NotADirectory)));
    }

    #[test]
    fn format_ls_line() {
        let mut s = String::new();
        format_dirent("tmp", NodeKind::Dir, &mut s);
        format_dirent("note.txt", NodeKind::File, &mut s);
        assert_eq!(s, "tmp/\nnote.txt\n");
    }
}
