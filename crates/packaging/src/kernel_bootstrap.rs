//! Host-only canonical `KernelBootstrapPlan` v1 encoder.
//!
//! The writer preserves caller mapping order and immediately re-parses its output with the shared
//! authority-free decoder. It does not parse ELF, select placement, sign a generation, or mint a
//! kernel execution fact.

use shared::boot_kernel::{
    KernelBootstrapMappingKind, KernelBootstrapPlanError, KernelBootstrapPlanView,
    HIVEBASE_KERNEL_LOADER_POLICY_REVISION, KERNEL_BOOTSTRAP_ABI_REVISION, KERNEL_BOOTSTRAP_FLAGS,
    KERNEL_BOOTSTRAP_MAPPING_BYTES, KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES,
    KERNEL_BOOTSTRAP_PLAN_MAGIC, KERNEL_BOOTSTRAP_PLAN_VERSION, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION,
};

const PERMISSION_READ: u16 = 1 << 0;
const PERMISSION_WRITE: u16 = 1 << 1;
const PERMISSION_EXECUTE: u16 = 1 << 2;
const NATIVE_RV64_INTEGER: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelBootstrapMappingSpec {
    pub kind: KernelBootstrapMappingKind,
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub placement_group: u32,
    pub relative_offset: u64,
    pub memory_bytes: u64,
    pub alignment: u64,
    pub source_offset: u64,
    pub source_bytes: u64,
    pub guard_low_bytes: u64,
    pub guard_high_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelBootstrapPlanSpec {
    pub kernel_image_bytes_object: u32,
    pub entry_mapping_index: u32,
    pub stack_mapping_index: u32,
    pub page_table_mapping_index: u32,
    pub entry_offset: u64,
    pub initial_sp_top_offset: u64,
    pub kernel_revision_digest: [u8; 32],
    pub mappings: Vec<KernelBootstrapMappingSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelBootstrapPlanEncodeError {
    SizeOverflow,
    Decode(KernelBootstrapPlanError),
}

pub fn encode_kernel_bootstrap_plan(
    spec: &KernelBootstrapPlanSpec,
) -> Result<Vec<u8>, KernelBootstrapPlanEncodeError> {
    let mapping_bytes = spec
        .mappings
        .len()
        .checked_mul(KERNEL_BOOTSTRAP_MAPPING_BYTES)
        .ok_or(KernelBootstrapPlanEncodeError::SizeOverflow)?;
    let total_bytes = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES
        .checked_add(mapping_bytes)
        .ok_or(KernelBootstrapPlanEncodeError::SizeOverflow)?;
    let mapping_count = u32::try_from(spec.mappings.len())
        .map_err(|_| KernelBootstrapPlanEncodeError::SizeOverflow)?;
    let mut bytes = vec![0u8; total_bytes];

    bytes[0..8].copy_from_slice(&KERNEL_BOOTSTRAP_PLAN_MAGIC);
    put_u16(&mut bytes, 8, KERNEL_BOOTSTRAP_PLAN_VERSION);
    put_u16(&mut bytes, 10, KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES as u16);
    put_u32(&mut bytes, 12, KERNEL_BOOTSTRAP_FLAGS);
    put_u16(&mut bytes, 16, KERNEL_BOOTSTRAP_MAPPING_BYTES as u16);
    put_u16(&mut bytes, 18, NATIVE_RV64_INTEGER);
    put_u32(&mut bytes, 20, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION);
    put_u32(&mut bytes, 24, KERNEL_BOOTSTRAP_ABI_REVISION);
    put_u32(&mut bytes, 28, HIVEBASE_KERNEL_LOADER_POLICY_REVISION);
    put_u32(&mut bytes, 32, mapping_count);
    put_u32(&mut bytes, 36, spec.kernel_image_bytes_object);
    put_u32(&mut bytes, 40, spec.entry_mapping_index);
    put_u32(&mut bytes, 44, spec.stack_mapping_index);
    put_u32(&mut bytes, 48, spec.page_table_mapping_index);
    put_u32(&mut bytes, 52, 3);
    put_u64(&mut bytes, 56, spec.entry_offset);
    put_u64(&mut bytes, 64, spec.initial_sp_top_offset);
    bytes[80..112].copy_from_slice(&spec.kernel_revision_digest);

    for (index, mapping) in spec.mappings.iter().enumerate() {
        let offset = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + index * KERNEL_BOOTSTRAP_MAPPING_BYTES;
        let mut permissions = 0;
        permissions |= u16::from(mapping.read) * PERMISSION_READ;
        permissions |= u16::from(mapping.write) * PERMISSION_WRITE;
        permissions |= u16::from(mapping.execute) * PERMISSION_EXECUTE;
        put_u16(&mut bytes, offset, mapping.kind as u16);
        put_u16(&mut bytes, offset + 2, permissions);
        put_u32(&mut bytes, offset + 4, mapping.placement_group);
        put_u64(&mut bytes, offset + 8, mapping.relative_offset);
        put_u64(&mut bytes, offset + 16, mapping.memory_bytes);
        put_u64(&mut bytes, offset + 24, mapping.alignment);
        put_u64(&mut bytes, offset + 32, mapping.source_offset);
        put_u64(&mut bytes, offset + 40, mapping.source_bytes);
        put_u64(&mut bytes, offset + 48, mapping.guard_low_bytes);
        put_u64(&mut bytes, offset + 56, mapping.guard_high_bytes);
    }

    KernelBootstrapPlanView::parse(&bytes).map_err(KernelBootstrapPlanEncodeError::Decode)?;
    Ok(bytes)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_spec() -> KernelBootstrapPlanSpec {
        KernelBootstrapPlanSpec {
            kernel_image_bytes_object: 7,
            entry_mapping_index: 0,
            stack_mapping_index: 2,
            page_table_mapping_index: 3,
            entry_offset: 0,
            initial_sp_top_offset: 8192,
            kernel_revision_digest: [0x31; 32],
            mappings: vec![
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::SealedImage,
                    read: true,
                    write: false,
                    execute: true,
                    placement_group: 0,
                    relative_offset: 0,
                    memory_bytes: 4096,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 4096,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::PrivateImage,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 0,
                    relative_offset: 4096,
                    memory_bytes: 4096,
                    alignment: 4096,
                    source_offset: 4096,
                    source_bytes: 4096,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::BootstrapStack,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 1,
                    relative_offset: 4096,
                    memory_bytes: 8192,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 0,
                    guard_low_bytes: 4096,
                    guard_high_bytes: 4096,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::BootstrapPageTables,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 2,
                    relative_offset: 0,
                    memory_bytes: 64 * 1024,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 0,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
            ],
        }
    }

    #[test]
    fn plan_roundtrips_through_shared_decoder() {
        let bytes = encode_kernel_bootstrap_plan(&valid_spec()).unwrap();
        let view = KernelBootstrapPlanView::parse(&bytes).unwrap();
        assert_eq!(view.header().kernel_image_bytes_object, 7);
        assert_eq!(view.expected_image_bytes(), 8192);
        assert_eq!(view.mapping(3).unwrap().memory_bytes, 64 * 1024);
    }

    #[test]
    fn invalid_wx_plan_has_no_output() {
        let mut spec = valid_spec();
        spec.mappings[0].write = true;
        assert!(matches!(
            encode_kernel_bootstrap_plan(&spec),
            Err(KernelBootstrapPlanEncodeError::Decode(
                KernelBootstrapPlanError::InvalidMapping
            ))
        ));
    }
}
