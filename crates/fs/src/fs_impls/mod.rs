//! Concrete filesystems (Asterinas `fs/fs_impls`).
//!
//! Register order matches Asterinas: memory FS first, disk FS later.

pub mod fatfs;
pub mod lorefs;
pub mod ramfs;
pub mod tmpfs;

pub(super) fn init() {
    ramfs::init();
    tmpfs::init();
    lorefs::init();
    fatfs::init();
}
