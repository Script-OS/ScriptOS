//! One bounded ordinary Building stack transaction in the original MemoryControl operation.
//! No public anonymous operation, BootRoot object registry, or second backing journal is used.
use super::*;
use crate::{
    fault::{AnonymousResidentPageIdentity, KernelMappingView, MappingViewState, PagerBinding},
    lifecycle::{
        MappingId, MappingRecord, MemoryObjectId, OrdinaryInitialViewOwner, PreparedInitialMapping,
    },
    vm,
};
use shared::{
    device_gateway::WorkspaceResourceIdentity,
    workspace_memory_gateway::{
        MemoryOperationRequest, MemoryOperationState, WorkspaceMemoryAction, WorkspaceResidentPage,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryInitialStackSpec {
    pub(crate) base: u64,
    pub(crate) pages: u64,
    pub(crate) guard_low_pages: u64,
    pub(crate) guard_high_pages: u64,
}
impl OrdinaryInitialStackSpec {
    pub(crate) fn validate(self) -> Result<(), KernelStatus> {
        // The first consumer is deliberately one real page, not a silently truncated batch.
        if self.pages != 1
            || self.base % vm::PAGE_SIZE != 0
            || self.guard_low_pages == 0
            || self.guard_high_pages == 0
            || self
                .guard_low_pages
                .checked_mul(vm::PAGE_SIZE)
                .and_then(|n| self.base.checked_sub(n))
                .is_none()
            || self
                .guard_high_pages
                .checked_add(1)
                .and_then(|n| n.checked_mul(vm::PAGE_SIZE))
                .and_then(|n| self.base.checked_add(n))
                .is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    VirtualPrepare,
    VirtualCommit,
    PreservePrepare,
    PreserveCommit,
    Materialize,
    Mapped,
    MappedAcknowledged,
    AbortPreserveObserve,
    AbortPreserveTerminal(MemoryOperationState),
    AbortPreserveAck,
    AbortVirtualObserve,
    AbortVirtualTerminal(MemoryOperationState),
    AbortVirtualAck,
    Aborted,
}

pub(crate) struct OrdinaryInitialStackState {
    spec: OrdinaryInitialStackSpec,
    owner: OrdinaryInitialViewOwner,
    mapping: MappingRecord,
    virtual_request: MemoryOperationRequest,
    preserve: MemoryOperationRequest,
    phase: Phase,
    page: vm::ResidentPageId,
    backing: Option<WorkspaceResidentPage>,
    mapping_token: Option<PreparedInitialMapping>,
    leaf: Option<vm::PreparedLeafReservation>,
}
impl core::fmt::Debug for OrdinaryInitialStackState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OrdinaryInitialStackState")
            .field("spec", &self.spec)
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}
impl OrdinaryInitialStackState {
    pub(crate) fn is_acknowledged(&self) -> bool {
        self.phase == Phase::MappedAcknowledged
    }
    pub(crate) fn is_pending(&self) -> bool {
        !matches!(self.phase, Phase::Mapped | Phase::MappedAcknowledged)
    }
}

/// An exact original ordinary Preserve commitment and its already-reserved resident identity.
/// Construction is private to the creator transaction; no bare selector can mint it.
pub(crate) struct OrdinaryInitialStackPage {
    active: ActiveMemoryControlFact,
    key: u64,
    owner: OrdinaryInitialViewOwner,
    mapping: MappingRecord,
    request: MemoryOperationRequest,
    page: vm::ResidentPageId,
}
impl OrdinaryInitialStackPage {
    pub(crate) const fn active(&self) -> ActiveMemoryControlFact {
        self.active
    }
    pub(crate) const fn key(&self) -> u64 {
        self.key
    }
    pub(crate) const fn request(&self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) const fn page_index(&self) -> u64 {
        0
    }
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }
    pub(crate) const fn mapping(&self) -> MappingRecord {
        self.mapping
    }
    pub(crate) const fn address_space(&self) -> crate::lifecycle::AddressSpaceId {
        self.owner.address_space()
    }
    pub(crate) fn identity(&self) -> AnonymousResidentPageIdentity {
        AnonymousResidentPageIdentity {
            boot_generation: self.active.generation(),
            operation_id: self.request.operation_id,
            object: self.mapping.binding.object,
            page_index: 0,
        }
    }
}

pub(crate) use crate::boot_resident_gateway::{
    OrdinaryInitialStackBackingReceipt, OrdinaryInitialStackReleaseReceipt,
};

pub(crate) enum OrdinaryInitialStackStep {
    Transaction {
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
    },
    Materialize(OrdinaryInitialStackPage),
    Mapped,
}

impl MemoryControlAuthority {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_retained_ordinary_stack<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: ObjectRef,
        authority: RawHandle,
        launch: crate::lifecycle::LaunchOperationId,
        now: Deadline,
        workspace: WorkspaceResourceIdentity,
        spec: OrdinaryInitialStackSpec,
        pager: PagerBinding,
    ) -> Result<(), KernelStatus> {
        self.recheck_retained_ordinary_creator(
            lifecycle, active, key, assembler, authority, launch, now,
        )?;
        spec.validate()?;
        if let Some(found) = self
            .retained_ordinary_creator_lease_mut(active, key)?
            .initial_stack
            .as_ref()
        {
            return if found.spec == spec && found.virtual_request.workspace == workspace {
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            };
        }
        let namespace = self.prepare_ordinary_initial_namespace(
            active,
            workspace,
            1,
            spec.guard_low_pages,
            spec.guard_high_pages,
        )?;
        // This legacy singleton publishes its own retained view set. Once an
        // Output exists it cannot start alongside the future whole-image layout,
        // or cancellation could wait for attached Output before aborting Stack.
        if !self.retained_ordinary_creator_lease_mut(active, key)?.initial_backings_complete() {
            return Err(KernelStatus::WrongState);
        }
        let virtual_request = namespace.virtual_reservation();
        let preserve = namespace.preserve();
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        if !pager.is_well_formed()
            || pager.pager != active.start().process
            || pager.address_space != lease.address_space()
        {
            return Err(KernelStatus::StalePermit);
        }
        let mapping = lifecycle.ordinary_initial_stack_record(
            lease,
            spec,
            MemoryObjectId::new(
                virtual_request.object.slot,
                virtual_request.object.generation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            MappingId::new(virtual_request.mapping.id).ok_or(KernelStatus::InvalidDescriptor)?,
            namespace.security_scope(),
        )?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        let slot = lifecycle.reserve_initial_mapping_slot(lease.address_space_object(), 0)?;
        if let Err(status) = lifecycle.preflight_initial_mapping_record(&slot, mapping) {
            lifecycle.abort_initial_mapping_slot(slot);
            return Err(status);
        }
        let identity = AnonymousResidentPageIdentity {
            boot_generation: active.generation(),
            operation_id: preserve.operation_id,
            object: mapping.binding.object,
            page_index: 0,
        };
        let page = match resident.reserve_anonymous_page(identity) {
            Ok(page) => page,
            Err(status) => {
                lifecycle.abort_initial_mapping_slot(slot);
                return Err(status);
            }
        };
        let leaf = match lifecycle.reserve_initial_mapping_leaf(
            &slot,
            spec.base,
            page,
            vm::PagePerms {
                read: true,
                write: true,
                execute: false,
            },
        ) {
            Ok(leaf) => leaf,
            Err(status) => {
                resident.release_reserved_anonymous_page(identity, page);
                lifecycle.abort_initial_mapping_slot(slot);
                return Err(status);
            }
        };
        let views = [KernelMappingView::from_initial_record(
            mapping,
            MappingViewState::Active,
        )];
        let pager = crate::lifecycle::InitialPagerMode::ServicePager(pager);
        let token = match fault.prepare_initial_views(owner.address_space(), pager, &views) {
            Ok(token) => token,
            Err(status) => {
                lifecycle.abort_initial_leaf_reservation(leaf);
                resident.release_reserved_anonymous_page(identity, page);
                lifecycle.abort_initial_mapping_slot(slot);
                return Err(status);
            }
        };
        let mapping_token = lifecycle.commit_initial_mapping_record(slot, mapping);
        lifecycle.commit_initial_mapping_page_prepared(&mapping_token, spec.base);
        let views = fault.commit_initial_views(token);
        if let Err((_status, views)) = fault.retain_ordinary_initial_views(views, owner) {
            // All identities were minted above under the same mutation gate.
            fault.rollback_unpublished_views(views);
            lifecycle.abort_initial_mapping_page_prepared(&mapping_token, spec.base);
            lifecycle.abort_prepared_initial_mapping(mapping_token);
            lifecycle.abort_initial_leaf_reservation(leaf);
            resident.release_reserved_anonymous_page(identity, page);
            return Err(KernelStatus::StalePermit);
        }
        self.commit_ordinary_initial_namespace(namespace);
        self.retained_ordinary_creator_lease_mut(active, key)
            .expect("same gate retains the original creator after namespace commit")
            .initial_stack = Some(OrdinaryInitialStackState {
            spec,
            owner,
            mapping,
            virtual_request,
            preserve,
            phase: Phase::VirtualPrepare,
            page,
            backing: None,
            mapping_token: Some(mapping_token),
            leaf: Some(leaf),
        });
        Ok(())
    }

    /// Must follow the same-gate fresh creator preflight above; these are exact retained steps.
    pub(crate) fn ordinary_initial_stack_step(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<OrdinaryInitialStackStep, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active {
            return Err(KernelStatus::StalePermit);
        }
        let state = self
            .retained_ordinary_creator_lease_mut(active, key)?
            .initial_stack
            .as_ref()
            .ok_or(KernelStatus::WrongState)?;
        let (action, request) = match state.phase {
            Phase::VirtualPrepare => (WorkspaceMemoryAction::Prepare, state.virtual_request),
            Phase::VirtualCommit => (WorkspaceMemoryAction::Commit, state.virtual_request),
            Phase::PreservePrepare => (WorkspaceMemoryAction::Prepare, state.preserve),
            Phase::PreserveCommit => (WorkspaceMemoryAction::Commit, state.preserve),
            Phase::Materialize => {
                return Ok(OrdinaryInitialStackStep::Materialize(
                    OrdinaryInitialStackPage {
                        active,
                        key,
                        owner: state.owner,
                        mapping: state.mapping,
                        request: state.preserve,
                        page: state.page,
                    },
                ))
            }
            Phase::Mapped | Phase::MappedAcknowledged => {
                return Ok(OrdinaryInitialStackStep::Mapped)
            }
            _ => return Err(KernelStatus::WouldBlock),
        };
        Ok(OrdinaryInitialStackStep::Transaction { action, request })
    }

    /// The existing gateway authenticates the response to these exact immutable request bytes.
    /// Unknown/not-sent results do not call this half and retain every original token and ID.
    pub(crate) fn commit_ordinary_initial_stack_step(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
        observed: MemoryOperationState,
    ) -> Result<(), KernelStatus> {
        let OrdinaryInitialStackStep::Transaction {
            action: expected_action,
            request: expected,
        } = self.ordinary_initial_stack_step(active, key)?
        else {
            return Err(KernelStatus::WrongState);
        };
        if expected_action != action
            || expected != request
            || observed
                != if action == WorkspaceMemoryAction::Prepare {
                    MemoryOperationState::Prepared
                } else {
                    MemoryOperationState::Committed
                }
        {
            return Err(KernelStatus::StalePermit);
        }
        let state = self
            .retained_ordinary_creator_lease_mut(active, key)?
            .initial_stack
            .as_mut()
            .unwrap();
        state.phase = match state.phase {
            Phase::VirtualPrepare => Phase::VirtualCommit,
            Phase::VirtualCommit => Phase::PreservePrepare,
            Phase::PreservePrepare => Phase::PreserveCommit,
            Phase::PreserveCommit => Phase::Materialize,
            _ => unreachable!(),
        };
        Ok(())
    }
}

impl MemoryControlAuthority {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_retained_ordinary_stack_page<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: ObjectRef,
        authority: RawHandle,
        launch: crate::lifecycle::LaunchOperationId,
        now: Deadline,
        receipt: OrdinaryInitialStackBackingReceipt,
    ) -> Result<(), (KernelStatus, OrdinaryInitialStackBackingReceipt)> {
        let result = (|| {
            self.recheck_retained_ordinary_creator(
                lifecycle, active, key, assembler, authority, launch, now,
            )?;
            let state = self
                .retained_ordinary_creator_lease_mut(active, key)?
                .initial_stack
                .as_mut()
                .ok_or(KernelStatus::WrongState)?;
            let witness = receipt.page();
            if state.phase != Phase::Materialize
                || witness.active != active
                || witness.key != key
                || witness.owner != state.owner
                || witness.request != state.preserve
                || witness.mapping != state.mapping
                || witness.page != state.page
            {
                return Err(KernelStatus::StalePermit);
            }
            let prepared_mapping = state
                .mapping_token
                .as_ref()
                .ok_or(KernelStatus::WrongState)?;
            if state.leaf.is_none() {
                return Err(KernelStatus::WrongState);
            }
            let custody = fault.retained_ordinary_initial_views(state.owner)?;
            let view = fault.initial_views_custody_view(&custody, state.mapping.id)?;
            // HS's original Preserve materialization has zeroed and retained this exact page.
            let resolved = resident.bind_ordinary_initial_stack_backing(&receipt)?;
            state.backing = Some(receipt.backing());
            let install = resident.prepare_initial_install(
                resolved,
                witness.address_space(),
                state.mapping,
                view,
                state.spec.base,
            )?;
            let leaf = state.leaf.take().unwrap();
            let page_map = match lifecycle.bind_initial_mapping_leaf(leaf, resolved) {
                Ok(page_map) => page_map,
                Err((status, leaf)) => {
                    state.leaf = Some(leaf);
                    resident.abort_fault_install(install);
                    return Err(status);
                }
            };
            // The existing claims/attachment commit precedes the real PTE V publication.
            resident.commit_fault_install(install);
            lifecycle.commit_initial_prepared_page_map(page_map);
            lifecycle.commit_initial_mapping_page_live(prepared_mapping, state.spec.base);
            lifecycle.finish_initial_mapping(state.mapping_token.take().unwrap());
            state.phase = Phase::Mapped;
            Ok(())
        })();
        result.map_err(|status| (status, receipt))
    }
}

/// Physical-release request minted only after the real whole-root D130 detach.
pub(crate) struct OrdinaryInitialStackRelease {
    pub(super) key: crate::fault::ResidentTeardownKey,
    pub(super) mapping: MappingRecord,
    pub(super) request: MemoryOperationRequest,
    virtual_request: MemoryOperationRequest,
    pub(super) page: vm::ResidentPageId,
    pub(super) backing: WorkspaceResidentPage,
}
impl OrdinaryInitialStackRelease {
    pub(crate) const fn preserve(&self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) const fn virtual_reservation(&self) -> MemoryOperationRequest {
        self.virtual_request
    }
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }
    pub(crate) const fn backing(&self) -> WorkspaceResidentPage {
        self.backing
    }
    pub(crate) const fn teardown_key(&self) -> crate::fault::ResidentTeardownKey {
        self.key
    }
    pub(crate) const fn mapping(&self) -> MappingRecord {
        self.mapping
    }
}

impl MemoryControlAuthority {
    pub(crate) fn ordinary_initial_stack_release<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        resident: &ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<OrdinaryInitialStackRelease, KernelStatus> {
        // Cleanup deliberately accepts retained original control after provider death.
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let state = lease
            .initial_stack
            .as_ref()
            .ok_or(KernelStatus::WrongState)?;
        let request = lifecycle
            .next_ordinary_creator_scrub(lease, resident)?
            .ok_or(KernelStatus::AlreadyCompleted)?;
        if state.phase != Phase::Mapped
            || request.page() != state.page
            || request.backing_operation() != state.preserve.operation_id
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(OrdinaryInitialStackRelease {
            key: lifecycle.ordinary_creator_detached_key(lease)?,
            mapping: state.mapping,
            request: state.preserve,
            virtual_request: state.virtual_request,
            page: state.page,
            backing: state.backing.ok_or(KernelStatus::WrongState)?,
        })
    }
}

/// Cleanup only replays retained identities to discover and terminate original HS effects.
/// It never commits, materializes, or publishes an ordinary mapping.
pub(crate) enum OrdinaryInitialStackCleanupStep {
    Transaction {
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
    },
    LocalReady,
}

impl MemoryControlAuthority {
    pub(crate) fn begin_ordinary_initial_stack_abort<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        // Retained custody permits cleanup after issuer death; no fresh launch admission.
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let state = lease
            .initial_stack
            .as_mut()
            .ok_or(KernelStatus::WrongState)?;
        if matches!(state.phase, Phase::Mapped | Phase::MappedAcknowledged) {
            return Err(KernelStatus::WrongState);
        }
        lifecycle.preflight_ordinary_unmapped_stack_abort(
            state
                .mapping_token
                .as_ref()
                .ok_or(KernelStatus::WrongState)?,
            state.leaf.as_ref().ok_or(KernelStatus::WrongState)?,
        )?;
        fault.retained_ordinary_initial_views(state.owner)?;
        let identity = AnonymousResidentPageIdentity {
            boot_generation: active.generation(),
            operation_id: state.preserve.operation_id,
            object: state.mapping.binding.object,
            page_index: 0,
        };
        let page = resident.preflight_ordinary_unmapped_page_release(
            identity,
            state.preserve.workspace,
            state.owner.address_space(),
            state.mapping,
        )?;
        if page != state.page {
            return Err(KernelStatus::OperationDenied);
        }
        state.phase = match state.phase {
            Phase::VirtualPrepare | Phase::VirtualCommit => Phase::AbortVirtualObserve,
            Phase::PreservePrepare | Phase::PreserveCommit | Phase::Materialize => {
                Phase::AbortPreserveObserve
            }
            phase => phase,
        };
        Ok(())
    }

    pub(crate) fn ordinary_initial_stack_cleanup_step(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<OrdinaryInitialStackCleanupStep, KernelStatus> {
        let state = self
            .retained_ordinary_creator_lease_mut(active, key)?
            .initial_stack
            .as_ref()
            .ok_or(KernelStatus::WrongState)?;
        let (action, request) = match state.phase {
            Phase::AbortPreserveObserve => (WorkspaceMemoryAction::Prepare, state.preserve),
            Phase::AbortPreserveAck => (WorkspaceMemoryAction::Acknowledge, state.preserve),
            Phase::AbortVirtualAck => (WorkspaceMemoryAction::Acknowledge, state.virtual_request),
            Phase::AbortVirtualObserve => (WorkspaceMemoryAction::Prepare, state.virtual_request),
            Phase::AbortPreserveTerminal(found) => (
                if found == MemoryOperationState::Prepared {
                    WorkspaceMemoryAction::Abort
                } else {
                    WorkspaceMemoryAction::Release
                },
                state.preserve,
            ),
            Phase::AbortVirtualTerminal(found) => (
                if found == MemoryOperationState::Prepared {
                    WorkspaceMemoryAction::Abort
                } else {
                    WorkspaceMemoryAction::Release
                },
                state.virtual_request,
            ),
            Phase::Aborted => return Ok(OrdinaryInitialStackCleanupStep::LocalReady),
            _ => return Err(KernelStatus::WrongState),
        };
        Ok(OrdinaryInitialStackCleanupStep::Transaction { action, request })
    }

    pub(crate) fn commit_ordinary_initial_stack_cleanup_step(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        receipt: crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
    ) -> Result<
        (),
        (
            KernelStatus,
            crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
        ),
    > {
        let result = (|| {
            let OrdinaryInitialStackCleanupStep::Transaction { action, request } =
                self.ordinary_initial_stack_cleanup_step(active, key)?
            else {
                return Err(KernelStatus::WrongState);
            };
            if receipt.action() != action || receipt.request() != request {
                return Err(KernelStatus::StalePermit);
            }
            let found = receipt.state();
            let state = self
                .retained_ordinary_creator_lease_mut(active, key)?
                .initial_stack
                .as_mut()
                .unwrap();
            if receipt.prepare_absence_proven() {
                state.phase = match state.phase {
                    Phase::AbortPreserveObserve => Phase::AbortVirtualObserve,
                    Phase::AbortVirtualObserve => Phase::Aborted,
                    _ => return Err(KernelStatus::StalePermit),
                };
                return Ok(());
            }
            let found = found.ok_or(KernelStatus::StalePermit)?;
            state.phase = match state.phase {
                Phase::AbortPreserveObserve
                    if matches!(
                        found,
                        MemoryOperationState::Prepared | MemoryOperationState::Committed
                    ) =>
                {
                    Phase::AbortPreserveTerminal(found)
                }
                Phase::AbortVirtualObserve
                    if matches!(
                        found,
                        MemoryOperationState::Prepared | MemoryOperationState::Committed
                    ) =>
                {
                    Phase::AbortVirtualTerminal(found)
                }
                Phase::AbortPreserveObserve if found == MemoryOperationState::Aborted => {
                    Phase::AbortPreserveAck
                }
                Phase::AbortVirtualObserve if found == MemoryOperationState::Aborted => {
                    Phase::AbortVirtualAck
                }
                Phase::AbortPreserveTerminal(_)
                    if found
                        == if action == WorkspaceMemoryAction::Abort {
                            MemoryOperationState::Aborted
                        } else {
                            MemoryOperationState::Released
                        } =>
                {
                    Phase::AbortPreserveAck
                }
                Phase::AbortVirtualTerminal(_)
                    if found
                        == if action == WorkspaceMemoryAction::Abort {
                            MemoryOperationState::Aborted
                        } else {
                            MemoryOperationState::Released
                        } =>
                {
                    Phase::AbortVirtualAck
                }
                Phase::AbortPreserveAck if found == MemoryOperationState::Acknowledged => {
                    Phase::AbortVirtualObserve
                }
                Phase::AbortVirtualAck if found == MemoryOperationState::Acknowledged => {
                    Phase::Aborted
                }
                _ => return Err(KernelStatus::StalePermit),
            };
            Ok(())
        })();
        result.map_err(|status| (status, receipt))
    }

    pub(crate) fn finish_ordinary_initial_stack_abort<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        self.begin_ordinary_initial_stack_abort(lifecycle, fault, resident, active, key)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let state = lease.initial_stack.as_ref().unwrap();
        if state.phase != Phase::Aborted {
            return Err(KernelStatus::WouldBlock);
        }
        let identity = AnonymousResidentPageIdentity {
            boot_generation: active.generation(),
            operation_id: state.preserve.operation_id,
            object: state.mapping.binding.object,
            page_index: 0,
        };
        // All original local domains preflight before the first reverse mutation.
        let page = resident.preflight_ordinary_unmapped_page_release(
            identity,
            state.preserve.workspace,
            state.owner.address_space(),
            state.mapping,
        )?;
        if page != state.page {
            return Err(KernelStatus::OperationDenied);
        }
        let mut state = lease.initial_stack.take().unwrap();
        lifecycle.abort_initial_leaf_reservation(state.leaf.take().unwrap());
        let mapping = state.mapping_token.take().unwrap();
        lifecycle.abort_initial_mapping_page_prepared(&mapping, state.spec.base);
        lifecycle.abort_prepared_initial_mapping(mapping);
        resident.commit_anonymous_page_release(identity, page, None);
        resident.finish_anonymous_page_release(identity);
        fault.abort_retained_ordinary_initial_views(state.owner);
        self.cancel_retained_building_ordinary_creator(lifecycle, active, key, fault, resident)
            .map(|_| ())
    }
}

impl MemoryControlAuthority {
    pub(crate) fn ordinary_initial_stack_ack_requests<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<Option<(MemoryOperationRequest, MemoryOperationRequest)>, KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let Some(state) = lease.initial_stack.as_ref() else {
            return Ok(None);
        };
        if !matches!(
            lifecycle.ordinary_creator_progress(lease)?,
            crate::lifecycle::OrdinaryCreatorProgress::PhysicalClosed(_)
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        match state.phase {
            Phase::Mapped => Ok(Some((state.preserve, state.virtual_request))),
            Phase::MappedAcknowledged => Ok(None),
            _ => Err(KernelStatus::WouldBlock),
        }
    }

    pub(crate) fn commit_ordinary_initial_stack_ack(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        preserve: crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
        virtual_receipt: crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
    ) -> Result<
        (),
        (
            KernelStatus,
            crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
            crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
        ),
    > {
        let result = (|| {
            let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
            if !lease.is_physically_closed() {
                return Err(KernelStatus::WouldBlock);
            }
            let state = lease
                .initial_stack
                .as_mut()
                .ok_or(KernelStatus::WrongState)?;
            if !matches!(state.phase, Phase::Mapped | Phase::MappedAcknowledged)
                || preserve.action() != WorkspaceMemoryAction::Acknowledge
                || virtual_receipt.action() != WorkspaceMemoryAction::Acknowledge
                || preserve.request() != state.preserve
                || virtual_receipt.request() != state.virtual_request
                || preserve.state() != Some(MemoryOperationState::Acknowledged)
                || virtual_receipt.state() != Some(MemoryOperationState::Acknowledged)
            {
                return Err(KernelStatus::StalePermit);
            }
            state.phase = Phase::MappedAcknowledged;
            Ok(())
        })();
        result.map_err(|status| (status, preserve, virtual_receipt))
    }
}
