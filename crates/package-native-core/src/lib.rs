//! Complete Native package and static composition verification shared by host and services.
//!
//! ELF/profile/provenance, dependency/namespace/capability selections and load plans use one
//! implementation. This crate uses `alloc` for the existing bounded tables; the caller owns
//! its allocator and input storage. It performs no filesystem or IPC access and grants no
//! publication, memory, workspace or execution authority.

#![no_std]

extern crate alloc;

pub mod dependency_bindings;
pub mod external_views;
pub mod initial_capability_bindings;
pub mod namespace_bindings;
mod namespace_projection;
mod native_attributes;
pub mod native_capability_bindings;
mod native_correspondence;
pub mod native_deployment_bindings;
pub mod native_dynamic;
pub mod native_elf;
pub mod native_load;
pub mod native_load_plan;
pub mod native_profile;
mod native_selection;
mod native_selection_import;
pub mod native_service_bindings;
pub mod package_record;
pub mod state_bindings;
