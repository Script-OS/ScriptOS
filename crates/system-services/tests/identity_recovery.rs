use scriptos_system_services::identity_recovery::Error;
#[path = "support/identity_receive.rs"]
mod identity_receive;
use identity_receive::serve_as_credential as serve;
use shared::kernel_abi::*;
use shared::{
    identity_creation as c, identity_membership as m, identity_service as s,
    identity_user_record as u,
};

const STORE: [u8; 32] = [0x51; 32];
fn id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
fn request(query: s::Query) -> s::Request {
    s::Request {
        query,
        buffer_offset: 11,
        buffer: RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
    }
}
struct Fixture {
    user: Vec<u8>,
    member: Option<[u8; m::BYTES]>,
    logs: [[u8; c::BYTES]; 2],
}
impl Fixture {
    fn new(with_member: bool) -> Self {
        let origin = ReceivedCallerIdentity {
            process_slot: 4,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 7,
            subject_role: 11,
            workspace_id: 1,
            package_instance_id: 9,
            issuer_revision: 7,
        };
        let mut user = vec![0; u::MAX_BYTES];
        let n = u::encode(
            &u::RecordInput {
                user_id: 1,
                identity_revision: 1,
                created_by: origin,
                creation_operation: [5; 32],
                state: u::UserState::Active,
                login_name: &"n".repeat(64),
                display_name: Some(&"d".repeat(256)),
            },
            &mut user,
        )
        .unwrap();
        assert_eq!(n, u::MAX_BYTES);
        let member = with_member.then(|| {
            let mut bytes = [0; m::BYTES];
            m::encode(
                &m::RecordInput {
                    workspace_id: 2,
                    workspace_generation: 1,
                    subject: shared::assembly_data_grant::PrincipalRef::User(1),
                    rights: m::Rights {
                        admission: 1,
                        membership: 0,
                        workspace: 0,
                    },
                    membership_epoch: 1,
                    state: m::State::Prepared,
                    granted_by: origin,
                    operation: [5; 32],
                },
                &mut bytes,
            )
            .unwrap();
            bytes
        });
        let mut fields = c::RecordInput {
            phase: c::Phase::Prepare,
            kind: c::CreationKind::Bootstrap,
            sequence: 1,
            reserved_user_id: 1,
            previous: [0; 32],
            store_id: STORE,
            user_record: id(&user),
            initial_membership: member.as_ref().map_or([0; 32], |b| id(b)),
            credential_id: 0,
            credential_generation: 0,
        };
        let mut logs = [[0; c::BYTES]; 2];
        c::encode(&fields, &mut logs[0]).unwrap();
        fields.previous = id(&logs[0]);
        fields.sequence = 2;
        fields.phase = c::Phase::Created;
        fields.credential_id = 5;
        fields.credential_generation = 1;
        c::encode(&fields, &mut logs[1]).unwrap();
        Self { user, member, logs }
    }
    fn entries(&self) -> Vec<c::HistoryEntry<'_>> {
        self.logs
            .iter()
            .map(|l| {
                c::HistoryEntry::parse(l, &self.user, self.member.as_ref().map(|b| b.as_slice()))
                    .unwrap()
            })
            .collect()
    }
    fn head(&self) -> Option<[u8; 32]> {
        Some(id(&self.logs[1]))
    }
}

#[test]
fn empty_history_is_observed_without_creating_a_user_and_only_verified_absence_is_not_found() {
    let mut out = [0xa5; s::MAX_OBSERVATION_BYTES + 3];
    let describe = request(s::Query::DescribeRecovery);
    let reply = serve(describe, STORE, None, &[], 0, &mut out).unwrap();
    assert_eq!(reply.inline_words(), [104, 0]);
    let mut golden = [0; 104];
    golden[..8].copy_from_slice(b"SOSIRO01");
    golden[8..10].copy_from_slice(&1u16.to_le_bytes());
    golden[10..12].copy_from_slice(&104u16.to_le_bytes());
    golden[12..16].copy_from_slice(&104u32.to_le_bytes());
    golden[16..48].copy_from_slice(&STORE);
    assert_eq!(&out[..104], &golden);
    assert!(out[104..].iter().all(|b| *b == 0xa5));
    let observation = s::Observation::parse(describe, STORE, &golden).unwrap();
    assert!(observation.head.is_none() && observation.entry.is_none());
    assert_eq!((observation.sequence, observation.created_users), (0, 0));
    let resolve = request(s::Query::ResolveCreation { event: [7; 32] });
    out.fill(0xa5);
    assert_eq!(
        serve(resolve, STORE, None, &[], 0, &mut out)
            .unwrap()
            .status(),
        s::Status::NotFound
    );
    assert!(out.iter().all(|b| *b == 0xa5));
}

#[test]
fn resolver_delivers_exact_historical_or_latest_records_with_optional_membership() {
    for with_member in [false, true] {
        let fixture = Fixture::new(with_member);
        let entries = fixture.entries();
        for index in [0, 1] {
            let req = request(s::Query::ResolveCreation {
                event: id(&fixture.logs[index]),
            });
            let mut out = [0xa5; s::MAX_OBSERVATION_BYTES + 3];
            let reply = serve(req, STORE, fixture.head(), &entries, 2, &mut out).unwrap();
            let len = reply.inline_words()[0] as usize;
            assert_eq!(len, if with_member { 880 } else { 736 });
            let mut golden = vec![0; len];
            golden[..8].copy_from_slice(b"SOSIRO01");
            golden[8..10].copy_from_slice(&1u16.to_le_bytes());
            golden[10..12].copy_from_slice(&104u16.to_le_bytes());
            golden[12..16].copy_from_slice(&(len as u32).to_le_bytes());
            golden[16..48].copy_from_slice(&STORE);
            golden[48..80].copy_from_slice(&fixture.head().unwrap());
            golden[80..88].copy_from_slice(&2u64.to_le_bytes());
            golden[88..96].copy_from_slice(&1u64.to_le_bytes());
            golden[96..100].copy_from_slice(&456u32.to_le_bytes());
            golden[100..104].copy_from_slice(&(if with_member { 144u32 } else { 0 }).to_le_bytes());
            golden[104..280].copy_from_slice(&fixture.logs[index]);
            golden[280..736].copy_from_slice(&fixture.user);
            if let Some(member) = &fixture.member {
                golden[736..].copy_from_slice(member);
            }
            assert_eq!(&out[..len], golden);
            assert!(out[len..].iter().all(|b| *b == 0xa5));
            let observation = s::Observation::parse(req, STORE, &out[..len]).unwrap();
            assert_eq!(observation.head, fixture.head());
            assert_eq!((observation.sequence, observation.created_users), (2, 1));
            let entry = observation.entry.unwrap();
            assert_eq!(entry.record().as_bytes(), fixture.logs[index]);
            assert_eq!(entry.user().as_bytes(), fixture.user);
            assert_eq!(entry.membership().is_some(), with_member);
        }
    }
}

#[test]
fn incomplete_or_wrong_head_history_never_becomes_not_found_or_writes_output() {
    let f = Fixture::new(false);
    let entries = f.entries();
    let req = request(s::Query::ResolveCreation { event: [99; 32] });
    let mut out = [0xa5; s::MAX_OBSERVATION_BYTES];
    for (store, head, history, budget, error) in [
        (STORE, f.head(), entries.as_slice(), 1, c::Error::Incomplete),
        (STORE, f.head(), &entries[..1], 2, c::Error::Head),
        (STORE, f.head(), &entries[1..], 2, c::Error::Incomplete),
        (STORE, None, entries.as_slice(), 2, c::Error::Head),
        (STORE, Some([99; 32]), entries.as_slice(), 2, c::Error::Head),
        ([0; 32], f.head(), entries.as_slice(), 2, c::Error::Head),
        ([1; 32], f.head(), entries.as_slice(), 2, c::Error::Link),
    ] {
        assert_eq!(
            serve(req, store, head, history, budget, &mut out),
            Err(Error::History(error))
        );
        assert!(out.iter().all(|b| *b == 0xa5));
    }
    let reply = serve(req, STORE, f.head(), &entries, 2, &mut out).unwrap();
    assert_eq!(reply.status(), s::Status::NotFound);
    assert!(out.iter().all(|b| *b == 0xa5));
    let req = request(s::Query::ResolveCreation {
        event: id(&f.logs[0]),
    });
    assert_eq!(
        serve(req, STORE, f.head(), &entries, 2, &mut out[..879]),
        Err(Error::Protocol(s::Error::Output))
    );
    assert!(out.iter().all(|b| *b == 0xa5));
}

#[test]
fn consumer_checks_original_hashes_request_store_and_all_framing_before_using_records() {
    let f = Fixture::new(true);
    let entries = f.entries();
    let req = request(s::Query::ResolveCreation {
        event: id(&f.logs[1]),
    });
    let mut good = [0; s::MAX_OBSERVATION_BYTES];
    serve(req, STORE, f.head(), &entries, 2, &mut good).unwrap();
    assert_eq!(
        s::Observation::parse(req, [1; 32], &good).err(),
        Some(s::Error::Binding)
    );
    assert_eq!(
        s::Observation::parse(
            request(s::Query::ResolveCreation {
                event: id(&f.logs[0])
            }),
            STORE,
            &good
        )
        .err(),
        Some(s::Error::Binding)
    );
    assert_eq!(
        s::Observation::parse(request(s::Query::DescribeRecovery), STORE, &good).err(),
        Some(s::Error::Observation)
    );
    for len in 0..good.len() {
        assert!(
            s::Observation::parse(req, STORE, &good[..len]).is_err(),
            "length {len}"
        );
    }
    let mut trailing = good.to_vec();
    trailing.push(0);
    assert!(s::Observation::parse(req, STORE, &trailing).is_err());
    // Header fields, exact latest Head, impossible counters, and both original child hashes.
    for offset in [
        0,
        8,
        9,
        10,
        11,
        12,
        15,
        16,
        48,
        80,
        88,
        96,
        99,
        100,
        103,
        104,
        280 + 136,
        736 + 24,
    ] {
        let mut bad = good;
        bad[offset] ^= 0x80;
        assert!(
            s::Observation::parse(req, STORE, &bad).is_err(),
            "offset {offset}"
        );
    }
    // A shorter sequence or zero Created count cannot describe this Created event.
    for (at, value) in [(80, 0u64), (80, 1), (88, 0), (88, 2)] {
        let mut bad = good;
        bad[at..at + 8].copy_from_slice(&value.to_le_bytes());
        assert_eq!(
            s::Observation::parse(req, STORE, &bad).err(),
            Some(s::Error::Observation)
        );
    }
}

#[test]
fn observation_encoder_preflights_shape_and_capacity() {
    let f = Fixture::new(false);
    let mut observation = s::Observation {
        store_id: STORE,
        head: f.head(),
        sequence: 2,
        created_users: 1,
        entry: Some(c::HistoryEntry::parse(&f.logs[1], &f.user, None).unwrap()),
    };
    let mut out = [0xa5; 880];
    assert_eq!(observation.encode(&mut out[..735]), Err(s::Error::Output));
    assert!(out.iter().all(|b| *b == 0xa5));
    observation.head = None;
    assert_eq!(observation.encode(&mut out), Err(s::Error::Observation));
    assert!(out.iter().all(|b| *b == 0xa5));
}

#[test]
fn artifact_history_limit_accepts_a_complete_boundary_and_never_truncates_the_next_event() {
    let fixture = Fixture::new(false);
    let limit = shared::system_boot::IDENTITY_MAX_HISTORY_RECORDS;
    assert_eq!(limit, 64);
    let mut material = Vec::new();
    let mut previous = [0; 32];
    for sequence in 1..=limit + 1 {
        let user_id = sequence.div_ceil(2);
        let mut user_fields = u::UserRecord::parse(&fixture.user).unwrap().input();
        user_fields.user_id = user_id;
        user_fields.creation_operation = [0; 32];
        user_fields.creation_operation[..8].copy_from_slice(&user_id.to_le_bytes());
        let mut user = vec![0; u::MAX_BYTES];
        u::encode(&user_fields, &mut user).unwrap();
        let mut log = [0; c::BYTES];
        c::encode(
            &c::RecordInput {
                phase: if sequence % 2 == 1 {
                    c::Phase::Prepare
                } else {
                    c::Phase::Aborted
                },
                kind: c::CreationKind::Bootstrap,
                sequence,
                reserved_user_id: user_id,
                previous,
                store_id: STORE,
                user_record: id(&user),
                initial_membership: [0; 32],
                credential_id: 0,
                credential_generation: 0,
            },
            &mut log,
        )
        .unwrap();
        previous = id(&log);
        material.push((log, user));
    }
    let entries: Vec<_> = material
        .iter()
        .map(|(log, user)| c::HistoryEntry::parse(log, user, None).unwrap())
        .collect();
    // The 65th event is a valid next Prepare; the persistent format has not run out of IDs.
    assert_eq!(
        c::check_history(STORE, Some(previous), &entries, limit + 1)
            .unwrap()
            .created_users,
        0
    );
    let request = request(s::Query::DescribeRecovery);
    let mut out = [0xa5; s::MAX_OBSERVATION_BYTES];
    let head = Some(id(&material[limit as usize - 1].0));
    let reply = serve(
        request,
        STORE,
        head,
        &entries[..limit as usize],
        u64::MAX,
        &mut out,
    )
    .unwrap();
    let observation =
        s::Observation::parse(request, STORE, &out[..reply.inline_words()[0] as usize]).unwrap();
    assert_eq!(
        (
            observation.sequence,
            observation.created_users,
            observation.head
        ),
        (limit, 0, head)
    );
    out.fill(0xa5);
    for (head, history, budget) in [
        (Some(previous), entries.as_slice(), u64::MAX),
        (head, &entries[..limit as usize], limit - 1),
    ] {
        assert_eq!(
            serve(request, STORE, head, history, budget, &mut out),
            Err(Error::History(c::Error::Incomplete))
        );
        assert!(out.iter().all(|b| *b == 0xa5));
    }
}
