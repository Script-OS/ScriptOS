//! Ordinary package declarations. Parsing/digests do not authorize or promote executable content.
use crate::kernel_abi::{KERNEL_ABI_REVISION, SCRIPTOS_NATIVE_TRAP_ABI};
use crate::package_requirements::{PackageContentRequirements, PackageVersion, RecordKind};
use crate::package_service_requirements::PackageServiceRequirements;
use crate::startup_abi::STARTUP_ABI_REVISION;

pub const MAGIC: [u8; 8] = *b"SOSPKG02";
pub const OBJECT_HASH_DOMAIN: &[u8] = b"ScriptOS Package Object v1\0";
pub const HEADER_BYTES: usize = 128;
pub const RECORD_BYTES: [usize; 7] = [304, 208, 128, 136, 64, 16, 72];
pub const MAX_COUNTS: [usize; 7] = [256, 64, 64, 64, 64, 2, 64];
pub const MAX_BYTES: usize = 130768;
/// Immutable package link text ceiling, in UTF-8 bytes (not path components).
pub const MAX_SYMLINK_TARGET_BYTES: usize = 4096;
pub const ROLE_ENTRY: u8 = 1;
pub const ROLE_RUNTIME: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum ObjectKind {
    Content = 1,
    Metadata = 2,
    NativeElf = 3,
    WasmComponent = 4,
    WasmCore = 5,
    InterfaceContract = 6,
    AbiContract = 7,
    StateSchema = 8,
    Symlink = 9,
}

impl ObjectKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Content),
            2 => Some(Self::Metadata),
            3 => Some(Self::NativeElf),
            4 => Some(Self::WasmComponent),
            5 => Some(Self::WasmCore),
            6 => Some(Self::InterfaceContract),
            7 => Some(Self::AbiContract),
            8 => Some(Self::StateSchema),
            9 => Some(Self::Symlink),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Format {
    NativeElf = 1,
    WasmComponent = 2,
    WasmCore = 3,
}
impl Format {
    fn object_kind(self) -> ObjectKind {
        match self {
            Self::NativeElf => ObjectKind::NativeElf,
            Self::WasmComponent => ObjectKind::WasmComponent,
            Self::WasmCore => ObjectKind::WasmCore,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object<'a> {
    pub path: &'a str,
    pub kind: ObjectKind,
    pub byte_length: u64,
    pub hash: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Executable {
    pub object: u32,
    pub format: Format,
    pub roles: u8,
    pub target_profile: [u8; 32],
    pub required_features: u64,
    pub native_abi: [u8; 16],
    pub kernel_abi: u32,
    pub trap_abi: u16,
    pub startup_abi: u16,
    pub entry_contract: [u8; 16],
    pub loader_profile: [u8; 32],
    pub abi_requirement: [u8; 32],
    pub derived_policy: [u8; 32],
    pub content_requirements: u64,
    pub service_requirements: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub contract_object: u32,
    pub variants: u64,
    pub contract: [u8; 16],
    pub ready_contract: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Export<'a> {
    pub name: &'a str,
    pub kind: RecordKind,
    pub objects: [u64; 4],
    pub abi_contract: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvidedInterface {
    pub interface_id: [u64; 2],
    pub revision: u32,
    pub contract_object: u32,
    pub entry: u32,
    pub contract_digest: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StateScope {
    User = 1,
    Workspace = 2,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub scope: StateScope,
    pub schema_object: u32,
    pub migration_entry: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentAlias<'a> {
    pub slot: u32,
    pub name: &'a str,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Framing,
    Capacity,
    Reserved,
    Identity,
    Kind,
    Name,
    Order,
    Reference,
    Contract,
    MissingObject,
    ObjectContent,
}

#[derive(Clone, Copy)]
pub struct ManifestInput<'a> {
    pub package_id: [u8; 32],
    pub version: PackageVersion,
    pub objects: &'a [Object<'a>],
    pub executables: &'a [Executable],
    pub entries: &'a [Entry<'a>],
    pub exports: &'a [Export<'a>],
    pub interfaces: &'a [ProvidedInterface],
    pub states: &'a [State],
    pub aliases: &'a [ContentAlias<'a>],
    pub content: &'a PackageContentRequirements<'a>,
    pub services: &'a PackageServiceRequirements<'a>,
}

pub struct PackageManifest<'a> {
    bytes: &'a [u8],
    counts: [usize; 7],
    starts: [usize; 9],
    content: PackageContentRequirements<'a>,
    services: PackageServiceRequirements<'a>,
}
impl<'a> PackageManifest<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Framing);
        }
        if bytes[..8] != MAGIC
            || r16(bytes, 8) != 2
            || r16(bytes, 10) as usize != HEADER_BYTES
            || r32(bytes, 12) as usize != bytes.len()
        {
            return Err(Error::Framing);
        }
        zero(&bytes[60..64])?;
        zero(&bytes[78..80])?;
        zero(&bytes[88..128])?;
        let counts = core::array::from_fn(|i| r16(bytes, 64 + i * 2) as usize);
        check_counts(counts)?;
        let mut starts = [0; 9];
        let mut cursor = HEADER_BYTES;
        for i in 0..7 {
            starts[i] = cursor;
            cursor += counts[i] * RECORD_BYTES[i];
        }
        starts[7] = cursor;
        let content_len = r32(bytes, 80) as usize;
        let service_len = r32(bytes, 84) as usize;
        if content_len > crate::package_requirements::MAX_BYTES
            || service_len > crate::package_service_requirements::MAX_BYTES
        {
            return Err(Error::Capacity);
        }
        starts[8] = cursor + content_len;
        if starts[8] + service_len != bytes.len() {
            return Err(Error::Framing);
        }
        let content = PackageContentRequirements::parse(
            bytes.get(starts[7]..starts[8]).ok_or(Error::Framing)?,
        )
        .map_err(|_| Error::Contract)?;
        let services =
            PackageServiceRequirements::parse(&bytes[starts[8]..]).map_err(|_| Error::Contract)?;
        let result = Self {
            bytes,
            counts,
            starts,
            content,
            services,
        };
        validate(&result)?;
        Ok(result)
    }
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn package_id(&self) -> [u8; 32] {
        array(self.bytes, 16)
    }
    pub fn version(&self) -> PackageVersion {
        PackageVersion::new(
            r32(self.bytes, 48),
            r32(self.bytes, 52),
            r32(self.bytes, 56),
        )
    }
    pub fn counts(&self) -> [usize; 7] {
        self.counts
    }
    pub fn content(&self) -> &PackageContentRequirements<'a> {
        &self.content
    }
    pub fn services(&self) -> &PackageServiceRequirements<'a> {
        &self.services
    }
    pub fn object(&self, index: usize) -> Option<Object<'a>> {
        Source::object(self, index).ok()
    }
    pub fn executable(&self, index: usize) -> Option<Executable> {
        Source::executable(self, index).ok()
    }
    pub fn entry(&self, index: usize) -> Option<Entry<'a>> {
        Source::entry(self, index).ok()
    }
    pub fn export(&self, index: usize) -> Option<Export<'a>> {
        Source::export(self, index).ok()
    }
    pub fn interface(&self, index: usize) -> Option<ProvidedInterface> {
        Source::interface(self, index).ok()
    }
    pub fn state(&self, index: usize) -> Option<State> {
        Source::state(self, index).ok()
    }
    pub fn alias(&self, index: usize) -> Option<ContentAlias<'a>> {
        Source::alias(self, index).ok()
    }
    fn row(&self, table: usize, index: usize) -> Result<&'a [u8], Error> {
        if index >= self.counts[table] {
            return Err(Error::Reference);
        }
        let start = self.starts[table] + index * RECORD_BYTES[table];
        Ok(&self.bytes[start..start + RECORD_BYTES[table]])
    }
    /// Declaration digest only. Deep executable validation, provenance and publication are separate.
    #[cfg(feature = "package-format")]
    pub fn revision_digest(&self) -> [u8; 32] {
        digest(b"ScriptOS Ordinary PackageRevision v2\0", self.bytes)
    }
    /// Check every original object, interface and content ABI declaration. Does not prove ELF/WASM
    /// behavior, ABI implementation, state semantics, provenance or executable authority.
    #[cfg(feature = "package-format")]
    pub fn check_objects<'b>(
        &self,
        mut read: impl FnMut(u32) -> Option<&'b [u8]>,
    ) -> Result<(), Error> {
        let mut matched_exports = 0u64;
        let mut matched_requirements = 0u64;
        for index in 0..self.counts[0] {
            let object = Source::object(self, index)?;
            let bytes = read(index as u32).ok_or(Error::MissingObject)?;
            if object.byte_length != bytes.len() as u64 || object.hash != object_hash(bytes) {
                return Err(Error::ObjectContent);
            }
            if object.kind == ObjectKind::InterfaceContract {
                let contract = crate::interface_contract::InterfaceContract::parse(bytes)
                    .map_err(|_| Error::Contract)?;
                for i in 0..self.counts[4] {
                    let provided = Source::interface(self, i)?;
                    if provided.contract_object == index as u32
                        && (provided.interface_id != contract.interface_id()
                            || provided.revision != contract.revision()
                            || provided.contract_digest != contract.digest())
                    {
                        return Err(Error::Contract);
                    }
                }
            }
            if object.kind == ObjectKind::AbiContract {
                let contract = crate::content_abi_contract::ContentAbiContract::parse(bytes)
                    .map_err(|_| Error::Contract)?;
                let digest = contract.digest();
                for i in 0..self.counts[3] {
                    let export = Source::export(self, i)?;
                    if export.abi_contract == digest {
                        if export.kind != contract.kind() {
                            return Err(Error::Contract);
                        }
                        matched_exports |= 1u64 << i;
                    }
                }
                for i in 0..self.content.len() {
                    let requirement = self.content.get(i).ok_or(Error::Contract)?;
                    if requirement.abi_contract == digest {
                        if requirement.kind != contract.kind() {
                            return Err(Error::Contract);
                        }
                        matched_requirements |= 1u64 << i;
                    }
                }
            }
            if object.kind == ObjectKind::StateSchema {
                crate::state_schema::StateSchema::parse(bytes).map_err(|_| Error::Contract)?;
            }
            if object.kind == ObjectKind::Symlink {
                symlink_target(bytes)?;
            }
            if object.kind == ObjectKind::Metadata {
                let mut contract = None;
                for i in 0..self.counts[2] {
                    let entry = Source::entry(self, i)?;
                    if entry.contract_object == index as u32 {
                        if contract.is_none() {
                            contract = Some(
                                crate::entry_contract::EntryContract::parse(bytes)
                                    .map_err(|_| Error::Contract)?,
                            );
                        }
                        if contract.as_ref().unwrap().id().bytes() != entry.contract {
                            return Err(Error::Contract);
                        }
                    }
                }
            }
        }
        if matched_exports.count_ones() as usize != self.counts[3]
            || matched_requirements.count_ones() as usize != self.content.len()
        {
            return Err(Error::Contract);
        }
        Ok(())
    }
}

// Both producer values and borrowed wire use the same cross-reference rules. The private adapter
// keeps encoding validation independent of output storage; no unchecked writes then re-parse.
trait Source<'a> {
    fn id(&self) -> [u8; 32];
    fn counts(&self) -> [usize; 7];
    fn content(&self) -> &PackageContentRequirements<'a>;
    fn services(&self) -> &PackageServiceRequirements<'a>;
    fn object(&self, i: usize) -> Result<Object<'a>, Error>;
    fn executable(&self, i: usize) -> Result<Executable, Error>;
    fn entry(&self, i: usize) -> Result<Entry<'a>, Error>;
    fn export(&self, i: usize) -> Result<Export<'a>, Error>;
    fn interface(&self, i: usize) -> Result<ProvidedInterface, Error>;
    fn state(&self, i: usize) -> Result<State, Error>;
    fn alias(&self, i: usize) -> Result<ContentAlias<'a>, Error>;
}
impl<'a> Source<'a> for ManifestInput<'a> {
    fn id(&self) -> [u8; 32] {
        self.package_id
    }
    fn counts(&self) -> [usize; 7] {
        [
            self.objects.len(),
            self.executables.len(),
            self.entries.len(),
            self.exports.len(),
            self.interfaces.len(),
            self.states.len(),
            self.aliases.len(),
        ]
    }
    fn content(&self) -> &PackageContentRequirements<'a> {
        self.content
    }
    fn services(&self) -> &PackageServiceRequirements<'a> {
        self.services
    }
    fn object(&self, i: usize) -> Result<Object<'a>, Error> {
        self.objects.get(i).copied().ok_or(Error::Reference)
    }
    fn executable(&self, i: usize) -> Result<Executable, Error> {
        self.executables.get(i).copied().ok_or(Error::Reference)
    }
    fn entry(&self, i: usize) -> Result<Entry<'a>, Error> {
        self.entries.get(i).copied().ok_or(Error::Reference)
    }
    fn export(&self, i: usize) -> Result<Export<'a>, Error> {
        self.exports.get(i).copied().ok_or(Error::Reference)
    }
    fn interface(&self, i: usize) -> Result<ProvidedInterface, Error> {
        self.interfaces.get(i).copied().ok_or(Error::Reference)
    }
    fn state(&self, i: usize) -> Result<State, Error> {
        self.states.get(i).copied().ok_or(Error::Reference)
    }
    fn alias(&self, i: usize) -> Result<ContentAlias<'a>, Error> {
        self.aliases.get(i).copied().ok_or(Error::Reference)
    }
}
impl<'a> Source<'a> for PackageManifest<'a> {
    fn id(&self) -> [u8; 32] {
        self.package_id()
    }
    fn counts(&self) -> [usize; 7] {
        self.counts
    }
    fn content(&self) -> &PackageContentRequirements<'a> {
        &self.content
    }
    fn services(&self) -> &PackageServiceRequirements<'a> {
        &self.services
    }
    fn object(&self, i: usize) -> Result<Object<'a>, Error> {
        let b = self.row(0, i)?;
        zero(&b[4..8])?;
        let kind = ObjectKind::from_raw(r16(b, 2)).ok_or(Error::Kind)?;
        Ok(Object {
            path: text(b, 48, 256, r16(b, 0) as usize)?,
            kind,
            byte_length: r64(b, 8),
            hash: array(b, 16),
        })
    }
    fn executable(&self, i: usize) -> Result<Executable, Error> {
        let b = self.row(1, i)?;
        zero(&b[6..8])?;
        zero(&b[200..208])?;
        let format = match b[4] {
            1 => Format::NativeElf,
            2 => Format::WasmComponent,
            3 => Format::WasmCore,
            _ => return Err(Error::Kind),
        };
        Ok(Executable {
            object: r32(b, 0),
            format,
            roles: b[5],
            target_profile: array(b, 8),
            required_features: r64(b, 40),
            native_abi: array(b, 48),
            kernel_abi: r32(b, 64),
            trap_abi: r16(b, 68),
            startup_abi: r16(b, 70),
            entry_contract: array(b, 72),
            loader_profile: array(b, 88),
            abi_requirement: array(b, 120),
            derived_policy: array(b, 152),
            content_requirements: r64(b, 184),
            service_requirements: r64(b, 192),
        })
    }
    fn entry(&self, i: usize) -> Result<Entry<'a>, Error> {
        let b = self.row(2, i)?;
        zero(&b[2..4])?;
        Ok(Entry {
            name: text(b, 64, 64, r16(b, 0) as usize)?,
            contract_object: r32(b, 4),
            variants: r64(b, 8),
            contract: array(b, 16),
            ready_contract: array(b, 32),
        })
    }
    fn export(&self, i: usize) -> Result<Export<'a>, Error> {
        let b = self.row(3, i)?;
        zero(&b[3..8])?;
        Ok(Export {
            name: text(b, 72, 64, r16(b, 0) as usize)?,
            kind: RecordKind::from_raw(b[2]).ok_or(Error::Kind)?,
            objects: core::array::from_fn(|i| r64(b, 8 + i * 8)),
            abi_contract: array(b, 40),
        })
    }
    fn interface(&self, i: usize) -> Result<ProvidedInterface, Error> {
        let b = self.row(4, i)?;
        zero(&b[28..32])?;
        Ok(ProvidedInterface {
            interface_id: [r64(b, 0), r64(b, 8)],
            revision: r32(b, 16),
            contract_object: r32(b, 20),
            entry: r32(b, 24),
            contract_digest: array(b, 32),
        })
    }
    fn state(&self, i: usize) -> Result<State, Error> {
        let b = self.row(5, i)?;
        zero(&b[2..4])?;
        zero(&b[12..16])?;
        let scope = match b[0] {
            1 => StateScope::User,
            2 => StateScope::Workspace,
            _ => return Err(Error::Kind),
        };
        let migration_entry = match b[1] {
            0 if r32(b, 8) == 0 => None,
            1 => Some(r32(b, 8)),
            _ => return Err(Error::Reference),
        };
        Ok(State {
            scope,
            schema_object: r32(b, 4),
            migration_entry,
        })
    }
    fn alias(&self, i: usize) -> Result<ContentAlias<'a>, Error> {
        let b = self.row(6, i)?;
        zero(&b[6..8])?;
        Ok(ContentAlias {
            slot: r32(b, 0),
            name: text(b, 8, 64, r16(b, 4) as usize)?,
        })
    }
}

fn validate<'a>(s: &impl Source<'a>) -> Result<(), Error> {
    let c = s.counts();
    check_counts(c)?;
    if s.id() == [0; 32] {
        return Err(Error::Identity);
    }
    for i in 0..c[0] {
        let o = s.object(i)?;
        name(o.path, 256, true)?;
        if o.hash == [0; 32]
            || (o.byte_length == 0 && !matches!(o.kind, ObjectKind::Content | ObjectKind::Metadata))
        {
            return Err(Error::Identity);
        }
        if o.kind == ObjectKind::Symlink && o.byte_length > MAX_SYMLINK_TARGET_BYTES as u64 {
            return Err(Error::Capacity);
        }
        if i > 0 && s.object(i - 1)?.path >= o.path {
            return Err(Error::Order);
        }
        for j in 0..i {
            let prior = s.object(j)?;
            if o.path
                .strip_prefix(prior.path)
                .is_some_and(|suffix| suffix.starts_with('/'))
            {
                return Err(Error::Name);
            }
        }
    }
    for i in 0..c[1] {
        let e = s.executable(i)?;
        if i > 0 && s.executable(i - 1)?.object >= e.object {
            return Err(Error::Order);
        }
        if s.object(e.object as usize)?.kind != e.format.object_kind()
            || e.roles == 0
            || e.roles & !3 != 0
        {
            return Err(Error::Kind);
        }
        if [
            e.target_profile,
            e.loader_profile,
            e.abi_requirement,
            e.derived_policy,
        ]
        .contains(&[0; 32])
            || e.startup_abi != STARTUP_ABI_REVISION
        {
            return Err(Error::Contract);
        }
        if (e.roles & ROLE_ENTRY != 0) == (e.entry_contract == [0; 16]) {
            return Err(Error::Contract);
        }
        match e.format {
            Format::NativeElf => {
                if e.native_abi == [0; 16]
                    || e.kernel_abi != KERNEL_ABI_REVISION
                    || e.trap_abi != SCRIPTOS_NATIVE_TRAP_ABI
                {
                    return Err(Error::Contract);
                }
            }
            _ => {
                if e.native_abi != [0; 16] || e.kernel_abi != 0 || e.trap_abi != 0 {
                    return Err(Error::Contract);
                }
            }
        }
        if !mask_valid(e.content_requirements, s.content().len())
            || !mask_valid(e.service_requirements, s.services().len())
        {
            return Err(Error::Reference);
        }
        for j in 0..s.content().len() {
            if bit(e.content_requirements, j)
                && s.content().get(j).ok_or(Error::Reference)?.kind != RecordKind::RuntimeCode
            {
                return Err(Error::Reference);
            }
        }
    }
    for i in 0..c[0] {
        let o = s.object(i)?;
        if matches!(
            o.kind,
            ObjectKind::NativeElf | ObjectKind::WasmComponent | ObjectKind::WasmCore
        ) && executable_for(s, i)?.is_none()
        {
            return Err(Error::Reference);
        }
    }
    let mut entry_roles = 0u64;
    let mut runtime_objects = [0u64; 4];
    for i in 0..c[2] {
        let e = s.entry(i)?;
        name(e.name, 64, false)?;
        if i > 0 && s.entry(i - 1)?.name >= e.name {
            return Err(Error::Order);
        }
        if e.contract == [0; 16] || e.variants == 0 || !mask_valid(e.variants, c[1]) {
            return Err(Error::Contract);
        }
        let object = s.object(e.contract_object as usize)?;
        if object.kind != ObjectKind::Metadata
            || !(crate::entry_contract::HEADER_BYTES as u64
                ..=crate::entry_contract::MAX_BYTES as u64)
                .contains(&object.byte_length)
        {
            return Err(Error::Reference);
        }
        for j in 0..i {
            let prior = s.entry(j)?;
            if prior.contract == e.contract {
                let prior_object = s.object(prior.contract_object as usize)?;
                if prior_object.byte_length != object.byte_length
                    || prior_object.hash != object.hash
                {
                    return Err(Error::Contract);
                }
            }
        }
        for j in 0..c[1] {
            if bit(e.variants, j) {
                let exec = s.executable(j)?;
                if exec.roles & ROLE_ENTRY == 0 || exec.entry_contract != e.contract {
                    return Err(Error::Contract);
                }
            }
        }
        entry_roles |= e.variants;
    }
    for i in 0..c[3] {
        let e = s.export(i)?;
        name(e.name, 64, false)?;
        if i > 0 && s.export(i - 1)?.name >= e.name {
            return Err(Error::Order);
        }
        if e.abi_contract == [0; 32] || e.objects == [0; 4] {
            return Err(Error::Contract);
        }
        for word in 0..4 {
            if !mask_valid(e.objects[word], c[0].saturating_sub(word * 64).min(64)) {
                return Err(Error::Reference);
            }
        }
        for j in 0..c[0] {
            if bit(e.objects[j / 64], j % 64) && e.kind == RecordKind::RuntimeCode {
                let exec = executable_for(s, j)?.ok_or(Error::Reference)?;
                if exec.roles & ROLE_RUNTIME == 0 {
                    return Err(Error::Reference);
                }
                runtime_objects[j / 64] |= 1u64 << (j % 64);
            }
        }
    }
    for i in 0..c[1] {
        let e = s.executable(i)?;
        if (e.roles & ROLE_ENTRY != 0 && !bit(entry_roles, i))
            || (e.roles & ROLE_RUNTIME != 0
                && !bit(
                    runtime_objects[e.object as usize / 64],
                    e.object as usize % 64,
                ))
        {
            return Err(Error::Reference);
        }
    }
    for i in 0..c[4] {
        let p = s.interface(i)?;
        if p.interface_id == [0; 2] || p.revision == 0 || p.contract_digest == [0; 32] {
            return Err(Error::Identity);
        }
        if i > 0 && s.interface(i - 1)?.interface_id >= p.interface_id {
            return Err(Error::Order);
        }
        if s.object(p.contract_object as usize)?.kind != ObjectKind::InterfaceContract {
            return Err(Error::Kind);
        }
        s.entry(p.entry as usize)?;
    }
    for i in 0..c[5] {
        let state = s.state(i)?;
        if i > 0 && s.state(i - 1)?.scope as u8 >= state.scope as u8 {
            return Err(Error::Order);
        }
        if s.object(state.schema_object as usize)?.kind != ObjectKind::StateSchema {
            return Err(Error::Kind);
        }
        if let Some(entry) = state.migration_entry {
            s.entry(entry as usize)?;
        }
    }
    if c[6] != s.content().len() {
        return Err(Error::Reference);
    }
    for i in 0..c[6] {
        let a = s.alias(i)?;
        name(a.name, 64, false)?;
        if a.slot != s.content().get(i).ok_or(Error::Reference)?.slot {
            return Err(Error::Reference);
        }
        for j in 0..i {
            if a.name == s.alias(j)?.name {
                return Err(Error::Name);
            }
        }
    }
    Ok(())
}
fn executable_for<'a>(s: &impl Source<'a>, object: usize) -> Result<Option<Executable>, Error> {
    for i in 0..s.counts()[1] {
        let e = s.executable(i)?;
        if e.object as usize == object {
            return Ok(Some(e));
        }
    }
    Ok(None)
}
fn check_counts(c: [usize; 7]) -> Result<(), Error> {
    if c[0] == 0 || c.iter().zip(MAX_COUNTS).any(|(a, b)| *a > b) {
        Err(Error::Capacity)
    } else {
        Ok(())
    }
}
fn mask_valid(mask: u64, count: usize) -> bool {
    count == 64 || (count < 64 && mask >> count == 0)
}
fn bit(mask: u64, index: usize) -> bool {
    index < 64 && mask & (1u64 << index) != 0
}
/// Decode an immutable Symlink object's complete raw bytes. The enclosing
/// object record supplies the length; there is no terminator or extra header.
/// This preserves literal text, including relative/absolute paths and `..`.
/// It neither resolves a target nor expands shell/URI/magic-link syntax.
pub fn symlink_target(bytes: &[u8]) -> Result<&str, Error> {
    if bytes.len() > MAX_SYMLINK_TARGET_BYTES {
        return Err(Error::Capacity);
    }
    if bytes.is_empty() || bytes.contains(&0) {
        return Err(Error::Name);
    }
    core::str::from_utf8(bytes).map_err(|_| Error::Name)
}

fn name(value: &str, max: usize, path: bool) -> Result<(), Error> {
    if value.is_empty()
        || value.len() > max
        || value.bytes().any(|b| b < 32 || b == 127 || b == b'\\')
        || (!path && value.contains('/'))
        || value
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        Err(Error::Name)
    } else {
        Ok(())
    }
}
fn text<'a>(b: &'a [u8], offset: usize, capacity: usize, len: usize) -> Result<&'a str, Error> {
    if len == 0 || len > capacity {
        return Err(Error::Name);
    }
    zero(&b[offset + len..offset + capacity])?;
    core::str::from_utf8(&b[offset..offset + len]).map_err(|_| Error::Name)
}
fn zero(b: &[u8]) -> Result<(), Error> {
    if b.iter().any(|b| *b != 0) {
        Err(Error::Reserved)
    } else {
        Ok(())
    }
}

pub fn encode(input: &ManifestInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let counts = Source::counts(input);
    let total = HEADER_BYTES
        + counts
            .iter()
            .zip(RECORD_BYTES)
            .map(|(n, size)| n * size)
            .sum::<usize>()
        + input.content.as_bytes().len()
        + input.services.as_bytes().len();
    if output.len() < total {
        return Err(Error::Capacity);
    }
    output[..total].fill(0);
    output[..8].copy_from_slice(&MAGIC);
    w16(output, 8, 2);
    w16(output, 10, HEADER_BYTES as u16);
    w32(output, 12, total as u32);
    output[16..48].copy_from_slice(&input.package_id);
    w32(output, 48, input.version.major);
    w32(output, 52, input.version.minor);
    w32(output, 56, input.version.patch);
    for (i, count) in counts.iter().enumerate() {
        w16(output, 64 + i * 2, *count as u16);
    }
    w32(output, 80, input.content.as_bytes().len() as u32);
    w32(output, 84, input.services.as_bytes().len() as u32);
    let mut cursor = HEADER_BYTES;
    for o in input.objects {
        let b = &mut output[cursor..cursor + 304];
        w16(b, 0, o.path.len() as u16);
        w16(b, 2, o.kind as u16);
        w64(b, 8, o.byte_length);
        b[16..48].copy_from_slice(&o.hash);
        b[48..48 + o.path.len()].copy_from_slice(o.path.as_bytes());
        cursor += 304;
    }
    for e in input.executables {
        let b = &mut output[cursor..cursor + 208];
        w32(b, 0, e.object);
        b[4] = e.format as u8;
        b[5] = e.roles;
        b[8..40].copy_from_slice(&e.target_profile);
        w64(b, 40, e.required_features);
        b[48..64].copy_from_slice(&e.native_abi);
        w32(b, 64, e.kernel_abi);
        w16(b, 68, e.trap_abi);
        w16(b, 70, e.startup_abi);
        b[72..88].copy_from_slice(&e.entry_contract);
        b[88..120].copy_from_slice(&e.loader_profile);
        b[120..152].copy_from_slice(&e.abi_requirement);
        b[152..184].copy_from_slice(&e.derived_policy);
        w64(b, 184, e.content_requirements);
        w64(b, 192, e.service_requirements);
        cursor += 208;
    }
    for e in input.entries {
        let b = &mut output[cursor..cursor + 128];
        w16(b, 0, e.name.len() as u16);
        w32(b, 4, e.contract_object);
        w64(b, 8, e.variants);
        b[16..32].copy_from_slice(&e.contract);
        b[32..64].copy_from_slice(&e.ready_contract);
        b[64..64 + e.name.len()].copy_from_slice(e.name.as_bytes());
        cursor += 128;
    }
    for e in input.exports {
        let b = &mut output[cursor..cursor + 136];
        w16(b, 0, e.name.len() as u16);
        b[2] = e.kind as u8;
        for (i, word) in e.objects.iter().enumerate() {
            w64(b, 8 + i * 8, *word);
        }
        b[40..72].copy_from_slice(&e.abi_contract);
        b[72..72 + e.name.len()].copy_from_slice(e.name.as_bytes());
        cursor += 136;
    }
    for p in input.interfaces {
        let b = &mut output[cursor..cursor + 64];
        w64(b, 0, p.interface_id[0]);
        w64(b, 8, p.interface_id[1]);
        w32(b, 16, p.revision);
        w32(b, 20, p.contract_object);
        w32(b, 24, p.entry);
        b[32..64].copy_from_slice(&p.contract_digest);
        cursor += 64;
    }
    for s in input.states {
        let b = &mut output[cursor..cursor + 16];
        b[0] = s.scope as u8;
        w32(b, 4, s.schema_object);
        if let Some(entry) = s.migration_entry {
            b[1] = 1;
            w32(b, 8, entry);
        }
        cursor += 16;
    }
    for a in input.aliases {
        let b = &mut output[cursor..cursor + 72];
        w32(b, 0, a.slot);
        w16(b, 4, a.name.len() as u16);
        b[8..8 + a.name.len()].copy_from_slice(a.name.as_bytes());
        cursor += 72;
    }
    for table in [input.content.as_bytes(), input.services.as_bytes()] {
        output[cursor..cursor + table.len()].copy_from_slice(table);
        cursor += table.len();
    }
    Ok(total)
}
#[cfg(feature = "package-format")]
pub fn object_hash(bytes: &[u8]) -> [u8; 32] {
    digest(OBJECT_HASH_DOMAIN, bytes)
}
#[cfg(feature = "package-format")]
fn digest(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn array<const N: usize>(b: &[u8], o: usize) -> [u8; N] {
    b[o..o + N].try_into().unwrap()
}
fn r16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(array(b, o))
}
fn r32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(array(b, o))
}
fn r64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(array(b, o))
}
fn w16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn w32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn w64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    const GOLDEN: &[u8] = include_bytes!("../tests/fixtures/package-manifest-v2.bin");
    #[test]
    fn symlinks_cannot_supply_executable_or_runtime_variants() {
        with_input(|input| {
            let mut objects = input.objects.to_vec();
            objects[0].kind = ObjectKind::Symlink;
            let mut output = [0xa5; 4096];
            assert!(encode(
                &ManifestInput {
                    objects: &objects,
                    ..input
                },
                &mut output
            )
            .is_err());
            assert_eq!(output, [0xa5; 4096]);
        });
        with_input(|input| {
            let mut objects = input.objects.to_vec();
            objects[2].kind = ObjectKind::Symlink;
            let mut exports = input.exports.to_vec();
            exports[0].objects[0] |= 1 << 2;
            let mut output = [0xa5; 4096];
            assert_eq!(
                encode(
                    &ManifestInput {
                        objects: &objects,
                        exports: &exports,
                        ..input
                    },
                    &mut output
                ),
                Err(Error::Reference)
            );
            assert_eq!(output, [0xa5; 4096]);
        });
    }
    fn with_input(run: impl FnOnce(ManifestInput<'_>)) {
        let content = PackageContentRequirements::parse(&GOLDEN[2408..2592]).unwrap();
        let services = PackageServiceRequirements::parse(&GOLDEN[2592..2672]).unwrap();
        let objects = [
            Object {
                path: "bin/app",
                kind: ObjectKind::NativeElf,
                byte_length: 17,
                hash: [0x11; 32],
            },
            Object {
                path: "contracts/echo",
                kind: ObjectKind::InterfaceContract,
                byte_length: 1081,
                hash: [0x22; 32],
            },
            Object {
                path: "data/text",
                kind: ObjectKind::Content,
                byte_length: 9,
                hash: [0x33; 32],
            },
            Object {
                path: "entry/contract",
                kind: ObjectKind::Metadata,
                byte_length: 192,
                hash: [0x55; 32],
            },
            Object {
                path: "state/schema",
                kind: ObjectKind::StateSchema,
                byte_length: 15,
                hash: [0x44; 32],
            },
        ];
        let executables = [Executable {
            object: 0,
            format: Format::NativeElf,
            roles: 3,
            target_profile: [0x55; 32],
            required_features: 0,
            native_abi: [0x66; 16],
            kernel_abi: crate::kernel_abi::KERNEL_ABI_REVISION,
            trap_abi: 1,
            startup_abi: STARTUP_ABI_REVISION,
            entry_contract: [0x77; 16],
            loader_profile: [0x88; 32],
            abi_requirement: [0x99; 32],
            derived_policy: [0xaa; 32],
            content_requirements: 1,
            service_requirements: 1,
        }];
        let entries = [Entry {
            name: "main",
            contract_object: 3,
            variants: 1,
            contract: [0x77; 16],
            ready_contract: [0xbb; 32],
        }];
        let exports = [
            Export {
                name: "code",
                kind: RecordKind::RuntimeCode,
                objects: [1, 0, 0, 0],
                abi_contract: [0x99; 32],
            },
            Export {
                name: "data",
                kind: RecordKind::Resource,
                objects: [4, 0, 0, 0],
                abi_contract: [0xcc; 32],
            },
        ];
        let interfaces = [ProvidedInterface {
            interface_id: [0x0102_0304_0506_0708, 9],
            revision: 3,
            contract_object: 1,
            entry: 0,
            contract_digest: [0xdd; 32],
        }];
        let states = [State {
            scope: StateScope::User,
            schema_object: 4,
            migration_entry: Some(0),
        }];
        let aliases = [ContentAlias {
            slot: 1,
            name: "runtime",
        }];
        run(ManifestInput {
            package_id: [0xee; 32],
            version: PackageVersion::new(1, 2, 3),
            objects: &objects,
            executables: &executables,
            entries: &entries,
            exports: &exports,
            interfaces: &interfaces,
            states: &states,
            aliases: &aliases,
            content: &content,
            services: &services,
        });
    }
    #[test]
    fn independent_complete_fixture_matches_every_record_and_encoder() {
        assert_eq!(
            u32::from_le_bytes(GOLDEN[1712..1716].try_into().unwrap()),
            25
        );
        assert_eq!(KERNEL_ABI_REVISION, 25);
        let mut old_revision = std::vec::Vec::from(GOLDEN);
        old_revision[1712..1716].copy_from_slice(&18u32.to_le_bytes());
        assert!(matches!(
            PackageManifest::parse(&old_revision),
            Err(Error::Contract)
        ));
        let mut previous_revision = std::vec::Vec::from(GOLDEN);
        previous_revision[1712..1716].copy_from_slice(&19u32.to_le_bytes());
        assert!(matches!(
            PackageManifest::parse(&previous_revision),
            Err(Error::Contract)
        ));
        let mut native20 = std::vec::Vec::from(GOLDEN);
        native20[1712..1716].copy_from_slice(&20u32.to_le_bytes());
        assert!(matches!(PackageManifest::parse(&native20), Err(Error::Contract)));
        let mut native21 = std::vec::Vec::from(GOLDEN);
        native21[1712..1716].copy_from_slice(&21u32.to_le_bytes());
        assert!(matches!(
            PackageManifest::parse(&native21),
            Err(Error::Contract)
        ));
        let mut native22 = std::vec::Vec::from(GOLDEN);
        native22[1712..1716].copy_from_slice(&22u32.to_le_bytes());
        assert!(matches!(PackageManifest::parse(&native22), Err(Error::Contract)));
        let mut native23 = std::vec::Vec::from(GOLDEN);
        native23[1712..1716].copy_from_slice(&23u32.to_le_bytes());
        assert!(matches!(PackageManifest::parse(&native23), Err(Error::Contract)));

        let mut native24 = std::vec::Vec::from(GOLDEN);
        native24[1712..1716].copy_from_slice(&24u32.to_le_bytes());
        assert!(matches!(PackageManifest::parse(&native24), Err(Error::Contract)));
        with_input(|input| {
            let manifest = PackageManifest::parse(GOLDEN).unwrap();
            assert_eq!(manifest.package_id(), input.package_id);
            assert_eq!(manifest.version(), input.version);
            assert_eq!(manifest.counts(), [5, 1, 1, 2, 1, 1, 1]);
            assert_eq!(manifest.as_bytes(), GOLDEN);
            for (i, o) in input.objects.iter().enumerate() {
                assert_eq!(manifest.object(i), Some(*o));
            }
            for (i, e) in input.executables.iter().enumerate() {
                assert_eq!(manifest.executable(i), Some(*e));
            }
            for (i, e) in input.entries.iter().enumerate() {
                assert_eq!(manifest.entry(i), Some(*e));
            }
            for (i, e) in input.exports.iter().enumerate() {
                assert_eq!(manifest.export(i), Some(*e));
            }
            assert_eq!(manifest.interface(0), Some(input.interfaces[0]));
            assert_eq!(manifest.state(0), Some(input.states[0]));
            assert_eq!(manifest.alias(0), Some(input.aliases[0]));
            assert_eq!(manifest.content().as_bytes(), input.content.as_bytes());
            assert_eq!(manifest.services().as_bytes(), input.services.as_bytes());
            assert!(manifest.object(usize::MAX).is_none());
            assert!(manifest.executable(usize::MAX).is_none());
            assert!(manifest.entry(usize::MAX).is_none());
            assert!(manifest.export(usize::MAX).is_none());
            assert!(manifest.interface(usize::MAX).is_none());
            assert!(manifest.state(usize::MAX).is_none());
            assert!(manifest.alias(usize::MAX).is_none());
            let mut output = [0xa5; 4096];
            let len = encode(&input, &mut output).unwrap();
            assert_eq!(&output[..len], GOLDEN);
            assert!(output[len..].iter().all(|b| *b == 0xa5));
            let mut unaligned = [0; 4096];
            unaligned[1..1 + GOLDEN.len()].copy_from_slice(GOLDEN);
            assert_eq!(
                PackageManifest::parse(&unaligned[1..1 + GOLDEN.len()])
                    .unwrap()
                    .object(1),
                Some(input.objects[1])
            );
        });
    }
    #[test]
    fn every_truncation_trailing_and_fixed_header_violation_is_rejected() {
        for len in 0..GOLDEN.len() {
            assert!(PackageManifest::parse(&GOLDEN[..len]).is_err(), "len {len}");
        }
        let mut bytes = [0; 4096];
        bytes[..GOLDEN.len()].copy_from_slice(GOLDEN);
        assert!(PackageManifest::parse(&bytes[..GOLDEN.len() + 1]).is_err());
        let mutations: &[(usize, &[u8])] = &[
            (0, b"X"),
            (8, &[1]),
            (10, &[127]),
            (12, &[0; 4]),
            (16, &[0; 32]),
            (60, &[1]),
            (78, &[1]),
            (88, &[1]),
            (127, &[1]),
            (64, &[0, 0]),
            (64, &[1, 1]),
            (66, &[65]),
            (68, &[65]),
            (70, &[65]),
            (72, &[65]),
            (74, &[3]),
            (76, &[65]),
            (80, &[255; 4]),
            (84, &[255; 4]),
        ];
        for (offset, value) in mutations {
            bytes[..GOLDEN.len()].copy_from_slice(GOLDEN);
            assert_ne!(
                &bytes[*offset..*offset + value.len()],
                *value,
                "ineffective mutation at {offset}"
            );
            bytes[*offset..*offset + value.len()].copy_from_slice(value);
            assert!(
                PackageManifest::parse(&bytes[..GOLDEN.len()]).is_err(),
                "offset {offset}"
            );
        }
    }
    #[test]
    fn records_reject_reserved_names_contracts_and_bad_references() {
        let cases: &[(usize, &[u8])] = &[
            (128, &[0, 0]),
            (130, &[9]),
            (132, &[1]),
            (136, &[0; 8]),
            (144, &[0; 32]),
            (176, b"/"),
            (176, &[255]),
            (183, b"x"),
            (1648, &[4]),
            (1652, &[2]),
            (1653, &[0]),
            (1653, &[4]),
            (1654, &[1]),
            (1656, &[0; 32]),
            (1696, &[0; 16]),
            (1712, &[5]),
            (1716, &[0]),
            (1718, &[0]),
            (1720, &[0; 16]),
            (1736, &[0; 32]),
            (1768, &[0; 32]),
            (1800, &[0; 32]),
            (1832, &[2]),
            (1840, &[2]),
            (1848, &[1]),
            (1858, &[1]),
            (1864, &[0]),
            (1864, &[2]),
            (1872, &[1]),
            (1924, &[1]),
            (1986, &[3]),
            (1987, &[1]),
            (1992, &[0]),
            (1992, &[16]),
            (1992, &[4]),
            (2024, &[0; 32]),
            (2060, &[1]),
            (2256, &[0; 16]),
            (2272, &[0; 4]),
            (2276, &[2]),
            (2280, &[1]),
            (2284, &[1]),
            (2288, &[0; 32]),
            (2320, &[3]),
            (2321, &[2]),
            (2322, &[1]),
            (2324, &[0]),
            (2328, &[1]),
            (2332, &[1]),
            (2336, &[2]),
            (2340, &[0, 0]),
            (2342, &[1]),
            (2351, &[1]),
            (2408, b"X"),
            (2592, b"X"),
        ];
        let mut bytes = [0; 4096];
        for (offset, value) in cases {
            bytes[..GOLDEN.len()].copy_from_slice(GOLDEN);
            assert_ne!(
                &bytes[*offset..*offset + value.len()],
                *value,
                "ineffective mutation at {offset}"
            );
            bytes[*offset..*offset + value.len()].copy_from_slice(value);
            assert!(
                PackageManifest::parse(&bytes[..GOLDEN.len()]).is_err(),
                "offset {offset}"
            );
        }
    }
    #[test]
    fn encoder_failures_preserve_output_and_catch_model_only_conflicts() {
        with_input(|input| {
            let mut output = [0xa5; 4096];
            for len in 0..GOLDEN.len() {
                assert!(encode(&input, &mut output[..len]).is_err());
                assert_eq!(output, [0xa5; 4096]);
            }
            let mut objects = input.objects.to_vec();
            for path in [
                "",
                "/app",
                "a/../b",
                "a//b",
                "a/./b",
                "a/",
                "a\\b",
                "a\0b",
                "data/text",
            ] {
                objects[0].path = path;
                let mut bad = input;
                bad.objects = &objects;
                assert!(encode(&bad, &mut output).is_err(), "path {path:?}");
                assert_eq!(output, [0xa5; 4096]);
            }
            // Non-adjacent parent conflict: a, a-b, a/b, z.
            for (o, path) in objects.iter_mut().zip(["a", "a-b", "a/b", "y", "z"]) {
                o.path = path;
            }
            let mut bad = input;
            bad.objects = &objects;
            assert!(encode(&bad, &mut output).is_err());
            let bad_alias = [ContentAlias {
                slot: 1,
                name: "other/name",
            }];
            bad = input;
            bad.aliases = &bad_alias;
            assert!(encode(&bad, &mut output).is_err());
            assert_eq!(output, [0xa5; 4096]);
            let mut exec = input.executables[0];
            exec.roles = ROLE_ENTRY;
            let execs = [exec];
            bad = input;
            bad.executables = &execs;
            assert!(encode(&bad, &mut output).is_err()); // Runtime export cannot claim this object.
            bad = input;
            bad.entries = &[];
            assert!(encode(&bad, &mut output).is_err());
            bad = input;
            bad.exports = &[];
            assert!(encode(&bad, &mut output).is_err());
            bad = input;
            bad.executables = &[];
            assert!(encode(&bad, &mut output).is_err());
            assert_eq!(output, [0xa5; 4096]);
        });
    }
    #[test]
    fn resource_only_and_wasm_use_the_same_outer_schema_without_native_fallback() {
        with_input(|input| {
            let mut content_bytes = [0; 24];
            crate::package_requirements::encode(&[], &mut content_bytes).unwrap();
            let content = PackageContentRequirements::parse(&content_bytes).unwrap();
            let mut service_bytes = [0; 24];
            crate::package_service_requirements::encode(&[], &mut service_bytes).unwrap();
            let services = PackageServiceRequirements::parse(&service_bytes).unwrap();
            let objects = [Object {
                path: "data",
                kind: ObjectKind::Content,
                byte_length: 0,
                hash: [1; 32],
            }];
            let resource = ManifestInput {
                objects: &objects,
                executables: &[],
                entries: &[],
                exports: &[],
                interfaces: &[],
                states: &[],
                aliases: &[],
                content: &content,
                services: &services,
                ..input
            };
            let mut output = [0; 4096];
            let len = encode(&resource, &mut output).unwrap();
            assert_eq!(len, 480);
            assert_eq!(
                PackageManifest::parse(&output[..len]).unwrap().counts(),
                [1, 0, 0, 0, 0, 0, 0]
            );
            for (kind, format) in [
                (ObjectKind::WasmCore, Format::WasmCore),
                (ObjectKind::WasmComponent, Format::WasmComponent),
            ] {
                let objects = [
                    Object {
                        path: "app",
                        kind,
                        byte_length: 8,
                        hash: [1; 32],
                    },
                    input.objects[3],
                ];
                let execs = [Executable {
                    object: 0,
                    format,
                    roles: ROLE_ENTRY,
                    native_abi: [0; 16],
                    kernel_abi: 0,
                    trap_abi: 0,
                    content_requirements: 0,
                    service_requirements: 0,
                    ..input.executables[0]
                }];
                let entries = [Entry {
                    contract_object: 1,
                    ..input.entries[0]
                }];
                let variant = ManifestInput {
                    objects: &objects,
                    executables: &execs,
                    entries: &entries,
                    ..resource
                };
                let len = encode(&variant, &mut output).unwrap();
                assert_eq!(
                    PackageManifest::parse(&output[..len])
                        .unwrap()
                        .executable(0),
                    Some(execs[0])
                );
                let mut wrong = execs;
                wrong[0].native_abi = [1; 16];
                assert!(encode(
                    &ManifestInput {
                        executables: &wrong,
                        ..variant
                    },
                    &mut output
                )
                .is_err());
            }
        });
    }
    #[test]
    fn full_object_and_64_bit_variant_boundaries_are_valid() {
        with_input(|input| {
            let mut cb = [0; 24];
            crate::package_requirements::encode(&[], &mut cb).unwrap();
            let content = PackageContentRequirements::parse(&cb).unwrap();
            let mut sb = [0; 24];
            crate::package_service_requirements::encode(&[], &mut sb).unwrap();
            let services = PackageServiceRequirements::parse(&sb).unwrap();
            let mut names = [[b'a', b'0', b'0', b'0']; 257];
            for (i, n) in names.iter_mut().enumerate() {
                n[1] = b'0' + (i / 100) as u8;
                n[2] = b'0' + (i / 10 % 10) as u8;
                n[3] = b'0' + (i % 10) as u8;
            }
            let mut objects: [Object; 257] = core::array::from_fn(|i| Object {
                path: core::str::from_utf8(&names[i]).unwrap(),
                kind: ObjectKind::Content,
                byte_length: 0,
                hash: [1; 32],
            });
            let mut output = [0; MAX_BYTES];
            let base = ManifestInput {
                objects: &objects[..256],
                executables: &[],
                entries: &[],
                exports: &[],
                interfaces: &[],
                states: &[],
                aliases: &[],
                content: &content,
                services: &services,
                ..input
            };
            let len = encode(&base, &mut output).unwrap();
            assert_eq!(
                PackageManifest::parse(&output[..len]).unwrap().object(255),
                Some(objects[255])
            );
            assert!(encode(
                &ManifestInput {
                    objects: &objects,
                    ..base
                },
                &mut output
            )
            .is_err());
            for o in &mut objects[..64] {
                o.kind = ObjectKind::NativeElf;
                o.byte_length = 17;
            }
            objects[64].kind = ObjectKind::Metadata;
            objects[64].byte_length = 192;
            objects[64].hash = [0x55; 32];
            let execs: [Executable; 64] = core::array::from_fn(|i| Executable {
                object: i as u32,
                roles: ROLE_ENTRY,
                content_requirements: 0,
                service_requirements: 0,
                ..input.executables[0]
            });
            let entries: [Entry; 64] = core::array::from_fn(|i| Entry {
                name: core::str::from_utf8(&names[i]).unwrap(),
                contract_object: 64,
                variants: u64::MAX,
                ..input.entries[0]
            });
            let large = ManifestInput {
                objects: &objects[..65],
                executables: &execs,
                entries: &entries,
                exports: &[],
                interfaces: &[],
                states: &[],
                aliases: &[],
                content: &content,
                services: &services,
                ..input
            };
            let len = encode(&large, &mut output).unwrap();
            let parsed = PackageManifest::parse(&output[..len]).unwrap();
            assert_eq!(parsed.entry(63).unwrap().variants, u64::MAX);
            assert_eq!(parsed.executable(63).unwrap().object, 63);
        });
    }
    #[test]
    fn ordinal_masks_multi_object_exports_and_absent_migration_are_distinct() {
        with_input(|input| {
            let mut bytes = [0; 184];
            bytes.copy_from_slice(input.content.as_bytes());
            bytes[24..28].copy_from_slice(&9u32.to_le_bytes());
            let content = PackageContentRequirements::parse(&bytes).unwrap();
            let aliases = [ContentAlias {
                slot: 9,
                name: "runtime",
            }];
            let mut exports = [input.exports[0], input.exports[1]];
            exports[1].objects = [20, 0, 0, 0];
            let states = [State {
                migration_entry: None,
                ..input.states[0]
            }];
            let changed = ManifestInput {
                content: &content,
                aliases: &aliases,
                exports: &exports,
                states: &states,
                ..input
            };
            let mut output = [0; 4096];
            let len = encode(&changed, &mut output).unwrap();
            let manifest = PackageManifest::parse(&output[..len]).unwrap();
            assert_eq!(manifest.content().get(0).unwrap().slot, 9);
            assert_eq!(manifest.executable(0).unwrap().content_requirements, 1);
            assert_eq!(manifest.export(1).unwrap().objects, [20, 0, 0, 0]);
            assert_eq!(manifest.state(0).unwrap().migration_entry, None);
            let execs = [Executable {
                content_requirements: 1 << 9,
                ..input.executables[0]
            }];
            assert!(encode(
                &ManifestInput {
                    executables: &execs,
                    ..changed
                },
                &mut output
            )
            .is_err());
            // Absent migration must not carry an index, including a valid Entry index in another table.
            output[2328..2332].copy_from_slice(&1u32.to_le_bytes());
            assert!(PackageManifest::parse(&output[..len]).is_err());
        });
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn raw_objects_and_real_interface_contract_are_cross_checked_without_promote_claim() {
        with_input(|input| {
            let mut entry_raw = [0u8; 192];
            entry_raw[..8].copy_from_slice(b"SOSECTR1");
            w16(&mut entry_raw, 8, 1);
            w16(&mut entry_raw, 10, 64);
            w32(&mut entry_raw, 12, 192);
            entry_raw[16..32].fill(0x77);
            w32(&mut entry_raw, 32, crate::kernel_abi::KERNEL_ABI_REVISION);
            w16(&mut entry_raw, 36, crate::startup_abi::STARTUP_ABI_REVISION);
            w16(&mut entry_raw, 38, 2);
            w16(&mut entry_raw, 40, 64);
            entry_raw[42] = 1;
            for (at, slot, kind, purpose) in [(64, 1, 4, 1), (128, 2, 13, 2)] {
                w32(&mut entry_raw, at, slot);
                w16(&mut entry_raw, at + 4, kind);
                entry_raw[at + 6] = purpose;
                entry_raw[at + 7] = 1;
            }
            crate::entry_contract::EntryContract::parse(&entry_raw).unwrap();
            let raw: [&[u8]; 5] = [
                b"wire native object\n",
                include_bytes!("../tests/fixtures/interface-contract-v1.bin"),
                b"resource\n",
                &entry_raw,
                include_bytes!("../tests/fixtures/state-schema-v1.bin"),
            ];
            let objects: [Object; 5] = core::array::from_fn(|i| Object {
                byte_length: raw[i].len() as u64,
                hash: object_hash(raw[i]),
                ..input.objects[i]
            });
            let contract = crate::interface_contract::InterfaceContract::parse(raw[1]).unwrap();
            let interfaces = [ProvidedInterface {
                contract_digest: contract.digest(),
                ..input.interfaces[0]
            }];
            let complete = ManifestInput {
                objects: &objects,
                interfaces: &interfaces,
                ..input
            };
            let mut output = [0; 4096];
            let len = encode(&complete, &mut output).unwrap();
            let parsed = PackageManifest::parse(&output[..len]).unwrap();
            assert_eq!(
                parsed.check_objects(|i| raw.get(i as usize).copied()),
                // Raw hashes and interface contract agree, but the content ABI
                // digests still have no corresponding self contract objects.
                Err(Error::Contract)
            );
            assert_eq!(
                parsed.check_objects(|i| if i == 2 {
                    None
                } else {
                    raw.get(i as usize).copied()
                }),
                Err(Error::MissingObject)
            );
            assert_eq!(
                parsed.check_objects(|i| if i == 0 {
                    Some(b"changed")
                } else {
                    raw.get(i as usize).copied()
                }),
                Err(Error::ObjectContent)
            );
            let before = parsed.revision_digest();
            let mut changed = interfaces;
            changed[0].revision += 1;
            let len = encode(
                &ManifestInput {
                    interfaces: &changed,
                    ..complete
                },
                &mut output,
            )
            .unwrap();
            let parsed = PackageManifest::parse(&output[..len]).unwrap();
            assert_ne!(before, parsed.revision_digest());
            assert_eq!(
                parsed.check_objects(|i| raw.get(i as usize).copied()),
                Err(Error::Contract)
            );
            let mut bad_raw = *include_bytes!("../tests/fixtures/interface-contract-v1.bin");
            bad_raw[8] = 2;
            let mut changed_objects = objects;
            changed_objects[1].hash = object_hash(&bad_raw);
            let len = encode(
                &ManifestInput {
                    objects: &changed_objects,
                    ..complete
                },
                &mut output,
            )
            .unwrap();
            let parsed = PackageManifest::parse(&output[..len]).unwrap();
            assert_eq!(
                parsed.check_objects(|i| if i == 1 {
                    Some(&bad_raw)
                } else {
                    raw.get(i as usize).copied()
                }),
                Err(Error::Contract)
            );
        });
    }
    #[cfg(feature = "package-format")]
    #[test]
    fn complete_manifest_revision_binds_self_facts_in_one_preimage() {
        let parsed = PackageManifest::parse(GOLDEN).unwrap();
        let mut independent = blake3::Hasher::new();
        independent.update(b"ScriptOS Ordinary PackageRevision v2\0");
        independent.update(&(GOLDEN.len() as u64).to_le_bytes());
        independent.update(GOLDEN);
        assert_eq!(parsed.revision_digest(), *independent.finalize().as_bytes());
        let base = parsed.revision_digest();
        let mut output = [0; 4096];
        for (offset, value) in [
            (16, 1),
            (48, 2),
            (144, 2),
            (176, b'B'),
            (1656, 1),
            (1688, 1),
            (1736, 1),
            (1800, 1),
            (1872, 1),
            (1894, 1),
            (2024, 1),
            (2288, 1),
            (2344, b'R'),
            (2440, 2),
        ] {
            output[..GOLDEN.len()].copy_from_slice(GOLDEN);
            output[offset] = value;
            // The Entry contract must change in both its declaration and referenced executable.
            if offset == 1872 {
                output[1720] = value;
            }
            assert_ne!(
                PackageManifest::parse(&output[..GOLDEN.len()])
                    .unwrap()
                    .revision_digest(),
                base,
                "offset {offset}"
            );
        }
        assert_ne!(object_hash(b"a"), object_hash(b"a\0"));
    }
}
