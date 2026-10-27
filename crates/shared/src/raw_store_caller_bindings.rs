//! Immutable RawStore ordinary caller rows from the machine's StartupData.
//! Reply observations supply the actual checked source; request payload cannot select a row.

use crate::{boot_policy::{M1RawStoreCaller, M1RawStoreRootBuildProfile},
    caller_source::CallerSource,
    kernel_abi::{ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind},
    raw_store::RawStoreDomainId};

const MAGIC: &[u8; 8] = b"SOSRCB01";
pub const HEADER_BYTES: usize = 16;
pub const ROW_BYTES: usize = 48;
pub const MAX_ROWS: usize = 4;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_ROWS * ROW_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerBinding {
    pub caller: M1RawStoreCaller,
    pub source: CallerSource,
}

#[derive(Clone, Copy)]
pub struct CallerBindings<'a> { bytes: &'a [u8] }

fn caller(raw: u8) -> Option<M1RawStoreCaller> {
    Some(match raw {
        2 => M1RawStoreCaller::SystemIdentity,
        3 => M1RawStoreCaller::SystemCredential,
        8 => M1RawStoreCaller::NormalVfs,
        9 => M1RawStoreCaller::NormalEnvironment,
        _ => return None,
    })
}

impl<'a> CallerBindings<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < HEADER_BYTES || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes() || bytes[12..16] != [0; 4] { return None; }
        let count = u16::from_le_bytes(bytes[10..12].try_into().ok()?) as usize;
        if count > MAX_ROWS || bytes.len() != HEADER_BYTES + count * ROW_BYTES { return None; }
        let view = Self { bytes };
        let mut previous = 0;
        for index in 0..count {
            let binding = view.row(index)?;
            if binding.caller as u8 <= previous
                || (0..index).any(|prior| view.row(prior).unwrap().source == binding.source) {
                return None;
            }
            previous = binding.caller as u8;
        }
        Some(view)
    }

    pub fn rows(self) -> impl Iterator<Item = CallerBinding> + 'a {
        (0..(self.bytes.len() - HEADER_BYTES) / ROW_BYTES).map(move |index| self.row(index).unwrap())
    }

    fn row(self, index: usize) -> Option<CallerBinding> {
        let offset = HEADER_BYTES.checked_add(index.checked_mul(ROW_BYTES)?)?;
        let bytes = self.bytes.get(offset..offset + ROW_BYTES)?;
        if bytes[1..8] != [0; 7] || bytes[42..48] != [0; 6] { return None; }
        Some(CallerBinding {
            caller: caller(bytes[0])?,
            source: CallerSource::new(bytes[8..40].try_into().ok()?,
                u16::from_le_bytes(bytes[40..42].try_into().ok()?))?,
        })
    }

    /// The Reply owner observes either its local checked birth or protected peer provenance.
    pub fn authorize_local(
        self, profile: M1RawStoreRootBuildProfile, envelope: ReceivedInvocationEnvelope,
        observed: CallerSource, system_workspace: u64,
    ) -> Option<RawStoreDomainId> {
        let sender = envelope.current_sender;
        if system_workspace == 0 || !envelope.is_well_formed() || !envelope.expects_reply
            || envelope.delegated || envelope.origin != sender
            || sender.subject_kind != ReceivedSubjectKind::System
            || sender.issuer_kind != ReceivedIssuerKind::Assembler { return None; }
        let caller = self.rows().find(|row| row.source == observed)?.caller;
        let expected_workspace = match caller {
            M1RawStoreCaller::SystemIdentity | M1RawStoreCaller::SystemCredential => system_workspace,
            M1RawStoreCaller::NormalEnvironment | M1RawStoreCaller::NormalVfs => profile.normal_workspace_id(),
            _ => return None,
        };
        if sender.workspace_id != expected_workspace {
            return None;
        }
        let row = profile.raw_store().bindings().into_iter().find(|row| row.caller == caller)?;
        let bit = crate::raw_store_service::raw_store_boot_operation_mask(&[envelope.operation])?;
        (row.operation_mask & bit == bit).then_some(row.domain)
    }
}

pub fn encode(rows: &[CallerBinding], output: &mut [u8]) -> Option<usize> {
    if rows.len() > MAX_ROWS { return None; }
    let length = HEADER_BYTES + rows.len() * ROW_BYTES;
    let bytes = output.get_mut(..length)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(rows.len() as u16).to_le_bytes());
    for (index, row) in rows.iter().enumerate() {
        let start = HEADER_BYTES + index * ROW_BYTES;
        bytes[start] = row.caller as u8;
        bytes[start + 8..start + 40].copy_from_slice(&row.source.source_object_id);
        bytes[start + 40..start + 42].copy_from_slice(&row.source.instance.to_le_bytes());
    }
    CallerBindings::parse(bytes)?;
    Some(length)
}
