//! The actual E3 owner: one durable domain9 Head, one ephemeral activation overlay, immutable views.
use crate::boot_invocation::{self as io, RawCallError};
use runtime_native::trap::{
    self, BufferLocalWindowObservation, EndpointReceiveDelivery, KernelCallError,
    KernelCallSuccess, TrapCall,
};
use shared::{
    caller_user_scope::UserScope,
    environment_service as env,
    kernel_abi::*,
    raw_store_service::{
        RawStoreEndpointRequest as Raw, RawStoreServiceReply, RawStoreSessionObservation,
        RAW_STORE_SESSION_OBSERVATION_BYTES,
    },
};
const RECORD_HEADER: usize = 192;
#[derive(Debug)]
pub enum Error {
    Raw(RawCallError),
    Kernel(KernelCallError),
    Invalid,
    Conflict,
    Denied,
    Capacity,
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
impl From<env::Error> for Error {
    fn from(_: env::Error) -> Self {
        Self::Invalid
    }
}
struct Session {
    key: u64,
    controller: Option<ReceivedCallerIdentity>,
    user: u64,
    workspace: u64,
    generation: u32,
    epoch: u32,
    expires: u64,
    base_revision: u64,
    base: env::Map,
    overlay: env::Map,
    revision: u64,
    first_view: u64,
}
pub struct State {
    ready: bool,
    store: [u8; 32],
    head: Option<([u8; 32], u64)>,
    revision: u64,
    workspace: u64,
    generation: u32,
    base: env::Map,
    session: Option<Session>,
    last_view: u64,
    last_session: u64,
    work: [u8; env::BLOCK_MAX],
}
impl State {
    pub const fn new() -> Self {
        Self {
            ready: false,
            store: [0; 32],
            head: None,
            revision: 0,
            workspace: 0,
            generation: 0,
            base: env::Map::new(),
            session: None,
            last_view: 0,
            last_session: 0,
            work: [0; env::BLOCK_MAX],
        }
    }
    pub fn invalidate(&mut self) {
        self.ready = false;
        self.session = None;
    }
    fn expire_at(&mut self,now:trap::BootMonotonicInstant){
        if self.session.as_ref().is_some_and(|s|s.epoch!=now.clock_epoch()||s.expires<=now.ticks()){
            self.session=None;
        }
    }
    fn check(&self, s: UserScope) -> Result<(), Error> {
        if !self.ready {
            return Err(Error::Invalid);
        }
        if self.workspace != 0 && (self.workspace, self.generation) != (s.workspace, s.generation) {
            return Err(Error::Denied);
        }
        Ok(())
    }
    fn active(&mut self, s: UserScope) -> Result<&mut Session, Error> {
        self.check(s)?;
        let a = self.session.as_mut().ok_or(Error::Denied)?;
        if (a.user, a.workspace, a.generation, a.epoch)
            != (s.user, s.workspace, s.generation, s.clock_epoch)
        {
            return Err(Error::Denied);
        }
        Ok(a)
    }
    /// Explicit session edits do not write the base. Reload or a confirmed explicit commit
    /// updates the captured base; logout drops the branch without implicitly committing it.
    pub fn session(
        &mut self,
        s: UserScope,
        action: u64,
        expected: u64,
        input: &[u8],
    ) -> Result<[u64; 2], Error> {
        self.check(s)?;
        if action == 1 {
            if let Some(a) = self.session.as_ref() {
                if (a.user, a.workspace, a.generation, a.epoch)
                    != (s.user, s.workspace, s.generation, s.clock_epoch)
                {
                    return Err(Error::Denied);
                }
            } else {
                let key=self.last_session.checked_add(1).ok_or(Error::Capacity)?;
                self.last_session=key;
                self.session = Some(Session {
                    key, controller:None,
                    user: s.user,
                    workspace: s.workspace,
                    generation: s.generation,
                    epoch: s.clock_epoch,
                    expires: s.expires,
                    base_revision: self.revision,
                    base: self.base.clone(),
                    overlay: env::Map::empty(),
                    revision: 1,
                    first_view: self.last_view.checked_add(1).ok_or(Error::Capacity)?,
                });
            }
            return Ok([self.session.as_ref().unwrap().base_revision, self.session.as_ref().unwrap().revision]);
        }
        let base = if action == 4 {
            Some(self.base.clone())
        } else {
            None
        };
        let base_revision = self.revision;
        let a = self.active(s)?;
        if a.revision != expected {
            return Err(Error::Conflict);
        }
        let next = a.revision.checked_add(1).ok_or(Error::Capacity)?;
        match action {
            2 => {
                let m = env::Map::parse(input, false)?;
                let mut it = m.entries();
                let e = it.next().ok_or(Error::Invalid)?;
                if it.next().is_some() {
                    return Err(Error::Invalid);
                }
                a.overlay = a.overlay.set(e.key, e.value)?;
            }
            3 => {
                let key = core::str::from_utf8(input).map_err(|_| Error::Invalid)?;
                a.overlay = a.overlay.set(key, None)?;
            }
            4 => {
                a.base = base.unwrap();
                a.base_revision = base_revision;
                a.overlay = env::Map::empty();
            }
            5 => {
                let captured=a.base_revision;
                self.session = None;
                return Ok([captured, 0]);
            }
            _ => return Err(Error::Invalid),
        }
        a.revision = next;
        Ok([a.base_revision, next])
    }
    fn open_session(&mut self,s:UserScope,origin:ReceivedCallerIdentity)->Result<[u64;2],Error>{
        if origin.subject_kind!=ReceivedSubjectKind::User {return Err(Error::Denied);}
        self.session(s,1,0,&[])?;
        let a=self.active(s)?;
        if a.controller.is_some_and(|controller|controller!=origin){return Err(Error::Denied);}
        a.controller=Some(origin);
        Ok([a.base_revision,a.revision])
    }
    fn session_grant(&mut self,s:UserScope)->Result<env::SessionGrant,Error>{
        let a=self.active(s)?;
        Ok(env::SessionGrant{scope:UserScope{expires:a.expires,..s},key:a.key})
    }
    fn require_session(&mut self,s:UserScope,grant:env::SessionGrant)->Result<(),Error>{
        let a=self.active(s)?;
        if grant.key!=a.key || (grant.scope.user,grant.scope.workspace,grant.scope.generation,grant.scope.clock_epoch)
            !=(a.user,a.workspace,a.generation,a.epoch) {return Err(Error::Denied);}
        Ok(())
    }
    fn committed_session(&mut self,s:UserScope,revision:u64,map:&env::Map)->Result<(),Error>{
        let a=self.active(s)?;
        a.revision=a.revision.checked_add(1).ok_or(Error::Capacity)?;
        a.base=map.clone();a.base_revision=revision;a.overlay=env::Map::empty();Ok(())
    }
    pub fn merged(&mut self, s: UserScope) -> Result<env::Map, Error> {
        let a = self.active(s)?;
        a.base.merge(&a.overlay).map_err(Into::into)
    }
    /// Recover the real raw Head and its complete bounded parent chain. The session never recovers.
    /// Errors invalidate the owner; no received or returned page slice survives the next raw call.
    pub(crate) unsafe fn recover(
        &mut self,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<(), Error> {
        self.invalidate();
        let session = unsafe { raw_session(buffer, page, call) }?;
        self.store = session.store_id();
        self.head = unsafe { io::raw_read_ref(head_key(), buffer, page, call) }?;
        self.base = env::Map::empty();
        self.revision = 0;
        self.workspace = 0;
        self.generation = 0;
        let mut cursor = self.head.map(|x| x.0);
        let mut expected = None;
        let mut n = 0;
        while let Some(id) = cursor {
            if n >= env::MAX_BASE_REVISIONS {
                return Err(Error::Capacity);
            }
            let len = unsafe { read_record(id, buffer, page, &mut self.work, call) }?;
            let r = Record::parse(&self.work[..len])?;
            if r.store != self.store || expected.is_some_and(|e| r.revision != e) {
                return Err(Error::Invalid);
            }
            if n == 0 {
                self.revision = r.revision;
                self.workspace = r.workspace;
                self.generation = r.generation;
                self.base = env::Map::parse(r.map, false)?;
            } else if (r.workspace, r.generation) != (self.workspace, self.generation) {
                return Err(Error::Invalid);
            }
            expected = Some(r.revision - 1);
            cursor = (r.parent != [0; 32]).then_some(r.parent);
            if cursor.is_none() && r.revision != 1 {
                return Err(Error::Invalid);
            }
            n += 1;
        }
        self.ready = true;
        Ok(())
    }
    /// Retry searches only the original Head history. No operation registry or second Head exists.
    pub(crate) unsafe fn commit_base(
        &mut self,
        s: UserScope,
        origin: ReceivedCallerIdentity,
        id: [u8; 32],
        expected: u64,
        map: &env::Map,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<u64, Error> {
        let result = unsafe { self.commit_inner(s, origin, id, expected, map, true, buffer, page, call) };
        if matches!(result, Err(Error::Raw(_))) {
            self.invalidate();
        }
        result
    }
    /// The original Head history owns receipts. A replay may outlive later Session edits,
    /// but only a current canonical Session map can create a new Head revision.
    unsafe fn commit_session(
        &mut self,
        s: UserScope,
        origin: ReceivedCallerIdentity,
        grant: env::SessionGrant,
        id: [u8; 32],
        expected: u64,
        map: &env::Map,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<u64, Error> {
        self.require_session(s, grant)?;
        let active = self.active(s)?;
        let allow_new = active.base_revision == expected
            && active.revision != u64::MAX
            && active.base.merge(&active.overlay)?.bytes() == map.bytes();
        let previous = self.revision;
        let result = unsafe {
            self.commit_inner(s, origin, id, expected, map, allow_new, buffer, page, call)
        };
        if matches!(result, Err(Error::Raw(_))) {
            self.invalidate();
        }
        let revision = result?;
        if revision > previous {
            self.committed_session(s, revision, map)?;
        }
        Ok(revision)
    }
    unsafe fn commit_inner(
        &mut self,
        s: UserScope,
        origin: ReceivedCallerIdentity,
        id: [u8; 32],
        expected: u64,
        map: &env::Map,
        allow_new: bool,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<u64, Error> {
        self.check(s)?;
        env::Map::parse(map.bytes(), false)?;
        if id == [0; 32] {
            return Err(Error::Invalid);
        }
        let actual = unsafe { io::raw_read_ref(head_key(), buffer, page, call) }?;
        if actual != self.head {
            return Err(Error::Raw(RawCallError::Body));
        }
        let mut cursor = self.head.map(|x| x.0);
        while let Some(object) = cursor {
            let len = unsafe { read_record(object, buffer, page, &mut self.work, call) }?;
            let r = Record::parse(&self.work[..len])?;
            if r.operation == id {
                if r.origin != origin
                    || r.user != s.user
                    || r.expected != expected
                    || r.map != map.bytes()
                {
                    return Err(Error::Conflict);
                }
                return Ok(r.revision);
            }
            cursor = (r.parent != [0; 32]).then_some(r.parent);
        }
        if !allow_new || expected != self.revision {
            return Err(Error::Conflict);
        }
        if self.revision >= env::MAX_BASE_REVISIONS {
            return Err(Error::Capacity);
        }
        let session = unsafe { raw_session(buffer, page, call) }?;
        if session.store_id() != self.store {
            return Err(Error::Invalid);
        }
        let revision = self.revision.checked_add(1).ok_or(Error::Capacity)?;
        let len = Record {
            store: self.store,
            parent: self.head.map_or([0; 32], |h| h.0),
            operation: id,
            origin,
            user: s.user,
            workspace: s.workspace,
            generation: s.generation,
            expected,
            revision,
            map: map.bytes(),
        }
        .encode(&mut self.work)?;
        let object = shared::raw_store::raw_store_object_id(&self.work[..len]);
        let operation = io::raw_next_operation(session.anchor_generation())?;
        let anchor = unsafe {
            io::raw_put_object(
                operation,
                object,
                &self.work[..len],
                buffer,
                page,
                4096,
                call,
            )
        }?;
        let (old, seq) = self.head.unwrap_or(([0; 32], 0));
        let reply = call(Raw::CompareExchangeRef {
            operation_id: io::raw_next_operation(anchor)?,
            ref_key: io::raw_words(head_key()),
            expected_object_id: io::raw_words(old),
            expected_ref_sequence: seq,
            desired_object_id: io::raw_words(object),
        })?;
        io::raw_require_success(reply)?;
        let [committed, sequence] = reply.inline_words();
        if committed <= anchor || committed == u64::MAX || sequence != committed {
            return Err(Error::Raw(RawCallError::Body));
        }
        if unsafe { io::raw_read_ref(head_key(), buffer, page, call) }? != Some((object, sequence))
        {
            return Err(Error::Raw(RawCallError::Body));
        }
        self.head = Some((object, sequence));
        self.revision = revision;
        self.workspace = s.workspace;
        self.generation = s.generation;
        self.base = map.clone();
        Ok(revision)
    }
    pub(crate) unsafe fn store_view(
        &mut self,
        mut s: UserScope,
        selection: Option<&env::Map>,
        maximum: usize,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<env::View, Error> {
        let mut map = self.merged(s)?;
        if let Some(keys)=selection {map=map.select_keys(keys)?;}
        if env::BLOCK_HEADER+map.bytes().len()>maximum{return Err(Error::Capacity);}
        let a = self.active(s)?;
        s.expires = core::cmp::min(s.expires, a.expires);
        let overlay = a.revision;
        let base_revision = a.base_revision;
        let key = self.last_view.checked_add(1).ok_or(Error::Capacity)?;
        let mut v = env::View {
            scope: s,
            base: base_revision,
            revision: key,
            object: [1; 32],
            bytes: env::BLOCK_HEADER + map.bytes().len(),
        };
        let len = env::encode_block(v, overlay, &map, &mut self.work)?;
        v.object = shared::raw_store::raw_store_object_id(&self.work[..len]);
        let session = unsafe { raw_session(buffer, page, call) }?;
        if session.store_id() != self.store {
            return Err(Error::Invalid);
        }
        unsafe {
            io::raw_put_object(
                io::raw_next_operation(session.anchor_generation())?,
                v.object,
                &self.work[..len],
                buffer,
                page,
                4096,
                call,
            )
        }?;
        self.last_view = key;
        Ok(v)
    }
    pub(crate) unsafe fn read_view(
        &mut self,
        s: UserScope,
        v: env::View,
        buffer: RawHandle,
        page: *mut u8,
        call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
    ) -> Result<usize, Error> {
        let a = self.active(s)?;
        if (
            v.scope.user,
            v.scope.workspace,
            v.scope.generation,
            v.scope.clock_epoch,
        ) != (a.user, a.workspace, a.generation, a.epoch)
            || v.revision < a.first_view
            || v.revision > self.last_view
        {
            return Err(Error::Denied);
        }
        let (total, len) = unsafe {
            io::raw_read_object(
                v.object,
                env::BLOCK_MAX as u64,
                buffer,
                page,
                &mut self.work,
                call,
            )
        }?;
        if total != len as u64 || len != v.bytes {
            return Err(Error::Invalid);
        }
        env::check_block(v, &self.work[..len])?;
        Ok(len)
    }
}
fn head_key() -> [u8; 32] {
    *blake3::hash(b"ScriptOS Environment Base Head v1\0").as_bytes()
}
struct Record<'a> {
    store: [u8; 32],
    parent: [u8; 32],
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    user: u64,
    workspace: u64,
    generation: u32,
    expected: u64,
    revision: u64,
    map: &'a [u8],
}
impl<'a> Record<'a> {
    fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        let n = RECORD_HEADER + self.map.len();
        let b = out.get_mut(..n).ok_or(Error::Capacity)?;
        b.fill(0);
        b[..8].copy_from_slice(b"SOSENVB2");
        b[8..12].copy_from_slice(&(n as u32).to_le_bytes());
        b[12..16].copy_from_slice(&self.generation.to_le_bytes());
        b[16..48].copy_from_slice(&self.store);
        b[48..80].copy_from_slice(&self.parent);
        b[80..112].copy_from_slice(&self.operation);
        b[112..168].copy_from_slice(&self.origin.to_le_bytes());
        for (o, w) in
            b[168..192]
                .chunks_exact_mut(8)
                .zip([self.user, self.workspace, self.revision])
        {
            o.copy_from_slice(&w.to_le_bytes());
        }
        b[RECORD_HEADER..].copy_from_slice(self.map);
        Ok(n)
    }
    fn parse(b: &'a [u8]) -> Result<Self, Error> {
        if b.len() < RECORD_HEADER + env::MAP_HEADER
            || b.len() > env::BLOCK_MAX
            || &b[..8] != b"SOSENVB2"
            || u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize != b.len()
        {
            return Err(Error::Invalid);
        }
        let w = |i| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        let r = Self {
            store: b[16..48].try_into().unwrap(),
            parent: b[48..80].try_into().unwrap(),
            operation: b[80..112].try_into().unwrap(),
            origin: ReceivedCallerIdentity::from_le_bytes(b[112..168].try_into().unwrap())
                .ok_or(Error::Invalid)?,
            user: w(168),
            workspace: w(176),
            generation: u32::from_le_bytes(b[12..16].try_into().unwrap()),
            revision: w(184),
            expected: w(184).checked_sub(1).ok_or(Error::Invalid)?,
            map: &b[RECORD_HEADER..],
        };
        if r.store == [0; 32]
            || r.operation == [0; 32]
            || r.user == 0
            || r.workspace == 0
            || r.generation == 0
            || r.revision == 0
            || r.revision > env::MAX_BASE_REVISIONS
            || r.origin.workspace_id != r.workspace
            || r.origin.workspace_generation != r.generation
        {
            return Err(Error::Invalid);
        }
        env::Map::parse(r.map, false)?;
        Ok(r)
    }
}
unsafe fn read_record(
    id: [u8; 32],
    buffer: RawHandle,
    page: *mut u8,
    out: &mut [u8],
    call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<usize, Error> {
    let (total, n) =
        unsafe { io::raw_read_object(id, env::BLOCK_MAX as u64, buffer, page, out, call) }?;
    if total != n as u64 || shared::raw_store::raw_store_object_id(&out[..n]) != id {
        return Err(Error::Invalid);
    }
    Ok(n)
}
unsafe fn raw_session(
    buffer: RawHandle,
    page: *mut u8,
    call: &mut impl FnMut(Raw) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<RawStoreSessionObservation, Error> {
    let reply = call(Raw::DescribeSession {
        buffer_offset: 0,
        buffer,
    })?;
    io::raw_require_success(reply)?;
    let b = unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    RawStoreSessionObservation::from_le_bytes(b.try_into().unwrap())
        .filter(|s| reply.matches_session_observation(*s))
        .ok_or(Error::Invalid)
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
    execute(
        TrapCall::reply_describe_user_scope(reply, la, b.as_mut_ptr() as u64, end)
            .map_err(kernel)?,
    )
    .and_then(|r| {
        if r.words == [shared::caller_user_scope::BYTES as u64, 0, 0] {
            Ok(())
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    })?;
    UserScope::decode(&b).ok_or(Error::Invalid)
}
fn snap(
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
fn revoke(
    reference: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    execute(TrapCall::revoke_service_reference(reference).map_err(kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    execute(TrapCall::close_service_reference(reference).map_err(kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    Ok(())
}
fn mint(
    handles: [RawHandle; 6],
    reply: RawHandle,
    la: RawHandle,
    v: env::View,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, Error> {
    let bytes = ServiceReferenceMint {
        local_key: v.revision,
        interface_id: env::VIEW_INTERFACE,
        rights: env::VIEW_READ,
        operation_budget_ceiling: 1,
        delegation_depth: 2,
        facts: v.words(),
    }
    .encode()
    .ok_or(Error::Invalid)?;
    let snapshot = snap(handles, &bytes, end, execute)?;
    let result = execute(
        TrapCall::endpoint_mint_service_reference_for_caller(
            handles[3],
            snapshot.handle(),
            reply,
            la,
            AbsoluteDeadline::new(v.scope.expires, v.scope.clock_epoch),
        )
        .map_err(kernel)?,
    )
    .and_then(trap::service_reference_from_call_success);
    if let Err(e) = close_snapshot(snapshot, execute) {
        if let Ok(r) = result {
            revoke(r, execute)?;
        }
        return Err(e);
    }
    result.map_err(Into::into)
}
fn resolve_facts(
    handles: [RawHandle; 6],
    reference: RawHandle,
    issuer: shared::caller_source::CallerSource,
    interface: [u64;2],
    rights: u64,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(u64,[u64;10]), Error> {
    let bytes = ServiceReferenceResolve {
        issuer,
        interface_id: interface,
    }
    .encode()
    .ok_or(Error::Invalid)?;
    let d = snap(handles, &bytes, end, execute)?;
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
    let success = result?;
    if success.words[1..] != [SERVICE_REFERENCE_FACT_BYTES as u64,0] {return Err(Error::Invalid);}
    Ok((success.words[0],facts))
}
fn resolve(handles:[RawHandle;6],reference:RawHandle,issuer:shared::caller_source::CallerSource,
    s:UserScope,end:AbsoluteDeadline,execute:&mut impl FnMut(TrapCall)->Result<KernelCallSuccess,KernelCallError>)
    ->Result<env::View,Error>{
    let(key,facts)=resolve_facts(handles,reference,issuer,env::VIEW_INTERFACE,env::VIEW_READ,end,execute)?;
    let view=env::View::from_words(facts,s.expires).ok_or(Error::Invalid)?;
    if key!=view.revision{return Err(Error::Invalid);}Ok(view)
}
fn resolve_session(handles:[RawHandle;6],reference:RawHandle,issuer:shared::caller_source::CallerSource,
    s:UserScope,rights:u64,end:AbsoluteDeadline,execute:&mut impl FnMut(TrapCall)->Result<KernelCallSuccess,KernelCallError>)
    ->Result<env::SessionGrant,Error>{
    let(key,facts)=resolve_facts(handles,reference,issuer,env::SESSION_INTERFACE,rights,end,execute)?;
    let grant=env::SessionGrant::from_words(facts,s.expires).ok_or(Error::Invalid)?;
    if key!=grant.key{return Err(Error::Invalid);}Ok(grant)
}
fn mint_session(handles:[RawHandle;6],reply:RawHandle,la:RawHandle,grant:env::SessionGrant,
    source:Option<RawHandle>,end:AbsoluteDeadline,
    execute:&mut impl FnMut(TrapCall)->Result<KernelCallSuccess,KernelCallError>)->Result<RawHandle,Error>{
    let bytes=ServiceReferenceMint{local_key:grant.key,interface_id:env::SESSION_INTERFACE,
        rights:if source.is_some(){env::SESSION_READ_COMMIT}else{env::SESSION_RIGHTS},
        operation_budget_ceiling:1,delegation_depth:2,facts:grant.words()}.encode().ok_or(Error::Invalid)?;
    let d=snap(handles,&bytes,end,execute)?;
    let lifetime=AbsoluteDeadline::new(grant.scope.expires,grant.scope.clock_epoch);
    let call=match source {Some(reference)=>TrapCall::endpoint_mint_service_reference_if_live(handles[3],d.handle(),reference,
        env::SESSION_READ_COMMIT,lifetime),None=>TrapCall::endpoint_mint_service_reference_for_caller(handles[3],d.handle(),reply,la,lifetime)}.map_err(kernel)?;
    let result=execute(call).and_then(trap::service_reference_from_call_success);
    if let Err(error)=close_snapshot(d,execute){if let Ok(reference)=result{revoke(reference,execute)?;}return Err(error);}
    result.map_err(Into::into)
}
fn map_status(e: &Error) -> Option<env::Status> {
    Some(match e {
        Error::Invalid => env::Status::Invalid,
        Error::Conflict => env::Status::Conflict,
        Error::Denied => env::Status::Denied,
        Error::Capacity => env::Status::Capacity,
        Error::Kernel(KernelCallError::Kernel(
            KernelStatus::OperationDenied
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted
            | KernelStatus::Cancelled,
        )) => env::Status::Denied,
        _ => return None,
    })
}
fn reply_commit(
    reply: RawHandle,
    status: env::Status,
    words: [u64; 2],
    descriptor: RawHandle,
    count: u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let call = TrapCall::reply_commit(reply, status as u32, words, descriptor, count)
        .map_err(KernelCallError::Kernel)?;
    match execute(call).and_then(KernelCallSuccess::expect_empty) {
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
/// Actual production Receive. The sole thread owns State and the exact MM-issued raw page;
/// any returned unknown error enters D90 and later real raw Head recovery.
#[cfg(target_os = "scriptos")]
pub unsafe fn receive(
    handles: [RawHandle; 6],
    issuer: shared::caller_source::CallerSource,
    state: &mut State,
    buffer: RawHandle,
    page: *mut u8,
) -> Result<(), KernelCallError> {
    unsafe {
        receive_with(handles, issuer, state, buffer, page, &mut |c| {
            runtime_native::trap::invoke(c)
        })
    }
}
unsafe fn receive_with(
    handles: [RawHandle; 6],
    issuer: shared::caller_source::CallerSource,
    state: &mut State,
    buffer: RawHandle,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let end = io::deadline(handles[2], env::CALL_TICKS, execute)?;
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let delivery = match execute(
        TrapCall::endpoint_receive(
            handles[3],
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            end,
        )
        .map_err(KernelCallError::Kernel)?,
    )
    .and_then(EndpointReceiveDelivery::from_call_success)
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
    let e = ReceivedInvocationEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let request = match env::Request::decode(e) {
        Ok(r) => r,
        Err(_) => {
            return reply_commit(
                reply,
                env::Status::Invalid,
                [0; 2],
                RawHandle::INVALID,
                0,
                execute,
            )
        }
    };
    let mut minted = None;
    let mut captured=None;
    let result = (|| -> Result<[u64; 2], Error> {
        let s = scope(reply, request.caller_local_la, e.deadline, execute)?;
        let now=execute(TrapCall::clock_now(handles[2]).map_err(kernel)?)
            .and_then(trap::BootMonotonicInstant::from_call_success)?;
        if now.clock_epoch()!=s.clock_epoch||now.ticks()>=s.expires{return Err(Error::Denied);}
        state.expire_at(now);
        if request.operation==env::CAPTURE_VIEW && e.origin.subject_kind!=ReceivedSubjectKind::BootRoot {
            return Err(Error::Denied);
        }
        let mut session_grant = None;
        if matches!(request.operation,env::SESSION|env::COMMIT_BASE|env::CREATE_VIEW|env::SHARE_SESSION){
            let grant=resolve_session(handles,request.view.ok_or(Error::Denied)?,issuer,s,
                env::reference_rights(request.operation),e.deadline,execute)?;
            state.require_session(s,grant)?;
            session_grant = Some(grant);
        }

        let observed = execute(
            TrapCall::process_observe_normal_workspace(handles[0], e.deadline).map_err(kernel)?,
        )
        .and_then(trap::process_normal_workspace_from_call_success)?;
        if (observed.workspace_id(), observed.workspace_generation()) != (s.workspace, s.generation)
        {
            return Err(Error::Denied);
        }
        let mut input = [0; env::MAP_MAX];
        if request.operation==env::CAPTURE_VIEW {
            let mut offset=0;
            while offset<request.bytes as usize {
                let n=core::cmp::min(BUFFER_CONTROL_READ_MAX_BYTES,request.bytes as usize-offset);
                execute(TrapCall::read_buffer_control(request.buffer,unsafe{input.as_mut_ptr().add(offset)}as u64,
                    offset as u64,n,e.deadline).map_err(kernel)?)
                    .and_then(|r|r.expect_buffer_control_read(n))?;
                offset+=n;
            }
        } else if request.bytes != 0 {
            let w = execute(
                TrapCall::buffer_describe_local_window(request.buffer, e.deadline)
                    .map_err(kernel)?,
            )
            .and_then(BufferLocalWindowObservation::from_call_success)?
            .get();
            if w.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
                || request
                    .offset
                    .checked_add(env::BLOCK_MAX as u64)
                    .is_none_or(|n| n > w.length())
            {
                return Err(Error::Invalid);
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (w.gva() + request.offset) as *const u8,
                    input.as_mut_ptr(),
                    request.bytes as usize,
                )
            };
        }
        let mut call = |r| {
            io::raw_call_with_deadline(
                handles[0],
                handles[2],
                handles[4],
                e.deadline,
                env::CALL_TICKS,
                r,
                execute,
            )
        };
        match request.operation {
            env::OPEN_SESSION=>{
                let result=state.open_session(s,e.origin)?;
                let grant=state.session_grant(s)?;
                minted=Some(mint_session(handles,reply,request.caller_local_la,grant,None,e.deadline,execute)?);
                Ok(result)
            }
            env::SHARE_SESSION=>{
                let grant=state.session_grant(s)?;
                minted=Some(mint_session(handles,reply,request.caller_local_la,grant,request.view,e.deadline,execute)?);
                Ok([grant.key,0])
            }
            env::SESSION => state.session(
                s,
                request.action,
                request.expected,
                &input[..request.bytes as usize],
            ),
            env::COMMIT_BASE => {
                let map = env::Map::parse(&input[..request.bytes as usize], false)?;
                let rev = unsafe {
                    state.commit_session(
                        s,
                        e.origin,
                        session_grant.ok_or(Error::Denied)?,
                        request.id,
                        request.expected,
                        &map,
                        buffer,
                        page,
                        &mut call,
                    )
                }?;
                Ok([rev, 0])
            }
            env::CAPTURE_VIEW=>{
                let selection=env::Map::parse(&input[..request.bytes as usize],false)?;
                if !selection.is_key_selection(){return Err(Error::Invalid);}
                state.session(s,1,0,&[])?;
                let v=unsafe{state.store_view(s,Some(&selection),request.expected as usize,buffer,page,&mut call)}?;
                minted=Some(mint(handles,reply,request.caller_local_la,v,e.deadline,execute)?);
                captured=Some(snap(handles,&state.work[..v.bytes],e.deadline,execute)?);
                Ok([v.revision,v.bytes as u64])
            }
            env::CREATE_VIEW => {
                let v = unsafe { state.store_view(s, None, env::BLOCK_MAX, buffer, page, &mut call) }?;
                minted = Some(mint(
                    handles,
                    reply,
                    request.caller_local_la,
                    v,
                    e.deadline,
                    execute,
                )?);
                Ok([v.revision, v.bytes as u64])
            }
            env::READ_VIEW => {
                let v = resolve(
                    handles,
                    request.view.unwrap(),
                    issuer,
                    s,
                    e.deadline,
                    execute,
                )?;
                let mut call = |r| {
                    io::raw_call_with_deadline(
                        handles[0],
                        handles[2],
                        handles[4],
                        e.deadline,
                        env::CALL_TICKS,
                        r,
                        execute,
                    )
                };
                let n = unsafe { state.read_view(s, v, buffer, page, &mut call) }?;
                let w = execute(
                    TrapCall::buffer_describe_local_window(request.buffer, e.deadline)
                        .map_err(kernel)?,
                )
                .and_then(BufferLocalWindowObservation::from_call_success)?
                .get();
                if w.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
                    || request
                        .offset
                        .checked_add(n as u64)
                        .is_none_or(|n| n > w.length())
                {
                    return Err(Error::Invalid);
                }
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        state.work.as_ptr(),
                        (w.gva() + request.offset) as *mut u8,
                        n,
                    )
                };
                Ok([n as u64, v.revision])
            }
            _ => Err(Error::Invalid),
        }
    })();
    let (status, words) = match result {
        Ok(w) => (env::Status::Success, w),
        Err(error) => match map_status(&error) {
            Some(s) => (s, [0; 2]),
            None => {
                state.invalidate();
                return Err(match error {
                    Error::Kernel(e) => e,
                    _ => KernelCallError::NonCanonicalSuccess,
                });
            }
        },
    };
    if status!=env::Status::Success {
        if let Some(block)=captured.take(){close_snapshot(block,execute).map_err(|_|KernelCallError::NonCanonicalSuccess)?;}
        if let Some(reference)=minted.take(){revoke(reference,execute).map_err(|_|KernelCallError::NonCanonicalSuccess)?;}
    }
    let mut descriptor = None;
    if let Some(reference) = minted {
        let mut b=[0u8;InvocationDescriptorHeader::BYTE_LEN+2*HandleAttachment::BYTE_LEN];
        let n=if let Some(block)=captured {
            let n=b.len();
            b[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&InvocationDescriptorHeader{
                abi_revision:KERNEL_ABI_REVISION,header_bytes:InvocationDescriptorHeader::BYTE_LEN as u16,
                flags:0,word_count:0,attachment_count:2,words_offset:0,attachments_offset:InvocationDescriptorHeader::BYTE_LEN as u32,
                total_bytes:n as u32,context_handle_low:0,context_handle_high:0}.to_le_bytes());
            let attachments=[HandleAttachment{handle:reference,rights:0,deadline_ticks:0,operation_budget_ceiling:0,
                deadline_epoch:0,transfer_mode:TransferMode::DelegateExact as u8,delegation_depth:0,reserved:0},
                HandleAttachment{handle:block.handle(),rights:BUFFER_RIGHT_READ,deadline_ticks:e.deadline.ticks,
                    operation_budget_ceiling:0,deadline_epoch:e.deadline.clock_epoch,transfer_mode:TransferMode::Move as u8,
                    delegation_depth:0,reserved:0}];
            for(i,a)in attachments.iter().enumerate(){let at=InvocationDescriptorHeader::BYTE_LEN+i*HandleAttachment::BYTE_LEN;
                b[at..at+HandleAttachment::BYTE_LEN].copy_from_slice(&a.to_le_bytes());} n
        }else{let exact=encode_exact_delegate_descriptor(reference).ok_or(KernelCallError::NonCanonicalSuccess)?;
            b[..exact.len()].copy_from_slice(&exact);exact.len()};
        match snap(handles, &b[..n], e.deadline, execute) {
            Ok(d) => descriptor = Some(d),
            Err(err) => {
                revoke(reference, execute).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                return Err(match err {
                    Error::Kernel(e) => e,
                    _ => KernelCallError::NonCanonicalSuccess,
                });
            }
        }
    }

    let result = if captured.is_some(){
        let call=TrapCall::reply_commit(reply,status as u32,words,descriptor.map_or(RawHandle::INVALID,|d|d.handle()),2)
            .map_err(KernelCallError::Kernel)?;
        match execute(call).and_then(KernelCallSuccess::expect_empty){
            Ok(())=>{captured=None;Ok(())},
            Err(KernelCallError::Kernel(KernelStatus::Cancelled|KernelStatus::DeadlineExceeded|KernelStatus::StaleHandle|KernelStatus::AlreadyCompleted))=>{
                close_snapshot(captured.take().unwrap(),execute).map_err(|_|KernelCallError::NonCanonicalSuccess)?;Ok(())},
            Err(error)=>Err(error),
        }
    }else{reply_commit(reply,status,words,descriptor.map_or(RawHandle::INVALID,|d|d.handle()),u8::from(descriptor.is_some()),execute)};
    if let Some(d) = descriptor {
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
    unsafe {
        state.recover(buffer, page, &mut |r| {
            io::raw_call(
                handles[0],
                handles[2],
                handles[4],
                env::CALL_TICKS,
                r,
                &mut |c| runtime_native::trap::invoke(c),
            )
        })
    }
}
#[cfg(target_os = "scriptos")]
pub fn acquire(handles: [RawHandle; 6], gva: u64) -> Result<RawHandle, KernelCallError> {
    io::acquire_bulk_window(
        handles[2],
        handles[5],
        env::CALL_TICKS,
        1,
        env::RAW_PROFILE,
        gva,
        4096,
        &mut |c| unsafe { runtime_native::trap::invoke(c) },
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
        env::CALL_TICKS,
        control_page,
        &mut |c| unsafe { runtime_native::trap::invoke(c) },
    ).map(|_| ())
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use shared::{raw_store::*, raw_store_service::*};
    use std::{collections::BTreeMap, vec::Vec};
    #[test]
    fn base_lost_cas_recovers_same_operation_overlay_and_old_block_are_independent() {
        let mut page = [0u8; 4096];
        let ptr = page.as_mut_ptr();
        let buffer = RawHandle::new(30, 1, HandleType::Buffer).unwrap();
        let store = [9; 32];
        let mut anchor = 7;
        let mut head: Option<([u8; 32], u64)> = None;
        let mut objects = BTreeMap::<[u8; 32], Vec<u8>>::new();
        let mut pending = None::<([u8; 32], Vec<u8>, usize)>;
        let mut lose = false;
        let mut cas_count = 0;
        let mut call = |request: Raw| -> Result<RawStoreServiceReply, RawCallError> {
            let unwords = |w: [u64; 4]| {
                let mut id = [0; 32];
                for (b, w) in id.chunks_exact_mut(8).zip(w) {
                    b.copy_from_slice(&w.to_le_bytes());
                }
                id
            };
            match request {
                Raw::DescribeSession { .. } => {
                    let s = RawStoreSessionObservation::new(
                        RawStoreSessionState::RecoveredOpen,
                        4096,
                        store,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES,
                        4096,
                        anchor,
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
                            ptr,
                            RAW_STORE_SESSION_OBSERVATION_BYTES,
                        )
                    };
                    Ok(RawStoreServiceReply::describe_session(anchor).unwrap())
                }
                Raw::ReadRef { .. } => {
                    if let Some((id, seq)) = head {
                        let r = RawStoreRefObservation::new(id, seq).unwrap().to_le_bytes();
                        unsafe { core::ptr::copy_nonoverlapping(r.as_ptr(), ptr, r.len()) };
                        Ok(RawStoreServiceReply::read_ref(seq).unwrap())
                    } else {
                        Ok(RawStoreServiceReply::failure(
                            request.operation(),
                            RawStoreProviderStatus::NotFound,
                        )
                        .unwrap())
                    }
                }
                Raw::ReadObjectRange {
                    object_id,
                    object_offset,
                    requested_bytes,
                    ..
                } => {
                    let b = objects.get(&unwords(object_id)).unwrap();
                    let start = object_offset as usize;
                    let n = core::cmp::min(requested_bytes as usize, b.len() - start);
                    unsafe { core::ptr::copy_nonoverlapping(b[start..].as_ptr(), ptr, n) };
                    Ok(RawStoreServiceReply::read_object_range(b.len() as u64, n as u64).unwrap())
                }
                Raw::BeginObjectPut {
                    operation_id,
                    expected_object_id,
                    total_bytes,
                } => {
                    assert_eq!(operation_id, anchor + 1);
                    pending = Some((
                        unwords(expected_object_id),
                        Vec::new(),
                        total_bytes as usize,
                    ));
                    Ok(RawStoreServiceReply::object_put_progress(
                        request.operation(),
                        0,
                        total_bytes,
                    )
                    .unwrap())
                }
                Raw::WriteObjectChunk {
                    object_offset,
                    chunk_bytes,
                    ..
                } => {
                    let (_, b, total) = pending.as_mut().unwrap();
                    assert_eq!(object_offset, b.len() as u64);
                    b.extend_from_slice(unsafe {
                        core::slice::from_raw_parts(ptr, chunk_bytes as usize)
                    });
                    Ok(RawStoreServiceReply::object_put_progress(
                        request.operation(),
                        b.len() as u64,
                        *total as u64,
                    )
                    .unwrap())
                }
                Raw::CommitObjectPut { .. } => {
                    let (id, b, n) = pending.take().unwrap();
                    assert_eq!(b.len(), n);
                    assert_eq!(raw_store_object_id(&b), id);
                    objects.insert(id, b);
                    anchor += 1;
                    Ok(RawStoreServiceReply::object_put_committed(
                        anchor,
                        RawStoreCommitDisposition::New,
                    )
                    .unwrap())
                }
                Raw::CompareExchangeRef {
                    operation_id,
                    expected_object_id,
                    expected_ref_sequence,
                    desired_object_id,
                    ..
                } => {
                    assert_eq!(operation_id, anchor + 1);
                    assert_eq!(
                        head.unwrap_or(([0; 32], 0)),
                        (unwords(expected_object_id), expected_ref_sequence)
                    );
                    anchor += 1;
                    head = Some((unwords(desired_object_id), anchor));
                    cas_count += 1;
                    if lose {
                        lose = false;
                        Err(RawCallError::Kernel(KernelCallError::Kernel(
                            KernelStatus::DeadlineExceeded,
                        )))
                    } else {
                        Ok(RawStoreServiceReply::ref_compared_exchange(anchor, anchor).unwrap())
                    }
                }
                _ => panic!("unexpected raw request"),
            }
        };
        let scope = UserScope {
            user: 7,
            workspace: 22,
            generation: 4,
            clock_epoch: 3,
            expires: 9000,
        };
        let origin = ReceivedCallerIdentity {
            process_slot: 11,
            process_generation: 2,
            subject_kind: ReceivedSubjectKind::User,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 4,
            subject_primary: 7,
            subject_role: 0,
            workspace_id: 22,
            package_instance_id: 51,
            issuer_revision: 3,
        };
        let mut state = State::new();
        unsafe { state.recover(buffer, ptr, &mut call) }.unwrap();
        let first = env::Map::empty().set("LANG", Some("zh_CN")).unwrap()
            .set("OUTSIDE_BASE",Some("must not reach shell")).unwrap();
        assert_eq!(
            unsafe { state.commit_base(scope, origin, [1; 32], 0, &first, buffer, ptr, &mut call) }
                .unwrap(),
            1
        );
        state.open_session(scope,origin).unwrap();
        let grant=state.session_grant(scope).unwrap();
        state.require_session(scope,grant).unwrap();
        assert!(matches!(state.require_session(scope,env::SessionGrant{key:grant.key+1,..grant}),Err(Error::Denied)));
        assert!(matches!(state.open_session(scope,ReceivedCallerIdentity{process_generation:origin.process_generation+1,..origin}),Err(Error::Denied)));
        assert_eq!(env::SESSION_READ_COMMIT&env::SESSION_MUTATE,0);
        assert_eq!(env::rule(env::SESSION).attachments[1].maximum_rights,env::SESSION_MUTATE);
        let old = unsafe { state.store_view(scope, None, env::BLOCK_MAX, buffer, ptr, &mut call) }.unwrap();
        let mutation = env::Map::empty().set("LANG", Some("en_US")).unwrap();
        state.session(scope, 2, 1, mutation.bytes()).unwrap();
        assert_eq!(state.merged(scope).unwrap().bytes(), first.merge(&mutation).unwrap().bytes());
        let next = unsafe { state.store_view(scope, None, env::BLOCK_MAX, buffer, ptr, &mut call) }.unwrap();
        assert_ne!(old.object, next.object);
        assert!(env::SessionGrant::from_words(next.words(),scope.expires).is_none(),"readonly View facts are not Session authority");
        let old_len = unsafe { state.read_view(scope, old, buffer, ptr, &mut call) }.unwrap();
        assert_eq!(
            env::check_block(old, &state.work[..old_len])
                .unwrap()
                .bytes(),
            first.bytes()
        );
        // Capture the checked Shell CallerView, retaining both arbitrary base/session extras
        // in the activation while persisting only the selected immutable launch values.
        let extra=env::Map::empty().set("OUTSIDE_SESSION",Some("private overlay")).unwrap();
        state.session(scope,2,2,extra.bytes()).unwrap();
        let exported=env::Map::empty().set("FOO",Some("exported")).unwrap();
        state.session(scope,2,3,exported.bytes()).unwrap();
        let keys=env::Map::key_selection(&shared::shell_entry::environment_keys()).unwrap();
        assert!(env::Map::key_selection(&["FOO","FOO"]).is_err());
        assert!(env::Map::key_selection(&["TERM","FOO"]).is_err());
        let before=state.last_view;
        assert!(matches!(unsafe{state.store_view(scope,Some(&exported),env::BLOCK_MAX,buffer,ptr,&mut call)},Err(Error::Invalid)));
        assert!(matches!(unsafe{state.store_view(scope,Some(&keys),1,buffer,ptr,&mut call)},Err(Error::Capacity)));
        assert_eq!(state.last_view,before);
        let selected=unsafe{state.store_view(scope,Some(&keys),env::BLOCK_MAX,buffer,ptr,&mut call)}.unwrap();
        let n=unsafe{state.read_view(scope,selected,buffer,ptr,&mut call)}.unwrap();
        let map=env::check_block(selected,&state.work[..n]).unwrap();
        assert_eq!(map.entries().map(|e|(e.key,e.value)).collect::<Vec<_>>(),
            [("FOO",Some("exported")),("LANG",Some("en_US"))]);
        assert_eq!(selected.object,shared::raw_store::raw_store_object_id(&state.work[..n]));
        assert!(state.merged(scope).unwrap().entries().any(|e|e.key=="OUTSIDE_BASE"));
        assert!(state.merged(scope).unwrap().entries().any(|e|e.key=="OUTSIDE_SESSION"));
        let old_len=unsafe{state.read_view(scope,old,buffer,ptr,&mut call)}.unwrap();
        assert_eq!(env::check_block(old,&state.work[..old_len]).unwrap().bytes(),first.bytes());
        // Commit was applied to the actual original Head, but its receipt is lost. Recovery must find
        // exactly that original operation and cannot repeat a CAS or recover an uncommitted overlay.
        drop(call);
        lose = true;
        // Recreate the exact raw driver borrow after selecting a single injected response loss.
        let mut call = |request: Raw| -> Result<RawStoreServiceReply, RawCallError> {
            match request {
                Raw::DescribeSession { .. } => {
                    let s = RawStoreSessionObservation::new(
                        RawStoreSessionState::RecoveredOpen,
                        4096,
                        store,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES,
                        4096,
                        anchor,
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
                            ptr,
                            RAW_STORE_SESSION_OBSERVATION_BYTES,
                        )
                    };
                    Ok(RawStoreServiceReply::describe_session(anchor).unwrap())
                }
                Raw::ReadRef { .. } => {
                    let (id, seq) = head.unwrap();
                    let r = RawStoreRefObservation::new(id, seq).unwrap().to_le_bytes();
                    unsafe { core::ptr::copy_nonoverlapping(r.as_ptr(), ptr, r.len()) };
                    Ok(RawStoreServiceReply::read_ref(seq).unwrap())
                }
                Raw::ReadObjectRange {
                    object_id,
                    object_offset,
                    requested_bytes,
                    ..
                } => {
                    let mut id = [0; 32];
                    for (b, w) in id.chunks_exact_mut(8).zip(object_id) {
                        b.copy_from_slice(&w.to_le_bytes());
                    }
                    let b = objects.get(&id).unwrap();
                    let offset = object_offset as usize;
                    let n = core::cmp::min(requested_bytes as usize, b.len() - offset);
                    unsafe { core::ptr::copy_nonoverlapping(b[offset..].as_ptr(), ptr, n) };
                    Ok(RawStoreServiceReply::read_object_range(b.len() as u64, n as u64).unwrap())
                }
                Raw::BeginObjectPut {
                    operation_id,
                    expected_object_id,
                    total_bytes,
                } => {
                    assert_eq!(operation_id, anchor + 1);
                    let mut id = [0; 32];
                    for (b, w) in id.chunks_exact_mut(8).zip(expected_object_id) {
                        b.copy_from_slice(&w.to_le_bytes());
                    }
                    pending = Some((id, Vec::new(), total_bytes as usize));
                    Ok(RawStoreServiceReply::object_put_progress(
                        request.operation(),
                        0,
                        total_bytes,
                    )
                    .unwrap())
                }
                Raw::WriteObjectChunk {
                    object_offset,
                    chunk_bytes,
                    ..
                } => {
                    let (_, b, n) = pending.as_mut().unwrap();
                    assert_eq!(object_offset, b.len() as u64);
                    b.extend_from_slice(unsafe {
                        core::slice::from_raw_parts(ptr, chunk_bytes as usize)
                    });
                    Ok(RawStoreServiceReply::object_put_progress(
                        request.operation(),
                        b.len() as u64,
                        *n as u64,
                    )
                    .unwrap())
                }
                Raw::CommitObjectPut { .. } => {
                    let (id, b, n) = pending.take().unwrap();
                    assert_eq!(b.len(), n);
                    objects.insert(id, b);
                    anchor += 1;
                    Ok(RawStoreServiceReply::object_put_committed(
                        anchor,
                        RawStoreCommitDisposition::New,
                    )
                    .unwrap())
                }
                Raw::CompareExchangeRef {
                    desired_object_id, ..
                } => {
                    anchor += 1;
                    let mut id = [0; 32];
                    for (b, w) in id.chunks_exact_mut(8).zip(desired_object_id) {
                        b.copy_from_slice(&w.to_le_bytes());
                    }
                    head = Some((id, anchor));
                    cas_count += 1;
                    if lose {
                        lose = false;
                        Err(RawCallError::Kernel(KernelCallError::Kernel(
                            KernelStatus::DeadlineExceeded,
                        )))
                    } else {
                        Ok(RawStoreServiceReply::ref_compared_exchange(anchor, anchor).unwrap())
                    }
                }
                _ => panic!("unexpected"),
            }
        };
        assert!(matches!(
            unsafe {
                state.commit_base(scope, origin, [2; 32], 1, &mutation, buffer, ptr, &mut call)
            },
            Err(Error::Raw(_))
        ));
        assert!(!state.ready);
        unsafe { state.recover(buffer, ptr, &mut call) }.unwrap();
        assert!(state.session.is_none());
        assert_eq!(state.base.bytes(), mutation.bytes());
        assert_eq!(
            unsafe {
                state.commit_base(scope, origin, [2; 32], 1, &mutation, buffer, ptr, &mut call)
            }
            .unwrap(),
            2
        );
        state.open_session(scope, origin).unwrap();
        let live_grant = state.session_grant(scope).unwrap();
        let changes = env::Map::empty().set("FOO", Some("committed")).unwrap();
        state.session(scope, 2, 1, changes.bytes()).unwrap();
        let committed_map = state.merged(scope).unwrap();
        assert_eq!(unsafe {
            state.commit_session(scope, origin, live_grant, [3;32], 2, &committed_map,
                buffer, ptr, &mut call)
        }.unwrap(), 3);
        assert_eq!(state.session.as_ref().unwrap().base_revision, 3);
        assert_eq!(state.session.as_ref().unwrap().overlay.bytes(), env::Map::empty().bytes());
        let later = env::Map::empty().set("FOO", Some("later export")).unwrap();
        let revision = state.session.as_ref().unwrap().revision;
        state.session(scope, 2, revision, later.bytes()).unwrap();
        let after_export = state.session.as_ref().unwrap().revision;
        assert_eq!(unsafe {
            state.commit_session(scope, origin, live_grant, [3;32], 2, &committed_map,
                buffer, ptr, &mut call)
        }.unwrap(), 3);
        assert_eq!(state.session.as_ref().unwrap().revision, after_export);
        assert_eq!(state.session.as_ref().unwrap().overlay.bytes(), later.bytes());
        assert!(matches!(unsafe {
            state.commit_session(scope, origin, live_grant, [4;32], 3, &committed_map,
                buffer, ptr, &mut call)
        }, Err(Error::Conflict)));
        drop(call);
        assert_eq!(cas_count, 3);
        let last=state.session_grant(scope).unwrap();
        let revision=state.session.as_ref().unwrap().revision;
        state.session(scope,5,revision,&[]).unwrap();
        assert!(matches!(state.require_session(scope,last),Err(Error::Denied)));
        state.open_session(scope,origin).unwrap();
        assert_ne!(state.session_grant(scope).unwrap().key,last.key);
        assert!(matches!(state.require_session(scope,last),Err(Error::Denied)));
        let mut bytes = [0; shared::service_bindings::CONTRACT_SCRATCH_BYTES];
        let n = env::encode_interface(&mut bytes).unwrap();
        let c = shared::interface_contract::InterfaceContract::parse(&bytes[..n]).unwrap();
        for rule in env::RULES {
            let op = (0..c.operation_count())
                .filter_map(|i| c.operation(i))
                .find(|o| o.operation == rule.operation)
                .unwrap();
            assert!(op.allows_request_policy(&rule));
        }
    }
}
