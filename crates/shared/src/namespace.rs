//! Authority-free wire contract for the ordinary Namespace endpoint and its per-view handle.
//!
//! This module validates framing, kinds and canonical scalar bounds. It does not establish
//! caller identity, mint grants, authenticate a provider, or authorize namespace access.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    CapInvokeRequest, InvocationResultEnvelope, InvokeMode, KernelStatus, OperationId, RawHandle,
    ReceivedInvocationEnvelope, TransferMode, KERNEL_ABI_REVISION,
    MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
};
use crate::startup_abi::EntryContractId;

pub const INTERFACE_ID: [u64; 2] = [0x534f_534e_414d_4553, 1];
pub const INTERFACE_REVISION: u32 = 1;
pub const OPERATION_SET_ID: u64 = 0x534f_534e_5350_0001;

pub const READ: OperationId = OperationId(1);
pub const DESCRIBE_GRANT: OperationId = OperationId(2);
pub const DESCRIBE_BINDING: OperationId = OperationId(3);
/// Selected loader's minimal receipt after verifying its startup binding and configuration.
pub const REPORT_HANDOFF: OperationId = OperationId(4);
/// Selected loader requests one node launch through its exact Namespace view.
pub const LAUNCH_NODE: OperationId = OperationId(6);
/// Stop one loader node through its exact Namespace view.
pub const STOP_NODE: OperationId = OperationId(7);
/// Ordinary node reports service readiness after its startup checks complete.
pub const REPORT_NODE_READY: OperationId = OperationId(8);
/// Loader observes one exact child process epoch through its Namespace view.
pub const OBSERVE_NODE: OperationId = OperationId(9);
/// StartPermit factory operation; operation 5 remains scoped to that intrinsic handle type.
pub const START_PERMIT_CREATE_NAMESPACE: OperationId =
    crate::kernel_abi::START_PERMIT_OPERATION_CREATE_NAMESPACE;
pub const START_PERMIT_OPERATION_CREATE_NAMESPACE: OperationId = START_PERMIT_CREATE_NAMESPACE;
pub const START_PERMIT_OPERATION_STAGE_HANDLES: OperationId =
    crate::kernel_abi::START_PERMIT_OPERATION_STAGE_HANDLES;

pub const RIGHT_READ: u64 = 1;
pub const RIGHT_REPORT_HANDOFF: u64 = 2;
pub const RIGHT_LAUNCH_NODE: u64 = 4;
pub const RIGHT_STOP_NODE: u64 = 8;
pub const RIGHT_REPORT_NODE_READY: u64 = 16;
pub const RIGHT_OBSERVE_NODE: u64 = 32;
pub const fn valid_initial_rights(rights: u64) -> bool {
    rights == RIGHT_READ
        || rights == (RIGHT_READ | RIGHT_REPORT_NODE_READY)
        || rights == (RIGHT_READ | RIGHT_REPORT_HANDOFF)
        || rights == (RIGHT_READ | RIGHT_REPORT_HANDOFF | RIGHT_LAUNCH_NODE | RIGHT_STOP_NODE | RIGHT_OBSERVE_NODE)
}
pub const fn start_right(operation: OperationId) -> Option<u64> {
    match operation {
        READ => Some(RIGHT_READ),
        REPORT_HANDOFF => Some(RIGHT_REPORT_HANDOFF),
        LAUNCH_NODE => Some(RIGHT_LAUNCH_NODE),
        STOP_NODE => Some(RIGHT_STOP_NODE),
        REPORT_NODE_READY => Some(RIGHT_REPORT_NODE_READY),
        OBSERVE_NODE => Some(RIGHT_OBSERVE_NODE),
        _ => None,
    }
}
pub const READ_MAX_BYTES: u64 = 480;
/// Assembler-owned immutable configuration for the one selected loader instance.
pub const LOADER_CONFIGURATION_PATH: &str = "/system/loader/configuration";
pub const CORE_INITIAL_PLAN_REVISION: u64 = 1;
pub const CORE_INITIAL_PLAN_WORDS: usize = 11;
pub const READ_DESCRIPTOR_BYTES: usize = 120;
pub const HANDOFF_DESCRIPTOR_BYTES: usize = 72;
pub const FACTORY_DESCRIPTOR_BYTES: usize = 136;
pub const RESPONSE_MOVE_DESCRIPTOR_BYTES: usize = 72;
pub const PROCESS_SELF_STAGE_DESCRIPTOR_BYTES: usize = 72;
pub const STAGE_NAMESPACE_DESCRIPTOR_BYTES: usize = 80;

const READ_WORDS: u16 = 1;
const READ_ATTACHMENTS: u16 = 2;
const HANDOFF_ATTACHMENTS: u16 = 1;
const FACTORY_WORDS: u16 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceError {
    MalformedEnvelope,
    WrongContract,
    WrongShape,
    WrongHandle,
    WrongBounds,
    WrongDescriptor,
    WrongStatus,
}

/// Exact initial ProcessSelf + Namespace slot facts admitted by the frozen core profile.
/// The bounded rights, fixed operation ceilings, and delegation depths are encoded in `words()` so the
/// plan is the same canonical 11-word value at Assembly admission, factory birth, and PM Start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreInitialPlan {
    entry_contract_id: EntryContractId,
    process_self_slot: u32,
    namespace_slot: u32,
    namespace_rights: u64,
    deadline: AbsoluteDeadline,
}

impl CoreInitialPlan {
    pub fn new(
        entry_contract_id: EntryContractId,
        process_self_slot: u32,
        namespace_slot: u32,
        deadline: AbsoluteDeadline,
    ) -> Option<Self> {
        if process_self_slot == namespace_slot
            || deadline.ticks == 0
            || deadline.ticks == u64::MAX
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return None;
        }
        Some(Self {
            entry_contract_id,
            process_self_slot,
            namespace_slot,
            namespace_rights: RIGHT_READ,
            deadline,
        })
    }

    /// The original assembler may choose this only for its exact selected loader target.
    pub const fn with_handoff(mut self) -> Self {
        self.namespace_rights = RIGHT_READ | RIGHT_REPORT_HANDOFF;
        self
    }

    /// The original assembler may choose this only for an ordinary node target.
    pub const fn with_node_ready_report(mut self) -> Self {
        self.namespace_rights = RIGHT_READ | RIGHT_REPORT_NODE_READY;
        self
    }

    /// The original assembler may choose this only for its exact selected loader target.
    pub const fn with_loader_control(mut self) -> Self {
        self.namespace_rights = RIGHT_READ | RIGHT_REPORT_HANDOFF | RIGHT_LAUNCH_NODE | RIGHT_STOP_NODE | RIGHT_OBSERVE_NODE;
        self
    }

    pub fn from_words(words: &[u64]) -> Result<Self, NamespaceError> {
        if words.len() != CORE_INITIAL_PLAN_WORDS || words[0] != CORE_INITIAL_PLAN_REVISION {
            return Err(NamespaceError::WrongDescriptor);
        }
        if words[3] > u32::MAX as u64
            || words[4] != 1
            || words[5] != 1
            || words[6] > u32::MAX as u64
            || !valid_initial_rights(words[7])
            || words[8] != 1
            || words[10] == 0
            || words[10] > u32::MAX as u64
        {
            return Err(NamespaceError::WrongBounds);
        }
        let mut id = [0u8; 16];
        id[..8].copy_from_slice(&words[1].to_le_bytes());
        id[8..].copy_from_slice(&words[2].to_le_bytes());
        let entry_contract_id = EntryContractId::new(id).ok_or(NamespaceError::WrongBounds)?;
        let plan = Self::new(
            entry_contract_id,
            words[3] as u32,
            words[6] as u32,
            AbsoluteDeadline::new(words[9], words[10] as u32),
        )
        .ok_or(NamespaceError::WrongBounds)?;
        Ok(match words[7] {
            RIGHT_READ => plan,
            rights if rights == (RIGHT_READ | RIGHT_REPORT_NODE_READY) => plan.with_node_ready_report(),
            rights if rights == (RIGHT_READ | RIGHT_REPORT_HANDOFF) => plan.with_handoff(),
            _ => plan.with_loader_control(),
        })
    }

    pub const fn words(self) -> [u64; CORE_INITIAL_PLAN_WORDS] {
        let id = self.entry_contract_id.bytes();
        [
            CORE_INITIAL_PLAN_REVISION,
            u64::from_le_bytes([
                id[0], id[1], id[2], id[3], id[4], id[5], id[6], id[7],
            ]),
            u64::from_le_bytes([
                id[8], id[9], id[10], id[11], id[12], id[13], id[14], id[15],
            ]),
            self.process_self_slot as u64,
            1,
            1,
            self.namespace_slot as u64,
            self.namespace_rights,
            1,
            self.deadline.ticks,
            self.deadline.clock_epoch as u64,
        ]
    }

    pub const fn entry_contract_id(self) -> EntryContractId {
        self.entry_contract_id
    }

    pub const fn process_self_slot(self) -> u32 {
        self.process_self_slot
    }

    pub const fn namespace_slot(self) -> u32 {
        self.namespace_slot
    }

    pub const fn deadline(self) -> AbsoluteDeadline {
        self.deadline
    }

    pub const fn process_self_rights(self) -> u64 {
        1
    }

    pub const fn process_self_operation_budget_ceiling(self) -> u64 {
        1
    }

    pub const fn process_self_delegation_depth(self) -> u8 {
        0
    }

    pub const fn namespace_rights(self) -> u64 {
        self.namespace_rights
    }

    pub const fn namespace_operation_budget_ceiling(self) -> u64 {
        1
    }

    pub const fn namespace_delegation_depth(self) -> u8 {
        0
    }
}

/// One exact own Read request. `from_wire` checks canonical descriptor framing and the received
/// envelope's scalar/handle facts; it does not read the path Buffer or authorize either handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRequest {
    offset: u64,
    count: u64,
    path_length: u64,
    path_buffer: RawHandle,
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl ReadRequest {
    pub fn new(
        offset: u64,
        count: u64,
        path_buffer: RawHandle,
        namespace: RawHandle,
        path_length: u64,
        deadline: AbsoluteDeadline,
    ) -> Option<Self> {
        if path_buffer.decode()?.kind != HandleType::Buffer
            || namespace.decode()?.kind != HandleType::Namespace
            || path_length == 0
            || path_length > 480
            || !valid_read_bounds(offset, count)
            || !valid_deadline(deadline)
        {
            return None;
        }
        Some(Self { offset, count, path_length, path_buffer, namespace, deadline })
    }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
    ) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() {
            return Err(NamespaceError::MalformedEnvelope);
        }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != READ {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply
            || envelope.delegated
            || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin
            || envelope.inline_count != 2
            || envelope.descriptor_word_count != READ_WORDS as u8
            || envelope.attachment_count != READ_ATTACHMENTS as u8
            || envelope.descriptor_words[1..].iter().any(|word| *word != 0)
            || envelope.attachments[2..]
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
            || envelope.deadline.ticks == 0
            || envelope.deadline.clock_epoch == 0
        {
            return Err(NamespaceError::WrongShape);
        }
        let path_length = envelope.descriptor_words[0];
        let count = envelope.inline_words[1];
        let path_buffer = envelope.attachments[0];
        let namespace = envelope.attachments[1];
        if path_buffer.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            || namespace.decode().is_none_or(|parts| parts.kind != HandleType::Namespace)
        {
            return Err(NamespaceError::WrongHandle);
        }
        Self::new(
            envelope.inline_words[0],
            count,
            path_buffer,
            namespace,
            path_length,
            envelope.deadline,
        )
        .ok_or(NamespaceError::WrongBounds)
    }

    /// Canonical 120-byte descriptor with path Buffer Borrow and exact Namespace Borrow.
    pub fn encode_descriptor(
        path_buffer: RawHandle,
        namespace: RawHandle,
        path_length: u64,
        deadline: AbsoluteDeadline,
    ) -> Option<[u8; READ_DESCRIPTOR_BYTES]> {
        if path_buffer.decode()?.kind != HandleType::Buffer
            || namespace.decode()?.kind != HandleType::Namespace
            || path_length == 0
            || path_length > 480
            || !valid_deadline(deadline)
        {
            return None;
        }
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: READ_WORDS,
            attachment_count: READ_ATTACHMENTS,
            words_offset: 32,
            attachments_offset: 40,
            total_bytes: READ_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachments = [
            HandleAttachment {
                handle: path_buffer,
                rights: RIGHT_READ,
                deadline_ticks: deadline.ticks,
                operation_budget_ceiling: 0,
                deadline_epoch: deadline.clock_epoch,
                transfer_mode: TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            },
            HandleAttachment {
                handle: namespace,
                rights: 0,
                deadline_ticks: deadline.ticks,
                operation_budget_ceiling: 0,
                deadline_epoch: deadline.clock_epoch,
                transfer_mode: TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            },
        ];
        let mut bytes = [0; READ_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..40].copy_from_slice(&path_length.to_le_bytes());
        bytes[40..80].copy_from_slice(&attachments[0].to_le_bytes());
        bytes[80..120].copy_from_slice(&attachments[1].to_le_bytes());
        Some(bytes)
    }

    pub const fn offset(self) -> u64 { self.offset }
    pub const fn count(self) -> u64 { self.count }
    pub const fn path_length(self) -> u64 { self.path_length }
    pub const fn path_buffer(self) -> RawHandle { self.path_buffer }
    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
}

/// Scalar-free report. The exact caller is authenticated by the Namespace target and its
/// borrowed view; the assembler derives the selected operation and PM epoch from that binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandoffRequest {
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl HandoffRequest {
    pub fn new(namespace: RawHandle, deadline: AbsoluteDeadline) -> Option<Self> {
        if namespace.decode()?.kind != HandleType::Namespace || !valid_deadline(deadline) {
            return None;
        }
        Some(Self { namespace, deadline })
    }

    pub fn from_envelope(envelope: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() {
            return Err(NamespaceError::MalformedEnvelope);
        }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != REPORT_HANDOFF {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply
            || envelope.delegated
            || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin
            || envelope.inline_count != 0
            || envelope.inline_words.iter().any(|word| *word != 0)
            || envelope.descriptor_word_count != 0
            || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != HANDOFF_ATTACHMENTS as u8
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(NamespaceError::WrongShape);
        }
        Self::new(envelope.attachments[0], envelope.deadline)
            .ok_or(NamespaceError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> [u8; HANDOFF_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 0,
            attachment_count: HANDOFF_ATTACHMENTS,
            words_offset: 0,
            attachments_offset: 32,
            total_bytes: HANDOFF_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.namespace,
            rights: 0,
            deadline_ticks: self.deadline.ticks,
            operation_budget_ceiling: 0,
            deadline_epoch: self.deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut bytes = [0; HANDOFF_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..].copy_from_slice(&attachment.to_le_bytes());
        bytes
    }

    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
}

/// Ordinary node readiness report over the caller's exact borrowed Namespace view.
/// Its shape intentionally matches a scalar-free report without sharing Handoff semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportNodeReadyRequest {
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl ReportNodeReadyRequest {
    pub fn new(namespace: RawHandle, deadline: AbsoluteDeadline) -> Option<Self> {
        if namespace.decode()?.kind != HandleType::Namespace || !valid_deadline(deadline) {
            return None;
        }
        Some(Self { namespace, deadline })
    }

    pub fn from_envelope(envelope: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() { return Err(NamespaceError::MalformedEnvelope); }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != REPORT_NODE_READY {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply || envelope.delegated || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin || envelope.inline_count != 0
            || envelope.inline_words != [0; 2] || envelope.descriptor_word_count != 0
            || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != HANDOFF_ATTACHMENTS as u8
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
        { return Err(NamespaceError::WrongShape); }
        Self::new(envelope.attachments[0], envelope.deadline).ok_or(NamespaceError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> [u8; HANDOFF_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION, header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0, word_count: 0, attachment_count: HANDOFF_ATTACHMENTS,
            words_offset: 0, attachments_offset: 32, total_bytes: HANDOFF_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0, context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.namespace, rights: 0, deadline_ticks: self.deadline.ticks,
            operation_budget_ceiling: 0, deadline_epoch: self.deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8, delegation_depth: 0, reserved: 0,
        };
        let mut bytes = [0; HANDOFF_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..].copy_from_slice(&attachment.to_le_bytes());
        bytes
    }

    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
}

/// Start one loader node through an exact borrowed Namespace view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchNodeRequest {
    node_id: u32,
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl LaunchNodeRequest {
    pub fn new(node_id: u32, namespace: RawHandle, deadline: AbsoluteDeadline) -> Option<Self> {
        if node_id == 0
            || namespace.decode()?.kind != HandleType::Namespace
            || !valid_deadline(deadline)
        {
            return None;
        }
        Some(Self { node_id, namespace, deadline })
    }

    pub fn from_envelope(envelope: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() {
            return Err(NamespaceError::MalformedEnvelope);
        }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != LAUNCH_NODE {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply
            || envelope.delegated
            || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin
            || envelope.inline_count != 1
            || envelope.inline_words[1] != 0
            || envelope.descriptor_word_count != 0
            || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != HANDOFF_ATTACHMENTS as u8
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(NamespaceError::WrongShape);
        }
        let node_id = envelope.inline_words[0];
        if node_id == 0 || node_id > u32::MAX as u64 {
            return Err(NamespaceError::WrongBounds);
        }
        Self::new(node_id as u32, envelope.attachments[0], envelope.deadline)
            .ok_or(NamespaceError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> [u8; HANDOFF_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 0,
            attachment_count: HANDOFF_ATTACHMENTS,
            words_offset: 0,
            attachments_offset: 32,
            total_bytes: HANDOFF_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.namespace,
            rights: 0,
            deadline_ticks: self.deadline.ticks,
            operation_budget_ceiling: 0,
            deadline_epoch: self.deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut bytes = [0; HANDOFF_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..].copy_from_slice(&attachment.to_le_bytes());
        bytes
    }

    pub const fn node_id(self) -> u32 { self.node_id }
    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
    pub const fn inline_words(self) -> [u64; 2] { [self.node_id as u64, 0] }
}

/// Stop one loader node through an exact borrowed Namespace view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopNodeRequest {
    node_id: u32,
    child_epoch: u64,
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl StopNodeRequest {
    pub fn new(node_id: u32, child_epoch: u64, namespace: RawHandle, deadline: AbsoluteDeadline) -> Option<Self> {
        if node_id == 0 || child_epoch == 0
            || namespace.decode()?.kind != HandleType::Namespace
            || !valid_deadline(deadline)
        { return None; }
        Some(Self { node_id, child_epoch, namespace, deadline })
    }

    pub fn from_envelope(envelope: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() { return Err(NamespaceError::MalformedEnvelope); }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != STOP_NODE {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply || envelope.delegated || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin || envelope.inline_count != 2
            || envelope.descriptor_word_count != 0 || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != HANDOFF_ATTACHMENTS as u8
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
        { return Err(NamespaceError::WrongShape); }
        let node_id = envelope.inline_words[0];
        let child_epoch = envelope.inline_words[1];
        if node_id == 0 || node_id > u32::MAX as u64 || child_epoch == 0 {
            return Err(NamespaceError::WrongBounds);
        }
        Self::new(node_id as u32, child_epoch, envelope.attachments[0], envelope.deadline)
            .ok_or(NamespaceError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> [u8; HANDOFF_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION, header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0, word_count: 0, attachment_count: HANDOFF_ATTACHMENTS,
            words_offset: 0, attachments_offset: 32, total_bytes: HANDOFF_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0, context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.namespace, rights: 0, deadline_ticks: self.deadline.ticks,
            operation_budget_ceiling: 0, deadline_epoch: self.deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8, delegation_depth: 0, reserved: 0,
        };
        let mut bytes = [0; HANDOFF_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..].copy_from_slice(&attachment.to_le_bytes());
        bytes
    }
    pub const fn node_id(self) -> u32 { self.node_id }
    pub const fn child_epoch(self) -> u64 { self.child_epoch }
    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
    pub const fn inline_words(self) -> [u64; 2] { [self.node_id as u64, self.child_epoch] }
}

/// Observe one exact child epoch through the loader's borrowed Namespace view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObserveNodeRequest {
    node_id: u32,
    child_epoch: u64,
    namespace: RawHandle,
    deadline: AbsoluteDeadline,
}

impl ObserveNodeRequest {
    pub fn new(node_id: u32, child_epoch: u64, namespace: RawHandle, deadline: AbsoluteDeadline) -> Option<Self> {
        if node_id == 0 || child_epoch == 0 || namespace.decode()?.kind != HandleType::Namespace
            || !valid_deadline(deadline)
        { return None; }
        Some(Self { node_id, child_epoch, namespace, deadline })
    }

    pub fn from_envelope(envelope: &ReceivedInvocationEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() { return Err(NamespaceError::MalformedEnvelope); }
        if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != OBSERVE_NODE {
            return Err(NamespaceError::WrongContract);
        }
        if !envelope.expects_reply || envelope.delegated || envelope.delegation_depth != 0
            || envelope.current_sender != envelope.origin || envelope.inline_count != 2
            || envelope.descriptor_word_count != 0 || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != HANDOFF_ATTACHMENTS as u8
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
        { return Err(NamespaceError::WrongShape); }
        let node_id = envelope.inline_words[0];
        let child_epoch = envelope.inline_words[1];
        if node_id == 0 || node_id > u32::MAX as u64 || child_epoch == 0 {
            return Err(NamespaceError::WrongBounds);
        }
        Self::new(node_id as u32, child_epoch, envelope.attachments[0], envelope.deadline)
            .ok_or(NamespaceError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> [u8; HANDOFF_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION, header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0, word_count: 0, attachment_count: HANDOFF_ATTACHMENTS,
            words_offset: 0, attachments_offset: 32, total_bytes: HANDOFF_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0, context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.namespace, rights: 0, deadline_ticks: self.deadline.ticks,
            operation_budget_ceiling: 0, deadline_epoch: self.deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8, delegation_depth: 0, reserved: 0,
        };
        let mut bytes = [0; HANDOFF_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        bytes[32..].copy_from_slice(&attachment.to_le_bytes());
        bytes
    }

    pub const fn node_id(self) -> u32 { self.node_id }
    pub const fn child_epoch(self) -> u64 { self.child_epoch }
    pub const fn namespace(self) -> RawHandle { self.namespace }
    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
    pub const fn inline_words(self) -> [u64; 2] { [self.node_id as u64, self.child_epoch] }
}

/// Validate only the Namespace `cap_invoke` wire shape. Authority and provider state remain
/// kernel/runtime responsibilities.
pub fn validate_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    let control = request.control;
    match control.operation() {
        READ => {
            if control.mode() != InvokeMode::Start
                || control.inline_count() != 2
                || control.attachment_count() != READ_ATTACHMENTS as u8
                || !valid_deadline(request.deadline)
                || !valid_read_bounds(request.inline_words[0], request.inline_words[1])
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        REPORT_HANDOFF => {
            if control.mode() != InvokeMode::Start
                || control.inline_count() != 0
                || control.attachment_count() != HANDOFF_ATTACHMENTS as u8
                || request.inline_words != [0; 2]
                || !valid_deadline(request.deadline)
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        LAUNCH_NODE => {
            if control.mode() != InvokeMode::Start
                || control.inline_count() != 1
                || control.attachment_count() != HANDOFF_ATTACHMENTS as u8
                || request.inline_words[0] == 0
                || request.inline_words[0] > u32::MAX as u64
                || request.inline_words[1] != 0
                || !valid_deadline(request.deadline)
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        STOP_NODE => {
            if control.mode() != InvokeMode::Start || control.inline_count() != 2
                || control.attachment_count() != HANDOFF_ATTACHMENTS as u8
                || request.inline_words[0] == 0 || request.inline_words[0] > u32::MAX as u64
                || request.inline_words[1] == 0 || !valid_deadline(request.deadline)
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            { return Err(KernelStatus::InvalidDescriptor); }
            Ok(())
        }
        OBSERVE_NODE => {
            if control.mode() != InvokeMode::Start || control.inline_count() != 2
                || control.attachment_count() != HANDOFF_ATTACHMENTS as u8
                || request.inline_words[0] == 0 || request.inline_words[0] > u32::MAX as u64
                || request.inline_words[1] == 0 || !valid_deadline(request.deadline)
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            { return Err(KernelStatus::InvalidDescriptor); }
            Ok(())
        }
        REPORT_NODE_READY => {
            if control.mode() != InvokeMode::Start
                || control.inline_count() != 0
                || control.attachment_count() != HANDOFF_ATTACHMENTS as u8
                || request.inline_words != [0; 2]
                || !valid_deadline(request.deadline)
                || request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        DESCRIBE_GRANT => {
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 0
                || control.attachment_count() != 0
                || request.deadline != AbsoluteDeadline::new(0, 0)
                || request.inline_words != [0; 2]
                || request.descriptor != RawHandle::INVALID
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        DESCRIBE_BINDING => {
            if control.mode() != InvokeMode::Blocking
                || control.inline_count() != 2
                || control.attachment_count() != 0
                || request.deadline != AbsoluteDeadline::new(0, 0)
                || request.descriptor != RawHandle::INVALID
                || request.inline_words[0] > u32::MAX as u64
                || request.inline_words[1] == 0
                || request.inline_words[1] > u32::MAX as u64
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(())
        }
        _ => Err(KernelStatus::UnsupportedOperation),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescribeGrantRequest;

impl DescribeGrantRequest {
    pub const fn operation() -> OperationId { DESCRIBE_GRANT }

    pub const fn inline_words() -> [u64; 2] { [0; 2] }

    pub fn from_inline_words(words: [u64; 2]) -> Result<Self, NamespaceError> {
        if words != [0; 2] { return Err(NamespaceError::WrongShape); }
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescribeBindingRequest {
    call_slot: u32,
    call_generation: u32,
}

impl DescribeBindingRequest {
    pub const fn operation() -> OperationId { DESCRIBE_BINDING }

    pub fn from_inline_words(words: [u64; 2]) -> Result<Self, NamespaceError> {
        let call_slot = words[0];
        let call_generation = words[1];
        if call_slot > u32::MAX as u64 || call_generation == 0 || call_generation > u32::MAX as u64 {
            return Err(NamespaceError::WrongBounds);
        }
        Ok(Self { call_slot: call_slot as u32, call_generation: call_generation as u32 })
    }

    pub const fn inline_words(self) -> [u64; 2] {
        [self.call_slot as u64, self.call_generation as u64]
    }

    pub const fn call_slot(self) -> u32 { self.call_slot }
    pub const fn call_generation(self) -> u32 { self.call_generation }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescribeGrantReply {
    deadline: AbsoluteDeadline,
}

impl DescribeGrantReply {
    /// Decode the three payload words returned by the intrinsic KernelCallSuccess path.
    pub fn from_result_words(words: [u64; 3]) -> Result<Self, NamespaceError> {
        if words[0] == 0 || words[1] == 0 || words[1] > u32::MAX as u64 || words[2] != 0 {
            return Err(NamespaceError::WrongBounds);
        }
        Ok(Self { deadline: AbsoluteDeadline::new(words[0], words[1] as u32) })
    }

    pub const fn deadline(self) -> AbsoluteDeadline { self.deadline }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescribeBindingReply {
    selector: u64,
    assembly_revision: u64,
    package_instance: u64,
}

impl DescribeBindingReply {
    /// Decode the three payload words returned by the intrinsic KernelCallSuccess path.
    pub fn from_result_words(words: [u64; 3]) -> Result<Self, NamespaceError> {
        if words[0] == 0 || words[1] == 0 || words[2] == 0 {
            return Err(NamespaceError::WrongBounds);
        }
        Ok(Self { selector: words[0], assembly_revision: words[1], package_instance: words[2] })
    }

    pub const fn selector(self) -> u64 { self.selector }
    pub const fn assembly_revision(self) -> u64 { self.assembly_revision }
    pub const fn package_instance(self) -> u64 { self.package_instance }
}

/// Factory control descriptor: provider Endpoint raw handle, original selector, then Core plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactoryRequest {
    provider: RawHandle,
    selector: u64,
    plan: CoreInitialPlan,
}

impl FactoryRequest {
    pub fn new(provider: RawHandle, selector: u64, plan: CoreInitialPlan) -> Option<Self> {
        if provider.decode()?.kind != HandleType::Endpoint || selector == 0 {
            return None;
        }
        Some(Self { provider, selector, plan })
    }

    pub fn decode_descriptor(bytes: &[u8]) -> Result<Self, NamespaceError> {
        let parsed = parse_descriptor(bytes, FACTORY_WORDS, 0)?;
        let provider = RawHandle::from_raw_unchecked(parsed.words[0]);
        let selector = parsed.words[1];
        let plan = CoreInitialPlan::from_words(&parsed.words[2..FACTORY_WORDS as usize])?;
        Self::new(provider, selector, plan).ok_or(NamespaceError::WrongHandle)
    }

    pub fn encode_descriptor(self) -> [u8; FACTORY_DESCRIPTOR_BYTES] {
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: FACTORY_WORDS,
            attachment_count: 0,
            words_offset: 32,
            attachments_offset: 0,
            total_bytes: FACTORY_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0; FACTORY_DESCRIPTOR_BYTES];
        bytes[..32].copy_from_slice(&header.to_le_bytes());
        put_u64(&mut bytes, 32, self.provider.raw());
        put_u64(&mut bytes, 40, self.selector);
        for (i, word) in self.plan.words().iter().enumerate() {
            put_u64(&mut bytes, 48 + i * 8, *word);
        }
        bytes
    }

    pub const fn provider(self) -> RawHandle { self.provider }
    pub const fn selector(self) -> u64 { self.selector }
    pub const fn plan(self) -> CoreInitialPlan { self.plan }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamespaceStatus {
    Ok = 0,
    NotVisible = 1,
    InvalidRequest = 2,
    Unavailable = 3,
}

impl NamespaceStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Ok),
            1 => Some(Self::NotVisible),
            2 => Some(Self::InvalidRequest),
            3 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadReply {
    status: NamespaceStatus,
    accepted_count: u64,
    eof: bool,
    response_buffer: Option<RawHandle>,
}

/// The service-level response type for the Namespace Read endpoint.
pub type NamespaceServiceReply = ReadReply;

impl ReadReply {
    pub fn decode(
        envelope: &InvocationResultEnvelope,
        requested_count: u64,
    ) -> Result<Self, NamespaceError> {
        if requested_count == 0 || requested_count > READ_MAX_BYTES || !envelope.is_well_formed()
            || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success
        {
            return Err(NamespaceError::MalformedEnvelope);
        }
        let status = NamespaceStatus::from_raw(envelope.provider_status)
            .ok_or(NamespaceError::WrongStatus)?;
        let accepted_count = envelope.inline_words[0];
        let eof_word = envelope.inline_words[1];
        if eof_word > 1 { return Err(NamespaceError::WrongBounds); }
        let eof = eof_word == 1;
        match status {
            NamespaceStatus::Ok => {
                if accepted_count > requested_count
                    || (accepted_count == 0 && !eof)
                    || envelope.result_attachment_count != u8::from(accepted_count != 0)
                    || envelope.delivered_attachment_count != envelope.result_attachment_count
                {
                    return Err(NamespaceError::WrongShape);
                }
                let response_buffer = if accepted_count == 0 {
                    None
                } else {
                    let handle = envelope.attachments[0];
                    if handle.decode().is_none_or(|p| p.kind != HandleType::Buffer) {
                        return Err(NamespaceError::WrongHandle);
                    }
                    Some(handle)
                };
                Ok(Self { status, accepted_count, eof, response_buffer })
            }
            _ => {
                if accepted_count != 0
                    || eof
                    || envelope.inline_words != [0; 2]
                    || envelope.result_attachment_count != 0
                    || envelope.delivered_attachment_count != 0
                {
                    return Err(NamespaceError::WrongShape);
                }
                Ok(Self { status, accepted_count: 0, eof: false, response_buffer: None })
            }
        }
    }

    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn accepted_count(self) -> u64 { self.accepted_count }
    pub const fn eof(self) -> bool { self.eof }
    pub const fn response_buffer(self) -> Option<RawHandle> { self.response_buffer }
}

/// A successful minimal handoff returns the epoch from the assembler's original PM receipt.
/// Failure has no scalar or handle payload. This reply does not assert service Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandoffReply {
    status: NamespaceStatus,
    started_epoch: Option<u64>,
}

impl HandoffReply {
    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed()
            || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success
            || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
        {
            return Err(NamespaceError::MalformedEnvelope);
        }
        let status = NamespaceStatus::from_raw(envelope.provider_status)
            .ok_or(NamespaceError::WrongStatus)?;
        let started_epoch = match status {
            NamespaceStatus::Ok if envelope.inline_words[0] != 0 && envelope.inline_words[1] == 0 => {
                Some(envelope.inline_words[0])
            }
            NamespaceStatus::Ok => return Err(NamespaceError::WrongShape),
            _ if envelope.inline_words == [0; 2] => None,
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self { status, started_epoch })
    }

    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn started_epoch(self) -> Option<u64> { self.started_epoch }
}

/// A successful ordinary-node readiness receipt carries its exact child epoch and monotonic
/// readiness sequence. Failure carries no payload or attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportNodeReadyReply {
    status: NamespaceStatus,
    child_epoch: Option<u64>,
    sequence: Option<u64>,
}

impl ReportNodeReadyReply {
    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
        { return Err(NamespaceError::MalformedEnvelope); }
        let status = NamespaceStatus::from_raw(envelope.provider_status).ok_or(NamespaceError::WrongStatus)?;
        let (child_epoch, sequence) = match status {
            NamespaceStatus::Ok if envelope.inline_words[0] != 0 && envelope.inline_words[1] != 0 =>
                (Some(envelope.inline_words[0]), Some(envelope.inline_words[1])),
            NamespaceStatus::Ok => return Err(NamespaceError::WrongShape),
            _ if envelope.inline_words == [0; 2] => (None, None),
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self { status, child_epoch, sequence })
    }

    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn child_epoch(self) -> Option<u64> { self.child_epoch }
    pub const fn sequence(self) -> Option<u64> { self.sequence }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeObservation {
    Ready = 1,
    Failed = 2,
    Exited = 3,
}

impl NodeObservation {
    pub const fn from_raw(value: u64) -> Option<Self> {
        match value {
            1 => Some(Self::Ready),
            2 => Some(Self::Failed),
            3 => Some(Self::Exited),
            _ => None,
        }
    }
}

/// Observe reply reports a typed child state and monotonic sequence on success; failures are empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObserveNodeReply {
    status: NamespaceStatus,
    observation: Option<NodeObservation>,
    sequence: Option<u64>,
}

impl ObserveNodeReply {
    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
        { return Err(NamespaceError::MalformedEnvelope); }
        let status = NamespaceStatus::from_raw(envelope.provider_status).ok_or(NamespaceError::WrongStatus)?;
        let (observation, sequence) = match status {
            NamespaceStatus::Ok if envelope.inline_words[1] != 0 => (
                Some(NodeObservation::from_raw(envelope.inline_words[0]).ok_or(NamespaceError::WrongBounds)?),
                Some(envelope.inline_words[1]),
            ),
            NamespaceStatus::Ok => return Err(NamespaceError::WrongShape),
            _ if envelope.inline_words == [0; 2] => (None, None),
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self { status, observation, sequence })
    }

    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn observation(self) -> Option<NodeObservation> { self.observation }
    pub const fn sequence(self) -> Option<u64> { self.sequence }
}

/// A successful node launch returns its assembler operation and original PM Started epoch.
/// This receipt records PM Started and does not assert that the service became Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchNodeReply {
    status: NamespaceStatus,
    assembler_launch_operation: Option<u64>,
    original_pm_started_epoch: Option<u64>,
}

impl LaunchNodeReply {
    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed()
            || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success
            || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
        {
            return Err(NamespaceError::MalformedEnvelope);
        }
        let status = NamespaceStatus::from_raw(envelope.provider_status)
            .ok_or(NamespaceError::WrongStatus)?;
        let (assembler_launch_operation, original_pm_started_epoch) = match status {
            NamespaceStatus::Ok
                if envelope.inline_words[0] != 0 && envelope.inline_words[1] != 0 =>
            {
                (Some(envelope.inline_words[0]), Some(envelope.inline_words[1]))
            }
            NamespaceStatus::Ok => return Err(NamespaceError::WrongShape),
            _ if envelope.inline_words == [0; 2] => (None, None),
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self { status, assembler_launch_operation, original_pm_started_epoch })
    }

    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn assembler_launch_operation(self) -> Option<u64> { self.assembler_launch_operation }
    pub const fn original_pm_started_epoch(self) -> Option<u64> { self.original_pm_started_epoch }
}

/// A successful node stop returns the opaque D90 exit value and exact child epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopNodeReply {
    status: NamespaceStatus,
    d90_exit: Option<u64>,
    child_epoch: Option<u64>,
}

impl StopNodeReply {
    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, NamespaceError> {
        if !envelope.is_well_formed() || envelope.transport_status != KernelStatus::Success
            || envelope.delivery_status != KernelStatus::Success
            || envelope.result_attachment_count != 0 || envelope.delivered_attachment_count != 0
        { return Err(NamespaceError::MalformedEnvelope); }
        let status = NamespaceStatus::from_raw(envelope.provider_status).ok_or(NamespaceError::WrongStatus)?;
        let (d90_exit, child_epoch) = match status {
            NamespaceStatus::Ok if envelope.inline_words[0] != 0 && envelope.inline_words[1] != 0 =>
                (Some(envelope.inline_words[0]), Some(envelope.inline_words[1])),
            NamespaceStatus::Ok => return Err(NamespaceError::WrongShape),
            _ if envelope.inline_words == [0; 2] => (None, None),
            _ => return Err(NamespaceError::WrongShape),
        };
        Ok(Self { status, d90_exit, child_epoch })
    }
    pub const fn status(self) -> NamespaceStatus { self.status }
    pub const fn d90_exit(self) -> Option<u64> { self.d90_exit }
    pub const fn child_epoch(self) -> Option<u64> { self.child_epoch }
}

/// One Control Buffer Move returned by a successful non-empty Read at the same attempt deadline.
pub fn encode_response_move_descriptor(
    buffer: RawHandle,
    deadline: AbsoluteDeadline,
) -> Option<[u8; RESPONSE_MOVE_DESCRIPTOR_BYTES]> {
    if buffer.decode()?.kind != HandleType::Buffer || !valid_deadline(deadline) {
        return None;
    }
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 0,
        attachment_count: 1,
        words_offset: 0,
        attachments_offset: 32,
        total_bytes: RESPONSE_MOVE_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let attachment = HandleAttachment {
        handle: buffer,
        rights: RIGHT_READ,
        deadline_ticks: deadline.ticks,
        operation_budget_ceiling: 0,
        deadline_epoch: deadline.clock_epoch,
        transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0,
        reserved: 0,
    };
    let mut bytes = [0; RESPONSE_MOVE_DESCRIPTOR_BYTES];
    bytes[..32].copy_from_slice(&header.to_le_bytes());
    bytes[32..].copy_from_slice(&attachment.to_le_bytes());
    Some(bytes)
}

/// One exact Namespace Move into the plan's distinct initial namespace slot.
pub fn encode_stage_namespace_move_descriptor(
    namespace: RawHandle,
    plan: CoreInitialPlan,
) -> Option<[u8; STAGE_NAMESPACE_DESCRIPTOR_BYTES]> {
    if namespace.decode()?.kind != HandleType::Namespace { return None; }
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 1,
        attachment_count: 1,
        words_offset: 32,
        attachments_offset: 40,
        total_bytes: STAGE_NAMESPACE_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let attachment = HandleAttachment {
        handle: namespace,
        rights: plan.namespace_rights(),
        deadline_ticks: plan.deadline().ticks,
        operation_budget_ceiling: plan.namespace_operation_budget_ceiling(),
        deadline_epoch: plan.deadline().clock_epoch,
        transfer_mode: TransferMode::Move as u8,
        delegation_depth: plan.namespace_delegation_depth(),
        reserved: 0,
    };
    let mut bytes = [0; STAGE_NAMESPACE_DESCRIPTOR_BYTES];
    bytes[..32].copy_from_slice(&header.to_le_bytes());
    put_u64(&mut bytes, 32, plan.namespace_slot() as u64);
    bytes[40..].copy_from_slice(&attachment.to_le_bytes());
    Some(bytes)
}

/// Canonical five-word StartStageProcessSelf descriptor derived from the same initial plan.
/// Words are `[target_slot, rights, deadline_ticks, epoch, operation_budget_ceiling]`.
pub fn encode_stage_process_self_descriptor(
    plan: CoreInitialPlan,
) -> [u8; PROCESS_SELF_STAGE_DESCRIPTOR_BYTES] {
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 5,
        attachment_count: 0,
        words_offset: 32,
        attachments_offset: 0,
        total_bytes: PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let words = [
        plan.process_self_slot() as u64,
        plan.process_self_rights(),
        plan.deadline().ticks,
        plan.deadline().clock_epoch as u64,
        plan.process_self_operation_budget_ceiling(),
    ];
    let mut bytes = [0; PROCESS_SELF_STAGE_DESCRIPTOR_BYTES];
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    for (index, word) in words.iter().enumerate() {
        put_u64(&mut bytes, 32 + index * 8, *word);
    }
    bytes
}

struct ParsedDescriptor {
    words: [u64; MAX_DESCRIPTOR_WORDS as usize],
    attachments: [HandleAttachment; MAX_HANDLE_ATTACHMENTS as usize],
}

fn parse_descriptor(
    bytes: &[u8],
    words: u16,
    attachments: u16,
) -> Result<ParsedDescriptor, NamespaceError> {
    if bytes.len() < InvocationDescriptorHeader::BYTE_LEN {
        return Err(NamespaceError::WrongDescriptor);
    }
    let mut header_bytes = [0; InvocationDescriptorHeader::BYTE_LEN];
    header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
    let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
    let words_end = 32usize.checked_add(words as usize * 8).ok_or(NamespaceError::WrongDescriptor)?;
    let attachment_end = words_end
        .checked_add(attachments as usize * HandleAttachment::BYTE_LEN)
        .ok_or(NamespaceError::WrongDescriptor)?;
    if !header.has_valid_fixed_fields()
        || header.flags != 0
        || header.word_count != words
        || header.attachment_count != attachments
        || header.words_offset != if words == 0 { 0 } else { 32 }
        || header.attachments_offset != if attachments == 0 { 0 } else { words_end as u32 }
        || header.total_bytes as usize != attachment_end
        || bytes.len() != attachment_end
    {
        return Err(NamespaceError::WrongDescriptor);
    }
    let mut parsed = ParsedDescriptor {
        words: [0; MAX_DESCRIPTOR_WORDS as usize],
        attachments: [HandleAttachment {
            handle: RawHandle::INVALID,
            rights: 0,
            deadline_ticks: 0,
            operation_budget_ceiling: 0,
            deadline_epoch: 0,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        }; MAX_HANDLE_ATTACHMENTS as usize],
    };
    for (i, chunk) in bytes[32..words_end].chunks_exact(8).enumerate() {
        parsed.words[i] = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    for i in 0..attachments as usize {
        let start = words_end + i * HandleAttachment::BYTE_LEN;
        let mut raw = [0; HandleAttachment::BYTE_LEN];
        raw.copy_from_slice(&bytes[start..start + HandleAttachment::BYTE_LEN]);
        let attachment = HandleAttachment::from_le_bytes(raw);
        if !attachment.is_well_formed() { return Err(NamespaceError::WrongDescriptor); }
        parsed.attachments[i] = attachment;
    }
    Ok(parsed)
}

const fn valid_deadline(deadline: AbsoluteDeadline) -> bool {
    deadline.ticks != 0 && deadline.clock_epoch != 0 && deadline.is_well_formed()
}

const fn valid_read_bounds(offset: u64, count: u64) -> bool {
    count != 0 && count <= READ_MAX_BYTES && offset.checked_add(count).is_some()
}

fn put_u64(output: &mut [u8], offset: usize, value: u64) {
    output[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

const _: () = assert!(MAX_DESCRIPTOR_WORDS as u16 >= FACTORY_WORDS);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::CapInvokeControl;

    fn plan() -> CoreInitialPlan {
        CoreInitialPlan::new(
            EntryContractId::new([0x5a; 16]).unwrap(),
            2,
            7,
            AbsoluteDeadline::new(100, 9),
        ).unwrap()
    }

    #[test]
    fn core_plan_is_exact_and_round_trips() {
        let original = plan();
        assert_eq!(CoreInitialPlan::from_words(&original.words()), Ok(original));
        let selected_loader = original.with_handoff();
        assert_eq!(CoreInitialPlan::from_words(&selected_loader.words()), Ok(selected_loader));
        assert_eq!(selected_loader.namespace_rights(), RIGHT_READ | RIGHT_REPORT_HANDOFF);
        let node = original.with_node_ready_report();
        assert_eq!(CoreInitialPlan::from_words(&node.words()), Ok(node));
        assert_eq!(node.namespace_rights(), RIGHT_READ | RIGHT_REPORT_NODE_READY);
        let loader_control = original.with_loader_control();
        assert_eq!(CoreInitialPlan::from_words(&loader_control.words()), Ok(loader_control));
        assert_eq!(loader_control.namespace_rights(), RIGHT_READ | RIGHT_REPORT_HANDOFF | RIGHT_LAUNCH_NODE | RIGHT_STOP_NODE | RIGHT_OBSERVE_NODE);
        assert_eq!(loader_control.namespace_rights(), 47);
        let mut changed = original.words();
        changed[7] = 0;
        assert_eq!(CoreInitialPlan::from_words(&changed), Err(NamespaceError::WrongBounds));
        changed[7] = RIGHT_REPORT_HANDOFF;
        assert_eq!(CoreInitialPlan::from_words(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = original.words();
        changed[6] = changed[3];
        assert_eq!(CoreInitialPlan::from_words(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = original.words();
        changed[10] = (1u64 << 32) | 9;
        assert_eq!(CoreInitialPlan::from_words(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = original.words();
        changed[7] = RIGHT_READ | RIGHT_LAUNCH_NODE;
        assert_eq!(CoreInitialPlan::from_words(&changed), Err(NamespaceError::WrongBounds));
    }

    #[test]
    fn factory_descriptor_is_exact_and_typed() {
        let request = FactoryRequest::new(
            RawHandle::new(3, 2, HandleType::Endpoint).unwrap(),
            77,
            plan(),
        ).unwrap();
        let bytes = request.encode_descriptor();
        assert_eq!(bytes.len(), FACTORY_DESCRIPTOR_BYTES);
        assert_eq!(FactoryRequest::decode_descriptor(&bytes), Ok(request));
        for word_count in [12u16, 14] {
            let mut changed = bytes;
            changed[8..10].copy_from_slice(&word_count.to_le_bytes());
            assert_eq!(FactoryRequest::decode_descriptor(&changed), Err(NamespaceError::WrongDescriptor));
        }
        let mut changed = bytes;
        changed[32..40].copy_from_slice(&RawHandle::new(3, 2, HandleType::Namespace).unwrap().raw().to_le_bytes());
        assert_eq!(FactoryRequest::decode_descriptor(&changed), Err(NamespaceError::WrongHandle));
        let mut changed = bytes;
        changed[24] = 1;
        assert_eq!(FactoryRequest::decode_descriptor(&changed), Err(NamespaceError::WrongDescriptor));
    }

    #[test]
    fn read_descriptor_uses_two_exact_borrows() {
        let buffer = RawHandle::new(4, 3, HandleType::Buffer).unwrap();
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let bytes = ReadRequest::encode_descriptor(buffer, namespace, 327, AbsoluteDeadline::new(500, 9)).unwrap();
        assert_eq!(bytes.len(), READ_DESCRIPTOR_BYTES);
        assert!(ReadRequest::encode_descriptor(buffer, namespace, 481, AbsoluteDeadline::new(500, 9)).is_none());
    }

    fn read_envelope(offset: u64, count: u64) -> ReceivedInvocationEnvelope {
        let identity = crate::kernel_abi::ReceivedCallerIdentity {
            process_slot: 2,
            process_generation: 3,
            subject_kind: crate::kernel_abi::ReceivedSubjectKind::System,
            issuer_kind: crate::kernel_abi::ReceivedIssuerKind::Assembler,
            workspace_generation: 4,
            subject_primary: 5,
            subject_role: 7,
            workspace_id: 6,
            package_instance_id: 7,
            issuer_revision: 5,
        };
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[0] = 12;
        let mut inline_words = [0; crate::kernel_abi::MAX_INLINE_WORDS as usize];
        inline_words[..2].copy_from_slice(&[offset, count]);
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        // These are the provider-local borrowed objects materialized by Receive.
        attachments[0] = RawHandle::new(44, 2, HandleType::Buffer).unwrap();
        attachments[1] = RawHandle::new(45, 3, HandleType::Namespace).unwrap();
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: INTERFACE_REVISION,
            operation: READ,
            inline_count: 2,
            descriptor_word_count: 1,
            attachment_count: 2,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(500, 9),
            call_slot: 8,
            call_generation: 1,
            audit_trace_epoch: 9,
            audit_trace_sequence: 10,
            endpoint_slot: 11,
            endpoint_generation: 1,
            endpoint_epoch: 12,
            origin: identity,
            current_sender: identity,
            inline_words,
            descriptor_words,
            attachments,
        }
    }

    #[test]
    fn read_envelope_uses_provider_local_attachments_and_checked_bounds() {
        let envelope = read_envelope(20, 100);
        let request = ReadRequest::from_envelope(&envelope).unwrap();
        assert_eq!(request.path_length(), 12);
        assert_eq!(request.path_buffer(), envelope.attachments[0]);
        assert_eq!(request.namespace(), envelope.attachments[1]);

        let overflowing = read_envelope(u64::MAX - 10, 20);
        assert_eq!(
            ReadRequest::from_envelope(&overflowing),
            Err(NamespaceError::WrongBounds)
        );
        assert!(ReadRequest::new(
            u64::MAX - 10,
            20,
            envelope.attachments[0],
            envelope.attachments[1],
            12,
            envelope.deadline,
        ).is_none());

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        let request = cap_request(
            READ,
            InvokeMode::Start,
            2,
            2,
            envelope.deadline,
            [u64::MAX - 10, 20],
            descriptor,
        );
        assert_eq!(validate_request(request), Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn handoff_uses_one_exact_namespace_borrow_and_no_claimed_identity() {
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let request = HandoffRequest::new(namespace, deadline).unwrap();
        let bytes = request.encode_descriptor();
        assert_eq!(bytes.len(), HANDOFF_DESCRIPTOR_BYTES);
        let parsed = parse_descriptor(&bytes, 0, 1).unwrap();
        assert_eq!(parsed.attachments[0].handle, namespace);
        assert_eq!(parsed.attachments[0].rights, 0);
        assert_eq!(parsed.attachments[0].transfer_mode, TransferMode::Borrow as u8);
        let mut wrong_offset = bytes;
        wrong_offset[12..16].copy_from_slice(&32u32.to_le_bytes());
        assert!(matches!(parse_descriptor(&wrong_offset, 0, 1), Err(NamespaceError::WrongDescriptor)));
        assert!(HandoffRequest::new(RawHandle::INVALID, deadline).is_none());
        assert!(HandoffRequest::new(namespace, AbsoluteDeadline::new(0, 9)).is_none());

        let mut envelope = read_envelope(0, 0);
        envelope.operation = REPORT_HANDOFF;
        envelope.inline_count = 0;
        envelope.inline_words = [0; 2];
        envelope.descriptor_word_count = 0;
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.attachment_count = 1;
        envelope.attachments[0] = namespace;
        envelope.attachments[1] = RawHandle::INVALID;
        assert_eq!(HandoffRequest::from_envelope(&envelope), Ok(request));
        let mut changed = envelope;
        changed.inline_count = 1;
        changed.inline_words[0] = 1;
        assert_eq!(HandoffRequest::from_envelope(&changed), Err(NamespaceError::WrongShape));
        let mut changed = envelope;
        changed.attachment_count = 2;
        changed.attachments[1] = RawHandle::new(6, 3, HandleType::Namespace).unwrap();
        assert_eq!(HandoffRequest::from_envelope(&changed), Err(NamespaceError::WrongShape));
        let mut changed = envelope;
        changed.operation = READ;
        assert_eq!(HandoffRequest::from_envelope(&changed), Err(NamespaceError::WrongContract));

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        assert_eq!(validate_request(cap_request(
            REPORT_HANDOFF, InvokeMode::Start, 0, 1, deadline, [0; 2], descriptor,
        )), Ok(()));
        assert_eq!(validate_request(cap_request(
            REPORT_HANDOFF, InvokeMode::Start, 0, 1, deadline, [1, 0], descriptor,
        )), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(validate_request(cap_request(
            REPORT_HANDOFF, InvokeMode::Start, 1, 1, deadline, [0; 2], descriptor,
        )), Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn ordinary_node_ready_uses_independent_scalar_free_namespace_borrow() {
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let request = ReportNodeReadyRequest::new(namespace, deadline).unwrap();
        let bytes = request.encode_descriptor();
        let parsed = parse_descriptor(&bytes, 0, 1).unwrap();
        assert_eq!(parsed.attachments[0].handle, namespace);
        assert_eq!(parsed.attachments[0].rights, 0);
        assert_eq!(parsed.attachments[0].transfer_mode, TransferMode::Borrow as u8);

        let mut envelope = read_envelope(0, 0);
        envelope.operation = REPORT_NODE_READY;
        envelope.inline_count = 0;
        envelope.inline_words = [0; 2];
        envelope.descriptor_word_count = 0;
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.attachment_count = 1;
        envelope.attachments[0] = namespace;
        envelope.attachments[1] = RawHandle::INVALID;
        assert_eq!(ReportNodeReadyRequest::from_envelope(&envelope), Ok(request));
        let mut changed = envelope;
        changed.inline_count = 1;
        changed.inline_words[0] = 1;
        assert_eq!(ReportNodeReadyRequest::from_envelope(&changed), Err(NamespaceError::WrongShape));
        let mut changed = envelope;
        changed.operation = REPORT_HANDOFF;
        assert_eq!(ReportNodeReadyRequest::from_envelope(&changed), Err(NamespaceError::WrongContract));

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        assert_eq!(start_right(REPORT_NODE_READY), Some(RIGHT_REPORT_NODE_READY));
        assert_eq!(validate_request(cap_request(
            REPORT_NODE_READY, InvokeMode::Start, 0, 1, deadline, [0; 2], descriptor,
        )), Ok(()));
        assert_eq!(validate_request(cap_request(
            REPORT_NODE_READY, InvokeMode::Start, 0, 1, deadline, [1, 0], descriptor,
        )), Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn node_ready_reply_requires_epoch_and_sequence_and_failure_is_empty() {
        let mut envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [42, 7],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = ReportNodeReadyReply::decode(&envelope).unwrap();
        assert_eq!(reply.child_epoch(), Some(42));
        assert_eq!(reply.sequence(), Some(7));
        envelope.inline_words[1] = 0;
        assert_eq!(ReportNodeReadyReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.provider_status = NamespaceStatus::Unavailable as u32;
        envelope.inline_words = [0; 2];
        assert_eq!(ReportNodeReadyReply::decode(&envelope).unwrap().child_epoch(), None);
        envelope.inline_words[0] = 42;
        assert_eq!(ReportNodeReadyReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.inline_words = [0; 2];
        envelope.result_attachment_count = 1;
        assert_eq!(ReportNodeReadyReply::decode(&envelope), Err(NamespaceError::MalformedEnvelope));
    }

    #[test]
    fn launch_node_uses_one_exact_namespace_borrow_and_one_inline_node_id() {
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let request = LaunchNodeRequest::new(17, namespace, deadline).unwrap();
        assert_eq!(request.inline_words(), [17, 0]);
        assert_eq!(request.node_id(), 17);
        assert_eq!(request.namespace(), namespace);
        assert_eq!(request.deadline(), deadline);
        assert!(LaunchNodeRequest::new(0, namespace, deadline).is_none());
        assert!(LaunchNodeRequest::new(17, RawHandle::INVALID, deadline).is_none());
        assert!(LaunchNodeRequest::new(17, namespace, AbsoluteDeadline::new(0, 9)).is_none());

        let bytes = request.encode_descriptor();
        assert_eq!(bytes.len(), HANDOFF_DESCRIPTOR_BYTES);
        let parsed = parse_descriptor(&bytes, 0, 1).unwrap();
        assert_eq!(parsed.attachments[0].handle, namespace);
        assert_eq!(parsed.attachments[0].rights, 0);
        assert_eq!(parsed.attachments[0].transfer_mode, TransferMode::Borrow as u8);

        let mut envelope = read_envelope(0, 0);
        envelope.operation = LAUNCH_NODE;
        envelope.inline_count = 1;
        envelope.inline_words = [17, 0];
        envelope.descriptor_word_count = 0;
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.attachment_count = 1;
        envelope.attachments[0] = namespace;
        envelope.attachments[1] = RawHandle::INVALID;
        assert_eq!(LaunchNodeRequest::from_envelope(&envelope), Ok(request));

        let mut changed = envelope;
        changed.inline_words[1] = 1;
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::MalformedEnvelope));
        let mut changed = envelope;
        changed.inline_words[0] = 0;
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = envelope;
        changed.inline_words[0] = u32::MAX as u64 + 1;
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = envelope;
        changed.descriptor_words[0] = 1;
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::MalformedEnvelope));
        let mut changed = envelope;
        changed.attachment_count = 2;
        changed.attachments[1] = RawHandle::new(6, 3, HandleType::Namespace).unwrap();
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongShape));
        let mut changed = envelope;
        changed.operation = REPORT_HANDOFF;
        assert_eq!(LaunchNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongContract));

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        assert_eq!(start_right(LAUNCH_NODE), Some(RIGHT_LAUNCH_NODE));
        assert_eq!(validate_request(cap_request(
            LAUNCH_NODE, InvokeMode::Start, 1, 1, deadline, [17, 0], descriptor,
        )), Ok(()));
        for (inline_count, attachment_count, words, call_deadline) in [
            (0, 1, [17, 0], deadline),
            (1, 0, [17, 0], deadline),
            (1, 1, [0, 0], deadline),
            (1, 1, [17, 1], deadline),
            (1, 1, [u32::MAX as u64 + 1, 0], deadline),
            (1, 1, [17, 0], AbsoluteDeadline::new(0, 9)),
        ] {
            assert_eq!(validate_request(cap_request(
                LAUNCH_NODE, InvokeMode::Start, inline_count, attachment_count,
                call_deadline, words, descriptor,
            )), Err(KernelStatus::InvalidDescriptor));
        }
        assert_eq!(validate_request(cap_request(
            LAUNCH_NODE, InvokeMode::Start, 1, 1, deadline, [17, 0], namespace,
        )), Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn handoff_reply_only_returns_the_original_started_epoch() {
        let mut envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [9, 0],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(HandoffReply::decode(&envelope).unwrap().started_epoch(), Some(9));
        envelope.inline_words[0] = 0;
        assert_eq!(HandoffReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.provider_status = NamespaceStatus::InvalidRequest as u32;
        assert_eq!(HandoffReply::decode(&envelope).unwrap().started_epoch(), None);
        envelope.inline_words[0] = 9;
        assert_eq!(HandoffReply::decode(&envelope), Err(NamespaceError::WrongShape));
    }

    #[test]
    fn launch_node_reply_requires_operation_and_original_pm_started_epoch() {
        let mut envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [23, 9],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = LaunchNodeReply::decode(&envelope).unwrap();
        assert_eq!(reply.status(), NamespaceStatus::Ok);
        assert_eq!(reply.assembler_launch_operation(), Some(23));
        assert_eq!(reply.original_pm_started_epoch(), Some(9));
        envelope.inline_words[0] = 0;
        assert_eq!(LaunchNodeReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.inline_words = [23, 0];
        assert_eq!(LaunchNodeReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.provider_status = NamespaceStatus::Unavailable as u32;
        envelope.inline_words = [0, 0];
        assert_eq!(LaunchNodeReply::decode(&envelope).unwrap().assembler_launch_operation(), None);
        envelope.inline_words[1] = 9;
        assert_eq!(LaunchNodeReply::decode(&envelope), Err(NamespaceError::WrongShape));
        envelope.inline_words = [0, 0];
        envelope.result_attachment_count = 1;
        envelope.delivered_attachment_count = 1;
        envelope.attachments[0] = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        assert_eq!(LaunchNodeReply::decode(&envelope), Err(NamespaceError::MalformedEnvelope));
    }

    #[test]
    fn stop_node_request_and_reply_are_canonical() {
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let request = StopNodeRequest::new(17, 42, namespace, deadline).unwrap();
        assert_eq!(request.inline_words(), [17, 42]);
        assert!(StopNodeRequest::new(0, 42, namespace, deadline).is_none());
        assert!(StopNodeRequest::new(17, 0, namespace, deadline).is_none());
        let bytes = request.encode_descriptor();
        assert_eq!(bytes.len(), HANDOFF_DESCRIPTOR_BYTES);
        let parsed = parse_descriptor(&bytes, 0, 1).unwrap();
        assert_eq!(parsed.attachments[0].handle, namespace);
        assert_eq!(parsed.attachments[0].transfer_mode, TransferMode::Borrow as u8);

        let mut envelope = read_envelope(0, 0);
        envelope.operation = STOP_NODE;
        envelope.inline_count = 2;
        envelope.inline_words = [17, 42];
        envelope.descriptor_word_count = 0;
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.attachment_count = 1;
        envelope.attachments[0] = namespace;
        envelope.attachments[1] = RawHandle::INVALID;
        assert_eq!(StopNodeRequest::from_envelope(&envelope), Ok(request));
        let mut changed = envelope;
        changed.inline_words[1] = 0;
        assert_eq!(StopNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = envelope;
        changed.inline_words[0] = u32::MAX as u64 + 1;
        assert_eq!(StopNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = envelope;
        changed.delegated = true;
        assert_eq!(StopNodeRequest::from_envelope(&changed), Err(NamespaceError::MalformedEnvelope));

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        assert_eq!(start_right(STOP_NODE), Some(RIGHT_STOP_NODE));
        assert_eq!(validate_request(cap_request(STOP_NODE, InvokeMode::Start, 2, 1, deadline, [17, 42], descriptor)), Ok(()));
        for words in [[0, 42], [u32::MAX as u64 + 1, 42], [17, 0]] {
            assert_eq!(validate_request(cap_request(STOP_NODE, InvokeMode::Start, 2, 1, deadline, words, descriptor)), Err(KernelStatus::InvalidDescriptor));
        }

        let mut result = InvocationResultEnvelope {
            transport_status: KernelStatus::Success, provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success, result_attachment_count: 0,
            delivered_attachment_count: 0, inline_words: [0xd90, 42],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = StopNodeReply::decode(&result).unwrap();
        assert_eq!(reply.d90_exit(), Some(0xd90));
        assert_eq!(reply.child_epoch(), Some(42));
        result.inline_words[0] = 0;
        assert_eq!(StopNodeReply::decode(&result), Err(NamespaceError::WrongShape));
        result.provider_status = NamespaceStatus::Unavailable as u32;
        result.inline_words = [0, 0];
        assert_eq!(StopNodeReply::decode(&result).unwrap().child_epoch(), None);
        result.inline_words[1] = 42;
        assert_eq!(StopNodeReply::decode(&result), Err(NamespaceError::WrongShape));
    }

    #[test]
    fn observe_node_request_and_reply_are_typed_and_epoch_exact() {
        let namespace = RawHandle::new(5, 3, HandleType::Namespace).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let request = ObserveNodeRequest::new(17, 42, namespace, deadline).unwrap();
        assert_eq!(request.inline_words(), [17, 42]);
        assert!(ObserveNodeRequest::new(0, 42, namespace, deadline).is_none());
        assert!(ObserveNodeRequest::new(17, 0, namespace, deadline).is_none());
        assert!(ObserveNodeRequest::new(17, 42, RawHandle::INVALID, deadline).is_none());
        let bytes = request.encode_descriptor();
        let parsed = parse_descriptor(&bytes, 0, 1).unwrap();
        assert_eq!(parsed.attachments[0].handle, namespace);
        assert_eq!(parsed.attachments[0].rights, 0);
        assert_eq!(parsed.attachments[0].transfer_mode, TransferMode::Borrow as u8);

        let mut envelope = read_envelope(0, 0);
        envelope.operation = OBSERVE_NODE;
        envelope.inline_count = 2;
        envelope.inline_words = [17, 42];
        envelope.descriptor_word_count = 0;
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.attachment_count = 1;
        envelope.attachments[0] = namespace;
        envelope.attachments[1] = RawHandle::INVALID;
        assert_eq!(ObserveNodeRequest::from_envelope(&envelope), Ok(request));
        let mut changed = envelope;
        changed.inline_words[1] = 0;
        assert_eq!(ObserveNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongBounds));
        let mut changed = envelope;
        changed.operation = STOP_NODE;
        assert_eq!(ObserveNodeRequest::from_envelope(&changed), Err(NamespaceError::WrongContract));

        let descriptor = RawHandle::new(46, 1, HandleType::Buffer).unwrap();
        assert_eq!(start_right(OBSERVE_NODE), Some(RIGHT_OBSERVE_NODE));
        assert_eq!(validate_request(cap_request(
            OBSERVE_NODE, InvokeMode::Start, 2, 1, deadline, [17, 42], descriptor,
        )), Ok(()));
        for words in [[0, 42], [u32::MAX as u64 + 1, 42], [17, 0]] {
            assert_eq!(validate_request(cap_request(
                OBSERVE_NODE, InvokeMode::Start, 2, 1, deadline, words, descriptor,
            )), Err(KernelStatus::InvalidDescriptor));
        }

        let mut result = InvocationResultEnvelope {
            transport_status: KernelStatus::Success, provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success, result_attachment_count: 0,
            delivered_attachment_count: 0, inline_words: [NodeObservation::Ready as u64, 8],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = ObserveNodeReply::decode(&result).unwrap();
        assert_eq!(reply.observation(), Some(NodeObservation::Ready));
        assert_eq!(reply.sequence(), Some(8));
        for (code, observation) in [(2, NodeObservation::Failed), (3, NodeObservation::Exited)] {
            result.inline_words = [code, 9];
            assert_eq!(ObserveNodeReply::decode(&result).unwrap().observation(), Some(observation));
        }
        result.inline_words = [0, 8];
        assert_eq!(ObserveNodeReply::decode(&result), Err(NamespaceError::WrongBounds));
        result.inline_words = [1, 0];
        assert_eq!(ObserveNodeReply::decode(&result), Err(NamespaceError::WrongShape));
        result.provider_status = NamespaceStatus::Unavailable as u32;
        result.inline_words = [0, 0];
        assert_eq!(ObserveNodeReply::decode(&result).unwrap().observation(), None);
        result.inline_words[0] = 1;
        assert_eq!(ObserveNodeReply::decode(&result), Err(NamespaceError::WrongShape));
        result.inline_words = [0, 0];
        result.delivered_attachment_count = 1;
        assert_eq!(ObserveNodeReply::decode(&result), Err(NamespaceError::MalformedEnvelope));
    }

    #[test]
    fn result_status_and_response_move_are_strict() {
        assert_eq!(NamespaceStatus::from_raw(0), Some(NamespaceStatus::Ok));
        assert_eq!(NamespaceStatus::from_raw(4), None);
        let buffer = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let descriptor = encode_response_move_descriptor(buffer, AbsoluteDeadline::new(50, 2)).unwrap();
        assert_eq!(descriptor.len(), RESPONSE_MOVE_DESCRIPTOR_BYTES);
        assert!(encode_response_move_descriptor(buffer, AbsoluteDeadline::new(50, 0)).is_none());
    }

    #[test]
    fn process_self_stage_descriptor_uses_the_core_plan() {
        let bytes = encode_stage_process_self_descriptor(plan());
        let parsed = parse_descriptor(&bytes, 5, 0).unwrap();
        assert_eq!(&parsed.words[..5], &[2, 1, 100, 9, 1]);
    }

    fn cap_request(
        operation: OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
        deadline: AbsoluteDeadline,
        inline_words: [u64; 2],
        descriptor: RawHandle,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target: RawHandle::new(8, 1, HandleType::Namespace).unwrap(),
            control: CapInvokeControl::new(operation, mode, inline_count, attachment_count).unwrap(),
            deadline,
            inline_words,
            descriptor,
        }
    }

    #[test]
    fn intrinsic_request_shapes_are_exact() {
        assert_eq!(
            validate_request(cap_request(
                DESCRIBE_GRANT,
                InvokeMode::Blocking,
                0,
                0,
                AbsoluteDeadline::new(0, 0),
                [0; 2],
                RawHandle::INVALID,
            )),
            Ok(())
        );
        assert_eq!(
            validate_request(cap_request(
                DESCRIBE_BINDING,
                InvokeMode::Blocking,
                2,
                0,
                AbsoluteDeadline::new(0, 0),
                [4, 1],
                RawHandle::INVALID,
            )),
            Ok(())
        );
        assert_eq!(
            validate_request(cap_request(
                DESCRIBE_BINDING,
                InvokeMode::Blocking,
                2,
                0,
                AbsoluteDeadline::new(0, 0),
                [4, 0],
                RawHandle::INVALID,
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_request(cap_request(
                OperationId(99),
                InvokeMode::Blocking,
                0,
                0,
                AbsoluteDeadline::new(0, 0),
                [0; 2],
                RawHandle::INVALID,
            )),
            Err(KernelStatus::UnsupportedOperation)
        );
    }
}
