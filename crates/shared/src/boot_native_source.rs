//! Machine-selected ordinary source input. This codec grants no launch authority.
//! The root image/profile authenticate its provenance; RawStore authenticates domain reads.

use crate::{
    native_action::{DeploymentRealm, NativeActionReference, BYTES as ACTION_BYTES},
    raw_store::{RawStoreDomainId, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES},
    resource_policy::ResourceLimits,
    startup_abi::EntryContractId,
};

pub const BYTES: usize = 272;
pub const MAX_SOURCE_BYTES: usize = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize;
const MAGIC: &[u8; 8] = b"SOSBSRC1";
const ACTION_OFFSET: usize = 64;
const LIMITS_OFFSET: usize = ACTION_OFFSET + ACTION_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Scope,
    Action,
    EntryContract,
    Resources,
    Source,
}

/// Immutable data from the independently checked machine input, not an Assembly or grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootNativeSourceSelection {
    bytes: [u8; BYTES],
    domain: RawStoreDomainId,
}

impl BootNativeSourceSelection {
    pub fn new(
        workspace: u64,
        workspace_generation: u32,
        domain: RawStoreDomainId,
        source_bytes: u64,
        action: NativeActionReference<'_>,
        entry_contract: EntryContractId,
        limits: ResourceLimits,
    ) -> Result<Self, Error> {
        let mut bytes = [0; BYTES];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
        bytes[16..24].copy_from_slice(&workspace.to_le_bytes());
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
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (BYTES as u16).to_le_bytes()
            || bytes[12..16].iter().any(|b| *b != 0)
            || bytes[28..32].iter().any(|b| *b != 0)
            || bytes[264..].iter().any(|b| *b != 0)
        {
            return Err(Error::Format);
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

    /// Compare actual bytes with the independent machine pin. This does not reconstruct an
    /// Assembly, authenticate a Package closure, or authorize the named Action.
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

    fn selection() -> BootNativeSourceSelection {
        BootNativeSourceSelection::new(
            1,
            1,
            RawStoreDomainId::new(4).unwrap(),
            8,
            action([0x5a; 32]),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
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
                1,
                1,
                RawStoreDomainId::new(4).unwrap(),
                MAX_SOURCE_BYTES as u64 + 1,
                action([0x5a; 32]),
                EntryContractId::new([0x61; 16]).unwrap(),
                limits(),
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
        let mut source = *b"SOSWSEL2";
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&source);
        let selection = BootNativeSourceSelection::new(
            1,
            1,
            RawStoreDomainId::new(4).unwrap(),
            source.len() as u64,
            action(*hash.finalize().as_bytes()),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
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
}
