//! M1 local bootstrap admission and original page-table commit fixtures.
//!
//! These byte fixtures exercise the compiled consumer contract. They are not artifacts emitted
//! by the production root producer; host page-table construction does not prove guest execution.

extern crate std;

use super::*;
use packaging::boot_bundle::{
    encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec,
};
use packaging::boot_root::{
    encode_execution_context, encode_initial_handle_plan, encode_m1_pm_startup_data,
    encode_no_environment_startup_data, encode_root_image_plan, RootImageMappingSpec,
    RootImagePlanSpec,
};
use packaging::kernel_bootstrap::{
    encode_kernel_bootstrap_plan, KernelBootstrapMappingSpec, KernelBootstrapPlanSpec,
};
use shared::boot_bundle::{
    boot_bundle_digest, boot_object_digest, BootObjectKind, M1LocalSourceIdentity,
};
use shared::boot_kernel::{
    KernelBootstrapMappingKind, KernelBootstrapPlacementWindow, KERNEL_BOOTSTRAP_ENTRY_VSSTATUS,
};
use shared::boot_policy::{
    BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile, M1WorkspaceBootPolicyProfile,
    MachineBootRootMemoryPolicy, MachineBootRootProfile, MachineDevicePolicyProfile,
    MachineHandlePublicationProfile, MachineInitialHandlePolicy, MachineMemoryReserves,
};
use shared::boot_private_handoff::{
    BootPrivateHandoffParts, HandoffOperation, HandoffOwner, HandoffStatus,
    BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
};
use shared::boot_root::{
    BootExecutionContextPlan, BootHandleSourceKind, InitialHandleIntent, RootImageMappingKind,
    NO_MAPPING_INDEX, NO_ROOT_INDEX, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
};
use shared::device_gateway::{DeviceClass, DmaIsolation, DEVICE_RIGHT_MAP_MMIO};
use shared::kernel_abi::{
    ExecutionClass, TrapAbiClass, CLOCK_RIGHT_READ_NOW, KERNEL_ABI_REVISION,
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
};
use shared::memory_security::MemorySecurityClass;
use shared::resource_policy::MemoryPageLimits;
use shared::startup_abi::EntryContractId;
use std::boxed::Box;
use std::vec;
use std::vec::Vec;

const OUTER_DIGEST: [u8; 32] = [0x91; 32];
const WORKSPACE_GENERATION: u32 = 1;

fn placement() -> KernelBootstrapPlacementProfile {
    KernelBootstrapPlacementProfile::new([
        KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
    ])
    .unwrap()
}

fn kernel_plan(image_object: u32, stack_bytes: u64, table_bytes: u64) -> Vec<u8> {
    encode_kernel_bootstrap_plan(&KernelBootstrapPlanSpec {
        kernel_image_bytes_object: image_object,
        entry_mapping_index: 0,
        stack_mapping_index: 2,
        page_table_mapping_index: 3,
        entry_offset: 0,
        initial_sp_top_offset: stack_bytes,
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
                memory_bytes: stack_bytes,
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
                memory_bytes: table_bytes,
                alignment: 4096,
                source_offset: 0,
                source_bytes: 0,
                guard_low_bytes: 0,
                guard_high_bytes: 0,
            },
        ],
    })
    .unwrap()
}

fn root_objects(index: usize, root_count: usize, workspace: u64, device: bool, audit: bool) -> [Vec<u8>; 4] {
    let revision = [50 + index as u8; 32];
    let entry = if index == 0 {
        shared::system_boot::PM_ENTRY_CONTRACT_ID
    } else {
        EntryContractId::new([index as u8 + 1; 16]).unwrap()
    };
    let startup = if index == 0 {
        encode_m1_pm_startup_data(root_count == 9).unwrap()
    } else {
        encode_no_environment_startup_data(entry).unwrap()
    };
    let mut image = vec![0u8; (3 * ROOT_PAGE_BYTES) as usize];
    let start = (2 * ROOT_PAGE_BYTES) as usize;
    image[start..start + startup.len()].copy_from_slice(&startup);
    let mapping = |kind, read, write, execute, group, memory_bytes, source_offset, source_bytes| {
        RootImageMappingSpec {
            kind,
            security_class: MemorySecurityClass::Ordinary,
            read,
            write,
            execute,
            placement_group: group,
            relative_offset: if kind == RootImageMappingKind::Stack {
                ROOT_PAGE_BYTES
            } else {
                0
            },
            memory_bytes,
            alignment: ROOT_PAGE_BYTES,
            source_offset,
            source_bytes,
            guard_low_bytes: if kind == RootImageMappingKind::Stack {
                ROOT_PAGE_BYTES
            } else {
                0
            },
            guard_high_bytes: if kind == RootImageMappingKind::Stack {
                ROOT_PAGE_BYTES
            } else {
                0
            },
        }
    };
    let mut mappings = vec![
        mapping(RootImageMappingKind::SealedImage, true, false, true, 0,
            2 * ROOT_PAGE_BYTES, 0, 2 * ROOT_PAGE_BYTES),
        mapping(RootImageMappingKind::SealedImage, true, false, false, 1,
            ROOT_PAGE_BYTES, 2 * ROOT_PAGE_BYTES, ROOT_PAGE_BYTES),
        mapping(RootImageMappingKind::Stack, true, true, false, 2,
            4 * ROOT_PAGE_BYTES, 0, 0),
    ];
    if audit {
        mappings.push(mapping(RootImageMappingKind::ZeroedPrivate, true, true, false, 3,
            shared::system_boot::AUDIT_SPOOL_BYTES, 0, 0));
    }
    let plan = encode_root_image_plan(&RootImagePlanSpec {
        kernel_abi_revision: KERNEL_ABI_REVISION,
        trap_abi_class: TrapAbiClass::ScriptOsNative,
        startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
        loader_policy_revision: 1,
        root_image_bytes_object: (index * 4 + 3) as u32,
        entry_mapping_index: 0,
        stack_mapping_index: 2,
        tls_mapping_index: NO_MAPPING_INDEX,
        entry_offset: 2,
        initial_sp_top_offset: 0x3ff0,
        tls_offset: 0,
        startup_mapping_index: 1,
        env_mapping_index: NO_MAPPING_INDEX,
        startup_data_offset: 0,
        startup_data_bytes: startup.len() as u32,
        package_revision_digest: revision,
        mappings,
    })
    .unwrap();
    let context = encode_execution_context(BootExecutionContextPlan {
        root_role_id: if index + 1 == root_count {
            11
        } else {
            index as u64 + 1
        },
        system_workspace_id: workspace,
        workspace_generation: WORKSPACE_GENERATION,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
        package_revision_digest: revision,
    })
    .unwrap();
    let intents = if root_count == 9 && index == 8 {
        packaging::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(true).to_vec()
    } else if index == 0 {
        let mut intents = vec![InitialHandleIntent {
            target_slot: 0,
            source_kind: BootHandleSourceKind::ProcessSelf,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: shared::kernel_abi::PROCESS_SELF_INTERFACE_REVISION,
            rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: shared::kernel_abi::PROCESS_SELF_INTERFACE_ID,
        }];
        for child in 1..root_count {
            intents.push(InitialHandleIntent {
                target_slot: child as u32,
                source_kind: BootHandleSourceKind::RootStartPermit,
                resource_key: 0,
                source_root_index: child as u32,
                interface_revision: 0,
                rights: 0,
                operation_budget: 0,
                delegation_depth: 0,
                resource_units: 0,
                interface_id: [0, 0],
            });
        }
        intents.push(InitialHandleIntent {
            target_slot: root_count as u32,
            source_kind: BootHandleSourceKind::BootMonotonicClock,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: shared::kernel_abi::BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
            rights: CLOCK_RIGHT_READ_NOW,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: shared::kernel_abi::BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
        });
        intents
    } else if device {
        vec![InitialHandleIntent {
            target_slot: 0,
            source_kind: BootHandleSourceKind::Device,
            resource_key: index as u64 + 1,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
            rights: DEVICE_RIGHT_MAP_MMIO,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
        }]
    } else {
        vec![]
    };
    let handles = encode_initial_handle_plan(1, &intents).unwrap();
    [plan, context, handles, image]
}

struct Fixture {
    roots: BootServiceSetPolicyProfile<'static>,
    bytes: Vec<u8>,
    system: bool,
}

fn fixture(system: bool) -> Fixture {
    fixture_with_sizes(system, 8192, 64 * 1024)
}

fn fixture_with_sizes(system: bool, stack_bytes: u64, table_bytes: u64) -> Fixture {
    fixture_with_peer(system, stack_bytes, table_bytes, None)
}

fn fixture_with_peer(
    system: bool,
    stack_bytes: u64,
    table_bytes: u64,
    peer: Option<(usize, InitialHandleIntent, MachineHandlePublicationProfile)>,
) -> Fixture {
    fixture_with_peer_provider(system, stack_bytes, table_bytes, peer, false)
}

fn fixture_with_peer_provider(
    system: bool,
    stack_bytes: u64,
    table_bytes: u64,
    peer: Option<(usize, InitialHandleIntent, MachineHandlePublicationProfile)>,
    local_provider: bool,
) -> Fixture {
    fixture_with_producers(system, stack_bytes, table_bytes, peer, local_provider, false)
}

fn fixture_with_producers(
    system: bool,
    stack_bytes: u64,
    table_bytes: u64,
    peer: Option<(usize, InitialHandleIntent, MachineHandlePublicationProfile)>,
    local_provider: bool,
    audit: bool,
) -> Fixture {
    let count = if system { 9 } else { 4 };
    let workspace = if system { 1 } else { 2 };
    let role_ids: &[u64] = if system {
        &[1, 2, 3, 4, 5, 6, 7, 8, 11]
    } else {
        &[1, 2, 3, 11]
    };
    let dependencies: &[u16] = if system {
        &[0, 1, 2, 4, 4, 12, 20, 36, 164]
    } else {
        &[0, 1, 2, 4]
    };
    let mut objects = Vec::with_capacity(count * 4 + 2);
    let mut root_profiles = Vec::with_capacity(count);
    let mut bundle_roots = Vec::with_capacity(count);
    for index in 0..count {
        let is_device = system && (index == 3 || index == 4);
        let [plan, context, mut handles, image] = root_objects(index, count, workspace, is_device,
            audit && index == shared::system_boot::C3_AUDIT_ROOT_INDEX as usize);
        // This opt-in fixture adds actual MM handoff/control signed intents so the original
        // full semantic verifier can reach the peer rule. No Live provider or VM is fabricated.
        if peer.is_some() && index == 1 {
            handles = encode_initial_handle_plan(
                1,
                &[
                    InitialHandleIntent {
                        target_slot: 0,
                        source_kind: BootHandleSourceKind::BootMemoryHandoff,
                        resource_key: 0,
                        source_root_index: NO_ROOT_INDEX,
                        interface_revision: 0,
                        rights: 0,
                        operation_budget: 0,
                        delegation_depth: 0,
                        resource_units: 0,
                        interface_id: [0, 0],
                    },
                    InitialHandleIntent {
                        target_slot: 1,
                        source_kind: BootHandleSourceKind::MemoryControl,
                        resource_key: 0,
                        source_root_index: NO_ROOT_INDEX,
                        interface_revision:
                            shared::kernel_abi::C4_MEMORY_CONTROL_INTERFACE_REVISION,
                        rights: shared::kernel_abi::C4_MEMORY_CONTROL_KNOWN_RIGHTS,
                        operation_budget: 10,
                        delegation_depth: 0,
                        resource_units: 0,
                        interface_id: shared::kernel_abi::C4_MEMORY_CONTROL_INTERFACE_ID,
                    },
                ],
            )
            .unwrap();
        }
        if let Some((target, intent, _)) = peer {
            if index == target {
                handles = encode_initial_handle_plan(1, &[intent]).unwrap();
            }
        }
        if audit && index == shared::system_boot::C3_AUDIT_ROOT_INDEX as usize {
            handles = encode_initial_handle_plan(1, &[InitialHandleIntent {
                target_slot: shared::system_boot::AUDIT_STREAM_SLOT,
                source_kind: BootHandleSourceKind::AuditStream,
                resource_key: 0, source_root_index: NO_ROOT_INDEX,
                interface_revision: shared::kernel_abi::AUDIT_STREAM_INTERFACE_REVISION,
                rights: shared::kernel_abi::AUDIT_STREAM_KNOWN_RIGHTS,
                operation_budget: 8, delegation_depth: 0, resource_units: 0,
                interface_id: shared::kernel_abi::AUDIT_STREAM_INTERFACE_ID,
            }]).unwrap();
        }
        // This opt-in host control signs a local provider and a dependent local client alias
        // alongside the peer import. Both are approved by the same original fixture policy.
        if local_provider && index == 2 {
            handles = encode_initial_handle_plan(
                1,
                &[InitialHandleIntent {
                    target_slot: 0,
                    source_kind: BootHandleSourceKind::EndpointProvider,
                    resource_key: 0x808,
                    source_root_index: 2,
                    interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
                    rights: shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                        | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
                    operation_budget: 8,
                    delegation_depth: 0,
                    resource_units: shared::system_boot::PACKAGE_QUEUE_UNITS,
                    interface_id: shared::package_catalog_service::INTERFACE_ID,
                }],
            )
            .unwrap();
        }
        if local_provider && index == 3 {
            handles = encode_initial_handle_plan(
                1,
                &[
                    peer.unwrap().1,
                    InitialHandleIntent {
                        target_slot: 1,
                        source_kind: BootHandleSourceKind::EndpointClient,
                        resource_key: 0x808,
                        source_root_index: 2,
                        interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
                        rights: shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
                        operation_budget: 8,
                        delegation_depth: 0,
                        resource_units: shared::system_boot::PACKAGE_QUEUE_UNITS,
                        interface_id: shared::package_catalog_service::INTERFACE_ID,
                    },
                ],
            )
            .unwrap();
        }
        let handle_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &handles);
        let publications: &'static [MachineInitialHandlePolicy] = if index == 0 {
            Box::leak(
                (0..=count)
                    .map(|slot| MachineInitialHandlePolicy {
                        initial_handle_plan_digest: handle_digest,
                        handle_index: slot as u32,
                        deadline_window_ticks: 10,
                        publication: if slot == count {
                            MachineHandlePublicationProfile::MachineFacet(
                                shared::boot_policy::MachineFacetPolicyProfile {
                                    operation_set_id:
                                        shared::kernel_abi::BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
                                    facet_policy_id:
                                        packaging::qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID,
                                },
                            )
                        } else {
                            MachineHandlePublicationProfile::None
                        },
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            )
        } else if system && index == 8 {
            Box::leak(Box::new(packaging::qemu_virt_m1_c3::assembler_initial_handle_policies(
                handle_digest, true,
                Some(packaging::qemu_virt_m1_c3::assembler_system_issuer_profile(1, WORKSPACE_GENERATION, 11)),
            ).unwrap()))
        } else if is_device {
            let class = if index == 3 {
                DeviceClass::Block
            } else {
                DeviceClass::Entropy
            };
            Box::leak(Box::new([MachineInitialHandlePolicy {
                initial_handle_plan_digest: handle_digest,
                handle_index: 0,
                deadline_window_ticks: 10,
                publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
                    platform_resource_digest: [0xb0 + index as u8; 32],
                    device_class: class,
                    isolation: DmaIsolation::NoIommuBounce,
                    grant_rights: DEVICE_RIGHT_MAP_MMIO,
                    activation_policy_revision: 1,
                    normal_block_start_lba: if index == 3 { 1 } else { 0 },
                    logical_block_bytes: if index == 3 { 512 } else { 0 },
                }),
            }]))
        } else if peer.is_some()
            && (index == 1
                || (audit && index == shared::system_boot::C3_AUDIT_ROOT_INDEX as usize)
                || (local_provider && index == 2)
                || peer.is_some_and(|(target, _, _)| index == target))
        {
            let plan = shared::boot_root::InitialHandlePlanView::parse(&handles).unwrap();
            Box::leak(
                (0..plan.header().entry_count)
                    .map(|handle_index| MachineInitialHandlePolicy {
                        initial_handle_plan_digest: handle_digest,
                        handle_index,
                        deadline_window_ticks: 10,
                        publication: if local_provider && index == 2 {
                            MachineHandlePublicationProfile::Endpoint(
                                &packaging::qemu_virt_m1_c3::PACKAGE_ENDPOINT_POLICY,
                            )
                        } else if handle_index == 0 {
                            peer.filter(|(target, _, _)| *target == index).map_or(
                                MachineHandlePublicationProfile::None,
                                |(_, _, publication)| publication,
                            )
                        } else {
                            MachineHandlePublicationProfile::None
                        },
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            )
        } else {
            &[]
        };
        let profile_role = role_ids[index];
        let entry = if index == 0 {
            shared::system_boot::PM_ENTRY_CONTRACT_ID
        } else {
            EntryContractId::new([index as u8 + 1; 16]).unwrap()
        };
        root_profiles.push(MachineBootRootProfile {
            root_role_id: profile_role,
            direct_dependency_mask: dependencies[index],
            pm_genesis: index == 0,
            memory_handoff_recipient: index == 1,
            root_image_plan_digest: boot_object_digest(BootObjectKind::RootImagePlan, &plan),
            execution_context_digest: boot_object_digest(
                BootObjectKind::ExecutionContext,
                &context,
            ),
            initial_handle_plan_digest: handle_digest,
            root_image_bytes_digest: boot_object_digest(BootObjectKind::RootImageBytes, &image),
            package_revision_digest: [50 + index as u8; 32],
            ready_contract_digest: if index == 0 {
                shared::system_boot::pm_ready_contract_digest()
            } else {
                [60 + index as u8; 32]
            },
            entry_contract: entry,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
            loader_policy_revision: 1,
            system_workspace_id: workspace,
            workspace_generation: WORKSPACE_GENERATION,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            grant_policy_revision: 1,
            initial_handle_count: publications.len() as u32,
            launch_timeout_ticks: 100,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x8000_0000,
            max_stack_random_padding: 0x100,
            initial_handles: publications,
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        });
        bundle_roots.push(BootBundleRoot {
            root_role_id: profile_role,
            pm_genesis: index == 0,
            kernel_abi_revision: KERNEL_ABI_REVISION,
            root_image_plan_object: (index * 4) as u32,
            execution_context_object: (index * 4 + 1) as u32,
            initial_handle_plan_object: (index * 4 + 2) as u32,
            dependencies: (0..index)
                .filter(|dependency| dependencies[index] & (1 << dependency) != 0)
                .map(|dependency| dependency as u32)
                .collect(),
        });
        objects.extend([
            BootBundleObject {
                kind: BootObjectKind::RootImagePlan,
                bytes: plan,
            },
            BootBundleObject {
                kind: BootObjectKind::ExecutionContext,
                bytes: context,
            },
            BootBundleObject {
                kind: BootObjectKind::InitialHandlePlan,
                bytes: handles,
            },
            BootBundleObject {
                kind: BootObjectKind::RootImageBytes,
                bytes: image,
            },
        ]);
    }
    let kernel = kernel_plan((count * 4 + 1) as u32, stack_bytes, table_bytes);
    objects.push(BootBundleObject {
        kind: BootObjectKind::KernelBootstrapPlan,
        bytes: kernel,
    });
    objects.push(BootBundleObject {
        kind: BootObjectKind::KernelImageBytes,
        bytes: vec![0x55; 8192],
    });
    let bytes = encode_boot_bundle(&BootBundleSpec {
        generation_sequence: 9,
        roots: bundle_roots,
        objects,
    })
    .unwrap();
    let roots = Box::leak(root_profiles.into_boxed_slice());
    let limits = MemoryPageLimits {
        virtual_pages: 16384,
        preserve_pages: 8192,
        resident_pages: 4096,
    };
    let per_root = MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    };
    let memory_roots = Box::leak(
        roots
            .iter()
            .map(|root| MachineBootRootMemoryPolicy {
                root_role_id: root.root_role_id,
                // Opt-in Host fixture only: the original collector has 328 spool pages.
                // Production profiles and budgets are unchanged.
                limits: if audit && root.root_role_id == 3 {
                    MemoryPageLimits { resident_pages: 512, ..per_root }
                } else { per_root },
            })
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
        workspace: limits,
        reserves: MachineMemoryReserves {
            machine_pages: 128,
            workspace_pages: 128,
            pager_pages: 128,
            reclaim_pages: 128,
        },
        roots: memory_roots,
    }));
    let roots = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
    assert!(M1WorkspaceBootPolicyProfile::check_local_roots(system, roots).is_some());
    Fixture {
        roots,
        bytes,
        system,
    }
}

fn handoff(fixture: &Fixture) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
    let source = &fixture.bytes;
    let digest = boot_bundle_digest(source);
    let workspace = if fixture.system { 1 } else { 2 };
    let local_offset = if fixture.system { 4096 } else { 8192 };
    let identity = M1LocalSourceIdentity::new(
        11,
        12,
        11,
        OUTER_DIGEST,
        fixture.system,
        workspace,
        local_offset,
        source.len() as u64,
        digest,
    )
    .unwrap();
    BootPrivateHandoffPage::new(BootPrivateHandoffParts {
        owner: HandoffOwner::HiveBase,
        operation: HandoffOperation::SourcePresented,
        status: HandoffStatus::Success,
        sequence: 1,
        correlation_digest: [0; 32],
        boot_attempt: 11,
        physical_slot_generation: 12,
        source_lease_epoch: 11,
        bundle_bytes: source.len() as u64,
        generation_sequence: 9,
        trust_policy_epoch: 13,
        source_window_id: 11,
        source_window_bytes: (source.len() as u64).next_multiple_of(4096),
        boot_generation: 0,
        resource_operation_floor: 15,
        inventory_transition_sequence: 1,
        timebase_frequency: 1_000_003,
        bundle_digest: digest,
        machine_policy_digest: [0x42; 32],
        block_resource_digest: [0x43; 32],
        inventory_digest: [0x44; 32],
        binding_digest: [0; 32],
        operation_digest: [0; 32],
        receipt_digest: [0; 32],
        failure_reason: 0,
        root_set_digest: [0; 32],
        m1_local_source: Some(identity),
    })
    .unwrap()
    .encode()
    .unwrap()
}

fn state() -> FormalBootstrapMachineState {
    FormalBootstrapMachineState {
        registers: KernelBootstrapEntryRegisters::new(
            1,
            0x4000_0000,
            0x6000_0000,
            0x7000_0000,
            1,
            0,
            0,
            0,
        )
        .unwrap(),
        current_pc: 0x4000_0000,
        current_sp: 0x6000_2ff0,
        current_vsatp: 0,
        current_vsstatus: KERNEL_BOOTSTRAP_ENTRY_VSSTATUS,
        current_vsie: 0,
        current_vstvec: 0,
        current_vsscratch: 0,
    }
}

fn input(fixture: &Fixture) -> FormalKernelBootInput<'static> {
    FormalKernelBootInput::M1Local {
        trust_policy_epoch: 13,
        system: fixture.system,
        roots: fixture.roots,
        placement: placement(),
        stack_bytes: 8192,
        page_table_bytes: 64 * 1024,
    }
}

fn input_with_root_digest_drift(fixture: &Fixture) -> FormalKernelBootInput<'static> {
    let mut root_profiles: Vec<_> = fixture.roots.roots().to_vec();
    root_profiles[0].root_image_plan_digest[0] ^= 1;
    let root_profiles = Box::leak(root_profiles.into_boxed_slice());
    let per_root = MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    };
    let memory_roots = Box::leak(
        root_profiles
            .iter()
            .map(|root| MachineBootRootMemoryPolicy {
                root_role_id: root.root_role_id,
                limits: per_root,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
        workspace: MemoryPageLimits {
            virtual_pages: 16384,
            preserve_pages: 8192,
            resident_pages: 4096,
        },
        reserves: MachineMemoryReserves {
            machine_pages: 128,
            workspace_pages: 128,
            pager_pages: 128,
            reclaim_pages: 128,
        },
        roots: memory_roots,
    }));
    let roots =
        BootServiceSetPolicyProfile::new_with_runtime_memory(root_profiles, memory).unwrap();
    FormalKernelBootInput::M1Local {
        trust_policy_epoch: 13,
        system: fixture.system,
        roots,
        placement: placement(),
        stack_bytes: 8192,
        page_table_bytes: 64 * 1024,
    }
}

#[test]
fn m1_compiled_policy_classifies_only_its_checked_local_foundation() {
    for system in [true, false] {
        let fixture = fixture(system);
        let count = if system { 9 } else { 4 };
        let policy = input(&fixture).root_policy().unwrap();
        assert_eq!(policy.foundation_root_mask(count), Some(7));
        assert_eq!(policy.foundation_root_mask(count + 1), None);
        assert!(ManifestBootRootPolicy::new_m1(13, !system, fixture.roots).is_none());
        assert!(ManifestBootRootPolicy::new_m1(0, system, fixture.roots).is_none());
        // The historical single-kernel adapter retains its all-root health closure.
        let single = ManifestBootRootPolicy::new(13, fixture.roots).unwrap();
        assert_eq!(
            single.foundation_root_mask(count),
            Some((1u16 << count) - 1)
        );

        let mut roots = fixture.roots.roots().to_vec();
        roots[3].direct_dependency_mask &= !(1 << 2);
        let incomplete = BootServiceSetPolicyProfile::new_with_runtime_memory(
            &roots,
            fixture.roots.runtime_memory().unwrap(),
        )
        .unwrap();
        assert!(ManifestBootRootPolicy::new_m1(13, system, incomplete).is_none());
    }
}

#[test]
fn m1_local_system_and_normal_bundles_build_the_original_bootstrap_root() {
    for is_system in [true, false] {
        let fixture = fixture(is_system);
        let page = handoff(&fixture);
        let prepared = input(&fixture)
            .prepare(&fixture.bytes, &page, state())
            .unwrap();
        let presented = BootPrivateHandoffPage::parse_digest_verified(&page)
            .unwrap()
            .page();
        assert_eq!(
            prepared.authenticated.receipt().m1_local_source(),
            presented.m1_local_source()
        );
        assert_eq!(prepared.authenticated.view().bytes(), fixture.bytes);
        assert_eq!(
            prepared.authenticated.view().header().root_count,
            if is_system { 9 } else { 4 }
        );
        let binding = prepared.kernel_binding_digest;
        let arena_base = prepared.page_table_base;
        let mut arena = vec![0u64; prepared.page_table_bytes as usize / 8];
        let root = prepared.commit_page_tables(arena_base, &mut arena).unwrap();
        assert_eq!(root.kernel_binding_digest(), binding);
        assert_eq!(root.decision_vhart(), 1);
        assert_ne!(root.vsatp(), 0);
    }
}

#[test]
fn m1_prepared_authentication_reuses_source_and_rejects_foreign_handoff() {
    let fixture = fixture(true);
    let page = handoff(&fixture);
    let prepared = input(&fixture).prepare(&fixture.bytes, &page, state()).unwrap();
    let authenticated = prepared.authenticated_bundle();
    let mut arena = vec![0; prepared.page_table_bytes as usize / 8];
    let arena_base = prepared.page_table_base;
    prepared.commit_page_tables(arena_base, &mut arena).unwrap();
    assert!(core::ptr::eq(authenticated.view().bytes().as_ptr(), fixture.bytes.as_ptr()));
    let mut wrong = BootPrivateHandoffPage::parse_digest_verified(&page).unwrap().page().parts();
    wrong.trust_policy_epoch += 1;
    let wrong = BootPrivateHandoffPage::new(wrong).unwrap().encode().unwrap();
    let policy = input(&fixture).root_policy().unwrap();
    let mut ledger = std::boxed::Box::new(crate::boot_generation_ledger::BootGenerationLedger::new());
    let mut boot = crate::boot_runtime::ProductionBootGenerationState::heap_new();
    let mut slot = std::boxed::Box::<crate::boot_generation_ledger::BootGenerationMaterialization<'_, '_>>::new_uninit();
    assert_eq!(boot.begin_production_generation_into(
        &mut ledger, authenticated, &wrong, &policy, &mut slot,
    ), Err(shared::kernel_abi::KernelStatus::InvalidDescriptor));
}

#[test]
fn m1_local_rejects_vm_workspace_epoch_and_missing_identity_before_bundle_admission() {
    let fixture = fixture(true);
    let mut page = BootPrivateHandoffPage::parse_digest_verified(&handoff(&fixture))
        .unwrap()
        .page()
        .parts();
    let identity = page.m1_local_source.unwrap();
    page.m1_local_source = Some(
        M1LocalSourceIdentity::new(
            11,
            12,
            11,
            OUTER_DIGEST,
            false,
            1,
            8192,
            fixture.bytes.len() as u64,
            boot_bundle_digest(&fixture.bytes),
        )
        .unwrap(),
    );
    let wrong_vm = BootPrivateHandoffPage::new(page).unwrap().encode().unwrap();
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &wrong_vm, state())
            .unwrap_err(),
        FormalBootstrapError::LocalSourceIdentityMismatch
    );
    let mut parts = BootPrivateHandoffPage::parse_digest_verified(&handoff(&fixture))
        .unwrap()
        .page()
        .parts();
    parts.m1_local_source = Some(
        M1LocalSourceIdentity::new(
            11,
            12,
            11,
            OUTER_DIGEST,
            true,
            2,
            4096,
            fixture.bytes.len() as u64,
            boot_bundle_digest(&fixture.bytes),
        )
        .unwrap(),
    );
    let wrong_workspace = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &wrong_workspace, state())
            .unwrap_err(),
        FormalBootstrapError::LocalSourceIdentityMismatch
    );
    let mut parts = BootPrivateHandoffPage::parse_digest_verified(&handoff(&fixture))
        .unwrap()
        .page()
        .parts();
    parts.trust_policy_epoch = 14;
    let wrong_epoch = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &wrong_epoch, state())
            .unwrap_err(),
        FormalBootstrapError::MachinePolicyMismatch
    );
    let mut parts = BootPrivateHandoffPage::parse_digest_verified(&handoff(&fixture))
        .unwrap()
        .page()
        .parts();
    parts.m1_local_source = None;
    let no_identity = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &no_identity, state())
            .unwrap_err(),
        FormalBootstrapError::LocalSourceIdentityMismatch
    );
    assert_eq!(identity.source_lease_epoch(), 11);

    let invalid_input = FormalKernelBootInput::M1Local {
        trust_policy_epoch: 13,
        system: true,
        roots: fixture.roots,
        placement: placement(),
        stack_bytes: 0,
        page_table_bytes: 64 * 1024,
    };
    assert_eq!(
        invalid_input.root_policy().unwrap_err(),
        FormalBootstrapError::InvalidCompiledInput
    );
}

#[test]
fn m1_local_checks_source_descriptors_kernel_pair_entry_and_canonical_object_order() {
    let fixture = fixture(true);
    let control = handoff(&fixture);
    assert_eq!(
        input_with_root_digest_drift(&fixture)
            .prepare(&fixture.bytes, &control, state())
            .unwrap_err(),
        FormalBootstrapError::LocalRootPolicyMismatch
    );

    // Rebind the whole source to changed payload bytes while preserving the signed object
    // descriptors. The compiled root facts still match those descriptors, so the consumer
    // original authenticator must independently hash the bytes before local policy checks.
    let mut payload_drift = fixture_with_sizes(true, 8192, 64 * 1024);
    let view = shared::boot_bundle::BootBundleView::parse(&payload_drift.bytes).unwrap();
    let offset = view.object(3).unwrap().offset as usize;
    payload_drift.bytes[offset] ^= 1;
    assert_eq!(
        input(&payload_drift)
            .prepare(&payload_drift.bytes, &handoff(&payload_drift), state())
            .unwrap_err(),
        FormalBootstrapError::Bundle(BootGenerationVerificationError::ObjectDigestMismatch {
            index: 3
        }),
    );

    // Re-encode through the canonical writer so the pair size is a structural, digest-consistent change.
    let changed = fixture_with_sizes(true, 4096, 64 * 1024);
    assert_eq!(
        input(&changed)
            .prepare(&changed.bytes, &handoff(&changed), state())
            .unwrap_err(),
        FormalBootstrapError::LocalKernelBuildMismatch
    );

    let mut bad_state = state();
    bad_state.current_vsatp = 1;
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &control, bad_state)
            .unwrap_err(),
        FormalBootstrapError::NotVsBare
    );
    let mut bad_state = state();
    bad_state.current_pc = 0x4000_1000;
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &control, bad_state)
            .unwrap_err(),
        FormalBootstrapError::EntryMismatch
    );
    let mut bad_state = state();
    bad_state.registers =
        KernelBootstrapEntryRegisters::new(1, 0x8000_0000, 0x6000_0000, 0x7000_0000, 1, 0, 0, 0)
            .unwrap();
    assert_eq!(
        input(&fixture)
            .prepare(&fixture.bytes, &control, bad_state)
            .unwrap_err(),
        FormalBootstrapError::PlacementOutsideMachinePolicy
    );

    let reordered = fixture_with_canonical_object_order_error();
    assert_eq!(
        input(&reordered)
            .prepare(&reordered.bytes, &handoff(&reordered), state())
            .unwrap_err(),
        FormalBootstrapError::LocalRootPolicyMismatch
    );
}

fn fixture_with_canonical_object_order_error() -> Fixture {
    let mut result = fixture(true);
    let view = shared::boot_bundle::BootBundleView::parse(&result.bytes).unwrap();
    let mut objects: Vec<_> = (0..view.header().object_count as usize)
        .map(|index| BootBundleObject {
            kind: view.object(index).unwrap().kind,
            bytes: view.object_bytes(index).unwrap().to_vec(),
        })
        .collect();
    objects.swap(0, 4);
    let roots = (0..view.header().root_count as usize)
        .map(|index| {
            let root = view.root(index).unwrap();
            BootBundleRoot {
                root_role_id: root.root_role_id,
                pm_genesis: root.is_pm_genesis(),
                kernel_abi_revision: root.kernel_abi_revision,
                root_image_plan_object: match index {
                    0 => 4,
                    1 => 0,
                    _ => root.root_image_plan_object,
                },
                execution_context_object: root.execution_context_object,
                initial_handle_plan_object: root.initial_handle_plan_object,
                dependencies: (0..root.dependency_count as usize)
                    .map(|local| {
                        view.dependency(root.first_dependency as usize + local)
                            .unwrap()
                    })
                    .collect(),
            }
        })
        .collect();
    result.bytes = encode_boot_bundle(&BootBundleSpec {
        generation_sequence: 9,
        roots,
        objects,
    })
    .unwrap();
    // Every root still refers to the same exact object bytes approved by its compiled profile.
    // Only the local four-object slot order has changed, so this isolates the M1 layout gate.
    assert!(input(&result)
        .root_policy()
        .unwrap()
        .allows_root_set(shared::boot_bundle::BootBundleView::parse(&result.bytes).unwrap()));
    result
}

#[test]
fn single_kernel_input_keeps_full_policy_none_and_epoch_contract() {
    let fixture = fixture(false);
    let mut parts = BootPrivateHandoffPage::parse_digest_verified(&handoff(&fixture))
        .unwrap()
        .page()
        .parts();
    let compiled = FormalKernelBootInput::SingleKernel {
        trust_policy_epoch: 13,
        roots: fixture.roots,
        machine_policy_digest: parts.machine_policy_digest,
        placement: placement(),
    };
    assert_eq!(
        compiled
            .prepare(&fixture.bytes, &handoff(&fixture), state())
            .unwrap_err(),
        FormalBootstrapError::WrongHandoffState
    );
    parts.m1_local_source = None;
    let control = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert!(compiled.prepare(&fixture.bytes, &control, state()).is_ok());
    parts.machine_policy_digest[0] ^= 1;
    let wrong_digest = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        compiled
            .prepare(&fixture.bytes, &wrong_digest, state())
            .unwrap_err(),
        FormalBootstrapError::MachinePolicyMismatch
    );
    parts.machine_policy_digest[0] ^= 1;
    parts.trust_policy_epoch += 1;
    let wrong_epoch = BootPrivateHandoffPage::new(parts)
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        compiled
            .prepare(&fixture.bytes, &wrong_epoch, state())
            .unwrap_err(),
        FormalBootstrapError::MachinePolicyMismatch
    );
}

fn peer_import_intent() -> InitialHandleIntent {
    InitialHandleIntent {
        target_slot: 0,
        source_kind: BootHandleSourceKind::M1SystemEndpointClient,
        resource_key: 0x707,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
        rights: shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
        operation_budget: 8,
        delegation_depth: 0,
        resource_units: shared::system_boot::PACKAGE_QUEUE_UNITS,
        interface_id: shared::package_catalog_service::INTERFACE_ID,
    }
}

// The original protected-source receipt constructors are explicit host fixtures here. This
// reaches the original semantic/source-lifetime proof, not native HS provenance or a Live caller.
fn peer_source_identity(fixture: &Fixture, system: bool) -> M1LocalSourceIdentity {
    M1LocalSourceIdentity::new(
        11,
        12,
        11,
        OUTER_DIGEST,
        system,
        if fixture.system { 1 } else { 2 },
        if system { 4096 } else { 8192 },
        fixture.bytes.len() as u64,
        boot_bundle_digest(&fixture.bytes),
    )
    .unwrap()
}

#[test]
fn m1_peer_import_freezes_exact_subset_in_original_source_lifetime_approval() {
    use crate::boot_generation::*;
    let intent = peer_import_intent();
    let fixture = fixture_with_peer(
        false,
        8192,
        64 * 1024,
        Some((
            3,
            intent,
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
        )),
    );
    let policy = input(&fixture).root_policy().unwrap();
    let source_identity = peer_source_identity(&fixture, false);
    let receipt =
        shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(source_identity, 13, 9)
            .unwrap();
    let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(source_identity);
    let authenticated = verify_authenticated_boot_bundle(&fixture.bytes, receipt).unwrap();
    let mut out = core::mem::MaybeUninit::uninit();
    prepare_verified_boot_generation_source_into(authenticated, lease, &policy, &mut out).unwrap();
    let source = unsafe { out.assume_init() };
    let approval = source.initial_handle_approval(3, 0).unwrap();
    assert_eq!(approval.intent(), intent);
    assert_eq!(approval.peer_endpoint_operation_mask(), Some(3));
    assert_eq!(approval.endpoint_profile(), None);
    assert_eq!(approval.boot_attempt(), 11);
    assert_eq!(approval.physical_slot_generation(), 12);
    assert_eq!(approval.source_lease_epoch(), 11);
    assert_eq!(approval.trust_policy_epoch(), 13);
    assert_eq!(approval.bundle_digest(), boot_bundle_digest(&fixture.bytes));
    assert_eq!(
        approval.initial_handle_plan_digest(),
        fixture.roots.roots()[3].initial_handle_plan_digest
    );
    assert_eq!(approval.deadline_window_ticks(), 10);
    assert_eq!(
        source
            .initial_handle_approval(1, 0)
            .unwrap()
            .peer_endpoint_operation_mask(),
        None
    );
    let single = ManifestBootRootPolicy::new(13, fixture.roots).unwrap();
    let plan = shared::boot_root::InitialHandlePlanView::parse(
        authenticated.view().object_bytes(14).unwrap(),
    )
    .unwrap();
    assert!(!single.allows_handle_plan(3, 11, plan));
}

#[test]
fn m1_peer_import_semantic_gate_rejects_wrong_machine_behavior_role_and_source_kind() {
    use crate::boot_generation::*;
    for (root, publication) in [
        (3, MachineHandlePublicationProfile::None),
        (
            3,
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 32 },
        ),
        (
            2,
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
        ),
    ] {
        let fixture = fixture_with_peer(
            false,
            8192,
            64 * 1024,
            Some((root, peer_import_intent(), publication)),
        );
        let policy = input(&fixture).root_policy().unwrap();
        let identity = peer_source_identity(&fixture, false);
        let receipt =
            shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(identity, 13, 9)
                .unwrap();
        let authenticated = verify_authenticated_boot_bundle(&fixture.bytes, receipt).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &policy).unwrap_err(),
            BootGenerationVerificationError::HandlePlanPolicyDenied {
                root_index: root as u32
            }
        );
    }
    let fixture = fixture_with_peer(
        false,
        8192,
        64 * 1024,
        Some((
            3,
            peer_import_intent(),
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
        )),
    );
    let policy = input(&fixture).root_policy().unwrap();
    let system_receipt = shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(
        peer_source_identity(&fixture, true),
        13,
        9,
    )
    .unwrap();
    let legacy_receipt = shared::boot_bundle::BootBundleAuthenticityReceipt::new(
        11,
        12,
        13,
        9,
        fixture.bytes.len() as u64,
        boot_bundle_digest(&fixture.bytes),
    )
    .unwrap();
    let local = peer_source_identity(&fixture, false);
    let foreign_workspace = M1LocalSourceIdentity::new(
        local.boot_attempt(),
        local.physical_slot_generation(),
        local.source_lease_epoch(),
        local.source_digest(),
        false,
        local.workspace_id() + 1,
        local.local_offset(),
        local.local_bytes(),
        local.local_digest(),
    )
    .unwrap();
    let foreign_receipt =
        shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(foreign_workspace, 13, 9)
            .unwrap();
    for receipt in [system_receipt, legacy_receipt, foreign_receipt] {
        let authenticated = verify_authenticated_boot_bundle(&fixture.bytes, receipt).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &policy).unwrap_err(),
            BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                root_index: 3,
                handle_index: 0
            }
        );
    }
}

/// Shared host input for original Endpoint/materializer consumers. Its source receipt is still
/// an explicit fixture, not native HS provenance or an actual NORMAL4 artifact producer.
pub(crate) fn normal_peer_endpoint_fixture(
    operation_mask: u16,
) -> (
    Vec<u8>,
    crate::boot_generation::ManifestBootRootPolicy<'static>,
    shared::boot_bundle::BootBundleAuthenticityReceipt,
    shared::boot_bundle::BootBundleSourceLeaseReceipt,
) {
    let fixture = fixture_with_peer_provider(
        false,
        8192,
        64 * 1024,
        Some((
            3,
            peer_import_intent(),
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask },
        )),
        true,
    );
    let policy = input(&fixture).root_policy().unwrap();
    let identity = peer_source_identity(&fixture, false);
    let receipt =
        shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(identity, 13, 9).unwrap();
    let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(identity);
    (fixture.bytes, policy, receipt, lease)
}

/// Authenticated Host consumer fixture for original AuditStream rollback, not a Guest source.
pub(crate) fn audit_peer_rollback_fixture() -> (
    Vec<u8>, crate::boot_generation::ManifestBootRootPolicy<'static>,
    shared::boot_bundle::BootBundleAuthenticityReceipt,
    shared::boot_bundle::BootBundleSourceLeaseReceipt,
) {
    let fixture = fixture_with_producers(false, 8192, 64 * 1024, Some((
        3, peer_import_intent(), MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
    )), false, true);
    let policy = input(&fixture).root_policy().unwrap();
    let identity = peer_source_identity(&fixture, false);
    let receipt = shared::boot_bundle::BootBundleAuthenticityReceipt::from_m1_local(identity, 13, 9).unwrap();
    let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(identity);
    (fixture.bytes, policy, receipt, lease)
}
