//! Unique ordinary inputs and actual Receive custody in the original MM operation slots.
use super::*;
use alloc::vec::Vec;
use shared::memory_control_ordinary::{
    MemoryControlOrdinaryAction as Action, MemoryControlOrdinaryObservation as Observation,
    MemoryControlOrdinaryPhase as Phase, MemoryControlOrdinaryRequest as Control,
};
use shared::memory_service::{MmOrdinaryHeader, MmOrdinaryPhase, MmOrdinaryState};

const INITIAL_STACK_PAGES: u64 = 4;
// The low 2 GiB contain the bootstrap/device lanes and the Kernel's shared supervisor
// L2 branch. Initial regions and later anonymous mappings use the same ordinary window.
const ORDINARY_LAYOUT_START: u64 = 0x8000_0000;

#[path = "mm_registry_ordinary_layout.rs"]
mod checked_layout;
use checked_layout::CheckedImageLayout;
#[path = "mm_registry_ordinary_create.rs"]
mod create;

/// MM's finite mapped-and-cancelled consumer policy, not a complete Native layout/seal.
/// This deliberately selects DegradedNoEntropy; it never retries failed Random as degraded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InitialStackLayout {
    region: PlacedRegion,
    address_space: shared::kernel_abi::MemoryControlAddressSpaceIdentity,
    entropy_quality: u32,
    entropy_binding: [u8; 32],
}

#[derive(Debug)]
pub struct MmOrdinaryOperation {
    // Kernel layout slot generation retained across this non-layout operation.
    generation: u32,
    requester: MmSystemMemoryRequester,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    last_request: MmSystemMemoryRequestId,
    last_frame: [u64; 3],
    last_frame_accepted: bool,
    pub launch: u64,
    pub header: MmOrdinaryHeader,
    pub user_scope:Option<shared::caller_user_scope::UserScope>,
    inputs: [Vec<u8>; 5],
    pub environment_view:Option<shared::environment_service::View>,
    environment_bytes:Vec<u8>,
    segment: usize,
    cursor: u64,
    pub sources: Vec<RawHandle>,
    pub expected_sources: usize,
    pub creator_key: u64,
    pub creator_phase: Option<Phase>,
    pub address_space: Option<shared::kernel_abi::MemoryControlAddressSpaceIdentity>,
    pub checked: bool,
    pub begin_attempted: bool,
    namespace_ids_reserved: bool,
    initial_stack: Option<InitialStackLayout>,
    checked_layout: Option<CheckedImageLayout>,
    prepared_metadata: Option<shared::memory_service::MmOrdinaryPreparedMetadata>,
    prepared_address_space: Option<RawHandle>,
    pub stack_attempted: bool,
    pub cancel_requested: bool,
    pub acknowledged: bool,
    /// Canonical first Validate refusal has no kernel creator/key and is a local replay barrier.
    pub creator_refused: Option<shared::memory_service::MmSystemMemoryProviderStatus>,
    pub validate_unknown: bool,
    /// The unique tail contains post-Receive references rejected before any creator use.
    pub rejected_tail: usize,
}
impl MmOrdinaryOperation {
    fn new(
        generation: u32,
        requester: MmSystemMemoryRequester,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        launch: u64,
        header: MmOrdinaryHeader,
    ) -> Result<Self, MmRuntimeLayoutError> {
        let mut inputs = core::array::from_fn(|_| Vec::new());
        for (input, length) in inputs.iter_mut().zip([
            header.catalog_bytes,
            header.record_bytes,
            header.source_bytes,
            header.package_bytes,
            header.startup_bytes,
        ]) {
            input
                .try_reserve_exact(
                    usize::try_from(length).map_err(|_| MmRuntimeLayoutError::CapacityExceeded)?,
                )
                .map_err(|_| MmRuntimeLayoutError::CapacityExceeded)?;
        }
        Ok(Self {
            generation,
            requester,
            caller,
            request,
            last_request: request,
            last_frame: [
                1,
                0,
                shared::memory_service::MM_ORDINARY_HEADER_BYTES as u64,
            ],
            last_frame_accepted: true,
            launch,
            header,
            user_scope:None,
            inputs,
            environment_view:None,environment_bytes:Vec::new(),
            segment: 0,
            cursor: 0,
            sources: Vec::new(),
            expected_sources: 0,
            creator_key: 0,
            creator_phase: None,
            address_space: None,
            checked: false,
            begin_attempted: false,
            namespace_ids_reserved: false,
            initial_stack: None,
            checked_layout: None,
            prepared_metadata: None,
            prepared_address_space: None,
            stack_attempted: false,
            cancel_requested: false,
            acknowledged: false,
            creator_refused: None,
            validate_unknown: false,
            rejected_tail: 0,
        })
    }
    pub fn record_validate_refusal(
        &mut self,
        status: shared::memory_service::MmSystemMemoryProviderStatus,
    ) -> Result<(), MmRuntimeLayoutError> {
        if self.creator_key != 0 || self.creator_phase.is_some() {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        self.creator_refused = Some(status);
        self.validate_unknown = false;
        Ok(())
    }
    pub fn accepted_source_count(&self) -> usize {
        self.sources.len() - self.rejected_tail
    }
    pub fn retain_rejected_receive(&mut self) -> Result<(), MmRuntimeLayoutError> {
        if self.rejected_tail >= self.sources.len() {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        self.rejected_tail += 1;
        Ok(())
    }
    /// Only a known successful actual Close callback consumes a receiver-local reference.
    /// Invalid newly delivered tail references never reached creator use; accepted references
    /// additionally require this operation's retained physical terminal before closure.
    pub fn close_sources_with<E>(
        &mut self,
        mut close: impl FnMut(RawHandle) -> Result<(), E>,
    ) -> Result<(), E> {
        while self.rejected_tail != 0 {
            let source = *self
                .sources
                .last()
                .expect("rejected tail has actual custody");
            close(source)?;
            self.sources.pop();
            self.rejected_tail -= 1;
        }
        if self.terminal() {
            while let Some(source) = self.sources.last().copied() {
                close(source)?;
                self.sources.pop();
            }
        }
        Ok(())
    }
    pub fn state(&self) -> MmOrdinaryState {
        if self.creator_phase == Some(Phase::Transferred) {
            return MmOrdinaryState::Transferred;
        }
        if self.acknowledged && self.sources.is_empty() {
            return if self.creator_phase == Some(Phase::ConsumedNoCreator) {
                MmOrdinaryState::NoCreator
            } else {
                MmOrdinaryState::Settled
            };
        }
        if self.cancel_requested || self.terminal() || self.rejected_tail != 0 {
            return MmOrdinaryState::Closing;
        }
        if self.prepared_metadata.is_some() {
            return MmOrdinaryState::Prepared;
        }
        if matches!(
            self.creator_phase,
            Some(Phase::Building | Phase::Unbound | Phase::AwaitingScrub)
        ) {
            MmOrdinaryState::Building
        } else if self.checked {
            MmOrdinaryState::Checked
        } else {
            MmOrdinaryState::Receiving
        }
    }
    pub fn prepared_result(
        &self,
    ) -> Option<(
        RawHandle,
        shared::memory_service::MmOrdinaryPreparedMetadata,
    )> {
        if self.cancel_requested
            || self.acknowledged
            || self.terminal()
            || self.creator_refused.is_some()
            || self.rejected_tail != 0
            || self.sources.len() != self.expected_sources
            || !matches!(self.creator_phase, Some(Phase::Building | Phase::Unbound))
        {
            return None;
        }
        Some((self.prepared_address_space?, self.prepared_metadata?))
    }
    pub fn control(&self, action: Action, reply: RawHandle) -> Control {
        let selector = matches!(action, Action::Validate | Action::Begin)
            || (action == Action::Query && self.creator_key == 0);
        Control {
            action,
            reply: if selector { reply } else { RawHandle::INVALID },
            creator_key: if action == Action::Validate {
                0
            } else {
                self.creator_key
            },
            launch: if selector { self.launch } else { 0 },
            caller_local_la: if selector {
                self.header.caller_local_la
            } else {
                RawHandle::INVALID
            },
            assembly_revision: if selector {
                self.header.assembly_revision
            } else {
                0
            },
            package_instance: if selector {
                self.header.package_instance
            } else {
                0
            },
        }
    }

    /// Called only after the real ReplyCommit reports Success for this exact
    /// two-Move batch. The kernel already transferred logical custody before any
    /// abandoned-result release; these provider-local raw handles are consumed.
    pub fn record_prepared_publication(
        &mut self, creator_key: u64, address_space: RawHandle,
    ) -> Result<(), MmRuntimeLayoutError> {
        let (owned, _) = self.prepared_result().ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if self.creator_key != creator_key || owned != address_space {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        self.creator_phase = Some(Phase::Transferred);
        self.prepared_address_space = None;
        self.prepared_metadata = None;
        // The AS now owns the constructed image; later requests use retained layout metadata.
        self.inputs = core::array::from_fn(|_| Vec::new());
        Ok(())
    }
    /// Unknown Validate has no retained key. Only an actual caller Query Reply may perform the
    /// kernel selector lookup; Cancel records intent and leaves that lookup to the same caller.
    pub fn recovery_control(&self, is_query: bool, reply: RawHandle) -> Option<Control> {
        if self.creator_refused.is_some() || (self.creator_key == 0 && !is_query) {
            return None;
        }
        let action = if self.creator_key == 0 {
            Action::Query
        } else if self.cancel_requested && !self.terminal() {
            Action::Cancel
        } else {
            Action::Query
        };
        Some(self.control(action, reply))
    }
    pub fn observe(&mut self, o: Observation) -> Result<(), MmRuntimeLayoutError> {
        if o.creator_key == 0 || (self.creator_key != 0 && self.creator_key != o.creator_key) {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        if self.terminal() && self.creator_phase != Some(o.phase) {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        if let Some(layout) = self.initial_stack {
            if o.address_space != Some(layout.address_space) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
        }
        self.creator_key = o.creator_key;
        self.creator_phase = Some(o.phase);
        self.address_space = o.address_space;
        Ok(())
    }
    pub fn append(
        &mut self,
        phase: MmOrdinaryPhase,
        offset: u64,
        bytes: &[u8],
        replay: bool,
    ) -> Result<(), MmRuntimeLayoutError> {
        if phase==MmOrdinaryPhase::EnvironmentChunk{
            let view=self.environment_view.ok_or(MmRuntimeLayoutError::WrongPhase)?;
            let end=offset.checked_add(bytes.len()as u64).ok_or(MmRuntimeLayoutError::InvalidRequest)?;
            if replay{return if end<=self.environment_bytes.len()as u64&&self.environment_bytes[offset as usize..end as usize]==*bytes{Ok(())}else{Err(MmRuntimeLayoutError::StaleRequest)};}
            if self.begin_attempted||self.cancel_requested||!self.checked||offset!=self.environment_bytes.len()as u64||bytes.is_empty()||end>view.bytes as u64{return Err(MmRuntimeLayoutError::WrongPhase);}
            self.environment_bytes.extend_from_slice(bytes);
            if self.environment_bytes.len()==view.bytes{shared::environment_service::check_block(view,&self.environment_bytes).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;}
            return Ok(());
        }
        let segment = match phase {
            MmOrdinaryPhase::CatalogChunk => 0,
            MmOrdinaryPhase::RecordChunk => 1,
            MmOrdinaryPhase::SourceChunk => 2,
            MmOrdinaryPhase::PackageChunk => 3,
            MmOrdinaryPhase::StartupChunk => 4,
            _ => return Err(MmRuntimeLayoutError::InvalidRequest),
        };
        let lengths = [
            self.header.catalog_bytes,
            self.header.record_bytes,
            self.header.source_bytes,
            self.header.package_bytes,
            self.header.startup_bytes,
        ];
        let end = offset
            .checked_add(bytes.len() as u64)
            .ok_or(MmRuntimeLayoutError::InvalidRequest)?;
        if replay && segment <= self.segment && end <= self.inputs[segment].len() as u64 {
            let start =
                usize::try_from(offset).map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
            return if self.inputs[segment][start..start + bytes.len()] == *bytes {
                Ok(())
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        if replay
            || self.checked
            || self.cancel_requested
            || segment != self.segment
            || offset != self.cursor
            || bytes.is_empty()
            || end > lengths[segment]
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        self.inputs[segment].extend_from_slice(bytes);
        self.cursor = end;
        if end == lengths[segment] {
            self.segment += 1;
            self.cursor = 0;
        }
        Ok(())
    }
    pub fn accept_frame(&mut self) {
        self.last_frame_accepted = true;
    }
    pub fn complete_inputs(&self) -> bool {
        self.segment == 5
    }
    pub fn check_inputs(
        &mut self,
        approved: shared::startup_abi::PackageBootProvisioning<'_>,
        selection: shared::boot_native_source::BootNativeSourceSelection,
    ) -> Result<(), crate::mm_ordinary_input::Error> {
        if !self.complete_inputs() {
            return Err(crate::mm_ordinary_input::Error::Input);
        }
        let checked = crate::mm_ordinary_input::with_checked_plan_for_scope(
            approved,
            selection,
            shared::native_action::NativeTargetReference::parse(&self.header.target)
                .map_err(|_| crate::mm_ordinary_input::Error::Input)?,
            &self.inputs[0],
            &self.inputs[1],
            &self.inputs[2],
            &self.inputs[3],
            self.user_scope,
            |_,checked|Ok(checked),
        )?;
        self.check_startup_binding()?;
        checked.check_startup_data(&self.inputs[4])?;
        self.expected_sources = checked.code_sources().len() + checked.publication_sources().len();
        self.sources
            .try_reserve_exact(self.expected_sources)
            .map_err(|_| crate::mm_ordinary_input::Error::Capacity)?;
        self.checked = true;
        Ok(())
    }
    pub fn observe_environment_view(&mut self,view:shared::environment_service::View)->Result<(),MmRuntimeLayoutError>{
        if !self.checked||self.begin_attempted||self.cancel_requested{return Err(MmRuntimeLayoutError::WrongPhase);}
        let startup=shared::startup_abi::StartupDataView::parse(&self.inputs[4]).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
        if !matches!(startup.header().environment,shared::startup_abi::StartupEnvironment::EnvBlock{bytes,abi_revision:1,env_revision,view_digest,..} if bytes as usize==view.bytes&&env_revision==view.revision&&view_digest==view.object){return Err(MmRuntimeLayoutError::InvalidRequest);}
        if let Some(prior)=self.environment_view{return if prior.words()==view.words(){Ok(())}else{Err(MmRuntimeLayoutError::StaleRequest)};}
        self.environment_bytes.try_reserve_exact(view.bytes).map_err(|_|MmRuntimeLayoutError::CapacityExceeded)?;self.environment_view=Some(view);Ok(())
    }
    fn check_startup_binding(&self) -> Result<(), crate::mm_ordinary_input::Error> {
        if self.inputs[4].len() as u64 != self.header.startup_bytes
            || shared::package_manifest::object_hash(&self.inputs[4]) != self.header.startup_digest
        {
            return Err(crate::mm_ordinary_input::Error::Input);
        }
        Ok(())
    }
    /// Receive has already transferred custody. Push must precede all subsequent checks.
    pub fn take_received_source(&mut self, source: RawHandle) -> Result<(), MmRuntimeLayoutError> {
        self.sources
            .try_reserve(1)
            .map_err(|_| MmRuntimeLayoutError::CapacityExceeded)?;
        let already_rejected = self.rejected_tail != 0;
        self.sources.push(source);
        if already_rejected {
            self.rejected_tail += 1;
        }
        Ok(())
    }
    /// The full plan and all actual held Source reads precede the first creating invocation.
    /// Storage/window counting precede Begin; full placement uses the same plan borrow.
    /// The complete checker projection and image geometry remain in this operation.
    /// These are MM metadata, not kernel views, backing or an InitialLayoutSeal.
    /// `begin` sets attempted only at its actual kernel invocation boundary.
    pub unsafe fn prepare_checked_layout_with(
        &mut self,
        approved: shared::startup_abi::PackageBootProvisioning<'_>,
        selection: shared::boot_native_source::BootNativeSourceSelection,
        reply: RawHandle,
        deadline: shared::kernel_abi::AbsoluteDeadline,
        execute: &mut impl FnMut(
            runtime_native::trap::TrapCall,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
        begin: impl FnOnce(Control, &mut bool) -> Result<
            Observation, runtime_native::trap::KernelCallError,
        >,
    ) -> Result<(), crate::mm_ordinary_input::Error> {
        use crate::mm_ordinary_input::Error;
        if !self.checked || !self.complete_inputs() || self.creator_key == 0
            || self.creator_phase != Some(Phase::Reserved) || self.begin_attempted
            || self.cancel_requested || self.initial_stack.is_some() || self.checked_layout.is_some()
            || self.rejected_tail != 0 || self.sources.len() != self.expected_sources
        {
            return Err(Error::Input);
        }
        let deadline = self.initial_stack_deadline(deadline).map_err(|_| Error::Input)?;
        self.check_startup_binding()?;
        let control = self.control(Action::Begin, reply);
        let Self { inputs, sources, header, generation, requester, request, launch, environment_view,environment_bytes,user_scope,
            creator_key, creator_phase, address_space, begin_attempted,
            initial_stack, checked_layout, cancel_requested, .. } = self;
        crate::mm_ordinary_input::with_checked_plan_for_scope(
            approved,
            selection,
            shared::native_action::NativeTargetReference::parse(&header.target)
                .map_err(|_| Error::Input)?,
            &inputs[0], &inputs[1], &inputs[2], &inputs[3],
            *user_scope,
            |plan, checked| {
                if sources.len() != checked.code_sources().len() + checked.publication_sources().len() {
                    return Err(Error::Input);
                }
                for (source, expected) in sources.iter().zip(
                    checked.code_sources().iter().chain(checked.publication_sources()),
                ) {
                    unsafe { expected.check_held_with(*source, deadline, execute)?; }
                }
                checked.check_startup_data(&inputs[4])?;
                match(shared::startup_abi::StartupDataView::parse(&inputs[4]).map_err(|_|Error::Input)?.header().environment,*environment_view){
                    (shared::startup_abi::StartupEnvironment::NoEnvironment,None)=>{},
                    (shared::startup_abi::StartupEnvironment::EnvBlock{..},Some(v))=>checked.check_environment(v,environment_bytes)?,
                    _=>return Err(Error::Input),
                }

                // One transient page for final readonly output hashes. Reserve it
                // before committing metadata or Begin. A failed reservation must
                // leave the pre-Begin operation retryable, with no retained layout.
                let mut page = Vec::new();
                page.try_reserve_exact(layout_core::PAGE_SIZE as usize).map_err(|_| Error::Capacity)?;
                page.resize(layout_core::PAGE_SIZE as usize, 0);
                let memory_limits = checked.memory_limits();
                let bulk_windows = checked.bulk_windows();
                let memory_profile = checked.memory_profile();
                let checked_source = shared::caller_source::CallerSource::new(shared::raw_store::raw_store_object_id(&inputs[2]), checked.instance()).ok_or(Error::Input)?;
                // All image windows and storage are now ready. This metadata
                // remains in the same operation when the following Begin is unknown.
                *checked_layout = Some(CheckedImageLayout::prepare(
                    plan,
                    checked.into_projection(),
                    &inputs[4],
                    (*environment_view).map(|view|(view,environment_bytes.as_slice())),
                    page,
                    memory_limits,
                    bulk_windows,
                    memory_profile,
                    checked_source,
                )?);
                // From this point every failure consumes the same key through original Cancel.
                let observed = match begin(control, begin_attempted) {
                    Ok(observed) => observed,
                    Err(error) => {
                        *cancel_requested = true;
                        return Err(Error::Kernel(error));
                    }
                };
                if !*begin_attempted || observed.creator_key != *creator_key
                    || observed.phase != Phase::Building
                {
                    *cancel_requested = true;
                    return Err(Error::Input);
                }
                let actual_as = match observed.address_space {
                    Some(address_space) => address_space,
                    None => {
                        *cancel_requested = true;
                        return Err(Error::Input);
                    }
                };
                *creator_phase = Some(observed.phase);
                *address_space = Some(actual_as);
                // Explicit MM local policy for this finite stack consumer. The checked
                // source/target and real AS domain bind reproducibility, never ASLR entropy.
                let mut hash = blake3::Hasher::new();
                hash.update(b"ScriptOS/MMOrdinaryInitialStackDegraded/v1\0");
                hash.update(&requester.boot_generation.to_le_bytes());
                hash.update(&requester.process.slot.to_le_bytes());
                hash.update(&requester.process.generation.to_le_bytes());
                hash.update(&requester.workspace.to_le_bytes());
                hash.update(&requester.workspace_generation.to_le_bytes());
                hash.update(&generation.to_le_bytes());
                hash.update(&request.raw().to_le_bytes());
                hash.update(&launch.to_le_bytes());
                hash.update(&creator_key.to_le_bytes());
                hash.update(&actual_as.slot().to_le_bytes());
                hash.update(&actual_as.generation().to_le_bytes());
                hash.update(&header.target);
                hash.update(&plan.source_assembly_content());
                hash.update(&(INITIAL_STACK_PAGES * layout_core::PAGE_SIZE).to_le_bytes());
                hash.update(&shared::boot_policy::SV39_USER_HALF_END.to_le_bytes());
                let entropy_binding = *hash.finalize().as_bytes();
                let seed = u64::from_le_bytes(entropy_binding[..8].try_into().unwrap());
                let generator = LayoutGenerator::deterministic(seed);
                let retained = checked_layout.as_mut().ok_or(Error::Input)?;
                let region = match retained.place(plan, &generator, &inputs[4]) {
                    Ok(region) => region,
                    Err(error) => {
                        *cancel_requested = true;
                        return Err(error);
                    }
                };
                *initial_stack = Some(InitialStackLayout { region, address_space: actual_as,
                    entropy_quality: generator.entropy_quality(), entropy_binding });
                *cancel_requested = false;
                Ok(())
            },
        )
    }
    /// The creation boundary cannot outlive the original launch or the current request.
    pub fn initial_stack_deadline(
        &self, request: shared::kernel_abi::AbsoluteDeadline,
    ) -> Result<shared::kernel_abi::AbsoluteDeadline, MmRuntimeLayoutError> {
        let outer = self.header.outer_end;
        if !request.is_well_formed() || request.clock_epoch == 0
            || request.clock_epoch != outer.clock_epoch || !outer.is_well_formed()
        {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        Ok(shared::kernel_abi::AbsoluteDeadline::new(
            core::cmp::min(request.ticks, outer.ticks), outer.clock_epoch,
        ))
    }
    /// Metadata for the separately placed readonly StartupData window. The same
    /// operation retains the canonical bytes and the complete mapping object hash.
    pub fn initial_startup_metadata(
        &self,
    ) -> Result<(
        PlacedRegion,
        &[u8],
        [u8; 32],
        shared::kernel_abi::MemoryControlAddressSpaceIdentity,
    ), MmRuntimeLayoutError> {
        let layout = self.checked_layout.as_ref().ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let stack = self.initial_stack.ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if !layout.placed || self.creator_phase != Some(Phase::Building)
            || self.address_space != Some(stack.address_space)
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        Ok((
            layout.startup_region.ok_or(MmRuntimeLayoutError::WrongPhase)?,
            if layout.startup_data.is_empty(){&self.inputs[4]}else{&layout.startup_data},
            layout.startup_hash.ok_or(MmRuntimeLayoutError::WrongPhase)?,
            stack.address_space,
        ))
    }
    pub fn terminal(&self) -> bool {
        matches!(
            self.creator_phase,
            Some(Phase::PhysicalClosed | Phase::ConsumedNoCreator | Phase::Transferred)
        )
    }
    pub fn acknowledge_ready(&self) -> bool {
        self.terminal() && self.sources.is_empty() && !self.acknowledged
    }
}
impl<const R: usize, const O: usize, const P: usize> MmBootRegistry<R, O, P> {
    pub fn ordinary_header(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        launch: u64,
        header: MmOrdinaryHeader,
    ) -> Result<usize, MmRuntimeLayoutError> {
        header
            .validate()
            .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
        let (root, requester) = self.resolve_requester(caller)?;
        for (index, slot) in self.runtime_layouts.iter().enumerate() {
            if let MmRuntimeLayoutSlot::Ordinary(op) = slot {
                if op.requester == requester && (op.request == request || op.launch == launch) {
                    return if op.request == request && op.launch == launch && op.header == header {
                        Ok(index)
                    } else {
                        Err(MmRuntimeLayoutError::StaleRequest)
                    };
                }
            }
        }
        if request.raw() <= self.layouts[root].as_ref().unwrap().request_high_water {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        // Select an available or exactly reclaimable original slot without mutation. A new
        // Header may relinquish settled predecessors only after all fallible capacity work.
        let (index, generation) = self
            .runtime_layouts
            .iter()
            .enumerate()
            .find_map(|(i, s)| match s {
                MmRuntimeLayoutSlot::Vacant { next_generation } => Some((i, *next_generation)),
                MmRuntimeLayoutSlot::Ordinary(op)
                    if op.requester == requester
                        && (op.acknowledged && op.terminal() || op.creator_refused.is_some())
                        && op.sources.is_empty()
                        && op.last_request.raw() < request.raw() =>
                {
                    Some((i, op.generation))
                }
                _ => None,
            })
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        let op = MmOrdinaryOperation::new(generation, requester, caller, request, launch, header)?;
        // Commit retirement, shared request high-water and new custody without a fallible edge.
        self.retire_ordinary_terminals(requester, request);
        self.layouts[root].as_mut().unwrap().request_high_water = request.raw();
        self.runtime_layouts[index] = MmRuntimeLayoutSlot::Ordinary(op);
        Ok(index)
    }
    pub fn ordinary_index(
        &self,
        caller: ReceivedCallerIdentity,
        launch: u64,
    ) -> Result<usize, MmRuntimeLayoutError> {
        self.runtime_layouts.iter().position(|s|matches!(s,MmRuntimeLayoutSlot::Ordinary(op)if op.caller==caller&&op.launch==launch)).ok_or(MmRuntimeLayoutError::StaleRequest)
    }
    /// Detach the unique operation before allocating checker/traps; no registry borrow survives.
    pub fn take_ordinary(
        &mut self,
        index: usize,
    ) -> Result<MmOrdinaryOperation, MmRuntimeLayoutError> {
        if !matches!(
            self.runtime_layouts.get(index),
            Some(MmRuntimeLayoutSlot::Ordinary(_))
        ) {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        match core::mem::replace(
            &mut self.runtime_layouts[index],
            MmRuntimeLayoutSlot::Retired,
        ) {
            MmRuntimeLayoutSlot::Ordinary(op) => Ok(op),
            _ => unreachable!(),
        }
    }
    pub fn restore_ordinary(&mut self, index: usize, op: MmOrdinaryOperation) {
        assert!(matches!(
            self.runtime_layouts[index],
            MmRuntimeLayoutSlot::Retired
        ));
        for layout in &mut self.layouts {
            let Some(found) = layout.as_mut() else { continue };
            let Some(target) = found.ordinary_target.as_mut() else { continue };
            if op.address_space.is_some_and(|space| found.address_space == (BootMemoryImportIdentity {
                slot: space.slot(), generation: space.generation(),
            })) && target.assembly_revision == op.header.assembly_revision
                && target.package_instance == op.header.package_instance
            {
                if op.creator_phase == Some(Phase::Transferred) {
                    target.transferred = true;
                } else if matches!(op.creator_phase, Some(Phase::PhysicalClosed | Phase::ConsumedNoCreator)) {
                    *layout = None;
                }
            }
        }
        self.runtime_layouts[index] = MmRuntimeLayoutSlot::Ordinary(op);
    }

    /// Keep the actual checked placement in the original layout owner before publishing the
    /// AddressSpace Move. Receive can bind a live ordinary Process only after that Move is known
    /// transferred; no target selector is accepted from a device request.
    pub fn prepare_ordinary_runtime_layout(
        &mut self,
        op: &MmOrdinaryOperation,
    ) -> Result<(), MmRuntimeLayoutError> {
        let (_, metadata) = op.prepared_result().ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let checked = op.checked_layout.as_ref().ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let address_space = BootMemoryImportIdentity {
            slot: metadata.address_space.slot(), generation: metadata.address_space.generation(),
        };
        let target = MmOrdinaryLayoutTarget {
            assembly_revision: op.header.assembly_revision,
            package_instance: op.header.package_instance,
            workspace: op.requester.workspace,
            workspace_generation: op.requester.workspace_generation,
            transferred: false,
            checked_source: checked.checked_source,
            user:op.user_scope.map(|scope|scope.user),
            entry:shared::startup_abi::StartupDataView::parse(&op.inputs[4]).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?.header().entry_contract,
        };
        if let Some(found) = self.layouts.iter().flatten().find(|layout| layout.address_space == address_space) {
            return if found.ordinary_target == Some(target)
                && found.layout_generation == metadata.layout_generation
            { Ok(()) } else { Err(MmRuntimeLayoutError::StaleRequest) };
        }
        let index = self.layouts.iter().position(Option::is_none)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        let mut regions = VirtualLayoutRegistry::new();
        let mut virtual_pages = 0u64;
        for region in checked.initial_regions.iter().flatten() {
            regions.reserve_exact(region.kind(), region.start(), region.size(),
                layout_core::PAGE_SIZE, region.guard_low_size(), region.guard_high_size(),
                ORDINARY_LAYOUT_START, shared::boot_policy::SV39_USER_HALF_END)
                .map_err(runtime_layout_error)?;
            virtual_pages = virtual_pages.checked_add(
                (region.size() + region.guard_low_size() + region.guard_high_size()) / layout_core::PAGE_SIZE,
            ).ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        }
        if virtual_pages == 0 || virtual_pages > checked.memory_limits.virtual_pages {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let resident_pages = checked.windows.iter().map(|window| window.bytes / layout_core::PAGE_SIZE).sum::<u64>()
            + checked.startup_pages() + checked.environment_pages() + INITIAL_STACK_PAGES;
        let mut ordinary_bulk_windows = [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES];
        for (index, bulk) in checked.bulk_windows.iter().copied().enumerate().filter_map(|(index, bulk)| bulk.map(|bulk| (index, bulk))) {
            let policy = bulk.binding.policy;
            let (mapping_id, gva, bytes) = match policy.backing {
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } => {
                    let window = checked.windows.get(bulk.window_slot).ok_or(MmRuntimeLayoutError::WrongPhase)?;
                    (bulk.mapping_id.ok_or(MmRuntimeLayoutError::WrongPhase)?,
                        checked.bases.get(usize::from(member)).copied()
                            .and_then(|base| base.checked_add(offset)).ok_or(MmRuntimeLayoutError::WrongPhase)?,
                        window.bytes)
                }
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous => {
                    if bulk.window_slot != usize::MAX || bulk.mapping_id.is_some() {
                        return Err(MmRuntimeLayoutError::WrongPhase);
                    }
                    (0, 0, layout_core::PAGE_SIZE)
                }
            };
            ordinary_bulk_windows[index] = Some(MmOrdinaryBulkWindow { policy, provider: bulk.binding.provider,
                mapping_id, gva, bytes, anonymous_source: None });
        }
        self.layouts[index] = Some(MmAddressSpaceLayout {
            root_index: None, ordinary_target: Some(target), ordinary_bulk_windows,
            ordinary_memory_profile: checked.memory_profile, address_space,
            layout_generation: metadata.layout_generation,
            window_start: ORDINARY_LAYOUT_START,
            window_end: shared::boot_policy::SV39_USER_HALF_END,
            initial_region_count: checked.initial_regions.iter().flatten().count(),
            requester: None, request_high_water: 0, retryable_abort: None,
            pinned_dma: [None; shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS], regions,
            memory_usage: MemoryPageLimits { virtual_pages, preserve_pages: resident_pages, resident_pages },
            memory_limits: checked.memory_limits, lifecycle_epoch: None,
            initial_memory_usage: MemoryPageLimits { virtual_pages, preserve_pages: resident_pages, resident_pages },
        });
        Ok(())
    }

    pub(super) fn resolve_ordinary_requester(
        &self,
        caller: ReceivedCallerIdentity,
    ) -> Result<(usize, MmSystemMemoryRequester), MmRuntimeLayoutError> {
        if !caller.is_well_formed() || !matches!(caller.subject_kind,ReceivedSubjectKind::System|ReceivedSubjectKind::User)
            || caller.issuer_kind != ReceivedIssuerKind::Assembler
        { return Err(MmRuntimeLayoutError::UnauthorizedCaller); }
        let mut found = None;
        for (index, layout) in self.layouts.iter().enumerate() {
            let Some(layout) = layout else { continue };
            let Some(target) = layout.ordinary_target else { continue };
            let subject_matches=match target.user {
                None=>caller.subject_kind==ReceivedSubjectKind::System&&target.assembly_revision==caller.subject_primary,
                Some(user)=>caller.subject_kind==ReceivedSubjectKind::User&&user==caller.subject_primary&&target.assembly_revision==caller.issuer_revision,
            };
            if target.transferred && subject_matches
                && target.package_instance == caller.package_instance_id
                && target.workspace == caller.workspace_id
                && target.workspace_generation == caller.workspace_generation
            {
                if found.replace((index, layout)).is_some() {
                    return Err(MmRuntimeLayoutError::UnauthorizedCaller);
                }
            }
        }
        let (index, layout) = found.ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?;
        let requester = MmSystemMemoryRequester {
            process: BootMemoryImportIdentity { slot: caller.process_slot, generation: caller.process_generation },
            boot_generation: self.header.ok_or(MmRuntimeLayoutError::NotActive)?.generation,
            root_role: 0, workspace: caller.workspace_id,
            workspace_generation: caller.workspace_generation, package_instance: caller.package_instance_id,
            assembly_revision: layout.ordinary_target.ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?.assembly_revision,
        };
        if layout.requester.is_some_and(|bound| bound != requester) {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        Ok((index, requester))
    }
    /// Each new ordinary window makes Kernel consume one object, mapping, virtual
    /// operation, and backing operation in MM's imported namespace. Reserve the
    /// entire bounded range before the first Window trap: unknown completion may
    /// already have consumed any prefix of those names.
    pub fn reserve_ordinary_namespace_ids(
        &mut self,
        op: &mut MmOrdinaryOperation,
    ) -> Result<(), MmRuntimeLayoutError> {
        if op.namespace_ids_reserved {
            return Ok(());
        }
        if !op.begin_attempted || op.creator_phase != Some(Phase::Building)
            || op.cancel_requested
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let windows = op.checked_layout.as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?
            .windows.len().checked_add(2+usize::from(op.environment_view.is_some()))
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        if windows > 16 {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let next_object = self.next_memory_object_slot
            .checked_add(windows as u32)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        let next_mapping = self.next_mapping_id
            .checked_add(windows as u64)
            .filter(|next| *next <= 1 << 32)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        let next = self.next_layout_operation
            .checked_add((windows as u64) * 2)
            .filter(|next| *next != 0)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        self.next_layout_operation = next;
        self.next_memory_object_slot = next_object;
        self.next_mapping_id = next_mapping;
        op.namespace_ids_reserved = true;
        Ok(())
    }
    pub fn admit_ordinary_frame(
        &mut self,
        op: &mut MmOrdinaryOperation,
        request: MmSystemMemoryRequestId,
        frame: [u64; 3],
    ) -> Result<bool, MmRuntimeLayoutError> {
        // The retained exact last frame is the only replay. Chunks still compare every stored
        // input byte, and another Source delivery never counts as replay of a previous Move.
        if request == op.last_request {
            return if op.last_frame_accepted && frame == op.last_frame {
                Ok(true)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        let (root, requester) = self.resolve_requester(op.caller)?;
        if requester != op.requester
            || request.raw() <= self.layouts[root].as_ref().unwrap().request_high_water
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        self.layouts[root].as_mut().unwrap().request_high_water = request.raw();
        op.last_request = request;
        op.last_frame = frame;
        op.last_frame_accepted = false;
        Ok(false)
    }
    pub fn commit_ordinary_frame(&mut self, op: &mut MmOrdinaryOperation) {
        op.accept_frame();
        self.retire_ordinary_terminals(op.requester, op.last_request);
    }
    pub(super) fn retire_ordinary_terminals(
        &mut self,
        requester: MmSystemMemoryRequester,
        request: MmSystemMemoryRequestId,
    ) {
        for slot in &mut self.runtime_layouts {
            let generation = match slot {
                MmRuntimeLayoutSlot::Ordinary(op)
                    if op.requester == requester
                        && (op.acknowledged && op.terminal() || op.creator_refused.is_some())
                        && op.sources.is_empty()
                        && op.last_request.raw() < request.raw() =>
                {
                    Some(op.generation)
                }
                _ => None,
            };
            if let Some(generation) = generation {
                *slot = MmRuntimeLayoutSlot::Vacant { next_generation: generation };
            }
        }
    }
    pub fn pending_ordinary_index(&self, after: usize) -> Option<usize> {
        (0..self.runtime_layouts.len()).find_map(|distance| {
            let i = (after + distance) % self.runtime_layouts.len();
            match &self.runtime_layouts[i] {
                MmRuntimeLayoutSlot::Ordinary(op)
                    if op.rejected_tail != 0
                        // Reserved keys also need the original fair Query: kernel-owned live
                        // caller/deadline facts, rather than a future caller frame, cancel them.
                        || (op.creator_key != 0 && !op.acknowledged) =>
                {
                    Some(i)
                }
                _ => None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn header() -> MmOrdinaryHeader {
        let target = shared::native_action::NativeTargetReference {
            assembly_object_id: [0x37; 32],
            action: shared::native_action::NativeActionReference {
                source_object_id: [0x38; 32],
                realm: shared::native_action::DeploymentRealm::System,
                name: "service",
            },
        };
        let mut bytes = [0; shared::native_action::TARGET_BYTES];
        target.encode_into(&mut bytes).unwrap();
        MmOrdinaryHeader {
            caller_local_la: RawHandle::new(9, 1, HandleType::LaunchAuthority).unwrap(),
            assembly_revision: 10,
            package_instance: 11,
            outer_end: shared::kernel_abi::AbsoluteDeadline::new(100, 7),
            catalog_bytes: 2,
            record_bytes: 2,
            source_bytes: 2,
            package_bytes: 2,
            startup_bytes: 128,
            startup_digest: shared::package_manifest::object_hash(
                &shared::startup_abi::encode_no_environment_header(
                    shared::startup_abi::EntryContractId::new([0x77; 16]).unwrap())),
            target: bytes,
        }
    }
    fn registry() -> MmBootRegistry<1, 1, 1> {
        let mut r = MmBootRegistry::new();
        r.stage(
            shared::boot_memory_import::BootMemoryImportStreamView::parse(
                &super::super::tests::fixture(),
            )
            .unwrap(),
        )
        .unwrap();
        r.mark_ready().unwrap();
        r
    }
    fn request(id: u64) -> MmSystemMemoryRequestId {
        MmSystemMemoryRequestId::new(id).unwrap()
    }
    fn prepared_operation() -> MmOrdinaryOperation {
        let mut registry = registry();
        let caller = super::super::tests::driver_caller();
        let index = registry
            .ordinary_header(caller, request(1), 17, header())
            .unwrap();
        let mut op = registry.take_ordinary(index).unwrap();
        let identity =
            shared::kernel_abi::MemoryControlAddressSpaceIdentity::new(3, 2).unwrap();
        op.creator_key = 31;
        op.creator_phase = Some(Phase::Building);
        op.expected_sources = 1;
        op.sources
            .push(RawHandle::new(41, 1, HandleType::Source).unwrap());
        op.prepared_address_space = Some(
            RawHandle::new(8, 1, HandleType::AddressSpace).unwrap(),
        );
        op.prepared_metadata = Some(shared::memory_service::MmOrdinaryPreparedMetadata {
            creator_key: 31,
            address_space: identity,
            seal_generation: 31,
            layout_generation: 2,
            start_words: [0; 11],
        });
        op
    }

    #[test]
    fn prepared_result_is_reusable_only_while_creator_and_source_custody_are_live() {
        let mut op = prepared_operation();
        assert!(op.prepared_result().is_some());
        op.creator_phase = Some(Phase::Unbound);
        assert!(op.prepared_result().is_some(), "ordinary Unbound replay remains valid");

        for phase in [Phase::AwaitingScrub, Phase::PhysicalClosed, Phase::Transferred] {
            op.creator_phase = Some(phase);
            assert!(op.prepared_result().is_none(), "cached result leaked in {phase:?}");
        }

        op.creator_phase = Some(Phase::Building);
        op.cancel_requested = true;
        assert!(op.prepared_result().is_none(), "Cancel must revoke the fastpath");
        assert_eq!(op.state(), MmOrdinaryState::Closing);
        op.cancel_requested = false;

        op.retain_rejected_receive().unwrap();
        assert!(op.prepared_result().is_none(), "rejected Source tail blocks replay");
        assert_eq!(op.state(), MmOrdinaryState::Closing);
        op.rejected_tail = 0;

        op.expected_sources += 1;
        assert!(op.prepared_result().is_none(), "source custody must match checked input");
    }
    #[test]
    fn exact_header_replay_preserves_one_input_owner_cursor_key_and_custody() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let h = header();
        let index = r.ordinary_header(caller, request(1), 17, h).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        op.append(MmOrdinaryPhase::CatalogChunk, 0, &[1], false)
            .unwrap();
        op.creator_key = 31;
        let source = RawHandle::new(41, 1, HandleType::Source).unwrap();
        op.take_received_source(source).unwrap();
        let pointer = op.inputs[0].as_ptr();
        r.restore_ordinary(index, op);
        assert_eq!(r.ordinary_header(caller, request(1), 17, h), Ok(index));
        assert_eq!(r.runtime_layout_count(), 1);
        let op = r.take_ordinary(index).unwrap();
        assert_eq!(
            (op.cursor, op.creator_key, op.sources.as_slice()),
            (1, 31, &[source][..])
        );
        assert_eq!(op.inputs[0].as_ptr(), pointer);
        r.restore_ordinary(index, op);
        for drift in [
            MmOrdinaryHeader {
                assembly_revision: 12,
                ..h
            },
            MmOrdinaryHeader {
                package_bytes: 3,
                ..h
            },
            MmOrdinaryHeader { startup_bytes: 129, ..h },
            MmOrdinaryHeader { startup_digest: [0x99; 32], ..h },
            MmOrdinaryHeader {
                outer_end: shared::kernel_abi::AbsoluteDeadline::new(101, 7),
                ..h
            },
        ] {
            assert_eq!(
                r.ordinary_header(caller, request(1), 17, drift),
                Err(MmRuntimeLayoutError::StaleRequest)
            );
        }
        assert_eq!(
            r.ordinary_header(caller, request(2), 17, h),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(r.runtime_layout_count(), 1);
    }
    #[test]
    fn startup_chunk_keeps_original_frame_replay_and_reserved_cancellation() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        op.observe(Observation { creator_key: 21, phase: Phase::Reserved, address_space: None }).unwrap();
        assert!(op.append(MmOrdinaryPhase::StartupChunk, 0, &[0; 128], false).is_err());
        for phase in [MmOrdinaryPhase::CatalogChunk, MmOrdinaryPhase::RecordChunk,
            MmOrdinaryPhase::SourceChunk, MmOrdinaryPhase::PackageChunk] {
            op.append(phase, 0, &[1, 2], false).unwrap();
        }
        assert!(!op.complete_inputs());
        let pointer = op.inputs[4].as_ptr();
        let data = shared::startup_abi::encode_no_environment_header(
            shared::startup_abi::EntryContractId::new([0x77; 16]).unwrap());
        let frame = [MmOrdinaryPhase::StartupChunk as u64, 0, 64];
        assert_eq!(r.admit_ordinary_frame(&mut op, request(2), frame), Ok(false));
        op.append(MmOrdinaryPhase::StartupChunk, 0, &data[..64], false).unwrap();
        op.accept_frame();
        assert_eq!(r.admit_ordinary_frame(&mut op, request(2), frame), Ok(true));
        op.append(MmOrdinaryPhase::StartupChunk, 0, &data[..64], true).unwrap();
        let mut changed = data;
        changed[40] ^= 1;
        assert_eq!(op.append(MmOrdinaryPhase::StartupChunk, 0, &changed[..64], true),
            Err(MmRuntimeLayoutError::StaleRequest));
        assert!(op.append(MmOrdinaryPhase::StartupChunk, 63, &data[64..], false).is_err());
        assert!(!op.complete_inputs());
        let next = [MmOrdinaryPhase::StartupChunk as u64, 64, 64];
        assert_eq!(r.admit_ordinary_frame(&mut op, request(3), next), Ok(false));
        op.append(MmOrdinaryPhase::StartupChunk, 64, &data[64..], false).unwrap();
        op.accept_frame();
        assert!(op.complete_inputs());
        op.check_startup_binding().unwrap();
        assert_eq!(op.inputs[4].as_ptr(), pointer);
        assert_eq!(op.inputs[4], data);
        assert!(r.admit_ordinary_frame(&mut op, request(2), frame).is_err());
        assert!(op.append(MmOrdinaryPhase::StartupChunk, 128, &[1], false).is_err());
        assert_eq!(op.creator_phase, Some(Phase::Reserved));
        op.cancel_requested = true;
        assert_eq!(op.recovery_control(true, stack_reply()).unwrap().action, Action::Cancel);
    }

    #[test]
    fn shared_request_high_water_and_exact_last_frame_reject_reordering_and_changed_bytes() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        let frame = [MmOrdinaryPhase::CatalogChunk as u64, 0, 2];
        assert_eq!(
            r.admit_ordinary_frame(&mut op, request(2), frame),
            Ok(false)
        );
        op.append(MmOrdinaryPhase::CatalogChunk, 0, &[1, 2], false)
            .unwrap();
        op.accept_frame();
        assert_eq!(r.admit_ordinary_frame(&mut op, request(2), frame), Ok(true));
        op.append(MmOrdinaryPhase::CatalogChunk, 0, &[1, 2], true)
            .unwrap();
        assert_eq!(
            op.append(MmOrdinaryPhase::CatalogChunk, 0, &[1, 3], true),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            r.admit_ordinary_frame(&mut op, request(2), [2, 1, 1]),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            r.admit_ordinary_frame(&mut op, request(1), frame),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            op.append(MmOrdinaryPhase::SourceChunk, 0, &[3, 4], false),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            op.append(MmOrdinaryPhase::CatalogChunk, 0, &[1, 2], false),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        r.restore_ordinary(index, op);
    }
    #[test]
    fn received_source_custody_survives_rejection_and_ack_waits_for_actual_creator_terminal() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        let source = RawHandle::new(41, 1, HandleType::Source).unwrap();
        op.take_received_source(source).unwrap();
        op.observe(Observation {
            creator_key: 21,
            phase: Phase::Reserved,
            address_space: None,
        })
        .unwrap();
        op.cancel_requested = true;
        assert!(!op.acknowledge_ready());
        assert_eq!(op.sources, [source]);
        op.observe(Observation {
            creator_key: 21,
            phase: Phase::Building,
            address_space: Some(
                shared::kernel_abi::MemoryControlAddressSpaceIdentity::new(3, 2).unwrap(),
            ),
        })
        .unwrap();
        assert!(!op.acknowledge_ready());
        op.observe(Observation {
            creator_key: 21,
            phase: Phase::PhysicalClosed,
            address_space: op.address_space,
        })
        .unwrap();
        assert!(!op.acknowledge_ready());
        // Host state model only: the production owner pops this solely after a true Source Close.
        op.sources.pop();
        assert!(op.acknowledge_ready());
        assert_eq!(
            op.observe(Observation {
                creator_key: 22,
                phase: Phase::ConsumedNoCreator,
                address_space: None
            }),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            op.observe(Observation {
                creator_key: 21,
                phase: Phase::Building,
                address_space: op.address_space
            }),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        r.restore_ordinary(index, op);
    }
    #[test]
    fn fair_query_selects_reserved_keys_with_or_without_sources_before_finalize() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let first = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let second = r.ordinary_header(caller, request(2), 18, header()).unwrap();
        let source = RawHandle::new(41, 1, HandleType::Source).unwrap();
        for (index, key) in [(first, 21), (second, 22)] {
            let mut op = r.take_ordinary(index).unwrap();
            op.observe(Observation {
                creator_key: key,
                phase: Phase::Reserved,
                address_space: None,
            })
            .unwrap();
            if index == second {
                op.take_received_source(source).unwrap();
            }
            assert!(!op.cancel_requested);
            assert!(!op.begin_attempted);
            assert!(!op.terminal());
            r.restore_ordinary(index, op);
        }
        assert_eq!(r.pending_ordinary_index(first), Some(first));
        assert_eq!(r.pending_ordinary_index(first + 1), Some(second));
        assert_eq!(r.pending_ordinary_index(second + 1), Some(first));
        let mut op = r.take_ordinary(second).unwrap();
        let query = op.control(Action::Query, RawHandle::INVALID);
        assert_eq!(query.action, Action::Query);
        assert_eq!(query.creator_key, 22);
        assert_eq!(query.reply, RawHandle::INVALID);
        assert_eq!(query.launch, 0);
        // Host observations stand in for the mechanical reply only. Live Reserved cannot
        // close accepted Sources, while the real kernel's terminal permits their Close.
        op.observe(Observation {
            creator_key: 22,
            phase: Phase::Reserved,
            address_space: None,
        })
        .unwrap();
        op.close_sources_with(|_| -> Result<(), ()> {
            panic!("live Reserved Source must stay held")
        })
        .unwrap();
        assert_eq!(op.sources, [source]);
        assert!(!op.acknowledge_ready());
        op.observe(Observation {
            creator_key: 22,
            phase: Phase::ConsumedNoCreator,
            address_space: None,
        })
        .unwrap();
        op.close_sources_with(|actual| {
            assert_eq!(actual, source);
            Ok::<(), ()>(())
        })
        .unwrap();
        assert!(op.acknowledge_ready());
        r.restore_ordinary(second, op);
    }
    #[test]
    fn fair_recovery_and_successor_retirement_keep_unknown_and_selected_operation() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let first = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let second = r.ordinary_header(caller, request(2), 18, header()).unwrap();
        let mut a = r.take_ordinary(first).unwrap();
        a.creator_key = 21;
        a.begin_attempted = true;
        a.checked = true;
        a.creator_phase = Some(Phase::Reserved);
        r.restore_ordinary(first, a);
        let mut b = r.take_ordinary(second).unwrap();
        b.creator_key = 22;
        b.creator_phase = Some(Phase::ConsumedNoCreator);
        b.cancel_requested = true;
        r.restore_ordinary(second, b);
        assert_eq!(r.pending_ordinary_index(first), Some(first));
        assert_eq!(r.pending_ordinary_index(first + 1), Some(second));
        let mut b = r.take_ordinary(second).unwrap();
        assert_eq!(b.state(), MmOrdinaryState::Closing);
        b.acknowledged = true;
        r.admit_ordinary_frame(&mut b, request(3), [8, 0, 0])
            .unwrap();
        b.accept_frame();
        r.restore_ordinary(second, b);
        assert_eq!(r.runtime_layout_count(), 2);
        assert_eq!(r.ordinary_index(caller, 18), Ok(second));
        // A real successor request may retire fully settled siblings, never the selected query.
        let mut a = r.take_ordinary(first).unwrap();
        r.admit_ordinary_frame(&mut a, request(4), [8, 0, 0])
            .unwrap();
        r.commit_ordinary_frame(&mut a);
        r.restore_ordinary(first, a);
        assert_eq!(
            r.ordinary_index(caller, 18),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(r.runtime_layout_count(), 1);
        assert_eq!(
            r.take_ordinary(first).unwrap().state(),
            MmOrdinaryState::Checked
        );
    }
    #[test]
    fn canonical_first_validate_refusal_has_local_barrier_and_never_claims_kernel_ack() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        op.validate_unknown = true;
        op.record_validate_refusal(
            shared::memory_service::MmSystemMemoryProviderStatus::NotAuthorized,
        )
        .unwrap();
        assert_eq!(op.creator_key, 0);
        assert!(!op.validate_unknown);
        assert!(!op.terminal());
        assert!(!op.acknowledge_ready());
        assert!(!op.acknowledged);
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), None);
        let next = r.ordinary_header(caller, request(2), 18, header()).unwrap();
        let mut next_op = r.take_ordinary(next).unwrap();
        r.admit_ordinary_frame(&mut next_op, request(3), [8, 0, 0])
            .unwrap();
        r.commit_ordinary_frame(&mut next_op);
        r.restore_ordinary(next, next_op);
        assert_eq!(
            r.ordinary_index(caller, 17),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(r.runtime_layout_count(), 1);
    }
    #[test]
    fn post_ack_source_delivery_keeps_unknown_close_fair_and_does_not_reuse_old_ack() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        op.creator_key = 21;
        op.creator_phase = Some(Phase::ConsumedNoCreator);
        op.acknowledged = true;
        assert_eq!(op.state(), MmOrdinaryState::NoCreator);
        let source = RawHandle::new(41, 1, HandleType::Source).unwrap();
        op.take_received_source(source).unwrap();
        op.retain_rejected_receive().unwrap();
        assert_eq!(op.state(), MmOrdinaryState::Closing);
        assert_eq!(
            op.close_sources_with(|_| Err::<(), _>("unknown")),
            Err("unknown")
        );
        assert_eq!(op.sources, [source]);
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), Some(index));
        let mut op = r.take_ordinary(index).unwrap();
        let mut calls = 0;
        op.close_sources_with(|actual| {
            calls += 1;
            assert_eq!(actual, source);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert!(op.sources.is_empty());
        assert_eq!(op.rejected_tail, 0);
        assert_eq!(op.state(), MmOrdinaryState::NoCreator);
        assert!(!op.acknowledge_ready());
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), None);
    }
    #[test]
    fn canonical_refused_header_successors_reuse_the_original_thirty_two_slots() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        for id in 1..=80 {
            let index = r
                .ordinary_header(caller, request(id), id + 100, header())
                .unwrap();
            let mut op = r.take_ordinary(index).unwrap();
            assert_eq!(index, 0);
            // Ordinary replay identity is request/launch; this journal is not a Kernel layout slot.
            assert_eq!(op.generation, 1);
            op.record_validate_refusal(
                shared::memory_service::MmSystemMemoryProviderStatus::NotAuthorized,
            )
            .unwrap();
            r.restore_ordinary(index, op);
            assert_eq!(r.runtime_layout_count(), 1);
        }
        assert_eq!(
            r.ordinary_header(caller, request(1), 101, header()),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
    }
    #[test]
    fn unknown_validate_cancel_keeps_pending_until_the_actual_query_selector_returns_key() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        op.validate_unknown = true;
        r.admit_ordinary_frame(&mut op, request(2), [9, 0, 0])
            .unwrap();
        op.cancel_requested = true;
        op.accept_frame();
        let cancel_reply = RawHandle::new(31, 1, HandleType::Reply).unwrap();
        assert_eq!(op.recovery_control(false, cancel_reply), None);
        assert_eq!(op.creator_key, 0);
        assert_eq!(op.state(), MmOrdinaryState::Closing);
        assert!(!op.terminal());
        assert!(!op.acknowledged);
        r.restore_ordinary(index, op);
        let next = r.ordinary_header(caller, request(3), 18, header()).unwrap();
        assert_eq!(r.runtime_layout_count(), 2);
        let mut op = r.take_ordinary(index).unwrap();
        r.admit_ordinary_frame(&mut op, request(4), [8, 0, 0])
            .unwrap();
        let query_reply = RawHandle::new(32, 1, HandleType::Reply).unwrap();
        let lookup = op.recovery_control(true, query_reply).unwrap();
        assert_eq!(lookup.action, Action::Query);
        assert_eq!(lookup.creator_key, 0);
        assert_eq!(lookup.reply, query_reply);
        assert_eq!(lookup.launch, 17);
        assert_eq!(lookup.caller_local_la, header().caller_local_la);
        op.observe(Observation {
            creator_key: 21,
            phase: Phase::Reserved,
            address_space: None,
        })
        .unwrap();
        op.accept_frame();
        let cancel = op.recovery_control(false, cancel_reply).unwrap();
        assert_eq!(cancel.action, Action::Cancel);
        assert_eq!(cancel.creator_key, 21);
        assert_eq!(cancel.reply, RawHandle::INVALID);
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), Some(index));
        assert_eq!(r.ordinary_index(caller, 18), Ok(next));
    }
    #[test]
    fn capacity_refused_successor_preserves_the_exact_prior_terminal_and_unknown_records() {
        for refused in [false, true] {
            let mut r = registry();
            let caller = super::super::tests::driver_caller();
            let old = r.ordinary_header(caller, request(1), 17, header()).unwrap();
            let mut op = r.take_ordinary(old).unwrap();
            if refused {
                op.record_validate_refusal(
                    shared::memory_service::MmSystemMemoryProviderStatus::NotAuthorized,
                )
                .unwrap();
            } else {
                op.creator_key = 21;
                op.creator_phase = Some(Phase::ConsumedNoCreator);
                op.acknowledged = true;
            }
            let prior_header = op.header;
            let prior_key = op.creator_key;
            let prior_status = op.creator_refused;
            r.restore_ordinary(old, op);
            let bad = MmOrdinaryHeader {
                package_bytes: usize::MAX as u64,
                ..header()
            };
            assert_eq!(
                r.ordinary_header(caller, request(2), 18, bad),
                Err(MmRuntimeLayoutError::CapacityExceeded)
            );
            assert_eq!(r.ordinary_index(caller, 17), Ok(old));
            assert_eq!(r.runtime_layout_count(), 1);
            assert_eq!(r.layouts[0].as_ref().unwrap().request_high_water, 1);
            let mut op = r.take_ordinary(old).unwrap();
            assert_eq!(op.header, prior_header);
            assert_eq!(op.creator_key, prior_key);
            assert_eq!(op.creator_refused, prior_status);
            r.admit_ordinary_frame(&mut op, request(2), [8, 0, 0])
                .unwrap();
            op.accept_frame();
            r.admit_ordinary_frame(&mut op, request(3), [9, 0, 0])
                .unwrap();
            op.accept_frame();
            assert_eq!(op.creator_key, prior_key);
            assert_eq!(op.header, prior_header);
            r.restore_ordinary(old, op);
        }
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let old = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(old).unwrap();
        op.validate_unknown = true;
        r.restore_ordinary(old, op);
        assert_eq!(
            r.ordinary_header(
                caller,
                request(2),
                18,
                MmOrdinaryHeader {
                    package_bytes: usize::MAX as u64,
                    ..header()
                }
            ),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
        assert_eq!(r.ordinary_index(caller, 17), Ok(old));
        assert!(r.take_ordinary(old).unwrap().validate_unknown);
    }
    #[test]
    fn second_rejected_delivery_cannot_become_an_accepted_ordinal_or_hide_the_first_unknown() {
        let mut r = registry();
        let caller = super::super::tests::driver_caller();
        let index = r.ordinary_header(caller, request(1), 17, header()).unwrap();
        let mut op = r.take_ordinary(index).unwrap();
        let a = RawHandle::new(41, 1, HandleType::Source).unwrap();
        let b = RawHandle::new(42, 1, HandleType::Source).unwrap();
        op.take_received_source(a).unwrap();
        op.retain_rejected_receive().unwrap();
        assert_eq!(
            op.close_sources_with(|_| Err::<(), _>("unknown A")),
            Err("unknown A")
        );
        op.take_received_source(b).unwrap();
        assert_eq!(op.accepted_source_count(), 0);
        assert_eq!(op.rejected_tail, 2);
        let mut seen = Vec::new();
        assert_eq!(
            op.close_sources_with(|source| {
                seen.push(source);
                if source == b {
                    Ok(())
                } else {
                    Err("unknown A")
                }
            }),
            Err("unknown A")
        );
        assert_eq!(seen, [b, a]);
        assert_eq!(op.sources, [a]);
        assert_eq!(op.rejected_tail, 1);
        assert_eq!(op.accepted_source_count(), 0);
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), Some(index));
        let mut op = r.take_ordinary(index).unwrap();
        op.close_sources_with(|source| {
            assert_eq!(source, a);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert!(op.sources.is_empty());
        assert_eq!(op.accepted_source_count(), 0);
        r.restore_ordinary(index, op);
        assert_eq!(r.pending_ordinary_index(0), None);
    }

    // Complete signed two-member Native input; all provider bytes are compared by actual TrapCalls.
    fn stack_fixture() -> (MmOrdinaryOperation, Vec<u8>, shared::boot_native_source::BootNativeSourceSelection) {
        use shared::bootstrap_catalog::{Catalog, CatalogBinding};
        let assembly = crate::assembler_catalog::tests::native_graph_candidate_with_sequence(None, false, 19)
            .unwrap().unwrap();
        let selection = packaging::boot_native_source::qemu_system_source_fixture().unwrap().selection();
        let binding = CatalogBinding::for_catalog([0x91; 32], &Catalog::parse(assembly.catalog()).unwrap()).unwrap();
        let key = shared::build_provenance::TrustedProvenanceKey::from_public_key(
            *include_bytes!("../../packaging/tests/fixtures/native-provenance/builder.pub"),
        ).unwrap();
        let mut trust = [0; 80];
        trust[..8].copy_from_slice(&1u64.to_le_bytes());
        trust[8..12].copy_from_slice(&1u32.to_le_bytes());
        trust[16..48].copy_from_slice(&key.key_id());
        trust[48..].copy_from_slice(&key.public_key());
        let startup = packaging::boot_root::encode_assembler_boot_provisioning_with_source(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID, binding, None,None,&[],  &trust,
        ).unwrap();
        let mut packages = alloc::vec![0; crate::mm_ordinary_input::package_input_length(&assembly).unwrap()];
        crate::mm_ordinary_input::copy_package_input_range(&assembly, 0, &mut packages).unwrap();
        let mut h = header();
        h.catalog_bytes = assembly.catalog().len() as u64;
        h.record_bytes = assembly.record().len() as u64;
        h.source_bytes = assembly.source().len() as u64;
        h.package_bytes = packages.len() as u64;
        shared::native_action::NativeTargetReference {
            assembly_object_id: shared::raw_store::raw_store_object_id(assembly.record()),
            action: selection.action(),
        }.encode_into(&mut h.target).unwrap();
        let mut registry = registry();
        let index = registry.ordinary_header(super::super::tests::driver_caller(), request(1), 17, h).unwrap();
        let mut op = registry.take_ordinary(index).unwrap();
        op.inputs = [assembly.catalog().to_vec(), assembly.record().to_vec(), assembly.source().to_vec(), packages,
            shared::startup_abi::encode_no_environment_header(selection.entry_contract()).to_vec()];
        op.segment = 5;
        op.check_inputs(stack_approval(&startup), selection).unwrap();
        for index in 0..op.expected_sources {
            op.take_received_source(RawHandle::new(100 + index as u32, 1, HandleType::Source).unwrap()).unwrap();
        }
        op.observe(Observation { creator_key: 21, phase: Phase::Reserved, address_space: None }).unwrap();
        (op, startup, selection)
    }
    fn stack_approval(startup: &[u8]) -> shared::startup_abi::PackageBootProvisioning<'_> {
        shared::startup_abi::StartupDataView::parse(startup).unwrap()
            .assembler_boot_provisioning().unwrap().package_inputs()
    }

    #[test]
    #[ignore = "requires fresh signed ordinary packages in SCRIPTOS_M1_NATIVE_INPUT_DIR"]
    fn actual_source14_loader_entry_and_identity_geometry_match_producer_inputs() {
        extern crate std;
        use shared::{bootstrap_catalog::{Catalog, CatalogBinding}, package_manifest::PackageManifest,
            package_object_storage::RootDescriptor, package_record, native_assembly};
        use packaging::qemu_virt_m1_c3 as machine;
        let directory = std::path::PathBuf::from(std::env::var_os("SCRIPTOS_M1_NATIVE_INPUT_DIR").unwrap());
        let packages = ["service-loader", "ready-reporter", "consumer", "provider1",
            "uart", "terminal", "identity", "credential", "environment", "vfs",
            "shell", "file-actions", "env-actions", "provider2"].map(|name| {
            let path = directory.join("ordinary").join(name);
            let manifest = std::fs::read(path.join("package.manifest")).unwrap();
            let parsed = PackageManifest::parse(&manifest).unwrap();
            let objects = (0..parsed.counts()[0]).map(|index|
                std::fs::read(path.join(parsed.object(index).unwrap().path)).unwrap()).collect::<Vec<_>>();
            (manifest, objects, std::fs::read(path.join("package.provenance")).unwrap())
        });
        let objects = packages.each_ref().map(|(_, objects, _)| objects.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let inputs = core::array::from_fn(|index| packaging::dependency_bindings::PackageInput {
            manifest: &packages[index].0, objects: &objects[index], provenance: &packages[index].2,
        });
        let source_inputs = core::array::from_fn(|index| packaging::dependency_bindings::PackageInput {
            manifest: inputs[index].manifest,
            objects: inputs[index].objects,
            provenance: inputs[index].provenance,
        });
        let (source, _) = packaging::boot_native_source::qemu_system_service_source(
            &source_inputs, &machine::m1_ordinary_named_grant_sources(),
            machine::PROVENANCE_TRUST_POLICY_EPOCH, &machine::TRUSTED_PROVENANCE_KEYS).unwrap();
        let catalog = packaging::boot_native_source::qemu_machine_service_catalog(
            &inputs, machine::PROVENANCE_TRUST_POLICY_EPOCH,
            &machine::TRUSTED_PROVENANCE_KEYS).unwrap();
        let source_id = source.selection().action().source_object_id;
        let identity = source.deployment_instance("identity").unwrap();
        let terminal = source.deployment_instance("terminal").unwrap();
        let credential = source.deployment_instance("credential").unwrap();
        let policies = machine::m1_ordinary_bulk_window_profiles(source_id, identity);
        let source = source.with_ordinary_bulk_windows(&policies).unwrap()
            .with_ordinary_memory_profiles(&machine::m1_ordinary_memory_profiles(source_id, credential)).unwrap();
        let selection = source.selection();
        let catalog_view = Catalog::parse(&catalog).unwrap();
        let binding = CatalogBinding::for_catalog([0x91; 32], &catalog_view).unwrap();
        let mut trust = alloc::vec![0; 16 + machine::TRUSTED_PROVENANCE_KEYS.len() * 64];
        trust[..8].copy_from_slice(&machine::PROVENANCE_TRUST_POLICY_EPOCH.to_le_bytes());
        trust[8..12].copy_from_slice(&(machine::TRUSTED_PROVENANCE_KEYS.len() as u32).to_le_bytes());
        for (row, key) in trust[16..].chunks_exact_mut(64).zip(machine::TRUSTED_PROVENANCE_KEYS) {
            row[..32].copy_from_slice(&key.key_id()); row[32..].copy_from_slice(&key.public_key());
        }
        // These records are Host transport fixtures. The verified package/provenance bytes are
        // real; storage index claims establish no retained Source, mapping or kernel authority.
        let mut framed = Vec::new();
        let mut publications = Vec::new();
        let source_projection = package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(source.bytes()).unwrap();
        for node in 0..catalog_view.forest().node_count() {
            let revision = catalog_view.forest().node(node).unwrap().revision();
            let (manifest, objects, provenance) = packages.iter().find(|(manifest, _, _)|
                PackageManifest::parse(manifest).unwrap().revision_digest() == revision).unwrap();
            let parsed = PackageManifest::parse(manifest).unwrap();
            let roots = (0..objects.len()).map(|index| {
                let object = parsed.object(index).unwrap();
                RootDescriptor::new(object.byte_length, object.hash, [index as u8 + 1; 32]).unwrap()
            }).collect::<Vec<_>>();
            let mut record = alloc::vec![0; package_record::MAX_BYTES];
            let length = package_record::encode(&package_record::RecordInput {
                manifest, objects: &roots, policy_component: &trust,
                attestation_count: (provenance.len() / shared::build_provenance::BUILD_PROVENANCE_BYTES) as u32,
                provenance: RootDescriptor::new(provenance.len() as u64,
                    shared::package_manifest::object_hash(provenance), [0x77; 32]).unwrap(),
            }, &mut record).unwrap();
            record.truncate(length);
            if (0..source_projection.forest().node_count())
                .any(|index| source_projection.forest().node(index).unwrap().revision() == revision)
            {
                publications.push(shared::package_catalog_service::NodePublication { revision,
                    winner_record_id: shared::raw_store::raw_store_object_id(&record), ref_sequence: 19 });
            }
            for length in [record.len(), objects.iter().map(Vec::len).sum(), provenance.len()] {
                framed.extend_from_slice(&(length as u64).to_le_bytes());
            }
            framed.extend_from_slice(&record);
            for object in objects { framed.extend_from_slice(object); }
            framed.extend_from_slice(provenance);
        }
        publications.sort_unstable_by_key(|row| row.revision);
        publications.dedup();
        let mut record = alloc::vec![0; native_assembly::HEADER_BYTES + publications.len() * native_assembly::PUBLICATION_BYTES];
        native_assembly::encode(native_assembly::RecordInput { store_id: binding.store_id(), workspace: selection.workspace(), source_object_id: source_id, source_bytes: source.bytes().len() as u64, publications: &publications }, &mut record).unwrap();
        let startup = packaging::boot_root::encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID, binding, Some(selection), &trust).unwrap();
        let approved = shared::startup_abi::StartupDataView::parse(&startup).unwrap()
            .mm_boot_provisioning().unwrap();
        let own = shared::caller_source::CallerSource::new(source_id, identity).unwrap();
        let mut clients = [
            shared::service_bindings::ServiceClientBinding { provider_slot: 3,
                client: shared::caller_source::CallerSource::new(source_id, credential).unwrap(), client_slot: 5 },
            shared::service_bindings::ServiceClientBinding { provider_slot: 3,
                client: shared::caller_source::CallerSource::new(source_id, terminal).unwrap(), client_slot: 7 },
        ];
        clients.sort_unstable_by_key(|row| (row.provider_slot, row.client.source_object_id,
            row.client.instance, row.client_slot));
        let mut config = alloc::vec![0; shared::service_bindings::HEADER_BYTES + clients.len() * shared::service_bindings::CLIENT_BYTES];
        shared::service_bindings::ServiceBindings::encode(own, &clients, &mut config).unwrap();
        let mut data = alloc::vec![0; shared::startup_abi::STARTUP_DATA_HEADER_BYTES + config.len()];
        let data_bytes = shared::startup_abi::encode_no_environment_service_arguments(
            shared::service_bindings::IDENTITY_ORDINARY_ENTRY_CONTRACT_ID, &[], &config, &mut data).unwrap();
        data.truncate(data_bytes);
        let target = shared::native_action::NativeTargetReference {
            assembly_object_id: shared::raw_store::raw_store_object_id(&record),
            action: shared::native_action::NativeActionReference { name: "identity", ..selection.action() },
        };
        let layout = crate::mm_ordinary_input::with_checked_plan(approved.package_inputs(), selection,
            target, &catalog, &record, source.bytes(), &framed, |plan, checked| {
                assert_eq!(checked.instance(), identity);
                checked.check_startup_data(&data)?;
                let binding = checked.bulk_windows()[0].unwrap();
                assert_eq!(binding.policy, policies[3]);
                let raw = selection.named_grants().find(|row| row.grant == shared::system_boot::ASSEMBLER_ORDINARY_RAW_GRANT).unwrap();
                assert_eq!(binding.provider, crate::mm_ordinary_input::CheckedBulkProvider::Imported {
                    source_slot: raw.source_slot,
                    provider_root_index: raw.provider_root_index,
                });
                let memory = checked.memory_limits();
                let memory_profile = checked.memory_profile();
                let bulk_windows = checked.bulk_windows();
                let checked_source = shared::caller_source::CallerSource::new(source_id, checked.instance()).unwrap();
                // Seed 13 reproduces the old PAGE..Sv39 policy's reserved-L2 stack placement
                // for this actual Identity image; all of its guards must now stay above 2 GiB.
                let mut old = layout_core::VirtualLayoutRegistry::<16>::new();
                let mut old_rng = LayoutGenerator::deterministic(13).rng();
                for (index, member) in plan.members().iter().enumerate() {
                    let alignment = member.recipe().segments().iter().map(|s| s.alignment).max().unwrap();
                    old.place(if index == 0 { layout_core::RegionKind::Code } else { layout_core::RegionKind::Deps },
                        member.recipe().image_bytes(), alignment, 0, 0, layout_core::PAGE_SIZE,
                        shared::boot_policy::SV39_USER_HALF_END, &mut old_rng).unwrap();
                }
                let old_stack = old.place(layout_core::RegionKind::Stack, INITIAL_STACK_PAGES * layout_core::PAGE_SIZE,
                    layout_core::PAGE_SIZE, layout_core::PAGE_SIZE, layout_core::PAGE_SIZE,
                    layout_core::PAGE_SIZE, shared::boot_policy::SV39_USER_HALF_END, &mut old_rng).unwrap();
                assert!((0x4000_0000..0x8000_0000).contains(&old_stack.guard_start()),
                    "fixed old-policy seed must reproduce the reserved supervisor L2 collision");

                let mut image = CheckedImageLayout::prepare(plan, checked.into_projection(), &data,None,
                    alloc::vec![0; 4096], memory, bulk_windows, memory_profile, checked_source)?;
                image.place(plan, &LayoutGenerator::deterministic(13), &data)?;
                for region in image.initial_regions.iter().flatten() {
                    assert!(region.guard_start() >= 0x8000_0000,
                        "initial region and low guard must avoid the reserved lower 2 GiB: {region:?}");
                    assert!(region.guard_end() <= shared::boot_policy::SV39_USER_HALF_END,
                        "initial region and high guard must stay in the Sv39 user half: {region:?}");
                }
                Ok(image)
            }).unwrap();
        let bulk = layout.bulk_windows[0].unwrap();
        let slot = bulk.window_slot;
        let window = layout.windows[slot];
        let shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } = policies[3].backing else { panic!("fixture uses image backing") };
        assert_eq!((window.member, window.offset, window.bytes, window.flags, window.kind),
            (member, offset, 4096, 6, checked_layout::ImageKind::ZeroedPrivate));
        assert_eq!(bulk.binding.policy, policies[3]);
        assert!(bulk.mapping_id.is_none(), "only the real creator may supply a MappingId");

        let loader_manifest = PackageManifest::parse(&packages[0].0).unwrap();
        let loader_object = loader_manifest.executable(0).unwrap().object as usize;
        let loader_elf = packages[0].1.get(loader_object).unwrap().as_slice();
        let loader_startup = shared::startup_abi::encode_no_environment_header(selection.entry_contract());
        let loader_target = shared::native_action::NativeTargetReference {
            assembly_object_id: shared::raw_store::raw_store_object_id(&record),
            action: shared::native_action::NativeActionReference { name: "loader", ..selection.action() },
        };
        let (entry_member, entry_page) = crate::mm_ordinary_input::with_checked_plan(
            approved.package_inputs(), selection, loader_target, &catalog, &record,
            source.bytes(), &framed, |plan, checked| {
                checked.check_startup_data(&loader_startup)?;
                let mut entry = None;
                for (index, member) in plan.members().iter().enumerate() {
                    if member.abi().roles & shared::native_notes::ROLE_ENTRY != 0 {
                        assert!(entry.replace(index).is_none());
                    }
                }
                let entry = entry.ok_or(crate::mm_ordinary_input::Error::Input)?;
                assert_eq!(checked.code_sources()[entry].bytes(), loader_elf,
                    "selected loader member Source must be the producer ELF object");
                assert!(plan.members()[entry].relocations().is_empty(),
                    "the producer service-loader ELF has no relocations");
                let recipe = plan.members()[entry].recipe();
                let entry_va = recipe.entry().ok_or(crate::mm_ordinary_input::Error::Input)?;
                let entry_page = entry_va / 4096 * 4096;
                let bases = (0..plan.members().len())
                    .map(|index| 0x4000_0000 + index as u64 * 0x1000_0000)
                    .collect::<Vec<_>>();
                let placement = plan.place(&bases)
                    .map_err(|_| crate::mm_ordinary_input::Error::Input)?;
                let mut placed_page = [0; 4096];
                placement.materialize_page(entry as u16, entry_page, &mut placed_page)
                    .map_err(|_| crate::mm_ordinary_input::Error::Input)?;
                let mut producer_page = [0; 4096];
                for segment in recipe.segments() {
                    let start = core::cmp::max(entry_page, segment.address);
                    let stop = core::cmp::min(entry_page + 4096, segment.address + segment.file_bytes);
                    if start < stop {
                        let file = (segment.file_offset + start - segment.address) as usize;
                        let count = (stop - start) as usize;
                        let local = (start - entry_page) as usize;
                        producer_page[local..local + count]
                            .copy_from_slice(&loader_elf[file..file + count]);
                    }
                }
                assert_eq!(placed_page, producer_page,
                    "placement entry page must match producer ELF PT_LOAD bytes and zero tail");
                Ok((entry, entry_page))
            }).unwrap();
        assert_eq!(entry_member, 0);
        assert_eq!(entry_page, 0);
    }

    #[test]
    fn ordinary_windows_reserve_shared_namespace_ids_before_creation() {
        use core::cell::Cell;
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        let reads = Cell::new(0);
        unsafe {
            op.prepare_checked_layout_with(
                stack_approval(&startup), selection, stack_reply(), deadline,
                &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
                |_, attempted| {
                    *attempted = true;
                    Ok(Observation { creator_key: 21, phase: Phase::Building,
                        address_space: Some(stack_as(31)) })
                },
            )
        }.unwrap();
        let mut registry = registry();
        let before = registry.next_layout_operation;
        let object_before = registry.next_memory_object_slot;
        let mapping_before = registry.next_mapping_id;
        let windows = op.checked_layout.as_ref().unwrap().windows.len() as u64 + 2;
        let consumed = windows * 2;
        registry.reserve_ordinary_namespace_ids(&mut op).unwrap();
        assert_eq!(registry.next_layout_operation, before + consumed);
        assert_eq!(registry.next_memory_object_slot, object_before + windows as u32);
        assert_eq!(registry.next_mapping_id, mapping_before + windows);

        op.cancel_requested = true;
        registry.reserve_ordinary_namespace_ids(&mut op).unwrap();
        assert_eq!(registry.next_layout_operation, before + consumed);
        assert_eq!(registry.next_memory_object_slot, object_before + windows as u32);
        assert_eq!(registry.next_mapping_id, mapping_before + windows);

        op.namespace_ids_reserved = false;
        op.cancel_requested = false;
        registry.next_layout_operation = before;
        registry.next_memory_object_slot = u32::MAX - windows as u32 + 1;
        registry.next_mapping_id = mapping_before;
        assert_eq!(registry.reserve_ordinary_namespace_ids(&mut op),
            Err(MmRuntimeLayoutError::CapacityExceeded));
        assert!(!op.namespace_ids_reserved);
        assert_eq!(registry.next_layout_operation, before);
        registry.next_memory_object_slot = object_before;
        registry.next_mapping_id = (1 << 32) - windows + 1;
        assert_eq!(registry.reserve_ordinary_namespace_ids(&mut op),
            Err(MmRuntimeLayoutError::CapacityExceeded));
        assert!(!op.namespace_ids_reserved);
        assert_eq!(registry.next_memory_object_slot, object_before);
        assert_eq!(registry.next_layout_operation, before);

        registry.next_mapping_id = mapping_before;
        registry.next_layout_operation = u64::MAX - consumed + 1;
        assert_eq!(registry.reserve_ordinary_namespace_ids(&mut op),
            Err(MmRuntimeLayoutError::CapacityExceeded));
        assert!(!op.namespace_ids_reserved);
        assert_eq!(registry.next_layout_operation, u64::MAX - consumed + 1);
        assert_eq!(registry.next_memory_object_slot, object_before);
        assert_eq!(registry.next_mapping_id, mapping_before);
    }
    fn stack_sources(op: &MmOrdinaryOperation, startup: &[u8], selection: shared::boot_native_source::BootNativeSourceSelection)
        -> Vec<(RawHandle, Vec<u8>, Vec<u8>)>
    {
        let checked = crate::mm_ordinary_input::check(
            stack_approval(startup), selection,
            shared::native_action::NativeTargetReference::parse(&op.header.target).unwrap(),
            &op.inputs[0], &op.inputs[1], &op.inputs[2], &op.inputs[3],
        ).unwrap();
        op.sources.iter().copied().zip(checked.code_sources().iter().chain(checked.publication_sources()))
            .map(|(handle, source)| {
                let mut observation = [0; shared::sealed_object::OBSERVATION_BYTES];
                shared::sealed_object::Observation { content: source.binding(), seal_generation: 17 }
                    .encode(&mut observation).unwrap();
                (handle, observation.to_vec(), source.bytes().to_vec())
            }).collect()
    }
    unsafe fn serve_stack_source(
        call: runtime_native::trap::TrapCall, expected: &[(RawHandle, Vec<u8>, Vec<u8>)],
        deadline: shared::kernel_abi::AbsoluteDeadline, corrupt_last: bool,
        reads: &core::cell::Cell<usize>,
    ) -> Result<runtime_native::trap::KernelCallSuccess, runtime_native::trap::KernelCallError> {
        use shared::kernel_abi::{decode_request, DecodedKernelRequest};
        let DecodedKernelRequest::CapInvoke(request) = decode_request(call.call() as u64, call.words()).unwrap()
            else { panic!("only held Source reads before Begin") };
        assert_eq!(request.deadline, deadline);
        let (index, (_, observation, bytes)) = expected.iter().enumerate()
            .find(|(_, (handle, _, _))| *handle == request.target).unwrap();
        let length = if request.control.operation() == shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION {
            unsafe { core::slice::from_raw_parts_mut(request.inline_words[0] as *mut u8, observation.len()) }
                .copy_from_slice(observation);
            observation.len()
        } else {
            assert_eq!(request.control.operation(), shared::sealed_object::SOURCE_OPERATION_READ_CONTENT);
            let (offset, length) = shared::sealed_object::content_read_range(request.inline_words[1]);
            let output = unsafe { core::slice::from_raw_parts_mut(request.inline_words[0] as *mut u8, length) };
            output.copy_from_slice(&bytes[offset as usize..offset as usize + length]);
            if corrupt_last && index + 1 == expected.len() && offset as usize + length == bytes.len() {
                output[length - 1] ^= 1;
            }
            if offset as usize + length == bytes.len() { reads.set(reads.get() + 1); }
            length
        };
        Ok(runtime_native::trap::KernelCallSuccess { words: [length as u64, 0, 0] })
    }
    fn stack_reply() -> RawHandle { RawHandle::new(77, 1, HandleType::Reply).unwrap() }
    fn stack_as(slot: u32) -> shared::kernel_abi::MemoryControlAddressSpaceIdentity {
        shared::kernel_abi::MemoryControlAddressSpaceIdentity::new(slot, 3).unwrap()
    }
    #[test]
    fn complete_checked_sources_precede_begin_and_one_degraded_stack_survives_unknown_until_real_cleanup() {
        use core::cell::Cell;
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let reads = Cell::new(0);
        let input_pointers = op.inputs.each_ref().map(|bytes| bytes.as_ptr());
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection, stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |control, attempted| {
                assert_eq!(reads.get(), expected.len());
                assert_eq!(control.action, Action::Begin);
                assert_eq!(control.creator_key, 21);
                assert!(!*attempted);
                *attempted = true;
                Ok(Observation { creator_key: 21, phase: Phase::Building, address_space: Some(stack_as(31)) })
            },
        ) }.unwrap();
        assert_eq!(op.inputs.each_ref().map(|bytes| bytes.as_ptr()), input_pointers);
        let layout = op.initial_stack.unwrap();
        assert_eq!(layout.address_space, stack_as(31));
        assert_eq!(layout.entropy_quality, 0);
        assert_ne!(layout.entropy_binding, [0; 32]);
        assert!(layout.region.guard_start() >= layout_core::PAGE_SIZE);
        assert!(layout.region.guard_end() <= shared::boot_policy::SV39_USER_HALF_END);
        assert_eq!((layout.region.kind(), layout.region.size(), layout.region.guard_low_size(),
            layout.region.guard_high_size()), (RegionKind::Stack, INITIAL_STACK_PAGES * 4096, 4096, 4096));
        assert_eq!(op.state(), MmOrdinaryState::Building);
        assert!(!op.cancel_requested);
        op.stack_attempted = true; // actual invocation with a lost result: no second request
        op.cancel_requested = true; // this abandoned invocation chooses retained cancellation
        assert_eq!(op.state(), MmOrdinaryState::Closing);
        assert_eq!(op.recovery_control(true, stack_reply()).unwrap().action, Action::Cancel);
        assert!(op.observe(Observation { creator_key: 21, phase: Phase::Building,
            address_space: Some(stack_as(32)) }).is_err());
        op.observe(Observation { creator_key: 21, phase: Phase::AwaitingScrub,
            address_space: Some(stack_as(31)) }).unwrap();
        let mut closed = 0;
        op.close_sources_with(|_| { closed += 1; Ok::<_, ()>(()) }).unwrap();
        assert_eq!(closed, 0);
        assert_eq!(op.initial_stack, Some(layout));
        op.observe(Observation { creator_key: 21, phase: Phase::PhysicalClosed,
            address_space: Some(stack_as(31)) }).unwrap();
        op.close_sources_with(|_| Err::<(), _>(())).unwrap_err();
        assert_eq!(op.sources.len(), expected.len());
        assert!(!op.acknowledge_ready());
        op.close_sources_with(|_| { closed += 1; Ok::<_, ()>(()) }).unwrap();
        assert_eq!(closed, expected.len());
        assert!(op.acknowledge_ready());
        op.acknowledged = true; // actual successful ACK is the only caller of this transition
        assert_eq!(op.state(), MmOrdinaryState::Settled);
    }
    #[test]
    fn invalid_startup_binding_or_contract_never_begins_and_keeps_reserved_custody() {
        for fault in 0..7 {
            let (mut op, startup, selection) = stack_fixture();
            let sources = op.sources.clone();
            match fault {
                0 => op.header.startup_digest[0] ^= 1,
                1 => op.header.startup_bytes += 1,
                2 => op.inputs[4][40] ^= 1,
                3 => op.inputs[4][26] = 1,
                4 => { // Canonical EnvBlock header, rejected by this actual NoEnvironment contract.
                    op.inputs[4][12..16].copy_from_slice(&shared::startup_abi::STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT.to_le_bytes());
                    op.inputs[4][56..64].copy_from_slice(&4096u64.to_le_bytes());
                    op.inputs[4][64..68].copy_from_slice(&128u32.to_le_bytes());
                    op.inputs[4][68..70].copy_from_slice(&2u16.to_le_bytes());
                    op.inputs[4][72..80].copy_from_slice(&1u64.to_le_bytes());
                    op.inputs[4][80..112].fill(1);
                    shared::startup_abi::StartupDataView::parse(&op.inputs[4]).unwrap();
                }
                5 => { // Valid typed provisioning is still forbidden for an ordinary target.
                    op.inputs[4] = startup.clone();
                    op.inputs[4][40..56].copy_from_slice(&selection.entry_contract().bytes());
                    shared::startup_abi::StartupDataView::parse(&op.inputs[4]).unwrap();
                }
                6 => { // Canonical display data is not part of this explicit argument channel.
                    op.inputs[4].push(b'x');
                    op.inputs[4][16..20].copy_from_slice(&129u32.to_le_bytes());
                    op.inputs[4][112..116].copy_from_slice(&128u32.to_le_bytes());
                    op.inputs[4][116..120].copy_from_slice(&1u32.to_le_bytes());
                    shared::startup_abi::StartupDataView::parse(&op.inputs[4]).unwrap();
                }
                _ => unreachable!(),
            }
            if fault >= 2 {
                op.header.startup_bytes = op.inputs[4].len() as u64;
                op.header.startup_digest = shared::package_manifest::object_hash(&op.inputs[4]);
            }
            let retained = op.inputs[4].clone();
            let pointer = op.inputs[4].as_ptr();
            op.checked = false;
            assert!(op.check_inputs(stack_approval(&startup), selection).is_err());
            assert!(!op.checked);
            op.checked = true; // A stale local marker cannot bypass the independent prepare check.
            let expected = stack_sources(&op, &startup, selection);
            let reads = core::cell::Cell::new(0);
            assert!(unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
                stack_reply(), shared::kernel_abi::AbsoluteDeadline::new(80, 7),
                &mut |call| serve_stack_source(call, &expected, shared::kernel_abi::AbsoluteDeadline::new(80, 7), false, &reads),
                |_, _| panic!("invalid StartupData must precede Begin"),
            ) }.is_err());
            assert!(!op.begin_attempted && op.checked_layout.is_none());
            assert_eq!(op.creator_phase, Some(Phase::Reserved));
            assert_eq!(op.sources, sources);
            assert_eq!(op.inputs[4], retained);
            assert_eq!(op.inputs[4].as_ptr(), pointer);
            op.cancel_requested = true;
            assert_eq!(op.recovery_control(true, stack_reply()).unwrap().action, Action::Cancel);
        }
    }

    #[test]
    fn multipage_startup_uses_one_mapping_and_one_staging_page_with_full_zero_tail_hash() {
        let full = alloc::string::String::from_utf8(alloc::vec![b'a'; 4096]).unwrap();
        let cross = alloc::string::String::from_utf8(alloc::vec![b'b'; 4088]).unwrap();
        for bytes in [128usize, 4224, 65_535, 65_536] {
            let (mut op, startup, selection) = stack_fixture();
            let tail = alloc::string::String::from_utf8(alloc::vec![b'c'; bytes.saturating_sub(256 + 15 * 4096)]).unwrap();
            let arguments = match bytes {
                128 => Vec::new(),
                4224 => alloc::vec![cross.as_str()],
                _ => { let mut args = alloc::vec![full.as_str(); 15]; args.push(tail.as_str()); args },
            };
            let mut data = alloc::vec![0; bytes];
            assert_eq!(shared::startup_abi::encode_no_environment_arguments(selection.entry_contract(), &arguments, &mut data).unwrap(), bytes);
            op.header.startup_bytes = bytes as u64;
            op.header.startup_digest = shared::package_manifest::object_hash(&data);
            op.inputs[4] = data.clone();
            op.checked = false;
            op.check_inputs(stack_approval(&startup), selection).unwrap();
            let pointer = op.inputs[4].as_ptr();
            let expected = stack_sources(&op, &startup, selection);
            let reads = core::cell::Cell::new(0);
            let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
            unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
                stack_reply(), deadline,
                &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
                |_, attempted| { *attempted = true; Ok(Observation { creator_key: 21,
                    phase: Phase::Building, address_space: Some(stack_as(31)) }) },
            ) }.unwrap();
            assert_eq!(op.inputs[4].as_ptr(), pointer);
            let layout = op.checked_layout.as_mut().unwrap();
            let pages = bytes.div_ceil(4096);
            assert_eq!(layout.startup_pages(), pages as u64);
            assert_eq!(layout.startup_region.unwrap().size(), pages as u64 * 4096);
            assert_eq!(layout.windows.len(), 8, "one StartupData slot is separate from the image windows");
            let mut padded = data.clone();
            padded.resize(pages * 4096, 0);
            assert_eq!(layout.startup_hash, Some(shared::package_manifest::object_hash(&padded)));
            let staging = layout.staging.as_ptr();
            for page in 0..pages {
                layout.stage_startup_page(&op.inputs[4], page as u64).unwrap();
                assert_eq!(&layout.staging[..], &padded[page * 4096..(page + 1) * 4096]);
                assert_eq!(layout.staging.as_ptr(), staging);
                assert_eq!(layout.staging.len(), 4096);
            }
            assert!(layout.stage_startup_page(&op.inputs[4], pages as u64).is_err());
            assert!(layout.stage_startup_page(&op.inputs[4][..bytes - 1], 0).is_err());
        }
    }

    #[test]
    #[ignore = "requires a low-address LP64 Host allocator; run the auxiliary non-PIE single-arena profile"]
    fn complete_creator_delivers_all_startup_pages_and_exact_seal_length_with_one_staging_page() {
        extern crate std;
        use runtime_native::trap::{KernelCallError, KernelCallSuccess};
        use shared::kernel_abi::{decode_request, DecodedKernelRequest, KernelStatus};
        use shared::memory_control_ordinary::{MemoryControlOrdinaryDescriptor as Descriptor,
            MemoryControlOrdinaryWindowKind as Kind};
        for bytes in [128usize, 4224, 65_536] {
            let (mut op, startup, selection) = stack_fixture();
            let full = alloc::string::String::from_utf8(alloc::vec![b'a'; 4096]).unwrap();
            let tail_bytes = if bytes == 4224 { 4088 } else { 3840 };
            let tail = alloc::string::String::from_utf8(alloc::vec![b'b'; tail_bytes]).unwrap();
            let mut arguments = if bytes == 65_536 { alloc::vec![full.as_str(); 15] } else { Vec::new() };
            if bytes != 128 { arguments.push(&tail); }
            let mut data = alloc::vec![0; bytes];
            shared::startup_abi::encode_no_environment_arguments(selection.entry_contract(), &arguments, &mut data).unwrap();
            op.inputs[4] = data.clone();
            op.header.startup_bytes = bytes as u64;
            op.header.startup_digest = shared::package_manifest::object_hash(&data);
            op.checked = false;
            op.check_inputs(stack_approval(&startup), selection).unwrap();
            let input_pointer = op.inputs[4].as_ptr();
            let expected = stack_sources(&op, &startup, selection);
            let reads = core::cell::Cell::new(0);
            let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
            unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection, stack_reply(), deadline,
                &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
                |_, attempted| { *attempted = true; Ok(Observation { creator_key: 21,
                    phase: Phase::Building, address_space: Some(stack_as(31)) }) },
            ) }.unwrap();
            let layout = op.checked_layout.as_ref().unwrap();
            let startup_slot = layout.windows.len() as u64;
            let staging_pointer = layout.staging.as_ptr() as u64;
            assert!(staging_pointer.checked_add(4096)
                .is_some_and(|end| end <= shared::boot_policy::SV39_USER_HALF_END),
                "this fixture requires genuine Host staging in the original Sv39 user range");
            let startup_base = layout.startup_region.unwrap().start();
            let stack_base = op.initial_stack.unwrap().region.start();
            let pages = bytes.div_ceil(4096) as u64;
            let mut padded = data.clone();
            padded.resize(pages as usize * 4096, 0);
            let expected_hash = shared::package_manifest::object_hash(&padded);
            let mut windows = [None; 16];
            let mut snapshot = None;
            let mut snapshot_generation = 1;
            let mut filled = Vec::new();
            let mut prepared = Vec::new();
            let mut startup_seals = 0;
            let mut layout_seals = 0;
            let mut would_block_fill = None;
            let mut last_action = None;
            let mut retried = false;
            let returned_as = RawHandle::new(301, 7, HandleType::AddressSpace).unwrap();
            let completed = unsafe { op.complete_checked_layout_with(stack_approval(&startup), selection, deadline,
                &mut |call| {
                    let DecodedKernelRequest::CapInvoke(request) = decode_request(call.call() as u64, call.words()).unwrap()
                        else { panic!("only the original synchronous creator SDK calls are expected") };
                    let words = if request.target == shared::system_boot::mm_process_self_handle() {
                        assert!(snapshot.is_none());
                        assert_eq!(request.control.operation(), shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                        assert_eq!(request.inline_words[1], 120);
                        let bytes = core::slice::from_raw_parts(request.inline_words[0] as *const u8, 120);
                        let words: [u64; 15] = core::array::from_fn(|i| u64::from_le_bytes(bytes[8 * i..8 * i + 8].try_into().unwrap()));
                        let handle = RawHandle::new(77, snapshot_generation, HandleType::Buffer).unwrap();
                        snapshot_generation += 1;
                        snapshot = Some((handle, words));
                        [handle.raw(), 120, 0]
                    } else if request.control.operation().0 == 0xffff_ff00 {
                        assert_eq!(request.target, snapshot.take().unwrap().0);
                        [0; 3]
                    } else {
                        assert_eq!(request.target, shared::system_boot::mm_memory_control_handle());
                        assert_eq!(request.control.operation().0, 9);
                        assert_eq!(request.descriptor, snapshot.unwrap().0);
                        let words = snapshot.unwrap().1;
                        let descriptor = Descriptor::from_words(&words).unwrap();
                        last_action = Some(descriptor);
                        assert_eq!(descriptor.creator_key(), 21);
                        match descriptor {
                            Descriptor::Window(window) => {
                                let slot = window.slot as usize;
                                assert!(windows[slot].is_none());
                                windows[slot] = Some(window);
                                if window.slot == startup_slot {
                                    assert_eq!((window.kind, window.base, window.pages), (Kind::OutputRO, 0, pages));
                                    assert_eq!(window.hash, core::array::from_fn(|i| u64::from_le_bytes(expected_hash[8 * i..8 * i + 8].try_into().unwrap())));
                                }
                                [500 + window.slot, 42, window.pages]
                            }
                            Descriptor::Fill(fill) => {
                                assert!(fill.page_index < windows[fill.slot as usize].unwrap().pages);
                                if fill.staging_va != 0 { assert_eq!((fill.staging_va, fill.bytes), (staging_pointer, 4096)); }
                                if fill.slot == startup_slot {
                                    let page = core::slice::from_raw_parts(fill.staging_va as *const u8, fill.bytes as usize);
                                    assert_eq!(page, &padded[fill.page_index as usize * 4096..(fill.page_index as usize + 1) * 4096]);
                                    if fill.page_index == pages - 1 && !retried {
                                        if let Some(previous) = would_block_fill { assert_eq!(words, previous); retried = true; }
                                        else { would_block_fill = Some(words); return Err(KernelCallError::Kernel(KernelStatus::WouldBlock)); }
                                    }
                                    filled.push(fill.page_index);
                                }
                                [21, fill.slot, fill.page_index]
                            }
                            Descriptor::SealOutput(seal) => {
                                if seal.slot == startup_slot {
                                    assert_eq!(filled, (0..pages).collect::<Vec<_>>());
                                    startup_seals += 1;
                                }
                                [21, seal.slot, 0]
                            }
                            Descriptor::PrepareLayout(layout) => {
                                assert_eq!(layout.bases[startup_slot as usize], startup_base);
                                assert_eq!(layout.bases[startup_slot as usize + 1], stack_base);
                                [21, startup_slot + 2, 0]
                            }
                            Descriptor::PreparePage(page) => {
                                if page.slot == startup_slot { prepared.push(page.page_index); }
                                [21, page.slot, page.page_index]
                            }
                            Descriptor::SealLayout(seal) => {
                                assert_eq!((seal.startup_slot, seal.startup_offset, seal.startup_bytes), (startup_slot, 0, bytes as u32));
                                assert_eq!(prepared, (0..pages).collect::<Vec<_>>());
                                assert_eq!(startup_seals, 1);
                                layout_seals += 1;
                                [returned_as.raw(), seal.seal_generation, 42]
                            }
                            Descriptor::Selectors(_) => panic!("Begin is already retained"),
                        }
                    };
                    Ok(KernelCallSuccess { words })
                },
            ) };
            assert!(completed.is_ok(), "bytes={bytes}, Host staging={staging_pointer:#x}, last action={last_action:?}, result={completed:?}");
            let metadata = completed.unwrap();
            assert!(snapshot.is_none() && retried);
            assert_eq!(layout_seals, 1);
            assert_eq!(windows.iter().flatten().count(), startup_slot as usize + 2);
            assert_eq!(op.inputs[4].as_ptr(), input_pointer);
            assert_eq!(op.checked_layout.as_ref().unwrap().staging.as_ptr() as u64, staging_pointer);
            assert_eq!(op.prepared_result(), Some((returned_as, metadata)));
            assert_eq!(metadata.address_space, stack_as(31));
            assert_eq!(metadata.start_words.len(), 11);
            assert_eq!(metadata.start_words[..3], [op.header.package_instance, op.launch, op.header.assembly_revision]);
            assert_eq!(metadata.start_words[6], 500 + startup_slot + 1);
            assert_eq!(metadata.start_words[7], INITIAL_STACK_PAGES * 4096 - 16);
            assert_eq!(&metadata.start_words[8..], &[0; 3]);
            assert_eq!(unsafe { op.complete_checked_layout_with(stack_approval(&startup), selection, deadline,
                &mut |_| panic!("exact Prepared replay performs no second creator action")) }.unwrap(), metadata);
            std::println!("MM complete Host fixture: canonical_bytes={bytes}, startup_pages={pages}, staging_va={staging_pointer:#x}, startup_slot={startup_slot}, filled={filled:?}, prepared={prepared:?}, startup_seals={startup_seals}, layout_seals={layout_seals}, exact_would_block_fill_retry={retried}, start_words={}", metadata.start_words.len());
        }
    }

    #[test]
    fn rejected_target_or_last_source_byte_never_begins_or_plans() {
        for corrupt_source in [false, true] {
            let (mut op, startup, selection) = stack_fixture();
            let expected = stack_sources(&op, &startup, selection);
            let reads = core::cell::Cell::new(0);
            if !corrupt_source { op.header.target[0] ^= 1; }
            let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
            let result = unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
                stack_reply(), deadline,
                &mut |call| serve_stack_source(call, &expected, deadline, corrupt_source, &reads),
                |_, _| panic!("all actual Source bytes must pass first"),
            ) };
            assert!(result.is_err());
            assert_eq!(reads.get(), if corrupt_source { expected.len() } else { 0 });
            assert!(!op.begin_attempted);
            assert!(!op.stack_attempted);
            assert!(op.initial_stack.is_none());
            assert_eq!(op.creator_phase, Some(Phase::Reserved));
            assert_eq!(op.sources.len(), expected.len());
        }
    }
    #[test]
    fn unknown_begin_retains_same_key_sources_and_cancel_intent_without_second_begin() {
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let reads = core::cell::Cell::new(0);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        let result = unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |_, attempted| { *attempted = true; Err(runtime_native::trap::KernelCallError::NonCanonicalSuccess) },
        ) };
        assert!(result.is_err());
        assert!(op.begin_attempted && op.cancel_requested);
        assert!(op.initial_stack.is_none());
        assert_eq!(op.creator_key, 21);
        assert_eq!(op.sources.len(), expected.len());
        assert_eq!(op.recovery_control(true, stack_reply()).unwrap().action, Action::Cancel);
        assert!(unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline, &mut |_| panic!("no repeated reads"),
            |_, _| panic!("no repeated Begin"),
        ) }.is_err());
    }
    #[test]
    fn stack_domain_binds_actual_as_and_deadline_never_extends_launch() {
        let mut bindings = Vec::new();
        for actual_as in [stack_as(31), stack_as(32)] {
            let (mut op, startup, selection) = stack_fixture();
            let expected = stack_sources(&op, &startup, selection);
            let reads = core::cell::Cell::new(0);
            assert_eq!(op.initial_stack_deadline(shared::kernel_abi::AbsoluteDeadline::new(200, 7)).unwrap(), op.header.outer_end);
            assert!(op.initial_stack_deadline(shared::kernel_abi::AbsoluteDeadline::new(80, 8)).is_err());
            let deadline = op.header.outer_end;
            unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
                stack_reply(), deadline,
                &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
                |_, attempted| { *attempted = true; Ok(Observation { creator_key: 21,
                    phase: Phase::Building, address_space: Some(actual_as) }) },
            ) }.unwrap();
            bindings.push(op.initial_stack.unwrap().entropy_binding);
        }
        assert_ne!(bindings[0], bindings[1]);
    }

    fn assert_signed_fixture_image_windows(layout: &CheckedImageLayout) {
        use super::checked_layout::ImageKind::{PrivateImage, SealedOutput, ZeroedPrivate};
        // Independent geometry from the public consumer/provider ELF program headers:
        // consumer LOADs cover R pages 0, RX pages 1-5, GNU_RELRO page 6, initialized
        // RW page 7, and zero-only RW pages 8-9. Provider LOAD/RELRO covers R page 0,
        // RX page 1, and its final read-only RELRO page 2.
        let actual: Vec<_> = layout.windows.iter().map(|window|
            (window.member, window.offset, window.bytes, window.flags, window.kind)).collect();
        assert_eq!(actual, alloc::vec![
            (0, 0, 4096, 4, SealedOutput),
            (0, 4096, 20480, 5, SealedOutput),
            (0, 24576, 4096, 4, SealedOutput),
            (0, 28672, 4096, 6, PrivateImage),
            (0, 32768, 8192, 6, ZeroedPrivate),
            (1, 0, 4096, 4, SealedOutput),
            (1, 4096, 4096, 5, SealedOutput),
            (1, 8192, 4096, 4, SealedOutput),
        ]);
        assert_eq!(layout.bases.len(), 2);
    }

    #[test]
    fn image_mapping_capacity_reserves_independent_startup_and_stack_slots() {
        use super::checked_layout::{CheckedImageLayout, ImageKind, ImageWindow};
        let mut layout = CheckedImageLayout {
            projection: Vec::new(),
            bulk_windows: [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
            memory_profile: None, checked_source: shared::caller_source::CallerSource::new([1; 32], 0).unwrap(),
            windows: Vec::new(),
            bases: Vec::new(),
            startup_bytes: shared::startup_abi::STARTUP_DATA_HEADER_BYTES,
            startup_data:Vec::new(),environment:None,
            startup_region: None,
            startup_hash: None,
            staging: Vec::new(),
            placed: false,
            memory_limits: shared::resource_policy::MemoryPageLimits {
                virtual_pages: 1024, preserve_pages: 1024, resident_pages: 1024,
            },
            initial_regions: [None; 16],
        };
        for member in 0..14 {
            layout.push(ImageWindow {
                member,
                offset: 0,
                bytes: layout_core::PAGE_SIZE,
                flags: 4,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary,
                kind: ImageKind::PrivateImage,
                output_hash: None,
            }).unwrap();
        }
        assert_eq!(layout.windows.len(), 14);
        assert_eq!(layout.push(ImageWindow {
            member: 14,
            offset: 0,
            bytes: layout_core::PAGE_SIZE,
            flags: 4,
            security_class: shared::memory_security::MemorySecurityClass::Ordinary,
            kind: ImageKind::PrivateImage,
            output_hash: None,
        }), Err(crate::mm_ordinary_input::Error::Capacity));
    }

    #[test]
    fn checked_layout_completion_keeps_runtime_instance_names_distinct_from_graph_indices() {
        use runtime_native::trap::{KernelCallError, TrapCall};
        use shared::kernel_abi::{decode_request, DecodedKernelRequest, KernelStatus};

        let (mut op, startup, selection) = stack_fixture();
        let checked = crate::mm_ordinary_input::check(
            stack_approval(&startup), selection,
            shared::native_action::NativeTargetReference::parse(&op.header.target).unwrap(),
            &op.inputs[0], &op.inputs[1], &op.inputs[2], &op.inputs[3],
        ).unwrap();
        assert_ne!(u64::from(checked.instance()), op.header.package_instance);
        drop(checked);
        let expected = stack_sources(&op, &startup, selection);
        let reads = core::cell::Cell::new(0);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        unsafe { op.prepare_checked_layout_with(
            stack_approval(&startup), selection, stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |_, attempted| {
                *attempted = true;
                Ok(Observation { creator_key: 21, phase: Phase::Building,
                    address_space: Some(stack_as(31)) })
            },
        ) }.unwrap();
        let mut snapshots = 0;
        let refusal = KernelCallError::Kernel(KernelStatus::ResourceExhausted);
        let result = unsafe { op.complete_checked_layout_with(
            stack_approval(&startup), selection, deadline, &mut |call: TrapCall| {
                let DecodedKernelRequest::CapInvoke(request) =
                    decode_request(call.call() as u64, call.words()).unwrap()
                    else { panic!("expected the first creator Window Snapshot") };
                assert_eq!(request.target, shared::system_boot::mm_process_self_handle());
                assert_eq!(request.control.operation(),
                    shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                assert_eq!(request.inline_words[1], 120);
                let bytes = core::slice::from_raw_parts(
                    request.inline_words[0] as *const u8, 120);
                assert_eq!(u64::from_le_bytes(bytes[..8].try_into().unwrap()),
                    shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_WINDOW_ACTION);
                assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 21);
                snapshots += 1;
                Err(refusal)
            },
        ) };
        assert_eq!(snapshots, 1, "a Runtime name must not be compared with a graph index");
        assert_eq!(result, Err(crate::mm_ordinary_input::Error::Kernel(refusal)));
        assert!(op.cancel_requested, "the actual Snapshot refusal retains original cancellation");
    }

    #[test]
    fn transferred_publication_releases_inputs_after_the_exact_receipt() {
        let mut registry = registry();
        let index = registry.ordinary_header(super::super::tests::driver_caller(), request(1), 17, header()).unwrap();
        let mut op = registry.take_ordinary(index).unwrap();
        let address_space = RawHandle::new(8, 1, HandleType::AddressSpace).unwrap();
        let source = RawHandle::new(100, 1, HandleType::Source).unwrap();
        op.take_received_source(source).unwrap();
        op.expected_sources = 1;
        // Start at the successful creator preparation receipt; Source closure remains separate.
        op.creator_key = 21;
        op.creator_phase = Some(Phase::Building);
        op.prepared_address_space = Some(address_space);
        op.prepared_metadata = Some(shared::memory_service::MmOrdinaryPreparedMetadata {
            creator_key: 21, address_space: stack_as(31), seal_generation: 21,
            layout_generation: 42, start_words: [0; 11],
        });
        let input_capacities = op.inputs.each_ref().map(Vec::capacity);
        assert!(input_capacities.iter().all(|&capacity| capacity != 0));
        assert_eq!(op.record_prepared_publication(22, address_space), Err(MmRuntimeLayoutError::StaleRequest));
        assert_eq!(op.inputs.each_ref().map(Vec::capacity), input_capacities);
        assert!(op.prepared_result().is_some());
        op.record_prepared_publication(21, address_space).unwrap();
        assert_eq!(op.inputs.each_ref().map(Vec::capacity), [0; 5]);
        assert_eq!(op.sources, [source]);
        assert_eq!(op.header, header());
        assert_eq!(op.creator_key, 21);
        assert_eq!(op.state(), MmOrdinaryState::Transferred);
        registry.restore_ordinary(index, op);
    }

    #[test]
    fn transferred_checked_layout_binds_ordinary_device_request_to_the_original_target() {
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let reads = core::cell::Cell::new(0);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |_, attempted| {
                *attempted = true;
                Ok(Observation { creator_key: 21, phase: Phase::Building,
                    address_space: Some(stack_as(31)) })
            },
        ) }.unwrap();
        // This test starts at the successful creator preparation receipt. Actual physical
        // creation and the AS Move remain the kernel composite's independently tested work.
        let address_space = RawHandle::new(8, 1, HandleType::AddressSpace).unwrap();
        op.prepared_address_space = Some(address_space);
        op.prepared_metadata = Some(shared::memory_service::MmOrdinaryPreparedMetadata {
            creator_key: 21, address_space: stack_as(31), seal_generation: 21,
            layout_generation: 42, start_words: [0; 11],
        });
        let mut r = registry();
        let index = r.ordinary_header(super::super::tests::driver_caller(), request(1), 17, op.header).unwrap();
        let _ = r.take_ordinary(index).unwrap();
        // This older source fixture selects eight pages while the modeled creator image
        // needs twenty. Keep that refusal, then model an admitted 64-page target for this
        // service-boundary test; production takes this ceiling only from CheckedInputs.
        assert_eq!(r.prepare_ordinary_runtime_layout(&op), Err(MmRuntimeLayoutError::CapacityExceeded));
        op.checked_layout.as_mut().unwrap().memory_limits = MemoryPageLimits {
            virtual_pages: 64, preserve_pages: 64, resident_pages: 64,
        };
        r.prepare_ordinary_runtime_layout(&op).unwrap();
        r.prepare_ordinary_runtime_layout(&op).unwrap();
        let caller = ReceivedCallerIdentity {
            process_slot: 20, process_generation: 1,
            subject_kind: ReceivedSubjectKind::System, issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: op.requester.workspace_generation,
            subject_primary: op.header.assembly_revision, subject_role: op.header.package_instance,
            workspace_id: op.requester.workspace, package_instance_id: op.header.package_instance,
            issuer_revision: op.header.assembly_revision,
        };
        assert_eq!(r.resolve_requester(caller), Err(MmRuntimeLayoutError::UnauthorizedCaller));
        op.record_prepared_publication(21, address_space).unwrap();
        r.restore_ordinary(index, op);
        let (layout_index, requester) = r.resolve_requester(caller).unwrap();
        assert_eq!(requester.process(), BootMemoryImportIdentity { slot: 20, generation: 1 });
        assert_eq!(r.layouts[layout_index].as_ref().unwrap().root_index, None);
        assert_eq!(r.layouts[layout_index].as_ref().unwrap().address_space,
            BootMemoryImportIdentity { slot: 31, generation: 3 });
        let spec = MmDeviceLayoutSpec::new(1, 12, true).unwrap();
        let MmRuntimeLayoutReserveDecision::Project(prepared) = r.prepare_degraded_device_layout_reservation(caller, request(1), spec).unwrap()
            else { panic!("a fresh ordinary request needs the original projection") };
        let record = r.commit_device_layout_projection(prepared);
        assert_eq!(record.address_space(), BootMemoryImportIdentity { slot: 31, generation: 3 });
        for initial in r.layouts[layout_index].as_ref().unwrap().regions() {
            assert!(initial == record.region() || !initial.overlaps_with(&record.region()));
        }
        assert_eq!(r.prepare_degraded_device_layout_reservation(caller, request(1), spec).unwrap(),
            MmRuntimeLayoutReserveDecision::Ready(record));
        assert_eq!(r.resolve_requester(ReceivedCallerIdentity { process_generation: 2, ..caller }),
            Err(MmRuntimeLayoutError::UnauthorizedCaller));
        assert_eq!(r.resolve_requester(ReceivedCallerIdentity { workspace_generation: caller.workspace_generation + 1, ..caller }),
            Err(MmRuntimeLayoutError::UnauthorizedCaller));
    }

    #[test]
    fn complete_checked_layout_retains_full_projection_relro_windows_and_disjoint_member_stack_placement() {
        use super::checked_layout::ImageKind;
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let reads = core::cell::Cell::new(0);
        let begins = core::cell::Cell::new(0);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |control, attempted| {
                assert_eq!(reads.get(), expected.len());
                assert_eq!(control.creator_key, 21);
                assert_eq!(control.action, Action::Begin);
                assert!(!*attempted);
                begins.set(begins.get() + 1);
                *attempted = true;
                Ok(Observation { creator_key: 21, phase: Phase::Building,
                    address_space: Some(stack_as(31)) })
            },
        ) }.unwrap();
        assert_eq!(begins.get(), 1);
        let retained = op.checked_layout.as_ref().unwrap();
        assert!(retained.placed);
        assert_signed_fixture_image_windows(retained);
        let stack = op.initial_stack.unwrap();
        assert_eq!(stack.address_space, stack_as(31));
        let (startup_region, startup_header, startup_hash, startup_as) =
            op.initial_startup_metadata().unwrap();
        assert_eq!(startup_as, stack.address_space);
        assert_eq!(startup_region.kind(), RegionKind::PrivateData);
        assert_eq!(startup_region.size(), layout_core::PAGE_SIZE);
        assert_eq!(startup_header, op.inputs[4]);
        assert_eq!(startup_header.len(), retained.startup_bytes);
        let mut startup_page = [0u8; 4096];
        startup_page[..startup_header.len()].copy_from_slice(&startup_header);
        let mut startup_hasher = blake3::Hasher::new();
        startup_hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        startup_hasher.update(&4096u64.to_le_bytes());
        startup_hasher.update(&startup_page);
        assert_eq!(startup_hash, *startup_hasher.finalize().as_bytes());
        assert_ne!(startup_region.start(), stack.region.start());
        crate::mm_ordinary_input::with_checked_plan(
            stack_approval(&startup), selection,
            shared::native_action::NativeTargetReference::parse(&op.header.target).unwrap(),
            &op.inputs[0], &op.inputs[1], &op.inputs[2], &op.inputs[3],
            |plan, checked| {
                assert_eq!(plan.members().len(), 2);
                let startup = checked.check_startup_data(&op.inputs[4]).unwrap();
                assert_eq!(startup.header().entry_contract, selection.entry_contract());
                assert_eq!(startup.header().environment,
                    shared::startup_abi::StartupEnvironment::NoEnvironment);
                assert_eq!(retained.projection, checked.projection());
                plan.check_projection(&retained.projection).unwrap();
                let placement = plan.place(&retained.bases).unwrap();
                let mut relro_pages = 0;
                let mut sealed_relocations = 0;
                let mut private_relocations = 0;
                let mut emitted_pages = 0;
                for (index, member) in plan.members().iter().enumerate() {
                    let recipe = member.recipe();
                    let base = retained.bases[index];
                    let end = base.checked_add(recipe.image_bytes()).unwrap();
                    assert!(base >= layout_core::PAGE_SIZE);
                    assert!(end <= shared::boot_policy::SV39_USER_HALF_END);
                    assert!(end <= stack.region.guard_start() || stack.region.guard_end() <= base);
                    // Whole-member materialization is the independent oracle for the new
                    // page emitter, including partial file pages, zero tails and relocations.
                    let mut output = alloc::vec![0xA5; recipe.image_bytes() as usize];
                    assert_eq!(placement.materialize(index as u16, &mut output).unwrap(), output.len());
                    for segment in recipe.segments() {
                        assert_eq!(base % segment.alignment, 0);
                        let first = segment.address / 4096 * 4096;
                        let stop = (segment.address + segment.memory_bytes + 4095) / 4096 * 4096;
                        for page in (first..stop).step_by(4096) {
                            let covering: Vec<_> = retained.windows.iter().filter(|window|
                                window.member as usize == index && window.offset <= page
                                    && page < window.offset + window.bytes).collect();
                            assert_eq!(covering.len(), 1, "every checked LOAD page occurs once");
                            assert_eq!(covering[0].flags, recipe.final_page_flags(page).unwrap());
                            let mut emitted = [0xA5; 4096];
                            placement.materialize_page(index as u16, page, &mut emitted).unwrap();
                            assert_eq!(&emitted[..], &output[page as usize..page as usize + 4096],
                                "member {index}, LOAD page {page:#x}");
                            emitted_pages += 1;
                            let (start, end) = recipe.relro_pages();
                            if start <= page && page < end {
                                relro_pages += 1;
                                assert_eq!(covering[0].flags, 4);
                                assert_eq!(covering[0].kind, ImageKind::SealedOutput);
                            }
                        }
                    }
                    for (other, &other_base) in plan.members()[..index].iter().zip(&retained.bases) {
                        assert!(end <= other_base || other_base + other.recipe().image_bytes() <= base);
                    }
                    for window in retained.windows.iter().filter(|window| window.member as usize == index) {
                        if window.kind == ImageKind::SealedOutput {
                            let start = window.offset as usize;
                            let mut hash = blake3::Hasher::new();
                            hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
                            hash.update(&window.bytes.to_le_bytes());
                            hash.update(&output[start..start + window.bytes as usize]);
                            assert_eq!(window.output_hash, Some(*hash.finalize().as_bytes()),
                                "member {index}, sealed output {:#x}", window.offset);
                        } else {
                            assert_eq!(window.output_hash, None, "private windows do not carry output-object hashes");
                        }
                    }
                    // This signed fixture has no interior whole-page LOAD gap. Its byte
                    // gaps within LOAD page envelopes are covered by the oracle above.
                    for (name, ordinal, offset, bytes) in [
                        ("bad member", plan.members().len() as u16, 0, 4096),
                        ("unaligned", index as u16, 1, 4096),
                        ("member end", index as u16, recipe.image_bytes(), 4096),
                        ("past member", index as u16, recipe.image_bytes() + 4096, 4096),
                        ("overflow", index as u16, u64::MAX - 4095, 4096),
                        ("short output", index as u16, 0, 4095),
                    ] {
                        let mut rejected = alloc::vec![0xA5; bytes];
                        assert!(placement.materialize_page(ordinal, offset, &mut rejected).is_err(), "{name}");
                        assert!(rejected.iter().all(|byte| *byte == 0xA5), "{name} touched output");
                    }
                    for relocation in member.relocations() {
                        let start = relocation.offset as usize;
                        assert_eq!(u64::from_le_bytes(output[start..start + 8].try_into().unwrap()),
                            retained.bases[relocation.target_member as usize] + relocation.value);
                        let window = retained.windows.iter().find(|window|
                            window.member as usize == index && window.offset <= relocation.offset
                                && relocation.offset + 8 <= window.offset + window.bytes).unwrap();
                        match window.kind {
                            ImageKind::SealedOutput => sealed_relocations += 1,
                            ImageKind::PrivateImage => private_relocations += 1,
                            ImageKind::ZeroedPrivate => panic!("relocation requires initialized output"),
                        }
                    }
                }
                assert_eq!(emitted_pages, 13); // Consumer 10 LOAD pages plus provider 3.
                assert_eq!(relro_pages, 2);
                assert!(sealed_relocations > 0 && private_relocations > 0);
                Ok(())
            },
        ).unwrap();
    }

    #[test]
    fn unknown_begin_preserves_exact_full_layout_projection_and_unplaced_metadata_without_rebegin() {
        let (mut op, startup, selection) = stack_fixture();
        let expected = stack_sources(&op, &startup, selection);
        let checked = crate::mm_ordinary_input::check(
            stack_approval(&startup), selection,
            shared::native_action::NativeTargetReference::parse(&op.header.target).unwrap(),
            &op.inputs[0], &op.inputs[1], &op.inputs[2], &op.inputs[3],
        ).unwrap();
        let expected_projection = checked.projection().to_vec();
        drop(checked);
        let reads = core::cell::Cell::new(0);
        let begins = core::cell::Cell::new(0);
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(80, 7);
        let result = unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline,
            &mut |call| serve_stack_source(call, &expected, deadline, false, &reads),
            |control, attempted| {
                assert_eq!(reads.get(), expected.len());
                assert_eq!(control.creator_key, 21);
                assert_eq!(control.action, Action::Begin);
                begins.set(begins.get() + 1);
                *attempted = true;
                Err(runtime_native::trap::KernelCallError::NonCanonicalSuccess)
            },
        ) };
        assert!(matches!(result, Err(crate::mm_ordinary_input::Error::Kernel(
            runtime_native::trap::KernelCallError::NonCanonicalSuccess))));
        let layout = op.checked_layout.as_ref().unwrap();
        assert_eq!(layout.projection, expected_projection);
        assert_signed_fixture_image_windows(layout);
        assert!(!layout.placed);
        assert!(layout.windows.iter().all(|window| window.output_hash.is_none()));
        assert_eq!(layout.bases, [0, 0]);
        let pointers = (layout.projection.as_ptr(), layout.windows.as_ptr(), layout.bases.as_ptr());
        assert!(op.begin_attempted && op.cancel_requested);
        assert_eq!(op.creator_key, 21);
        assert_eq!(op.creator_phase, Some(Phase::Reserved));
        assert!(op.address_space.is_none() && op.initial_stack.is_none());
        assert_eq!(op.sources, expected.iter().map(|(handle, _, _)| *handle).collect::<Vec<_>>());
        assert_eq!(op.recovery_control(true, stack_reply()).unwrap().action, Action::Cancel);
        assert!(unsafe { op.prepare_checked_layout_with(stack_approval(&startup), selection,
            stack_reply(), deadline, &mut |_| panic!("unknown Begin must not reread Sources"),
            |_, _| panic!("unknown Begin must not allocate another AS"),
        ) }.is_err());
        let layout = op.checked_layout.as_ref().unwrap();
        assert_eq!((layout.projection.as_ptr(), layout.windows.as_ptr(), layout.bases.as_ptr()), pointers);
        assert_eq!(layout.projection, expected_projection);
        assert_signed_fixture_image_windows(layout);
        assert!(!layout.placed);
        assert!(layout.windows.iter().all(|window| window.output_hash.is_none()));
        assert_eq!(layout.bases, [0, 0]);
        assert_eq!(begins.get(), 1);
        assert_eq!(reads.get(), expected.len());
        assert_eq!(op.sources, expected.iter().map(|(handle, _, _)| *handle).collect::<Vec<_>>());
    }
}
