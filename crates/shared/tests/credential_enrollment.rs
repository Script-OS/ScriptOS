use shared::credential_enrollment as ce;

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn input(phase: ce::Phase, sequence: u64, credential_id: u64) -> ce::RecordInput {
    ce::RecordInput {
        phase,
        sequence,
        credential_id,
        previous: if sequence == 1 { [0; 32] } else { [0x91; 32] },
        store_id: [0x17; 32],
        credential_record: [0x22; 32],
        identity_event: [0x33; 32],
    }
}

fn encoded(record: &ce::RecordInput) -> [u8; ce::BYTES] {
    let mut bytes = [0; ce::BYTES];
    assert!(matches!(ce::encode(record, &mut bytes), Ok(ce::BYTES)));
    bytes
}

#[test]
fn independent_golden_round_trip_and_wire_bounds() {
    let mut bytes = [0; ce::BYTES];
    bytes[..8].copy_from_slice(b"SOSCEJ01");
    put16(&mut bytes, 8, 1);
    put16(&mut bytes, 10, ce::BYTES as u16);
    bytes[12] = ce::Phase::Prepared as u8;
    put64(&mut bytes, 16, 1);
    put64(&mut bytes, 24, 1);
    bytes[32..64].fill(0);
    bytes[64..96].fill(0x17);
    bytes[96..128].fill(0x22);
    bytes[128..160].fill(0x33);

    let record = ce::JournalRecord::parse(&bytes).unwrap();
    let got = record.input();
    assert!(got.phase == ce::Phase::Prepared);
    assert_eq!(got.sequence, 1);
    assert_eq!(got.credential_id, 1);
    assert!(got.previous == [0; 32]);
    assert!(got.store_id == [0x17; 32]);
    assert!(got.credential_record == [0x22; 32]);
    assert!(got.identity_event == [0x33; 32]);
    assert!(record.as_bytes() == &bytes);
    assert!(encoded(&got) == bytes);
    let mut output = [0x5a; ce::BYTES + 3];
    assert_eq!(ce::encode(&got, &mut output), Ok(ce::BYTES));
    assert!(output[ce::BYTES..] == [0x5a; 3]);
    let mut short = [0x5a; ce::BYTES - 1];
    assert_eq!(ce::encode(&got, &mut short), Err(ce::Error::Output));
    assert!(short == [0x5a; ce::BYTES - 1]);
    let mut invalid = got;
    invalid.credential_id = 2; // Nonzero, but not the first allocation.
    output.fill(0x5a);
    assert_eq!(ce::encode(&invalid, &mut output), Err(ce::Error::Format));
    assert!(output == [0x5a; ce::BYTES + 3]);

    for length in 0..ce::BYTES {
        assert!(ce::JournalRecord::parse(&bytes[..length]).is_err());
    }
    let mut longer = [0; ce::BYTES + 1];
    longer[..ce::BYTES].copy_from_slice(&bytes);
    assert!(ce::JournalRecord::parse(&longer).is_err());
}

#[test]
fn framing_tags_reserved_bytes_and_required_values_are_rejected() {
    let original = encoded(&input(ce::Phase::Prepared, 1, 1));
    for (at, value) in [(0, b'X'), (12, 0), (12, 4), (13, 1), (14, 1), (15, 1)] {
        let mut bytes = original;
        bytes[at] = value;
        assert!(ce::JournalRecord::parse(&bytes).is_err());
    }
    for (at, value) in [(8, 2u16), (10, 159u16)] {
        let mut bytes = original;
        put16(&mut bytes, at, value);
        assert!(ce::JournalRecord::parse(&bytes).is_err());
    }
    for range in [(16, 24), (24, 32), (64, 96), (96, 128), (128, 160)] {
        let mut bytes = original;
        bytes[range.0..range.1].fill(0);
        assert!(ce::JournalRecord::parse(&bytes).is_err());
    }
    let mut bytes = original;
    bytes[32..64].fill(0x44);
    assert!(ce::JournalRecord::parse(&bytes).is_err());
    let mut mbz = original;
    mbz[13..16].fill(0);
    assert!(ce::JournalRecord::parse(&mbz).is_ok());
}

#[test]
fn phase_sequence_and_genesis_rules_are_enforced() {
    for (phase, sequence) in [
        (ce::Phase::Prepared, 0),
        (ce::Phase::Prepared, 2),
        (ce::Phase::Activated, 1),
        (ce::Phase::Aborted, 1),
    ] {
        let mut record = input(phase, sequence, 1);
        if sequence == 1 {
            record.previous = [0; 32];
        }
        assert!(ce::encode(&record, &mut [0; ce::BYTES]).is_err());
    }
    let mut first = input(ce::Phase::Prepared, 1, 1);
    first.credential_id = 0;
    assert!(ce::encode(&first, &mut [0; ce::BYTES]).is_err());
    for sequence in [u64::MAX - 1, u64::MAX] {
        let mut record = input(ce::Phase::Prepared, sequence, 1);
        record.previous = [0x44; 32];
        assert!(ce::encode(&record, &mut [0; ce::BYTES]).is_err());
    }
    let mut terminal = input(ce::Phase::Activated, 2, 1);
    terminal.previous = [0x44; 32];
    assert!(ce::encode(&terminal, &mut [0; ce::BYTES]).is_ok());
    assert!(ce::encode(
        &input(ce::Phase::Prepared, u64::MAX - 2, u64::MAX),
        &mut [0; ce::BYTES]
    )
    .is_ok());
    assert!(ce::encode(
        &input(ce::Phase::Activated, u64::MAX - 1, u64::MAX),
        &mut [0; ce::BYTES]
    )
    .is_ok());
}

#[cfg(feature = "raw-store-format")]
mod raw_store {
    use super::*;
    use shared::credential_record as cr;
    use shared::identity_creation as ic;
    use shared::identity_user_record as ur;
    use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};

    const STORE: [u8; 32] = [0x17; 32];

    fn raw_id(bytes: &[u8]) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS RawStore Object v1\0");
        hash.update(bytes);
        *hash.finalize().as_bytes()
    }

    fn user_bytes(user_id: u64, operation: [u8; 32]) -> Vec<u8> {
        let mut bytes = vec![0; ur::MAX_BYTES];
        let length = ur::encode(
            &ur::RecordInput {
                user_id,
                identity_revision: 1,
                created_by: ReceivedCallerIdentity {
                    process_slot: 4,
                    process_generation: 2,
                    subject_kind: ReceivedSubjectKind::BootRoot,
                    issuer_kind: ReceivedIssuerKind::BootServiceSet,
                    workspace_generation: 1,
                    subject_primary: 9,
                    subject_role: 10,
                    workspace_id: 1,
                    package_instance_id: 7,
                    issuer_revision: 9,
                },
                creation_operation: operation,
                state: ur::UserState::Active,
                login_name: if user_id == 1 { "owner" } else { "alice" },
                display_name: None,
            },
            &mut bytes,
        )
        .unwrap();
        bytes.truncate(length);
        bytes
    }

    fn identity_event(
        phase: ic::Phase,
        sequence: u64,
        user_id: u64,
        user: &[u8],
        previous: [u8; 32],
        _operation: [u8; 32],
        credential_id: u64,
    ) -> Vec<u8> {
        let mut bytes = vec![0; ic::BYTES];
        let input = ic::RecordInput {
            phase,
            kind: ic::CreationKind::Bootstrap,
            sequence,
            reserved_user_id: user_id,
            previous,
            store_id: STORE,
            user_record: raw_id(user),
            initial_membership: [0; 32],
            credential_id: if phase == ic::Phase::Created {
                credential_id
            } else {
                0
            },
            credential_generation: if phase == ic::Phase::Created { 1 } else { 0 },
        };
        ic::encode(&input, &mut bytes).unwrap();
        bytes
    }

    fn credential_bytes(
        state: cr::State,
        id: u64,
        user_id: u64,
        user: &[u8],
        operation: [u8; 32],
    ) -> Vec<u8> {
        let mut bytes = vec![0; cr::BYTES];
        cr::encode(
            &cr::RecordInput {
                credential_id: id,
                user_id,
                credential_generation: 1,
                changed_sequence: if state == cr::State::Prepared { 1 } else { 2 },
                identity_store: STORE,
                user_record: raw_id(user),
                creation_operation: operation,
                state,
                failure_window: cr::FailureWindow::EMPTY,
                salt: &[0x31; 16],
                verifier: &[0x42; 32],
            },
            &mut bytes,
        )
        .unwrap();
        bytes
    }

    fn enrollment(
        phase: ce::Phase,
        sequence: u64,
        id: u64,
        credential: &[u8],
        identity: &[u8],
        previous: [u8; 32],
    ) -> Vec<u8> {
        let mut bytes = vec![0; ce::BYTES];
        ce::encode(
            &ce::RecordInput {
                phase,
                sequence,
                credential_id: id,
                previous,
                store_id: STORE,
                credential_record: raw_id(credential),
                identity_event: raw_id(identity),
            },
            &mut bytes,
        )
        .unwrap();
        bytes
    }

    #[test]
    fn complete_abort_then_new_activation_history_is_accepted() {
        let op1 = [0x21; 32];
        let user1 = user_bytes(1, op1);
        let prepare_identity = identity_event(ic::Phase::Prepare, 1, 1, &user1, [0; 32], op1, 1);
        let prepared_credential = credential_bytes(cr::State::Prepared, 1, 1, &user1, op1);
        let journal1 = enrollment(
            ce::Phase::Prepared,
            1,
            1,
            &prepared_credential,
            &prepare_identity,
            [0; 32],
        );

        let abort_identity = identity_event(
            ic::Phase::Aborted,
            2,
            1,
            &user1,
            raw_id(&prepare_identity),
            op1,
            1,
        );
        let revoked_credential = credential_bytes(cr::State::Revoked, 1, 1, &user1, op1);
        let journal2 = enrollment(
            ce::Phase::Aborted,
            2,
            1,
            &revoked_credential,
            &abort_identity,
            raw_id(&journal1),
        );

        let op2 = [0x52; 32];
        let user2 = user_bytes(2, op2);
        let prepare_identity2 = identity_event(
            ic::Phase::Prepare,
            3,
            2,
            &user2,
            raw_id(&abort_identity),
            op2,
            2,
        );
        let prepared_credential2 = credential_bytes(cr::State::Prepared, 2, 2, &user2, op2);
        let journal3 = enrollment(
            ce::Phase::Prepared,
            3,
            2,
            &prepared_credential2,
            &prepare_identity2,
            raw_id(&journal2),
        );
        let created_identity2 = identity_event(
            ic::Phase::Created,
            4,
            2,
            &user2,
            raw_id(&prepare_identity2),
            op2,
            2,
        );
        let active_credential2 = credential_bytes(cr::State::Active, 2, 2, &user2, op2);
        let journal4 = enrollment(
            ce::Phase::Activated,
            4,
            2,
            &active_credential2,
            &created_identity2,
            raw_id(&journal3),
        );

        let records = [journal1, journal2, journal3, journal4];
        let credentials = [
            prepared_credential,
            revoked_credential,
            prepared_credential2,
            active_credential2,
        ];
        let identities = [
            prepare_identity,
            abort_identity,
            prepare_identity2,
            created_identity2,
        ];
        let users = [user1.clone(), user1, user2.clone(), user2];
        let source_entries: Vec<_> = identities
            .iter()
            .zip(&users)
            .map(|(event, user)| ic::HistoryEntry::parse(event, user, None).unwrap())
            .collect();
        ic::check_history(STORE, Some(raw_id(&identities[3])), &source_entries, 4).unwrap();
        let entries: Vec<_> = (0..records.len())
            .map(|index| {
                ce::HistoryEntry::parse(
                    &records[index],
                    &credentials[index],
                    &identities[index],
                    &users[index],
                )
                .unwrap_or_else(|_| panic!("entry index {}", index))
            })
            .collect();
        let summary = ce::check_history(STORE, Some(raw_id(&records[3])), &entries, 4).unwrap();
        assert_eq!(summary.active_credentials, 1);
        assert_eq!(summary.latest.unwrap().sequence, 4);
    }

    #[test]
    fn history_entry_rejects_rebound_hashes_and_semantic_variants() {
        let operation = [0x21; 32];
        let user = user_bytes(1, operation);
        let identity = identity_event(ic::Phase::Prepare, 1, 1, &user, [0; 32], operation, 1);
        let credential = credential_bytes(cr::State::Prepared, 1, 1, &user, operation);
        let journal = enrollment(ce::Phase::Prepared, 1, 1, &credential, &identity, [0; 32]);
        assert!(ce::HistoryEntry::parse(&journal, &credential, &identity, &user).is_ok());

        let original_entry =
            ce::HistoryEntry::parse(&journal, &credential, &identity, &user).unwrap();
        let created = identity_event(
            ic::Phase::Created,
            2,
            1,
            &user,
            raw_id(&identity),
            operation,
            1,
        );
        let mut changed_active = credential_bytes(cr::State::Active, 1, 1, &user, operation);
        changed_active[184] ^= 1;
        assert!(cr::CredentialRecord::parse(&changed_active).is_ok());
        let rebound = enrollment(
            ce::Phase::Activated,
            2,
            1,
            &changed_active,
            &created,
            raw_id(&journal),
        );
        let changed_entry =
            ce::HistoryEntry::parse(&rebound, &changed_active, &created, &user).unwrap();
        assert!(ce::check_history(
            STORE,
            Some(raw_id(&rebound)),
            &[original_entry, changed_entry],
            2
        )
        .is_err());

        for (state, changed_sequence) in [
            (cr::State::Prepared, 2u64),
            (cr::State::Active, 1u64),
            (cr::State::Revoked, 1u64),
        ] {
            let mut bad = credential_bytes(state, 1, 1, &user, operation);
            bad[40..48].copy_from_slice(&changed_sequence.to_le_bytes());
            let bad = cr::CredentialRecord::parse(&bad).unwrap();
            let rebound = enrollment(
                ce::Phase::Prepared,
                1,
                1,
                bad.as_bytes(),
                &identity,
                [0; 32],
            );
            assert!(ce::HistoryEntry::parse(&rebound, bad.as_bytes(), &identity, &user).is_err());
        }

        let wrong_identity = identity_event(
            ic::Phase::Aborted,
            2,
            1,
            &user,
            raw_id(&identity),
            operation,
            1,
        );
        let rebound = enrollment(
            ce::Phase::Prepared,
            1,
            1,
            &credential,
            &wrong_identity,
            [0; 32],
        );
        assert!(ce::HistoryEntry::parse(&rebound, &credential, &wrong_identity, &user).is_err());
        let mut wrong_generation = credential.clone();
        put64(&mut wrong_generation, 32, 2);
        cr::CredentialRecord::parse(&wrong_generation).unwrap();
        let rebound = enrollment(
            ce::Phase::Prepared,
            1,
            1,
            &wrong_generation,
            &identity,
            [0; 32],
        );
        assert_eq!(
            ce::HistoryEntry::parse(&rebound, &wrong_generation, &identity, &user).err(),
            Some(ce::Error::Record)
        );

        let active = credential_bytes(cr::State::Active, 1, 1, &user, operation);
        let mut nonempty = active.clone();
        nonempty[216..220].copy_from_slice(&1u32.to_le_bytes());
        nonempty[220..224].copy_from_slice(&1u32.to_le_bytes());
        put64(&mut nonempty, 232, 10);
        cr::CredentialRecord::parse(&nonempty).unwrap();
        let rebound = enrollment(
            ce::Phase::Activated,
            2,
            1,
            &nonempty,
            &created,
            raw_id(&journal),
        );
        assert_eq!(
            ce::HistoryEntry::parse(&rebound, &nonempty, &created, &user).err(),
            Some(ce::Error::Record)
        );

        let wrong_tuple = identity_event(
            ic::Phase::Created,
            2,
            1,
            &user,
            raw_id(&identity),
            operation,
            2,
        );
        let rebound = enrollment(
            ce::Phase::Activated,
            2,
            1,
            &active,
            &wrong_tuple,
            raw_id(&journal),
        );
        assert_eq!(
            ce::HistoryEntry::parse(&rebound, &active, &wrong_tuple, &user).err(),
            Some(ce::Error::Identity)
        );
        let mut wrong_source_hash = journal.clone();
        wrong_source_hash[128..160].fill(0x99);
        assert_eq!(
            ce::HistoryEntry::parse(&wrong_source_hash, &credential, &identity, &user).err(),
            Some(ce::Error::Identity)
        );
    }

    #[test]
    fn history_head_prefix_tail_budget_store_and_duplicate_identity_are_rejected() {
        let operation = [0x21; 32];
        let user = user_bytes(1, operation);
        let identity = identity_event(ic::Phase::Prepare, 1, 1, &user, [0; 32], operation, 1);
        let credential = credential_bytes(cr::State::Prepared, 1, 1, &user, operation);
        let journal = enrollment(ce::Phase::Prepared, 1, 1, &credential, &identity, [0; 32]);
        let entry = ce::HistoryEntry::parse(&journal, &credential, &identity, &user).unwrap();
        let created = identity_event(
            ic::Phase::Created,
            2,
            1,
            &user,
            raw_id(&identity),
            operation,
            1,
        );
        let active = credential_bytes(cr::State::Active, 1, 1, &user, operation);
        let terminal = enrollment(
            ce::Phase::Activated,
            2,
            1,
            &active,
            &created,
            raw_id(&journal),
        );
        let terminal_entry = ce::HistoryEntry::parse(&terminal, &active, &created, &user).unwrap();
        let entries = [entry, terminal_entry];
        let head = raw_id(&terminal);
        assert!(ce::check_history(STORE, Some(head), &entries, 2).is_ok());
        assert!(ce::check_history(STORE, None, &entries, 2).is_err());
        assert_eq!(
            ce::check_history(STORE, Some(head), &entries[1..], 1).err(),
            Some(ce::Error::Incomplete)
        );
        assert_eq!(
            ce::check_history(STORE, Some(head), &entries[..1], 1).err(),
            Some(ce::Error::Head)
        );
        assert_eq!(
            ce::check_history([0x99; 32], Some(head), &entries, 2).err(),
            Some(ce::Error::Link)
        );
        assert_eq!(
            ce::check_history(STORE, Some([0; 32]), &[], 0).err(),
            Some(ce::Error::Head)
        );
        let mut wrong_link = terminal.clone();
        wrong_link[32..64].fill(0x88);
        let broken = [
            ce::HistoryEntry::parse(&journal, &credential, &identity, &user).unwrap(),
            ce::HistoryEntry::parse(&wrong_link, &active, &created, &user).unwrap(),
        ];
        assert_eq!(
            ce::check_history(STORE, Some(raw_id(&wrong_link)), &broken, 2).err(),
            Some(ce::Error::Link)
        );
        assert!(ce::check_history(STORE, Some([0x99; 32]), &entries, 2).is_err());
        assert!(ce::check_history(STORE, Some(head), &entries, 1).is_err());
        assert!(ce::check_history([0; 32], Some(head), &entries, 2).is_err());
        assert!(ce::check_history(STORE, Some(head), &[], 1).is_err());
        assert!(ce::check_history(STORE, None, &[], 1).is_ok());
        assert!(ce::check_history(STORE, None, &[], 0).is_ok());

        let aborted_identity = identity_event(
            ic::Phase::Aborted,
            2,
            1,
            &user,
            raw_id(&identity),
            operation,
            1,
        );
        let revoked = credential_bytes(cr::State::Revoked, 1, 1, &user, operation);
        let aborted = enrollment(
            ce::Phase::Aborted,
            2,
            1,
            &revoked,
            &aborted_identity,
            raw_id(&journal),
        );
        let prepare_again_identity = identity_event(
            ic::Phase::Prepare,
            3,
            1,
            &user,
            raw_id(&aborted_identity),
            operation,
            2,
        );
        let prepare_again_credential =
            credential_bytes(cr::State::Prepared, 2, 1, &user, operation);
        let prepare_again = enrollment(
            ce::Phase::Prepared,
            3,
            2,
            &prepare_again_credential,
            &prepare_again_identity,
            raw_id(&aborted),
        );
        let duplicate_entries = [
            ce::HistoryEntry::parse(&journal, &credential, &identity, &user).unwrap(),
            ce::HistoryEntry::parse(&aborted, &revoked, &aborted_identity, &user).unwrap(),
            ce::HistoryEntry::parse(
                &prepare_again,
                &prepare_again_credential,
                &prepare_again_identity,
                &user,
            )
            .unwrap(),
        ];
        for pair in duplicate_entries.windows(2) {
            ce::check_successor(&pair[0], &pair[1]).unwrap();
        }
        assert_eq!(
            ce::check_history(STORE, Some(raw_id(&prepare_again)), &duplicate_entries, 3).err(),
            Some(ce::Error::ReusedCreation)
        );
    }
}
