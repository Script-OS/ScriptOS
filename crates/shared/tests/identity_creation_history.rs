#![cfg(feature = "raw-store-format")]

use shared::identity_creation as ic;
use shared::identity_user_record as ur;
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};

const STORE: [u8; 32] = [0x11; 32];

#[derive(Clone)]
struct Node {
    phase: ic::Phase,
    kind: ic::CreationKind,
    user_id: u64,
    creator: u64,
    name: &'static str,
    token: [u8; 32],
    credential: (u64, u64),
    process: u64,
    workspace: u64,
}

fn caller(
    creator: u64,
    process: u64,
    workspace: u64,
    kind: ic::CreationKind,
) -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: process as u32,
        process_generation: (process + 1) as u32,
        subject_kind: if kind == ic::CreationKind::Bootstrap {
            ReceivedSubjectKind::BootRoot
        } else {
            ReceivedSubjectKind::User
        },
        issuer_kind: if kind == ic::CreationKind::Bootstrap {
            ReceivedIssuerKind::BootServiceSet
        } else {
            ReceivedIssuerKind::Assembler
        },
        workspace_generation: workspace as u32,
        subject_primary: if kind == ic::CreationKind::Bootstrap {
            9
        } else {
            creator
        },
        subject_role: if kind == ic::CreationKind::Bootstrap {
            10
        } else {
            0
        },
        workspace_id: workspace + 1,
        package_instance_id: 6,
        issuer_revision: if kind == ic::CreationKind::Bootstrap {
            9
        } else {
            1
        },
    }
}

fn user_bytes(node: &Node) -> Vec<u8> {
    let input = ur::RecordInput {
        user_id: node.user_id,
        identity_revision: 1,
        created_by: caller(node.creator, node.process, node.workspace, node.kind),
        creation_operation: node.token,
        state: ur::UserState::Active,
        login_name: node.name,
        display_name: Some(node.name),
    };
    let mut bytes = vec![0; ur::MAX_BYTES];
    let len = ur::encode(&input, &mut bytes).unwrap();
    bytes.truncate(len);
    bytes
}

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS RawStore Object v1\0");
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

fn make_chain(nodes: &[Node]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut journals: Vec<Vec<u8>> = Vec::with_capacity(nodes.len());
    let mut users: Vec<Vec<u8>> = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let user = user_bytes(node);
        let input = ic::RecordInput {
            phase: node.phase,
            kind: node.kind,
            sequence: index as u64 + 1,
            reserved_user_id: node.user_id,
            previous: if index == 0 {
                [0; 32]
            } else {
                raw_id(&journals[index - 1])
            },
            store_id: STORE,
            user_record: raw_id(&user),
            initial_membership: [0; 32],
            credential_id: node.credential.0,
            credential_generation: node.credential.1,
        };
        let mut journal = vec![0; ic::BYTES];
        ic::encode(&input, &mut journal).unwrap();
        journals.push(journal);
        users.push(user);
    }
    (journals, users)
}

fn entries<'a>(journals: &'a [Vec<u8>], users: &'a [Vec<u8>]) -> Vec<ic::HistoryEntry<'a>> {
    journals
        .iter()
        .zip(users)
        .map(|(journal, user)| ic::HistoryEntry::parse(journal, user, None).unwrap())
        .collect()
}

fn bootstrap(phase: ic::Phase, user_id: u64, name: &'static str, token: u8) -> Node {
    Node {
        phase,
        kind: ic::CreationKind::Bootstrap,
        user_id,
        creator: 0,
        name,
        token: [token; 32],
        credential: if phase == ic::Phase::Created {
            (10 + user_id, 1)
        } else {
            (0, 0)
        },
        process: 2,
        workspace: 4,
    }
}

fn managed(
    phase: ic::Phase,
    user_id: u64,
    creator: u64,
    name: &'static str,
    token: u8,
    credential: (u64, u64),
) -> Node {
    Node {
        phase,
        kind: ic::CreationKind::Managed,
        user_id,
        creator,
        name,
        token: [token; 32],
        credential: if phase == ic::Phase::Created {
            credential
        } else {
            (0, 0)
        },
        process: 7,
        workspace: 8,
    }
}

#[test]
fn complete_abort_then_bootstrap_and_managed_creation_history() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Aborted, 1, "owner", 1),
        bootstrap(ic::Phase::Prepare, 2, "owner", 2),
        bootstrap(ic::Phase::Created, 2, "owner", 2),
        managed(ic::Phase::Prepare, 3, 2, "alice", 3, (0, 0)),
        managed(ic::Phase::Created, 3, 2, "alice", 3, (21, 1)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    let summary = ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 6).unwrap();
    assert_eq!(summary.created_users, 2);
    assert_eq!(
        summary.latest,
        Some(
            ic::CreationRecord::parse(journals.last().unwrap())
                .unwrap()
                .input()
        )
    );
}

#[test]
fn head_prefix_order_and_budget_are_independently_required() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    let head = raw_id(journals.last().unwrap());
    assert_eq!(
        ic::check_history([0x99; 32], Some(head), &es, 2),
        Err(ic::Error::Link)
    );
    assert_eq!(
        ic::check_history(STORE, Some([0x99; 32]), &es, 2),
        Err(ic::Error::Head)
    );
    assert_eq!(
        ic::check_history(STORE, Some(head), &es[..1], 2),
        Err(ic::Error::Head)
    );
    assert_eq!(
        ic::check_history([0; 32], None, &[], 0),
        Err(ic::Error::Head)
    );
    assert_eq!(
        ic::check_history(STORE, Some([0; 32]), &[], 0),
        Err(ic::Error::Head)
    );
    assert_eq!(
        ic::check_history(STORE, Some(head), &es[1..], 2),
        Err(ic::Error::Incomplete)
    );
    assert_eq!(
        ic::check_history(STORE, Some(head), &[es[0], es[1]], 1),
        Err(ic::Error::Incomplete)
    );
    assert_eq!(
        ic::check_history(STORE, Some(head), &[], 2),
        Err(ic::Error::Incomplete)
    );
    assert_eq!(ic::check_history(STORE, None, &es, 2), Err(ic::Error::Head));
    assert_eq!(
        ic::check_history(STORE, None, &[], 2)
            .unwrap()
            .created_users,
        0
    );
    let reversed = [es[1], es[0]];
    assert_eq!(
        ic::check_history(STORE, Some(head), &reversed, 2),
        Err(ic::Error::Incomplete)
    );
    let (mut bad_journals, bad_users) = make_chain(&nodes);
    bad_journals[1][32..64].fill(0x55);
    let bad_entries = entries(&bad_journals, &bad_users);
    assert_eq!(
        ic::check_history(
            STORE,
            Some(raw_id(bad_journals.last().unwrap())),
            &bad_entries,
            2
        ),
        Err(ic::Error::Link)
    );
}

#[test]
fn bootstrap_token_cannot_be_reused_after_abort() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 4),
        bootstrap(ic::Phase::Aborted, 1, "owner", 4),
        bootstrap(ic::Phase::Prepare, 2, "owner", 4),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 3),
        Err(ic::Error::ReusedOperation)
    );
}

#[test]
fn managed_token_is_bound_to_creator_user_but_not_process_or_workspace() {
    let mut same = managed(ic::Phase::Prepare, 3, 1, "a", 7, (0, 0));
    same.process = 70;
    same.workspace = 80;
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "a", 7, (0, 0)),
        managed(ic::Phase::Aborted, 2, 1, "a", 7, (0, 0)),
        same,
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 5),
        Err(ic::Error::ReusedOperation)
    );

    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "a", 7, (0, 0)),
        managed(ic::Phase::Created, 2, 1, "a", 7, (30, 1)),
        managed(ic::Phase::Prepare, 3, 2, "b", 7, (0, 0)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert!(ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 5).is_ok());
}

#[test]
fn bootstrap_after_managed_abort_is_rejected_by_complete_history() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "a", 2, (0, 0)),
        managed(ic::Phase::Aborted, 2, 1, "a", 2, (0, 0)),
        bootstrap(ic::Phase::Prepare, 3, "later", 3),
        bootstrap(ic::Phase::Aborted, 3, "later", 3),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    // Every adjacent pair is legal; only the earlier Created closes bootstrap globally.
    for pair in es.windows(2) {
        ic::check_successor(pair[0].record(), pair[1].record()).unwrap();
    }
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 6),
        Err(ic::Error::Bootstrap)
    );
}

#[test]
fn creator_must_be_created_and_names_are_only_reserved_by_created_users() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 99, "x", 2, (0, 0)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 3),
        Err(ic::Error::Creator)
    );

    // The candidate cannot become its own creator merely by appearing in Prepare.
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 2, "x", 2, (0, 0)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 3),
        Err(ic::Error::Creator)
    );

    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Aborted, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "x", 2, (0, 0)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 3),
        Err(ic::Error::Creator)
    );

    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "owner", 2, (0, 0)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 3),
        Err(ic::Error::NameConflict)
    );

    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "x", 2, (0, 0)),
        managed(ic::Phase::Aborted, 2, 1, "x", 2, (0, 0)),
        managed(ic::Phase::Prepare, 3, 1, "x", 3, (0, 0)),
        managed(ic::Phase::Created, 3, 1, "x", 3, (31, 1)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert!(ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 6).is_ok());
}

#[test]
fn created_credential_version_cannot_bind_two_users() {
    let nodes = vec![
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
        managed(ic::Phase::Prepare, 2, 1, "a", 2, (0, 0)),
        managed(ic::Phase::Created, 2, 1, "a", 2, (41, 1)),
        managed(ic::Phase::Prepare, 3, 1, "b", 3, (0, 0)),
        managed(ic::Phase::Created, 3, 1, "b", 3, (41, 1)),
    ];
    let (journals, users) = make_chain(&nodes);
    let es = entries(&journals, &users);
    assert_eq!(
        ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 6),
        Err(ic::Error::Credential)
    );

    // Only the exact immutable version is compared here; source binding remains external.
    let mut different_version = nodes;
    different_version.last_mut().unwrap().credential = (41, 2);
    let (journals, users) = make_chain(&different_version);
    let es = entries(&journals, &users);
    assert!(ic::check_history(STORE, Some(raw_id(journals.last().unwrap())), &es, 6).is_ok());
}

#[test]
fn initial_membership_must_match_the_exact_creation_candidate() {
    use shared::assembly_data_grant::PrincipalRef;
    use shared::identity_membership as member;
    let nodes = [
        bootstrap(ic::Phase::Prepare, 1, "owner", 1),
        bootstrap(ic::Phase::Created, 1, "owner", 1),
    ];
    let (original_journals, users) = make_chain(&nodes);
    let user = ur::UserRecord::parse(&users[0]).unwrap().input();
    let candidate = member::RecordInput {
        workspace_id: 77,
        workspace_generation: 3,
        subject: PrincipalRef::User(user.user_id),
        rights: member::Rights {
            admission: 1,
            membership: 3,
            workspace: 1,
        },
        membership_epoch: 1,
        state: member::State::Prepared,
        granted_by: user.created_by,
        operation: user.creation_operation,
    };
    let encode_member = |input: &member::RecordInput| {
        let mut bytes = [0; member::BYTES];
        member::encode(input, &mut bytes).unwrap();
        bytes
    };
    let bind = |bytes: &[u8]| {
        let mut journals = original_journals.clone();
        for i in 0..journals.len() {
            let mut input = ic::CreationRecord::parse(&journals[i]).unwrap().input();
            input.initial_membership = raw_id(bytes);
            if i != 0 {
                input.previous = raw_id(&journals[i - 1]);
            }
            ic::encode(&input, &mut journals[i]).unwrap();
        }
        journals
    };
    let bytes = encode_member(&candidate);
    let journals = bind(&bytes);
    let es: Vec<_> = journals
        .iter()
        .zip(&users)
        .map(|(journal, user)| ic::HistoryEntry::parse(journal, user, Some(&bytes)).unwrap())
        .collect();
    let summary = ic::check_history(STORE, Some(raw_id(&journals[1])), &es, 2).unwrap();
    assert_eq!(summary.created_users, 1);
    // Both phases reference the same immutable Prepared record; no second activation CAS.
    for entry in &es {
        assert_eq!(entry.membership().unwrap().input(), candidate);
    }
    assert_eq!(
        ic::HistoryEntry::parse(&journals[0], &users[0], None).err(),
        Some(ic::Error::Membership)
    );
    assert_eq!(
        ic::HistoryEntry::parse(&original_journals[0], &users[0], Some(&bytes)).err(),
        Some(ic::Error::Membership)
    );
    assert!(
        ic::HistoryEntry::parse(&original_journals[0], &users[0], None)
            .unwrap()
            .membership()
            .is_none()
    );

    let mut wrong_hash = bytes;
    wrong_hash[32] = 4; // Still canonical, but another WorkspaceGeneration and raw object.
    member::MembershipRecord::parse(&wrong_hash).unwrap();
    assert_eq!(
        ic::HistoryEntry::parse(&journals[0], &users[0], Some(&wrong_hash)).err(),
        Some(ic::Error::Membership)
    );

    let mut variants = Vec::new();
    variants.push(member::RecordInput {
        subject: PrincipalRef::User(2),
        ..candidate
    });
    variants.push(member::RecordInput {
        subject: PrincipalRef::Group(1),
        ..candidate
    });
    variants.push(member::RecordInput {
        membership_epoch: 2,
        ..candidate
    });
    for state in [
        member::State::Active,
        member::State::Suspended,
        member::State::Revoked,
    ] {
        variants.push(member::RecordInput { state, ..candidate });
    }
    variants.push(member::RecordInput {
        operation: [2; 32],
        ..candidate
    });
    let mut origin = candidate.granted_by;
    origin.process_generation += 1;
    variants.push(member::RecordInput {
        granted_by: origin,
        ..candidate
    });
    for input in variants {
        // Rebind both journal hashes so rejection tests the semantic binding, not stale hashes.
        let bytes = encode_member(&input);
        let journals = bind(&bytes);
        for (journal, user) in journals.iter().zip(&users) {
            assert_eq!(
                ic::HistoryEntry::parse(journal, user, Some(&bytes)).err(),
                Some(ic::Error::Membership)
            );
        }
    }
}
