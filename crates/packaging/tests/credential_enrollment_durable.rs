//! Original two-domain raw histories. All verifier bytes are synthetic; no target secret memory,
//! authenticated resolver Endpoint, password verification or session is exercised here.
use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};
#[path = "../../system-services/tests/support/identity_receive.rs"]
mod identity_receive;
use identity_receive::serve_as_credential;
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
use shared::raw_store::*;
use shared::{
    credential_enrollment as cj, credential_record as cr, identity_creation as ic,
    identity_service as resolver, identity_user_record as ur,
};
#[path = "support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "support/raw_store_observe.rs"]
mod raw_store_observe;
#[path = "support/raw_store_write.rs"]
mod raw_store_write;
use raw_store_mount::mount;
use raw_store_observe::{claimed_bytes, complete, snapshot};
use raw_store_write::{boot, cas, lookup_ref, put};

const STORE: [u8; 32] = [0x68; 32];
const CAPACITY: u64 = RAW_STORE_MINIMUM_CAPACITY_BYTES;
const SEGMENTS: usize = ((CAPACITY - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;
fn identity_domain() -> RawStoreDomainId {
    RawStoreDomainId::new(2).unwrap()
}
fn credential_domain() -> RawStoreDomainId {
    RawStoreDomainId::new(3).unwrap()
}
fn raw_id(b: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    h.update(b);
    *h.finalize().as_bytes()
}
fn formatter() -> Vec<u8> {
    let path = std::env::temp_dir().join(format!(
        "scriptos-credential-{}-{}.raw",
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
fn user(id: u64) -> Vec<u8> {
    let mut bytes = vec![0; ur::MAX_BYTES];
    let n = ur::encode(
        &ur::RecordInput {
            user_id: id,
            identity_revision: 1,
            state: ur::UserState::Active,
            login_name: "owner",
            display_name: None,
            creation_operation: [id as u8; 32],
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
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(n);
    bytes
}
fn identity_event(user: &[u8], phase: ic::Phase, seq: u64, prev: [u8; 32], cid: u64) -> Vec<u8> {
    let fields = ur::UserRecord::parse(user).unwrap().input();
    let mut b = vec![0; ic::BYTES];
    ic::encode(
        &ic::RecordInput {
            phase,
            kind: ic::CreationKind::Bootstrap,
            sequence: seq,
            reserved_user_id: fields.user_id,
            previous: prev,
            store_id: STORE,
            user_record: raw_id(user),
            initial_membership: [0; 32],
            credential_id: if phase == ic::Phase::Created { cid } else { 0 },
            credential_generation: if phase == ic::Phase::Created { 1 } else { 0 },
        },
        &mut b,
    )
    .unwrap();
    b
}
fn credential_record(user: &[u8], id: u64, state: cr::State) -> Vec<u8> {
    let u = ur::UserRecord::parse(user).unwrap().input();
    let mut b = vec![0; cr::BYTES];
    cr::encode(
        &cr::RecordInput {
            credential_id: id,
            user_id: u.user_id,
            credential_generation: 1,
            changed_sequence: if state == cr::State::Prepared { 1 } else { 2 },
            identity_store: STORE,
            user_record: raw_id(user),
            creation_operation: u.creation_operation,
            state,
            failure_window: cr::FailureWindow::EMPTY,
            salt: &[0x17; 16],
            verifier: &[0x28; 32],
        },
        &mut b,
    )
    .unwrap();
    b
}
fn journal(record: &[u8], event: &[u8], phase: cj::Phase, seq: u64, prev: [u8; 32]) -> Vec<u8> {
    let record_fields = cr::CredentialRecord::parse(record).unwrap();
    let mut b = vec![0; cj::BYTES];
    cj::encode(
        &cj::RecordInput {
            phase,
            sequence: seq,
            credential_id: record_fields.input().credential_id,
            previous: prev,
            store_id: STORE,
            credential_record: raw_id(record),
            identity_event: raw_id(event),
        },
        &mut b,
    )
    .unwrap();
    b
}
fn head(image: &[u8], domain: RawStoreDomainId, key: [u8; 32]) -> Option<([u8; 32], u64)> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    lookup_ref(image, &mounted, domain.raw(), key).map(|r| (r.object_id(), r.ref_sequence()))
}
fn publish_identity(image: &[u8], user: &[u8], event: &[u8]) -> Vec<u8> {
    let mut image = image.to_vec();
    // Candidates are distinct in this corpus; the caller already put UserRecord on its Prepare.
    if ic::CreationRecord::parse(event).unwrap().input().phase == ic::Phase::Prepare {
        image = complete(&image, &put(&image, identity_domain(), user));
    }
    image = complete(&image, &put(&image, identity_domain(), event));
    complete(
        &image,
        &cas(
            &image,
            identity_domain(),
            ic::head_ref_key(),
            head(&image, identity_domain(), ic::head_ref_key()),
            raw_id(event),
        ),
    )
}
fn stage_credential(image: &[u8], record: &[u8], log: &[u8]) -> Vec<u8> {
    let image = complete(image, &put(image, credential_domain(), record));
    complete(&image, &put(&image, credential_domain(), log))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Observation {
    latest: Option<(cj::Phase, u64)>,
    active: u64,
}

fn observe(image: &[u8]) -> Result<Observation, &'static str> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    assert_eq!(mounted.anchor().store_id, STORE);
    let source_head = lookup_ref(image, &mounted, identity_domain().raw(), ic::head_ref_key());
    let mut source = Vec::new();
    let mut cursor = source_head.map(|r| r.object_id());
    while let Some(id) = cursor {
        if source.len() >= 4 {
            return Err("Identity history budget");
        }
        let log = claimed_bytes(image, &mounted, identity_domain(), id);
        let fields = ic::CreationRecord::parse(&log).unwrap().input();
        assert_eq!(fields.initial_membership, [0; 32]);
        let user = claimed_bytes(image, &mounted, identity_domain(), fields.user_record);
        cursor = (fields.previous != [0; 32]).then_some(fields.previous);
        source.push((log, user));
    }
    source.reverse();
    let source_entries: Vec<_> = source
        .iter()
        .map(|(log, user)| ic::HistoryEntry::parse(log, user, None).unwrap())
        .collect();
    let request = resolver_request(resolver::Query::DescribeRecovery);
    let mut response = [0; resolver::MAX_OBSERVATION_BYTES];
    let reply = serve_as_credential(
        request,
        STORE,
        source_head.map(|r| r.object_id()),
        &source_entries,
        4,
        &mut response,
    )
    .unwrap();
    assert_eq!(reply.status(), resolver::Status::Success);
    let observed = resolver::Observation::parse(
        request,
        STORE,
        &response[..reply.inline_words()[0] as usize],
    )
    .unwrap();
    assert_eq!(observed.head, source_head.map(|r| r.object_id()));
    assert_eq!(
        observed.sequence,
        source_entries
            .last()
            .map_or(0, |e| e.record().input().sequence)
    );
    // The original provider core checks the complete actual Head history. Credential below consumes
    // only serialized resolver responses; this host harness still does not authenticate an Endpoint.
    let current = lookup_ref(
        image,
        &mounted,
        credential_domain().raw(),
        cj::head_ref_key(),
    );
    let mut material = Vec::new();
    let mut cursor = current.map(|r| r.object_id());
    while let Some(id) = cursor {
        if material.len() >= 4 {
            return Err("Credential history budget");
        }
        let log = claimed_bytes(image, &mounted, credential_domain(), id);
        let fields = cj::JournalRecord::parse(&log).unwrap().input();
        let request = resolver_request(resolver::Query::ResolveCreation {
            event: fields.identity_event,
        });
        let mut response = vec![0; resolver::MAX_OBSERVATION_BYTES];
        let reply = serve_as_credential(
            request,
            STORE,
            source_head.map(|r| r.object_id()),
            &source_entries,
            4,
            &mut response,
        )
        .unwrap();
        if reply.status() == resolver::Status::NotFound {
            return Err("Identity event is outside recovered Head");
        }
        assert_eq!(reply.status(), resolver::Status::Success);
        response.truncate(reply.inline_words()[0] as usize);
        let record = claimed_bytes(
            image,
            &mounted,
            credential_domain(),
            fields.credential_record,
        );
        cursor = (fields.previous != [0; 32]).then_some(fields.previous);
        material.push((log, record, response));
    }
    material.reverse();
    let entries: Vec<_> = material
        .iter()
        .map(|(log, record, response)| {
            let event = cj::JournalRecord::parse(log)
                .unwrap()
                .input()
                .identity_event;
            let observation = resolver::Observation::parse(
                resolver_request(resolver::Query::ResolveCreation { event }),
                STORE,
                response,
            )
            .unwrap();
            let source = observation.entry.unwrap();
            cj::HistoryEntry::parse(
                log,
                record,
                source.record().as_bytes(),
                source.user().as_bytes(),
            )
            .unwrap()
        })
        .collect();
    let summary = cj::check_history(STORE, current.map(|r| r.object_id()), &entries, 4).unwrap();
    Ok(Observation {
        latest: summary.latest.map(|i| (i.phase, i.credential_id)),
        active: summary.active_credentials,
    })
}
fn resolver_request(query: resolver::Query) -> resolver::Request {
    resolver::Request {
        query,
        buffer_offset: 0,
        buffer: shared::kernel_abi::RawHandle::new(1, 1, shared::kernel_abi::HandleType::Buffer)
            .unwrap(),
    }
}
fn publish_credential(image: &[u8], log: &[u8], expected: Observation) -> (Vec<u8>, usize) {
    let before = observe(image).unwrap();
    let events = cas(
        image,
        credential_domain(),
        cj::head_ref_key(),
        head(image, credential_domain(), cj::head_ref_key()),
        raw_id(log),
    );
    let mut count = 0;
    for cut in 0..=events.len() {
        for pending in [false, true] {
            let interrupted = snapshot(image, &events, cut, pending);
            let observed = observe(&interrupted).unwrap();
            assert!(observed == before || observed == expected);
            let recovered = complete(&interrupted, &boot(&interrupted));
            assert_eq!(observe(&recovered).unwrap(), observed);
            count += 1;
        }
    }
    let committed = complete(image, &events);
    assert_eq!(observe(&committed).unwrap(), expected);
    (committed, count)
}
#[test]
fn both_heads_control_enrollment_abort_and_activation_across_all_credential_commits() {
    let image = formatter();
    let mut image = complete(&image, &boot(&image));
    let user1 = user(1);
    let ip1 = identity_event(&user1, ic::Phase::Prepare, 1, [0; 32], 1);
    image = publish_identity(&image, &user1, &ip1);
    let cp1 = credential_record(&user1, 1, cr::State::Prepared);
    let jp1 = journal(&cp1, &ip1, cj::Phase::Prepared, 1, [0; 32]);
    image = stage_credential(&image, &cp1, &jp1);
    assert_eq!(
        observe(&image).unwrap(),
        Observation {
            latest: None,
            active: 0
        }
    );
    let (next, mut checks) = publish_credential(
        &image,
        &jp1,
        Observation {
            latest: Some((cj::Phase::Prepared, 1)),
            active: 0,
        },
    );
    image = next;

    // Even a valid, claimed Identity Created and Credential Activated cannot authorize an orphan.
    let orphan = identity_event(&user1, ic::Phase::Created, 2, raw_id(&ip1), 1);
    image = complete(&image, &put(&image, identity_domain(), &orphan));
    let active1 = credential_record(&user1, 1, cr::State::Active);
    let orphan_activation = journal(&active1, &orphan, cj::Phase::Activated, 2, raw_id(&jp1));
    let before_entry = cj::HistoryEntry::parse(&jp1, &cp1, &ip1, &user1).unwrap();
    let orphan_entry =
        cj::HistoryEntry::parse(&orphan_activation, &active1, &orphan, &user1).unwrap();
    cj::check_successor(&before_entry, &orphan_entry).unwrap();
    let staged = stage_credential(&image, &active1, &orphan_activation);
    assert_eq!(observe(&staged), observe(&image));
    // Fault injection on an isolated image proves the independent source-Head gate is exercised.
    let invalid = complete(
        &staged,
        &cas(
            &staged,
            credential_domain(),
            cj::head_ref_key(),
            head(&staged, credential_domain(), cj::head_ref_key()),
            raw_id(&orphan_activation),
        ),
    );
    assert_eq!(
        observe(&invalid),
        Err("Identity event is outside recovered Head")
    );
    let invalid_recovered = complete(&invalid, &boot(&invalid));
    assert_eq!(
        observe(&invalid_recovered),
        Err("Identity event is outside recovered Head")
    );

    let ia1 = identity_event(&user1, ic::Phase::Aborted, 2, raw_id(&ip1), 1);
    image = publish_identity(&image, &user1, &ia1);
    let revoked1 = credential_record(&user1, 1, cr::State::Revoked);
    let ja1 = journal(&revoked1, &ia1, cj::Phase::Aborted, 2, raw_id(&jp1));
    image = stage_credential(&image, &revoked1, &ja1);
    let (next, n) = publish_credential(
        &image,
        &ja1,
        Observation {
            latest: Some((cj::Phase::Aborted, 1)),
            active: 0,
        },
    );
    image = next;
    checks += n;

    let user2 = user(2);
    let ip2 = identity_event(&user2, ic::Phase::Prepare, 3, raw_id(&ia1), 2);
    image = publish_identity(&image, &user2, &ip2);
    let cp2 = credential_record(&user2, 2, cr::State::Prepared);
    let jp2 = journal(&cp2, &ip2, cj::Phase::Prepared, 3, raw_id(&ja1));
    image = stage_credential(&image, &cp2, &jp2);
    let (next, n) = publish_credential(
        &image,
        &jp2,
        Observation {
            latest: Some((cj::Phase::Prepared, 2)),
            active: 0,
        },
    );
    image = next;
    checks += n;

    let created2 = identity_event(&user2, ic::Phase::Created, 4, raw_id(&ip2), 2);
    image = publish_identity(&image, &user2, &created2);
    assert_eq!(
        observe(&image).unwrap(),
        Observation {
            latest: Some((cj::Phase::Prepared, 2)),
            active: 0
        }
    );
    let active2 = credential_record(&user2, 2, cr::State::Active);
    let activated2 = journal(&active2, &created2, cj::Phase::Activated, 4, raw_id(&jp2));
    image = stage_credential(&image, &active2, &activated2);
    let (image, n) = publish_credential(
        &image,
        &activated2,
        Observation {
            latest: Some((cj::Phase::Activated, 2)),
            active: 1,
        },
    );
    checks += n;
    // Aborted immutable secret records remain claimed history, never reused as the new version.
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(&image, &mut ledger).unwrap();
    assert!(claimed_bytes(&image, &mounted, credential_domain(), raw_id(&revoked1)) == revoked1);
    eprintln!("Credential enrollment Head CAS snapshots checked: {checks}");
}
