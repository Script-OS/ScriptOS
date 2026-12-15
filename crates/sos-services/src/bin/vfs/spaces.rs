//! Per-principal `MountNamespace` construction (`NamespaceBuilder`), controlled runtime dynamic
//! mounts (`DynamicMountTable`), and ephemeral package `RamFs` table.
//!
//! - **Ordinary sessions (`owner == None`)** mount:
//!   `/` (`LoreFs`), `/tmp` (`RamFs`), `/bin` (`ImageFs::System`), `/pkg` (`ImageFs::Packages`),
//!   `/app` (`AppFs`), `/deps` (`DepsFs`), `/mnt` (`SyntheticRootFs`), `/mnt/disk` (`FatFs` per
//!   `DiskMountState`), active `/mnt/<name>` dynamic mounts (`ramfs` or `SubtreeFs` bind-mounts),
//!   `/trash` (`LoreBranchViewFs`), and `/shadow` (`LoreBranchViewFs`).
//! - **Confined packages (`owner == Some(pkg)`, ADR-T2 strict 7-root fence)** do NOT mount `/`,
//!   `/bin`, `/pkg`, `/trash`, or `/shadow`; instead they mount ONLY `/app`, `/deps`,
//!   `/data` (`SubtreeFs` -> `LoreFs:/data`), `/safe/<own>` (`SubtreeFs` -> `LoreFs:/pkg/...`),
//!   `/tmp/<own>` (private `RamFs`), `/mnt`, `/mnt/disk` (when active), and `/mnt/<name>` dynamic
//!   mounts (gated by `service-pm` explicit `/mnt` scoped path grants), returning
//!   `VfsError::PermissionDenied` (`ERR_CAP_DENIED`) for any path outside their 7-root fence!

extern crate alloc;

#[cfg(test)]
use crate::package_image::{MAX_CANDIDATES, OFFICIAL_SOURCE};
use alloc::rc::Rc;
use alloc::string::String;
use fs::fs_impls::ramfs::RamFs;
use fs::vfs::{
    validate_abs_path, validate_component, FsFlags, FsRef, MountNamespace, SubtreeFs,
    SyntheticRootFs, VfsError, VFS_PATH_MAX,
};
#[cfg(not(test))]
use sos_services::package_image::{MAX_CANDIDATES, OFFICIAL_SOURCE};

/// Maximum runtime dynamic `/mnt/<name>` mounts per workspace.
pub const MAX_DYN_MOUNTS: usize = 8;
/// Per-mount node and byte quotas for runtime dynamic `ramfs` mounts.
pub const DYN_RAMFS_MAX_NODES: usize = 64;
pub const DYN_RAMFS_MAX_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskMountState {
    ReadWrite,
    ReadOnly,
    Unmounted,
}

#[derive(Clone)]
pub enum DynMountBacking {
    Ram(RamFs),
    BindLore { subroot: String },
    BindTmp { subroot: String },
}

#[derive(Clone)]
pub struct DynMountEntry {
    pub mountpoint: String,
    pub source_label: String,
    pub backing: DynMountBacking,
    pub readonly: bool,
}

impl DynMountEntry {
    pub fn fs_type_label(&self) -> &'static str {
        match self.backing {
            DynMountBacking::Ram(_) => "ramfs",
            DynMountBacking::BindLore { .. } | DynMountBacking::BindTmp { .. } => "bind",
        }
    }
}

/// Workspace-scoped controlled runtime dynamic mount table.
pub struct DynamicMountTable {
    disk_state: DiskMountState,
    entries: [Option<DynMountEntry>; MAX_DYN_MOUNTS],
}

fn path_is_or_under(path: &str, prefix: &str) -> bool {
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

/// Reject sensitive or cyclic bind-mount source paths with `PermissionDenied` (`ERR_CAP_DENIED`).
/// Note: `/` itself is also forbidden so a root bind-mount can never expose underlying `/safe` or
/// `/pkg` backing directories in `LoreFs`.
pub fn is_forbidden_bind_source(src: &str) -> bool {
    if src == "/" {
        return true;
    }
    for prefix in [
        "/safe", "/pkg", "/bin", "/app", "/deps", "/trash", "/shadow", "/mnt",
    ] {
        if path_is_or_under(src, prefix) {
            return true;
        }
    }
    false
}

/// Validate a dynamic mount target: must be `/mnt/<name>` with a single valid component (`!= "disk"`).
pub fn validate_dyn_mount_target(target: &str) -> Result<&str, VfsError> {
    validate_abs_path(target, VFS_PATH_MAX)?;
    let Some(name) = target.strip_prefix("/mnt/") else {
        return Err(VfsError::PermissionDenied);
    };
    validate_component(name)?;
    if name == "disk" {
        return Err(VfsError::PermissionDenied);
    }
    Ok(name)
}

impl DynamicMountTable {
    pub const fn new() -> Self {
        Self {
            disk_state: DiskMountState::ReadWrite,
            entries: [const { None }; MAX_DYN_MOUNTS],
        }
    }

    #[inline]
    pub fn disk_state(&self) -> DiskMountState {
        self.disk_state
    }

    pub fn entries(&self) -> impl Iterator<Item = &DynMountEntry> {
        self.entries.iter().flatten()
    }

    pub fn set_disk_state(
        &mut self,
        readonly: bool,
        has_writable_fds: bool,
    ) -> Result<(), VfsError> {
        if readonly && self.disk_state == DiskMountState::ReadWrite && has_writable_fds {
            return Err(VfsError::NotEmpty);
        }
        self.disk_state = if readonly {
            DiskMountState::ReadOnly
        } else {
            DiskMountState::ReadWrite
        };
        Ok(())
    }

    pub fn mount_ramfs(&mut self, target: &str, readonly: bool) -> Result<(), VfsError> {
        let _ = validate_dyn_mount_target(target)?;
        if self.entries().any(|e| e.mountpoint == target) {
            return Err(VfsError::AlreadyExists);
        }
        let Some(slot) = self.entries.iter_mut().find(|s| s.is_none()) else {
            return Err(VfsError::NoSpace);
        };
        let ram = RamFs::with_limits(DYN_RAMFS_MAX_NODES, DYN_RAMFS_MAX_BYTES);
        *slot = Some(DynMountEntry {
            mountpoint: String::from(target),
            source_label: String::from("ramfs"),
            backing: DynMountBacking::Ram(ram),
            readonly,
        });
        Ok(())
    }

    pub fn mount_bind(
        &mut self,
        src_abs: &str,
        target: &str,
        readonly: bool,
    ) -> Result<(), VfsError> {
        validate_abs_path(src_abs, VFS_PATH_MAX)?;
        if is_forbidden_bind_source(src_abs) {
            return Err(VfsError::PermissionDenied);
        }
        let _ = validate_dyn_mount_target(target)?;
        if self.entries().any(|e| e.mountpoint == target) {
            return Err(VfsError::AlreadyExists);
        }
        let backing = if path_is_or_under(src_abs, "/tmp") {
            let sub = src_abs.strip_prefix("/tmp").unwrap_or("");
            let subroot = if sub.is_empty() {
                String::from("/")
            } else {
                String::from(sub)
            };
            DynMountBacking::BindTmp { subroot }
        } else {
            DynMountBacking::BindLore {
                subroot: String::from(src_abs),
            }
        };
        let Some(slot) = self.entries.iter_mut().find(|s| s.is_none()) else {
            return Err(VfsError::NoSpace);
        };
        *slot = Some(DynMountEntry {
            mountpoint: String::from(target),
            source_label: String::from(src_abs),
            backing,
            readonly,
        });
        Ok(())
    }

    pub fn umount(&mut self, target: &str, has_busy_fds: bool) -> Result<(), VfsError> {
        validate_abs_path(target, VFS_PATH_MAX)?;
        if target == "/mnt/disk" {
            if self.disk_state == DiskMountState::Unmounted {
                return Err(VfsError::NotFound);
            }
            if has_busy_fds {
                return Err(VfsError::NotEmpty);
            }
            self.disk_state = DiskMountState::Unmounted;
            return Ok(());
        }
        let _ = validate_dyn_mount_target(target)?;
        let Some(idx) = self
            .entries
            .iter()
            .position(|s| s.as_ref().is_some_and(|e| e.mountpoint == target))
        else {
            return Err(VfsError::NotFound);
        };
        if has_busy_fds {
            return Err(VfsError::NotEmpty);
        }
        self.entries[idx] = None;
        Ok(())
    }

    /// Unmount all active dynamic mounts and transition `/mnt/disk` to `Unmounted` during orderly shutdown.
    pub fn unmount_all_for_shutdown(&mut self) -> usize {
        let mut count = 0usize;
        for slot in self.entries.iter_mut() {
            if slot.take().is_some() {
                count += 1;
            }
        }
        if self.disk_state != DiskMountState::Unmounted {
            self.disk_state = DiskMountState::Unmounted;
            count += 1;
        }
        count
    }

    /// Format live mount lines (`<mountpoint> <fstype> <ro|rw> <source>\n`) for `mount` and `df`.
    pub fn format_active_mounts(&self, has_fat_disk: bool) -> (String, usize) {
        let mut out = String::new();
        let mut count = 0usize;
        if has_fat_disk && self.disk_state != DiskMountState::Unmounted {
            let mode = if self.disk_state == DiskMountState::ReadOnly {
                "ro"
            } else {
                "rw"
            };
            out.push_str("/mnt/disk fat32 ");
            out.push_str(mode);
            out.push_str(" virtio-blk1\n");
            count += 1;
        }
        for e in self.entries() {
            out.push_str(&e.mountpoint);
            out.push(' ');
            out.push_str(e.fs_type_label());
            out.push(' ');
            out.push_str(if e.readonly { "ro" } else { "rw" });
            out.push(' ');
            out.push_str(&e.source_label);
            out.push('\n');
            count += 1;
        }
        (out, count)
    }
}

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
    pub dyn_mounts: Option<&'a DynamicMountTable>,
}

fn attach_mnt_entries(
    ns: &mut MountNamespace,
    lore_fs: &FsRef,
    workspace_tmp: &FsRef,
    fat_fs: Option<FsRef>,
    dyn_mounts: Option<&DynamicMountTable>,
) -> Result<(), VfsError> {
    ns.mount(
        "/mnt",
        Rc::new(SyntheticRootFs::new("mntfs", 0x5_0000)),
        FsFlags::RDONLY,
    )?;
    let disk_state = dyn_mounts.map_or(DiskMountState::ReadWrite, DynamicMountTable::disk_state);
    if let Some(fat) = fat_fs {
        match disk_state {
            DiskMountState::ReadWrite => {
                ns.mount("/mnt/disk", fat, FsFlags::empty())?;
            }
            DiskMountState::ReadOnly => {
                ns.mount("/mnt/disk", fat, FsFlags::RDONLY)?;
            }
            DiskMountState::Unmounted => {}
        }
    }
    if let Some(dm) = dyn_mounts {
        for e in dm.entries() {
            let flags = if e.readonly {
                FsFlags::RDONLY
            } else {
                FsFlags::empty()
            };
            let fs: FsRef = match &e.backing {
                DynMountBacking::Ram(ram) => Rc::new(ram.clone()),
                DynMountBacking::BindLore { subroot } => {
                    Rc::new(SubtreeFs::new(lore_fs.clone(), subroot.clone(), flags, false))
                }
                DynMountBacking::BindTmp { subroot } => Rc::new(SubtreeFs::new(
                    workspace_tmp.clone(),
                    subroot.clone(),
                    flags,
                    false,
                )),
            };
            ns.mount(&e.mountpoint, fs, flags)?;
        }
    }
    Ok(())
}

/// Assemble the per-principal `MountNamespace` for an incoming VFS operation.
pub fn build_principal_namespace(inp: NamespaceInputs<'_>) -> Result<MountNamespace, VfsError> {
    match inp.owner {
        None => {
            let mut ns = MountNamespace::new(VfsError::BadPath);
            ns.mount("/", inp.lore_fs.clone(), FsFlags::empty())?;
            ns.mount("/tmp", inp.workspace_tmp.clone(), FsFlags::empty())?;
            ns.mount("/bin", inp.bin_fs, FsFlags::RDONLY)?;
            ns.mount("/pkg", inp.pkg_fs, FsFlags::RDONLY)?;
            ns.mount("/app", inp.app_fs, FsFlags::RDONLY)?;
            ns.mount("/deps", inp.deps_fs, FsFlags::RDONLY)?;
            attach_mnt_entries(
                &mut ns,
                &inp.lore_fs,
                &inp.workspace_tmp,
                inp.fat_fs,
                inp.dyn_mounts,
            )?;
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
                    inp.lore_fs.clone(),
                    owner.safe_backing_subroot(),
                    FsFlags::empty(),
                    true,
                )),
                FsFlags::empty(),
            )?;
            if let Some(pkg_tmp) = inp.package_tmp {
                ns.mount(&owner.tmp_mountpoint(), pkg_tmp, FsFlags::empty())?;
            }
            attach_mnt_entries(
                &mut ns,
                &inp.lore_fs,
                &inp.workspace_tmp,
                inp.fat_fs,
                inp.dyn_mounts,
            )?;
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
            dyn_mounts: None,
        })
        .unwrap();
        ordinary_ns.mkdir("/safe", 1).unwrap();
        ordinary_ns
            .write_path("/safe/key.txt", 0, false, true, b"ordinary", 2)
            .unwrap();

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
            dyn_mounts: None,
        })
        .unwrap();
        off_ns
            .write_path("/safe/key.txt/value", 0, false, true, b"official-priv", 3)
            .unwrap();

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
            dyn_mounts: None,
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

        let mut buf = [0u8; 32];
        let n = ordinary_ns.read_at("/safe/key.txt", 0, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"ordinary");

        off_ns
            .write_path("/tmp/key.txt/ephemeral", 0, false, true, b"temp", 5)
            .unwrap();
        temps.release(1).unwrap();
        let fresh_tmp = temps.mount(1).unwrap();
        assert_eq!(fresh_tmp.used_bytes(), 0);
    }

    #[test]
    fn dynamic_mounts_enforce_bind_security_ro_remount_and_busy_umount() {
        let lore_backing: FsRef = Rc::new(RamFs::new());
        let ws_tmp: FsRef = Rc::new(RamFs::new());
        let fat_sim: FsRef = Rc::new(RamFs::new());
        let mut dm = DynamicMountTable::new();

        // Forbidden bind sources are strictly denied with PermissionDenied.
        for bad_src in [
            "/",
            "/safe",
            "/safe/secret",
            "/pkg",
            "/pkg/sum",
            "/bin",
            "/bin/ls",
            "/app",
            "/deps",
            "/trash/old",
            "/shadow/peer",
            "/mnt",
            "/mnt/disk",
        ] {
            assert_eq!(
                dm.mount_bind(bad_src, "/mnt/escape", false),
                Err(VfsError::PermissionDenied),
                "must reject {bad_src}"
            );
        }
        // Mounting outside `/mnt/<single_name>` or over `/mnt/disk` is denied.
        assert_eq!(
            dm.mount_ramfs("/data", false),
            Err(VfsError::PermissionDenied)
        );
        assert_eq!(
            dm.mount_ramfs("/mnt/disk", false),
            Err(VfsError::PermissionDenied)
        );
        assert_eq!(dm.mount_ramfs("/mnt/a/b", false), Err(VfsError::BadPath));

        // Seed `/data/shared/hello.txt` in Lore backing, then mount read-only bind + writable ramfs.
        lore_backing
            .root_inode()
            .create("data", fs::vfs::NodeKind::Dir, 1)
            .unwrap()
            .create("shared", fs::vfs::NodeKind::Dir, 1)
            .unwrap()
            .create("hello.txt", fs::vfs::NodeKind::File, 1)
            .unwrap()
            .write_at(0, b"bind-ok", 1)
            .unwrap();
        dm.mount_bind("/data/shared", "/mnt/shared", true).unwrap();
        dm.mount_ramfs("/mnt/scratch", false).unwrap();
        let (active_listing, active_count) = dm.format_active_mounts(true);
        assert_eq!(active_count, 3);
        assert!(active_listing.contains("/mnt/disk fat32 rw virtio-blk1\n"));
        assert!(active_listing.contains("/mnt/shared bind ro /data/shared\n"));
        assert!(active_listing.contains("/mnt/scratch ramfs rw ramfs\n"));

        let ns = build_principal_namespace(NamespaceInputs {
            owner: None,
            lore_fs: lore_backing.clone(),
            workspace_tmp: ws_tmp.clone(),
            package_tmp: None,
            bin_fs: dummy_ro("sysimg"),
            pkg_fs: dummy_ro("pkgfs"),
            app_fs: dummy_ro("appfs"),
            deps_fs: dummy_ro("depsfs"),
            fat_fs: Some(fat_sim.clone()),
            trash_fs: dummy_ro("lore-ro"),
            shadow_fs: dummy_ro("lore-ro"),
            dyn_mounts: Some(&dm),
        })
        .unwrap();

        let mut buf = [0u8; 16];
        let n = ns.read_at("/mnt/shared/hello.txt", 0, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"bind-ok");
        assert_eq!(
            ns.write_path("/mnt/shared/hello.txt", 0, false, true, b"no", 2),
            Err(VfsError::ReadOnly)
        );
        ns.write_path("/mnt/scratch/run.txt", 0, false, true, b"ram-ok", 2)
            .unwrap();

        // Busy FD prevents umount (`NotEmpty`), succeeds once FD closes.
        assert_eq!(dm.umount("/mnt/scratch", true), Err(VfsError::NotEmpty));
        dm.umount("/mnt/scratch", false).unwrap();

        // `/mnt/disk` read-only remount and umount.
        assert_eq!(dm.set_disk_state(true, true), Err(VfsError::NotEmpty));
        dm.set_disk_state(true, false).unwrap();
        let ns_ro = build_principal_namespace(NamespaceInputs {
            owner: None,
            lore_fs: lore_backing,
            workspace_tmp: ws_tmp,
            package_tmp: None,
            bin_fs: dummy_ro("sysimg"),
            pkg_fs: dummy_ro("pkgfs"),
            app_fs: dummy_ro("appfs"),
            deps_fs: dummy_ro("depsfs"),
            fat_fs: Some(fat_sim),
            trash_fs: dummy_ro("lore-ro"),
            shadow_fs: dummy_ro("lore-ro"),
            dyn_mounts: Some(&dm),
        })
        .unwrap();
        assert_eq!(
            ns_ro.write_path("/mnt/disk/a.txt", 0, false, true, b"x", 3),
            Err(VfsError::ReadOnly)
        );
        dm.umount("/mnt/disk", false).unwrap();
        assert_eq!(dm.disk_state(), DiskMountState::Unmounted);

        // Shutdown teardown unmounts all remaining dynamic mounts and `/mnt/disk` in one pass.
        dm.set_disk_state(false, false).unwrap();
        assert_eq!(dm.unmount_all_for_shutdown(), 2);
        assert_eq!(dm.disk_state(), DiskMountState::Unmounted);
        assert_eq!(dm.format_active_mounts(true).1, 0);
    }
}
