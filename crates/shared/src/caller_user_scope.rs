//! One live Reply's actual User scope. A caller-local LA number only selects its real table entry.
use crate::kernel_abi::*;
pub const BYTES: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserScope {
    pub user: u64,
    pub workspace: u64,
    pub generation: u32,
    pub clock_epoch: u32,
    pub expires: u64,
}
impl UserScope {
    pub fn words(self) -> [u64; 4] {
        [
            self.user,
            self.workspace,
            u64::from(self.generation) | (u64::from(self.clock_epoch) << 32),
            self.expires,
        ]
    }
    pub fn from_words(w: [u64; 4]) -> Option<Self> {
        let s = Self {
            user: w[0],
            workspace: w[1],
            generation: w[2] as u32,
            clock_epoch: (w[2] >> 32) as u32,
            expires: w[3],
        };
        (s.user != 0
            && s.workspace != 0
            && s.generation != 0
            && s.clock_epoch != 0
            && s.expires != 0)
            .then_some(s)
    }
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != BYTES {
            return None;
        }
        Self::from_words(core::array::from_fn(|i| {
            u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())
        }))
    }
}
pub fn validate_request(r: CapInvokeRequest) -> Result<(), KernelStatus> {
    if r.target
        .decode()
        .is_none_or(|p| p.kind != HandleType::Reply)
        || r.control.operation() != REPLY_OPERATION_DESCRIBE_USER_SCOPE
        || r.control.mode() != InvokeMode::Blocking
        || r.control.inline_count() != 2
        || r.control.attachment_count() != 0
        || r.descriptor != RawHandle::INVALID
        || r.deadline.clock_epoch == 0
        || !r.deadline.is_well_formed()
        || r.inline_words[1] == 0
        || r.inline_words[1].checked_add(BYTES as u64).is_none()
        || r.inline_words[0] != 0
            && RawHandle::from_raw_unchecked(r.inline_words[0])
                .decode()
                .is_none_or(|p| p.kind != HandleType::LaunchAuthority)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}
