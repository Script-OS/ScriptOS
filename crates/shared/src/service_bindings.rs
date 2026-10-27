//! Immutable StartupData values copied from one checked deployment's service-client edges.
//! These rows select approved callers; live sender identity still comes from the original Reply.
use crate::caller_source::CallerSource;
use crate::{
    interface_contract::{self, OperationContract, Semantics},
    invocation_policy::{
        BulkTerminalDisposition, InvocationCallKind, InvocationPolicyRuleProfile,
        InvocationTransferModeSet as TransferModes,
    },
    kernel_abi::{
        HandleType, OperationId, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE,
    },
    startup_abi::EntryContractId,
};
#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
use crate::{
    entry_contract::{Presence, Purpose, Slot},
    interface_contract::InterfaceContract,
    package_service_requirements::ServiceRequirement,
};

pub const HEADER_BYTES: usize = 56;
pub const CLIENT_BYTES: usize = 48;
const MAGIC: &[u8; 8] = b"SOSSVC01";
#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub const CONTRACT_SCRATCH_BYTES: usize = 16384;

pub const IDENTITY_ORDINARY_ENTRY_CONTRACT_ID: EntryContractId =
    crate::system_boot::IDENTITY_ENTRY_CONTRACT_ID;
pub const CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID: EntryContractId =
    crate::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID;

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn identity_entry_slots() -> [Slot; 6] {
    [
        slot(0, HandleType::Process, Purpose::ProcessSelf, None),
        slot(1, HandleType::Namespace, Purpose::Namespace, None),
        slot(2, HandleType::Clock, Purpose::EntrySpecific, None),
        slot(3, HandleType::Endpoint, Purpose::ServiceProvider, Some(identity_interface())),
        slot(4, HandleType::Endpoint, Purpose::EntrySpecific, Some(raw_recovery_interface())),
        slot(5, HandleType::Endpoint, Purpose::EntrySpecific, Some(mm_bulk_interface())),
    ]
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn credential_entry_slots() -> [Slot; 8] {
    [
        slot(0, HandleType::Process, Purpose::ProcessSelf, None),
        slot(1, HandleType::Namespace, Purpose::Namespace, None),
        slot(2, HandleType::Clock, Purpose::EntrySpecific, None),
        slot(3, HandleType::Endpoint, Purpose::EntrySpecific, Some(raw_recovery_interface())),
        slot(4, HandleType::Endpoint, Purpose::EntrySpecific, Some(mm_bulk_interface())),
        slot(5, HandleType::Endpoint, Purpose::ServiceClient, Some(identity_interface())),
        slot(6, HandleType::Endpoint, Purpose::EntrySpecific, Some(random_interface())),
        slot(7, HandleType::Endpoint, Purpose::ServiceProvider, Some(credential_interface())),
    ]
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
fn slot(target_slot: u32, kind: HandleType, purpose: Purpose, interface: Option<ServiceRequirement>) -> Slot {
    Slot { target_slot, kind, purpose, presence: Presence::Required, interface }
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
/// 每个接口直调自己的 encoder：闭包 call-depth 证明要求无 fn 指针间接层
/// （静态分派取代运行时函数指针，与 AllocationFailure 的处理一致）。
macro_rules! requirement {
    ($encode:ident) => {{
        let mut scratch = [0; CONTRACT_SCRATCH_BYTES];
        let length = $encode(&mut scratch).expect("fixed ordinary service interface");
        let contract = InterfaceContract::parse(&scratch[..length]).expect("fixed interface parses");
        ServiceRequirement {
            interface_id: contract.interface_id(),
            interface_revision: contract.revision(),
            contract_digest: contract.digest(),
        }
    }};
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn identity_interface() -> ServiceRequirement {
    requirement!(encode_identity_interface)
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn raw_recovery_interface() -> ServiceRequirement {
    requirement!(encode_raw_recovery_interface)
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn mm_bulk_interface() -> ServiceRequirement {
    requirement!(encode_mm_bulk_interface)
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn random_interface() -> ServiceRequirement {
    requirement!(encode_random_interface)
}

pub fn encode_identity_interface(output: &mut [u8]) -> Result<usize, interface_contract::Error> {
    let operations = [crate::system_boot::IDENTITY_INVOCATION_RULES[0], crate::system_boot::IDENTITY_INVOCATION_RULES[1]].map(|rule| {
        let operation = operation_from_rule(rule);
        let protocol = match rule.operation {
            crate::identity_service::DESCRIBE_RECOVERY => [
                "Request: no inline words; descriptor word0 is buffer offset; one borrowed read/write Buffer attachment.\n",
                "Reply: two inline words; zero attachments; observation header is written to the Buffer.\n",
                "Errors: provider status is typed; transport and delivery failures remain separate.\n",
                "Units: one recovery observation request; the buffer window is reserved before Start.\n",
                "Deadline: finite absolute deadline in the current ClockEpoch.\n",
                "Cancel: cancellation does not imply that a provider write was undone.\n",
                "Replay: repeat only after terminal custody and with a fresh invocation.\n",
                "Stream: none\n",
                "Rights: Endpoint INVOKE and one borrowed Buffer with READ|WRITE, budget 1, depth 0.\n",
                "Audit: record typed status and caller identity; do not include observation contents.\n",
            ],
            crate::identity_service::RESOLVE_CREATION => [
                "Request: no inline words; descriptor word0 is offset and words1..4 identify the creation event; one borrowed read/write Buffer.\n",
                "Reply: two inline words; zero attachments; bounded creation observation is written to the Buffer.\n",
                "Errors: provider status is typed; transport and delivery failures remain separate.\n",
                "Units: one creation lookup; reserve the maximum observation window before Start.\n",
                "Deadline: finite absolute deadline in the current ClockEpoch.\n",
                "Cancel: cancellation does not imply that a provider write was undone.\n",
                "Replay: retry only with the same immutable event id after terminal custody.\n",
                "Stream: none\n",
                "Rights: Endpoint INVOKE and one borrowed Buffer with READ|WRITE, budget 1, depth 0.\n",
                "Audit: record typed status and caller identity; do not include event or observation contents.\n",
            ],
            _ => unreachable!(),
        };
        (operation, protocol)
    });
    let creation = crate::identity_service::creation_contracts();
    let admission=crate::identity_admission::contracts();
    let operations = [operations[0], operations[1], creation[0], creation[1], creation[2],
        crate::identity_service::authentication_contract(),admission[0],admission[1]];
    interface_contract::encode(
        crate::identity_service::INTERFACE_ID,
        crate::identity_service::INTERFACE_REVISION,
        &operations,
        output,
    )
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn credential_interface() -> ServiceRequirement { requirement!(encode_credential_interface) }

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn terminal_interface() -> ServiceRequirement { requirement!(encode_terminal_interface) }

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn encode_terminal_interface(output: &mut [u8]) -> Result<usize, interface_contract::Error> {
    use crate::terminal_service as terminal;
    let borrowed = |operation| buffered_operation(
        operation, [0, 0], [4, 4], BulkTerminalDisposition::ReturnOnAnyTerminal, 1,
    );
    let protocol = [
        "Request: exact operation-specific session, epoch, sequence, or bounded stream words; no UserId, process or authority handles.\n",
        "Reply: two inline words; ReadInput alone may copy the returned byte prefix into its borrowed Buffer.\n",
        "Errors: Terminal provider status is typed; transport and delivery failures remain separate.\n",
        "Units: one bounded session action; ReadInput and WriteOutput carry at most 256 bytes.\n",
        "Deadline: finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: interrupt events retain the ForegroundEpoch sampled when input arrived; stale epochs cannot stop a later pipeline.\n",
        "Replay: Attach accepts idempotent current or increasing ForegroundEpoch values; captured controls retain their event epoch.\n",
        "Stream: ReadInput and WriteOutput use only their single bounded borrowed Buffer.\n",
        "Rights: Endpoint INVOKE; stream Buffer is borrowed READ|WRITE with operation budget 1 and depth 0.\n",
        "Audit: retain operation, typed status and trusted caller identity; exclude input/output bytes.\n",
    ];
    let operations = [
        (operation(terminal::PREPARE_DETACHED, [1, 1], [0, 0], None,
            BulkTerminalDisposition::NoBulk, [0, 0], None), protocol),
        (operation(terminal::ATTACH, [2, 2], [1, 1], None,
            BulkTerminalDisposition::NoBulk, [0, 0], None), protocol),
        (borrowed(terminal::READ_INPUT), protocol),
        (borrowed(terminal::WRITE_OUTPUT), protocol),
        (operation(terminal::POLL_CONTROL, [2, 2], [0, 0], None,
            BulkTerminalDisposition::NoBulk, [0, 0], None), protocol),
        (operation(terminal::CLOSE, [2, 2], [0, 0], None,
            BulkTerminalDisposition::NoBulk, [0, 0], None), protocol),
    ];
    interface_contract::encode(terminal::INTERFACE_ID, terminal::INTERFACE_REVISION, &operations, output)
}

pub use crate::credential_service::encode_interface as encode_credential_interface;

pub fn encode_raw_recovery_interface(output: &mut [u8]) -> Result<usize, interface_contract::Error> {
    use crate::raw_store_service as raw;
    let operations = [
        (buffered_operation(raw::RAW_STORE_OPERATION_DESCRIBE_SESSION, [0, 0], [1, 1], BulkTerminalDisposition::ReturnOnAnyTerminal, 1), [
            "Request: no inline words; descriptor word0 is the observation-buffer offset; one borrowed read/write Buffer.\n",
            "Reply: two inline words; zero attachments; session observation is written to the Buffer.\n",
            "Errors: typed RawStore status; transport and delivery errors are independent.\n",
            "Units: one session-description request; reserve the fixed session observation window first.\n",
            "Deadline: finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: cancellation does not prove that a provider write was undone.\n",
            "Replay: repeat after terminal custody with a fresh invocation.\n",
            "Stream: none\n",
            "Rights: Endpoint INVOKE and Buffer READ|WRITE borrowed with operation budget 1.\n",
            "Audit: retain status and operation identity; exclude session payload bytes.\n",
        ]),
        (buffered_operation(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, [0, 0], [7, 7], BulkTerminalDisposition::ReturnOnAnyTerminal, 1), [
            "Request: no inline words; descriptor words encode object id, object offset, byte count, and Buffer offset; one borrowed read/write Buffer.\n",
            "Reply: two inline words; zero attachments; requested object bytes are written to the Buffer.\n",
            "Errors: typed RawStore status; transport and delivery errors are independent.\n",
            "Units: one bounded object-range read; the caller limits bytes to the service chunk ceiling.\n",
            "Deadline: finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: cancellation does not prove that a provider write was undone.\n",
            "Replay: repeat an immutable range after terminal custody with a fresh invocation.\n",
            "Stream: none\n",
            "Rights: Endpoint INVOKE and Buffer READ|WRITE borrowed with operation budget 1.\n",
            "Audit: retain status and range metadata only; exclude object contents.\n",
        ]),
        (buffered_operation(raw::RAW_STORE_OPERATION_READ_REF, [0, 0], [5, 5], BulkTerminalDisposition::ReturnOnAnyTerminal, 1), [
            "Request: no inline words; descriptor words encode ref key and observation-buffer offset; one borrowed read/write Buffer.\n",
            "Reply: two inline words; zero attachments; ref observation is written to the Buffer.\n",
            "Errors: typed RawStore status; transport and delivery errors are independent.\n",
            "Units: one ref lookup; reserve the fixed ref observation window before Start.\n",
            "Deadline: finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: cancellation does not prove that a provider write was undone.\n",
            "Replay: repeat the same ref lookup after terminal custody with a fresh invocation.\n",
            "Stream: none\n",
            "Rights: Endpoint INVOKE and Buffer READ|WRITE borrowed with operation budget 1.\n",
            "Audit: retain status and ref identity only; exclude observation payload bytes.\n",
        ]),
    ];
    let transaction = [
        operation(raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT, [2,2], [4,4], None, BulkTerminalDisposition::NoBulk, [0,0], None),
        buffered_operation(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, [2,2], [2,2], BulkTerminalDisposition::ReturnOnAnyTerminal, 1),
        operation(raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, [1,1], [0,0], None, BulkTerminalDisposition::NoBulk, [0,0], None),
        operation(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, [1,1], [13,13], None, BulkTerminalDisposition::NoBulk, [0,0], None),
    ].map(|operation| (operation, [
        "Request: canonical original RawStore transaction codec; domain comes from authenticated caller.\n",
        "Reply: original typed RawStore reply; no attachments.\n",
        "Errors: typed status; transport and delivery failure remain separate.\n",
        "Units: one original object put/chunk/commit or Head CAS.\n",
        "Deadline: finite absolute deadline in current ClockEpoch.\n",
        "Cancel: mutation may have committed; reconcile original operation/Head.\n",
        "Replay: retain the same original Raw operation.\n",
        "Stream: original RawStore mutation owner.\n",
        "Rights: Endpoint INVOKE; chunk Buffer Borrow RW budget1 depth0.\n",
        "Audit: operation and status; exclude object contents.\n",
    ]));
    let operations = [operations[0], operations[1], operations[2], transaction[0], transaction[1], transaction[2], transaction[3]];
    interface_contract::encode(
        raw::RAW_STORE_SERVICE_INTERFACE_ID,
        raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
        &operations,
        output,
    )
}

pub fn encode_mm_bulk_interface(output: &mut [u8]) -> Result<usize, interface_contract::Error> {
    use crate::{memory_service as mm, invocation_policy::InvocationAttachmentPolicyProfile as Attachment};
    let reserve = operation(mm::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, [2, 2], [0, 0], None, BulkTerminalDisposition::NoBulk, [0, 0], None);
    let release = operation(mm::MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT, [2, 2], [0, 0], None, BulkTerminalDisposition::NoBulk, [0, 0], None);
    let acquire = operation(mm::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW, [2, 2], [0, 0], None, BulkTerminalDisposition::NoBulk, [0, 1], Some(Attachment::new(HandleType::Buffer, TransferModes::MOVE, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, 1, 0)));
    let reserve_protocol = [
        "Request: two inline words carry request id and canonical device-layout spec; no descriptor or attachments.\n",
        "Reply: two inline words return reservation id and reserved GVA; no attachments.\n",
        "Errors: typed MM provider status; transport and delivery errors are independent.\n",
        "Units: one bounded device-layout reservation; charge it to the sealed caller lifecycle.\n",
        "Deadline: finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: cancellation does not imply that the committed reservation was released.\n",
        "Replay: request id remains stable across Pending retries on the same caller stream.\n",
        "Stream: none\n",
        "Rights: Endpoint INVOKE; no handle attachments are transferred.\n",
        "Audit: record request id, status, and layout dimensions; omit unrelated payload.\n",
    ];
    let release_protocol = [
        "Request: two inline words carry request id and existing reservation id; no descriptor or attachments.\n",
        "Reply: two inline words return the released reservation id and zero; no attachments.\n",
        "Errors: typed MM provider status; transport and delivery errors are independent.\n",
        "Units: one release request for a caller-owned device-layout reservation.\n",
        "Deadline: finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: a canceled release may have taken effect; reconcile by reservation state.\n",
        "Replay: retry only with the same request id after the original invocation is terminal.\n",
        "Stream: none\n",
        "Rights: Endpoint INVOKE; no handle attachments are transferred.\n",
        "Audit: record request id, reservation id, and status; omit mapped contents.\n",
    ];
    let acquire_protocol = [
        "Request: two inline words carry request id and bulk profile key; no descriptor or request attachments.\n",
        "Reply: two inline words return GVA and length; success moves one Buffer, failure moves none.\n",
        "Errors: typed MM provider status; transport and delivery errors are independent.\n",
        "Units: one bulk-window acquisition; the installed profile bounds its mapped page count.\n",
        "Deadline: finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: terminal custody decides whether a returned Buffer may be reused.\n",
        "Replay: request id remains stable across bounded Pending retries on the same caller stream.\n",
        "Stream: none\n",
        "Rights: Endpoint INVOKE; success moves one Buffer with READ|WRITE, budget 1, depth 0.\n",
        "Audit: record request id, profile key, status, GVA and length; omit buffer contents.\n",
    ];
    let anonymous = |id, range| operation(id, [2, 2], if range { [2, 2] } else { [0, 0] },
        None, BulkTerminalDisposition::NoBulk, [0, 0], None);
    let anonymous_protocol = [
        "Request: request id and reservation spec or id; Commit and Decommit carry base-page/count descriptor words.\n",
        "Reply: two scalar words; no attachments.\n",
        "Errors: typed MM status; unknown publication retains the original request.\n",
        "Units: 4KiB owner-private RW/NX pages.\n",
        "Deadline: one finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: committed pages remain owned until Decommit and Release.\n",
        "Replay: keep the request id while pending; higher ids retire old terminal replies.\n",
        "Stream: one increasing request-id stream shared with bulk acquisitions.\n",
        "Rights: Endpoint INVOKE; machine policy fixes class and quota; no handles.\n",
        "Audit: status and reservation ranges; never secret contents.\n",
    ];
    let operations = [
        (reserve, reserve_protocol),
        (release, release_protocol),
        (acquire, acquire_protocol),
        (anonymous(mm::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS, false), anonymous_protocol),
        (anonymous(mm::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS, true), anonymous_protocol),
        (anonymous(mm::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS, true), anonymous_protocol),
        (anonymous(mm::MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS, false), anonymous_protocol),
    ];
    interface_contract::encode(
        mm::MM_SYSTEM_MEMORY_INTERFACE_ID,
        mm::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        &operations,
        output,
    )
}

pub fn encode_random_interface(output: &mut [u8]) -> Result<usize, interface_contract::Error> {
    use crate::{random_service as random, invocation_policy::InvocationAttachmentPolicyProfile as Attachment};
    let describe = operation(random::RANDOM_SERVICE_OPERATION_DESCRIBE_STATE, [0, 0], [0, 0], None, BulkTerminalDisposition::NoBulk, [0, 0], None);
    let fill = operation(random::RANDOM_SERVICE_OPERATION_FILL, [2, 2], [1, 1], Some(Attachment::new(HandleType::Buffer, TransferModes::BORROW, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, 0, 0)), BulkTerminalDisposition::ReturnOnAnyTerminal, [0, 0], None);
    let protocols = [
        [
            "Request: no inline words, descriptor words, or attachments.\n",
            "Reply: two inline words encode state/profile/sequence and entropy epoch; no attachments.\n",
            "Errors: typed random-provider status; transport and delivery errors are independent.\n",
            "Units: one state observation; no random bytes are consumed.\n",
            "Deadline: finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: observation has no external effect and may be retried after terminal custody.\n",
            "Replay: each invocation observes the provider's current sequence and epoch.\n",
            "Stream: none\n",
            "Rights: Endpoint INVOKE; no attachment rights are required.\n",
            "Audit: record status and sequence metadata; exclude entropy material.\n",
        ],
        [
            "Request: two inline words specify byte count and quality; descriptor word0 is zero; one borrowed read/write Buffer.\n",
            "Reply: two inline words report entropy epoch and sequence; no attachments.\n",
            "Errors: typed random-provider status; transport and delivery errors are independent.\n",
            "Units: one bounded fill request; the provider validates length and quality before writing.\n",
            "Deadline: finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: cancellation may discard output; the caller must establish terminal custody before reuse.\n",
            "Replay: never reuse bytes from a canceled invocation; issue a fresh request after terminal custody.\n",
            "Stream: none\n",
            "Rights: Endpoint INVOKE and Buffer READ|WRITE borrowed with operation budget 0.\n",
            "Audit: record status and count metadata only; never emit generated bytes.\n",
        ],
    ];
    let operations = [(describe, protocols[0]), (fill, protocols[1])];
    interface_contract::encode(
        random::RANDOM_SERVICE_INTERFACE_ID,
        random::RANDOM_SERVICE_INTERFACE_REVISION,
        &operations,
        output,
    )
}

fn operation_from_rule(rule: InvocationPolicyRuleProfile) -> OperationContract {
    OperationContract {
        operation: rule.operation,
        semantics: Semantics::Invoke,
        call_kind: rule.call_kind,
        bulk_terminal: rule.decision.bulk_terminal_disposition,
        request_inline: [rule.minimum_inline_words, rule.maximum_inline_words],
        request_descriptor: [rule.minimum_descriptor_words, rule.maximum_descriptor_words],
        request_attachment_count: rule.attachment_count,
        reply_inline: [2, 2],
        reply_attachment_count: [0, 0],
        request_attachments: rule.attachments,
        reply_attachments: InvocationPolicyRuleProfile::empty_attachments(),
    }
}

fn buffered_operation(
    operation_id: OperationId,
    inline: [u8; 2],
    descriptor: [u8; 2],
    terminal: BulkTerminalDisposition,
    budget: u64,
) -> OperationContract {
    operation(
        operation_id,
        inline,
        descriptor,
        Some(crate::invocation_policy::InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            TransferModes::BORROW,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            budget,
            0,
        )),
        terminal,
        [0, 0],
        None,
    )
}

fn operation(
    operation: OperationId,
    inline: [u8; 2],
    descriptor: [u8; 2],
    request_attachment: Option<crate::invocation_policy::InvocationAttachmentPolicyProfile>,
    terminal: BulkTerminalDisposition,
    reply_attachment_count: [u8; 2],
    reply_attachment: Option<crate::invocation_policy::InvocationAttachmentPolicyProfile>,
) -> OperationContract {
    let mut request_attachments = InvocationPolicyRuleProfile::empty_attachments();
    let mut request_attachment_count = 0;
    if let Some(attachment) = request_attachment {
        request_attachments[0] = attachment;
        request_attachment_count = 1;
    }
    let mut reply_attachments = InvocationPolicyRuleProfile::empty_attachments();
    if let Some(attachment) = reply_attachment {
        reply_attachments[0] = attachment;
    }
    OperationContract {
        operation,
        semantics: Semantics::Invoke,
        call_kind: InvocationCallKind::Own,
        bulk_terminal: terminal,
        request_inline: inline,
        request_descriptor: descriptor,
        request_attachment_count,
        reply_inline: [2, 2],
        reply_attachment_count,
        request_attachments,
        reply_attachments,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceClientBinding {
    pub provider_slot: u32,
    pub client: CallerSource,
    pub client_slot: u32,
}

impl ServiceClientBinding {
    pub fn encode(self) -> Option<[u8; CLIENT_BYTES]> {
        CallerSource::new(self.client.source_object_id, self.client.instance)?;
        let mut bytes = [0; CLIENT_BYTES];
        bytes[..4].copy_from_slice(&self.provider_slot.to_le_bytes());
        bytes[4..6].copy_from_slice(&self.client.instance.to_le_bytes());
        bytes[8..40].copy_from_slice(&self.client.source_object_id);
        bytes[40..44].copy_from_slice(&self.client_slot.to_le_bytes());
        Some(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != CLIENT_BYTES || bytes[6..8] != [0; 2] || bytes[44..] != [0; 4] { return None; }
        Some(Self { provider_slot: u32::from_le_bytes(bytes[..4].try_into().ok()?),
            client: CallerSource::new(bytes[8..40].try_into().ok()?, u16::from_le_bytes(bytes[4..6].try_into().ok()?))?,
            client_slot: u32::from_le_bytes(bytes[40..44].try_into().ok()?) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceBindings<'a> { own: CallerSource, rows: &'a [u8] }

impl<'a> ServiceBindings<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < HEADER_BYTES || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes() || bytes[10..12] != (HEADER_BYTES as u16).to_le_bytes()
            || bytes[50..56] != [0; 6] { return None; }
        let count = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        if HEADER_BYTES.checked_add(count.checked_mul(CLIENT_BYTES)?)? != bytes.len() { return None; }
        let own = CallerSource::new(bytes[16..48].try_into().ok()?, u16::from_le_bytes(bytes[48..50].try_into().ok()?))?;
        let view = Self { own, rows: &bytes[HEADER_BYTES..] };
        let mut previous = None;
        for row in view.clients() {
            let row = row?;
            let key = (row.provider_slot, row.client.source_object_id, row.client.instance, row.client_slot);
            if previous.is_some_and(|prior| prior >= key) { return None; }
            previous = Some(key);
        }
        Some(view)
    }
    pub const fn own(self) -> CallerSource { self.own }
    pub fn clients(self) -> impl Iterator<Item = Option<ServiceClientBinding>> + 'a {
        self.rows.chunks_exact(CLIENT_BYTES).map(ServiceClientBinding::decode)
    }
    pub fn admits(self, provider_slot: u32, caller: CallerSource) -> bool {
        self.clients().flatten().any(|row| row.provider_slot == provider_slot && row.client == caller)
    }
    pub fn encode(own: CallerSource, rows: &[ServiceClientBinding], output: &mut [u8]) -> Option<usize> {
        CallerSource::new(own.source_object_id, own.instance)?;
        let length = HEADER_BYTES.checked_add(rows.len().checked_mul(CLIENT_BYTES)?)?;
        if output.len() < length || length > crate::startup_abi::STARTUP_DATA_MAX_BYTES { return None; }
        output[..length].fill(0);
        output[..8].copy_from_slice(MAGIC);
        output[8..10].copy_from_slice(&1u16.to_le_bytes());
        output[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
        output[12..16].copy_from_slice(&u32::try_from(rows.len()).ok()?.to_le_bytes());
        output[16..48].copy_from_slice(&own.source_object_id);
        output[48..50].copy_from_slice(&own.instance.to_le_bytes());
        for (row, bytes) in rows.iter().zip(output[HEADER_BYTES..length].chunks_exact_mut(CLIENT_BYTES)) {
            bytes.copy_from_slice(&row.encode()?);
        }
        ServiceBindings::parse(&output[..length])?;
        Some(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(feature = "package-format", feature = "boot-handoff"))]
    fn check_requirement(
        bytes: &mut [u8; CONTRACT_SCRATCH_BYTES],
        encode: fn(&mut [u8]) -> Result<usize, interface_contract::Error>,
        requirement: ServiceRequirement,
    ) {
        let length = encode(bytes).unwrap();
        let contract = InterfaceContract::parse(&bytes[..length]).unwrap();
        assert_eq!(contract.interface_id(), requirement.interface_id);
        assert_eq!(contract.revision(), requirement.interface_revision);
        assert_eq!(contract.digest(), requirement.contract_digest);
    }

    #[cfg(any(feature = "package-format", feature = "boot-handoff"))]
    #[test]
    fn ordinary_recovery_slots_and_identity_rules_match_full_interface_contract() {
        assert_eq!(IDENTITY_ORDINARY_ENTRY_CONTRACT_ID, crate::system_boot::IDENTITY_ENTRY_CONTRACT_ID);
        assert_eq!(CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID, crate::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID);
        let identity_slots = identity_entry_slots();
        assert_eq!(identity_slots.len(), 6);
        assert_eq!(
            identity_slots.map(|slot| (slot.target_slot, slot.kind, slot.purpose, slot.presence)),
            [
                (0, HandleType::Process, Purpose::ProcessSelf, Presence::Required),
                (1, HandleType::Namespace, Purpose::Namespace, Presence::Required),
                (2, HandleType::Clock, Purpose::EntrySpecific, Presence::Required),
                (3, HandleType::Endpoint, Purpose::ServiceProvider, Presence::Required),
                (4, HandleType::Endpoint, Purpose::EntrySpecific, Presence::Required),
                (5, HandleType::Endpoint, Purpose::EntrySpecific, Presence::Required),
            ]
        );
        assert_eq!(identity_slots[3].interface, Some(identity_interface()));
        assert_eq!(identity_slots[4].interface, Some(raw_recovery_interface()));
        assert_eq!(identity_slots[5].interface, Some(mm_bulk_interface()));

        let credential_slots = credential_entry_slots();
        assert_eq!(credential_slots.len(), 8);
        assert_eq!(credential_slots[5].purpose, Purpose::ServiceClient);
        assert_eq!(credential_slots[5].interface, Some(identity_interface()));
        assert_eq!(credential_slots[6].kind, HandleType::Endpoint);
        assert_eq!(credential_slots[6].purpose, Purpose::EntrySpecific);
        assert_eq!(credential_slots[6].interface, Some(random_interface()));
        assert_eq!(credential_slots[7].purpose, Purpose::ServiceProvider);
        assert_eq!(credential_slots[7].interface, Some(credential_interface()));
        assert!(credential_slots.iter().all(|slot| slot.presence == Presence::Required));

        let mut identity_bytes = [0; CONTRACT_SCRATCH_BYTES];
        let identity_length = encode_identity_interface(&mut identity_bytes).unwrap();
        let identity = InterfaceContract::parse(&identity_bytes[..identity_length]).unwrap();
        let identity_requirement = identity_interface();
        assert_eq!(identity.interface_id(), identity_requirement.interface_id);
        assert_eq!(identity.revision(), identity_requirement.interface_revision);
        assert_eq!(identity.digest(), identity_requirement.contract_digest);
        for rule in crate::system_boot::IDENTITY_INVOCATION_RULES {
            let operation = (0..identity.operation_count())
                .filter_map(|index| identity.operation(index))
                .find(|operation| operation.operation == rule.operation)
                .expect("Identity interface contains every machine rule");
            assert!(operation.allows_request_policy(&rule));
        }
        let mut bytes = [0; CONTRACT_SCRATCH_BYTES];
        check_requirement(&mut bytes, encode_raw_recovery_interface, raw_recovery_interface());
        check_requirement(&mut bytes, encode_mm_bulk_interface, mm_bulk_interface());
        check_requirement(&mut bytes, encode_random_interface, random_interface());
        check_requirement(&mut bytes, encode_credential_interface, credential_interface());
    }

    #[test]
    fn checked_client_edges_survive_the_original_startup_data_framing() {
        let own = CallerSource::new([1; 32], 3).unwrap();
        let client = CallerSource::new([1; 32], 4).unwrap();
        let row = ServiceClientBinding { provider_slot: 3, client, client_slot: 6 };
        let mut configuration = [0; HEADER_BYTES + CLIENT_BYTES];
        let length = ServiceBindings::encode(own, &[row], &mut configuration).unwrap();
        let mut startup = [0; crate::startup_abi::STARTUP_DATA_HEADER_BYTES + HEADER_BYTES + CLIENT_BYTES];
        crate::startup_abi::encode_no_environment_service_arguments(
            crate::startup_abi::EntryContractId::new([7; 16]).unwrap(), &[],
            &configuration[..length], &mut startup).unwrap();
        let startup = crate::startup_abi::StartupDataView::parse(&startup).unwrap();
        let binding = ServiceBindings::parse(startup.service_provisioning().unwrap()).unwrap();
        assert_eq!(binding.own(), own);
        assert!(binding.admits(3, client));
        assert!(!binding.admits(2, client));
        assert!(!binding.admits(3, CallerSource::new([2; 32], 4).unwrap()));
        assert!(startup.require_absent_provisioning().is_err());
    }

    #[test]
    fn client_rows_reject_duplicates_and_noncanonical_reserved_bytes() {
        let own = CallerSource::new([1; 32], 3).unwrap();
        let row = ServiceClientBinding { provider_slot: 3,
            client: CallerSource::new([1; 32], 4).unwrap(), client_slot: 6 };
        let mut bytes = [0; HEADER_BYTES + 2 * CLIENT_BYTES];
        assert!(ServiceBindings::encode(own, &[row, row], &mut bytes).is_none());
        let length = ServiceBindings::encode(own, &[row], &mut bytes).unwrap();
        bytes[HEADER_BYTES + 6] = 1;
        assert!(ServiceBindings::parse(&bytes[..length]).is_none());
    }
}
