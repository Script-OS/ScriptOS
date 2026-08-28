//! Partial C3 BootServiceSet producer inputs backed by real root contracts.
//!
//! This module only emits artifacts whose exact production inputs already exist. It does not
//! synthesize the remaining SYSTEM roots, sign a BootGeneration or claim raw-boot reachability.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::MachineInitialHandlePolicy,
    system_boot::PM_BOOT_CLOCK_SLOT,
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

/// Produce the exact `mm-v3` signed-plan bytes and matching QEMU C3 machine-owned handle policy.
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
        boot_policy::MachineHandlePublicationProfile,
        boot_root::{BootHandleSourceKind, InitialHandlePlanView},
        invocation_policy::{invocation_policy_rules_are_canonical, InvocationCallKind},
        kernel_abi::{
            InvokeMode, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, ENDPOINT_RIGHT_RECEIVE,
            ENDPOINT_RIGHT_WAIT_RECEIVE, PROCESS_SELF_INTERFACE_ID,
            PROCESS_SELF_INTERFACE_REVISION,
        },
        memory_service::{
            MM_DRIVER_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
            MM_DRIVER_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            MM_DRIVER_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        },
        system_boot::{
            C3_MM_ROOT_INDEX, C3_SYSTEM_ROOT_COUNT, MM_DRIVER_MEMORY_PROVIDER_RIGHTS,
            PM_BOOT_CLOCK_SLOT, PM_PROCESS_SELF_SLOT,
        },
    };

    #[test]
    fn mm_v3_plan_and_machine_policy_are_one_exact_product() {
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
        assert_eq!(endpoint.rights, MM_DRIVER_MEMORY_PROVIDER_RIGHTS);
        assert_eq!(
            endpoint.rights,
            ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
        );
        assert_eq!(
            endpoint.resource_units,
            qemu_virt_m1_c3::MM_DRIVER_MEMORY_ENDPOINT_QUEUE_UNITS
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
            panic!("slot 4 must publish the DriverMemory Endpoint");
        };
        assert!(invocation_policy_rules_are_canonical(profile.rules));
        assert_eq!(profile.rules.len(), 3);
        assert_eq!(
            profile.rules[0].operation,
            MM_DRIVER_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[1].operation,
            MM_DRIVER_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[2].operation,
            MM_DRIVER_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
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
                assert_eq!(intent.rights, shared::kernel_abi::PROCESS_KNOWN_RIGHTS);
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
