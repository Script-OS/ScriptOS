//! Workspace-local private file views for running packages.

extern crate alloc;

#[cfg(test)]
use crate::package_image::{MAX_CANDIDATES, OFFICIAL_SOURCE};
use alloc::string::String;
use fs::fs_impls::ramfs::RamFs;
use lore_store::{EntryKind, FsError, WorkspaceOverlay};
#[cfg(not(test))]
use sos_services::package_image::{MAX_CANDIDATES, OFFICIAL_SOURCE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageOwner<'a> {
    pub source: &'a str,
    pub name: &'a str,
}

impl<'a> PackageOwner<'a> {
    #[cfg(test)]
    #[inline]
    pub fn official(name: &'a str) -> Self {
        Self {
            source: OFFICIAL_SOURCE,
            name,
        }
    }

    #[inline]
    pub fn is_official(&self) -> bool {
        self.source == OFFICIAL_SOURCE
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Space<'a> {
    Workspace,
    Safe,
    /// 只读回收站挂载：`/trash`（`entry = None`）或 `/trash/<branch>[/<subpath>]`。
    Trash {
        entry: Option<(&'a str, &'a str)>,
    },
    /// 只读远端影子挂载：`/shadow`（`entry = None`）或 `/shadow/<branch>[/<subpath>]`。
    Shadow {
        entry: Option<(&'a str, &'a str)>,
    },
    PackageSafe {
        source: Option<&'a str>,
        name: &'a str,
        suffix: &'a str,
    },
    PackageTmp {
        suffix: &'a str,
    },
}

fn parse_ro_entry<'a>(rest: &'a str) -> Option<(&'a str, &'a str)> {
    if rest.is_empty() {
        None
    } else if let Some(end) = rest.find('/') {
        Some((&rest[..end], &rest[end..]))
    } else {
        Some((rest, "/"))
    }
}

/// The caller has already validated the absolute path. Ordinary processes use
/// their existing trees, even if a workspace file has the same name as a package.
/// Official packages own `/safe/<name>` and `/tmp/<name>`; third-party packages
/// own `/safe/<source>/<name>` and `/tmp/<source>/<name>` and can never touch
/// official paths even when sharing the same short name.
pub fn space<'a>(path: &'a str, owner: Option<PackageOwner<'_>>) -> Option<Space<'a>> {
    let relative = path.strip_prefix('/')?;
    let (mount, rest) = relative.split_once('/').unwrap_or((relative, ""));
    let Some(owner) = owner else {
        if mount == "trash" {
            return Some(Space::Trash {
                entry: parse_ro_entry(rest),
            });
        }
        if mount == "shadow" {
            return Some(Space::Shadow {
                entry: parse_ro_entry(rest),
            });
        }
        return Some(if mount == "safe" {
            Space::Safe
        } else {
            Space::Workspace
        });
    };
    // ADR-T2：受限包实例仅允许看见 7 根受限命名空间内的已挂载视图
    // （`/app`、`/deps`、`/data`、`/safe/<own>`、`/tmp/<own>`、`/mnt`），
    // 严禁越界窥探 `/`、`/pkg`、`/bin`、`/trash`、`/shadow` 或根 LoreFS 任意文件。
    if matches!(mount, "app" | "deps" | "data" | "mnt") {
        return Some(Space::Workspace);
    }
    if mount != "safe" && mount != "tmp" {
        return None;
    }
    let (source, name, suffix) = if owner.is_official() {
        let end = rest.find('/').unwrap_or(rest.len());
        let (name, suffix) = rest.split_at(end);
        if name != owner.name {
            return None;
        }
        (None, name, suffix)
    } else {
        let (src, after_src) = rest.split_once('/')?;
        if src != owner.source {
            return None;
        }
        let end = after_src.find('/').unwrap_or(after_src.len());
        let (name, suffix) = after_src.split_at(end);
        if name != owner.name {
            return None;
        }
        (Some(src), name, suffix)
    };
    if mount == "safe" {
        Some(Space::PackageSafe {
            source,
            name,
            suffix,
        })
    } else {
        Some(Space::PackageTmp {
            suffix: if suffix.is_empty() { "/" } else { suffix },
        })
    }
}

fn ensure_dir(overlay: &mut WorkspaceOverlay, dir: &str, mtime: u64) -> Result<(), FsError> {
    match overlay.stat_meta(dir) {
        Ok((EntryKind::Dir, _, _)) => Ok(()),
        Ok(_) => Err(FsError::NotADirectory {
            path: String::from(dir),
        }),
        Err(FsError::NotFound { .. }) => overlay.mkdir(dir, mtime),
        Err(error) => Err(error),
    }
}

/// The read-only pkgfs mount covers this Lore subtree in the ordinary workspace view.
/// Official packages store under `/pkg/<name>`; third-party packages store under
/// `/pkg/@src/<source>/<name>` so they can never collide with official packages.
pub fn safe_backing(
    overlay: &mut WorkspaceOverlay,
    source: Option<&str>,
    name: &str,
    suffix: &str,
    mtime: u64,
) -> Result<String, FsError> {
    let mut root = match source {
        None => {
            let root = alloc::format!("/pkg/{name}");
            for dir in ["/pkg", root.as_str()] {
                ensure_dir(overlay, dir, mtime)?;
            }
            root
        }
        Some(src) => {
            let src_dir = alloc::format!("/pkg/@src/{src}");
            let root = alloc::format!("{src_dir}/{name}");
            for dir in ["/pkg", "/pkg/@src", src_dir.as_str(), root.as_str()] {
                ensure_dir(overlay, dir, mtime)?;
            }
            root
        }
    };
    root.push_str(suffix);
    Ok(root)
}

/// Each live `(source, name)` has an independent ramfs. Only identities that use it allocate an arena.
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
    fn private_safe_data_survives_commit_beside_an_ordinary_namesake_and_third_party_source() {
        use lore_store::{MemBackend, Repo};
        let mut store = Repo::new(MemBackend::new());
        let mut a = WorkspaceOverlay::empty(0);
        let mut b = WorkspaceOverlay::empty(1);
        a.mkdir("/safe", 1).unwrap();
        a.write("/safe/key.txt", b"ordinary", 1).unwrap();
        let private = safe_backing(&mut a, None, "key.txt", "/value", 2).unwrap();
        a.write(&private, b"private", 2).unwrap();
        let third_party =
            safe_backing(&mut a, Some("community"), "key.txt", "/value", 2).unwrap();
        a.write(&third_party, b"community-val", 2).unwrap();
        let snapshot = a.commit(&mut store).unwrap();
        let mut mounted = WorkspaceOverlay::mount(0, &store, snapshot).unwrap();
        let same = safe_backing(&mut mounted, None, "key.txt", "/value", 3).unwrap();
        let same_tp =
            safe_backing(&mut mounted, Some("community"), "key.txt", "/value", 3).unwrap();
        assert_eq!(mounted.read(&store, &same).unwrap(), b"private");
        assert_eq!(mounted.read(&store, &same_tp).unwrap(), b"community-val");
        assert_eq!(mounted.read(&store, "/safe/key.txt").unwrap(), b"ordinary");
        assert_eq!(mounted.ls("/safe").unwrap().len(), 1);
        assert_eq!(mounted.dirty_count(), 0);
        let other = safe_backing(&mut b, None, "key.txt", "/value", 3).unwrap();
        assert!(matches!(
            b.read(&store, &other),
            Err(FsError::NotFound { .. })
        ));
    }

    #[test]
    fn package_views_require_complete_owner_and_isolate_third_party_sources() {
        let official_a = Some(PackageOwner::official("a"));
        let community_a = Some(PackageOwner {
            source: "community",
            name: "a",
        });
        assert_eq!(
            space("/safe/a/f", official_a),
            Some(Space::PackageSafe {
                source: None,
                name: "a",
                suffix: "/f"
            })
        );
        assert_eq!(
            space("/tmp/a", official_a),
            Some(Space::PackageTmp { suffix: "/" })
        );
        assert_eq!(
            space("/tmp/a/n/f", official_a),
            Some(Space::PackageTmp { suffix: "/n/f" })
        );
        for path in [
            "/safe",
            "/safe/ab",
            "/safe/community/a/f",
            "/tmp",
            "/tmp/b/f",
            "/tmp/.pipe",
        ] {
            assert_eq!(space(path, official_a), None);
        }
        // Third-party `community/a` MUST NOT access official `/safe/a` or `/tmp/a`!
        for path in ["/safe/a/f", "/safe/a", "/tmp/a/f", "/safe/other/a/f"] {
            assert_eq!(space(path, community_a), None);
        }
        assert_eq!(
            space("/safe/community/a/f", community_a),
            Some(Space::PackageSafe {
                source: Some("community"),
                name: "a",
                suffix: "/f"
            })
        );
        assert_eq!(
            space("/tmp/community/a/live", community_a),
            Some(Space::PackageTmp { suffix: "/live" })
        );
        for path in ["/data", "/data/a", "/app", "/app/manifest", "/deps", "/mnt/disk/f"] {
            assert_eq!(space(path, official_a), Some(Space::Workspace));
            assert_eq!(space(path, community_a), Some(Space::Workspace));
        }
        for forbidden in [
            "/",
            "/pkg",
            "/pkg/a",
            "/bin",
            "/bin/ls",
            "/trash",
            "/trash/ws-full",
            "/shadow",
            "/shadow/peer-b",
            "/safehouse/file",
            "/tmpfile",
            "/note.txt",
        ] {
            assert_eq!(space(forbidden, official_a), None, "must block {forbidden}");
            assert_eq!(space(forbidden, community_a), None, "must block {forbidden}");
        }
        assert_eq!(space("/safe/key.txt", None), Some(Space::Safe));
        assert_eq!(space("/tmp/.pipe", None), Some(Space::Workspace));
        assert_eq!(
            space("/tmp/.pipe", Some(PackageOwner::official(".pipe"))),
            Some(Space::PackageTmp { suffix: "/" })
        );
        assert_eq!(space("/trash", None), Some(Space::Trash { entry: None }));
        assert_eq!(
            space("/trash/ws-full", None),
            Some(Space::Trash {
                entry: Some(("ws-full", "/"))
            })
        );
        assert_eq!(
            space("/trash/ws-full/data/seed/cfg.txt", None),
            Some(Space::Trash {
                entry: Some(("ws-full", "/data/seed/cfg.txt"))
            })
        );
        assert_eq!(space("/trashcan/x", None), Some(Space::Workspace));
        assert_eq!(space("/shadow", None), Some(Space::Shadow { entry: None }));
        assert_eq!(
            space("/shadow/peer-b", None),
            Some(Space::Shadow {
                entry: Some(("peer-b", "/"))
            })
        );
        assert_eq!(
            space("/shadow/peer-b/data/sync/peer.txt", None),
            Some(Space::Shadow {
                entry: Some(("peer-b", "/data/sync/peer.txt"))
            })
        );
        assert_eq!(space("/shadowbox/x", None), Some(Space::Workspace));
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
