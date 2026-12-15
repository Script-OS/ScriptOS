use super::{dyn_table_from_repo, reply, StoreRepo};
use lore_store::Hash;
use shared::{Error, Message};
use sos_services::{
    asm_protocol::MAX_ENTRIES,
    package_image::{boot_catalog, ActiveSelection, UnifiedCatalog},
    pm_protocol::{IP_PID, PM_PID},
    store_protocol::{ASM_PID, CMD_LOAD_PACKAGES, CMD_SAVE_PACKAGES},
    syscall,
};

pub(super) fn package_selection(repo: &mut StoreRepo, msg: &Message) {
    let cmd = msg.payload[0];
    let result = (|| {
        let ws_id = syscall::my_ws_id();
        let static_cat = boot_catalog().ok_or(Error::InvalidArg)?;
        let catalog = UnifiedCatalog::new(Some(static_cat), dyn_table_from_repo(repo));
        match (cmd, msg.sender as usize) {
            (CMD_LOAD_PACKAGES, ASM_PID | PM_PID) => match repo.backend().package_revisions() {
                None => Ok((0, 0)),
                Some(saved) => {
                    let sel = catalog
                        .selection_from_revisions(saved.iter().map(Hash::as_bytes), ws_id)?;
                    Ok((sel.to_u64(), 1))
                }
            },
            (CMD_SAVE_PACKAGES, IP_PID | PM_PID) => {
                let sel = ActiveSelection::from_u64(u64::from_le_bytes(
                    msg.payload[8..16].try_into().unwrap(),
                ));
                catalog.validate_selection(sel, ws_id)?;
                let mut revisions = [Hash::ZERO; MAX_ENTRIES];
                let mut count = 0usize;
                for (slot, realm) in sel.iter() {
                    let rev = catalog
                        .revision_for_realm(slot, realm)
                        .ok_or(Error::InvalidArg)?;
                    revisions[count] = Hash::from(rev);
                    count += 1;
                }
                repo.save_package_revisions(&revisions[..count])
                    .map_err(|error| match error {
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
