//! Canonical workspace policy framing shared by Native selection writers/readers.
//!
//! This module owns the single `WorkspacePolicy` model and its original field
//! order. Parsing validates framing only; workspace admission and policy checks
//! remain with the existing checked deployment bindings.
use crate::resource_policy::ResourceLimits;

/// Largest encoded policy: fixed header, a 64-byte key, and eleven u64 limits.
pub const MAX_BYTES: usize = 8 + 1 + 8 + MAX_ASSEMBLER_KEY_BYTES + 11 * 8;
/// Maximum encoded assembler deployment key length in bytes.
pub const MAX_ASSEMBLER_KEY_BYTES: usize = crate::native_action::MAX_ACTION_NAME_BYTES;

/// A workspace property, never a library realm or proof of trusted admission.
/// Activation must authenticate the selected isolation against HiveBase facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceIsolation {
    VirtualMachine,
    TrustedSandbox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspacePolicy<'a> {
    pub workspace: u64,
    pub isolation: WorkspaceIsolation,
    /// Stable assembler source key within this workspace, not source authority.
    /// The source need not be a Native deployment in this host check window.
    pub assembler_deployment: &'a str,
    pub limits: ResourceLimits,
}

/// Errors in the canonical fixed policy frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Invalid encoded field, excessive key length, or truncated/malformed input.
    Format,
    /// Output buffer cannot hold the complete frame.
    Capacity,
}

impl<'a> WorkspacePolicy<'a> {
    /// Encode the original workspace policy wire fields into `out`.
    ///
    /// Validation and capacity checks happen before the first write, so errors
    /// leave the caller's buffer unchanged.
    pub fn encode_into(self, out: &mut [u8]) -> Result<usize, Error> {
        let key = self.assembler_deployment.as_bytes();
        if key.len() > MAX_ASSEMBLER_KEY_BYTES {
            return Err(Error::Format);
        }
        let required = 8 + 1 + 8 + key.len() + 11 * 8;
        if out.len() < required {
            return Err(Error::Capacity);
        }

        let mut cursor = 0;
        put_u64(out, &mut cursor, self.workspace);
        out[cursor] = match self.isolation {
            WorkspaceIsolation::VirtualMachine => 1,
            WorkspaceIsolation::TrustedSandbox => 2,
        };
        cursor += 1;
        put_u64(out, &mut cursor, key.len() as u64);
        out[cursor..cursor + key.len()].copy_from_slice(key);
        cursor += key.len();
        let limits = self.limits;
        for value in [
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
        ] {
            put_u64(out, &mut cursor, value);
        }
        Ok(cursor)
    }

    /// Parse one policy prefix, returning the unconsumed suffix.
    ///
    /// The returned key borrows `bytes`. This validates only frame shape and
    /// representation; semantic checks remain at the existing policy boundary.
    pub fn parse_prefix(bytes: &'a [u8]) -> Result<(Self, &'a [u8]), Error> {
        let mut remaining = bytes;
        let workspace = read_u64(&mut remaining)?;
        let isolation = match take(&mut remaining, 1)?[0] {
            1 => WorkspaceIsolation::VirtualMachine,
            2 => WorkspaceIsolation::TrustedSandbox,
            _ => return Err(Error::Format),
        };
        let key_length = usize::try_from(read_u64(&mut remaining)?).map_err(|_| Error::Format)?;
        if key_length > MAX_ASSEMBLER_KEY_BYTES {
            return Err(Error::Format);
        }
        let key_bytes = take(&mut remaining, key_length)?;
        let assembler_deployment = core::str::from_utf8(key_bytes).map_err(|_| Error::Format)?;
        let limits = ResourceLimits {
            period_ns: read_u64(&mut remaining)?,
            cpu_time_ns: read_u64(&mut remaining)?,
            io_bytes: read_u64(&mut remaining)?,
            virtual_pages: read_u64(&mut remaining)?,
            preserve_pages: read_u64(&mut remaining)?,
            resident_pages: read_u64(&mut remaining)?,
            io_queue_entries: read_u64(&mut remaining)?,
            processes: read_u64(&mut remaining)?,
            threads: read_u64(&mut remaining)?,
            handle_entries: read_u64(&mut remaining)?,
            inbound_invocations: read_u64(&mut remaining)?,
        };
        Ok((
            Self {
                workspace,
                isolation,
                assembler_deployment,
                limits,
            },
            remaining,
        ))
    }

    /// Parse exactly one policy with no trailing bytes.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let (policy, remaining) = Self::parse_prefix(bytes)?;
        if !remaining.is_empty() {
            return Err(Error::Format);
        }
        Ok(policy)
    }
}

fn put_u64(out: &mut [u8], cursor: &mut usize, value: u64) {
    let end = *cursor + 8;
    out[*cursor..end].copy_from_slice(&value.to_le_bytes());
    *cursor = end;
}

fn take<'a>(remaining: &mut &'a [u8], length: usize) -> Result<&'a [u8], Error> {
    let bytes = remaining.get(..length).ok_or(Error::Format)?;
    let rest = remaining.get(length..).ok_or(Error::Format)?;
    *remaining = rest;
    Ok(bytes)
}

fn read_u64(remaining: &mut &[u8]) -> Result<u64, Error> {
    let bytes = take(remaining, 8)?;
    let array: [u8; 8] = bytes.try_into().map_err(|_| Error::Format)?;
    Ok(u64::from_le_bytes(array))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{Error, WorkspaceIsolation, WorkspacePolicy, MAX_ASSEMBLER_KEY_BYTES, MAX_BYTES};
    use crate::resource_policy::ResourceLimits;
    use std::vec;

    fn policy(key: &str, isolation: WorkspaceIsolation, workspace: u64) -> WorkspacePolicy<'_> {
        WorkspacePolicy {
            workspace,
            isolation,
            assembler_deployment: key,
            limits: ResourceLimits {
                period_ns: 1,
                cpu_time_ns: 2,
                io_bytes: 3,
                virtual_pages: 4,
                preserve_pages: 5,
                resident_pages: 6,
                io_queue_entries: 7,
                processes: 8,
                threads: 9,
                handle_entries: 10,
                inbound_invocations: 11,
            },
        }
    }

    #[test]
    fn preserves_original_literal_wire_layout() {
        let value = policy(
            "k",
            WorkspaceIsolation::VirtualMachine,
            0x0102_0304_0506_0708,
        );
        let mut encoded = [0; MAX_BYTES];
        let length = value.encode_into(&mut encoded).unwrap();
        let mut expected = vec![8, 7, 6, 5, 4, 3, 2, 1, 1];
        expected.extend_from_slice(&1u64.to_le_bytes());
        expected.push(b'k');
        for n in 1u64..=11 {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        assert_eq!(&encoded[..length], expected.as_slice());
        assert_eq!(length, 8 + 1 + 8 + 1 + 88);
    }

    #[test]
    fn round_trips_both_isolation_values() {
        for isolation in [
            WorkspaceIsolation::VirtualMachine,
            WorkspaceIsolation::TrustedSandbox,
        ] {
            let value = policy("assembler", isolation, 7);
            let mut encoded = [0; MAX_BYTES];
            let length = value.encode_into(&mut encoded).unwrap();
            assert_eq!(WorkspacePolicy::parse(&encoded[..length]), Ok(value));
        }
    }

    #[test]
    fn checks_key_and_output_capacity_before_writing() {
        let mut output = [0xA5; MAX_BYTES];
        let before = output;
        assert_eq!(
            policy(
                "x".repeat(MAX_ASSEMBLER_KEY_BYTES + 1).as_str(),
                WorkspaceIsolation::VirtualMachine,
                1
            )
            .encode_into(&mut output),
            Err(Error::Format)
        );
        assert_eq!(output, before);
        assert_eq!(
            policy("key", WorkspaceIsolation::VirtualMachine, 1)
                .encode_into(&mut output[..(8 + 1 + 8 + 3 + 88 - 1)]),
            Err(Error::Capacity)
        );
        assert_eq!(output, before);
        let key64 = "x".repeat(MAX_ASSEMBLER_KEY_BYTES);
        let length = policy(&key64, WorkspaceIsolation::TrustedSandbox, 1)
            .encode_into(&mut output)
            .unwrap();
        assert_eq!(length, MAX_BYTES);
    }

    #[test]
    fn rejects_every_truncated_prefix() {
        let value = policy("assembler", WorkspaceIsolation::TrustedSandbox, 9);
        let mut encoded = [0; MAX_BYTES];
        let length = value.encode_into(&mut encoded).unwrap();
        for end in 0..length {
            assert_eq!(
                WorkspacePolicy::parse_prefix(&encoded[..end]),
                Err(Error::Format),
                "prefix length {end}"
            );
        }
    }

    #[test]
    fn rejects_invalid_enum_utf8_and_oversized_key() {
        let value = policy("k", WorkspaceIsolation::VirtualMachine, 1);
        let mut encoded = [0; MAX_BYTES];
        let length = value.encode_into(&mut encoded).unwrap();
        let mut unknown = encoded;
        unknown[8] = 3;
        assert_eq!(
            WorkspacePolicy::parse_prefix(&unknown[..length]),
            Err(Error::Format)
        );
        let mut utf8 = encoded;
        utf8[17] = 0xFF;
        assert_eq!(
            WorkspacePolicy::parse_prefix(&utf8[..length]),
            Err(Error::Format)
        );
        let mut oversized = encoded;
        oversized[9..17].copy_from_slice(&65u64.to_le_bytes());
        assert_eq!(
            WorkspacePolicy::parse_prefix(&oversized[..length]),
            Err(Error::Format)
        );
    }

    #[test]
    fn exact_parse_rejects_residue_but_prefix_parse_returns_it() {
        let mut encoded = [0; MAX_BYTES];
        let empty = WorkspacePolicy {
            limits: ResourceLimits {
                period_ns: 0,
                cpu_time_ns: 0,
                io_bytes: 0,
                virtual_pages: 0,
                preserve_pages: 0,
                resident_pages: 0,
                io_queue_entries: 0,
                processes: 0,
                threads: 0,
                handle_entries: 0,
                inbound_invocations: 0,
            },
            ..policy("", WorkspaceIsolation::VirtualMachine, 0)
        };
        let length = empty.encode_into(&mut encoded).unwrap();
        let mut framed = encoded[..length].to_vec();
        framed.push(0xCC);
        assert_eq!(WorkspacePolicy::parse(&framed), Err(Error::Format));
        let (parsed, rest) = WorkspacePolicy::parse_prefix(&framed).unwrap();
        assert_eq!(parsed, empty);
        assert_eq!(rest, &[0xCC]);
    }
}
