//! Authority-free codec for immutable loader configuration and assembler selection facts.
//!
//! The configuration record stores opaque loader payload bytes and declared raw dependencies.
//! Those dependencies are not an approved source closure or retention proof. Selection records
//! are data only; their publication, CAS, operation receipts, grants, and object retention remain
//! with the owning assembler and existing RawStore authorities.

use crate::native_action::{
    DeploymentRealm, NativeTargetReference, TARGET_BYTES as NATIVE_TARGET_REFERENCE_BYTES,
};
use crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES;

pub const CONFIGURATION_MAGIC: [u8; 8] = *b"SOSBCF02";
pub const CONFIGURATION_VERSION: u16 = 2;
pub const CONFIGURATION_HEADER_BYTES: usize = 192;
pub const MAX_CONFIGURATION_BYTES: usize = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize;

pub const SELECTION_MAGIC: [u8; 8] = *b"SOSBSL01";
pub const SELECTION_VERSION: u16 = 1;
pub const SELECTION_BYTES: usize = 128;

const LOADER_REFERENCE_OFFSET: usize = 32;
const LOADER_REFERENCE_END: usize = LOADER_REFERENCE_OFFSET + NATIVE_TARGET_REFERENCE_BYTES;
const DEPENDENCY_COUNT_OFFSET: usize = 176;
const PAYLOAD_LENGTH_OFFSET: usize = 180;
const CONFIG_RESERVED_OFFSET: usize = 184;
const SELECTION_STORE_OFFSET: usize = 16;
const SELECTION_WORKSPACE_OFFSET: usize = 48;
const SELECTION_RESERVED_OFFSET: usize = 56;
const SELECTION_NEXT_OFFSET: usize = 64;
const SELECTION_LAST_OFFSET: usize = 96;

const _: () = {
    assert!(LOADER_REFERENCE_END == DEPENDENCY_COUNT_OFFSET);
    assert!(CONFIGURATION_HEADER_BYTES == CONFIG_RESERVED_OFFSET + 8);
    assert!(MAX_CONFIGURATION_BYTES == 256 * 1024);
    assert!(SELECTION_LAST_OFFSET + 32 == SELECTION_BYTES);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Magic,
    Version,
    Header,
    Workspace,
    ConfigurationRevision,
    Loader,
    Dependencies,
    Reserved,
    Store,
    NextConfiguration,
    LastUsable,
    Output,
}

/// Borrowed view of one immutable loader configuration record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigurationRecord<'a> {
    bytes: &'a [u8],
    workspace_id: u64,
    configuration_revision: u64,
    loader: NativeTargetReference<'a>,
    dependency_count: usize,
    payload_start: usize,
    payload_end: usize,
}

impl<'a> ConfigurationRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < CONFIGURATION_HEADER_BYTES || bytes.len() > MAX_CONFIGURATION_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != CONFIGURATION_MAGIC {
            return Err(Error::Magic);
        }
        if read_u16(bytes, 8) != CONFIGURATION_VERSION {
            return Err(Error::Version);
        }
        if read_u16(bytes, 10) as usize != CONFIGURATION_HEADER_BYTES {
            return Err(Error::Header);
        }
        if read_u32(bytes, 12) as usize != bytes.len() {
            return Err(Error::Length);
        }
        let workspace_id = read_u64(bytes, 16);
        if workspace_id == 0 {
            return Err(Error::Workspace);
        }
        let configuration_revision = read_u64(bytes, 24);
        if configuration_revision == 0 {
            return Err(Error::ConfigurationRevision);
        }
        let loader =
            NativeTargetReference::parse(&bytes[LOADER_REFERENCE_OFFSET..LOADER_REFERENCE_END])
                .map_err(|_| Error::Loader)?;
        if loader.action.realm != DeploymentRealm::System {
            return Err(Error::Loader);
        }
        let dependency_count = read_u32(bytes, DEPENDENCY_COUNT_OFFSET) as usize;
        let payload_len = read_u32(bytes, PAYLOAD_LENGTH_OFFSET) as usize;
        if bytes[CONFIG_RESERVED_OFFSET..CONFIGURATION_HEADER_BYTES]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(Error::Reserved);
        }

        let dependency_bytes = dependency_count.checked_mul(32).ok_or(Error::Length)?;
        let payload_start = CONFIGURATION_HEADER_BYTES
            .checked_add(dependency_bytes)
            .ok_or(Error::Length)?;
        let payload_end = payload_start
            .checked_add(payload_len)
            .ok_or(Error::Length)?;
        if payload_end != bytes.len() || payload_end > MAX_CONFIGURATION_BYTES {
            return Err(Error::Length);
        }

        let mut previous = [0; 32];
        let mut includes_loader_source = false;
        let mut includes_loader_assembly = false;
        for index in 0..dependency_count {
            let start = CONFIGURATION_HEADER_BYTES + index * 32;
            let dependency: [u8; 32] = bytes[start..start + 32]
                .try_into()
                .map_err(|_| Error::Dependencies)?;
            if is_zero(&dependency) || (index != 0 && previous >= dependency) {
                return Err(Error::Dependencies);
            }
            includes_loader_source |= dependency == loader.action.source_object_id;
            includes_loader_assembly |= dependency == loader.assembly_object_id;
            previous = dependency;
        }
        if !includes_loader_source || !includes_loader_assembly {
            return Err(Error::Dependencies);
        }

        Ok(Self {
            bytes,
            workspace_id,
            configuration_revision,
            loader,
            dependency_count,
            payload_start,
            payload_end,
        })
    }

    pub const fn workspace_id(self) -> u64 {
        self.workspace_id
    }

    pub const fn configuration_revision(self) -> u64 {
        self.configuration_revision
    }

    pub const fn loader(self) -> NativeTargetReference<'a> {
        self.loader
    }

    pub const fn dependency_count(self) -> usize {
        self.dependency_count
    }

    pub fn object_at(self, index: usize) -> Option<[u8; 32]> {
        if index >= self.dependency_count {
            return None;
        }
        let start = CONFIGURATION_HEADER_BYTES + index * 32;
        self.bytes.get(start..start + 32)?.try_into().ok()
    }

    pub fn payload(self) -> &'a [u8] {
        &self.bytes[self.payload_start..self.payload_end]
    }

    /// Byte offset of the opaque payload in this validated immutable record.
    pub const fn payload_offset(self) -> usize {
        self.payload_start
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }
}

/// Encode one immutable configuration after validating all inputs and output capacity.
/// Failure leaves `output` unchanged.
pub fn encode_configuration(
    workspace_id: u64,
    configuration_revision: u64,
    loader: NativeTargetReference<'_>,
    dependencies: &[[u8; 32]],
    payload: &[u8],
    output: &mut [u8],
) -> Result<usize, Error> {
    if workspace_id == 0 {
        return Err(Error::Workspace);
    }
    if configuration_revision == 0 {
        return Err(Error::ConfigurationRevision);
    }
    if loader.action.realm != DeploymentRealm::System {
        return Err(Error::Loader);
    }
    let mut loader_bytes = [0; NATIVE_TARGET_REFERENCE_BYTES];
    loader
        .encode_into(&mut loader_bytes)
        .map_err(|_| Error::Loader)?;
    if dependencies.len() > u32::MAX as usize || payload.len() > u32::MAX as usize {
        return Err(Error::Length);
    }
    let mut previous = [0; 32];
    let mut includes_loader_source = false;
    let mut includes_loader_assembly = false;
    for (index, dependency) in dependencies.iter().copied().enumerate() {
        if is_zero(&dependency) || (index != 0 && previous >= dependency) {
            return Err(Error::Dependencies);
        }
        includes_loader_source |= dependency == loader.action.source_object_id;
        includes_loader_assembly |= dependency == loader.assembly_object_id;
        previous = dependency;
    }
    if !includes_loader_source || !includes_loader_assembly {
        return Err(Error::Dependencies);
    }

    let dependency_bytes = dependencies.len().checked_mul(32).ok_or(Error::Length)?;
    let total = CONFIGURATION_HEADER_BYTES
        .checked_add(dependency_bytes)
        .and_then(|length| length.checked_add(payload.len()))
        .ok_or(Error::Length)?;
    if total > MAX_CONFIGURATION_BYTES {
        return Err(Error::Length);
    }
    let output = output.get_mut(..total).ok_or(Error::Output)?;

    output.fill(0);
    output[..8].copy_from_slice(&CONFIGURATION_MAGIC);
    output[8..10].copy_from_slice(&CONFIGURATION_VERSION.to_le_bytes());
    output[10..12].copy_from_slice(&(CONFIGURATION_HEADER_BYTES as u16).to_le_bytes());
    output[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    output[16..24].copy_from_slice(&workspace_id.to_le_bytes());
    output[24..32].copy_from_slice(&configuration_revision.to_le_bytes());
    output[LOADER_REFERENCE_OFFSET..LOADER_REFERENCE_END].copy_from_slice(&loader_bytes);
    output[DEPENDENCY_COUNT_OFFSET..PAYLOAD_LENGTH_OFFSET]
        .copy_from_slice(&(dependencies.len() as u32).to_le_bytes());
    output[PAYLOAD_LENGTH_OFFSET..CONFIG_RESERVED_OFFSET]
        .copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let mut cursor = CONFIGURATION_HEADER_BYTES;
    for dependency in dependencies {
        output[cursor..cursor + 32].copy_from_slice(dependency);
        cursor += 32;
    }
    output[cursor..].copy_from_slice(payload);
    Ok(total)
}

/// Data-only selection facts owned and durably committed by one assembler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRecord {
    pub store_id: [u8; 32],
    pub workspace_id: u64,
    pub next_configuration_object_id: [u8; 32],
    pub last_usable_object_id: Option<[u8; 32]>,
}

impl SelectionRecord {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != SELECTION_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != SELECTION_MAGIC {
            return Err(Error::Magic);
        }
        if read_u16(bytes, 8) != SELECTION_VERSION {
            return Err(Error::Version);
        }
        if read_u16(bytes, 10) as usize != SELECTION_BYTES
            || read_u32(bytes, 12) as usize != SELECTION_BYTES
        {
            return Err(Error::Header);
        }
        if is_zero(
            bytes[SELECTION_STORE_OFFSET..SELECTION_WORKSPACE_OFFSET]
                .try_into()
                .unwrap(),
        ) {
            return Err(Error::Store);
        }
        let workspace_id = read_u64(bytes, SELECTION_WORKSPACE_OFFSET);
        if workspace_id == 0 {
            return Err(Error::Workspace);
        }
        if bytes[SELECTION_RESERVED_OFFSET..SELECTION_NEXT_OFFSET]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(Error::Reserved);
        }
        let next_configuration_object_id = bytes[SELECTION_NEXT_OFFSET..SELECTION_LAST_OFFSET]
            .try_into()
            .unwrap();
        if is_zero(&next_configuration_object_id) {
            return Err(Error::NextConfiguration);
        }
        let last_bytes: [u8; 32] = bytes[SELECTION_LAST_OFFSET..SELECTION_BYTES]
            .try_into()
            .unwrap();
        let last_usable_object_id = if is_zero(&last_bytes) {
            None
        } else {
            Some(last_bytes)
        };
        Ok(Self {
            store_id: bytes[SELECTION_STORE_OFFSET..SELECTION_WORKSPACE_OFFSET]
                .try_into()
                .unwrap(),
            workspace_id,
            next_configuration_object_id,
            last_usable_object_id,
        })
    }

    /// Encode the fixed-width selection record. Failure leaves `output` unchanged.
    pub fn encode_into(self, output: &mut [u8]) -> Result<usize, Error> {
        if is_zero(&self.store_id) {
            return Err(Error::Store);
        }
        if self.workspace_id == 0 {
            return Err(Error::Workspace);
        }
        if is_zero(&self.next_configuration_object_id) {
            return Err(Error::NextConfiguration);
        }
        if self.last_usable_object_id.is_some_and(|id| is_zero(&id)) {
            return Err(Error::LastUsable);
        }
        if output.len() < SELECTION_BYTES {
            return Err(Error::Output);
        }
        let output = &mut output[..SELECTION_BYTES];
        output.fill(0);
        output[..8].copy_from_slice(&SELECTION_MAGIC);
        output[8..10].copy_from_slice(&SELECTION_VERSION.to_le_bytes());
        output[10..12].copy_from_slice(&(SELECTION_BYTES as u16).to_le_bytes());
        output[12..16].copy_from_slice(&(SELECTION_BYTES as u32).to_le_bytes());
        output[SELECTION_STORE_OFFSET..SELECTION_WORKSPACE_OFFSET].copy_from_slice(&self.store_id);
        output[SELECTION_WORKSPACE_OFFSET..SELECTION_RESERVED_OFFSET]
            .copy_from_slice(&self.workspace_id.to_le_bytes());
        output[SELECTION_NEXT_OFFSET..SELECTION_LAST_OFFSET]
            .copy_from_slice(&self.next_configuration_object_id);
        if let Some(last_usable_object_id) = self.last_usable_object_id {
            output[SELECTION_LAST_OFFSET..SELECTION_BYTES].copy_from_slice(&last_usable_object_id);
        }
        Ok(SELECTION_BYTES)
    }
}

fn is_zero(value: &[u8; 32]) -> bool {
    value.iter().all(|byte| *byte == 0)
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::native_action::NativeActionReference;
    use std::vec;
    use std::vec::Vec;

    const LOADER_ASSEMBLY: [u8; 32] = [0x21; 32];
    const LOADER_SOURCE: [u8; 32] = [0x31; 32];
    const OTHER_SOURCE: [u8; 32] = [0x62; 32];

    fn loader(realm: DeploymentRealm, name: &str) -> NativeTargetReference<'_> {
        NativeTargetReference {
            assembly_object_id: LOADER_ASSEMBLY,
            action: NativeActionReference {
                source_object_id: LOADER_SOURCE,
                realm,
                name,
            },
        }
    }

    fn configuration(
        realm: DeploymentRealm,
        name: &str,
        dependencies: &[[u8; 32]],
        payload: &[u8],
    ) -> Vec<u8> {
        let mut output = vec![0xa5; MAX_CONFIGURATION_BYTES];
        let len = encode_configuration(
            9,
            3,
            loader(realm, name),
            dependencies,
            payload,
            &mut output,
        )
        .unwrap();
        output.truncate(len);
        output
    }

    #[test]
    fn configuration_records_round_trip_realm_dependencies_and_opaque_payload() {
        for (realm, name, payload) in [
            (DeploymentRealm::System, "system-loader", &b"opaque"[..]),
            (DeploymentRealm::System, "empty-loader", &b""[..]),
        ] {
            let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE, OTHER_SOURCE];
            let bytes = configuration(realm, name, &dependencies, payload);
            let record = ConfigurationRecord::parse(&bytes).unwrap();
            assert_eq!(record.workspace_id(), 9);
            assert_eq!(record.configuration_revision(), 3);
            assert_eq!(record.loader(), loader(realm, name));
            assert_eq!(record.dependency_count(), 3);
            assert_eq!(record.object_at(0), Some(LOADER_ASSEMBLY));
            assert_eq!(record.object_at(1), Some(LOADER_SOURCE));
            assert_eq!(record.object_at(2), Some(OTHER_SOURCE));
            assert_eq!(record.object_at(3), None);
            assert_eq!(record.payload(), payload);
            assert_eq!(record.as_bytes(), bytes);
        }

        let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE];
        let payload = b"DAG";
        let bytes = configuration(DeploymentRealm::System, "loader", &dependencies, payload);
        let mut golden = vec![0; CONFIGURATION_HEADER_BYTES + 64 + payload.len()];
        let golden_len = golden.len() as u32;
        golden[..8].copy_from_slice(b"SOSBCF02");
        golden[8..10].copy_from_slice(&2u16.to_le_bytes());
        golden[10..12].copy_from_slice(&192u16.to_le_bytes());
        golden[12..16].copy_from_slice(&golden_len.to_le_bytes());
        golden[16..24].copy_from_slice(&9u64.to_le_bytes());
        golden[24..32].copy_from_slice(&3u64.to_le_bytes());
        golden[32..64].copy_from_slice(&LOADER_ASSEMBLY);
        golden[64..96].copy_from_slice(&LOADER_SOURCE);
        golden[96] = 1;
        golden[97] = 6;
        golden[112..118].copy_from_slice(b"loader");
        golden[176..180].copy_from_slice(&2u32.to_le_bytes());
        golden[180..184].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        golden[192..224].copy_from_slice(&LOADER_ASSEMBLY);
        golden[224..256].copy_from_slice(&LOADER_SOURCE);
        golden[256..].copy_from_slice(payload);
        assert_eq!(bytes, golden);
    }

    #[test]
    fn configuration_v1_wire_format_is_rejected() {
        let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE];
        let canonical = configuration(DeploymentRealm::System, "loader", &dependencies, b"x");
        let mut old_magic = canonical.clone();
        old_magic[..8].copy_from_slice(b"SOSBCF01");
        assert_eq!(ConfigurationRecord::parse(&old_magic), Err(Error::Magic));
        let mut old_version = canonical;
        old_version[8..10].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(
            ConfigurationRecord::parse(&old_version),
            Err(Error::Version)
        );
    }

    #[test]
    fn configuration_rejects_noncanonical_fields_and_dependency_lists() {
        let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE, OTHER_SOURCE];
        let canonical = configuration(DeploymentRealm::System, "loader", &dependencies, b"x");
        for (offset, value) in [
            (0, b'X'),
            (8, 3),
            (10, 0),
            (12, 0),
            (16, 0),
            (24, 0),
            (184, 1),
        ] {
            let mut bytes = canonical.clone();
            bytes[offset] = value;
            assert!(
                ConfigurationRecord::parse(&bytes).is_err(),
                "offset {offset}"
            );
        }
        let mut bytes = canonical.clone();
        bytes[192..224].fill(0);
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Dependencies));
        let mut bytes = canonical.clone();
        bytes[224..256].copy_from_slice(&LOADER_ASSEMBLY);
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Dependencies));
        let mut bytes = canonical.clone();
        bytes[192..224].copy_from_slice(&LOADER_SOURCE);
        bytes[224..256].copy_from_slice(&LOADER_ASSEMBLY);
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Dependencies));
        let mut bytes = canonical.clone();
        bytes[32..176].fill(0);
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Loader));
        for offset in [96, 112, 118] {
            let mut bytes = canonical.clone();
            bytes[offset] = 0xff;
            assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Loader));
        }
        let mut bytes = canonical.clone();
        bytes[180..184].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Length));
        let mut trailing = canonical.clone();
        trailing.push(0);
        assert_eq!(ConfigurationRecord::parse(&trailing), Err(Error::Length));

        for only in [LOADER_ASSEMBLY, LOADER_SOURCE] {
            let mut one_dependency = canonical.clone();
            let payload = one_dependency[288..].to_vec();
            one_dependency[176..180].copy_from_slice(&1u32.to_le_bytes());
            one_dependency[192..224].copy_from_slice(&only);
            one_dependency[224..224 + payload.len()].copy_from_slice(&payload);
            one_dependency.truncate(224 + payload.len());
            let length = one_dependency.len() as u32;
            one_dependency[12..16].copy_from_slice(&length.to_le_bytes());
            assert_eq!(
                ConfigurationRecord::parse(&one_dependency),
                Err(Error::Dependencies)
            );
        }
    }

    #[test]
    fn configuration_rejects_well_formed_user_loader_before_output_mutation() {
        let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE];
        let mut bytes = configuration(DeploymentRealm::System, "loader", &dependencies, b"x");
        let user_action = NativeActionReference {
            source_object_id: LOADER_SOURCE,
            realm: DeploymentRealm::User(42),
            name: "loader",
        };
        let user_loader = NativeTargetReference {
            assembly_object_id: LOADER_ASSEMBLY,
            action: user_action,
        };
        let mut reference_bytes = [0; NATIVE_TARGET_REFERENCE_BYTES];
        user_loader.encode_into(&mut reference_bytes).unwrap();
        assert_eq!(
            NativeTargetReference::parse(&reference_bytes),
            Ok(user_loader)
        );
        bytes[LOADER_REFERENCE_OFFSET..LOADER_REFERENCE_END].copy_from_slice(&reference_bytes);
        assert_eq!(ConfigurationRecord::parse(&bytes), Err(Error::Loader));

        let mut output = [0xa5; CONFIGURATION_HEADER_BYTES + 64 + 1];
        assert_eq!(
            encode_configuration(9, 3, user_loader, &dependencies, b"x", &mut output),
            Err(Error::Loader)
        );
        assert_eq!(output, [0xa5; CONFIGURATION_HEADER_BYTES + 64 + 1]);
    }

    #[test]
    fn configuration_rejects_lengths_counts_and_payload_overflow_without_indexing() {
        let short = [0; CONFIGURATION_HEADER_BYTES - 1];
        assert_eq!(ConfigurationRecord::parse(&short), Err(Error::Length));
        let mut count_overflow = [0; CONFIGURATION_HEADER_BYTES];
        count_overflow[..8].copy_from_slice(&CONFIGURATION_MAGIC);
        count_overflow[8..10].copy_from_slice(&CONFIGURATION_VERSION.to_le_bytes());
        count_overflow[10..12].copy_from_slice(&(CONFIGURATION_HEADER_BYTES as u16).to_le_bytes());
        count_overflow[12..16].copy_from_slice(&(CONFIGURATION_HEADER_BYTES as u32).to_le_bytes());
        count_overflow[16..24].copy_from_slice(&1u64.to_le_bytes());
        count_overflow[24..32].copy_from_slice(&1u64.to_le_bytes());
        let mut action_bytes = [0; NATIVE_TARGET_REFERENCE_BYTES];
        loader(DeploymentRealm::System, "loader")
            .encode_into(&mut action_bytes)
            .unwrap();
        count_overflow[LOADER_REFERENCE_OFFSET..LOADER_REFERENCE_END]
            .copy_from_slice(&action_bytes);
        count_overflow[176..180].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            ConfigurationRecord::parse(&count_overflow),
            Err(Error::Length)
        );

        let dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE];
        let maximum_payload_len = MAX_CONFIGURATION_BYTES - CONFIGURATION_HEADER_BYTES - 64;
        let payload = vec![0x5a; maximum_payload_len];
        let mut maximum = vec![0; MAX_CONFIGURATION_BYTES];
        let length = encode_configuration(
            1,
            1,
            loader(DeploymentRealm::System, "loader"),
            &dependencies,
            &payload,
            &mut maximum,
        )
        .unwrap();
        assert_eq!(length, MAX_CONFIGURATION_BYTES);
        assert_eq!(
            ConfigurationRecord::parse(&maximum).unwrap().payload(),
            payload
        );

        let too_large = vec![0; maximum_payload_len + 1];
        let mut unchanged = vec![0xa5; MAX_CONFIGURATION_BYTES + 1];
        let before = unchanged.clone();
        assert_eq!(
            encode_configuration(
                1,
                1,
                loader(DeploymentRealm::System, "loader"),
                &dependencies,
                &too_large,
                &mut unchanged,
            ),
            Err(Error::Length)
        );
        assert_eq!(unchanged, before);
    }

    #[test]
    fn configuration_encoder_checks_all_inputs_before_writing() {
        let valid_dependencies = [LOADER_ASSEMBLY, LOADER_SOURCE];
        for (workspace, revision, action, dependencies) in [
            (
                0,
                1,
                loader(DeploymentRealm::System, "loader"),
                &valid_dependencies[..],
            ),
            (
                1,
                0,
                loader(DeploymentRealm::System, "loader"),
                &valid_dependencies[..],
            ),
            (
                1,
                1,
                loader(DeploymentRealm::User(0), "loader"),
                &valid_dependencies[..],
            ),
            (1, 1, loader(DeploymentRealm::System, "loader"), &[][..]),
            (
                1,
                1,
                loader(DeploymentRealm::System, "loader"),
                &[OTHER_SOURCE][..],
            ),
            (
                1,
                1,
                loader(DeploymentRealm::System, "loader"),
                &[LOADER_SOURCE, LOADER_SOURCE][..],
            ),
        ] {
            let mut output = [0xa5; CONFIGURATION_HEADER_BYTES];
            assert!(encode_configuration(
                workspace,
                revision,
                action,
                dependencies,
                b"",
                &mut output
            )
            .is_err());
            assert_eq!(output, [0xa5; CONFIGURATION_HEADER_BYTES]);
        }
        for invalid_dependencies in [&[LOADER_SOURCE][..], &[LOADER_ASSEMBLY][..]] {
            let mut output = [0xa5; CONFIGURATION_HEADER_BYTES + 1];
            let before = output;
            assert_eq!(
                encode_configuration(
                    1,
                    1,
                    loader(DeploymentRealm::System, "loader"),
                    invalid_dependencies,
                    b"",
                    &mut output,
                ),
                Err(Error::Dependencies)
            );
            assert_eq!(output, before);
        }
        let mut too_small = [0xa5; CONFIGURATION_HEADER_BYTES - 1];
        assert_eq!(
            encode_configuration(
                1,
                1,
                loader(DeploymentRealm::System, "loader"),
                &valid_dependencies,
                b"",
                &mut too_small,
            ),
            Err(Error::Output)
        );
        assert_eq!(too_small, [0xa5; CONFIGURATION_HEADER_BYTES - 1]);
    }

    #[test]
    fn selection_records_round_trip_empty_and_exact_last_usable() {
        let record = SelectionRecord {
            store_id: [0x11; 32],
            workspace_id: 7,
            next_configuration_object_id: [0x22; 32],
            last_usable_object_id: None,
        };
        let mut bytes = [0xa5; SELECTION_BYTES];
        assert_eq!(record.encode_into(&mut bytes), Ok(SELECTION_BYTES));
        assert_eq!(&bytes[..8], &SELECTION_MAGIC);
        assert_eq!(&bytes[8..10], &SELECTION_VERSION.to_le_bytes());
        assert_eq!(&bytes[10..12], &(SELECTION_BYTES as u16).to_le_bytes());
        assert_eq!(&bytes[12..16], &(SELECTION_BYTES as u32).to_le_bytes());
        assert_eq!(&bytes[16..48], &[0x11; 32]);
        assert_eq!(&bytes[48..56], &7u64.to_le_bytes());
        assert_eq!(&bytes[56..64], &[0; 8]);
        assert_eq!(&bytes[64..96], &[0x22; 32]);
        assert_eq!(&bytes[96..128], &[0; 32]);
        assert_eq!(SelectionRecord::parse(&bytes), Ok(record));

        let same = SelectionRecord {
            last_usable_object_id: Some([0x22; 32]),
            ..record
        };
        same.encode_into(&mut bytes).unwrap();
        assert_eq!(SelectionRecord::parse(&bytes), Ok(same));
    }

    #[test]
    fn selection_records_reject_invalid_fields_and_preserve_output_on_encode_error() {
        let valid = SelectionRecord {
            store_id: [1; 32],
            workspace_id: 1,
            next_configuration_object_id: [2; 32],
            last_usable_object_id: None,
        };
        let mut bytes = [0; SELECTION_BYTES];
        valid.encode_into(&mut bytes).unwrap();
        assert_eq!(
            SelectionRecord::parse(&bytes[..SELECTION_BYTES - 1]),
            Err(Error::Length)
        );
        for (offset, value, expected) in [
            (0, b'X', Error::Magic),
            (8, 2, Error::Version),
            (10, 0, Error::Header),
            (48, 0, Error::Workspace),
            (56, 1, Error::Reserved),
        ] {
            let mut malformed = bytes;
            malformed[offset] = value;
            assert_eq!(
                SelectionRecord::parse(&malformed),
                Err(expected),
                "offset {offset}"
            );
        }
        let mut malformed = bytes;
        malformed[16..48].fill(0);
        assert_eq!(SelectionRecord::parse(&malformed), Err(Error::Store));
        let mut malformed = bytes;
        malformed[64..96].fill(0);
        assert_eq!(
            SelectionRecord::parse(&malformed),
            Err(Error::NextConfiguration)
        );
        let mut unchanged = [0xa5; SELECTION_BYTES];
        let before = unchanged;
        assert_eq!(
            SelectionRecord {
                store_id: [0; 32],
                ..valid
            }
            .encode_into(&mut unchanged),
            Err(Error::Store)
        );
        assert_eq!(unchanged, before);
        assert_eq!(
            SelectionRecord {
                last_usable_object_id: Some([0; 32]),
                ..valid
            }
            .encode_into(&mut unchanged),
            Err(Error::LastUsable)
        );
        assert_eq!(unchanged, before);
        assert_eq!(
            SelectionRecord {
                workspace_id: 0,
                ..valid
            }
            .encode_into(&mut unchanged),
            Err(Error::Workspace)
        );
        assert_eq!(unchanged, before);
        assert_eq!(
            SelectionRecord {
                next_configuration_object_id: [0; 32],
                ..valid
            }
            .encode_into(&mut unchanged),
            Err(Error::NextConfiguration)
        );
        assert_eq!(unchanged, before);
        assert_eq!(
            valid.encode_into(&mut [0xa5; SELECTION_BYTES - 1]),
            Err(Error::Output)
        );
    }
}
