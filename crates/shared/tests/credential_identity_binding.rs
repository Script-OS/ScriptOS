#![cfg(feature = "raw-store-format")]

use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
use shared::{credential_record as cr, identity_creation as ic, identity_user_record as ur};

const STORE: [u8; 32] = [0x17; 32];

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS RawStore Object v1\0");
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

fn user_bytes() -> Vec<u8> {
    let mut bytes = vec![0; ur::MAX_BYTES];
    let len = ur::encode(
        &ur::RecordInput {
            user_id: 1,
            identity_revision: 1,
            state: ur::UserState::Active,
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
            creation_operation: [0x21; 32],
            login_name: "owner",
            display_name: None,
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(len);
    bytes
}

fn credential(user: &[u8], state: cr::State) -> cr::RecordInput<'static> {
    cr::RecordInput {
        credential_id: 7,
        user_id: 1,
        credential_generation: 1,
        changed_sequence: 1,
        identity_store: STORE,
        user_record: raw_id(user),
        creation_operation: [0x21; 32],
        state,
        failure_window: if state == cr::State::Locked {
            cr::FailureWindow {
                clock_epoch: 1,
                consecutive_failures: 100,
                last_attempt_ticks: 0,
                not_before_ticks: 1,
            }
        } else {
            cr::FailureWindow::EMPTY
        },
        salt: &[0x31; 16],
        verifier: &[0x42; 32],
    }
}

fn creation(user: &[u8], phase: ic::Phase) -> [u8; ic::BYTES] {
    let mut input = ic::RecordInput {
        phase: ic::Phase::Prepare,
        kind: ic::CreationKind::Bootstrap,
        sequence: 1,
        reserved_user_id: 1,
        previous: [0; 32],
        store_id: STORE,
        user_record: raw_id(user),
        initial_membership: [0; 32],
        credential_id: 0,
        credential_generation: 0,
    };
    let mut bytes = [0; ic::BYTES];
    ic::encode(&input, &mut bytes).unwrap();
    if phase != ic::Phase::Prepare {
        input.previous = raw_id(&bytes);
        input.sequence = 2;
        input.phase = phase;
        if phase == ic::Phase::Created {
            input.credential_id = 7;
            input.credential_generation = 1;
        }
        ic::encode(&input, &mut bytes).unwrap();
    }
    bytes
}

#[test]
fn creation_phases_constrain_credential_association_without_activating_it() {
    let user = user_bytes();
    for phase in [ic::Phase::Prepare, ic::Phase::Created, ic::Phase::Aborted] {
        let journal_bytes = creation(&user, phase);
        let fact = ic::CreationRecord::parse(&journal_bytes).unwrap();
        for state in [
            cr::State::Prepared,
            cr::State::Active,
            cr::State::Locked,
            cr::State::Revoked,
        ] {
            let mut bytes = [0; cr::BYTES];
            cr::encode(&credential(&user, state), &mut bytes).unwrap();
            let record = cr::CredentialRecord::parse(&bytes).unwrap();
            let accepted = phase == ic::Phase::Created
                || matches!(state, cr::State::Prepared | cr::State::Revoked);
            assert_eq!(
                record.check_identity_creation(&fact, &user).is_ok(),
                accepted,
                "phase {phase:?}, state {state:?}"
            );
            assert_eq!(record.input().state, state); // Pure inspection never activates a record.
        }
    }
}

#[test]
fn exact_store_candidate_operation_and_created_tuple_are_all_required() {
    let user = user_bytes();
    let journal_bytes = creation(&user, ic::Phase::Created);
    let fact = ic::CreationRecord::parse(&journal_bytes).unwrap();
    for mutation in 0..6 {
        let mut input = credential(&user, cr::State::Prepared);
        match mutation {
            0 => input.identity_store = [0x18; 32],
            1 => input.user_record = [0x19; 32],
            2 => input.creation_operation = [0x22; 32],
            3 => input.user_id = 2,
            4 => input.credential_id = 8,
            _ => input.credential_generation = 2,
        }
        let mut bytes = [0; cr::BYTES];
        cr::encode(&input, &mut bytes).unwrap();
        let record = cr::CredentialRecord::parse(&bytes).unwrap();
        assert_eq!(
            record.check_identity_creation(&fact, &user),
            Err(cr::Error::Identity)
        );
    }
    // Recompute both references around a valid but Disabled candidate. Association still rejects it.
    let mut disabled = user.clone();
    disabled[120] = ur::UserState::Disabled as u8;
    ur::UserRecord::parse(&disabled).unwrap();
    let journal_bytes = creation(&disabled, ic::Phase::Created);
    let fact = ic::CreationRecord::parse(&journal_bytes).unwrap();
    let mut bytes = [0; cr::BYTES];
    cr::encode(&credential(&disabled, cr::State::Prepared), &mut bytes).unwrap();
    let record = cr::CredentialRecord::parse(&bytes).unwrap();
    assert_eq!(
        record.check_identity_creation(&fact, &disabled),
        Err(cr::Error::Identity)
    );
}
