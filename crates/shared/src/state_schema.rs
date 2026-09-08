//! Complete package-owned private-state declarations, not a state-data interpreter.
//! Owner, SafeBranch, write lease and migration execution remain separate authority.

pub const MAGIC: [u8; 8] = *b"SOSSTAT1";
pub const SCHEMA_MAJOR: u16 = 1;
pub const HEADER_BYTES: usize = 24;
pub const FIELD_COUNT: usize = 6;
pub const MAX_FIELD_BYTES: usize = 8192;
pub const MAX_BYTES: usize = HEADER_BYTES + FIELD_COUNT * (4 + MAX_FIELD_BYTES);

#[derive(Clone, Copy, Debug)]
#[repr(usize)]
pub enum Field {
    Layout = 0,
    Invariants,
    Initialization,
    Compatibility,
    Migration,
    Concurrency,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Framing,
    Revision,
    Reserved,
    Field,
    OutputTooSmall,
}

pub struct StateSchema<'a> {
    bytes: &'a [u8],
    fields: [&'a str; FIELD_COUNT],
}

impl<'a> StateSchema<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Framing);
        }
        if bytes[..8] != MAGIC
            || u16_at(bytes, 8) != SCHEMA_MAJOR
            || u16_at(bytes, 10) as usize != HEADER_BYTES
            || u32_at(bytes, 12) as usize != bytes.len()
            || u16_at(bytes, 20) as usize != FIELD_COUNT
        {
            return Err(Error::Framing);
        }
        if u32_at(bytes, 16) == 0 {
            return Err(Error::Revision);
        }
        if u16_at(bytes, 22) != 0 {
            return Err(Error::Reserved);
        }
        let mut fields = [""; FIELD_COUNT];
        let mut cursor = HEADER_BYTES;
        for field in &mut fields {
            let length_bytes = bytes.get(cursor..cursor + 4).ok_or(Error::Framing)?;
            let len = u32_at(length_bytes, 0) as usize;
            if len == 0 || len > MAX_FIELD_BYTES {
                return Err(Error::Field);
            }
            cursor += 4;
            // cursor <= MAX_BYTES, len <= MAX_FIELD_BYTES, including on RV32.
            *field = validate_field(bytes.get(cursor..cursor + len).ok_or(Error::Framing)?)?;
            cursor += len;
        }
        if cursor != bytes.len() {
            return Err(Error::Framing);
        }
        Ok(Self { bytes, fields })
    }

    /// Package-owned format revision; it never establishes compatibility alone.
    pub fn format_revision(&self) -> u32 {
        u32_at(self.bytes, 16)
    }
    pub fn field(&self, field: Field) -> &'a str {
        self.fields[field as usize]
    }
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[cfg(feature = "package-format")]
    pub fn digest(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS State Schema v1\0");
        hash.update(&(self.bytes.len() as u64).to_le_bytes());
        hash.update(self.bytes);
        *hash.finalize().as_bytes()
    }
}

/// Writes exactly the canonical declaration, preserving all output on failure
/// and the unused tail on success. No normalization of package text occurs.
pub fn encode(
    format_revision: u32,
    fields: [&str; FIELD_COUNT],
    output: &mut [u8],
) -> Result<usize, Error> {
    if format_revision == 0 {
        return Err(Error::Revision);
    }
    let mut total = HEADER_BYTES;
    for field in fields {
        validate_field(field.as_bytes())?;
        total += 4 + field.len();
    }
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }
    output[..total].fill(0);
    output[..8].copy_from_slice(&MAGIC);
    output[8..10].copy_from_slice(&SCHEMA_MAJOR.to_le_bytes());
    output[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    output[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    output[16..20].copy_from_slice(&format_revision.to_le_bytes());
    output[20..22].copy_from_slice(&(FIELD_COUNT as u16).to_le_bytes());
    let mut cursor = HEADER_BYTES;
    for field in fields {
        output[cursor..cursor + 4].copy_from_slice(&(field.len() as u32).to_le_bytes());
        cursor += 4;
        output[cursor..cursor + field.len()].copy_from_slice(field.as_bytes());
        cursor += field.len();
    }
    Ok(total)
}

fn validate_field(bytes: &[u8]) -> Result<&str, Error> {
    if bytes.is_empty() || bytes.len() > MAX_FIELD_BYTES {
        return Err(Error::Field);
    }
    let text = core::str::from_utf8(bytes).map_err(|_| Error::Field)?;
    if !text.ends_with('\n')
        || text.ends_with("\n\n")
        || text.trim().is_empty()
        || text.chars().any(|c| c.is_control() && c != '\n')
        || text.lines().any(|line| line.ends_with(' '))
    {
        return Err(Error::Field);
    }
    Ok(text)
}
fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
