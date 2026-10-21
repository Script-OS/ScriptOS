//! B3 OwnCall request bytes for the first Package/RawStore consumers.
//!
//! This codec authenticates nothing. Binding, origin, grant and budget are observations of the
//! source kernel; only a protected channel and both kernels' admission can make them trustworthy.
//! No Process, Endpoint, Reply or Buffer handle crosses this format. A receiver must prepare its
//! own Invocation and Borrow Buffer before constructing a local service envelope.

use crate::kernel_abi::{AbsoluteDeadline, OperationId, ReceivedCallerIdentity};
use crate::{package_catalog_service as catalog, raw_store_service as raw};

pub mod binding;
pub mod terminal;

pub const MAGIC: [u8; 8] = *b"SOSLWR01";
pub const VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 384;
pub const MAX_DESCRIPTOR_WORDS: usize = 13;
pub const MAX_COPY_BYTES: usize = raw::RAW_STORE_SERVICE_MAX_CHUNK_BYTES as usize;
// WriteObjectChunk is the largest supported frame: two inline and two descriptor words.
pub const MAX_REQUEST_BYTES: usize = HEADER_BYTES + 32 + MAX_COPY_BYTES;

/// Instance identities are scoped by this machine epoch and channel generation. A kernel
/// revision is an exact artifact digest; a generation is an incarnation, not a handle token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelInstance {
    pub workspace_id: u64,
    pub workspace_generation: u32,
    pub kernel_generation: u64,
    pub kernel_revision: [u8; 32],
}

impl KernelInstance {
    fn is_well_formed(self) -> bool {
        self.workspace_id != 0
            && self.workspace_generation != 0
            && self.kernel_generation != 0
            && self.kernel_revision != [0; 32]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestBinding {
    pub machine_epoch: u64,
    pub channel_generation: u64,
    pub sequence: u64,
    pub export_id: u64,
    pub export_generation: u64,
    pub source: KernelInstance,
    pub destination: KernelInstance,
}

impl RequestBinding {
    fn is_well_formed(self) -> bool {
        self.machine_epoch != 0
            && self.channel_generation != 0
            && self.sequence != 0
            && self.export_id != 0
            && self.export_generation != 0
            && self.source.is_well_formed()
            && self.destination.is_well_formed()
            && self.source.workspace_id != self.destination.workspace_id
    }
}

/// The sole attachment in these interfaces is an Ordinary RW Borrow for this call's lifetime.
/// Input means WriteObjectChunk; all other Buffer operations return bytes. The direction and
/// size are derived from the typed operation, never selected by a wire rights/mode field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorrowCopy {
    None,
    Input { bytes: u64 },
    Output { bytes: u64 },
}

impl BorrowCopy {
    const fn tag(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Input { .. } => 1,
            Self::Output { .. } => 2,
        }
    }

    pub const fn bytes(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Input { bytes } | Self::Output { bytes } => bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Version,
    Reserved,
    Binding,
    Identity,
    Shape,
    UnsupportedOperation,
    Copy,
    Output,
}

/// Owned bounded metadata plus borrowed copy bytes. Decoding does not allocate or mint a local
/// object. Call and audit numbers remain in the source instance's namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request<'a> {
    pub binding: RequestBinding,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation: OperationId,
    pub call_slot: u32,
    pub call_generation: u32,
    pub audit_trace_epoch: u32,
    pub audit_trace_sequence: u64,
    pub deadline: AbsoluteDeadline,
    pub origin: ReceivedCallerIdentity,
    pub invocation_grant: [u8; 32],
    /// CPU ticks, resident pages, IO bytes and IO queue entries, in that order. These source
    /// reservations neither charge the destination nor refund either side.
    pub budget: [u64; 4],
    pub inline_count: u8,
    pub descriptor_word_count: u8,
    pub inline_words: [u64; 2],
    pub descriptor_words: [u64; MAX_DESCRIPTOR_WORDS],
    pub copy: BorrowCopy,
    pub input: &'a [u8],
}

/// Derive one admitted service's bounded copy and normalize its Buffer offset to zero. The
/// returned source offset belongs in the source's existing Buffer/custody record, not the wire.
/// This checks transport shape; the original typed service decoder still checks business fields.
pub fn normalize_request_words(
    interface_id: [u64; 2],
    interface_revision: u32,
    operation: OperationId,
    inline_count: u8,
    descriptor_word_count: u8,
    attachment_count: u8,
    words: &mut [u64; MAX_DESCRIPTOR_WORDS],
) -> Result<(BorrowCopy, u64), Error> {
    let (inline, descriptors, offset, copy) = if interface_id == catalog::INTERFACE_ID
        && interface_revision == catalog::INTERFACE_REVISION
    {
        match operation {
            catalog::DESCRIBE_CATALOG => (
                0,
                1,
                Some(0),
                BorrowCopy::Output {
                    bytes: catalog::WINDOW_BYTES as u64,
                },
            ),
            catalog::READ_CATALOG_RANGE => (0, 3, Some(2), BorrowCopy::Output { bytes: words[1] }),
            catalog::READ_RECORD_RANGE | catalog::READ_PROVENANCE_RANGE => {
                (0, 7, Some(6), BorrowCopy::Output { bytes: words[5] })
            }
            catalog::READ_CONTENT_RANGE => (0, 8, Some(7), BorrowCopy::Output { bytes: words[6] }),
            _ => return Err(Error::UnsupportedOperation),
        }
    } else if interface_id == raw::RAW_STORE_SERVICE_INTERFACE_ID
        && interface_revision == raw::RAW_STORE_SERVICE_INTERFACE_REVISION
    {
        match operation {
            raw::RAW_STORE_OPERATION_DESCRIBE_SESSION => (
                0,
                1,
                Some(0),
                BorrowCopy::Output {
                    bytes: raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
                },
            ),
            raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE => {
                (0, 7, Some(6), BorrowCopy::Output { bytes: words[5] })
            }
            raw::RAW_STORE_OPERATION_READ_REF => (
                0,
                5,
                Some(4),
                BorrowCopy::Output {
                    bytes: raw::RAW_STORE_REF_OBSERVATION_BYTES as u64,
                },
            ),
            raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY | raw::RAW_STORE_OPERATION_PROBE_READY => {
                (0, 0, None, BorrowCopy::None)
            }
            raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT => (2, 4, None, BorrowCopy::None),
            raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK => {
                (2, 2, Some(1), BorrowCopy::Input { bytes: words[0] })
            }
            raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT => (1, 0, None, BorrowCopy::None),
            raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF => (1, 13, None, BorrowCopy::None),
            _ => return Err(Error::UnsupportedOperation),
        }
    } else {
        return Err(Error::UnsupportedOperation);
    };
    if inline_count != inline
        || descriptor_word_count != descriptors
        || attachment_count != u8::from(offset.is_some())
        || words[descriptors as usize..].iter().any(|word| *word != 0)
    {
        return Err(Error::Shape);
    }
    let bytes = copy.bytes();
    let maximum = if interface_id == catalog::INTERFACE_ID {
        catalog::WINDOW_BYTES as u64
    } else {
        MAX_COPY_BYTES as u64
    };
    if offset.is_some() && (bytes == 0 || bytes > maximum) {
        return Err(Error::Copy);
    }
    let source_offset = match offset {
        Some(index) => {
            let offset = words[index];
            offset.checked_add(bytes).ok_or(Error::Copy)?;
            words[index] = 0;
            offset
        }
        None => 0,
    };
    Ok((copy, source_offset))
}

impl Request<'_> {
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_metadata()?;
        let input_bytes = match self.copy {
            BorrowCopy::Input { bytes } => bytes as usize,
            BorrowCopy::None | BorrowCopy::Output { .. } => 0,
        };
        if self.input.len() != input_bytes {
            return Err(Error::Copy);
        }
        Ok(())
    }

    // Terminal correlation needs the immutable metadata, without retaining request input bytes
    // after their bounded copy. Request encoding/decoding still checks the complete input.
    fn validate_metadata(&self) -> Result<(), Error> {
        if !self.binding.is_well_formed() {
            return Err(Error::Binding);
        }
        if !self.origin.is_well_formed()
            || self.origin.workspace_id != self.binding.source.workspace_id
            || self.origin.workspace_generation != self.binding.source.workspace_generation
            || (self.origin.subject_kind == crate::kernel_abi::ReceivedSubjectKind::BootRoot
                && self.origin.issuer_revision != self.binding.source.kernel_generation)
        {
            return Err(Error::Identity);
        }
        if self.call_generation == 0
            || self.audit_trace_epoch == 0
            || self.audit_trace_epoch != self.deadline.clock_epoch
            || self.audit_trace_sequence == 0
            || !self.deadline.is_well_formed()
            || self.deadline.clock_epoch == 0
            || self.invocation_grant == [0; 32]
            || self.budget[0] == 0
            || self.inline_count > 2
            || self.descriptor_word_count as usize > MAX_DESCRIPTOR_WORDS
            || self.inline_words[self.inline_count as usize..]
                .iter()
                .any(|v| *v != 0)
        {
            return Err(Error::Shape);
        }
        let mut words = self.descriptor_words;
        let (copy, offset) = normalize_request_words(
            self.interface_id,
            self.interface_revision,
            self.operation,
            self.inline_count,
            self.descriptor_word_count,
            u8::from(self.copy != BorrowCopy::None),
            &mut words,
        )?;
        if offset != 0 || words != self.descriptor_words || copy != self.copy {
            return Err(Error::Copy);
        }
        Ok(())
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.validate()?;
        let total = HEADER_BYTES
            + 8 * (self.inline_count as usize + self.descriptor_word_count as usize)
            + self.input.len();
        let out = output.get_mut(..total).ok_or(Error::Output)?;
        out.fill(0);
        out[..8].copy_from_slice(&MAGIC);
        out[8..10].copy_from_slice(&VERSION.to_le_bytes());
        out[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
        put32(out, 12, total as u32);
        for (offset, value) in [
            (16, self.binding.machine_epoch),
            (24, self.binding.channel_generation),
            (32, self.binding.sequence),
            (40, self.binding.export_id),
            (48, self.binding.export_generation),
        ] {
            put64(out, offset, value);
        }
        put_instance(out, 56, self.binding.source);
        put_instance(out, 112, self.binding.destination);
        put64(out, 168, self.interface_id[0]);
        put64(out, 176, self.interface_id[1]);
        put32(out, 184, self.interface_revision);
        put32(out, 188, self.operation.0);
        put32(out, 192, self.call_slot);
        put32(out, 196, self.call_generation);
        put32(out, 200, self.audit_trace_epoch);
        put64(out, 208, self.audit_trace_sequence);
        put32(out, 216, self.deadline.clock_epoch);
        put64(out, 224, self.deadline.ticks);
        out[232..288].copy_from_slice(&self.origin.to_le_bytes());
        out[288..320].copy_from_slice(&self.invocation_grant);
        for (index, value) in self.budget.iter().enumerate() {
            put64(out, 320 + 8 * index, *value);
        }
        out[352] = self.inline_count;
        out[353] = self.descriptor_word_count;
        out[354] = self.copy.tag();
        put64(out, 360, self.copy.bytes());
        let mut offset = HEADER_BYTES;
        for words in [
            &self.inline_words[..self.inline_count as usize],
            &self.descriptor_words[..self.descriptor_word_count as usize],
        ] {
            for word in words {
                put64(out, offset, *word);
                offset += 8;
            }
        }
        out[offset..].copy_from_slice(self.input);
        Ok(total)
    }
}

impl<'a> Request<'a> {
    /// Consume receiver-local, kernel-prepared envelope facts with the original typed decoder.
    /// This does not create that envelope or authenticate its origin, and source call/Endpoint
    /// numbers are deliberately not compared with the receiver's local object numbers.
    pub fn package_request(
        &self,
        local: crate::kernel_abi::ReceivedInvocationEnvelope,
    ) -> Result<catalog::Request, Error> {
        self.require_local_words(local)?;
        if self.interface_id != catalog::INTERFACE_ID {
            return Err(Error::UnsupportedOperation);
        }
        catalog::Request::decode(local).map_err(|_| Error::Shape)
    }

    pub fn raw_request(
        &self,
        local: crate::kernel_abi::ReceivedInvocationEnvelope,
    ) -> Result<raw::RawStoreEndpointRequest, Error> {
        self.require_local_words(local)?;
        if self.interface_id != raw::RAW_STORE_SERVICE_INTERFACE_ID {
            return Err(Error::UnsupportedOperation);
        }
        raw::RawStoreEndpointRequest::decode(local).map_err(|_| Error::Shape)
    }

    fn require_local_words(
        &self,
        local: crate::kernel_abi::ReceivedInvocationEnvelope,
    ) -> Result<(), Error> {
        self.validate()?;
        if !local.is_well_formed()
            || !local.expects_reply
            || local.delegated
            || local.origin != self.origin
            || local.current_sender != self.origin
            || local.interface_revision != self.interface_revision
            || local.operation != self.operation
            || local.inline_count != self.inline_count
            || local.descriptor_word_count != self.descriptor_word_count
            || local.attachment_count != u8::from(self.copy != BorrowCopy::None)
            || local.inline_words != self.inline_words
            || local.descriptor_words[..MAX_DESCRIPTOR_WORDS] != self.descriptor_words
            || local.descriptor_words[MAX_DESCRIPTOR_WORDS..]
                .iter()
                .any(|v| *v != 0)
        {
            return Err(Error::Shape);
        }
        Ok(())
    }

    pub fn decode(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_REQUEST_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != MAGIC
            || bytes[8..10] != VERSION.to_le_bytes()
            || bytes[10..12] != (HEADER_BYTES as u16).to_le_bytes()
        {
            return Err(Error::Version);
        }
        if get32(bytes, 12) as usize != bytes.len() {
            return Err(Error::Length);
        }
        for range in [68..72, 124..128, 204..208, 220..224, 355..360, 368..384] {
            if bytes[range].iter().any(|b| *b != 0) {
                return Err(Error::Reserved);
            }
        }
        let inline_count = bytes[352];
        let descriptor_word_count = bytes[353];
        if inline_count > 2 || descriptor_word_count as usize > MAX_DESCRIPTOR_WORDS {
            return Err(Error::Shape);
        }
        let payload = HEADER_BYTES + 8 * (inline_count as usize + descriptor_word_count as usize);
        if payload > bytes.len() {
            return Err(Error::Length);
        }
        let copy_bytes = get64(bytes, 360);
        let copy = match (bytes[354], copy_bytes) {
            (0, 0) => BorrowCopy::None,
            (1, bytes) => BorrowCopy::Input { bytes },
            (2, bytes) => BorrowCopy::Output { bytes },
            _ => return Err(Error::Copy),
        };
        let mut request = Self {
            binding: RequestBinding {
                machine_epoch: get64(bytes, 16),
                channel_generation: get64(bytes, 24),
                sequence: get64(bytes, 32),
                export_id: get64(bytes, 40),
                export_generation: get64(bytes, 48),
                source: get_instance(bytes, 56),
                destination: get_instance(bytes, 112),
            },
            interface_id: [get64(bytes, 168), get64(bytes, 176)],
            interface_revision: get32(bytes, 184),
            operation: OperationId(get32(bytes, 188)),
            call_slot: get32(bytes, 192),
            call_generation: get32(bytes, 196),
            audit_trace_epoch: get32(bytes, 200),
            audit_trace_sequence: get64(bytes, 208),
            deadline: AbsoluteDeadline::new(get64(bytes, 224), get32(bytes, 216)),
            origin: ReceivedCallerIdentity::from_le_bytes(bytes[232..288].try_into().unwrap())
                .ok_or(Error::Identity)?,
            invocation_grant: bytes[288..320].try_into().unwrap(),
            budget: core::array::from_fn(|index| get64(bytes, 320 + 8 * index)),
            inline_count,
            descriptor_word_count,
            inline_words: [0; 2],
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS],
            copy,
            input: &bytes[payload..],
        };
        let mut offset = HEADER_BYTES;
        for words in [
            &mut request.inline_words[..inline_count as usize],
            &mut request.descriptor_words[..descriptor_word_count as usize],
        ] {
            for word in words {
                *word = get64(bytes, offset);
                offset += 8;
            }
        }
        request.validate()?;
        Ok(request)
    }

    /// Exact comparison is data checking only. The caller must obtain `expected` from its live
    /// protected channel/export binding and enforce sequence uniqueness in the original owner.
    pub fn require_binding(self, expected: RequestBinding) -> Result<Self, Error> {
        if self.binding == expected {
            Ok(self)
        } else {
            Err(Error::Binding)
        }
    }
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn get32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn get64(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
fn put_instance(bytes: &mut [u8], at: usize, instance: KernelInstance) {
    put64(bytes, at, instance.workspace_id);
    put32(bytes, at + 8, instance.workspace_generation);
    put64(bytes, at + 16, instance.kernel_generation);
    bytes[at + 24..at + 56].copy_from_slice(&instance.kernel_revision);
}
fn get_instance(bytes: &[u8], at: usize) -> KernelInstance {
    KernelInstance {
        workspace_id: get64(bytes, at),
        workspace_generation: get32(bytes, at + 8),
        kernel_generation: get64(bytes, at + 16),
        kernel_revision: bytes[at + 24..at + 56].try_into().unwrap(),
    }
}

#[cfg(test)]
#[path = "local_workspace_channel_tests.rs"]
mod tests;
