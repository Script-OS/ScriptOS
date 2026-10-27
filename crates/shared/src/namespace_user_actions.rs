//! Ordinary User Action framing. Targets and request keys are facts; the original Namespace
//! owner authenticates the actual view, sealed Process/generation and current launch authority.
use super::{NamespaceError, NamespaceStatus, INTERFACE_REVISION};
use crate::{
    kernel_abi::*,
    native_action::{NativeTargetReference, TARGET_BYTES},
};
pub const USER_LOOKUP: OperationId = OperationId(10);
pub const USER_LAUNCH: OperationId = OperationId(11);
pub const USER_OBSERVE: OperationId = OperationId(12);
pub const USER_STOP: OperationId = OperationId(13);
pub const RIGHT_USER_ACTION: u64 = 64;
pub const BODY_MAX: usize = 4096;
pub const NAME_MAX: usize = crate::native_action::MAX_ACTION_NAME_BYTES;
pub const DESCRIPTOR_MAX: usize = 32 + 6 * HandleAttachment::BYTE_LEN;
pub const BODY_HEADER: usize = 24 + TARGET_BYTES;
const MAGIC: &[u8; 8] = b"SOSULA02";

/// Counter uniqueness belongs to the actual Namespace view + sealed Process/generation. An
/// unknown launch is observed by this same key (epoch zero); it must never be launched again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    operation: OperationId,
    words: [u64; 2],
    handles: [RawHandle; 6],
    count: u8,
    deadline: AbsoluteDeadline,
    move_end: AbsoluteDeadline,
}
fn kind(h: RawHandle, k: HandleType) -> bool {
    h.decode().is_some_and(|p| p.kind == k)
}
fn finite(e: AbsoluteDeadline) -> bool {
    e.ticks != 0 && e.ticks != u64::MAX && e.clock_epoch != 0 && e.is_well_formed()
}
impl Request {
    fn new(
        operation: OperationId,
        namespace: RawHandle,
        words: [u64; 2],
        deadline: AbsoluteDeadline,
    ) -> Option<Self> {
        if !kind(namespace, HandleType::Namespace) || !finite(deadline) {
            return None;
        }
        let mut handles = [RawHandle::INVALID; 6];
        handles[0] = namespace;
        Some(Self {
            operation,
            words,
            handles,
            count: 1,
            deadline,
            move_end: deadline,
        })
    }
    pub fn lookup(
        namespace: RawHandle,
        name: RawHandle,
        bytes: usize,
        end: AbsoluteDeadline,
    ) -> Option<Self> {
        if !(1..=NAME_MAX).contains(&bytes) || !kind(name, HandleType::Buffer) {
            return None;
        }
        let mut r = Self::new(USER_LOOKUP, namespace, [bytes as u64, 0], end)?;
        r.handles[1] = name;
        r.count = 2;
        Some(r)
    }
    /// stdio/context are independent actual caller-owned caps. Context is the selected Entry's
    /// Directory (File Actions) or Read|Commit Session (env). Move keeps the real lease end;
    /// the short RPC end only bounds this request and its Snapshot/Namespace Borrows.
    pub fn launch(
        namespace: RawHandle,
        body: RawHandle,
        bytes: usize,
        key: u64,
        io_cwd: [RawHandle; 4],
        end: AbsoluteDeadline,
        move_end: AbsoluteDeadline,
    ) -> Option<Self> {
        if !(BODY_HEADER + 9..=BODY_MAX).contains(&bytes)
            || key == 0
            || !kind(body, HandleType::Buffer)
            || !kind(io_cwd[0], HandleType::ByteSource)
            || !kind(io_cwd[1], HandleType::ByteSink)
            || !kind(io_cwd[2], HandleType::ByteSink)
            || !kind(io_cwd[3], HandleType::ServiceReference)
            || io_cwd[1] == io_cwd[2]
            || !finite(move_end)
            || end.clock_epoch != move_end.clock_epoch
            || end.ticks > move_end.ticks
        {
            return None;
        }
        let mut r = Self::new(USER_LAUNCH, namespace, [bytes as u64, key], end)?;
        r.handles[1] = body;
        r.handles[2..].copy_from_slice(&io_cwd);
        r.count = 6;
        r.move_end = move_end;
        Some(r)
    }
    /// epoch zero resolves the original request key for this exact controller only.
    pub fn observe(
        namespace: RawHandle,
        operation_or_key: u64,
        epoch: u64,
        end: AbsoluteDeadline,
    ) -> Option<Self> {
        if operation_or_key == 0 {
            return None;
        }
        Self::new(USER_OBSERVE, namespace, [operation_or_key, epoch], end)
    }
    pub fn stop(
        namespace: RawHandle,
        operation: u64,
        epoch: u64,
        end: AbsoluteDeadline,
    ) -> Option<Self> {
        if operation == 0 || epoch == 0 {
            return None;
        }
        Self::new(USER_STOP, namespace, [operation, epoch], end)
    }
    pub const fn operation(self) -> OperationId {
        self.operation
    }
    pub const fn namespace(self) -> RawHandle {
        self.handles[0]
    }
    pub const fn inline_words(self) -> [u64; 2] {
        self.words
    }
    pub const fn deadline(self) -> AbsoluteDeadline {
        self.deadline
    }
    pub const fn attachment_count(self) -> u8 {
        self.count
    }
    pub const fn attachment(self, index: usize) -> RawHandle {
        self.handles[index]
    }
    pub fn encode_descriptor(self, out: &mut [u8; DESCRIPTOR_MAX]) -> usize {
        let bytes = 32 + self.count as usize * HandleAttachment::BYTE_LEN;
        out.fill(0);
        let h = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: 32,
            flags: 0,
            word_count: 0,
            attachment_count: self.count as u16,
            words_offset: 0,
            attachments_offset: 32,
            total_bytes: bytes as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        out[..32].copy_from_slice(&h.to_le_bytes());
        for i in 0..self.count as usize {
            let moved = i >= 2;
            let end = if moved { self.move_end } else { self.deadline };
            let a = HandleAttachment {
                handle: self.handles[i],
                rights: if i == 0 {
                    0
                } else if moved {
                    3
                } else {
                    1
                },
                deadline_ticks: end.ticks,
                operation_budget_ceiling: if i == 0 { 0 } else { 1 },
                deadline_epoch: end.clock_epoch,
                transfer_mode: if moved {
                    TransferMode::Move as u8
                } else {
                    TransferMode::Borrow as u8
                },
                delegation_depth: 0,
                reserved: 0,
            };
            out[32 + i * 40..32 + (i + 1) * 40].copy_from_slice(&a.to_le_bytes());
        }
        bytes
    }
    pub fn from_envelope(e: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !e.is_well_formed() {
            return Err(NamespaceError::MalformedEnvelope);
        }
        if e.interface_revision != INTERFACE_REVISION {
            return Err(NamespaceError::WrongContract);
        }
        if !e.expects_reply
            || e.delegated
            || e.delegation_depth != 0
            || e.current_sender != e.origin
            || e.inline_count != 2
            || e.descriptor_word_count != 0
            || e.descriptor_words.iter().any(|w| *w != 0)
            || e.attachments[e.attachment_count as usize..]
                .iter()
                .any(|h| *h != RawHandle::INVALID)
        {
            return Err(NamespaceError::WrongShape);
        }
        let h = &e.attachments;
        let words = e.inline_words;
        let r = match e.operation {
            USER_LOOKUP if e.attachment_count == 2 && words[1] == 0 => {
                Self::lookup(h[0], h[1], words[0] as usize, e.deadline)
            }
            USER_LAUNCH if e.attachment_count == 6 => Self::launch(
                h[0],
                h[1],
                words[0] as usize,
                words[1],
                [h[2], h[3], h[4], h[5]],
                e.deadline,
                e.deadline,
            ),
            USER_OBSERVE if e.attachment_count == 1 => {
                Self::observe(h[0], words[0], words[1], e.deadline)
            }
            USER_STOP if e.attachment_count == 1 => {
                Self::stop(h[0], words[0], words[1], e.deadline)
            }
            _ => return Err(NamespaceError::WrongShape),
        };
        r.ok_or(NamespaceError::WrongBounds)
    }
}
pub const fn is_operation(operation:OperationId)->bool{matches!(operation,USER_LOOKUP|USER_LAUNCH|USER_OBSERVE|USER_STOP)}
pub fn request_shape(operation:OperationId,count:u8,words:[u64;2],descriptor_words:u8,attachments:u8)->bool{
    descriptor_words==0&&count==2&&match operation{
        USER_LOOKUP=>attachments==2&&(1..=NAME_MAX as u64).contains(&words[0])&&words[1]==0,
        USER_LAUNCH=>attachments==6&&((BODY_HEADER+9)as u64..=BODY_MAX as u64).contains(&words[0])&&words[1]!=0,
        USER_OBSERVE=>attachments==1&&words[0]!=0,
        USER_STOP=>attachments==1&&words[0]!=0&&words[1]!=0,
        _=>false,
    }
}
pub fn validate_request(r: CapInvokeRequest) -> Result<(), KernelStatus> {
    let c = r.control;
    let shape = match c.operation() {
        USER_LOOKUP => {
            c.attachment_count() == 2
                && (1..=NAME_MAX as u64).contains(&r.inline_words[0])
                && r.inline_words[1] == 0
        }
        USER_LAUNCH => {
            c.attachment_count() == 6
                && ((BODY_HEADER + 9) as u64..=BODY_MAX as u64).contains(&r.inline_words[0])
                && r.inline_words[1] != 0
        }
        USER_OBSERVE => c.attachment_count() == 1 && r.inline_words[0] != 0,
        USER_STOP => c.attachment_count() == 1 && r.inline_words[0] != 0 && r.inline_words[1] != 0,
        _ => false,
    };
    if !shape
        || c.mode() != InvokeMode::Start
        || c.inline_count() != 2
        || !finite(r.deadline)
        || !kind(r.descriptor, HandleType::Buffer)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

/// Exact canonical target followed by dense UTF-8 argv records; no environment is fabricated.
pub struct LaunchBody<'a> {
    bytes: &'a [u8],
    argc: usize,
    foreground_epoch: u64,
}
impl<'a> LaunchBody<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < BODY_HEADER
            || bytes.len() > BODY_MAX
            || &bytes[..8] != MAGIC
            || u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize != bytes.len()
        {
            return None;
        }
        let foreground_epoch = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        if foreground_epoch == 0 { return None; }
        NativeTargetReference::parse(&bytes[24..BODY_HEADER]).ok()?;
        let argc = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        if argc == 0 || argc > crate::startup_abi::STARTUP_ARG_MAX_COUNT {
            return None;
        }
        let mut end = BODY_HEADER.checked_add(argc.checked_mul(8)?)?;
        if end > bytes.len() {
            return None;
        }
        for i in 0..argc {
            let p = BODY_HEADER + i * 8;
            let start = u32::from_le_bytes(bytes[p..p + 4].try_into().ok()?) as usize;
            let len = u32::from_le_bytes(bytes[p + 4..p + 8].try_into().ok()?) as usize;
            if start != end {
                return None;
            }
            end = end.checked_add(len)?;
            let arg = bytes.get(start..end)?;
            core::str::from_utf8(arg).ok()?;
            if arg.contains(&0) || (i == 0 && arg.is_empty()) {
                return None;
            }
        }
        if end != bytes.len() {
            return None;
        }
        Some(Self { bytes, argc, foreground_epoch })
    }
    pub fn target(&self) -> NativeTargetReference<'a> {
        NativeTargetReference::parse(&self.bytes[24..BODY_HEADER]).unwrap()
    }
    pub const fn argc(&self) -> usize {
        self.argc
    }
    pub const fn foreground_epoch(&self) -> u64 { self.foreground_epoch }
    pub fn arg(&self, index: usize) -> Option<&'a [u8]> {
        if index >= self.argc {
            return None;
        }
        let p = BODY_HEADER + index * 8;
        let start = u32::from_le_bytes(self.bytes[p..p + 4].try_into().ok()?) as usize;
        let len = u32::from_le_bytes(self.bytes[p + 4..p + 8].try_into().ok()?) as usize;
        self.bytes.get(start..start + len)
    }
    pub fn encode(
        target: NativeTargetReference<'_>,
        args: &[&[u8]],
        foreground_epoch: u64,
        out: &mut [u8; BODY_MAX],
    ) -> Option<usize> {
        if foreground_epoch == 0 || args.is_empty() || args.len() > crate::startup_abi::STARTUP_ARG_MAX_COUNT {
            return None;
        }
        let mut end = BODY_HEADER + args.len() * 8;
        out.fill(0);
        out[..8].copy_from_slice(MAGIC);
        out[12..16].copy_from_slice(&(args.len() as u32).to_le_bytes());
        out[16..24].copy_from_slice(&foreground_epoch.to_le_bytes());
        target.encode_into(&mut out[24..BODY_HEADER]).ok()?;
        for (i, arg) in args.iter().enumerate() {
            let next = end.checked_add(arg.len())?;
            if next > BODY_MAX {
                return None;
            }
            let p = BODY_HEADER + i * 8;
            out[p..p + 4].copy_from_slice(&(end as u32).to_le_bytes());
            out[p + 4..p + 8].copy_from_slice(&(arg.len() as u32).to_le_bytes());
            out[end..next].copy_from_slice(arg);
            end = next;
        }
        out[8..12].copy_from_slice(&(end as u32).to_le_bytes());
        LaunchBody::parse(&out[..end])?;
        Some(end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub operation: u64,
    pub epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: NamespaceStatus,
    pub receipt: Option<Receipt>,
    pub snapshot: Option<RawHandle>,
}
impl Reply {
    /// Lookup success has one exact TARGET_BYTES Snapshot; Observe's optional Snapshot is the
    /// original COMPLETION_RECORD_BYTES. Launch/Stop never transfer the pinned coordinator.
    pub fn decode(
        operation: OperationId,
        e: &InvocationResultEnvelope,
    ) -> Result<Self, NamespaceError> {
        if !e.is_well_formed()
            || e.transport_status != KernelStatus::Success
            || e.delivery_status != KernelStatus::Success
        {
            return Err(NamespaceError::MalformedEnvelope);
        }
        let status =
            NamespaceStatus::from_raw(e.provider_status).ok_or(NamespaceError::WrongStatus)?;
        let count = e.result_attachment_count;
        if e.delivered_attachment_count != count || count > 1 {
            return Err(NamespaceError::WrongShape);
        }
        let snapshot = if count == 1 {
            if !kind(e.attachments[0], HandleType::Buffer) {
                return Err(NamespaceError::WrongHandle);
            }
            Some(e.attachments[0])
        } else {
            None
        };
        if status != NamespaceStatus::Ok {
            if e.inline_words != [0; 2] || count != 0 {
                return Err(NamespaceError::WrongShape);
            }
            return Ok(Self {
                status,
                receipt: None,
                snapshot: None,
            });
        }
        let receipt = match operation {
            USER_LOOKUP if e.inline_words == [TARGET_BYTES as u64, 0] && count == 1 => None,
            USER_LAUNCH | USER_STOP
                if e.inline_words[0] != 0 && e.inline_words[1] != 0 && count == 0 =>
            {
                Some(Receipt {
                    operation: e.inline_words[0],
                    epoch: e.inline_words[1],
                })
            }
            USER_OBSERVE if e.inline_words[0] != 0 && e.inline_words[1] != 0 => Some(Receipt {
                operation: e.inline_words[0],
                epoch: e.inline_words[1],
            }),
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self {
            status,
            receipt,
            snapshot,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_target_argv_and_move_lease_are_canonical() {
        use crate::native_action::{DeploymentRealm, NativeActionReference};
        let target = NativeTargetReference {
            assembly_object_id: [1; 32],
            action: NativeActionReference {
                source_object_id: [2; 32],
                realm: DeploymentRealm::User(7),
                name: "cat",
            },
        };
        let mut bytes = [0; BODY_MAX];
        let n = LaunchBody::encode(target, &[b"cat", b"notes/a"], 9, &mut bytes).unwrap();
        let body = LaunchBody::parse(&bytes[..n]).unwrap();
        assert_eq!(body.target(), target);
        assert_eq!(body.arg(1), Some(&b"notes/a"[..]));
        bytes[BODY_HEADER] = 0;
        assert!(LaunchBody::parse(&bytes[..n]).is_none());
        let h = |s, k| RawHandle::new(s, 1, k).unwrap();
        let end = AbsoluteDeadline::new(100, 3);
        let lease = AbsoluteDeadline::new(500, 3);
        let req = Request::launch(
            h(1, HandleType::Namespace),
            h(10, HandleType::Buffer),
            n,
            1,
            [
                h(11, HandleType::ByteSource),
                h(12, HandleType::ByteSink),
                h(13, HandleType::ByteSink),
                h(14, HandleType::ServiceReference),
            ],
            end,
            lease,
        )
        .unwrap();
        let mut descriptor = [0; DESCRIPTOR_MAX];
        assert_eq!(req.encode_descriptor(&mut descriptor), 272);
        for i in 0..6 {
            let a = HandleAttachment::from_le_bytes(
                descriptor[32 + i * 40..72 + i * 40].try_into().unwrap(),
            );
            assert_eq!(a.deadline_ticks, if i < 2 { 100 } else { 500 });
            assert_eq!(
                a.transfer_mode,
                if i < 2 {
                    TransferMode::Borrow as u8
                } else {
                    TransferMode::Move as u8
                }
            );
        }
        assert!(Request::stop(h(1, HandleType::Namespace), 9, 0, end).is_none());
        assert!(Request::observe(h(1, HandleType::Namespace), 9, 0, end).is_some());
    }
}
