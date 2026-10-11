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
