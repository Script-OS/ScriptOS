//! Ordinary private backing uses the creator's original canonical backing slots.
//! The original Preserve owns its HS journal; one MemoryControl page intent owns
//! immutable initialization bytes across an uncertain Init or InitAck response.
use super::*;
use crate::{
    boot_resident_gateway::{
        BootResidentExchangeTransport, BootResidentGatewayAdapter,
        OrdinaryInitialStackCleanupReceipt, WorkspaceMemoryExchangeFailure,
    },
    fault::AnonymousResidentPageIdentity,
    lifecycle::{MappingRecord, OrdinaryInitialViewOwner, MAX_LAYOUT_MAPPINGS},
    vm,
};
use shared::{
    device_gateway::WorkspaceResourceIdentity,
    workspace_memory_gateway::{
        MemoryOperationRequest, MemoryOperationState, WorkspaceMemoryAction, WorkspaceMemoryPage,
        WorkspaceResidentPage,
    },
};

#[derive(Debug)]
pub(crate) enum OrdinaryInitialBacking {
    Output(crate::memory_control::ordinary_output::OrdinaryOutputBinding),
    Private(OrdinaryPrivateWindow),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrdinaryPrivateKind {
    PrivateImage,
    ZeroedPrivate,
    Stack {
        guard_low_pages: u64,
        guard_high_pages: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryPrivateSpec {
    pub(crate) canonical_slot: usize,
    pub(crate) base: u64,
    pub(crate) pages: u64,
    pub(crate) kind: OrdinaryPrivateKind,
    pub(crate) security_class: MemorySecurityClass,
}
impl OrdinaryPrivateSpec {
    pub(crate) fn validate(self) -> Result<(), KernelStatus> {
        if self.canonical_slot >= MAX_LAYOUT_MAPPINGS
            || self.pages == 0
            || self.pages > shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS as u64
            || self
                .pages
                .checked_mul(vm::PAGE_SIZE)
                .is_none_or(|bytes| vm::validate_page_range(self.base, bytes).is_err())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let OrdinaryPrivateKind::Stack {
            guard_low_pages,
            guard_high_pages,
        } = self.kind
        {
            if guard_low_pages == 0
                || guard_high_pages == 0
                || guard_low_pages
                    .checked_mul(vm::PAGE_SIZE)
                    .and_then(|bytes| self.base.checked_sub(bytes))
                    .is_none()
                || self
                    .pages
                    .checked_add(guard_high_pages)
                    .and_then(|pages| pages.checked_mul(vm::PAGE_SIZE))
                    .and_then(|bytes| self.base.checked_add(bytes))
                    .is_none()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrivatePhase {
    VirtualPrepare,
    VirtualCommit,
    PreservePrepare,
    PreserveCommit,
    Ready,
    ClosePreserveObserve,
    ClosePreserveTerminal(MemoryOperationState),
    /// The original range Preserve has an authenticated Released result. Detached resident
    /// pages still have to pass the D130 per-page closure cursor before its ACK can be sent.
    ClosePreserveReleased,
    ClosePreserveAck,
    CloseVirtualObserve,
    CloseVirtualTerminal(MemoryOperationState),
    CloseVirtualAck,
    Closed,
}

#[derive(Debug)]
pub(crate) struct OrdinaryPrivateWindow {
    spec: OrdinaryPrivateSpec,
    owner: OrdinaryInitialViewOwner,
    mapping: MappingRecord,
    virtual_request: MemoryOperationRequest,
    preserve: MemoryOperationRequest,
    phase: PrivatePhase,
    initialized_pages: u64,
    current_page: Option<vm::ResidentPageId>,
    current_backing: Option<WorkspaceResidentPage>,
}
impl OrdinaryPrivateWindow {
    pub(crate) fn record(&self) -> &MappingRecord {
        &self.mapping
    }
    pub(crate) fn namespace_pending(&self) -> bool {
        !matches!(self.phase, PrivatePhase::Ready | PrivatePhase::Closed)
    }
    fn identity(&self, index: u64) -> AnonymousResidentPageIdentity {
        AnonymousResidentPageIdentity {
            boot_generation: BootGenerationId::new(self.preserve.boot_generation)
                .expect("original active generation"),
            operation_id: self.preserve.operation_id,
            object: self.mapping.binding.object,
            page_index: index,
        }
    }
    fn resident_prefix_len(&self) -> u64 {
        self.initialized_pages + u64::from(self.current_page.is_some())
    }

    pub(crate) fn ready_window(
        &self,
        owner: OrdinaryInitialViewOwner,
        base: u64,
    ) -> Result<OrdinaryPrivateInstallWindow<'_>, KernelStatus> {
        if self.owner != owner || self.mapping.base != base {
            return Err(KernelStatus::StalePermit);
        }
        if self.phase != PrivatePhase::Ready
            || self.initialized_pages != self.spec.pages
            || self.current_page.is_some()
            || self.current_backing.is_some()
        {
            return Err(KernelStatus::WouldBlock);
        }
        Ok(OrdinaryPrivateInstallWindow { state: self })
    }

    pub(crate) fn ready_record(
        &self,
        owner: OrdinaryInitialViewOwner,
        base: u64,
    ) -> Result<MappingRecord, KernelStatus> {
        Ok(self.ready_window(owner, base)?.record())
    }
}

/// Borrowed ready window used by the retained RP install gate. Its constructor checks that
/// the original page prefix is fully initialized and has no in-flight page/backing.
pub(crate) struct OrdinaryPrivateInstallWindow<'a> {
    state: &'a OrdinaryPrivateWindow,
}

impl OrdinaryPrivateInstallWindow<'_> {
    pub(crate) const fn owner(&self) -> OrdinaryInitialViewOwner {
        self.state.owner
    }
    pub(crate) const fn record(&self) -> MappingRecord {
        self.state.mapping
    }
    pub(crate) const fn request(&self) -> MemoryOperationRequest {
        self.state.preserve
    }
    pub(crate) const fn page_count(&self) -> u64 {
        self.state.spec.pages
    }
    pub(crate) fn identity(
        &self,
        index: u64,
    ) -> Result<AnonymousResidentPageIdentity, KernelStatus> {
        if index >= self.state.spec.pages {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(self.state.identity(index))
    }
}

/// A short-lived borrow of the original Private window after its exact Preserve request was
/// authenticated Released. It deliberately borrows the source state and cannot outlive or
/// duplicate that window's identity.
pub(crate) struct OrdinaryPrivatePreserveReleased<'a> {
    state: &'a OrdinaryPrivateWindow,
}

impl OrdinaryPrivatePreserveReleased<'_> {
    pub(crate) const fn request(&self) -> MemoryOperationRequest {
        self.state.preserve
    }
    pub(crate) const fn mapping(&self) -> MappingRecord {
        self.state.mapping
    }
    pub(crate) const fn owner(&self) -> OrdinaryInitialViewOwner {
        self.state.owner
    }
    pub(crate) const fn slot(&self) -> usize {
        self.state.spec.canonical_slot
    }
    pub(crate) const fn page_count(&self) -> u64 {
        self.state.spec.pages
    }
    pub(crate) fn resident_prefix_len(&self) -> u64 {
        self.state.resident_prefix_len()
    }
    pub(crate) fn identity(
        &self,
        index: u64,
    ) -> Result<AnonymousResidentPageIdentity, KernelStatus> {
        if index >= self.resident_prefix_len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(self.state.identity(index))
    }
}

impl crate::lifecycle::OrdinaryCreatorLease {
    pub(crate) fn ordinary_private_is_closing(&self, slot: usize) -> Result<bool, KernelStatus> {
        let Some(Some(OrdinaryInitialBacking::Private(state))) = self.initial_backings.get(slot) else {
            return Err(KernelStatus::InvalidDescriptor);
        };
        Ok(matches!(state.phase,
            PrivatePhase::ClosePreserveObserve | PrivatePhase::ClosePreserveTerminal(_)
            | PrivatePhase::ClosePreserveReleased | PrivatePhase::ClosePreserveAck
            | PrivatePhase::CloseVirtualObserve | PrivatePhase::CloseVirtualTerminal(_)
            | PrivatePhase::CloseVirtualAck | PrivatePhase::Closed))
    }

    /// Borrow the original private window only when its exact Preserve request is known
    /// Released. The returned proof borrows this lease; it cannot be cached independently.
    pub(crate) fn ordinary_private_preserve_released(
        &self,
        slot: usize,
    ) -> Result<OrdinaryPrivatePreserveReleased<'_>, KernelStatus> {
        let state = match self.initial_backings.get(slot).and_then(Option::as_ref) {
            Some(OrdinaryInitialBacking::Private(state)) => state,
            _ => return Err(KernelStatus::StalePermit),
        };
        if state.phase != PrivatePhase::ClosePreserveReleased {
            return Err(KernelStatus::WouldBlock);
        }
        Ok(OrdinaryPrivatePreserveReleased { state })
    }

    /// Exact original RP identity for a known initialized/current page. This is lookup data,
    /// not Released proof or close authority; the D130 cursor still supplies page and key.
    pub(crate) fn ordinary_private_identity(
        &self,
        slot: usize,
        index: u64,
    ) -> Result<AnonymousResidentPageIdentity, KernelStatus> {
        let state = match self.initial_backings.get(slot).and_then(Option::as_ref) {
            Some(OrdinaryInitialBacking::Private(state)) => state,
            _ => return Err(KernelStatus::StalePermit),
        };
        if index >= state.resident_prefix_len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(state.identity(index))
    }
}

/// Original creator/Preserve/RP identity, minted before HS materialization.
/// It carries no PTE or initialized-content authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryPrivatePage {
    active: ActiveMemoryControlFact,
    key: u64,
    slot: usize,
    owner: OrdinaryInitialViewOwner,
    mapping: MappingRecord,
    request: MemoryOperationRequest,
    index: u64,
    page: vm::ResidentPageId,
}
impl OrdinaryPrivatePage {
    pub(crate) fn request(self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) fn index(self) -> u64 {
        self.index
    }
    pub(crate) fn page(self) -> vm::ResidentPageId {
        self.page
    }
    pub(crate) fn mapping(self) -> MappingRecord {
        self.mapping
    }
    pub(crate) fn identity(self) -> AnonymousResidentPageIdentity {
        AnonymousResidentPageIdentity {
            boot_generation: self.active.generation(),
            operation_id: self.request.operation_id,
            object: self.mapping.binding.object,
            page_index: self.index,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InitPhase {
    Initialize,
    Acknowledge,
}

/// Metadata only; the sole body is in MemoryControlAuthority, not each lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryPrivatePageIntent {
    page: OrdinaryPrivatePage,
    backing: WorkspaceResidentPage,
    staging_va: u64,
    payload_bytes: usize,
    initialize: WorkspaceMemoryPage,
    phase: InitPhase,
}
impl OrdinaryPrivatePageIntent {
    pub(crate) fn page(self) -> OrdinaryPrivatePage {
        self.page
    }
    pub(crate) fn backing(self) -> WorkspaceResidentPage {
        self.backing
    }
    pub(crate) fn body_digest(self) -> [u8; 32] {
        self.initialize.payload_digest()
    }
    pub(crate) fn sent(self) -> WorkspaceMemoryPage {
        match self.phase {
            InitPhase::Initialize => self.initialize,
            InitPhase::Acknowledge => WorkspaceMemoryPage::acknowledge_private_page_request(
                self.page.request,
                self.page.index,
                self.backing,
                self.initialize.message_digest(),
            )
            .expect("the same preflighted initialization request"),
        }
    }
}

pub(crate) enum OrdinaryPrivateCleanupStep {
    Transaction {
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
    },
    LocalReady,
}

impl MemoryControlAuthority {
    fn ordinary_private_intent(&self) -> Option<OrdinaryPrivatePageIntent> {
        match self.ordinary_page_intent {
            Some(OrdinaryInitialPageIntent::Private(intent)) => Some(intent),
            _ => None,
        }
    }

    fn private_window_in_lease(
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        slot: usize,
    ) -> Result<&mut OrdinaryPrivateWindow, KernelStatus> {
        match lease.initial_backings.get_mut(slot) {
            Some(Some(OrdinaryInitialBacking::Private(state))) => Ok(state),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    fn private_window(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<&mut OrdinaryPrivateWindow, KernelStatus> {
        Self::private_window_in_lease(
            self.retained_ordinary_creator_lease_mut(active, key)?, slot,
        )
    }

    pub(crate) fn prepare_retained_ordinary_private<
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
        now: Deadline,
        workspace: WorkspaceResourceIdentity,
        spec: OrdinaryPrivateSpec,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        spec.validate()?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        if lease.initial_stack.is_some() {
            return Err(KernelStatus::WrongState);
        }
        if let Some(backing) = &lease.initial_backings[spec.canonical_slot] {
            return match backing {
                OrdinaryInitialBacking::Private(found)
                    if found.spec == spec && found.preserve.workspace == workspace =>
                {
                    Ok(())
                }
                _ => Err(KernelStatus::StalePermit),
            };
        }
        let namespace = match spec.kind {
            OrdinaryPrivateKind::PrivateImage | OrdinaryPrivateKind::ZeroedPrivate => {
                self.prepare_ordinary_private_namespace(active, workspace, spec.pages)?
            }
            OrdinaryPrivateKind::Stack {
                guard_low_pages,
                guard_high_pages,
            } => self.prepare_ordinary_initial_namespace(
                active,
                workspace,
                spec.pages,
                guard_low_pages,
                guard_high_pages,
            )?,
        };
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        lifecycle.preflight_new_ordinary_output(lease)?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        let virtual_request = namespace.virtual_reservation();
        let preserve = namespace.preserve();
        let mapping = lifecycle.ordinary_private_record(
            lease,
            spec,
            virtual_request,
            namespace.security_scope(),
        )?;
        // Nothing has changed before all current creator/name/record checks pass.
        self.commit_ordinary_initial_namespace(namespace);
        self.retained_ordinary_creator_lease_mut(active, key)?
            .initial_backings[spec.canonical_slot] =
            Some(OrdinaryInitialBacking::Private(OrdinaryPrivateWindow {
                spec,
                owner,
                mapping,
                virtual_request,
                preserve,
                phase: PrivatePhase::VirtualPrepare,
                initialized_pages: 0,
                current_page: None,
                current_backing: None,
            }));
        Ok(())
    }

    /// Observation of the original window, used by the creating dispatcher to avoid
    /// rereading a completed page or inventing another progress journal.
    pub(crate) fn ordinary_private_window_progress(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<(MappingRecord, OrdinaryPrivateKind, bool, u64), KernelStatus> {
        let state = self.private_window(active, key, slot)?;
        Ok((
            state.mapping,
            state.spec.kind,
            state.phase == PrivatePhase::Ready,
            state.initialized_pages,
        ))
    }

    pub(crate) fn ordinary_private_transaction(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<Option<(WorkspaceMemoryAction, MemoryOperationRequest)>, KernelStatus> {
        let state = self.private_window(active, key, slot)?;
        Ok(Some(match state.phase {
            PrivatePhase::VirtualPrepare => (WorkspaceMemoryAction::Prepare, state.virtual_request),
            PrivatePhase::VirtualCommit => (WorkspaceMemoryAction::Commit, state.virtual_request),
            PrivatePhase::PreservePrepare => (WorkspaceMemoryAction::Prepare, state.preserve),
            PrivatePhase::PreserveCommit => (WorkspaceMemoryAction::Commit, state.preserve),
            PrivatePhase::Ready => return Ok(None),
            _ => return Err(KernelStatus::WrongState),
        }))
    }

    /// The authenticated gateway response is consumed here, never a caller state word.
    pub(crate) fn drive_retained_ordinary_private_transaction<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        G: BootResidentExchangeTransport,
        const W: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        gateway: &mut BootResidentGatewayAdapter<G, W>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        now: Deadline,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)
            .map_err(NotSent)?;
        let Some((action, request)) = self
            .ordinary_private_transaction(active, key, slot)
            .map_err(NotSent)?
        else {
            return Ok(());
        };
        let observed = gateway.exchange_workspace_memory(action, request)?;
        let expected = if action == WorkspaceMemoryAction::Prepare {
            MemoryOperationState::Prepared
        } else {
            MemoryOperationState::Committed
        };
        if observed != expected {
            return Err(Uncertain);
        }
        let state = self
            .private_window(active, key, slot)
            .expect("same original private owner gate");
        state.phase = match state.phase {
            PrivatePhase::VirtualPrepare => PrivatePhase::VirtualCommit,
            PrivatePhase::VirtualCommit => PrivatePhase::PreservePrepare,
            PrivatePhase::PreservePrepare => PrivatePhase::PreserveCommit,
            PrivatePhase::PreserveCommit => PrivatePhase::Ready,
            _ => unreachable!("same exact step after authenticated response"),
        };
        Ok(())
    }

    fn ordinary_private_page(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<OrdinaryPrivatePage, KernelStatus> {
        let state = self.private_window(active, key, slot)?;
        if state.phase != PrivatePhase::Ready || state.initialized_pages >= state.spec.pages {
            return Err(KernelStatus::WrongState);
        }
        Ok(OrdinaryPrivatePage {
            active,
            key,
            slot,
            owner: state.owner,
            mapping: state.mapping,
            request: state.preserve,
            index: state.initialized_pages,
            page: state.current_page.ok_or(KernelStatus::WouldBlock)?,
        })
    }

    pub(crate) fn materialize_retained_ordinary_private_page<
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
        G: BootResidentExchangeTransport,
        const W: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        gateway: &mut BootResidentGatewayAdapter<G, W>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        now: Deadline,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)
            .map_err(NotSent)?;
        let state = self.private_window(active, key, slot).map_err(NotSent)?;
        if state.phase != PrivatePhase::Ready || state.initialized_pages >= state.spec.pages {
            return Err(NotSent(KernelStatus::WrongState));
        }
        lifecycle
            .preflight_ordinary_private_unpublished(state.owner, state.mapping)
            .map_err(NotSent)?;
        if state.current_backing.is_some() {
            return Ok(());
        }
        if state.current_page.is_none() {
            state.current_page = Some(
                resident
                    .reserve_anonymous_page(state.identity(state.initialized_pages))
                    .map_err(NotSent)?,
            );
        }
        let target = self
            .ordinary_private_page(active, key, slot)
            .map_err(NotSent)?;
        let receipt = gateway.materialize_ordinary_private_page(target)?;
        resident
            .preflight_ordinary_private_backing(receipt.page(), receipt.backing())
            .map_err(NotSent)?;
        self.private_window(active, key, slot)
            .expect("same original owner")
            .current_backing = Some(receipt.backing());
        Ok(())
    }

    /// Snapshot a current MM private RW/NX staging range in bounded UAccess chunks.
    /// An exact retry retains the first complete body even if MM has changed its bytes.
    #[cfg(target_arch = "riscv64")]
    pub(crate) fn snapshot_current_ordinary_private_page<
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
        slot: usize,
        now: Deadline,
        staging_va: u64,
        bytes: usize,
    ) -> Result<(), KernelStatus> {
        lifecycle.preflight_current_ordinary_staging_owner(active.start())?;
        if self.private_window(active, key, slot)?.spec.kind == OrdinaryPrivateKind::ZeroedPrivate {
            return Err(KernelStatus::OperationDenied);
        }
        self.snapshot_ordinary_private_page_with(
            lifecycle,
            active,
            key,
            slot,
            now,
            staging_va,
            bytes,
            |body| {
                for (offset, chunk) in body[..bytes]
                    .chunks_mut(shared::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES as usize)
                    .enumerate()
                {
                    let va = staging_va
                        .checked_add(
                            (offset * shared::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES as usize)
                                as u64,
                        )
                        .ok_or(KernelStatus::InvalidDescriptor)?;
                    let permit =
                        lifecycle.prepare_current_ordinary_staging_read(va, chunk.len())?;
                    if permit.process() != active.start().process {
                        return Err(KernelStatus::OperationDenied);
                    }
                    crate::uaccess::copy_from_current_user(permit, chunk)?;
                }
                Ok(())
            },
        )
    }

    /// Prepare the single exact zero-page intent through the same bounded page body and Init/ACK
    /// state machine. No userspace pointer is accepted or read for ZeroedPrivate.
    pub(crate) fn prepare_retained_ordinary_zero_page<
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
        slot: usize,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let state = self.private_window(active, key, slot)?;
        if state.spec.kind != OrdinaryPrivateKind::ZeroedPrivate
            || state.phase != PrivatePhase::Ready
            || state.initialized_pages >= state.spec.pages
        {
            return Err(KernelStatus::WrongState);
        }
        self.snapshot_ordinary_private_page_with(
            lifecycle,
            active,
            key,
            slot,
            now,
            0,
            vm::PAGE_SIZE as usize,
            |body| {
                body.fill(0);
                Ok(())
            },
        )
    }

    fn snapshot_ordinary_private_page_with<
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
        slot: usize,
        now: Deadline,
        staging_va: u64,
        bytes: usize,
        fill: impl FnOnce(&mut [u8; 4096]) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let zeroed =
            self.private_window(active, key, slot)?.spec.kind == OrdinaryPrivateKind::ZeroedPrivate;
        if bytes == 0
            || bytes > 4096
            || (staging_va == 0) != zeroed
            || staging_va.checked_add(bytes as u64).is_none()
            || (zeroed && bytes != vm::PAGE_SIZE as usize)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let page = self.ordinary_private_page(active, key, slot)?;
        let backing = self
            .private_window(active, key, slot)?
            .current_backing
            .ok_or(KernelStatus::WouldBlock)?;
        lifecycle.preflight_ordinary_private_unpublished(page.owner, page.mapping)?;
        if let Some(intent) = self.ordinary_page_intent {
            let OrdinaryInitialPageIntent::Private(intent) = intent else {
                return Err(KernelStatus::WouldBlock);
            };
            if intent.page != page || intent.backing != backing {
                return Err(KernelStatus::WouldBlock);
            }
            return if intent.staging_va == staging_va && intent.payload_bytes == bytes {
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            };
        }
        self.ordinary_page_bytes.fill(0);
        if let Err(status) = fill(&mut self.ordinary_page_bytes) {
            self.ordinary_page_bytes.fill(0);
            return Err(status);
        }
        if zeroed && self.ordinary_page_bytes.iter().any(|byte| *byte != 0) {
            self.ordinary_page_bytes.fill(0);
            return Err(KernelStatus::OperationDenied);
        }
        self.ordinary_page_bytes[bytes..].fill(0);
        // Hash the complete zero-tailed page before the first possible HS effect.
        let initialize = match WorkspaceMemoryPage::initialize_private_page_request(
            page.request,
            page.index,
            backing,
            &self.ordinary_page_bytes,
        ) {
            Ok(initialize) => initialize,
            Err(_) => {
                self.ordinary_page_bytes.fill(0);
                return Err(KernelStatus::InvalidDescriptor);
            }
        };
        self.ordinary_page_intent = Some(OrdinaryInitialPageIntent::Private(
            OrdinaryPrivatePageIntent {
                page,
                backing,
                staging_va,
                payload_bytes: bytes,
                initialize,
                phase: InitPhase::Initialize,
            },
        ));
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn snapshot_ordinary_private_page_for_test<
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
        slot: usize,
        now: Deadline,
        bytes: &[u8],
    ) -> Result<(), KernelStatus> {
        if self.private_window(active, key, slot)?.spec.kind == OrdinaryPrivateKind::ZeroedPrivate {
            return Err(KernelStatus::OperationDenied);
        }
        self.snapshot_ordinary_private_page_with(
            lifecycle,
            active,
            key,
            slot,
            now,
            0x4000,
            bytes.len(),
            |body| {
                body[..bytes.len()].copy_from_slice(bytes);
                Ok(())
            },
        )
    }

    pub(crate) fn drive_retained_ordinary_private_init<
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
        G: BootResidentExchangeTransport,
        const W: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        gateway: &mut BootResidentGatewayAdapter<G, W>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        now: Deadline,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)
            .map_err(NotSent)?;
        let page = self
            .ordinary_private_page(active, key, slot)
            .map_err(NotSent)?;
        let intent = self
            .ordinary_private_intent()
            .filter(|i| i.page == page)
            .ok_or(NotSent(KernelStatus::WouldBlock))?;
        lifecycle
            .preflight_ordinary_private_unpublished(page.owner, page.mapping)
            .map_err(NotSent)?;
        resident
            .preflight_ordinary_private_backing(page, intent.backing)
            .map_err(NotSent)?;
        let receipt =
            gateway.initialize_ordinary_private_page(intent, &self.ordinary_page_bytes)?;
        if intent.phase == InitPhase::Initialize {
            let Some(OrdinaryInitialPageIntent::Private(held)) = self.ordinary_page_intent.as_mut()
            else {
                unreachable!("same single private intent");
            };
            held.phase = InitPhase::Acknowledge;
        } else {
            resident
                .bind_ordinary_private_initialized(&receipt)
                .map_err(NotSent)?;
            let state = self
                .private_window(active, key, slot)
                .expect("same original private owner");
            state.initialized_pages += 1;
            state.current_page = None;
            state.current_backing = None;
            self.ordinary_page_intent = None;
            self.ordinary_page_bytes.fill(0);
        }
        Ok(())
    }

    pub(crate) fn next_retained_ordinary_private(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<Option<usize>, KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        Ok(lease
            .initial_backings
            .iter()
            .position(|backing| matches!(backing, Some(OrdinaryInitialBacking::Private(_)))))
    }

    /// Close local original RPs before the first HS release, including unknown
    /// Materialize/Init. Detached pages remain with the original D130 cursor.
    pub(crate) fn begin_retained_ordinary_private_close<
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
        resident: &mut ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<(), KernelStatus> {
        self.mark_retained_ordinary_creator_closing(active, key)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        Self::begin_ordinary_private_owner_close(lease, lifecycle, resident, slot)
    }

    /// The mechanical owner borrows the same lease after its real close trigger;
    /// this core never re-authorizes creation or resolves a new MM selector.
    pub(crate) fn begin_ordinary_private_owner_close<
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
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        slot: usize,
    ) -> Result<(), KernelStatus> {
        if !lease.is_closing() {
            return Err(KernelStatus::WrongState);
        }
        let state = Self::private_window_in_lease(lease, slot)?;
        if matches!(
            state.phase,
            PrivatePhase::ClosePreserveObserve
                | PrivatePhase::ClosePreserveTerminal(_)
                | PrivatePhase::ClosePreserveReleased
                | PrivatePhase::ClosePreserveAck
                | PrivatePhase::CloseVirtualObserve
                | PrivatePhase::CloseVirtualTerminal(_)
                | PrivatePhase::CloseVirtualAck
                | PrivatePhase::Closed
        ) {
            return Ok(());
        }
        let count = state.resident_prefix_len();
        // Preflight the whole known prefix before mutation. Detached pages remain under the
        // existing D130 cursor; only local Reserved/Live pages become closing tombstones here.
        for index in 0..count {
            if let Some(page) = resident.preflight_ordinary_private_local_page_close(
                state.identity(index),
                state.preserve.workspace,
                state.owner.address_space(),
                state.mapping,
            )? {
                if lifecycle.ordinary_private_has_vm_leaf(page) {
                    return Err(KernelStatus::OperationDenied);
                }
            }
        }
        for index in 0..count {
            let identity = state.identity(index);
            if let Some(page) = resident.preflight_ordinary_private_local_page_close(
                identity,
                state.preserve.workspace,
                state.owner.address_space(),
                state.mapping,
            )? {
                resident.commit_anonymous_page_release(identity, page, None);
            }
        }
        state.phase = if matches!(
            state.phase,
            PrivatePhase::VirtualPrepare | PrivatePhase::VirtualCommit
        ) {
            PrivatePhase::CloseVirtualObserve
        } else {
            PrivatePhase::ClosePreserveObserve
        };
        Ok(())
    }

    pub(crate) fn ordinary_private_cleanup_step<const RP: usize, const RA: usize>(
        &mut self,
        resident: &ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<OrdinaryPrivateCleanupStep, KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        Self::ordinary_private_owner_cleanup_step(lease, resident, slot)
    }

    pub(crate) fn ordinary_private_owner_cleanup_step<const RP: usize, const RA: usize>(
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        resident: &ResidentPageAuthority<RP, RA>,
        slot: usize,
    ) -> Result<OrdinaryPrivateCleanupStep, KernelStatus> {
        let state = Self::private_window_in_lease(lease, slot)?;
        let (action, request) = match state.phase {
            PrivatePhase::ClosePreserveObserve => (WorkspaceMemoryAction::Prepare, state.preserve),
            PrivatePhase::CloseVirtualObserve => {
                (WorkspaceMemoryAction::Prepare, state.virtual_request)
            }
            PrivatePhase::ClosePreserveTerminal(found) => (
                if found == MemoryOperationState::Prepared {
                    WorkspaceMemoryAction::Abort
                } else {
                    WorkspaceMemoryAction::Release
                },
                state.preserve,
            ),
            PrivatePhase::CloseVirtualTerminal(found) => (
                if found == MemoryOperationState::Prepared {
                    WorkspaceMemoryAction::Abort
                } else {
                    WorkspaceMemoryAction::Release
                },
                state.virtual_request,
            ),
            PrivatePhase::ClosePreserveReleased | PrivatePhase::ClosePreserveAck => {
                // Do not ACK (and therefore do not retire the RP identities) until every
                // actually-created page in the known prefix is closed. Unmaterialized tail
                // pages have no RP identity and are intentionally outside this check.
                for index in 0..state.resident_prefix_len() {
                    resident.closed_anonymous_page(state.identity(index))?;
                }
                (WorkspaceMemoryAction::Acknowledge, state.preserve)
            }
            PrivatePhase::CloseVirtualAck => {
                (WorkspaceMemoryAction::Acknowledge, state.virtual_request)
            }
            PrivatePhase::Closed => return Ok(OrdinaryPrivateCleanupStep::LocalReady),
            _ => return Err(KernelStatus::WrongState),
        };
        Ok(OrdinaryPrivateCleanupStep::Transaction { action, request })
    }

    pub(crate) fn commit_ordinary_private_cleanup_step<const RP: usize, const RA: usize>(
        &mut self,
        resident: &ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        receipt: OrdinaryInitialStackCleanupReceipt,
    ) -> Result<(), (KernelStatus, OrdinaryInitialStackCleanupReceipt)> {
        let lease = match self.retained_ordinary_creator_lease_mut(active, key) {
            Ok(lease) => lease,
            Err(status) => return Err((status, receipt)),
        };
        Self::commit_ordinary_private_owner_cleanup_step(lease, resident, slot, receipt)
    }

    pub(crate) fn commit_ordinary_private_owner_cleanup_step<const RP: usize, const RA: usize>(
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        resident: &ResidentPageAuthority<RP, RA>,
        slot: usize,
        receipt: OrdinaryInitialStackCleanupReceipt,
    ) -> Result<(), (KernelStatus, OrdinaryInitialStackCleanupReceipt)> {
        let result = (|| {
            let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                Self::ordinary_private_owner_cleanup_step(lease, resident, slot)?
            else {
                return Err(KernelStatus::WrongState);
            };
            if receipt.action() != action || receipt.request() != request {
                return Err(KernelStatus::StalePermit);
            }
            let state = Self::private_window_in_lease(lease, slot)?;
            if receipt.prepare_absence_proven() {
                state.phase = match state.phase {
                    PrivatePhase::ClosePreserveObserve => PrivatePhase::CloseVirtualObserve,
                    PrivatePhase::CloseVirtualObserve => PrivatePhase::Closed,
                    _ => return Err(KernelStatus::StalePermit),
                };
                return Ok(());
            }
            let found = receipt.state().ok_or(KernelStatus::StalePermit)?;
            state.phase = match state.phase {
                PrivatePhase::ClosePreserveObserve
                    if matches!(
                        found,
                        MemoryOperationState::Prepared | MemoryOperationState::Committed
                    ) =>
                {
                    PrivatePhase::ClosePreserveTerminal(found)
                }
                PrivatePhase::CloseVirtualObserve
                    if matches!(
                        found,
                        MemoryOperationState::Prepared | MemoryOperationState::Committed
                    ) =>
                {
                    PrivatePhase::CloseVirtualTerminal(found)
                }
                PrivatePhase::ClosePreserveObserve if found == MemoryOperationState::Aborted => {
                    PrivatePhase::ClosePreserveAck
                }
                // An authenticated Prepare observation can report a prior exact Release. The
                // proof is the actual Released state, never the action label or an Aborted ACK.
                PrivatePhase::ClosePreserveObserve if found == MemoryOperationState::Released => {
                    PrivatePhase::ClosePreserveReleased
                }
                PrivatePhase::CloseVirtualObserve if found == MemoryOperationState::Aborted => {
                    PrivatePhase::CloseVirtualAck
                }
                PrivatePhase::ClosePreserveTerminal(_)
                    if (action == WorkspaceMemoryAction::Abort
                        && found == MemoryOperationState::Aborted)
                        || (action == WorkspaceMemoryAction::Release
                            && found == MemoryOperationState::Released) =>
                {
                    if action == WorkspaceMemoryAction::Release {
                        PrivatePhase::ClosePreserveReleased
                    } else {
                        PrivatePhase::ClosePreserveAck
                    }
                }
                PrivatePhase::CloseVirtualTerminal(_)
                    if (action == WorkspaceMemoryAction::Abort
                        && found == MemoryOperationState::Aborted)
                        || (action == WorkspaceMemoryAction::Release
                            && found == MemoryOperationState::Released) =>
                {
                    PrivatePhase::CloseVirtualAck
                }
                PrivatePhase::ClosePreserveReleased | PrivatePhase::ClosePreserveAck
                    if action == WorkspaceMemoryAction::Acknowledge
                        && found == MemoryOperationState::Acknowledged =>
                {
                    PrivatePhase::CloseVirtualObserve
                }
                PrivatePhase::CloseVirtualAck if found == MemoryOperationState::Acknowledged => {
                    PrivatePhase::Closed
                }
                _ => return Err(KernelStatus::StalePermit),
            };
            Ok(())
        })();
        result.map_err(|status| (status, receipt))
    }

    pub(crate) fn finish_retained_ordinary_private_close<const RP: usize, const RA: usize>(
        &mut self,
        resident: &mut ResidentPageAuthority<RP, RA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<(), KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let address_space = lease.address_space();
        Self::finish_ordinary_private_close_backing(lease, resident, slot)?;
        self.forget_ordinary_private_close_intent(address_space, key, slot);
        Ok(())
    }

    fn finish_ordinary_private_close_backing<const RP: usize, const RA: usize>(
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        slot: usize,
    ) -> Result<(), KernelStatus> {
        let state = Self::private_window_in_lease(lease, slot)?;
        if state.phase != PrivatePhase::Closed {
            return Err(KernelStatus::WouldBlock);
        }
        let count = state.initialized_pages + u64::from(state.current_page.is_some());
        for index in 0..count {
            resident.closed_anonymous_page(state.identity(index))?;
        }
        for index in 0..count {
            resident.finish_anonymous_page_release(state.identity(index));
        }
        lease.initial_backings[slot] = None;
        Ok(())
    }

    pub(crate) fn finish_ordinary_private_owner_close<const RP: usize, const RA: usize>(
        &mut self,
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        key: u64,
        slot: usize,
    ) -> Result<(), KernelStatus> {
        let address_space = lease.address_space();
        Self::finish_ordinary_private_close_backing(lease, resident, slot)?;
        self.forget_ordinary_private_close_intent(address_space, key, slot);
        Ok(())
    }

    fn forget_ordinary_private_close_intent(
        &mut self,
        address_space: crate::lifecycle::AddressSpaceId,
        key: u64,
        slot: usize,
    ) {
        if self.ordinary_private_intent().is_some_and(|intent| {
            intent.page.owner.address_space() == address_space
                && intent.page.key == key && intent.page.slot == slot
        }) {
            self.ordinary_page_intent = None;
            self.ordinary_page_bytes.fill(0);
        }
    }

    #[cfg(test)]
    pub(crate) fn ordinary_private_test_state(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> Result<
        (
            MemoryOperationRequest,
            MemoryOperationRequest,
            MappingRecord,
            u64,
            Option<vm::ResidentPageId>,
            Option<WorkspaceResidentPage>,
        ),
        KernelStatus,
    > {
        let state = self.private_window(active, key, slot)?;
        Ok((
            state.virtual_request,
            state.preserve,
            state.mapping,
            state.initialized_pages,
            state.current_page,
            state.current_backing,
        ))
    }

    #[cfg(test)]
    pub(crate) fn ordinary_private_test_intent(
        &self,
    ) -> Option<(WorkspaceMemoryPage, &[u8; 4096])> {
        self.ordinary_private_intent()
            .map(|intent| (intent.sent(), &self.ordinary_page_bytes))
    }
}
