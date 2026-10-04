//! ScriptOS filesystem crate.
//!
//! Layout mirrors Asterinas `kernel/core/src/fs`:
//! `vfs/` (contract) + `fs_impls/` (backends).
//! `file/` / `pipe/` are not reserved — add them when needed.
//! First consumer is `service_vfs`. `sos-kernel` does not import this crate.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod fs_impls;
pub mod vfs;

#[cfg(test)]
mod tests {
    #[test]
    fn planned_backend_names() {
        let m = super::vfs::planned_names();
        assert!(m.contains_key("lorefs"));
        assert!(m.contains_key("tmpfs"));
        assert!(m
            .get("fatfs")
            .unwrap()
            .contains(super::vfs::FsProperties::NEED_DISK));
    }
}
