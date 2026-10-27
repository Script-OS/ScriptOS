use shared::identity_user_record as ur;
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
        process_slot: 2,
        process_generation: 3,
        subject_kind: ReceivedSubjectKind::User,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 4,
        subject_primary: 7,
        subject_role: 0,
        workspace_id: 5,
        package_instance_id: 6,
        issuer_revision: 8,
    }
}

fn system_caller() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 2,
        process_generation: 3,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 4,
        subject_primary: 9,
        subject_role: 6,
        workspace_id: 5,
        package_instance_id: 6,
        issuer_revision: 9,
    }
}

// Independently assembled wire image; this is deliberately not produced by encode().
fn golden() -> Vec<u8> {
    let login = b"alice";
    let display = b"Alice";
    let total = 136 + login.len() + display.len();
    let mut bytes = vec![0u8; total];
    bytes[..8].copy_from_slice(b"SOSUSR02");
    put16(&mut bytes, 8, 2);
    put16(&mut bytes, 10, 136);
    put32(&mut bytes, 12, total as u32);
    put64(&mut bytes, 16, 7);
    put64(&mut bytes, 24, 3);
    put32(&mut bytes, 32, 2); // process slot
    put32(&mut bytes, 36, 3); // process generation
    bytes[40] = 0; // User
    bytes[41] = 0; // Assembler
    put32(&mut bytes, 44, 4); // workspace generation
    put64(&mut bytes, 48, 7); // original creating UserId
    put64(&mut bytes, 56, 0); // no root role
    put64(&mut bytes, 64, 5); // workspace
    put64(&mut bytes, 72, 6); // package instance
    put64(&mut bytes, 80, 8); // assembly revision
    bytes[88..120].fill(0xa5);
    bytes[120] = 2;
    put16(&mut bytes, 128, login.len() as u16);
    put16(&mut bytes, 130, display.len() as u16);
    bytes[136..136 + login.len()].copy_from_slice(login);
    bytes[136 + login.len()..].copy_from_slice(display);
    bytes
}

fn base_input() -> ur::RecordInput<'static> {
    ur::RecordInput {
        user_id: 7,
        identity_revision: 3,
        created_by: user_caller(),
        creation_operation: [0xa5; 32],
        state: ur::UserState::Active,
        login_name: "alice",
        display_name: Some("Alice"),
    }
}

fn encoded(input: &ur::RecordInput<'_>) -> Vec<u8> {
    let mut bytes = vec![0u8; ur::MAX_BYTES];
    let length = ur::encode(input, &mut bytes).unwrap();
    bytes.truncate(length);
    bytes
}

fn successor(previous: &ur::RecordInput<'_>, next: &ur::RecordInput<'_>) -> Result<(), ur::Error> {
    let previous = encoded(previous);
    let next = encoded(next);
    ur::check_successor(
        &ur::UserRecord::parse(&previous).unwrap(),
        &ur::UserRecord::parse(&next).unwrap(),
    )
}

#[test]
fn independent_golden_decodes_and_round_trips_exactly() {
    let bytes = golden();
    let parsed = ur::UserRecord::parse(&bytes).unwrap();
    assert_eq!(parsed.input(), base_input());
    assert_eq!(parsed.as_bytes(), bytes.as_slice());
    assert_eq!(encoded(&parsed.input()), bytes);
}

#[test]
fn every_truncation_and_declared_length_error_is_rejected() {
    let bytes = golden();
    for length in 0..bytes.len() {
        assert_eq!(
            ur::UserRecord::parse(&bytes[..length]),
            Err(ur::Error::Format)
        );
    }
    let mut too_long = bytes.clone();
    too_long.push(0);
    assert_eq!(ur::UserRecord::parse(&too_long), Err(ur::Error::Format));
    for declared in [bytes.len() - 1, bytes.len() + 1] {
        let mut malformed = bytes.clone();
        put32(&mut malformed, 12, declared as u32);
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    for (at, value) in [(128, 6u16), (130, 6u16)] {
        let mut malformed = bytes.clone();
        put16(&mut malformed, at, value);
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    let mut over_capacity = bytes.clone();
    over_capacity.resize(457, b'a');
    put32(&mut over_capacity, 12, 457);
    put16(&mut over_capacity, 128, 65);
    put16(&mut over_capacity, 130, 256);
    assert_eq!(
        ur::UserRecord::parse(&over_capacity),
        Err(ur::Error::Format)
    );
}

#[test]
fn unknown_version_state_and_record_reserved_bytes_are_rejected() {
    for (at, value) in [(0, 0), (8, 3u8), (10, 135), (120, 0u8), (120, 5u8)] {
        let mut malformed = golden();
        malformed[at] = value;
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    for at in (121..128).chain(132..136) {
        let mut malformed = golden();
        malformed[at] = 1;
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
}

#[test]
fn caller_identity_accepts_user_and_system_sources_but_rejects_bootroot() {
    for caller in [user_caller(), system_caller()] {
        let mut input = base_input();
        input.created_by = caller;
        assert!(ur::UserRecord::parse(&encoded(&input)).is_ok());
    }

    let mut cases = Vec::new();
    let mut caller = user_caller();
    caller.subject_role = 1;
    cases.push(caller);
    caller = user_caller();
    caller.subject_kind = ReceivedSubjectKind::BootRoot;
    cases.push(caller);
    caller = user_caller();
    caller.issuer_kind = ReceivedIssuerKind::BootServiceSet;
    cases.push(caller);
    caller = system_caller();
    caller.subject_primary += 1;
    cases.push(caller);
    caller = system_caller();
    caller.subject_role = 0;
    cases.push(caller);
    caller = user_caller();
    caller.subject_kind = ReceivedSubjectKind::BootRoot;
    cases.push(caller);
    for caller in cases {
        let mut input = base_input();
        input.created_by = caller;
        assert_eq!(
            ur::encode(&input, &mut vec![0u8; ur::MAX_BYTES]),
            Err(ur::Error::Format)
        );
    }

    for (offset, width) in [(36, 4), (44, 4), (48, 8), (64, 8), (72, 8), (80, 8)] {
        let mut malformed = golden();
        malformed[offset..offset + width].fill(0);
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    for at in [40, 41] {
        let mut malformed = golden();
        malformed[at] = 2;
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    let mut malformed = golden();
    malformed[32 + 10] = 1;
    assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
}

#[test]
fn zero_user_revision_and_creation_operation_are_rejected() {
    for field_at in [16, 24] {
        let mut malformed = golden();
        malformed[field_at..field_at + 8].fill(0);
        assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
    }
    let mut malformed = golden();
    malformed[88..120].fill(0);
    assert_eq!(ur::UserRecord::parse(&malformed), Err(ur::Error::Format));
}

#[test]
fn malformed_name_utf8_and_name_boundaries_are_rejected() {
    let mut invalid_login = golden();
    invalid_login[ur::HEADER_BYTES] = 0xff;
    assert_eq!(ur::UserRecord::parse(&invalid_login), Err(ur::Error::Name));
    let mut invalid_display = golden();
    invalid_display[ur::HEADER_BYTES + 5] = 0xff;
    assert_eq!(
        ur::UserRecord::parse(&invalid_display),
        Err(ur::Error::Name)
    );

    let mut input = base_input();
    let login_64 = "é".repeat(32);
    input.login_name = &login_64;
    assert_eq!(input.login_name.len(), ur::MAX_LOGIN_NAME_BYTES);
    assert!(ur::UserRecord::parse(&encoded(&input)).is_ok());
    let login_65 = "é".repeat(32) + "a";
    input.login_name = &login_65;
    assert_eq!(
        ur::encode(&input, &mut vec![0u8; ur::MAX_BYTES]),
        Err(ur::Error::Name)
    );

    let display_256 = "界".repeat(ur::MAX_DISPLAY_NAME_BYTES / 3) + "a";
    input.login_name = "a";
    input.display_name = Some(&display_256);
    assert!(ur::UserRecord::parse(&encoded(&input)).is_ok());
    let display_257 = "界".repeat(ur::MAX_DISPLAY_NAME_BYTES / 3) + "ab";
    input.display_name = Some(&display_257);
    assert_eq!(
        ur::encode(&input, &mut vec![0u8; ur::MAX_BYTES]),
        Err(ur::Error::Name)
    );
}

#[test]
fn names_have_no_normalization_or_casefolding_and_empty_display_is_not_none() {
    let mut input = base_input();
    input.login_name = "é";
    input.display_name = Some("e\u{301}");
    assert_eq!(
        ur::UserRecord::parse(&encoded(&input)).unwrap().input(),
        input
    );
    input.login_name = "Alice";
    assert_eq!(
        ur::UserRecord::parse(&encoded(&input)).unwrap().input(),
        input
    );
    input.login_name = "alice";
    assert_eq!(
        ur::UserRecord::parse(&encoded(&input)).unwrap().input(),
        input
    );
    input.display_name = None;
    assert_eq!(
        ur::UserRecord::parse(&encoded(&input)).unwrap().input(),
        input
    );
    input.display_name = Some("");
    assert_eq!(
        ur::encode(&input, &mut vec![0u8; ur::MAX_BYTES]),
        Err(ur::Error::Name)
    );
}

#[test]
fn v1_name_codepoint_boundaries_are_explicit_and_stable() {
    for character in ['\u{0}', '\u{1f}', '\u{7f}', '\u{009f}'] {
        let text = character.to_string();
        let mut login = base_input();
        login.login_name = &text;
        assert_eq!(
            ur::encode(&login, &mut vec![0u8; ur::MAX_BYTES]),
            Err(ur::Error::Name)
        );
        let mut display = base_input();
        display.display_name = Some(&text);
        assert_eq!(
            ur::encode(&display, &mut vec![0u8; ur::MAX_BYTES]),
            Err(ur::Error::Name)
        );
    }
    for character in [
        ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}',
        '\u{205f}', '\u{3000}', '/', '\\',
    ] {
        let text = character.to_string();
        let mut login = base_input();
        login.login_name = &text;
        assert_eq!(
            ur::encode(&login, &mut vec![0u8; ur::MAX_BYTES]),
            Err(ur::Error::Name),
            "login separator U+{:04X}",
            character as u32
        );
    }
    let mut display_space = base_input();
    display_space.display_name = Some("a\u{a0}b");
    assert!(ur::UserRecord::parse(&encoded(&display_space)).is_ok());
    let mut zero_width = base_input();
    zero_width.login_name = "a\u{200b}b";
    zero_width.display_name = Some("a\u{200b}b");
    assert!(ur::UserRecord::parse(&encoded(&zero_width)).is_ok());
}

#[test]
fn encode_failure_leaves_output_unchanged() {
    let mut output = vec![0x5a; ur::MAX_BYTES];
    let before = output.clone();
    let mut invalid = base_input();
    invalid.user_id = 0;
    assert_eq!(ur::encode(&invalid, &mut output), Err(ur::Error::Format));
    assert_eq!(output, before);
    for name in ["", ".", "..", "a b", "a/b", "a\\b", "a\0b"] {
        invalid = base_input();
        invalid.login_name = name;
        assert_eq!(ur::encode(&invalid, &mut output), Err(ur::Error::Name));
        assert_eq!(output, before);
    }
    let mut short = vec![0x5a; ur::HEADER_BYTES];
    let before = short.clone();
    assert_eq!(
        ur::encode(&base_input(), &mut short),
        Err(ur::Error::Output)
    );
    assert_eq!(short, before);
}

#[test]
fn successor_checks_the_complete_four_by_four_state_matrix() {
    use ur::UserState::{Active, Disabled, Draft, Tombstoned};
    let states = [Draft, Active, Disabled, Tombstoned];
    // Rows/columns: Draft, Active, Disabled, Tombstoned. Independent reviewed transition table.
    let allowed = [
        [true, true, false, false],
        [false, true, true, true],
        [false, true, true, true],
        [false, false, false, false],
    ];
    for (i, previous_state) in states.into_iter().enumerate() {
        for (j, next_state) in states.into_iter().enumerate() {
            let mut previous_input = base_input();
            previous_input.state = previous_state;
            previous_input.identity_revision = 10;
            let mut next_input = previous_input;
            next_input.state = next_state;
            next_input.identity_revision = 11;
            let expected = if allowed[i][j] {
                Ok(())
            } else {
                Err(ur::Error::Revision)
            };
            assert_eq!(successor(&previous_input, &next_input), expected);
        }
    }
}

#[test]
fn successor_requires_strict_increment_and_immutable_creation_provenance() {
    let mut previous = base_input();
    previous.identity_revision = u64::MAX - 1;
    let mut next = previous;
    next.identity_revision = u64::MAX;
    assert_eq!(successor(&previous, &next), Ok(()));

    previous.identity_revision = u64::MAX;
    next.identity_revision = u64::MAX;
    assert_eq!(successor(&previous, &next), Err(ur::Error::Revision));

    let previous = base_input();
    for revision in [1, 2, 3, 5, u64::MAX] {
        let mut next = previous;
        next.identity_revision = revision;
        assert_eq!(successor(&previous, &next), Err(ur::Error::Revision));
    }
    let mut renamed = base_input();
    renamed.identity_revision += 1;
    renamed.login_name = "alice-renamed";
    renamed.display_name = Some("Alice Renamed");
    assert_eq!(successor(&previous, &renamed), Ok(()));

    let mut changed_caller = renamed;
    changed_caller.created_by = system_caller();
    assert_eq!(
        successor(&previous, &changed_caller),
        Err(ur::Error::Revision)
    );
    let mut changed_operation = renamed;
    changed_operation.creation_operation = [0x5a; 32];
    assert_eq!(
        successor(&previous, &changed_operation),
        Err(ur::Error::Revision)
    );
    let mut changed_user = renamed;
    changed_user.user_id += 1;
    assert_eq!(
        successor(&previous, &changed_user),
        Err(ur::Error::Revision)
    );
}
