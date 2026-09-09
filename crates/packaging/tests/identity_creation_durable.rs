//! Original raw Head CAS visibility and crash snapshots, not target service or credential admission.
use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};
use shared::assembly_data_grant::PrincipalRef;
use shared::identity_creation::{
    self as journal, CreationKind, CreationRecord, Phase, RecordInput,
};
use shared::identity_membership as member;
use shared::identity_user_record::{self as user_wire, UserState};
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
use shared::raw_store::*;

#[path = "support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "support/raw_store_write.rs"]
mod raw_store_write;
use raw_store_mount::{mount, read_page};
use raw_store_write::{boot, cas, lookup_object, lookup_ref, put, Event};

const STORE: [u8; 32] = [0x79; 32];
const CAPACITY: u64 = RAW_STORE_MINIMUM_CAPACITY_BYTES;
const SEGMENTS: usize = ((CAPACITY - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;

fn domain() -> RawStoreDomainId {
    RawStoreDomainId::new(2).unwrap()
}
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
fn formatter() -> Vec<u8> {
    let path = std::env::temp_dir().join(format!(
        "scriptos-identity-creation-{}-{}.raw",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    build_raw_store_image(RawStoreImageBuildSpec {
        output_path: &path,
        capacity_blocks: CAPACITY / 512,
        logical_block_bytes: 512,
        store_id: STORE,
    })
    .unwrap();
    let image = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    image
}

/// A crash drops writes not covered by a Flush, or lets their submitted prefix reach media.
/// Enumerating every event cut covers every prefix before/after both Flush operations, including
/// a complete anchor reaching media before its second Flush reply. No in-memory owner is reused.
fn snapshot(base: &[u8], events: &[Event], cut: usize, persist_pending: bool) -> Vec<u8> {
    let mut image = base.to_vec();
    let mut pending = Vec::new();
    for event in &events[..cut] {
        match event {
            Event::Write(offset, page) => pending.push((*offset, page.as_ref())),
            Event::Flush => {
                for (offset, page) in pending.drain(..) {
                    image[offset as usize..offset as usize + RAW_STORE_PAGE_BYTES]
                        .copy_from_slice(page);
                }
            }
        }
    }
    if persist_pending {
        for (offset, page) in pending {
            image[offset as usize..offset as usize + RAW_STORE_PAGE_BYTES].copy_from_slice(page);
        }
    }
    image
}
fn complete(image: &[u8], events: &[Event]) -> Vec<u8> {
    assert_eq!(
        events.iter().filter(|e| matches!(e, Event::Flush)).count(),
        2
    );
    assert!(matches!(events.last(), Some(Event::Flush)));
    snapshot(image, events, events.len(), false)
}

fn claimed_bytes(image: &[u8], mounted: &RawStoreAdmittedGeneration<'_>, id: [u8; 32]) -> Vec<u8> {
    let claim = lookup_ref(image, mounted, domain().claim_tree_domain_raw(), id).unwrap();
    assert_eq!(claim.object_id(), id);
    assert_eq!(claim.ref_sequence(), 1);
    let object = lookup_object(image, mounted, id).unwrap();
    let header_bytes = read_page(image, object.header_offset()).unwrap();
    let header =
        RawStoreObjectHeaderView::parse(&header_bytes, mounted.anchor().committed_capacity_bytes)
            .unwrap();
    assert_eq!(header.self_offset(), object.header_offset());
    assert_eq!(header.page_digest(), object.header_digest());
    assert_eq!(header.object_id(), id);
    assert_eq!(header.payload_bytes(), object.payload_bytes());
    assert_eq!(header.record_pages(), object.record_pages());
    let mut verifier = RawStoreObjectRecordVerifier::new(header);
    let mut bytes = Vec::new();
    while let Some(request) = verifier.next_request() {
        let page = read_page(image, request.offset()).unwrap();
        verifier.consume(request.offset(), &page).unwrap();
        bytes.extend_from_slice(&page);
    }
    verifier.finish().unwrap();
    bytes.truncate(object.payload_bytes() as usize);
    bytes
}

fn user_bytes(id: u64, token: u8, name: &str) -> Vec<u8> {
    let mut bytes = vec![0; user_wire::MAX_BYTES];
    let len = user_wire::encode(
        &user_wire::RecordInput {
            user_id: id,
            identity_revision: 1,
            created_by: ReceivedCallerIdentity {
                process_slot: 4,
                process_generation: 1,
                subject_kind: ReceivedSubjectKind::BootRoot,
                issuer_kind: ReceivedIssuerKind::BootServiceSet,
                workspace_generation: 1,
                subject_primary: 7,
                subject_role: 8,
                workspace_id: 1,
                package_instance_id: 9,
                issuer_revision: 7,
            },
            creation_operation: [token; 32],
            state: UserState::Active,
            login_name: name,
            display_name: None,
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(len);
    bytes
}

fn membership_bytes(user: &[u8]) -> Vec<u8> {
    let user = user_wire::UserRecord::parse(user).unwrap().input();
    let mut bytes = vec![0; member::BYTES];
    member::encode(
        &member::RecordInput {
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
        },
        &mut bytes,
    )
    .unwrap();
    bytes
}

fn log_bytes(input: RecordInput) -> Vec<u8> {
    let mut bytes = vec![0; journal::BYTES];
    journal::encode(&input, &mut bytes).unwrap();
    bytes
}

fn head(image: &[u8]) -> Option<([u8; 32], u64)> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    lookup_ref(image, &mounted, domain().raw(), journal::head_ref_key())
        .map(|r| (r.object_id(), r.ref_sequence()))
}

// Test observation follows Head, then original claimed journal/UserRecord/membership objects.
// It does not check current caller permissions or authenticate the synthetic Credential tuple.
fn observe(image: &[u8]) -> (Phase, u64, Vec<u64>) {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    assert_eq!(mounted.anchor().store_id, STORE);
    let reference = lookup_ref(image, &mounted, domain().raw(), journal::head_ref_key()).unwrap();
    const RECORD_BUDGET: u64 = 4;
    let mut object_id = reference.object_id();
    let mut material = Vec::new();
    loop {
        // The reader enforces its own budget before fetching; check_history also bounds validation.
        assert!((material.len() as u64) < RECORD_BUDGET);
        let bytes = claimed_bytes(image, &mounted, object_id);
        let record = CreationRecord::parse(&bytes).unwrap();
        let fields = record.input();
        let user_bytes = claimed_bytes(image, &mounted, fields.user_record);
        let membership_bytes = claimed_bytes(image, &mounted, fields.initial_membership);
        object_id = fields.previous;
        material.push((bytes, user_bytes, membership_bytes));
        if object_id == [0; 32] {
            break;
        }
    }
    material.reverse();
    let entries: Vec<_> = material
        .iter()
        .map(|(log, user, member)| journal::HistoryEntry::parse(log, user, Some(member)).unwrap())
        .collect();
    let summary =
        journal::check_history(STORE, Some(reference.object_id()), &entries, RECORD_BUDGET)
            .unwrap();
    let latest = summary.latest.unwrap();
    assert!(reference.ref_sequence() > latest.sequence);
    let created: Vec<_> = entries
        .iter()
        .rev()
        .filter_map(|entry| {
            let input = entry.record().input();
            (input.phase == Phase::Created).then_some(input.reserved_user_id)
        })
        .collect();
    assert_eq!(created.len() as u64, summary.created_users);
    let mut effective_members = Vec::new();
    for entry in entries.iter().rev() {
        let member = entry.membership().unwrap().input();
        assert_eq!((member.workspace_id, member.workspace_generation), (77, 3));
        assert_eq!(
            member.rights,
            member::Rights {
                admission: 1,
                membership: 3,
                workspace: 1
            }
        );
        assert_eq!(member.state, member::State::Prepared);
        // A stored Prepared record is effective only through its corresponding Created fact.
        if entry.record().input().phase == Phase::Created {
            let PrincipalRef::User(id) = member.subject else {
                panic!("M1 requires a direct User");
            };
            effective_members.push(id);
        }
    }
    assert_eq!(effective_members, created);
    (latest.phase, latest.reserved_user_id, created)
}

#[test]
fn creation_head_cas_controls_visibility_and_aborted_ids_are_not_reused() {
    let mut image = formatter();
    image = complete(&image, &boot(&image));
    let user1 = user_bytes(1, 1, "alice");
    let member1 = membership_bytes(&user1);
    let prepare1_input = RecordInput {
        phase: Phase::Prepare,
        kind: CreationKind::Bootstrap,
        sequence: 1,
        reserved_user_id: 1,
        previous: [0; 32],
        store_id: STORE,
        user_record: raw_id(&user1),
        initial_membership: raw_id(&member1),
        credential_id: 0,
        credential_generation: 0,
    };
    let prepare1 = log_bytes(prepare1_input);
    for bytes in [&user1, &member1, &prepare1] {
        image = complete(&image, &put(&image, domain(), bytes));
    }
    let absent = head(&image);
    assert!(absent.is_none());
    let empty = journal::check_history(STORE, absent.map(|(id, _)| id), &[], 0).unwrap();
    assert_eq!(empty.latest, None);
    assert_eq!(empty.created_users, 0);
    image = complete(
        &image,
        &cas(
            &image,
            domain(),
            journal::head_ref_key(),
            None,
            raw_id(&prepare1),
        ),
    );
    assert_eq!(observe(&image), (Phase::Prepare, 1, vec![]));

    // Even a complete, claimed Created object is not a committed user without the Head CAS.
    let orphan = log_bytes(RecordInput {
        phase: Phase::Created,
        sequence: 2,
        previous: raw_id(&prepare1),
        credential_id: 41,
        credential_generation: 1,
        ..prepare1_input
    });
    image = complete(&image, &put(&image, domain(), &orphan));
    assert_eq!(observe(&image), (Phase::Prepare, 1, vec![]));
    let aborted = log_bytes(RecordInput {
        phase: Phase::Aborted,
        sequence: 2,
        previous: raw_id(&prepare1),
        ..prepare1_input
    });
    image = complete(&image, &put(&image, domain(), &aborted));
    image = complete(
        &image,
        &cas(
            &image,
            domain(),
            journal::head_ref_key(),
            head(&image),
            raw_id(&aborted),
        ),
    );
    assert_eq!(observe(&image), (Phase::Aborted, 1, vec![]));

    let user2 = user_bytes(2, 2, "alice");
    let member2 = membership_bytes(&user2);
    let prepare2_input = RecordInput {
        sequence: 3,
        reserved_user_id: 2,
        previous: raw_id(&aborted),
        user_record: raw_id(&user2),
        initial_membership: raw_id(&member2),
        ..prepare1_input
    };
    let prepare2 = log_bytes(prepare2_input);
    for bytes in [&user2, &member2, &prepare2] {
        image = complete(&image, &put(&image, domain(), bytes));
    }
    image = complete(
        &image,
        &cas(
            &image,
            domain(),
            journal::head_ref_key(),
            head(&image),
            raw_id(&prepare2),
        ),
    );
    assert_eq!(observe(&image), (Phase::Prepare, 2, vec![]));
    let created = log_bytes(RecordInput {
        phase: Phase::Created,
        sequence: 4,
        previous: raw_id(&prepare2),
        credential_id: 42,
        credential_generation: 1,
        ..prepare2_input
    });
    image = complete(&image, &put(&image, domain(), &created));
    assert_eq!(observe(&image), (Phase::Prepare, 2, vec![]));
    let events = cas(
        &image,
        domain(),
        journal::head_ref_key(),
        head(&image),
        raw_id(&created),
    );
    let mut checks = 0;
    for cut in 0..=events.len() {
        for pending_reaches_media in [false, true] {
            let interrupted = snapshot(&image, &events, cut, pending_reaches_media);
            let observation = observe(&interrupted);
            assert!(
                observation == (Phase::Prepare, 2, vec![])
                    || observation == (Phase::Created, 2, vec![2])
            );
            let recovered = complete(&interrupted, &boot(&interrupted));
            assert_eq!(observe(&recovered), observation);
            checks += 1;
        }
    }
    let committed = complete(&image, &events);
    assert_eq!(observe(&committed), (Phase::Created, 2, vec![2]));
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(&committed, &mut ledger).unwrap();
    assert_eq!(claimed_bytes(&committed, &mounted, raw_id(&orphan)), orphan);
    assert_eq!(claimed_bytes(&committed, &mounted, raw_id(&user1)), user1);
    assert_eq!(
        claimed_bytes(&committed, &mounted, raw_id(&member1)),
        member1
    );
    eprintln!("Identity creation Head CAS snapshots checked: {checks}");
}
