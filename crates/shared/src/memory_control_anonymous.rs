//! C4 anonymous MemoryControl descriptor.  This codec carries selectors and facts only;
//! authority, quota and page-table effects remain in the kernel/MM owners.

use crate::{
    boot_memory_import::BootMemoryImportIdentity,
    kernel_abi::{
        KernelStatus, MemoryControlAddressSpaceIdentity, MemoryControlProcessIdentity,
        VirtualLayoutReservationId,
    },
    workspace_memory_gateway::{MemoryOperationState, WorkspaceMemoryAction},
};

pub const MEMORY_CONTROL_ANONYMOUS_DESCRIPTOR_WORDS: usize =
    crate::kernel_abi::C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS;
const MAX_LENGTH: u64 = 1 << 38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlAnonymousMethod {
    Reserve = 1,
    Preserve = 2,
    Decommit = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlAnonymousRequest {
    pub operation_id: u64,
    pub process: MemoryControlProcessIdentity,
    pub address_space: MemoryControlAddressSpaceIdentity,
    pub reservation: VirtualLayoutReservationId,
    pub object: BootMemoryImportIdentity,
    pub mapping_id: u32,
    pub mapping_epoch: u32,
    pub action: WorkspaceMemoryAction,
    pub method: MemoryControlAnonymousMethod,
    pub gva: u64,
    pub length: u64,
    pub base_page: u64,
    pub page_count: u64,
    pub import_digest: [u8; 32],
}

impl MemoryControlAnonymousRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if !matches!(
            self.action,
            WorkspaceMemoryAction::Prepare
                | WorkspaceMemoryAction::Commit
                | WorkspaceMemoryAction::Abort
                | WorkspaceMemoryAction::Observe
                | WorkspaceMemoryAction::Release
                | WorkspaceMemoryAction::Acknowledge
        ) || (self.action == WorkspaceMemoryAction::Release
            && self.method != MemoryControlAnonymousMethod::Reserve)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.operation_id == 0
            || self.mapping_id == 0
            || self.mapping_epoch == 0
            || self.process.generation() == 0
            || self.address_space.generation() == 0
            || self.reservation.generation() == 0
            || self.object.generation == 0
            || self.page_count == 0
            || self.length == 0
            || self.length > MAX_LENGTH
            || self.gva % 4096 != 0
            || self.length % 4096 != 0
            || self.base_page > u64::MAX / 4096
            || self.page_count > (u64::MAX / 4096).saturating_sub(self.base_page)
            || self.import_digest == [0; 32]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let length_pages = self.length / 4096;
        match self.method {
            MemoryControlAnonymousMethod::Reserve
                if self.base_page != 0 || self.page_count != length_pages =>
            {
                return Err(KernelStatus::InvalidDescriptor)
            }
            MemoryControlAnonymousMethod::Preserve | MemoryControlAnonymousMethod::Decommit => {
                if self
                    .base_page
                    .checked_add(self.page_count)
                    .ok_or(KernelStatus::InvalidDescriptor)?
                    > length_pages
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            MemoryControlAnonymousMethod::Reserve => {}
        }
        let end = self
            .gva
            .checked_add(self.length)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if self.gva < 4096 || end.checked_add(4096).filter(|v| *v <= MAX_LENGTH).is_none() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }

    pub fn to_words(
        self,
    ) -> Result<[u64; MEMORY_CONTROL_ANONYMOUS_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        let mut words = [0; MEMORY_CONTROL_ANONYMOUS_DESCRIPTOR_WORDS];
        words[0] = self.operation_id;
        words[1] = self.process.raw();
        words[2] = self.address_space.raw();
        words[3] = self.reservation.raw();
        words[4] = self.object.slot as u64 | ((self.object.generation as u64) << 32);
        words[5] = self.mapping_id as u64;
        words[6] = self.mapping_epoch as u64
            | ((self.action.raw() as u64) << 32)
            | ((match self.method {
                MemoryControlAnonymousMethod::Reserve => 1u64,
                MemoryControlAnonymousMethod::Preserve => 2u64,
                MemoryControlAnonymousMethod::Decommit => 3u64,
            }) << 40);
        words[7] = self.gva;
        words[8] = self.length;
        words[9] = self.base_page;
        words[10] = self.page_count;
        for i in 0..4 {
            words[11 + i] =
                u64::from_le_bytes(self.import_digest[i * 8..i * 8 + 8].try_into().unwrap());
        }
        Ok(words)
    }

    pub fn decode(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_ANONYMOUS_DESCRIPTOR_WORDS
            || words[6] >> 48 != 0
            || words[6] >> 40 & 0xff == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let object = BootMemoryImportIdentity {
            slot: words[4] as u32,
            generation: (words[4] >> 32) as u32,
        };
        let action = match ((words[6] >> 32) & 0xff) as u16 {
            1 => WorkspaceMemoryAction::Prepare,
            2 => WorkspaceMemoryAction::Commit,
            3 => WorkspaceMemoryAction::Abort,
            4 => WorkspaceMemoryAction::Observe,
            6 => WorkspaceMemoryAction::Release,
            7 => WorkspaceMemoryAction::Acknowledge,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let method = match (words[6] >> 40) & 0xff {
            1 => MemoryControlAnonymousMethod::Reserve,
            2 => MemoryControlAnonymousMethod::Preserve,
            3 => MemoryControlAnonymousMethod::Decommit,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let mut digest = [0; 32];
        for i in 0..4 {
            digest[i * 8..i * 8 + 8].copy_from_slice(&words[11 + i].to_le_bytes());
        }
        let result = Self {
            operation_id: words[0],
            process: MemoryControlProcessIdentity::from_raw(words[1])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            address_space: MemoryControlAddressSpaceIdentity::from_raw(words[2])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            reservation: VirtualLayoutReservationId::from_raw(words[3])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            object,
            mapping_id: words[5] as u32,
            mapping_epoch: words[6] as u32,
            action,
            method,
            gva: words[7],
            length: words[8],
            base_page: words[9],
            page_count: words[10],
            import_digest: digest,
        };
        if words[5] >> 32 != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        result.validate()?;
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlAnonymousObservation {
    pub operation_id: u64,
    pub lifecycle_epoch: u64,
    pub state: MemoryOperationState,
    pub refunded_resident_pages: u32,
    pub rejection: KernelStatus,
}
impl MemoryControlAnonymousObservation {
    pub fn to_result_words(self) -> Result<[u64; 3], KernelStatus> {
        if self.operation_id == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        };
        match self.state {
            MemoryOperationState::Prepared
            | MemoryOperationState::Committed
            | MemoryOperationState::Released
                if self.lifecycle_epoch == 0 || self.rejection != KernelStatus::Success =>
            {
                return Err(KernelStatus::InvalidDescriptor)
            }
            MemoryOperationState::Acknowledged if self.rejection != KernelStatus::Success => {
                return Err(KernelStatus::InvalidDescriptor)
            }
            MemoryOperationState::Aborted if self.rejection == KernelStatus::Success => {
                return Err(KernelStatus::InvalidDescriptor)
            }
            _ => {}
        };
        if self.state != MemoryOperationState::Committed && self.refunded_resident_pages != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.rejection as u64 > u16::MAX as u64 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let state = match self.state {
            MemoryOperationState::Prepared => 1,
            MemoryOperationState::Committed => 2,
            MemoryOperationState::Aborted => 3,
            MemoryOperationState::Released => 4,
            MemoryOperationState::Acknowledged => 5,
            MemoryOperationState::Sealed => return Err(KernelStatus::InvalidDescriptor),
        };
        Ok([
            self.operation_id,
            self.lifecycle_epoch,
            state | ((self.refunded_resident_pages as u64) << 16) | ((self.rejection as u64) << 48),
        ])
    }
    pub fn from_result_words(w: [u64; 3]) -> Result<Self, KernelStatus> {
        if (w[2] >> 8) & 0xff != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        };
        let state = match w[2] & 0xff {
            1 => MemoryOperationState::Prepared,
            2 => MemoryOperationState::Committed,
            3 => MemoryOperationState::Aborted,
            4 => MemoryOperationState::Released,
            5 => MemoryOperationState::Acknowledged,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let refunded_resident_pages = (w[2] >> 16) as u32;
        let rejection =
            KernelStatus::from_raw((w[2] >> 48) & 0xffff).ok_or(KernelStatus::InvalidDescriptor)?;
        let o = Self {
            operation_id: w[0],
            lifecycle_epoch: w[1],
            state,
            refunded_resident_pages,
            rejection,
        };
        o.to_result_words()?;
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deliberately hand-written little-endian wire facts, independent of to_words().
    const RESERVE: [u64; 15] = [
        1,
        0x0000_0003_0000_0002,
        0x0000_0005_0000_0004,
        0x0000_0007_0000_0006,
        0x0000_0009_0000_0008,
        10,
        0x0000_0101_0000_000b,
        0x10000,
        0x2000,
        0,
        2,
        0x0706_0504_0302_0100,
        0x0f0e_0d0c_0b0a_0908,
        0x1716_1514_1312_1110,
        0x1f1e_1d1c_1b1a_1918,
    ];
    const PRESERVE: [u64; 15] = [
        1,
        0x0000_0003_0000_0002,
        0x0000_0005_0000_0004,
        0x0000_0007_0000_0006,
        0x0000_0009_0000_0008,
        10,
        0x0000_0201_0000_000b,
        0x10000,
        0x2000,
        1,
        1,
        0x0706_0504_0302_0100,
        0x0f0e_0d0c_0b0a_0908,
        0x1716_1514_1312_1110,
        0x1f1e_1d1c_1b1a_1918,
    ];
    const DECOMMIT: [u64; 15] = [
        1,
        0x0000_0003_0000_0002,
        0x0000_0005_0000_0004,
        0x0000_0007_0000_0006,
        0x0000_0009_0000_0008,
        10,
        0x0000_0301_0000_000b,
        0x10000,
        0x2000,
        1,
        1,
        0x0706_0504_0302_0100,
        0x0f0e_0d0c_0b0a_0908,
        0x1716_1514_1312_1110,
        0x1f1e_1d1c_1b1a_1918,
    ];

    #[test]
    fn raw_golden_decodes_every_field_and_all_action_method_combinations() {
        let expected = MemoryControlAnonymousRequest {
            operation_id: 1,
            process: MemoryControlProcessIdentity::new(2, 3).unwrap(),
            address_space: MemoryControlAddressSpaceIdentity::new(4, 5).unwrap(),
            reservation: VirtualLayoutReservationId::new(6, 7).unwrap(),
            object: BootMemoryImportIdentity {
                slot: 8,
                generation: 9,
            },
            mapping_id: 10,
            mapping_epoch: 11,
            action: WorkspaceMemoryAction::Prepare,
            method: MemoryControlAnonymousMethod::Reserve,
            gva: 0x10000,
            length: 0x2000,
            base_page: 0,
            page_count: 2,
            import_digest: core::array::from_fn(|i| i as u8),
        };
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&RESERVE),
            Ok(expected)
        );
        assert_eq!(expected.to_words(), Ok(RESERVE));
        for golden in [RESERVE, PRESERVE, DECOMMIT] {
            for (raw, action) in [
                (1, WorkspaceMemoryAction::Prepare),
                (2, WorkspaceMemoryAction::Commit),
                (3, WorkspaceMemoryAction::Abort),
                (4, WorkspaceMemoryAction::Observe),
            ] {
                let mut words = golden;
                words[6] = (words[6] & !(0xff << 32)) | (raw << 32);
                let decoded = MemoryControlAnonymousRequest::decode(&words).unwrap();
                assert_eq!(decoded.action, action);
                assert_eq!(decoded.to_words(), Ok(words));
                assert_eq!(
                    decoded.method,
                    match (golden[6] >> 40) & 0xff {
                        1 => MemoryControlAnonymousMethod::Reserve,
                        2 => MemoryControlAnonymousMethod::Preserve,
                        3 => MemoryControlAnonymousMethod::Decommit,
                        _ => unreachable!(),
                    }
                );
            }
        }
        for len in 0..15 {
            assert_eq!(
                MemoryControlAnonymousRequest::decode(&RESERVE[..len]),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let mut extra = [0; 16];
        extra[..15].copy_from_slice(&RESERVE);
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&extra),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut materialize = RESERVE;
        materialize[6] = (materialize[6] & !(0xff << 32)) | (5u64 << 32);
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&materialize),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut release = RESERVE;
        release[6] = (release[6] & !(0xff << 32)) | (6u64 << 32);
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&release),
            Ok(MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Release,
                ..MemoryControlAnonymousRequest::decode(&RESERVE).unwrap()
            })
        );
        assert_eq!(
            expected_with_action(WorkspaceMemoryAction::Materialize).to_words(),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            expected_with_action(WorkspaceMemoryAction::Seal).to_words(),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut seal = RESERVE;
        seal[6] = (seal[6] & !(0xff << 32)) | (8u64 << 32);
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        for method in [
            MemoryControlAnonymousMethod::Reserve,
            MemoryControlAnonymousMethod::Preserve,
            MemoryControlAnonymousMethod::Decommit,
        ] {
            let mut request = expected_with_action(WorkspaceMemoryAction::Acknowledge);
            request.method = method;
            let words = request.to_words().unwrap();
            assert_eq!(MemoryControlAnonymousRequest::decode(&words), Ok(request));
            request.action = WorkspaceMemoryAction::Release;
            assert_eq!(
                request.to_words().is_ok(),
                method == MemoryControlAnonymousMethod::Reserve
            );
        }
    }

    #[test]
    fn private_cache_read_is_rejected_at_each_anonymous_codec_entry() {
        let request = expected_with_action(WorkspaceMemoryAction::Read);
        assert_eq!(
            expected_with_action(WorkspaceMemoryAction::Prepare).to_words(),
            Ok(RESERVE)
        );
        assert_eq!(request.validate(), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(request.to_words(), Err(KernelStatus::InvalidDescriptor));
        let mut read = RESERVE;
        read[6] = (read[6] & !(0xff << 32)) | (10u64 << 32);
        assert_eq!(
            MemoryControlAnonymousRequest::decode(&read),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn private_page_initialization_is_not_an_anonymous_native_operation() {
        for action in [
            WorkspaceMemoryAction::InitializePrivatePage,
            WorkspaceMemoryAction::AcknowledgePrivatePage,
        ] {
            let request = expected_with_action(action);
            assert_eq!(request.validate(), Err(KernelStatus::InvalidDescriptor));
            assert_eq!(request.to_words(), Err(KernelStatus::InvalidDescriptor));
            let mut words = RESERVE;
            words[6] = (words[6] & !(0xff << 32)) | ((action.raw() as u64) << 32);
            assert_eq!(
                MemoryControlAnonymousRequest::decode(&words),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    fn expected_with_action(action: WorkspaceMemoryAction) -> MemoryControlAnonymousRequest {
        MemoryControlAnonymousRequest {
            operation_id: 1,
            process: MemoryControlProcessIdentity::new(2, 3).unwrap(),
            address_space: MemoryControlAddressSpaceIdentity::new(4, 5).unwrap(),
            reservation: VirtualLayoutReservationId::new(6, 7).unwrap(),
            object: BootMemoryImportIdentity {
                slot: 8,
                generation: 9,
            },
            mapping_id: 10,
            mapping_epoch: 11,
            action,
            method: MemoryControlAnonymousMethod::Reserve,
            gva: 0x10000,
            length: 0x2000,
            base_page: 0,
            page_count: 2,
            import_digest: core::array::from_fn(|i| i as u8),
        }
    }

    #[test]
    fn each_invalid_identity_flag_and_range_is_rejected_independently() {
        for golden in [RESERVE, PRESERVE, DECOMMIT] {
            for (index, value) in [
                (0, 0),
                (1, 2),
                (2, 4),
                (3, 6),
                (4, 8),
                (5, 0),
                (5, (1 << 32) | 10),
                (6, golden[6] & !0xffff_ffff),
                (6, golden[6] & !(0xff << 32)),
                (6, (golden[6] & !(0xff << 32)) | (5 << 32)),
                (6, golden[6] & !(0xff << 40)),
                (6, golden[6] | (1 << 48)),
                (6, golden[6] | (1 << 63)),
                (7, 0),
                (7, 0x10001),
                (7, MAX_LENGTH - 0x2000),
                (7, u64::MAX - 0xfff),
                (8, 0),
                (8, 0x2001),
                (8, MAX_LENGTH + 0x1000),
                (9, u64::MAX),
                (10, 0),
                (10, u64::MAX),
            ] {
                let mut bad = golden;
                bad[index] = value;
                assert_eq!(
                    MemoryControlAnonymousRequest::decode(&bad),
                    Err(KernelStatus::InvalidDescriptor),
                    "word {index}: {value:#x}"
                );
            }
            let mut bad = golden;
            bad[11..].fill(0);
            assert_eq!(
                MemoryControlAnonymousRequest::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for (index, value) in [(9, 1), (10, 1), (10, 3)] {
            let mut bad = RESERVE;
            bad[index] = value;
            assert_eq!(
                MemoryControlAnonymousRequest::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for golden in [PRESERVE, DECOMMIT] {
            for (base, count) in [(2, 1), (1, 2), (4, 1), (u64::MAX, 1), (1, u64::MAX)] {
                let mut bad = golden;
                bad[9] = base;
                bad[10] = count;
                assert_eq!(
                    MemoryControlAnonymousRequest::decode(&bad),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
        }
        // Exact last usable page and both guards remain valid.
        let mut boundary = RESERVE;
        boundary[7] = MAX_LENGTH - 0x3000;
        assert!(MemoryControlAnonymousRequest::decode(&boundary).is_ok());
        boundary[7] = 4096;
        assert!(MemoryControlAnonymousRequest::decode(&boundary).is_ok());
    }

    #[test]
    fn observations_require_an_exact_terminal_or_prepared_shape() {
        for (raw, state, refunded_resident_pages, rejection) in [
            (
                [4, 2, 1],
                MemoryOperationState::Prepared,
                0,
                KernelStatus::Success,
            ),
            (
                [4, 2, 2],
                MemoryOperationState::Committed,
                0,
                KernelStatus::Success,
            ),
            (
                [4, 0, 3 | ((KernelStatus::OperationDenied as u64) << 48)],
                MemoryOperationState::Aborted,
                0,
                KernelStatus::OperationDenied,
            ),
            (
                [4, 2, 3 | ((KernelStatus::Cancelled as u64) << 48)],
                MemoryOperationState::Aborted,
                0,
                KernelStatus::Cancelled,
            ),
            (
                [4, 2, 2 | (7 << 16)],
                MemoryOperationState::Committed,
                7,
                KernelStatus::Success,
            ),
            (
                [4, 2, 2 | ((u32::MAX as u64) << 16)],
                MemoryOperationState::Committed,
                u32::MAX,
                KernelStatus::Success,
            ),
        ] {
            let expected = MemoryControlAnonymousObservation {
                operation_id: 4,
                lifecycle_epoch: raw[1],
                state,
                refunded_resident_pages,
                rejection,
            };
            assert_eq!(
                MemoryControlAnonymousObservation::from_result_words(raw),
                Ok(expected)
            );
            assert_eq!(expected.to_result_words(), Ok(raw));
        }
        for raw in [
            [0, 2, 1],
            [4, 0, 1],
            [4, 0, 2],
            [4, 2, 0],
            [4, 0, 4],
            [4, 2, 6],
            [4, 2, 4 | (1 << 16)],
            [4, 2, 5 | (1 << 16)],
            [4, 0, 5 | ((KernelStatus::Cancelled as u64) << 48)],
            [4, 2, 4 | ((KernelStatus::Cancelled as u64) << 48)],
            [4, 2, 1 << 8],
            [4, 2, 1 | (1 << 16)],
            [4, 2, 3],
            [4, 0, 3],
            [4, 0, 3 | (1 << 16)],
            [4, 2, 1 | ((KernelStatus::OperationDenied as u64) << 48)],
            [4, 2, 2 | ((KernelStatus::Cancelled as u64) << 48)],
            [4, 2, 3 | (0xffff << 48)],
            [4, 2, 1 | (1 << 63)],
        ] {
            assert_eq!(
                MemoryControlAnonymousObservation::from_result_words(raw),
                Err(KernelStatus::InvalidDescriptor),
                "{raw:?}"
            );
        }
        assert_eq!(
            (MemoryControlAnonymousObservation {
                operation_id: 4,
                lifecycle_epoch: 2,
                state: MemoryOperationState::Released,
                refunded_resident_pages: 0,
                rejection: KernelStatus::Success,
            })
            .to_result_words(),
            Ok([4, 2, 4])
        );
        for epoch in [0, 2] {
            let raw = [4, epoch, 5];
            let decoded = MemoryControlAnonymousObservation::from_result_words(raw).unwrap();
            assert_eq!(decoded.state, MemoryOperationState::Acknowledged);
            assert_eq!(decoded.to_result_words(), Ok(raw));
        }
        assert_eq!(
            (MemoryControlAnonymousObservation {
                operation_id: 4,
                lifecycle_epoch: 2,
                state: MemoryOperationState::Sealed,
                refunded_resident_pages: 0,
                rejection: KernelStatus::Success,
            })
            .to_result_words(),
            Err(KernelStatus::InvalidDescriptor)
        );
    }
}
