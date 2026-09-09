//! All verifier bytes and resolver authority here are synthetic. Runtime class/custody is separate.
extern crate std;
use super::*;
use shared::kernel_abi::{
    HandleType, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
};
use shared::{
    credential_enrollment as cj, credential_record as cr, identity_creation as ic,
    identity_user_record as ur,
};
use std::{vec, vec::Vec};
const STORE: [u8; 32] = [0x68; 32];
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
fn buffer() -> RawHandle {
    RawHandle::new(1, 1, HandleType::Buffer).unwrap()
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

struct Fixture {
    objects: Vec<([u8; 32], Vec<u8>)>,
    identity: Vec<(Vec<u8>, Vec<u8>)>,
    head: Option<[u8; 32]>,
}
impl Fixture {
    fn new(count: usize) -> Self {
        let mut fixture = Self {
            objects: Vec::new(),
            identity: Vec::new(),
            head: None,
        };
        let mut identity_prev = [0; 32];
        for index in 0..count {
            let seq = index as u64 + 1;
            let cid = (seq + 1) / 2;
            let user = user(cid);
            let (ip, cp, state) = if seq % 2 == 1 {
                (ic::Phase::Prepare, cj::Phase::Prepared, cr::State::Prepared)
            } else if index + 1 == count {
                (ic::Phase::Created, cj::Phase::Activated, cr::State::Active)
            } else {
                (ic::Phase::Aborted, cj::Phase::Aborted, cr::State::Revoked)
            };
            let event = identity_event(&user, ip, seq, identity_prev, cid);
            identity_prev = raw_id(&event);
            let credential = credential_record(&user, cid, state);
            let log = journal(
                &credential,
                &event,
                cp,
                seq,
                fixture.head.unwrap_or([0; 32]),
            );
            fixture.head = Some(raw_id(&log));
            fixture.objects.push((raw_id(&credential), credential));
            fixture.objects.push((raw_id(&log), log));
            fixture.identity.push((event, user));
        }
        fixture
    }
    fn read(&self, id: [u8; 32], output: &mut [u8]) -> Result<usize, &'static str> {
        let bytes = &self
            .objects
            .iter()
            .find(|(object, _)| *object == id)
            .ok_or("missing object")?
            .1;
        let target = output.get_mut(..bytes.len()).ok_or("too large")?;
        target.copy_from_slice(bytes);
        Ok(bytes.len())
    }
    fn query(&self, request: identity::Request, output: &mut [u8]) -> Result<usize, &'static str> {
        assert_eq!(request.buffer, buffer());
        let entries: Vec<_> = self
            .identity
            .iter()
            .map(|(event, user)| ic::HistoryEntry::parse(event, user, None).unwrap())
            .collect();
        let head = self.identity.last().map(|(event, _)| raw_id(event));
        let summary = ic::check_history(STORE, head, &entries, MAX_HISTORY_RECORDS as u64).unwrap();
        let entry = match request.query {
            identity::Query::DescribeRecovery => None,
            identity::Query::ResolveCreation { event } => Some(
                *entries
                    .iter()
                    .find(|e| e.record().raw_object_id() == event)
                    .ok_or("not found")?,
            ),
        };
        identity::Observation {
            store_id: STORE,
            head,
            sequence: summary.latest.map_or(0, |i| i.sequence),
            created_users: summary.created_users,
            entry,
        }
        .encode(output)
        .map_err(|_| "response")
    }
    fn recover(
        &self,
        history: &mut RecoveredHistory,
    ) -> Result<cj::HistorySummary, RecoveryError<&'static str>> {
        history.recover(
            STORE,
            Ok(self.head),
            64,
            buffer(),
            |id, out| self.read(id, out),
            |r, out| self.query(r, out),
        )
    }
}
fn assert_erased(history: &RecoveredHistory) {
    assert!(history.summary().is_none());
    assert_eq!(history.count, 0);
    for record in &history.records {
        assert!(record.journal.iter().all(|b| *b == 0));
        assert!(record.credential.iter().all(|b| *b == 0));
        assert!(record.identity.iter().all(|b| *b == 0));
        assert_eq!(record.identity_len, 0);
    }
}
#[test]
fn complete_prefix_preserves_pending_terminal_and_capacity() {
    for count in [0, 1, 2, 3, 4, 63, 64] {
        let fixture = Fixture::new(count);
        let mut history = RecoveredHistory::new();
        let summary = fixture.recover(&mut history).unwrap();
        assert_eq!(
            summary.latest.map(|i| i.sequence),
            (count != 0).then_some(count as u64)
        );
        assert_eq!(
            summary.active_credentials,
            u64::from(count != 0 && count % 2 == 0)
        );
        assert_eq!(
            history.summary().unwrap().latest.map(|i| i.sequence),
            summary.latest.map(|i| i.sequence)
        );
        history.invalidate();
        assert_erased(&history);
    }
}
#[test]
fn every_source_failure_erases_old_and_partially_written_secret_state() {
    let fixture = Fixture::new(4);
    let mut history = RecoveredHistory::new();
    for failure in 0..8 {
        fixture.recover(&mut history).unwrap();
        let mut reads = 0;
        let result = history.recover(
            STORE,
            Ok(fixture.head),
            64,
            buffer(),
            |id, out| {
                let current = reads;
                reads += 1;
                if current == failure {
                    out.fill(0x5a);
                    return Err("read failure");
                }
                fixture.read(id, out)
            },
            |r, out| fixture.query(r, out),
        );
        assert!(matches!(result, Err(RecoveryError::Source("read failure"))));
        assert_eq!(reads, failure + 1);
        assert_erased(&history);
    }
    for failure in 0..5 {
        fixture.recover(&mut history).unwrap();
        let mut queries = 0;
        let result = history.recover(
            STORE,
            Ok(fixture.head),
            64,
            buffer(),
            |id, out| fixture.read(id, out),
            |r, out| {
                let current = queries;
                queries += 1;
                if current == failure {
                    out.fill(0x5a);
                    return Err("resolver failure");
                }
                fixture.query(r, out)
            },
        );
        assert!(matches!(
            result,
            Err(RecoveryError::Source("resolver failure"))
        ));
        assert_eq!(queries, failure + 1);
        assert_erased(&history);
    }
    fixture.recover(&mut history).unwrap();
    let result = history.recover(
        STORE,
        Err("head failure"),
        64,
        buffer(),
        |_, _| panic!("read after bad Head"),
        |_, _| panic!("query after bad Head"),
    );
    assert!(matches!(result, Err(RecoveryError::Source("head failure"))));
    assert_erased(&history);
}
#[test]
fn head_budget_is_enforced_before_child_reads_and_never_returns_empty() {
    let fixture = Fixture::new(64);
    let mut history = RecoveredHistory::new();
    for (limit, expected_reads) in [(0, 0), (63, 1)] {
        let mut reads = 0;
        let result = history.recover(
            STORE,
            Ok(fixture.head),
            limit,
            buffer(),
            |id, out| {
                reads += 1;
                fixture.read(id, out)
            },
            |r, out| {
                assert!(matches!(r.query, identity::Query::DescribeRecovery));
                fixture.query(r, out)
            },
        );
        assert!(matches!(
            result,
            Err(RecoveryError::History(cj::Error::Incomplete))
        ));
        assert_eq!(reads, expected_reads);
        assert_erased(&history);
    }
    let mut oversized = fixture.objects.last().unwrap().1.clone();
    oversized[12] = cj::Phase::Prepared as u8;
    oversized[16..24].copy_from_slice(&65u64.to_le_bytes());
    let id = raw_id(&oversized);
    let mut reads = 0;
    let result = history.recover(
        STORE,
        Ok(Some(id)),
        u64::MAX,
        buffer(),
        |got, out| {
            assert_eq!(got, id);
            reads += 1;
            out.copy_from_slice(&oversized);
            Ok(oversized.len())
        },
        |r, out| fixture.query(r, out),
    );
    assert!(matches!(
        result,
        Err(RecoveryError::History(cj::Error::Incomplete))
    ));
    assert_eq!(reads, 1);
    assert_erased(&history);
}
#[test]
fn identity_store_event_and_snapshot_must_match_every_reply() {
    let fixture = Fixture::new(4);
    let mut history = RecoveredHistory::new();
    for variant in 0..4 {
        let result = history.recover(
            STORE,
            Ok(fixture.head),
            64,
            buffer(),
            |id, out| fixture.read(id, out),
            |r, out| {
                let length = fixture.query(r, out)?;
                if let identity::Query::ResolveCreation { .. } = r.query {
                    match variant {
                        0 => {
                            out[16] ^= 1;
                        }
                        1 => {
                            // Another individually valid recovered Head view, not this capture.
                            out[48..80].fill(0x72);
                            out[80..88].copy_from_slice(&6u64.to_le_bytes());
                        }
                        2 => {
                            return Err("not found");
                        }
                        _ => {
                            return Ok(length - 1);
                        }
                    }
                }
                Ok(length)
            },
        );
        if variant == 1 {
            assert!(matches!(result, Err(RecoveryError::IdentityHeadChanged)));
        } else {
            assert!(result.is_err());
        }
        assert_erased(&history);
    }
}
#[test]
fn wrong_object_hash_lengths_and_corrupt_credential_fail_closed() {
    let fixture = Fixture::new(2);
    let mut history = RecoveredHistory::new();
    for variant in 0..4 {
        let mut reads = 0;
        let result = history.recover(
            STORE,
            Ok(fixture.head),
            64,
            buffer(),
            |id, out| {
                let length = fixture.read(id, out)?;
                reads += 1;
                match (variant, reads) {
                    (0, 1) => {
                        out[24] ^= 1;
                    }
                    (1, 1) => return Ok(length - 1),
                    (2, 2) => {
                        out[184] ^= 1;
                    }
                    (3, 2) => return Ok(length - 1),
                    _ => {}
                }
                Ok(length)
            },
            |r, out| fixture.query(r, out),
        );
        assert!(result.is_err());
        assert_erased(&history);
    }
}
