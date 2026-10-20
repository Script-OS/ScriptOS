//! The existing assembler's Native Assembly publication and original-operation recovery.
//! No launch/grant is produced. Package M1 retains every published closure and history;
//! each local source, Assembly record and journal object has its own permanent business Ref.

use crate::boot_invocation::{self, RawCallError as ReadError};
use crate::{assembler_catalog::CollectedAssembly, assembly_operations, assembly_runtime};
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

const SOURCE: u8 = 1;
const RECORD: u8 = 2;
const JOURNAL: u8 = 3;
const CONFIGURATION: u8 = 4;
const SELECTION: u8 = 5;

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

fn retention_key(kind: u8, object_id: [u8; 32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Assembly Retention v1\0");
    hash.update(&[kind]);
    hash.update(&object_id);
    *hash.finalize().as_bytes()
}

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
        || record.source_object_id() != selection.action().source_object_id
        || record.source_bytes() != selection.source_bytes()
        || scratch.len() < assembly::MAX_BYTES
        || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(Error::Input);
    }
    if history_limit < 2 {
        return Err(Error::Capacity);
    }
    selection
        .check_source(candidate.source())
        .map_err(|_| Error::Input)?;
    record
        .check_source(candidate.source())
        .map_err(Error::Record)?;
    // Budget arithmetic fails before binding the allocator or starting any raw request.
    let mut remaining = history_limit
        .checked_mul(
            8 + 2 * shared::boot_native_source::MAX_SOURCE_BYTES.div_ceil(RAW_STORE_PAGE_BYTES),
        )
        .and_then(|n| n.checked_add(128))
        .ok_or(Error::Capacity)?;
    let handles = assembler_initial_handles();
    let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
    let end = boot_invocation::deadline(clock, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, execute)
        .map_err(|e| Error::Raw(ReadError::Kernel(e)))?;
    bind_outer(Some(end)).map_err(Error::Memory)?;
    // Bound from the caller's independent history/scratch limits, never an on-disk ordinal.
    let result = {
        let mut call = |request| {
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
            remaining -= 1;
            boot_invocation::raw_call_with_deadline(
                handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                clock,
                handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
                end,
                ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
                request,
                execute,
            )
        };
        // All temporary history/record/source borrows and allocations die inside this call.
        unsafe {
            persist_inner(
                expected_store,
                record.workspace(),
                candidate,
                buffer,
                owner_page,
                scratch,
                history_limit,
                &mut call,
            )
        }
    };
    // Clearing is local and cannot retire an unknown MM operation. Raw uncertainty remains
    // owned by the original D90/recovery path; there is no window read or write here.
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
        let selection_ref = unsafe { self.kept(SELECTION, operation.candidate_record, before) }?;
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
            unsafe { self.kept(CONFIGURATION, id, selection_ref) }?;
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
    let mut history = alloc::vec::Vec::new();
    let mut retained_sequences = alloc::vec::Vec::new();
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
    // Reserve the full resulting history while the current candidate and scratch still live.
    // This preflight happens before any new source/record/Prepare mutation. A pending Prepare
    // needs its one original terminal; a new selection needs a pair. NoChange adds nothing.
    let extra = if ahead.is_some_and(|h| h.0 == wanted) && count % 2 == 0 {
        0
    } else if count % 2 == 1 {
        1
    } else {
        2
    };
    let capacity = count
        .checked_add(extra)
        .filter(|&n| n <= history_limit)
        .ok_or(Error::Capacity)?;
    history
        .try_reserve_exact(capacity)
        .map_err(|_| Error::Capacity)?;
    history.resize(count, [0; journal::BYTES]);
    retained_sequences
        .try_reserve_exact(capacity)
        .map_err(|_| Error::Capacity)?;
    let recovered = assembly_operations::recover(
        expected_store,
        workspace,
        session.store_id(),
        session.anchor_generation(),
        Ok(jhead),
        Ok(ahead),
        &mut history,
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
    // A journal reference is not a recursive pin. Check each original candidate/source Ref
    // and original claim, including old operations, before resuming or creating a Prepare.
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
        if recovered
            .lookup(prepare.operation_token)
            .map_err(|_| Error::Input)?
            .is_some()
        {
            return Err(Error::Input);
        }
        // The original Package owner has already checked complete current publication
        // winner/content/provenance and permanently retains all M1 published closures.
        unsafe { store.retain(SOURCE, candidate.source()) }?;
        unsafe { store.retain(RECORD, candidate.record()) }?;
        current_jhead = Some(unsafe { store.append(prepare, jhead) }?);
        prepare
    };
    drop(recovered);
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

#[cfg(test)]
#[path = "assembler_assembly_tests.rs"]
pub(crate) mod tests;
