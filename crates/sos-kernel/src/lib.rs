//! 可独立做 host test 的 SoS 微内核机制。
//!
//! kernel binary 仍拥有 trap、调度和硬件入口；这里仅放不依赖机器入口、但必须
//! 由内核持有的对象机制，使其能在进入 QEMU 前完成确定性的状态机测试。

#![no_std]

#[cfg(all(test, feature = "c4-memory-import"))]
#[macro_use]
extern crate std;

pub mod boot_generation;
pub mod boot_generation_ledger;
mod boot_import_window;
mod boot_layout;
mod boot_machine_facets;
mod boot_materializer;
mod boot_memory_handoff;
mod boot_private_handoff;
mod boot_resident_gateway;
mod boot_runtime;
mod boot_start;
pub mod buffer;
pub mod byte_channel;
pub mod capability;
mod completion_record;
pub mod device;
pub mod device_gateway;
pub mod endpoint;
pub mod fault;
pub mod formal_bootstrap;
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
pub mod formal_runtime;
pub mod invocation;
pub mod invocation_policy;
pub mod ipc_core;
pub mod lifecycle;
mod memory_control;
pub use memory_control::MemoryControlAuthority;
pub mod objects;
pub mod production_runtime;
pub mod reply;
pub mod vm;
pub mod wait;
pub use boot_runtime::{
    dispatch_production_boot_root_ready, ProductionBootGenerationState, ProductionResidentPageState,
};

#[doc(hidden)]
pub mod uaccess;

// Host-only integration uses the complete original HS ownership modules. Neither
// these modules nor their physical fixture enter the production kernel image.
#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "../../hivebase/src/frame_ledger.rs"]
mod frame_ledger;
#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "../../hivebase/src/workspace_memory.rs"]
mod workspace_memory;

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "../../hivebase/src/platform.rs"]
mod platform_inventory;
