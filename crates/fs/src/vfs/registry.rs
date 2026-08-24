//! [`FsType`] registry — Asterinas `vfs/fs_apis/registry.rs` subset.

use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::file_system::FileSystem;
use super::inode::VfsError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsProperties(u32);

impl FsProperties {
    pub const NEED_DISK: Self = Self(1 << 1);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

pub trait FsType {
    fn name(&self) -> &'static str;
    fn properties(&self) -> FsProperties;
    fn create(&self) -> Result<Rc<dyn FileSystem>, VfsError>;
}

pub trait DynFsType {
    fn name(&self) -> &'static str;
    fn properties(&self) -> FsProperties;
    fn create(&self) -> Result<Rc<dyn FileSystem>, VfsError>;
}

impl<T: FsType> DynFsType for T {
    fn name(&self) -> &'static str {
        FsType::name(self)
    }
    fn properties(&self) -> FsProperties {
        FsType::properties(self)
    }
    fn create(&self) -> Result<Rc<dyn FileSystem>, VfsError> {
        FsType::create(self)
    }
}

const SLOTS: usize = 8;
static mut TABLE: [Option<&'static dyn DynFsType>; SLOTS] = [None; SLOTS];
static LEN: AtomicUsize = AtomicUsize::new(0);

pub fn init() {
    LEN.store(0, Ordering::Relaxed);
    // SAFETY: single-hart / test single-threaded; init before register.
    unsafe {
        TABLE = [None; SLOTS];
    }
}

pub fn register(ty: &'static dyn DynFsType) -> Result<(), VfsError> {
    if look_up(ty.name()).is_some() {
        return Err(VfsError::AlreadyExists);
    }
    let i = LEN.load(Ordering::Relaxed);
    if i >= SLOTS {
        return Err(VfsError::NoSpace);
    }
    // SAFETY: single writer; no concurrent look_up during register in this wave.
    unsafe {
        TABLE[i] = Some(ty);
    }
    LEN.store(i + 1, Ordering::Relaxed);
    Ok(())
}

pub fn look_up(name: &str) -> Option<&'static dyn DynFsType> {
    let n = LEN.load(Ordering::Relaxed);
    // SAFETY: slots [0, n) are initialized by register.
    unsafe {
        TABLE[..n]
            .iter()
            .copied()
            .flatten()
            .find(|t| t.name() == name)
    }
}

pub fn planned_names() -> BTreeMap<&'static str, FsProperties> {
    let mut m = BTreeMap::new();
    m.insert("lorefs", FsProperties::empty());
    m.insert("tmpfs", FsProperties::empty());
    m.insert("fatfs", FsProperties::NEED_DISK);
    m
}
