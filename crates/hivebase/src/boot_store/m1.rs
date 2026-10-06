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
    m1_boot_source::{M1BootSourceView, MAX_M1_BOOT_SOURCE_BYTES},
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

    pub(super) const fn source_offset(self) -> u64 {
        self.header.source_offset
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
    pub(super) fn matches_admitted(&self, admitted: AdmittedBootMachinePolicy<'_>) -> bool {
        self.selected.resource == admitted.resource()
            && self.selected.machine_policy_digest == admitted.policy().policy_digest()
            && self.selected.trust_policy_epoch == admitted.policy().machine_policy_epoch()
    }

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
        let maximum_bytes = usize::try_from(MAX_M1_BOOT_SOURCE_BYTES)
            .map_err(|_| BootStoreError::InvalidSourceSeal)?;
        Ok(AuthorizedBootSourceAllocation {
            visible_bytes,
            maximum_bytes,
        })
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
    queue_reservation_epoch: u64,
}

impl M1CommittedBootAttempt {
    pub(crate) const fn state(self) -> M1BootControlState {
        self.state
    }

    pub(crate) const fn selected(self) -> M1AuthenticatedBootSlot {
        self.selected
    }

    pub(crate) const fn queue_reservation_epoch(self) -> u64 {
        self.queue_reservation_epoch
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
                && committed.queue_reservation_epoch == receipt.queue_reservation_epoch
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
                    queue_reservation_epoch: receipt.queue_reservation_epoch,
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

    /// Reserve this prepared attempt's exact source envelope before InFlight publication.
    pub(crate) fn reserve_selected_source(
        &self,
        prepared: &M1PreparedBootAttempt,
        io: &PolicyBoundBootStoreIo<'keys>,
    ) -> Result<super::BootSourceReservation, BootStoreError> {
        if !self.matches_prepared(prepared) || !io.matches_admitted(self.admitted) {
            return Err(BootStoreError::StaleTransition);
        }
        io.reserve_m1_selected_source(prepared)
    }

    pub(crate) fn begin_selected_payload_read(
        &self,
        committed: M1CommittedBootAttempt,
        io: &mut PolicyBoundBootStoreIo<'keys>,
        source: &super::BootSourceReservation,
        source_offset: u64,
    ) -> Result<super::BootReadTicket, BootStoreError> {
        if !self.matches_committed(committed) || !io.matches_admitted(self.admitted) {
            return Err(BootStoreError::StaleTransition);
        }
        io.begin_m1_selected_payload_read(committed, source, source_offset)
    }

    pub(crate) fn finish_selected_payload_read(
        &self,
        ticket: super::BootReadTicket,
        committed: M1CommittedBootAttempt,
        io: &mut PolicyBoundBootStoreIo<'keys>,
        source: &mut super::BootSourceReservation,
        scratch: &mut [u8; super::BOOT_CONTROL_RECORD_BYTES],
    ) -> Result<u32, BootStoreError> {
        if !self.matches_committed(committed) || !io.matches_admitted(self.admitted) {
            return Err(BootStoreError::StaleTransition);
        }
        io.finish_m1_selected_payload_read(ticket, committed, source, scratch)
    }

    fn matches_prepared(&self, prepared: &M1PreparedBootAttempt) -> bool {
        if self.active_page != prepared.base_page
            || self.state.record_generation != prepared.base_record_generation
            || prepared.control_commit_digest(self.admitted).is_err()
        {
            return false;
        }
        let Some(flight) = prepared.next_state.in_flight else {
            return false;
        };
        let next_candidate_attempts = match flight.source {
            M1InFlightSource::Candidate => self
                .state
                .candidate_attempts_started
                .checked_add(1)
                .filter(|count| *count <= self.admitted.policy().candidate_attempt_ceiling()),
            M1InFlightSource::LastGood => Some(self.state.candidate_attempts_started),
        };
        let source_matches = match flight.source {
            M1InFlightSource::Candidate => {
                self.state.candidate_attempts_started
                    < self.admitted.policy().candidate_attempt_ceiling()
                    && self.state.candidate == Some(prepared.selected.identity)
            }
            M1InFlightSource::LastGood => self.state.last_good == Some(prepared.selected.identity),
        };
        source_matches
            && Some(prepared.selected.boot_attempt) == self.next_boot_attempt().ok()
            && Some(prepared.next_state.candidate_attempts_started) == next_candidate_attempts
            && prepared.next_state.last_good == self.state.last_good
            && prepared.next_state.candidate == self.state.candidate
    }

    fn matches_committed(&self, committed: M1CommittedBootAttempt) -> bool {
        self.state == committed.state && committed_matches_policy(self.admitted, committed)
    }

    /// Verify selected bytes against the authenticated slot and admitted M1 source policy.
    /// This returns a view only; the physical parent seal additionally checks both kernel pairs.
    pub(crate) fn verify_committed_payload_bytes<'a>(
        &self,
        committed: M1CommittedBootAttempt,
        source: &'a [u8],
    ) -> Result<M1BootSourceView<'a>, BootStoreError> {
        let policy = self.admitted.policy();
        if !self.matches_committed(committed) {
            return Err(BootStoreError::StaleTransition);
        }
        let source_policy = policy
            .m1_source_policy(committed.selected.identity.generation_sequence())
            .ok_or(BootStoreError::InvalidPolicy)?;
        verify_m1_boot_slot_payload(committed.selected.header, source, source_policy)
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)
    }
}

pub(super) fn committed_matches_policy(
    admitted: AdmittedBootMachinePolicy<'_>,
    committed: M1CommittedBootAttempt,
) -> bool {
    let policy = admitted.policy();
    let selected = committed.selected;
    let state = committed.state;
    policy.is_m1()
        && committed.queue_reservation_epoch != 0
        && selected.resource == admitted.resource()
        && selected.machine_policy_digest == policy.policy_digest()
        && selected.trust_policy_epoch == policy.machine_policy_epoch()
        && state.machine_policy_epoch == policy.machine_policy_epoch()
        && state.machine_policy_digest == policy.policy_digest()
        && state.last_boot_attempt == selected.boot_attempt
        && state.in_flight.is_some_and(|flight| {
            flight.boot_attempt == selected.boot_attempt && flight.identity == selected.identity
        })
        && identity_matches_header(selected.identity, selected.header)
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

/// Bounded kernel-pair approval projected from the same complete Manifest. No root-policy
/// lifetime or caller-supplied replacement policy is retained by the protected store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct M1KernelApproval {
    revision: [u8; 32],
    plan_index: u32,
    image_index: u32,
    plan_digest: [u8; 32],
    image_digest: [u8; 32],
}

impl M1KernelApproval {
    pub(super) fn from_workspace(
        profile: shared::boot_policy::M1WorkspaceBootPolicyProfile<'_>,
    ) -> Self {
        Self {
            revision: profile.kernel_revision_digest(),
            plan_index: profile.kernel_plan_object_index(),
            image_index: profile.kernel_image_object_index(),
            plan_digest: profile.kernel_plan_digest(),
            image_digest: profile.kernel_image_digest(),
        }
    }

    pub(crate) fn matches_plan(
        self,
        plan_index: u32,
        image_index: u32,
        revision: [u8; 32],
        plan_digest: [u8; 32],
        image_digest: [u8; 32],
    ) -> bool {
        self.plan_index == plan_index
            && self.image_index == image_index
            && self.revision == revision
            && self.plan_digest == plan_digest
            && self.image_digest == image_digest
    }

    pub(crate) fn verify(
        self,
        bundle: shared::boot_bundle::BootBundleView<'_>,
    ) -> Result<(), BootStoreError> {
        use shared::boot_bundle::{boot_object_digest, BootObjectKind};
        use shared::boot_kernel::KernelBootstrapPlanView;
        let invalid = |_| BootStoreError::SlotAuthenticationFailed;
        if bundle.header().root_count.checked_mul(4) != Some(self.plan_index)
            || bundle.header().object_count != self.image_index + 1
            || bundle
                .kernel_bootstrap_plan_object_index()
                .map_err(invalid)?
                != self.plan_index as usize
            || bundle.kernel_image_bytes_object_index().map_err(invalid)?
                != self.image_index as usize
        {
            return Err(BootStoreError::SlotAuthenticationFailed);
        }
        let plan_object = bundle.object(self.plan_index as usize).map_err(invalid)?;
        let image_object = bundle.object(self.image_index as usize).map_err(invalid)?;
        let plan_bytes = bundle
            .object_bytes(self.plan_index as usize)
            .map_err(invalid)?;
        let image_bytes = bundle
            .object_bytes(self.image_index as usize)
            .map_err(invalid)?;
        if plan_object.digest != self.plan_digest
            || image_object.digest != self.image_digest
            || boot_object_digest(BootObjectKind::KernelBootstrapPlan, plan_bytes)
                != self.plan_digest
            || boot_object_digest(BootObjectKind::KernelImageBytes, image_bytes)
                != self.image_digest
        {
            return Err(BootStoreError::SlotAuthenticationFailed);
        }
        let plan = KernelBootstrapPlanView::parse(plan_bytes)
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)?;
        if plan.header().kernel_revision_digest != self.revision {
            return Err(BootStoreError::SlotAuthenticationFailed);
        }
        plan.validate_image_object(self.image_index, image_object.bytes)
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)
    }
}

impl M1BootControlAuthority<'_> {
    /// The complete source gate used immediately before sealing the physical parent. The
    /// signature and canonical envelope alone do not approve either actual kernel pair.
    fn verify_committed_source_bytes<'a>(
        &self,
        committed: M1CommittedBootAttempt,
        source: &'a [u8],
    ) -> Result<M1BootSourceView<'a>, BootStoreError> {
        let view = self.verify_committed_payload_bytes(committed, source)?;
        let policy = self.admitted.policy();
        policy
            .m1_kernel_approval(true)
            .ok_or(BootStoreError::InvalidPolicy)?
            .verify(view.system_bundle())?;
        policy
            .m1_kernel_approval(false)
            .ok_or(BootStoreError::InvalidPolicy)?
            .verify(view.normal_bundle())?;
        Ok(view)
    }
}

/// Move-only immutable parent backing. This proof retains the original physical reservation
/// and device quiesce receipt; parsing bytes or copying an identity cannot construct it.
/// The same owner retains both local loans and releases the parent after their legal closures.
#[derive(Debug)]
#[must_use = "the immutable M1 parent must remain owned until both local loans close"]
pub(crate) struct M1BootSourceBufferSeal {
    committed: M1CommittedBootAttempt,
    local_backings: [crate::boot_reservation::BootSourceApertureBacking; 2],
    source_reservation_epoch: u64,
    queue_reservation_epoch: u64,
    source: crate::boot_reservation::BootSourceReservation,
    quiesced: crate::device::BootstrapQuiescedReceipt,
    loans: [M1SourceLoanState; 2],
    parent_release_digest: Option<[u8; 32]>,
}

impl M1BootSourceBufferSeal {
    /// Verify current durable state and both actual pairs while mutable access is still private,
    /// then permanently seal the consumed reservation. Every error returns both original owners.
    pub(crate) fn from_quiesced_reader(
        control: &M1BootControlAuthority<'_>,
        committed: M1CommittedBootAttempt,
        quiesced: crate::device::BootstrapQuiescedReceipt,
        mut source: crate::boot_reservation::BootSourceReservation,
    ) -> Result<
        Self,
        (
            BootStoreError,
            crate::device::BootstrapQuiescedReceipt,
            crate::boot_reservation::BootSourceReservation,
        ),
    > {
        let result = (|| {
            if !source.is_prepared()
                || quiesced.resource_digest() != control.admitted.resource().resource_digest()
                || quiesced.queue_reservation_epoch() != committed.queue_reservation_epoch
                || source.epoch() == 0
                || source.visible_bytes() as u64 != committed.selected.identity.source_bytes()
            {
                return Err(BootStoreError::InvalidSourceSeal);
            }
            control.verify_committed_source_bytes(committed, source.prepared_bytes())?;
            let policy = control
                .admitted
                .policy()
                .m1_source_policy(committed.selected.identity.generation_sequence())
                .ok_or(BootStoreError::InvalidPolicy)?;
            source
                .seal()
                .map_err(|_| BootStoreError::SourceReclaimFailed)?;
            // Fix the original canonical placement facts once after mutable access is gone.
            // Keeping values avoids a self-reference into the move-only parent; all later
            // consumers still validate its live physical reservation before borrowing bytes.
            let view = M1BootSourceView::parse(
                source.bytes(),
                policy,
                &committed.selected.identity.source_digest(),
            )
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)?;
            let local_backings = source
                .m1_local_aperture_backings(
                    view,
                    committed.selected.boot_attempt(),
                    committed.selected.identity().physical_slot_generation(),
                )
                .map_err(|_| BootStoreError::InvalidSourceSeal)?;
            Ok(local_backings)
        })();
        match result {
            Ok(local_backings) => Ok(Self {
                committed,
                local_backings,
                source_reservation_epoch: source.epoch(),
                queue_reservation_epoch: quiesced.queue_reservation_epoch(),
                source,
                quiesced,
                loans: [M1SourceLoanState::Unused; 2],
                parent_release_digest: None,
            }),
            Err(error) => Err((error, quiesced, source)),
        }
    }

    /// Canonical SYSTEM/normal placement facts fixed by the full gate and immutable seal.
    /// Copying facts grants no loan or release. Reject a closed or stale reservation before
    /// returning them; consumers borrow their exact slices only while this parent remains live.
    pub(crate) fn local_aperture_backings(
        &self,
    ) -> Result<[crate::boot_reservation::BootSourceApertureBacking; 2], BootStoreError> {
        if self.parent_release_digest.is_some() {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        if self.source.epoch() != self.source_reservation_epoch {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        self.source
            .aperture_backing()
            .map_err(|_| BootStoreError::InvalidSourceSeal)?;
        Ok(self.local_backings)
    }

    pub(crate) const fn committed(&self) -> M1CommittedBootAttempt {
        self.committed
    }

    /// Authenticated local provenance data from the retained parent. These copyable facts do
    /// not enter Borrowed or authorize a publication/terminal; the original owner must do so.
    pub(crate) fn local_presentations(
        &self,
    ) -> Result<[super::BootSourcePresentation; 2], BootStoreError> {
        let backings = self.local_aperture_backings()?;
        let make = |backing: crate::boot_reservation::BootSourceApertureBacking| {
            let identity = backing
                .m1_local_identity()
                .ok_or(BootStoreError::InvalidSourceSeal)?;
            Ok(super::BootSourcePresentation {
                lease: shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(identity),
                generation_sequence: self.committed.selected.identity().generation_sequence(),
                trust_policy_epoch: self.committed.selected.trust_policy_epoch,
                machine_policy_digest: self.committed.selected.machine_policy_digest,
                block_resource_digest: self.committed.selected.resource.resource_digest(),
            })
        };
        Ok([make(backings[0])?, make(backings[1])?])
    }
    pub(crate) const fn source_reservation_epoch(&self) -> u64 {
        self.source_reservation_epoch
    }
}

impl super::BootSourceLeaseAuthority {
    /// Move the verified immutable parent into the original source owner. This is not a v1 lease
    /// or a local loan: v1 presentation/materialization/whole-parent closure APIs reject this state.
    pub(crate) fn retain_m1_source(
        &mut self,
        source: M1BootSourceBufferSeal,
    ) -> Result<(), (BootStoreError, M1BootSourceBufferSeal)> {
        if !matches!(&self.state, super::BootSourceLeaseState::Available) {
            return Err((BootStoreError::SourceBusy, source));
        }
        if self.resource_digest != source.committed.selected.resource.resource_digest()
            || source.queue_reservation_epoch == 0
            || source.source_reservation_epoch == 0
        {
            return Err((BootStoreError::InvalidSourceSeal, source));
        }
        let retired = match crate::device::preflight_bootstrap_retired(&source.quiesced) {
            Ok(retired) => retired,
            Err(_) => return Err((BootStoreError::InvalidSourceSeal, source)),
        };
        self.state = super::BootSourceLeaseState::M1Sealed(source);
        // Queue/request/DMA quiescence retires the raw reader. The immutable parent remains live.
        crate::device::commit_bootstrap_retired(retired);
        Ok(())
    }

    pub(crate) fn current_m1_source(&self) -> Option<&M1BootSourceBufferSeal> {
        match &self.state {
            super::BootSourceLeaseState::M1Sealed(source) => Some(source),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum M1SourceLoanState {
    Unused,
    Borrowed {
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
        hgatp_root: usize,
    },
    Closed {
        closure_digest: [u8; 32],
    },
}

#[must_use = "the exact parent loan must commit with aperture publication"]
pub(crate) struct PreparedM1SourceBorrow {
    index: usize,
    identity: shared::boot_bundle::M1LocalSourceIdentity,
    workspace: shared::device_gateway::WorkspaceResourceIdentity,
    hgatp_root: usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum M1LocalTerminalReceipt {
    Materialized(shared::boot_bundle::BootBundleSourceReleaseReceipt),
    RolledBack(shared::boot_bundle::BootBundleSourceRollbackReceipt),
}

#[must_use = "local source close, inventory terminal and response must commit together"]
pub(crate) struct PreparedM1LocalSourceClose {
    index: usize,
    identity: shared::boot_bundle::M1LocalSourceIdentity,
    workspace: shared::device_gateway::WorkspaceResourceIdentity,
    hgatp_root: usize,
    receipt: M1LocalTerminalReceipt,
    closure_digest: [u8; 32],
    unused_normal: Option<PreparedM1UnusedAbort>,
    parent: Option<crate::boot_reservation::PreparedBootSourceClose>,
    parent_release_digest: Option<[u8; 32]>,
}

impl PreparedM1LocalSourceClose {
    pub(crate) const fn receipt(&self) -> M1LocalTerminalReceipt {
        self.receipt
    }

    /// The machine owner proves normal is still unpublished. Capture its Unused abort and the
    /// resulting parent release before either local terminal or response publication starts.
    pub(crate) fn include_unused_normal_abort(
        mut self,
        source: &super::BootSourceLeaseAuthority,
    ) -> Result<Self, BootStoreError> {
        if self.index != 0
            || !matches!(self.receipt, M1LocalTerminalReceipt::RolledBack(_))
            || self.unused_normal.is_some()
            || self.parent.is_some()
        {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(
            1,
            shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION,
        )
        .expect("fixed normal route");
        let abort = source.preflight_m1_unused_abort(workspace)?;
        let super::BootSourceLeaseState::M1Sealed(parent) = &source.state else {
            return Err(BootStoreError::InvalidSourceSeal);
        };
        if parent.loans[self.index]
            != (M1SourceLoanState::Borrowed {
                workspace: self.workspace,
                hgatp_root: self.hgatp_root,
            })
            || parent.local_presentations()?[self.index]
                .lease()
                .m1_local_source()
                != Some(self.identity)
        {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        let (close, digest) =
            parent.preflight_parent_release([self.closure_digest, abort.closure_digest])?;
        self.parent = Some(close);
        self.parent_release_digest = Some(digest);
        self.unused_normal = Some(abort);
        Ok(self)
    }
}

pub(crate) struct PreparedM1UnusedAbort {
    index: usize,
    identity: shared::boot_bundle::M1LocalSourceIdentity,
    closure_digest: [u8; 32],
    parent: Option<crate::boot_reservation::PreparedBootSourceClose>,
    parent_release_digest: Option<[u8; 32]>,
}

impl M1BootSourceBufferSeal {
    fn local_index(
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
    ) -> Result<usize, BootStoreError> {
        if workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION
            || workspace.slot() as usize >= shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len()
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        Ok(workspace.slot() as usize)
    }

    fn preflight_parent_close(
        &self,
        index: usize,
        closure_digest: [u8; 32],
    ) -> Result<
        (
            Option<crate::boot_reservation::PreparedBootSourceClose>,
            Option<[u8; 32]>,
        ),
        BootStoreError,
    > {
        if self.parent_release_digest.is_some() {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        let M1SourceLoanState::Closed {
            closure_digest: peer_digest,
        } = self.loans[1 - index]
        else {
            return Ok((None, None));
        };
        let mut closures = [peer_digest; 2];
        closures[index] = closure_digest;
        let (close, digest) = self.preflight_parent_release(closures)?;
        Ok((Some(close), Some(digest)))
    }

    fn preflight_parent_release(
        &self,
        closures: [[u8; 32]; 2],
    ) -> Result<(crate::boot_reservation::PreparedBootSourceClose, [u8; 32]), BootStoreError> {
        if self.parent_release_digest.is_some() {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        let close = self
            .source
            .preflight_close_sealed()
            .map_err(|_| BootStoreError::SourceReclaimFailed)?;
        let mut h = blake3::Hasher::new();
        h.update(b"SOS.m1-parent-release.v1\0");
        h.update(&self.committed.selected.identity.source_digest());
        h.update(&self.source_reservation_epoch.to_le_bytes());
        for digest in closures {
            h.update(&digest);
        }
        Ok((close, *h.finalize().as_bytes()))
    }

    fn commit_local_close(
        &mut self,
        index: usize,
        closure_digest: [u8; 32],
        parent: Option<crate::boot_reservation::PreparedBootSourceClose>,
        parent_release_digest: Option<[u8; 32]>,
    ) {
        assert!(self.parent_release_digest.is_none());
        self.loans[index] = M1SourceLoanState::Closed { closure_digest };
        if let Some(parent) = parent {
            assert!(self
                .loans
                .iter()
                .all(|loan| matches!(loan, M1SourceLoanState::Closed { .. })));
            self.source.commit_close_sealed(parent);
            self.parent_release_digest = Some(
                parent_release_digest.expect("both exact closures fixed the parent release digest"),
            );
        } else {
            assert!(parent_release_digest.is_none());
        }
    }
}

impl super::BootSourceLeaseAuthority {
    pub(crate) fn presentation_for(
        &self,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
    ) -> Option<super::BootSourcePresentation> {
        match &self.state {
            super::BootSourceLeaseState::M1Sealed(parent) => {
                let index = M1BootSourceBufferSeal::local_index(workspace).ok()?;
                if matches!(parent.loans[index], M1SourceLoanState::Closed { .. }) {
                    return None;
                }
                parent.local_presentations().ok().map(|p| p[index])
            }
            _ if workspace.slot() == 0
                && workspace.generation()
                    == shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION =>
            {
                self.current_presentation()
            }
            _ => None,
        }
    }

    pub(crate) fn materialization_source_for(
        &self,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
    ) -> Option<super::BootKernelMaterializationSource<'_>> {
        match &self.state {
            super::BootSourceLeaseState::M1Sealed(parent) => {
                let presentation = self.presentation_for(workspace)?;
                // presentation_for checked this exact live reservation and local loan.
                // The complete identity and canonical bounds came from the original seal.
                let identity = presentation.lease().m1_local_source()?;
                let offset = usize::try_from(identity.local_offset()).ok()?;
                let length = usize::try_from(identity.local_bytes()).ok()?;
                let end = offset.checked_add(length)?;
                let bytes = parent.source.bytes().get(offset..end)?;
                Some(super::BootKernelMaterializationSource {
                    presentation,
                    bytes,
                })
            }
            _ if workspace.slot() == 0
                && workspace.generation()
                    == shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION =>
            {
                self.kernel_materialization_source()
            }
            _ => None,
        }
    }

    pub(crate) fn aperture_backing_for(
        &self,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
    ) -> Result<crate::boot_reservation::BootSourceApertureBacking, BootStoreError> {
        match &self.state {
            super::BootSourceLeaseState::M1Sealed(parent) => {
                let index = M1BootSourceBufferSeal::local_index(workspace)?;
                if matches!(parent.loans[index], M1SourceLoanState::Closed { .. }) {
                    return Err(BootStoreError::InvalidSourceSeal);
                }
                Ok(parent.local_aperture_backings()?[index])
            }
            _ if workspace.slot() == 0
                && workspace.generation()
                    == shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION =>
            {
                self.current_aperture_backing()
            }
            _ => Err(BootStoreError::InvalidSourceSeal),
        }
    }

    pub(crate) fn preflight_aperture_publication(
        &self,
        presentation: super::BootSourcePresentation,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
        hgatp_root: usize,
    ) -> Result<Option<PreparedM1SourceBorrow>, BootStoreError> {
        if self.presentation_for(workspace) != Some(presentation) || hgatp_root == 0 {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        let super::BootSourceLeaseState::M1Sealed(parent) = &self.state else {
            return Ok(None);
        };
        let index = M1BootSourceBufferSeal::local_index(workspace)?;
        if parent.loans[index] != M1SourceLoanState::Unused {
            return Err(BootStoreError::SourceBusy);
        }
        Ok(Some(PreparedM1SourceBorrow {
            index,
            identity: presentation
                .lease()
                .m1_local_source()
                .ok_or(BootStoreError::InvalidSourceSeal)?,
            workspace,
            hgatp_root,
        }))
    }

    pub(crate) fn commit_aperture_publication(&mut self, prepared: Option<PreparedM1SourceBorrow>) {
        let Some(prepared) = prepared else {
            return;
        };
        let super::BootSourceLeaseState::M1Sealed(parent) = &mut self.state else {
            panic!("publication retained exact parent");
        };
        assert_eq!(parent.loans[prepared.index], M1SourceLoanState::Unused);
        assert_eq!(
            parent.local_presentations().expect("sealed exact source")[prepared.index]
                .lease()
                .m1_local_source(),
            Some(prepared.identity)
        );
        parent.loans[prepared.index] = M1SourceLoanState::Borrowed {
            workspace: prepared.workspace,
            hgatp_root: prepared.hgatp_root,
        };
    }

    pub(crate) fn preflight_m1_terminal(
        &self,
        bound: crate::platform::InventoryBoundReceipt,
        kernel: crate::boot_kernel::KernelBootstrapReceipt,
        materialized: bool,
        operation_digest: [u8; 32],
        root_set_digest: [u8; 32],
    ) -> Result<PreparedM1LocalSourceClose, BootStoreError> {
        let super::BootSourceLeaseState::M1Sealed(parent) = &self.state else {
            return Err(BootStoreError::InvalidSourceSeal);
        };
        let workspace = kernel.workspace();
        let index = M1BootSourceBufferSeal::local_index(workspace)?;
        let identity = bound
            .m1_local_source()
            .ok_or(BootStoreError::InvalidSourceSeal)?;
        if !kernel.matches_bound(bound)
            || self
                .presentation_for(workspace)
                .map(|p| p.lease().m1_local_source())
                != Some(Some(identity))
            || parent.loans[index]
                != (M1SourceLoanState::Borrowed {
                    workspace,
                    hgatp_root: kernel.hgatp_root(),
                })
        {
            return Err(BootStoreError::ConflictingSourceClosure);
        }
        let receipt = if materialized {
            M1LocalTerminalReceipt::Materialized(
                shared::boot_bundle::BootBundleSourceReleaseReceipt::from_m1_local(
                    identity,
                    bound.boot_generation(),
                    operation_digest,
                    root_set_digest,
                )
                .ok_or(BootStoreError::InvalidSourceSeal)?,
            )
        } else {
            M1LocalTerminalReceipt::RolledBack(
                shared::boot_bundle::BootBundleSourceRollbackReceipt::from_m1_local(
                    identity,
                    bound.boot_generation(),
                    operation_digest,
                )
                .ok_or(BootStoreError::InvalidSourceSeal)?,
            )
        };
        let mut h = blake3::Hasher::new();
        h.update(b"SOS.m1-local-source-close.v1\0");
        h.update(&identity.canonical_bytes());
        h.update(&workspace.packed().to_le_bytes());
        h.update(&(kernel.hgatp_root() as u64).to_le_bytes());
        h.update(&kernel.receipt_digest());
        h.update(&bound.binding_digest());
        h.update(&[u8::from(materialized)]);
        h.update(&operation_digest);
        if materialized {
            h.update(&root_set_digest);
        }
        let closure_digest = *h.finalize().as_bytes();
        let (close, digest) = parent.preflight_parent_close(index, closure_digest)?;
        Ok(PreparedM1LocalSourceClose {
            index,
            identity,
            workspace,
            hgatp_root: kernel.hgatp_root(),
            receipt,
            closure_digest,
            unused_normal: None,
            parent: close,
            parent_release_digest: digest,
        })
    }

    pub(crate) fn commit_m1_terminal(
        &mut self,
        prepared: PreparedM1LocalSourceClose,
        closed: crate::boot_private_handoff::BootPrivateSourceApertureClosed,
    ) -> M1LocalTerminalReceipt {
        assert_eq!(closed.m1_local_identity(), Some(prepared.identity));
        assert_eq!(closed.workspace(), prepared.workspace);
        assert_eq!(closed.hgatp_root(), prepared.hgatp_root);
        if let Some(abort) = prepared.unused_normal {
            self.commit_m1_unused_abort(abort);
        }
        let super::BootSourceLeaseState::M1Sealed(parent) = &mut self.state else {
            panic!("terminal preflight retained exact parent");
        };
        assert_eq!(
            parent.loans[prepared.index],
            M1SourceLoanState::Borrowed {
                workspace: prepared.workspace,
                hgatp_root: prepared.hgatp_root
            }
        );
        parent.commit_local_close(
            prepared.index,
            prepared.closure_digest,
            prepared.parent,
            prepared.parent_release_digest,
        );
        prepared.receipt
    }

    /// Whole-attempt abort only: an unpublished local never invents a kernel generation/terminal.
    pub(crate) fn preflight_m1_unused_abort(
        &self,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
    ) -> Result<PreparedM1UnusedAbort, BootStoreError> {
        let super::BootSourceLeaseState::M1Sealed(parent) = &self.state else {
            return Err(BootStoreError::InvalidSourceSeal);
        };
        let index = M1BootSourceBufferSeal::local_index(workspace)?;
        if parent.loans[index] != M1SourceLoanState::Unused {
            return Err(BootStoreError::SourceBusy);
        }
        let identity = parent.local_presentations()?[index]
            .lease()
            .m1_local_source()
            .ok_or(BootStoreError::InvalidSourceSeal)?;
        let mut h = blake3::Hasher::new();
        h.update(b"SOS.m1-unused-source-abort.v1\0");
        h.update(&identity.canonical_bytes());
        let closure_digest = *h.finalize().as_bytes();
        let (close, digest) = parent.preflight_parent_close(index, closure_digest)?;
        Ok(PreparedM1UnusedAbort {
            index,
            identity,
            closure_digest,
            parent: close,
            parent_release_digest: digest,
        })
    }

    pub(crate) fn commit_m1_unused_abort(&mut self, prepared: PreparedM1UnusedAbort) {
        let super::BootSourceLeaseState::M1Sealed(parent) = &mut self.state else {
            panic!("unused abort retained exact parent");
        };
        assert_eq!(parent.loans[prepared.index], M1SourceLoanState::Unused);
        assert_eq!(
            parent
                .local_presentations()
                .expect("exact parent before unused cleanup")[prepared.index]
                .lease()
                .m1_local_source(),
            Some(prepared.identity)
        );
        parent.commit_local_close(
            prepared.index,
            prepared.closure_digest,
            prepared.parent,
            prepared.parent_release_digest,
        );
    }
}

#[cfg(test)]
#[path = "m1/tests.rs"]
pub(crate) mod tests;
