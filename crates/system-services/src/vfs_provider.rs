//! Native E2 consumer. Directory/File authority stays in real ServiceReference objects;
//! this owner retains only its actual durable branches, never a second handle registry.
use crate::{
    boot_invocation::{self as io, RawCallError},
    vfs_runtime::{Branch, BranchStore, Error as BranchError, Reference as RawRef},
    vfs_tree::{Record, Store},
};
use alloc::{vec, vec::Vec};
use runtime_native::trap::{self, KernelCallError, KernelCallSuccess, TrapCall};
use shared::{
    caller_user_scope::UserScope,
    kernel_abi::*,
    raw_store_service::{
        RawStoreEndpointRequest as Raw, RawStoreProviderStatus, RawStoreServiceReply,
        RawStoreSessionObservation, RAW_STORE_SESSION_OBSERVATION_BYTES,
    },
    vfs_revision::{InodeKind, Scope, ScopeKind},
    vfs_service as wire,
};
#[derive(Debug)]
pub enum Error {
    Raw(RawCallError),
    Kernel(KernelCallError),
    Status(wire::Status),
}
impl From<RawCallError> for Error {
    fn from(e: RawCallError) -> Self {
        Self::Raw(e)
    }
}
impl From<KernelCallError> for Error {
    fn from(e: KernelCallError) -> Self {
        Self::Kernel(e)
    }
}
fn status(s: wire::Status) -> Error {
    Error::Status(s)
}
fn branch_error(e: BranchError<Error>) -> Error {
    match e {
        BranchError::Store(e) | BranchError::Tree(crate::vfs_tree::Error::Store(e)) => e,
        BranchError::NotFound => status(wire::Status::NotFound),
        BranchError::Exists => status(wire::Status::Exists),
        BranchError::NotDirectory => status(wire::Status::NotDirectory),
        BranchError::NotFile => status(wire::Status::NotFile),
        BranchError::NotEmpty => status(wire::Status::NotEmpty),
        BranchError::Conflict => status(wire::Status::Conflict),
        BranchError::Capacity => status(wire::Status::Capacity),
        BranchError::InvalidName | BranchError::InvalidRange => status(wire::Status::Invalid),
        _ => status(wire::Status::Unavailable),
    }
}
pub struct RawStore<'a, F> {
    pub buffer: RawHandle,
    pub page: *mut u8,
    pub store: [u8; 32],
    pub call: &'a mut F,
}
impl<F: FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>> RawStore<'_, F> {
    unsafe fn session(&mut self) -> Result<RawStoreSessionObservation, Error> {
        let r = (self.call)(Raw::DescribeSession {
            buffer_offset: 0,
            buffer: self.buffer,
        })?;
        io::raw_require_success(r)?;
        let b =
            unsafe { core::slice::from_raw_parts(self.page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        let s = RawStoreSessionObservation::from_le_bytes(b.try_into().unwrap())
            .filter(|s| r.matches_session_observation(*s) && s.store_id() == self.store)
            .ok_or(status(wire::Status::Unavailable))?;
        Ok(s)
    }
}
impl<F: FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>> Store for RawStore<'_, F> {
    type Error = Error;
    fn read(&mut self, id: [u8; 32], out: &mut [u8]) -> Result<usize, Error> {
        let (total, n) = unsafe {
            io::raw_read_object(id, out.len() as u64, self.buffer, self.page, out, self.call)
        }?;
        if total != n as u64 || shared::raw_store::raw_store_object_id(&out[..n]) != id {
            return Err(status(wire::Status::Unavailable));
        }
        Ok(n)
    }
    fn put(&mut self, b: &[u8]) -> Result<[u8; 32], Error> {
        let s = unsafe { self.session() }?;
        let id = shared::raw_store::raw_store_object_id(b);
        let mut began = false;
        let result = unsafe {
            io::raw_put_object(
                io::raw_next_operation(s.anchor_generation())?,
                id,
                b,
                self.buffer,
                self.page,
                4096,
                &mut |request| {
                    let reply = (self.call)(request)?;
                    if matches!(request, Raw::BeginObjectPut { .. }) {
                        began = reply.status() == RawStoreProviderStatus::Success;
                    }
                    Ok(reply)
                },
            )
        };
        if matches!(
            result,
            Err(RawCallError::Provider(
                RawStoreProviderStatus::ResourceExhausted
            ))
        ) && !began
        {
            return Err(status(wire::Status::Capacity));
        }
        result?;
        Ok(id)
    }
}
impl<F: FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>> BranchStore for RawStore<'_, F> {
    fn read_ref(&mut self, key: [u8; 32]) -> Result<Option<RawRef>, Error> {
        Ok(
            unsafe { io::raw_read_ref(key, self.buffer, self.page, self.call) }?
                .map(|(object, sequence)| RawRef { object, sequence }),
        )
    }
    fn publish(
        &mut self,
        key: [u8; 32],
        expected: Option<RawRef>,
        desired: [u8; 32],
    ) -> Result<Option<RawRef>, Error> {
        if self.read_ref(key)? != expected {
            return Ok(None);
        }
        let s = unsafe { self.session() }?;
        let old = expected.unwrap_or(RawRef {
            object: [0; 32],
            sequence: 0,
        });
        let r = (self.call)(Raw::CompareExchangeRef {
            operation_id: io::raw_next_operation(s.anchor_generation())?,
            ref_key: io::raw_words(key),
            expected_object_id: io::raw_words(old.object),
            expected_ref_sequence: old.sequence,
            desired_object_id: io::raw_words(desired),
        })?;
        if r.status() == RawStoreProviderStatus::Conflict {
            return Ok(None);
        }
        if r.status() == RawStoreProviderStatus::ResourceExhausted {
            return Err(status(wire::Status::Capacity));
        }
        io::raw_require_success(r)?;
        let [anchor, sequence] = r.inline_words();
        let expected = Some(RawRef {
            object: desired,
            sequence,
        });
        if anchor <= s.anchor_generation()
            || anchor == u64::MAX
            || sequence != anchor
            || self.read_ref(key)? != expected
        {
            return Err(status(wire::Status::Unavailable));
        }
        Ok(expected)
    }
}
pub struct State {
    branches: Vec<Branch>,
    next_key: u64,
    pub store: [u8; 32],
}
impl State {
    pub const fn new() -> Self {
        Self {
            branches: Vec::new(),
            next_key: 1,
            store: [0; 32],
        }
    }
    fn branch<S: BranchStore<Error = Error>>(
        &mut self,
        s: UserScope,
        store: &mut S,
    ) -> Result<&mut Branch, Error> {
        let scope = Scope {
            kind: ScopeKind::User,
            workspace: s.workspace,
            user: s.user,
            package: [0; 32],
        };
        let index = if let Some(i) = self
            .branches
            .iter()
            .position(|b| b.head().scope == scope && b.head().branch_id == 1)
        {
            i
        } else {
            let b = Branch::recover(store, scope, 1).map_err(branch_error)?;
            self.branches
                .try_reserve(1)
                .map_err(|_| status(wire::Status::Capacity))?;
            self.branches.push(b);
            self.branches.len() - 1
        };
        Ok(&mut self.branches[index])
    }
    fn key(&mut self) -> Result<u64, Error> {
        let key = self.next_key;
        self.next_key = key.checked_add(1).ok_or(status(wire::Status::Capacity))?;
        Ok(key)
    }
}
fn kind<S: Store<Error = Error>>(b: &Branch, store: &mut S, file: u64) -> Result<InodeKind, Error> {
    if file == 0 {
        return Ok(InodeKind::Directory);
    }
    match b.inode(store, file).map_err(branch_error)? {
        Record::Inode { kind, .. } => Ok(kind),
        _ => Err(status(wire::Status::Invalid)),
    }
}
/// Find a parent only inside the capability's original ResolutionRoot, at the current Head.
/// No parent index is retained: rename and unlink are observed through the original directory
/// metadata. A detached open directory stays usable but has no visible parent through this root.
fn visible_parent<S: Store<Error = Error>>(
    b: &Branch,
    store: &mut S,
    root: u64,
    current: u64,
) -> Result<Option<u64>, Error> {
    let mut pending = vec![root];
    let mut steps = 0;
    while let Some(parent) = pending.pop() {
        let mut children = Vec::new();
        let mut found = false;
        let mut exceeded = false;
        b.list(store, parent, |entry| {
            if let Record::Directory { file_id, .. } = entry {
                if steps == wire::STEPS {
                    exceeded = true;
                    return false;
                }
                steps += 1;
                if *file_id == current {
                    found = true;
                    return false;
                }
                children.push(*file_id);
            }
            true
        })
        .map_err(branch_error)?;
        if exceeded {
            return Err(status(wire::Status::ResolutionBudget));
        }
        if found {
            return Ok(Some(parent));
        }
        for child in children {
            if kind(b, store, child)? == InodeKind::Directory {
                pending.push(child);
            }
        }
    }
    Ok(None)
}
/// Resolve from the actual cwd while preserving its original ResolutionRoot. Absolute paths
/// and absolute symlinks start at that root; a narrow Directory with file == root still clamps.
fn resolve<S: Store<Error = Error>>(
    b: &Branch,
    store: &mut S,
    root: u64,
    current: u64,
    path: &[u8],
    follow: bool,
) -> Result<(u64, InodeKind), Error> {
    if path.len() > wire::PATH_MAX || path.contains(&0) {
        return Err(status(wire::Status::Invalid));
    }
    if path.split(|c| *c == b'/').filter(|p| !p.is_empty()).count() > wire::STEPS {
        return Err(status(wire::Status::ResolutionBudget));
    }
    let mut pending: Vec<Vec<u8>> = path
        .split(|c| *c == b'/')
        .filter(|p| !p.is_empty())
        .map(|p| p.to_vec())
        .collect();
    pending.reverse();
    let mut stack = vec![if path.starts_with(b"/") { root } else { current }];
    let mut links = 0;
    let mut steps = 0;
    while let Some(part) = pending.pop() {
        steps += 1;
        if steps > wire::STEPS {
            return Err(status(wire::Status::ResolutionBudget));
        }
        if part == b"." {
            continue;
        }
        if part == b".." {
            if stack.len() > 1 {
                stack.pop();
            } else if stack[0] != root {
                if let Some(parent) = visible_parent(b, store, root, stack[0])? {
                    stack[0] = parent;
                }
            }
            continue;
        }
        let parent = *stack.last().unwrap();
        let file = b.lookup(store, parent, &part).map_err(branch_error)?;
        let k = kind(b, store, file)?;
        if k == InodeKind::Symlink && (!pending.is_empty() || follow) {
            links += 1;
            if links > wire::LINKS {
                return Err(status(wire::Status::ResolutionBudget));
            }
            let mut text = vec![0; wire::PATH_MAX];
            let n = b.read(store, file, 0, &mut text).map_err(branch_error)?;
            if n == 0 || n == text.len() {
                return Err(status(wire::Status::Invalid));
            }
            text.truncate(n);
            if text[0] == b'/' {
                stack.clear();
                stack.push(root);
            }
            let pieces: Vec<_> = text
                .split(|c| *c == b'/')
                .filter(|p| !p.is_empty())
                .map(|p| p.to_vec())
                .collect();
            if pieces.len() + pending.len() + steps > wire::STEPS {
                return Err(status(wire::Status::ResolutionBudget));
            }
            pending.extend(pieces.into_iter().rev());
            continue;
        }
        if pending.is_empty() {
            return Ok((file, k));
        }
        if k != InodeKind::Directory {
            return Err(status(wire::Status::NotDirectory));
        }
        stack.push(file);
    }
    let file = *stack.last().unwrap();
    Ok((file, InodeKind::Directory))
}
fn directory(r: wire::Reference) -> Result<u64, Error> {
    if r.kind != InodeKind::Directory {
        return Err(status(wire::Status::NotDirectory));
    }
    Ok(r.file)
}
fn check(r: wire::Reference, s: UserScope, rights: u64) -> Result<(), Error> {
    let a = r.scope.words();
    let b = s.words();
    if a[..3] != b[..3] || r.branch != 1 || r.rights & rights != rights {
        return Err(status(wire::Status::Denied));
    }
    Ok(())
}
/// A directory move reads only metadata under the source subtree, with the same finite path
/// budget; it never scans file contents or rewrites a complete tree to detect a cycle.
fn contains_directory<S: Store<Error = Error>>(
    b: &Branch,
    store: &mut S,
    from: u64,
    to: u64,
) -> Result<bool, Error> {
    let mut pending = vec![from];
    let mut steps = 0;
    while let Some(d) = pending.pop() {
        if d == to {
            return Ok(true);
        }
        let mut children = Vec::new();
        let mut exceeded = false;
        b.list(store, d, |r| {
            if let Record::Directory { file_id, .. } = r {
                if steps + children.len() >= wire::STEPS {
                    exceeded = true;
                    return false;
                }
                children.push(*file_id);
            }
            true
        })
        .map_err(branch_error)?;
        if exceeded {
            return Err(status(wire::Status::ResolutionBudget));
        }
        for child in children {
            steps += 1;
            if steps > wire::STEPS {
                return Err(status(wire::Status::ResolutionBudget));
            }
            if kind(b, store, child)? == InodeKind::Directory {
                pending.push(child);
            }
        }
    }
    Ok(false)
}
fn kernel(s: KernelStatus) -> Error {
    Error::Kernel(KernelCallError::Kernel(s))
}
fn scope(
    reply: RawHandle,
    la: RawHandle,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<UserScope, Error> {
    let mut b = [0; shared::caller_user_scope::BYTES];
    let r = execute(
        TrapCall::reply_describe_user_scope(reply, la, b.as_mut_ptr() as u64, end)
            .map_err(kernel)?,
    )?;
    if r.words != [b.len() as u64, 0, 0] {
        return Err(status(wire::Status::Invalid));
    }
    UserScope::decode(&b).ok_or(status(wire::Status::Denied))
}
fn snapshot(
    handles: [RawHandle; 6],
    b: &[u8],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<trap::ControlBufferSnapshot, Error> {
    execute(
        TrapCall::snapshot_control_buffer(handles[0], b.as_ptr() as u64, b.len() as u64, end)
            .map_err(kernel)?,
    )
    .and_then(|r| trap::ControlBufferSnapshot::from_call_success(r, b.len() as u64))
    .map_err(Into::into)
}
fn close_snapshot(
    s: trap::ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    execute(TrapCall::close_control_buffer(s.handle()).map_err(kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
        .map_err(Into::into)
}
fn resolve_reference(
    handles: [RawHandle; 6],
    reference: RawHandle,
    issuer: shared::caller_source::CallerSource,
    interface: [u64; 2],
    rights: u64,
    s: UserScope,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<wire::Reference, Error> {
    let bytes = ServiceReferenceResolve {
        issuer,
        interface_id: interface,
    }
    .encode()
    .ok_or(status(wire::Status::Invalid))?;
    let d = snapshot(handles, &bytes, end, execute)?;
    let mut facts = [0; 10];
    let result = execute(
        TrapCall::service_reference_resolve(
            reference,
            rights,
            d.handle(),
            facts.as_mut_ptr() as u64,
            end,
        )
        .map_err(kernel)?,
    );
    close_snapshot(d, execute)?;
    let result = result?;
    let r = wire::Reference::from_words(facts).ok_or(status(wire::Status::Denied))?;
    if r.interface() != interface || result.words != [r.key, SERVICE_REFERENCE_FACT_BYTES as u64, 0]
    {
        return Err(status(wire::Status::Invalid));
    }
    check(r, s, rights)?;
    Ok(r)
}
fn mint(
    handles: [RawHandle; 6],
    reply: RawHandle,
    la: RawHandle,
    r: wire::Reference,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, Error> {
    let bytes = ServiceReferenceMint {
        local_key: r.key,
        interface_id: r.interface(),
        rights: r.rights,
        operation_budget_ceiling: 1,
        delegation_depth: 2,
        facts: r.words(),
    }
    .encode()
    .ok_or(status(wire::Status::Invalid))?;
    let d = snapshot(handles, &bytes, end, execute)?;
    let result = execute(
        TrapCall::endpoint_mint_service_reference_for_caller(
            handles[3],
            d.handle(),
            reply,
            la,
            AbsoluteDeadline::new(r.scope.expires, r.scope.clock_epoch),
        )
        .map_err(kernel)?,
    )
    .and_then(trap::service_reference_from_call_success);
    close_snapshot(d, execute)?;
    result.map_err(Into::into)
}
fn reply_commit(
    reply: RawHandle,
    s: wire::Status,
    words: [u64; 2],
    d: RawHandle,
    n: u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    match execute(
        TrapCall::reply_commit(reply, s as u32, words, d, n).map_err(KernelCallError::Kernel)?,
    )
    .and_then(KernelCallSuccess::expect_empty)
    {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::Cancelled
            | KernelStatus::DeadlineExceeded
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(()),
        Err(e) => Err(e),
    }
}
fn public_status(e: &Error) -> Option<wire::Status> {
    Some(match e {
        Error::Status(wire::Status::Unavailable) => return None,
        Error::Status(s) => *s,
        Error::Kernel(KernelCallError::Kernel(
            KernelStatus::OperationDenied
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted
            | KernelStatus::Cancelled,
        )) => wire::Status::Denied,
        _ => return None,
    })
}
/// Actual production Receive; any unknown storage/custody error enters the original D90 owner.
#[cfg(target_os = "scriptos")]
pub unsafe fn receive(
    handles: [RawHandle; 6],
    issuer: shared::caller_source::CallerSource,
    state: &mut State,
    raw_buffer: RawHandle,
    page: *mut u8,
) -> Result<(), KernelCallError> {
    unsafe {
        receive_with(handles, issuer, state, raw_buffer, page, &mut |c| {
            trap::invoke(c)
        })
    }
}
unsafe fn receive_with(
    handles: [RawHandle; 6],
    issuer: shared::caller_source::CallerSource,
    state: &mut State,
    raw_buffer: RawHandle,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let end = io::deadline(handles[2], wire::CALL_TICKS, execute)?;
    let mut envelope = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let delivery = match execute(
        TrapCall::endpoint_receive(
            handles[3],
            envelope.as_mut_ptr() as u64,
            envelope.len() as u64,
            end,
        )
        .map_err(KernelCallError::Kernel)?,
    )
    .and_then(trap::EndpointReceiveDelivery::from_call_success)
    {
        Ok(d) => d,
        Err(KernelCallError::Kernel(
            KernelStatus::WouldBlock
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch,
        )) => return Ok(()),
        Err(e) => return Err(e),
    };
    let reply = delivery
        .reply()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let e = ReceivedInvocationEnvelope::decode(&envelope[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let request = match wire::Request::decode(e) {
        Ok(r) => r,
        Err(_) => {
            return reply_commit(
                reply,
                wire::Status::Invalid,
                [0; 2],
                RawHandle::INVALID,
                0,
                execute,
            )
        }
    };
    let mut minted = None;
    let mut consumed = None;
    let result = (|| -> Result<[u64; 2], Error> {
        let s = scope(reply, request.caller_local_la, e.deadline, execute)?;
        let normal = execute(
            TrapCall::process_observe_normal_workspace(handles[0], e.deadline).map_err(kernel)?,
        )
        .and_then(trap::process_normal_workspace_from_call_success)?;
        if (normal.workspace_id(), normal.workspace_generation()) != (s.workspace, s.generation) {
            return Err(status(wire::Status::Denied));
        }
        let w = execute(
            TrapCall::buffer_describe_local_window(request.buffer, e.deadline).map_err(kernel)?,
        )
        .and_then(trap::BufferLocalWindowObservation::from_call_success)?
        .get();
        if w.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
            || request
                .buffer_offset
                .checked_add(wire::WINDOW as u64)
                .is_none_or(|n| n > w.length())
        {
            return Err(status(wire::Status::Invalid));
        }
        let window = (w.gva() + request.buffer_offset) as *mut u8;
        let mut input = vec![0; request.bytes as usize];
        unsafe {
            core::ptr::copy_nonoverlapping(window, input.as_mut_ptr(), input.len());
        }
        let needed = request.reference_rights();
        let interface = if matches!(
            request.operation,
            wire::OPEN | wire::CREATE | wire::RENAME | wire::UNLINK | wire::LIST
        ) {
            wire::DIRECTORY_INTERFACE
        } else {
            wire::FILE_INTERFACE
        };
        let reference = if let Some(r) = request.reference {
            Some(resolve_reference(
                handles, r, issuer, interface, needed, s, e.deadline, execute,
            )?)
        } else {
            None
        };
        let other = if request.operation == wire::RENAME {
            Some(resolve_reference(
                handles,
                request.other.unwrap(),
                issuer,
                wire::DIRECTORY_INTERFACE,
                wire::WRITE_RIGHT,
                s,
                e.deadline,
                execute,
            )?)
        } else {
            None
        };
        let mut new_ref = None;
        let mut output = vec![0; wire::WINDOW];
        // Byte reads precede one durable write. A later unknown disk result never promises that
        // the stream read was undone; D90 and the original branch Head determine recovery.
        let mut byte_result = None;
        if request.operation == wire::FROM_BYTE {
            if reference.is_none_or(|r| r.kind != InodeKind::File) {
                return Err(status(wire::Status::NotFile));
            }
            let result = execute(
                TrapCall::byte_source_read(
                    request.other.unwrap(),
                    output.as_mut_ptr() as u64,
                    request.count.min(
                        ((wire::WINDOW - request.offset as usize % wire::WINDOW) as u64)
                            .min((wire::WINDOW - 24) as u64),
                    ),
                )
                .map_err(kernel)?,
            )?;
            byte_result = Some(
                shared::byte_stream::ByteIoResult::from_read_words(
                    result.words,
                    request.count.min(
                        ((wire::WINDOW - request.offset as usize % wire::WINDOW) as u64)
                            .min((wire::WINDOW - 24) as u64),
                    ),
                )
                .ok_or(status(wire::Status::Invalid))?,
            );
            let byte = byte_result.unwrap();
            consumed = Some(byte);
            for (i, w) in byte.to_result_words().iter().enumerate() {
                unsafe {
                    core::ptr::copy_nonoverlapping(w.to_le_bytes().as_ptr(), window.add(i * 8), 8);
                }
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    output.as_ptr(),
                    window.add(24),
                    byte.count as usize,
                );
            }
        }
        let words = {
            let mut call = |r| {
                io::raw_call_with_deadline(
                    handles[0],
                    handles[2],
                    handles[4],
                    e.deadline,
                    wire::CALL_TICKS,
                    r,
                    execute,
                )
            };
            let mut store = RawStore {
                buffer: raw_buffer,
                page,
                store: state.store,
                call: &mut call,
            };
            let b = state.branch(s, &mut store)?;
            let r = reference;
            let outcome = (|| -> Result<[u64; 2], Error> {
                Ok(match request.operation {
                    wire::ROOT => {
                        new_ref = Some((0, InodeKind::Directory, request.count));
                        [b.head().generation, 0]
                    }
                    wire::OPEN => {
                        let r = r.unwrap();
                        let current = directory(r)?;
                        let (file, k) =
                            resolve(b, &mut store, r.root, current, &input, request.flags & 1 != 0)?;
                        new_ref = Some((file, k, request.count));
                        [file, k as u64]
                    }
                    wire::CREATE => {
                        let r = r.unwrap();
                        let d = directory(r)?;
                        let split = request.split as usize;
                        let k = match request.kind {
                            1 => InodeKind::File,
                            2 => InodeKind::Directory,
                            3 => InodeKind::Symlink,
                            _ => return Err(status(wire::Status::Invalid)),
                        };
                        let file = b
                            .create(&mut store, d, &input[..split], k, &input[split..])
                            .map_err(branch_error)?;
                        new_ref = Some((file, k, request.count));
                        [file, b.head().generation]
                    }
                    wire::READ | wire::READLINK | wire::TO_BYTE => {
                        let r = r.unwrap();
                        if (request.operation == wire::READLINK) != (r.kind == InodeKind::Symlink) {
                            return Err(status(wire::Status::NotFile));
                        }
                        let n = b
                            .read(
                                &mut store,
                                r.file,
                                request.offset,
                                &mut output[..request.count as usize],
                            )
                            .map_err(branch_error)?;
                        [n as u64, b.head().generation]
                    }
                    wire::WRITE => {
                        let r = r.unwrap();
                        if r.kind != InodeKind::File {
                            return Err(status(wire::Status::NotFile));
                        }
                        let n = if request.flags == wire::WRITE_APPEND {
                            b.append_unit(&mut store, r.file, &input)
                        } else {
                            b.write_unit(&mut store, r.file, request.offset, &input)
                        }.map_err(branch_error)?;
                        [n as u64, b.head().generation]
                    }
                    wire::FROM_BYTE => {
                        let r = r.unwrap();
                        if r.kind != InodeKind::File {
                            return Err(status(wire::Status::NotFile));
                        }
                        let byte = byte_result.unwrap();
                        let n = if byte.count == 0 {
                            0
                        } else {
                            b.write_unit(
                                &mut store,
                                r.file,
                                request.offset,
                                &output[..byte.count as usize],
                            )
                            .map_err(branch_error)?
                        };
                        if n as u64 != byte.count {
                            return Err(status(wire::Status::Unavailable));
                        }
                        [n as u64, b.head().generation]
                    }
                    wire::TRUNCATE => {
                        let r = r.unwrap();
                        if r.kind != InodeKind::File {
                            return Err(status(wire::Status::NotFile));
                        }
                        b.truncate(&mut store, r.file, request.offset)
                            .map_err(branch_error)?;
                        [request.offset, b.head().generation]
                    }
                    wire::UNLINK => {
                        let d = directory(r.unwrap())?;
                        b.unlink(&mut store, d, &input).map_err(branch_error)?;
                        [0, b.head().generation]
                    }
                    wire::RENAME => {
                        let from = directory(r.unwrap())?;
                        let to = directory(other.unwrap())?;
                        let split = request.split as usize;
                        let file = b
                            .lookup(&mut store, from, &input[..split])
                            .map_err(branch_error)?;
                        if kind(b, &mut store, file)? == InodeKind::Directory
                            && contains_directory(b, &mut store, file, to)?
                        {
                            return Err(status(wire::Status::Invalid));
                        }
                        b.rename(&mut store, from, &input[..split], to, &input[split..], &[])
                            .map_err(branch_error)?;
                        [file, b.head().generation]
                    }
                    wire::LIST => {
                        let d = directory(r.unwrap())?;
                        if request.kind != 0 && request.kind != b.head().generation {
                            return Err(status(wire::Status::Conflict));
                        }
                        output[..8].copy_from_slice(&b.head().generation.to_le_bytes());
                        let mut ordinal = 0;
                        let mut len = 8;
                        let mut next = request.offset;
                        let mut full = false;
                        b.list(&mut store, d, |r| {
                            if let Record::Directory { name, file_id } = r {
                                let current = ordinal;
                                ordinal += 1;
                                if current < request.offset {
                                    return true;
                                }
                                let n = 10 + name.len();
                                if len + n > wire::WINDOW {
                                    full = true;
                                    return false;
                                }
                                output[len..len + 8].copy_from_slice(&file_id.to_le_bytes());
                                output[len + 8..len + 10]
                                    .copy_from_slice(&(name.len() as u16).to_le_bytes());
                                output[len + 10..len + n].copy_from_slice(name);
                                len += n;
                                next = ordinal;
                            }
                            true
                        })
                        .map_err(branch_error)?;
                        [len as u64, if full { next } else { u64::MAX }]
                    }
                    _ => return Err(status(wire::Status::Invalid)),
                })
            })();
            if matches!(
                outcome,
                Err(Error::Status(
                    wire::Status::Capacity | wire::Status::Conflict
                ))
            ) {
                let head = b.head();
                *b = Branch::recover(&mut store, head.scope, head.branch_id)
                    .map_err(branch_error)?;
            }
            outcome?
        };
        if let Some((file, k, rights)) = new_ref {
            let key = state.key()?;
            let r = wire::Reference {
                scope: s,
                branch: 1,
                file,
                root: reference.map_or(0, |r| r.root),
                kind: k,
                rights,
                key,
            };
            minted = Some(mint(
                handles,
                reply,
                request.caller_local_la,
                r,
                e.deadline,
                execute,
            )?);
        }
        match request.operation {
            wire::READ | wire::READLINK | wire::LIST => unsafe {
                core::ptr::copy_nonoverlapping(output.as_ptr(), window, words[0] as usize);
            },
            wire::TO_BYTE => {
                let byte = if words[0] == 0 {
                    shared::byte_stream::ByteIoResult::end_of_file(0)
                } else {
                    let result = execute(
                        TrapCall::byte_sink_write(
                            request.other.unwrap(),
                            output.as_ptr() as u64,
                            words[0],
                        )
                        .map_err(kernel)?,
                    )?;
                    shared::byte_stream::ByteIoResult::from_write_words(result.words, words[0])
                        .ok_or(status(wire::Status::Invalid))?
                };
                for (i, w) in byte.to_result_words().iter().enumerate() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            w.to_le_bytes().as_ptr(),
                            window.add(i * 8),
                            8,
                        );
                    }
                }
                return Ok([byte.count, words[1]]);
            }
            wire::FROM_BYTE => {
                for (i, w) in byte_result.unwrap().to_result_words().iter().enumerate() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            w.to_le_bytes().as_ptr(),
                            window.add(i * 8),
                            8,
                        );
                    }
                }
            }
            _ => {}
        }
        Ok(words)
    })();
    let (s, words) = match result {
        Ok(w) => (wire::Status::Success, w),
        Err(e) => match public_status(&e) {
            Some(s) => (s, [0, consumed.map_or(0, |b| b.count)]),
            None => {
                return Err(match e {
                    Error::Kernel(e) => e,
                    _ => KernelCallError::NonCanonicalSuccess,
                })
            }
        },
    };
    let d = if let Some(r) = minted {
        let bytes =
            encode_exact_delegate_descriptor(r).ok_or(KernelCallError::NonCanonicalSuccess)?;
        Some(
            snapshot(handles, &bytes, e.deadline, execute)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?,
        )
    } else {
        None
    };
    let result = reply_commit(
        reply,
        s,
        words,
        d.map_or(RawHandle::INVALID, |d| d.handle()),
        u8::from(d.is_some()),
        execute,
    );
    if let Some(d) = d {
        close_snapshot(d, execute).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    }
    if let Some(r) = minted {
        execute(TrapCall::close_service_reference(r).map_err(KernelCallError::Kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
    }
    result
}
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    state: &mut State,
    handles: [RawHandle; 6],
    buffer: RawHandle,
    page: *mut u8,
) -> Result<(), Error> {
    let mut call = |r| {
        io::raw_call(
            handles[0],
            handles[2],
            handles[4],
            wire::CALL_TICKS,
            r,
            &mut |c| unsafe { trap::invoke(c) },
        )
    };
    let r = call(Raw::DescribeSession {
        buffer_offset: 0,
        buffer,
    })?;
    io::raw_require_success(r)?;
    let b = unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    let s = RawStoreSessionObservation::from_le_bytes(b.try_into().unwrap())
        .filter(|s| r.matches_session_observation(*s))
        .ok_or(status(wire::Status::Unavailable))?;
    state.store = s.store_id();
    Ok(())
}
#[cfg(target_os = "scriptos")]
pub fn acquire(handles: [RawHandle; 6], gva: u64) -> Result<RawHandle, KernelCallError> {
    io::acquire_bulk_window(
        handles[2],
        handles[5],
        wire::CALL_TICKS,
        1,
        wire::RAW_PROFILE,
        gva,
        4096,
        &mut |c| unsafe { trap::invoke(c) },
    )
}
#[cfg(target_os = "scriptos")]
pub fn ready(
    handles: [RawHandle; 6],
    control_page: &mut [u8; 4096],
) -> Result<(), KernelCallError> {
    io::report_node_ready_with(
        handles[0],
        handles[1],
        handles[2],
        wire::CALL_TICKS,
        control_page,
        &mut |c| unsafe { trap::invoke(c) },
    ).map(|_| ())
}
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use shared::raw_store::*;
    use shared::raw_store_service::*;
    struct Driver {
        objects: BTreeMap<[u8; 32], Vec<u8>>,
        refs: BTreeMap<[u8; 32], ([u8; 32], u64)>,
        pending: Option<([u8; 32], Vec<u8>, usize)>,
        anchor: u64,
        lose: bool,
        full: bool,
        cas: usize,
        page: *mut u8,
    }
    impl Driver {
        fn id(w: [u64; 4]) -> [u8; 32] {
            let mut b = [0; 32];
            for (o, w) in b.chunks_exact_mut(8).zip(w) {
                o.copy_from_slice(&w.to_le_bytes());
            }
            b
        }
        fn call(&mut self, r: Raw) -> Result<RawStoreServiceReply, RawCallError> {
            match r {
                Raw::DescribeSession { .. } => {
                    let s = RawStoreSessionObservation::new(
                        RawStoreSessionState::RecoveredOpen,
                        4096,
                        [7; 32],
                        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES,
                        4096,
                        self.anchor,
                        2,
                        1,
                        1,
                        [1; 32],
                        [2; 32],
                        [3; 32],
                        [4; 32],
                        1,
                        1,
                        0,
                    )
                    .unwrap();
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            s.to_le_bytes().as_ptr(),
                            self.page,
                            RAW_STORE_SESSION_OBSERVATION_BYTES,
                        );
                    }
                    Ok(RawStoreServiceReply::describe_session(self.anchor).unwrap())
                }
                Raw::ReadRef { ref_key, .. } => match self.refs.get(&Self::id(ref_key)) {
                    Some((id, seq)) => {
                        let b = RawStoreRefObservation::new(*id, *seq)
                            .unwrap()
                            .to_le_bytes();
                        unsafe {
                            core::ptr::copy_nonoverlapping(b.as_ptr(), self.page, b.len());
                        }
                        Ok(RawStoreServiceReply::read_ref(*seq).unwrap())
                    }
                    None => Ok(RawStoreServiceReply::failure(
                        r.operation(),
                        RawStoreProviderStatus::NotFound,
                    )
                    .unwrap()),
                },
                Raw::ReadObjectRange {
                    object_id,
                    object_offset,
                    requested_bytes,
                    ..
                } => {
                    let b = self.objects.get(&Self::id(object_id)).unwrap();
                    let at = object_offset as usize;
                    let n = (requested_bytes as usize).min(b.len().saturating_sub(at));
                    unsafe {
                        core::ptr::copy_nonoverlapping(b[at..].as_ptr(), self.page, n);
                    }
                    Ok(RawStoreServiceReply::read_object_range(b.len() as u64, n as u64).unwrap())
                }
                Raw::BeginObjectPut {
                    operation_id,
                    expected_object_id,
                    total_bytes,
                } => {
                    assert_eq!(operation_id, self.anchor + 1);
                    if core::mem::take(&mut self.full) {
                        return Ok(RawStoreServiceReply::failure(
                            r.operation(),
                            RawStoreProviderStatus::ResourceExhausted,
                        )
                        .unwrap());
                    }
                    assert!(self.pending.is_none());
                    self.pending = Some((
                        Self::id(expected_object_id),
                        Vec::new(),
                        total_bytes as usize,
                    ));
                    Ok(
                        RawStoreServiceReply::object_put_progress(r.operation(), 0, total_bytes)
                            .unwrap(),
                    )
                }
                Raw::WriteObjectChunk {
                    object_offset,
                    chunk_bytes,
                    ..
                } => {
                    let (_, b, total) = self.pending.as_mut().unwrap();
                    assert_eq!(object_offset, b.len() as u64);
                    b.extend_from_slice(unsafe {
                        core::slice::from_raw_parts(self.page, chunk_bytes as usize)
                    });
                    Ok(RawStoreServiceReply::object_put_progress(
                        r.operation(),
                        b.len() as u64,
                        *total as u64,
                    )
                    .unwrap())
                }
                Raw::CommitObjectPut { .. } => {
                    let (id, b, len) = self.pending.take().unwrap();
                    assert_eq!(b.len(), len);
                    assert_eq!(raw_store_object_id(&b), id);
                    self.objects.insert(id, b);
                    self.anchor += 1;
                    Ok(RawStoreServiceReply::object_put_committed(
                        self.anchor,
                        RawStoreCommitDisposition::New,
                    )
                    .unwrap())
                }
                Raw::CompareExchangeRef {
                    operation_id,
                    ref_key,
                    expected_object_id,
                    expected_ref_sequence,
                    desired_object_id,
                } => {
                    assert_eq!(operation_id, self.anchor + 1);
                    let key = Self::id(ref_key);
                    let expected = (Self::id(expected_object_id), expected_ref_sequence);
                    assert_eq!(
                        self.refs.get(&key).copied().unwrap_or(([0; 32], 0)),
                        expected
                    );
                    self.anchor += 1;
                    self.refs
                        .insert(key, (Self::id(desired_object_id), self.anchor));
                    self.cas += 1;
                    if core::mem::take(&mut self.lose) {
                        Err(RawCallError::Kernel(KernelCallError::Kernel(
                            KernelStatus::DeadlineExceeded,
                        )))
                    } else {
                        Ok(
                            RawStoreServiceReply::ref_compared_exchange(self.anchor, self.anchor)
                                .unwrap(),
                        )
                    }
                }
                _ => panic!("unexpected Raw op"),
            }
        }
    }
    #[test]
    fn real_raw_adapter_head_unknown_recovers_stable_file_and_bounded_root() {
        // Controlled canonical Raw service replies exercise the production adapter. This is a Host
        // boundary/receipt-loss fixture; it does not claim a Guest disk/controller execution.
        let mut page = [0; 4096];
        let ptr = page.as_mut_ptr();
        let buffer = RawHandle::new(24, 1, HandleType::Buffer).unwrap();
        let mut driver = Driver {
            objects: BTreeMap::new(),
            refs: BTreeMap::new(),
            pending: None,
            anchor: 7,
            lose: false,
            full: false,
            cas: 0,
            page: ptr,
        };
        let scope = Scope {
            kind: ScopeKind::User,
            workspace: 2,
            user: 7,
            package: [0; 32],
        };
        let mut call = |r| driver.call(r);
        let mut raw = RawStore {
            buffer,
            page: ptr,
            store: [7; 32],
            call: &mut call,
        };
        let mut b = Branch::recover(&mut raw, scope, 1).unwrap();
        let file = b
            .create(&mut raw, 0, b"a", InodeKind::File, b"old")
            .unwrap();
        assert_eq!(b.write_unit(&mut raw, file, 0, b"hello").unwrap(), 5);
        b.rename(&mut raw, 0, b"a", 0, b"b", &[]).unwrap();
        assert_eq!(b.lookup(&mut raw, 0, b"b").unwrap(), file);
        b.unlink(&mut raw, 0, b"b").unwrap();
        let mut out = [0; 16];
        assert_eq!(b.read(&mut raw, file, 0, &mut out).unwrap(), 5);
        assert_eq!(&out[..5], b"hello");
        b.truncate(&mut raw, file, 2).unwrap();
        assert_eq!(b.read(&mut raw, file, 0, &mut out).unwrap(), 2);
        let dir = b
            .create(&mut raw, 0, b"d", InodeKind::Directory, &[])
            .unwrap();
        let inner = b
            .create(&mut raw, dir, b"x", InodeKind::File, b"inside")
            .unwrap();
        b.create(&mut raw, dir, b"link", InodeKind::Symlink, b"/x")
            .unwrap();
        assert_eq!(
            resolve(&b, &mut raw, dir, dir, b"../../link", true).unwrap(),
            (inner, InodeKind::File)
        );
        assert!(resolve(&b, &mut raw, dir, dir, b"../outside", true).is_err());
        b.create(&mut raw, dir, b"loop", InodeKind::Symlink, b"loop")
            .unwrap();
        assert!(matches!(
            resolve(&b, &mut raw, dir, dir, b"loop", true),
            Err(Error::Status(wire::Status::ResolutionBudget))
        ));
        // A working directory keeps the original root, while a deliberately narrow root
        // cannot use dot-dot or absolute links to recover ambient User data authority.
        let nested = b
            .create(&mut raw, dir, b"nested", InodeKind::Directory, &[])
            .unwrap();
        let other_dir = b
            .create(&mut raw, 0, b"other", InodeKind::Directory, &[])
            .unwrap();
        b.create(&mut raw, 0, b"shortcut", InodeKind::Symlink, b"d/nested")
            .unwrap();
        assert_eq!(
            resolve(&b, &mut raw, 0, nested, b"..", true).unwrap(),
            (dir, InodeKind::Directory)
        );
        assert_eq!(
            resolve(&b, &mut raw, 0, 0, b"shortcut/..", true).unwrap(),
            (dir, InodeKind::Directory)
        );
        assert!(matches!(
            resolve(&b, &mut raw, 0, dir, b"x/..", true),
            Err(Error::Status(wire::Status::NotDirectory))
        ));
        assert_eq!(
            resolve(&b, &mut raw, dir, dir, b"../../x", true).unwrap(),
            (inner, InodeKind::File)
        );
        b.rename(&mut raw, dir, b"nested", other_dir, b"moved", &[])
            .unwrap();
        assert_eq!(
            resolve(&b, &mut raw, 0, nested, b"..", true).unwrap(),
            (other_dir, InodeKind::Directory)
        );
        // A move outside an inherited narrow root grants no parent outside that root.
        assert_eq!(
            resolve(&b, &mut raw, dir, nested, b"..", true).unwrap(),
            (nested, InodeKind::Directory)
        );
        b.unlink(&mut raw, other_dir, b"moved").unwrap();
        assert_eq!(
            resolve(&b, &mut raw, 0, nested, b".", true).unwrap(),
            (nested, InodeKind::Directory)
        );
        assert_eq!(
            resolve(&b, &mut raw, 0, nested, b"..", true).unwrap(),
            (nested, InodeKind::Directory)
        );
        drop(raw);
        drop(call);
        let before = driver.cas;
        driver.lose = true;
        let mut call = |r| driver.call(r);
        let mut raw = RawStore {
            buffer,
            page: ptr,
            store: [7; 32],
            call: &mut call,
        };
        assert!(b.write_unit(&mut raw, file, 0, b"new").is_err());
        assert!(matches!(
            b.read(&mut raw, file, 0, &mut out),
            Err(BranchError::RecoveryRequired)
        ));
        let recovered = Branch::recover(&mut raw, scope, 1).unwrap();
        assert_eq!(recovered.read(&mut raw, file, 0, &mut out).unwrap(), 3);
        assert_eq!(&out[..3], b"new");
        assert!(recovered.lookup(&mut raw, 0, b"b").is_err());
        let other = Branch::recover(&mut raw, Scope { user: 8, ..scope }, 1).unwrap();
        assert!(other.inode(&mut raw, file).is_err());
        drop(raw);
        drop(call);
        assert_eq!(driver.cas, before + 1);
        driver.full = true;
        let mut call = |r| driver.call(r);
        let mut raw = RawStore {
            buffer,
            page: ptr,
            store: [7; 32],
            call: &mut call,
        };
        let mut recovered = Branch::recover(&mut raw, scope, 1).unwrap();
        assert!(matches!(
            recovered.write_unit(&mut raw, file, 0, b"refused"),
            Err(BranchError::Tree(crate::vfs_tree::Error::Store(
                Error::Status(wire::Status::Capacity)
            ))) | Err(BranchError::Store(Error::Status(wire::Status::Capacity)))
        ));
        let recovered = Branch::recover(&mut raw, scope, 1).unwrap();
        assert_eq!(recovered.read(&mut raw, file, 0, &mut out).unwrap(), 3);
        assert_eq!(&out[..3], b"new");
        drop(raw);
        drop(call);
        assert!(driver.pending.is_none());
        let user = UserScope {
            user: 7,
            workspace: 2,
            generation: 1,
            clock_epoch: 3,
            expires: 1000,
        };
        let reference = wire::Reference {
            scope: user,
            branch: 1,
            file,
            root: 0,
            kind: InodeKind::File,
            rights: 3,
            key: 2,
        };
        assert_eq!(
            wire::Reference::from_words(reference.words()),
            Some(reference)
        );
        let cwd = wire::Reference { file: dir, kind: InodeKind::Directory, ..reference };
        assert_eq!(wire::Reference::from_words(cwd.words()), Some(cwd));
        assert!(check(reference, UserScope { user: 8, ..user }, 1).is_err());
        assert!(check(
            wire::Reference {
                rights: 1,
                ..reference
            },
            user,
            2
        )
        .is_err());
    }
}
