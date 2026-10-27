//! Live password verification through the narrow Identity resolver and original Credential Head.
//! A durable Success replay is never a new authentication or a reason to mint another session.
use crate::{
    boot_invocation::RawCallError,
    credential_attempt::{self as attempt, Begin, Candidate, Clock, Settlement},
    credential_dummy,
    credential_recovery::RecoveredHistory,
    credential_runtime::{KdfError, ReadError},
};
use shared::{
    credential_enrollment as journal, credential_record as record, credential_service as service,
    identity_service as identity,
    kernel_abi::{AbsoluteDeadline, RawHandle, ReceivedCallerIdentity},
    raw_store_service::{RawStoreEndpointRequest as RawRequest, RawStoreServiceReply},
};
use zeroize::Zeroize;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Attempt(attempt::Error),
    Dummy(credential_dummy::Error),
    Identity(ReadError),
    Kdf(KdfError),
    Kernel(runtime_native::trap::KernelCallError),
    History(journal::Error),
    Binding,
    Issuer(shared::kernel_abi::KernelStatus),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Rejected,
    Unavailable,
    ResourceExhausted,
    Issued(RawHandle),
}

/// Owner-reserved stable operation metadata, not secret material or a bearer authority.
pub fn dummy_initialization_operation(store: [u8; 32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Credential Dummy Initialization Operation v1\0");
    hash.update(&store);
    *hash.finalize().as_bytes()
}
fn candidate(
    history: &RecoveredHistory,
    store: [u8; 32],
    buffer: RawHandle,
    login: &str,
    bytes: &[u8],
) -> Result<(Candidate, u64, [u8; 32]), Error> {
    let request = identity::AuthenticationRequest {
        buffer_offset: 0,
        login_bytes: login.len() as u64,
        buffer,
    };
    let source = request
        .parse_observation(store, login, bytes)
        .map_err(|e| Error::Identity(ReadError::IdentityProtocol(e)))?;
    let entry = source.entry.ok_or(Error::Binding)?;
    let fact = entry.record().input();
    let Some(saved) = history
        .latest_credential(fact.credential_id)
        .map_err(Error::History)?
    else {
        return Err(Error::Binding);
    };
    let credential = record::CredentialRecord::parse(&saved.credential)
        .map_err(|_| Error::History(journal::Error::Record))?;
    credential
        .check_identity_creation(entry.record(), entry.user().as_bytes())
        .map_err(|_| Error::Binding)?;
    if credential.input().identity_store != store
        || credential.input().credential_generation != fact.credential_generation
        || credential.input().user_id != entry.user().input().user_id
    {
        return Err(Error::Binding);
    }
    Ok((
        Candidate::Credential {
            credential_id: fact.credential_id,
            generation: fact.credential_generation,
        },
        entry.user().input().user_id,
        entry.record().raw_object_id(),
    ))
}
fn attempt_error(error: attempt::Error) -> Result<Outcome, Error> {
    match error {
        attempt::Error::CapacityExceeded => Ok(Outcome::ResourceExhausted),
        attempt::Error::Binding => Ok(Outcome::Rejected),
        attempt::Error::Busy | attempt::Error::DummyUnavailable => Ok(Outcome::Unavailable),
        error => Err(Error::Attempt(error)),
    }
}

/// Real owner flow, with synchronous authenticated Native seams. Issuer is called only for a
/// comparison performed in this live invocation, after durable Success and current source checks.
/// # Safety
/// All secret arguments/control stack/history are wired local Secret owners, never source-page
/// slices. Raw is the original domain3 client; resolver authenticates the immutable Credential edge
/// and returns actual current public bytes, not caller-selected UserId. KDF is the exact real fixed
/// profile and scrubs password/workspace. Clock/normal are protected current kernel observations.
/// Issuer must mint the actual typed reference and bind one current session slot/full origin; no
/// callback or persisted replay is independent proof of a live password or issuer object.
pub(crate) unsafe fn verify_with(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    login: &str,
    password: &mut [u8],
    normal: (u64, u32),
    end: AbsoluteDeadline,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    resolve: &mut impl FnMut(&str, &mut [u8]) -> Result<Option<usize>, Error>,
    current_clock: &mut impl FnMut() -> Result<Clock, Error>,
    current_normal: &mut impl FnMut() -> Result<(u64, u32), Error>,
    ensure_dummy: &mut impl FnMut(&mut RecoveredHistory) -> Result<(), Error>,
    derive: &mut impl FnMut(
        &mut [u8],
        &[u8; record::SALT_BYTES],
        &mut [u8; record::VERIFIER_BYTES],
    ) -> Result<(), Error>,
    raw: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
    issue: &mut impl FnMut(service::SessionClaims, ReceivedCallerIdentity) -> Result<RawHandle, Error>,
) -> Result<Outcome, Error> {
    let mut tag = [0; record::VERIFIER_BYTES];
    let result = (|| {
        let store = history
            .store_id()
            .ok_or(Error::History(journal::Error::Head))?;
        if operation == [0; 32]
            || login.is_empty()
            || login.len() > shared::identity_user_record::MAX_LOGIN_NAME_BYTES
            || password.len() > record::MAX_PASSWORD_BYTES
            || core::str::from_utf8(password).is_err()
        {
            return Err(Error::Binding);
        }
        let mut observation = [0; identity::MAX_OBSERVATION_BYTES];
        let selected = match resolve(login, &mut observation)? {
            Some(length) => candidate(
                history,
                store,
                identity_buffer,
                login,
                observation.get(..length).ok_or(Error::Binding)?,
            )?,
            None => (Candidate::NoAccount, 0, [0; 32]),
        };
        if selected.0 == Candidate::NoAccount {
            match ensure_dummy(history) {
                Ok(()) => {}
                Err(Error::Dummy(credential_dummy::Error::Kdf(KdfError::Entropy(_)))) => {
                    return Ok(Outcome::Unavailable)
                }
                Err(Error::Dummy(credential_dummy::Error::CapacityExceeded)) => {
                    return Ok(Outcome::ResourceExhausted)
                }
                Err(error) => return Err(error),
            }
        }
        // Initialization may have executed its own KDF; time comes from the current protected
        // clock immediately before charging the actual login attempt.
        let started = current_clock()?;
        if started.epoch != end.clock_epoch
            || started.ticks > end.ticks
            || started.ticks_per_second == 0
        {
            return Ok(Outcome::Rejected);
        }
        let request = attempt::Request {
            operation,
            origin,
            candidate: selected.0,
        };
        let begun = match unsafe {
            attempt::begin_with(
                history,
                request,
                started,
                raw_buffer,
                raw_page,
                identity_buffer,
                raw,
            )
        } {
            Ok(value) => value,
            Err(error) => return attempt_error(error),
        };
        if begun != Begin::Run {
            return Ok(Outcome::Rejected);
        }
        let matched = match selected.0 {
            Candidate::NoAccount => {
                let saved = history
                    .dummy_record()
                    .map_err(Error::History)?
                    .ok_or(Error::Binding)?;
                let parsed =
                    journal::JournalRecord::parse(&saved.journal).map_err(Error::History)?;
                let dummy = parsed.dummy().ok_or(Error::Binding)?;
                derive(password, dummy.salt, &mut tag)?;
                core::hint::black_box(dummy.matches_verifier(&tag));
                false
            }
            Candidate::Credential { credential_id, .. } => {
                let saved = history
                    .latest_credential(credential_id)
                    .map_err(Error::History)?
                    .ok_or(Error::Binding)?;
                let credential = record::CredentialRecord::parse(&saved.credential)
                    .map_err(|_| Error::History(journal::Error::Record))?;
                derive(password, credential.input().salt, &mut tag)?;
                credential.matches_verifier(&tag)
            }
        };
        tag.zeroize();
        let settlement = if matched {
            Settlement::Success
        } else {
            Settlement::Failure
        };
        match unsafe {
            attempt::settle_with(
                history,
                operation,
                origin,
                settlement,
                raw_buffer,
                raw_page,
                identity_buffer,
                raw,
            )
        } {
            Ok(_) => {}
            Err(error) => return attempt_error(error),
        }
        if !matched {
            return Ok(Outcome::Rejected);
        }
        // A newly observed same-name user is not interchangeable with the exact Created fact.
        let Some(length) = resolve(login, &mut observation)? else {
            return Ok(Outcome::Rejected);
        };
        let current = candidate(
            history,
            store,
            identity_buffer,
            login,
            observation.get(..length).ok_or(Error::Binding)?,
        )?;
        if current != selected || current_normal()? != normal {
            return Ok(Outcome::Rejected);
        }
        let issued = current_clock()?;
        if issued.epoch != started.epoch
            || issued.ticks_per_second != started.ticks_per_second
            || issued.ticks < started.ticks
            || issued.ticks > end.ticks
        {
            return Ok(Outcome::Rejected);
        }
        let expires = issued
            .ticks
            .checked_add(
                issued
                    .ticks_per_second
                    .checked_mul(u64::from(record::SESSION_LIFETIME_SECONDS))
                    .ok_or(Error::Binding)?,
            )
            .ok_or(Error::Binding)?;
        let Candidate::Credential {
            credential_id,
            generation,
        } = selected.0
        else {
            return Err(Error::Binding);
        };
        let claims = service::SessionClaims {
            user_id: selected.1,
            credential_id,
            credential_generation: generation,
            normal_workspace: normal.0,
            normal_generation: normal.1,
            clock_epoch: issued.epoch,
            issued_at_ticks: issued.ticks,
            expires_ticks: expires,
            seat_process_slot: origin.process_slot,
            seat_process_generation: origin.process_generation,
        };
        let handle = issue(claims, origin)?;
        Ok(Outcome::Issued(handle))
    })();
    password.zeroize();
    tag.zeroize();
    if matches!(result, Err(Error::Kdf(_) | Error::History(_))) {
        history.invalidate();
    }
    result
}

/// The actual Native resolver/Clock/NORMAL/MM/Raw flow. The issuer callback is supplied by the
/// same original Credential runtime owner; production must use actual ServiceReference mint.
/// # Safety
/// Same contract as verify_with; memory is the existing client bound to the original Reply/end,
/// owner pages/handles match Entry, login/password are disjoint wired local copies.
#[cfg(target_os = "scriptos")]
pub unsafe fn verify_login(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    login: &str,
    password: &mut [u8],
    normal: (u64, u32),
    end: AbsoluteDeadline,
    memory: &mut runtime_native::memory::AnonymousMemory,
    handles: [RawHandle; 7],
    buffers: [RawHandle; 2],
    raw_page: *mut u8,
    identity_page: *mut u8,
    issue: &mut impl FnMut(service::SessionClaims, ReceivedCallerIdentity) -> Result<RawHandle, Error>,
) -> Result<Outcome, Error> {
    use runtime_native::trap::{self, BootMonotonicInstant, KernelCallError, TrapCall};
    if memory.outer_deadline() != Some(end) {
        password.zeroize();
        return Err(Error::Binding);
    }
    let store = match history_store_for_native(history) {
        Ok(store) => store,
        Err(error) => {
            password.zeroize();
            return Err(error);
        }
    };
    let memory = core::cell::RefCell::new(memory);
    unsafe {
        verify_with(
            history,
            operation,
            origin,
            login,
            password,
            normal,
            end,
            buffers[0],
            raw_page,
            buffers[1],
            &mut |login, output| {
                crate::credential_runtime::resolve_authentication(
                    &handles,
                    buffers[1],
                    identity_page,
                    end,
                    store,
                    login,
                    output,
                )
                .map_err(Error::Identity)
            },
            &mut || {
                let call = TrapCall::clock_now(handles[2])
                    .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?;
                let now = trap::invoke(call)
                    .and_then(BootMonotonicInstant::from_call_success)
                    .map_err(Error::Kernel)?;
                Ok(Clock {
                    epoch: now.clock_epoch(),
                    ticks: now.ticks(),
                    ticks_per_second: now.frequency(),
                })
            },
            &mut || {
                let call = TrapCall::process_observe_normal_workspace(handles[0], end)
                    .map_err(|e| Error::Kernel(KernelCallError::Kernel(e)))?;
                let normal = trap::invoke(call)
                    .and_then(trap::process_normal_workspace_from_call_success)
                    .map_err(Error::Kernel)?;
                Ok((normal.workspace_id(), normal.workspace_generation()))
            },
            &mut |history| {
                let operation = dummy_initialization_operation(history_store_for_native(history)?);
                credential_dummy::ensure_dummy(
                    history,
                    operation,
                    &mut **memory.borrow_mut(),
                    handles,
                    buffers,
                    raw_page,
                    identity_page,
                    end,
                )
                .map_err(Error::Dummy)
            },
            &mut |password, salt, tag| {
                crate::credential_runtime::derive_verifier(
                    &mut **memory.borrow_mut(),
                    identity_page,
                    password,
                    salt,
                    tag,
                )
                .map_err(Error::Kdf)
            },
            &mut |request| attempt::raw_native(&handles, request, identity_page, end),
            issue,
        )
    }
}
#[cfg(target_os = "scriptos")]
fn history_store_for_native(history: &RecoveredHistory) -> Result<[u8; 32], Error> {
    history
        .store_id()
        .ok_or(Error::History(journal::Error::Head))
}

/// M1 has one local seat session. The actual issuer Endpoint/object generation and process
/// HandleTable make this boot-local; persistent comparison success cannot restore this slot.
#[cfg(target_os = "scriptos")]
pub struct SessionSlot {
    last_key: u64,
    active: Option<LiveSession>,
}
#[cfg(target_os = "scriptos")]
struct LiveSession {
    reference: RawHandle,
    // Exact kernel origin is retained, never replaced by UserId or the public seat scalar.
    _origin: ReceivedCallerIdentity,
    _claims: service::SessionClaims,
}
#[cfg(target_os = "scriptos")]
impl SessionSlot {
    pub const fn new() -> Self {
        Self {
            last_key: 0,
            active: None,
        }
    }
    /// Issuer invalidation does not rely on the old client's possibly expired/revoked grant.
    /// Keep the slot until both trap results are canonical; an unknown outcome enters D90.
    pub fn revoke(&mut self) -> Result<(), runtime_native::trap::KernelCallError> {
        use runtime_native::trap::{self, KernelCallError, TrapCall};
        if let Some(session) = &self.active {
            unsafe {
                trap::invoke(
                    TrapCall::revoke_service_reference(session.reference)
                        .map_err(KernelCallError::Kernel)?,
                )
            }?
            .expect_empty()?;
            unsafe {
                trap::invoke(
                    TrapCall::close_service_reference(session.reference)
                        .map_err(KernelCallError::Kernel)?,
                )
            }?
            .expect_empty()?;
            self.active = None;
        }
        Ok(())
    }
    /// Mint under the real provider Endpoint7 authority after live verification. Public
    /// descriptors use only the existing Ordinary Identity staging page, never Secret Snapshot.
    /// # Safety
    /// Owner handles/page/deadline have the same exclusive custody as credential_runtime::snapshot.
    pub unsafe fn mint(
        &mut self,
        provider: RawHandle,
        handles: &[RawHandle; 7],
        page: *mut u8,
        end: AbsoluteDeadline,
        claims: service::SessionClaims,
        origin: ReceivedCallerIdentity,
    ) -> Result<RawHandle, Error> {
        use runtime_native::trap::{self, KernelCallError, TrapCall};
        use shared::kernel_abi::{KernelStatus, ServiceReferenceMint};
        if service::SessionClaims::from_words(claims.to_words()) != Some(claims)
            || claims.seat_process_slot != origin.process_slot
            || claims.seat_process_generation != origin.process_generation
            || claims.clock_epoch != end.clock_epoch
        {
            return Err(Error::Binding);
        }
        let next = self
            .last_key
            .checked_add(1)
            .ok_or(Error::Kernel(KernelCallError::Kernel(
                KernelStatus::ResourceExhausted,
            )))?;
        self.revoke().map_err(Error::Kernel)?;
        // Burn the local key even if mint's outcome is unknown. Never reuse an issuer generation.
        self.last_key = next;
        let bytes = ServiceReferenceMint {
            local_key: next,
            interface_id: service::SESSION_INTERFACE_ID,
            rights: service::SESSION_READ_USE,
            operation_budget_ceiling: 1,
            delegation_depth: 1,
            facts: claims.to_words(),
        }
        .encode()
        .ok_or(Error::Binding)?;
        let mut execute = |call| unsafe { trap::invoke(call) };
        let snapshot = unsafe {
            crate::credential_runtime::snapshot(handles, &bytes, page, end, &mut execute)
        }
        .map_err(Error::Kernel)?;
        // Kernel checks expires against the actual provider grant. Never extend/clamp authority.
        let minted = TrapCall::endpoint_mint_service_reference(
            provider,
            snapshot.handle(),
            AbsoluteDeadline::new(claims.expires_ticks, claims.clock_epoch),
        )
        .map_err(KernelCallError::Kernel)
        .and_then(&mut execute)
        .and_then(trap::service_reference_from_call_success);
        let closed = crate::credential_runtime::close_snapshot(snapshot, &mut execute);
        if let Ok(reference) = minted {
            self.active = Some(LiveSession {
                reference,
                _origin: origin,
                _claims: claims,
            });
        }
        if let Err(error) = closed {
            // A known minted reference is still issuer-owned and must be invalidated on failure.
            self.revoke().map_err(Error::Kernel)?;
            return Err(Error::Kernel(error));
        }
        minted.map_err(|error| match error {
            KernelCallError::Kernel(
                status @ (KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch
                | KernelStatus::OperationDenied
                | KernelStatus::ResourceExhausted
                | KernelStatus::HandleTableFull),
            ) => Error::Issuer(status),
            error => Error::Kernel(error),
        })
    }
    /// Delegate the actual retained reference on this one Reply. Any noncanonical/failed delivery
    /// invalidates it, including a reply outcome that became unknown after publication.
    /// # Safety
    /// Same exclusive Ordinary page custody as mint; reply/end are the original accepted call.
    pub unsafe fn reply(
        &mut self,
        handles: &[RawHandle; 7],
        page: *mut u8,
        end: AbsoluteDeadline,
        reply: RawHandle,
        reference: RawHandle,
    ) -> Result<(), runtime_native::trap::KernelCallError> {
        use runtime_native::trap::{self, KernelCallError, KernelCallSuccess, TrapCall};
        if !self
            .active
            .as_ref()
            .is_some_and(|s| s.reference == reference)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let bytes = shared::kernel_abi::encode_exact_delegate_descriptor(reference)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        let mut execute = |call| unsafe { trap::invoke(call) };
        let snapshot = match unsafe {
            crate::credential_runtime::snapshot(handles, &bytes, page, end, &mut execute)
        } {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.revoke()?;
                return Err(error);
            }
        };
        let result = TrapCall::reply_commit(
            reply,
            service::Status::Success as u32,
            [0; 2],
            snapshot.handle(),
            1,
        )
        .map_err(KernelCallError::Kernel)
        .and_then(&mut execute)
        .and_then(KernelCallSuccess::expect_empty);
        let closed = crate::credential_runtime::close_snapshot(snapshot, &mut execute);
        if result.is_err() || closed.is_err() {
            self.revoke()?;
        }
        // A close failure is never reclassified as a benign Reply timeout. The caller treats
        // every error from this helper as D90; only canonical Reply terminal errors are absorbed.
        closed?;
        match result {
            Err(KernelCallError::Kernel(
                shared::kernel_abi::KernelStatus::DeadlineExceeded
                | shared::kernel_abi::KernelStatus::Cancelled
                | shared::kernel_abi::KernelStatus::StaleHandle
                | shared::kernel_abi::KernelStatus::AlreadyCompleted,
            )) => Ok(()),
            result => result,
        }
    }
}
