//! Machine-selected ordinary source input. This codec grants no launch authority.
//! The root image/profile authenticate its provenance; RawStore authenticates domain reads.

use crate::{
    native_action::{DeploymentRealm, NativeActionReference, BYTES as ACTION_BYTES},
    raw_store::{RawStoreDomainId, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES},
    resource_policy::ResourceLimits,
    startup_abi::EntryContractId,
    workspace_policy::{WorkspacePolicy, MAX_BYTES as OWNER_MAX_BYTES},
};

const OWNER_LENGTH_OFFSET: usize = 272;
const OWNER_OFFSET: usize = 280;
const OWNER_END: usize = (OWNER_OFFSET + OWNER_MAX_BYTES + 7) / 8 * 8;
const COMPOSITION_OFFSET: usize = OWNER_END;
pub const BYTES: usize = COMPOSITION_OFFSET + 40;
pub const MAX_SOURCE_BYTES: usize = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize;
const MAGIC: &[u8; 8] = b"SOSBSRC3";
// Independent approval of the complete local SYSTEM Native window, every canonical package
// scoped to owner.workspace/user=None, and complete empty state/external declaration sets.
const LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL: u16 = 1;
const ACTION_OFFSET: usize = 64;
const LIMITS_OFFSET: usize = ACTION_OFFSET + ACTION_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Scope,
    Action,
    EntryContract,
    Resources,
    OwnerPolicy,
    Composition,
    Source,
}

/// Immutable data from the independently checked machine input, not an Assembly or grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootNativeSourceSelection {
    bytes: [u8; BYTES],
    domain: RawStoreDomainId,
}

impl BootNativeSourceSelection {
    /// `complete_selection_id` is the original RawStore ObjectId of complete SOSNSEL2 bytes.
    /// The independent machine approves their participant coverage and the scope/empty sets
    /// above. Parsing and equal owner SOSWSEL2 bytes cannot establish those obligations.
    pub fn new(
        owner: WorkspacePolicy<'_>,
        workspace_generation: u32,
        domain: RawStoreDomainId,
        source_bytes: u64,
        action: NativeActionReference<'_>,
        entry_contract: EntryContractId,
        limits: ResourceLimits,
        complete_selection_id: [u8; 32],
    ) -> Result<Self, Error> {
        let mut bytes = [0; BYTES];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..10].copy_from_slice(&3u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
        bytes[16..24].copy_from_slice(&owner.workspace.to_le_bytes());
        bytes[24..28].copy_from_slice(&workspace_generation.to_le_bytes());
        bytes[32..40].copy_from_slice(&domain.raw().to_le_bytes());
        bytes[40..48].copy_from_slice(&source_bytes.to_le_bytes());
        bytes[48..64].copy_from_slice(&entry_contract.bytes());
        action
            .encode_into(&mut bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .map_err(|_| Error::Action)?;
        let words = [
            limits.period_ns,
            limits.cpu_time_ns,
            limits.io_bytes,
            limits.virtual_pages,
            limits.preserve_pages,
            limits.resident_pages,
            limits.io_queue_entries,
            limits.processes,
            limits.threads,
            limits.handle_entries,
            limits.inbound_invocations,
        ];
        for (index, word) in words.into_iter().enumerate() {
            let start = LIMITS_OFFSET + index * 8;
            bytes[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        let owner_length = owner
            .encode_into(&mut bytes[OWNER_OFFSET..OWNER_END])
            .map_err(|_| Error::OwnerPolicy)?;
        bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
            .copy_from_slice(&(owner_length as u16).to_le_bytes());
        bytes[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
            .copy_from_slice(&LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL.to_le_bytes());
        bytes[COMPOSITION_OFFSET + 8..].copy_from_slice(&complete_selection_id);
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || bytes[8..10] != 3u16.to_le_bytes()
            || bytes[10..12] != (BYTES as u16).to_le_bytes()
            || bytes[12..16].iter().any(|b| *b != 0)
            || bytes[28..32].iter().any(|b| *b != 0)
            || bytes[264..OWNER_LENGTH_OFFSET].iter().any(|b| *b != 0)
            || bytes[OWNER_LENGTH_OFFSET + 2..OWNER_OFFSET]
                .iter()
                .any(|b| *b != 0)
            || bytes[COMPOSITION_OFFSET + 2..COMPOSITION_OFFSET + 8]
                .iter()
                .any(|b| *b != 0)
        {
            return Err(Error::Format);
        }
        let owner_length = u16::from_le_bytes(
            bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
                .try_into()
                .unwrap(),
        ) as usize;
        if owner_length > OWNER_MAX_BYTES
            || bytes[OWNER_OFFSET + owner_length..OWNER_END]
                .iter()
                .any(|b| *b != 0)
        {
            return Err(Error::Format);
        }
        if bytes[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
            != LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL.to_le_bytes()
            || bytes[COMPOSITION_OFFSET + 8..].iter().all(|b| *b == 0)
        {
            return Err(Error::Composition);
        }
        let domain = RawStoreDomainId::new(word(bytes, 32)).ok_or(Error::Scope)?;
        if word(bytes, 16) == 0
            || u32::from_le_bytes(bytes[24..28].try_into().unwrap()) == 0
            || !(8..=RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES).contains(&word(bytes, 40))
        {
            return Err(Error::Scope);
        }
        let action = NativeActionReference::parse(&bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .map_err(|_| Error::Action)?;
        if action.realm != DeploymentRealm::System {
            return Err(Error::Action);
        }
        EntryContractId::new(bytes[48..64].try_into().unwrap()).ok_or(Error::EntryContract)?;
        let result = Self {
            bytes: bytes.try_into().unwrap(),
            domain,
        };
        let limits = result.limits();
        if !limits.is_well_formed()
            || !limits.memory_page_limits().is_well_formed()
            || limits.processes == 0
            || limits.threads == 0
        {
            return Err(Error::Resources);
        }
        let owner = WorkspacePolicy::parse(&bytes[OWNER_OFFSET..OWNER_OFFSET + owner_length])
            .map_err(|_| Error::OwnerPolicy)?;
        if owner.workspace != result.workspace()
            || !crate::native_action::valid_declaration_key(owner.assembler_deployment)
            || !owner.limits.is_well_formed()
            || !owner.limits.memory_page_limits().is_well_formed()
        {
            return Err(Error::OwnerPolicy);
        }
        if !limits.fits_within(owner.limits) {
            return Err(Error::Resources);
        }
        Ok(result)
    }

    pub const fn to_bytes(self) -> [u8; BYTES] {
        self.bytes
    }
    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }
    pub fn workspace(self) -> u64 {
        word(&self.bytes, 16)
    }
    pub fn workspace_generation(self) -> u32 {
        u32::from_le_bytes(self.bytes[24..28].try_into().unwrap())
    }
    pub fn source_bytes(self) -> u64 {
        word(&self.bytes, 40)
    }
    pub fn complete_selection_id(self) -> [u8; 32] {
        self.bytes[COMPOSITION_OFFSET + 8..].try_into().unwrap()
    }

    /// Compare a complete window reconstructed by the original joint checkers. Coverage and
    /// scoped empty-set approval come from the independent machine input, not this digest.
    #[cfg(feature = "package-format")]
    pub fn check_complete_selection(&self, bytes: &[u8]) -> Result<(), Error> {
        if !bytes.starts_with(b"SOSNSEL2")
            || crate::raw_store::raw_store_object_id(bytes) != self.complete_selection_id()
        {
            return Err(Error::Composition);
        }
        Ok(())
    }
    pub fn action(&self) -> NativeActionReference<'_> {
        NativeActionReference::parse(&self.bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .expect("selection construction validated its sole Action codec")
    }
    pub fn entry_contract(self) -> EntryContractId {
        EntryContractId::new(self.bytes[48..64].try_into().unwrap())
            .expect("selection construction validated its EntryContract")
    }
    pub fn limits(self) -> ResourceLimits {
        let w = |index: usize| word(&self.bytes, LIMITS_OFFSET + index * 8);
        ResourceLimits {
            period_ns: w(0),
            cpu_time_ns: w(1),
            io_bytes: w(2),
            virtual_pages: w(3),
            preserve_pages: w(4),
            resident_pages: w(5),
            io_queue_entries: w(6),
            processes: w(7),
            threads: w(8),
            handle_entries: w(9),
            inbound_invocations: w(10),
        }
    }

    /// Complete workspace policy, separate from selected instance limits. Approval comes from
    /// the caller's independent machine/Profile/RootImage binding, never from parsing alone.
    pub fn owner_policy(&self) -> WorkspacePolicy<'_> {
        let length = u16::from_le_bytes(
            self.bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
                .try_into()
                .unwrap(),
        ) as usize;
        WorkspacePolicy::parse(&self.bytes[OWNER_OFFSET..OWNER_OFFSET + length])
            .expect("selection construction validated its original owner codec")
    }

    /// Compare actual bytes and their complete owner row with independent machine inputs.
    /// The owner uses the same canonical codec as the original selection checker, without
    /// allocating. This does not reconstruct the composition or authorize the named Action.
    #[cfg(feature = "package-format")]
    pub fn check_source(&self, source: &[u8]) -> Result<(), Error> {
        if source.len() as u64 != self.source_bytes() || !source.starts_with(b"SOSWSEL2") {
            return Err(Error::Source);
        }
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(source);
        if hash.finalize().as_bytes() != &self.action().source_object_id {
            return Err(Error::Source);
        }
        let (owner, _) = WorkspacePolicy::parse_prefix(&source[8..]).map_err(|_| Error::Source)?;
        if owner != self.owner_policy() {
            return Err(Error::Source);
        }
        Ok(())
    }

    /// One direct immutable input retention root in the original assembler business domain.
    /// This key does not retain the package closure recursively or become an AssemblyHead.
    #[cfg(feature = "package-format")]
    pub fn retention_ref_key(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Boot Native Source Retention v1\0");
        hash.update(&self.action().source_object_id);
        *hash.finalize().as_bytes()
    }
}

fn word(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::native_action::NativeActionReference;

    fn limits() -> ResourceLimits {
        ResourceLimits {
            period_ns: 1,
            cpu_time_ns: 1,
            io_bytes: 0,
            virtual_pages: 1,
            preserve_pages: 1,
            resident_pages: 1,
            io_queue_entries: 0,
            processes: 1,
            threads: 1,
            handle_entries: 0,
            inbound_invocations: 0,
        }
    }

    fn action(source_object_id: [u8; 32]) -> NativeActionReference<'static> {
        NativeActionReference {
            source_object_id,
            realm: DeploymentRealm::System,
            name: "run",
        }
    }

    fn owner() -> WorkspacePolicy<'static> {
        WorkspacePolicy {
            workspace: 1,
            isolation: crate::workspace_policy::WorkspaceIsolation::VirtualMachine,
            assembler_deployment: "assembler",
            limits: ResourceLimits {
                virtual_pages: 16,
                preserve_pages: 16,
                resident_pages: 16,
                ..limits()
            },
        }
    }

    fn selection() -> BootNativeSourceSelection {
        BootNativeSourceSelection::new(
            owner(),
            1,
            RawStoreDomainId::new(4).unwrap(),
            8,
            action([0x5a; 32]),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
            [0x66; 32],
        )
        .unwrap()
    }

    #[test]
    fn canonical_codec_roundtrips_and_rejects_bad_framing_and_scope() {
        let expected = selection();
        let bytes = expected.to_bytes();
        assert_eq!(BootNativeSourceSelection::parse(&bytes), Ok(expected));
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..BYTES - 1]),
            Err(Error::Format)
        );
        let mut extra = bytes.to_vec();
        extra.push(0);
        assert_eq!(BootNativeSourceSelection::parse(&extra), Err(Error::Format));

        for (offset, value) in [(0, b'X'), (12, 1), (28, 1), (264, 1)] {
            let mut malformed = bytes;
            malformed[offset] = value;
            assert_eq!(
                BootNativeSourceSelection::parse(&malformed),
                Err(Error::Format)
            );
        }
        let mut zero_workspace = bytes;
        zero_workspace[16..24].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_workspace),
            Err(Error::Scope)
        );
        let mut zero_generation = bytes;
        zero_generation[24..28].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_generation),
            Err(Error::Scope)
        );
        let mut zero_domain = bytes;
        zero_domain[32..40].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_domain),
            Err(Error::Scope)
        );
        let mut internal_domain = bytes;
        internal_domain[32..40].copy_from_slice(
            &(crate::raw_store::RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT).to_le_bytes(),
        );
        assert_eq!(
            BootNativeSourceSelection::parse(&internal_domain),
            Err(Error::Scope)
        );
        let mut short_source = bytes;
        short_source[40..48].copy_from_slice(&7u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&short_source),
            Err(Error::Scope)
        );
        assert_eq!(
            BootNativeSourceSelection::new(
                owner(),
                1,
                RawStoreDomainId::new(4).unwrap(),
                MAX_SOURCE_BYTES as u64 + 1,
                action([0x5a; 32]),
                EntryContractId::new([0x61; 16]).unwrap(),
                limits(),
                [0x66; 32],
            ),
            Err(Error::Scope)
        );
    }

    #[test]
    fn canonical_codec_rejects_non_system_action_empty_entry_and_resource_overflow() {
        let bytes = selection().to_bytes();
        let mut wrong_realm = bytes;
        wrong_realm[ACTION_OFFSET + 32] = 2;
        wrong_realm[ACTION_OFFSET + 40..ACTION_OFFSET + 48].copy_from_slice(&11u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&wrong_realm),
            Err(Error::Action)
        );
        let mut bad_action = bytes;
        bad_action[ACTION_OFFSET + 32] = 9;
        assert_eq!(
            BootNativeSourceSelection::parse(&bad_action),
            Err(Error::Action)
        );
        let mut reserved_action = bytes;
        reserved_action[ACTION_OFFSET + 34] = 1;
        assert_eq!(
            BootNativeSourceSelection::parse(&reserved_action),
            Err(Error::Action)
        );

        let mut empty_entry = bytes;
        empty_entry[48..64].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&empty_entry),
            Err(Error::EntryContract)
        );

        let mut page_overflow = bytes;
        let virtual_pages_at = LIMITS_OFFSET + 3 * 8;
        page_overflow[virtual_pages_at..virtual_pages_at + 8]
            .copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&page_overflow),
            Err(Error::Resources)
        );
        let mut no_process = bytes;
        let processes_at = LIMITS_OFFSET + 7 * 8;
        no_process[processes_at..processes_at + 8].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&no_process),
            Err(Error::Resources)
        );
        let mut no_threads = bytes;
        let threads_at = LIMITS_OFFSET + 8 * 8;
        no_threads[threads_at..threads_at + 8].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&no_threads),
            Err(Error::Resources)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn source_check_requires_exact_length_magic_and_content_identity() {
        let mut source = std::vec![0; 8 + OWNER_MAX_BYTES];
        source[..8].copy_from_slice(b"SOSWSEL2");
        let length = owner().encode_into(&mut source[8..]).unwrap();
        source.truncate(8 + length);
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&source);
        let selection = BootNativeSourceSelection::new(
            owner(),
            1,
            RawStoreDomainId::new(4).unwrap(),
            source.len() as u64,
            action(*hash.finalize().as_bytes()),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
            [0x66; 32],
        )
        .unwrap();
        selection.check_source(&source).unwrap();

        source[7] ^= 1;
        assert_eq!(selection.check_source(&source), Err(Error::Source));
        source[7] ^= 1;
        assert_eq!(selection.check_source(&source[..7]), Err(Error::Source));
        source[0] ^= 1;
        assert_eq!(selection.check_source(&source), Err(Error::Source));
    }

    #[test]
    fn complete_owner_roundtrips_separately_and_old_or_malformed_selector_is_rejected() {
        let selection = selection();
        assert_eq!(BYTES, 496);
        assert_eq!(selection.owner_policy(), owner());
        assert_eq!(selection.complete_selection_id(), [0x66; 32]);
        assert_ne!(selection.owner_policy().limits, selection.limits());
        let bytes = selection.to_bytes();
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..OWNER_END]),
            Err(Error::Format)
        );
        let mut old = bytes;
        old[..8].copy_from_slice(b"SOSBSRC2");
        old[8..10].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(BootNativeSourceSelection::parse(&old), Err(Error::Format));
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..272]),
            Err(Error::Format)
        );
        for offset in [274, 279, OWNER_END - 1] {
            let mut invalid = bytes;
            invalid[offset] = 1;
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Format)
            );
        }
        let mut wrong_workspace = bytes;
        wrong_workspace[OWNER_OFFSET..OWNER_OFFSET + 8].copy_from_slice(&2u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&wrong_workspace),
            Err(Error::OwnerPolicy)
        );
        let mut excess = bytes;
        excess[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
            .copy_from_slice(&((OWNER_MAX_BYTES + 1) as u16).to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&excess),
            Err(Error::Format)
        );
        let mut missing = bytes;
        missing[OWNER_LENGTH_OFFSET..OWNER_END].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&missing),
            Err(Error::OwnerPolicy)
        );
    }

    #[test]
    fn complete_composition_kind_pin_and_reserved_bytes_are_required() {
        let bytes = selection().to_bytes();
        for kind in [0u16, 2, u16::MAX] {
            let mut invalid = bytes;
            invalid[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
                .copy_from_slice(&kind.to_le_bytes());
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Composition)
            );
        }
        for offset in COMPOSITION_OFFSET + 2..COMPOSITION_OFFSET + 8 {
            let mut invalid = bytes;
            invalid[offset] = 1;
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Format)
            );
        }
        let mut invalid = bytes;
        invalid[COMPOSITION_OFFSET + 8..].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&invalid),
            Err(Error::Composition)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn complete_window_pin_is_separate_from_owner_source_object_id() {
        let window = b"SOSNSEL2complete checked window";
        let base = selection();
        let selected = BootNativeSourceSelection::new(
            base.owner_policy(),
            base.workspace_generation(),
            base.domain(),
            base.source_bytes(),
            base.action(),
            base.entry_contract(),
            base.limits(),
            crate::raw_store::raw_store_object_id(window),
        )
        .unwrap();
        assert_eq!(selected.check_complete_selection(window), Ok(()));
        assert_eq!(
            selected.action().source_object_id,
            base.action().source_object_id
        );
        assert_eq!(
            selected.check_complete_selection(b"SOSWSEL2complete checked window"),
            Err(Error::Composition)
        );
        assert_eq!(
            selected.check_complete_selection(b"SOSNSEL2different complete window"),
            Err(Error::Composition)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn source_owner_mismatch_is_rejected_even_with_exact_machine_object_pin() {
        use crate::workspace_policy::WorkspaceIsolation;
        let expected = owner();
        let mut variants = std::vec![
            WorkspacePolicy {
                workspace: 2,
                ..expected
            },
            WorkspacePolicy {
                isolation: WorkspaceIsolation::TrustedSandbox,
                ..expected
            },
            WorkspacePolicy {
                assembler_deployment: "other-assembler",
                ..expected
            },
        ];
        for index in 0..11 {
            let mut limits = expected.limits;
            match index {
                0 => limits.period_ns += 1,
                1 => limits.cpu_time_ns += 1,
                2 => limits.io_bytes += 1,
                3 => limits.virtual_pages += 1,
                4 => limits.preserve_pages += 1,
                5 => limits.resident_pages += 1,
                6 => limits.io_queue_entries += 1,
                7 => limits.processes += 1,
                8 => limits.threads += 1,
                9 => limits.handle_entries += 1,
                10 => limits.inbound_invocations += 1,
                _ => unreachable!(),
            }
            variants.push(WorkspacePolicy { limits, ..expected });
        }
        for actual in variants {
            let mut source = std::vec![0; 8 + OWNER_MAX_BYTES];
            source[..8].copy_from_slice(b"SOSWSEL2");
            let length = actual.encode_into(&mut source[8..]).unwrap();
            source.truncate(8 + length);
            let mut hash = blake3::Hasher::new();
            hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
            hash.update(&source);
            let selection = BootNativeSourceSelection::new(
                expected,
                1,
                RawStoreDomainId::new(4).unwrap(),
                source.len() as u64,
                action(*hash.finalize().as_bytes()),
                EntryContractId::new([0x61; 16]).unwrap(),
                limits(),
                [0x66; 32],
            )
            .unwrap();
            assert_eq!(
                selection.check_source(&source),
                Err(Error::Source),
                "{actual:?}"
            );
            // Matching the independent owner accepts the same bytes and pin; this remains
            // only an owner-prefix check, not a complete composition check.
            let matching = BootNativeSourceSelection::new(
                actual,
                1,
                selection.domain(),
                selection.source_bytes(),
                selection.action(),
                selection.entry_contract(),
                ResourceLimits {
                    period_ns: actual.limits.period_ns,
                    ..selection.limits()
                },
                [0x66; 32],
            )
            .unwrap();
            matching.check_source(&source).unwrap();
        }
    }

    #[test]
    fn selector_rejects_invalid_owner_and_selected_resources_outside_owner() {
        let source = selection();
        for key in ["", ".", "..", "bad/key", "bad\\key"] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    WorkspacePolicy {
                        assembler_deployment: key,
                        ..owner()
                    },
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    source.limits(),
                    [0x66; 32],
                ),
                Err(Error::OwnerPolicy)
            );
        }
        for owner_limits in [
            ResourceLimits {
                period_ns: 0,
                ..owner().limits
            },
            ResourceLimits {
                virtual_pages: u64::MAX,
                ..owner().limits
            },
        ] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    WorkspacePolicy {
                        limits: owner_limits,
                        ..owner()
                    },
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    source.limits(),
                    [0x66; 32],
                ),
                Err(Error::OwnerPolicy)
            );
        }
        for limits in [
            ResourceLimits {
                period_ns: 2,
                ..source.limits()
            },
            ResourceLimits {
                virtual_pages: 17,
                ..source.limits()
            },
        ] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    owner(),
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    limits,
                    [0x66; 32],
                ),
                Err(Error::Resources)
            );
        }
    }
}
