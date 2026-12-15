//! Read-only system command, active package, and per-package views (`/bin`, `/pkg`, `/app`, `/deps`).
//!
//! - `/bin` (`ImageFs::System`): Sealed system PIEs + dynamic `ActionView` projections
//!   (`#!action rpc <iface>.<op>` or static/dynamic package targets).
//! - `/pkg` (`ImageFs::Packages`): Multi-version Realm (`@<realm>`) and package-source tree across
//!   both static boot slots (`0..15`) and online Lore CAS dynamic slots (`16..31`).
//! - `/app` (`AppFs`): Running package's own `manifest` + `payload` (empty for non-package callers).
//! - `/deps` (`DepsFs`): Running package's declared **direct** dependencies only.

use alloc::{rc::Rc, string::String, vec::Vec};
use core::any::Any;

use fs::vfs::{
    validate_component, DirEntry, FileSystem, FsFlags, Inode, InodeRef, NodeKind, NodeMeta, StatFs,
    VfsError,
};
use shared::{Error, Message};
use sos_services::{
    action_view::{
        decode_action_query_reply, decode_pkg_deps_reply, encode_action_query_by_index,
        encode_action_query_by_name, encode_pkg_deps_req, ActionEntry, ActionTarget, DepAlias,
        ResolvedDep, MAX_ACTIONS,
    },
    asm_protocol::{CMD_ACTIVE_PACKAGES, REALM_DEFAULT},
    bin_protocol::BIN_APPS,
    package_image::{
        boot_catalog, parse_mount_realm, ActiveSelection, Carrier, CatalogEntry, DYN_PKG_SLOT_BASE,
        OFFICIAL_SOURCE,
    },
    pm_protocol::IP_PID,
    reg_protocol::{CMD_ACTION_QUERY, CMD_QUERY_PKG_DEPS},
    syscall,
    system_image::boot_image,
};

use super::ipc::{payload_u64, wait_service_reply};
use super::store_ipc::{query_unified_catalog, store_checkout_bytes};

#[derive(Clone, Copy)]
pub enum ImageFs {
    System,
    Packages,
}

/// `ADR-T2`: Running package's read-only self view `/app`.
#[derive(Clone, Copy)]
pub struct AppFs {
    pub slot_plus_1: u8,
    pub realm: u8,
}

/// `ADR-T2`: Running package's read-only direct-dependency view `/deps`.
#[derive(Clone, Copy)]
pub struct DepsFs {
    pub slot_plus_1: u8,
    pub realm: u8,
}

#[derive(Clone, Copy)]
enum PayloadBacking {
    Static(&'static [u8]),
    Cas { rev: [u8; 32], len: usize },
}

fn backing_for_entry(pkg: &CatalogEntry<'_>) -> Result<PayloadBacking, VfsError> {
    if pkg.slot < DYN_PKG_SLOT_BASE {
        let static_pkg = boot_catalog()
            .and_then(|c| c.get(pkg.slot))
            .ok_or(VfsError::Backend)?;
        Ok(PayloadBacking::Static(static_pkg.image))
    } else if let Some(rev) = pkg.dyn_payload_rev {
        Ok(PayloadBacking::Cas {
            rev,
            len: pkg.payload_len,
        })
    } else {
        Err(VfsError::Backend)
    }
}

fn active_selection() -> Result<ActiveSelection, VfsError> {
    let mut req = Message::new();
    req.payload[0] = CMD_ACTIVE_PACKAGES;
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return Err(VfsError::Backend);
    }
    let rep = wait_service_reply(IP_PID, CMD_ACTIVE_PACKAGES);
    Ok(ActiveSelection::from_u64(payload_u64(&rep, 8)))
}

fn query_actions_list() -> Vec<ActionEntry> {
    let mut out = Vec::new();
    let mut req = Message::new();
    encode_action_query_by_index(&mut req.payload, CMD_ACTION_QUERY, 0);
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return out;
    }
    let rep = wait_service_reply(IP_PID, CMD_ACTION_QUERY);
    let Ok((total, first)) = decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY) else {
        return out;
    };
    if let Some(entry) = first {
        out.push(entry);
    }
    let limit = (total as usize).min(MAX_ACTIONS);
    for idx in 1..limit {
        let mut r_idx = Message::new();
        encode_action_query_by_index(&mut r_idx.payload, CMD_ACTION_QUERY, idx as u8);
        if syscall::ipc_send(IP_PID, &r_idx) != Error::Success {
            break;
        }
        let r = wait_service_reply(IP_PID, CMD_ACTION_QUERY);
        if let Ok((_, Some(entry))) = decode_action_query_reply(&r.payload, CMD_ACTION_QUERY) {
            out.push(entry);
        }
    }
    out
}

fn query_action_by_name(name: &str) -> Option<ActionEntry> {
    let mut req = Message::new();
    if !encode_action_query_by_name(&mut req.payload, CMD_ACTION_QUERY, name.as_bytes()) {
        return None;
    }
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return None;
    }
    let rep = wait_service_reply(IP_PID, CMD_ACTION_QUERY);
    match decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY) {
        Ok((_, entry)) => entry,
        Err(_) => None,
    }
}

fn query_direct_deps(slot_plus_1: u8, realm: u8) -> Result<Vec<ResolvedDep>, VfsError> {
    if slot_plus_1 == 0 || realm == 0 {
        return Ok(Vec::new());
    }
    let mut req = Message::new();
    encode_pkg_deps_req(&mut req.payload, CMD_QUERY_PKG_DEPS, slot_plus_1 - 1, realm);
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return Err(VfsError::Backend);
    }
    let rep = wait_service_reply(IP_PID, CMD_QUERY_PKG_DEPS);
    match decode_pkg_deps_reply(&rep.payload, CMD_QUERY_PKG_DEPS) {
        Ok((count, deps)) => Ok(deps[..count].to_vec()),
        Err(Error::NotFound) => Ok(Vec::new()),
        Err(_) => Err(VfsError::Backend),
    }
}

fn format_pkg_manifest(pkg: &CatalogEntry<'_>, realm: u32) -> Vec<u8> {
    let carrier = match pkg.carrier {
        Carrier::Elf => "elf",
        Carrier::Wasm => "wasm",
    };
    let mut deps = String::new();
    for i in 0..pkg.d_count {
        if i > 0 {
            deps.push(',');
        }
        let alias = DepAlias::from_u32_le(pkg.d_keys[i]);
        deps.push_str(core::str::from_utf8(alias.as_trimmed()).unwrap_or("?"));
    }
    if deps.is_empty() {
        deps.push('-');
    }
    alloc::format!(
        "name={} version={} source={} carrier={} realm=@{} deps={}\n",
        pkg.name,
        pkg.version,
        pkg.source,
        carrier,
        realm,
        deps
    )
    .into_bytes()
}

fn hash_ino(base: u64, bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    base ^ (h & 0xFFFF)
}

fn push_unique_dir(out: &mut Vec<DirEntry>, base_ino: u64, name: String) {
    if !out.iter().any(|existing| existing.name == name) {
        let ino = hash_ino(base_ino, name.as_bytes());
        out.push(DirEntry::new(ino, name, NodeKind::Dir));
    }
}

impl FileSystem for ImageFs {
    fn fs_type(&self) -> &'static str {
        match self {
            Self::System => "sysimg",
            Self::Packages => "pkgfs",
        }
    }

    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY.union(FsFlags::SYNTHETIC)
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        match self {
            Self::System => {
                let bytes = boot_image().map(|img| img.total_bytes() as u64).unwrap_or(0);
                let actions = query_actions_list().len() as u64;
                Ok(StatFs {
                    fs_type: "sysimg",
                    bsize: 1024,
                    blocks: bytes / 1024,
                    bfree: 0,
                    bavail: 0,
                    files: BIN_APPS.len() as u64 + actions,
                    ffree: actions,
                    flags: self.flags(),
                    namelen: 63,
                })
            }
            Self::Packages => {
                let catalog = query_unified_catalog();
                let ws_id = syscall::my_ws_id();
                let active = active_selection()?;
                let mut count = 0u64;
                let mut bytes = 0u64;
                for (slot, _) in active.iter() {
                    if let Some(pkg) = catalog.get(slot) {
                        if pkg.visible_to(ws_id) {
                            count += 1;
                            bytes += pkg.payload_len as u64;
                        }
                    }
                }
                Ok(StatFs {
                    fs_type: "pkgfs",
                    bsize: 1024,
                    blocks: bytes / 1024,
                    bfree: 0,
                    bavail: 0,
                    files: count,
                    ffree: 0,
                    flags: self.flags(),
                    namelen: 63,
                })
            }
        }
    }
}

impl Inode for ImageFs {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino: 1,
        })
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        if let Self::System = self {
            boot_image().ok_or(VfsError::Backend)?;
            let mut out: Vec<DirEntry> = BIN_APPS
                .iter()
                .enumerate()
                .map(|(slot, app)| DirEntry::new(slot as u64 + 2, app.name, NodeKind::File))
                .collect();
            for entry in query_actions_list() {
                let act_name = entry.name.as_str();
                if !act_name.is_empty() && !out.iter().any(|e| e.name == act_name) {
                    out.push(DirEntry::new(
                        hash_ino(0x2_0000, act_name.as_bytes()),
                        act_name,
                        NodeKind::File,
                    ));
                }
            }
            return Ok(out.into_iter().skip(offset).collect());
        }
        let catalog = query_unified_catalog();
        let ws_id = syscall::my_ws_id();
        let active = active_selection()?;
        let mut out = Vec::new();
        for (slot, realm) in active.iter() {
            let pkg = catalog.get(slot).ok_or(VfsError::Backend)?;
            if !pkg.visible_to(ws_id) {
                continue;
            }
            if realm == REALM_DEFAULT {
                if pkg.is_official() {
                    let ino = (u64::from(realm) << 8) | (slot as u64 + 2);
                    out.push(DirEntry::new(ino, pkg.name, NodeKind::File));
                } else {
                    push_unique_dir(&mut out, 0x100, String::from(pkg.source));
                }
            } else {
                push_unique_dir(&mut out, 0x200, alloc::format!("@{realm}"));
            }
        }
        Ok(out.into_iter().skip(offset).collect())
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        match self {
            Self::System => {
                let sys = boot_image().ok_or(VfsError::Backend)?;
                if let Some(slot) = BIN_APPS.iter().position(|app| app.name == name) {
                    let image = sys.file(slot).ok_or(VfsError::Backend)?;
                    return Ok(Rc::new(ImageFile {
                        slot,
                        realm: 0,
                        backing: PayloadBacking::Static(image),
                    }));
                }
                let Some(entry) = query_action_by_name(name) else {
                    return Err(VfsError::NotFound);
                };
                match entry.target {
                    ActionTarget::Package { slot, realm } => {
                        let catalog = query_unified_catalog();
                        let pkg = catalog.get(slot as usize).ok_or(VfsError::NotFound)?;
                        if !pkg.visible_to(syscall::my_ws_id()) {
                            return Err(VfsError::NotFound);
                        }
                        Ok(Rc::new(ImageFile {
                            slot: slot as usize,
                            realm: u32::from(realm),
                            backing: backing_for_entry(&pkg)?,
                        }))
                    }
                    ActionTarget::TypedRpc { iface, op } => {
                        let iface_s = core::str::from_utf8(iface.as_trimmed()).unwrap_or("?");
                        let op_s = core::str::from_utf8(op.as_trimmed()).unwrap_or("?");
                        let desc = alloc::format!("#!action rpc {iface_s}.{op_s}\n").into_bytes();
                        Ok(Rc::new(BytesFile {
                            ino: hash_ino(0x2_0000, name.as_bytes()),
                            bytes: desc,
                        }))
                    }
                }
            }
            Self::Packages => {
                let catalog = query_unified_catalog();
                let ws_id = syscall::my_ws_id();
                let active = active_selection()?;
                if let Some(realm) = parse_mount_realm(name) {
                    let has_any = active.iter().any(|(slot, r)| {
                        r == realm && catalog.get(slot).is_some_and(|p| p.visible_to(ws_id))
                    });
                    if has_any {
                        return Ok(Rc::new(PkgDir {
                            realm,
                            source: None,
                        }));
                    }
                    return Err(VfsError::NotFound);
                }
                if let Some((slot, realm, pkg)) = catalog.find_active_path(name, active, ws_id) {
                    return Ok(Rc::new(ImageFile {
                        slot,
                        realm,
                        backing: backing_for_entry(&pkg)?,
                    }));
                }
                if name != OFFICIAL_SOURCE && !name.starts_with('@') {
                    for (slot, r) in active.iter() {
                        if r != REALM_DEFAULT {
                            continue;
                        }
                        if let Some(pkg) = catalog.get(slot) {
                            if pkg.visible_to(ws_id) && pkg.source == name {
                                return Ok(Rc::new(PkgDir {
                                    realm: REALM_DEFAULT,
                                    source: Some(String::from(pkg.source)),
                                }));
                            }
                        }
                    }
                }
                Err(VfsError::NotFound)
            }
        }
    }
}

impl FileSystem for AppFs {
    fn fs_type(&self) -> &'static str {
        "appfs"
    }

    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY.union(FsFlags::SYNTHETIC)
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl Inode for AppFs {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino: 0x3_0000 | (u64::from(self.realm) << 8) | u64::from(self.slot_plus_1),
        })
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        if self.slot_plus_1 == 0 || self.realm == 0 {
            return Ok(Vec::new());
        }
        let slot = (self.slot_plus_1 - 1) as usize;
        let catalog = query_unified_catalog();
        if catalog.get(slot).is_none() {
            return Ok(Vec::new());
        }
        let base_ino = self.ino();
        let entries = [
            DirEntry::new(base_ino ^ 0x0100, "manifest", NodeKind::File),
            DirEntry::new(base_ino ^ 0x0200, "payload", NodeKind::File),
        ];
        Ok(entries.into_iter().skip(offset).collect())
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        if self.slot_plus_1 == 0 || self.realm == 0 {
            return Err(VfsError::NotFound);
        }
        let slot = (self.slot_plus_1 - 1) as usize;
        let catalog = query_unified_catalog();
        let pkg = catalog.get(slot).ok_or(VfsError::NotFound)?;
        let realm = u32::from(self.realm);
        match name {
            "manifest" => Ok(Rc::new(BytesFile {
                ino: self.ino() ^ 0x0100,
                bytes: format_pkg_manifest(&pkg, realm),
            })),
            "payload" => Ok(Rc::new(ImageFile {
                slot,
                realm,
                backing: backing_for_entry(&pkg)?,
            })),
            _ => Err(VfsError::NotFound),
        }
    }
}

impl FileSystem for DepsFs {
    fn fs_type(&self) -> &'static str {
        "depsfs"
    }

    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY.union(FsFlags::SYNTHETIC)
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl Inode for DepsFs {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino: 0x4_0000 | (u64::from(self.realm) << 8) | u64::from(self.slot_plus_1),
        })
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let deps = query_direct_deps(self.slot_plus_1, self.realm)?;
        let mut out = Vec::with_capacity(deps.len());
        for d in deps {
            if let Ok(alias) = core::str::from_utf8(d.alias.as_trimmed()) {
                if !alias.is_empty() {
                    out.push(DirEntry::new(
                        hash_ino(0x4_8000, alias.as_bytes()),
                        alias,
                        NodeKind::Dir,
                    ));
                }
            }
        }
        Ok(out.into_iter().skip(offset).collect())
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        let deps = query_direct_deps(self.slot_plus_1, self.realm)?;
        let found = deps
            .into_iter()
            .find(|d| d.alias.as_trimmed() == name.as_bytes())
            .ok_or(VfsError::NotFound)?;
        Ok(Rc::new(DepAliasDir { dep: found }))
    }
}

struct DepAliasDir {
    dep: ResolvedDep,
}

impl Inode for DepAliasDir {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino: hash_ino(0x4_8000, self.dep.alias.as_trimmed()),
        })
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let base_ino = self.ino();
        let mut out = Vec::with_capacity(2);
        out.push(DirEntry::new(base_ino ^ 1, "manifest", NodeKind::File));
        if self.dep.provider_realm > 0 {
            out.push(DirEntry::new(base_ino ^ 3, "payload", NodeKind::File));
        }
        Ok(out.into_iter().skip(offset).collect())
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        if self.dep.provider_realm == 0 {
            if name == "manifest" {
                let alias_s = core::str::from_utf8(self.dep.alias.as_trimmed()).unwrap_or("?");
                let bytes = alloc::format!(
                    "alias={} kind=service pid={}\n",
                    alias_s,
                    self.dep.target_id
                )
                .into_bytes();
                return Ok(Rc::new(BytesFile {
                    ino: self.ino() ^ 1,
                    bytes,
                }));
            }
            return Err(VfsError::NotFound);
        }
        let slot = self.dep.target_id as usize;
        let realm = u32::from(self.dep.provider_realm);
        let catalog = query_unified_catalog();
        let pkg = catalog.get(slot).ok_or(VfsError::NotFound)?;
        match name {
            "manifest" => Ok(Rc::new(BytesFile {
                ino: self.ino() ^ 2,
                bytes: format_pkg_manifest(&pkg, realm),
            })),
            "payload" => Ok(Rc::new(ImageFile {
                slot,
                realm,
                backing: backing_for_entry(&pkg)?,
            })),
            _ => Err(VfsError::NotFound),
        }
    }
}

struct PkgDir {
    realm: u32,
    source: Option<String>,
}

impl Inode for PkgDir {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        let base = 0x100u64 + u64::from(self.realm) * 64;
        let ino = match self.source.as_deref() {
            None => base,
            Some(src) => {
                let mut h = 1u64;
                for &b in src.as_bytes() {
                    h = h.wrapping_mul(31).wrapping_add(u64::from(b));
                }
                base + 1 + (h % 60)
            }
        };
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino,
        })
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let catalog = query_unified_catalog();
        let ws_id = syscall::my_ws_id();
        let active = active_selection()?;
        let mut out = Vec::new();
        for (slot, r) in active.iter() {
            if r != self.realm {
                continue;
            }
            let pkg = catalog.get(slot).ok_or(VfsError::Backend)?;
            if !pkg.visible_to(ws_id) {
                continue;
            }
            match self.source.as_deref() {
                None => {
                    if pkg.is_official() {
                        let ino = (u64::from(r) << 8) | (slot as u64 + 2);
                        out.push(DirEntry::new(ino, pkg.name, NodeKind::File));
                    } else {
                        push_unique_dir(&mut out, 0x300, String::from(pkg.source));
                    }
                }
                Some(src) => {
                    if pkg.source == src {
                        let ino = (u64::from(r) << 8) | (slot as u64 + 2);
                        out.push(DirEntry::new(ino, pkg.name, NodeKind::File));
                    }
                }
            }
        }
        Ok(out.into_iter().skip(offset).collect())
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        let catalog = query_unified_catalog();
        let ws_id = syscall::my_ws_id();
        let active = active_selection()?;
        match self.source.as_deref() {
            None => {
                if name.starts_with('@') {
                    return Err(VfsError::NotFound);
                }
                for (slot, r) in active.iter() {
                    if r != self.realm {
                        continue;
                    }
                    if let Some(pkg) = catalog.get(slot) {
                        if pkg.visible_to(ws_id) && pkg.is_official() && pkg.name == name {
                            return Ok(Rc::new(ImageFile {
                                slot,
                                realm: self.realm,
                                backing: backing_for_entry(&pkg)?,
                            }));
                        }
                    }
                }
                if name != OFFICIAL_SOURCE {
                    for (slot, r) in active.iter() {
                        if r != self.realm {
                            continue;
                        }
                        if let Some(pkg) = catalog.get(slot) {
                            if pkg.visible_to(ws_id) && pkg.source == name {
                                return Ok(Rc::new(PkgDir {
                                    realm: self.realm,
                                    source: Some(String::from(pkg.source)),
                                }));
                            }
                        }
                    }
                }
                Err(VfsError::NotFound)
            }
            Some(src) => {
                for (slot, r) in active.iter() {
                    if r != self.realm {
                        continue;
                    }
                    if let Some(pkg) = catalog.get(slot) {
                        if pkg.visible_to(ws_id) && pkg.source == src && pkg.name == name {
                            return Ok(Rc::new(ImageFile {
                                slot,
                                realm: self.realm,
                                backing: backing_for_entry(&pkg)?,
                            }));
                        }
                    }
                }
                Err(VfsError::NotFound)
            }
        }
    }
}

struct ImageFile {
    slot: usize,
    realm: u32,
    backing: PayloadBacking,
}

impl Inode for ImageFile {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        let size = match self.backing {
            PayloadBacking::Static(image) => image.len() as u64,
            PayloadBacking::Cas { len, .. } => len as u64,
        };
        Ok(NodeMeta {
            kind: NodeKind::File,
            size,
            mtime: 0,
            ino: (u64::from(self.realm) << 8) | (self.slot as u64 + 2),
        })
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        match self.backing {
            PayloadBacking::Static(image) => {
                let rest = image.get(start..).unwrap_or_default();
                let n = buf.len().min(rest.len());
                buf[..n].copy_from_slice(&rest[..n]);
                Ok(n)
            }
            PayloadBacking::Cas { rev, len } => {
                if start >= len || buf.is_empty() {
                    return Ok(0);
                }
                let bytes = store_checkout_bytes(&rev)?;
                let rest = bytes.get(start..).unwrap_or_default();
                let n = buf.len().min(rest.len());
                buf[..n].copy_from_slice(&rest[..n]);
                Ok(n)
            }
        }
    }
}

struct BytesFile {
    ino: u64,
    bytes: Vec<u8>,
}

impl Inode for BytesFile {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::File,
            size: self.bytes.len() as u64,
            mtime: 0,
            ino: self.ino,
        })
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        let rest = self.bytes.get(start..).unwrap_or_default();
        let n = buf.len().min(rest.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}
