//! 系统命令和本 Workspace 的活动包共用只读文件 inode。

use alloc::{rc::Rc, string::String, vec::Vec};
use fs::vfs::{FileOps, FileSystem, FsFlags, Inode, InodeRef, NodeKind, VfsError};
use shared::{Error, Message};
use sos_services::{
    asm_protocol::CMD_ACTIVE_PACKAGES, bin_protocol::BIN_APPS, package_image::boot_catalog,
    pm_protocol::IP_PID, syscall, system_image::boot_image,
};

#[derive(Clone, Copy)]
pub(super) enum ImageFs {
    System,
    Packages,
}

fn active_slots() -> Result<u32, VfsError> {
    let mut req = Message::new();
    req.payload[0] = CMD_ACTIVE_PACKAGES;
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        return Err(VfsError::Backend);
    }
    let reply = super::wait_service_reply(IP_PID, CMD_ACTIVE_PACKAGES);
    Ok(super::payload_u32(&reply, 8))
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
        let active = active_slots()?;
        (0..catalog.len())
            .filter(|i| active & (1 << i) != 0)
            .skip(offset as usize)
            .map(|i| {
                let package = catalog.get(i).ok_or(VfsError::Backend)?;
                Ok((String::from(package.name), NodeKind::File))
            })
            .collect()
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
        let (slot, image) = match self {
            Self::System => {
                let catalog = boot_image().ok_or(VfsError::Backend)?;
                let slot = BIN_APPS
                    .iter()
                    .position(|app| app.name == name)
                    .ok_or(VfsError::NotFound)?;
                (slot, catalog.file(slot).ok_or(VfsError::Backend)?)
            }
            Self::Packages => {
                let catalog = boot_catalog().ok_or(VfsError::Backend)?;
                let (slot, package) = catalog
                    .find_active(name, active_slots()?)
                    .ok_or(VfsError::NotFound)?;
                (slot, package.image)
            }
        };
        Ok(Rc::new(ImageFile { slot, image }))
    }
}

struct ImageFile {
    slot: usize,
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
        self.slot as u64 + 2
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
