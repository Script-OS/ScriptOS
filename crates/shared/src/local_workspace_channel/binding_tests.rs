use super::*;

fn request() -> BindingRequest {
    BindingRequest {
        machine_epoch: 7,
        local: KernelInstance {
            workspace_id: 11,
            workspace_generation: 3,
            kernel_generation: 19,
            kernel_revision: [0x31; 32],
        },
        inventory_binding: [0x42; 32],
    }
}

fn binding(request: BindingRequest) -> ChannelBinding {
    ChannelBinding {
        machine_epoch: request.machine_epoch,
        channel_generation: 23,
        local: request.local,
        peer: KernelInstance {
            workspace_id: 12,
            workspace_generation: 5,
            kernel_generation: 29,
            kernel_revision: [0x53; 32],
        },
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

    for range in [14..16, 36..40, 80..88, 140..144, 184..PAGE_BYTES] {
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
