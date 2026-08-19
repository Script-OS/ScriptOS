//! Dual lorefs: virtual inodes over `lore-store::FsBackend`.
//!
//! `virtual_ino` lives in lore-store (no cycle). This module only forwards.

pub use lore_store::virtual_ino;

pub fn init() {}
