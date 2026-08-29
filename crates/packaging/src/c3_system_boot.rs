//! Partial C3 BootServiceSet producer inputs backed by real root contracts.
//!
//! This module only emits artifacts whose exact production inputs already exist. It does not
//! synthesize the remaining SYSTEM roots, sign a BootGeneration or claim raw-boot reachability.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::MachineInitialHandlePolicy,
    system_boot::{
        BLOCK_DRIVER_INITIAL_HANDLE_COUNT, PM_BOOT_CLOCK_SLOT, RAW_STORE_INITIAL_HANDLE_COUNT,
    },
};

use crate::{
    boot_root::{encode_initial_handle_plan, BootRootEncodeError},
    qemu_virt_m1_c3,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3MmInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; 5],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3PmInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; PM_BOOT_CLOCK_SLOT as usize + 1],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3BlockDriverInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; BLOCK_DRIVER_INITIAL_HANDLE_COUNT],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3RngDriverInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; 5],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3RawStoreInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; RAW_STORE_INITIAL_HANDLE_COUNT],
}

pub fn build_pm_initial_handle_artifact(
) -> Result<C3PmInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::PM_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::pm_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3PmInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

pub fn build_block_driver_initial_handle_artifact(
) -> Result<C3BlockDriverInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::BLOCK_DRIVER_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::BLOCK_DRIVER_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::block_driver_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3BlockDriverInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

pub fn build_rng_driver_initial_handle_artifact(
) -> Result<C3RngDriverInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::RNG_DRIVER_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::RNG_DRIVER_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::rng_driver_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3RngDriverInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

pub fn build_raw_store_initial_handle_artifact(
) -> Result<C3RawStoreInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::RAW_STORE_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::raw_store_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3RawStoreInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum C3SystemBootBuildError {
    Root(BootRootEncodeError),
    ZeroObjectDigest,
}

impl From<BootRootEncodeError> for C3SystemBootBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Root(error)
    }
}

/// Produce the exact `mm-v4.1` signed-plan bytes and matching QEMU C3 machine-owned handle policy.
pub fn build_mm_initial_handle_artifact(
) -> Result<C3MmInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::MM_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::mm_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3MmInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{
        boot_bundle::{boot_object_digest, BootObjectKind},
        boot_policy::{MachineBulkBufferMode, MachineHandlePublicationProfile},
        boot_root::{BootHandleSourceKind, InitialHandlePlanView},
        invocation_policy::{invocation_policy_rules_are_canonical, InvocationCallKind},
        kernel_abi::{
            HandleType, InvokeMode, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, BUFFER_RIGHT_READ,
            BUFFER_RIGHT_WRITE, ENDPOINT_RIGHT_RECEIVE, ENDPOINT_RIGHT_WAIT_RECEIVE,
            PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER, PROCESS_SELF_INTERFACE_ID,
            PROCESS_SELF_INTERFACE_REVISION,
        },
        memory_service::{
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        },
        system_boot::{
            BLOCK_DRIVER_BOOT_CLOCK_SLOT, BLOCK_DRIVER_DEVICE_SLOT,
            BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT, BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT,
            C3_BLOCK_DRIVER_ROOT_INDEX, C3_MM_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX,
            C3_RNG_DRIVER_ROOT_INDEX, C3_SYSTEM_ROOT_COUNT, MM_SYSTEM_MEMORY_PROVIDER_RIGHTS,
            PM_BOOT_CLOCK_SLOT, PM_PROCESS_SELF_SLOT, RAW_STORE_BLOCK_ENDPOINT_SLOT,
            RAW_STORE_BLOCK_READ_PROFILE_KEY, RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
            RAW_STORE_BOOT_CLOCK_SLOT, RAW_STORE_MEMORY_ENDPOINT_SLOT,
            RAW_STORE_PROCESS_SELF_RIGHTS, RAW_STORE_SERVICE_ENDPOINT_SLOT,
            RNG_DRIVER_BOOT_CLOCK_SLOT, RNG_DRIVER_DEVICE_SLOT, RNG_DRIVER_MEMORY_ENDPOINT_SLOT,
            RNG_DRIVER_SOURCE_ENDPOINT_SLOT,
        },
    };

    #[test]
    fn mm_v4_plan_and_machine_policy_are_one_exact_product() {
        let artifact = build_mm_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, 5);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::BootMemoryHandoff,
            BootHandleSourceKind::MemoryControl,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::EndpointProvider,
        ];
        for index in 0..5 {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            assert_eq!(intent.source_kind, expected_kinds[index]);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
            assert_ne!(artifact.machine_handles[index].deadline_window_ticks, 0);
        }

        let process = plan.intent(0).unwrap();
        assert_eq!(process.source_kind, BootHandleSourceKind::ProcessSelf);
        assert_eq!(process.interface_id, PROCESS_SELF_INTERFACE_ID);
        assert_eq!(process.interface_revision, PROCESS_SELF_INTERFACE_REVISION);

        let endpoint = plan.intent(4).unwrap();
        assert_eq!(endpoint.source_kind, BootHandleSourceKind::EndpointProvider);
        assert_eq!(endpoint.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(endpoint.rights, MM_SYSTEM_MEMORY_PROVIDER_RIGHTS);
        assert_eq!(
            endpoint.rights,
            ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
        );
        assert_eq!(
            endpoint.resource_units,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS
        );

        for index in 0..3 {
            assert_eq!(
                artifact.machine_handles[index].publication,
                MachineHandlePublicationProfile::None
            );
        }
        let MachineHandlePublicationProfile::MachineFacet(clock) =
            artifact.machine_handles[3].publication
        else {
            panic!("slot 3 must publish the BootMonotonic machine facet");
        };
        assert_eq!(
            clock.operation_set_id,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        );

        let MachineHandlePublicationProfile::Endpoint(profile) =
            artifact.machine_handles[4].publication
        else {
            panic!("slot 4 must publish the SystemMemory Endpoint");
        };
        assert!(invocation_policy_rules_are_canonical(profile.rules));
        assert_eq!(profile.rules.len(), 4);
        assert_eq!(
            profile.rules[0].operation,
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[1].operation,
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[2].operation,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
        );
        assert_eq!(
            profile.rules[3].operation,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        );
        for rule in profile.rules {
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.minimum_inline_words, 2);
            assert_eq!(rule.maximum_inline_words, 2);
            assert_eq!(rule.minimum_descriptor_words, 0);
            assert_eq!(rule.maximum_descriptor_words, 0);
            assert_eq!(rule.attachment_count, 0);
            assert_eq!(rule.decision.operation_units, 1);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
        }
    }

    #[test]
    fn machine_policy_rejects_an_unbound_plan_digest() {
        assert!(qemu_virt_m1_c3::mm_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::pm_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::block_driver_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::rng_driver_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::raw_store_initial_handle_policies([0; 32]).is_none());
    }

    #[test]
    fn block_driver_plan_binds_service_device_clock_and_mm_client() {
        let artifact = build_block_driver_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(
            plan.header().entry_count as usize,
            BLOCK_DRIVER_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::BLOCK_DRIVER_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::Device,
            BootHandleSourceKind::EndpointClient,
        ];
        for index in 0..BLOCK_DRIVER_INITIAL_HANDLE_COUNT {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            assert_eq!(intent.source_kind, expected_kinds[index]);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }

        let provider = plan
            .intent(BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_BLOCK_DRIVER_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_SERVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish SOSBLOCK/v1");
        };
        assert_eq!(endpoint_policy.rules.len(), 4);
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        for (index, rule) in endpoint_policy.rules.iter().enumerate() {
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.decision.operation_units, 1);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
            if index < 2 {
                assert_eq!(rule.minimum_inline_words, 2);
                assert_eq!(rule.maximum_inline_words, 2);
                assert_eq!(rule.minimum_descriptor_words, 1);
                assert_eq!(rule.maximum_descriptor_words, 1);
                assert_eq!(rule.attachment_count, 1);
                assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
                assert!(rule.attachments[0]
                    .transfer_modes
                    .contains(shared::kernel_abi::TransferMode::Borrow));
            } else {
                assert_eq!(rule.minimum_inline_words, 0);
                assert_eq!(rule.maximum_inline_words, 0);
                assert_eq!(rule.attachment_count, 0);
            }
        }
        assert_eq!(
            endpoint_policy.rules[0].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );
        assert_eq!(
            endpoint_policy.rules[1].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ
        );

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[BLOCK_DRIVER_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let device = plan.intent(BLOCK_DRIVER_DEVICE_SLOT as usize).unwrap();
        assert_eq!(
            device.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_DEVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Device(device_policy) =
            artifact.machine_handles[BLOCK_DRIVER_DEVICE_SLOT as usize].publication
        else {
            panic!("slot 3 must publish the boot block Device");
        };
        assert_eq!(
            device_policy.platform_resource_digest,
            qemu_virt_m1_c3::BOOT_BLOCK_RESOURCE_DIGEST
        );
        assert_eq!(
            device_policy.device_class,
            shared::device_gateway::DeviceClass::Block
        );
        assert_eq!(
            device_policy.isolation,
            shared::device_gateway::DmaIsolation::NoIommuBounce
        );

        let memory = plan
            .intent(BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_kind, BootHandleSourceKind::EndpointClient);
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );
        assert_eq!(
            artifact.machine_handles[BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT as usize].publication,
            MachineHandlePublicationProfile::None
        );

        let dma = qemu_virt_m1_c3::block_driver_dma_window_profile(3).unwrap();
        assert_eq!(dma.mapping_index, 3);
        assert_eq!(
            dma.page_count,
            shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT
        );
        assert_eq!(
            dma.profile_key,
            shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY
        );
        assert_eq!(
            dma.kind,
            shared::device_gateway::PinnedDmaKind::DriverPrivateBounce
        );
        assert_eq!(
            dma.allowed_direction,
            shared::device_gateway::DmaDirection::Bidirectional
        );
        assert!(qemu_virt_m1_c3::block_driver_dma_window_profile(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32
        )
        .is_none());
    }

    #[test]
    fn rng_driver_plan_binds_source_device_clock_and_mm_client() {
        let artifact = build_rng_driver_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, 5);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::RNG_DRIVER_GRANT_POLICY_REVISION
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::Device,
            BootHandleSourceKind::EndpointClient,
        ];
        for (index, expected_kind) in expected_kinds.into_iter().enumerate() {
            assert_eq!(plan.intent(index).unwrap().source_kind, expected_kind);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }
        assert_eq!(
            plan.intent(0).unwrap().rights,
            PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
        );

        let provider = plan
            .intent(RNG_DRIVER_SOURCE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_RNG_DRIVER_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::RNG_DRIVER_SOURCE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[RNG_DRIVER_SOURCE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish the entropy-source endpoint");
        };
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        assert_eq!(endpoint_policy.rules.len(), 1);
        let rule = endpoint_policy.rules[0];
        assert_eq!(rule.minimum_inline_words, 0);
        assert_eq!(rule.maximum_inline_words, 0);
        assert_eq!(rule.minimum_descriptor_words, 1);
        assert_eq!(rule.maximum_descriptor_words, 1);
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
        assert_eq!(
            rule.attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[RNG_DRIVER_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let MachineHandlePublicationProfile::Device(device_policy) =
            artifact.machine_handles[RNG_DRIVER_DEVICE_SLOT as usize].publication
        else {
            panic!("slot 3 must publish the entropy Device");
        };
        assert_eq!(
            device_policy.platform_resource_digest,
            qemu_virt_m1_c3::rng_resource_digest()
        );
        assert_eq!(
            device_policy.device_class,
            shared::device_gateway::DeviceClass::Entropy
        );
        assert_eq!(device_policy.normal_block_start_lba, 0);
        assert_eq!(device_policy.logical_block_bytes, 0);

        let memory = plan
            .intent(RNG_DRIVER_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );

        let dma = qemu_virt_m1_c3::rng_driver_dma_window_profile(4).unwrap();
        assert_eq!(dma.mapping_index, 4);
        assert_eq!(
            dma.profile_key,
            shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY
        );
        assert_eq!(
            dma.page_count,
            shared::system_boot::RNG_DRIVER_DMA_PAGE_COUNT
        );
        assert!(qemu_virt_m1_c3::rng_driver_dma_window_profile(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32
        )
        .is_none());
    }

    #[test]
    fn raw_store_plan_binds_provider_block_clock_mm_and_directional_buffers() {
        let artifact = build_raw_store_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(
            plan.header().entry_count as usize,
            RAW_STORE_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::EndpointClient,
            BootHandleSourceKind::EndpointClient,
        ];
        for (index, expected_kind) in expected_kinds.into_iter().enumerate() {
            assert_eq!(plan.intent(index).unwrap().source_kind, expected_kind);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }
        assert_eq!(
            plan.intent(0).unwrap().rights,
            RAW_STORE_PROCESS_SELF_RIGHTS
        );

        let provider = plan
            .intent(RAW_STORE_SERVICE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_RAW_STORE_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::RAW_STORE_SERVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[RAW_STORE_SERVICE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish SOSRAWST/v1");
        };
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        assert_eq!(
            endpoint_policy.rules.len(),
            shared::raw_store_service::RAW_STORE_SERVICE_OPERATIONS.len()
        );
        for (rule, operation) in endpoint_policy
            .rules
            .iter()
            .zip(shared::raw_store_service::RAW_STORE_SERVICE_OPERATIONS)
        {
            assert_eq!(rule.operation, operation);
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
        }
        assert_eq!(endpoint_policy.rules[0].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[1].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[2].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[5].attachment_count, 1);
        assert_eq!(
            endpoint_policy.rules[5].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ
        );
        assert_eq!(endpoint_policy.rules[9].minimum_inline_words, 1);
        assert_eq!(endpoint_policy.rules[9].maximum_inline_words, 1);
        assert_eq!(endpoint_policy.rules[9].minimum_descriptor_words, 4);
        assert_eq!(endpoint_policy.rules[9].maximum_descriptor_words, 4);
        assert_eq!(endpoint_policy.rules[9].attachment_count, 0);

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[RAW_STORE_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let block = plan.intent(RAW_STORE_BLOCK_ENDPOINT_SLOT as usize).unwrap();
        assert_eq!(block.source_root_index, C3_BLOCK_DRIVER_ROOT_INDEX);
        assert_eq!(
            block.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_SERVICE_RESOURCE_KEY
        );
        let memory = plan
            .intent(RAW_STORE_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );

        let bulk = qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 4).unwrap();
        assert_eq!(bulk[0].profile_key, RAW_STORE_BLOCK_READ_PROFILE_KEY);
        assert_eq!(bulk[0].owner_mapping_index, 3);
        assert_eq!(bulk[0].endpoint_client_slot, RAW_STORE_BLOCK_ENDPOINT_SLOT);
        assert_eq!(bulk[0].mode, MachineBulkBufferMode::WriteTransferred);
        assert_eq!(bulk[1].profile_key, RAW_STORE_BLOCK_WRITE_PROFILE_KEY);
        assert_eq!(bulk[1].owner_mapping_index, 4);
        assert_eq!(bulk[1].mode, MachineBulkBufferMode::ReadBorrowed);
        assert!(qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 3).is_none());
        assert!(qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32,
            4,
        )
        .is_none());
    }

    #[test]
    fn pm_plan_has_exact_root_permit_shape_and_clock_policy() {
        let artifact = build_pm_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, PM_BOOT_CLOCK_SLOT + 1);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        for index in 0..PM_BOOT_CLOCK_SLOT as usize {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            if index == PM_PROCESS_SELF_SLOT as usize {
                assert_eq!(intent.source_kind, BootHandleSourceKind::ProcessSelf);
                assert_eq!(intent.rights, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER);
                assert_eq!(intent.operation_budget, 1);
            } else {
                assert_eq!(intent.source_kind, BootHandleSourceKind::RootStartPermit);
                assert_eq!(intent.source_root_index, index as u32);
                assert_eq!(intent.resource_key, 0);
                assert_eq!(intent.interface_revision, 0);
                assert_eq!(intent.rights, 0);
                assert_eq!(intent.operation_budget, 0);
                assert_eq!(intent.delegation_depth, 0);
                assert_eq!(intent.resource_units, 0);
                assert_eq!(intent.interface_id, [0, 0]);
            }
            assert_eq!(
                artifact.machine_handles[index].publication,
                MachineHandlePublicationProfile::None
            );
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
            assert_ne!(artifact.machine_handles[index].deadline_window_ticks, 0);
        }
        let clock = plan.intent(PM_BOOT_CLOCK_SLOT as usize).unwrap();
        assert_eq!(clock.source_kind, BootHandleSourceKind::BootMonotonicClock);
        assert_eq!(clock.rights, shared::kernel_abi::CLOCK_RIGHT_READ_NOW);
        assert_eq!(clock.operation_budget, 1);
        let clock_policy = artifact.machine_handles[PM_BOOT_CLOCK_SLOT as usize];
        assert_eq!(clock_policy.handle_index, PM_BOOT_CLOCK_SLOT);
        assert_eq!(
            clock_policy.initial_handle_plan_digest,
            artifact.object_digest
        );
        assert_ne!(clock_policy.deadline_window_ticks, 0);
        let MachineHandlePublicationProfile::MachineFacet(clock_facet) = clock_policy.publication
        else {
            panic!("the PM boot clock must publish the canonical machine facet");
        };
        assert_eq!(
            clock_facet.operation_set_id,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        );
        assert_eq!(
            clock_facet.facet_policy_id,
            qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID
        );
        assert_eq!(C3_SYSTEM_ROOT_COUNT, PM_BOOT_CLOCK_SLOT);

        let mm_artifact = build_mm_initial_handle_artifact().unwrap();
        assert_ne!(artifact.object_digest, mm_artifact.object_digest);
    }
}
