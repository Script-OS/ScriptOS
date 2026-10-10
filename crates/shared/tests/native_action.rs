use shared::native_action::{
    valid_declaration_key, DeploymentRealm, Error, NativeActionReference, NativeTargetReference,
    BYTES, MAX_ACTION_NAME_BYTES, TARGET_BYTES,
};

#[test]
fn native_action_reference_has_canonical_system_and_user_encodings() {
    let system = NativeActionReference {
        source_object_id: [0x11; 32],
        realm: DeploymentRealm::System,
        name: "launch",
    };
    let mut bytes = [0xa5; BYTES];
    assert_eq!(system.encode_into(&mut bytes), Ok(BYTES));
    assert_eq!(&bytes[..32], &[0x11; 32]);
    assert_eq!(&bytes[32..40], &[1, 6, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&bytes[40..48], &[0; 8]);
    assert_eq!(&bytes[48..54], b"launch");
    assert!(bytes[54..].iter().all(|byte| *byte == 0));
    assert_eq!(NativeActionReference::parse(&bytes), Ok(system));

    let user = NativeActionReference {
        source_object_id: [0x22; 32],
        realm: DeploymentRealm::User(0x0807_0605_0403_0201),
        name: "worker-1",
    };
    assert_eq!(user.encode_into(&mut bytes), Ok(BYTES));
    assert_eq!(&bytes[32..40], &[2, 8, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&bytes[40..48], &0x0807_0605_0403_0201u64.to_le_bytes());
    assert_eq!(NativeActionReference::parse(&bytes), Ok(user));
}

#[test]
fn ordinary_target_pins_the_full_record_and_preserves_original_action_bytes() {
    for realm in [DeploymentRealm::System, DeploymentRealm::User(u64::MAX)] {
        let action = NativeActionReference {
            source_object_id: [0x11; 32],
            realm,
            name: "launch",
        };
        let target = NativeTargetReference {
            assembly_object_id: [0x22; 32],
            action,
        };
        let mut bytes = [0xa5; TARGET_BYTES + 1];
        assert_eq!(target.encode_into(&mut bytes), Ok(144));
        assert_eq!(bytes[TARGET_BYTES], 0xa5);
        assert_eq!(&bytes[..32], &[0x22; 32]);
        let mut original = [0; BYTES];
        action.encode_into(&mut original).unwrap();
        assert_eq!(&bytes[32..TARGET_BYTES], &original);
        assert_eq!(
            NativeTargetReference::parse(&bytes[..TARGET_BYTES]),
            Ok(target)
        );
        assert_eq!(NativeTargetReference::parse(&original), Err(Error::Length));
        assert_eq!(
            NativeActionReference::parse(&bytes[..TARGET_BYTES]),
            Err(Error::Length)
        );
        assert_eq!(NativeTargetReference::parse(&bytes), Err(Error::Length));

        let mut malformed = bytes;
        malformed[..32].fill(0);
        assert_eq!(
            NativeTargetReference::parse(&malformed[..TARGET_BYTES]),
            Err(Error::AssemblyObjectId)
        );
        malformed = bytes;
        malformed[32..64].fill(0);
        assert_eq!(
            NativeTargetReference::parse(&malformed[..TARGET_BYTES]),
            Err(Error::SourceObjectId)
        );
        malformed = bytes;
        malformed[32 + 34] = 1;
        assert_eq!(
            NativeTargetReference::parse(&malformed[..TARGET_BYTES]),
            Err(Error::Reserved)
        );

        for invalid in [
            NativeTargetReference {
                assembly_object_id: [0; 32],
                ..target
            },
            NativeTargetReference {
                action: NativeActionReference {
                    realm: DeploymentRealm::User(0),
                    ..action
                },
                ..target
            },
            NativeTargetReference {
                action: NativeActionReference {
                    name: "../launch",
                    ..action
                },
                ..target
            },
        ] {
            let mut untouched = [0xa5; TARGET_BYTES];
            assert!(invalid.encode_into(&mut untouched).is_err());
            assert_eq!(untouched, [0xa5; TARGET_BYTES]);
        }
        let mut short = [0xa5; TARGET_BYTES - 1];
        assert_eq!(target.encode_into(&mut short), Err(Error::Length));
        assert_eq!(short, [0xa5; TARGET_BYTES - 1]);
    }
}

#[test]
fn native_action_reference_rejects_noncanonical_or_invalid_components() {
    let reference = NativeActionReference {
        source_object_id: [0x11; 32],
        realm: DeploymentRealm::System,
        name: "action",
    };
    let mut bytes = [0; BYTES];
    reference.encode_into(&mut bytes).unwrap();

    assert_eq!(
        NativeActionReference::parse(&bytes[..BYTES - 1]),
        Err(Error::Length)
    );
    let mut trailing = bytes.to_vec();
    trailing.push(0);
    assert_eq!(NativeActionReference::parse(&trailing), Err(Error::Length));

    let mut zero_source = bytes;
    zero_source[..32].fill(0);
    assert_eq!(
        NativeActionReference::parse(&zero_source),
        Err(Error::SourceObjectId)
    );

    let mut invalid = bytes;
    invalid[34] = 1;
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Reserved));
    invalid = bytes;
    invalid[32] = 9;
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Realm));
    invalid = bytes;
    invalid[40..48].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Realm));
    invalid = bytes;
    invalid[33] = 0;
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Name));
    invalid = bytes;
    invalid[33] = 2;
    invalid[50..].fill(0);
    invalid[48..50].copy_from_slice(&[0xc3, 0x28]);
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Name));

    invalid = bytes;
    invalid[32] = 2;
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Realm));
    invalid[48] = b'/';
    invalid[..32].fill(0);
    assert_eq!(
        NativeActionReference::parse(&invalid),
        Err(Error::SourceObjectId)
    );
    assert_eq!(
        NativeActionReference {
            realm: DeploymentRealm::User(0),
            ..reference
        }
        .encode_into(&mut [0; BYTES]),
        Err(Error::Realm)
    );
    invalid = bytes;
    invalid[48..54].copy_from_slice(b"../bad");
    assert_eq!(NativeActionReference::parse(&invalid), Err(Error::Name));

    assert!(!valid_declaration_key(""));
    assert!(!valid_declaration_key("."));
    assert!(!valid_declaration_key(".."));
    assert!(!valid_declaration_key("a/b"));
    assert!(!valid_declaration_key("a\\b"));
    assert!(!valid_declaration_key("a\n"));
    assert!(valid_declaration_key(&"x".repeat(MAX_ACTION_NAME_BYTES)));
    assert!(!valid_declaration_key(
        &"x".repeat(MAX_ACTION_NAME_BYTES + 1)
    ));
}

#[test]
fn deployment_realm_keeps_its_existing_variable_width_wire_form() {
    let mut bytes = [0; 9];
    assert_eq!(DeploymentRealm::System.encode_into(&mut bytes), Some(1));
    assert_eq!(bytes[0], 1);
    let mut input = &bytes[..1];
    assert_eq!(
        DeploymentRealm::decode(&mut input),
        Some(DeploymentRealm::System)
    );
    assert!(input.is_empty());

    assert_eq!(DeploymentRealm::User(7).encode_into(&mut bytes), Some(9));
    assert_eq!(bytes[0], 2);
    assert_eq!(&bytes[1..9], &7u64.to_le_bytes());
    let mut input = &bytes[..9];
    assert_eq!(
        DeploymentRealm::decode(&mut input),
        Some(DeploymentRealm::User(7))
    );
    assert!(input.is_empty());

    let mut invalid = &[2, 0, 0, 0, 0, 0, 0, 0, 0][..];
    let before = invalid;
    assert_eq!(DeploymentRealm::decode(&mut invalid), None);
    assert_eq!(invalid, before);
}
