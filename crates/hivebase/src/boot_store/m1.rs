//! M1 protected A/B control authority, sharing the original boot-store I/O owner.
//!
//! This is an authority-only projection over the admitted M1 machine policy. It does not create
//! another device owner, arbitrary write path, source lease, or LastGood promotion path.

use super::{
    AdmittedBootMachinePolicy, AuthorizedBootSourceAllocation, BootControlCommitPhase,
    BootStoreError, PolicyBoundBootStoreIo,
};
use shared::{
    m1_boot_control::{
        select_for_policy, M1BootControlPage, M1BootControlSelectionError, M1BootControlState,
        M1InFlightSource, M1InFlightState, M1SourceIdentity, M1_BOOT_CONTROL_RECORD_BYTES,
    },
    m1_boot_slot::{
        authenticate_m1_boot_slot_header, verify_m1_boot_slot_payload, M1BootSlotHeader,
    },
    m1_boot_source::M1BootSourceView,
};

const M1_BOOT_CONTROL_COMMIT_DIGEST_DOMAIN: &[u8] = b"SOS.m1-boot-control-commit.v1\0";

/// Authenticated signed-header data bound to one admitted machine and next boot attempt.
/// The only constructor is `M1BootControlAuthority::authenticate_slot_header`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct M1AuthenticatedBootSlot {
    identity: M1SourceIdentity,
    header: M1BootSlotHeader,
    boot_attempt: u64,
    trust_policy_epoch: u64,
    machine_policy_digest: [u8; 32],
    resource: super::BootBlockResourceFact,
}

impl M1AuthenticatedBootSlot {
    pub(crate) const fn identity(self) -> M1SourceIdentity {
        self.identity
    }

    pub(crate) const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }
}

/// One prepared M1 inactive-page write. It exposes no source or commit authority.
#[derive(Debug)]
#[must_use = "a prepared M1 boot attempt must be durably committed or discarded"]
pub(crate) struct M1PreparedBootAttempt {
    base_page: u8,
    base_record_generation: u64,
    target_page: u8,
    next_state: M1BootControlState,
    page: [u8; M1_BOOT_CONTROL_RECORD_BYTES],
    selected: M1AuthenticatedBootSlot,
}

impl M1PreparedBootAttempt {
    pub(crate) const fn target_page(&self) -> u8 {
        self.target_page
    }

    pub(crate) const fn next_state(&self) -> M1BootControlState {
        self.next_state
    }

    pub(crate) const fn selected(&self) -> M1AuthenticatedBootSlot {
        self.selected
    }

    pub(crate) fn authorize_source_allocation(
        &self,
    ) -> Result<AuthorizedBootSourceAllocation, BootStoreError> {
        let visible_bytes = usize::try_from(self.selected.identity.source_bytes())
            .map_err(|_| BootStoreError::InvalidSourceSeal)?;
        if visible_bytes == 0
            || visible_bytes > shared::m1_boot_source::MAX_M1_BOOT_SOURCE_BYTES as usize
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        Ok(AuthorizedBootSourceAllocation { visible_bytes })
    }

    fn control_commit_digest(
        &self,
        admitted: AdmittedBootMachinePolicy<'_>,
    ) -> Result<[u8; 32], BootStoreError> {
        let policy = admitted.policy();
        if !policy.is_m1() {
            return Err(BootStoreError::InvalidPolicy);
        }
        let parsed = M1BootControlPage::parse(&self.page, policy.slot_bytes())
            .map_err(|_| BootStoreError::InvalidControlState)?;
        let expected_generation = self
            .base_record_generation
            .checked_add(1)
            .ok_or(BootStoreError::CounterOverflow)?;
        let identity = self.selected.identity;
        if self.base_page > 1
            || self.target_page != (self.base_page ^ 1)
            || parsed.state() != self.next_state
            || self.next_state.record_generation != expected_generation
            || self.selected.resource != admitted.resource()
            || self.selected.machine_policy_digest != policy.policy_digest()
            || self.selected.trust_policy_epoch != policy.machine_policy_epoch()
            || self.selected.boot_attempt != self.next_state.last_boot_attempt
            || self.next_state.machine_policy_digest != policy.policy_digest()
            || self.next_state.machine_policy_epoch != policy.machine_policy_epoch()
            || self.next_state.in_flight.is_none_or(|in_flight| {
                in_flight.boot_attempt != self.selected.boot_attempt
                    || in_flight.identity != identity
            })
            || !identity_matches_header(identity, self.selected.header)
        {
            return Err(BootStoreError::StaleTransition);
        }

        let header = self.selected.header;
        let mut hasher = blake3::Hasher::new();
        hasher.update(M1_BOOT_CONTROL_COMMIT_DIGEST_DOMAIN);
        hasher.update(&admitted.resource().resource_digest());
        hasher.update(&policy.policy_digest());
        hasher.update(&[self.base_page, self.target_page]);
        hasher.update(&self.base_record_generation.to_le_bytes());
        hasher.update(&self.next_state.record_generation.to_le_bytes());
        hasher.update(&self.selected.boot_attempt.to_le_bytes());
        hasher.update(&self.selected.trust_policy_epoch.to_le_bytes());
        hasher.update(&[identity.physical_slot()]);
        hasher.update(&identity.physical_slot_generation().to_le_bytes());
        hasher.update(&identity.generation_sequence().to_le_bytes());
        hasher.update(&identity.source_bytes().to_le_bytes());
        hasher.update(&identity.source_digest());
        hasher.update(&header.slot_bytes.to_le_bytes());
        hasher.update(&header.source_offset.to_le_bytes());
        hasher.update(&header.signing_key_id);
        hasher.update(&header.signature);
        hasher.update(&self.page);
        Ok(*hasher.finalize().as_bytes())
    }
}

/// Committed result. Only the durable control-page flush path constructs this value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct M1CommittedBootAttempt {
    state: M1BootControlState,
    selected: M1AuthenticatedBootSlot,
}

impl M1CommittedBootAttempt {
    pub(crate) const fn state(self) -> M1BootControlState {
        self.state
    }

    pub(crate) const fn selected(self) -> M1AuthenticatedBootSlot {
        self.selected
    }
}

/// M1 transaction over the original D124 write/flush journal and durability receipt.
#[derive(Debug)]
#[must_use = "an M1 control commit must reach a durability receipt or retain its owner"]
pub(crate) struct M1BootControlCommit {
    prepared: M1PreparedBootAttempt,
    phase: BootControlCommitPhase<M1CommittedBootAttempt>,
}

/// M1 recovery, header authentication and protected control-page transition authority.
pub(crate) struct M1BootControlAuthority<'keys> {
    admitted: AdmittedBootMachinePolicy<'keys>,
    active_page: u8,
    state: M1BootControlState,
    pending_commit_digest: Option<[u8; 32]>,
}

impl<'keys> M1BootControlAuthority<'keys> {
    /// Recover the newest valid page matching the same admitted M1 policy and source capacity.
    pub(crate) fn recover(
        admitted: AdmittedBootMachinePolicy<'keys>,
        first: &[u8],
        second: &[u8],
    ) -> Result<Self, BootStoreError> {
        let policy = admitted.policy();
        if !policy.is_m1() {
            return Err(BootStoreError::InvalidPolicy);
        }
        let page = select_for_policy(
            first,
            second,
            policy.slot_bytes(),
            policy.machine_policy_epoch(),
            policy.policy_digest(),
            policy.candidate_attempt_ceiling(),
        )
        .map_err(|error| match error {
            M1BootControlSelectionError::BothInvalid
            | M1BootControlSelectionError::AmbiguousGeneration => {
                BootStoreError::InvalidControlState
            }
        })?;
        let active_page = if page.bytes().as_ptr() == first.as_ptr() {
            0
        } else {
            1
        };
        Ok(Self {
            admitted,
            active_page,
            state: page.state(),
            pending_commit_digest: None,
        })
    }

    pub(crate) const fn state(&self) -> M1BootControlState {
        self.state
    }

    pub(crate) fn next_boot_attempt(&self) -> Result<u64, BootStoreError> {
        let next = self
            .state
            .last_boot_attempt
            .checked_add(1)
            .ok_or(BootStoreError::CounterOverflow)?;
        if next > u64::from(u32::MAX) {
            return Err(BootStoreError::CounterOverflow);
        }
        Ok(next)
    }

    /// Strictly authenticate one canonical signed M1 slot header for this exact machine and try.
    pub(crate) fn authenticate_slot_header(
        &self,
        physical_slot: u8,
        header_block: &[u8],
    ) -> Result<M1AuthenticatedBootSlot, BootStoreError> {
        let policy = self.admitted.policy();
        if !policy.is_m1() {
            return Err(BootStoreError::InvalidPolicy);
        }
        let range = policy
            .slot(physical_slot as usize)
            .ok_or(BootStoreError::InvalidPhysicalSlot)?;
        let slot_bytes = range
            .bytes(policy.logical_block_bytes())
            .ok_or(BootStoreError::InvalidPolicy)?;
        let boot_attempt = self.next_boot_attempt()?;
        let header =
            authenticate_m1_boot_slot_header(header_block, slot_bytes, policy.trusted_roster())
                .map_err(|_| BootStoreError::SlotAuthenticationFailed)?;
        let identity = M1SourceIdentity::new(
            physical_slot,
            header.physical_slot_generation,
            header.generation_sequence,
            header.source_bytes,
            header.source_digest,
        )
        .ok_or(BootStoreError::SlotAuthenticationFailed)?;
        let source_policy = policy
            .m1_source_policy(header.generation_sequence)
            .ok_or(BootStoreError::InvalidPolicy)?;
        if source_policy.protected_slot_bytes != slot_bytes {
            return Err(BootStoreError::SlotIdentityMismatch);
        }
        Ok(M1AuthenticatedBootSlot {
            identity,
            header,
            boot_attempt,
            trust_policy_epoch: policy.machine_policy_epoch(),
            machine_policy_digest: policy.policy_digest(),
            resource: self.admitted.resource(),
        })
    }

    /// Select Candidate within its existing attempt ceiling, otherwise LastGood, then encode
    /// the exact next M1 state. Repeated payload identity across physical slots is rejected.
    pub(crate) fn prepare_boot_attempt(
        &self,
        authenticated: [Option<M1AuthenticatedBootSlot>; 2],
    ) -> Result<M1PreparedBootAttempt, BootStoreError> {
        let policy = self.admitted.policy();
        if !policy.is_m1() {
            return Err(BootStoreError::InvalidPolicy);
        }
        let boot_attempt = self.next_boot_attempt()?;
        for (index, slot) in authenticated.iter().copied().enumerate() {
            if let Some(slot) = slot {
                if slot.identity.physical_slot() != index as u8
                    || slot.boot_attempt != boot_attempt
                    || slot.trust_policy_epoch != policy.machine_policy_epoch()
                    || slot.machine_policy_digest != policy.policy_digest()
                    || slot.resource != self.admitted.resource()
                    || !identity_matches_header(slot.identity, slot.header)
                {
                    return Err(BootStoreError::SlotIdentityMismatch);
                }
            }
        }
        if let [Some(left), Some(right)] = authenticated {
            if left.identity.generation_sequence() == right.identity.generation_sequence()
                && left.identity.source_bytes() == right.identity.source_bytes()
                && left.identity.source_digest() == right.identity.source_digest()
            {
                return Err(BootStoreError::SlotIdentityAlias);
            }
        }

        let candidate = self
            .state
            .candidate
            .and_then(|identity| resolve_m1_identity(authenticated, identity));
        let last_good = self
            .state
            .last_good
            .and_then(|identity| resolve_m1_identity(authenticated, identity));
        let (selected, source) =
            if self.state.candidate_attempts_started < policy.candidate_attempt_ceiling() {
                match candidate {
                    Some(slot) => (slot, M1InFlightSource::Candidate),
                    None => (
                        last_good.ok_or(BootStoreError::NoBootableSlot)?,
                        M1InFlightSource::LastGood,
                    ),
                }
            } else {
                (
                    last_good.ok_or(BootStoreError::NoBootableSlot)?,
                    M1InFlightSource::LastGood,
                )
            };
        let candidate_attempts_started = match source {
            M1InFlightSource::Candidate => self
                .state
                .candidate_attempts_started
                .checked_add(1)
                .filter(|count| *count <= policy.candidate_attempt_ceiling())
                .ok_or(BootStoreError::CounterOverflow)?,
            M1InFlightSource::LastGood => self.state.candidate_attempts_started,
        };
        let next_state = M1BootControlState {
            record_generation: self
                .state
                .record_generation
                .checked_add(1)
                .ok_or(BootStoreError::CounterOverflow)?,
            machine_policy_epoch: policy.machine_policy_epoch(),
            machine_policy_digest: policy.policy_digest(),
            last_boot_attempt: boot_attempt,
            candidate_attempts_started,
            last_good: self.state.last_good,
            candidate: self.state.candidate,
            in_flight: Some(M1InFlightState {
                boot_attempt,
                identity: selected.identity,
                source,
            }),
        };
        let page = next_state
            .encode(policy.slot_bytes())
            .map_err(|_| BootStoreError::InvalidControlState)?;
        Ok(M1PreparedBootAttempt {
            base_page: self.active_page,
            base_record_generation: self.state.record_generation,
            target_page: self.active_page ^ 1,
            next_state,
            page,
            selected,
        })
    }

    pub(crate) fn begin_boot_attempt_commit(
        &mut self,
        prepared: M1PreparedBootAttempt,
        io: &mut PolicyBoundBootStoreIo<'keys>,
    ) -> Result<M1BootControlCommit, BootStoreError> {
        if self.pending_commit_digest.is_some()
            || !io.matches_admitted(self.admitted)
            || self.active_page != prepared.base_page
            || self.state.record_generation != prepared.base_record_generation
            || prepared.target_page != (prepared.base_page ^ 1)
        {
            return Err(BootStoreError::StaleTransition);
        }
        let digest = prepared.control_commit_digest(self.admitted)?;
        let ticket =
            io.begin_checked_control_page_write(prepared.target_page, &prepared.page, digest)?;
        self.pending_commit_digest = Some(digest);
        Ok(M1BootControlCommit {
            prepared,
            phase: BootControlCommitPhase::WritePending(ticket),
        })
    }

    pub(crate) fn poll_boot_attempt_commit(
        &mut self,
        transaction: &mut M1BootControlCommit,
        io: &mut PolicyBoundBootStoreIo<'keys>,
    ) -> Result<Option<M1CommittedBootAttempt>, BootStoreError> {
        if let BootControlCommitPhase::Completed { committed, receipt } = &transaction.phase {
            let committed = *committed;
            let receipt = *receipt;
            let digest = transaction.prepared.control_commit_digest(self.admitted)?;
            if self.pending_commit_digest.is_none()
                && io.matches_admitted(self.admitted)
                && io.matches_completed_durability(receipt)
                && receipt.commit_digest == digest
                && self.active_page == transaction.prepared.target_page
                && self.state == transaction.prepared.next_state
                && committed.state == self.state
                && committed.selected == transaction.prepared.selected
            {
                return Ok(Some(committed));
            }
            return Err(BootStoreError::StaleTransition);
        }
        let digest = transaction.prepared.control_commit_digest(self.admitted)?;
        if self.pending_commit_digest != Some(digest)
            || !io.matches_admitted(self.admitted)
            || self.active_page != transaction.prepared.base_page
            || self.state.record_generation != transaction.prepared.base_record_generation
        {
            return Err(BootStoreError::StaleTransition);
        }
        match &transaction.phase {
            BootControlCommitPhase::WritePending(ticket) => {
                if !io.poll_control_page_write(ticket)? {
                    return Ok(None);
                }
                let flush = io.finish_control_page_write(ticket)?;
                transaction.phase = BootControlCommitPhase::FlushReady(flush);
                Ok(None)
            }
            BootControlCommitPhase::FlushReady(authorization) => {
                let ticket = io.begin_control_flush(authorization)?;
                transaction.phase = BootControlCommitPhase::FlushPending(ticket);
                Ok(None)
            }
            BootControlCommitPhase::FlushPending(ticket) => {
                if !io.poll_control_flush(ticket)? {
                    return Ok(None);
                }
                let receipt = io.finish_control_flush(ticket)?;
                if receipt.commit_digest != digest {
                    return Err(BootStoreError::StaleTransition);
                }
                io.preflight_control_durability(receipt)?;
                let committed = M1CommittedBootAttempt {
                    state: transaction.prepared.next_state,
                    selected: transaction.prepared.selected,
                };
                self.active_page = transaction.prepared.target_page;
                self.state = transaction.prepared.next_state;
                self.pending_commit_digest = None;
                io.commit_control_durability(receipt);
                transaction.phase = BootControlCommitPhase::Completed { committed, receipt };
                Ok(Some(committed))
            }
            BootControlCommitPhase::Completed { .. } => unreachable!(),
        }
    }

    /// Verify selected bytes against the authenticated slot and admitted M1 source policy.
    /// This returns a view only; lease creation, sealing and freeze remain later owners.
    pub(crate) fn verify_committed_payload_bytes<'a>(
        &self,
        committed: M1CommittedBootAttempt,
        source: &'a [u8],
    ) -> Result<M1BootSourceView<'a>, BootStoreError> {
        let policy = self.admitted.policy();
        if !policy.is_m1()
            || self.state != committed.state
            || self.state.in_flight.is_none_or(|flight| {
                flight.boot_attempt != committed.selected.boot_attempt
                    || flight.identity != committed.selected.identity
            })
            || committed.selected.resource != self.admitted.resource()
            || committed.selected.machine_policy_digest != policy.policy_digest()
            || committed.selected.trust_policy_epoch != policy.machine_policy_epoch()
        {
            return Err(BootStoreError::StaleTransition);
        }
        let source_policy = policy
            .m1_source_policy(committed.selected.identity.generation_sequence())
            .ok_or(BootStoreError::InvalidPolicy)?;
        verify_m1_boot_slot_payload(committed.selected.header, source, source_policy)
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)
    }
}

fn resolve_m1_identity(
    authenticated: [Option<M1AuthenticatedBootSlot>; 2],
    identity: M1SourceIdentity,
) -> Option<M1AuthenticatedBootSlot> {
    authenticated
        .into_iter()
        .flatten()
        .find(|slot| slot.identity == identity)
}

fn identity_matches_header(identity: M1SourceIdentity, header: M1BootSlotHeader) -> bool {
    identity.matches_slot_header(identity.physical_slot(), header)
}

#[cfg(test)]
#[path = "m1/tests.rs"]
pub(crate) mod tests;
