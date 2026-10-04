//! Immutable backend planning metadata.

use alloc::collections::BTreeMap;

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

pub fn planned_names() -> BTreeMap<&'static str, FsProperties> {
    let mut m = BTreeMap::new();
    m.insert("lorefs", FsProperties::empty());
    m.insert("tmpfs", FsProperties::empty());
    m.insert("fatfs", FsProperties::NEED_DISK);
    m
}
