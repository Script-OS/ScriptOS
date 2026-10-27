//! Kernel-private HiveBase pairing observations. A parsed page grants no export or caller right.
//! The original protected mailbox and its stopped-kernel provenance authenticate the exchange.

use super::{get32, get64, get_instance, put32, put64, put_instance, Error, KernelInstance};
use crate::kernel_abi::{ReceivedCallerIdentity, ReceivedSubjectKind};

pub const PAGE_BYTES: usize = crate::boot_private_handoff::BOOT_PRIVATE_HANDOFF_PAGE_BYTES;
const MAGIC: [u8; 8] = *b"SOSLWB01";
const VERSION: u16 = 4;
const EXPORT_BYTES: usize = 160;
const LOCAL_EXPORTS: usize = 192;
const PEER_EXPORTS: usize = LOCAL_EXPORTS + 4 * EXPORT_BYTES;
const STARTUP: usize = PEER_EXPORTS + 4 * EXPORT_BYTES;
const USED_BYTES: usize = STARTUP + 32;

pub type EndpointAdvertisements = [Option<EndpointAdvertisement>; 4];
pub const NO_ADVERTISEMENTS: EndpointAdvertisements = [None; 4];

/// A protected source kernel's current publication observation. This is not an import grant,
/// export permit, local Process reference, or promise that the provider remains alive. Every RPC
/// must still join the original source and destination authorities under their own gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointAdvertisement {
    /// Fixed M1 service selector: 1 Package, 2 RawStore, 3 reserved admission, 4 Terminal.
    pub export_id: u64,
    /// Opaque original Endpoint slot/generation projection, never a receiver ObjectRef.
    pub export_generation: u64,
    pub endpoint_epoch: u64,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
    pub policy_set_digest: [u8; 32],
    pub provider: ReceivedCallerIdentity,
    /// Finite first-transport subset; this does not grant any operation to an importer.
    pub operation_mask: u64,
}

impl EndpointAdvertisement {
    pub fn validate(self, instance: KernelInstance, index: usize) -> Result<(), Error> {
        let (interface, revision, operations, mask) = match index {
            0 => (
                crate::package_catalog_service::INTERFACE_ID,
                crate::package_catalog_service::INTERFACE_REVISION,
                crate::package_catalog_service::OPERATION_SET_ID,
                super::PACKAGE_PEER_OPERATION_MASK,
            ),
            1 => (
                crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                crate::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
                super::RAW_STORE_PEER_OPERATION_MASK,
            ),
            3 => (
                crate::terminal_service::INTERFACE_ID,
                crate::terminal_service::INTERFACE_REVISION,
                crate::terminal_service::OPERATION_SET_ID,
                63,
            ),
            _ => return Err(Error::Shape),
        };
        if index == 2 || self.export_id != index as u64 + 1
            || self.export_generation >> 32 == 0
            || self.endpoint_epoch == 0
            || self.interface_id != interface
            || self.interface_revision != revision
            || self.operation_set_id != operations
            || self.invocation_policy_id == 0
            || self.policy_set_digest == [0; 32]
            || self.operation_mask != mask
        {
            return Err(Error::Shape);
        }
        let provider_kind_matches = if index == 3 {
            self.provider.subject_kind == ReceivedSubjectKind::System
                && self.provider.issuer_kind == crate::kernel_abi::ReceivedIssuerKind::Assembler
                && self.provider.package_instance_id != 0
        } else {
            self.provider.subject_kind == ReceivedSubjectKind::BootRoot
        };
        if !self.provider.is_well_formed()
            || !provider_kind_matches
            || self.provider.workspace_id != instance.workspace_id
            || self.provider.workspace_generation != instance.workspace_generation
            || self.provider.issuer_revision != instance.kernel_generation
        {
            return Err(Error::Identity);
        }
        Ok(())
    }
}

fn validate_exports(
    exports: EndpointAdvertisements,
    instance: KernelInstance,
) -> Result<(), Error> {
    for (index, export) in exports.into_iter().enumerate() {
        if let Some(export) = export {
            export.validate(instance, index)?;
        }
    }
    Ok(())
}

/// Current source-kernel observation, sealed to the enclosing exact KernelInstance. A parsed
/// value is not authority. The current ack cursor may still precede the fixed requested cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupCheckpoint { pub cut: u64, pub acknowledged_cut: u64 }
impl StartupCheckpoint {
    pub const fn durable(self) -> bool { self.cut != 0 && self.acknowledged_cut >= self.cut }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingRequest {
    pub machine_epoch: u64,
    pub local: KernelInstance,
    pub inventory_binding: [u8; 32],
    pub local_exports: EndpointAdvertisements,
    pub local_startup_checkpoint: Option<StartupCheckpoint>,
}

impl BindingRequest {
    pub fn validate(self) -> Result<(), Error> {
        if self.machine_epoch == 0
            || !self.local.is_well_formed()
            || self.inventory_binding == [0; 32]
        {
            return Err(Error::Binding);
        }
        validate_checkpoint(self.local_startup_checkpoint)?;
        validate_exports(self.local_exports, self.local)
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
    pub peer_exports: EndpointAdvertisements,
    pub peer_startup_checkpoint: Option<StartupCheckpoint>,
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
        validate_checkpoint(self.peer_startup_checkpoint)?;
        validate_exports(self.peer_exports, self.peer)
    }
}

pub fn encode_request(request: BindingRequest, page: &mut [u8; PAGE_BYTES]) -> Result<(), Error> {
    request.validate()?;
    encode_common(request, page, 1, 0);
    Ok(())
}

pub fn decode_request(page: &[u8]) -> Result<BindingRequest, Error> {
    let (request, kind, status) = decode_common(page)?;
    if kind != 1
        || status != 0
        || page[120..192].iter().any(|v| *v != 0)
        || page[PEER_EXPORTS..STARTUP].iter().any(|v| *v != 0)
        || page[STARTUP + 16..USED_BYTES].iter().any(|v| *v != 0)
    {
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
        put_exports(page, PEER_EXPORTS, binding.peer_exports);
        put_checkpoint(page, STARTUP + 16, binding.peer_startup_checkpoint);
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
        1 if page[120..192].iter().all(|v| *v == 0)
            && page[PEER_EXPORTS..STARTUP].iter().all(|v| *v == 0)
            && page[STARTUP + 16..USED_BYTES].iter().all(|v| *v == 0) =>
        {
            Ok(None)
        }
        2 => {
            let binding = ChannelBinding {
                machine_epoch: request.machine_epoch,
                channel_generation: get64(page, 120),
                local: request.local,
                peer: get_instance(page, 128),
                peer_exports: get_exports(page, PEER_EXPORTS)?,
                peer_startup_checkpoint: get_checkpoint(page, STARTUP + 16)?,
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
    put_exports(page, LOCAL_EXPORTS, request.local_exports);
    put_checkpoint(page, STARTUP, request.local_startup_checkpoint);
}

fn decode_common(page: &[u8]) -> Result<(BindingRequest, u16, u16), Error> {
    if page.len() != PAGE_BYTES {
        return Err(Error::Length);
    }
    if page[..8] != MAGIC || page[8..10] != VERSION.to_le_bytes() {
        return Err(Error::Version);
    }
    if [
        14..16,
        36..40,
        80..88,
        140..144,
        184..192,
        USED_BYTES..PAGE_BYTES,
    ]
    .iter()
    .any(|range| page[range.clone()].iter().any(|v| *v != 0))
    {
        return Err(Error::Reserved);
    }
    let request = BindingRequest {
        machine_epoch: get64(page, 16),
        local: get_instance(page, 24),
        inventory_binding: page[88..120].try_into().unwrap(),
        local_exports: get_exports(page, LOCAL_EXPORTS)?,
        local_startup_checkpoint: get_checkpoint(page, STARTUP)?,
    };
    request.validate()?;
    Ok((
        request,
        u16::from_le_bytes(page[10..12].try_into().unwrap()),
        u16::from_le_bytes(page[12..14].try_into().unwrap()),
    ))
}

fn put_exports(page: &mut [u8], base: usize, exports: EndpointAdvertisements) {
    for (index, export) in exports.into_iter().enumerate() {
        let Some(export) = export else { continue };
        let at = base + index * EXPORT_BYTES;
        put64(page, at, export.export_id);
        put64(page, at + 8, export.export_generation);
        put64(page, at + 16, export.endpoint_epoch);
        put64(page, at + 24, export.interface_id[0]);
        put64(page, at + 32, export.interface_id[1]);
        put32(page, at + 40, export.interface_revision);
        put64(page, at + 48, export.operation_set_id);
        put64(page, at + 56, export.invocation_policy_id);
        page[at + 64..at + 96].copy_from_slice(&export.policy_set_digest);
        page[at + 96..at + 152].copy_from_slice(&export.provider.to_le_bytes());
        put64(page, at + 152, export.operation_mask);
    }
}

fn get_exports(page: &[u8], base: usize) -> Result<EndpointAdvertisements, Error> {
    let mut exports = NO_ADVERTISEMENTS;
    for (index, slot) in exports.iter_mut().enumerate() {
        let at = base + index * EXPORT_BYTES;
        if get64(page, at) == 0 {
            if page[at..at + EXPORT_BYTES].iter().any(|byte| *byte != 0) {
                return Err(Error::Reserved);
            }
            continue;
        }
        if page[at + 44..at + 48].iter().any(|byte| *byte != 0) {
            return Err(Error::Reserved);
        }
        *slot = Some(EndpointAdvertisement {
            export_id: get64(page, at),
            export_generation: get64(page, at + 8),
            endpoint_epoch: get64(page, at + 16),
            interface_id: [get64(page, at + 24), get64(page, at + 32)],
            interface_revision: get32(page, at + 40),
            operation_set_id: get64(page, at + 48),
            invocation_policy_id: get64(page, at + 56),
            policy_set_digest: page[at + 64..at + 96].try_into().unwrap(),
            provider: ReceivedCallerIdentity::from_le_bytes(
                page[at + 96..at + 152].try_into().unwrap(),
            )
            .ok_or(Error::Identity)?,
            operation_mask: get64(page, at + 152),
        });
    }
    Ok(exports)
}

#[cfg(test)]
#[path = "binding_tests.rs"]
mod tests;

fn validate_checkpoint(checkpoint: Option<StartupCheckpoint>) -> Result<(), Error> {
    if checkpoint.is_some_and(|checkpoint| checkpoint.cut == 0) { Err(Error::Shape) } else { Ok(()) }
}
fn put_checkpoint(page: &mut [u8], offset: usize, value: Option<StartupCheckpoint>) {
    if let Some(value) = value { put64(page, offset, value.cut); put64(page, offset + 8, value.acknowledged_cut); }
}
fn get_checkpoint(page: &[u8], offset: usize) -> Result<Option<StartupCheckpoint>, Error> {
    match (get64(page, offset), get64(page, offset + 8)) {
        (0, 0) => Ok(None), (0, _) => Err(Error::Shape),
        (cut, acknowledged_cut) => Ok(Some(StartupCheckpoint { cut, acknowledged_cut })),
    }
}
