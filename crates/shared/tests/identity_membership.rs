use shared::assembly_data_grant::PrincipalRef;
use shared::identity_membership as mr;
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn user_caller() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 0x1020_3040,
        process_generation: 0x5060_7080,
        subject_kind: ReceivedSubjectKind::User,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 0x90a0_b0c0,
        subject_primary: 0x1122_3344_5566_7788,
        subject_role: 0,
        workspace_id: 0x99aa_bbcc_ddee_ff00,
        package_instance_id: 0x0102_0304_0506_0708,
        issuer_revision: 0x8877_6655_4433_2211,
    }
}

fn system_caller() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 17,
        process_generation: 19,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 23,
        subject_primary: 29,
        subject_role: 41,
        workspace_id: 37,
        package_instance_id: 41,
        issuer_revision: 29,
    }
}

fn base_input() -> mr::RecordInput {
    mr::RecordInput {
        workspace_id: 0x1122_3344_5566_7788,
        workspace_generation: 0x99aa_bbcc,
        subject: PrincipalRef::User(0x0102_0304_0506_0708),
        rights: mr::Rights {
            admission: mr::admission::ENTER,
            membership: mr::membership::INSPECT | mr::membership::MANAGE,
            workspace: mr::workspace::MANAGE,
        },
        membership_epoch: 0x8877_6655_4433_2211,
        state: mr::State::Active,
        granted_by: user_caller(),
        operation: [0xa5; 32],
    }
}

// Independently assembled wire image; this deliberately does not call encode().
fn golden() -> Vec<u8> {
    let input = base_input();
    let mut bytes = vec![0u8; mr::BYTES];
    bytes[..8].copy_from_slice(b"SOSWMR02");
    put16(&mut bytes, 8, 2);
    put16(&mut bytes, 10, mr::BYTES as u16);
    bytes[12] = input.state as u8;
    bytes[13] = 1;
    bytes[14] = input.rights.admission;
    bytes[15] = input.rights.membership;
    bytes[16] = input.rights.workspace;
    put64(&mut bytes, 24, input.workspace_id);
    put32(&mut bytes, 32, input.workspace_generation);
    put64(&mut bytes, 40, 0x0102_0304_0506_0708);
    put64(&mut bytes, 48, input.membership_epoch);
    // Caller bytes are independent too; do not hide an offset mismatch behind its encoder.
    put32(&mut bytes, 56, 0x1020_3040);
    put32(&mut bytes, 60, 0x5060_7080);
    bytes[64] = 0; // User
    bytes[65] = 0; // Assembler
    put32(&mut bytes, 68, 0x90a0_b0c0);
    put64(&mut bytes, 72, 0x1122_3344_5566_7788);
    put64(&mut bytes, 88, 0x99aa_bbcc_ddee_ff00);
    put64(&mut bytes, 96, 0x0102_0304_0506_0708);
    put64(&mut bytes, 104, 0x8877_6655_4433_2211);
    bytes[112..144].copy_from_slice(&input.operation);
    bytes
}

fn encoded(input: &mr::RecordInput) -> Vec<u8> {
    let mut bytes = vec![0u8; mr::BYTES];
    assert_eq!(mr::encode(input, &mut bytes), Ok(mr::BYTES));
    bytes
}

#[test]
fn independent_golden_decodes_and_preserves_exact_wire_image() {
    let bytes = golden();
    let parsed = mr::MembershipRecord::parse(&bytes).unwrap();
    let input = parsed.input();
    assert_eq!(input.workspace_id, base_input().workspace_id);
    assert_eq!(
        input.workspace_generation,
        base_input().workspace_generation
    );
    assert_eq!(input.subject, base_input().subject);
    assert_eq!(input.rights, base_input().rights);
    assert_eq!(input.membership_epoch, base_input().membership_epoch);
    assert_eq!(input.state, mr::State::Active);
    assert_eq!(input.granted_by, user_caller());
    assert_eq!(input.operation, [0xa5; 32]);
    assert_eq!(parsed.as_bytes(), bytes.as_slice());
    assert_eq!(encoded(&input), bytes);
}

#[test]
fn exact_length_is_required_and_trailing_bytes_are_not_part_of_record() {
    let bytes = golden();
    for length in 0..mr::BYTES {
        assert_eq!(
            mr::MembershipRecord::parse(&bytes[..length]),
            Err(mr::Error::Format)
        );
    }
    let mut long = bytes.clone();
    long.push(0);
    assert_eq!(mr::MembershipRecord::parse(&long), Err(mr::Error::Format));

    let mut output = vec![0x5a; mr::BYTES + 7];
    assert_eq!(mr::encode(&base_input(), &mut output), Ok(mr::BYTES));
    assert_eq!(&output[mr::BYTES..], &[0x5a; 7]);
}

#[test]
fn header_tags_and_every_reserved_region_are_validated() {
    for (at, value) in [
        (0, b'X'),
        (8, 3),
        (10, 143),
        (12, 0),
        (12, 5),
        (13, 0),
        (13, 3),
    ] {
        let mut malformed = golden();
        malformed[at] = value;
        assert_eq!(
            mr::MembershipRecord::parse(&malformed),
            Err(mr::Error::Format)
        );
    }
    for (at, value) in [(14, 2), (15, 4), (16, 2)] {
        let mut malformed = golden();
        malformed[at] = value;
        assert_eq!(
            mr::MembershipRecord::parse(&malformed),
            Err(mr::Error::Rights)
        );
    }
    let mut all_zero = golden();
    all_zero[14..17].fill(0);
    assert_eq!(
        mr::MembershipRecord::parse(&all_zero),
        Err(mr::Error::Rights)
    );
    for at in 17..24 {
        let mut malformed = golden();
        malformed[at] = 1;
        assert_eq!(
            mr::MembershipRecord::parse(&malformed),
            Err(mr::Error::Format)
        );
    }
    for at in 36..40 {
        let mut malformed = golden();
        malformed[at] = 1;
        assert_eq!(
            mr::MembershipRecord::parse(&malformed),
            Err(mr::Error::Format)
        );
    }
}

#[test]
fn both_principal_shapes_and_all_states_are_structurally_valid() {
    for state in [
        mr::State::Prepared,
        mr::State::Active,
        mr::State::Suspended,
        mr::State::Revoked,
    ] {
        for subject in [PrincipalRef::User(55), PrincipalRef::Group(66)] {
            let mut input = base_input();
            input.state = state;
            input.subject = subject;
            assert_eq!(
                mr::MembershipRecord::parse(&encoded(&input))
                    .unwrap()
                    .input(),
                input
            );
        }
    }
}

#[test]
fn rights_require_known_bits_and_at_least_one_grant() {
    let mut input = base_input();
    for rights in [
        mr::Rights {
            admission: 0,
            membership: 0,
            workspace: 0,
        },
        mr::Rights {
            admission: 2,
            membership: 0,
            workspace: 0,
        },
        mr::Rights {
            admission: 0,
            membership: 4,
            workspace: 0,
        },
        mr::Rights {
            admission: 0,
            membership: 0,
            workspace: 2,
        },
    ] {
        input.rights = rights;
        assert_eq!(
            mr::encode(&input, &mut vec![0u8; mr::BYTES]),
            Err(mr::Error::Rights)
        );
    }
    for rights in [
        mr::Rights {
            admission: mr::admission::ENTER,
            membership: 0,
            workspace: 0,
        },
        mr::Rights {
            admission: 0,
            membership: mr::membership::INSPECT,
            workspace: 0,
        },
        mr::Rights {
            admission: 0,
            membership: mr::membership::MANAGE,
            workspace: 0,
        },
        mr::Rights {
            admission: 0,
            membership: 0,
            workspace: mr::workspace::MANAGE,
        },
        mr::Rights {
            admission: mr::admission::ENTER,
            membership: mr::membership::INSPECT,
            workspace: mr::workspace::MANAGE,
        },
    ] {
        input.rights = rights;
        assert!(mr::MembershipRecord::parse(&encoded(&input)).is_ok());
    }
}

#[test]
fn zero_ids_epoch_token_and_invalid_caller_are_rejected() {
    let mut input = base_input();
    for change in [0, 1, 2, 3] {
        let mut candidate = input;
        match change {
            0 => candidate.workspace_id = 0,
            1 => candidate.workspace_generation = 0,
            2 => candidate.membership_epoch = 0,
            _ => candidate.operation = [0; 32],
        }
        assert_eq!(
            mr::encode(&candidate, &mut vec![0u8; mr::BYTES]),
            Err(mr::Error::Format)
        );
    }
    for subject in [PrincipalRef::User(0), PrincipalRef::Group(0)] {
        let candidate = mr::RecordInput { subject, ..input };
        let mut output = [0x5a; mr::BYTES];
        assert_eq!(mr::encode(&candidate, &mut output), Err(mr::Error::Format));
        assert_eq!(output, [0x5a; mr::BYTES]);
    }
    // Exercise decoder validation directly, including every required origin identity field.
    for range in [
        24..32,
        32..36,
        40..48,
        48..56,
        112..144,
        60..64,
        68..72,
        72..80,
        88..96,
        96..104,
        104..112,
    ] {
        let mut bytes = golden();
        bytes[range].fill(0);
        assert_eq!(mr::MembershipRecord::parse(&bytes), Err(mr::Error::Format));
    }
    let mut slot_zero = input;
    slot_zero.granted_by.process_slot = 0; // Slot zero is valid in the original Receive contract.
    assert!(mr::MembershipRecord::parse(&encoded(&slot_zero)).is_ok());
    input.granted_by.process_generation = 0;
    assert_eq!(
        mr::encode(&input, &mut vec![0u8; mr::BYTES]),
        Err(mr::Error::Format)
    );
    let mut malformed = golden();
    malformed[56..112].fill(0);
    assert_eq!(
        mr::MembershipRecord::parse(&malformed),
        Err(mr::Error::Format)
    );
}

#[test]
fn system_caller_is_accepted_and_caller_wire_is_canonical() {
    let mut input = base_input();
    input.granted_by = system_caller();
    let bytes = encoded(&input);
    assert_eq!(bytes[56..112], system_caller().to_le_bytes());
    assert_eq!(mr::MembershipRecord::parse(&bytes).unwrap().input(), input);
    let mut malformed = bytes;
    malformed[66] = 1;
    assert_eq!(
        mr::MembershipRecord::parse(&malformed),
        Err(mr::Error::Format)
    );
}

#[test]
fn bootroot_caller_is_rejected() {
    let mut input = base_input();
    input.granted_by.subject_kind = ReceivedSubjectKind::BootRoot;
    assert_eq!(
        mr::encode(&input, &mut vec![0; mr::BYTES]),
        Err(mr::Error::Format)
    );
}

#[test]
fn encode_preflight_leaves_output_unchanged_on_all_errors() {
    let mut input = base_input();
    input.rights.membership = 0x80;
    let mut output = vec![0x3c; mr::BYTES + 4];
    let before = output.clone();
    assert_eq!(mr::encode(&input, &mut output), Err(mr::Error::Rights));
    assert_eq!(output, before);
    input = base_input();
    input.operation = [0; 32];
    assert_eq!(mr::encode(&input, &mut output), Err(mr::Error::Format));
    assert_eq!(output, before);

    let mut short = vec![0x7e; mr::BYTES - 1];
    let before = short.clone();
    assert_eq!(
        mr::encode(&base_input(), &mut short),
        Err(mr::Error::Output)
    );
    assert_eq!(short, before);
}
