//! The existing Identity writer owns one M1 seat admission, never a second persistent registry.
//! Mint under the live SessionReference is the admission decision's linearization point.
use crate::identity_recovery::RecoveredHistory;
use runtime_native::trap::{
    self, BootMonotonicInstant, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::{
    caller_source::CallerSource,
    credential_service as credential, identity_admission as wire, identity_service as service,
    kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle, ReceivedCallerIdentity},
};
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Kernel(KernelCallError),
    Rejected,
    Unavailable,
    Capacity,
    History,
}
struct Admission {
    key: u64,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    session_key: u64,
    claims: wire::Claims,
    reference: Option<RawHandle>,
    consumed: bool,
}
pub struct AdmissionState {
    last_key: u64,
    active: Option<Admission>,
}
impl AdmissionState {
    pub const fn new() -> Self {
        Self {
            last_key: 0,
            active: None,
        }
    }
    pub(crate) fn evaluate(
        &mut self,
        history: &RecoveredHistory,
        end: AbsoluteDeadline,
        operation: [u8; 32],
        origin: ReceivedCallerIdentity,
        session_key: u64,
        session: credential::SessionClaims,
        normal: (u64, u32),
        now: BootMonotonicInstant,
        issue: &mut impl FnMut(u64, wire::Claims) -> Result<RawHandle, Error>,
        revoke: &mut impl FnMut(RawHandle) -> Result<(), Error>,
    ) -> Result<RawHandle, Error> {
        let fresh = now
            .frequency()
            .checked_mul(u64::from(
                shared::credential_record::SENSITIVE_FRESHNESS_SECONDS,
            ))
            .ok_or(Error::Rejected)?;
        if operation == [0; 32]
            || end.clock_epoch != session.clock_epoch
            || now.ticks() >= end.ticks
            || session_key == 0
            || now.frequency() == 0
            || now.clock_epoch() != session.clock_epoch
            || now.ticks() < session.issued_at_ticks
            || now.ticks() >= session.expires_ticks
            || now.ticks() - session.issued_at_ticks > fresh
            || normal != (session.normal_workspace, session.normal_generation)
            || (origin.process_slot, origin.process_generation)
                != (session.seat_process_slot, session.seat_process_generation)
            || !origin.is_well_formed()
        {
            return Err(Error::Rejected);
        }
        let claims = history.admission_claims(session)?;
        if let Some(active) = &self.active {
            if active.operation == operation {
                if active.origin != origin
                    || active.session_key != session_key
                    || active.claims != claims
                    || now.ticks() >= active.claims.expires_ticks
                    || active.consumed
                {
                    return Err(Error::Rejected);
                }
                return active.reference.ok_or(Error::Rejected);
            }
        }
        // This is Identity's own business admission decision, not a Delegate of the Borrow.
        // Keep the real Session hard expiry; Kernel Mint independently checks issuer authority.
        let key = self.last_key.checked_add(1).ok_or(Error::Capacity)?;
        if let Some(reference) = self.active.as_ref().and_then(|a| a.reference) {
            revoke(reference)?;
        }
        self.active = None;
        self.last_key = key;
        // Only a real conditional Kernel Mint callback can establish this typed reference.
        let reference = issue(key, claims)?;
        self.active = Some(Admission {
            key,
            operation,
            origin,
            session_key,
            claims,
            reference: Some(reference),
            consumed: false,
        });
        Ok(reference)
    }
    pub(crate) fn consume(
        &mut self,
        history: &RecoveredHistory,
        operation: [u8; 32],
        origin: ReceivedCallerIdentity,
        key: u64,
        claims: wire::Claims,
        normal: (u64, u32),
        now: BootMonotonicInstant,
        commit_handoff: &mut impl FnMut(RawHandle) -> Result<(), Error>,
    ) -> Result<u64, Error> {
        let active = self.active.as_mut().ok_or(Error::Rejected)?;
        if active.consumed
            || active.operation != operation
            || active.origin != origin
            || active.key != key
            || active.claims != claims
            || now.clock_epoch() != claims.clock_epoch
            || now.frequency() == 0
            || now.ticks() >= claims.expires_ticks
            || normal != (claims.normal_workspace, claims.normal_generation)
        {
            return Err(Error::Rejected);
        }
        history.check_admission_claims(claims)?;
        // Save the one-shot decision before the actual protected Kernel handoff. Unknown
        // publication/close is D90; WouldBlock retries inside that same callback, never a new op.
        // There is no successful replay or reconstructed consumed grant after restart.
        active.consumed = true;
        let reference = active.reference.ok_or(Error::Rejected)?;
        commit_handoff(reference)?;
        active.reference = None;
        Ok(key)
    }
}
impl RecoveredHistory {
    pub(crate) fn admission_claims(
        &self,
        session: credential::SessionClaims,
    ) -> Result<wire::Claims, Error> {
        let (identity_revision, membership_epoch) = self.current_admission_fields(
            session.user_id,
            session.credential_id,
            session.credential_generation,
            (session.normal_workspace, session.normal_generation),
        )?;
        Ok(wire::Claims::from_session(
            session,
            identity_revision,
            membership_epoch,
        ))
    }
    fn check_admission_claims(&self, claims: wire::Claims) -> Result<(), Error> {
        let fields = self.current_admission_fields(
            claims.user_id,
            claims.credential_id,
            claims.credential_generation,
            (claims.normal_workspace, claims.normal_generation),
        )?;
        if fields != (claims.identity_revision, claims.membership_epoch) {
            return Err(Error::Rejected);
        }
        Ok(())
    }
}
fn classify(error: KernelCallError) -> Error {
    match error {
        KernelCallError::Kernel(
            KernelStatus::OperationDenied
            | KernelStatus::ProviderDead
            | KernelStatus::StaleHandle
            | KernelStatus::StalePermit
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::Cancelled
            | KernelStatus::AlreadyCompleted,
        ) => Error::Rejected,
        KernelCallError::Kernel(
            KernelStatus::ResourceExhausted | KernelStatus::HandleTableFull,
        ) => Error::Capacity,
        error => Error::Kernel(error),
    }
}
unsafe fn snapshot(
    handles: &[RawHandle; 6],
    page: *mut u8,
    bytes: &[u8],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<trap::ControlBufferSnapshot, Error> {
    let page = unsafe { &mut *page.cast::<[u8; 4096]>() };
    crate::boot_invocation::snapshot_public_descriptor(handles[0], bytes, page, end, execute)
        .map_err(Error::Kernel)
}
fn close_snapshot(
    snapshot: trap::ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    // Cleanup errors are never folded into a typed reference admission refusal.
    execute(
        TrapCall::close_control_buffer(snapshot.handle())
            .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(KernelCallSuccess::expect_empty)
    .map_err(Error::Kernel)
}
unsafe fn resolve(
    handles: &[RawHandle; 6],
    page: *mut u8,
    reference: RawHandle,
    issuer: CallerSource,
    interface: [u64; 2],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(u64, [u64; 10]), Error> {
    let bytes = shared::kernel_abi::ServiceReferenceResolve {
        issuer,
        interface_id: interface,
    }
    .encode()
    .ok_or(Error::History)?;
    let snapshot = unsafe { snapshot(handles, page, &bytes, end, execute) }?;
    let mut facts = [0u64; 10];
    let result = TrapCall::service_reference_resolve(
        reference,
        1,
        snapshot.handle(),
        facts.as_mut_ptr() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(trap::service_reference_local_key_from_call_success);
    close_snapshot(snapshot, execute)?;
    Ok((result.map_err(classify)?, facts))
}
fn revoke(
    reference: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    execute(
        TrapCall::revoke_service_reference(reference)
            .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(KernelCallSuccess::expect_empty)
    .map_err(Error::Kernel)?;
    execute(
        TrapCall::close_service_reference(reference)
            .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(KernelCallSuccess::expect_empty)
    .map_err(Error::Kernel)
}
unsafe fn mint(
    handles: &[RawHandle; 6],
    page: *mut u8,
    source: RawHandle,
    key: u64,
    claims: wire::Claims,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, Error> {
    let bytes = shared::kernel_abi::ServiceReferenceMint {
        local_key: key,
        interface_id: wire::INTERFACE_ID,
        rights: wire::ENTER,
        operation_budget_ceiling: 1,
        delegation_depth: 1,
        facts: claims.words(),
    }
    .encode()
    .ok_or(Error::History)?;
    let snapshot = unsafe { snapshot(handles, page, &bytes, end, execute) }?;
    let result = TrapCall::endpoint_mint_service_reference_if_live(
        handles[3],
        snapshot.handle(),
        source,
        credential::SESSION_READ_USE,
        AbsoluteDeadline::new(claims.expires_ticks, claims.clock_epoch),
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(trap::service_reference_from_call_success);
    if let Err(error) = close_snapshot(snapshot, execute) {
        if let Ok(reference) = result {
            revoke(reference, execute)?;
        }
        return Err(error);
    }
    result.map_err(classify)
}
/// The actual issuer-only bridge reads immutable claims from the retained object, publishes
/// through the original protected mailbox and revokes it before target visibility. No UserId
/// payload or returned reference is manufactured here. WouldBlock is the bridge's sole known
/// no-effect result; keep this exact ref/call and original finite bound while yielding.
fn handoff(
    reference: RawHandle,
    expected_key: u64,
    end: AbsoluteDeadline,
    clock: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), Error> {
    let call = TrapCall::handoff_user_admission(reference, end)
        .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?;
    loop {
        match execute(call) {
            Ok(success) => {
                if success.words != [expected_key, 0, 0] {
                    return Err(Error::Kernel(KernelCallError::NonCanonicalSuccess));
                }
                break;
            }
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => {
                let instant = execute(
                    TrapCall::clock_now(clock)
                        .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
                )
                .and_then(BootMonotonicInstant::from_call_success)
                .map_err(Error::Kernel)?;
                if instant.clock_epoch() != end.clock_epoch || instant.ticks() >= end.ticks {
                    return Err(Error::Kernel(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded,
                    )));
                }
                execute(TrapCall::yield_now())
                    .and_then(KernelCallSuccess::expect_empty)
                    .map_err(Error::Kernel)?;
            }
            Err(error) => return Err(Error::Kernel(error)),
        }
    }
    // The Kernel has already revoked at successful protected publication; only release this
    // retained issuer grant. A close failure must not pretend the target import was undone.
    execute(
        TrapCall::close_service_reference(reference)
            .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(KernelCallSuccess::expect_empty)
    .map_err(Error::Kernel)
}

fn now(
    handles: &[RawHandle; 6],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(BootMonotonicInstant, (u64, u32)), Error> {
    let instant = execute(
        TrapCall::clock_now(handles[2]).map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(trap::BootMonotonicInstant::from_call_success)
    .map_err(Error::Kernel)?;
    let normal = execute(
        TrapCall::process_observe_normal_workspace(handles[0], end)
            .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?,
    )
    .and_then(trap::process_normal_workspace_from_call_success)
    .map_err(Error::Kernel)?;
    if instant.clock_epoch() != end.clock_epoch || instant.ticks() >= end.ticks {
        return Err(Error::Rejected);
    }
    Ok((
        instant,
        (normal.workspace_id(), normal.workspace_generation()),
    ))
}
/// The original Receive already authenticated the exact immutable seat edge. This adapter
/// performs real Resolve/Clock/NORMAL/conditional Mint/Revoke/Reply, never payload authority.
/// # Safety
/// handles/page are the original Identity owner; envelope/reply and caller_source came from its
/// live Receive/ReplyCallerSource. Only the sole thread accesses state/history and this page.
pub(crate) unsafe fn serve_received_with(
    handles: [RawHandle; 6],
    state: &mut AdmissionState,
    history: &RecoveredHistory,
    credential_source: CallerSource,
    own_source: CallerSource,
    reply: RawHandle,
    envelope: shared::kernel_abi::ReceivedInvocationEnvelope,
    request: wire::Request,
    page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let result = (|| {
        let (words, reference) = match request {
            wire::Request::Evaluate {
                operation,
                normal_workspace,
                normal_generation,
                session,
            } => {
                let (key, facts) = unsafe {
                    resolve(
                        &handles,
                        page,
                        session,
                        credential_source,
                        credential::SESSION_INTERFACE_ID,
                        envelope.deadline,
                        execute,
                    )
                }?;
                let session_claims =
                    credential::SessionClaims::from_words(facts).ok_or(Error::Rejected)?;
                let (clock, normal) = now(&handles, envelope.deadline, execute)?;
                if normal != (normal_workspace, normal_generation) {
                    return Err(Error::Rejected);
                }
                let execute = core::cell::RefCell::new(&mut *execute);
                let reference = state.evaluate(
                    history,
                    envelope.deadline,
                    operation,
                    envelope.origin,
                    key,
                    session_claims,
                    normal,
                    clock,
                    &mut |key, claims| unsafe {
                        mint(
                            &handles,
                            page,
                            session,
                            key,
                            claims,
                            envelope.deadline,
                            &mut **execute.borrow_mut(),
                        )
                    },
                    &mut |reference| revoke(reference, &mut **execute.borrow_mut()),
                )?;
                ([0; 2], Some(reference))
            }
            wire::Request::Consume {
                operation,
                admission,
            } => {
                let (key, facts) = unsafe {
                    resolve(
                        &handles,
                        page,
                        admission,
                        own_source,
                        wire::INTERFACE_ID,
                        envelope.deadline,
                        execute,
                    )
                }?;
                let claims = wire::Claims::from_words(facts).ok_or(Error::Rejected)?;
                let (clock, normal) = now(&handles, envelope.deadline, execute)?;
                let key = state.consume(
                    history,
                    operation,
                    envelope.origin,
                    key,
                    claims,
                    normal,
                    clock,
                    &mut |r| {
                        handoff(
                            r,
                            key,
                            AbsoluteDeadline::new(
                                core::cmp::min(envelope.deadline.ticks, claims.expires_ticks),
                                claims.clock_epoch,
                            ),
                            handles[2],
                            execute,
                        )
                    },
                )?;
                ([key, 0], None)
            }
        };
        Ok((words, reference))
    })();
    let (status, words, reference) = match result {
        Ok((words, reference)) => (service::Status::Success, words, reference),
        Err(Error::Rejected) => (service::Status::NotAuthorized, [0; 2], None),
        Err(Error::Unavailable) => (service::Status::Unavailable, [0; 2], None),
        Err(Error::Capacity) => (service::Status::ResourceExhausted, [0; 2], None),
        Err(Error::Kernel(error)) => return Err(error),
        Err(Error::History) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let descriptor = if let Some(reference) = reference {
        let bytes = shared::kernel_abi::encode_exact_delegate_descriptor(reference)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        match unsafe { snapshot(&handles, page, &bytes, envelope.deadline, execute) } {
            Ok(snapshot) => Some(snapshot),
            Err(Error::Kernel(error)) => return Err(error),
            Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
        }
    } else {
        None
    };
    let result = TrapCall::reply_commit(
        reply,
        status as u32,
        words,
        descriptor
            .as_ref()
            .map_or(RawHandle::INVALID, |s| s.handle()),
        u8::from(reference.is_some()),
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(KernelCallSuccess::expect_empty);
    if let Some(descriptor) = descriptor {
        // Failed publication cannot leave an outstanding eligible ticket behind.
        let closed = close_snapshot(descriptor, execute);
        if result.is_err() || closed.is_err() {
            if let Some(reference) = state.active.as_mut().and_then(|a| a.reference.take()) {
                revoke(reference, execute).map_err(|e| match e {
                    Error::Kernel(e) => e,
                    _ => KernelCallError::NonCanonicalSuccess,
                })?;
            }
        }
        closed.map_err(|e| match e {
            Error::Kernel(e) => e,
            _ => KernelCallError::NonCanonicalSuccess,
        })?;
    }
    match result {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::Cancelled
            | KernelStatus::DeadlineExceeded
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use shared::kernel_abi::{HandleType, ReceivedIssuerKind, ReceivedSubjectKind};
    use std::{cell::Cell, collections::BTreeMap, vec::Vec};
    #[test]
    fn admission_requires_created_membership_exact_live_facts_and_consumes_once() {
        // Canonical original Identity owner/Head recovery with authenticated synthetic session
        // inputs. This test does not claim Kernel Resolve/Mint or cross-kernel Guest evidence.
        let origin = ReceivedCallerIdentity {
            process_slot: 10,
            process_generation: 2,
            subject_kind: ReceivedSubjectKind::System,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 1,
            subject_primary: 7,
            subject_role: 5,
            workspace_id: 1,
            package_instance_id: 5,
            issuer_revision: 7,
        };
        let normal = (20, 3);
        let store = [9; 32];
        let mut history = RecoveredHistory::new();
        history
            .recover(store, Ok::<_, ()>(None), 64, |_, _| unreachable!())
            .unwrap();
        let input = service::FirstCreationInput {
            origin,
            login_name: "member",
            display_name: None,
        };
        let prepared = history
            .prepare_first([8; 32], &input, normal, credential::INITIAL_OWNER_RIGHTS)
            .unwrap();
        let event = shared::raw_store::raw_store_object_id(&prepared.journal);
        let mut objects = BTreeMap::<[u8; 32], Vec<u8>>::new();
        for bytes in [
            &prepared.journal[..],
            &prepared.user[..prepared.user_len],
            &prepared.membership[..],
        ] {
            objects.insert(
                shared::raw_store::raw_store_object_id(bytes),
                bytes.to_vec(),
            );
        }
        history.retain_creation(prepared).unwrap();
        let mut slot = AdmissionState::new();
        let issued = Cell::new(0);
        let revoked = Cell::new(0);
        let mut session = credential::SessionClaims {
            user_id: history.summary().unwrap().latest.unwrap().reserved_user_id,
            credential_id: 11,
            credential_generation: 7,
            normal_workspace: normal.0,
            normal_generation: normal.1,
            clock_epoch: 1,
            issued_at_ticks: 900,
            expires_ticks: 1_800_900,
            seat_process_slot: origin.process_slot,
            seat_process_generation: origin.process_generation,
        };
        let clock = || {
            BootMonotonicInstant::from_call_success(KernelCallSuccess {
                words: [1000, 1, 1000],
            })
            .unwrap()
        };
        assert_eq!(
            slot.evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [12; 32],
                origin,
                1,
                session,
                normal,
                clock(),
                &mut |_, _| panic!("Prepared membership is not admission"),
                &mut |_| unreachable!()
            ),
            Err(Error::Rejected)
        );
        let created = history
            .commit_first(
                event,
                session.credential_id,
                session.credential_generation,
                normal,
                credential::INITIAL_OWNER_RIGHTS,
            )
            .unwrap();
        let head = shared::raw_store::raw_store_object_id(&created.journal);
        for bytes in [
            &created.journal[..],
            &created.user[..created.user_len],
            &created.membership[..],
        ] {
            objects.insert(
                shared::raw_store::raw_store_object_id(bytes),
                bytes.to_vec(),
            );
        }
        // Recover the original committed Head; an arbitrary out-of-chain membership is absent.
        history
            .recover(store, Ok::<_, ()>(Some(head)), 64, |id, out| {
                let bytes = objects.get(&id).unwrap();
                out[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            })
            .unwrap();
        let mut wrong = session;
        wrong.credential_generation += 1;
        assert_eq!(
            slot.evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [12; 32],
                origin,
                1,
                wrong,
                normal,
                clock(),
                &mut |_, _| panic!("different current credential"),
                &mut |_| unreachable!()
            ),
            Err(Error::Rejected)
        );
        let reference = slot
            .evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [12; 32],
                origin,
                1,
                session,
                normal,
                clock(),
                &mut |key, claims| {
                    issued.set(issued.get() + 1);
                    assert_eq!(key, 1);
                    assert_eq!(claims.membership_epoch, 1);
                    assert_eq!(claims.identity_revision, 1);
                    assert_eq!(claims.expires_ticks, session.expires_ticks);
                    assert!(
                        claims.expires_ticks > 1_000_000,
                        "new business authority is not capped by the Eval RPC"
                    );
                    assert_eq!(wire::Claims::from_words(claims.words()), Some(claims));
                    Ok(RawHandle::new(70, 1, HandleType::ServiceReference).unwrap())
                },
                &mut |_| unreachable!(),
            )
            .unwrap();
        let claims = slot.active.as_ref().unwrap().claims;
        assert_eq!(
            slot.evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [12; 32],
                origin,
                1,
                session,
                normal,
                clock(),
                &mut |_, _| panic!("live replay does not remint"),
                &mut |_| unreachable!()
            ),
            Ok(reference)
        );
        let mut wrong_origin = origin;
        wrong_origin.subject_role += 1;
        assert_eq!(
            slot.consume(
                &history,
                [12; 32],
                wrong_origin,
                1,
                claims,
                normal,
                clock(),
                &mut |_| panic!("full origin mismatch")
            ),
            Err(Error::Rejected)
        );
        assert_eq!(
            slot.consume(
                &history,
                [12; 32],
                origin,
                1,
                claims,
                (normal.0, normal.1 + 1),
                clock(),
                &mut |_| panic!("generation mismatch")
            ),
            Err(Error::Rejected)
        );
        assert_eq!(
            slot.consume(
                &history,
                [12; 32],
                origin,
                1,
                claims,
                normal,
                clock(),
                &mut |actual| {
                    assert_eq!(actual, reference);
                    revoked.set(revoked.get() + 1);
                    Ok(())
                }
            ),
            Ok(1)
        );
        assert_eq!(
            slot.consume(
                &history,
                [12; 32],
                origin,
                1,
                claims,
                normal,
                clock(),
                &mut |_| panic!("one-shot replay")
            ),
            Err(Error::Rejected)
        );
        assert_eq!(
            slot.evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [12; 32],
                origin,
                1,
                session,
                normal,
                clock(),
                &mut |_, _| panic!("consumed operation"),
                &mut |_| unreachable!()
            ),
            Err(Error::Rejected)
        );
        assert_eq!(
            AdmissionState::new().consume(
                &history,
                [12; 32],
                origin,
                1,
                claims,
                normal,
                clock(),
                &mut |_| panic!("restart cannot restore a session/admission")
            ),
            Err(Error::Rejected)
        );
        session.issued_at_ticks = 0;
        assert_eq!(
            slot.evaluate(
                &history,
                AbsoluteDeadline::new(1_000_000, 1),
                [13; 32],
                origin,
                1,
                session,
                normal,
                BootMonotonicInstant::from_call_success(KernelCallSuccess {
                    words: [300_001, 1, 1000]
                })
                .unwrap(),
                &mut |_, _| panic!("expired300-second freshness"),
                &mut |_| unreachable!()
            ),
            Err(Error::Rejected)
        );
        assert_eq!(issued.get(), 1);
        assert_eq!(revoked.get(), 1);
        let mut bytes = [0; 16384];
        let length = shared::service_bindings::encode_identity_interface(&mut bytes).unwrap();
        let contract =
            shared::interface_contract::InterfaceContract::parse(&bytes[..length]).unwrap();
        assert_eq!(contract.operation_count(), 8);
        std::println!("Identity8 operation contract bytes={length}");
        for rule in shared::system_boot::IDENTITY_INVOCATION_RULES {
            let operation = (0..contract.operation_count())
                .filter_map(|i| contract.operation(i))
                .find(|o| o.operation == rule.operation)
                .unwrap();
            assert!(operation.allows_request_policy(&rule));
        }
    }
}
