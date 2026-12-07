//! Workspace-local private file views for running packages.

extern crate alloc;

#[cfg(test)]
use crate::package_image::MAX_CANDIDATES;
use alloc::string::String;
use fs::fs_impls::ramfs::RamFs;
use lore_store::{EntryKind, FsError, WorkspaceOverlay};
#[cfg(not(test))]
use sos_services::package_image::MAX_CANDIDATES;

#[derive(Debug, PartialEq, Eq)]
pub enum Space<'a> {
    Workspace,
    Safe,
    PackageSafe { name: &'a str, suffix: &'a str },
    PackageTmp { suffix: &'a str },
}

/// The caller has already validated the absolute path. Ordinary processes use
/// their existing trees, even if a workspace file has the same name as a package.
pub fn space<'a>(path: &'a str, package_name: Option<&str>) -> Option<Space<'a>> {
    let relative = path.strip_prefix('/')?;
    let (mount, rest) = relative.split_once('/').unwrap_or((relative, ""));
    if mount != "safe" && mount != "tmp" {
        return Some(Space::Workspace);
    }
    let Some(owner) = package_name else {
        return Some(if mount == "safe" {
            Space::Safe
        } else {
            Space::Workspace
        });
    };
    let end = rest.find('/').unwrap_or(rest.len());
    let (name, suffix) = rest.split_at(end);
    if name != owner {
        return None;
    }
    if mount == "safe" {
        Some(Space::PackageSafe { name, suffix })
    } else {
        Some(Space::PackageTmp {
            suffix: if suffix.is_empty() { "/" } else { suffix },
        })
    }
}

/// The read-only pkgfs mount covers this Lore subtree in the ordinary workspace view.
pub fn safe_backing(
    overlay: &mut WorkspaceOverlay,
    name: &str,
    suffix: &str,
    mtime: u64,
) -> Result<String, FsError> {
    let mut root = alloc::format!("/pkg/{name}");
    for dir in ["/pkg", root.as_str()] {
        match overlay.stat_meta(dir) {
            Ok((EntryKind::Dir, _, _)) => {}
            Ok(_) => {
                return Err(FsError::NotADirectory {
                    path: String::from(dir),
                })
            }
            Err(FsError::NotFound { .. }) => overlay.mkdir(dir, mtime)?,
            Err(error) => return Err(error),
        }
    }
    root.push_str(suffix);
    Ok(root)
}

/// Each live name has an independent ramfs. Only names that use it allocate an arena.
pub struct PackageTemps([Option<RamFs>; MAX_CANDIDATES]);

impl PackageTemps {
    pub const fn new() -> Self {
        Self([const { None }; MAX_CANDIDATES])
    }

    pub fn mount(&mut self, id: u32) -> Option<RamFs> {
        let slot = self.0.get_mut(id.checked_sub(1)? as usize)?;
        Some(slot.get_or_insert_with(RamFs::new).clone())
    }

    pub fn release(&mut self, id: u32) -> Option<()> {
        let slot = self.0.get_mut(id.checked_sub(1)? as usize)?;
        *slot = None;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs::vfs::{FileSystem, NodeKind};

    #[test]
    fn private_safe_data_survives_commit_beside_an_ordinary_namesake() {
        use lore_store::{MemBackend, Repo};
        let mut store = Repo::new(MemBackend::new());
        let mut a = WorkspaceOverlay::empty(0);
        let mut b = WorkspaceOverlay::empty(1);
        a.mkdir("/safe", 1).unwrap();
        a.write("/safe/key.txt", b"ordinary", 1).unwrap();
        let private = safe_backing(&mut a, "key.txt", "/value", 2).unwrap();
        a.write(&private, b"private", 2).unwrap();
        let snapshot = a.commit(&mut store).unwrap();
        let mut mounted = WorkspaceOverlay::mount(0, &store, snapshot).unwrap();
        let same = safe_backing(&mut mounted, "key.txt", "/value", 3).unwrap();
        assert_eq!(mounted.read(&store, &same).unwrap(), b"private");
        assert_eq!(mounted.read(&store, "/safe/key.txt").unwrap(), b"ordinary");
        assert_eq!(mounted.ls("/safe").unwrap().len(), 1);
        assert_eq!(mounted.dirty_count(), 0);
        let other = safe_backing(&mut b, "key.txt", "/value", 3).unwrap();
        assert!(matches!(
            b.read(&store, &other),
            Err(FsError::NotFound { .. })
        ));
    }

    #[test]
    fn package_views_require_the_complete_owner_component() {
        assert_eq!(
            space("/safe/a/f", Some("a")),
            Some(Space::PackageSafe {
                name: "a",
                suffix: "/f"
            })
        );
        assert_eq!(
            space("/tmp/a", Some("a")),
            Some(Space::PackageTmp { suffix: "/" })
        );
        assert_eq!(
            space("/tmp/a/n/f", Some("a")),
            Some(Space::PackageTmp { suffix: "/n/f" })
        );
        for path in ["/safe", "/safe/ab", "/tmp", "/tmp/b/f", "/tmp/.pipe"] {
            assert_eq!(space(path, Some("a")), None);
        }
        for path in ["/data/a", "/safehouse/file", "/pkg/a", "/tmpfile"] {
            assert_eq!(space(path, Some("a")), Some(Space::Workspace));
        }
        assert_eq!(space("/safe/key.txt", None), Some(Space::Safe));
        assert_eq!(space("/tmp/.pipe", None), Some(Space::Workspace));
        assert_eq!(
            space("/tmp/.pipe", Some(".pipe")),
            Some(Space::PackageTmp { suffix: "/" })
        );
    }

    #[test]
    fn release_drops_only_one_names_tree_and_preserves_workspace_files() {
        let mut temps = PackageTemps::new();
        let workspace = RamFs::new();
        let workspace_root = workspace.root_inode();
        workspace_root
            .create("same", NodeKind::File)
            .unwrap()
            .write_at(0, b"W")
            .unwrap();
        for (id, value) in [(1, b"A"), (2, b"B")] {
            let root = temps.mount(id).unwrap().root_inode();
            let sub = root.create("same", NodeKind::Dir).unwrap();
            sub.create("file", NodeKind::File)
                .unwrap()
                .write_at(0, value)
                .unwrap();
        }
        temps.release(1).unwrap();
        assert!(temps
            .mount(1)
            .unwrap()
            .root_inode()
            .readdir_at(0)
            .unwrap()
            .is_empty());
        let mut byte = [0];
        let second = temps.mount(2).unwrap().root_inode();
        second
            .lookup("same")
            .unwrap()
            .lookup("file")
            .unwrap()
            .read_at(0, &mut byte)
            .unwrap();
        assert_eq!(&byte, b"B");
        workspace_root
            .lookup("same")
            .unwrap()
            .read_at(0, &mut byte)
            .unwrap();
        assert_eq!(&byte, b"W");
    }
}
