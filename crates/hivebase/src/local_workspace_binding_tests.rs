//! Data controls for the projection consumed by the original native parent owner.
//! These records cannot enter a kernel, publish a local owner or mint an Endpoint.
use super::*;
use shared::boot_bundle::M1LocalSourceIdentity;
use shared::local_workspace_channel::{binding::BindingRequest, KernelInstance};

fn member(system: bool) -> (BindingRequest, M1LocalSourceIdentity, u64) {
    let id = if system { 29 } else { 31 };
    (
        BindingRequest {
            machine_epoch: 17,
            local: KernelInstance {
                workspace_id: id,
                workspace_generation: if system { 7 } else { 11 },
                kernel_generation: if system { 5 } else { 9 },
                kernel_revision: [if system { 0x35 } else { 0x39 }; 32],
            },
            inventory_binding: [if system { 0x45 } else { 0x49 }; 32],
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
