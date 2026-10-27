//! Identity's two admission operations share the existing endpoint and typed local references.
//! Bytes and copied public facts never authorize a launch or cross a kernel as a raw handle.
use crate::{credential_service::SessionClaims, identity_service as service, kernel_abi::*};
pub const EVALUATE: OperationId = OperationId(7);
pub const CONSUME: OperationId = OperationId(8);
pub const INTERFACE_ID: [u64; 2] = [0x534f_5341_444d_4954, 1];
pub const ENTER: u64 = 1;
/// Machine-approved client slot for the single trusted Terminal's Identity edge. The checked
/// ServiceBindings row supplies the exact source; no caller can select it in a request.
pub const SEAT_CLIENT_SLOT: u32 = 7;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Evaluate {
        operation: [u8; 32],
        normal_workspace: u64,
        normal_generation: u32,
        session: RawHandle,
    },
    Consume {
        operation: [u8; 32],
        admission: RawHandle,
    },
}
impl Request {
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, service::Error> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != service::INTERFACE_REVISION
            || e.inline_count != 0
            || e.inline_words != [0; 2]
            || e.attachment_count != 1
            || !e.attachments[0]
                .decode()
                .is_some_and(|h| h.kind == HandleType::ServiceReference)
            || !matches!(
                (e.operation, e.descriptor_word_count),
                (EVALUATE, 6) | (CONSUME, 4)
            )
        {
            return Err(service::Error::Shape);
        }
        let mut operation = [0; 32];
        for (bytes, word) in operation.chunks_exact_mut(8).zip(&e.descriptor_words[..4]) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        if operation == [0; 32] {
            return Err(service::Error::Shape);
        }
        if e.operation == EVALUATE {
            let normal_generation =
                u32::try_from(e.descriptor_words[5]).map_err(|_| service::Error::Shape)?;
            if e.descriptor_words[4] == 0 || normal_generation == 0 {
                return Err(service::Error::Shape);
            }
            Ok(Self::Evaluate {
                operation,
                normal_workspace: e.descriptor_words[4],
                normal_generation,
                session: e.attachments[0],
            })
        } else {
            Ok(Self::Consume {
                operation,
                admission: e.attachments[0],
            })
        }
    }
    pub fn operation(self) -> [u8; 32] {
        match self {
            Self::Evaluate { operation, .. } | Self::Consume { operation, .. } => operation,
        }
    }
    pub fn descriptor(
        self,
        end: AbsoluteDeadline,
    ) -> Result<
        [u8; InvocationDescriptorHeader::BYTE_LEN + 48 + HandleAttachment::BYTE_LEN],
        service::Error,
    > {
        let (words, handle, count) = match self {
            Self::Evaluate {
                operation,
                normal_workspace,
                normal_generation,
                session,
            } => {
                if normal_workspace == 0 || normal_generation == 0 {
                    return Err(service::Error::Shape);
                }
                let mut words = [0; 6];
                for (word, bytes) in words[..4].iter_mut().zip(operation.chunks_exact(8)) {
                    *word = u64::from_le_bytes(bytes.try_into().unwrap());
                }
                words[4] = normal_workspace;
                words[5] = u64::from(normal_generation);
                (words, session, 6)
            }
            Self::Consume {
                operation,
                admission,
            } => {
                let mut words = [0; 6];
                for (word, bytes) in words[..4].iter_mut().zip(operation.chunks_exact(8)) {
                    *word = u64::from_le_bytes(bytes.try_into().unwrap());
                }
                (words, admission, 4)
            }
        };
        if self.operation() == [0; 32]
            || end.clock_epoch == 0
            || !end.is_well_formed()
            || !handle
                .decode()
                .is_some_and(|h| h.kind == HandleType::ServiceReference)
        {
            return Err(service::Error::Shape);
        }
        // Fixed maximum buffer; total_bytes gives the exact short Consume descriptor length.
        let after = InvocationDescriptorHeader::BYTE_LEN + count * 8;
        let total = after + HandleAttachment::BYTE_LEN;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: count as u16,
            attachment_count: 1,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: after as u32,
            total_bytes: total as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0; InvocationDescriptorHeader::BYTE_LEN + 48 + HandleAttachment::BYTE_LEN];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (out, word) in bytes[InvocationDescriptorHeader::BYTE_LEN..after]
            .chunks_exact_mut(8)
            .zip(words)
        {
            out.copy_from_slice(&word.to_le_bytes());
        }
        bytes[after..total].copy_from_slice(
            &HandleAttachment {
                handle,
                rights: ENTER,
                deadline_ticks: end.ticks,
                operation_budget_ceiling: 1,
                deadline_epoch: end.clock_epoch,
                transfer_mode: TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            }
            .to_le_bytes(),
        );
        Ok(bytes)
    }
    pub const fn descriptor_bytes(self) -> usize {
        InvocationDescriptorHeader::BYTE_LEN
            + match self {
                Self::Evaluate { .. } => 48,
                Self::Consume { .. } => 32,
            }
            + HandleAttachment::BYTE_LEN
    }
}
/// Shape only; actual authority still comes from the completed original IPC transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Evaluated(RawHandle),
    Consumed(u64),
    Failed(service::Status),
}
impl Request {
    pub fn decode_reply(self, e: InvocationResultEnvelope) -> Result<Reply, service::Error> {
        if !e.is_well_formed() {
            return Err(service::Error::Shape);
        }
        if e.transport_status != KernelStatus::Success {
            return Err(service::Error::Transport(e.transport_status));
        }
        if e.delivery_status != KernelStatus::Success {
            return Err(service::Error::Delivery(e.delivery_status));
        }
        let status = match e.provider_status {
            0 => service::Status::Success,
            1 => service::Status::InvalidRequest,
            2 => service::Status::NotAuthorized,
            3 => service::Status::NotFound,
            4 => service::Status::ResourceExhausted,
            5 => service::Status::Unavailable,
            6 => service::Status::Conflict,
            _ => return Err(service::Error::Shape),
        };
        if status != service::Status::Success {
            if e.inline_words != [0; 2] || e.result_attachment_count != 0 {
                return Err(service::Error::Shape);
            }
            return Ok(Reply::Failed(status));
        }
        match self {
            Self::Evaluate { .. }
                if e.inline_words == [0; 2]
                    && e.result_attachment_count == 1
                    && e.delivered_attachment_count == 1
                    && e.attachments[0]
                        .decode()
                        .is_some_and(|h| h.kind == HandleType::ServiceReference) =>
            {
                Ok(Reply::Evaluated(e.attachments[0]))
            }
            Self::Consume { .. }
                if e.inline_words[0] != 0
                    && e.inline_words[1] == 0
                    && e.result_attachment_count == 0 =>
            {
                Ok(Reply::Consumed(e.inline_words[0]))
            }
            _ => Err(service::Error::Shape),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claims {
    pub user_id: u64,
    pub credential_id: u64,
    pub credential_generation: u64,
    pub normal_workspace: u64,
    pub normal_generation: u32,
    pub clock_epoch: u32,
    pub identity_revision: u64,
    pub membership_epoch: u64,
    pub expires_ticks: u64,
    pub seat_process_slot: u32,
    pub seat_process_generation: u32,
}
impl Claims {
    pub fn from_session(s: SessionClaims, identity_revision: u64, membership_epoch: u64) -> Self {
        Self {
            user_id: s.user_id,
            credential_id: s.credential_id,
            credential_generation: s.credential_generation,
            normal_workspace: s.normal_workspace,
            normal_generation: s.normal_generation,
            clock_epoch: s.clock_epoch,
            identity_revision,
            membership_epoch,
            expires_ticks: s.expires_ticks,
            seat_process_slot: s.seat_process_slot,
            seat_process_generation: s.seat_process_generation,
        }
    }
    pub fn words(self) -> [u64; 10] {
        [
            self.user_id,
            self.credential_id,
            self.credential_generation,
            self.normal_workspace,
            u64::from(self.normal_generation) | (u64::from(self.clock_epoch) << 32),
            self.identity_revision,
            self.membership_epoch,
            ENTER,
            self.expires_ticks,
            u64::from(self.seat_process_slot) | (u64::from(self.seat_process_generation) << 32),
        ]
    }
    pub fn from_words(w: [u64; 10]) -> Option<Self> {
        let c = Self {
            user_id: w[0],
            credential_id: w[1],
            credential_generation: w[2],
            normal_workspace: w[3],
            normal_generation: w[4] as u32,
            clock_epoch: (w[4] >> 32) as u32,
            identity_revision: w[5],
            membership_epoch: w[6],
            expires_ticks: w[8],
            seat_process_slot: w[9] as u32,
            seat_process_generation: (w[9] >> 32) as u32,
        };
        (c.user_id != 0
            && c.credential_id != 0
            && c.credential_generation != 0
            && c.normal_workspace != 0
            && c.normal_generation != 0
            && c.clock_epoch != 0
            && c.identity_revision != 0
            && c.membership_epoch != 0
            && c.expires_ticks != 0
            && c.seat_process_generation != 0
            && w[7] == ENTER)
            .then_some(c)
    }
}
pub const fn rule(
    operation: OperationId,
    words: u8,
) -> crate::invocation_policy::InvocationPolicyRuleProfile {
    use crate::invocation_policy::*;
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::ServiceReference,
        InvocationTransferModeSet::BORROW,
        ENTER,
        1,
        0,
    );
    let budget = InvocationBudgetProfile::new(crate::system_boot::IDENTITY_CPU_TICKS, 0, 0, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: words,
        maximum_descriptor_words: words,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: crate::system_boot::IDENTITY_CALL_DEADLINE_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: InvocationBudgetProfile::new(
                crate::system_boot::IDENTITY_CPU_TICKS, 0,
                crate::identity_service::MAX_OBSERVATION_BYTES as u64, 1),
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }
}
pub fn contracts() -> [(
    crate::interface_contract::OperationContract,
    [&'static str; 10],
); 2] {
    use crate::{
        interface_contract::{OperationContract, Semantics},
        invocation_policy::*,
    };
    let contract = |operation, words| {
        let r = rule(operation, words);
        OperationContract {
            operation,
            semantics: Semantics::Invoke,
            call_kind: InvocationCallKind::Own,
            bulk_terminal: BulkTerminalDisposition::NoBulk,
            request_inline: [0, 0],
            request_descriptor: [words, words],
            request_attachment_count: 1,
            request_attachments: r.attachments,
            reply_inline: [2, 2],
            reply_attachment_count: if operation == EVALUATE {
                [0, 1]
            } else {
                [0, 0]
            },
            reply_attachments: if operation == EVALUATE {
                let mut a = InvocationPolicyRuleProfile::empty_attachments();
                a[0] = InvocationAttachmentPolicyProfile::new(
                    HandleType::ServiceReference,
                    InvocationTransferModeSet::DELEGATE_EXACT,
                    ENTER,
                    1,
                    0,
                );
                a
            } else {
                InvocationPolicyRuleProfile::empty_attachments()
            },
        }
    };
    [
        (
            contract(EVALUATE, 6),
            [
                "Request: operation32, exact NORMAL; Borrow Session1.\n",
                "Reply: zero words, one Admission1 ref on success.\n",
                "Errors: typed, separate transport/delivery.\n",
                "Units: one owner decision.\n",
                "Deadline: current protected clock.\n",
                "Cancel: existing decision may have committed.\n",
                "Replay: same live operation only.\n",
                "Stream: one seat slot.\n",
                "Rights: exact immutable seat edge; ENTER only.\n",
                "Audit: metadata only.\n",
            ],
        ),
        (
            contract(CONSUME, 4),
            [
                "Request: original operation32; Borrow Admission1.\n",
                "Reply: committed localkey and zero.\n",
                "Errors: consumed/revoked refs reject.\n",
                "Units: one activation handoff.\n",
                "Deadline: original finite bound.\n",
                "Cancel: no second consumption.\n",
                "Replay: never recreate authority.\n",
                "Stream: same owner slot.\n",
                "Rights: exact original seat Process; no payload UserId.\n",
                "Audit: metadata only.\n",
            ],
        ),
    ]
}
