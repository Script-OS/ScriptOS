//! Kernel-private one-shot User admission. Bytes authenticate nothing; only the original
//! stopped-kernel mailbox and the source Identity provider gate authorize the target import.
use super::{get64, get_instance, put64, put_instance, Error, RequestBinding};
pub const FRAME_BYTES: usize = 256;
pub use crate::identity_admission::INTERFACE_ID;
const MAGIC: [u8; 8] = *b"SOSLWA01";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserAdmission {
    pub binding: RequestBinding,
    pub facts: [u64; 10],
}
impl UserAdmission {
    pub fn validate(self) -> Result<(), Error> {
        let claims =
            crate::identity_admission::Claims::from_words(self.facts).ok_or(Error::Identity)?;
        if !self.binding.is_well_formed()
            || self.binding.export_id != 3
            || claims.normal_workspace != self.binding.destination.workspace_id
            || claims.normal_generation != self.binding.destination.workspace_generation
        {
            return Err(Error::Identity);
        }
        Ok(())
    }
    pub fn encode(self) -> Result<[u8; FRAME_BYTES], Error> {
        self.validate()?;
        let mut out = [0; FRAME_BYTES];
        out[..8].copy_from_slice(&MAGIC);
        for (at, word) in [
            (8, self.binding.machine_epoch),
            (16, self.binding.channel_generation),
            (24, self.binding.sequence),
            (32, self.binding.export_generation),
        ] {
            put64(&mut out, at, word);
        }
        put_instance(&mut out, 40, self.binding.source);
        put_instance(&mut out, 96, self.binding.destination);
        for (i, word) in self.facts.into_iter().enumerate() {
            put64(&mut out, 152 + i * 8, word);
        }
        Ok(out)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != FRAME_BYTES {
            return Err(Error::Length);
        }
        if bytes[..8] != MAGIC {
            return Err(Error::Version);
        }
        if [52..56, 108..112, 232..256]
            .iter()
            .any(|r| bytes[r.clone()].iter().any(|b| *b != 0))
        {
            return Err(Error::Reserved);
        }
        let value = Self {
            binding: RequestBinding {
                machine_epoch: get64(bytes, 8),
                channel_generation: get64(bytes, 16),
                sequence: get64(bytes, 24),
                export_id: 3,
                export_generation: get64(bytes, 32),
                source: get_instance(bytes, 40),
                destination: get_instance(bytes, 96),
            },
            facts: core::array::from_fn(|i| get64(bytes, 152 + i * 8)),
        };
        value.validate()?;
        Ok(value)
    }
    pub fn require_pair(
        self,
        pair: super::binding::ChannelBinding,
        receiving: bool,
    ) -> Result<Self, Error> {
        let (source, destination) = if receiving {
            (pair.peer, pair.local)
        } else {
            (pair.local, pair.peer)
        };
        if self.binding.machine_epoch != pair.machine_epoch
            || self.binding.channel_generation != pair.channel_generation
            || self.binding.source != source
            || self.binding.destination != destination
        {
            return Err(Error::Binding);
        }
        Ok(self)
    }
}
