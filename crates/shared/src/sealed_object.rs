//! Immutable content observations shared by the actual Package producer and its consumers.
//! Parsing these bytes establishes no provenance, seal, reference or mapping authority.

use crate::{
    kernel_abi::{CapInvokeRequest, HandleType, InvokeMode, KernelStatus, OperationId, RawHandle},
    package_catalog_service::NodePublication,
    package_manifest::ObjectKind,
};

pub const CONTENT_BINDING_BYTES: usize = 192;
pub const OBSERVATION_BYTES: usize = CONTENT_BINDING_BYTES + 8;
/// Source rights describe the immutable object; they never authorize writable mappings.
pub const SOURCE_RIGHT_READ: u64 = 1;
pub const SOURCE_OPERATION_READ_OBSERVATION: OperationId = OperationId(1);
pub const SOURCE_OPERATION_READ_CONTENT: OperationId = OperationId(2);
pub const SOURCE_CONTENT_READ_MAX_BYTES: usize = 480;
pub const PERMISSION_READ: u64 = 1;
pub const PERMISSION_EXECUTE: u64 = 4;
pub const PERMISSION_READ_EXECUTE: u64 = PERMISSION_READ | PERMISSION_EXECUTE;
const MAGIC: [u8; 8] = *b"SOSSEAL1";

/// The same fixed intrinsic shape is checked before dispatch and by the original Source owner.
/// CapInvoke carries no separate interface revision; this operation belongs to Native ABI 17.
pub fn validate_observation_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    if !request.target.decode().is_some_and(|parts| parts.kind == HandleType::Source) {
        return Err(KernelStatus::WrongHandleType);
    }
    if request.control.operation() != SOURCE_OPERATION_READ_OBSERVATION {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch == 0
        || request.inline_words[0] == 0
        || request.inline_words[1] != OBSERVATION_BYTES as u64
        || request.inline_words[0].checked_add(request.inline_words[1]).is_none()
        || request.descriptor != RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

pub fn validate_content_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    if !request.target.decode().is_some_and(|parts| parts.kind == HandleType::Source) {
        return Err(KernelStatus::WrongHandleType);
    }
    if request.control.operation() != SOURCE_OPERATION_READ_CONTENT {
        return Err(KernelStatus::UnsupportedOperation);
    }
    let (offset, bytes) = content_read_range(request.inline_words[1]);
    if request.control.mode() != InvokeMode::Blocking || request.control.inline_count() != 2
        || request.control.attachment_count() != 0 || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch == 0 || request.descriptor != RawHandle::INVALID
        || request.inline_words[0] == 0 || bytes == 0 || bytes > SOURCE_CONTENT_READ_MAX_BYTES
        || offset % 4096 + bytes as u64 > 4096
        || request.inline_words[0].checked_add(bytes as u64).is_none()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

pub const fn content_read_range(word: u64) -> (u64, usize) {
    (word >> 32, word as u32 as usize)
}

/// Complete original publication and selected object. Permissions must come from the checked
/// content/load policy; object kind alone never authorizes execution. The first source producer
/// owns the complete object, with no caller-selected subrange or writable maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentBinding {
    pub store_id: [u8; 32],
    pub publication: NodePublication,
    pub trust_epoch: u64,
    pub object_index: u64,
    pub kind: ObjectKind,
    pub object_hash: [u8; 32],
    pub byte_length: u64,
    pub maximum_permissions: u64,
}

impl ContentBinding {
    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.store_id == [0; 32]
            || self.publication.revision == [0; 32]
            || self.publication.winner_record_id == [0; 32]
            || self.publication.ref_sequence == 0
            || self.trust_epoch == 0
            || self.object_index >= crate::package_manifest::MAX_COUNTS[0] as u64
            || self.object_hash == [0; 32]
            || self.byte_length == 0
            || !matches!(
                self.maximum_permissions,
                PERMISSION_READ | PERMISSION_READ_EXECUTE
            )
            || self.byte_length.checked_add(4095).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }

    pub const fn page_count(self) -> u64 {
        self.byte_length / 4096 + (self.byte_length % 4096 != 0) as u64
    }

    pub fn page_bytes(self, page_index: u64) -> Result<usize, KernelStatus> {
        self.validate()?;
        if page_index >= self.page_count() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(core::cmp::min(self.byte_length - page_index * 4096, 4096) as usize)
    }

    pub fn encode(self, out: &mut [u8; CONTENT_BINDING_BYTES]) -> Result<(), KernelStatus> {
        self.validate()?;
        out.fill(0);
        out[..8].copy_from_slice(&MAGIC);
        out[8..10].copy_from_slice(&1u16.to_le_bytes());
        out[10..12].copy_from_slice(&(CONTENT_BINDING_BYTES as u16).to_le_bytes());
        out[16..48].copy_from_slice(&self.store_id);
        out[48..80].copy_from_slice(&self.publication.revision);
        out[80..112].copy_from_slice(&self.publication.winner_record_id);
        out[112..120].copy_from_slice(&self.publication.ref_sequence.to_le_bytes());
        out[120..128].copy_from_slice(&self.trust_epoch.to_le_bytes());
        out[128..136].copy_from_slice(&self.object_index.to_le_bytes());
        out[136..144].copy_from_slice(&(self.kind as u64).to_le_bytes());
        out[144..176].copy_from_slice(&self.object_hash);
        out[176..184].copy_from_slice(&self.byte_length.to_le_bytes());
        out[184..192].copy_from_slice(&self.maximum_permissions.to_le_bytes());
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        if bytes.len() != CONTENT_BINDING_BYTES
            || bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (CONTENT_BINDING_BYTES as u16).to_le_bytes()
            || bytes[12..16] != [0; 4]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let kind = u16::try_from(word(bytes, 136))
            .ok()
            .and_then(ObjectKind::from_raw)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let value = Self {
            store_id: bytes[16..48].try_into().unwrap(),
            publication: NodePublication {
                revision: bytes[48..80].try_into().unwrap(),
                winner_record_id: bytes[80..112].try_into().unwrap(),
                ref_sequence: word(bytes, 112),
            },
            trust_epoch: word(bytes, 120),
            object_index: word(bytes, 128),
            kind,
            object_hash: bytes[144..176].try_into().unwrap(),
            byte_length: word(bytes, 176),
            maximum_permissions: word(bytes, 184),
        };
        value.validate()?;
        Ok(value)
    }
}

/// Observation of an already-held object; the nonzero seal generation is supplied only after
/// the kernel has consumed the original whole-object seal receipt. It never mints a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub content: ContentBinding,
    pub seal_generation: u64,
}

impl Observation {
    pub fn encode(self, out: &mut [u8; OBSERVATION_BYTES]) -> Result<(), KernelStatus> {
        if self.seal_generation == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.content
            .encode((&mut out[..CONTENT_BINDING_BYTES]).try_into().unwrap())?;
        out[CONTENT_BINDING_BYTES..].copy_from_slice(&self.seal_generation.to_le_bytes());
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        if bytes.len() != OBSERVATION_BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let content = ContentBinding::decode(&bytes[..CONTENT_BINDING_BYTES])?;
        let seal_generation = word(bytes, CONTENT_BINDING_BYTES);
        if seal_generation == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            content,
            seal_generation,
        })
    }
}

fn word(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_intrinsic_decodes_bounded_page_local_ranges_and_rejects_other_shapes() {
        use crate::kernel_abi::*;
        let source = RawHandle::new(4, 9, HandleType::Source).unwrap();
        let control = CapInvokeControl::new(SOURCE_OPERATION_READ_CONTENT,
            InvokeMode::Blocking, 2, 0).unwrap();
        let base = [source.raw(), control.raw(), 120, 7, 0x4000, 480, 0];
        for (offset, bytes) in [(0, 1), (0, 480), (3616, 480), (4095, 1),
            (4096, 480), (u32::MAX as u64, 1)] {
            let mut words = base;
            words[5] = offset << 32 | bytes;
            let decoded = decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }).unwrap();
            let DecodedKernelRequest::CapInvoke(request) = decoded else { panic!("Source intrinsic") };
            assert_eq!(content_read_range(request.inline_words[1]), (offset, bytes as usize));
        }
        for (index, value) in [(3, 0), (4, 0), (4, u64::MAX - 479), (5, 0),
            (5, 481), (5, 4095u64 << 32 | 2),
            (6, RawHandle::new(8, 1, HandleType::Buffer).unwrap().raw())] {
            let mut words = base;
            words[index] = value;
            assert_eq!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor));
        }
        for (mode, count, attachments) in [(InvokeMode::Start, 2, 0),
            (InvokeMode::Receive, 2, 0), (InvokeMode::Blocking, 1, 0),
            (InvokeMode::Blocking, 0, 0), (InvokeMode::Blocking, 2, 1)] {
            let mut words = base;
            words[1] = CapInvokeControl::new(SOURCE_OPERATION_READ_CONTENT,
                mode, count, attachments).unwrap().raw();
            assert_eq!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
                Err(KernelStatus::InvalidDescriptor));
        }
        let request = CapInvokeRequest { target: RawHandle::new(4, 9, HandleType::File).unwrap(),
            control, deadline: AbsoluteDeadline::new(120, 7), inline_words: [0x4000, 480],
            descriptor: RawHandle::INVALID };
        assert_eq!(validate_content_request(request), Err(KernelStatus::WrongHandleType));
    }

    #[test]
    fn observation_intrinsic_decoder_and_complete_codec_are_exact() {
        use crate::kernel_abi::*;
        let source = RawHandle::new(4, 9, HandleType::Source).unwrap();
        let control = CapInvokeControl::new(SOURCE_OPERATION_READ_OBSERVATION,
            InvokeMode::Blocking, 2, 0).unwrap();
        let words = [source.raw(), control.raw(), 120, 7, 0x4000, OBSERVATION_BYTES as u64, 0];
        assert!(matches!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words }),
            Ok(DecodedKernelRequest::CapInvoke(_))));
        for (index, value) in [(3, 0), (4, 0), (4, u64::MAX - 199),
            (5, 0), (5, 199), (5, 201), (6, RawHandle::new(8, 1, HandleType::Buffer).unwrap().raw())] {
            let mut invalid = words;
            invalid[index] = value;
            assert_eq!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words: invalid }),
                Err(KernelStatus::InvalidDescriptor));
        }
        for (mode, count, attachments) in [(InvokeMode::Start, 2, 0),
            (InvokeMode::Receive, 2, 0), (InvokeMode::Blocking, 1, 0),
            (InvokeMode::Blocking, 0, 0), (InvokeMode::Blocking, 2, 1)] {
            let mut invalid = words;
            invalid[1] = CapInvokeControl::new(SOURCE_OPERATION_READ_OBSERVATION,
                mode, count, attachments).unwrap().raw();
            assert_eq!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words: invalid }),
                Err(KernelStatus::InvalidDescriptor));
        }
        let mut unknown = words;
        unknown[1] = CapInvokeControl::new(OperationId(3), InvokeMode::Blocking, 2, 0).unwrap().raw();
        assert_eq!(decode_request(KernelCall::CapInvoke as u64, TrapRequestWords { words: unknown }),
            Err(KernelStatus::UnsupportedOperation));
        let observation = Observation { content: binding(), seal_generation: 17 };
        let mut output = [0; OBSERVATION_BYTES];
        observation.encode(&mut output).unwrap();
        assert_eq!(Observation::decode(&output), Ok(observation));
        output[CONTENT_BINDING_BYTES..].fill(0);
        assert_eq!(Observation::decode(&output), Err(KernelStatus::InvalidDescriptor));
    }

    fn binding() -> ContentBinding {
        ContentBinding {
            store_id: [1; 32],
            publication: NodePublication {
                revision: [2; 32],
                winner_record_id: [3; 32],
                ref_sequence: 4,
            },
            trust_epoch: 5,
            object_index: 0,
            kind: ObjectKind::NativeElf,
            object_hash: [6; 32],
            byte_length: 4097,
            maximum_permissions: PERMISSION_READ,
        }
    }

    #[test]
    fn whole_object_binding_rejects_writable_maximum_reserved_bytes_and_partial_observation() {
        let value = binding();
        assert_eq!(value.page_count(), 2);
        assert_eq!(value.page_bytes(0), Ok(4096));
        assert_eq!(value.page_bytes(1), Ok(1));
        assert_eq!(value.page_bytes(2), Err(KernelStatus::InvalidDescriptor));
        let mut bytes = [0; CONTENT_BINDING_BYTES];
        value.encode(&mut bytes).unwrap();
        assert_eq!(ContentBinding::decode(&bytes), Ok(value));
        // NativeElf does not silently grant execute; the explicit field remains read-only.
        assert_eq!(
            ContentBinding::decode(&bytes).unwrap().maximum_permissions,
            PERMISSION_READ
        );
        for permission in [0u64, 2, 3, 4, 7, u64::MAX] {
            let mut altered = bytes;
            altered[184..192].copy_from_slice(&permission.to_le_bytes());
            assert_eq!(
                ContentBinding::decode(&altered),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        bytes[12] = 1;
        assert_eq!(
            ContentBinding::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            Observation::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            ContentBinding {
                byte_length: u64::MAX,
                ..value
            }
            .validate(),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            ContentBinding {
                object_index: crate::package_manifest::MAX_COUNTS[0] as u64,
                ..value
            }
            .validate(),
            Err(KernelStatus::InvalidDescriptor)
        );
    }
}
