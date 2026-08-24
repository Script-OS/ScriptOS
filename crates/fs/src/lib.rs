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

/// Register VFS then concrete backends. Same order as Asterinas `fs::init`.
pub fn init() {
    vfs::init();
    fs_impls::init();
}

#[cfg(test)]
mod tests {
    #[test]
    fn init_is_idempotent_enough_for_scaffold() {
        super::init();
        super::init();
    }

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
