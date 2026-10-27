//! Synthetic authenticated Raw/Identity callbacks. This exercises production owners/codec and
//! original Head recovery, not target memory classification or Guest authority.
extern crate std;
use super::*;
use shared::{
    identity_membership as member,
    kernel_abi::{
        HandleType, KernelStatus, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
    },
    raw_store::{RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_SEGMENT_BYTES},
    raw_store_service::{
        RawStoreCommitDisposition, RawStoreProviderStatus as Status, RawStoreRefObservation,
    },
};
use std::{collections::BTreeMap, vec::Vec};
const STORE: [u8; 32] = [9; 32];
#[repr(align(4096))]
struct Page([u8; 4096]);
fn buffer(slot: u32) -> RawHandle {
    RawHandle::new(slot, 1, HandleType::Buffer).unwrap()
}
fn bytes(words: [u64; 4]) -> [u8; 32] {
    let mut id = [0; 32];
    for (b, w) in id.chunks_exact_mut(8).zip(words) {
        b.copy_from_slice(&w.to_le_bytes());
    }
    id
}
struct Store {
    anchor: u64,
    head: Option<([u8; 32], u64)>,
    objects: BTreeMap<[u8; 32], Vec<u8>>,
    put: Option<(u64, [u8; 32], usize, Vec<u8>)>,
    cas: usize,
    lose_cas: bool,
    secret: bool,
}
impl Store {
    fn new(secret: bool) -> Self {
        Self {
            anchor: 100,
            head: None,
            objects: BTreeMap::new(),
            put: None,
            cas: 0,
            lose_cas: false,
            secret,
        }
    }
    unsafe fn call(
        &mut self,
        request: RawRequest,
        page: *mut u8,
    ) -> Result<RawStoreServiceReply, RawCallError> {
        Ok(match request {
            RawRequest::DescribeSession { .. } => {
                let session = RawStoreSessionObservation::new(
                    shared::raw_store::RawStoreSessionState::RecoveredOpen,
                    4096,
                    STORE,
                    RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
                    RAW_STORE_MINIMUM_CAPACITY_BYTES,
                    4096,
                    self.anchor,
                    2,
                    1,
                    1,
                    [1; 32],
                    [2; 32],
                    [3; 32],
                    [4; 32],
                    1,
                    1,
                    0,
                )
                .unwrap()
                .to_le_bytes();
                core::ptr::copy_nonoverlapping(session.as_ptr(), page, session.len());
                RawStoreServiceReply::describe_session(self.anchor).unwrap()
            }
            RawRequest::ReadRef { .. } => match self.head {
                None => {
                    RawStoreServiceReply::failure(request.operation(), Status::NotFound).unwrap()
                }
                Some((id, sequence)) => {
                    let body = RawStoreRefObservation::new(id, sequence)
                        .unwrap()
                        .to_le_bytes();
                    core::ptr::copy_nonoverlapping(body.as_ptr(), page, body.len());
                    RawStoreServiceReply::read_ref(sequence).unwrap()
                }
            },
            RawRequest::BeginObjectPut {
                operation_id,
                expected_object_id,
                total_bytes,
            } => {
                if self.secret {
                    assert!(core::slice::from_raw_parts(page, 4096)
                        .iter()
                        .all(|b| *b == 0));
                }
                assert_eq!(operation_id, self.anchor + 1);
                assert!(self.put.is_none());
                self.put = Some((
                    operation_id,
                    bytes(expected_object_id),
                    total_bytes as usize,
                    Vec::new(),
                ));
                RawStoreServiceReply::object_put_progress(request.operation(), 0, total_bytes)
                    .unwrap()
            }
            RawRequest::WriteObjectChunk {
                operation_id,
                object_offset,
                chunk_bytes,
                ..
            } => {
                let (op, _, length, body) = self.put.as_mut().unwrap();
                assert_eq!(operation_id, *op);
                assert_eq!(object_offset as usize, body.len());
                body.extend_from_slice(core::slice::from_raw_parts(page, chunk_bytes as usize));
                RawStoreServiceReply::object_put_progress(
                    request.operation(),
                    body.len() as u64,
                    *length as u64,
                )
                .unwrap()
            }
            RawRequest::CommitObjectPut { operation_id } => {
                if self.secret {
                    assert!(
                        core::slice::from_raw_parts(page, 4096)
                            .iter()
                            .all(|b| *b == 0),
                        "secret staging erased before next Raw trap"
                    );
                }
                let (op, id, length, body) = self.put.take().unwrap();
                assert_eq!(operation_id, op);
                assert_eq!(length, body.len());
                assert_eq!(raw_store_object_id(&body), id);
                let existed = self.objects.insert(id, body).is_some();
                self.anchor += 1;
                RawStoreServiceReply::object_put_committed(
                    self.anchor,
                    if existed {
                        RawStoreCommitDisposition::Deduplicated
                    } else {
                        RawStoreCommitDisposition::New
                    },
                )
                .unwrap()
            }
            RawRequest::CompareExchangeRef {
                operation_id,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
                ..
            } => {
                assert_eq!(operation_id, self.anchor + 1);
                let (old, sequence) = self.head.unwrap_or(([0; 32], 0));
                assert_eq!(bytes(expected_object_id), old);
                assert_eq!(expected_ref_sequence, sequence);
                let desired = bytes(desired_object_id);
                assert!(self.objects.contains_key(&desired));
                self.anchor += 1;
                self.head = Some((desired, self.anchor));
                self.cas += 1;
                if self.lose_cas {
                    self.lose_cas = false;
                    return Err(RawCallError::Kernel(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded,
                    )));
                }
                RawStoreServiceReply::ref_compared_exchange(self.anchor, self.anchor).unwrap()
            }
            other => panic!("unexpected Raw call {other:?}"),
        })
    }
    fn recover_credential(
        &self,
        history: &mut RecoveredHistory,
        identity: &crate::identity_recovery::RecoveredHistory,
    ) {
        history
            .recover(
                STORE,
                Ok::<_, ()>(self.head.map(|r| r.0)),
                64,
                buffer(31),
                |id, out| {
                    let bytes = &self.objects[&id];
                    out[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                },
                |request, out| {
                    let (store, head, summary) = identity.creation_state().unwrap();
                    Ok(match request.query {
                        identity::Query::DescribeRecovery => identity::Observation {
                            store_id: store,
                            head,
                            sequence: summary.latest.map_or(0, |r| r.sequence),
                            created_users: summary.created_users,
                            entry: None,
                        }
                        .encode(out)
                        .unwrap(),
                        identity::Query::ResolveCreation { event } => {
                            identity.encode_creation(event, out).unwrap()
                        }
                    })
                },
            )
            .unwrap();
    }
}

#[test]
fn prepared_head_reply_loss_recovers_original_secret_and_finishes_identity_then_active_once() {
    let mut credential_store = Store::new(true);
    let mut identity_store = Store::new(false);
    let mut identity_history = crate::identity_recovery::RecoveredHistory::new();
    identity_history
        .recover(STORE, Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    let mut history = RecoveredHistory::new();
    credential_store.recover_credential(&mut history, &identity_history);
    let mut raw = Page([0; 4096]);
    let raw_ptr = raw.0.as_mut_ptr();
    let mut idn_raw = Page([0; 4096]);
    let idn_ptr = idn_raw.0.as_mut_ptr();
    let normal = (2, 3);
    let rights = Rights {
        admission: member::admission::ENTER,
        membership: 0,
        workspace: 0,
    };
    let input = identity::FirstCreationInput {
        origin: ReceivedCallerIdentity {
            process_slot: 10,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::System,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 1,
            subject_primary: 7,
            subject_role: 5,
            workspace_id: 1,
            package_instance_id: 5,
            issuer_revision: 7,
        },
        login_name: "member",
        display_name: Some("Member"),
    };
    let operation = [8; 32];
    let mut salt = [7; credential::SALT_BYTES];
    let mut verifier = [8; credential::VERIFIER_BYTES];
    credential_store.lose_cas = true;
    let mut call_identity =
        |request: identity::CreationRequest, body: Option<&[u8]>, output: &mut [u8]| {
            let input = body
                .map(identity::FirstCreationInput::parse)
                .transpose()
                .map_err(|_| Error::Binding)?;
            unsafe {
                crate::identity_raw::creation_with(
                    &mut identity_history,
                    request,
                    input.as_ref(),
                    normal,
                    rights,
                    buffer(40),
                    idn_ptr,
                    output,
                    &mut |r| identity_store.call(r, idn_ptr),
                )
            }
            .map_err(|_| Error::Binding)
        };
    let result = unsafe {
        enroll_with(
            &mut history,
            operation,
            &input,
            normal,
            rights,
            STORE,
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut salt,
            &mut verifier,
            &mut |r| credential_store.call(r, raw_ptr),
            &mut call_identity,
        )
    };
    assert!(matches!(result, Err(Error::Raw(_))));
    assert!(history.summary().is_none());
    assert_eq!(salt, [0; credential::SALT_BYTES]);
    assert_eq!(verifier, [0; credential::VERIFIER_BYTES]);
    drop(call_identity);
    assert_eq!(credential_store.cas, 1);
    assert_eq!(identity_store.cas, 1);
    assert_eq!(identity_history.summary().unwrap().created_users, 0);
    credential_store.recover_credential(&mut history, &identity_history);
    assert!(matches!(
        history.summary().unwrap().latest.unwrap().phase,
        journal::Phase::Prepared
    ));
    // A caller's new derivation cannot replace the immutable version that already committed.
    salt.fill(0xaa);
    verifier.fill(0xbb);
    let result = unsafe {
        enroll_with(
            &mut history,
            operation,
            &input,
            normal,
            rights,
            STORE,
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut salt,
            &mut verifier,
            &mut |r| credential_store.call(r, raw_ptr),
            &mut |request, body, output| {
                let input = body
                    .map(identity::FirstCreationInput::parse)
                    .transpose()
                    .map_err(|_| Error::Binding)?;
                crate::identity_raw::creation_with(
                    &mut identity_history,
                    request,
                    input.as_ref(),
                    normal,
                    rights,
                    buffer(40),
                    idn_ptr,
                    output,
                    &mut |r| identity_store.call(r, idn_ptr),
                )
                .map_err(|_| Error::Binding)
            },
        )
    }
    .unwrap();
    assert_eq!(credential_store.cas, 2);
    assert_eq!(identity_store.cas, 2);
    assert_eq!(identity_history.summary().unwrap().created_users, 1);
    assert_eq!(history.summary().unwrap().active_credentials, 1);
    let saved = history.enrollment_operation(operation).unwrap().unwrap();
    let record = credential::CredentialRecord::parse(&saved.credential).unwrap();
    assert_eq!(record.input().salt, &[7; credential::SALT_BYTES]);
    assert_eq!(record.input().verifier, &[8; credential::VERIFIER_BYTES]);
    assert_eq!(record.input().user_id, result.user_id);
    assert_eq!(record.input().credential_id, result.credential_id);
    assert_eq!(salt, [0; credential::SALT_BYTES]);
    assert_eq!(verifier, [0; credential::VERIFIER_BYTES]);
    credential_store.recover_credential(&mut history, &identity_history);
    salt.fill(0xaa);
    verifier.fill(0xbb);
    let replay = unsafe {
        enroll_with(
            &mut history,
            operation,
            &input,
            normal,
            rights,
            STORE,
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut salt,
            &mut verifier,
            &mut |_| panic!("Active replay cannot mutate another Head"),
            &mut |_, _, _| panic!("Active replay cannot create another Identity"),
        )
    }
    .unwrap();
    assert_eq!(replay, result);
    assert_eq!(credential_store.cas, 2);
    assert_eq!(identity_store.cas, 2);
    assert_eq!(salt, [0; credential::SALT_BYTES]);
    assert_eq!(verifier, [0; credential::VERIFIER_BYTES]);
}

// Host OS entropy plus the real fixed Argon2 primitive. This is test input, not evidence of
// ScriptOS Random CryptoReady, target page classification or MM lifecycle.
fn generate_test_dummy(
    salt: &mut [u8; credential::SALT_BYTES],
    verifier: &mut [u8; credential::VERIFIER_BYTES],
) -> Result<(), crate::credential_dummy::Error> {
    use std::io::Read;
    let mut input = [0; credential::SALT_BYTES];
    let mut random = std::fs::File::open("/dev/urandom").unwrap();
    random.read_exact(&mut input).unwrap();
    random.read_exact(salt).unwrap();
    let mut workspace = std::vec![argon2::Block::new();credential::ARGON2_MEMORY_KIB as usize];
    crate::credential_kdf::derive_verifier(&mut input, salt, &mut workspace, verifier)
        .map_err(|_| crate::credential_dummy::Error::Binding)?;
    assert!(input.iter().all(|b| *b == 0));
    assert!(workspace.iter().all(|b| b.as_ref().iter().all(|w| *w == 0)));
    Ok(())
}

#[test]
fn charged_attempt_reply_loss_recovers_one_failure_rebases_epoch_and_never_refunds_global_gate() {
    use crate::credential_attempt::{
        self as attempt, Begin, Candidate, Clock, Request, Settlement,
    };
    let mut store = Store::new(true);
    let mut identity_store = Store::new(false);
    let mut identity_history = crate::identity_recovery::RecoveredHistory::new();
    identity_history
        .recover(STORE, Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    let mut history = RecoveredHistory::new();
    store.recover_credential(&mut history, &identity_history);
    let mut raw = Page([0; 4096]);
    let raw_ptr = raw.0.as_mut_ptr();
    let mut identity_raw = Page([0; 4096]);
    let identity_ptr = identity_raw.0.as_mut_ptr();
    let origin = ReceivedCallerIdentity {
        process_slot: 10,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 5,
        workspace_id: 1,
        package_instance_id: 5,
        issuer_revision: 7,
    };
    let input = identity::FirstCreationInput {
        origin,
        login_name: "member",
        display_name: Some("Member"),
    };
    let normal = (2, 3);
    let rights = Rights {
        admission: member::admission::ENTER,
        membership: 0,
        workspace: 0,
    };
    unsafe {
        enroll_with(
            &mut history,
            [8; 32],
            &input,
            normal,
            rights,
            STORE,
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut [7; credential::SALT_BYTES],
            &mut [8; credential::VERIFIER_BYTES],
            &mut |r| store.call(r, raw_ptr),
            &mut |request, body, output| {
                let input = body
                    .map(identity::FirstCreationInput::parse)
                    .transpose()
                    .map_err(|_| Error::Binding)?;
                crate::identity_raw::creation_with(
                    &mut identity_history,
                    request,
                    input.as_ref(),
                    normal,
                    rights,
                    buffer(40),
                    identity_ptr,
                    output,
                    &mut |r| identity_store.call(r, identity_ptr),
                )
                .map_err(|_| Error::Binding)
            },
        )
        .unwrap();
    }
    let request = Request {
        operation: [9; 32],
        origin,
        candidate: Candidate::Credential {
            credential_id: 1,
            generation: 1,
        },
    };
    store.lose_cas = true;
    let lost = unsafe {
        attempt::begin_with(
            &mut history,
            request,
            Clock {
                epoch: 1,
                ticks: 100,
                ticks_per_second: 10,
            },
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut |r| store.call(r, raw_ptr),
        )
    };
    assert!(matches!(
        lost,
        Err(attempt::Error::Transaction(Error::Raw(_)))
    ));
    assert!(history.summary().is_none());
    assert_eq!(store.cas, 3);
    store.recover_credential(&mut history, &identity_history);
    let pending = history.summary().unwrap().pending.unwrap();
    assert_eq!(pending.failure_window.consecutive_failures, 1);
    // Precharge is durable while the version is still Active with its original count. This
    // remains the rule for reserved failure100: only terminal failure/recovery locks it.
    let saved = history.latest_credential(1).unwrap().unwrap();
    assert_eq!(
        credential::CredentialRecord::parse(&saved.credential)
            .unwrap()
            .input()
            .failure_window,
        credential::FailureWindow::EMPTY
    );
    let retried = unsafe {
        attempt::begin_with(
            &mut history,
            request,
            Clock {
                epoch: 2,
                ticks: 20,
                ticks_per_second: 10,
            },
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut |r| store.call(r, raw_ptr),
        )
    }
    .unwrap();
    assert_eq!(retried, Begin::Settled(Settlement::Failure));
    assert_eq!(store.cas, 4);
    assert!(history.summary().unwrap().pending.is_none());
    let w = credential::CredentialRecord::parse(
        &history.latest_credential(1).unwrap().unwrap().credential,
    )
    .unwrap()
    .input()
    .failure_window;
    assert_eq!(w.consecutive_failures, 1);
    assert_eq!(w.clock_epoch, 1);
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                request,
                Clock {
                    epoch: 2,
                    ticks: 20,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |_| panic!("settled replay cannot charge twice"),
            )
        }
        .unwrap(),
        Begin::Settled(Settlement::Failure)
    );
    let next = Request {
        operation: [10; 32],
        ..request
    };
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                next,
                Clock {
                    epoch: 2,
                    ticks: 20,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |r| store.call(r, raw_ptr),
            )
        }
        .unwrap(),
        Begin::Deferred {
            clock_epoch: 2,
            not_before_ticks: 30
        }
    );
    assert_eq!(store.cas, 5);
    store.recover_credential(&mut history, &identity_history);
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                next,
                Clock {
                    epoch: 2,
                    ticks: 29,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |_| panic!("backoff cannot mutate or run a KDF"),
            )
        }
        .unwrap(),
        Begin::Deferred {
            clock_epoch: 2,
            not_before_ticks: 30
        }
    );
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                next,
                Clock {
                    epoch: 2,
                    ticks: 30,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |r| store.call(r, raw_ptr),
            )
        }
        .unwrap(),
        Begin::Run
    );
    assert_eq!(
        history
            .summary()
            .unwrap()
            .pending
            .unwrap()
            .failure_window
            .consecutive_failures,
        2
    );
    // Synthetic trusted comparison result only; this test does not execute Verify or issue a session.
    assert_eq!(
        unsafe {
            attempt::settle_with(
                &mut history,
                next.operation,
                origin,
                Settlement::Success,
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |r| store.call(r, raw_ptr),
            )
        }
        .unwrap(),
        Settlement::Success
    );
    assert_eq!(
        credential::CredentialRecord::parse(
            &history.latest_credential(1).unwrap().unwrap().credential
        )
        .unwrap()
        .input()
        .failure_window,
        credential::FailureWindow::EMPTY
    );
    assert_eq!(
        history
            .summary()
            .unwrap()
            .service_gate
            .unwrap()
            .service_not_before_ticks,
        40
    );
    unsafe {
        crate::credential_dummy::initialize_with(
            &mut history,
            [12; 32],
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut generate_test_dummy,
            &mut |r| store.call(r, raw_ptr),
        )
    }
    .unwrap();
    let unknown = Request {
        operation: [11; 32],
        origin,
        candidate: Candidate::NoAccount,
    };
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                unknown,
                Clock {
                    epoch: 2,
                    ticks: 39,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |_| panic!("success cannot refund global gate"),
            )
        }
        .unwrap(),
        Begin::Deferred {
            clock_epoch: 2,
            not_before_ticks: 40
        }
    );
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                unknown,
                Clock {
                    epoch: 2,
                    ticks: 40,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |r| store.call(r, raw_ptr),
            )
        }
        .unwrap(),
        Begin::Run
    );
    assert_eq!(
        history.summary().unwrap().pending.unwrap().target,
        journal::AttemptTarget::NoAccount
    );
    assert!(matches!(
        unsafe {
            attempt::settle_with(
                &mut history,
                unknown.operation,
                origin,
                Settlement::Success,
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |_| panic!("NoAccount cannot succeed"),
            )
        },
        Err(attempt::Error::Binding)
    ));
    store.recover_credential(&mut history, &identity_history);
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                unknown,
                Clock {
                    epoch: 2,
                    ticks: 50,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |r| store.call(r, raw_ptr),
            )
        }
        .unwrap(),
        Begin::Settled(Settlement::Failure)
    );
    let unknown_bytes = history
        .attempt_operation(unknown.operation)
        .unwrap()
        .unwrap();
    assert!(unknown_bytes.credential.iter().all(|b| *b == 0));
    assert_eq!(unknown_bytes.identity_len, 0);
    let before = store.cas;
    let mut wrong = unknown;
    wrong.origin.process_generation += 1;
    assert!(matches!(
        unsafe {
            attempt::begin_with(
                &mut history,
                wrong,
                Clock {
                    epoch: 2,
                    ticks: 50,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |_| panic!("different origin cannot replay an operation"),
            )
        },
        Err(attempt::Error::Binding)
    ));
    assert_eq!(store.cas, before);
    assert_eq!(identity_store.cas, 2);
    assert_eq!(history.summary().unwrap().active_credentials, 1);
    assert!(raw.0.iter().all(|b| *b == 0));
}

#[test]
fn dummy_init_reply_loss_recovers_one_material_and_rejects_operation_collisions_before_effects() {
    use crate::{
        credential_attempt::{self as attempt, Begin, Candidate, Clock, Request, Settlement},
        credential_dummy as dummy,
    };
    let mut store = Store::new(true);
    let mut identity_history = crate::identity_recovery::RecoveredHistory::new();
    identity_history
        .recover(STORE, Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    let mut history = RecoveredHistory::new();
    store.recover_credential(&mut history, &identity_history);
    let mut page = Page([0; 4096]);
    let raw = page.0.as_mut_ptr();
    let origin = ReceivedCallerIdentity {
        process_slot: 10,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 5,
        workspace_id: 1,
        package_instance_id: 5,
        issuer_revision: 7,
    };
    let request = Request {
        operation: [22; 32],
        origin,
        candidate: Candidate::NoAccount,
    };
    assert!(matches!(
        unsafe {
            attempt::begin_with(
                &mut history,
                request,
                Clock {
                    epoch: 1,
                    ticks: 100,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw,
                buffer(31),
                &mut |_| panic!("NoAccount has no fixed material yet"),
            )
        },
        Err(attempt::Error::DummyUnavailable)
    ));
    let mut salt = [0; credential::SALT_BYTES];
    let mut verifier = [0; credential::VERIFIER_BYTES];
    let mut generated = 0;
    store.lose_cas = true;
    let lost = unsafe {
        dummy::initialize_with(
            &mut history,
            [21; 32],
            buffer(30),
            raw,
            buffer(31),
            &mut |s, v| {
                generated += 1;
                generate_test_dummy(s, v)?;
                salt.copy_from_slice(s);
                verifier.copy_from_slice(v);
                Ok(())
            },
            &mut |r| store.call(r, raw),
        )
    };
    assert!(matches!(
        lost,
        Err(dummy::Error::Transaction(Error::Raw(_)))
    ));
    assert!(history.summary().is_none());
    assert_eq!(store.cas, 1);
    assert_eq!(generated, 1);
    store.recover_credential(&mut history, &identity_history);
    {
        let saved = history.dummy_record().unwrap().unwrap();
        let parsed = journal::JournalRecord::parse(&saved.journal).unwrap();
        let material = parsed.dummy().unwrap();
        assert!(material.salt == &salt);
        assert!(material.matches_verifier(&verifier));
        assert!(saved.credential.iter().all(|b| *b == 0));
        assert_eq!(saved.identity_len, 0);
    }
    unsafe {
        dummy::initialize_with(
            &mut history,
            [21; 32],
            buffer(30),
            raw,
            buffer(31),
            &mut |_, _| panic!("a committed material must not regenerate"),
            &mut |_| panic!("replay cannot write another Head"),
        )
    }
    .unwrap();
    unsafe {
        dummy::initialize_with(
            &mut history,
            [23; 32],
            buffer(30),
            raw,
            buffer(31),
            &mut |_, _| panic!("fixed material is independent of later callers"),
            &mut |_| panic!("only one initialization"),
        )
    }
    .unwrap();
    assert_eq!(
        unsafe {
            attempt::begin_with(
                &mut history,
                request,
                Clock {
                    epoch: 1,
                    ticks: 100,
                    ticks_per_second: 10,
                },
                buffer(30),
                raw,
                buffer(31),
                &mut |r| store.call(r, raw),
            )
        }
        .unwrap(),
        Begin::Run
    );
    // Execute the same real fixed profile against the restored material. NoAccount ignores the
    // comparison outcome and can settle only Failure; no Verify/session is produced by this test.
    let mut input = b"a password for an absent account".to_vec();
    let mut tag = [0; credential::VERIFIER_BYTES];
    let mut workspace = std::vec![argon2::Block::new();credential::ARGON2_MEMORY_KIB as usize];
    {
        let saved = history.dummy_record().unwrap().unwrap();
        let parsed = journal::JournalRecord::parse(&saved.journal).unwrap();
        let material = parsed.dummy().unwrap();
        crate::credential_kdf::derive_verifier(&mut input, material.salt, &mut workspace, &mut tag)
            .unwrap();
        core::hint::black_box(material.matches_verifier(&tag));
    }
    assert!(input.iter().all(|b| *b == 0));
    assert!(workspace.iter().all(|b| b.as_ref().iter().all(|w| *w == 0)));
    tag.zeroize();
    unsafe {
        attempt::settle_with(
            &mut history,
            request.operation,
            origin,
            Settlement::Failure,
            buffer(30),
            raw,
            buffer(31),
            &mut |r| store.call(r, raw),
        )
    }
    .unwrap();
    assert_eq!(store.cas, 3);
    let input = identity::FirstCreationInput {
        origin,
        login_name: "member",
        display_name: None,
    };
    let rights = Rights {
        admission: member::admission::ENTER,
        membership: 0,
        workspace: 0,
    };
    for operation in [[21; 32], request.operation] {
        assert!(matches!(
            requires_kdf(
                &history,
                operation,
                &input,
                (2, 3),
                rights,
                STORE,
                buffer(31)
            ),
            Err(Error::Conflict)
        ));
        let result = unsafe {
            enroll_with(
                &mut history,
                operation,
                &input,
                (2, 3),
                rights,
                STORE,
                buffer(30),
                raw,
                buffer(31),
                &mut salt,
                &mut verifier,
                &mut |_| panic!("collision must reject before Raw"),
                &mut |_, _, _| panic!("collision must reject before Identity Prepare"),
            )
        };
        assert!(matches!(result, Err(Error::Conflict)));
    }
    assert!(matches!(
        unsafe {
            dummy::initialize_with(
                &mut history,
                request.operation,
                buffer(30),
                raw,
                buffer(31),
                &mut |_, _| panic!("collision before entropy or KDF"),
                &mut |_| panic!("collision before Raw"),
            )
        },
        Err(dummy::Error::Binding)
    ));
    assert_eq!(store.cas, 3);
    assert!(history.summary().unwrap().dummy.is_some());
    assert_eq!(history.summary().unwrap().active_credentials, 0);
    assert!(page.0.iter().all(|b| *b == 0));
}

#[test]
fn verify_live_comparison_requires_durable_charge_current_identity_and_never_reissues_replay() {
    use crate::credential_verify::{self as verify, Outcome};
    use shared::{credential_service as service, kernel_abi::AbsoluteDeadline};
    use std::{
        cell::{Cell, RefCell},
        io::Read,
    };
    let origin = ReceivedCallerIdentity {
        process_slot: 10,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 5,
        workspace_id: 1,
        package_instance_id: 5,
        issuer_revision: 7,
    };
    let normal = (2, 3);
    let mut contract_bytes = [0; 4096];
    let contract_len = service::encode_interface(&mut contract_bytes).unwrap();
    let contract =
        shared::interface_contract::InterfaceContract::parse(&contract_bytes[..contract_len])
            .unwrap();
    assert_eq!(contract.operation_count(), 2);
    let verify_contract = contract.operation(1).unwrap();
    assert_eq!(verify_contract.operation, service::VERIFY_LOGIN);
    assert_eq!(verify_contract.reply_attachment_count, [0, 1]);
    assert_eq!(
        verify_contract.reply_attachments[0].kind,
        HandleType::ServiceReference
    );
    assert_eq!(
        verify_contract.reply_attachments[0].transfer_modes,
        shared::invocation_policy::InvocationTransferModeSet::DELEGATE_EXACT
    );
    let rights = service::INITIAL_OWNER_RIGHTS;
    let mut identity_history = crate::identity_recovery::RecoveredHistory::new();
    identity_history
        .recover(STORE, Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    let mut identity_store = Store::new(false);
    let mut store = Store::new(true);
    let mut history = RecoveredHistory::new();
    store.recover_credential(&mut history, &identity_history);
    let mut raw = Page([0; 4096]);
    let raw_ptr = raw.0.as_mut_ptr();
    let mut identity_raw = Page([0; 4096]);
    let identity_ptr = identity_raw.0.as_mut_ptr();
    let original = b"a real local password for login";
    let mut salt = [0; credential::SALT_BYTES];
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut salt)
        .unwrap();
    let mut workspace = std::vec![argon2::Block::new();credential::ARGON2_MEMORY_KIB as usize];
    let mut password = original.to_vec();
    let mut tag = [0; credential::VERIFIER_BYTES];
    crate::credential_kdf::derive_verifier(&mut password, &salt, &mut workspace, &mut tag).unwrap();
    let input = identity::FirstCreationInput {
        origin,
        login_name: "member",
        display_name: None,
    };
    let active = unsafe {
        enroll_with(
            &mut history,
            [8; 32],
            &input,
            normal,
            rights,
            STORE,
            buffer(30),
            raw_ptr,
            buffer(31),
            &mut salt,
            &mut tag,
            &mut |r| store.call(r, raw_ptr),
            &mut |request, body, output| {
                let input = body
                    .map(identity::FirstCreationInput::parse)
                    .transpose()
                    .map_err(|_| Error::Binding)?;
                crate::identity_raw::creation_with(
                    &mut identity_history,
                    request,
                    input.as_ref(),
                    normal,
                    rights,
                    buffer(40),
                    identity_ptr,
                    output,
                    &mut |r| identity_store.call(r, identity_ptr),
                )
                .map_err(|_| Error::Binding)
            },
        )
    }
    .unwrap();
    assert_eq!(tag, [0; credential::VERIFIER_BYTES]);
    let store = RefCell::new(store);
    let derivations = Cell::new(0);
    let dummy_initializations = Cell::new(0);
    let mut issued = Vec::new();
    let mut run = |history: &mut RecoveredHistory,
                   operation: [u8; 32],
                   ticks: u64,
                   login: &str,
                   password: &mut [u8],
                   changed_after_comparison: bool| {
        let resolves = Cell::new(0);
        unsafe {
            verify::verify_with(
                history,
                operation,
                origin,
                login,
                password,
                normal,
                AbsoluteDeadline::new(100_000, 1),
                buffer(30),
                raw_ptr,
                buffer(31),
                &mut |login, out| {
                    resolves.set(resolves.get() + 1);
                    if changed_after_comparison && resolves.get() == 2 {
                        return Ok(None);
                    }
                    identity_history
                        .resolve_authentication(login, out)
                        .map_err(|_| verify::Error::Binding)
                },
                &mut || {
                    Ok(crate::credential_attempt::Clock {
                        epoch: 1,
                        ticks,
                        ticks_per_second: 10,
                    })
                },
                &mut || Ok(normal),
                &mut |history| {
                    crate::credential_dummy::initialize_with(
                        history,
                        verify::dummy_initialization_operation(STORE),
                        buffer(30),
                        raw_ptr,
                        buffer(31),
                        &mut |s, v| {
                            dummy_initializations.set(dummy_initializations.get() + 1);
                            generate_test_dummy(s, v)
                        },
                        &mut |r| store.borrow_mut().call(r, raw_ptr),
                    )
                    .map(|_| ())
                    .map_err(verify::Error::Dummy)
                },
                &mut |password, salt, tag| {
                    derivations.set(derivations.get() + 1);
                    crate::credential_kdf::derive_verifier(password, salt, &mut workspace, tag)
                        .map_err(|e| {
                            verify::Error::Kdf(crate::credential_runtime::KdfError::Kdf(e))
                        })
                },
                &mut |r| store.borrow_mut().call(r, raw_ptr),
                &mut |claims, received_origin| {
                    assert_eq!(received_origin, origin);
                    issued.push(claims);
                    // Synthetic trusted issuer seam only. Production uses the actual Native Mint,
                    // checked separately for RV; this handle is not a kernel authority claim.
                    Ok(
                        RawHandle::new(70, issued.len() as u32, HandleType::ServiceReference)
                            .unwrap(),
                    )
                },
            )
        }
    };
    store.borrow_mut().lose_cas = true;
    let mut password = original.to_vec();
    assert!(matches!(
        run(&mut history, [9; 32], 100, "member", &mut password, false),
        Err(verify::Error::Attempt(
            crate::credential_attempt::Error::Transaction(Error::Raw(_))
        ))
    ));
    assert!(password.iter().all(|b| *b == 0));
    assert_eq!(derivations.get(), 0);
    assert!(history.summary().is_none());
    store
        .borrow()
        .recover_credential(&mut history, &identity_history);
    assert!(history.summary().unwrap().pending.is_some());
    let mut password = original.to_vec();
    assert_eq!(
        run(&mut history, [9; 32], 120, "member", &mut password, false),
        Ok(Outcome::Rejected)
    );
    assert_eq!(
        derivations.get(),
        0,
        "unknown Pending consumes the original debit, never another KDF"
    );
    assert!(history.summary().unwrap().pending.is_none());
    let mut password = b"a wrong password".to_vec();
    assert_eq!(
        run(&mut history, [10; 32], 200, "member", &mut password, false),
        Ok(Outcome::Rejected)
    );
    let current = history
        .latest_credential(active.credential_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        credential::CredentialRecord::parse(&current.credential)
            .unwrap()
            .input()
            .failure_window
            .consecutive_failures,
        2
    );
    let mut password = original.to_vec();
    assert_eq!(
        run(&mut history, [11; 32], 300, "member", &mut password, true),
        Ok(Outcome::Rejected)
    );
    let mut password = original.to_vec();
    assert!(matches!(
        run(&mut history, [12; 32], 400, "member", &mut password, false),
        Ok(Outcome::Issued(_))
    ));
    let mut password = original.to_vec();
    assert_eq!(
        run(&mut history, [12; 32], 500, "member", &mut password, false),
        Ok(Outcome::Rejected)
    );
    assert_eq!(
        derivations.get(),
        3,
        "durable Success replay does not compare or issue again"
    );
    let mut password = original.to_vec();
    assert_eq!(
        run(&mut history, [13; 32], 600, "absent", &mut password, false),
        Ok(Outcome::Rejected)
    );
    assert_eq!(
        derivations.get(),
        4,
        "NoAccount executes the same fixed real KDF"
    );
    let mut password = original.to_vec();
    assert_eq!(
        run(
            &mut history,
            [14; 32],
            605,
            "another-absent",
            &mut password,
            false
        ),
        Ok(Outcome::Rejected)
    );
    assert_eq!(
        derivations.get(),
        4,
        "NoAccount cannot bypass the persistent service gate"
    );
    assert_eq!(dummy_initializations.get(), 1);
    drop(run);
    assert_eq!(
        issued.len(),
        1,
        "a changed current resolver never reaches even the trusted issuer seam"
    );
    let claims = issued[0];
    assert_eq!(
        (
            claims.user_id,
            claims.credential_id,
            claims.credential_generation
        ),
        (
            active.user_id,
            active.credential_id,
            active.credential_generation
        )
    );
    assert_eq!((claims.normal_workspace, claims.normal_generation), normal);
    assert_eq!(
        (claims.issued_at_ticks, claims.expires_ticks),
        (400, 18_400)
    );
    assert_eq!(claims.authentication_epoch(), active.credential_generation);
    assert_eq!(
        service::SessionClaims::from_words(claims.to_words()),
        Some(claims)
    );
    let current = history
        .latest_credential(active.credential_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        credential::CredentialRecord::parse(&current.credential)
            .unwrap()
            .input()
            .failure_window,
        credential::FailureWindow::EMPTY
    );
    store
        .borrow()
        .recover_credential(&mut history, &identity_history);
    assert!(history.summary().unwrap().pending.is_none());
    assert!(raw.0.iter().all(|b| *b == 0));
    assert!(workspace.iter().all(|b| b.as_ref().iter().all(|w| *w == 0)));
}
