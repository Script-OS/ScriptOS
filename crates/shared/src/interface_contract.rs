//! Package-owned interface structure and complete protocol declarations; no deployment authority.

use crate::invocation_policy::{
    BulkTerminalDisposition, InvocationAttachmentPolicyProfile as Attachment, InvocationCallKind,
    InvocationPolicyRuleProfile, InvocationTransferModeSet,
};
use crate::kernel_abi::{
    HandleType, InvokeMode, OperationId, TransferMode, KERNEL_ABI_REVISION, MAX_DESCRIPTOR_WORDS,
    MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};

pub const MAGIC: [u8; 8] = *b"SOSIFC01";
pub const HEADER_BYTES: usize = 64;
pub const OPERATION_BYTES: usize = 408;
pub const MAX_OPERATIONS: usize = 16;
pub const PROTOCOL_FIELDS: usize = 10;
pub const MAX_FIELD_BYTES: usize = 4096;
pub const MAX_PROTOCOL_BYTES: usize = 65536;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_OPERATIONS * OPERATION_BYTES + MAX_PROTOCOL_BYTES;
pub const DIGEST_DOMAIN: &[u8] = b"ScriptOS Interface Contract v1\0";

/// Business operation semantics, distinct from the kernel cap_invoke selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Semantics {
    Invoke = 1,
    Send = 2,
    StreamControl = 3,
}
impl Semantics {
    pub const fn kernel_mode(self) -> InvokeMode {
        match self {
            Self::Send => InvokeMode::Send,
            _ => InvokeMode::Start,
        }
    }
}

/// Every operation carries all ten declarations in this fixed order.
#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum ProtocolField {
    Request = 0,
    Reply,
    Errors,
    Units,
    Deadline,
    Cancel,
    Replay,
    Stream,
    Rights,
    Audit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationContract {
    pub operation: OperationId,
    pub semantics: Semantics,
    pub call_kind: InvocationCallKind,
    pub bulk_terminal: BulkTerminalDisposition,
    pub request_inline: [u8; 2],
    pub request_descriptor: [u8; 2],
    pub request_attachment_count: u8,
    pub reply_inline: [u8; 2],
    pub reply_attachment_count: [u8; 2],
    pub request_attachments: [Attachment; MAX_HANDLE_ATTACHMENTS as usize],
    pub reply_attachments: [Attachment; MAX_HANDLE_ATTACHMENTS as usize],
}

impl OperationContract {
    fn key(&self) -> (u32, u8, u8) {
        (
            self.operation.0,
            self.semantics.kernel_mode() as u8,
            self.call_kind as u8,
        )
    }

    /// Structural request-policy check only: not authorization, intersection or reply validation.
    /// Resource/deadline values are checked by the effective policy's own well-formedness rules.
    pub fn allows_request_policy(&self, rule: &InvocationPolicyRuleProfile) -> bool {
        validate_operation(self).is_ok()
            && rule.is_well_formed()
            && rule.ordinary_phase == 0
            && self.key() == rule.canonical_key()
            && self.bulk_terminal == rule.decision.bulk_terminal_disposition
            && range_within(
                [rule.minimum_inline_words, rule.maximum_inline_words],
                self.request_inline,
            )
            && range_within(
                [rule.minimum_descriptor_words, rule.maximum_descriptor_words],
                self.request_descriptor,
            )
            && self.request_attachment_count == rule.attachment_count
            && self.request_attachments[..self.request_attachment_count as usize]
                .iter()
                .zip(rule.attachments.iter())
                .all(|(contract, effective)| {
                    contract.kind == effective.kind
                        && effective.transfer_modes.bits() & !contract.transfer_modes.bits() == 0
                        && effective.maximum_rights & !contract.maximum_rights == 0
                        && effective.maximum_operation_budget <= contract.maximum_operation_budget
                        && effective.maximum_delegation_depth <= contract.maximum_delegation_depth
                })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Framing,
    TooLarge,
    Identity,
    Reserved,
    Operation,
    Order,
    Shape,
    Attachment,
    Protocol,
    OutputTooSmall,
}

pub struct InterfaceContract<'a> {
    bytes: &'a [u8],
    count: usize,
    protocol_start: usize,
}
impl<'a> InterfaceContract<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::Framing);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge);
        }
        if bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || u16_at(bytes, 10) as usize != HEADER_BYTES
            || u32_at(bytes, 12) as usize != bytes.len()
            || u32_at(bytes, 36) != KERNEL_ABI_REVISION
            || u16_at(bytes, 42) as usize != OPERATION_BYTES
        {
            return Err(Error::Framing);
        }
        if [u64_at(bytes, 16), u64_at(bytes, 24)] == [0; 2] || u32_at(bytes, 32) == 0 {
            return Err(Error::Identity);
        }
        if bytes[48..64].iter().any(|b| *b != 0) {
            return Err(Error::Reserved);
        }
        let count = u16_at(bytes, 40) as usize;
        let protocol_bytes = u32_at(bytes, 44) as usize;
        if count == 0 || count > MAX_OPERATIONS || protocol_bytes > MAX_PROTOCOL_BYTES {
            return Err(Error::TooLarge);
        }
        let protocol_start = HEADER_BYTES + count * OPERATION_BYTES;
        if protocol_start + protocol_bytes != bytes.len() {
            return Err(Error::Framing);
        }
        let mut previous = None;
        let mut cursor = protocol_start;
        for index in 0..count {
            let start = HEADER_BYTES + index * OPERATION_BYTES;
            let operation = decode_operation(&bytes[start..start + OPERATION_BYTES])?;
            validate_operation(&operation)?;
            if previous.is_some_and(|key| key >= operation.key()) {
                return Err(Error::Order);
            }
            previous = Some(operation.key());
            let protocol = read_protocol(bytes, &mut cursor)?;
            validate_protocol(&operation, &protocol)?;
        }
        if cursor != bytes.len() {
            return Err(Error::Framing);
        }
        Ok(Self {
            bytes,
            count,
            protocol_start,
        })
    }
    pub fn interface_id(&self) -> [u64; 2] {
        [u64_at(self.bytes, 16), u64_at(self.bytes, 24)]
    }
    pub fn revision(&self) -> u32 {
        u32_at(self.bytes, 32)
    }
    pub fn operation_count(&self) -> usize {
        self.count
    }
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn operation(&self, index: usize) -> Option<OperationContract> {
        if index >= self.count {
            return None;
        }
        let start = HEADER_BYTES + index * OPERATION_BYTES;
        decode_operation(&self.bytes[start..start + OPERATION_BYTES]).ok()
    }
    pub fn protocol(&self, index: usize) -> Option<[&'a str; PROTOCOL_FIELDS]> {
        if index >= self.count {
            return None;
        }
        let mut cursor = self.protocol_start;
        for _ in 0..index {
            read_protocol(self.bytes, &mut cursor).ok()?;
        }
        read_protocol(self.bytes, &mut cursor).ok()
    }
    #[cfg(any(feature = "package-format", feature = "boot-handoff"))]
    pub fn digest(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(DIGEST_DOMAIN);
        hash.update(&(self.bytes.len() as u64).to_le_bytes());
        hash.update(self.bytes);
        *hash.finalize().as_bytes()
    }
}

pub fn encode(
    interface_id: [u64; 2],
    revision: u32,
    operations: &[(OperationContract, [&str; PROTOCOL_FIELDS])],
    output: &mut [u8],
) -> Result<usize, Error> {
    if interface_id == [0; 2] || revision == 0 {
        return Err(Error::Identity);
    }
    if operations.is_empty() || operations.len() > MAX_OPERATIONS {
        return Err(Error::TooLarge);
    }
    let mut protocol_bytes = 0usize;
    let mut previous = None;
    for (operation, protocol) in operations {
        validate_operation(operation)?;
        validate_protocol(operation, protocol)?;
        if previous.is_some_and(|key| key >= operation.key()) {
            return Err(Error::Order);
        }
        previous = Some(operation.key());
        for field in protocol {
            protocol_bytes += 4 + field.len();
        }
    }
    if protocol_bytes > MAX_PROTOCOL_BYTES {
        return Err(Error::TooLarge);
    }
    let protocol_start = HEADER_BYTES + operations.len() * OPERATION_BYTES;
    let total = protocol_start + protocol_bytes;
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }
    output[..total].fill(0);
    output[..8].copy_from_slice(&MAGIC);
    put16(output, 8, 1);
    put16(output, 10, HEADER_BYTES as u16);
    put32(output, 12, total as u32);
    put64(output, 16, interface_id[0]);
    put64(output, 24, interface_id[1]);
    put32(output, 32, revision);
    put32(output, 36, KERNEL_ABI_REVISION);
    put16(output, 40, operations.len() as u16);
    put16(output, 42, OPERATION_BYTES as u16);
    put32(output, 44, protocol_bytes as u32);
    let mut cursor = protocol_start;
    for (index, (operation, protocol)) in operations.iter().enumerate() {
        let start = HEADER_BYTES + index * OPERATION_BYTES;
        encode_operation(operation, &mut output[start..start + OPERATION_BYTES]);
        for field in protocol {
            put32(output, cursor, field.len() as u32);
            cursor += 4;
            output[cursor..cursor + field.len()].copy_from_slice(field.as_bytes());
            cursor += field.len();
        }
    }
    Ok(total)
}

fn range_within(inner: [u8; 2], outer: [u8; 2]) -> bool {
    inner[0] <= inner[1] && inner[0] >= outer[0] && inner[1] <= outer[1]
}
fn validate_operation(op: &OperationContract) -> Result<(), Error> {
    if op.operation.0 == 0 || op.operation.0 >= 0xffff_ff00 {
        return Err(Error::Operation);
    }
    if !range_within(op.request_inline, [0, MAX_INLINE_WORDS])
        || !range_within(op.request_descriptor, [0, MAX_DESCRIPTOR_WORDS as u8])
        || op.request_attachment_count > MAX_HANDLE_ATTACHMENTS
        || !range_within(op.reply_inline, [0, MAX_INLINE_WORDS])
        || !range_within(op.reply_attachment_count, [0, MAX_HANDLE_ATTACHMENTS])
    {
        return Err(Error::Shape);
    }
    if op.semantics == Semantics::Send
        && (op.call_kind != InvocationCallKind::Own
            || op.reply_inline != [0; 2]
            || op.reply_attachment_count != [0; 2])
    {
        return Err(Error::Shape);
    }
    let mut buffers = 0;
    for (reply, attachments, count) in [
        (false, &op.request_attachments, op.request_attachment_count),
        (true, &op.reply_attachments, op.reply_attachment_count[1]),
    ] {
        for (index, attachment) in attachments.iter().enumerate() {
            if index >= count as usize {
                if *attachment != Attachment::EMPTY {
                    return Err(Error::Attachment);
                }
            } else {
                if !attachment.transfer_modes.is_well_formed()
                    || ((reply || op.semantics == Semantics::Send)
                        && attachment.transfer_modes.contains(TransferMode::Borrow))
                {
                    return Err(Error::Attachment);
                }
                if !reply && attachment.kind == HandleType::Buffer {
                    buffers += 1;
                    // Match the existing NoBulk ControlSnapshot policy. Runtime Buffer
                    // ownership still rejects a mapped bulk window under this disposition.
                    if op.bulk_terminal == BulkTerminalDisposition::NoBulk
                        && (count != 1
                            || attachment.maximum_rights != crate::kernel_abi::BUFFER_RIGHT_READ
                            || attachment.maximum_operation_budget != 0
                            || attachment.maximum_delegation_depth != 0)
                    { return Err(Error::Attachment); }
                    let expected = if op.bulk_terminal == BulkTerminalDisposition::ConsumeOnAnyTerminal {
                        InvocationTransferModeSet::MOVE
                    } else { InvocationTransferModeSet::BORROW };
                    if attachment.transfer_modes != expected
                        || (op.bulk_terminal == BulkTerminalDisposition::ConsumeOnAnyTerminal
                            && (count != 1 || attachment.maximum_rights != crate::kernel_abi::BUFFER_RIGHT_READ | crate::kernel_abi::BUFFER_RIGHT_WRITE
                                || attachment.maximum_operation_budget != 1 || attachment.maximum_delegation_depth != 0))
                    { return Err(Error::Attachment); }
                }
            }
        }
    }
    if (op.bulk_terminal == BulkTerminalDisposition::NoBulk && buffers > 1)
        || (op.bulk_terminal != BulkTerminalDisposition::NoBulk && buffers != 1)
    {
        return Err(Error::Shape);
    }
    Ok(())
}

fn validate_protocol(
    op: &OperationContract,
    fields: &[&str; PROTOCOL_FIELDS],
) -> Result<(), Error> {
    for field in fields {
        let bytes = field.as_bytes();
        if field.trim().is_empty()
            || bytes.len() > MAX_FIELD_BYTES
            || !bytes.ends_with(b"\n")
            || bytes.starts_with(b"\n")
            || bytes.ends_with(b"\n\n")
            || field.contains('\u{feff}')
            || bytes.iter().any(|b| (*b < 32 && *b != b'\n') || *b == 127)
            || field.lines().any(|line| line.ends_with(' '))
        {
            return Err(Error::Protocol);
        }
    }
    if op.semantics == Semantics::StreamControl
        && fields[ProtocolField::Stream as usize] == "none\n"
    {
        return Err(Error::Protocol);
    }
    if op.semantics == Semantics::Send && fields[ProtocolField::Reply as usize] != "none\n" {
        return Err(Error::Protocol);
    }
    Ok(())
}
fn read_protocol<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
) -> Result<[&'a str; PROTOCOL_FIELDS], Error> {
    let mut fields = [""; PROTOCOL_FIELDS];
    for field in &mut fields {
        let prefix = bytes
            .get(*cursor..)
            .and_then(|rest| rest.get(..4))
            .ok_or(Error::Framing)?;
        let len = u32_at(prefix, 0) as usize;
        if len == 0 || len > MAX_FIELD_BYTES {
            return Err(Error::Protocol);
        }
        *cursor += 4;
        let raw = bytes
            .get(*cursor..)
            .and_then(|rest| rest.get(..len))
            .ok_or(Error::Framing)?;
        *field = core::str::from_utf8(raw).map_err(|_| Error::Protocol)?;
        *cursor += len;
    }
    Ok(fields)
}
fn decode_operation(bytes: &[u8]) -> Result<OperationContract, Error> {
    if bytes[7] != 0 || bytes[17..24].iter().any(|b| *b != 0) {
        return Err(Error::Reserved);
    }
    let semantics = match bytes[4] {
        1 => Semantics::Invoke,
        2 => Semantics::Send,
        3 => Semantics::StreamControl,
        _ => return Err(Error::Operation),
    };
    let call_kind = match bytes[5] {
        0 => InvocationCallKind::Own,
        1 => InvocationCallKind::Delegated,
        _ => return Err(Error::Operation),
    };
    let bulk_terminal = match bytes[6] {
        0 => BulkTerminalDisposition::NoBulk,
        1 => BulkTerminalDisposition::ReturnOnAnyTerminal,
        2 => BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
        3 => BulkTerminalDisposition::ConsumeOnAnyTerminal,
        _ => return Err(Error::Operation),
    };
    let mut op = OperationContract {
        operation: OperationId(u32_at(bytes, 0)),
        semantics,
        call_kind,
        bulk_terminal,
        request_inline: [bytes[8], bytes[9]],
        request_descriptor: [bytes[10], bytes[11]],
        request_attachment_count: bytes[12],
        reply_inline: [bytes[13], bytes[14]],
        reply_attachment_count: [bytes[15], bytes[16]],
        request_attachments: [Attachment::EMPTY; 8],
        reply_attachments: [Attachment::EMPTY; 8],
    };
    for (start, count, attachments) in [
        (24, op.request_attachment_count, &mut op.request_attachments),
        (216, op.reply_attachment_count[1], &mut op.reply_attachments),
    ] {
        if count > 8 {
            return Err(Error::Shape);
        }
        for (index, attachment) in attachments.iter_mut().enumerate() {
            let offset = start + index * 24;
            let raw = &bytes[offset..offset + 24];
            if index >= count as usize {
                if raw.iter().any(|b| *b != 0) {
                    return Err(Error::Reserved);
                }
            } else {
                if raw[3] != 0 || raw[21..24].iter().any(|b| *b != 0) {
                    return Err(Error::Reserved);
                }
                *attachment = Attachment::new(
                    HandleType::from_tag(u16_at(raw, 0)).ok_or(Error::Attachment)?,
                    InvocationTransferModeSet::from_bits(raw[2]).ok_or(Error::Attachment)?,
                    u64_at(raw, 4),
                    u64_at(raw, 12),
                    raw[20],
                );
            }
        }
    }
    Ok(op)
}
fn encode_operation(op: &OperationContract, out: &mut [u8]) {
    put32(out, 0, op.operation.0);
    out[4] = op.semantics as u8;
    out[5] = op.call_kind as u8;
    out[6] = op.bulk_terminal as u8;
    out[8..10].copy_from_slice(&op.request_inline);
    out[10..12].copy_from_slice(&op.request_descriptor);
    out[12] = op.request_attachment_count;
    out[13..15].copy_from_slice(&op.reply_inline);
    out[15..17].copy_from_slice(&op.reply_attachment_count);
    for (start, count, attachments) in [
        (24, op.request_attachment_count, &op.request_attachments),
        (216, op.reply_attachment_count[1], &op.reply_attachments),
    ] {
        for (index, attachment) in attachments[..count as usize].iter().enumerate() {
            let offset = start + index * 24;
            put16(out, offset, attachment.kind as u16);
            out[offset + 2] = attachment.transfer_modes.bits();
            put64(out, offset + 4, attachment.maximum_rights);
            put64(out, offset + 12, attachment.maximum_operation_budget);
            out[offset + 20] = attachment.maximum_delegation_depth;
        }
    }
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::invocation_policy::{InvocationBudgetProfile, InvocationPolicyDecisionProfile};
    const GOLDEN: &[u8] = include_bytes!("../tests/fixtures/interface-contract-v1.bin");
    const PROTOCOL: [&str; 10] = [
        "word0: unsigned 64-bit echo value.\n",
        "Success returns word0 unchanged and word1 zero; no attachments.\n",
        "0=Success; 1=InvalidRequest returns two zero words.\n",
        "One operation unit denotes one echo request; deployment chooses the budget.\n",
        "The caller supplies an effective deadline; no effect after terminal.\n",
        "Cancel may suppress delivery; this operation has no external effects.\n",
        "Idempotent; retry uses a new invocation and echoes its own value.\n",
        "none\n",
        "Endpoint Start for operation 7; this declaration grants no rights.\n",
        "Generic IPC terminal metadata only; never record payload values.\n",
    ];
    fn echo() -> OperationContract {
        OperationContract {
            operation: OperationId(7),
            semantics: Semantics::Invoke,
            call_kind: InvocationCallKind::Own,
            bulk_terminal: BulkTerminalDisposition::NoBulk,
            request_inline: [1, 1],
            request_descriptor: [0, 0],
            request_attachment_count: 0,
            reply_inline: [2, 2],
            reply_attachment_count: [0, 0],
            request_attachments: [Attachment::EMPTY; 8],
            reply_attachments: [Attachment::EMPTY; 8],
        }
    }
    fn policy(op: OperationContract) -> InvocationPolicyRuleProfile {
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: op.operation,
            mode: op.semantics.kernel_mode(),
            call_kind: op.call_kind,
            minimum_inline_words: op.request_inline[0],
            maximum_inline_words: op.request_inline[1],
            minimum_descriptor_words: op.request_descriptor[0],
            maximum_descriptor_words: op.request_descriptor[1],
            attachment_count: op.request_attachment_count,
            attachments: op.request_attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: 100,
                reservation: InvocationBudgetProfile::new(1, 1, 0, 0),
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: InvocationBudgetProfile::new(1, 1, 0, 0),
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: op.bulk_terminal,
            },
        }
    }
    #[test]
    fn independent_golden_has_exact_structure_protocol_and_prefix() {
        assert_eq!(u32::from_le_bytes(GOLDEN[36..40].try_into().unwrap()), 25);
        assert_eq!(KERNEL_ABI_REVISION, 25);
        let mut old_revision = std::vec::Vec::from(GOLDEN);
        old_revision[36..40].copy_from_slice(&18u32.to_le_bytes());
        assert!(InterfaceContract::parse(&old_revision).is_err());
        let mut previous_revision = std::vec::Vec::from(GOLDEN);
        previous_revision[36..40].copy_from_slice(&19u32.to_le_bytes());
        assert!(InterfaceContract::parse(&previous_revision).is_err());
        let mut native20 = std::vec::Vec::from(GOLDEN);
        native20[36..40].copy_from_slice(&20u32.to_le_bytes());
        assert!(matches!(InterfaceContract::parse(&native20), Err(Error::Framing)));
        let mut native21 = std::vec::Vec::from(GOLDEN);
        native21[36..40].copy_from_slice(&21u32.to_le_bytes());
        assert!(matches!(
            InterfaceContract::parse(&native21),
            Err(Error::Framing)
        ));
        let mut native22 = std::vec::Vec::from(GOLDEN);
        native22[36..40].copy_from_slice(&22u32.to_le_bytes());
        assert!(matches!(
            InterfaceContract::parse(&native22),
            Err(Error::Framing)
        ));
        let mut native23 = std::vec::Vec::from(GOLDEN);
        native23[36..40].copy_from_slice(&23u32.to_le_bytes());
        assert!(matches!(InterfaceContract::parse(&native23), Err(Error::Framing)));
        let mut native24 = std::vec::Vec::from(GOLDEN);
        native24[36..40].copy_from_slice(&24u32.to_le_bytes());
        assert!(matches!(InterfaceContract::parse(&native24), Err(Error::Framing)));
        let contract = InterfaceContract::parse(GOLDEN).unwrap();
        assert_eq!(contract.interface_id(), [0x0102_0304_0506_0708, 9]);
        assert_eq!(contract.revision(), 3);
        assert_eq!(contract.operation_count(), 1);
        assert_eq!(contract.operation(0), Some(echo()));
        assert_eq!(contract.protocol(0), Some(PROTOCOL));
        assert_eq!(contract.as_bytes(), GOLDEN);
        assert!(contract.operation(usize::MAX).is_none());
        assert!(contract.protocol(usize::MAX).is_none());
        let mut output = [0xa5; 2048];
        let length = encode(
            contract.interface_id(),
            3,
            &[(echo(), PROTOCOL)],
            &mut output,
        )
        .unwrap();
        assert_eq!(&output[..length], GOLDEN);
        assert!(output[length..].iter().all(|b| *b == 0xa5));
        let mut unaligned = [0; 2048];
        unaligned[1..1 + GOLDEN.len()].copy_from_slice(GOLDEN);
        assert_eq!(
            InterfaceContract::parse(&unaligned[1..1 + GOLDEN.len()])
                .unwrap()
                .protocol(0),
            Some(PROTOCOL)
        );
    }
    #[test]
    fn every_truncation_and_wire_error_fails_closed() {
        for len in 0..GOLDEN.len() {
            assert!(
                InterfaceContract::parse(&GOLDEN[..len]).is_err(),
                "length {len}"
            );
        }
        let mut buffer = [0; 2048];
        buffer[..GOLDEN.len()].copy_from_slice(GOLDEN);
        assert!(InterfaceContract::parse(&buffer[..GOLDEN.len() + 1]).is_err());
        let mutations: &[(usize, &[u8])] = &[
            (0, b"X"),
            (8, &[2]),
            (10, &[63]),
            (12, &[0; 4]),
            (16, &[0; 16]),
            (32, &[0; 4]),
            (36, &[0; 4]),
            (40, &[0; 2]),
            (40, &[17]),
            (42, &[0; 2]),
            (44, &[255; 4]),
            (48, &[1]),
            (63, &[1]),
            (64, &[0; 4]),
            (64, &[0, 255, 255, 255]),
            (68, &[0]),
            (68, &[4]),
            (69, &[2]),
            (70, &[3]),
            (71, &[1]),
            (72, &[2, 1]),
            (74, &[0, 17]),
            (76, &[9]),
            (77, &[2, 1]),
            (79, &[2, 1]),
            (81, &[1]),
            (88, &[1]),
            (280, &[1]),
            (472, &[0; 4]),
            (472, &[255; 4]),
            (476, &[255]),
        ];
        for (offset, replacement) in mutations {
            buffer[..GOLDEN.len()].copy_from_slice(GOLDEN);
            buffer[*offset..*offset + replacement.len()].copy_from_slice(replacement);
            assert!(
                InterfaceContract::parse(&buffer[..GOLDEN.len()]).is_err(),
                "offset {offset}"
            );
        }
    }
    #[test]
    fn protocol_sections_and_output_failure_are_atomic() {
        for text in [
            "",
            "missing newline",
            "\nleading\n",
            "trailing \n",
            "CR\r\n",
            "NUL\0\n",
            "tab\t\n",
            "\u{feff}BOM\n",
            "two\n\n",
        ] {
            let mut protocol = PROTOCOL;
            protocol[0] = text;
            let mut output = [0xa5; 2048];
            assert_eq!(
                encode([1, 0], 1, &[(echo(), protocol)], &mut output),
                Err(Error::Protocol)
            );
            assert_eq!(output, [0xa5; 2048]);
        }
        for len in 0..GOLDEN.len() {
            let mut output = [0xa5; 2048];
            assert_eq!(
                encode([1, 0], 1, &[(echo(), PROTOCOL)], &mut output[..len]),
                Err(Error::OutputTooSmall)
            );
            assert_eq!(output, [0xa5; 2048]);
        }
        let mut second = echo();
        second.operation = OperationId(8);
        second.reply_inline = [2, 1];
        let mut output = [0xa5; 2048];
        assert!(encode(
            [1, 0],
            1,
            &[(echo(), PROTOCOL), (second, PROTOCOL)],
            &mut output
        )
        .is_err());
        assert_eq!(output, [0xa5; 2048]);
    }
    #[test]
    fn operation_limit_and_dispatch_keys_are_canonical() {
        let mut items = [(echo(), PROTOCOL); MAX_OPERATIONS];
        for (index, item) in items.iter_mut().enumerate() {
            item.0.operation = OperationId(index as u32 + 1);
        }
        let mut output = [0; MAX_BYTES];
        let len = encode([0, 1], 1, &items, &mut output).unwrap();
        let table = InterfaceContract::parse(&output[..len]).unwrap();
        assert_eq!(table.operation_count(), 16);
        assert_eq!(table.protocol(15), Some(PROTOCOL));
        assert_eq!(encode([1, 0], 1, &[], &mut output), Err(Error::TooLarge));
        assert_eq!(
            encode([1, 0], 1, &[(echo(), PROTOCOL); 17], &mut output),
            Err(Error::TooLarge)
        );
        assert_eq!(
            encode([1, 0], 1, &[(echo(), PROTOCOL); 2], &mut output),
            Err(Error::Order)
        );
        let mut stream = echo();
        stream.semantics = Semantics::StreamControl;
        let mut protocol = PROTOCOL;
        protocol[7] = "Control opens a credit-bounded stream; each credit admits one item.\n";
        assert_eq!(
            encode(
                [1, 0],
                1,
                &[(echo(), PROTOCOL), (stream, protocol)],
                &mut output
            ),
            Err(Error::Order)
        );
        let len = encode([1, 0], 1, &[(stream, protocol)], &mut output).unwrap();
        assert_eq!(
            InterfaceContract::parse(&output[..len])
                .unwrap()
                .operation(0),
            Some(stream)
        );
    }
    #[test]
    fn send_reply_and_bulk_custody_constraints_are_explicit() {
        let mut send = echo();
        send.semantics = Semantics::Send;
        send.reply_inline = [0, 0];
        let mut protocol = PROTOCOL;
        protocol[1] = "none\n";
        let mut output = [0; 2048];
        let len = encode([1, 0], 1, &[(send, protocol)], &mut output).unwrap();
        assert_eq!(
            InterfaceContract::parse(&output[..len])
                .unwrap()
                .operation(0),
            Some(send)
        );
        send.call_kind = InvocationCallKind::Delegated;
        assert!(encode([1, 0], 1, &[(send, protocol)], &mut output).is_err());
        let mut bulk = echo();
        bulk.request_attachment_count = 1;
        bulk.request_attachments[0] = Attachment::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            0,
            0,
        );
        assert!(encode([1, 0], 1, &[(bulk, PROTOCOL)], &mut output).is_err());
        let mut control = bulk;
        control.request_attachments[0].maximum_rights = crate::kernel_abi::BUFFER_RIGHT_READ;
        let len=encode([1,0],1,&[(control,PROTOCOL)],&mut output).unwrap();
        assert_eq!(InterfaceContract::parse(&output[..len]).unwrap().operation(0),Some(control));
        control.request_attachments[0].maximum_operation_budget=1;
        assert!(encode([1,0],1,&[(control,PROTOCOL)],&mut output).is_err());
        bulk.bulk_terminal = BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke;
        let len = encode([1, 0], 1, &[(bulk, PROTOCOL)], &mut output).unwrap();
        assert_eq!(
            InterfaceContract::parse(&output[..len])
                .unwrap()
                .operation(0),
            Some(bulk)
        );
        bulk.request_attachment_count = 2;
        bulk.request_attachments[1] = bulk.request_attachments[0];
        assert!(encode([1, 0], 1, &[(bulk, PROTOCOL)], &mut output).is_err());
        let mut reply = echo();
        reply.reply_attachment_count = [0, 1];
        reply.reply_attachments[0] = Attachment::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::BORROW,
            1,
            1,
            1,
        );
        assert!(encode([1, 0], 1, &[(reply, PROTOCOL)], &mut output).is_err());
        reply.reply_attachments[0].transfer_modes = InvocationTransferModeSet::DELEGATE;
        let len = encode([1, 0], 1, &[(reply, PROTOCOL)], &mut output).unwrap();
        assert_eq!(
            InterfaceContract::parse(&output[..len])
                .unwrap()
                .operation(0),
            Some(reply)
        );
    }
    #[test]
    fn request_policy_check_allows_budget_changes_but_not_structural_widening() {
        let contract = InterfaceContract::parse(GOLDEN).unwrap();
        let op = contract.operation(0).unwrap();
        let small = policy(op);
        let mut large = small;
        large.decision.maximum_call_ticks = 200;
        large.decision.operation_units = 2;
        large.decision.reservation = InvocationBudgetProfile::new(2, 2, 2, 2);
        large.decision.per_origin_outstanding_limit = 4;
        large.decision.per_origin_budget_limit = InvocationBudgetProfile::new(8, 8, 8, 8);
        assert!(op.allows_request_policy(&small));
        assert!(op.allows_request_policy(&large));
        assert_ne!(
            crate::invocation_policy::encode_invocation_policy_rule(small),
            crate::invocation_policy::encode_invocation_policy_rule(large)
        );
        large.maximum_inline_words = 2;
        assert!(!op.allows_request_policy(&large));
        let mut bulk = echo();
        bulk.request_attachment_count = 1;
        bulk.bulk_terminal = BulkTerminalDisposition::ReturnOnAnyTerminal;
        bulk.request_attachments[0] = Attachment::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            3,
            10,
            2,
        );
        let mut rule = policy(bulk);
        rule.attachments[0].maximum_rights = 1;
        assert!(bulk.allows_request_policy(&rule));
        rule.attachments[0].maximum_rights = 7;
        assert!(!bulk.allows_request_policy(&rule));
        rule = policy(bulk);
        rule.decision.bulk_terminal_disposition =
            BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke;
        assert!(!bulk.allows_request_policy(&rule));
    }
    #[test]
    fn field_and_aggregate_protocol_limits_are_exact() {
        let mut text4096 = [b'a'; 4096];
        text4096[4095] = b'\n';
        let mut text4097 = [b'a'; 4097];
        text4097[4096] = b'\n';
        let mut protocol = PROTOCOL;
        protocol[0] = core::str::from_utf8(&text4096).unwrap();
        let mut output = [0xa5; MAX_BYTES];
        let len = encode([1, 0], 1, &[(echo(), protocol)], &mut output).unwrap();
        assert_eq!(
            InterfaceContract::parse(&output[..len])
                .unwrap()
                .protocol(0)
                .unwrap()[0]
                .len(),
            4096
        );
        protocol[0] = core::str::from_utf8(&text4097).unwrap();
        output.fill(0xa5);
        assert_eq!(
            encode([1, 0], 1, &[(echo(), protocol)], &mut output),
            Err(Error::Protocol)
        );
        assert!(output.iter().all(|b| *b == 0xa5));
        let mut text405 = [b'a'; 405];
        text405[404] = b'\n';
        let mut text406 = [b'a'; 406];
        text406[405] = b'\n';
        let small = core::str::from_utf8(&text405).unwrap();
        let large = core::str::from_utf8(&text406).unwrap();
        let mut items = [(echo(), [small; PROTOCOL_FIELDS]); MAX_OPERATIONS];
        for (index, (op, fields)) in items.iter_mut().enumerate() {
            op.operation = OperationId(index as u32 + 1);
            for (field, value) in fields.iter_mut().enumerate() {
                if index * PROTOCOL_FIELDS + field < 96 {
                    *value = large;
                }
            }
        }
        assert_eq!(encode([1, 0], 1, &items, &mut output), Ok(MAX_BYTES));
        assert_eq!(
            InterfaceContract::parse(&output).unwrap().operation_count(),
            16
        );
        items[15].1[9] = large;
        output.fill(0xa5);
        assert_eq!(encode([1, 0], 1, &items, &mut output), Err(Error::TooLarge));
        assert!(output.iter().all(|b| *b == 0xa5));
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn digest_binds_every_self_byte_and_service_requirement() {
        let contract = InterfaceContract::parse(GOLDEN).unwrap();
        let mut independent = blake3::Hasher::new();
        independent.update(b"ScriptOS Interface Contract v1\0");
        independent.update(&(GOLDEN.len() as u64).to_le_bytes());
        independent.update(GOLDEN);
        assert_eq!(contract.digest(), *independent.finalize().as_bytes());
        let mut bytes = [0; 2048];
        bytes[..GOLDEN.len()].copy_from_slice(GOLDEN);
        for (offset, value) in [(16, 9), (32, 4), (64, 8), (476, b'W')] {
            bytes[..GOLDEN.len()].copy_from_slice(GOLDEN);
            bytes[offset] = value;
            assert_ne!(
                InterfaceContract::parse(&bytes[..GOLDEN.len()])
                    .unwrap()
                    .digest(),
                contract.digest()
            );
        }
        let requirement = crate::package_service_requirements::ServiceRequirement {
            interface_id: contract.interface_id(),
            interface_revision: contract.revision(),
            contract_digest: contract.digest(),
        };
        let mut table = [0; 80];
        crate::package_service_requirements::encode(&[requirement], &mut table).unwrap();
        assert_eq!(
            crate::package_service_requirements::PackageServiceRequirements::parse(&table)
                .unwrap()
                .get(0),
            Some(requirement)
        );
    }
}
