//! 系统命令、活动包与当前运行包专属只读视图（`/bin`、`/pkg`、`/app`、`/deps`）。
//! - `/bin`（`ImageFs::System`）：封存系统 PIE + `ActionView` 动态投影动作（包目标或类型化 RPC 描述符）
//! - `/pkg`（`ImageFs::Packages`）：按多版本 Realm 与包源暴露分层虚拟目录
//! - `/app`（`AppFs`）：当前运行包自身的只读清单（`manifest`）与载荷（`payload`）；非包主体下为空只读目录
//! - `/deps`（`DepsFs`）：当前运行包声明的**直接依赖**只读投影（`/deps/<alias>/{manifest[,payload]}`），严禁暴露传递依赖

use alloc::{rc::Rc, string::String, vec::Vec};
use fs::vfs::{FileOps, FileSystem, FsFlags, Inode, InodeRef, NodeKind, VfsError};
use shared::{Error, Message};
use sos_services::{
    action_view::{
        decode_action_query_reply, decode_pkg_deps_reply, encode_action_query_by_index,
        encode_action_query_by_name, encode_pkg_deps_req, ActionEntry, ActionTarget, DepAlias,
        ResolvedDep, MAX_ACTIONS,
    },
    asm_protocol::{CMD_ACTIVE_PACKAGES, REALM_DEFAULT},
    bin_protocol::BIN_APPS,
    reg_protocol::{CMD_ACTION_QUERY, CMD_QUERY_PKG_DEPS},
    package_image::{
        boot_catalog, parse_mount_realm, ActiveSelection, Carrier, Package, OFFICIAL_SOURCE,
    },
    pm_protocol::IP_PID,
    syscall,
    system_image::boot_image,
};

#[derive(Clone, Copy)]
pub(super) enum ImageFs {
    System,
    Packages,
}

/// `ADR-T2`：当前运行包自身只读根视图 `/app`。
#[derive(Clone, Copy)]
pub(super) struct AppFs {
    pub slot_plus_1: u8,
    pub realm: u8,
}

impl AppFs {
    pub const EMPTY: Self = Self {
        slot_plus_1: 0,
        realm: 0,
    };
}

/// `ADR-T2`：当前运行包声明的直接依赖只读投影 `/deps`。
#[derive(Clone, Copy)]
pub(super) struct DepsFs {
    pub slot_plus_1: u8,
    pub realm: u8,
}

impl DepsFs {
    pub const EMPTY: Self = Self {
        slot_plus_1: 0,
        realm: 0,
    };
}

fn active_selection() -> Result<ActiveSelection, VfsError> {
    let mut req = Message::new();
    req.payload[0] = CMD_ACTIVE_PACKAGES;
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return Err(VfsError::Backend);
    }
    let reply = super::wait_service_reply(IP_PID, CMD_ACTIVE_PACKAGES);
    Ok(ActiveSelection::from_u64(super::payload_u64(&reply, 8)))
}

fn query_actions_list() -> Vec<ActionEntry> {
    let mut out = Vec::new();
    let mut req = Message::new();
    encode_action_query_by_index(&mut req.payload, CMD_ACTION_QUERY, 0);
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return out;
    }
    let reply = super::wait_service_reply(IP_PID, CMD_ACTION_QUERY);
    let Ok((total, first)) = decode_action_query_reply(&reply.payload, CMD_ACTION_QUERY) else {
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
        let rep = super::wait_service_reply(IP_PID, CMD_ACTION_QUERY);
        if let Ok((_, Some(entry))) = decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY) {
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
    let reply = super::wait_service_reply(IP_PID, CMD_ACTION_QUERY);
    match decode_action_query_reply(&reply.payload, CMD_ACTION_QUERY) {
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
    let reply = super::wait_service_reply(IP_PID, CMD_QUERY_PKG_DEPS);
    match decode_pkg_deps_reply(&reply.payload, CMD_QUERY_PKG_DEPS) {
        Ok((count, deps)) => Ok(deps[..count].to_vec()),
        Err(Error::NotFound) => Ok(Vec::new()),
        Err(_) => Err(VfsError::Backend),
    }
}

fn format_pkg_manifest(pkg: &Package<'_>, realm: u32) -> Vec<u8> {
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

fn push_unique_dir(out: &mut Vec<(String, NodeKind)>, name: String) {
    if !out.iter().any(|(existing, _)| existing == &name) {
        out.push((name, NodeKind::Dir));
    }
}

impl FileSystem for ImageFs {
    fn name(&self) -> &'static str {
        match self {
            Self::System => "binfs",
            Self::Packages => "pkgfs",
        }
    }
    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY
    }
    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl FileOps for ImageFs {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        if let Self::System = self {
            boot_image().ok_or(VfsError::Backend)?;
            let mut out: Vec<(String, NodeKind)> = BIN_APPS
                .iter()
                .map(|app| (String::from(app.name), NodeKind::File))
                .collect();
            for entry in query_actions_list() {
                let act_name = entry.name.as_str();
                if !act_name.is_empty() && !out.iter().any(|(n, _)| n == act_name) {
                    out.push((String::from(act_name), NodeKind::File));
                }
            }
            return Ok(out.into_iter().skip(offset as usize).collect());
        }
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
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
                    out.push((String::from(pkg.name), NodeKind::File));
                } else {
                    push_unique_dir(&mut out, String::from(pkg.source));
                }
            } else {
                push_unique_dir(&mut out, alloc::format!("@{realm}"));
            }
        }
        Ok(out.into_iter().skip(offset as usize).collect())
    }
}

impl Inode for ImageFs {
    fn ino(&self) -> u64 {
        1
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        match self {
            Self::System => {
                let sys = boot_image().ok_or(VfsError::Backend)?;
                if let Some(slot) = BIN_APPS.iter().position(|app| app.name == name) {
                    let image = sys.file(slot).ok_or(VfsError::Backend)?;
                    return Ok(Rc::new(ImageFile {
                        slot,
                        realm: 0,
                        image,
                    }));
                }
                let Some(entry) = query_action_by_name(name) else {
                    return Err(VfsError::NotFound);
                };
                match entry.target {
                    ActionTarget::Package { slot, realm } => {
                        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
                        let pkg = catalog.get(slot as usize).ok_or(VfsError::NotFound)?;
                        if !pkg.visible_to(syscall::my_ws_id()) {
                            return Err(VfsError::NotFound);
                        }
                        Ok(Rc::new(ImageFile {
                            slot: slot as usize,
                            realm: u32::from(realm),
                            image: pkg.image,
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
                let catalog = boot_catalog().ok_or(VfsError::Backend)?;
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
                        image: pkg.image,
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
                                    source: Some(pkg.source),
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
    fn name(&self) -> &'static str {
        "appfs"
    }
    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY
    }
    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl FileOps for AppFs {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        if self.slot_plus_1 == 0 || self.realm == 0 {
            return Ok(Vec::new());
        }
        let slot = (self.slot_plus_1 - 1) as usize;
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
        if catalog.get(slot).is_none() {
            return Ok(Vec::new());
        }
        let entries = [
            (String::from("manifest"), NodeKind::File),
            (String::from("payload"), NodeKind::File),
        ];
        Ok(entries.into_iter().skip(offset as usize).collect())
    }
}

impl Inode for AppFs {
    fn ino(&self) -> u64 {
        0x3_0000 | (u64::from(self.realm) << 8) | u64::from(self.slot_plus_1)
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        if self.slot_plus_1 == 0 || self.realm == 0 {
            return Err(VfsError::NotFound);
        }
        let slot = (self.slot_plus_1 - 1) as usize;
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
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
                image: pkg.image,
            })),
            _ => Err(VfsError::NotFound),
        }
    }
}

impl FileSystem for DepsFs {
    fn name(&self) -> &'static str {
        "depsfs"
    }
    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY
    }
    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }
}

impl FileOps for DepsFs {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let deps = query_direct_deps(self.slot_plus_1, self.realm)?;
        let mut out = Vec::with_capacity(deps.len());
        for d in deps {
            if let Ok(alias) = core::str::from_utf8(d.alias.as_trimmed()) {
                if !alias.is_empty() {
                    out.push((String::from(alias), NodeKind::Dir));
                }
            }
        }
        Ok(out.into_iter().skip(offset as usize).collect())
    }
}

impl Inode for DepsFs {
    fn ino(&self) -> u64 {
        0x4_0000 | (u64::from(self.realm) << 8) | u64::from(self.slot_plus_1)
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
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

impl FileOps for DepAliasDir {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let mut out = Vec::with_capacity(2);
        out.push((String::from("manifest"), NodeKind::File));
        if self.dep.provider_realm > 0 {
            out.push((String::from("payload"), NodeKind::File));
        }
        Ok(out.into_iter().skip(offset as usize).collect())
    }
}

impl Inode for DepAliasDir {
    fn ino(&self) -> u64 {
        hash_ino(0x4_8000, self.dep.alias.as_trimmed())
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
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
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
        let pkg = catalog.get(slot).ok_or(VfsError::NotFound)?;
        match name {
            "manifest" => Ok(Rc::new(BytesFile {
                ino: self.ino() ^ 2,
                bytes: format_pkg_manifest(&pkg, realm),
            })),
            "payload" => Ok(Rc::new(ImageFile {
                slot,
                realm,
                image: pkg.image,
            })),
            _ => Err(VfsError::NotFound),
        }
    }
}

struct PkgDir {
    realm: u32,
    source: Option<&'static str>,
}

impl FileOps for PkgDir {
    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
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
            match self.source {
                None => {
                    if pkg.is_official() {
                        out.push((String::from(pkg.name), NodeKind::File));
                    } else {
                        push_unique_dir(&mut out, String::from(pkg.source));
                    }
                }
                Some(src) => {
                    if pkg.source == src {
                        out.push((String::from(pkg.name), NodeKind::File));
                    }
                }
            }
        }
        Ok(out.into_iter().skip(offset as usize).collect())
    }
}

impl Inode for PkgDir {
    fn ino(&self) -> u64 {
        let base = 0x100u64 + u64::from(self.realm) * 64;
        match self.source {
            None => base,
            Some(src) => {
                let mut h = 1u64;
                for &b in src.as_bytes() {
                    h = h.wrapping_mul(31).wrapping_add(u64::from(b));
                }
                base + 1 + (h % 60)
            }
        }
    }
    fn type_(&self) -> NodeKind {
        NodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn mtime(&self) -> u64 {
        0
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        let catalog = boot_catalog().ok_or(VfsError::Backend)?;
        let ws_id = syscall::my_ws_id();
        let active = active_selection()?;
        match self.source {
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
                                image: pkg.image,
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
                                    source: Some(pkg.source),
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
                                image: pkg.image,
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
    image: &'static [u8],
}

impl FileOps for ImageFile {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let rest = self.image.get(offset as usize..).unwrap_or_default();
        let n = buf.len().min(rest.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

impl Inode for ImageFile {
    fn ino(&self) -> u64 {
        (u64::from(self.realm) << 8) | (self.slot as u64 + 2)
    }
    fn type_(&self) -> NodeKind {
        NodeKind::File
    }
    fn size(&self) -> u64 {
        self.image.len() as u64
    }
    fn mtime(&self) -> u64 {
        0
    }
}

struct BytesFile {
    ino: u64,
    bytes: Vec<u8>,
}

impl FileOps for BytesFile {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let rest = self.bytes.get(offset as usize..).unwrap_or_default();
        let n = buf.len().min(rest.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

impl Inode for BytesFile {
    fn ino(&self) -> u64 {
        self.ino
    }
    fn type_(&self) -> NodeKind {
        NodeKind::File
    }
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    fn mtime(&self) -> u64 {
        0
    }
}
