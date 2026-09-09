use shared::credential_record::{self as cr, CredentialRecord, FailureWindow, RecordInput, State};

fn input_with(state: State, window: FailureWindow) -> RecordInput<'static> {
    RecordInput {
        credential_id: 7,
        user_id: 11,
        credential_generation: 13,
        changed_sequence: 17,
        identity_store: [0x11; 32],
        user_record: [0x22; 32],
        creation_operation: [0x33; 32],
        state,
        failure_window: window,
        salt: &[0x44; 16],
        verifier: &[0x55; 32],
    }
}

fn active_input() -> RecordInput<'static> {
    input_with(
        State::Active,
        FailureWindow {
            clock_epoch: 9,
            consecutive_failures: 1,
            last_attempt_ticks: 20,
            not_before_ticks: 21,
        },
    )
}

fn encode(input: &RecordInput<'_>) -> [u8; cr::BYTES] {
    let mut bytes = [0u8; cr::BYTES];
    assert!(matches!(cr::encode(input, &mut bytes), Ok(length) if length == cr::BYTES));
    bytes
}

fn parse_valid(bytes: &[u8]) -> CredentialRecord<'_> {
    match cr::CredentialRecord::parse(bytes) {
        Ok(record) => record,
        Err(_) => panic!(),
    }
}

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn independently_assembled_golden_record_parses() {
    let mut bytes = [0u8; cr::BYTES];
    bytes[..8].copy_from_slice(b"SOSCRD01");
    put16(&mut bytes, 8, 1);
    put16(&mut bytes, 10, cr::BYTES as u16);
    bytes[12] = 1;
    bytes[13] = 2;
    put16(&mut bytes, 14, 1);
    put64(&mut bytes, 16, 7);
    put64(&mut bytes, 24, 11);
    put64(&mut bytes, 32, 13);
    put64(&mut bytes, 40, 17);
    bytes[48..80].fill(0x11);
    bytes[80..112].fill(0x22);
    bytes[112..144].fill(0x33);
    put32(&mut bytes, 144, 2);
    put32(&mut bytes, 148, 0x13);
    put32(&mut bytes, 152, 65_536);
    put32(&mut bytes, 156, 3);
    put32(&mut bytes, 160, 4);
    put16(&mut bytes, 164, 16);
    put16(&mut bytes, 166, 32);
    bytes[168..184].fill(0x44);
    bytes[184..216].fill(0x55);
    put32(&mut bytes, 216, 9);
    put32(&mut bytes, 220, 1);
    put64(&mut bytes, 224, 20);
    put64(&mut bytes, 232, 21);

    let record = parse_valid(&bytes);
    let got = record.input();
    assert_eq!(got.credential_id, 7);
    assert_eq!(got.user_id, 11);
    assert_eq!(got.credential_generation, 13);
    assert_eq!(got.changed_sequence, 17);
    assert!(got.identity_store == [0x11; 32]);
    assert!(got.user_record == [0x22; 32]);
    assert!(got.creation_operation == [0x33; 32]);
    assert!(got.state == State::Active);
    assert_eq!(got.failure_window.clock_epoch, 9);
    assert_eq!(got.failure_window.consecutive_failures, 1);
    assert_eq!(got.failure_window.last_attempt_ticks, 20);
    assert_eq!(got.failure_window.not_before_ticks, 21);
    assert!(got.salt == &[0x44; 16]);
    assert!(got.verifier == &[0x55; 32]);
    assert!(record.as_bytes() == &bytes);
    assert!(encode(&active_input()) == bytes);
}

#[test]
fn encode_round_trip_and_empty_window_are_canonical() {
    let input = input_with(State::Revoked, FailureWindow::EMPTY);
    let mut bytes = [0xa5u8; cr::BYTES];
    assert!(matches!(cr::encode(&input, &mut bytes), Ok(length) if length == cr::BYTES));
    assert!(bytes[240..].iter().all(|byte| *byte == 0));
    let record = parse_valid(&bytes);
    let got = record.input();
    assert!(got.failure_window == FailureWindow::EMPTY);
    assert!(got.salt == &[0x44; 16]);
    assert!(got.verifier == &[0x55; 32]);
}

#[test]
fn parse_rejects_length_magic_revision_type_and_reserved_bytes() {
    let original = encode(&active_input());
    for (offset, value) in [(0, b'X'), (12, 2)] {
        let mut bytes = original;
        bytes[offset] = value;
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    for value in [0, 5] {
        let mut bytes = original;
        bytes[13] = value;
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    for (offset, value) in [(8, 2u16), (10, 255u16)] {
        let mut bytes = original;
        put16(&mut bytes, offset, value);
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    for offset in 240..cr::BYTES {
        let mut bytes = original;
        bytes[offset] = 1;
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    for length in 0..cr::BYTES {
        assert!(cr::CredentialRecord::parse(&original[..length]).is_err());
    }
    let mut longer = [0u8; cr::BYTES + 1];
    longer[..cr::BYTES].copy_from_slice(&original);
    assert!(cr::CredentialRecord::parse(&longer).is_err());
}

#[test]
fn parse_rejects_unknown_or_noncanonical_profile_values() {
    let original = encode(&active_input());
    for (offset, value) in [
        (144, 1u32),
        (144, 3),
        (148, 0x12),
        (148, 0x14),
        (152, 65_535),
        (152, 65_537),
        (156, 2),
        (156, 4),
        (160, 3),
        (160, 5),
    ] {
        let mut bytes = original;
        put32(&mut bytes, offset, value);
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    for (offset, value) in [
        (14, 0u16),
        (14, 2),
        (164, 15),
        (164, 17),
        (166, 31),
        (166, 33),
    ] {
        let mut bytes = original;
        put16(&mut bytes, offset, value);
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
}

#[test]
fn parse_rejects_zero_required_references_and_identifiers() {
    let original = encode(&active_input());
    for (start, end) in [
        (16, 24),
        (24, 32),
        (32, 40),
        (40, 48),
        (48, 80),
        (80, 112),
        (112, 144),
    ] {
        let mut bytes = original;
        bytes[start..end].fill(0);
        assert!(cr::CredentialRecord::parse(&bytes).is_err());
    }
    let mut bytes = original;
    bytes[168..216].fill(0);
    assert!(cr::CredentialRecord::parse(&bytes).is_ok());
}

#[test]
fn window_boundaries_and_state_rules_are_enforced() {
    for count in [0, 1, 99, 100] {
        let window = if count == 0 {
            FailureWindow::EMPTY
        } else {
            FailureWindow {
                clock_epoch: 1,
                consecutive_failures: count,
                last_attempt_ticks: 0,
                not_before_ticks: 1,
            }
        };
        assert!(cr::CredentialRecord::parse(&encode(&input_with(State::Revoked, window))).is_ok());
    }
    for window in [
        FailureWindow {
            clock_epoch: 1,
            ..FailureWindow::EMPTY
        },
        FailureWindow {
            last_attempt_ticks: 1,
            ..FailureWindow::EMPTY
        },
        FailureWindow {
            not_before_ticks: 1,
            ..FailureWindow::EMPTY
        },
        FailureWindow {
            clock_epoch: 0,
            consecutive_failures: 1,
            last_attempt_ticks: 0,
            not_before_ticks: 1,
        },
        FailureWindow {
            clock_epoch: 1,
            consecutive_failures: 1,
            last_attempt_ticks: 3,
            not_before_ticks: 2,
        },
        FailureWindow {
            clock_epoch: 1,
            consecutive_failures: 100,
            last_attempt_ticks: 0,
            not_before_ticks: 1,
        },
    ] {
        let mut bytes = encode(&active_input());
        put32(&mut bytes, 216, window.clock_epoch);
        put32(&mut bytes, 220, window.consecutive_failures);
        put64(&mut bytes, 224, window.last_attempt_ticks);
        put64(&mut bytes, 232, window.not_before_ticks);
        assert_eq!(
            cr::CredentialRecord::parse(&bytes).err(),
            Some(cr::Error::Window)
        );
    }
    let mut bad = active_input();
    bad.failure_window.consecutive_failures = 101;
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_err());
    bad = input_with(State::Active, FailureWindow::EMPTY);
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_ok());
    bad = input_with(
        State::Active,
        FailureWindow {
            clock_epoch: 1,
            consecutive_failures: 1,
            last_attempt_ticks: 3,
            not_before_ticks: 3,
        },
    );
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_err());
    bad = input_with(
        State::Prepared,
        FailureWindow {
            clock_epoch: 1,
            consecutive_failures: 1,
            last_attempt_ticks: 0,
            not_before_ticks: 1,
        },
    );
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_err());
    bad = input_with(
        State::Locked,
        FailureWindow {
            clock_epoch: 1,
            consecutive_failures: 99,
            last_attempt_ticks: 0,
            not_before_ticks: 1,
        },
    );
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_err());
    bad = input_with(State::Prepared, FailureWindow::EMPTY);
    assert!(cr::encode(&bad, &mut [0u8; cr::BYTES]).is_ok());
}

#[test]
fn encode_preflights_without_modifying_output() {
    let mut output = [0xa5u8; cr::BYTES - 1];
    let before = output;
    assert!(cr::encode(&active_input(), &mut output).is_err());
    assert!(output == before);
    let mut output = [0xa5u8; cr::BYTES];
    let before = output;
    let mut invalid = active_input();
    invalid.credential_id = 0;
    assert!(cr::encode(&invalid, &mut output).is_err());
    assert!(output == before);
    invalid = input_with(State::Locked, FailureWindow::EMPTY);
    assert_eq!(cr::encode(&invalid, &mut output), Err(cr::Error::Window));
    assert!(output == before);
    let mut output = [0xa5; cr::BYTES + 7];
    assert_eq!(cr::encode(&active_input(), &mut output), Ok(cr::BYTES));
    assert!(output[cr::BYTES..] == [0xa5; 7]);
}

#[cfg(feature = "raw-store-format")]
#[test]
fn successor_state_matrix_and_immutable_revision_rules() {
    let cases = [
        (State::Prepared, State::Prepared, false),
        (State::Prepared, State::Active, true),
        (State::Prepared, State::Locked, false),
        (State::Prepared, State::Revoked, true),
        (State::Active, State::Prepared, false),
        (State::Active, State::Active, true),
        (State::Active, State::Locked, true),
        (State::Active, State::Revoked, true),
        (State::Locked, State::Prepared, false),
        (State::Locked, State::Active, false),
        (State::Locked, State::Locked, false),
        (State::Locked, State::Revoked, true),
        (State::Revoked, State::Prepared, false),
        (State::Revoked, State::Active, false),
        (State::Revoked, State::Locked, false),
        (State::Revoked, State::Revoked, false),
    ];
    for (from, to, valid) in cases {
        let previous_bytes = encode(&input_with(
            from,
            if from == State::Locked {
                FailureWindow {
                    clock_epoch: 1,
                    consecutive_failures: 100,
                    last_attempt_ticks: 0,
                    not_before_ticks: 1,
                }
            } else {
                FailureWindow::EMPTY
            },
        ));
        let previous = parse_valid(&previous_bytes);
        let mut next_input = input_with(
            to,
            if to == State::Locked {
                FailureWindow {
                    clock_epoch: 1,
                    consecutive_failures: 100,
                    last_attempt_ticks: 0,
                    not_before_ticks: 1,
                }
            } else {
                FailureWindow::EMPTY
            },
        );
        next_input.changed_sequence = 18;
        let next_bytes = encode(&next_input);
        let next = parse_valid(&next_bytes);
        let result = cr::check_same_version_successor(&previous, &next);
        assert_eq!(result.is_ok(), valid);
    }

    let previous_bytes = encode(&input_with(State::Active, FailureWindow::EMPTY));
    let previous = parse_valid(&previous_bytes);
    for mutate in 0..8 {
        let mut changed = input_with(State::Active, FailureWindow::EMPTY);
        changed.changed_sequence = 18;
        match mutate {
            0 => changed.credential_id += 1,
            1 => changed.user_id += 1,
            2 => changed.credential_generation += 1,
            3 => changed.identity_store = [0x66; 32],
            4 => changed.user_record = [0x77; 32],
            5 => changed.creation_operation = [0x88; 32],
            6 => changed.salt = &[0x99; 16],
            _ => changed.verifier = &[0xaa; 32],
        }
        let next_bytes = encode(&changed);
        let next = parse_valid(&next_bytes);
        assert!(cr::check_same_version_successor(&previous, &next).is_err());
    }
    let mut overflow = input_with(State::Active, FailureWindow::EMPTY);
    let previous_max_bytes = encode(&RecordInput {
        changed_sequence: u64::MAX,
        ..input_with(State::Active, FailureWindow::EMPTY)
    });
    let previous_max = parse_valid(&previous_max_bytes);
    overflow.changed_sequence = 1;
    let overflow_next_bytes = encode(&overflow);
    let overflow_next = parse_valid(&overflow_next_bytes);
    assert!(cr::check_same_version_successor(&previous_max, &overflow_next).is_err());
    overflow.changed_sequence = u64::MAX;
    let next_bytes = encode(&overflow);
    let next = parse_valid(&next_bytes);
    assert!(cr::check_same_version_successor(&previous, &next).is_err());
    overflow.changed_sequence = 17;
    let next_bytes = encode(&overflow);
    let next = parse_valid(&next_bytes);
    assert!(cr::check_same_version_successor(&previous, &next).is_err());
}
