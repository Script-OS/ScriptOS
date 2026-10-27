//! Same assembler LaunchOperation -> original MM stream: complete inputs, then consume the
//! exact Prepared handoff through the original LaunchAuthority or finish physical cancellation.
use crate::{
    assembly_runtime::{RuntimeAssemblyOwner, RuntimeError},
    mm_ordinary_input,
};
use runtime_native::{
    heap::{Error as HeapError, NativeHeap},
    memory::Progress,
    trap::{ControlBufferSnapshot, KernelCallError, KernelCallSuccess, TrapCall},
};
use shared::{
    kernel_abi::{
        HandleAttachment, HandleType, InvocationDescriptorHeader, KernelStatus, RawHandle,
        TransferMode, KERNEL_ABI_REVISION,
    },
    memory_service::{
        MmOrdinaryPhase as Phase, MmOrdinaryPreparedMetadata, MmOrdinaryRequest as Request,
        MmOrdinaryState as State, MmSystemMemoryReply as Reply, MmSystemMemoryRequest,
    },
};
const MAX_POLLS: usize = crate::bootstrap_heap::HEAP_PROGRESS_LIMIT;
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Owner(RuntimeError),
    Heap(HeapError),
    Kernel(KernelCallError),
    Input,
    Capacity,
    Provider(shared::memory_service::MmSystemMemoryProviderStatus),
    Pending,
}
/// Terminal business observation only. The original owner retains all selectors until actual
/// still-local Source and child LA Close, performed outside a mutable global HEAP borrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal {
    pub creator_key: u64,
    pub authority: RawHandle,
    pub state: State,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrdinaryPrepared {
    pub creator_key: u64,
    pub address_space: RawHandle,
    pub metadata: RawHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Terminal(Terminal),
    Prepared(OrdinaryPrepared),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceFactoryPhase {
    Snapshot,
    Create,
    CloseDescriptor,
    Ready,
    PmStarted,
    Frozen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartedOrdinary {
    pub process: RawHandle,
    pub permit: RawHandle,
    pub operation: u64,
    pub plan: shared::namespace::CoreInitialPlan,
    pub rpc_end:shared::kernel_abi::AbsoluteDeadline,
    pub checked_target: Option<([u8; 32], u16)>,
    /// Original local handles pending the same PM Move as the permit and Namespace.
    pub initial_handles: [RawHandle; shared::namespace::MAX_INITIAL_EXTRAS],
    /// Weak selectors for the assembler-side handles of this instance's providers. They are
    /// copied into RuntimeAssembly only after every endpoint factory call is known successful.
    pub provider_client_selectors: [RawHandle; shared::namespace::MAX_INITIAL_EXTRAS],
    pub namespace_provider: RawHandle,
    pub namespace: Option<RawHandle>,
    pub factory_descriptor: Option<RawHandle>,
    pub factory_phase: NamespaceFactoryPhase,
    /// Last call whose outcome is unknown. It is recorded before execution and is never
    /// dispatched again after an error, preserving the same-invocation freeze rule.
    pub frozen_call: Option<TrapCall>,
    pub frozen_success: Option<[u64; 3]>,
}

impl StartedOrdinary {
    /// Bind the real local references selected by the checked initial plan before any PM Start.
    pub fn bind_initial_handles(&mut self, handles: &[RawHandle]) -> Result<(), Error> {
        if self.factory_phase != NamespaceFactoryPhase::Snapshot
            || self.frozen_call.is_some()
            || handles.len() != self.plan.moved_extra_count()
            || self.initial_handles.iter().any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(Error::Input);
        }
        for (index, handle) in handles.iter().enumerate() {
            if handle.decode().is_none_or(|parts| parts.kind != self.plan.moved_extra(index).unwrap().kind)
                || handles[..index].contains(handle)
                || *handle == self.process
                || *handle == self.permit
            { return Err(Error::Input); }
        }
        self.initial_handles[..handles.len()].copy_from_slice(handles);
        Ok(())
    }

    /// Bind one exact moved source after its typed producer. The initial plan remains
    /// the source of slot and type identity; the PM Move still consumes the original raw handle.
    pub fn bind_initial_handle(&mut self, target_slot: u32, endpoint: RawHandle) -> Result<(), Error> {
        if !matches!(self.factory_phase, NamespaceFactoryPhase::Snapshot | NamespaceFactoryPhase::Ready)
            || self.frozen_call.is_some()
            || endpoint.decode().is_none()
        { return Err(Error::Input); }
        let index = (0..self.plan.moved_extra_count())
            .find(|index| self.plan.moved_extra(*index).is_some_and(|spec| spec.slot == target_slot))
            .ok_or(Error::Input)?;
        if self.plan.moved_extra(index).is_none_or(|spec|
                endpoint.decode().is_none_or(|parts| parts.kind != spec.kind))
            || self.initial_handles[index] != RawHandle::INVALID
            || self.initial_handles[..self.plan.moved_extra_count()].contains(&endpoint)
            || endpoint == self.process || endpoint == self.permit
        { return Err(Error::Input); }
        self.initial_handles[index] = endpoint;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmOrdinaryInvocation {
    pub process: RawHandle,
    pub invocation: RawHandle,
    pub readiness_sequence: u64,
    pub phase: PmInvocationPhase,
    /// Unknown linear calls remain attached to this one PM continuation. The call contains
    /// the original page VA and deadline, so resumption never reconstructs or replays it.
    pub frozen_call: Option<TrapCall>,
    pub frozen_error: Option<KernelCallError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmInvocationPhase {
    Waiting,
    Terminal,
    ResultTaken(Option<shared::process_service::StartOrdinaryReply>),
    Closed(Option<shared::process_service::StartOrdinaryReply>),
}

/// The original child LaunchAuthority may be closed only after the exact PM Invocation has a
/// canonical result and its own close is known successful.
pub fn pm_terminal_status(
    pending: PmOrdinaryInvocation,
) -> Option<shared::process_service::StartOrdinaryStatus> {
    pm_terminal_reply(pending).map(shared::process_service::StartOrdinaryReply::status)
}

pub fn pm_terminal_reply(
    pending: PmOrdinaryInvocation,
) -> Option<shared::process_service::StartOrdinaryReply> {
    match pending.phase {
        PmInvocationPhase::Closed(reply) => reply,
        _ => None,
    }
}

pub const fn pm_status_releases_start_authority(
    status: shared::process_service::StartOrdinaryStatus,
) -> bool {
    matches!(
        status,
        shared::process_service::StartOrdinaryStatus::Started
            | shared::process_service::StartOrdinaryStatus::TargetFailed
    )
}
fn kernel(status: KernelStatus) -> Error {
    Error::Kernel(KernelCallError::Kernel(status))
}

unsafe fn finish_frame(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Reply, Error> {
    for _ in 0..MAX_POLLS {
        let progress = match unsafe { heap.poll_with(execute) } {
            Ok(progress) => progress,
            Err(error) => {
                // Unknown Move delivery must close only its original transport. This narrow
                // finisher cannot enter Clock/Start or infer that either Source was closed.
                for _ in 0..MAX_POLLS {
                    match unsafe { heap.finish_ordinary_failure_with(execute) } {
                        Some(Ok(Progress::Pending)) => {}
                        Some(Err(error)) => return Err(Error::Heap(error)),
                        _ => break,
                    }
                }
                return Err(Error::Heap(error));
            }
        };
        match progress {
            Progress::Pending => {}
            Progress::Completed { reply, .. } => return Ok(reply),
            Progress::Idle => return Err(Error::Input),
        }
    }
    if let Some(result) = unsafe { heap.finish_terminal_with(execute) } {
        return match result.map_err(Error::Heap)? {
            Progress::Completed { reply, .. } => Ok(reply),
            _ => Err(Error::Pending),
        };
    }
    // The actual same Invocation and Source custody remain in the original heap client.
    // Exhaustion is fatal to the current owner; no new Start/Move is issued here.
    Err(Error::Pending)
}
unsafe fn frame(
    heap: &mut NativeHeap<'_>,
    request: impl FnOnce(shared::memory_service::MmSystemMemoryRequestId) -> Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Reply, Error> {
    heap.begin_ordinary(request).map_err(Error::Heap)?;
    unsafe { finish_frame(heap, execute) }
}
fn ordinary(reply: Reply, expected: Option<u64>) -> Result<(u64, State), Error> {
    match reply {
        Reply::Ordinary { creator_key, state }
            if creator_key != 0 && expected.is_none_or(|key| key == creator_key) =>
        {
            Ok((creator_key, state))
        }
        Reply::Failed(status) => Err(Error::Provider(status)),
        _ => Err(Error::Input),
    }
}
unsafe fn transfer_bytes(
    heap: &mut NativeHeap<'_>,
    header: shared::memory_service::MmOrdinaryHeader,
    launch: u64,
    control: RawHandle,
    buffer: RawHandle,
    window: *mut u8,
    length: usize,
    phase: Phase,
    total: usize,
    fill: impl Fn(usize, &mut [u8]) -> Result<usize, Error>,
    key: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    let mut offset = 0;
    while offset < total {
        let copied = {
            let out = unsafe {
                core::slice::from_raw_parts_mut(window, core::cmp::min(length, total - offset))
            };
            fill(offset, out)?
        };
        if copied == 0
            || copied > length
            || offset.checked_add(copied).is_none_or(|end| end > total)
        {
            return Err(Error::Input);
        }
        // No Rust payload borrow survives a Start which can change this ReadBorrowed mapping.
        let reply = unsafe {
            frame(
                heap,
                |request| Request::Begin {
                    request,
                    launch,
                    phase,
                    offset: offset as u64,
                    length: copied as u64,
                    control,
                    input: Some(buffer),
                    source: None,
                },
                execute,
            )
        }?;
        ordinary(reply, Some(key))?;
        offset += copied;
    }
    let _ = header;
    Ok(())
}

/// Complete exactly one already-owned launch, keeping its original Header, end, Sources and
/// request stream. Known provider refusal switches to held Query/Cancel; unknown transport or
/// Close remains poisoned in the original client and is returned to the owner's fatal D90.
///
/// # Safety
/// `window` is this exact assembler's independently materialized 8KiB BootWired owner span.
/// Every actual acquire receipt must name that span. Fill borrows end before each Invoke and
/// remain ended until known terminal Invocation Close. The executor supplies actual trap effects.
/// All original checked inputs and owner controls stay mapped. This function allocates no Vec
/// while the global HEAP is mutably borrowed; selector retirement and Vec drop occur afterwards.
#[allow(clippy::too_many_arguments)]
unsafe fn deliver_inner_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    heap: &mut NativeHeap<'_>,
    process_self: RawHandle,
    window: *mut u8,
    window_end: *mut u8,
    ordinary_buffer: &mut Option<RawHandle>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    accept_prepared: bool,
    mut retain_prepared: impl FnMut(OrdinaryPrepared),
) -> Result<Delivery, Error> {
    let header = owner.ordinary_inputs(operation).map_err(Error::Owner)?.1;
    let length = (window_end as usize)
        .checked_sub(window as usize)
        .ok_or(Error::Input)?;
    if length != shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT as usize * 4096
        || window as usize % 4096 != 0
    {
        return Err(Error::Input);
    }
    heap.set_outer_deadline(Some(header.outer_end))
        .map_err(Error::Heap)?;
    let buffer = match *ordinary_buffer {
        Some(buffer) => buffer,
        None => {
            heap.acquire_bulk_window(shared::system_boot::ASSEMBLER_ORDINARY_PROFILE_KEY)
                .map_err(Error::Heap)?;
            let buffer = match unsafe { finish_frame(heap, execute) }? {
                Reply::BulkBufferWindow {
                    buffer,
                    gva,
                    length: actual,
                } if gva == window as u64
                    && actual == length as u64
                    && buffer
                        .decode()
                        .is_some_and(|p| p.kind == HandleType::Buffer) => buffer,
                Reply::Failed(status) => return Err(Error::Provider(status)),
                _ => return Err(Error::Input),
            };
            // MM publishes this profile once per owner. The Buffer remains local and the
            // original ReadBorrowed window is reused by later serial LaunchOperations.
            *ordinary_buffer = Some(buffer);
            buffer
        }
    };
    let bytes = header.encode().map_err(|_| Error::Input)?;
    let snapshot = execute(
        TrapCall::snapshot_control_buffer(
            process_self,
            bytes.as_ptr() as u64,
            bytes.len() as u64,
            header.outer_end,
        )
        .map_err(kernel)?,
    )
    .and_then(|r| ControlBufferSnapshot::from_call_success(r, bytes.len() as u64))
    .map_err(Error::Kernel)?;
    // Same immutable full Header is borrowed in every frame; only the descriptor varies.
    let control = snapshot.handle();
    let mut creator_key = None;
    let mut prepared = None;
    let send = (|| -> Result<(), Error> {
        let first = unsafe {
            frame(
                heap,
                |request| Request::Begin {
                    request,
                    launch: operation,
                    phase: Phase::Header,
                    offset: 0,
                    length: bytes.len() as u64,
                    control,
                    input: None,
                    source: None,
                },
                execute,
            )
        }?;
        let (key, _) = ordinary(first, None)?;
        owner.ordinary_key(operation, key).map_err(Error::Owner)?;
        creator_key = Some(key);
        let assembly = owner.ordinary_inputs(operation).map_err(Error::Owner)?.0;
        for (phase, input) in [
            (Phase::CatalogChunk, assembly.catalog()),
            (Phase::RecordChunk, assembly.record()),
            (Phase::SourceChunk, assembly.source()),
        ] {
            unsafe {
                transfer_bytes(
                    heap,
                    header,
                    operation,
                    control,
                    buffer,
                    window,
                    length,
                    phase,
                    input.len(),
                    |offset, out| {
                        out.copy_from_slice(&input[offset..offset + out.len()]);
                        Ok(out.len())
                    },
                    key,
                    execute,
                )
            }?;
        }
        unsafe {
            transfer_bytes(
                heap,
                header,
                operation,
                control,
                buffer,
                window,
                length,
                Phase::PackageChunk,
                header.package_bytes as usize,
                |offset, out| {
                    mm_ordinary_input::copy_package_input_range(assembly, offset, out)
                        .map_err(|_| Error::Input)
                },
                key,
                execute,
            )
        }?;
        let startup = owner.launch_startup_data(operation).map_err(Error::Owner)?;
        unsafe {
            transfer_bytes(
                heap, header, operation, control, buffer, window, length,
                Phase::StartupChunk, startup.len(),
                |offset, out| {
                    out.copy_from_slice(&startup[offset..offset + out.len()]);
                    Ok(out.len())
                },
                key, execute,
            )
        }?;
        if let Some(environment)=owner.launch_environment(operation).map_err(Error::Owner)?{
            let reply=unsafe{frame(heap,|request|Request::Begin{request,launch:operation,phase:Phase::EnvironmentView,offset:0,length:0,control,input:Some(environment.reference),source:None},execute)}?;
            ordinary(reply,Some(key))?;
            unsafe{transfer_bytes(heap,header,operation,control,buffer,window,length,Phase::EnvironmentChunk,environment.bytes.len(),|offset,out|{out.copy_from_slice(&environment.bytes[offset..offset+out.len()]);Ok(out.len())},key,execute)}?;
        }
        let mut index = 0;
        while let Some(source) = owner
            .ordinary_source(operation, index)
            .map_err(Error::Owner)?
        {
            let reply = unsafe {
                frame(
                    heap,
                    |request| Request::Begin {
                        request,
                        launch: operation,
                        phase: Phase::SourceMove,
                        offset: index as u64,
                        length: 0,
                        control,
                        input: None,
                        source: Some(source),
                    },
                    execute,
                )
            }?;
            // A known provider Reply and actual Invocation Close follow successful Receive.
            // Even provider rejection has consumed the Move; never use the sender handle again.
            owner
                .ordinary_source_moved(operation, index, source)
                .map_err(Error::Owner)?;
            ordinary(reply, Some(key))?;
            index += 1;
        }
        let reply = unsafe {
            frame(
                heap,
                |request| Request::Begin {
                    request,
                    launch: operation,
                    phase: Phase::Finalize,
                    offset: 0,
                    length: 0,
                    control,
                    input: None,
                    source: None,
                },
                execute,
            )
        }?;
        if let Reply::OrdinaryPrepared {
            creator_key: prepared_key,
            address_space,
            metadata,
        } = reply
        {
            if !accept_prepared {
                return Err(Error::Input);
            }
            let _ = key; // The full header key is rechecked by consume_prepared_with.
            prepared = Some(OrdinaryPrepared {
                creator_key: prepared_key,
                address_space,
                metadata,
            });
            return Ok(());
        }
        let (_, state) = ordinary(reply, Some(key))?;
        // This finite MM probe already starts same-key cancellation during Finalize.
        // A known Reply may report its progress or completed cleanup; the original
        // held Cancel loop below still obtains the terminal result before LA Close.
        if !matches!(
            state,
            State::Building | State::Closing | State::Settled | State::NoCreator
        ) {
            return Err(Error::Input);
        }
        Ok(())
    })();
    // A known provider frame already closed its Invocation. A locally rejected request can
    // release its exact descriptor only with the original client's no-Start proof. An unknown
    // transport still owns its custody and must never switch to a fresh cleanup Invocation.
    if let Err(error) = send {
        if !matches!(error, Error::Provider(_)) {
            let retired = match heap.pending_request() {
                Some(request @ MmSystemMemoryRequest::Ordinary(_)) => {
                    unsafe { heap.retire_unstarted_ordinary_with(request, execute) }
                        .map_err(Error::Heap)?
                }
                _ => false,
            };
            if !retired {
                return Err(error);
            }
        }
    }
    if let Some(prepared) = prepared {
        retain_prepared(prepared);
    }
    execute(TrapCall::close_control_buffer(control).map_err(kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
        .map_err(Error::Kernel)?;
    // This clear is possible only with idle original MM stream after known Invocation closure.
    // Held cleanup can reap beyond the old launch end; it never issues another Begin.
    heap.set_outer_deadline(None).map_err(Error::Heap)?;
    if let Some(prepared) = prepared {
        return Ok(Delivery::Prepared(prepared));
    }
    // A failed Header may have lost the actual Validate result. Only this caller's real
    // Query Reply can recover its retained key; absent/refused is never a terminal fact.
    if creator_key.is_none() {
        for _ in 0..MAX_POLLS {
            let reply = unsafe {
                frame(
                    heap,
                    |request| Request::Query {
                        request,
                        launch: operation,
                    },
                    execute,
                )
            }?;
            match ordinary(reply, None) {
                Ok((_, State::Prepared | State::Transferred)) => return Err(Error::Input),
                Ok((key, _)) => {
                    owner.ordinary_key(operation, key).map_err(Error::Owner)?;
                    creator_key = Some(key);
                    break;
                }
                Err(Error::Provider(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    let key = creator_key.ok_or(Error::Pending)?;
    for _ in 0..MAX_POLLS {
        let reply = unsafe {
            frame(
                heap,
                |request| Request::Cancel {
                    request,
                    launch: operation,
                },
                execute,
            )
        }?;
        match ordinary(reply, Some(key)) {
            Ok((_, state @ (State::Settled | State::NoCreator))) => {
                return Ok(Delivery::Terminal(Terminal {
                    creator_key: key,
                    authority: header.caller_local_la,
                    state,
                }))
            }
            Ok((_, State::Closing | State::Building | State::Checked | State::Receiving)) => {}
            Ok((_, State::Prepared | State::Transferred)) => return Err(Error::Input),
            Err(Error::Provider(shared::memory_service::MmSystemMemoryProviderStatus::Pending)) => {
            }
            Err(error) => return Err(error),
        }
    }
    Err(Error::Pending)
}

/// Complete the original MM stream and return either its true terminal receipt or the two
/// transferred references from a successful Finalize. A Prepared result never enters Query or
/// Cancel: the caller must consume the metadata and AddressSpace through the original LA.
#[allow(clippy::too_many_arguments)]
pub unsafe fn deliver_until_prepared_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    heap: &mut NativeHeap<'_>,
    process_self: RawHandle,
    window: *mut u8,
    window_end: *mut u8,
    ordinary_buffer: &mut Option<RawHandle>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    retain_prepared: impl FnMut(OrdinaryPrepared),
) -> Result<Delivery, Error> {
    unsafe {
        deliver_inner_with(
            owner,
            operation,
            heap,
            process_self,
            window,
            window_end,
            ordinary_buffer,
            execute,
            true,
            retain_prepared,
        )
    }
}

/// Compatibility path for callers that intentionally drive same-key physical cancellation.
#[allow(clippy::too_many_arguments)]
pub unsafe fn deliver_and_cancel_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    heap: &mut NativeHeap<'_>,
    process_self: RawHandle,
    window: *mut u8,
    window_end: *mut u8,
    ordinary_buffer: &mut Option<RawHandle>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Terminal, Error> {
    match unsafe {
        deliver_inner_with(
            owner,
            operation,
            heap,
            process_self,
            window,
            window_end,
            ordinary_buffer,
            execute,
            false,
            |_| {},
        )
    }? {
        Delivery::Terminal(terminal) => Ok(terminal),
        Delivery::Prepared(_) => Err(Error::Input),
    }
}

/// Finish still-local Source and LA custody only after this launch's known MM terminal. Do not
/// hold the mutable global HEAP while retiring the owner's Vec storage.
pub unsafe fn close_local_custody_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    terminal: Terminal,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    if !matches!(terminal.state, State::Settled | State::NoCreator) {
        return Err(Error::Input);
    }
    if owner
        .ordinary_creator_key(operation)
        .map_err(Error::Owner)?
        != Some(terminal.creator_key)
        || owner
            .ordinary_inputs(operation)
            .map_err(Error::Owner)?
            .1
            .caller_local_la
            != terminal.authority
    {
        return Err(Error::Input);
    }
    while let Some((index, source)) = owner
        .ordinary_unmoved_source(operation)
        .map_err(Error::Owner)?
    {
        execute(TrapCall::close_source(source).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(Error::Kernel)?;
        owner
            .ordinary_source_closed(operation, index, source)
            .map_err(Error::Owner)?;
    }
    if let Some(reference)=owner.launch_environment(operation).map_err(Error::Owner)?.map(|e|e.reference).filter(|r|*r!=RawHandle::INVALID){
        execute(TrapCall::close_service_reference(reference).map_err(kernel)?).and_then(KernelCallSuccess::expect_empty).map_err(Error::Kernel)?;
        owner.ordinary_environment_closed(operation,reference).map_err(Error::Owner)?;
    }
    if !owner.retains_launch_authority(operation).map_err(Error::Owner)? {
        execute(TrapCall::close_system_launch_authority(terminal.authority).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty).map_err(Error::Kernel)?;
    }
    owner
        .ordinary_closed(operation, terminal.creator_key, terminal.authority)
        .map_err(Error::Owner)
}

fn start_prepare_descriptor(words: [u64; 11], address_space: RawHandle) -> [u8; 160] {
    let mut bytes = [0; 160];
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 11,
        attachment_count: 1,
        words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        attachments_offset: (InvocationDescriptorHeader::BYTE_LEN + 11 * 8) as u32,
        total_bytes: bytes.len() as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    for (index, word) in words.into_iter().enumerate() {
        let offset = InvocationDescriptorHeader::BYTE_LEN + index * 8;
        bytes[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
    }
    let attachment = HandleAttachment {
        handle: address_space,
        rights: 0,
        deadline_ticks: 0,
        operation_budget_ceiling: 0,
        deadline_epoch: 0,
        transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0,
        reserved: 0,
    };
    let offset = InvocationDescriptorHeader::BYTE_LEN + 11 * 8;
    bytes[offset..].copy_from_slice(&attachment.to_le_bytes());
    bytes
}

fn prepared_metadata_matches_header(
    prepared: OrdinaryPrepared,
    header: shared::memory_service::MmOrdinaryHeader,
    operation: u64,
    metadata: MmOrdinaryPreparedMetadata,
) -> bool {
    metadata.creator_key == prepared.creator_key
        && metadata.creator_key != 0
        && metadata.start_words[0] == header.package_instance
        && metadata.start_words[1] == operation
        && metadata.start_words[2] == header.assembly_revision
}

/// Consume the successful Finalize pair through the exact original LA. The returned handles
/// are local observations retained for PM's exact-permit Start path; this function never calls
/// StartCommit. Once StartPrepare succeeds, the MM creator has transferred the AS and must not
/// be cancelled by the assembler.
#[allow(clippy::too_many_arguments)]
pub unsafe fn consume_prepared_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    prepared: OrdinaryPrepared,
    process_self: RawHandle,
    window: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    mut retain_started: impl FnMut(StartedOrdinary),
) -> Result<(), Error> {
    let (_, header) = owner.ordinary_inputs(operation).map_err(Error::Owner)?;
    let key = owner
        .ordinary_creator_key(operation)
        .map_err(Error::Owner)?;
    if key != Some(prepared.creator_key)
        || prepared.creator_key == 0
        || prepared
            .address_space
            .decode()
            .is_none_or(|p| p.kind != HandleType::AddressSpace)
        || prepared
            .metadata
            .decode()
            .is_none_or(|p| p.kind != HandleType::Buffer)
        || header
            .caller_local_la
            .decode()
            .is_none_or(|p| p.kind != HandleType::LaunchAuthority)
        || (window as usize) % 4096 != 0
    {
        if prepared
            .metadata
            .decode()
            .is_some_and(|p| p.kind == HandleType::Buffer)
        {
            let _ = execute(TrapCall::close_control_buffer(prepared.metadata).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty);
        }
        if prepared
            .address_space
            .decode()
            .is_some_and(|p| p.kind == HandleType::AddressSpace)
        {
            let _ = execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty);
        }
        return Err(Error::Input);
    }
    // The original checked Assembly and Header are still in the sole local owner. Bind all
    // caller-supplied metadata identity fields back to those facts before constructing a Move.
    let mut bytes = [0u8; shared::memory_service::MM_ORDINARY_PREPARED_METADATA_BYTES];
    let read = execute(
        TrapCall::read_buffer_control(
            prepared.metadata,
            window as u64,
            0,
            bytes.len(),
            header.outer_end,
        )
        .map_err(kernel)?,
    )
    .and_then(|result| result.expect_buffer_control_read(bytes.len()));
    if let Err(error) = read {
        if let Ok(call) = TrapCall::close_control_buffer(prepared.metadata) {
            let _ = execute(call).and_then(KernelCallSuccess::expect_empty);
        }
        if let Ok(call) = TrapCall::close_address_space(prepared.address_space) {
            let _ = execute(call).and_then(KernelCallSuccess::expect_empty);
        }
        return Err(Error::Kernel(error));
    }
    unsafe { core::ptr::copy_nonoverlapping(window, bytes.as_mut_ptr(), bytes.len()) };

    // Close the unique moved metadata Buffer after the read, regardless of decode outcome.
    let metadata_close = match TrapCall::close_control_buffer(prepared.metadata) {
        Ok(call) => execute(call)
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(Error::Kernel),
        Err(status) => Err(kernel(status)),
    };
    if let Err(error) = metadata_close {
        if let Ok(call) = TrapCall::close_address_space(prepared.address_space) {
            let _ = execute(call).and_then(KernelCallSuccess::expect_empty);
        }
        return Err(error);
    }
    let metadata = match MmOrdinaryPreparedMetadata::decode(&bytes) {
        Ok(metadata) => metadata,
        Err(_) => {
            execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(Error::Kernel)?;
            return Err(Error::Input);
        }
    };
    let words = metadata.start_words;
    if !prepared_metadata_matches_header(prepared, header, operation, metadata) {
        execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(Error::Kernel)?;
        return Err(Error::Input);
    }
    // `metadata.address_space` belongs to MemoryControl's arena namespace; the moved raw
    // AddressSpace handle is caller-local and its slot/generation are intentionally unrelated.
    // The original kernel MM→LA owner proof, followed by LA's actual handle resolution, binds
    // these facts. Reinterpreting one namespace as the other would reject valid moves.
    if owner
        .ordinary_unmoved_source(operation)
        .map_err(Error::Owner)?
        .is_some()
    {
        execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(Error::Kernel)?;
        return Err(Error::Input);
    }

    let descriptor_bytes = start_prepare_descriptor(words, prepared.address_space);
    let snapshot_call = TrapCall::snapshot_control_buffer(
        process_self,
        descriptor_bytes.as_ptr() as u64,
        descriptor_bytes.len() as u64,
        header.outer_end,
    )
    .map_err(kernel);
    let descriptor_snapshot = match snapshot_call {
        Ok(call) => execute(call),
        Err(error) => {
            execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(Error::Kernel)?;
            return Err(error);
        }
    }
    .and_then(|result| {
        ControlBufferSnapshot::from_call_success(result, descriptor_bytes.len() as u64)
    });
    let descriptor = match descriptor_snapshot {
        Ok(snapshot) => snapshot.handle(),
        Err(error) => {
            execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(Error::Kernel)?;
            return Err(Error::Kernel(error));
        }
    };
    let prepare_call =
        TrapCall::start_prepare(header.caller_local_la, descriptor, header.outer_end);
    let result = match prepare_call {
        Ok(call) => execute(call),
        Err(status) => Err(KernelCallError::Kernel(status)),
    };
    let started = match result {
        Ok(result) => match runtime_native::trap::StartPrepareResult::from_call_success(result) {
            Ok(result) => {
                let plan = owner.launch_initial_plan(operation).map_err(Error::Owner)?;
                StartedOrdinary {
                    process: result.process(),
                    permit: result.permit(),
                    operation,
                    plan,
                    rpc_end:header.outer_end,
                    checked_target: Some(owner.launch_checked_target(operation).map_err(Error::Owner)?),
                    initial_handles: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
                    provider_client_selectors: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
                    namespace_provider: owner.namespace_provider(),
                    namespace: None,
                    factory_descriptor: None,
                    factory_phase: NamespaceFactoryPhase::Snapshot,
                    frozen_call: None,
                    frozen_success: None,
                }
            },
            Err(error) => {
                let _ = execute(TrapCall::close_control_buffer(descriptor).map_err(kernel)?);
                return Err(Error::Kernel(error));
            }
        },
        Err(error) => {
            execute(TrapCall::close_control_buffer(descriptor).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(Error::Kernel)?;
            // A reported kernel rejection is atomic under StartPrepare's existing contract;
            // the caller still owns this AS observation and can close it through the true owner.
            execute(TrapCall::close_address_space(prepared.address_space).map_err(kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(Error::Kernel)?;
            return Err(Error::Kernel(error));
        }
    };
    // Publish the pair into the caller's retained owner before any cleanup can fail. StartPrepare
    // already consumed the AS Move, so the pair remains the exact continuation on cleanup error.
    retain_started(started);
    execute(TrapCall::close_control_buffer(descriptor).map_err(kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
        .map_err(Error::Kernel)?;
    Ok(())
}

#[cfg(test)]
mod prepared_metadata_identity_tests {
    use super::*;

    #[test]
    fn checked_named_endpoint_source_is_duplicated_then_moved_in_the_original_pm_descriptor() {
        use shared::kernel_abi::{decode_request, DecodedKernelRequest, InvokeMode};
        #[repr(align(4096))]
        struct Scratch([u8; 8192]);
        let mut scratch = Scratch([0; 8192]);
        let page = scratch.0.as_mut_ptr();
        let raw = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let plan = shared::namespace::CoreInitialPlan::new(
            shared::startup_abi::EntryContractId::new([0x81; 16]).unwrap(), 0, 1,
            shared::kernel_abi::AbsoluteDeadline::new(900, 1)).unwrap()
            .with_initial_handles(&[shared::namespace::InitialHandleSpec::new(
                3, HandleType::Endpoint, shared::kernel_abi::ENDPOINT_RIGHT_INVOKE).unwrap()]).unwrap();
        let mut started = StartedOrdinary {
            process: raw(12, HandleType::Process), permit: raw(13, HandleType::StartPermit),
            operation: 7, plan, rpc_end:plan.deadline(),checked_target: Some(([0x31; 32], 2)),
            initial_handles: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            provider_client_selectors: [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            namespace_provider: raw(7, HandleType::Endpoint),
            namespace: Some(raw(14, HandleType::Namespace)), factory_descriptor: None,
            factory_phase: NamespaceFactoryPhase::Ready, frozen_call: None, frozen_success: None,
        };
        let source = packaging::qemu_virt_m1_c3::m1_ordinary_named_grant_sources()[1];
        let duplicate = raw(20, HandleType::Endpoint);
        let snapshot = raw(21, HandleType::Buffer);
        let invocation = raw(22, HandleType::Invocation);
        let process_self = raw(0, HandleType::Process);
        let pm = shared::system_boot::assembler_pm_start_handle();
        let mut pm_descriptor = alloc::vec::Vec::new();
        let mut duplicate_calls = 0;
        let mut execute = |call: TrapCall| {
            let DecodedKernelRequest::CapInvoke(request) =
                decode_request(call.call() as u64, call.words()).unwrap() else { panic!() };
            let result = match request.control.operation() {
                shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
                    if request.target == process_self => {
                    let bytes = unsafe { core::slice::from_raw_parts(
                        request.inline_words[0] as *const u8, request.inline_words[1] as usize) };
                    if duplicate_calls != 0 { pm_descriptor.extend_from_slice(bytes); }
                    [snapshot.raw(), bytes.len() as u64, 0]
                }
                shared::kernel_abi::META_OPERATION_DUPLICATE => {
                    assert_eq!(request.target, raw(source.source_slot, source.kind));
                    duplicate_calls += 1;
                    [duplicate.raw(), 0, 0]
                }
                shared::kernel_abi::META_OPERATION_CLOSE if request.target == snapshot => [0; 3],
                shared::process_service::START_ORDINARY if request.target == pm => {
                    assert_eq!(request.control.mode(), InvokeMode::Start);
                    assert_eq!(request.control.attachment_count(), 3);
                    [invocation.raw(), 0, 0]
                }
                _ => panic!("unexpected call {request:?}"),
            };
            Ok(KernelCallSuccess { words: result })
        };
        unsafe {
            create_service_endpoints_from_checked_with(&mut started, process_self,
                page, page.add(8192), &[], &[], &[(3, source)], &[], |_, _| unreachable!(),
                &mut execute).unwrap();
        }
        assert_eq!(started.initial_handles[0], duplicate);
        let (expected, count) = shared::process_service::encode_start_ordinary_initial_move_descriptor(
            started.permit, started.namespace.unwrap(), &[duplicate], plan).unwrap();
        let mut retained = None;
        unsafe { start_through_pm_with(&mut started, pm, 0, process_self, page,
            &mut execute, |pending| retained = Some(pending)).unwrap(); }
        assert_eq!(pm_descriptor, expected[..count]);
        assert_eq!(duplicate_calls, 1);
        assert_eq!(retained.unwrap().invocation, invocation);
        assert_eq!(started.factory_phase, NamespaceFactoryPhase::PmStarted);
        assert!(started.initial_handles.iter().all(|handle| *handle == RawHandle::INVALID));
    }

    #[test]
    fn local_address_space_handle_is_not_the_memory_control_arena_identity() {
        let address_space = RawHandle::new(3, 8, HandleType::AddressSpace).unwrap();
        let arena_identity =
            shared::kernel_abi::MemoryControlAddressSpaceIdentity::new(901, 17).unwrap();
        assert_ne!(address_space.decode().unwrap().slot, arena_identity.slot());
        assert_ne!(
            address_space.decode().unwrap().generation,
            arena_identity.generation()
        );

        let prepared = OrdinaryPrepared {
            creator_key: 91,
            address_space,
            metadata: RawHandle::new(4, 2, HandleType::Buffer).unwrap(),
        };
        let header = shared::memory_service::MmOrdinaryHeader {
            caller_local_la: RawHandle::new(5, 2, HandleType::LaunchAuthority).unwrap(),
            assembly_revision: 12,
            package_instance: 22,
            outer_end: shared::kernel_abi::AbsoluteDeadline::new(100, 1),
            catalog_bytes: 1,
            record_bytes: 1,
            source_bytes: 1,
            package_bytes: 1,
            startup_bytes: 128,
            startup_digest: shared::package_manifest::object_hash(
                &shared::startup_abi::encode_no_environment_header(
                    shared::startup_abi::EntryContractId::new([0x77; 16]).unwrap())),
            target: [1; shared::native_action::TARGET_BYTES],
        };
        let metadata = MmOrdinaryPreparedMetadata {
            creator_key: 91,
            address_space: arena_identity,
            seal_generation: 7,
            layout_generation: 9,
            start_words: [
                22,
                44,
                12,
                u64::from(shared::kernel_abi::KERNEL_ABI_REVISION)
                    | (u64::from(shared::kernel_abi::ExecutionClass::NativeRv64Integer as u32)
                        << 32),
                3,
                0,
                5,
                0,
                0,
                0,
                0,
            ],
        };
        assert!(metadata.validate().is_ok());
        assert!(prepared_metadata_matches_header(
            prepared, header, 44, metadata
        ));
    }
}

#[cfg(test)]
mod pm_terminal_gate_tests {
    use super::*;

    fn invocation(phase: PmInvocationPhase) -> PmOrdinaryInvocation {
        PmOrdinaryInvocation {
            process: RawHandle::INVALID,
            invocation: RawHandle::INVALID,
            readiness_sequence: 0,
            phase,
            frozen_call: None,
            frozen_error: None,
        }
    }

    #[test]
    fn local_authority_close_requires_a_decoded_and_closed_pm_result() {
        use shared::process_service::StartOrdinaryStatus as Status;
        let started = shared::process_service::StartOrdinaryReply::from_words([Status::Started as u64, 9]).unwrap();
        assert_eq!(
            pm_terminal_status(invocation(PmInvocationPhase::Waiting)),
            None
        );
        assert_eq!(
            pm_terminal_status(invocation(PmInvocationPhase::Terminal)),
            None
        );
        assert_eq!(
            pm_terminal_status(invocation(PmInvocationPhase::ResultTaken(Some(
                started,
            )))),
            None
        );
        assert_eq!(pm_terminal_reply(invocation(PmInvocationPhase::ResultTaken(Some(started)))), None);
        assert_eq!(
            pm_terminal_status(invocation(PmInvocationPhase::Closed(None))),
            None
        );
        assert_eq!(
            pm_terminal_status(invocation(PmInvocationPhase::Closed(
                Some(started)
            ))),
            Some(Status::Started)
        );
        assert_eq!(pm_terminal_reply(invocation(PmInvocationPhase::Closed(Some(started)))).unwrap().lifecycle_epoch(), Some(9));
        assert!(pm_status_releases_start_authority(Status::Started));
        assert!(pm_status_releases_start_authority(Status::TargetFailed));
        assert!(!pm_status_releases_start_authority(Status::InvalidRequest));
        assert!(!pm_status_releases_start_authority(Status::NotAuthorized));
    }
}

/// Retire the original local LA and launch selector after the returned Process/StartPermit pair
/// has been stored by the caller. Sources are already moved by the successful MM Finalize.
pub unsafe fn close_prepared_local_authority_with(
    owner: &mut RuntimeAssemblyOwner,
    operation: u64,
    creator_key: u64,
    authority: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    if let Some(reference)=owner.launch_environment(operation).map_err(Error::Owner)?.map(|input|input.reference)
        .filter(|reference|*reference!=RawHandle::INVALID){
        execute(TrapCall::close_service_reference(reference).map_err(kernel)?).and_then(KernelCallSuccess::expect_empty).map_err(Error::Kernel)?;
        owner.ordinary_environment_closed(operation,reference).map_err(Error::Owner)?;
    }
    if !owner.retains_launch_authority(operation).map_err(Error::Owner)? {
        execute(TrapCall::close_system_launch_authority(authority).map_err(kernel)?)
            .and_then(KernelCallSuccess::expect_empty).map_err(Error::Kernel)?;
    }
    owner
        .ordinary_closed(operation, creator_key, authority)
        .map_err(Error::Owner)
}

/// Run the same Prepared permit's weakly memoized Namespace factory transaction. The descriptor
/// is materialized in the caller's static ordinary page, and every uncertain syscall freezes
/// the exact call and all still-local capabilities in `StartedOrdinary`.
pub unsafe fn create_namespace_for_started_with(
    started: &mut StartedOrdinary,
    process_self: RawHandle,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, Error> {
    if started.frozen_call.is_some() || started.factory_phase == NamespaceFactoryPhase::Frozen {
        return Err(Error::Pending);
    }
    if process_self.decode().is_none_or(|parts| parts.kind != HandleType::Process)
        || page.is_null()
        || page as usize % 4096 != 0
        || started.namespace_provider.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint)
    {
        return Err(Error::Input);
    }
    loop {
        match started.factory_phase {
            NamespaceFactoryPhase::Snapshot => {
                let request = shared::namespace::FactoryRequest::new(
                    started.namespace_provider,
                    started.operation,
                    started.plan,
                ).ok_or(Error::Input)?;
                let request = match started.checked_target {
                    Some((source, instance)) => request.with_checked_target(source, instance).ok_or(Error::Input)?,
                    None => request,
                };
                let bytes = request.encode_descriptor();
                unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), page, bytes.len()) };
                let call = TrapCall::snapshot_control_buffer(
                    process_self,
                    page as u64,
                    bytes.len() as u64,
                    started.rpc_end,
                ).map_err(kernel)?;
                started.frozen_call = Some(call);
                let result = match execute(call) {
                    Ok(result) => result,
                    Err(error) => {
                        started.factory_phase = NamespaceFactoryPhase::Frozen;
                        return Err(Error::Kernel(error));
                    }
                };
                match ControlBufferSnapshot::from_call_success(result, bytes.len() as u64) {
                    Ok(snapshot) => {
                        started.frozen_call = None;
                        started.factory_descriptor = Some(snapshot.handle());
                        started.factory_phase = NamespaceFactoryPhase::Create;
                    }
                    Err(error) => {
                        started.frozen_success = Some(result.words);
                        started.factory_phase = NamespaceFactoryPhase::Frozen;
                        return Err(Error::Kernel(error));
                    }
                }
            }
            NamespaceFactoryPhase::Create => {
                let descriptor = started.factory_descriptor.ok_or(Error::Input)?;
                let call = TrapCall::start_permit_create_namespace(
                    started.permit,
                    descriptor,
                    started.rpc_end,
                ).map_err(kernel)?;
                started.frozen_call = Some(call);
                let result = match execute(call) {
                    Ok(result) => result,
                    Err(error) => {
                        started.factory_phase = NamespaceFactoryPhase::Frozen;
                        return Err(Error::Kernel(error));
                    }
                };
                let namespace = RawHandle::from_raw_unchecked(result.words[0]);
                if result.words[1..] != [0, 0]
                    || namespace.decode().is_none_or(|parts| parts.kind != HandleType::Namespace)
                {
                    started.frozen_success = Some(result.words);
                    started.factory_phase = NamespaceFactoryPhase::Frozen;
                    return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess));
                }
                started.frozen_call = None;
                started.namespace = Some(namespace);
                started.factory_phase = NamespaceFactoryPhase::CloseDescriptor;
            }
            NamespaceFactoryPhase::CloseDescriptor => {
                let descriptor = started.factory_descriptor.ok_or(Error::Input)?;
                let call = TrapCall::close_control_buffer(descriptor).map_err(kernel)?;
                started.frozen_call = Some(call);
                match execute(call).and_then(KernelCallSuccess::expect_empty) {
                    Ok(()) => {
                        started.frozen_call = None;
                        started.factory_descriptor = None;
                        started.factory_phase = NamespaceFactoryPhase::Ready;
                    }
                    Err(error) => {
                        started.factory_phase = NamespaceFactoryPhase::Frozen;
                        return Err(Error::Kernel(error));
                    }
                }
            }
            NamespaceFactoryPhase::Ready => return started.namespace.ok_or(Error::Input),
            NamespaceFactoryPhase::PmStarted => return Err(Error::Input),
            NamespaceFactoryPhase::Frozen => return Err(Error::Pending),
        }
    }
}

/// Materialize the checked generic ServiceProvider and ServiceClient sources into this exact
/// Prepared target before its original PM Move. The policy bytes live beside the immutable
/// descriptor in the assembler's fixed two-page window; no temporary heap buffer is needed.
pub unsafe fn create_service_endpoints_for_started_with(
    started: &mut StartedOrdinary,
    owner: &mut RuntimeAssemblyOwner,
    process_self: RawHandle,
    page: *mut u8,
    window_end: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    let operation = started.operation;
    let (selectors, selector_count) = {
        let providers = owner.launch_providers(operation).map_err(Error::Owner)?;
        let clients = owner.launch_service_clients(operation).map_err(Error::Owner)?;
        let named_grants = owner.launch_named_grants(operation).map_err(Error::Owner)?;
        let caller_endpoints=owner.launch_caller_endpoints(operation).map_err(Error::Owner)?;
        unsafe {
            create_service_endpoints_from_checked_with(
                started,
                process_self,
                page,
                window_end,
                providers,
                clients,
                named_grants,
                &caller_endpoints,
                |provider_instance, provider_slot| owner.launch_service_provider_client(
                    operation, provider_instance, provider_slot,
                ),
                execute,
            )
        }?
    };
    if selector_count != 0 {
        owner.bind_launch_provider_client_endpoints(operation, &selectors[..selector_count])
            .map_err(Error::Owner)?;
    }
    Ok(())
}

/// Inner borrowed-data path; keeping it inside this crate avoids exposing private collector data
/// through the user-facing RuntimeAssemblyOwner API.
unsafe fn create_service_endpoints_from_checked_with(
    started: &mut StartedOrdinary,
    process_self: RawHandle,
    page: *mut u8,
    window_end: *mut u8,
    providers: &[crate::assembler_catalog::CollectedProvider],
    clients: &[crate::assembler_catalog::CollectedServiceClient],
    named_grants: &[(u32, shared::boot_native_source::NamedGrantSource)],
    caller_endpoints:&[(u32,RawHandle)],
    mut provider_client_selector: impl FnMut(u16, u32) -> Result<RawHandle, RuntimeError>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<([RawHandle; shared::namespace::MAX_INITIAL_EXTRAS], usize), Error> {
    use shared::{
        invocation_policy::{encode_invocation_policy_rule, invocation_policy_rules_are_canonical,
            INVOCATION_POLICY_RULE_CANONICAL_BYTES, MAX_INVOCATION_POLICY_RULES_PER_SET},
        kernel_abi::{GrantRestriction, ENDPOINT_RIGHT_INVOKE, ENDPOINT_RIGHT_SEND},
        ordinary_endpoint::{CreateEndpointRequest, CREATE_ENDPOINT_DESCRIPTOR_BYTES},
    };
    if started.frozen_call.is_some() || started.factory_phase != NamespaceFactoryPhase::Ready
        || process_self.decode().is_none_or(|parts| parts.kind != HandleType::Process)
        || page.is_null() || page as usize % 4096 != 0 || window_end as usize <= page as usize
        || providers.len() > shared::namespace::MAX_INITIAL_EXTRAS
        || providers.len() + clients.len() + named_grants.iter()
            .filter(|(_, source)| source.kind == HandleType::Endpoint).count()
                +caller_endpoints.len()> started.plan.moved_extra_count()
        || started.provider_client_selectors.iter().any(|raw| *raw != RawHandle::INVALID)
    { return Err(Error::Input); }
    let window_bytes = window_end as usize - page as usize;
    let deadline = started.rpc_end;
    let mut selectors = [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS];

    for (index, provider) in providers.iter().enumerate() {
        let spec = (0..started.plan.moved_extra_count())
            .filter_map(|extra| started.plan.moved_extra(extra))
            .find(|spec| spec.slot == provider.target_slot)
            .ok_or(Error::Input)?;
        if spec.kind != HandleType::Endpoint
            || provider.client_rights == 0
            || provider.client_rights & !(ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND) != 0
            || providers[..index].iter().any(|previous| previous.target_slot == provider.target_slot)
        { return Err(Error::Input); }
    }
    for (index, client) in clients.iter().enumerate() {
        let spec = (0..started.plan.moved_extra_count())
            .filter_map(|extra| started.plan.moved_extra(extra))
            .find(|spec| spec.slot == client.target_slot)
            .ok_or(Error::Input)?;
        if spec.kind != HandleType::Endpoint || spec.rights == 0
            || spec.rights & !(ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND) != 0
            || providers.iter().any(|provider| provider.target_slot == client.target_slot)
            || clients[..index].iter().any(|previous| previous.target_slot == client.target_slot)
        { return Err(Error::Input); }
    }

    for (index, provider) in providers.iter().enumerate() {
        if provider.effective.len() > MAX_INVOCATION_POLICY_RULES_PER_SET
            || !invocation_policy_rules_are_canonical(&provider.effective)
        { return Err(Error::Input); }
        let rules_bytes = provider.effective.len().checked_mul(INVOCATION_POLICY_RULE_CANONICAL_BYTES)
            .ok_or(Error::Capacity)?;
        let descriptor_total = CREATE_ENDPOINT_DESCRIPTOR_BYTES.checked_add(rules_bytes)
            .ok_or(Error::Capacity)?;
        if descriptor_total > window_bytes { return Err(Error::Capacity); }
        let policy_va = (page as u64).checked_add(CREATE_ENDPOINT_DESCRIPTOR_BYTES as u64)
            .ok_or(Error::Input)?;
        // The operation-set value is only the stable policy lookup key; full identity remains
        // the checked interface tuple plus the canonical policy registry digest in the kernel.
        let operation_set_id = u64::from_le_bytes(provider.contract_digest[..8].try_into().unwrap()).max(1);
        let request = CreateEndpointRequest::new(provider.target_slot, provider.interface_id,
            provider.interface_revision, operation_set_id, 1, provider.client_rights, policy_va,
            u32::try_from(provider.effective.len()).map_err(|_| Error::Capacity)?)
            .ok_or(Error::Input)?;
        let bytes = request.encode_descriptor().ok_or(Error::Input)?;
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), page, bytes.len()) };
        let mut offset = CREATE_ENDPOINT_DESCRIPTOR_BYTES;
        for rule in &provider.effective {
            let encoded = encode_invocation_policy_rule(*rule).ok_or(Error::Input)?;
            unsafe { core::ptr::copy_nonoverlapping(encoded.as_ptr(), page.add(offset), encoded.len()) };
            offset += encoded.len();
        }
        // The immutable Control Buffer is exactly the fixed 112-byte descriptor. The kernel
        // reads the canonical rule tail from policy_va while this same static window stays fixed.
        let snapshot = TrapCall::snapshot_control_buffer(process_self, page as u64,
            CREATE_ENDPOINT_DESCRIPTOR_BYTES as u64, deadline).map_err(kernel)?;
        started.frozen_call = Some(snapshot);
        let snapshot_result = match execute(snapshot) {
            Ok(result) => result,
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        };
        let descriptor = match ControlBufferSnapshot::from_call_success(snapshot_result,
            CREATE_ENDPOINT_DESCRIPTOR_BYTES as u64) {
            Ok(snapshot) => { started.frozen_call = None; snapshot.handle() }
            Err(error) => {
                started.frozen_success = Some(snapshot_result.words);
                started.factory_phase = NamespaceFactoryPhase::Frozen;
                return Err(Error::Kernel(error));
            }
        };
        started.factory_descriptor = Some(descriptor);
        let call = TrapCall::start_permit_create_endpoint(started.permit, descriptor, deadline).map_err(kernel)?;
        started.frozen_call = Some(call);
        let result = match execute(call) {
            Ok(result) => result,
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        };
        let [provider_raw, client_raw, reserved] = result.words;
        let provider_handle = RawHandle::from_raw_unchecked(provider_raw);
        let client_handle = RawHandle::from_raw_unchecked(client_raw);
        if reserved != 0 || provider_handle == client_handle
            || provider_handle.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint)
            || client_handle.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint)
        {
            started.frozen_success = Some(result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        started.frozen_call = None;
        if let Err(error) = started.bind_initial_handle(provider.target_slot, provider_handle) {
            started.frozen_success = Some(result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(error);
        }
        started.provider_client_selectors[index] = client_handle;
        selectors[index] = client_handle;
        let close = TrapCall::close_control_buffer(descriptor).map_err(kernel)?;
        started.frozen_call = Some(close);
        match execute(close).and_then(KernelCallSuccess::expect_empty) {
            Ok(()) => { started.frozen_call = None; started.factory_descriptor = None; }
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        }
    }

    let checked_target = started.checked_target;
    let service_sources = clients.iter().map(|client| {
        let source = if checked_target.is_some_and(|(_, instance)| instance == client.provider_instance) {
            let provider_index = providers.iter().position(|provider|
                provider.target_slot == client.provider_slot).ok_or(Error::Input)?;
            selectors.get(provider_index).copied().filter(|raw| *raw != RawHandle::INVALID)
                .ok_or(Error::Input)?
        } else {
            provider_client_selector(client.provider_instance, client.provider_slot)
                .map_err(Error::Owner)?
        };
        Ok((client.target_slot, source))
    });
    let named_sources = named_grants.iter().filter(|(_, source)| source.kind == HandleType::Endpoint)
        .map(|(target_slot, source)| Ok((*target_slot, RawHandle::new(source.source_slot,
            shared::system_boot::BOOT_INITIAL_HANDLE_GENERATION, source.kind).ok_or(Error::Input)?)));
    for source in service_sources.chain(named_sources).chain(caller_endpoints.iter().copied().map(Ok)) {
        let (target_slot, source) = source?;
        let spec = (0..started.plan.moved_extra_count())
            .filter_map(|index| started.plan.moved_extra(index))
            .find(|spec| spec.slot == target_slot)
            .ok_or(Error::Input)?;
        if spec.kind != HandleType::Endpoint || spec.rights == 0
            || spec.rights & !(ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND) != 0
        { return Err(Error::Input); }
        if source.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint) {
            return Err(Error::Input);
        }
        let restriction = GrantRestriction {
            rights: spec.rights,
            deadline_ticks: started.plan.deadline().ticks,
            operation_budget_ceiling: spec.operation_budget,
            deadline_epoch: started.plan.deadline().clock_epoch,
            delegation_depth: 0,
            reserved: [0; 3],
        }.to_le_bytes();
        if restriction.len() > window_bytes { return Err(Error::Capacity); }
        unsafe { core::ptr::copy_nonoverlapping(restriction.as_ptr(), page, restriction.len()) };
        let snapshot = TrapCall::snapshot_control_buffer(process_self, page as u64,
            restriction.len() as u64, deadline).map_err(kernel)?;
        started.frozen_call = Some(snapshot);
        let snapshot_result = match execute(snapshot) {
            Ok(result) => result,
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        };
        let descriptor = match ControlBufferSnapshot::from_call_success(snapshot_result, restriction.len() as u64) {
            Ok(snapshot) => { started.frozen_call = None; snapshot.handle() }
            Err(error) => {
                started.frozen_success = Some(snapshot_result.words);
                started.factory_phase = NamespaceFactoryPhase::Frozen;
                return Err(Error::Kernel(error));
            }
        };
        started.factory_descriptor = Some(descriptor);
        let call = TrapCall::duplicate_endpoint(source, descriptor).map_err(kernel)?;
        started.frozen_call = Some(call);
        let result = match execute(call) {
            Ok(result) => result,
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        };
        if result.words[1..] != [0, 0] {
            started.frozen_success = Some(result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        let duplicate = RawHandle::from_raw_unchecked(result.words[0]);
        if duplicate.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint) {
            started.frozen_success = Some(result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        started.frozen_call = None;
        if let Err(error) = started.bind_initial_handle(target_slot, duplicate) {
            started.frozen_success = Some(result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(error);
        }
        let close = TrapCall::close_control_buffer(descriptor).map_err(kernel)?;
        started.frozen_call = Some(close);
        match execute(close).and_then(KernelCallSuccess::expect_empty) {
            Ok(()) => { started.frozen_call = None; started.factory_descriptor = None; }
            Err(error) => { started.factory_phase = NamespaceFactoryPhase::Frozen; return Err(Error::Kernel(error)); }
        }
    }

    if started.initial_handles[..started.plan.moved_extra_count()].iter()
        .any(|raw| *raw == RawHandle::INVALID)
    { return Err(Error::Input); }
    Ok((selectors, providers.len()))
}

/// Move the retained StartPermit to the machine-published PM endpoint and immediately retain the
/// exact reply-bearing Invocation. A successful Start consumes the permit once; retries must
/// continue through this Invocation rather than creating another request.
pub unsafe fn start_through_pm_with(
    started: &mut StartedOrdinary,
    endpoint: RawHandle,
    launcher_epoch: u64,
    process_self: RawHandle,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    mut retain_invocation: impl FnMut(PmOrdinaryInvocation),
) -> Result<(), Error> {
    if started.frozen_call.is_some()
        || started.factory_phase != NamespaceFactoryPhase::Ready
        || endpoint.decode().is_none_or(|parts| parts.kind != HandleType::Endpoint)
        || process_self.decode().is_none_or(|parts| parts.kind != HandleType::Process)
        || page.is_null()
        || page as usize % 4096 != 0
        || started.initial_handles[..started.plan.moved_extra_count()]
            .iter().any(|handle| *handle == RawHandle::INVALID)
    {
        return Err(Error::Pending);
    }
    let namespace = started.namespace.ok_or(Error::Input)?;
    let permit = started.permit;
    let (descriptor_bytes, descriptor_len) = shared::process_service::encode_start_ordinary_initial_move_descriptor(
        permit,
        namespace,
        &started.initial_handles[..started.plan.moved_extra_count()],
        started.plan,
    ).ok_or(Error::Input)?;
    unsafe { core::ptr::copy_nonoverlapping(descriptor_bytes.as_ptr(), page, descriptor_len) };
    let deadline = started.rpc_end;
    let snapshot_call = TrapCall::snapshot_control_buffer(
        process_self,
        page as u64,
        descriptor_len as u64,
        deadline,
    ).map_err(kernel)?;
    started.frozen_call = Some(snapshot_call);
    let snapshot_result = match execute(snapshot_call) {
        Ok(result) => result,
        Err(error) => {
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(error));
        }
    };
    let descriptor = match ControlBufferSnapshot::from_call_success(
        snapshot_result,
        descriptor_len as u64,
    ) {
        Ok(snapshot) => {
            started.frozen_call = None;
            snapshot.handle()
        }
        Err(error) => {
            started.frozen_success = Some(snapshot_result.words);
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(error));
        }
    };
    started.factory_descriptor = Some(descriptor);
    let start_call = TrapCall::endpoint_invoke_start(
        endpoint,
        shared::process_service::START_ORDINARY,
        1,
        [launcher_epoch, 0],
        descriptor,
        (2 + started.plan.moved_extra_count()) as u8,
        deadline,
    ).map_err(kernel)?;
    started.frozen_call = Some(start_call);
    let start = match execute(start_call) {
        Ok(result) => Ok(result),
        Err(error) => {
            started.factory_phase = NamespaceFactoryPhase::Frozen;
            return Err(Error::Kernel(error));
        }
    };
    let invocation = match start {
        Ok(result) => {
            match runtime_native::trap::InvocationStartResult::from_call_success(result) {
                Ok(result) => result.invocation(),
                Err(error) => {
                    started.frozen_success = Some(result.words);
                    started.factory_phase = NamespaceFactoryPhase::Frozen;
                    return Err(Error::Kernel(error));
                }
            }
        }
        Err(error) => return Err(Error::Kernel(error)),
    };
    started.frozen_call = None;
    // Endpoint Start has consumed the Move. Retain the exact Invocation before closing its
    // descriptor Buffer or performing any wait/result operation.
    retain_invocation(PmOrdinaryInvocation {
        process: started.process,
        invocation,
        readiness_sequence: 0,
        phase: PmInvocationPhase::Waiting,
        frozen_call: None,
        frozen_error: None,
    });
    // The PM Start is now known to have consumed all Move sources. Retain only their remote
    // PM ownership and the exact Invocation continuation before descriptor cleanup.
    started.permit = RawHandle::INVALID;
    started.namespace = None;
    started.initial_handles.fill(RawHandle::INVALID);
    let close_call = TrapCall::close_control_buffer(descriptor).map_err(kernel)?;
    started.frozen_call = Some(close_call);
    match execute(close_call).and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {
            started.frozen_call = None;
            started.factory_descriptor = None;
            started.factory_phase = NamespaceFactoryPhase::PmStarted;
        }
        Err(error) => {
            // A close uncertainty freezes this already retained PM Invocation; never issue
            // another Start or guess whether the descriptor was closed.
            return Err(Error::Kernel(error));
        }
    }
    Ok(())
}

/// Continue one PM Invocation. Deadline expiry keeps the same readiness cursor; any uncertain
/// syscall freezes its exact call and returns the original error on later entry.
pub unsafe fn finish_pm_start_invocation_with(
    mut pending: PmOrdinaryInvocation,
    local_page: *mut u8,
    deadline: shared::kernel_abi::AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    mut retain_phase: impl FnMut(PmOrdinaryInvocation),
) -> Result<shared::process_service::StartOrdinaryReply, Error> {
    if let Some(error) = pending.frozen_error {
        return Err(Error::Kernel(error));
    }
    if pending.frozen_call.is_some() {
        return Err(Error::Pending);
    }
    if pending
        .process
        .decode()
        .is_none_or(|p| p.kind != HandleType::Process)
        || pending
            .invocation
            .decode()
            .is_none_or(|p| p.kind != HandleType::Invocation)
        || local_page as usize % 4096 != 0
    {
        return Err(Error::Input);
    }
    if let PmInvocationPhase::Closed(status) = pending.phase {
        return status.ok_or(Error::Input);
    }
    if let PmInvocationPhase::ResultTaken(status) = pending.phase {
        let call = TrapCall::close_invocation(pending.invocation).map_err(kernel)?;
        pending.frozen_call = Some(call);
        retain_phase(pending);
        match execute(call).and_then(KernelCallSuccess::expect_empty) {
            Ok(()) => pending.frozen_call = None,
            Err(error) => {
                pending.frozen_error = Some(error);
                retain_phase(pending);
                return Err(Error::Kernel(error));
            }
        }
        pending.phase = PmInvocationPhase::Closed(status);
        retain_phase(pending);
        return status.ok_or(Error::Input);
    }
    if pending.phase == PmInvocationPhase::Waiting {
        let mut terminal = false;
        for _ in 0..MAX_POLLS {
            let wait = TrapCall::wait_invocation_terminal(
                pending.invocation,
                pending.readiness_sequence,
                deadline,
            )
            .map_err(kernel)?;
            pending.frozen_call = Some(wait);
            retain_phase(pending);
            let observed = match execute(wait) {
                Ok(result) => result,
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => {
                    pending.frozen_call = None;
                    retain_phase(pending);
                    return Err(Error::Pending);
                }
                Err(error) => {
                    pending.frozen_error = Some(error);
                    retain_phase(pending);
                    return Err(Error::Kernel(error));
                }
            };
            pending.frozen_call = None;
            let (index, readiness) = shared::kernel_abi::unpack_wait_observation(observed.words[2]);
            if observed.words[0] != 0
                || index != 0
                || readiness & !shared::kernel_abi::INVOCATION_TERMINAL != 0
            {
                let error = KernelCallError::NonCanonicalSuccess;
                pending.frozen_call = Some(wait);
                pending.frozen_error = Some(error);
                retain_phase(pending);
                return Err(Error::Kernel(error));
            }
            pending.readiness_sequence = observed.words[1];
            retain_phase(pending);
            if readiness & shared::kernel_abi::INVOCATION_TERMINAL != 0 {
                pending.phase = PmInvocationPhase::Terminal;
                retain_phase(pending);
                terminal = true;
                break;
            }
        }
        if !terminal {
            retain_phase(pending);
            return Err(Error::Pending);
        }
    }

    let take_call = TrapCall::invocation_take_result(
        pending.invocation,
        local_page as u64,
        shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
    )
    .map_err(kernel)?;
    pending.frozen_call = Some(take_call);
    retain_phase(pending);
    let take_result = match execute(take_call) {
        Ok(result) => result,
        Err(error) => {
            pending.frozen_error = Some(error);
            retain_phase(pending);
            return Err(Error::Kernel(error));
        }
    };
    pending.frozen_call = None;
    pending.phase = PmInvocationPhase::ResultTaken(None);
    retain_phase(pending);
    let delivery = match runtime_native::trap::InvocationTakeResultDelivery::from_call_success(
        take_result,
    ) {
        Ok(delivery) => delivery,
        Err(error) => {
            pending.frozen_call = Some(take_call);
            pending.frozen_error = Some(error);
            retain_phase(pending);
            return Err(Error::Kernel(error));
        }
    };
    if delivery.envelope_bytes() != shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_HEADER_BYTES {
        let error = KernelCallError::NonCanonicalSuccess;
        pending.frozen_call = Some(take_call);
        pending.frozen_error = Some(error);
        retain_phase(pending);
        return Err(Error::Kernel(error));
    }
    let bytes = unsafe {
        core::slice::from_raw_parts(
            local_page,
            shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_HEADER_BYTES,
        )
    };
    let envelope = shared::kernel_abi::InvocationResultEnvelope::decode(bytes)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    let reply = shared::process_service::StartOrdinaryReply::decode(&envelope).ok();
    pending.phase = PmInvocationPhase::ResultTaken(reply);
    retain_phase(pending);
    let close_call = TrapCall::close_invocation(pending.invocation).map_err(kernel)?;
    pending.frozen_call = Some(close_call);
    retain_phase(pending);
    match execute(close_call).and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => pending.frozen_call = None,
        Err(error) => {
            pending.frozen_error = Some(error);
            retain_phase(pending);
            return Err(Error::Kernel(error));
        }
    }
    pending.phase = PmInvocationPhase::Closed(reply);
    retain_phase(pending);
    reply.ok_or(Error::Input)
}
