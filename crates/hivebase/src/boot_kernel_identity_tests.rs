use super::*;

fn local_identity(system: bool) -> M1LocalSourceIdentity {
    M1LocalSourceIdentity::new(
        7,
        11,
        13,
        [0x42; 32],
        system,
        29,
        if system { 4096 } else { 8192 },
        16384,
        [0x31; 32],
    )
    .unwrap()
}

// Data fixtures exercise the original receipt predicate. They have no native backing or route
// admission, and cannot construct an execution record, loan or closure authority.
fn receipt(local: Option<M1LocalSourceIdentity>) -> KernelBootstrapReceipt {
    KernelBootstrapReceipt {
        boot_attempt: 7,
        physical_slot_generation: 11,
        source_lease_epoch: 13,
        bundle_digest: [0x31; 32],
        m1_local_source: local,
        machine_policy_digest: [0x53; 32],
        block_resource_digest: [0x64; 32],
        inventory_digest: [0x75; 32],
        kernel_binding_digest: [0x86; 32],
        kernel_revision_digest: [0xa8; 32],
        receipt_digest: [0x97; 32],
        workspace: WorkspaceResourceIdentity::new(0, 1).unwrap(),
        hgatp_root: 0x4000,
        gstage_root_generation: 13,
        vmid: 1,
        decision_hart: 1,
        entry_registers: KernelBootstrapEntryRegisters::new(
            1,
            0x1000,
            0x2000,
            0x3000,
            shared::boot_kernel::KERNEL_BOOTSTRAP_ABI_REVISION as u64,
            KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1,
            0,
            0,
        )
        .unwrap(),
        entry: 0x4000,
        stack_pointer: 0x5000,
        source_window_id: 17,
        source_window_bytes: 16384,
        control_reservation_epoch: 19,
        resident_reservation_epoch: 20,
        resident_backing_start: 0x8000,
        resident_arena_base: BOOT_PRIVATE_RESIDENT_ARENA_BASE,
        resident_arena_bytes: BOOT_PRIVATE_RESIDENT_ARENA_BYTES,
        resource_operation_floor: 23,
        inventory_transition_sequence: 40,
        timebase_frequency: 1_000_003,
    }
}

fn bound_for(receipt: KernelBootstrapReceipt) -> crate::platform::InventoryBoundReceipt {
    let request = crate::platform::BootGenerationBindingRequest::new(
        5,
        receipt.boot_attempt,
        receipt.physical_slot_generation,
        receipt.source_lease_epoch,
        receipt.bundle_digest,
        receipt.machine_policy_digest,
        receipt.block_resource_digest,
        receipt.inventory_digest,
        receipt.resource_operation_floor,
        1_000_003,
    )
    .and_then(|request| request.with_m1_local_source(receipt.m1_local_source()))
    .unwrap();
    crate::platform::InventoryBoundReceipt::from_test(
        request,
        receipt.inventory_transition_sequence + 1,
    )
    .unwrap()
}

fn change_identity(base: M1LocalSourceIdentity, coordinate: usize) -> M1LocalSourceIdentity {
    let mut bytes = base.canonical_bytes();
    match coordinate {
        0 => bytes[0] += 1,  // attempt
        1 => bytes[8] += 1,  // physical slot generation
        2 => bytes[16] += 1, // source epoch
        3 => bytes[24] ^= 1, // outer digest
        4 => {
            bytes[56] = if base.is_system() { 2 } else { 1 };
            bytes[72..80]
                .copy_from_slice(&if base.is_system() { 8192u64 } else { 4096u64 }.to_le_bytes());
        }
        5 => bytes[64] += 1, // logical workspace
        6 => {
            // normal offset is independently variable; SYSTEM is canonical 4096
            assert!(!base.is_system());
            bytes[72..80].copy_from_slice(&(base.local_offset() + 4096).to_le_bytes());
        }
        7 => bytes[80..88].copy_from_slice(&(base.local_bytes() + 4096).to_le_bytes()),
        8 => bytes[88] ^= 1, // local digest
        _ => unreachable!(),
    }
    M1LocalSourceIdentity::from_canonical_bytes(&bytes).unwrap()
}

#[test]
fn complete_local_identity_matches_only_the_exact_bound_receipt() {
    assert!(receipt(None).matches_bound(bound_for(receipt(None))));
    for system in [true, false] {
        let local = local_identity(system);
        let expected = receipt(Some(local));
        assert_eq!(expected.m1_local_source(), Some(local));
        assert!(expected.matches_bound(bound_for(expected)));
        assert!(!expected.matches_bound(bound_for(receipt(None))));
        assert!(!receipt(None).matches_bound(bound_for(expected)));
        for coordinate in [3, 4, 5, 7] {
            let changed = receipt(Some(change_identity(local, coordinate)));
            assert_eq!(changed.source_lease_epoch, expected.source_lease_epoch);
            assert_eq!(changed.bundle_digest, expected.bundle_digest);
            assert!(!expected.matches_bound(bound_for(changed)));
            assert!(!changed.matches_bound(bound_for(expected)));
        }
        if !system {
            let shifted = receipt(Some(change_identity(local, 6)));
            assert!(!expected.matches_bound(bound_for(shifted)));
        }
    }
}

#[test]
fn original_binding_fields_and_sequence_still_reject_drift() {
    let expected = receipt(None);
    for coordinate in 0..10 {
        let mut changed = expected;
        match coordinate {
            0 => changed.boot_attempt += 1,
            1 => changed.physical_slot_generation += 1,
            2 => changed.source_lease_epoch += 1,
            3 => changed.bundle_digest[0] ^= 1,
            4 => changed.machine_policy_digest[0] ^= 1,
            5 => changed.block_resource_digest[0] ^= 1,
            6 => changed.inventory_digest[0] ^= 1,
            7 => changed.resource_operation_floor += 1,
            8 => changed.inventory_transition_sequence += 1,
            9 => changed.inventory_transition_sequence = u64::MAX,
            _ => unreachable!(),
        }
        if coordinate == 9 {
            assert!(!changed.matches_bound(bound_for(expected)));
        } else {
            assert!(!expected.matches_bound(bound_for(changed)));
        }
    }
}

fn source_hash(identity: Option<M1LocalSourceIdentity>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    update_kernel_source_identity(&mut hasher, identity);
    *hasher.finalize().as_bytes()
}

#[test]
fn receipt_identity_preimage_binds_presence_and_all_nine_coordinates() {
    for system in [true, false] {
        let local = local_identity(system);
        let exact = source_hash(Some(local));
        assert_ne!(exact, source_hash(None));
        for coordinate in 0..9 {
            if system && coordinate == 6 {
                continue;
            }
            assert_ne!(exact, source_hash(Some(change_identity(local, coordinate))));
        }
    }
    assert_eq!(source_hash(None), *blake3::hash(&[0; 120]).as_bytes());
}

#[test]
fn single_kernel_preparation_rejects_m1_before_interpreting_payload() {
    // Length and digest are exact, so an omitted Some gate would proceed to the bundle parser.
    // These bytes deliberately carry no kernel plan: this proves the admission boundary only.
    let bytes = [0u8; 16384];
    let digest = boot_bundle_digest(&bytes);
    let profile = KernelBootstrapMachineProfile::qemu_virt_m1_system_boot(
        [0x53; 32],
        1,
        KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x4200_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x5000_0000, 0x5020_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x6020_0000).unwrap(),
        ])
        .unwrap(),
        KernelDeviceApertureProfile::new(0x7000_0000, 0x7020_0000).unwrap(),
    )
    .unwrap();
    for system in [true, false] {
        let identity = M1LocalSourceIdentity::new(
            7,
            11,
            13,
            [0x42; 32],
            system,
            29,
            if system { 4096 } else { 8192 },
            bytes.len() as u64,
            digest,
        )
        .unwrap();
        let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(identity);
        let presentation =
            BootSourcePresentation::from_test(lease, 42, 15, [0x53; 32], [0x64; 32]).unwrap();
        let source = BootKernelMaterializationSource::from_test(presentation, &bytes);
        assert!(matches!(
            prepare_kernel_bootstrap(&source, profile),
            Err(KernelBootstrapMaterializationError::SourceIdentityMismatch)
        ));
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn channel_request_uses_original_bound_kernel_and_logical_machine_profile() {
    let kernel = receipt(Some(local_identity(true)));
    let request = crate::platform::BootGenerationBindingRequest::new(
        5,
        kernel.boot_attempt,
        kernel.physical_slot_generation,
        kernel.source_lease_epoch,
        kernel.bundle_digest,
        kernel.machine_policy_digest,
        kernel.block_resource_digest,
        kernel.inventory_digest,
        kernel.resource_operation_floor,
        1_000_003,
    )
    .unwrap()
    .with_source_presentation(16384, 2, 17)
    .unwrap()
    .with_m1_local_source(kernel.m1_local_source())
    .unwrap();
    let bound = crate::platform::InventoryBoundReceipt::from_test(request, 41).unwrap();
    let admission = crate::workspace_memory::WorkspaceMemoryBinding {
        machine_policy_epoch: 17,
        boot_service_set_policy_digest: [0x81; 32],
        boot_generation: 0,
        logical_workspace_id: 29,
        logical_workspace_generation: 7,
        physical_workspace: kernel.workspace,
        limits: shared::resource_policy::MemoryPageLimits { virtual_pages: 1, preserve_pages: 1, resident_pages: 1 },
        reserves: shared::boot_policy::MachineMemoryReserves {
            machine_pages: 0,
            workspace_pages: 0,
            pager_pages: 0,
            reclaim_pages: 0,
        },
    };
    let actual = kernel.local_channel_request(bound, admission).unwrap();
    assert_eq!(actual.local.workspace_id, 29);
    assert_eq!(actual.local.workspace_generation, 7);
    assert_ne!(
        actual.local.workspace_generation,
        kernel.workspace.generation()
    );
    assert_eq!(actual.local.kernel_generation, 5);
    assert_ne!(actual.local.kernel_generation, kernel.source_lease_epoch);
    assert_eq!(
        actual.local.kernel_revision,
        kernel.kernel_revision_digest()
    );
    assert_eq!(actual.inventory_binding, bound.binding_digest());
    for coordinate in 0..6 {
        let mut changed = admission;
        match coordinate {
            0 => changed.logical_workspace_id += 1,
            1 => changed.logical_workspace_generation = 0,
            2 => changed.physical_workspace = WorkspaceResourceIdentity::new(1, 1).unwrap(),
            3 => changed.machine_policy_epoch += 1,
            4 => changed.boot_service_set_policy_digest = [0; 32],
            _ => changed.logical_workspace_id = 0,
        }
        assert!(kernel.local_channel_request(bound, changed).is_none());
    }
    for coordinate in 0..4 {
        let mut changed = kernel;
        match coordinate {
            0 => changed.kernel_revision_digest = [0; 32],
            1 => changed.control_reservation_epoch = 0,
            2 => changed.m1_local_source = None,
            _ => changed.inventory_transition_sequence += 1,
        }
        assert!(changed.local_channel_request(bound, admission).is_none());
    }
}
