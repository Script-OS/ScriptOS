//! ScriptOS EntryContract StartupData v1.1 authority-free wire decoder.
//!
//! StartupData carries bounded application input and a reference to an optional immutable
//! EnvBlock. It never grants identity, handles, namespace access, or any other authority.

pub const STARTUP_DATA_MAGIC: [u8; 8] = *b"SOSSTRT1";
pub const STARTUP_ABI_REVISION: u16 = 1;
pub const STARTUP_DATA_HEADER_BYTES: usize = 128;
pub const STARTUP_ARG_RECORD_BYTES: usize = 8;
pub const STARTUP_DATA_MAX_BYTES: usize = 64 * 1024;
pub const STARTUP_ARG_MAX_COUNT: usize = 256;
pub const STARTUP_ARG_MAX_BYTES: usize = 4096;
pub const ENV_BLOCK_MAX_BYTES: u32 = 256 * 1024;
pub const STARTUP_MAPPING_ALIGNMENT: u64 = 4096;

pub const STARTUP_DATA_FLAG_NO_ENVIRONMENT: u32 = 1 << 0;
pub const STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT: u32 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupDataError {
    Truncated,
    InvalidMagic,
    UnsupportedRevision(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    InvalidLength,
    CapacityExceeded,
    InvalidEntryContract,
    InvalidArgument,
    InvalidActionDisplay,
    InvalidEnvironment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryContractId([u8; 16]);

impl EntryContractId {
    pub const fn new(bytes: [u8; 16]) -> Option<Self> {
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != 0 {
                return Some(Self(bytes));
            }
            index += 1;
        }
        None
    }

    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupEnvironment {
    NoEnvironment,
    EnvBlock {
        va: u64,
        bytes: u32,
        abi_revision: u16,
        env_revision: u64,
        view_digest: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupDataHeader {
    pub total_bytes: u32,
    pub argv_count: u32,
    pub argv_records_offset: u32,
    pub argv_payload_offset: u32,
    pub argv_payload_bytes: u32,
    pub entry_contract: EntryContractId,
    pub environment: StartupEnvironment,
    pub action_display_offset: u32,
    pub action_display_bytes: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct StartupDataView<'a> {
    bytes: &'a [u8],
    header: StartupDataHeader,
}

impl<'a> StartupDataView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, StartupDataError> {
        if bytes.len() < STARTUP_DATA_HEADER_BYTES {
            return Err(StartupDataError::Truncated);
        }
        if bytes[0..8] != STARTUP_DATA_MAGIC {
            return Err(StartupDataError::InvalidMagic);
        }
        let revision = read_u16(bytes, 8)?;
        if revision != STARTUP_ABI_REVISION {
            return Err(StartupDataError::UnsupportedRevision(revision));
        }
        if read_u16(bytes, 10)? as usize != STARTUP_DATA_HEADER_BYTES
            || read_u16(bytes, 24)? as usize != STARTUP_ARG_RECORD_BYTES
        {
            return Err(StartupDataError::InvalidHeader);
        }
        if read_u16(bytes, 26)? != 0
            || read_u16(bytes, 70)? != 0
            || !all_zero(exact_slice(bytes, 120, 8)?)
        {
            return Err(StartupDataError::NonZeroReserved);
        }

        let total_bytes = read_u32(bytes, 16)? as usize;
        let argv_count = read_u32(bytes, 20)? as usize;
        if total_bytes != bytes.len() || total_bytes > STARTUP_DATA_MAX_BYTES {
            return Err(StartupDataError::InvalidLength);
        }
        if argv_count > STARTUP_ARG_MAX_COUNT {
            return Err(StartupDataError::CapacityExceeded);
        }
        let argv_records_offset = read_u32(bytes, 28)? as usize;
        let argv_payload_offset = read_u32(bytes, 32)? as usize;
        let argv_payload_bytes = read_u32(bytes, 36)? as usize;
        if argv_records_offset != STARTUP_DATA_HEADER_BYTES {
            return Err(StartupDataError::InvalidHeader);
        }
        let expected_payload_offset = argv_records_offset
            .checked_add(
                argv_count
                    .checked_mul(STARTUP_ARG_RECORD_BYTES)
                    .ok_or(StartupDataError::InvalidLength)?,
            )
            .ok_or(StartupDataError::InvalidLength)?;
        if argv_payload_offset != expected_payload_offset {
            return Err(StartupDataError::InvalidHeader);
        }
        let payload_end = argv_payload_offset
            .checked_add(argv_payload_bytes)
            .ok_or(StartupDataError::InvalidLength)?;
        if payload_end > total_bytes {
            return Err(StartupDataError::InvalidLength);
        }

        let mut entry_contract_bytes = [0u8; 16];
        entry_contract_bytes.copy_from_slice(exact_slice(bytes, 40, 16)?);
        let entry_contract = EntryContractId::new(entry_contract_bytes)
            .ok_or(StartupDataError::InvalidEntryContract)?;

        let environment = match read_u32(bytes, 12)? {
            STARTUP_DATA_FLAG_NO_ENVIRONMENT => {
                if read_u64(bytes, 56)? != 0
                    || read_u32(bytes, 64)? != 0
                    || read_u16(bytes, 68)? != 0
                    || read_u64(bytes, 72)? != 0
                    || !all_zero(exact_slice(bytes, 80, 32)?)
                {
                    return Err(StartupDataError::InvalidEnvironment);
                }
                StartupEnvironment::NoEnvironment
            }
            STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT => {
                let va = read_u64(bytes, 56)?;
                let env_bytes = read_u32(bytes, 64)?;
                let abi_revision = read_u16(bytes, 68)?;
                let env_revision = read_u64(bytes, 72)?;
                let mut view_digest = [0u8; 32];
                view_digest.copy_from_slice(exact_slice(bytes, 80, 32)?);
                if va == 0
                    || va % STARTUP_MAPPING_ALIGNMENT != 0
                    || env_bytes == 0
                    || env_bytes > ENV_BLOCK_MAX_BYTES
                    || abi_revision == 0
                    || env_revision == 0
                    || digest_is_zero(&view_digest)
                {
                    return Err(StartupDataError::InvalidEnvironment);
                }
                StartupEnvironment::EnvBlock {
                    va,
                    bytes: env_bytes,
                    abi_revision,
                    env_revision,
                    view_digest,
                }
            }
            flags
                if flags
                    & !(STARTUP_DATA_FLAG_NO_ENVIRONMENT
                        | STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT)
                    != 0 =>
            {
                return Err(StartupDataError::UnknownFlags)
            }
            _ => return Err(StartupDataError::InvalidEnvironment),
        };

        let mut cursor = argv_payload_offset;
        for index in 0..argv_count {
            let record = argv_records_offset + index * STARTUP_ARG_RECORD_BYTES;
            let offset = read_u32(bytes, record)? as usize;
            let length = read_u32(bytes, record + 4)? as usize;
            let end = offset
                .checked_add(length)
                .ok_or(StartupDataError::InvalidArgument)?;
            if offset != cursor || length > STARTUP_ARG_MAX_BYTES || end > payload_end {
                return Err(StartupDataError::InvalidArgument);
            }
            validate_text(exact_slice(bytes, offset, length)?)
                .map_err(|_| StartupDataError::InvalidArgument)?;
            cursor = end;
        }
        if cursor != payload_end {
            return Err(StartupDataError::InvalidArgument);
        }

        let action_display_offset = read_u32(bytes, 112)? as usize;
        let action_display_bytes = read_u32(bytes, 116)? as usize;
        if action_display_bytes == 0 {
            if action_display_offset != 0 || payload_end != total_bytes {
                return Err(StartupDataError::InvalidActionDisplay);
            }
        } else {
            let action_end = action_display_offset
                .checked_add(action_display_bytes)
                .ok_or(StartupDataError::InvalidActionDisplay)?;
            if action_display_offset != payload_end || action_end != total_bytes {
                return Err(StartupDataError::InvalidActionDisplay);
            }
            validate_text(exact_slice(
                bytes,
                action_display_offset,
                action_display_bytes,
            )?)
            .map_err(|_| StartupDataError::InvalidActionDisplay)?;
        }

        Ok(Self {
            bytes,
            header: StartupDataHeader {
                total_bytes: total_bytes as u32,
                argv_count: argv_count as u32,
                argv_records_offset: argv_records_offset as u32,
                argv_payload_offset: argv_payload_offset as u32,
                argv_payload_bytes: argv_payload_bytes as u32,
                entry_contract,
                environment,
                action_display_offset: action_display_offset as u32,
                action_display_bytes: action_display_bytes as u32,
            },
        })
    }

    pub const fn header(self) -> StartupDataHeader {
        self.header
    }

    pub fn argument(self, index: usize) -> Result<&'a str, StartupDataError> {
        if index >= self.header.argv_count as usize {
            return Err(StartupDataError::InvalidArgument);
        }
        let record = self.header.argv_records_offset as usize + index * STARTUP_ARG_RECORD_BYTES;
        let offset = read_u32(self.bytes, record)? as usize;
        let length = read_u32(self.bytes, record + 4)? as usize;
        core::str::from_utf8(exact_slice(self.bytes, offset, length)?)
            .map_err(|_| StartupDataError::InvalidArgument)
    }

    pub fn action_display(self) -> Result<Option<&'a str>, StartupDataError> {
        if self.header.action_display_bytes == 0 {
            return Ok(None);
        }
        core::str::from_utf8(exact_slice(
            self.bytes,
            self.header.action_display_offset as usize,
            self.header.action_display_bytes as usize,
        )?)
        .map(Some)
        .map_err(|_| StartupDataError::InvalidActionDisplay)
    }
}

fn validate_text(bytes: &[u8]) -> Result<(), ()> {
    if bytes.contains(&0) || core::str::from_utf8(bytes).is_err() {
        Err(())
    } else {
        Ok(())
    }
}

fn exact_slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], StartupDataError> {
    bytes
        .get(
            offset
                ..offset
                    .checked_add(len)
                    .ok_or(StartupDataError::InvalidLength)?,
        )
        .ok_or(StartupDataError::InvalidLength)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, StartupDataError> {
    Ok(u16::from_le_bytes(
        exact_slice(bytes, offset, 2)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, StartupDataError> {
    Ok(u32::from_le_bytes(
        exact_slice(bytes, offset, 4)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, StartupDataError> {
    Ok(u64::from_le_bytes(
        exact_slice(bytes, offset, 8)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().fold(0u8, |acc, byte| acc | *byte) == 0
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn valid_no_environment() -> std::vec::Vec<u8> {
        let mut bytes = vec![0u8; STARTUP_DATA_HEADER_BYTES];
        bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
        put_u16(&mut bytes, 8, STARTUP_ABI_REVISION);
        put_u16(&mut bytes, 10, STARTUP_DATA_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
        put_u32(&mut bytes, 16, STARTUP_DATA_HEADER_BYTES as u32);
        put_u16(&mut bytes, 24, STARTUP_ARG_RECORD_BYTES as u16);
        put_u32(&mut bytes, 28, STARTUP_DATA_HEADER_BYTES as u32);
        put_u32(&mut bytes, 32, STARTUP_DATA_HEADER_BYTES as u32);
        bytes[40..56].fill(0xA5);
        bytes
    }

    #[test]
    fn no_environment_header_round_trips() {
        let bytes = valid_no_environment();
        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(
            view.header().total_bytes as usize,
            STARTUP_DATA_HEADER_BYTES
        );
        assert_eq!(view.header().argv_count, 0);
        assert_eq!(view.header().entry_contract.bytes(), [0xA5; 16]);
        assert_eq!(view.header().environment, StartupEnvironment::NoEnvironment);
        assert_eq!(view.action_display().unwrap(), None);
    }

    #[test]
    fn canonical_arguments_and_action_display_are_bounded() {
        let first = b"root";
        let second = b"--headless";
        let action = b"Package Store";
        let records_end = STARTUP_DATA_HEADER_BYTES + 2 * STARTUP_ARG_RECORD_BYTES;
        let payload_end = records_end + first.len() + second.len();
        let mut bytes = vec![0u8; payload_end + action.len()];
        bytes[..STARTUP_DATA_HEADER_BYTES].copy_from_slice(&valid_no_environment());
        let total_bytes = bytes.len() as u32;
        put_u32(&mut bytes, 16, total_bytes);
        put_u32(&mut bytes, 20, 2);
        put_u32(&mut bytes, 32, records_end as u32);
        put_u32(&mut bytes, 36, (first.len() + second.len()) as u32);
        put_u32(&mut bytes, STARTUP_DATA_HEADER_BYTES, records_end as u32);
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + 4,
            first.len() as u32,
        );
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES,
            (records_end + first.len()) as u32,
        );
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES + 4,
            second.len() as u32,
        );
        bytes[records_end..records_end + first.len()].copy_from_slice(first);
        bytes[records_end + first.len()..payload_end].copy_from_slice(second);
        put_u32(&mut bytes, 112, payload_end as u32);
        put_u32(&mut bytes, 116, action.len() as u32);
        bytes[payload_end..].copy_from_slice(action);

        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(view.argument(0).unwrap(), "root");
        assert_eq!(view.argument(1).unwrap(), "--headless");
        assert_eq!(view.action_display().unwrap(), Some("Package Store"));
    }

    #[test]
    fn reserved_ambiguous_and_environment_fields_fail_closed() {
        let mut reserved = valid_no_environment();
        reserved[120] = 1;
        assert_eq!(
            StartupDataView::parse(&reserved).unwrap_err(),
            StartupDataError::NonZeroReserved
        );

        let mut both_flags = valid_no_environment();
        put_u32(
            &mut both_flags,
            12,
            STARTUP_DATA_FLAG_NO_ENVIRONMENT | STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT,
        );
        assert_eq!(
            StartupDataView::parse(&both_flags).unwrap_err(),
            StartupDataError::InvalidEnvironment
        );

        let mut hidden_env = valid_no_environment();
        put_u32(&mut hidden_env, 64, 4096);
        assert_eq!(
            StartupDataView::parse(&hidden_env).unwrap_err(),
            StartupDataError::InvalidEnvironment
        );
    }
}
