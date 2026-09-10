//! Complete Native package byte verification shared by host builders and Native services.
//!
//! ELF declarations, symbols, load recipes, profile and stored-record checks use one
//! implementation. This crate uses `alloc` for the existing bounded tables; the caller owns
//! its allocator and input storage. It performs no filesystem or IPC access and grants no
//! publication, memory, workspace or execution authority.

#![no_std]

extern crate alloc;

mod native_attributes;
pub mod native_dynamic;
pub mod native_elf;
pub mod native_load;
pub mod native_profile;
pub mod package_record;
