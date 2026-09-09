//! Build/import user-independent bootstrap choices through the original Native graph checks.
//! Success is not proof of publication, raw claims, current Endpoint authority or admission.

use crate::dependency_bindings::{DependencyBindings, PackageInput};
use shared::bootstrap_catalog::{self as wire, Action, Catalog};
use shared::build_provenance::TrustedProvenanceKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSeed<'a> {
    pub name: &'a str,
    /// Local reference into this checked graph, never a persisted PackageInstanceId.
    pub node: u16,
    pub entry: u16,
    pub executable: u16,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Wire(wire::Error),
    Dependency(crate::dependency_bindings::Error),
    Commitment,
}

pub fn build(graph: &DependencyBindings<'_>, actions: &[ActionSeed<'_>]) -> Result<Vec<u8>, Error> {
    if actions.is_empty() || actions.len() > wire::MAX_ACTIONS {
        return Err(Error::Wire(wire::Error::Format));
    }
    let mut roots = Vec::with_capacity(actions.len());
    let mut rows = Vec::with_capacity(actions.len());
    for action in actions {
        check_action(graph, action.node, action.entry, action.executable)?;
        roots.push(action.node);
        rows.push(Action {
            name: action.name,
            entry: action.entry,
            executable: action.executable,
        });
    }
    let forest = graph.dependency_forest(&roots).map_err(Error::Dependency)?;
    let mut bytes =
        vec![0; wire::HEADER_BYTES + rows.len() * wire::ACTION_BYTES + forest.as_bytes().len()];
    wire::encode(&rows, forest.as_bytes(), &mut bytes).map_err(Error::Wire)?;
    Ok(bytes)
}

/// Inputs are exact original packages in catalog forest-node order. The caller supplies current
/// policy independently; neither a disk record nor this catalog selects its trusted keys/epoch.
pub fn import<'a>(
    bytes: &[u8],
    expected: [u8; 32],
    inputs: &[PackageInput<'a>],
    epoch: u64,
    keys: &[TrustedProvenanceKey],
) -> Result<DependencyBindings<'a>, Error> {
    let catalog = Catalog::parse(bytes).map_err(Error::Wire)?;
    if catalog.commitment() != expected {
        return Err(Error::Commitment);
    }
    let graph = DependencyBindings::check_forest(catalog.forest(), inputs, epoch, keys)
        .map_err(Error::Dependency)?;
    for i in 0..catalog.action_count() {
        let action = catalog.action(i).expect("parsed action");
        let node = catalog.forest().root(i).expect("one root per action");
        check_action(&graph, node, action.entry, action.executable)?;
    }
    Ok(graph)
}

fn check_action(
    graph: &DependencyBindings<'_>,
    node: u16,
    entry: u16,
    executable: u16,
) -> Result<(), Error> {
    graph
        .entry_contract(node, entry)
        .map_err(Error::Dependency)?;
    graph
        .native_code_closure(node, entry, executable)
        .map_err(Error::Dependency)?;
    Ok(())
}
