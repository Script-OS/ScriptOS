//! Exact immutable BP2 input recovery before the assembler authorizes a Selection operation.
//! These checked bytes are still data: the caller must verify the loader's original checked
//! Assembly/Package closure and durable claims before publishing or using the selection.

use shared::blueprint_selection::{self, ConfigurationRecord, SelectionRecord, SELECTION_BYTES};
use shared::raw_store::raw_store_object_id;
use shared::startup_abi::InitialBlueprintSelectionObjectId;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Input,
    Read(E),
    Object,
    Selection(blueprint_selection::Error),
    Configuration(blueprint_selection::Error),
}

pub struct InitialBlueprint<'a> {
    pub selection: SelectionRecord,
    pub configuration: ConfigurationRecord<'a>,
}

/// Recover the signed locator's exact Selection and its named configurations. Read `last_usable`
/// first so the returned `next` configuration can borrow the sole caller-owned scratch. The
/// adapter must read through the assembler's authenticated RawStore domain and owner window.
/// `check` runs before either configuration is superseded in scratch; the production adapter
/// binds it to the original checked Assembly owner. False stops before the next object read.
/// This function does not interpret isolated objects as a committed journal Selection.
pub fn read_initial<'a, E>(
    expected_store: [u8; 32],
    expected_workspace: u64,
    locator: InitialBlueprintSelectionObjectId,
    configuration_scratch: &'a mut [u8],
    mut read: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
    mut check: impl FnMut(ConfigurationRecord<'_>) -> bool,
) -> Result<InitialBlueprint<'a>, Error<E>> {
    if expected_store == [0; 32]
        || expected_workspace == 0
        || configuration_scratch.len() < blueprint_selection::CONFIGURATION_HEADER_BYTES + 64
    {
        return Err(Error::Input);
    }
    let mut selection_bytes = [0; SELECTION_BYTES];
    let selection_id = locator.bytes();
    let (total, copied) = read(selection_id, &mut selection_bytes).map_err(Error::Read)?;
    if total != SELECTION_BYTES as u64
        || copied != SELECTION_BYTES
        || raw_store_object_id(&selection_bytes) != selection_id
    {
        return Err(Error::Object);
    }
    let selection = SelectionRecord::parse(&selection_bytes).map_err(Error::Selection)?;
    if selection.store_id != expected_store || selection.workspace_id != expected_workspace {
        return Err(Error::Input);
    }
    let scratch_len = configuration_scratch
        .len()
        .min(blueprint_selection::MAX_CONFIGURATION_BYTES);
    let scratch = &mut configuration_scratch[..scratch_len];
    if let Some(last) = selection.last_usable_object_id {
        let previous = read_configuration(last, expected_workspace, scratch, &mut read)?;
        if !check(previous) {
            return Err(Error::Input);
        }
    }
    let configuration = read_configuration(
        selection.next_configuration_object_id,
        expected_workspace,
        scratch,
        &mut read,
    )?;
    if !check(configuration) {
        return Err(Error::Input);
    }
    Ok(InitialBlueprint {
        selection,
        configuration,
    })
}

fn read_configuration<'a, E>(
    object_id: [u8; 32],
    expected_workspace: u64,
    scratch: &'a mut [u8],
    read: &mut impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
) -> Result<ConfigurationRecord<'a>, Error<E>> {
    let (total, copied) = read(object_id, scratch).map_err(Error::Read)?;
    if total != copied as u64
        || copied > scratch.len()
        || raw_store_object_id(&scratch[..copied]) != object_id
    {
        return Err(Error::Object);
    }
    let configuration =
        ConfigurationRecord::parse(&scratch[..copied]).map_err(Error::Configuration)?;
    if configuration.workspace_id() != expected_workspace {
        return Err(Error::Input);
    }
    Ok(configuration)
}

#[cfg(test)]
#[path = "assembler_blueprint_tests.rs"]
mod tests;
