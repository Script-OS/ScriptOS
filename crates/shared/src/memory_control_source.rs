//! The current MM factory selector. These words carry original business identities, never a
//! Source lease or an HS receipt. The kernel resolves the live Reply and Source owner itself.

use crate::kernel_abi::{HandleType, KernelStatus, RawHandle};
use crate::memory_service::MmSourceFactoryState;
use crate::workspace_memory_gateway::MemoryObjectIdentity;

pub const MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS: usize = 8;

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlSourceAction {
    Begin = 1,
    Write = 2,
    Seal = 3,
    Query = 4,
    Cancel = 5,
    Acknowledge = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlSourceRequest {
    pub action: MemoryControlSourceAction,
    pub reply: RawHandle,
    pub virtual_operation: u64,
    pub residency_operation: u64,
    pub object: MemoryObjectIdentity,
    pub mapping_id: u64,
    pub source_identity: u64,
    pub buffer: RawHandle,
}

/// Authority-free subrequest carried by the existing MemoryControl SourceFactory operation.
/// Observe reports only the current protected SourceChunk and original local invocation caller;
/// Import asks the current MM gate to revalidate the full Source/operation/mapping association.
/// This DTO mints no handle, grant, GPA, or ACK. Observe is read only under the current-MM
/// dispatch gate; Import drives the same MM cache owner and the original local Invocation.
/// It does not change the existing MemoryControlSourceRequest action 1..6 ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryControlPeerSourceRequest {
    Observe,
    Import {
        sequence: u64,
        virtual_operation: u64,
        residency_operation: u64,
        object: MemoryObjectIdentity,
        mapping_id: u64,
        source_identity: u64,
    },
}

impl MemoryControlPeerSourceRequest {
    pub fn words(self) -> Result<[u64; MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS], KernelStatus> {
        self.validate()?;
        Ok(match self {
            Self::Observe => [7, 0, 0, 0, 0, 0, 0, 0],
            Self::Import {
                sequence,
                virtual_operation,
                residency_operation,
                object,
                mapping_id,
                source_identity,
            } => [
                8,
                sequence,
                virtual_operation,
                residency_operation,
                (object.generation as u64) << 32 | object.slot as u64,
                mapping_id,
                source_identity,
                0,
            ],
        })
    }

    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let value = match words[0] {
            7 if words[1..].iter().all(|word| *word == 0) => Self::Observe,
            8 if words[7] == 0 => Self::Import {
                sequence: words[1],
                virtual_operation: words[2],
                residency_operation: words[3],
                object: MemoryObjectIdentity {
                    slot: words[4] as u32,
                    generation: (words[4] >> 32) as u32,
                },
                mapping_id: words[5],
                source_identity: words[6],
            },
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        value.validate()?;
        Ok(value)
    }

    fn validate(self) -> Result<(), KernelStatus> {
        match self {
            Self::Observe => Ok(()),
            Self::Import {
                sequence,
                virtual_operation,
                residency_operation,
                object,
                mapping_id,
                source_identity,
            } if sequence != 0
                && virtual_operation != 0
                && virtual_operation.checked_add(1) == Some(residency_operation)
                && object.generation != 0
                && (1..(1u64 << 32)).contains(&mapping_id)
                && (source_identity == 0 || source_identity >> 32 != 0) =>
            {
                Ok(())
            }
            Self::Import { .. } => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

/// Metadata offer returned on the existing SourceFactory call. It identifies the exact source
/// chunk stream and its original root; it carries no Source handle or import authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlPeerSourceOffer {
    pub sequence: u64,
    pub byte_length: u64,
    pub root_index: u32,
}

impl MemoryControlPeerSourceOffer {
    pub fn words(self) -> Result<[u64; 3], KernelStatus> {
        Self::validate(self)?;
        Ok([self.sequence, self.byte_length, self.root_index as u64])
    }

    /// All-zero is the sole no-offer representation. Partial-zero tuples are malformed.
    pub fn from_result_words(words: [u64; 3]) -> Result<Option<Self>, KernelStatus> {
        if words == [0; 3] {
            return Ok(None);
        }
        let root_index = u32::try_from(words[2]).map_err(|_| KernelStatus::InvalidDescriptor)?;
        let value = Self {
            sequence: words[0],
            byte_length: words[1],
            root_index,
        };
        Self::validate(value)?;
        Ok(Some(value))
    }

    pub fn result_words(value: Option<Self>) -> Result<[u64; 3], KernelStatus> {
        match value {
            None => Ok([0; 3]),
            Some(value) => value.words(),
        }
    }

    fn validate(value: Self) -> Result<(), KernelStatus> {
        if value.sequence == 0
            || value.byte_length == 0
            || value.byte_length > crate::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES
            || value.root_index as usize >= crate::boot_bundle::MAX_BOOT_ROOTS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }
}

impl MemoryControlSourceRequest {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.virtual_operation == 0
            || self.virtual_operation.checked_add(1) != Some(self.residency_operation)
            || self.object.generation == 0
            || self.mapping_id == 0
            || self.mapping_id >= 1 << 32
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let initial = matches!(self.action, MemoryControlSourceAction::Begin);
        let reading = matches!(
            self.action,
            MemoryControlSourceAction::Begin | MemoryControlSourceAction::Write
        );
        if (initial && self.source_identity != 0)
            || (matches!(
                self.action,
                MemoryControlSourceAction::Write
                    | MemoryControlSourceAction::Seal
                    | MemoryControlSourceAction::Acknowledge
            ) && self.source_identity == 0)
            || (self.source_identity != 0 && self.source_identity >> 32 == 0)
            || (reading
                && self
                    .buffer
                    .decode()
                    .is_none_or(|parts| parts.kind != HandleType::Buffer))
            || (!reading && self.buffer != RawHandle::INVALID)
            || (self.reply != RawHandle::INVALID
                && self
                    .reply
                    .decode()
                    .is_none_or(|parts| parts.kind != HandleType::Reply))
            || (self.reply == RawHandle::INVALID
                && !matches!(
                    self.action,
                    MemoryControlSourceAction::Query
                        | MemoryControlSourceAction::Cancel
                        | MemoryControlSourceAction::Acknowledge
                ))
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }
    pub const fn words(self) -> [u64; MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS] {
        [
            self.action as u64,
            self.reply.raw(),
            self.virtual_operation,
            self.residency_operation,
            (self.object.generation as u64) << 32 | self.object.slot as u64,
            self.mapping_id,
            self.source_identity,
            self.buffer.raw(),
        ]
    }
    pub fn from_words(words: &[u64]) -> Result<Self, KernelStatus> {
        if words.len() != MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let action = match words[0] {
            1 => MemoryControlSourceAction::Begin,
            2 => MemoryControlSourceAction::Write,
            3 => MemoryControlSourceAction::Seal,
            4 => MemoryControlSourceAction::Query,
            5 => MemoryControlSourceAction::Cancel,
            6 => MemoryControlSourceAction::Acknowledge,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let value = Self {
            action,
            reply: RawHandle::from_raw_unchecked(words[1]),
            virtual_operation: words[2],
            residency_operation: words[3],
            object: MemoryObjectIdentity {
                slot: words[4] as u32,
                generation: (words[4] >> 32) as u32,
            },
            mapping_id: words[5],
            source_identity: words[6],
            buffer: RawHandle::from_raw_unchecked(words[7]),
        };
        value.validate()?;
        Ok(value)
    }
}

/// Only the original Source owner supplies this identity and physical state. A zero identity
/// is an exact consumed no-owner terminal from the original namespace; a lookup miss or
/// generic kernel error cannot establish it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlSourceObservation {
    pub source_identity: u64,
    pub state: MmSourceFactoryState,
    pub source: Option<RawHandle>,
}

impl MemoryControlSourceObservation {
    pub fn words(self) -> Result<[u64; 3], KernelStatus> {
        self.validate()?;
        Ok([
            self.source_identity,
            self.state as u64,
            self.source.unwrap_or(RawHandle::INVALID).raw(),
        ])
    }

    pub fn from_result_words(words: [u64; 3]) -> Result<Self, KernelStatus> {
        let value = Self {
            source_identity: words[0],
            state: MmSourceFactoryState::from_raw(words[1])
                .ok_or(KernelStatus::InvalidDescriptor)?,
            source: (words[2] != RawHandle::INVALID.raw())
                .then(|| RawHandle::from_raw_unchecked(words[2])),
        };
        value.validate()?;
        Ok(value)
    }

    fn validate(self) -> Result<(), KernelStatus> {
        if (self.state == MmSourceFactoryState::Unallocated) != (self.source_identity == 0)
            || (self.source_identity != 0 && self.source_identity >> 32 == 0)
            || self.source.is_some_and(|source| {
                self.state != MmSourceFactoryState::Sealed
                    || source
                        .decode()
                        .is_none_or(|parts| parts.kind != HandleType::Source)
            })
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_source_subrequest_has_exact_observe_and_import_words() {
        let observe = [7, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            MemoryControlPeerSourceRequest::from_words(&observe),
            Ok(MemoryControlPeerSourceRequest::Observe)
        );
        assert_eq!(MemoryControlPeerSourceRequest::Observe.words(), Ok(observe));

        let import = MemoryControlPeerSourceRequest::Import {
            sequence: 9,
            virtual_operation: 41,
            residency_operation: 42,
            object: MemoryObjectIdentity {
                slot: 17,
                generation: 3,
            },
            mapping_id: (1u64 << 32) - 1,
            source_identity: 5u64 << 32 | 11,
        };
        let words = [
            8,
            9,
            41,
            42,
            3u64 << 32 | 17,
            (1u64 << 32) - 1,
            5u64 << 32 | 11,
            0,
        ];
        assert_eq!(import.words(), Ok(words));
        assert_eq!(
            MemoryControlPeerSourceRequest::from_words(&words),
            Ok(import)
        );

        let no_identity = MemoryControlPeerSourceRequest::Import {
            sequence: 9,
            virtual_operation: 41,
            residency_operation: 42,
            object: MemoryObjectIdentity {
                slot: 17,
                generation: 3,
            },
            mapping_id: (1u64 << 32) - 1,
            source_identity: 0,
        };
        assert!(no_identity.words().is_ok());
        for malformed in [
            [7, 1, 0, 0, 0, 0, 0, 0],
            [8, 0, 41, 42, 3u64 << 32 | 17, 1, 5u64 << 32 | 11, 0],
            [8, 9, 0, 1, 3u64 << 32 | 17, 1, 5u64 << 32 | 11, 0],
            [8, 9, 41, 43, 3u64 << 32 | 17, 1, 5u64 << 32 | 11, 0],
            [8, 9, 41, 42, 17, 1, 5u64 << 32 | 11, 0],
            [8, 9, 41, 42, 3u64 << 32 | 17, 0, 5u64 << 32 | 11, 0],
            [
                8,
                9,
                41,
                42,
                3u64 << 32 | 17,
                1u64 << 32,
                5u64 << 32 | 11,
                0,
            ],
            [8, 9, 41, 42, 3u64 << 32 | 17, 1, 11, 0],
            [8, 9, 41, 42, 3u64 << 32 | 17, 1, 5u64 << 32 | 11, 1],
        ] {
            assert_eq!(
                MemoryControlPeerSourceRequest::from_words(&malformed),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            MemoryControlPeerSourceRequest::from_words(&words[..7]),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn peer_source_offer_roundtrips_bounded_metadata_and_empty_offer() {
        let offer = MemoryControlPeerSourceOffer {
            sequence: 7,
            byte_length: crate::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES,
            root_index: (crate::boot_bundle::MAX_BOOT_ROOTS - 1) as u32,
        };
        let words = [7, offer.byte_length, offer.root_index as u64];
        assert_eq!(offer.words(), Ok(words));
        assert_eq!(
            MemoryControlPeerSourceOffer::from_result_words(words),
            Ok(Some(offer))
        );
        assert_eq!(
            MemoryControlPeerSourceOffer::result_words(Some(offer)),
            Ok(words)
        );
        assert_eq!(
            MemoryControlPeerSourceOffer::from_result_words([0; 3]),
            Ok(None)
        );
        assert_eq!(MemoryControlPeerSourceOffer::result_words(None), Ok([0; 3]));
        for malformed in [
            [1, 0, 0],
            [0, 1, 0],
            [
                1,
                crate::system_boot::PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES + 1,
                0,
            ],
            [1, 1, crate::boot_bundle::MAX_BOOT_ROOTS as u64],
            [1, 1, u32::MAX as u64 + 1],
        ] {
            assert_eq!(
                MemoryControlPeerSourceOffer::from_result_words(malformed),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            MemoryControlPeerSourceOffer::from_result_words([1, 1, 0]),
            Ok(Some(MemoryControlPeerSourceOffer {
                sequence: 1,
                byte_length: 1,
                root_index: 0
            }))
        );
    }

    #[test]
    fn observation_distinguishes_absence_from_physical_close_and_unique_seal() {
        let no_owner = [
            0,
            MmSourceFactoryState::Unallocated as u64,
            RawHandle::INVALID.raw(),
        ];
        assert_eq!(
            MemoryControlSourceObservation::from_result_words(no_owner)
                .unwrap()
                .words(),
            Ok(no_owner)
        );
        let identity = 1u64 << 32 | 7;
        let source = RawHandle::new(4, 1, HandleType::Source).unwrap();
        let sealed = [identity, MmSourceFactoryState::Sealed as u64, source.raw()];
        assert_eq!(
            MemoryControlSourceObservation::from_result_words(sealed)
                .unwrap()
                .words(),
            Ok(sealed)
        );
        for words in [
            [
                0,
                MmSourceFactoryState::Closed as u64,
                RawHandle::INVALID.raw(),
            ],
            [
                identity,
                MmSourceFactoryState::Unallocated as u64,
                RawHandle::INVALID.raw(),
            ],
            [
                7,
                MmSourceFactoryState::Building as u64,
                RawHandle::INVALID.raw(),
            ],
            [identity, 7, RawHandle::INVALID.raw()],
            [
                identity,
                MmSourceFactoryState::Building as u64,
                source.raw(),
            ],
            [
                identity,
                MmSourceFactoryState::Sealed as u64,
                RawHandle::new(4, 1, HandleType::Buffer).unwrap().raw(),
            ],
        ] {
            assert_eq!(
                MemoryControlSourceObservation::from_result_words(words),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }
}
