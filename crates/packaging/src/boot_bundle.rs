//! Host-only canonical BootBundle v1 encoder.
//!
//! This module is deliberately an encoder, not a boot authority.  It accepts already typed
//! objects and root references, emits the canonical wire image from the shared contract, and
//! immediately decodes that image again.  It does not sign a slot, mint a generation, select a
//! workspace, or manufacture any kernel/root fixture.

use shared::boot_bundle::{
    boot_object_digest, BootBundleError, BootBundleView, BootObjectKind, BOOT_BUNDLE_HEADER_BYTES,
    BOOT_BUNDLE_MAGIC, BOOT_BUNDLE_VERSION, BOOT_DEPENDENCY_RECORD_BYTES, BOOT_OBJECT_ALIGNMENT,
    BOOT_OBJECT_RECORD_BYTES, BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES,
    MAX_BOOT_BUNDLE_BYTES, MAX_BOOT_DEPENDENCIES, MAX_BOOT_OBJECTS, MAX_BOOT_ROOTS,
    MIN_BOOT_OBJECTS, ROOT_FLAG_PM_GENESIS,
};

/// A typed object that is already in the object-table order chosen by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootBundleObject {
    pub kind: BootObjectKind,
    pub bytes: Vec<u8>,
}

/// Root table input.  Dependencies are root-table indices; the encoder flattens them into the
/// canonical contiguous dependency table and derives `first_dependency`/`dependency_count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootBundleRoot {
    pub root_role_id: u64,
    pub pm_genesis: bool,
    pub kernel_abi_revision: u32,
    pub root_image_plan_object: u32,
    pub execution_context_object: u32,
    pub initial_handle_plan_object: u32,
    pub dependencies: Vec<u32>,
}

/// Complete authority-free input to the canonical v1 encoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootBundleSpec {
    pub generation_sequence: u64,
    pub roots: Vec<BootBundleRoot>,
    pub objects: Vec<BootBundleObject>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootBundleEncodeError {
    InvalidInput(&'static str),
    Capacity(BootBundleError),
    Decode(BootBundleError),
}

/// Encode and self-verify one canonical BootBundle v1 image.
pub fn encode_boot_bundle(spec: &BootBundleSpec) -> Result<Vec<u8>, BootBundleEncodeError> {
    validate_spec(spec)?;

    let root_count = spec.roots.len();
    let dependency_count = spec
        .roots
        .iter()
        .try_fold(0usize, |total, root| {
            total.checked_add(root.dependencies.len())
        })
        .ok_or(BootBundleEncodeError::InvalidInput(
            "dependency count overflow",
        ))?;
    let object_count = spec.objects.len();

    let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
    let dependencies_offset = checked_add(
        roots_offset,
        checked_mul(root_count, BOOT_ROOT_RECORD_BYTES)?,
    )?;
    let objects_offset = checked_add(
        dependencies_offset,
        checked_mul(dependency_count, BOOT_DEPENDENCY_RECORD_BYTES)?,
    )?;
    let payload_offset = align_up(
        checked_add(
            objects_offset,
            checked_mul(object_count, BOOT_OBJECT_RECORD_BYTES)?,
        )?,
        BOOT_PAYLOAD_ALIGNMENT,
    )?;

    let mut bytes = vec![0u8; payload_offset];
    let mut object_offset = payload_offset;
    let mut object_offsets = Vec::with_capacity(object_count);

    for object in &spec.objects {
        object_offset = align_up(object_offset, BOOT_OBJECT_ALIGNMENT)?;
        let end = checked_add(object_offset, object.bytes.len())?;
        if end > MAX_BOOT_BUNDLE_BYTES {
            return Err(capacity_bytes(end));
        }
        bytes.resize(end, 0);
        bytes[object_offset..end].copy_from_slice(&object.bytes);
        object_offsets.push((object_offset, object.bytes.len()));
        object_offset = align_up(end, BOOT_OBJECT_ALIGNMENT)?;
        if object_offset > MAX_BOOT_BUNDLE_BYTES {
            return Err(capacity_bytes(object_offset));
        }
        bytes.resize(object_offset, 0);
    }
    if object_offset > MAX_BOOT_BUNDLE_BYTES {
        return Err(capacity_bytes(object_offset));
    }
    let bundle_bytes = u64_from_usize(object_offset)?;
    let payload_bytes = u64_from_usize(object_offset - payload_offset)?;

    write_header(
        &mut bytes,
        bundle_bytes,
        spec.generation_sequence,
        root_count,
        dependency_count,
        object_count,
        roots_offset,
        dependencies_offset,
        objects_offset,
        payload_offset,
        payload_bytes,
    )?;

    let mut dependency_cursor = 0usize;
    for (index, root) in spec.roots.iter().enumerate() {
        let offset = checked_add(roots_offset, checked_mul(index, BOOT_ROOT_RECORD_BYTES)?)?;
        put_u64(&mut bytes, offset, root.root_role_id);
        put_u32(
            &mut bytes,
            checked_add(offset, 8)?,
            if root.pm_genesis {
                ROOT_FLAG_PM_GENESIS
            } else {
                0
            },
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 12)?,
            root.kernel_abi_revision,
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 16)?,
            root.root_image_plan_object,
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 20)?,
            root.execution_context_object,
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 24)?,
            root.initial_handle_plan_object,
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 28)?,
            u32_from_usize(dependency_cursor)?,
        );
        put_u32(
            &mut bytes,
            checked_add(offset, 32)?,
            u32_from_usize(root.dependencies.len())?,
        );

        for dependency in &root.dependencies {
            let dependency_offset = checked_add(
                dependencies_offset,
                checked_mul(dependency_cursor, BOOT_DEPENDENCY_RECORD_BYTES)?,
            )?;
            put_u32(&mut bytes, dependency_offset, *dependency);
            dependency_cursor = checked_add(dependency_cursor, 1)?;
        }
    }

    for (index, object) in spec.objects.iter().enumerate() {
        let record_offset = checked_add(
            objects_offset,
            checked_mul(index, BOOT_OBJECT_RECORD_BYTES)?,
        )?;
        let (offset, length) = object_offsets[index];
        put_u16(&mut bytes, record_offset, object.kind.raw());
        put_u64(
            &mut bytes,
            checked_add(record_offset, 8)?,
            u64_from_usize(offset)?,
        );
        put_u64(
            &mut bytes,
            checked_add(record_offset, 16)?,
            u64_from_usize(length)?,
        );
        let digest = boot_object_digest(object.kind, &object.bytes);
        bytes[checked_add(record_offset, 24)?..checked_add(record_offset, 56)?]
            .copy_from_slice(&digest);
    }

    let view = BootBundleView::parse(&bytes).map_err(BootBundleEncodeError::Decode)?;
    for (index, object) in spec.objects.iter().enumerate() {
        let record = view.object(index).map_err(BootBundleEncodeError::Decode)?;
        if record.digest
            != boot_object_digest(
                object.kind,
                view.object_bytes(index)
                    .map_err(BootBundleEncodeError::Decode)?,
            )
        {
            return Err(BootBundleEncodeError::InvalidInput(
                "object digest mismatch",
            ));
        }
    }
    Ok(bytes)
}

fn validate_spec(spec: &BootBundleSpec) -> Result<(), BootBundleEncodeError> {
    if spec.generation_sequence == 0 {
        return Err(BootBundleEncodeError::InvalidInput(
            "generation sequence is zero",
        ));
    }
    if spec.roots.is_empty() || spec.roots.len() > MAX_BOOT_ROOTS {
        return Err(capacity_roots(spec.roots.len()));
    }
    if spec.objects.len() < MIN_BOOT_OBJECTS || spec.objects.len() > MAX_BOOT_OBJECTS {
        return Err(capacity_objects(spec.objects.len()));
    }

    let mut pm_count = 0usize;
    for root in &spec.roots {
        if root.root_role_id == 0 || root.kernel_abi_revision == 0 {
            return Err(BootBundleEncodeError::InvalidInput("invalid root identity"));
        }
        if root.pm_genesis {
            pm_count = checked_add(pm_count, 1)?;
            if !root.dependencies.is_empty() {
                return Err(BootBundleEncodeError::InvalidInput(
                    "PM genesis root has dependencies",
                ));
            }
        }
        if root.dependencies.len() > MAX_BOOT_DEPENDENCIES {
            return Err(capacity_dependencies(root.dependencies.len()));
        }
    }
    for (index, root) in spec.roots.iter().enumerate() {
        if spec.roots[..index]
            .iter()
            .any(|previous| previous.root_role_id == root.root_role_id)
        {
            return Err(BootBundleEncodeError::InvalidInput("duplicate root role"));
        }
    }
    if pm_count != 1 {
        return Err(BootBundleEncodeError::InvalidInput(
            "exactly one PM genesis root required",
        ));
    }
    let total_dependencies = spec
        .roots
        .iter()
        .try_fold(0usize, |total, root| {
            total.checked_add(root.dependencies.len())
        })
        .ok_or(BootBundleEncodeError::InvalidInput(
            "dependency count overflow",
        ))?;
    if total_dependencies > MAX_BOOT_DEPENDENCIES {
        return Err(capacity_dependencies(total_dependencies));
    }

    for (root_index, root) in spec.roots.iter().enumerate() {
        for (local, dependency) in root.dependencies.iter().enumerate() {
            let target = usize::try_from(*dependency)
                .map_err(|_| BootBundleEncodeError::InvalidInput("dependency index overflow"))?;
            if target >= spec.roots.len() || target == root_index {
                return Err(BootBundleEncodeError::InvalidInput(
                    "invalid dependency index",
                ));
            }
            if root.dependencies[..local].contains(dependency) {
                return Err(BootBundleEncodeError::InvalidInput("duplicate dependency"));
            }
        }
    }

    for object in &spec.objects {
        if object.bytes.is_empty() {
            return Err(BootBundleEncodeError::InvalidInput("empty object"));
        }
    }
    for root in &spec.roots {
        for (index, expected) in [
            (root.root_image_plan_object, BootObjectKind::RootImagePlan),
            (
                root.execution_context_object,
                BootObjectKind::ExecutionContext,
            ),
            (
                root.initial_handle_plan_object,
                BootObjectKind::InitialHandlePlan,
            ),
        ] {
            if usize::try_from(index)
                .ok()
                .and_then(|index| spec.objects.get(index))
                .map(|object| object.kind)
                != Some(expected)
            {
                return Err(BootBundleEncodeError::InvalidInput(
                    "root plan object reference has the wrong kind",
                ));
            }
        }
    }
    Ok(())
}

fn write_header(
    bytes: &mut [u8],
    bundle_bytes: u64,
    generation_sequence: u64,
    root_count: usize,
    dependency_count: usize,
    object_count: usize,
    roots_offset: usize,
    dependencies_offset: usize,
    objects_offset: usize,
    payload_offset: usize,
    payload_bytes: u64,
) -> Result<(), BootBundleEncodeError> {
    bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
    put_u16(bytes, 8, BOOT_BUNDLE_VERSION);
    put_u16(bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
    put_u64(bytes, 16, bundle_bytes);
    put_u64(bytes, 24, generation_sequence);
    put_u32(bytes, 32, u32_from_usize(root_count)?);
    put_u32(bytes, 36, u32_from_usize(dependency_count)?);
    put_u32(bytes, 40, u32_from_usize(object_count)?);
    put_u64(bytes, 48, u64_from_usize(roots_offset)?);
    put_u64(bytes, 56, u64_from_usize(dependencies_offset)?);
    put_u64(bytes, 64, u64_from_usize(objects_offset)?);
    put_u64(bytes, 72, u64_from_usize(payload_offset)?);
    put_u64(bytes, 80, payload_bytes);
    Ok(())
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

fn checked_add(left: usize, right: usize) -> Result<usize, BootBundleEncodeError> {
    left.checked_add(right)
        .ok_or(BootBundleEncodeError::InvalidInput(
            "size arithmetic overflow",
        ))
}

fn checked_mul(left: usize, right: usize) -> Result<usize, BootBundleEncodeError> {
    left.checked_mul(right)
        .ok_or(BootBundleEncodeError::InvalidInput(
            "size arithmetic overflow",
        ))
}

fn align_up(value: usize, alignment: usize) -> Result<usize, BootBundleEncodeError> {
    checked_add(value, alignment - 1).map(|value| value & !(alignment - 1))
}

fn u64_from_usize(value: usize) -> Result<u64, BootBundleEncodeError> {
    u64::try_from(value).map_err(|_| BootBundleEncodeError::InvalidInput("value does not fit u64"))
}

fn u32_from_usize(value: usize) -> Result<u32, BootBundleEncodeError> {
    u32::try_from(value).map_err(|_| BootBundleEncodeError::InvalidInput("value does not fit u32"))
}

fn capacity_bytes(required: usize) -> BootBundleEncodeError {
    BootBundleEncodeError::Capacity(BootBundleError::CapacityExceeded {
        class: shared::boot_bundle::BootBundleCapacity::Bytes,
        required: required as u64,
        ceiling: MAX_BOOT_BUNDLE_BYTES as u64,
    })
}

fn capacity_roots(required: usize) -> BootBundleEncodeError {
    BootBundleEncodeError::Capacity(BootBundleError::CapacityExceeded {
        class: shared::boot_bundle::BootBundleCapacity::Roots,
        required: required as u64,
        ceiling: MAX_BOOT_ROOTS as u64,
    })
}

fn capacity_dependencies(required: usize) -> BootBundleEncodeError {
    BootBundleEncodeError::Capacity(BootBundleError::CapacityExceeded {
        class: shared::boot_bundle::BootBundleCapacity::Dependencies,
        required: required as u64,
        ceiling: MAX_BOOT_DEPENDENCIES as u64,
    })
}

fn capacity_objects(required: usize) -> BootBundleEncodeError {
    BootBundleEncodeError::Capacity(BootBundleError::CapacityExceeded {
        class: shared::boot_bundle::BootBundleCapacity::Objects,
        required: required as u64,
        ceiling: MAX_BOOT_OBJECTS as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: BootObjectKind, tag: u8) -> BootBundleObject {
        BootBundleObject {
            kind,
            bytes: vec![tag; 8],
        }
    }

    fn valid_spec() -> BootBundleSpec {
        BootBundleSpec {
            generation_sequence: 7,
            roots: vec![
                BootBundleRoot {
                    root_role_id: 10,
                    pm_genesis: true,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 0,
                    execution_context_object: 1,
                    initial_handle_plan_object: 2,
                    dependencies: vec![],
                },
                BootBundleRoot {
                    root_role_id: 20,
                    pm_genesis: false,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 3,
                    execution_context_object: 4,
                    initial_handle_plan_object: 5,
                    dependencies: vec![0],
                },
            ],
            objects: vec![
                object(BootObjectKind::RootImagePlan, 1),
                object(BootObjectKind::ExecutionContext, 2),
                object(BootObjectKind::InitialHandlePlan, 3),
                object(BootObjectKind::RootImagePlan, 4),
                object(BootObjectKind::ExecutionContext, 5),
                object(BootObjectKind::InitialHandlePlan, 6),
                object(BootObjectKind::RootImageBytes, 7),
                object(BootObjectKind::KernelBootstrapPlan, 8),
                object(BootObjectKind::KernelImageBytes, 9),
            ],
        }
    }

    #[test]
    fn legal_two_root_bundle_roundtrips_and_digests() {
        let bytes = encode_boot_bundle(&valid_spec()).unwrap();
        let view = BootBundleView::parse(&bytes).unwrap();
        assert_eq!(view.header().generation_sequence, 7);
        assert_eq!(view.root(1).unwrap().first_dependency, 0);
        assert_eq!(view.dependency(0), Ok(0));
        for index in 0..view.header().object_count as usize {
            let record = view.object(index).unwrap();
            assert_eq!(
                record.digest,
                boot_object_digest(record.kind, view.object_bytes(index).unwrap())
            );
        }
    }

    #[test]
    fn wrong_root_plan_reference_is_rejected_without_output() {
        let mut spec = valid_spec();
        spec.roots[0].root_image_plan_object = 1;
        assert!(matches!(
            encode_boot_bundle(&spec),
            Err(BootBundleEncodeError::InvalidInput(
                "root plan object reference has the wrong kind"
            ))
        ));
    }

    #[test]
    fn caller_object_order_is_preserved_when_references_remain_typed() {
        let mut spec = valid_spec();
        spec.objects.swap(0, 3);
        spec.roots[0].root_image_plan_object = 3;
        spec.roots[1].root_image_plan_object = 0;
        let bytes = encode_boot_bundle(&spec).unwrap();
        let view = BootBundleView::parse(&bytes).unwrap();
        assert_eq!(view.root(0).unwrap().root_image_plan_object, 3);
        assert_eq!(view.root(1).unwrap().root_image_plan_object, 0);
    }

    #[test]
    fn encoding_is_deterministic() {
        let spec = valid_spec();
        assert_eq!(encode_boot_bundle(&spec), encode_boot_bundle(&spec));
    }
}
