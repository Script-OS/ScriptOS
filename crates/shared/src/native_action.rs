//! Stable source identity for one native action declaration.
//!
//! This component names bytes and a declaration key only. Domain, workspace, and source policy
//! are checked independently by the approved assembler and BP2 context.

pub const BYTES: usize = 112;
pub const TARGET_BYTES: usize = 32 + BYTES;
pub const MAX_ACTION_NAME_BYTES: usize = crate::assembly_data_grant::MAX_KEY_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeploymentRealm {
    System,
    User(u64),
}

impl DeploymentRealm {
    pub const fn user(self) -> Option<u64> {
        match self {
            Self::System => None,
            Self::User(user) => Some(user),
        }
    }

    pub const fn is_well_formed(self) -> bool {
        !matches!(self, Self::User(0))
    }

    /// Decode the existing variable-width deployment-realm encoding.
    pub fn decode(input: &mut &[u8]) -> Option<Self> {
        let (realm, length) = match *input.first()? {
            1 => (Self::System, 1),
            2 => {
                let user = u64::from_le_bytes(input.get(1..9)?.try_into().ok()?);
                if user == 0 {
                    return None;
                }
                (Self::User(user), 9)
            }
            _ => return None,
        };
        *input = &input[length..];
        Some(realm)
    }

    /// Encode the existing variable-width deployment-realm representation.
    pub fn encode_into(self, output: &mut [u8]) -> Option<usize> {
        if !self.is_well_formed() {
            return None;
        }
        match self {
            Self::System => {
                let byte = output.first_mut()?;
                *byte = 1;
                Some(1)
            }
            Self::User(user) => {
                let bytes = output.get_mut(..9)?;
                bytes[0] = 2;
                bytes[1..9].copy_from_slice(&user.to_le_bytes());
                Some(9)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeActionReference<'a> {
    pub source_object_id: [u8; 32],
    pub realm: DeploymentRealm,
    pub name: &'a str,
}

/// One ordinary declaration in an exact immutable Assembly record. These are identity
/// facts only: the local owner must authenticate the committed record, source, current
/// Package closure and grant/admission before launch. Boot source selection uses the
/// original ActionReference because it precedes Assembly publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeTargetReference<'a> {
    pub assembly_object_id: [u8; 32],
    pub action: NativeActionReference<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Reserved,
    SourceObjectId,
    AssemblyObjectId,
    Realm,
    Name,
}

impl<'a> NativeTargetReference<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != TARGET_BYTES {
            return Err(Error::Length);
        }
        let assembly_object_id = bytes[..32].try_into().unwrap();
        if is_zero(&assembly_object_id) {
            return Err(Error::AssemblyObjectId);
        }
        Ok(Self {
            assembly_object_id,
            action: NativeActionReference::parse(&bytes[32..])?,
        })
    }

    /// Validate both references and capacity before changing the caller's output.
    pub fn encode_into(self, output: &mut [u8]) -> Result<usize, Error> {
        if is_zero(&self.assembly_object_id) {
            return Err(Error::AssemblyObjectId);
        }
        let mut action = [0; BYTES];
        self.action.encode_into(&mut action)?;
        let bytes = output.get_mut(..TARGET_BYTES).ok_or(Error::Length)?;
        bytes[..32].copy_from_slice(&self.assembly_object_id);
        bytes[32..].copy_from_slice(&action);
        Ok(TARGET_BYTES)
    }
}

impl<'a> NativeActionReference<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES {
            return Err(Error::Length);
        }
        if bytes[34..40].iter().any(|byte| *byte != 0) {
            return Err(Error::Reserved);
        }

        let mut source_object_id = [0; 32];
        source_object_id.copy_from_slice(&bytes[..32]);
        if is_zero(&source_object_id) {
            return Err(Error::SourceObjectId);
        }

        let realm = match bytes[32] {
            1 if read_u64(bytes, 40) == 0 => DeploymentRealm::System,
            2 if read_u64(bytes, 40) != 0 => DeploymentRealm::User(read_u64(bytes, 40)),
            _ => return Err(Error::Realm),
        };
        let name_len = usize::from(bytes[33]);
        if !(1..=MAX_ACTION_NAME_BYTES).contains(&name_len) {
            return Err(Error::Name);
        }
        let name_bytes = &bytes[48..48 + name_len];
        if bytes[48 + name_len..BYTES].iter().any(|byte| *byte != 0) {
            return Err(Error::Reserved);
        }
        let name = core::str::from_utf8(name_bytes).map_err(|_| Error::Name)?;
        if !valid_declaration_key(name) {
            return Err(Error::Name);
        }
        Ok(Self {
            source_object_id,
            realm,
            name,
        })
    }

    /// Write the canonical fixed-width form, then validate it with the same parser.
    pub fn encode_into(self, output: &mut [u8]) -> Result<usize, Error> {
        if output.len() < BYTES {
            return Err(Error::Length);
        }
        if is_zero(&self.source_object_id) {
            return Err(Error::SourceObjectId);
        }
        if !self.realm.is_well_formed() {
            return Err(Error::Realm);
        }
        if !valid_declaration_key(self.name) {
            return Err(Error::Name);
        }

        let bytes = &mut output[..BYTES];
        bytes.fill(0);
        bytes[..32].copy_from_slice(&self.source_object_id);
        bytes[32] = match self.realm {
            DeploymentRealm::System => 1,
            DeploymentRealm::User(_) => 2,
        };
        bytes[33] = self.name.len() as u8;
        if let DeploymentRealm::User(user) = self.realm {
            bytes[40..48].copy_from_slice(&user.to_le_bytes());
        }
        bytes[48..48 + self.name.len()].copy_from_slice(self.name.as_bytes());
        NativeActionReference::parse(bytes)?;
        Ok(BYTES)
    }
}

pub fn valid_declaration_key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ACTION_NAME_BYTES
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte >= 32 && byte != 127 && byte != b'/' && byte != b'\\')
}

fn is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("bounded realm field"),
    )
}
