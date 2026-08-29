//! Physical storage for one production runtime authority graph.
//!
//! This module owns the aggregate type and its in-place initialization protocol. A booted kernel
//! artifact may instantiate it exactly once. Process/Thread/HandleTable truth remains in the
//! artifact-specific publication implementation because publication must project exact scheduler
//! slots without manufacturing an overlapping table borrow.
//!
//! The aggregate deliberately exposes no whole-owner reference and no safe constructor. Kernel
//! entry/trap code may only project one exact field through the unsafe raw-pointer functions below
//! while holding its single runtime mutation gate. The separate legacy and formal kernel artifacts
//! are mutually exclusive boot products; they may each instantiate this type during the C7
//! migration, but no artifact may contain two live instances or a runtime selector between them.

use core::mem::MaybeUninit;

use security::Deadline;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::MAX_BOOT_ENDPOINT_QUEUE_UNITS,
    kernel_abi::{
        CapInvokeRequest, TrapResultWords, MAX_WAIT_SPECS, PROCESS_CONTROL_BUFFER_MAX_BYTES,
    },
};

use crate::lifecycle::MAX_LAYOUT_MAPPINGS;
use crate::{
    boot_generation_ledger::{BootGenerationLedger, BOOT_GENERATION_POLICY_SETS},
    capability::MAX_HANDLES_PER_PROCESS,
    device_gateway::{
        DeviceGenerationOwnerSlot, ProductionDeviceGatewayTransport, ProductionDmaControlPage,
    },
    endpoint::{EndpointArena, EndpointAuthority, PublicationPermitArena},
    fault::FaultDispatchAuthority,
    invocation::InvocationArena,
    lifecycle::{
        ProcessHandleTableAccess, ProcessPublicationAccess, StartCommitAuthority, StartFact,
    },
    objects::ObjectAuthority,
    reply::ReplyArena,
    vm,
    wait::WaitCore,
    MemoryControlAuthority, ProductionBootGenerationState, ProductionResidentPageState,
};

/// Current C3 production build profile.
///
/// These values are bounded kernel-image capacities, not Native ABI promises and not a fixed root
/// topology. Generation admission must reject any complete graph which does not fit them.
pub const PRODUCTION_PROCESS_SLOTS: usize = 14;
pub const PRODUCTION_THREAD_SLOTS: usize = 32;
pub const PRODUCTION_ENDPOINTS: usize = BOOT_GENERATION_POLICY_SETS;
pub const PRODUCTION_ENDPOINT_QUEUE_UNITS: usize = MAX_BOOT_ENDPOINT_QUEUE_UNITS as usize;
pub const PRODUCTION_INVOCATIONS_PER_THREAD: usize = 2;
pub const PRODUCTION_INVOCATIONS: usize =
    PRODUCTION_THREAD_SLOTS * PRODUCTION_INVOCATIONS_PER_THREAD;
pub const PRODUCTION_REPLIES: usize = PRODUCTION_INVOCATIONS;
pub const PRODUCTION_PUBLICATION_PERMITS: usize = PRODUCTION_ENDPOINTS;
pub const PRODUCTION_BUFFERS: usize = PRODUCTION_PROCESS_SLOTS * 2;
pub const PRODUCTION_CONTROL_BUFFER_BYTES: usize = PROCESS_CONTROL_BUFFER_MAX_BYTES as usize;
pub const PRODUCTION_DEVICES: usize = 4;
pub const PRODUCTION_DEVICE_ATTACHMENTS: usize = 16;
pub const PRODUCTION_WAIT_SOURCES: usize =
    PRODUCTION_ENDPOINTS + PRODUCTION_INVOCATIONS + MAX_BOOT_ROOTS + PRODUCTION_DEVICES;
pub const PRODUCTION_WAIT_REGISTRATIONS: usize = PRODUCTION_THREAD_SLOTS * MAX_WAIT_SPECS as usize;

pub type ProductionWaitCore =
    WaitCore<PRODUCTION_THREAD_SLOTS, PRODUCTION_WAIT_SOURCES, PRODUCTION_WAIT_REGISTRATIONS>;
pub type ProductionObjects = ObjectAuthority<
    PRODUCTION_BUFFERS,
    PRODUCTION_CONTROL_BUFFER_BYTES,
    PRODUCTION_DEVICES,
    PRODUCTION_DEVICE_ATTACHMENTS,
>;
pub type ProductionEndpoints = EndpointArena<PRODUCTION_ENDPOINTS, PRODUCTION_ENDPOINT_QUEUE_UNITS>;
pub type ProductionInvocations = InvocationArena<PRODUCTION_INVOCATIONS>;
pub type ProductionReplies = ReplyArena<PRODUCTION_REPLIES>;
pub type ProductionPublicationPermits = PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>;
pub(crate) type ProductionDeviceGenerationOwner =
    DeviceGenerationOwnerSlot<ProductionDeviceGatewayTransport, ProductionDmaControlPage>;
pub type ProductionLifeAuthority<PUB> = StartCommitAuthority<
    PRODUCTION_PROCESS_SLOTS,
    PRODUCTION_THREAD_SLOTS,
    PRODUCTION_PROCESS_SLOTS,
    MAX_HANDLES_PER_PROCESS,
    PRODUCTION_PROCESS_SLOTS,
    4,
    PUB,
    { vm::PRODUCTION_VM_POOL_PAGES },
>;
pub type ProductionFaultAuthority =
    FaultDispatchAuthority<PRODUCTION_THREAD_SLOTS, PRODUCTION_PROCESS_SLOTS, MAX_LAYOUT_MAPPINGS>;

/// The sole production runtime owner instantiated by one kernel artifact.
///
/// `PUB` is the artifact's exact Process/Thread publication boundary. It is owned transitively by
/// `lifecycle`; the production tables themselves remain outside this aggregate so publication can
/// project exact disjoint slots while a caller HandleTable is borrowed.
pub struct ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    lifecycle: ProductionLifeAuthority<PUB>,
    fault: ProductionFaultAuthority,
    boot_generation: BootGenerationLedger,
    boot: ProductionBootGenerationState,
    resident: ProductionResidentPageState,
    waits: ProductionWaitCore,
    objects: ProductionObjects,
    memory_control: MemoryControlAuthority,
    device_generation: ProductionDeviceGenerationOwner,
    endpoints: ProductionEndpoints,
    invocations: ProductionInvocations,
    replies: ProductionReplies,
    publication_permits: ProductionPublicationPermits,
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Construct the complete aggregate directly in its final static storage.
    ///
    /// # Safety
    ///
    /// `target` must identify one aligned, uninitialized, uniquely owned slot which remains live
    /// for the kernel incarnation. No trap, scheduler or authority projection may run until this
    /// method returns. It must be called at most once for that slot.
    pub unsafe fn init_in_place(target: *mut Self, publication: PUB) {
        // SAFETY: guaranteed by the caller. Every field is written exactly once and the aggregate
        // is published only after the final write returns.
        unsafe {
            ProductionLifeAuthority::<PUB>::init_into(
                &mut *core::ptr::addr_of_mut!((*target).lifecycle)
                    .cast::<MaybeUninit<ProductionLifeAuthority<PUB>>>(),
                publication,
            );
            core::ptr::addr_of_mut!((*target).fault).write(ProductionFaultAuthority::unarmed());
            BootGenerationLedger::init_into(
                &mut *core::ptr::addr_of_mut!((*target).boot_generation)
                    .cast::<MaybeUninit<BootGenerationLedger>>(),
            );
            ProductionBootGenerationState::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).boot)
                    .cast::<MaybeUninit<ProductionBootGenerationState>>(),
            );
            ProductionResidentPageState::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).resident)
                    .cast::<MaybeUninit<ProductionResidentPageState>>(),
            );
            core::ptr::addr_of_mut!((*target).waits).write(ProductionWaitCore::new());
            core::ptr::addr_of_mut!((*target).objects).write(ProductionObjects::new());
            MemoryControlAuthority::init_into(
                &mut *core::ptr::addr_of_mut!((*target).memory_control)
                    .cast::<MaybeUninit<MemoryControlAuthority>>(),
            );
            // Vacant is storage only: it owns no Device operation namespace, gateway session or
            // DMA page token until the exact Frozen BootGeneration arms it.
            core::ptr::addr_of_mut!((*target).device_generation)
                .write(ProductionDeviceGenerationOwner::vacant());
            core::ptr::addr_of_mut!((*target).endpoints).write(ProductionEndpoints::new());
            core::ptr::addr_of_mut!((*target).invocations).write(ProductionInvocations::new());
            core::ptr::addr_of_mut!((*target).replies).write(ProductionReplies::new());
            core::ptr::addr_of_mut!((*target).publication_permits)
                .write(ProductionPublicationPermits::new());
        }
    }

    /// # Safety
    /// Caller must hold the artifact's unique runtime gate and uphold aliasing for this exact
    /// field projection.
    pub unsafe fn lifecycle_ptr(target: *mut Self) -> *mut ProductionLifeAuthority<PUB> {
        // SAFETY: the caller guarantees `target` points to the initialized aggregate.
        unsafe { core::ptr::addr_of_mut!((*target).lifecycle) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn boot_generation_ptr(target: *mut Self) -> *mut BootGenerationLedger {
        unsafe { core::ptr::addr_of_mut!((*target).boot_generation) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn boot_ptr(target: *mut Self) -> *mut ProductionBootGenerationState {
        unsafe { core::ptr::addr_of_mut!((*target).boot) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn fault_ptr(target: *mut Self) -> *mut ProductionFaultAuthority {
        unsafe { core::ptr::addr_of_mut!((*target).fault) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn resident_ptr(target: *mut Self) -> *mut ProductionResidentPageState {
        unsafe { core::ptr::addr_of_mut!((*target).resident) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn waits_ptr(target: *mut Self) -> *mut ProductionWaitCore {
        unsafe { core::ptr::addr_of_mut!((*target).waits) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn objects_ptr(target: *mut Self) -> *mut ProductionObjects {
        unsafe { core::ptr::addr_of_mut!((*target).objects) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn memory_control_ptr(target: *mut Self) -> *mut MemoryControlAuthority {
        unsafe { core::ptr::addr_of_mut!((*target).memory_control) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub(crate) unsafe fn device_generation_ptr(
        target: *mut Self,
    ) -> *mut ProductionDeviceGenerationOwner {
        unsafe { core::ptr::addr_of_mut!((*target).device_generation) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn endpoints_ptr(target: *mut Self) -> *mut ProductionEndpoints {
        unsafe { core::ptr::addr_of_mut!((*target).endpoints) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn invocations_ptr(target: *mut Self) -> *mut ProductionInvocations {
        unsafe { core::ptr::addr_of_mut!((*target).invocations) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn replies_ptr(target: *mut Self) -> *mut ProductionReplies {
        unsafe { core::ptr::addr_of_mut!((*target).replies) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn publication_permits_ptr(target: *mut Self) -> *mut ProductionPublicationPermits {
        unsafe { core::ptr::addr_of_mut!((*target).publication_permits) }
    }

    /// Enter the only production aggregate for MemoryControl v3 op6.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate, pass the current sealed
    /// SYSTEM MM `StartFact`, and create no overlapping field projection for the duration of this
    /// call. The composite itself borrows each exact disjoint authority only for this operation.
    pub unsafe fn dispatch_bulk_memory_control(
        target: *mut Self,
        current_start: StartFact,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        // SAFETY: upheld by the caller. `addr_of_mut!` names disjoint fields of the one initialized
        // aggregate; no reference escapes this call.
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = match resident_state.authority_mut() {
            Ok(resident) => &*resident,
            Err(status) => return failure(status),
        };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        control.publish_bulk_buffer_window(
            ledger,
            lifecycle,
            current_start,
            &mut endpoint_authority,
            objects,
            resident,
            request,
            now,
        )
    }

    /// Enter the only production aggregate for MemoryControl v3 op5. The exact DMA profile and
    /// target Device are read from the Active MemoryControl journal; the generation-local device
    /// slot contributes only the already Live gateway owner.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate, pass the current sealed
    /// SYSTEM MM `StartFact`, and create no overlapping aggregate projections for this call.
    pub unsafe fn dispatch_dma_memory_control(
        target: *mut Self,
        current_start: StartFact,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        // SAFETY: upheld by the caller; every projection names one disjoint field and remains
        // bounded by this synchronous composite.
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = match resident_state.authority_mut() {
            Ok(resident) => resident,
            Err(status) => return failure(status),
        };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let device_slot = unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) };
        control.publish_pinned_dma_window(
            ledger,
            lifecycle,
            current_start,
            objects,
            resident,
            device_slot,
            request,
            now,
        )
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;

    use crate::{capability::MAX_HANDLES_PER_PROCESS, lifecycle::NoopPublication};

    use super::*;

    type TestPublication = NoopPublication<PRODUCTION_PROCESS_SLOTS, MAX_HANDLES_PER_PROCESS>;
    type TestOwner = ProductionRuntimeAuthority<TestPublication>;

    #[test]
    fn in_place_owner_initialization_publishes_one_disjoint_graph() {
        let mut storage = Box::<TestOwner>::new_uninit();
        let owner = storage.as_mut_ptr();
        // SAFETY: Box provides one aligned uninitialized slot and no projection occurs before the
        // complete in-place initialization returns.
        unsafe { TestOwner::init_in_place(owner, TestPublication::new()) };

        // SAFETY: initialization is complete and no mutable projection is live.
        assert!(unsafe { &*TestOwner::device_generation_ptr(owner) }.is_vacant());

        // SAFETY: the owner is initialized and the test only compares field addresses. It does
        // not create references or mutate any authority.
        let addresses = unsafe {
            [
                TestOwner::lifecycle_ptr(owner).cast::<u8>() as usize,
                TestOwner::fault_ptr(owner).cast::<u8>() as usize,
                TestOwner::boot_generation_ptr(owner).cast::<u8>() as usize,
                TestOwner::boot_ptr(owner).cast::<u8>() as usize,
                TestOwner::resident_ptr(owner).cast::<u8>() as usize,
                TestOwner::waits_ptr(owner).cast::<u8>() as usize,
                TestOwner::objects_ptr(owner).cast::<u8>() as usize,
                TestOwner::memory_control_ptr(owner).cast::<u8>() as usize,
                TestOwner::device_generation_ptr(owner).cast::<u8>() as usize,
                TestOwner::endpoints_ptr(owner).cast::<u8>() as usize,
                TestOwner::invocations_ptr(owner).cast::<u8>() as usize,
                TestOwner::replies_ptr(owner).cast::<u8>() as usize,
                TestOwner::publication_permits_ptr(owner).cast::<u8>() as usize,
            ]
        };
        for (index, address) in addresses.iter().enumerate() {
            assert_ne!(*address, 0);
            assert!(!addresses[..index].contains(address));
        }

        // SAFETY: every field has been initialized exactly once above.
        let owner = unsafe { storage.assume_init() };
        drop(owner);
    }
}
