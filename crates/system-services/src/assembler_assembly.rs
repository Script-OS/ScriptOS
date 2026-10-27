//! The existing assembler's Native Assembly publication and original-operation recovery.
//! No launch/grant is produced. Package M1 retains every published closure and history;
//! each local source, Assembly record and journal object has its own permanent business Ref.

use crate::boot_invocation::{self, RawCallError as ReadError};
use crate::{
    assembler_blueprint, assembler_catalog::CollectedAssembly, assembly_operations,
    assembly_runtime,
};
use runtime_native::trap::{BootMonotonicInstant, KernelCallError, KernelCallSuccess, TrapCall};
use shared::{
    blueprint_selection::{self, ConfigurationRecord, SelectionRecord},
    boot_native_source::BootNativeSourceSelection,
    kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle},
    native_assembly::{self as assembly, NativeAssemblyRecord},
    native_assembly_operation::{self as journal, JournalRecord, Kind, Phase, RecordInput},
    raw_store::{raw_store_object_id, RAW_STORE_PAGE_BYTES},
    raw_store_service::{
        RawStoreEndpointRequest as Request, RawStoreServiceReply, RawStoreSessionObservation,
        RAW_STORE_SESSION_OBSERVATION_BYTES,
    },
    startup_abi::InitialBlueprintSelectionObjectId,
    system_boot::*,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Raw(ReadError),
    History(assembly_operations::Error<ReadError>),
    Source(assembly_runtime::Error<ReadError>),
    Memory(KernelCallError),
    Record(assembly::Error),
    Journal(journal::Error),
    Blueprint(assembler_blueprint::Error<ReadError>),
    Input,
    Capacity,
    HeadChanged,
}

/// Actual committed Head identity; never approval, launch authority or a runtime u64 name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersistedAssembly {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
}

/// Exact next-start Selection after its terminal journal Ref CAS, or a fully checked NoChange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedSelection {
    pub object_id: [u8; 32],
    pub configuration_object_id: [u8; 32],
    pub configuration_bytes: usize,
    pub payload_offset: usize,
    pub configuration_revision: u64,
    pub payload_digest: [u8; 32],
    /// The exact graph checked before the Selection journal commit.
    pub payload: alloc::vec::Vec<u8>,
}

const SOURCE: u8 = assembly::RETENTION_SOURCE;
const RECORD: u8 = assembly::RETENTION_RECORD;
const JOURNAL: u8 = assembly::RETENTION_JOURNAL;
const CONFIGURATION: u8 = assembly::RETENTION_CONFIGURATION;
const SELECTION: u8 = assembly::RETENTION_SELECTION;

// Expand at the call sites so the RawStore callback stays statically dispatched. A trait
// object here emits a runtime vtable relocation, which ordinary root ELFs cannot admit.
macro_rules! with_raw_bound {
    ($history_limit:expr, $window_ticks:expr, $bind_outer:expr, $execute:expr, |$call:ident| $inner:expr) => {{
        let history_limit = $history_limit;
        let window_ticks = $window_ticks;
        let bind_outer = $bind_outer;
        let execute = $execute;
        let mut remaining = history_limit
            .checked_mul(
                8 + 2 * shared::boot_native_source::MAX_SOURCE_BYTES.div_ceil(RAW_STORE_PAGE_BYTES),
            )
            .and_then(|n| n.checked_add(128))
            .ok_or(Error::Capacity)?;
        let handles = assembler_initial_handles();
        let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
        let end = boot_invocation::deadline(clock, window_ticks, execute)
            .map_err(|e| Error::Raw(ReadError::Kernel(e)))?;
        bind_outer(Some(end)).map_err(Error::Memory)?;
        let result = {
            let mut $call = |request: Request| {
                if remaining == 0 {
                    return Err(ReadError::Capacity);
                }
                let now = execute(
                    TrapCall::clock_now(clock)
                        .map_err(|s| ReadError::Kernel(KernelCallError::Kernel(s)))?,
                )
                .and_then(BootMonotonicInstant::from_call_success)
                .map_err(ReadError::Kernel)?;
                if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
                    return Err(ReadError::OuterDeadline(
                        if now.clock_epoch() != end.clock_epoch {
                            KernelStatus::ClockEpochMismatch
                        } else {
                            KernelStatus::DeadlineExceeded
                        },
                    ));
                }
                for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
                    if remaining == 0 {
                        return Err(ReadError::Capacity);
                    }
                    remaining -= 1;
                    let result = boot_invocation::raw_call_with_deadline(
                        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                        clock,
                        handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
                        end,
                        window_ticks,
                        request,
                        execute,
                    );
                    if result != Err(ReadError::StartRefused(KernelStatus::WouldBlock))
                        || attempt + 1 == C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS
                    {
                        return result;
                    }
                    execute(TrapCall::yield_now())
                        .and_then(KernelCallSuccess::expect_empty)
                        .map_err(ReadError::Kernel)?;
                    let now = execute(
                        TrapCall::clock_now(clock)
                            .map_err(|status| ReadError::Kernel(KernelCallError::Kernel(status)))?,
                    )
                    .and_then(BootMonotonicInstant::from_call_success)
                    .map_err(ReadError::Kernel)?;
                    if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
                        return Err(ReadError::OuterDeadline(if now.clock_epoch() != end.clock_epoch {
                            KernelStatus::ClockEpochMismatch
                        } else {
                            KernelStatus::DeadlineExceeded
                        }));
                    }
                }
                Err(ReadError::StartRefused(KernelStatus::WouldBlock))
            };
            $inner
        };
        // Clearing is local; unknown RawStore effects remain owned by recovery.
        bind_outer(None).map_err(Error::Memory)?;
        let result = result?;
        let now = execute(
            TrapCall::clock_now(clock)
                .map_err(|e| Error::Raw(ReadError::Kernel(KernelCallError::Kernel(e))))?,
        )
        .and_then(BootMonotonicInstant::from_call_success)
        .map_err(|e| Error::Raw(ReadError::Kernel(e)))?;
        if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
            return Err(Error::Raw(ReadError::OuterDeadline(
                if now.clock_epoch() != end.clock_epoch {
                    KernelStatus::ClockEpochMismatch
                } else {
                    KernelStatus::DeadlineExceeded
                },
            )));
        }
        Ok(result)
    }};
}

/// Independent original Native arena bound. Account for page-rounded scratch, the maximum
/// retained source/record and both history arrays. Allocator controls are original wired Pages;
/// small allocations can share a page, but this bound conservatively charges each separately.
pub fn history_limit(arena_pages: usize, scratch_bytes: usize) -> Result<usize, Error> {
    #[cfg(not(target_os = "scriptos"))]
    use mem::{MAX_PAGES, PAGE};
    #[cfg(target_os = "scriptos")]
    use runtime_native::heap::{MAX_PAGES, PAGE};
    if arena_pages == 0 || arena_pages > MAX_PAGES || scratch_bytes < assembly::MAX_BYTES {
        return Err(Error::Capacity);
    }
    let fixed = scratch_bytes
        .div_ceil(PAGE)
        .checked_add(shared::boot_native_source::MAX_SOURCE_BYTES.div_ceil(PAGE))
        .and_then(|n| n.checked_add(assembly::MAX_BYTES.div_ceil(PAGE)))
        .ok_or(Error::Capacity)?;
    history_limit_after_inputs(arena_pages, fixed)
}

/// Original arena admission after checker temporaries have been returned. `retained_pages`
/// comes from the actual NativeHeap after empty-run maintenance, including scratch and every
/// owned runtime association. Neither the persistent Head nor journal sets this budget.
pub fn history_limit_after_inputs(
    arena_pages: usize,
    retained_pages: usize,
) -> Result<usize, Error> {
    #[cfg(not(target_os = "scriptos"))]
    use mem::{MAX_PAGES, PAGE};
    #[cfg(target_os = "scriptos")]
    use runtime_native::heap::{MAX_PAGES, PAGE};
    if arena_pages == 0 || arena_pages > MAX_PAGES || retained_pages == 0 {
        return Err(Error::Capacity);
    }
    let available = arena_pages
        .checked_sub(retained_pages)
        .ok_or(Error::Capacity)?;
    let mut low = 0;
    let mut high = available * PAGE / (journal::BYTES + core::mem::size_of::<u64>());
    while low < high {
        let count = low + (high - low).div_ceil(2);
        let pages = (count * journal::BYTES).div_ceil(PAGE)
            + (count * core::mem::size_of::<u64>()).div_ceil(PAGE);
        if pages <= available {
            low = count;
        } else {
            high = count - 1;
        }
    }
    // A selection reserves its full Prepare + terminal pair before publication.
    let count = low & !1;
    if count < 2 {
        return Err(Error::Capacity);
    }
    Ok(count)
}

use assembly::retention_ref_key as retention_key;

/// Publish only the independently machine-selected source after the complete original
/// Package/graph consumer, final Clock check and successful MM outer-binding clear.
///
/// # Safety
/// Same sealed handles/domain-4 and exclusive Ordinary owner-window custody contract as
/// `assembler_raw::persist`. `candidate` and `scratch` are private and do not overlap that
/// window. The original sole allocator must honor `bind_outer`; no allocator borrow spans
/// this call. Errors enter pre-Ready failure/D90 without touching the raw window or replaying.
#[cfg(target_os = "scriptos")]
pub unsafe fn persist(
    expected_store: [u8; 32],
    selection: BootNativeSourceSelection,
    candidate: &CollectedAssembly,
    buffer: RawHandle,
    owner_page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
) -> Result<PersistedAssembly, Error> {
    unsafe {
        persist_with(
            expected_store,
            selection,
            candidate,
            buffer,
            owner_page,
            scratch,
            history_limit,
            bind_outer,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn persist_with(
    expected_store: [u8; 32],
    selection: BootNativeSourceSelection,
    candidate: &CollectedAssembly,
    buffer: RawHandle,
    owner_page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<PersistedAssembly, Error> {
    let record = NativeAssemblyRecord::parse(candidate.record()).map_err(Error::Record)?;
    if expected_store == [0; 32]
        || record.store_id() != expected_store
        || record.workspace() != selection.workspace()
        || (candidate.user_scope().is_none() && (record.source_object_id() != selection.action().source_object_id
            || record.source_bytes() != selection.source_bytes()))
        || scratch.len() < assembly::MAX_BYTES
        || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(Error::Input);
    }
    if history_limit < 2 {
        return Err(Error::Capacity);
    }
    if let Some(scope)=candidate.user_scope(){
        let source=package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(candidate.source()).map_err(|_|Error::Input)?;
        if scope.workspace!=selection.workspace()||scope.generation!=selection.workspace_generation()
            ||source.owner()!=selection.owner_policy()
            ||source.local_instances().iter().any(|instance|instance.deployment.realm!=shared::native_action::DeploymentRealm::User(scope.user)) {return Err(Error::Input);}
    }else{selection.check_source(candidate.source()).map_err(|_|Error::Input)?;}
    record
        .check_source(candidate.source())
        .map_err(Error::Record)?;
    with_raw_bound!(history_limit, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, bind_outer, execute, |call| unsafe {
        persist_inner(
            expected_store,
            record.workspace(),
            candidate,
            buffer,
            owner_page,
            scratch,
            history_limit,
            &mut |request| call(request),
        )
    })
}

/// Commit the signed initial Selection only after the original checked Assembly owner has
/// committed the machine-selected target. The callback is fixed to that owner in production.
///
/// # Safety
/// Same sealed domain-4 handle, exclusive owner page and MM outer-binding custody as `persist`.
/// `scratch` is private and does not alias the RawStore owner window.
#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn persist_initial_selection(
    expected_store: [u8; 32],
    machine: BootNativeSourceSelection,
    locator: InitialBlueprintSelectionObjectId,
    committed: PersistedAssembly,
    owner: &assembly_runtime::RuntimeAssemblyOwner,
    buffer: RawHandle,
    owner_page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
) -> Result<PersistedSelection, Error> {
    let target = owner.selected_target(machine).map_err(|_| Error::Input)?;
    if target.reference.assembly_object_id != committed.object_id {
        return Err(Error::Input);
    }
    unsafe {
        persist_initial_selection_with(
            expected_store,
            machine.workspace(),
            locator,
            committed,
            buffer,
            owner_page,
            scratch,
            history_limit,
            |configuration| {
                owner
                    .check_initial_configuration_targets(machine, configuration)
                    .is_ok()
            },
            bind_outer,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn persist_initial_selection_with(
    expected_store: [u8; 32],
    workspace: u64,
    locator: InitialBlueprintSelectionObjectId,
    committed: PersistedAssembly,
    buffer: RawHandle,
    owner_page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    check: impl FnMut(ConfigurationRecord<'_>) -> bool,
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<PersistedSelection, Error> {
    if expected_store == [0; 32]
        || workspace == 0
        || committed.object_id == [0; 32]
        || committed.ref_sequence == 0
        || committed.ref_sequence == u64::MAX
        || scratch.len() < assembly::MAX_BYTES
        || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(Error::Input);
    }
    if history_limit < 4 {
        return Err(Error::Capacity);
    }
    with_raw_bound!(history_limit, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, bind_outer, execute, |call| unsafe {
        persist_initial_selection_inner(
            expected_store,
            workspace,
            locator,
            committed,
            buffer,
            owner_page,
            scratch,
            history_limit,
            check,
            &mut |request| call(request),
        )
    })
}

/// Commit last-usable for the exact initial Selection only after this owner has all required
/// Ready facts. The same owner independently checks the selected configuration target.
///
/// # Safety
/// Same sealed domain-4 handle, exclusive owner page and MM outer-binding custody as `persist`.
#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn persist_last_usable(
    expected_store: [u8; 32],
    machine: BootNativeSourceSelection,
    owner: &assembly_runtime::RuntimeAssemblyOwner,
    buffer: RawHandle,
    owner_page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    bind_outer: &mut impl FnMut(Option<AbsoluteDeadline>) -> Result<(), KernelCallError>,
) -> Result<([u8; 32], [u8; 32]), Error> {
    let (current_selection, committed) = owner.initial_graph_last_usable_candidate()
        .map_err(|_| Error::Input)?.ok_or(Error::Input)?;
    if expected_store == [0; 32] || machine.workspace() == 0 || history_limit < 4 {
        return Err(Error::Input);
    }
    // This update replays the committed mixed journal and verifies the complete selected
    // configuration after all Ready reports. Keep its one-operation deadline finite while
    // allowing the extra RawStore round trips in the observed machine path.
    let updated = with_raw_bound!(history_limit, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS * 10, bind_outer,
        &mut |call| runtime_native::trap::invoke(call), |call| unsafe {
            persist_last_usable_inner(
                expected_store, machine.workspace(), current_selection, committed,
                buffer, owner_page, scratch, history_limit,
                |configuration| owner.check_initial_configuration_targets(machine, configuration).is_ok(),
                &mut |request| call(request),
            )
        })?;
    Ok((current_selection, updated))
}

struct Store<'a, C> {
    anchor: u64,
    buffer: RawHandle,
    page: *mut u8,
    call: &'a mut C,
}

impl<C: FnMut(Request) -> Result<RawStoreServiceReply, ReadError>> Store<'_, C> {
    /// Check the durable original claims for a historical Selection. This does not activate
    /// its graph: launch still requires the current checked Assembly/Package owner and grant.
    unsafe fn check_selection(
        &mut self,
        operation: RecordInput,
        before: u64,
        expected_store: [u8; 32],
        workspace: u64,
        scratch: &mut [u8],
    ) -> Result<(), Error> {
        unsafe { self.kept(SELECTION, operation.candidate_record, before) }?;
        let mut bytes = [0; blueprint_selection::SELECTION_BYTES];
        let (total, copied) =
            unsafe { self.read(operation.candidate_record, bytes.len() as u64, &mut bytes) }
                .map_err(Error::Raw)?;
        if total != bytes.len() as u64
            || copied != bytes.len()
            || raw_store_object_id(&bytes) != operation.candidate_record
        {
            return Err(Error::Input);
        }
        let selection = SelectionRecord::parse(&bytes).map_err(|_| Error::Input)?;
        if selection.store_id != expected_store || selection.workspace_id != workspace {
            return Err(Error::Input);
        }
        for id in [
            Some(selection.next_configuration_object_id),
            selection.last_usable_object_id,
        ]
        .into_iter()
        .flatten()
        {
            unsafe { self.kept(CONFIGURATION, id, before) }?;
            let (total, copied) = unsafe {
                self.read(
                    id,
                    blueprint_selection::MAX_CONFIGURATION_BYTES as u64,
                    scratch,
                )
            }
            .map_err(Error::Raw)?;
            if total > scratch.len() as u64 {
                return Err(Error::Capacity);
            }
            if total != copied as u64 || raw_store_object_id(&scratch[..copied]) != id {
                return Err(Error::Input);
            }
            let configuration =
                ConfigurationRecord::parse(&scratch[..copied]).map_err(|_| Error::Input)?;
            if configuration.workspace_id() != workspace {
                return Err(Error::Input);
            }
        }
        Ok(())
    }

    unsafe fn reference(&mut self, key: [u8; 32]) -> Result<Option<([u8; 32], u64)>, Error> {
        let value =
            unsafe { boot_invocation::raw_read_ref(key, self.buffer, self.page, self.call) }
                .map_err(Error::Raw)?;
        if !crate::assembler_preparation::valid_ref(value, self.anchor) {
            return Err(Error::Input);
        }
        Ok(value)
    }

    unsafe fn kept(&mut self, kind: u8, id: [u8; 32], before: u64) -> Result<u64, Error> {
        let (seen, sequence) =
            unsafe { self.reference(retention_key(kind, id)) }?.ok_or(Error::Input)?;
        if seen != id || sequence >= before {
            return Err(Error::Input);
        }
        Ok(sequence)
    }

    unsafe fn read(
        &mut self,
        id: [u8; 32],
        maximum: u64,
        output: &mut [u8],
    ) -> Result<(u64, usize), ReadError> {
        unsafe {
            boot_invocation::raw_read_object(id, maximum, self.buffer, self.page, output, self.call)
        }
    }

    unsafe fn replace(
        &mut self,
        key: [u8; 32],
        expected: Option<([u8; 32], u64)>,
        id: [u8; 32],
    ) -> Result<u64, Error> {
        if unsafe { self.reference(key) }? != expected {
            return Err(Error::HeadChanged);
        }
        let (old_id, old_sequence) = expected.unwrap_or(([0; 32], 0));
        let reply = (self.call)(Request::CompareExchangeRef {
            operation_id: boot_invocation::raw_next_operation(self.anchor).map_err(Error::Raw)?,
            ref_key: boot_invocation::raw_words(key),
            expected_object_id: boot_invocation::raw_words(old_id),
            expected_ref_sequence: old_sequence,
            desired_object_id: boot_invocation::raw_words(id),
        })
        .map_err(Error::Raw)?;
        boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
        let [anchor, sequence] = reply.inline_words();
        if sequence != anchor || sequence <= self.anchor || sequence == u64::MAX {
            return Err(Error::Raw(ReadError::Body));
        }
        self.anchor = anchor;
        Ok(sequence)
    }

    unsafe fn retain(&mut self, kind: u8, bytes: &[u8]) -> Result<[u8; 32], Error> {
        let id = shared::raw_store::raw_store_object_id(bytes);
        let key = retention_key(kind, id);
        if let Some((seen, _)) = unsafe { self.reference(key) }? {
            if seen != id {
                return Err(Error::Input);
            }
            // Read still independently requires the original internal object claim.
            let mut offset = 0;
            while offset < bytes.len() {
                let requested = core::cmp::min(RAW_STORE_PAGE_BYTES, bytes.len() - offset);
                let reply = (self.call)(Request::ReadObjectRange {
                    object_id: boot_invocation::raw_words(id),
                    object_offset: offset as u64,
                    requested_bytes: requested as u64,
                    buffer_offset: 0,
                    buffer: self.buffer,
                })
                .map_err(Error::Raw)?;
                boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
                let [total, copied] = reply.inline_words();
                if total != bytes.len() as u64 || copied == 0 || copied > requested as u64 {
                    return Err(Error::Raw(ReadError::Body));
                }
                let copied = copied as usize;
                // Successful terminal/Close restored this page. End the borrow before IPC.
                if unsafe { core::slice::from_raw_parts(self.page, copied) }
                    != &bytes[offset..offset + copied]
                {
                    return Err(Error::Input);
                }
                offset += copied;
            }
            return Ok(id);
        }
        let previous = self.anchor;
        let anchor = unsafe {
            boot_invocation::raw_put_object(
                boot_invocation::raw_next_operation(previous).map_err(Error::Raw)?,
                id,
                bytes,
                self.buffer,
                self.page,
                RAW_STORE_PAGE_BYTES,
                self.call,
            )
        }
        .map_err(Error::Raw)?;
        if anchor <= previous {
            return Err(Error::Raw(ReadError::Body));
        }
        self.anchor = anchor;
        unsafe { self.replace(key, None, id) }?;
        Ok(id)
    }

    unsafe fn append(
        &mut self,
        input: RecordInput,
        head: Option<([u8; 32], u64)>,
    ) -> Result<([u8; 32], u64), Error> {
        let mut bytes = [0; journal::BYTES];
        journal::encode(input, &mut bytes).map_err(Error::Journal)?;
        let id = unsafe { self.retain(JOURNAL, &bytes) }?;
        let sequence = unsafe { self.replace(journal::journal_head_key(), head, id) }?;
        Ok((id, sequence))
    }
}

struct CheckedHistory {
    records: alloc::vec::Vec<[u8; journal::BYTES]>,
    head: Option<assembly_operations::RecoveredOperationHead>,
    latest_selection: Option<[u8; 32]>,
}

/// The sole assembler checks both kinds in the same authenticated journal before either
/// writer may append. The returned records retain original tokens for reuse detection.
#[allow(clippy::too_many_arguments)]
unsafe fn checked_history<C: FnMut(Request) -> Result<RawStoreServiceReply, ReadError>>(
    store: &mut Store<'_, C>,
    expected_store: [u8; 32],
    workspace: u64,
    jhead: Option<([u8; 32], u64)>,
    ahead: Option<([u8; 32], u64)>,
    scratch: &mut [u8],
    history_limit: usize,
) -> Result<CheckedHistory, Error> {
    let count = if let Some((id, sequence)) = jhead {
        unsafe { store.kept(JOURNAL, id, sequence) }?;
        let mut first = [0; journal::BYTES];
        let (total, copied) =
            unsafe { store.read(id, journal::BYTES as u64, &mut first) }.map_err(Error::Raw)?;
        if total != journal::BYTES as u64 || copied != journal::BYTES {
            return Err(Error::Input);
        }
        let record = JournalRecord::parse(&first).map_err(Error::Journal)?;
        let count = usize::try_from(record.input().sequence).map_err(|_| Error::Capacity)?;
        if record.raw_object_id() != id {
            return Err(Error::Input);
        }
        if count > history_limit {
            return Err(Error::Capacity);
        }
        count
    } else {
        0
    };
    let mut records = alloc::vec::Vec::new();
    records
        .try_reserve_exact(count)
        .map_err(|_| Error::Capacity)?;
    records.resize(count, [0; journal::BYTES]);
    let mut retained_sequences = alloc::vec::Vec::new();
    retained_sequences
        .try_reserve_exact(count)
        .map_err(|_| Error::Capacity)?;
    let recovered = assembly_operations::recover(
        expected_store,
        workspace,
        expected_store,
        store.anchor,
        Ok(jhead),
        Ok(ahead),
        &mut records,
        |id, output| {
            let sequence =
                unsafe { store.kept(JOURNAL, id, jhead.unwrap().1) }.map_err(|e| match e {
                    Error::Raw(e) => e,
                    _ => ReadError::Body,
                })?;
            retained_sequences.push(sequence);
            unsafe { store.read(id, journal::BYTES as u64, output) }
        },
    )
    .map_err(Error::History)?;
    // A journal Ref is not a recursive pin. Recheck each original candidate and source
    // claim, including historical operations, before the caller mutates either Head.
    for (bytes, &before) in recovered.records().iter().zip(&retained_sequences) {
        let operation = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
        if operation.kind == Kind::Selection {
            unsafe {
                store.check_selection(operation, before, expected_store, workspace, scratch)
            }?;
            continue;
        }
        let reference = unsafe { store.kept(RECORD, operation.candidate_record, before) }?;
        let mut encoded = [0; assembly::MAX_BYTES];
        let (total, copied) = unsafe {
            store.read(
                operation.candidate_record,
                assembly::MAX_BYTES as u64,
                &mut encoded,
            )
        }
        .map_err(Error::Raw)?;
        if total != operation.candidate_bytes || copied as u64 != total {
            return Err(Error::Input);
        }
        let record = NativeAssemblyRecord::parse(&encoded[..copied]).map_err(Error::Record)?;
        if record.raw_object_id() != operation.candidate_record
            || record.store_id() != expected_store
            || record.workspace() != workspace
            || (0..record.publication_count())
                .any(|i| record.publication(i).unwrap().ref_sequence >= reference)
        {
            return Err(Error::Input);
        }
        unsafe { store.kept(SOURCE, record.source_object_id(), reference) }?;
        if record.source_bytes() > scratch.len() as u64 {
            return Err(Error::Capacity);
        }
        let (total, copied) =
            unsafe { store.read(record.source_object_id(), record.source_bytes(), scratch) }
                .map_err(Error::Raw)?;
        if total != record.source_bytes() || copied as u64 != total {
            return Err(Error::Input);
        }
        assembly_runtime::check_record_source(record, &scratch[..copied]).map_err(Error::Source)?;
    }
    let head = recovered.head();
    let latest_selection = recovered.latest_selection().map_err(|_| Error::Input)?;
    Ok(CheckedHistory {
        records,
        head,
        latest_selection,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn persist_inner(
    expected_store: [u8; 32],
    workspace: u64,
    candidate: &CollectedAssembly,
    buffer: RawHandle,
    page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<PersistedAssembly, Error> {
    let reply = call(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Raw)?;
    boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Input)?
    };
    if session.store_id() != expected_store
        || session.anchor_generation() == 0
        || session.anchor_generation() == u64::MAX
    {
        return Err(Error::Input);
    }
    let mut store = Store {
        anchor: session.anchor_generation(),
        buffer,
        page,
        call,
    };
    let jhead = unsafe { store.reference(journal::journal_head_key()) }?;
    let ahead = unsafe { store.reference(assembly::head_key()) }?;
    let wanted = NativeAssemblyRecord::parse(candidate.record())
        .map_err(Error::Record)?
        .raw_object_id();
    let mut checked = unsafe {
        checked_history(
            &mut store,
            expected_store,
            workspace,
            jhead,
            ahead,
            scratch,
            history_limit,
        )
    }?;
    let count = checked.records.len();
    let head = checked.head;
    if head.is_some_and(|h| h.record.phase == Phase::Prepare && h.record.kind == Kind::Selection) {
        let (object_id, ref_sequence) = ahead
            .filter(|(id, _)| *id == wanted)
            .ok_or(Error::HeadChanged)?;
        // Keep the Selection Prepare intact for its own original-token terminal retry.
        return Ok(PersistedAssembly {
            object_id,
            ref_sequence,
        });
    }
    // Reserve the full resulting history before any new source/record/Prepare mutation.
    // A pending Prepare needs its original terminal; a new operation needs a pair.
    let extra = if ahead.is_some_and(|h| h.0 == wanted) && count % 2 == 0 {
        0
    } else if count % 2 == 1 {
        1
    } else {
        2
    };
    count
        .checked_add(extra)
        .filter(|&n| n <= history_limit)
        .ok_or(Error::Capacity)?;
    checked
        .records
        .try_reserve_exact(extra)
        .map_err(|_| Error::Capacity)?;
    if head.is_some_and(|h| h.record.phase == Phase::Prepare && h.record.candidate_record != wanted)
    {
        return Err(Error::HeadChanged); // Never infer cancellation from unchanged base.
    }
    let mut current_jhead = jhead;
    let mut current_ahead = ahead;
    let prepare = if let Some(h) = head.filter(|h| h.record.phase == Phase::Prepare) {
        if h.record.candidate_bytes != candidate.record().len() as u64 {
            return Err(Error::Input);
        }
        h.record
    } else {
        if let Some((id, sequence)) = ahead.filter(|(id, _)| *id == wanted) {
            // Full history/claims and the current independent machine candidate were checked.
            return Ok(PersistedAssembly {
                object_id: id,
                ref_sequence: sequence,
            });
        }
        let sequence = head.map_or(1, |h| h.record.sequence.saturating_add(1));
        if sequence.checked_add(1).is_none_or(|n| n >= u64::MAX)
            || sequence as u128 + 1 > history_limit as u128
        {
            return Err(Error::Capacity);
        }
        let mut token = blake3::Hasher::new();
        token.update(b"ScriptOS Machine Assembly Operation v1\0");
        token.update(&expected_store);
        token.update(&workspace.to_le_bytes());
        token.update(&jhead.map_or([0; 32], |h| h.0));
        token.update(&wanted);
        let prepare = RecordInput {
            kind: journal::Kind::Assembly,
            phase: Phase::Prepare,
            sequence,
            previous: jhead.map_or([0; 32], |h| h.0),
            store_id: expected_store,
            workspace,
            operation_token: *token.finalize().as_bytes(),
            base: ahead,
            candidate_record: wanted,
            candidate_bytes: candidate.record().len() as u64,
            committed_head_sequence: 0,
        };
        if checked.records.iter().any(|bytes| {
            JournalRecord::parse(bytes).unwrap().input().operation_token == prepare.operation_token
        }) {
            return Err(Error::Input);
        }
        // The original Package owner has already checked complete current publication
        // winner/content/provenance and permanently retains all M1 published closures.
        unsafe { store.retain(SOURCE, candidate.source()) }?;
        unsafe { store.retain(RECORD, candidate.record()) }?;
        current_jhead = Some(unsafe { store.append(prepare, jhead) }?);
        prepare
    };
    drop(checked);
    if prepare.sequence as u128 + 1 > history_limit as u128 {
        return Err(Error::Capacity);
    }
    let committed = head
        .is_some_and(|h| h.record.phase == Phase::Prepare && h.observed_phase == Phase::Committed);
    if !committed {
        let sequence = unsafe { store.replace(assembly::head_key(), current_ahead, wanted) }?;
        current_ahead = Some((wanted, sequence));
    }
    let (_, sequence) = current_ahead.ok_or(Error::Input)?;
    let terminal = RecordInput {
        phase: Phase::Committed,
        sequence: prepare.sequence.checked_add(1).ok_or(Error::Capacity)?,
        previous: current_jhead.ok_or(Error::Input)?.0,
        committed_head_sequence: sequence,
        ..prepare
    };
    unsafe { store.append(terminal, current_jhead) }?;
    Ok(PersistedAssembly {
        object_id: wanted,
        ref_sequence: sequence,
    })
}

/// Commit a machine-located initial Selection through the original journal Ref. `check` must
/// bind every configuration to this generation's independently checked Assembly/Package owner
/// and machine-approved SYSTEM loader. The same checked bytes are reread before retention.
/// No AssemblyHead change or launch follows from this operation.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn persist_initial_selection_inner(
    expected_store: [u8; 32],
    workspace: u64,
    locator: InitialBlueprintSelectionObjectId,
    committed: PersistedAssembly,
    buffer: RawHandle,
    page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    mut check: impl FnMut(ConfigurationRecord<'_>) -> bool,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<PersistedSelection, Error> {
    let reply = call(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Raw)?;
    boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Input)?
    };
    if session.store_id() != expected_store
        || session.anchor_generation() == 0
        || session.anchor_generation() == u64::MAX
        || workspace == 0
    {
        return Err(Error::Input);
    }
    let mut store = Store {
        anchor: session.anchor_generation(),
        buffer,
        page,
        call,
    };
    let jhead = unsafe { store.reference(journal::journal_head_key()) }?;
    let ahead = unsafe { store.reference(assembly::head_key()) }?;
    if ahead != Some((committed.object_id, committed.ref_sequence)) {
        return Err(Error::HeadChanged);
    }
    let checked = unsafe {
        checked_history(&mut store, expected_store, workspace, jhead, ahead, scratch, history_limit)
    }?;
    let locator_committed = checked.records.iter().any(|bytes| {
        JournalRecord::parse(bytes).is_ok_and(|record| {
            let operation = record.input();
            operation.kind == Kind::Selection && operation.phase == Phase::Committed
                && operation.candidate_record == locator.bytes()
        })
    });
    // A signed locator already in this journal is its seed. The latest terminal Selection
    // remains current even while a newer Prepare is pending. A new signed locator is a new
    // operation instead.
    let committed_selection = if locator_committed {
        checked.latest_selection
    } else {
        None
    };
    let effective = InitialBlueprintSelectionObjectId::new(
        committed_selection.unwrap_or(locator.bytes()),
    ).ok_or(Error::Input)?;
    let (
        selection,
        configuration_bytes,
        payload_offset,
        configuration_revision,
        payload_digest,
        payload,
    ) = {
        let initial = assembler_blueprint::read_initial(
            expected_store,
            workspace,
            effective,
            scratch,
            |id, output| unsafe { store.read(id, output.len() as u64, output) },
            &mut check,
        )
        .map_err(Error::Blueprint)?;
        let mut payload = alloc::vec::Vec::new();
        payload
            .try_reserve_exact(initial.configuration.payload().len())
            .map_err(|_| Error::Capacity)?;
        payload.extend_from_slice(initial.configuration.payload());
        (
            initial.selection,
            initial.configuration.as_bytes().len(),
            initial.configuration.payload_offset(),
            initial.configuration.configuration_revision(),
            shared::package_manifest::object_hash(initial.configuration.payload()),
            payload,
        )
    };
    let wanted = effective.bytes();
    let mut selection_bytes = [0; blueprint_selection::SELECTION_BYTES];
    selection
        .encode_into(&mut selection_bytes)
        .map_err(|_| Error::Input)?;
    if raw_store_object_id(&selection_bytes) != wanted {
        return Err(Error::Input);
    }
    if committed_selection.is_none() {
        unsafe {
            commit_selection_candidate(
                &mut store, checked, expected_store, workspace, jhead, ahead, selection,
                &selection_bytes, wanted, None, scratch, history_limit, &mut check,
            )
        }?;
    }
    Ok(PersistedSelection {
        object_id: wanted,
        configuration_object_id: selection.next_configuration_object_id,
        configuration_bytes,
        payload_offset,
        configuration_revision,
        payload_digest,
        payload,
    })
}

#[allow(clippy::too_many_arguments)]
unsafe fn commit_selection_candidate<C, F>(
    store: &mut Store<'_, C>,
    mut checked: CheckedHistory,
    expected_store: [u8; 32],
    workspace: u64,
    jhead: Option<([u8; 32], u64)>,
    ahead: Option<([u8; 32], u64)>,
    selection: SelectionRecord,
    selection_bytes: &[u8; blueprint_selection::SELECTION_BYTES],
    wanted: [u8; 32],
    expected_previous: Option<[u8; 32]>,
    scratch: &mut [u8],
    history_limit: usize,
    check: &mut F,
) -> Result<(), Error>
where
    C: FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
    F: FnMut(ConfigurationRecord<'_>) -> bool,
{
    if expected_previous.is_some_and(|expected| {
        checked.latest_selection != Some(expected) && checked.latest_selection != Some(wanted)
    }) {
        return Err(Error::HeadChanged);
    }
    let head = checked.head;
    if let Some(pending) = head.filter(|h| h.record.phase == Phase::Prepare) {
        if pending.record.kind != Kind::Selection || pending.record.candidate_record != wanted {
            return Err(Error::HeadChanged);
        }
    } else if checked.latest_selection == Some(wanted) {
        return Ok(());
    }
    let extra = if head.is_some_and(|h| h.record.phase == Phase::Prepare) { 1 } else { 2 };
    checked.records.len().checked_add(extra).filter(|&n| n <= history_limit)
        .ok_or(Error::Capacity)?;
    checked.records.try_reserve_exact(extra).map_err(|_| Error::Capacity)?;
    let mut current_jhead = jhead;
    let prepare = if let Some(pending) = head.filter(|h| h.record.phase == Phase::Prepare) {
        pending.record
    } else {
        let sequence = head.ok_or(Error::Input)?.record.sequence.checked_add(1)
            .ok_or(Error::Capacity)?;
        if sequence.checked_add(1).is_none_or(|n| n >= u64::MAX) {
            return Err(Error::Capacity);
        }
        let mut token = blake3::Hasher::new();
        token.update(b"ScriptOS Machine Blueprint Selection Operation v1\0");
        token.update(&expected_store);
        token.update(&workspace.to_le_bytes());
        token.update(&jhead.ok_or(Error::Input)?.0);
        token.update(&wanted);
        let prepare = RecordInput {
            kind: Kind::Selection,
            phase: Phase::Prepare,
            sequence,
            previous: jhead.unwrap().0,
            store_id: expected_store,
            workspace,
            operation_token: *token.finalize().as_bytes(),
            base: ahead,
            candidate_record: wanted,
            candidate_bytes: blueprint_selection::SELECTION_BYTES as u64,
            committed_head_sequence: 0,
        };
        if checked.records.iter().any(|bytes| {
            JournalRecord::parse(bytes).unwrap().input().operation_token == prepare.operation_token
        }) {
            return Err(Error::Input);
        }
        for id in [selection.last_usable_object_id,
            (selection.last_usable_object_id != Some(selection.next_configuration_object_id))
                .then_some(selection.next_configuration_object_id)]
            .into_iter().flatten()
        {
            let (total, copied) = unsafe {
                store.read(id, blueprint_selection::MAX_CONFIGURATION_BYTES as u64, scratch)
            }.map_err(Error::Raw)?;
            if total > scratch.len() as u64 {
                return Err(Error::Capacity);
            }
            if total != copied as u64 || raw_store_object_id(&scratch[..copied]) != id {
                return Err(Error::Input);
            }
            let configuration =
                ConfigurationRecord::parse(&scratch[..copied]).map_err(|_| Error::Input)?;
            if configuration.workspace_id() != workspace || !check(configuration) {
                return Err(Error::Input);
            }
            unsafe { store.retain(CONFIGURATION, &scratch[..copied]) }?;
        }
        unsafe { store.retain(SELECTION, selection_bytes) }?;
        current_jhead = Some(unsafe { store.append(prepare, jhead) }?);
        prepare
    };
    drop(checked);
    let terminal = RecordInput {
        phase: Phase::Committed,
        sequence: prepare.sequence.checked_add(1).ok_or(Error::Capacity)?,
        previous: current_jhead.ok_or(Error::Input)?.0,
        ..prepare
    };
    unsafe { store.append(terminal, current_jhead) }?;
    Ok(())
}

/// Publish only a configuration that this assembler's original node observations have proved
/// usable. The caller owns that proof; this writer preserves the exact next-start choice and
/// commits a new Selection through the existing journal, without changing AssemblyHead.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn persist_last_usable_inner(
    expected_store: [u8; 32],
    workspace: u64,
    current_selection: [u8; 32],
    committed: PersistedAssembly,
    buffer: RawHandle,
    page: *mut u8,
    scratch: &mut [u8],
    history_limit: usize,
    mut check: impl FnMut(ConfigurationRecord<'_>) -> bool,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<[u8; 32], Error> {
    if expected_store == [0; 32] || workspace == 0 || current_selection == [0; 32]
        || committed.object_id == [0; 32] || committed.ref_sequence == 0
        || scratch.len() < assembly::MAX_BYTES || history_limit < 4
        || page.is_null() || page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(Error::Input);
    }
    let reply = call(Request::DescribeSession { buffer_offset: 0, buffer })
        .map_err(Error::Raw)?;
    boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
    let session = {
        let bytes = unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Input)?
    };
    if session.store_id() != expected_store
        || session.anchor_generation() == 0
        || session.anchor_generation() == u64::MAX
    {
        return Err(Error::Input);
    }
    let mut store = Store { anchor: session.anchor_generation(), buffer, page, call };
    let jhead = unsafe { store.reference(journal::journal_head_key()) }?;
    let ahead = unsafe { store.reference(assembly::head_key()) }?;
    if ahead != Some((committed.object_id, committed.ref_sequence)) {
        return Err(Error::HeadChanged);
    }
    let before = jhead.ok_or(Error::Input)?.1;
    unsafe { store.kept(SELECTION, current_selection, before) }?;
    let mut old_bytes = [0; blueprint_selection::SELECTION_BYTES];
    let (total, copied) = unsafe {
        store.read(current_selection, old_bytes.len() as u64, &mut old_bytes)
    }.map_err(Error::Raw)?;
    if total != old_bytes.len() as u64 || copied != old_bytes.len()
        || raw_store_object_id(&old_bytes) != current_selection
    {
        return Err(Error::Input);
    }
    let previous = SelectionRecord::parse(&old_bytes).map_err(|_| Error::Input)?;
    if previous.store_id != expected_store || previous.workspace_id != workspace {
        return Err(Error::Input);
    }
    let selected = previous.next_configuration_object_id;
    unsafe { store.kept(CONFIGURATION, selected, before) }?;
    let (total, copied) = unsafe {
        store.read(selected, blueprint_selection::MAX_CONFIGURATION_BYTES as u64, scratch)
    }.map_err(Error::Raw)?;
    if total > scratch.len() as u64 || total != copied as u64
        || raw_store_object_id(&scratch[..copied]) != selected
    {
        return Err(Error::Input);
    }
    let configuration = ConfigurationRecord::parse(&scratch[..copied]).map_err(|_| Error::Input)?;
    if configuration.workspace_id() != workspace || !check(configuration) {
        return Err(Error::Input);
    }
    let selection = SelectionRecord {
        last_usable_object_id: Some(selected),
        ..previous
    };
    let mut selection_bytes = [0; blueprint_selection::SELECTION_BYTES];
    selection.encode_into(&mut selection_bytes).map_err(|_| Error::Input)?;
    let wanted = raw_store_object_id(&selection_bytes);
    let checked = unsafe {
        checked_history(&mut store, expected_store, workspace, jhead, ahead, scratch, history_limit)
    }?;
    unsafe {
        commit_selection_candidate(
            &mut store, checked, expected_store, workspace, jhead, ahead, selection, &selection_bytes,
            wanted, Some(current_selection), scratch, history_limit, &mut check,
        )
    }?;
    Ok(wanted)
}

#[cfg(test)]
#[path = "assembler_assembly_tests.rs"]
pub(crate) mod tests;
