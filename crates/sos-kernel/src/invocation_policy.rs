//! BootGeneration-local immutable operation-policy registry.
//!
//! The two `u64` policy identifiers in an Endpoint publication are lookup keys,
//! not capabilities or content hashes.  This registry validates and atomically
//! appends one complete canonical policy set, computes the authoritative digest,
//! and exposes only read-only dispatch lookup after publication.

use core::mem::MaybeUninit;

use crate::capability::TransferRequest;
use crate::endpoint::EndpointPublication;
use crate::invocation::{
    BulkTerminalDisposition, InvocationBudgetSet, InvocationPolicyAuthorization,
    InvocationPolicyDecision, InvocationRequest, PolicySetDigest,
};
use crate::ipc_core::{InterfacePolicyAccess, InvocationCallKind};
use crate::lifecycle::{BootGenerationId, PermitIssuer};
use security::Rights;
pub use shared::invocation_policy::InvocationTransferModeSet as TransferModeSet;
use shared::invocation_policy::{
    encode_invocation_policy_rule, invocation_policy_rules_are_canonical,
    InvocationAttachmentPolicyProfile, InvocationBudgetProfile, InvocationPolicyDecisionProfile,
    InvocationPolicyRuleProfile, MAX_INVOCATION_POLICY_RULES_PER_SET,
};
use shared::kernel_abi::{
    HandleType, InvokeMode, KernelStatus, OperationId, TransferMode, MAX_DESCRIPTOR_WORDS,
    MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};

const POLICY_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS InvocationPolicySet v2\0";

/// Exact registry lookup domain carried by one sealed Endpoint publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicySetKey {
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
}

impl InvocationPolicySetKey {
    pub const fn new(
        interface_id: [u64; 2],
        interface_revision: u32,
        operation_set_id: u64,
        invocation_policy_id: u64,
    ) -> Self {
        Self {
            interface_id,
            interface_revision,
            operation_set_id,
            invocation_policy_id,
        }
    }

    pub const fn from_publication(publication: EndpointPublication) -> Self {
        Self::new(
            publication.interface_id,
            publication.interface_revision,
            publication.operation_set_id,
            publication.invocation_policy_id,
        )
    }

    fn is_well_formed(self) -> bool {
        self.interface_id != [0; 2]
            && self.interface_revision != 0
            && self.operation_set_id != 0
            && self.invocation_policy_id != 0
    }
}

/// Structural and grant ceiling for one positional request attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAttachmentPolicy {
    pub kind: HandleType,
    pub transfer_modes: TransferModeSet,
    pub maximum_rights: Rights,
    pub maximum_operation_budget: u64,
    pub maximum_delegation_depth: u8,
}

impl InvocationAttachmentPolicy {
    const EMPTY: Self = Self {
        kind: HandleType::Endpoint,
        transfer_modes: TransferModeSet::NONE,
        maximum_rights: Rights::NONE,
        maximum_operation_budget: 0,
        maximum_delegation_depth: 0,
    };

    pub const fn new(
        kind: HandleType,
        transfer_modes: TransferModeSet,
        maximum_rights: Rights,
        maximum_operation_budget: u64,
        maximum_delegation_depth: u8,
    ) -> Self {
        Self {
            kind,
            transfer_modes,
            maximum_rights,
            maximum_operation_budget,
            maximum_delegation_depth,
        }
    }

    const fn from_profile(profile: InvocationAttachmentPolicyProfile) -> Self {
        Self {
            kind: profile.kind,
            transfer_modes: profile.transfer_modes,
            maximum_rights: Rights::from_bits(profile.maximum_rights),
            maximum_operation_budget: profile.maximum_operation_budget,
            maximum_delegation_depth: profile.maximum_delegation_depth,
        }
    }

    const fn profile(self) -> InvocationAttachmentPolicyProfile {
        InvocationAttachmentPolicyProfile {
            kind: self.kind,
            transfer_modes: self.transfer_modes,
            maximum_rights: self.maximum_rights.bits(),
            maximum_operation_budget: self.maximum_operation_budget,
            maximum_delegation_depth: self.maximum_delegation_depth,
        }
    }

    fn admits(self, transfer: TransferRequest) -> bool {
        let Some(parts) = transfer.source.decode() else {
            return false;
        };
        parts.kind == self.kind
            && self.transfer_modes.contains(transfer.mode)
            && transfer.requested.rights.is_subset_of(self.maximum_rights)
            && transfer.requested.operation_budget_ceiling <= self.maximum_operation_budget
            && transfer.requested.delegation_depth <= self.maximum_delegation_depth
    }
}

/// One canonical operation/mode/call-kind rule in a policy set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicyRule {
    pub ordinary_phase: u8,
    pub operation: OperationId,
    pub mode: InvokeMode,
    pub call_kind: InvocationCallKind,
    pub minimum_inline_words: u8,
    pub maximum_inline_words: u8,
    pub minimum_descriptor_words: u8,
    pub maximum_descriptor_words: u8,
    pub attachment_count: u8,
    pub attachments: [InvocationAttachmentPolicy; MAX_HANDLE_ATTACHMENTS as usize],
    pub decision: InvocationPolicyDecision,
}

impl InvocationPolicyRule {
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        operation: OperationId,
        mode: InvokeMode,
        call_kind: InvocationCallKind,
        minimum_inline_words: u8,
        maximum_inline_words: u8,
        minimum_descriptor_words: u8,
        maximum_descriptor_words: u8,
        attachment_count: u8,
        attachments: [InvocationAttachmentPolicy; MAX_HANDLE_ATTACHMENTS as usize],
        decision: InvocationPolicyDecision,
    ) -> Self {
        Self {
            ordinary_phase: 0,
            operation,
            mode,
            call_kind,
            minimum_inline_words,
            maximum_inline_words,
            minimum_descriptor_words,
            maximum_descriptor_words,
            attachment_count,
            attachments,
            decision,
        }
    }

    pub const fn empty_attachments() -> [InvocationAttachmentPolicy; MAX_HANDLE_ATTACHMENTS as usize]
    {
        [InvocationAttachmentPolicy::EMPTY; MAX_HANDLE_ATTACHMENTS as usize]
    }

    const fn from_profile(profile: InvocationPolicyRuleProfile) -> Self {
        let mut attachments = [InvocationAttachmentPolicy::EMPTY; MAX_HANDLE_ATTACHMENTS as usize];
        let mut index = 0;
        while index < attachments.len() {
            attachments[index] =
                InvocationAttachmentPolicy::from_profile(profile.attachments[index]);
            index += 1;
        }
        Self {
            ordinary_phase: profile.ordinary_phase,
            operation: profile.operation,
            mode: profile.mode,
            call_kind: profile.call_kind,
            minimum_inline_words: profile.minimum_inline_words,
            maximum_inline_words: profile.maximum_inline_words,
            minimum_descriptor_words: profile.minimum_descriptor_words,
            maximum_descriptor_words: profile.maximum_descriptor_words,
            attachment_count: profile.attachment_count,
            attachments,
            decision: InvocationPolicyDecision {
                operation_units: profile.decision.operation_units,
                maximum_call_ticks: profile.decision.maximum_call_ticks,
                reservation: InvocationBudgetSet::new(
                    profile.decision.reservation.cpu_ticks,
                    profile.decision.reservation.resident_pages,
                    profile.decision.reservation.io_bytes,
                    profile.decision.reservation.io_queue_entries,
                ),
                per_origin_outstanding_limit: profile.decision.per_origin_outstanding_limit,
                per_origin_budget_limit: InvocationBudgetSet::new(
                    profile.decision.per_origin_budget_limit.cpu_ticks,
                    profile.decision.per_origin_budget_limit.resident_pages,
                    profile.decision.per_origin_budget_limit.io_bytes,
                    profile.decision.per_origin_budget_limit.io_queue_entries,
                ),
                maximum_delegation_depth: profile.decision.maximum_delegation_depth,
                bulk_terminal_disposition: profile.decision.bulk_terminal_disposition,
            },
        }
    }

    const fn profile(self) -> InvocationPolicyRuleProfile {
        let mut attachments =
            [InvocationAttachmentPolicyProfile::EMPTY; MAX_HANDLE_ATTACHMENTS as usize];
        let mut index = 0;
        while index < attachments.len() {
            attachments[index] = self.attachments[index].profile();
            index += 1;
        }
        InvocationPolicyRuleProfile {
            ordinary_phase: self.ordinary_phase,
            operation: self.operation,
            mode: self.mode,
            call_kind: self.call_kind,
            minimum_inline_words: self.minimum_inline_words,
            maximum_inline_words: self.maximum_inline_words,
            minimum_descriptor_words: self.minimum_descriptor_words,
            maximum_descriptor_words: self.maximum_descriptor_words,
            attachment_count: self.attachment_count,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: self.decision.operation_units,
                maximum_call_ticks: self.decision.maximum_call_ticks,
                reservation: InvocationBudgetProfile::new(
                    self.decision.reservation.cpu_ticks,
                    self.decision.reservation.resident_pages,
                    self.decision.reservation.io_bytes,
                    self.decision.reservation.io_queue_entries,
                ),
                per_origin_outstanding_limit: self.decision.per_origin_outstanding_limit,
                per_origin_budget_limit: InvocationBudgetProfile::new(
                    self.decision.per_origin_budget_limit.cpu_ticks,
                    self.decision.per_origin_budget_limit.resident_pages,
                    self.decision.per_origin_budget_limit.io_bytes,
                    self.decision.per_origin_budget_limit.io_queue_entries,
                ),
                maximum_delegation_depth: self.decision.maximum_delegation_depth,
                bulk_terminal_disposition: self.decision.bulk_terminal_disposition,
            },
        }
    }

    fn canonical_key(self) -> (u32, u8, u8, u8) {
        (self.operation.0, self.mode as u8, self.call_kind as u8, self.ordinary_phase)
    }

    fn is_well_formed(self) -> bool { self.profile().is_well_formed() }

    fn admits(self, request: InvocationRequest, attachments: &[TransferRequest]) -> bool {
        self.admits_recorded(request)
            && attachments.len() == self.attachment_count as usize
            && self.attachments[..attachments.len()]
                .iter()
                .copied()
                .zip(attachments.iter().copied())
                .all(|(policy, transfer)| policy.admits(transfer))
    }

    /// Terminal revalidation for an Invocation whose attachment facts were already checked by
    /// `authorize`. The policy set is append-only and its digest covers the complete attachment
    /// policy, so this path checks only the immutable request shape and recorded count.
    fn admits_recorded(self, request: InvocationRequest) -> bool {
        request.operation == self.operation
            && (self.ordinary_phase == 0 || (request.descriptor_word_count != 0 && request.descriptor_words[0] == self.ordinary_phase as u64))
            && request.inline_count >= self.minimum_inline_words
            && request.inline_count <= self.maximum_inline_words
            && request.descriptor_word_count >= self.minimum_descriptor_words
            && request.descriptor_word_count <= self.maximum_descriptor_words
            && request.attachment_count == self.attachment_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationPolicyRegistryError {
    InvalidSet,
    WrongGeneration,
    Conflict,
    CapacityExhausted,
}

impl InvocationPolicyRegistryError {
    pub(crate) const fn kernel_status(self) -> KernelStatus {
        match self {
            Self::InvalidSet => KernelStatus::InvalidDescriptor,
            Self::WrongGeneration | Self::Conflict => KernelStatus::StalePermit,
            Self::CapacityExhausted => KernelStatus::ResourceExhausted,
        }
    }
}

#[derive(Clone, Copy)]
struct PolicySetRecord {
    issuer: PermitIssuer,
    key: InvocationPolicySetKey,
    digest: PolicySetDigest,
    first_rule: usize,
    rule_count: usize,
}

/// Opaque proof that one exact canonical policy set exists in this registry.
/// It is an internal receipt, not a Handle or a transferable capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicySetSeal {
    registry_generation: BootGenerationId,
    set_slot: u32,
    issuer: PermitIssuer,
    key: InvocationPolicySetKey,
    digest: PolicySetDigest,
}

impl PolicySetSeal {
    pub const fn registry_generation(self) -> BootGenerationId {
        self.registry_generation
    }

    pub const fn key(self) -> InvocationPolicySetKey {
        self.key
    }

    pub const fn issuer(self) -> PermitIssuer {
        self.issuer
    }

    pub const fn digest(self) -> PolicySetDigest {
        self.digest
    }
}

/// Fixed-capacity, append-only registry. Individual records are never deleted
/// or reused; the owner discards the whole instance at generation teardown.
pub struct InvocationPolicyRegistry<const SETS: usize, const RULES: usize> {
    generation: BootGenerationId,
    sets: [Option<PolicySetRecord>; SETS],
    set_count: usize,
    rules: [Option<InvocationPolicyRule>; RULES],
    rule_count: usize,
}

impl<const SETS: usize, const RULES: usize> InvocationPolicyRegistry<SETS, RULES> {
    pub const fn new(generation: BootGenerationId) -> Self {
        Self {
            generation,
            sets: [None; SETS],
            set_count: 0,
            rules: [None; RULES],
            rule_count: 0,
        }
    }

    /// Construct a registry directly in its generation owner's storage.
    ///
    /// Production boot uses this path because the fixed rule arena can be much larger than the
    /// kernel stack. The destination must be uninitialized; publication of the surrounding owner
    /// remains the caller's responsibility and happens only after this infallible write returns.
    pub(crate) fn init_into(slot: &mut MaybeUninit<Self>, generation: BootGenerationId) {
        let registry = slot.as_mut_ptr();
        // SAFETY: `slot` is exclusively borrowed uninitialized storage for exactly `Self`. Every
        // field is initialized once, and no reference to the completed value is formed until all
        // writes have finished.
        unsafe {
            core::ptr::addr_of_mut!((*registry).generation).write(generation);
            for index in 0..SETS {
                core::ptr::addr_of_mut!((*registry).sets)
                    .cast::<Option<PolicySetRecord>>()
                    .add(index)
                    .write(None);
            }
            core::ptr::addr_of_mut!((*registry).set_count).write(0);
            for index in 0..RULES {
                core::ptr::addr_of_mut!((*registry).rules)
                    .cast::<Option<InvocationPolicyRule>>()
                    .add(index)
                    .write(None);
            }
            core::ptr::addr_of_mut!((*registry).rule_count).write(0);
        }
    }

    pub const fn generation(&self) -> BootGenerationId {
        self.generation
    }

    pub const fn installed_sets(&self) -> usize {
        self.set_count
    }

    pub const fn installed_rules(&self) -> usize {
        self.rule_count
    }

    /// Validate and append one complete set. Every failure is mutation-free.
    pub fn install_set(
        &mut self,
        issuer: PermitIssuer,
        key: InvocationPolicySetKey,
        rules: &[InvocationPolicyRule],
    ) -> Result<PolicySetSeal, InvocationPolicyRegistryError> {
        self.validate_input(issuer, key, rules)?;
        let digest = hash_policy_set(self.generation, issuer, key, rules);

        if let Some((slot, record)) = self.find_set(key) {
            if record.issuer == issuer && record.digest == digest && self.rules_equal(record, rules)
            {
                return Ok(self.seal(slot, record));
            }
            return Err(InvocationPolicyRegistryError::Conflict);
        }
        if self.set_count == SETS || RULES - self.rule_count < rules.len() {
            return Err(InvocationPolicyRegistryError::CapacityExhausted);
        }

        let set_slot = self.set_count;
        let first_rule = self.rule_count;
        for (offset, rule) in rules.iter().copied().enumerate() {
            self.rules[first_rule + offset] = Some(rule);
        }
        self.rule_count += rules.len();
        let record = PolicySetRecord {
            issuer,
            key,
            digest,
            first_rule,
            rule_count: rules.len(),
        };
        self.sets[set_slot] = Some(record);
        self.set_count += 1;
        Ok(self.seal(set_slot, record))
    }

    /// Install one complete authority-free producer set. Every profile and capacity check runs
    /// before the first registry write; conversion into the dispatch representation is then
    /// infallible and preserves the shared canonical encoding exactly.
    pub fn install_profile_set(
        &mut self,
        issuer: PermitIssuer,
        key: InvocationPolicySetKey,
        profiles: &[InvocationPolicyRuleProfile],
    ) -> Result<PolicySetSeal, InvocationPolicyRegistryError> {
        self.validate_profile_input(issuer, key, profiles)?;
        let digest = hash_policy_profile_set(self.generation, issuer, key, profiles);

        if let Some((slot, record)) = self.find_set(key) {
            if record.issuer == issuer
                && record.digest == digest
                && self.profiles_equal(record, profiles)
            {
                return Ok(self.seal(slot, record));
            }
            return Err(InvocationPolicyRegistryError::Conflict);
        }
        if self.set_count == SETS || RULES - self.rule_count < profiles.len() {
            return Err(InvocationPolicyRegistryError::CapacityExhausted);
        }

        let set_slot = self.set_count;
        let first_rule = self.rule_count;
        for (offset, profile) in profiles.iter().copied().enumerate() {
            self.rules[first_rule + offset] = Some(InvocationPolicyRule::from_profile(profile));
        }
        self.rule_count += profiles.len();
        let record = PolicySetRecord {
            issuer,
            key,
            digest,
            first_rule,
            rule_count: profiles.len(),
        };
        self.sets[set_slot] = Some(record);
        self.set_count += 1;
        Ok(self.seal(set_slot, record))
    }

    pub fn validate_seal(
        &self,
        seal: PolicySetSeal,
        expected_issuer: PermitIssuer,
        publication: EndpointPublication,
    ) -> Result<(), InvocationPolicyRegistryError> {
        if seal.registry_generation != self.generation {
            return Err(InvocationPolicyRegistryError::WrongGeneration);
        }
        if seal.issuer != expected_issuer
            || seal.key != InvocationPolicySetKey::from_publication(publication)
        {
            return Err(InvocationPolicyRegistryError::Conflict);
        }
        let Some(Some(record)) = self.sets.get(seal.set_slot as usize) else {
            return Err(InvocationPolicyRegistryError::Conflict);
        };
        if record.issuer != expected_issuer
            || record.key != seal.key
            || record.digest != seal.digest
        {
            return Err(InvocationPolicyRegistryError::Conflict);
        }
        Ok(())
    }

    fn validate_input(
        &self,
        issuer: PermitIssuer,
        key: InvocationPolicySetKey,
        rules: &[InvocationPolicyRule],
    ) -> Result<(), InvocationPolicyRegistryError> {
        if !key.is_well_formed()
            || rules.is_empty()
            || rules.len() > MAX_INVOCATION_POLICY_RULES_PER_SET
        {
            return Err(InvocationPolicyRegistryError::InvalidSet);
        }
        if matches!(issuer, PermitIssuer::BootServiceSet { generation } if generation != self.generation)
        {
            return Err(InvocationPolicyRegistryError::WrongGeneration);
        }
        let mut previous = None;
        for rule in rules.iter().copied() {
            if !rule.is_well_formed() || previous.is_some_and(|found| found >= rule.canonical_key())
            {
                return Err(InvocationPolicyRegistryError::InvalidSet);
            }
            previous = Some(rule.canonical_key());
        }
        Ok(())
    }

    fn validate_profile_input(
        &self,
        issuer: PermitIssuer,
        key: InvocationPolicySetKey,
        profiles: &[InvocationPolicyRuleProfile],
    ) -> Result<(), InvocationPolicyRegistryError> {
        if !key.is_well_formed() || !invocation_policy_rules_are_canonical(profiles) {
            return Err(InvocationPolicyRegistryError::InvalidSet);
        }
        if matches!(issuer, PermitIssuer::BootServiceSet { generation } if generation != self.generation)
        {
            return Err(InvocationPolicyRegistryError::WrongGeneration);
        }
        Ok(())
    }

    fn find_set(&self, key: InvocationPolicySetKey) -> Option<(usize, PolicySetRecord)> {
        self.sets[..self.set_count]
            .iter()
            .copied()
            .enumerate()
            .find_map(|(slot, record)| {
                let record = record?;
                (record.key == key).then_some((slot, record))
            })
    }

    fn rules_equal(&self, record: PolicySetRecord, rules: &[InvocationPolicyRule]) -> bool {
        if record.rule_count != rules.len() {
            return false;
        }
        self.rules[record.first_rule..record.first_rule + record.rule_count]
            .iter()
            .copied()
            .zip(rules.iter().copied())
            .all(|(stored, supplied)| stored == Some(supplied))
    }

    fn profiles_equal(
        &self,
        record: PolicySetRecord,
        profiles: &[InvocationPolicyRuleProfile],
    ) -> bool {
        if record.rule_count != profiles.len() {
            return false;
        }
        self.rules[record.first_rule..record.first_rule + record.rule_count]
            .iter()
            .copied()
            .zip(profiles.iter().copied())
            .all(|(stored, supplied)| stored.is_some_and(|rule| rule.profile() == supplied))
    }

    fn seal(&self, set_slot: usize, record: PolicySetRecord) -> PolicySetSeal {
        PolicySetSeal {
            registry_generation: self.generation,
            set_slot: set_slot as u32,
            issuer: record.issuer,
            key: record.key,
            digest: record.digest,
        }
    }

    fn authorize_request(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        attachments: &[TransferRequest],
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        if request.attachment_count as usize != attachments.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (record, rule) = self.select_rule(publication, request, mode, call_kind)?;
        if !rule.admits(request, attachments) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(InvocationPolicyAuthorization {
            decision: rule.decision,
            policy_set_digest: record.digest,
        })
    }

    fn select_rule(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<(PolicySetRecord, InvocationPolicyRule), KernelStatus> {
        if !request.is_well_formed()
            || request.expected_interface_revision != publication.interface_revision
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let key = InvocationPolicySetKey::from_publication(publication);
        let (_, record) = self
            .find_set(key)
            .ok_or(KernelStatus::UnsupportedOperation)?;
        let rules = &self.rules[record.first_rule..record.first_rule + record.rule_count];
        let rule = rules
            .iter()
            .copied()
            .flatten()
            .find(|rule| {
                rule.operation == request.operation
                    && rule.mode == mode
                    && rule.call_kind == call_kind
                    && (rule.ordinary_phase == 0 || (request.descriptor_word_count != 0 && request.descriptor_words[0] == rule.ordinary_phase as u64))
            })
            .ok_or(KernelStatus::UnsupportedOperation)?;
        Ok((record, rule))
    }

    fn authorize_recorded_request(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        let (record, rule) = self.select_rule(publication, request, mode, call_kind)?;
        if !rule.admits_recorded(request) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(InvocationPolicyAuthorization {
            decision: rule.decision,
            policy_set_digest: record.digest,
        })
    }
}

impl<const SETS: usize, const RULES: usize> InterfacePolicyAccess
    for InvocationPolicyRegistry<SETS, RULES>
{
    fn authorize(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        attachments: &[TransferRequest],
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        self.authorize_request(publication, request, attachments, mode, call_kind)
    }

    fn authorize_recorded(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        self.authorize_recorded_request(publication, request, mode, call_kind)
    }
}

fn hash_policy_set(
    generation: BootGenerationId,
    issuer: PermitIssuer,
    key: InvocationPolicySetKey,
    rules: &[InvocationPolicyRule],
) -> PolicySetDigest {
    let mut hasher = policy_set_hasher(generation, issuer, key, rules.len());
    for rule in rules.iter().copied() {
        let encoded = encode_invocation_policy_rule(rule.profile())
            .expect("validated kernel invocation rule must encode canonically");
        hasher.update(&encoded);
    }
    PolicySetDigest::from_authority(*hasher.finalize().as_bytes())
}

fn hash_policy_profile_set(
    generation: BootGenerationId,
    issuer: PermitIssuer,
    key: InvocationPolicySetKey,
    profiles: &[InvocationPolicyRuleProfile],
) -> PolicySetDigest {
    let mut hasher = policy_set_hasher(generation, issuer, key, profiles.len());
    for profile in profiles.iter().copied() {
        let encoded = encode_invocation_policy_rule(profile)
            .expect("validated producer invocation rule must encode canonically");
        hasher.update(&encoded);
    }
    PolicySetDigest::from_authority(*hasher.finalize().as_bytes())
}

fn policy_set_hasher(
    generation: BootGenerationId,
    issuer: PermitIssuer,
    key: InvocationPolicySetKey,
    rule_count: usize,
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(POLICY_SET_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    match issuer {
        PermitIssuer::Assembler { assembly } => {
            hasher.update(&[0]);
            hasher.update(&assembly.raw().to_le_bytes());
        }
        PermitIssuer::BootServiceSet { generation } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
        }
    }
    for word in key.interface_id {
        hasher.update(&word.to_le_bytes());
    }
    hasher.update(&key.interface_revision.to_le_bytes());
    hasher.update(&key.operation_set_id.to_le_bytes());
    hasher.update(&key.invocation_policy_id.to_le_bytes());
    hasher.update(&(rule_count as u64).to_le_bytes());
    hasher
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capability::{TransferRequest, BUFFER_READ, BUFFER_READ_WRITE},
        invocation::{InvocationBudgetSet, InvocationRequest},
        lifecycle::AssemblyRevision,
    };
    use security::{Deadline, GrantBounds, GrantCeiling, GrantUseError, RevocationStamp};
    use shared::{
        block_service::BlockEndpointRequest,
        identity_service::{Query as IdentityQuery, Request as IdentityRequest},
        kernel_abi::{
            AbsoluteDeadline, HandleAttachment, InvocationDescriptorHeader, RawHandle,
            MAX_DESCRIPTOR_WORDS, MAX_INLINE_WORDS,
        },
        package_catalog_service::Request as PackageRequest,
        raw_store_service::RawStoreEndpointRequest,
    };

    fn generation() -> BootGenerationId {
        BootGenerationId::new(7).unwrap()
    }

    fn key() -> InvocationPolicySetKey {
        InvocationPolicySetKey::new([11, 12], 3, 17, 19)
    }

    fn publication() -> EndpointPublication {
        EndpointPublication {
            package_instance_id: [21, 0],
            workspace_id: [22, 0],
            interface_id: key().interface_id,
            interface_revision: key().interface_revision,
            operation_set_id: key().operation_set_id,
            invocation_policy_id: key().invocation_policy_id,
        }
    }

    fn decision(units: u64) -> InvocationPolicyDecision {
        InvocationPolicyDecision {
            operation_units: units,
            maximum_call_ticks: 100,
            reservation: InvocationBudgetSet::new(5, 1, 32, 1),
            per_origin_outstanding_limit: 4,
            per_origin_budget_limit: InvocationBudgetSet::new(20, 4, 128, 4),
            maximum_delegation_depth: 2,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        }
    }

    fn rule(operation: u32, attachment: bool) -> InvocationPolicyRule {
        let mut policies = InvocationPolicyRule::empty_attachments();
        if attachment {
            policies[0] = InvocationAttachmentPolicy::new(
                HandleType::File,
                TransferModeSet::MOVE.union(TransferModeSet::DELEGATE),
                Rights::from_bits(0b11),
                8,
                1,
            );
        }
        InvocationPolicyRule::new(
            OperationId(operation),
            InvokeMode::Start,
            InvocationCallKind::Own,
            1,
            2,
            0,
            1,
            attachment as u8,
            policies,
            decision(operation as u64),
        )
    }

    fn bulk_rule(operation: u32, disposition: BulkTerminalDisposition) -> InvocationPolicyRule {
        let mut policies = InvocationPolicyRule::empty_attachments();
        policies[0] = InvocationAttachmentPolicy::new(
            HandleType::Buffer,
            TransferModeSet::BORROW,
            BUFFER_READ_WRITE,
            8,
            0,
        );
        let mut decision = decision(operation as u64);
        decision.bulk_terminal_disposition = disposition;
        InvocationPolicyRule::new(
            OperationId(operation),
            InvokeMode::Start,
            InvocationCallKind::Own,
            1,
            2,
            0,
            1,
            1,
            policies,
            decision,
        )
    }

    fn request(operation: u32, attachment_count: u8) -> InvocationRequest {
        let mut inline = [0; MAX_INLINE_WORDS as usize];
        inline[0] = 9;
        InvocationRequest {
            expected_interface_revision: key().interface_revision,
            operation: OperationId(operation),
            inline_count: 1,
            inline,
            descriptor_word_count: 0,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachment_count,
        }
    }

    #[test]
    fn in_place_construction_publishes_one_empty_exact_generation_registry() {
        let mut storage = MaybeUninit::<InvocationPolicyRegistry<2, 4>>::uninit();
        InvocationPolicyRegistry::init_into(&mut storage, generation());
        // SAFETY: `init_into` initializes every field before returning.
        let registry = unsafe { storage.assume_init_ref() };
        assert_eq!(registry.generation(), generation());
        assert_eq!(registry.installed_sets(), 0);
        assert_eq!(registry.installed_rules(), 0);
        // SAFETY: the initialized value is dropped exactly once at the end of this test.
        unsafe { storage.assume_init_drop() };
    }

    #[test]
    fn complete_set_install_is_idempotent_and_conflict_is_immutable() {
        let mut registry = InvocationPolicyRegistry::<2, 4>::new(generation());
        let issuer = PermitIssuer::Assembler {
            assembly: AssemblyRevision::new(5).unwrap(),
        };
        let rules = [rule(1, false), rule(2, true)];
        let seal = registry.install_set(issuer, key(), &rules).unwrap();
        let repeated = registry.install_set(issuer, key(), &rules).unwrap();
        let profiles = [rules[0].profile(), rules[1].profile()];
        let producer_repeated = registry
            .install_profile_set(issuer, key(), &profiles)
            .unwrap();
        assert_eq!(seal, repeated);
        assert_eq!(seal, producer_repeated);
        assert_eq!(registry.installed_sets(), 1);
        assert_eq!(registry.installed_rules(), 2);
        registry.validate_seal(seal, issuer, publication()).unwrap();
        assert_eq!(
            registry.validate_seal(
                seal,
                PermitIssuer::BootServiceSet {
                    generation: generation(),
                },
                publication(),
            ),
            Err(InvocationPolicyRegistryError::Conflict)
        );

        let mut next_generation = InvocationPolicyRegistry::<1, 2>::new(
            BootGenerationId::new(generation().raw() + 1).unwrap(),
        );
        let next_seal = next_generation.install_set(issuer, key(), &rules).unwrap();
        assert_ne!(seal.digest(), next_seal.digest());

        let changed = [rule(1, false), rule(2, false)];
        assert_eq!(
            registry.install_set(issuer, key(), &changed),
            Err(InvocationPolicyRegistryError::Conflict)
        );
        assert_eq!(registry.installed_rules(), 2);
    }

    #[test]
    fn policy_set_digest_changes_with_bulk_terminal_disposition() {
        let issuer = PermitIssuer::Assembler {
            assembly: AssemblyRevision::new(5).unwrap(),
        };
        let return_rules = [bulk_rule(1, BulkTerminalDisposition::ReturnOnAnyTerminal)];
        let restore_rules = [bulk_rule(
            1,
            BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
        )];
        let mut return_registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        let mut restore_registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        let return_seal = return_registry
            .install_set(issuer, key(), &return_rules)
            .unwrap();
        let restore_seal = restore_registry
            .install_set(issuer, key(), &restore_rules)
            .unwrap();
        assert_ne!(return_seal.digest(), restore_seal.digest());
    }

    #[test]
    fn invalid_order_capacity_and_wrong_boot_generation_are_mutation_free() {
        let mut registry = InvocationPolicyRegistry::<1, 2>::new(generation());
        let issuer = PermitIssuer::BootServiceSet {
            generation: generation(),
        };
        assert_eq!(
            registry.install_set(issuer, key(), &[rule(2, false), rule(1, false)]),
            Err(InvocationPolicyRegistryError::InvalidSet)
        );
        assert_eq!(
            registry.install_set(
                PermitIssuer::BootServiceSet {
                    generation: BootGenerationId::new(8).unwrap(),
                },
                key(),
                &[rule(1, false)],
            ),
            Err(InvocationPolicyRegistryError::WrongGeneration)
        );
        assert_eq!(registry.installed_sets(), 0);
        assert_eq!(registry.installed_rules(), 0);

        registry
            .install_set(issuer, key(), &[rule(1, false), rule(2, false)])
            .unwrap();
        assert_eq!(
            registry.install_set(
                issuer,
                InvocationPolicySetKey::new([99, 0], 1, 1, 1),
                &[rule(3, false)],
            ),
            Err(InvocationPolicyRegistryError::CapacityExhausted)
        );
    }

    #[test]
    fn twenty_three_rule_sets_keep_the_original_sixteen_set_256_rule_pool() {
        extern crate std;
        use std::vec::Vec;
        use crate::boot_generation_ledger::{BOOT_GENERATION_POLICY_RULES, BOOT_GENERATION_POLICY_SETS};
        assert_eq!((BOOT_GENERATION_POLICY_SETS, BOOT_GENERATION_POLICY_RULES), (16, 256));
        let mut registry = InvocationPolicyRegistry::<BOOT_GENERATION_POLICY_SETS, BOOT_GENERATION_POLICY_RULES>::new(generation());
        let issuer = PermitIssuer::BootServiceSet { generation: generation() };
        let snapshot = |registry: &InvocationPolicyRegistry<BOOT_GENERATION_POLICY_SETS, BOOT_GENERATION_POLICY_RULES>| {
            (registry.generation, registry.set_count, registry.rule_count,
             registry.sets.map(|record| record.map(|r| (r.issuer, r.key, r.digest, r.first_rule, r.rule_count))),
             registry.rules)
        };
        let rules: Vec<_> = (1..=24).map(|operation| rule(operation, false)).collect();
        assert!(rules.iter().all(|rule| rule.is_well_formed()));
        assert!(rules.windows(2).all(|pair| pair[0].canonical_key() < pair[1].canonical_key()));
        let input_key = |n| InvocationPolicySetKey::new([n, 0], 3, 17, 19);
        let before = snapshot(&registry);
        assert_eq!(registry.install_set(issuer, input_key(1), &rules),
            Err(InvocationPolicyRegistryError::InvalidSet));
        assert_eq!(snapshot(&registry), before);
        let mut seals = Vec::new();
        for n in 1..=11 {
            seals.push(registry.install_set(issuer, input_key(n), &rules[..23]).unwrap());
        }
        assert_eq!((registry.installed_sets(), registry.installed_rules()), (11, 253));
        let before = snapshot(&registry);
        assert_eq!(registry.install_set(issuer, input_key(12), &rules[..23]),
            Err(InvocationPolicyRegistryError::CapacityExhausted));
        assert_eq!(snapshot(&registry), before);
        let mut changed = rules[..23].to_vec();
        changed[0].decision.operation_units += 1;
        assert_eq!(registry.install_set(issuer, input_key(1), &changed),
            Err(InvocationPolicyRegistryError::Conflict));
        assert_eq!(snapshot(&registry), before);
        registry.install_set(issuer, input_key(12), &rules[..3]).unwrap();
        assert_eq!((registry.installed_sets(), registry.installed_rules()), (12, 256));
        let full = snapshot(&registry);
        for (index, seal) in seals.iter().enumerate() {
            assert_eq!(registry.install_set(issuer, input_key(index as u64 + 1), &rules[..23]), Ok(*seal));
            assert_eq!(snapshot(&registry), full);
        }
        assert_eq!(registry.install_set(issuer, input_key(13), &rules[..1]),
            Err(InvocationPolicyRegistryError::CapacityExhausted));
        assert_eq!(snapshot(&registry), full);
    }

    #[test]
    fn invalid_bulk_shape_sets_are_rejected_without_registry_mutation() {
        let issuer = PermitIssuer::Assembler {
            assembly: AssemblyRevision::new(5).unwrap(),
        };

        let mut no_bulk_with_buffer = bulk_rule(1, BulkTerminalDisposition::ReturnOnAnyTerminal);
        no_bulk_with_buffer.decision.bulk_terminal_disposition = BulkTerminalDisposition::NoBulk;
        let mut registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        assert_eq!(
            registry.install_set(issuer, key(), &[no_bulk_with_buffer]),
            Err(InvocationPolicyRegistryError::InvalidSet)
        );
        assert_eq!(registry.installed_sets(), 0);
        assert_eq!(registry.installed_rules(), 0);

        let mut non_bulk_without_buffer = rule(1, false);
        non_bulk_without_buffer.decision.bulk_terminal_disposition =
            BulkTerminalDisposition::ReturnOnAnyTerminal;
        let profiles = [non_bulk_without_buffer.profile()];
        assert_eq!(
            registry.install_profile_set(issuer, key(), &profiles),
            Err(InvocationPolicyRegistryError::InvalidSet)
        );
        assert_eq!(registry.installed_sets(), 0);
        assert_eq!(registry.installed_rules(), 0);
    }

    #[test]
    fn no_bulk_control_buffer_policy_has_one_read_borrow_and_no_delegation() {
        let issuer = PermitIssuer::Assembler { assembly: AssemblyRevision::new(5).unwrap() };
        let mut control = bulk_rule(1, BulkTerminalDisposition::NoBulk);
        control.attachments[0].maximum_rights = crate::capability::BUFFER_READ;
        control.attachments[0].maximum_operation_budget = 0;
        control.attachments[0].maximum_delegation_depth = 0;
        assert!(control.profile().is_well_formed());
        let mut registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        registry.install_profile_set(issuer, key(), &[control.profile()]).unwrap();
        for invalid in 0..4 {
            let mut rule = control;
            match invalid {
                0 => rule.attachments[0].maximum_rights = crate::capability::BUFFER_READ_WRITE,
                1 => rule.attachments[0].maximum_operation_budget = 1,
                2 => rule.attachments[0].maximum_delegation_depth = 1,
                _ => rule.attachments[0].transfer_modes = TransferModeSet::MOVE,
            }
            assert!(!rule.profile().is_well_formed());
            let mut registry = InvocationPolicyRegistry::<1, 1>::new(generation());
            assert_eq!(registry.install_set(issuer, key(), &[rule]), Err(InvocationPolicyRegistryError::InvalidSet));
            assert_eq!(registry.installed_sets(), 0);
        }
    }

    #[test]
    fn lookup_enforces_shape_attachment_type_mode_and_grant_ceiling() {
        let mut registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        registry
            .install_set(
                PermitIssuer::Assembler {
                    assembly: AssemblyRevision::new(5).unwrap(),
                },
                key(),
                &[rule(2, true)],
            )
            .unwrap();
        let source = RawHandle::new(3, 1, HandleType::File).unwrap();
        let transfer = TransferRequest {
            source,
            mode: TransferMode::Delegate,
            requested: GrantBounds::new(Rights::from_bits(0b01), Deadline::new(10, 1), 8, 1),
        };
        let authorized = registry
            .authorize(
                publication(),
                request(2, 1),
                &[transfer],
                InvokeMode::Start,
                InvocationCallKind::Own,
            )
            .unwrap();
        assert_eq!(authorized.decision, decision(2));

        let excessive = TransferRequest {
            requested: GrantBounds::new(Rights::from_bits(0b100), Deadline::new(10, 1), 8, 1),
            ..transfer
        };
        assert_eq!(
            registry.authorize(
                publication(),
                request(2, 1),
                &[excessive],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            registry.authorize(
                publication(),
                request(2, 1),
                &[transfer],
                InvokeMode::Send,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn recorded_policy_observation_reuses_sealed_rule_without_attachment_facts() {
        let mut registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        registry
            .install_set(
                PermitIssuer::Assembler {
                    assembly: AssemblyRevision::new(5).unwrap(),
                },
                key(),
                &[bulk_rule(7, BulkTerminalDisposition::ReturnOnAnyTerminal)],
            )
            .unwrap();
        let source = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        let transfer = TransferRequest {
            source,
            mode: TransferMode::Borrow,
            requested: GrantBounds::new(BUFFER_READ_WRITE, Deadline::new(8, 1), 0, 0),
        };
        let full = registry
            .authorize(
                publication(),
                request(7, 1),
                &[transfer],
                InvokeMode::Start,
                InvocationCallKind::Own,
            )
            .unwrap();
        assert_eq!(
            registry.authorize(
                publication(),
                request(7, 1),
                &[],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            registry.authorize(
                publication(),
                request(7, 1),
                &[TransferRequest {
                    mode: TransferMode::Move,
                    ..transfer
                }],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let observed = registry
            .authorize_recorded(
                publication(),
                request(7, 1),
                InvokeMode::Start,
                InvocationCallKind::Own,
            )
            .unwrap();
        assert_eq!(observed, full);
        assert_ne!(
            observed.policy_set_digest,
            PolicySetDigest::from_authority([0; 32])
        );
        let mut changed_registry = InvocationPolicyRegistry::<1, 1>::new(generation());
        changed_registry
            .install_set(
                PermitIssuer::Assembler {
                    assembly: AssemblyRevision::new(5).unwrap(),
                },
                key(),
                &[bulk_rule(
                    7,
                    BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
                )],
            )
            .unwrap();
        let changed = changed_registry
            .authorize_recorded(
                publication(),
                request(7, 1),
                InvokeMode::Start,
                InvocationCallKind::Own,
            )
            .unwrap();
        assert_ne!(
            observed.policy_set_digest, changed.policy_set_digest,
            "the terminal caller must reject a changed sealed policy digest"
        );

        assert_eq!(
            registry.authorize_recorded(
                publication(),
                request(99, 1),
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            registry.authorize_recorded(
                publication(),
                request(7, 1),
                InvokeMode::Send,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        let mut wrong_interface = request(7, 1);
        wrong_interface.expected_interface_revision += 1;
        assert_eq!(
            registry.authorize_recorded(
                publication(),
                wrong_interface,
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_descriptor = request(7, 1);
        wrong_descriptor.descriptor_word_count = 2;
        assert_eq!(
            registry.authorize_recorded(
                publication(),
                wrong_descriptor,
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            registry.authorize_recorded(
                publication(),
                request(7, 0),
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn qemu_block_io_descriptor_budget_matches_policy_and_source_grant() {
        let policy = &packaging::qemu_virt_m1_c3::BLOCK_DRIVER_SERVICE_ENDPOINT_POLICY;
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(40, 7);
        let now = Deadline::new(20, 7);
        let revocation = RevocationStamp::new(5, 11);
        let parent = GrantCeiling::new(
            GrantBounds::new(BUFFER_READ_WRITE, Deadline::new(50, 7), 1, 1),
            revocation,
        );

        for endpoint_request in [
            BlockEndpointRequest::read(12, 2, 4096, buffer).unwrap(),
            BlockEndpointRequest::write(12, 2, 4096, buffer).unwrap(),
        ] {
            let encoded = endpoint_request.encode_buffer_descriptor(deadline).unwrap();
            let attachment_offset =
                InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>();
            let mut attachment_bytes = [0; HandleAttachment::BYTE_LEN];
            attachment_bytes.copy_from_slice(&encoded[attachment_offset..]);
            let transfer =
                TransferRequest::from_wire(HandleAttachment::from_le_bytes(attachment_bytes))
                    .unwrap();
            let profile = policy
                .rules
                .iter()
                .copied()
                .find(|profile| profile.operation == endpoint_request.operation())
                .unwrap();
            let attachment_policy =
                InvocationAttachmentPolicy::from_profile(profile.attachments[0]);
            assert!(attachment_policy.admits(transfer));

            let restricted = parent.restrict(transfer.requested).unwrap();
            assert_eq!(restricted.permits(BUFFER_READ, now, 1, revocation), Ok(()));

            let old_wire = TransferRequest {
                requested: GrantBounds::new(
                    transfer.requested.rights,
                    transfer.requested.deadline,
                    0,
                    transfer.requested.delegation_depth,
                ),
                ..transfer
            };
            assert_eq!(
                parent.restrict(old_wire.requested).unwrap().permits(
                    BUFFER_READ,
                    now,
                    1,
                    revocation
                ),
                Err(GrantUseError::BudgetExceeded)
            );

            let excessive = TransferRequest {
                requested: GrantBounds::new(
                    transfer.requested.rights,
                    transfer.requested.deadline,
                    2,
                    transfer.requested.delegation_depth,
                ),
                ..transfer
            };
            assert!(!attachment_policy.admits(excessive));
        }
    }

    /// Read the one positional attachment back through the header offsets, so a wider descriptor
    /// cannot silently shift which bytes the budget assertions below examine.
    fn encoded_attachment(descriptor: &[u8]) -> HandleAttachment {
        let header = InvocationDescriptorHeader::from_le_bytes(
            descriptor[..InvocationDescriptorHeader::BYTE_LEN]
                .try_into()
                .unwrap(),
        );
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.attachment_count, 1);
        let offset = header.attachments_offset as usize;
        HandleAttachment::from_le_bytes(
            descriptor[offset..offset + HandleAttachment::BYTE_LEN]
                .try_into()
                .unwrap(),
        )
    }

    /// One provider-side Borrow attachment must sit exactly on its Endpoint policy ceiling and
    /// inside the parent MM grant: the live wire ceiling is admitted and then satisfies
    /// DescribeLocalWindow's `permits(BUFFER_READ, now, 1, ..)`, an old 0 ceiling is admitted but
    /// then fails with `BudgetExceeded`, and 2 is not a policy shape at all. `restrict` must copy
    /// the requested ceiling into the minted Borrow grant, not widen it.
    fn assert_borrow_ceiling(
        rules: &[InvocationPolicyRuleProfile],
        operation: OperationId,
        wire: HandleAttachment,
    ) {
        let now = Deadline::new(20, 7);
        let revocation = RevocationStamp::new(5, 11);
        let parent = GrantCeiling::new(
            GrantBounds::new(BUFFER_READ_WRITE, Deadline::new(50, 7), 1, 1),
            revocation,
        );
        let transfer = TransferRequest::from_wire(wire).unwrap();
        let profile = rules
            .iter()
            .copied()
            .find(|profile| profile.operation == operation)
            .unwrap();
        let attachment_policy = InvocationAttachmentPolicy::from_profile(profile.attachments[0]);
        assert!(attachment_policy.admits(transfer));

        let restricted = parent.restrict(transfer.requested).unwrap();
        assert_eq!(restricted.permits(BUFFER_READ, now, 1, revocation), Ok(()));

        let old_wire = TransferRequest {
            requested: GrantBounds::new(
                transfer.requested.rights,
                transfer.requested.deadline,
                0,
                transfer.requested.delegation_depth,
            ),
            ..transfer
        };
        assert_eq!(
            parent
                .restrict(old_wire.requested)
                .unwrap()
                .permits(BUFFER_READ, now, 1, revocation),
            Err(GrantUseError::BudgetExceeded)
        );

        let excessive = TransferRequest {
            requested: GrantBounds::new(
                transfer.requested.rights,
                transfer.requested.deadline,
                2,
                transfer.requested.delegation_depth,
            ),
            ..transfer
        };
        assert!(!attachment_policy.admits(excessive));
    }

    #[test]
    fn qemu_raw_store_descriptor_budget_matches_policy_and_source_grant() {
        let rules = &packaging::qemu_virt_m1_c3::RAW_STORE_SERVICE_INVOCATION_RULES;
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(40, 7);

        for request in [
            RawStoreEndpointRequest::DescribeSession {
                buffer_offset: 4096,
                buffer,
            },
            RawStoreEndpointRequest::ReadObjectRange {
                object_id: [1, 2, 3, 4],
                object_offset: 0,
                requested_bytes: 512,
                buffer_offset: 4096,
                buffer,
            },
            RawStoreEndpointRequest::ReadRef {
                ref_key: [5, 6, 7, 8],
                buffer_offset: 4096,
                buffer,
            },
            RawStoreEndpointRequest::WriteObjectChunk {
                operation_id: 7,
                object_offset: 0,
                chunk_bytes: 512,
                buffer_offset: 4096,
                buffer,
            },
        ] {
            let encoded = request.encode_buffer_descriptor(deadline).unwrap();
            assert_borrow_ceiling(rules, request.operation(), encoded_attachment(&encoded));
        }
    }

    #[test]
    fn qemu_package_descriptor_budget_matches_policy_and_source_grant() {
        let rules = &shared::system_boot::PACKAGE_INVOCATION_RULES;
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(40, 7);

        for request in [
            PackageRequest::DescribeCatalog {
                buffer_offset: 4096,
                buffer,
            },
            PackageRequest::ReadCatalogRange {
                catalog_offset: 0,
                requested_bytes: 512,
                buffer_offset: 4096,
                buffer,
            },
        ] {
            let mut output = [0; shared::package_catalog_service::MAX_DESCRIPTOR_BYTES];
            let total = request.encode_descriptor(deadline, &mut output).unwrap();
            assert_borrow_ceiling(
                rules,
                request.operation(),
                encoded_attachment(&output[..total]),
            );
        }
    }

    #[test]
    fn qemu_identity_descriptor_budget_matches_policy_and_source_grant() {
        let rules = &shared::system_boot::IDENTITY_INVOCATION_RULES;
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(40, 7);

        for request in [
            IdentityRequest {
                query: IdentityQuery::DescribeRecovery,
                buffer_offset: 4096,
                buffer,
            },
            IdentityRequest {
                query: IdentityQuery::ResolveCreation { event: [1; 32] },
                buffer_offset: 4096,
                buffer,
            },
        ] {
            let mut output = [0; shared::identity_service::MAX_DESCRIPTOR_BYTES];
            let total = request.encode_descriptor(deadline, &mut output).unwrap();
            assert_borrow_ceiling(
                rules,
                request.operation(),
                encoded_attachment(&output[..total]),
            );
        }
    }
}
