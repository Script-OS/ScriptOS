//! Ordinary single-seat Terminal startup and the narrow local-session provider contract.
//! The transport carries only typed values and bounded byte copies, never cross-VM handles.

use crate::{
    byte_stream::{BYTE_SINK_KNOWN_RIGHTS, BYTE_SOURCE_KNOWN_RIGHTS},
    entry_contract::{Presence, Purpose, Slot},
    kernel_abi::{HandleType, RawHandle, CLOCK_RIGHT_READ_NOW},
    namespace::{CoreInitialPlan, InitialHandleSpec, RIGHT_READ, RIGHT_REPORT_NODE_READY},
    startup_abi::EntryContractId,
};

pub const TERMINAL_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.TERM.v3!!!!!") {
    Some(id) => id,
    None => panic!("Terminal entry"),
};
pub const TERMINAL_GRANTS_PROFILE: &str = "system.terminal.v3";
pub const TERMINAL_CLOCK_GRANT: u64 = crate::uart_driver::UART_CLOCK_GRANT;
pub const TERMINAL_BUFFER_BYTES: usize = crate::uart_driver::UART_BUFFER_BYTES;
pub const TERMINAL_CALL_TICKS: u64 = crate::uart_driver::UART_CALL_TICKS;
pub const TERMINAL_CPU_TICKS: u64 = 500_000;

pub const INTERFACE_ID: [u64; 2] = [0x534f_5354_4552_4d49, 1];
pub const INTERFACE_REVISION: u32 = 2;
pub const OPERATION_SET_ID: u64 = 0x534f_5354_4552_0001;
pub const PREPARE_DETACHED: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(1);
pub const ATTACH: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(2);
pub const READ_INPUT: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(3);
pub const WRITE_OUTPUT: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(4);
pub const POLL_CONTROL: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(5);
pub const CLOSE: crate::kernel_abi::OperationId = crate::kernel_abi::OperationId(6);
pub const OPERATIONS: [crate::kernel_abi::OperationId; 6] = [
    PREPARE_DETACHED, ATTACH, READ_INPUT, WRITE_OUTPUT, POLL_CONTROL, CLOSE,
];
pub const MAX_IO_BYTES: u64 = 256;

/// Complete provider policy consumed by the checked SYSTEM machine profile.
pub const INVOCATION_RULES: [crate::invocation_policy::InvocationPolicyRuleProfile; 6] = [
    terminal_rule(PREPARE_DETACHED, 1, 0, false),
    terminal_rule(ATTACH, 2, 1, false),
    terminal_rule(READ_INPUT, 0, 4, true),
    terminal_rule(WRITE_OUTPUT, 0, 4, true),
    terminal_rule(POLL_CONTROL, 2, 0, false),
    terminal_rule(CLOSE, 2, 0, false),
];

const fn terminal_rule(
    operation: crate::kernel_abi::OperationId,
    inline_words: u8,
    descriptor_words: u8,
    buffered: bool,
) -> crate::invocation_policy::InvocationPolicyRuleProfile {
    use crate::invocation_policy::*;
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    if buffered {
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            crate::kernel_abi::BUFFER_RIGHT_READ | crate::kernel_abi::BUFFER_RIGHT_WRITE,
            1,
            0,
        );
    }
    let bytes = if buffered { MAX_IO_BYTES } else { 0 };
    let budget = InvocationBudgetProfile::new(TERMINAL_CPU_TICKS, 0, bytes, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: crate::kernel_abi::InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: inline_words,
        maximum_inline_words: inline_words,
        minimum_descriptor_words: descriptor_words,
        maximum_descriptor_words: descriptor_words,
        attachment_count: if buffered { 1 } else { 0 },
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: TERMINAL_CALL_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: InvocationBudgetProfile::new(TERMINAL_CPU_TICKS, 0, MAX_IO_BYTES, 1),
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: if buffered {
                BulkTerminalDisposition::ReturnOnAnyTerminal
            } else {
                BulkTerminalDisposition::NoBulk
            },
        },
    }
}

/// The request's inline/descriptor words are the business fields. Buffer offsets are normalized
/// only by the outer workspace-channel codec; no Process, UserId, LaunchAuthority or Endpoint is
/// accepted by this contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    PrepareDetached { admission_sequence: u64 },
    Attach { session_id: u64, session_epoch: u64, foreground_epoch: u64 },
    ReadInput { session_id: u64, session_epoch: u64, maximum: u64 },
    WriteOutput { session_id: u64, session_epoch: u64, bytes: u64 },
    PollControl { session_id: u64, session_epoch: u64 },
    Close { session_id: u64, session_epoch: u64 },
}

impl Request {
    pub fn from_words(
        operation: crate::kernel_abi::OperationId,
        inline_count: u8,
        inline: [u64; 2],
        descriptor_count: u8,
        descriptor: &[u64],
    ) -> Option<Self> {
        if descriptor.len() != descriptor_count as usize { return None; }
        Some(match operation {
            PREPARE_DETACHED if inline_count == 1 && inline[0] != 0
                && inline[1] == 0 && descriptor_count == 0 =>
                Self::PrepareDetached { admission_sequence: inline[0] },
            ATTACH if inline_count == 2 && inline[0] != 0 && inline[1] != 0
                && descriptor_count == 1 => Self::Attach { session_id: inline[0], session_epoch: inline[1], foreground_epoch: descriptor[0] },
            READ_INPUT if inline_count == 0 && descriptor_count == 4
                && descriptor[0] != 0 && descriptor[1] != 0
                && (1..=MAX_IO_BYTES).contains(&descriptor[2]) =>
                Self::ReadInput { session_id: descriptor[0], session_epoch: descriptor[1], maximum: descriptor[2] },
            WRITE_OUTPUT if inline_count == 0 && descriptor_count == 4
                && descriptor[0] != 0 && descriptor[1] != 0
                && (1..=MAX_IO_BYTES).contains(&descriptor[2]) =>
                Self::WriteOutput { session_id: descriptor[0], session_epoch: descriptor[1], bytes: descriptor[2] },
            POLL_CONTROL if inline_count == 2 && inline[0] != 0 && inline[1] != 0
                && descriptor_count == 0 => Self::PollControl { session_id: inline[0], session_epoch: inline[1] },
            CLOSE if inline_count == 2 && inline[0] != 0 && inline[1] != 0
                && descriptor_count == 0 => Self::Close { session_id: inline[0], session_epoch: inline[1] },
            _ => return None,
        })
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    StaleSession = 1,
    NotAttached = 2,
    WouldBlock = 3,
    Closed = 4,
    Denied = 5,
}

impl Status {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        Some(match raw {
            0 => Self::Success,
            1 => Self::StaleSession,
            2 => Self::NotAttached,
            3 => Self::WouldBlock,
            4 => Self::Closed,
            5 => Self::Denied,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Prepared { session_id: u64, session_epoch: u64 },
    Attached,
    Read { bytes: u64 },
    Written { bytes: u64 },
    Control { foreground_epoch: u64, events: u64 },
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Shape, Transport, Status(Status) }

impl Reply {
    pub fn decode(request: Request, result: crate::kernel_abi::InvocationResultEnvelope) -> Result<Self, Error> {
        use crate::kernel_abi::KernelStatus;
        if !result.is_well_formed() || result.result_attachment_count != 0
            || result.delivered_attachment_count != 0 || result.delivery_status != KernelStatus::Success
        { return Err(Error::Shape); }
        if result.transport_status != KernelStatus::Success { return Err(Error::Transport); }
        let status = Status::from_raw(result.provider_status).ok_or(Error::Shape)?;
        if status != Status::Success {
            if result.inline_words != [0, 0] { return Err(Error::Shape); }
            return Err(Error::Status(status));
        }
        let words = result.inline_words;
        match request {
            Request::PrepareDetached { .. } if words[0] != 0 && words[1] != 0 =>
                Ok(Self::Prepared { session_id: words[0], session_epoch: words[1] }),
            Request::Attach { .. } if words == [0, 0] => Ok(Self::Attached),
            Request::ReadInput { maximum, .. } if words[0] == 0 && words[1] <= maximum =>
                Ok(Self::Read { bytes: words[1] }),
            Request::WriteOutput { bytes, .. } if words[0] == 0 && words[1] <= bytes =>
                Ok(Self::Written { bytes: words[1] }),
            Request::PollControl { .. } if words[1] <= 1 =>
                Ok(Self::Control { foreground_epoch: words[0], events: words[1] }),
            Request::Close { .. } if words == [0, 0] => Ok(Self::Closed),
            _ => Err(Error::Shape),
        }
    }
}

pub fn initial_handles() -> [RawHandle; 9] {
    let kinds = [HandleType::Process, HandleType::Namespace, HandleType::Clock,
        HandleType::ByteSource, HandleType::ByteSink, HandleType::Endpoint, HandleType::Endpoint,
        HandleType::Endpoint, HandleType::Endpoint];
    core::array::from_fn(|slot| RawHandle::new(slot as u32, 1, kinds[slot]).unwrap())
}

pub fn initial_handle_specs() -> [InitialHandleSpec; 7] {
    [(2, HandleType::Clock, CLOCK_RIGHT_READ_NOW),
        (3, HandleType::ByteSource, BYTE_SOURCE_KNOWN_RIGHTS),
        (4, HandleType::ByteSink, BYTE_SINK_KNOWN_RIGHTS),
        (5, HandleType::Endpoint, crate::kernel_abi::ENDPOINT_RIGHT_INVOKE),
        (6, HandleType::Endpoint, crate::kernel_abi::ENDPOINT_RIGHT_INVOKE),
        (7, HandleType::Endpoint, crate::kernel_abi::ENDPOINT_RIGHT_INVOKE),
        (8, HandleType::Endpoint, crate::kernel_abi::ENDPOINT_RIGHT_RECEIVE
            | crate::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE)]
        .map(|(slot, kind, rights)| InitialHandleSpec::new(slot, kind, rights).unwrap())
}

pub fn matches_initial_plan(plan: CoreInitialPlan) -> bool {
    plan.entry_contract_id() == TERMINAL_ENTRY_CONTRACT_ID
        && plan.process_self_slot() == 0 && plan.namespace_slot() == 1
        && plan.process_self_rights() == (crate::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
            | crate::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE)
        && plan.namespace_rights() == (RIGHT_READ | RIGHT_REPORT_NODE_READY)
        && plan.extra_count() == 7
        && initial_handle_specs().iter().enumerate().all(|(index, spec)| plan.extra(index) == Some(*spec))
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn entry_slots() -> [Slot; 9] {
    let kinds = [HandleType::Process, HandleType::Namespace, HandleType::Clock,
        HandleType::ByteSource, HandleType::ByteSink, HandleType::Endpoint, HandleType::Endpoint,
        HandleType::Endpoint, HandleType::Endpoint];
    core::array::from_fn(|slot| Slot {
        target_slot: slot as u32, kind: kinds[slot],
        purpose: match slot { 0 => Purpose::ProcessSelf, 1 => Purpose::Namespace, 6 | 7 => Purpose::ServiceClient, 8 => Purpose::ServiceProvider, _ => Purpose::EntrySpecific },
        presence: Presence::Required, interface: match slot {
            5 => Some(crate::service_bindings::mm_bulk_interface()),
            6 => Some(crate::service_bindings::credential_interface()),
            7 => Some(crate::service_bindings::identity_interface()),
            8 => Some(crate::service_bindings::terminal_interface()), _ => None },
    })
}
