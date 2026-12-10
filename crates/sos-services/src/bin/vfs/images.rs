//! 系统命令和本 Workspace 的活动包共用只读文件 inode。
//! `/pkg` 按多版本 Realm 与包源暴露分层虚拟目录：
//! - `/pkg/<name>`：默认主 Realm (`@1`) 官方包
//! - `/pkg/<source>/<name>`：默认主 Realm (`@1`) 第三方来源包
//! - `/pkg/@<realm>/<name>`：非默认 Realm (`@2..=@15`) 官方包
//! - `/pkg/@<realm>/<source>/<name>`：非默认 Realm (`@2..=@15`) 第三方来源包

use alloc::{rc::Rc, string::String, vec::Vec};
use fs::vfs::{FileOps, FileSystem, FsFlags, Inode, InodeRef, NodeKind, VfsError};
use shared::{Error, Message};
use sos_services::{
    asm_protocol::{CMD_ACTIVE_PACKAGES, REALM_DEFAULT},
    bin_protocol::BIN_APPS,
    package_image::{boot_catalog, parse_mount_realm, ActiveSelection, OFFICIAL_SOURCE},
    pm_protocol::IP_PID,
    syscall,
    system_image::boot_image,
};

#[derive(Clone, Copy)]
pub(super) enum ImageFs {
    System,
    Packages,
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
            return Ok(BIN_APPS
                .iter()
                .skip(offset as usize)
                .map(|app| (String::from(app.name), NodeKind::File))
                .collect());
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
                let catalog = boot_image().ok_or(VfsError::Backend)?;
                let slot = BIN_APPS
                    .iter()
                    .position(|app| app.name == name)
                    .ok_or(VfsError::NotFound)?;
                let image = catalog.file(slot).ok_or(VfsError::Backend)?;
                Ok(Rc::new(ImageFile {
                    slot,
                    realm: 0,
                    image,
                }))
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
