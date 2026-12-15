//! Per-principal `MountNamespace` construction (`NamespaceBuilder`) & ephemeral package `RamFs` table.
//!
//! Replaces the legacy `enum Space` + `STATIC_MOUNTS` + `resolve_mount_target` triple routing split
//! with genuine Linux-style per-principal `MountNamespace` + `SubtreeFs` bind-mounts:
//! - **Ordinary sessions (`owner == None`)** mount:
//!   `/` (`LoreFs`), `/tmp` (`RamFs`), `/bin` (`ImageFs::System`), `/pkg` (`ImageFs::Packages`),
//!   `/app` (`AppFs`), `/deps` (`DepsFs`), `/mnt` (`SyntheticRootFs`), `/mnt/disk` (`FatFs` if present),
//!   `/trash` (`LoreBranchViewFs`), and `/shadow` (`LoreBranchViewFs`).
//! - **Confined packages (`owner == Some(pkg)`, ADR-T2 strict 7-root fence)** do NOT mount `/`,
//!   `/bin`, `/pkg`, `/trash`, or `/shadow`; instead they mount ONLY `/app`, `/deps`,
//!   `/data` (`SubtreeFs` -> `LoreFs:/data`), `/safe/<own>` (`SubtreeFs` -> `LoreFs:/pkg/...`),
//!   `/tmp/<own>` (private `RamFs`), `/mnt`, and `/mnt/disk` (when present), returning
//!   `VfsError::PermissionDenied` (`ERR_CAP_DENIED`) for any path outside their 7-root fence!

extern crate alloc;

#[cfg(test)]
use crate::package_image::{MAX_CANDIDATES, OFFICIAL_SOURCE};
use alloc::rc::Rc;
use alloc::string::String;
use fs::fs_impls::ramfs::RamFs;
use fs::vfs::{
    FsFlags, FsRef, MountNamespace, SubtreeFs, SyntheticRootFs, VfsError,
};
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

    /// Canonical `/safe/<own>` mountpoint visible inside this package's namespace.
    pub fn safe_mountpoint(&self) -> String {
        if self.is_official() {
            alloc::format!("/safe/{}", self.name)
        } else {
            alloc::format!("/safe/{}/{}", self.source, self.name)
        }
    }

    /// Canonical `/tmp/<own>` mountpoint visible inside this package's namespace.
    pub fn tmp_mountpoint(&self) -> String {
        if self.is_official() {
            alloc::format!("/tmp/{}", self.name)
        } else {
            alloc::format!("/tmp/{}/{}", self.source, self.name)
        }
    }

    /// Backing subtree path inside `LoreFs` (concealed behind the read-only `/pkg` mount in
    /// ordinary workspace views so ordinary `/safe/<name>` files never collide with package data).
    pub fn safe_backing_subroot(&self) -> String {
        if self.is_official() {
            alloc::format!("/pkg/{}", self.name)
        } else {
            alloc::format!("/pkg/@src/{}/{}", self.source, self.name)
        }
    }
}

/// Determine whether accessing `abs_path` requires a timeboxed `CAP_SAFE_ACCESS` lease,
/// returning the canonical `/safe...` scope path to query against `service-pm` PDP.
///
/// Covers direct `/safe[/*]` as well as archived/shadow snapshots `/trash/<br>/safe[/*]`
/// and `/shadow/<br>/safe[/*]`.
pub fn safe_lease_scope(abs_path: &str) -> Option<&str> {
    if abs_path == "/safe" || abs_path.starts_with("/safe/") {
        return Some(abs_path);
    }
    for prefix in ["/trash/", "/shadow/"] {
        if let Some(rest) = abs_path.strip_prefix(prefix) {
            if let Some((_branch, after_branch)) = rest.split_once('/') {
                let sub = &rest[rest.len() - after_branch.len() - 1..];
                if sub == "/safe" || sub.starts_with("/safe/") {
                    return Some(sub);
                }
            }
        }
    }
    None
}

/// Inputs for constructing a caller's per-principal `MountNamespace`.
pub struct NamespaceInputs<'a> {
    pub owner: Option<PackageOwner<'a>>,
    pub lore_fs: FsRef,
    pub workspace_tmp: FsRef,
    pub package_tmp: Option<FsRef>,
    pub bin_fs: FsRef,
    pub pkg_fs: FsRef,
    pub app_fs: FsRef,
    pub deps_fs: FsRef,
    pub fat_fs: Option<FsRef>,
    pub trash_fs: FsRef,
    pub shadow_fs: FsRef,
}

/// Assemble the per-principal `MountNamespace` for an incoming VFS operation.
pub fn build_principal_namespace(inp: NamespaceInputs<'_>) -> Result<MountNamespace, VfsError> {
    match inp.owner {
        None => {
            let mut ns = MountNamespace::new(VfsError::BadPath);
            ns.mount("/", inp.lore_fs, FsFlags::empty())?;
            ns.mount("/tmp", inp.workspace_tmp, FsFlags::empty())?;
            ns.mount("/bin", inp.bin_fs, FsFlags::RDONLY)?;
            ns.mount("/pkg", inp.pkg_fs, FsFlags::RDONLY)?;
            ns.mount("/app", inp.app_fs, FsFlags::RDONLY)?;
            ns.mount("/deps", inp.deps_fs, FsFlags::RDONLY)?;
            ns.mount(
                "/mnt",
                Rc::new(SyntheticRootFs::new("mntfs", 0x5_0000)),
                FsFlags::RDONLY,
            )?;
            if let Some(fat) = inp.fat_fs {
                ns.mount("/mnt/disk", fat, FsFlags::empty())?;
            }
            ns.mount("/trash", inp.trash_fs, FsFlags::RDONLY)?;
            ns.mount("/shadow", inp.shadow_fs, FsFlags::RDONLY)?;
            Ok(ns)
        }
        Some(owner) => {
            let mut ns = MountNamespace::new(VfsError::PermissionDenied);
            ns.mount("/app", inp.app_fs, FsFlags::RDONLY)?;
            ns.mount("/deps", inp.deps_fs, FsFlags::RDONLY)?;
            ns.mount(
                "/data",
                Rc::new(SubtreeFs::new(
                    inp.lore_fs.clone(),
                    "/data",
                    FsFlags::empty(),
                    true,
                )),
                FsFlags::empty(),
            )?;
            ns.mount(
                &owner.safe_mountpoint(),
                Rc::new(SubtreeFs::new(
                    inp.lore_fs,
                    owner.safe_backing_subroot(),
                    FsFlags::empty(),
                    true,
                )),
                FsFlags::empty(),
            )?;
            if let Some(pkg_tmp) = inp.package_tmp {
                ns.mount(&owner.tmp_mountpoint(), pkg_tmp, FsFlags::empty())?;
            }
            ns.mount(
                "/mnt",
                Rc::new(SyntheticRootFs::new("mntfs", 0x5_0000)),
                FsFlags::RDONLY,
            )?;
            if let Some(fat) = inp.fat_fs {
                ns.mount("/mnt/disk", fat, FsFlags::empty())?;
            }
            Ok(ns)
        }
    }
}

/// Each live `(source, name)` package identity owns an independent volatile `RamFs` arena,
/// lazily allocated on first access and destroyed when the last instance of that package exits.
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
    use fs::vfs::SyntheticRootFs;

    fn dummy_ro(name: &'static str) -> FsRef {
        Rc::new(SyntheticRootFs::new(name, 0x9000))
    }

    #[test]
    fn safe_lease_scope_covers_direct_and_branch_snapshots() {
        assert_eq!(safe_lease_scope("/safe"), Some("/safe"));
        assert_eq!(safe_lease_scope("/safe/vault/key"), Some("/safe/vault/key"));
        assert_eq!(
            safe_lease_scope("/trash/ws-old/safe/key.txt"),
            Some("/safe/key.txt")
        );
        assert_eq!(safe_lease_scope("/shadow/peer-b/safe"), Some("/safe"));
        assert_eq!(safe_lease_scope("/data/safe.txt"), None);
        assert_eq!(safe_lease_scope("/trash/ws-old/data/a"), None);
    }

    #[test]
    fn principal_namespaces_isolate_ordinary_and_third_party_package_views() {
        let lore_backing: FsRef = Rc::new(RamFs::new());
        let ws_tmp: FsRef = Rc::new(RamFs::new());
        let mut temps = PackageTemps::new();

        // Ordinary session writes `/safe/key.txt` -> lives at `/safe/key.txt` in lore_backing.
        let ordinary_ns = build_principal_namespace(NamespaceInputs {
            owner: None,
            lore_fs: lore_backing.clone(),
            workspace_tmp: ws_tmp.clone(),
            package_tmp: None,
            bin_fs: dummy_ro("sysimg"),
            pkg_fs: dummy_ro("pkgfs"),
            app_fs: dummy_ro("appfs"),
            deps_fs: dummy_ro("depsfs"),
            fat_fs: None,
            trash_fs: dummy_ro("lore-ro"),
            shadow_fs: dummy_ro("lore-ro"),
        })
        .unwrap();
        ordinary_ns.mkdir("/safe", 1).unwrap();
        ordinary_ns
            .write_path("/safe/key.txt", 0, false, true, b"ordinary", 2)
            .unwrap();

        // Official package `key.txt` writes `/safe/key.txt/value` -> stored under `/pkg/key.txt/value`!
        let off_ns = build_principal_namespace(NamespaceInputs {
            owner: Some(PackageOwner::official("key.txt")),
            lore_fs: lore_backing.clone(),
            workspace_tmp: ws_tmp.clone(),
            package_tmp: temps.mount(1).map(|r| Rc::new(r) as FsRef),
            bin_fs: dummy_ro("sysimg"),
            pkg_fs: dummy_ro("pkgfs"),
            app_fs: dummy_ro("appfs"),
            deps_fs: dummy_ro("depsfs"),
            fat_fs: None,
            trash_fs: dummy_ro("lore-ro"),
            shadow_fs: dummy_ro("lore-ro"),
        })
        .unwrap();
        off_ns
            .write_path("/safe/key.txt/value", 0, false, true, b"official-priv", 3)
            .unwrap();

        // Third-party `community/key.txt` cannot touch official `/safe/key.txt/*` and stores
        // under `/pkg/@src/community/key.txt/value`!
        let tp_ns = build_principal_namespace(NamespaceInputs {
            owner: Some(PackageOwner {
                source: "community",
                name: "key.txt",
            }),
            lore_fs: lore_backing.clone(),
            workspace_tmp: ws_tmp,
            package_tmp: temps.mount(2).map(|r| Rc::new(r) as FsRef),
            bin_fs: dummy_ro("sysimg"),
            pkg_fs: dummy_ro("pkgfs"),
            app_fs: dummy_ro("appfs"),
            deps_fs: dummy_ro("depsfs"),
            fat_fs: None,
            trash_fs: dummy_ro("lore-ro"),
            shadow_fs: dummy_ro("lore-ro"),
        })
        .unwrap();
        assert_eq!(
            tp_ns.stat("/safe/key.txt/value"),
            Err(VfsError::PermissionDenied)
        );
        assert_eq!(tp_ns.stat("/bin/ls"), Err(VfsError::PermissionDenied));
        assert_eq!(tp_ns.stat("/trash"), Err(VfsError::PermissionDenied));
        tp_ns
            .write_path(
                "/safe/community/key.txt/value",
                0,
                false,
                true,
                b"community-priv",
                4,
            )
            .unwrap();

        // Ordinary `/safe/key.txt` remains completely untouched!
        let mut buf = [0u8; 32];
        let n = ordinary_ns.read_at("/safe/key.txt", 0, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"ordinary");

        // Releasing package tmp resets its volatile RamFs cleanly on next mount.
        off_ns
            .write_path("/tmp/key.txt/ephemeral", 0, false, true, b"temp", 5)
            .unwrap();
        temps.release(1).unwrap();
        let fresh_tmp = temps.mount(1).unwrap();
        assert_eq!(fresh_tmp.used_bytes(), 0);
    }
}
