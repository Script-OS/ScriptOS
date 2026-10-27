//! E2 VFS endpoint wire. Raw selectors and path bytes never confer file authority.
use crate::{
    caller_user_scope::UserScope,
    interface_contract::{self, OperationContract, Semantics},
    invocation_policy::*,
    kernel_abi::*,
    vfs_revision::InodeKind,
};
pub const ENTRY_ID: crate::startup_abi::EntryContractId =
    match crate::startup_abi::EntryContractId::new(*b"SOS.VFS.v1!!!!!!") {
        Some(v) => v,
        None => panic!("VFS Entry"),
    };
pub const GRANTS_PROFILE: &str = "normal.vfs.v1";
pub const INTERFACE_ID: [u64; 2] = [0x534f535646535352, 2];
pub const DIRECTORY_INTERFACE: [u64; 2] = [0x534f535646534452, 2];
pub const FILE_INTERFACE: [u64; 2] = [0x534f53564653464c, 2];
pub const REVISION: u32 = 2;
pub const OPERATION_SET: u64 = 0x534f535646530002;
pub const ROOT: OperationId = OperationId(1);
pub const OPEN: OperationId = OperationId(2);
pub const CREATE: OperationId = OperationId(3);
pub const READ: OperationId = OperationId(4);
pub const WRITE: OperationId = OperationId(5);
/// WRITE chooses the current inode size under the same original Head CAS.
pub const WRITE_APPEND: u64 = 1;
pub const TRUNCATE: OperationId = OperationId(6);
pub const RENAME: OperationId = OperationId(7);
pub const UNLINK: OperationId = OperationId(8);
pub const LIST: OperationId = OperationId(9);
pub const READLINK: OperationId = OperationId(10);
pub const TO_BYTE: OperationId = OperationId(11);
pub const FROM_BYTE: OperationId = OperationId(12);
pub const OPS: [OperationId; 12] = [
    ROOT, OPEN, CREATE, READ, WRITE, TRUNCATE, RENAME, UNLINK, LIST, READLINK, TO_BYTE, FROM_BYTE,
];
pub const READ_RIGHT: u64 = 1;
pub const WRITE_RIGHT: u64 = 2;
pub const ALL_RIGHTS: u64 = 3;
pub const WINDOW: usize = 4096;
pub const PATH_MAX: usize = 4096;
pub const STEPS: usize = 64;
pub const LINKS: usize = 8;
pub const CALL_TICKS: u64 = crate::system_boot::IDENTITY_CALL_DEADLINE_TICKS;
pub const RAW_PROFILE: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(v) => v,
    None => panic!("VFS raw profile"),
};
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    Invalid = 1,
    Denied = 2,
    NotFound = 3,
    Exists = 4,
    NotDirectory = 5,
    NotFile = 6,
    NotEmpty = 7,
    Conflict = 8,
    Capacity = 9,
    ResolutionBudget = 10,
    Unavailable = 11,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub scope: UserScope,
    pub branch: u64,
    pub file: u64,
    /// Original ResolutionRoot, retained when this directory is opened or delegated.
    pub root: u64,
    pub kind: InodeKind,
    pub rights: u64,
    pub key: u64,
}
impl Reference {
    pub fn words(self) -> [u64; 10] {
        let s = self.scope.words();
        [
            s[0],
            s[1],
            s[2],
            self.branch,
            self.file,
            self.root,
            self.kind as u64,
            self.rights,
            s[3],
            self.key,
        ]
    }
    pub fn from_words(w: [u64; 10]) -> Option<Self> {
        let s = UserScope::from_words([w[0], w[1], w[2], w[8]])?;
        let kind = match w[6] {
            1 => InodeKind::File,
            2 => InodeKind::Directory,
            3 => InodeKind::Symlink,
            _ => return None,
        };
        (w[3] != 0
            && w[7] != 0
            && w[7] & !ALL_RIGHTS == 0
            && w[9] != 0
            && (w[4] != 0 || (kind == InodeKind::Directory && w[5] == 0)))
            .then_some(Self {
                scope: s,
                branch: w[3],
                file: w[4],
                root: w[5],
                kind,
                rights: w[7],
                key: w[9],
            })
    }
    pub fn interface(self) -> [u64; 2] {
        if self.kind == InodeKind::Directory {
            DIRECTORY_INTERFACE
        } else {
            FILE_INTERFACE
        }
    }
    pub fn local_key(self) -> Option<u64> {
        (self.key != 0).then_some(self.key)
    }
}
/// Eight descriptor words, one RW Buffer, and actual borrowed refs. Offset/count are file
/// positions or enumeration ordinal. `split` separates two paths or create name/body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub operation: OperationId,
    pub caller_local_la: RawHandle,
    pub buffer: RawHandle,
    pub reference: Option<RawHandle>,
    pub other: Option<RawHandle>,
    pub buffer_offset: u64,
    pub bytes: u64,
    pub offset: u64,
    pub count: u64,
    pub flags: u64,
    pub kind: u64,
    pub split: u64,
}
impl Request {
    pub fn reference_rights(self) -> u64 {
        match self.operation {
            OPEN => self.count,
            CREATE => WRITE_RIGHT | self.count,
            WRITE | TRUNCATE | RENAME | UNLINK | FROM_BYTE => WRITE_RIGHT,
            _ => READ_RIGHT,
        }
    }
    pub fn words(self) -> [u64; 8] {
        [
            self.caller_local_la.raw(),
            self.buffer_offset,
            self.bytes,
            self.offset,
            self.count,
            self.flags,
            self.kind,
            self.split,
        ]
    }
    pub fn valid(self) -> bool {
        OPS.contains(&self.operation)
            && self
                .buffer
                .decode()
                .is_some_and(|p| p.kind == HandleType::Buffer)
            && (self.caller_local_la == RawHandle::INVALID
                || self
                    .caller_local_la
                    .decode()
                    .is_some_and(|p| p.kind == HandleType::LaunchAuthority))
            && self.buffer_offset.checked_add(WINDOW as u64).is_some()
            && self.bytes <= WINDOW as u64
            && self.split <= self.bytes
            && self.flags & !1 == 0
            && self.offset.checked_add(self.count).is_some()
            && (self.operation == ROOT
                || self.reference.is_some_and(|r| {
                    r.decode()
                        .is_some_and(|p| p.kind == HandleType::ServiceReference)
                }))
            && match self.operation {
                ROOT => self.bytes == 0 && self.count != 0 && self.count & !ALL_RIGHTS == 0,
                OPEN => self.bytes != 0 && self.count != 0 && self.count & !ALL_RIGHTS == 0,
                CREATE => {
                    self.split != 0
                        && (1..=3).contains(&self.kind)
                        && self.count != 0
                        && self.count & !ALL_RIGHTS == 0
                }
                READ | READLINK | TO_BYTE | FROM_BYTE => self.count <= WINDOW as u64,
                WRITE => self.bytes > 0,
                RENAME => self.split > 0 && self.split < self.bytes && self.other.is_some(),
                UNLINK => self.bytes > 0,
                _ => true,
            }
            && if matches!(self.operation, RENAME | TO_BYTE | FROM_BYTE) {
                self.other.is_some_and(|r| {
                    r.decode().is_some_and(|p| {
                        p.kind
                            == if self.operation == RENAME {
                                HandleType::ServiceReference
                            } else if self.operation == TO_BYTE {
                                HandleType::ByteSink
                            } else {
                                HandleType::ByteSource
                            }
                    })
                })
            } else {
                self.other.is_none()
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
            || e.descriptor_word_count != 8
            || e.attachment_count != attachment_count(e.operation)
        {
            return Err(Error);
        }
        let w = e.descriptor_words;
        let r = Self {
            operation: e.operation,
            caller_local_la: RawHandle::from_raw_unchecked(w[0]),
            buffer: e.attachments[0],
            reference: (e.operation != ROOT).then_some(e.attachments[1]),
            other: (e.attachment_count == 3).then_some(e.attachments[2]),
            buffer_offset: w[1],
            bytes: w[2],
            offset: w[3],
            count: w[4],
            flags: w[5],
            kind: w[6],
            split: w[7],
        };
        r.valid().then_some(r).ok_or(Error)
    }
    pub fn descriptor(self, end: AbsoluteDeadline, out: &mut [u8]) -> Result<usize, Error> {
        if !self.valid() {
            return Err(Error);
        }
        let n = attachment_count(self.operation) as usize;
        let a = InvocationDescriptorHeader::BYTE_LEN + 64;
        let total = a + n * HandleAttachment::BYTE_LEN;
        let b = out.get_mut(..total).ok_or(Error)?;
        b.fill(0);
        b[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(
            &InvocationDescriptorHeader {
                abi_revision: KERNEL_ABI_REVISION,
                header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                flags: 0,
                word_count: 8,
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
        for (i, (h, rights, budget)) in [
            (self.buffer, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, 2),
            (
                self.reference.unwrap_or(RawHandle::INVALID),
                self.reference_rights(),
                1,
            ),
            (
                self.other.unwrap_or(RawHandle::INVALID),
                if self.operation == RENAME {
                    WRITE_RIGHT
                } else {
                    1
                },
                1,
            ),
        ]
        .into_iter()
        .take(n)
        .enumerate()
        {
            b[a + i * HandleAttachment::BYTE_LEN..a + (i + 1) * HandleAttachment::BYTE_LEN]
                .copy_from_slice(
                    &HandleAttachment {
                        handle: h,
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
pub const fn attachment_count(op: OperationId) -> u8 {
    if op.0 == ROOT.0 {
        1
    } else if op.0 == RENAME.0 || op.0 == TO_BYTE.0 || op.0 == FROM_BYTE.0 {
        3
    } else {
        2
    }
}
pub const fn rule(op: OperationId) -> InvocationPolicyRuleProfile {
    let mut a = InvocationPolicyRuleProfile::empty_attachments();
    a[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        2,
        0,
    );
    if op.0 != ROOT.0 {
        a[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,
            InvocationTransferModeSet::BORROW,
            ALL_RIGHTS,
            1,
            0,
        );
    }
    if attachment_count(op) == 3 {
        a[2] = InvocationAttachmentPolicyProfile::new(
            if op.0 == RENAME.0 {
                HandleType::ServiceReference
            } else if op.0 == TO_BYTE.0 {
                HandleType::ByteSink
            } else {
                HandleType::ByteSource
            },
            InvocationTransferModeSet::BORROW,
            if op.0 == RENAME.0 { WRITE_RIGHT } else { 1 },
            1,
            0,
        );
    }
    let budget =
        InvocationBudgetProfile::new(crate::system_boot::IDENTITY_CPU_TICKS, 0, WINDOW as u64, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation: op,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: 8,
        maximum_descriptor_words: 8,
        attachment_count: attachment_count(op),
        attachments: a,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: CALL_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: budget,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
}
pub const RULES: [InvocationPolicyRuleProfile; 12] = [
    rule(ROOT),
    rule(OPEN),
    rule(CREATE),
    rule(READ),
    rule(WRITE),
    rule(TRUNCATE),
    rule(RENAME),
    rule(UNLINK),
    rule(LIST),
    rule(READLINK),
    rule(TO_BYTE),
    rule(FROM_BYTE),
];
pub fn encode_interface(out: &mut [u8]) -> Result<usize, interface_contract::Error> {
    let ops = OPS.map(|op| {
        let r = rule(op);
        let returns = matches!(op, ROOT | OPEN | CREATE);
        let mut reply = InvocationPolicyRuleProfile::empty_attachments();
        if returns {
            reply[0] = InvocationAttachmentPolicyProfile::new(HandleType::ServiceReference,
                InvocationTransferModeSet::DELEGATE_EXACT, ALL_RIGHTS, 1, 1);
        }
        (OperationContract {
            operation: op, semantics: Semantics::Invoke, call_kind: InvocationCallKind::Own,
            bulk_terminal: BulkTerminalDisposition::ReturnOnAnyTerminal,
            request_inline: [0, 0], request_descriptor: [8, 8],
            request_attachment_count: r.attachment_count, request_attachments: r.attachments,
            reply_inline: [2, 2], reply_attachment_count: if returns { [0, 1] } else { [0, 0] },
            reply_attachments: reply,
        }, [
            "Request: eight words, Borrow Buffer, Directory/File refs; optional Byte facet.\n",
            "Reply: typed status/count; Root/Open/Create return ref. List header=Head generation, kind binds continuation, word1=next ordinal.\n",
            "Errors: Status enum; transport and delivery failures are separate.\n",
            "Units: one operation, 4KiB window, 64 path steps, 8 symlinks.\n",
            "Deadline: finite current ClockEpoch; refs and User scope must remain live.\n",
            "Cancel: storage effects may be unknown; recover original Head.\n",
            "Replay: mutations commit at durable Raw Head; recover unknown outcome.\n",
            "Stream: one Byte chunk at explicit offset; Buffer first24=ByteIoResult. FromByte retains consumed bytes after it, even on error; word1=consumed.\n",
            "Rights: actual Reply User/LA scope and refs; payload UserId/inode never authorize.\n",
            "Audit: metadata only, no paths or data.\n",
        ])
    });
    interface_contract::encode(INTERFACE_ID, REVISION, &ops, out)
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
    let mut s = crate::environment_service::entry_slots();
    s[3].interface = Some(interface());
    s
}
pub fn initial_handles() -> [RawHandle; 6] {
    crate::environment_service::initial_handles()
}
#[cfg(any(
    feature = "boot-handoff",
    feature = "package-format",
    feature = "raw-store-format"
))]
pub fn ready_contract_digest() -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS VFS E2 v1\0");
    let mut b = [0; crate::service_bindings::CONTRACT_SCRATCH_BYTES];
    let n = encode_interface(&mut b).unwrap();
    h.update(&b[..n]);
    h.update(&OPERATION_SET.to_le_bytes());
    h.update(&(WINDOW as u64).to_le_bytes());
    h.update(&(STEPS as u64).to_le_bytes());
    for r in RULES {
        h.update(&encode_invocation_policy_rule(r).unwrap());
    }
    *h.finalize().as_bytes()
}
