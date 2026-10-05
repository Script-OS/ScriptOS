//! Authority-free canonical encoding for one terminal invocation audit fact.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleType, InvokeMode, KernelStatus, ReceivedCallerIdentity,
    MAX_HANDLE_ATTACHMENTS,
};

pub const INVOCATION_AUDIT_RECORD_BYTES: usize = 656;
pub const INVOCATION_AUDIT_RECORD_REVISION: u32 = 2;
pub const INVOCATION_AUDIT_RECORD_KIND_TERMINAL: u32 = 1;

/// The canonical, payload-free facts for one terminal invocation audit event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAuditRecord {
    pub event_clock_epoch: u32,
    pub event_sequence: u64,
    pub call_slot: u32,
    pub call_generation: u32,
    pub origin: ReceivedCallerIdentity,
    pub current_sender: ReceivedCallerIdentity,
    pub caller_table_digest: [u8; 32],
    pub invocation_grant_digest: [u8; 32],
    pub delegation_depth: u8,
    pub delegation_limit: u8,
    pub parent_call: Option<(u32, u32)>,
    pub delegation_chain_digest: [u8; 32],
    pub charge_owner: ReceivedCallerIdentity,
    pub reservation_cpu_ticks: u64,
    pub reservation_resident_pages: u64,
    pub reservation_io_bytes: u64,
    pub reservation_io_queue_entries: u64,
    pub audit_trace_clock_epoch: u32,
    pub audit_trace_sequence: u64,
    pub context_deadline: AbsoluteDeadline,
    pub revocation_authority: u64,
    pub revocation_epoch: u64,
    pub provider: ReceivedCallerIdentity,
    pub endpoint_kind: HandleType,
    pub endpoint_slot: u32,
    pub endpoint_generation: u32,
    pub endpoint_epoch: u64,
    pub provider_package_instance_id: [u64; 2],
    pub provider_workspace_id: [u64; 2],
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_id: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
    pub policy_set_digest: [u8; 32],
    pub operation_units: u64,
    pub mode: InvokeMode,
    pub request_attachment_count: u8,
    pub result_attachment_count: u8,
    pub received_at: Option<AbsoluteDeadline>,
    pub dispatched_at: AbsoluteDeadline,
    pub terminal_at: AbsoluteDeadline,
    pub transport: KernelStatus,
    pub provider_status: u32,
}

impl InvocationAuditRecord {
    pub fn validate(&self) -> Result<(), KernelStatus> {
        if self.event_sequence == 0
            || self.call_generation == 0
            || !self.origin.is_well_formed()
            || !self.current_sender.is_well_formed()
            || !self.charge_owner.is_well_formed()
            || !self.provider.is_well_formed()
            || self.delegation_depth > self.delegation_limit
            || self.audit_trace_sequence == 0
            || !self.context_deadline.is_well_formed()
            || self.endpoint_kind != HandleType::Endpoint
            || self.endpoint_generation == 0
            || self.endpoint_epoch == 0
            || self.provider_package_instance_id != [self.provider.package_instance_id, 0]
            || self.provider_workspace_id != [self.provider.workspace_id, 0]
            || self.interface_id == [0; 2]
            || self.interface_revision == 0
            || self.operation_set_id == 0
            || self.invocation_policy_id == 0
            || self.operation_units == 0
            || !matches!(self.mode, InvokeMode::Start | InvokeMode::Send)
            || self.request_attachment_count > MAX_HANDLE_ATTACHMENTS
            || self.result_attachment_count > MAX_HANDLE_ATTACHMENTS
            || !self.dispatched_at.is_well_formed()
            || !self.terminal_at.is_well_formed()
            || self
                .received_at
                .is_some_and(|deadline| !deadline.is_well_formed())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }

        match self.parent_call {
            None if self.delegation_depth == 0 => {}
            Some((_, generation)) if self.delegation_depth != 0 && generation != 0 => {}
            _ => return Err(KernelStatus::InvalidDescriptor),
        }
        Ok(())
    }

    /// Encode only after complete validation, leaving `output` untouched on failure.
    pub fn encode_into(
        &self,
        output: &mut [u8; INVOCATION_AUDIT_RECORD_BYTES],
    ) -> Result<(), KernelStatus> {
        self.validate()?;
        output.fill(0);
        let bytes = output;
        put_u32(bytes, 0, INVOCATION_AUDIT_RECORD_REVISION);
        put_u32(bytes, 4, INVOCATION_AUDIT_RECORD_BYTES as u32);
        put_u32(bytes, 8, INVOCATION_AUDIT_RECORD_KIND_TERMINAL);
        put_u32(bytes, 16, self.event_clock_epoch);
        put_u64(bytes, 24, self.event_sequence);
        put_u32(bytes, 32, self.call_slot);
        put_u32(bytes, 36, self.call_generation);
        put_identity(bytes, 40, self.origin);
        put_identity(bytes, 96, self.current_sender);
        bytes[152..184].copy_from_slice(&self.caller_table_digest);
        bytes[184..216].copy_from_slice(&self.invocation_grant_digest);
        bytes[216] = self.delegation_depth;
        bytes[217] = self.delegation_limit;
        if let Some((slot, generation)) = self.parent_call {
            bytes[218] = 1;
            put_u32(bytes, 224, slot);
            put_u32(bytes, 228, generation);
        }
        bytes[232..264].copy_from_slice(&self.delegation_chain_digest);
        put_identity(bytes, 264, self.charge_owner);
        put_u64(bytes, 320, self.reservation_cpu_ticks);
        put_u64(bytes, 328, self.reservation_resident_pages);
        put_u64(bytes, 336, self.reservation_io_bytes);
        put_u64(bytes, 344, self.reservation_io_queue_entries);
        put_u32(bytes, 352, self.audit_trace_clock_epoch);
        put_u64(bytes, 360, self.audit_trace_sequence);
        put_deadline(bytes, 368, self.context_deadline);
        put_u64(bytes, 384, self.revocation_authority);
        put_u64(bytes, 392, self.revocation_epoch);
        put_identity(bytes, 400, self.provider);
        put_u16(bytes, 456, self.endpoint_kind as u16);
        put_u32(bytes, 460, self.endpoint_slot);
        put_u32(bytes, 464, self.endpoint_generation);
        put_u64(bytes, 472, self.endpoint_epoch);
        put_pair(bytes, 480, self.provider_package_instance_id);
        put_pair(bytes, 496, self.provider_workspace_id);
        put_pair(bytes, 512, self.interface_id);
        put_u32(bytes, 528, self.interface_revision);
        put_u32(bytes, 532, self.operation_id);
        put_u64(bytes, 536, self.operation_set_id);
        put_u64(bytes, 544, self.invocation_policy_id);
        bytes[552..584].copy_from_slice(&self.policy_set_digest);
        put_u64(bytes, 584, self.operation_units);
        bytes[592] = self.mode as u8;
        bytes[593] = self.request_attachment_count;
        bytes[594] = self.result_attachment_count;
        if let Some(received_at) = self.received_at {
            bytes[595] = 1;
            put_deadline(bytes, 616, received_at);
        }
        put_deadline(bytes, 600, self.dispatched_at);
        put_deadline(bytes, 632, self.terminal_at);
        put_u32(bytes, 648, self.transport as u32);
        put_u32(bytes, 652, self.provider_status);
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        if bytes.len() != INVOCATION_AUDIT_RECORD_BYTES
            || u32_at(bytes, 0) != INVOCATION_AUDIT_RECORD_REVISION
            || u32_at(bytes, 4) != INVOCATION_AUDIT_RECORD_BYTES as u32
            || u32_at(bytes, 8) != INVOCATION_AUDIT_RECORD_KIND_TERMINAL
            || !zero(bytes, 12, 16)
            || !zero(bytes, 20, 24)
            || !zero(bytes, 219, 224)
            || !zero(bytes, 356, 360)
            || !zero(bytes, 458, 460)
            || !zero(bytes, 468, 472)
            || !zero(bytes, 596, 600)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let parent_call = match bytes[218] {
            0 if zero(bytes, 224, 232) => None,
            1 => Some((u32_at(bytes, 224), u32_at(bytes, 228))),
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let received_at = match bytes[595] {
            0 if zero(bytes, 616, 632) => None,
            1 => Some(deadline_at(bytes, 616)?),
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let endpoint_kind =
            HandleType::from_tag(u16_at(bytes, 456)).ok_or(KernelStatus::InvalidDescriptor)?;
        let mode = InvokeMode::from_raw(bytes[592]).ok_or(KernelStatus::InvalidDescriptor)?;
        let transport = KernelStatus::from_raw(u32_at(bytes, 648) as u64)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let record = Self {
            event_clock_epoch: u32_at(bytes, 16),
            event_sequence: u64_at(bytes, 24),
            call_slot: u32_at(bytes, 32),
            call_generation: u32_at(bytes, 36),
            origin: identity_at(bytes, 40)?,
            current_sender: identity_at(bytes, 96)?,
            caller_table_digest: array_at(bytes, 152),
            invocation_grant_digest: array_at(bytes, 184),
            delegation_depth: bytes[216],
            delegation_limit: bytes[217],
            parent_call,
            delegation_chain_digest: array_at(bytes, 232),
            charge_owner: identity_at(bytes, 264)?,
            reservation_cpu_ticks: u64_at(bytes, 320),
            reservation_resident_pages: u64_at(bytes, 328),
            reservation_io_bytes: u64_at(bytes, 336),
            reservation_io_queue_entries: u64_at(bytes, 344),
            audit_trace_clock_epoch: u32_at(bytes, 352),
            audit_trace_sequence: u64_at(bytes, 360),
            context_deadline: deadline_at(bytes, 368)?,
            revocation_authority: u64_at(bytes, 384),
            revocation_epoch: u64_at(bytes, 392),
            provider: identity_at(bytes, 400)?,
            endpoint_kind,
            endpoint_slot: u32_at(bytes, 460),
            endpoint_generation: u32_at(bytes, 464),
            endpoint_epoch: u64_at(bytes, 472),
            provider_package_instance_id: pair_at(bytes, 480),
            provider_workspace_id: pair_at(bytes, 496),
            interface_id: pair_at(bytes, 512),
            interface_revision: u32_at(bytes, 528),
            operation_id: u32_at(bytes, 532),
            operation_set_id: u64_at(bytes, 536),
            invocation_policy_id: u64_at(bytes, 544),
            policy_set_digest: array_at(bytes, 552),
            operation_units: u64_at(bytes, 584),
            mode,
            request_attachment_count: bytes[593],
            result_attachment_count: bytes[594],
            received_at,
            dispatched_at: deadline_at(bytes, 600)?,
            terminal_at: deadline_at(bytes, 632)?,
            transport,
            provider_status: u32_at(bytes, 652),
        };
        record.validate()?;
        Ok(record)
    }
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_pair(bytes: &mut [u8], offset: usize, value: [u64; 2]) {
    put_u64(bytes, offset, value[0]);
    put_u64(bytes, offset + 8, value[1]);
}

fn put_identity(bytes: &mut [u8], offset: usize, identity: ReceivedCallerIdentity) {
    bytes[offset..offset + ReceivedCallerIdentity::BYTE_LEN]
        .copy_from_slice(&identity.to_le_bytes());
}

fn put_deadline(bytes: &mut [u8], offset: usize, deadline: AbsoluteDeadline) {
    put_u64(bytes, offset, deadline.ticks);
    put_u32(bytes, offset + 8, deadline.clock_epoch);
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn pair_at(bytes: &[u8], offset: usize) -> [u64; 2] {
    [u64_at(bytes, offset), u64_at(bytes, offset + 8)]
}

fn array_at(bytes: &[u8], offset: usize) -> [u8; 32] {
    bytes[offset..offset + 32].try_into().unwrap()
}

fn zero(bytes: &[u8], start: usize, end: usize) -> bool {
    bytes[start..end].iter().all(|byte| *byte == 0)
}

fn identity_at(bytes: &[u8], offset: usize) -> Result<ReceivedCallerIdentity, KernelStatus> {
    ReceivedCallerIdentity::from_le_bytes(
        bytes[offset..offset + ReceivedCallerIdentity::BYTE_LEN]
            .try_into()
            .unwrap(),
    )
    .ok_or(KernelStatus::InvalidDescriptor)
}

fn deadline_at(bytes: &[u8], offset: usize) -> Result<AbsoluteDeadline, KernelStatus> {
    let deadline = AbsoluteDeadline {
        ticks: u64_at(bytes, offset),
        clock_epoch: u32_at(bytes, offset + 8),
        reserved: u32_at(bytes, offset + 12),
    };
    deadline
        .is_well_formed()
        .then_some(deadline)
        .ok_or(KernelStatus::InvalidDescriptor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};

    fn boot_identity(seed: u64) -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: seed as u32,
            process_generation: seed as u32 + 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: seed as u32 + 2,
            subject_primary: seed + 3,
            subject_role: seed + 4,
            workspace_id: seed + 5,
            package_instance_id: seed + 6,
            issuer_revision: seed + 3,
        }
    }

    fn user_identity(seed: u64) -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: seed as u32,
            process_generation: seed as u32 + 1,
            subject_kind: ReceivedSubjectKind::User,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: seed as u32 + 2,
            subject_primary: seed + 3,
            subject_role: 0,
            workspace_id: seed + 5,
            package_instance_id: seed + 6,
            issuer_revision: seed + 7,
        }
    }

    fn system_identity(seed: u64, assembly: u64, package_instance: u64) -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: seed as u32,
            process_generation: seed as u32 + 1,
            subject_kind: ReceivedSubjectKind::System,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: seed as u32 + 2,
            subject_primary: assembly,
            subject_role: package_instance,
            workspace_id: seed + 5,
            package_instance_id: package_instance,
            issuer_revision: assembly,
        }
    }

    /// Construct the wire image directly so decode tests do not inherit encoder mistakes.
    fn canonical_bytes(delegated: bool, received: bool) -> [u8; INVOCATION_AUDIT_RECORD_BYTES] {
        let origin = boot_identity(10);
        let sender = if delegated { user_identity(20) } else { origin };
        let provider = boot_identity(40);
        let mut bytes = [0u8; INVOCATION_AUDIT_RECORD_BYTES];
        put_u32(&mut bytes, 0, 2);
        put_u32(&mut bytes, 4, 656);
        put_u32(&mut bytes, 8, 1);
        put_u32(&mut bytes, 16, 3);
        bytes[24..32].copy_from_slice(&[8, 7, 6, 5, 4, 3, 2, 1]);
        put_u32(&mut bytes, 32, 7);
        put_u32(&mut bytes, 36, 11);
        put_identity(&mut bytes, 40, origin);
        put_identity(&mut bytes, 96, sender);
        bytes[152..184].fill(0x12);
        bytes[184..216].fill(0x34);
        bytes[216] = u8::from(delegated);
        bytes[217] = 3;
        if delegated {
            bytes[218] = 1;
            put_u32(&mut bytes, 224, 13);
            put_u32(&mut bytes, 228, 17);
        }
        bytes[232..264].fill(0x56);
        put_identity(&mut bytes, 264, origin);
        put_u64(&mut bytes, 320, 19);
        put_u64(&mut bytes, 328, 23);
        put_u64(&mut bytes, 336, 29);
        put_u64(&mut bytes, 344, 31);
        put_u32(&mut bytes, 352, 37);
        put_u64(&mut bytes, 360, 41);
        put_deadline(&mut bytes, 368, AbsoluteDeadline::new(0, 0));
        put_u64(&mut bytes, 384, 43);
        put_u64(&mut bytes, 392, 47);
        put_identity(&mut bytes, 400, provider);
        put_u16(&mut bytes, 456, HandleType::Endpoint as u16);
        put_u32(&mut bytes, 460, 53);
        put_u32(&mut bytes, 464, 59);
        put_u64(&mut bytes, 472, 61);
        put_pair(&mut bytes, 480, [provider.package_instance_id, 0]);
        put_pair(&mut bytes, 496, [provider.workspace_id, 0]);
        put_pair(&mut bytes, 512, [67, 71]);
        put_u32(&mut bytes, 528, 73);
        put_u32(&mut bytes, 532, 0);
        put_u64(&mut bytes, 536, 79);
        put_u64(&mut bytes, 544, 83);
        bytes[552..584].fill(0x78);
        put_u64(&mut bytes, 584, 89);
        bytes[592] = InvokeMode::Start as u8;
        bytes[593] = 2;
        bytes[594] = 1;
        put_deadline(&mut bytes, 600, AbsoluteDeadline::new(0, 97));
        if received {
            bytes[595] = 1;
            put_deadline(&mut bytes, 616, AbsoluteDeadline::new(0, 101));
        }
        put_deadline(&mut bytes, 632, AbsoluteDeadline::new(103, 107));
        put_u32(&mut bytes, 648, KernelStatus::ProviderDead as u32);
        put_u32(&mut bytes, 652, 0xfeed_beef);
        bytes
    }

    // This typed expectation is independent of every wire offset; a symmetric encoder/decoder
    // field swap must not pass just because it round-trips the same bytes.
    fn expected_record(delegated: bool, received: bool) -> InvocationAuditRecord {
        let origin = boot_identity(10);
        let provider = boot_identity(40);
        InvocationAuditRecord {
            event_clock_epoch: 3,
            event_sequence: 0x0102_0304_0506_0708,
            call_slot: 7,
            call_generation: 11,
            origin,
            current_sender: if delegated { user_identity(20) } else { origin },
            caller_table_digest: [0x12; 32],
            invocation_grant_digest: [0x34; 32],
            delegation_depth: u8::from(delegated),
            delegation_limit: 3,
            parent_call: delegated.then_some((13, 17)),
            delegation_chain_digest: [0x56; 32],
            charge_owner: origin,
            reservation_cpu_ticks: 19,
            reservation_resident_pages: 23,
            reservation_io_bytes: 29,
            reservation_io_queue_entries: 31,
            audit_trace_clock_epoch: 37,
            audit_trace_sequence: 41,
            context_deadline: AbsoluteDeadline::new(0, 0),
            revocation_authority: 43,
            revocation_epoch: 47,
            provider,
            endpoint_kind: HandleType::Endpoint,
            endpoint_slot: 53,
            endpoint_generation: 59,
            endpoint_epoch: 61,
            provider_package_instance_id: [46, 0],
            provider_workspace_id: [45, 0],
            interface_id: [67, 71],
            interface_revision: 73,
            operation_id: 0,
            operation_set_id: 79,
            invocation_policy_id: 83,
            policy_set_digest: [0x78; 32],
            operation_units: 89,
            mode: InvokeMode::Start,
            request_attachment_count: 2,
            result_attachment_count: 1,
            received_at: received.then_some(AbsoluteDeadline::new(0, 101)),
            dispatched_at: AbsoluteDeadline::new(0, 97),
            terminal_at: AbsoluteDeadline::new(103, 107),
            transport: KernelStatus::ProviderDead,
            provider_status: 0xfeed_beef,
        }
    }

    #[test]
    fn decodes_independent_root_bytes_without_received_time() {
        let bytes = canonical_bytes(false, false);
        let record = InvocationAuditRecord::decode(&bytes).unwrap();
        assert_eq!(record, expected_record(false, false));
        assert_eq!(record.parent_call, None);
        assert_eq!(record.received_at, None);
        assert_eq!(record.context_deadline, AbsoluteDeadline::new(0, 0));
        assert_eq!(record.operation_id, 0);
        assert_eq!(record.provider_status, 0xfeed_beef);
    }

    #[test]
    fn decodes_independent_delegated_bytes_with_zero_tick_received_time() {
        let bytes = canonical_bytes(true, true);
        let record = InvocationAuditRecord::decode(&bytes).unwrap();
        assert_eq!(record, expected_record(true, true));
        assert_eq!(record.parent_call, Some((13, 17)));
        assert_eq!(record.received_at, Some(AbsoluteDeadline::new(0, 101)));
        assert_eq!(record.current_sender, user_identity(20));
    }

    #[test]
    fn encode_matches_independent_canonical_bytes() {
        let expected = canonical_bytes(true, true);
        let record = expected_record(true, true);
        let mut output = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
        record.encode_into(&mut output).unwrap();
        assert_eq!(output, expected);
    }

    #[test]
    fn system_identity_aliases_are_canonical_at_all_four_audit_positions() {
        let identities = [
            system_identity(10, 0xf123_4567_89ab_cdef, 0xe234_5678_9abc_def1),
            system_identity(20, 0xd345_6789_abcd_ef01, 0xc456_789a_bcde_f012),
            system_identity(30, 0xb567_89ab_cdef_0123, 0xa678_9abc_def0_1234),
            system_identity(40, 0x9876_5432_10fe_dcba, 0x8765_4321_0fed_cba9),
        ];
        let positions = [40, 96, 264, 400];
        let mut expected_bytes = canonical_bytes(false, false);
        for (position, identity) in positions.into_iter().zip(identities) {
            put_identity(&mut expected_bytes, position, identity);
        }
        put_pair(
            &mut expected_bytes,
            480,
            [identities[3].package_instance_id, 0],
        );
        put_pair(&mut expected_bytes, 496, [identities[3].workspace_id, 0]);
        let mut expected = expected_record(false, false);
        expected.origin = identities[0];
        expected.current_sender = identities[1];
        expected.charge_owner = identities[2];
        expected.provider = identities[3];
        expected.provider_package_instance_id = [identities[3].package_instance_id, 0];
        expected.provider_workspace_id = [identities[3].workspace_id, 0];
        let decoded = InvocationAuditRecord::decode(&expected_bytes).unwrap();
        assert_eq!(decoded, expected);
        let mut output = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
        decoded.encode_into(&mut output).unwrap();
        assert_eq!(output, expected_bytes);

        for position in positions {
            for alias_offset in [16usize, 24, 40, 48] {
                let mut malformed = expected_bytes;
                malformed[position + alias_offset] ^= 1;
                assert_eq!(
                    InvocationAuditRecord::decode(&malformed),
                    Err(KernelStatus::InvalidDescriptor),
                    "SYSTEM identity at {position}, alias offset {alias_offset}"
                );
            }
        }

        for index in 0..4 {
            let mut malformed = expected;
            let identity = match index {
                0 => &mut malformed.origin,
                1 => &mut malformed.current_sender,
                2 => &mut malformed.charge_owner,
                _ => &mut malformed.provider,
            };
            identity.subject_primary ^= 1;
            output.fill(0xa5);
            assert_eq!(
                malformed.encode_into(&mut output),
                Err(KernelStatus::InvalidDescriptor),
                "SYSTEM identity index {index}"
            );
            assert_eq!(output, [0xa5; INVOCATION_AUDIT_RECORD_BYTES]);
        }
    }

    #[test]
    fn malformed_tags_identities_and_publication_are_rejected() {
        for (offset, value) in [(592, 3), (648, 255), (456, HandleType::Reply as u8)] {
            let mut bytes = canonical_bytes(false, false);
            bytes[offset] = value;
            assert_eq!(
                InvocationAuditRecord::decode(&bytes),
                Err(KernelStatus::InvalidDescriptor)
            );
        }

        let mut bad_identity = canonical_bytes(false, false);
        bad_identity[48] = 0xff;
        assert_eq!(
            InvocationAuditRecord::decode(&bad_identity),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut bad_publication = canonical_bytes(false, false);
        bad_publication[480] ^= 1;
        assert_eq!(
            InvocationAuditRecord::decode(&bad_publication),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn reserved_presence_residue_and_noncanonical_parent_are_rejected() {
        for offset in [12, 20, 219, 356, 458, 468, 596, 380, 612, 628, 644] {
            let mut bytes = canonical_bytes(false, false);
            bytes[offset] = 1;
            assert_eq!(
                InvocationAuditRecord::decode(&bytes),
                Err(KernelStatus::InvalidDescriptor),
                "reserved offset {offset}"
            );
        }

        let mut received_residue = canonical_bytes(false, false);
        received_residue[616] = 1;
        assert_eq!(
            InvocationAuditRecord::decode(&received_residue),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut absent_parent_residue = canonical_bytes(false, false);
        absent_parent_residue[224] = 1;
        assert_eq!(
            InvocationAuditRecord::decode(&absent_parent_residue),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn decode_rejects_truncation_and_tail() {
        let bytes = canonical_bytes(false, false);
        assert_eq!(
            InvocationAuditRecord::decode(&bytes[..655]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut with_tail = [0u8; 657];
        with_tail[..656].copy_from_slice(&bytes);
        assert_eq!(
            InvocationAuditRecord::decode(&with_tail),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn framing_and_presence_tags_are_strict() {
        for (offset, value) in [(0, 1), (4, 655), (8, 2)] {
            let mut bytes = canonical_bytes(false, false);
            put_u32(&mut bytes, offset, value);
            assert!(InvocationAuditRecord::decode(&bytes).is_err());
        }
        for offset in [218, 595] {
            let mut bytes = canonical_bytes(true, true);
            bytes[offset] = 2;
            assert!(InvocationAuditRecord::decode(&bytes).is_err());
        }
        for len in [0, 15, 39, 647] {
            assert!(InvocationAuditRecord::decode(&canonical_bytes(false, false)[..len]).is_err());
        }
    }

    #[test]
    fn send_preserves_root_chain_and_has_no_received_time() {
        let mut expected = expected_record(false, false);
        expected.mode = InvokeMode::Send;
        expected.result_attachment_count = 0;
        let mut bytes = canonical_bytes(false, false);
        bytes[592] = 2;
        bytes[594] = 0;
        assert_eq!(InvocationAuditRecord::decode(&bytes).unwrap(), expected);
        let mut encoded = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
        expected.encode_into(&mut encoded).unwrap();
        assert_eq!(encoded, bytes);
        assert_eq!(&encoded[232..264], &[0x56; 32]);
    }

    #[test]
    fn zero_revocation_words_are_valid_wire_facts() {
        let mut bytes = canonical_bytes(false, false);
        bytes[384..400].fill(0);
        let record = InvocationAuditRecord::decode(&bytes).unwrap();
        assert_eq!(record.revocation_authority, 0);
        assert_eq!(record.revocation_epoch, 0);
    }

    #[test]
    fn failed_encode_does_not_write_output() {
        let bytes = canonical_bytes(false, false);
        let mut record = InvocationAuditRecord::decode(&bytes).unwrap();
        record.endpoint_generation = 0;
        let mut output = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
        assert_eq!(
            record.encode_into(&mut output),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(output, [0xa5; INVOCATION_AUDIT_RECORD_BYTES]);
    }

    #[test]
    fn interface_identity_is_nonzero_but_opaque_hashes_allow_all_bits() {
        let mut bytes = canonical_bytes(false, false);
        bytes[152..216].fill(0);
        bytes[232..264].fill(0);
        bytes[552..584].fill(0);
        let record = InvocationAuditRecord::decode(&bytes).unwrap();
        let mut output = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
        record.encode_into(&mut output).unwrap();
        assert_eq!(output, bytes);

        bytes[512..528].fill(0);
        assert_eq!(
            InvocationAuditRecord::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
    }
}
