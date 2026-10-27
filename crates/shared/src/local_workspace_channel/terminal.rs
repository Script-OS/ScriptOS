//! B3 terminal bytes. Parsing does not complete an Invocation or restore Buffer custody.
//! The original owners must authenticate ingress, retain the request and commit the terminal.

use super::{get32, get64, get_instance, put32, put64, put_instance, BorrowCopy, Error, Request};
use crate::kernel_abi::{
    InvocationDescriptorHeader, InvocationResultEnvelope, KernelStatus, OperationId,
    INVOCATION_RESULT_ENVELOPE_HEADER_BYTES,
};
use crate::{package_catalog_service as catalog, raw_store_service as raw, terminal_service as terminal};

pub const MAGIC: [u8; 8] = *b"SOSLWT01";
pub const VERSION: u16 = 1;
const RESULT_OFFSET: usize = 216;
pub const HEADER_BYTES: usize = RESULT_OFFSET + INVOCATION_RESULT_ENVELOPE_HEADER_BYTES;
pub const MAX_TERMINAL_BYTES: usize = HEADER_BYTES + super::MAX_COPY_BYTES;
const _: () = assert!(MAX_TERMINAL_BYTES <= super::MAX_REQUEST_BYTES);

/// Write the existing request correlation fields into their terminal-header positions.
/// The caller initializes the header and guarantees the fixed header length.
pub(super) fn write_binding(request: &Request<'_>, out: &mut [u8]) {
    for (at, value) in [
        (16, request.binding.machine_epoch),
        (24, request.binding.channel_generation),
        (32, request.binding.sequence),
        (40, request.binding.export_id),
        (48, request.binding.export_generation),
    ] {
        put64(out, at, value);
    }
    put_instance(out, 56, request.binding.source);
    put_instance(out, 112, request.binding.destination);
    put64(out, 168, request.interface_id[0]);
    put64(out, 176, request.interface_id[1]);
    put32(out, 184, request.interface_revision);
    put32(out, 188, request.operation.0);
    put32(out, 192, request.call_slot);
    put32(out, 196, request.call_generation);
    put32(out, 200, request.audit_trace_epoch);
    put64(out, 208, request.audit_trace_sequence);
}

/// Check reserved bytes and require an exact echo of the original request binding.
/// The caller guarantees the fixed header length.
pub(super) fn require_binding(bytes: &[u8], request: &Request<'_>) -> Result<(), Error> {
    for range in [68..72, 124..128, 204..208] {
        if bytes[range].iter().any(|v| *v != 0) {
            return Err(Error::Reserved);
        }
    }
    if [
        get64(bytes, 16),
        get64(bytes, 24),
        get64(bytes, 32),
        get64(bytes, 40),
        get64(bytes, 48),
    ] != [
        request.binding.machine_epoch,
        request.binding.channel_generation,
        request.binding.sequence,
        request.binding.export_id,
        request.binding.export_generation,
    ] || get_instance(bytes, 56) != request.binding.source
        || get_instance(bytes, 112) != request.binding.destination
        || [get64(bytes, 168), get64(bytes, 176)] != request.interface_id
        || get32(bytes, 184) != request.interface_revision
        || get32(bytes, 188) != request.operation.0
        || get32(bytes, 192) != request.call_slot
        || get32(bytes, 196) != request.call_generation
        || get32(bytes, 200) != request.audit_trace_epoch
        || get64(bytes, 208) != request.audit_trace_sequence
    {
        return Err(Error::Binding);
    }
    Ok(())
}

/// Attachment-free terminal observation plus exact copied output. The result is the existing
/// TakeResult envelope, including separate transport/provider/delivery statuses. No handle,
/// custody receipt, cancellation request or ACK authority is encoded here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terminal<'a> {
    pub result: InvocationResultEnvelope,
    pub output: &'a [u8],
}

impl Terminal<'_> {
    /// Check wire shape and copy length against the retained original request. Business scalar
    /// relations and copied observation contents still need their original typed decoders.
    pub fn validate(&self, request: &Request<'_>) -> Result<(), Error> {
        if self.output.len() != self.output_bytes(request)? {
            return Err(Error::Copy);
        }
        Ok(())
    }

    /// Derive the exact successful output length from the typed result before copying bytes.
    pub fn output_bytes(&self, request: &Request<'_>) -> Result<usize, Error> {
        request.validate_metadata()?;
        let result = self.result;
        if !result.is_well_formed()
            || result.result_attachment_count != 0
            || result.delivered_attachment_count != 0
            || result.delivery_status != KernelStatus::Success
        {
            return Err(Error::Shape);
        }
        // Source success needs the real target-MM import and a local result capability.
        if request.interface_id == catalog::INTERFACE_ID
            && request.operation == catalog::ACQUIRE_SOURCE
            && result.transport_status == KernelStatus::Success && result.provider_status == 0
        {
            return Err(Error::Shape);
        }
        let copied = if result.transport_status != KernelStatus::Success {
            0
        } else {
            let status_is_known = if request.interface_id == terminal::INTERFACE_ID {
                terminal::Status::from_raw(result.provider_status).is_some()
            } else if request.interface_id == catalog::INTERFACE_ID {
                catalog::Status::from_raw(result.provider_status).is_some()
            } else {
                raw::RawStoreProviderStatus::from_raw(result.provider_status).is_some()
            };
            if !status_is_known || (result.provider_status != 0 && result.inline_words != [0, 0]) {
                return Err(Error::Shape);
            }
            match (result.provider_status, request.copy) {
                (0, BorrowCopy::Output { bytes }) => {
                    let copied = if request.interface_id == terminal::INTERFACE_ID {
                        if request.operation != terminal::READ_INPUT { return Ok(0); }
                        result.inline_words[1]
                    } else if request.interface_id == catalog::INTERFACE_ID
                        && request.operation == catalog::DESCRIBE_CATALOG
                    {
                        result.inline_words[0]
                    } else {
                        result.inline_words[1]
                    };
                    if copied > bytes {
                        return Err(Error::Copy);
                    }
                    copied
                }
                _ => 0,
            }
        };
        usize::try_from(copied).map_err(|_| Error::Copy)
    }

    pub fn encode(&self, request: &Request<'_>, output: &mut [u8]) -> Result<usize, Error> {
        self.validate(request)?;
        if output.len() < HEADER_BYTES + self.output.len() { return Err(Error::Output); }
        let total = self.encode_prefix(request, output)?;
        output[HEADER_BYTES..total].copy_from_slice(self.output);
        Ok(total)
    }

    /// Encode only the terminal metadata; its already-staged output follows in the TX frame.
    pub fn encode_prefix(&self, request: &Request<'_>, output: &mut [u8]) -> Result<usize, Error> {
        let copied = self.output_bytes(request)?;
        let total = HEADER_BYTES + copied;
        let out = output.get_mut(..HEADER_BYTES).ok_or(Error::Output)?;
        out.fill(0);
        out[..8].copy_from_slice(&MAGIC);
        out[8..10].copy_from_slice(&VERSION.to_le_bytes());
        out[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
        put32(out, 12, total as u32);
        write_binding(request, out);
        // Validation above fixes a canonical attachment-free envelope of exactly 48 bytes.
        self.result
            .encode(&mut out[RESULT_OFFSET..HEADER_BYTES])
            .map_err(|_| Error::Shape)?;
        Ok(total)
    }

    /// Compose with the original local typed request. Only its Buffer offset is normalized for
    /// comparison; its original Buffer handle and business fields go to the original decoder.
    /// Handle validity here remains syntax: actual custody belongs to the enclosing owner.
    pub fn package_reply(
        &self,
        request: &Request<'_>,
        local: catalog::Request,
    ) -> Result<catalog::Reply, catalog::Error> {
        self.validate(request).map_err(|_| catalog::Error::Shape)?;
        if !local.is_canonical() {
            return Err(catalog::Error::Shape);
        }
        let mut words = [0; super::MAX_DESCRIPTOR_WORDS];
        let count = local.descriptor_word_count() as usize;
        words[..count].copy_from_slice(&local.descriptor_words()[..count]);
        require_local_request_words(
            request,
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            local.operation(),
            0,
            local.descriptor_word_count(),
            u8::from(!matches!(local, catalog::Request::AcquireSource { .. })),
            [0, 0],
            words,
        )
        .map_err(|_| catalog::Error::Shape)?;
        catalog::Reply::decode(local, self.result)
    }

    pub fn raw_reply(
        &self,
        request: &Request<'_>,
        local: raw::RawStoreEndpointRequest,
    ) -> Result<raw::RawStoreServiceReply, raw::RawStoreServiceProtocolError> {
        self.validate(request)
            .map_err(|_| raw::RawStoreServiceProtocolError::NonCanonicalReply)?;
        // Reuse the original request encoder's words; do not duplicate its operation schema or
        // construct a received envelope/Buffer handle to satisfy the typed decoder.
        if !local.is_canonical() {
            return Err(raw::RawStoreServiceProtocolError::InvalidShape);
        }
        let mut words = [0; super::MAX_DESCRIPTOR_WORDS];
        // The original descriptor encoder intentionally returns None for scalar-only calls.
        if local.descriptor_word_count() != 0 {
            let encoded = local
                .encode_buffer_descriptor(request.deadline)
                .ok_or(raw::RawStoreServiceProtocolError::InvalidShape)?;
            for (index, word) in words
                .iter_mut()
                .take(local.descriptor_word_count() as usize)
                .enumerate()
            {
                *word = get64(
                    encoded.as_ref(),
                    InvocationDescriptorHeader::BYTE_LEN + index * 8,
                );
            }
        }
        require_local_request_words(
            request,
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            local.operation(),
            local.inline_count(),
            local.descriptor_word_count(),
            local.attachment_count(),
            local.inline_words(),
            words,
        )
        .map_err(|_| raw::RawStoreServiceProtocolError::InvalidShape)?;
        raw::RawStoreServiceReply::decode(local, self.result)
    }

    pub fn terminal_reply(
        &self,
        request: &Request<'_>,
    ) -> Result<terminal::Reply, terminal::Error> {
        self.validate(request).map_err(|_| terminal::Error::Shape)?;
        if request.interface_id != terminal::INTERFACE_ID
            || request.interface_revision != terminal::INTERFACE_REVISION
        {
            return Err(terminal::Error::Shape);
        }
        terminal::Reply::decode(request.terminal_request().map_err(|_| terminal::Error::Shape)?, self.result)
    }
}

impl<'a> Terminal<'a> {
    /// Every correlation field must echo the expected original request. A repeated frame still
    /// parses: sequence uniqueness, one terminal winner and ACK retirement belong to its owner.
    pub fn decode(bytes: &'a [u8], request: &Request<'_>) -> Result<Self, Error> {
        request.validate_metadata()?;
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_TERMINAL_BYTES {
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
        require_binding(bytes, request)?;
        let terminal = Self {
            result: InvocationResultEnvelope::decode(&bytes[RESULT_OFFSET..HEADER_BYTES])
                .map_err(|_| Error::Shape)?,
            output: &bytes[HEADER_BYTES..],
        };
        terminal.validate(request)?;
        Ok(terminal)
    }
}

fn require_local_request_words(
    request: &Request<'_>,
    interface: [u64; 2],
    revision: u32,
    operation: OperationId,
    inline_count: u8,
    descriptor_count: u8,
    attachment_count: u8,
    inline: [u64; 2],
    mut words: [u64; super::MAX_DESCRIPTOR_WORDS],
) -> Result<(), Error> {
    let (copy, _) = super::normalize_request_words(
        interface,
        revision,
        operation,
        inline_count,
        descriptor_count,
        attachment_count,
        &mut words,
    )?;
    if request.interface_id != interface
        || request.interface_revision != revision
        || request.operation != operation
        || request.inline_count != inline_count
        || request.descriptor_word_count != descriptor_count
        || request.inline_words != inline
        || request.descriptor_words != words
        || request.copy != copy
    {
        return Err(Error::Shape);
    }
    Ok(())
}
