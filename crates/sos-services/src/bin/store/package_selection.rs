use super::{reply, StoreRepo};
use lore_store::Hash;
use shared::{Error, Message};
use sos_services::{
    asm_protocol::MAX_ENTRIES,
    package_image::boot_catalog,
    pm_protocol::IP_PID,
    store_protocol::{ASM_PID, CMD_LOAD_PACKAGES, CMD_SAVE_PACKAGES},
};

pub(super) fn package_selection(repo: &mut StoreRepo, msg: &Message) {
    let cmd = msg.payload[0];
    let result = (|| {
        let catalog = boot_catalog().ok_or(Error::InvalidArg)?;
        match (cmd, msg.sender as usize) {
            (CMD_LOAD_PACKAGES, ASM_PID) => match repo.backend().package_revisions() {
                None => Ok((0, 0)),
                Some(saved) => {
                    let mask = catalog.mask_for_revisions(saved.iter().map(Hash::as_bytes))?;
                    Ok((u64::from(mask), 1))
                }
            },
            (CMD_SAVE_PACKAGES, IP_PID) => {
                let mut mask = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap());
                catalog.validate_mask(mask)?;
                let mut revisions = [Hash::ZERO; MAX_ENTRIES];
                let count = mask.count_ones() as usize;
                for hash in &mut revisions[..count] {
                    let slot = mask.trailing_zeros() as usize;
                    *hash = Hash::from(catalog.get(slot).ok_or(Error::InvalidArg)?.revision);
                    mask &= mask - 1;
                }
                repo.save_package_revisions(&revisions[..count]).map_err(|error| match error {
                    lore_store::BackendError::NoSpace => Error::NoSpace,
                    lore_store::BackendError::Failure(_) => Error::Io,
                })?;
                Ok((0, 0))
            }
            _ => Err(Error::CapDenied),
        }
    })();
    match result {
        Ok((value, saved)) => reply(cmd, Error::Success as u32, value, saved),
        Err(error) => reply(cmd, error as u32, 0, 0),
    }
}
