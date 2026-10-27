//! One fixed dummy material fact in Credential's original journal. No account, session, second
//! Head or material-export service is introduced. CryptoReady is established only by real Random.
#[cfg(feature = "c4-memory-import")]
use crate::credential_runtime::KdfError;
use crate::{
    boot_invocation::RawCallError,
    credential_activation::{self, Error as TransactionError},
    credential_attempt,
    credential_recovery::{RecordBytes, RecoveredHistory},
};
use shared::{
    credential_enrollment as journal, credential_record as profile,
    kernel_abi::RawHandle,
    raw_store_service::{RawStoreEndpointRequest as RawRequest, RawStoreServiceReply},
};
use zeroize::Zeroize;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Transaction(TransactionError),
    Attempt(credential_attempt::Error),
    History(journal::Error),
    #[cfg(feature = "c4-memory-import")]
    Kdf(KdfError),
    Binding,
    Busy,
    CapacityExceeded,
}

/// Initialize only if the same complete recovered Head has no material. Generation is synchronous
/// and happens after collision/capacity preflight; only a committed fact can become authoritative.
/// # Safety
/// Same classified owner/real Raw transport contract as credential_activation::publish. The
/// generator must use actual CryptoReady RandomFill for an ephemeral input and independent salt,
/// then the exact approved Argon2 profile. It must erase ephemeral input/workspace on every path.
/// Unknown MM/Raw effects require retaining the original client and D90/recovery, never regeneration
/// from an unverified Head. This trusted owner seam is not a client material-import operation.
pub(crate) unsafe fn initialize_with(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    generate: &mut impl FnMut(
        &mut [u8; profile::SALT_BYTES],
        &mut [u8; profile::VERIFIER_BYTES],
    ) -> Result<(), Error>,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<(), Error> {
    let mut record = RecordBytes::EMPTY;
    let mut salt = [0; profile::SALT_BYTES];
    let mut verifier = [0; profile::VERIFIER_BYTES];
    let result = (|| {
        if operation == [0; 32] {
            return Err(Error::Binding);
        }
        let store = history
            .store_id()
            .ok_or(Error::History(journal::Error::Head))?;
        let existing = history.dummy_record().map_err(Error::History)?;
        let same_init = if let Some(saved) = existing {
            journal::JournalRecord::parse(&saved.journal)
                .map_err(Error::History)?
                .dummy()
                .is_some_and(|d| d.operation == operation)
        } else {
            false
        };
        if !same_init && history.has_operation(operation).map_err(Error::History)? {
            return Err(Error::Binding);
        }
        if existing.is_some() {
            return Ok(());
        }
        let summary = history
            .summary()
            .ok_or(Error::History(journal::Error::Head))?;
        if summary.pending.is_some()
            || summary
                .latest
                .is_some_and(|h| h.phase == journal::Phase::Prepared)
        {
            return Err(Error::Busy);
        }
        if history.enrollment_remaining() == 0 {
            return Err(Error::CapacityExceeded);
        }
        generate(&mut salt, &mut verifier)?;
        journal::encode_dummy(
            &journal::DummyInput {
                sequence: summary
                    .sequence
                    .checked_add(1)
                    .ok_or(Error::CapacityExceeded)?,
                previous: history
                    .enrollment_head()
                    .map_err(Error::History)?
                    .unwrap_or([0; 32]),
                store_id: store,
                operation,
                salt: &salt,
                verifier: &verifier,
            },
            &mut record.journal,
        )
        .map_err(Error::History)?;
        unsafe {
            credential_activation::publish(
                history,
                &record,
                store,
                raw_buffer,
                raw_page,
                identity_buffer,
                raw_call,
            )
        }
        .map_err(Error::Transaction)
    })();
    record.clear();
    salt.zeroize();
    verifier.zeroize();
    if matches!(result, Err(Error::Transaction(_) | Error::History(_))) {
        history.invalidate();
    }
    result
}

/// Generate from actual CryptoReady Entropy and persist once through the original Raw client.
/// # Safety
/// The sole original MM client is already bound to this authenticated invocation/deadline; it
/// remains retained on errors. profile3 approves Random's one-page SystemSecret output. Handles,
/// Secret Raw owner and Ordinary Identity descriptor page are the original checked Entry mappings.
/// All local arrays/calling stack are wired SystemSecret. Input randomness is internal raw Argon2
/// password bytes, not an externally accepted UTF-8 password or persistent plaintext.
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
pub unsafe fn ensure_dummy(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    memory: &mut runtime_native::memory::AnonymousMemory,
    handles: [RawHandle; 7],
    buffers: [RawHandle; 2],
    raw_page: *mut u8,
    identity_page: *mut u8,
    end: shared::kernel_abi::AbsoluteDeadline,
) -> Result<(), Error> {
    if memory.outer_deadline() != Some(end) {
        return Err(Error::Binding);
    }
    unsafe {
        initialize_with(
            history,
            operation,
            buffers[0],
            raw_page,
            buffers[1],
            &mut |salt, verifier| {
                let mut ephemeral = [0; profile::SALT_BYTES];
                let result = (|| {
                    // Two independent full Cryptographic RandomFill outputs. No salt, input or tag
                    // is synthesized from the clock, user identity, operation or a fixed value.
                    crate::credential_runtime::generate_salt(
                        memory,
                        handles,
                        shared::kernel_abi::BulkBufferProfileKey::new(3).unwrap(),
                        identity_page,
                        &mut ephemeral,
                    )
                    .map_err(Error::Kdf)?;
                    crate::credential_runtime::generate_salt(
                        memory,
                        handles,
                        shared::kernel_abi::BulkBufferProfileKey::new(3).unwrap(),
                        identity_page,
                        salt,
                    )
                    .map_err(Error::Kdf)?;
                    crate::credential_runtime::derive_verifier(
                        memory,
                        identity_page,
                        &mut ephemeral,
                        salt,
                        verifier,
                    )
                    .map_err(Error::Kdf)
                })();
                ephemeral.zeroize();
                result
            },
            &mut |request| credential_attempt::raw_native(&handles, request, identity_page, end),
        )
    }
}

/// Actual same-profile NoAccount path over persisted material. Admission first durably charges the
/// original origin; exactly one real Argon2 derivation and constant-time comparison then settles
/// Failure even if a candidate happens to equal the dummy tag. This never returns VerifySuccess.
/// # Safety
/// Same Entry/Secret/MM/Raw contracts as ensure_dummy and begin_attempt. `request` is the real
/// authenticated invocation and must explicitly be NoAccount. Caller must have initialized the
/// fixed dummy under a distinct original operation before enabling Verify; Clock frequency is a
/// verified current observation. Password is a local wired Secret copy, not a revocable window.
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
pub unsafe fn run_no_account(
    history: &mut RecoveredHistory,
    request: credential_attempt::Request,
    clock: credential_attempt::Clock,
    memory: &mut runtime_native::memory::AnonymousMemory,
    password: &mut [u8],
    handles: [RawHandle; 7],
    buffers: [RawHandle; 2],
    raw_page: *mut u8,
    identity_page: *mut u8,
    end: shared::kernel_abi::AbsoluteDeadline,
) -> Result<credential_attempt::Begin, Error> {
    let mut derived = [0; profile::VERIFIER_BYTES];
    let result = (|| {
        if request.candidate != credential_attempt::Candidate::NoAccount
            || memory.outer_deadline() != Some(end)
            || password.len() > profile::MAX_PASSWORD_BYTES
            || core::str::from_utf8(password).is_err()
        {
            return Err(Error::Binding);
        }
        let begin = unsafe {
            credential_attempt::begin_attempt(
                history,
                request,
                clock,
                handles,
                buffers,
                raw_page,
                identity_page,
                end,
            )
        }
        .map_err(Error::Attempt)?;
        match begin {
            credential_attempt::Begin::Run => {}
            credential_attempt::Begin::Settled(credential_attempt::Settlement::Success) => {
                return Err(Error::Binding)
            }
            other => return Ok(other),
        }
        {
            let saved = history
                .dummy_record()
                .map_err(Error::History)?
                .ok_or(Error::Binding)?;
            let parsed = journal::JournalRecord::parse(&saved.journal).map_err(Error::History)?;
            let dummy = parsed.dummy().ok_or(Error::Binding)?;
            // Only wired owner bytes are borrowed across the MM traps. No revocable page view
            // is retained, and this borrow ends before the journal settlement mutates history.
            unsafe {
                crate::credential_runtime::derive_verifier(
                    memory,
                    identity_page,
                    password,
                    dummy.salt,
                    &mut derived,
                )
            }
            .map_err(Error::Kdf)?;
            core::hint::black_box(dummy.matches_verifier(&derived));
        }
        unsafe {
            credential_attempt::settle_attempt(
                history,
                request.operation,
                request.origin,
                credential_attempt::Settlement::Failure,
                handles,
                buffers,
                raw_page,
                identity_page,
                end,
            )
        }
        .map_err(Error::Attempt)?;
        Ok(credential_attempt::Begin::Settled(
            credential_attempt::Settlement::Failure,
        ))
    })();
    password.zeroize();
    derived.zeroize();
    // A KDF/MM failure leaves the already durable debit unknown to this live computation.
    // D90/recovery settles it as failure; no new MM client or uncharged retry is allowed.
    if matches!(result, Err(Error::Kdf(_) | Error::History(_))) {
        history.invalidate();
    }
    result
}
