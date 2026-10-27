//! Data controls for the projection consumed by the original native parent owner.
//! These records cannot enter a kernel, publish a local owner or mint an Endpoint.
use super::*;
use shared::boot_bundle::M1LocalSourceIdentity;
use shared::local_workspace_channel::{binding::BindingRequest, KernelInstance};

fn member(system: bool) -> (BindingRequest, M1LocalSourceIdentity, u64) {
    let id = if system { 29 } else { 31 };
    (
        BindingRequest { local_startup_checkpoint: None,
            machine_epoch: 17,
            local: KernelInstance {
                workspace_id: id,
                workspace_generation: if system { 7 } else { 11 },
                kernel_generation: if system { 5 } else { 9 },
                kernel_revision: [if system { 0x35 } else { 0x39 }; 32],
            },
            inventory_binding: [if system { 0x45 } else { 0x49 }; 32],
            local_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
        },
        M1LocalSourceIdentity::new(
            3,
            13,
            19,
            [0x51; 32],
            system,
            id,
            if system { 4096 } else { 8192 },
            4096,
            [0x61; 32],
        )
        .unwrap(),
        if system { 23 } else { 27 },
    )
}

#[test]
fn original_parent_projection_is_symmetric_and_keeps_each_logical_generation() {
    let system = member(true);
    let normal = member(false);
    let a = prepare_local_channel_pair(system, normal).unwrap();
    let b = prepare_local_channel_pair(normal, system).unwrap();
    assert_eq!(a.channel_generation, 27);
    assert_eq!(a.channel_generation, b.channel_generation);
    assert_eq!(a.local, b.peer);
    assert_eq!(a.peer, b.local);
    assert_eq!(a.local.workspace_generation, 7);
    assert_eq!(a.peer.workspace_generation, 11);
    assert_eq!(a.local.kernel_generation, 5);
    assert_eq!(a.peer.kernel_generation, 9);
    assert_ne!(a.local.kernel_generation, system.1.source_lease_epoch());
}

#[test]
fn rejects_stale_parent_tuple_roles_or_workspace_substitution() {
    let system = member(true);
    let normal = member(false);
    for coordinate in [0, 8, 16, 24, 56, 64] {
        let mut changed = normal;
        let mut bytes = changed.1.canonical_bytes();
        if coordinate == 56 {
            bytes[56] = 1;
            bytes[72..80].copy_from_slice(&4096u64.to_le_bytes());
        } else {
            bytes[coordinate] ^= 1;
        }
        changed.1 = M1LocalSourceIdentity::from_canonical_bytes(&bytes).unwrap();
        assert_eq!(
            prepare_local_channel_pair(system, changed),
            Err(BootPrivateHandoffOwnerError::InvalidProvenance),
            "coordinate {coordinate}"
        );
    }
    let mut changed = normal;
    changed.0.local.workspace_id = system.0.local.workspace_id;
    assert!(prepare_local_channel_pair(system, changed).is_err());
    assert!(prepare_local_channel_pair(system, system).is_err());
}

#[test]
fn rejects_invalid_member_or_epoch_without_minting_channel_identity() {
    for coordinate in 0..7 {
        let system = member(true);
        let mut normal = member(false);
        match coordinate {
            0 => normal.0.machine_epoch += 1,
            1 => normal.0.local.kernel_generation = 0,
            2 => normal.0.local.workspace_generation = 0,
            3 => normal.0.local.kernel_revision = [0; 32],
            4 => normal.0.inventory_binding = [0; 32],
            5 => normal.2 = 0,
            _ => normal.2 = system.2,
        }
        assert!(
            prepare_local_channel_pair(system, normal).is_err(),
            "coordinate {coordinate}"
        );
    }
}

fn package_advertisement(
    instance: KernelInstance,
) -> shared::local_workspace_channel::binding::EndpointAdvertisement {
    use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
    shared::local_workspace_channel::binding::EndpointAdvertisement {
        export_id: 1,
        export_generation: 1 << 32,
        endpoint_epoch: 1,
        interface_id: shared::package_catalog_service::INTERFACE_ID,
        interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
        operation_set_id: shared::package_catalog_service::OPERATION_SET_ID,
        invocation_policy_id: 1,
        policy_set_digest: [0x71; 32],
        operation_mask: shared::local_workspace_channel::PACKAGE_PEER_OPERATION_MASK,
        provider: ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: instance.workspace_generation,
            subject_primary: instance.kernel_generation,
            subject_role: 17,
            workspace_id: instance.workspace_id,
            package_instance_id: 37,
            issuer_revision: instance.kernel_generation,
        },
    }
}

#[test]
fn advertisements_replace_only_exact_system_member_observations() {
    let (expected, source, _) = member(true);
    let mut request = expected;
    request.local_exports[0] = Some(package_advertisement(request.local));
    assert_eq!(
        validate_local_channel_advertisement_request(expected, source, request),
        Ok(request.local_exports)
    );
    assert_eq!(
        validate_local_channel_advertisement_request(expected, source, expected),
        Ok(expected.local_exports)
    );
    for field in 0..5 {
        let mut bad = request;
        match field {
            0 => bad.inventory_binding[0] ^= 1,
            1 => bad.machine_epoch += 1,
            2 => bad.local.kernel_revision[0] ^= 1,
            3 => bad.local_exports[0].as_mut().unwrap().provider.workspace_id += 1,
            _ => {
                bad.local_exports[0].as_mut().unwrap().operation_mask = 3;
                assert_eq!(
                    bad.validate(),
                    Err(shared::local_workspace_channel::Error::Shape)
                );
            }
        };
        assert_eq!(
            validate_local_channel_advertisement_request(expected, source, bad),
            Err(BootPrivateHandoffOwnerError::InvalidRequest)
        );
    }
}

#[test]
fn normal_member_cannot_advertise_system_services_or_select_another_owner() {
    let (expected, source, _) = member(false);
    let mut request = expected;
    request.local_exports[0] = Some(package_advertisement(request.local));
    assert!(request.validate().is_ok());
    assert_eq!(
        validate_local_channel_advertisement_request(expected, source, request),
        Err(BootPrivateHandoffOwnerError::InvalidRequest)
    );
    assert_eq!(
        validate_local_channel_advertisement_request(expected, source, expected),
        Ok(expected.local_exports)
    );
    let system = member(true);
    assert_eq!(
        validate_local_channel_advertisement_request(expected, source, system.0),
        Err(BootPrivateHandoffOwnerError::InvalidRequest)
    );
}
