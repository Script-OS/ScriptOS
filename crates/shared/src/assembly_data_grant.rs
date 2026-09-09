//! Complete DataGrant selection component for ordinary assembly input.
//! Decoding authenticates no grant, subject, object, provider or deployment.
//! This is not a standalone manifest, kernel ABI record or runtime capability.

pub const BYTES: usize = 208;
pub const MAX_KEY_BYTES: usize = 64;
/// This assembly profile's bound, not a replacement for the kernel's bound.
pub const MAX_DELEGATION_DEPTH: u8 = 8;

pub mod directory {
    pub const LOOKUP: u16 = 1 << 0;
    pub const LIST: u16 = 1 << 1;
    pub const METADATA: u16 = 1 << 2;
    pub const READ_LINK: u16 = 1 << 3;
    pub const CREATE_FILE: u16 = 1 << 4;
    pub const CREATE_DIRECTORY: u16 = 1 << 5;
    pub const CREATE_SYMLINK: u16 = 1 << 6;
    pub const UNLINK: u16 = 1 << 7;
    pub const RENAME_SOURCE: u16 = 1 << 8;
    pub const RENAME_DESTINATION: u16 = 1 << 9;
    pub const ALL: u16 = (1 << 10) - 1;
}
pub mod file {
    pub const READ: u16 = 1 << 0;
    pub const WRITE: u16 = 1 << 1;
    pub const APPEND: u16 = 1 << 2;
    pub const TRUNCATE: u16 = 1 << 3;
    pub const METADATA: u16 = 1 << 4;
    pub const FLUSH: u16 = 1 << 5;
    pub const MAP_READ: u16 = 1 << 6;
    pub const ALL: u16 = (1 << 7) - 1;
}
pub mod stream {
    pub const BYTE_SOURCE: u8 = 1 << 0;
    pub const BYTE_SINK: u8 = 1 << 1;
    pub const ALL: u8 = BYTE_SOURCE | BYTE_SINK;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    User { workspace: u64, user: u64 },
    Workspace { workspace: u64 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrincipalRef {
    User(u64),
    /// Schema shape only. M1 admission must reject group-derived authorization.
    Group(u64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ObjectKind {
    File = 1,
    Directory = 2,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lifetime {
    Session = 1,
    ContinuousSource = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataGrantChoice<'a> {
    pub source_workspace: u64,
    pub source_deployment: &'a str,
    pub grant: u64,
    pub owner: Owner,
    pub subject: PrincipalRef,
    pub target_workspace: u64,
    pub target_deployment: &'a str,
    /// Nonreused name in the source provider's object domain, not a raw-store ID.
    pub object: u64,
    pub kind: ObjectKind,
    /// LOOKUP also permits resolving narrower child directories in this grant.
    pub directory_rights: u16,
    /// For Directory, the ceiling on subsequently resolved descendant files.
    pub file_rights: u16,
    pub stream_rights: u8,
    pub delegation_depth: u8,
    pub lifetime: Lifetime,
    /// Finite duration in the selected machine clock's units, not a deadline.
    pub max_lease_ticks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Framing,
    Tag,
    Reserved,
    Name,
    Identity,
    Rights,
    Lifetime,
    OutputTooSmall,
}

impl<'a> DataGrantChoice<'a> {
    pub fn validate(&self) -> Result<(), Error> {
        key(self.source_deployment)?;
        key(self.target_deployment)?;
        let owner_valid = match self.owner {
            Owner::User { workspace, user } => workspace != 0 && user != 0,
            Owner::Workspace { workspace } => workspace != 0,
        };
        let subject = match self.subject {
            PrincipalRef::User(id) | PrincipalRef::Group(id) => id,
        };
        if self.source_workspace == 0
            || self.grant == 0
            || !owner_valid
            || subject == 0
            || self.target_workspace == 0
            || self.object == 0
        {
            return Err(Error::Identity);
        }
        if self.max_lease_ticks == 0 || self.delegation_depth > MAX_DELEGATION_DEPTH {
            return Err(Error::Lifetime);
        }
        let d = self.directory_rights;
        let f = self.file_rights;
        let s = self.stream_rights;
        if d & !directory::ALL != 0 || f & !file::ALL != 0 || s & !stream::ALL != 0 {
            return Err(Error::Rights);
        }
        match self.kind {
            ObjectKind::File if d != 0 || f == 0 => return Err(Error::Rights),
            ObjectKind::Directory if d == 0 || (f != 0 && d & directory::LOOKUP == 0) => {
                return Err(Error::Rights)
            }
            _ => {}
        }
        if (f & file::MAP_READ != 0 && f & file::READ == 0)
            || (s & stream::BYTE_SOURCE != 0 && f & file::READ == 0)
            || (s & stream::BYTE_SINK != 0 && f & (file::WRITE | file::APPEND) == 0)
        {
            return Err(Error::Rights);
        }
        Ok(())
    }

    /// Exact component bytes only; the enclosing assembly selects this schema.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES {
            return Err(Error::Framing);
        }
        if bytes[78..80] != [0, 0] {
            return Err(Error::Reserved);
        }
        let owner = match bytes[68] {
            1 => Owner::User {
                workspace: u64_at(bytes, 16),
                user: u64_at(bytes, 24),
            },
            2 => {
                if u64_at(bytes, 24) != 0 {
                    return Err(Error::Reserved);
                }
                Owner::Workspace {
                    workspace: u64_at(bytes, 16),
                }
            }
            _ => return Err(Error::Tag),
        };
        let subject = match bytes[69] {
            1 => PrincipalRef::User(u64_at(bytes, 32)),
            2 => PrincipalRef::Group(u64_at(bytes, 32)),
            _ => return Err(Error::Tag),
        };
        let kind = match bytes[70] {
            1 => ObjectKind::File,
            2 => ObjectKind::Directory,
            _ => return Err(Error::Tag),
        };
        let lifetime = match bytes[71] {
            1 => Lifetime::Session,
            2 => Lifetime::ContinuousSource,
            _ => return Err(Error::Tag),
        };
        let value = Self {
            source_workspace: u64_at(bytes, 0),
            grant: u64_at(bytes, 8),
            owner,
            subject,
            target_workspace: u64_at(bytes, 40),
            object: u64_at(bytes, 48),
            max_lease_ticks: u64_at(bytes, 56),
            source_deployment: text(bytes, 80, u16_at(bytes, 64) as usize)?,
            target_deployment: text(bytes, 144, u16_at(bytes, 66) as usize)?,
            kind,
            lifetime,
            directory_rights: u16_at(bytes, 72),
            file_rights: u16_at(bytes, 74),
            stream_rights: bytes[76],
            delegation_depth: bytes[77],
        };
        value.validate()?;
        Ok(value)
    }

    /// Full preflight before any write; successful writes preserve the tail.
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.validate()?;
        let b = output.get_mut(..BYTES).ok_or(Error::OutputTooSmall)?;
        b.fill(0);
        let (owner_workspace, owner_user, owner_tag) = match self.owner {
            Owner::User { workspace, user } => (workspace, user, 1),
            Owner::Workspace { workspace } => (workspace, 0, 2),
        };
        let (subject, subject_tag) = match self.subject {
            PrincipalRef::User(id) => (id, 1),
            PrincipalRef::Group(id) => (id, 2),
        };
        for (offset, value) in [
            (0, self.source_workspace),
            (8, self.grant),
            (16, owner_workspace),
            (24, owner_user),
            (32, subject),
            (40, self.target_workspace),
            (48, self.object),
            (56, self.max_lease_ticks),
        ] {
            b[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        b[64..66].copy_from_slice(&(self.source_deployment.len() as u16).to_le_bytes());
        b[66..68].copy_from_slice(&(self.target_deployment.len() as u16).to_le_bytes());
        b[68] = owner_tag;
        b[69] = subject_tag;
        b[70] = self.kind as u8;
        b[71] = self.lifetime as u8;
        b[72..74].copy_from_slice(&self.directory_rights.to_le_bytes());
        b[74..76].copy_from_slice(&self.file_rights.to_le_bytes());
        b[76] = self.stream_rights;
        b[77] = self.delegation_depth;
        b[80..80 + self.source_deployment.len()].copy_from_slice(self.source_deployment.as_bytes());
        b[144..144 + self.target_deployment.len()]
            .copy_from_slice(self.target_deployment.as_bytes());
        Ok(BYTES)
    }
}

fn key(value: &str) -> Result<(), Error> {
    if value.is_empty()
        || value.len() > MAX_KEY_BYTES
        || value == "."
        || value == ".."
        || value
            .bytes()
            .any(|b| b < 32 || b == 127 || b == b'/' || b == b'\\')
    {
        Err(Error::Name)
    } else {
        Ok(())
    }
}
fn text(bytes: &[u8], offset: usize, len: usize) -> Result<&str, Error> {
    if len == 0 || len > MAX_KEY_BYTES {
        return Err(Error::Name);
    }
    if bytes[offset + len..offset + MAX_KEY_BYTES]
        .iter()
        .any(|b| *b != 0)
    {
        return Err(Error::Reserved);
    }
    let value = core::str::from_utf8(&bytes[offset..offset + len]).map_err(|_| Error::Name)?;
    key(value)?;
    Ok(value)
}
fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}
fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
