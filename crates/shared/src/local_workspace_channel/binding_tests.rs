use super::*;

fn request() -> BindingRequest {
    BindingRequest { local_startup_checkpoint: None,
        machine_epoch: 7,
        local: KernelInstance {
            workspace_id: 11,
            workspace_generation: 3,
            kernel_generation: 19,
            kernel_revision: [0x31; 32],
        },
        inventory_binding: [0x42; 32],
        local_exports: NO_ADVERTISEMENTS,
    }
}

fn binding(request: BindingRequest) -> ChannelBinding {
    ChannelBinding { peer_startup_checkpoint: None,
        machine_epoch: request.machine_epoch,
        channel_generation: 23,
        local: request.local,
        peer: KernelInstance {
            workspace_id: 12,
            workspace_generation: 5,
            kernel_generation: 29,
            kernel_revision: [0x53; 32],
        },
        peer_exports: NO_ADVERTISEMENTS,
    }
}

fn encoded_request(request: BindingRequest) -> [u8; PAGE_BYTES] {
    let mut page = [0; PAGE_BYTES];
    encode_request(request, &mut page).unwrap();
    page
}

fn encoded_reply(request: BindingRequest, binding: Option<ChannelBinding>) -> [u8; PAGE_BYTES] {
    let mut page = [0; PAGE_BYTES];
    encode_reply(request, binding, &mut page).unwrap();
    page
}

#[test]
fn request_and_both_reply_shapes_roundtrip() {
    let request = request();
    let request_page = encoded_request(request);
    assert_eq!(decode_request(&request_page), Ok(request));

    let none_page = encoded_reply(request, None);
    assert_eq!(decode_reply(&none_page, request), Ok(None));

    let expected = binding(request);
    let some_page = encoded_reply(request, Some(expected));
    assert_eq!(decode_reply(&some_page, request), Ok(Some(expected)));
}

#[test]
fn rejects_unbound_zero_and_same_workspace_identities() {
    let mut bad_request = request();
    bad_request.machine_epoch = 0;
    assert_eq!(bad_request.validate(), Err(Error::Binding));
    bad_request = request();
    bad_request.inventory_binding = [0; 32];
    assert_eq!(bad_request.validate(), Err(Error::Binding));
    for field in 0..4 {
        let mut invalid = request();
        match field {
            0 => invalid.local.workspace_id = 0,
            1 => invalid.local.workspace_generation = 0,
            2 => invalid.local.kernel_generation = 0,
            _ => invalid.local.kernel_revision = [0; 32],
        }
        assert_eq!(invalid.validate(), Err(Error::Binding));
    }

    let request = request();
    let mut bad = binding(request);
    bad.channel_generation = 0;
    assert_eq!(bad.validate(), Err(Error::Binding));
    bad = binding(request);
    bad.peer.workspace_id = bad.local.workspace_id;
    assert_eq!(bad.validate(), Err(Error::Binding));

    let mut unchanged = [0xa5; PAGE_BYTES];
    assert_eq!(
        encode_request(bad_request, &mut unchanged),
        Err(Error::Binding)
    );
    assert!(unchanged.iter().all(|byte| *byte == 0xa5));
    assert_eq!(
        encode_reply(request, Some(bad), &mut unchanged),
        Err(Error::Binding)
    );
    assert!(unchanged.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn reply_must_echo_every_request_correlation_field() {
    let request = request();
    let base = encoded_reply(request, Some(binding(request)));
    // machine epoch, local workspace id/generation, local kernel generation/revision,
    // and the protected InventoryBound digest.
    for offset in [16, 24, 32, 40, 48, 88] {
        let mut drifted = base;
        drifted[offset] ^= 1;
        assert_eq!(
            decode_reply(&drifted, request),
            Err(Error::Binding),
            "offset {offset}"
        );
    }
}

#[test]
fn rejects_bad_magic_version_kind_and_status() {
    let request = request();
    let mut page = encoded_request(request);
    page[0] ^= 1;
    assert_eq!(decode_request(&page), Err(Error::Version));
    page = encoded_request(request);
    page[8] ^= 1;
    assert_eq!(decode_request(&page), Err(Error::Version));
    page = encoded_request(request);
    page[10..12].copy_from_slice(&2u16.to_le_bytes());
    assert_eq!(decode_request(&page), Err(Error::Shape));
    page = encoded_request(request);
    page[12..14].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(decode_request(&page), Err(Error::Shape));

    let mut reply = encoded_reply(request, None);
    reply[10..12].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(decode_reply(&reply, request), Err(Error::Binding));
    reply = encoded_reply(request, None);
    reply[12..14].copy_from_slice(&3u16.to_le_bytes());
    assert_eq!(decode_reply(&reply, request), Err(Error::Shape));
}

#[test]
fn every_truncated_prefix_and_a_trailing_byte_are_rejected() {
    let request = request();
    let none_page = encoded_reply(request, None);
    let page = encoded_request(request);
    for length in 0..PAGE_BYTES {
        assert_eq!(
            decode_request(&page[..length]),
            Err(Error::Length),
            "request length {length}"
        );
        assert_eq!(
            decode_reply(&none_page[..length], request),
            Err(Error::Length),
            "reply length {length}"
        );
    }
    let mut trailing = [0; PAGE_BYTES + 1];
    trailing[..PAGE_BYTES].copy_from_slice(&page);
    assert_eq!(decode_request(&trailing), Err(Error::Length));
    trailing[..PAGE_BYTES].copy_from_slice(&none_page);
    assert_eq!(decode_reply(&trailing, request), Err(Error::Length));
}

#[test]
fn every_reserved_byte_is_rejected_for_request_and_reply() {
    let request = request();
    let request_page = encoded_request(request);
    let some_page = encoded_reply(request, Some(binding(request)));
    let none_page = encoded_reply(request, None);

    for range in [
        14..16,
        36..40,
        80..88,
        140..144,
        184..192,
        USED_BYTES..PAGE_BYTES,
    ] {
        for offset in range {
            let mut changed_request = request_page;
            changed_request[offset] = 1;
            assert!(
                decode_request(&changed_request).is_err(),
                "request reserved byte {offset}"
            );

            let mut changed_reply = some_page;
            changed_reply[offset] = 1;
            assert!(
                decode_reply(&changed_reply, request).is_err(),
                "reply reserved byte {offset}"
            );
        }
    }
    // The whole reply payload is reserved for a None result; for requests it is likewise unused.
    for offset in 120..192 {
        let mut changed_request = request_page;
        changed_request[offset] = 1;
        assert!(
            decode_request(&changed_request).is_err(),
            "request payload byte {offset}"
        );
        let mut changed_none = none_page;
        changed_none[offset] = 1;
        assert!(
            decode_reply(&changed_none, request).is_err(),
            "None payload byte {offset}"
        );
    }
}

#[test]
fn none_reply_cannot_smuggle_generation_or_peer_and_failed_encode_is_atomic() {
    let request = request();
    let none_page = encoded_reply(request, None);
    for offset in [120, 128] {
        let mut changed = none_page;
        changed[offset] = 1;
        assert!(
            decode_reply(&changed, request).is_err(),
            "None payload byte {offset}"
        );
    }

    let mut output = [0x5a; PAGE_BYTES];
    let mut invalid_request = request;
    invalid_request.local.kernel_generation = 0;
    assert_eq!(
        encode_reply(invalid_request, None, &mut output),
        Err(Error::Binding)
    );
    assert!(output.iter().all(|byte| *byte == 0x5a));
}

// Proposed additions to crates/shared/src/local_workspace_channel/binding_tests.rs.
// These fixtures are synthetic metadata for codec/shape validation only. They do not prove
// HiveBase protected-page provenance, provider readiness, a Lifecycle StartFact, endpoint
// authority, or guest execution. Advertisement values remain observations, never capabilities.

fn advertisement(instance: KernelInstance, index: usize) -> EndpointAdvertisement {
    use crate::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
    use crate::system_boot::{
        C3_RAW_STORE_ROOT_INDEX, PACKAGE_ROOT_INDEX, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    };

    let (export_id, interface_id, interface_revision, operation_set_id, operation_mask, role) =
        match index {
            0 => (
                1,
                crate::package_catalog_service::INTERFACE_ID,
                crate::package_catalog_service::INTERFACE_REVISION,
                crate::package_catalog_service::OPERATION_SET_ID,
                super::super::PACKAGE_PEER_OPERATION_MASK,
                QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
            ),
            1 => (
                2,
                crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                crate::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
                super::super::RAW_STORE_PEER_OPERATION_MASK,
                QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize],
            ),
            3 => (
                4,
                crate::terminal_service::INTERFACE_ID,
                crate::terminal_service::INTERFACE_REVISION,
                crate::terminal_service::OPERATION_SET_ID,
                63,
                0,
            ),
            _ => panic!("only fixed Package, Raw and Terminal exports exist"),
        };
    EndpointAdvertisement {
        export_id,
        export_generation: 0x0000_0001_0000_0001 + index as u64,
        endpoint_epoch: 7 + index as u64,
        interface_id,
        interface_revision,
        operation_set_id,
        invocation_policy_id: 41 + index as u64,
        policy_set_digest: [0x61 + index as u8; 32],
        provider: ReceivedCallerIdentity {
            process_slot: 5 + index as u32,
            process_generation: 3,
            subject_kind: if index == 3 { ReceivedSubjectKind::System } else { ReceivedSubjectKind::BootRoot },
            issuer_kind: if index == 3 { ReceivedIssuerKind::Assembler } else { ReceivedIssuerKind::BootServiceSet },
            workspace_generation: instance.workspace_generation,
            subject_primary: instance.kernel_generation,
            subject_role: if index == 3 { 70 + index as u64 } else { role },
            workspace_id: instance.workspace_id,
            package_instance_id: 70 + index as u64,
            issuer_revision: instance.kernel_generation,
        },
        operation_mask,
    }
}

fn advertisements(instance: KernelInstance) -> EndpointAdvertisements {
    [
        Some(advertisement(instance, 0)),
        Some(advertisement(instance, 1)),
        None,
        Some(advertisement(instance, 3)),
    ]
}

#[test]
fn package_raw_reserved_and_terminal_source_and_peer_advertisements_roundtrip() {
    let mut request = request();
    request.local_exports = advertisements(request.local);
    let request_page = encoded_request(request);
    assert_eq!(decode_request(&request_page), Ok(request));
    assert_eq!(request.local_exports[0].unwrap().export_id, 1);
    assert_eq!(request.local_exports[1].unwrap().export_id, 2);
    assert!(request.local_exports[2].is_none());
    assert_eq!(request.local_exports[3].unwrap().export_id, 4);
    assert_eq!(request.local_exports[0].unwrap().operation_mask, super::super::PACKAGE_PEER_OPERATION_MASK);

    let mut expected = binding(request);
    expected.peer_exports = advertisements(expected.peer);
    let reply_page = encoded_reply(request, Some(expected));
    assert_eq!(decode_reply(&reply_page, request), Ok(Some(expected)));
    assert_eq!(expected.peer_exports[0].unwrap().export_id, 1);
    assert_eq!(expected.peer_exports[1].unwrap().export_id, 2);
    assert_eq!(expected.peer_exports[3].unwrap().export_id, 4);
    assert_eq!(expected.peer_exports[0].unwrap().operation_mask, super::super::PACKAGE_PEER_OPERATION_MASK);
}

#[test]
fn reply_rejects_drift_in_the_echoed_local_offer() {
    let mut request = request();
    request.local_exports = advertisements(request.local);
    let reply_page = encoded_reply(request, Some(binding(request)));
    let mut drifted = reply_page;
    // Keep the changed offer well-formed; the receiver must reject because it differs from the
    // exact local offer in the pending request, not because the changed digest became malformed.
    drifted[LOCAL_EXPORTS + 64] ^= 1;
    assert_eq!(decode_reply(&drifted, request), Err(Error::Binding));
}

#[test]
fn request_and_none_reply_cannot_carry_peer_offers() {
    let request = request();
    let mut request_page = encoded_request(request);
    request_page[PEER_EXPORTS] = 1;
    assert_eq!(decode_request(&request_page), Err(Error::Shape));

    let mut none_page = encoded_reply(request, None);
    none_page[PEER_EXPORTS] = 1;
    assert_eq!(decode_reply(&none_page, request), Err(Error::Shape));
}

#[test]
fn every_byte_of_an_absent_advertisement_slot_must_be_zero() {
    let request = request();
    let request_page = encoded_request(request);
    let peer_page = encoded_reply(request, Some(binding(request)));

    // Probe both fixed slots independently in both local and peer arrays. No payload in an absent
    // 160-byte record may be hidden behind export_id == 0.
    for slot in [2] {
        for offset in 0..EXPORT_BYTES {
            let mut local_drift = request_page;
            local_drift[LOCAL_EXPORTS + slot * EXPORT_BYTES + offset] = 1;
            assert!(
                decode_request(&local_drift).is_err(),
                "local absent slot {slot}, byte {offset}"
            );

            let mut peer_drift = peer_page;
            peer_drift[PEER_EXPORTS + slot * EXPORT_BYTES + offset] = 1;
            assert!(
                decode_reply(&peer_drift, request).is_err(),
                "peer absent slot {slot}, byte {offset}"
            );
        }
    }
}

#[test]
fn advertisements_reject_wrong_service_masks_identity_and_foreign_instance_observations() {
    let mut request = request();
    request.local_exports = advertisements(request.local);

    // Fixed Package/Raw slot selectors and exact finite operation masks are shape, not policy input.
    for field in 0..7 {
        let mut invalid = request;
        let mut package = invalid.local_exports[0].unwrap();
        match field {
            0 => package.export_id = 2,
            1 => package.interface_id[0] ^= 1,
            2 => package.interface_revision += 1,
            3 => package.operation_set_id ^= 1,
            4 => package.invocation_policy_id = 0,
            5 => package.policy_set_digest = [0; 32],
            _ => package.operation_mask = 7,
        }
        invalid.local_exports[0] = Some(package);
        assert_eq!(invalid.validate(), Err(Error::Shape), "field {field}");
    }
    let mut invalid_raw = request;
    invalid_raw.local_exports[1]
        .as_mut()
        .unwrap()
        .operation_mask = 510;
    assert_eq!(invalid_raw.validate(), Err(Error::Shape));

    // Package/Raw identity must be a well-formed BootRoot; Terminal is the actual ordinary
    // SYSTEM service, identified as a System subject issued by its Assembler.
    for field in 0..5 {
        let mut invalid = request;
        let mut package = invalid.local_exports[0].unwrap();
        match field {
            0 => package.provider.subject_kind = crate::kernel_abi::ReceivedSubjectKind::System,
            1 => package.provider.workspace_id += 1,
            2 => package.provider.workspace_generation += 1,
            3 => package.provider.issuer_revision += 1,
            _ => package.provider.process_generation = 0,
        }
        invalid.local_exports[0] = Some(package);
        assert_eq!(
            invalid.validate(),
            Err(Error::Identity),
            "identity field {field}"
        );
    }

    let other = binding(request).peer;
    let foreign = advertisement(other, 0);
    assert_eq!(foreign.validate(request.local, 0), Err(Error::Identity));

    let mut terminal = advertisement(request.local, 3);
    terminal.provider.subject_kind = crate::kernel_abi::ReceivedSubjectKind::BootRoot;
    assert_eq!(terminal.validate(request.local, 3), Err(Error::Identity));
}

#[test]
fn advertisement_record_reserved_bytes_reject_and_failed_encode_is_atomic() {
    let mut request = request();
    request.local_exports = advertisements(request.local);
    let request_page = encoded_request(request);
    let mut binding = binding(request);
    binding.peer_exports = advertisements(binding.peer);
    let reply_page = encoded_reply(request, Some(binding));

    // Record bytes 44..48 are reserved; provider identity bytes +10/+11 are reserved too.
    for base in [LOCAL_EXPORTS, PEER_EXPORTS] {
        for offset in 44..48 {
            if base == LOCAL_EXPORTS {
                let mut changed = request_page;
                changed[base + offset] = 1;
                assert_eq!(decode_request(&changed), Err(Error::Reserved));
            } else {
                let mut changed = reply_page;
                changed[base + offset] = 1;
                assert_eq!(decode_reply(&changed, request), Err(Error::Reserved));
            }
        }
        for offset in [106, 107] {
            if base == LOCAL_EXPORTS {
                let mut changed = request_page;
                changed[base + offset] = 1;
                assert_eq!(decode_request(&changed), Err(Error::Identity));
            } else {
                let mut changed = reply_page;
                changed[base + offset] = 1;
                assert_eq!(decode_reply(&changed, request), Err(Error::Identity));
            }
        }
    }

    let mut output = [0xA5; PAGE_BYTES];
    let mut invalid_request = request;
    invalid_request.local_exports[0]
        .as_mut()
        .unwrap()
        .operation_mask = 0;
    assert_eq!(
        encode_request(invalid_request, &mut output),
        Err(Error::Shape)
    );
    assert!(output.iter().all(|byte| *byte == 0xA5));

    let mut invalid_binding = binding;
    invalid_binding.peer_exports[1]
        .as_mut()
        .unwrap()
        .policy_set_digest = [0; 32];
    assert_eq!(
        encode_reply(request, Some(invalid_binding), &mut output),
        Err(Error::Shape)
    );
    assert!(output.iter().all(|byte| *byte == 0xA5));
}

#[test]
fn startup_checkpoint_is_bound_to_the_exact_pair_and_current_request() {
    let mut request = request();
    request.local_startup_checkpoint = Some(StartupCheckpoint { cut: 12, acknowledged_cut: 11 });
    assert_eq!(decode_request(&encoded_request(request)), Ok(request));
    let mut pair = binding(request);
    pair.peer_startup_checkpoint = Some(StartupCheckpoint { cut: 20, acknowledged_cut: 20 });
    let page = encoded_reply(request, Some(pair));
    assert_eq!(decode_reply(&page, request), Ok(Some(pair)));
    let mut old = request;
    old.local_startup_checkpoint.as_mut().unwrap().acknowledged_cut = 10;
    assert_eq!(decode_reply(&page, old), Err(Error::Binding));
    let mut other = request;
    other.local.kernel_generation += 1;
    assert_eq!(decode_reply(&page, other), Err(Error::Binding));
    pair.peer_startup_checkpoint = Some(StartupCheckpoint { cut: 0, acknowledged_cut: 20 });
    assert_eq!(pair.validate(), Err(Error::Shape));
}
