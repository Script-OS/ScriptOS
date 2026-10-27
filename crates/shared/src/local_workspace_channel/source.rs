//! Bounded bytes from a retained sealed Source, correlated with its original AcquireSource.
//! Parsing neither transfers custody nor mints a Source. The target MM must finish the local
//! whole-object import before the original Invocation can return a local Source capability.

use super::{get32, get64, put32, put64, BorrowCopy, Error, Request, MAX_COPY_BYTES};
use crate::{package_catalog_service as catalog, sealed_object::{ContentBinding, CONTENT_BINDING_BYTES}};

pub const MAGIC: [u8; 8] = *b"SOSLWS01";
pub const VERSION: u16 = 1;
const CONTENT_OFFSET: usize = 216;
const OFFSET_POSITION: usize = CONTENT_OFFSET + CONTENT_BINDING_BYTES;
pub const HEADER_BYTES: usize = OFFSET_POSITION + 8;
pub const MAX_FRAME_BYTES: usize = HEADER_BYTES + MAX_COPY_BYTES;
const _: () = assert!(MAX_FRAME_BYTES <= super::MAX_REQUEST_BYTES);

/// One canonical range of the same immutable object. The original owner must enforce the next
/// offset, stable content binding, successful target write/seal and the final Move ACK; a valid
/// frame alone is not a terminal result or proof that these bytes came from a real Source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceChunk<'a> {
    pub content: ContentBinding,
    pub offset: u64,
    pub bytes: &'a [u8],
}

impl SourceChunk<'_> {
    pub fn validate(&self, request: &Request<'_>) -> Result<(), Error> {
        if self.bytes.len() != self.output_bytes(request)? { return Err(Error::Copy); }
        Ok(())
    }

    /// Derive the exact range before the original owner copies its retained Source into TX.
    pub fn output_bytes(&self, request: &Request<'_>) -> Result<usize, Error> {
        request.validate_metadata()?;
        self.content.validate().map_err(|_| Error::Shape)?;
        let selected = catalog::Request::AcquireSource {
            revision: self.content.publication.revision,
            object_index: self.content.object_index,
        };
        let words = selected.descriptor_words();
        if request.interface_id != catalog::INTERFACE_ID
            || request.interface_revision != catalog::INTERFACE_REVISION
            || request.operation != catalog::ACQUIRE_SOURCE
            || request.copy != BorrowCopy::None
            || request.descriptor_words[..5] != words[..5]
        {
            return Err(Error::Shape);
        }
        let remaining = self.content.byte_length.checked_sub(self.offset).ok_or(Error::Copy)?;
        if remaining == 0 || self.offset % MAX_COPY_BYTES as u64 != 0 { return Err(Error::Copy); }
        Ok(core::cmp::min(remaining, MAX_COPY_BYTES as u64) as usize)
    }

    /// Check the original owner's acknowledged cursor. The owner must keep the current frame
    /// until ACK and install this result only when that ACK commits. `None` retires the stream;
    /// it cannot be reused as a new first block of the same request.
    pub fn check_continuation(
        &self,
        request: &Request<'_>,
        previous: Option<(ContentBinding, u64)>,
    ) -> Result<Option<(ContentBinding, u64)>, Error> {
        self.validate(request)?;
        if self.offset != previous.map_or(0, |(_, offset)| offset)
            || previous.is_some_and(|(content, _)| content != self.content)
        {
            return Err(Error::Binding);
        }
        Ok((!self.is_last()).then_some((self.content, self.offset + self.bytes.len() as u64)))
    }

    pub fn is_last(&self) -> bool {
        self.offset.checked_add(self.bytes.len() as u64) == Some(self.content.byte_length)
    }

    pub fn encode(&self, request: &Request<'_>, output: &mut [u8]) -> Result<usize, Error> {
        self.validate(request)?;
        let total = HEADER_BYTES + self.bytes.len();
        if output.len() < total { return Err(Error::Output); }
        self.encode_prefix(request, output)?;
        output[HEADER_BYTES..total].copy_from_slice(self.bytes);
        Ok(total)
    }

    /// Write metadata only. The owner stages exactly the derived suffix directly from the
    /// actual Source pages; no temporary chunk array or borrow across transport is needed.
    pub fn encode_prefix(&self, request: &Request<'_>, output: &mut [u8]) -> Result<usize, Error> {
        let total = HEADER_BYTES + self.output_bytes(request)?;
        let out = output.get_mut(..HEADER_BYTES).ok_or(Error::Output)?;
        out.fill(0);
        out[..8].copy_from_slice(&MAGIC);
        out[8..10].copy_from_slice(&VERSION.to_le_bytes());
        out[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
        put32(out, 12, total as u32);
        super::terminal::write_binding(request, out);
        self.content.encode((&mut out[CONTENT_OFFSET..OFFSET_POSITION]).try_into().unwrap())
            .map_err(|_| Error::Shape)?;
        put64(out, OFFSET_POSITION, self.offset);
        Ok(total)
    }
}

impl<'a> SourceChunk<'a> {
    pub fn decode(bytes: &'a [u8], request: &Request<'_>) -> Result<Self, Error> {
        request.validate_metadata()?;
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_FRAME_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != MAGIC || bytes[8..10] != VERSION.to_le_bytes()
            || bytes[10..12] != (HEADER_BYTES as u16).to_le_bytes()
        {
            return Err(Error::Version);
        }
        if get32(bytes, 12) as usize != bytes.len() { return Err(Error::Length); }
        super::terminal::require_binding(bytes, request)?;
        let chunk = Self {
            content: ContentBinding::decode(&bytes[CONTENT_OFFSET..OFFSET_POSITION])
                .map_err(|_| Error::Shape)?,
            offset: get64(bytes, OFFSET_POSITION),
            bytes: &bytes[HEADER_BYTES..],
        };
        chunk.validate(request)?;
        Ok(chunk)
    }
}
