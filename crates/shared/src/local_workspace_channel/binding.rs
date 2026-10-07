//! Kernel-private HiveBase pairing observations. A parsed page grants no export or caller right.
//! The original protected mailbox and its stopped-kernel provenance authenticate the exchange.

use super::{get64, get_instance, put64, put_instance, Error, KernelInstance};

pub const PAGE_BYTES: usize = crate::boot_private_handoff::BOOT_PRIVATE_HANDOFF_PAGE_BYTES;
const MAGIC: [u8; 8] = *b"SOSLWB01";
const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingRequest {
    pub machine_epoch: u64,
    pub local: KernelInstance,
    pub inventory_binding: [u8; 32],
}

impl BindingRequest {
    pub fn validate(self) -> Result<(), Error> {
        if self.machine_epoch == 0
            || !self.local.is_well_formed()
            || self.inventory_binding == [0; 32]
        {
            return Err(Error::Binding);
        }
        Ok(())
    }
}

/// The two instances selected by the protected parent. This is neither an Endpoint export nor
/// evidence that either provider is Ready. Kernel generations are original BootGenerationIds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelBinding {
    pub machine_epoch: u64,
    pub channel_generation: u64,
    pub local: KernelInstance,
    pub peer: KernelInstance,
}

impl ChannelBinding {
    pub fn validate(self) -> Result<(), Error> {
        if self.machine_epoch == 0
            || self.channel_generation == 0
            || !self.local.is_well_formed()
            || !self.peer.is_well_formed()
            || self.local.workspace_id == self.peer.workspace_id
        {
            return Err(Error::Binding);
        }
        Ok(())
    }
}

pub fn encode_request(request: BindingRequest, page: &mut [u8; PAGE_BYTES]) -> Result<(), Error> {
    request.validate()?;
    encode_common(request, page, 1, 0);
    Ok(())
}

pub fn decode_request(page: &[u8]) -> Result<BindingRequest, Error> {
    let (request, kind, status) = decode_common(page)?;
    if kind != 1 || status != 0 || page[120..192].iter().any(|v| *v != 0) {
        return Err(Error::Shape);
    }
    Ok(request)
}

pub fn encode_reply(
    request: BindingRequest,
    binding: Option<ChannelBinding>,
    page: &mut [u8; PAGE_BYTES],
) -> Result<(), Error> {
    request.validate()?;
    if let Some(binding) = binding {
        binding.validate()?;
        if binding.machine_epoch != request.machine_epoch || binding.local != request.local {
            return Err(Error::Binding);
        }
    }
    encode_common(request, page, 2, if binding.is_some() { 2 } else { 1 });
    if let Some(binding) = binding {
        put64(page, 120, binding.channel_generation);
        put_instance(page, 128, binding.peer);
    }
    Ok(())
}

pub fn decode_reply(
    page: &[u8],
    expected: BindingRequest,
) -> Result<Option<ChannelBinding>, Error> {
    expected.validate()?;
    let (request, kind, status) = decode_common(page)?;
    if kind != 2 || request != expected {
        return Err(Error::Binding);
    }
    match status {
        1 if page[120..192].iter().all(|v| *v == 0) => Ok(None),
        2 => {
            let binding = ChannelBinding {
                machine_epoch: request.machine_epoch,
                channel_generation: get64(page, 120),
                local: request.local,
                peer: get_instance(page, 128),
            };
            binding.validate()?;
            Ok(Some(binding))
        }
        _ => Err(Error::Shape),
    }
}

fn encode_common(request: BindingRequest, page: &mut [u8; PAGE_BYTES], kind: u16, status: u16) {
    page.fill(0);
    page[..8].copy_from_slice(&MAGIC);
    page[8..10].copy_from_slice(&VERSION.to_le_bytes());
    page[10..12].copy_from_slice(&kind.to_le_bytes());
    page[12..14].copy_from_slice(&status.to_le_bytes());
    put64(page, 16, request.machine_epoch);
    put_instance(page, 24, request.local);
    page[88..120].copy_from_slice(&request.inventory_binding);
}

fn decode_common(page: &[u8]) -> Result<(BindingRequest, u16, u16), Error> {
    if page.len() != PAGE_BYTES {
        return Err(Error::Length);
    }
    if page[..8] != MAGIC || page[8..10] != VERSION.to_le_bytes() {
        return Err(Error::Version);
    }
    if [14..16, 36..40, 80..88, 140..144, 184..PAGE_BYTES]
        .iter()
        .any(|range| page[range.clone()].iter().any(|v| *v != 0))
    {
        return Err(Error::Reserved);
    }
    let request = BindingRequest {
        machine_epoch: get64(page, 16),
        local: get_instance(page, 24),
        inventory_binding: page[88..120].try_into().unwrap(),
    };
    request.validate()?;
    Ok((
        request,
        u16::from_le_bytes(page[10..12].try_into().unwrap()),
        u16::from_le_bytes(page[12..14].try_into().unwrap()),
    ))
}

#[cfg(test)]
#[path = "binding_tests.rs"]
mod tests;
