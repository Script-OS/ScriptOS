//! E3 bounded environment owner wire. Identity is always the original Reply's live User scope.
use crate::{
    interface_contract::{self, OperationContract, Semantics},
    invocation_policy::*,
    kernel_abi::*,
};
pub const ENTRY_ID: crate::startup_abi::EntryContractId =
    match crate::startup_abi::EntryContractId::new(*b"SOS.ENV.v1!!!!!!") {
        Some(x) => x,
        None => panic!("environment Entry"),
    };
pub const GRANTS_PROFILE: &str = "normal.environment.v1";
pub const INTERFACE_ID: [u64; 2] = [0x534f53454e565352, 1];
pub const VIEW_INTERFACE: [u64; 2] = [0x534f53454e565657, 1];
pub const REVISION: u32 = 3;
pub const OPERATION_SET: u64 = 0x534f53454e560003;
pub const SESSION: OperationId = OperationId(1);
pub const COMMIT_BASE: OperationId = OperationId(2);
pub const CREATE_VIEW: OperationId = OperationId(3);
pub const READ_VIEW: OperationId = OperationId(4);
/// BootRoot launches capture one immutable snapshot without an MM window to this provider.
pub const CAPTURE_VIEW: OperationId = OperationId(5);
pub const OPEN_SESSION: OperationId = OperationId(6);
pub const SHARE_SESSION: OperationId = OperationId(7);
pub const SESSION_INTERFACE: [u64;2] = [0x534f53454e565345,1];
pub const SESSION_READ: u64 = 1;
pub const SESSION_COMMIT: u64 = 2;
pub const SESSION_MUTATE: u64 = 4;
pub const SESSION_READ_COMMIT: u64 = SESSION_READ | SESSION_COMMIT;
pub const SESSION_RIGHTS: u64 = SESSION_READ_COMMIT | SESSION_MUTATE;
pub const VIEW_READ: u64 = 1;
pub const fn reference_rights(op:OperationId)->u64 { match op { SESSION=>SESSION_MUTATE,COMMIT_BASE=>SESSION_COMMIT,
    CREATE_VIEW=>SESSION_READ,SHARE_SESSION=>SESSION_READ_COMMIT,_=>VIEW_READ } }
pub const fn needs_reference(op:OperationId)->bool { matches!(op,SESSION|COMMIT_BASE|CREATE_VIEW|READ_VIEW|SHARE_SESSION) }
/// Issuer facts name the original single runtime Session; revisions remain mutable owner state.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct SessionGrant { pub scope:crate::caller_user_scope::UserScope,pub key:u64 }
impl SessionGrant {
    pub fn words(self)->[u64;10] {let s=self.scope.words();[s[0],s[1],s[2],self.key,0,0,0,0,0,0]}
    pub fn from_words(w:[u64;10],expires:u64)->Option<Self> { let scope=crate::caller_user_scope::UserScope::from_words([w[0],w[1],w[2],expires])?;
        (w[3]!=0&&w[4..].iter().all(|w|*w==0)).then_some(Self{scope,key:w[3]}) }
}
pub const CALL_TICKS: u64 = crate::system_boot::IDENTITY_CALL_DEADLINE_TICKS;
pub const CPU_TICKS: u64 = crate::system_boot::IDENTITY_CPU_TICKS;
pub const RAW_PROFILE: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(x) => x,
    None => panic!("profile"),
};
pub const MAP_MAX: usize = 3584;
pub const BLOCK_MAX: usize = 4096;
pub const BLOCK_HEADER: usize = 96;
pub const MAP_HEADER: usize = 16;
pub const MAX_VALUE: usize = 1024;
pub const MAX_KEYS: usize = 64;
pub const MAX_BASE_REVISIONS: u64 = 64;
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    Invalid = 1,
    Denied = 2,
    Conflict = 3,
    Capacity = 4,
    Unavailable = 5,
    NotFound = 6,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;
/// OpenSession6 returns the original issued Session reference; Session1 actions Set=2 (a one-entry map), Unset=3 (ASCII key), Reload=4, Logout=5.
/// Base commit supplies a complete canonical map. View create has no input; ReadView borrows
/// the actual view and returns its exact canonical EnvBlock through the supplied Buffer.
/// CaptureView borrows a readonly ControlSnapshot containing a canonical Map of requested keys,
/// all with empty values; bytes is its exact length and expected is the CallerView block ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub operation: OperationId,
    pub action: u64,
    pub offset: u64,
    pub bytes: u64,
    pub expected: u64,
    pub caller_local_la: RawHandle,
    pub id: [u8; 32],
    pub buffer: RawHandle,
    pub view: Option<RawHandle>,
}
impl Request {
    pub fn words(self) -> [u64; 9] {
        let mut w = [
            self.action,
            self.offset,
            self.bytes,
            self.expected,
            self.caller_local_la.raw(),
            0,
            0,
            0,
            0,
        ];
        for (out, b) in w[5..].iter_mut().zip(self.id.chunks_exact(8)) {
            *out = u64::from_le_bytes(b.try_into().unwrap());
        }
        w
    }
    pub fn valid(self) -> bool {
        matches!(
            self.operation,
            SESSION | COMMIT_BASE | CREATE_VIEW | READ_VIEW | CAPTURE_VIEW | OPEN_SESSION | SHARE_SESSION
        ) && self.offset.checked_add(BLOCK_MAX as u64).is_some()
            && self.bytes <= MAP_MAX as u64
            && self.view.is_some()==needs_reference(self.operation)
            && self.view.is_none_or(|r|r.decode().is_some_and(|p|p.kind==HandleType::ServiceReference))
            && (self.operation==COMMIT_BASE||self.id==[0;32])
            && (!matches!(self.operation,CREATE_VIEW|READ_VIEW|OPEN_SESSION|SHARE_SESSION)||self.expected==0)
            && (self.operation!=SESSION||self.expected!=0)
            && self.buffer.decode().is_some_and(|p|p.kind==HandleType::Buffer)
            && (self.caller_local_la == RawHandle::INVALID
                || self
                    .caller_local_la
                    .decode()
                    .is_some_and(|p| p.kind == HandleType::LaunchAuthority))
            && match self.operation {
                SESSION => {
                    (2..=5).contains(&self.action)
                        && match self.action {
                            2 | 3 => self.bytes > 0,
                            _ => self.bytes == 0,
                        }
                }
                COMMIT_BASE => {
                    self.action == 0 && self.id != [0; 32] && self.bytes >= MAP_HEADER as u64
                }
                OPEN_SESSION | SHARE_SESSION => self.action==0 && self.bytes==0 && self.offset==0,
                CREATE_VIEW => self.action == 0 && self.bytes == 0 && self.expected==0 && self.offset==0,
                CAPTURE_VIEW => self.action==0 && self.offset==0 && self.bytes>=MAP_HEADER as u64
                    && (1..=BLOCK_MAX as u64).contains(&self.expected),
                READ_VIEW => {
                    self.action == 0
                        && self.bytes == 0
                        && self.view.is_some_and(|r| {
                            r.decode()
                                .is_some_and(|p| p.kind == HandleType::ServiceReference)
                        })
                }
                _ => false,
            }
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != REVISION
            || e.inline_count != 0
            || e.inline_words != [0; 2]
            || e.descriptor_word_count != 9
            || e.attachment_count != if needs_reference(e.operation) { 2 } else { 1 }
        {
            return Err(Error);
        }
        let w = e.descriptor_words;
        let mut id = [0; 32];
        for (b, w) in id.chunks_exact_mut(8).zip(&w[5..9]) {
            b.copy_from_slice(&w.to_le_bytes());
        }
        let r = Self {
            operation: e.operation,
            action: w[0],
            offset: w[1],
            bytes: w[2],
            expected: w[3],
            caller_local_la: RawHandle::from_raw_unchecked(w[4]),
            id,
            buffer: e.attachments[0],
            view: needs_reference(e.operation).then_some(e.attachments[1]),
        };
        r.valid().then_some(r).ok_or(Error)
    }
    pub fn descriptor(self, end: AbsoluteDeadline, out: &mut [u8]) -> Result<usize, Error> {
        if !self.valid() {
            return Err(Error);
        }
        let n = if needs_reference(self.operation) { 2 } else { 1 };
        let a = InvocationDescriptorHeader::BYTE_LEN + 72;
        let total = a + n * HandleAttachment::BYTE_LEN;
        let b = out.get_mut(..total).ok_or(Error)?;
        b.fill(0);
        b[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(
            &InvocationDescriptorHeader {
                abi_revision: KERNEL_ABI_REVISION,
                header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                flags: 0,
                word_count: 9,
                attachment_count: n as u16,
                words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
                attachments_offset: a as u32,
                total_bytes: total as u32,
                context_handle_low: 0,
                context_handle_high: 0,
            }
            .to_le_bytes(),
        );
        for (o, w) in b[InvocationDescriptorHeader::BYTE_LEN..a]
            .chunks_exact_mut(8)
            .zip(self.words())
        {
            o.copy_from_slice(&w.to_le_bytes());
        }
        for (i, (handle, rights, budget)) in [
            (self.buffer, if self.operation==CAPTURE_VIEW {BUFFER_RIGHT_READ}else{BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE},
                if self.operation==CAPTURE_VIEW {0}else{2}),
            (self.view.unwrap_or(RawHandle::INVALID), reference_rights(self.operation), 1),
        ]
        .into_iter()
        .take(n)
        .enumerate()
        {
            b[a + i * HandleAttachment::BYTE_LEN..a + (i + 1) * HandleAttachment::BYTE_LEN]
                .copy_from_slice(
                    &HandleAttachment {
                        handle,
                        rights,
                        deadline_ticks: end.ticks,
                        operation_budget_ceiling: budget,
                        deadline_epoch: end.clock_epoch,
                        transfer_mode: TransferMode::Borrow as u8,
                        delegation_depth: 0,
                        reserved: 0,
                    }
                    .to_le_bytes(),
                );
        }
        Ok(total)
    }
}
pub const fn rule(op: OperationId) -> InvocationPolicyRuleProfile {
    let mut a = InvocationPolicyRuleProfile::empty_attachments();
    let capture=op.0==CAPTURE_VIEW.0;
    a[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        if capture {BUFFER_RIGHT_READ}else{BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE},
        if capture {0}else{2},
        0,
    );
    let read = needs_reference(op);
    if read {
        a[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,
            InvocationTransferModeSet::BORROW,
            reference_rights(op),
            1,
            0,
        );
    }
    let budget = InvocationBudgetProfile::new(CPU_TICKS, 0, BLOCK_MAX as u64, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation: op,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: 9,
        maximum_descriptor_words: 9,
        attachment_count: if read { 2 } else { 1 },
        attachments: a,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: CALL_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: budget,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: if capture {BulkTerminalDisposition::NoBulk}else{BulkTerminalDisposition::ReturnOnAnyTerminal},
        },
    }
}
pub const RULES: [InvocationPolicyRuleProfile; 7] = [
    rule(SESSION),
    rule(COMMIT_BASE),
    rule(CREATE_VIEW),
    rule(READ_VIEW),
    rule(CAPTURE_VIEW),
    rule(OPEN_SESSION),
    rule(SHARE_SESSION),
];
pub fn encode_interface(out: &mut [u8]) -> Result<usize, interface_contract::Error> {
    let ops=[SESSION,COMMIT_BASE,CREATE_VIEW,READ_VIEW,CAPTURE_VIEW,OPEN_SESSION,SHARE_SESSION].map(|op|{
        let r=rule(op);let mut replies=InvocationPolicyRuleProfile::empty_attachments();
        if matches!(op,CREATE_VIEW|CAPTURE_VIEW){replies[0]=InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,InvocationTransferModeSet::DELEGATE_EXACT,VIEW_READ,1,1);}
        if matches!(op,OPEN_SESSION|SHARE_SESSION){replies[0]=InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,InvocationTransferModeSet::DELEGATE_EXACT,
            if op==OPEN_SESSION {SESSION_RIGHTS}else{SESSION_READ_COMMIT},1,1);}
        if op==CAPTURE_VIEW {replies[1]=InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,InvocationTransferModeSet::MOVE,BUFFER_RIGHT_READ,0,0);}
        (OperationContract{operation:op,semantics:Semantics::Invoke,call_kind:InvocationCallKind::Own,
            bulk_terminal:r.decision.bulk_terminal_disposition,request_inline:[0,0],request_descriptor:[9,9],
            request_attachment_count:r.attachment_count,request_attachments:r.attachments,reply_inline:[2,2],
            reply_attachment_count:if op==CAPTURE_VIEW{[0,2]}else if matches!(op,CREATE_VIEW|OPEN_SESSION|SHARE_SESSION){[0,1]}else{[0,0]},reply_attachments:replies},[
            "Request: scope and canonical fields; CaptureView Borrows readonly key Map with empty values and block ceiling.\n",
            "Reply: status and revision/bytes; View refs are immutable; CaptureView also Moves readonly EnvBlock Buffer.\n",
            "Errors: Invalid, Denied, Conflict, Capacity, Unavailable, NotFound.\n",
            "Units: one environment operation.\n", "Deadline: current ClockEpoch and finite call.\n",
            "Cancel: unknown base commit recovers via original Head.\n",
            "Replay: base operation binds exact origin, expected revision and map.\n",
            "Session: one overlay; logout never commits base.\n",
            "Rights: actual Reply User/LA scope plus issued Session; Share grants only Read|Commit; no payload UserId.\n",
            "Audit: metadata only.\n"])
    });
    interface_contract::encode(INTERFACE_ID,REVISION,&ops,out)
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn interface() -> crate::package_service_requirements::ServiceRequirement {
    let mut b = [0; crate::service_bindings::CONTRACT_SCRATCH_BYTES];
    let n = encode_interface(&mut b).unwrap();
    let c = interface_contract::InterfaceContract::parse(&b[..n]).unwrap();
    crate::package_service_requirements::ServiceRequirement {
        interface_id: c.interface_id(),
        interface_revision: c.revision(),
        contract_digest: c.digest(),
    }
}
#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn entry_slots() -> [crate::entry_contract::Slot; 6] {
    use crate::entry_contract::{Presence, Purpose, Slot};
    let k = [
        HandleType::Process,
        HandleType::Namespace,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    core::array::from_fn(|i| Slot {
        target_slot: i as u32,
        kind: k[i],
        purpose: match i {
            0 => Purpose::ProcessSelf,
            1 => Purpose::Namespace,
            3 => Purpose::ServiceProvider,
            _ => Purpose::EntrySpecific,
        },
        presence: Presence::Required,
        interface: match i {
            3 => Some(interface()),
            4 => Some(crate::service_bindings::raw_recovery_interface()),
            5 => Some(crate::service_bindings::mm_bulk_interface()),
            _ => None,
        },
    })
}
pub fn initial_handles() -> [RawHandle; 6] {
    let k = [
        HandleType::Process,
        HandleType::Namespace,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    core::array::from_fn(|i| RawHandle::new(i as u32, 1, k[i]).unwrap())
}
#[cfg(any(feature="boot-handoff",feature="package-format",feature="raw-store-format"))]
pub fn ready_contract_digest() -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS Environment E3 v1\0");
    h.update(&ENTRY_ID.bytes());
    let mut bytes = [0; 16384];
    let n = encode_interface(&mut bytes).unwrap();
    h.update(&bytes[..n]);
    h.update(&OPERATION_SET.to_le_bytes());
    h.update(&(MAP_MAX as u64).to_le_bytes());
    h.update(&(BLOCK_MAX as u64).to_le_bytes());
    h.update(&MAX_BASE_REVISIONS.to_le_bytes());
    for r in RULES {
        let b = crate::invocation_policy::encode_invocation_policy_rule(r).unwrap();
        h.update(&b);
    }
    *h.finalize().as_bytes()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    bytes: [u8; MAP_MAX],
    len: usize,
}
pub struct Entry<'a> {
    pub key: &'a str,
    pub value: Option<&'a str>,
}
impl Map {
    pub const fn new() -> Self {
        Self {
            bytes: [0; MAP_MAX],
            len: 0,
        }
    }
    pub fn empty() -> Self {
        let mut m = Self::new();
        m.bytes[..8].copy_from_slice(b"SOSENV01");
        m.len = MAP_HEADER;
        m.finish(0);
        m
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
    fn finish(&mut self, n: u16) {
        self.bytes[8..10].copy_from_slice(&n.to_le_bytes());
        self.bytes[10..12].fill(0);
        self.bytes[12..16].copy_from_slice(&(self.len as u32).to_le_bytes());
    }
    pub fn parse(b: &[u8], tombstones: bool) -> Result<Self, Error> {
        if b.len() < MAP_HEADER
            || b.len() > MAP_MAX
            || &b[..8] != b"SOSENV01"
            || b[10..12] != [0; 2]
            || u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize != b.len()
        {
            return Err(Error);
        }
        let count = u16::from_le_bytes(b[8..10].try_into().unwrap()) as usize;
        if count > MAX_KEYS {
            return Err(Error);
        }
        let mut cursor = MAP_HEADER;
        let mut prev = None;
        for _ in 0..count {
            let e = read_entry(b, &mut cursor)?;
            if !valid_key(e.key)
                || e.value.is_none() && !tombstones
                || prev.is_some_and(|p: &str| p.as_bytes() >= e.key.as_bytes())
            {
                return Err(Error);
            }
            prev = Some(e.key);
        }
        if cursor != b.len() {
            return Err(Error);
        }
        let mut m = Self::new();
        m.bytes[..b.len()].copy_from_slice(b);
        m.len = b.len();
        Ok(m)
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        let mut cursor = MAP_HEADER;
        let n = if self.len >= MAP_HEADER {
            u16::from_le_bytes(self.bytes[8..10].try_into().unwrap()) as usize
        } else {
            0
        };
        (0..n).map(move |_| read_entry(self.bytes(), &mut cursor).unwrap())
    }
    pub fn set(&self, key: &str, value: Option<&str>) -> Result<Self, Error> {
        if !valid_key(key)
            || value.is_some_and(|v| v.len() > MAX_VALUE || v.as_bytes().contains(&0))
        {
            return Err(Error);
        }
        let mut out = Self::empty();
        let mut count = 0;
        let mut inserted = false;
        for e in self.entries() {
            if !inserted && key.as_bytes() < e.key.as_bytes() {
                out.push(key, value)?;
                count += 1;
                inserted = true;
            }
            if e.key == key {
                if !inserted {
                    out.push(key, value)?;
                    count += 1;
                    inserted = true;
                }
            } else {
                out.push(e.key, e.value)?;
                count += 1;
            }
        }
        if !inserted {
            out.push(key, value)?;
            count += 1;
        }
        if count > MAX_KEYS {
            return Err(Error);
        }
        out.finish(count as u16);
        Ok(out)
    }
    fn push(&mut self, key: &str, value: Option<&str>) -> Result<(), Error> {
        let v = value.unwrap_or("");
        let n = 4 + key.len() + v.len();
        if self.len + n > MAP_MAX {
            return Err(Error);
        }
        let p = self.len;
        self.bytes[p..p + 2].copy_from_slice(&(key.len() as u16).to_le_bytes());
        self.bytes[p + 2..p + 4]
            .copy_from_slice(&value.map_or(u16::MAX, |v| v.len() as u16).to_le_bytes());
        self.bytes[p + 4..p + 4 + key.len()].copy_from_slice(key.as_bytes());
        self.bytes[p + 4 + key.len()..p + n].copy_from_slice(v.as_bytes());
        self.len += n;
        Ok(())
    }
    /// CaptureView selector uses the original canonical map with empty values only.
    pub fn key_selection(keys: &[&str]) -> Result<Self, Error> {
        let mut out=Self::empty();let mut previous=None;
        for &key in keys {
            if previous.is_some_and(|prior: &str|prior.as_bytes()>=key.as_bytes()) {return Err(Error);}
            out=out.set(key,Some(""))?;previous=Some(key);
        }
        Ok(out)
    }
    pub fn is_key_selection(&self) -> bool {
        self.entries().all(|entry|entry.value==Some(""))
    }
    pub fn select_keys(&self, keys: &Self) -> Result<Self, Error> {
        if !keys.is_key_selection(){return Err(Error);}
        let mut out=Self::empty();let mut count=0;
        for entry in self.entries() {
            if keys.entries().any(|key|key.key==entry.key) {
                out.push(entry.key,entry.value)?;count+=1;
            }
        }
        out.finish(count);Ok(out)
    }
    pub fn merge(&self,overlay:&Self)->Result<Self,Error>{
        // Merge the two canonical streams directly: one output, no intermediate full map.
        let mut base=self.entries().peekable();let mut branch=overlay.entries().peekable();
        let mut out=Self::empty();let mut count=0;
        loop{let entry=match(base.peek(),branch.peek()){
            (Some(a),Some(b))=>match a.key.as_bytes().cmp(b.key.as_bytes()){
                core::cmp::Ordering::Less=>base.next(),core::cmp::Ordering::Equal=>{base.next();branch.next()},core::cmp::Ordering::Greater=>branch.next(),
            },(Some(_),None)=>base.next(),(None,Some(_))=>branch.next(),(None,None)=>break,
        }.unwrap();if let Some(value)=entry.value{out.push(entry.key,Some(value))?;count+=1;}}
        if count>MAX_KEYS{return Err(Error);}out.finish(count as u16);Ok(out)
    }

}
fn read_entry<'a>(b: &'a [u8], p: &mut usize) -> Result<Entry<'a>, Error> {
    let h = b.get(*p..*p + 4).ok_or(Error)?;
    let k = u16::from_le_bytes(h[..2].try_into().unwrap()) as usize;
    let v = u16::from_le_bytes(h[2..].try_into().unwrap());
    *p += 4;
    let key = core::str::from_utf8(b.get(*p..*p + k).ok_or(Error)?).map_err(|_| Error)?;
    *p += k;
    let value = if v == u16::MAX {
        None
    } else {
        let n = v as usize;
        if n > MAX_VALUE {
            return Err(Error);
        }
        let x = core::str::from_utf8(b.get(*p..*p + n).ok_or(Error)?).map_err(|_| Error)?;
        if x.as_bytes().contains(&0) {
            return Err(Error);
        }
        *p += n;
        Some(x)
    };
    Ok(Entry { key, value })
}
pub fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 64
        && k.bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || i > 0 && b.is_ascii_digit())
}
/// Actual immutable view facts. Digest addresses the complete canonical EnvBlock in domain9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub scope: crate::caller_user_scope::UserScope,
    pub base: u64,
    pub revision: u64,
    pub object: [u8; 32],
    pub bytes: usize,
}
impl View {
    pub fn words(self) -> [u64; 10] {
        let s = self.scope.words();
        let mut w = [
            s[0],
            s[1],
            s[2],
            self.base,
            self.revision,
            0,
            0,
            0,
            0,
            self.bytes as u64,
        ];
        for (o, b) in w[5..9].iter_mut().zip(self.object.chunks_exact(8)) {
            *o = u64::from_le_bytes(b.try_into().unwrap());
        }
        w
    }
    pub fn from_words(w: [u64; 10], expires: u64) -> Option<Self> {
        let scope = crate::caller_user_scope::UserScope::from_words([w[0], w[1], w[2], expires])?;
        let mut object = [0; 32];
        for (b, w) in object.chunks_exact_mut(8).zip(&w[5..9]) {
            b.copy_from_slice(&w.to_le_bytes());
        }
        let v = Self {
            scope,
            base: w[3],
            revision: w[4],
            object,
            bytes: usize::try_from(w[9]).ok()?,
        };
        (v.revision != 0
            && v.object != [0; 32]
            && (BLOCK_HEADER + MAP_HEADER..=BLOCK_MAX).contains(&v.bytes))
        .then_some(v)
    }
}
pub fn encode_block(
    view: View,
    overlay_revision: u64,
    map: &Map,
    out: &mut [u8],
) -> Result<usize, Error> {
    Map::parse(map.bytes(), false)?;
    let total = BLOCK_HEADER + map.bytes().len();
    let b = out.get_mut(..total).ok_or(Error)?;
    b.fill(0);
    b[..8].copy_from_slice(b"SOSENVB1");
    b[8..12].copy_from_slice(&(total as u32).to_le_bytes());
    b[12..14].copy_from_slice(&1u16.to_le_bytes());
    for (o, w) in b[16..72].chunks_exact_mut(8).zip([
        view.scope.user,
        view.scope.workspace,
        u64::from(view.scope.generation),
        view.base,
        view.revision,
        overlay_revision,
        map.bytes().len() as u64,
    ]) {
        o.copy_from_slice(&w.to_le_bytes());
    }
    b[BLOCK_HEADER..].copy_from_slice(map.bytes());
    Ok(total)
}
#[cfg(any(feature="package-format",feature="raw-store-format"))]
pub fn check_block(view: View, b: &[u8]) -> Result<Map, Error> {
    if b.len() != view.bytes
        || b.len() < BLOCK_HEADER + MAP_HEADER
        || &b[..8] != b"SOSENVB1"
        || u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize != b.len()
        || b[12..14] != 1u16.to_le_bytes()
        || b[14..16] != [0; 2]
        || b[72..BLOCK_HEADER].iter().any(|x| *x != 0)
        || crate::raw_store::raw_store_object_id(b) != view.object
    {
        return Err(Error);
    }
    let w = |i| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    if [w(16), w(24), w(32), w(40), w(48), w(64)]
        != [
            view.scope.user,
            view.scope.workspace,
            u64::from(view.scope.generation),
            view.base,
            view.revision,
            (b.len() - BLOCK_HEADER) as u64,
        ]
    {
        return Err(Error);
    }
    Map::parse(&b[BLOCK_HEADER..], false)
}
