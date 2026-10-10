//! AssemblyHead record/source recovery facts for the existing local assembler.
//!
//! The reader must use its authenticated RawStore domain and finish each original invocation
//! before copying into private destinations. This core performs no IPC, mutation or grant
//! production. A recovered record is not an approved Assembly or a checked launch plan.

use core::convert::Infallible;
use package_native_core::native_deployment_bindings::WorkspaceSelectionProjection;
use shared::{
    native_assembly::{self, NativeAssemblyRecord},
    package_catalog_service::NodePublication,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E = Infallible> {
    Input,
    Read(E),
    Length,
    Identity,
    Record(native_assembly::Error),
    Selection,
    Publication,
}

/// Exact persisted byte/Ref facts, not publication approval or runtime identity.
pub struct RecoveredAssembly<'a> {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
    pub record: NativeAssemblyRecord<'a>,
    pub source: &'a [u8],
    pub selection: WorkspaceSelectionProjection<'a>,
}

/// Recover the actual AssemblyHead and its complete record/source. `expected_store` and
/// `workspace` come from the independent local context; `store`/`anchor` and `head` are actual
/// authenticated RawStore observations. Absence does not read or change either destination.
/// A reader failure or corrupt object is never absence. All reads must return complete private
/// copies; no returned borrow may point into a provider's transferred owner window.
#[allow(clippy::too_many_arguments)]
pub fn recover<'a, E>(
    expected_store: [u8; 32],
    workspace: u64,
    store: [u8; 32],
    anchor: u64,
    head: Result<Option<([u8; 32], u64)>, E>,
    record_destination: &'a mut [u8],
    source_destination: &'a mut [u8],
    mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
) -> Result<Option<RecoveredAssembly<'a>>, Error<E>> {
    let head = head.map_err(Error::Read)?;
    if expected_store == [0; 32]
        || expected_store != store
        || workspace == 0
        || anchor == 0
        || anchor == u64::MAX
        || !crate::assembler_preparation::valid_ref(head, anchor)
    {
        return Err(Error::Input);
    }
    let Some((object_id, ref_sequence)) = head else {
        return Ok(None);
    };
    if record_destination.len() < native_assembly::HEADER_BYTES {
        return Err(Error::Input);
    }
    let (total, copied) = read_object(object_id, record_destination).map_err(Error::Read)?;
    if total < native_assembly::HEADER_BYTES as u64
        || total > native_assembly::MAX_BYTES as u64
        || copied as u64 != total
        || copied > record_destination.len()
    {
        return Err(Error::Length);
    }
    let record =
        NativeAssemblyRecord::parse(&record_destination[..copied]).map_err(Error::Record)?;
    if record.raw_object_id() != object_id
        || record.store_id() != store
        || record.workspace() != workspace
    {
        return Err(Error::Identity);
    }
    if (0..record.publication_count())
        .any(|index| record.publication(index).unwrap().ref_sequence > ref_sequence)
    {
        return Err(Error::Publication);
    }
    if (source_destination.len() as u64) < record.source_bytes() {
        return Err(Error::Input);
    }
    let (total, copied) =
        read_object(record.source_object_id(), source_destination).map_err(Error::Read)?;
    if total != record.source_bytes() || copied as u64 != total || copied > source_destination.len()
    {
        return Err(Error::Length);
    }
    let source = &source_destination[..copied];
    let selection = check_record_source(record, source)?;
    Ok(Some(RecoveredAssembly {
        object_id,
        ref_sequence,
        record,
        source,
        selection,
    }))
}

/// Check original immutable record/source correspondence, without inventing a Head observation.
/// The Native adapter also uses this after authenticating each historical business Ref/claim.
pub(crate) fn check_record_source<'a, E>(
    record: NativeAssemblyRecord<'_>,
    source: &'a [u8],
) -> Result<WorkspaceSelectionProjection<'a>, Error<E>> {
    record.check_source(source).map_err(Error::Record)?;
    let (owner, _) = shared::workspace_policy::WorkspacePolicy::parse_prefix(&source[8..])
        .map_err(|_| Error::Selection)?;
    if owner.workspace != record.workspace() {
        return Err(Error::Identity);
    }
    let selection = WorkspaceSelectionProjection::parse(source).map_err(|_| Error::Selection)?;
    // This checks the complete distinct revision set, preserving duplicate forest nodes.
    // It does not authenticate the publication rows or reconstruct checked deployments.
    for index in 0..record.publication_count() {
        let revision = record.publication(index).unwrap().revision;
        if !(0..selection.forest().node_count())
            .any(|i| selection.forest().node(i).unwrap().revision() == revision)
        {
            return Err(Error::Publication);
        }
    }
    for index in 0..selection.forest().node_count() {
        let revision = selection.forest().node(index).unwrap().revision();
        if !(0..record.publication_count())
            .any(|i| record.publication(i).unwrap().revision == revision)
        {
            return Err(Error::Publication);
        }
    }
    Ok(selection)
}

/// Compare every source revision with the original local Package owner's current exact
/// publications. The caller supplies an independently checked catalog observation and its
/// StoreId; matching fields alone authenticate neither a provider nor current provenance.
/// Catalog order may differ from source order and may include unselected revisions. All
/// observations of a selected revision must agree, so a good duplicate cannot hide a bad one.
pub fn check_publications(
    recovered: &RecoveredAssembly<'_>,
    package_store: [u8; 32],
    publications: &[NodePublication],
) -> Result<(), Error> {
    if package_store != recovered.record.store_id()
        || publications.len() > shared::dependency_forest::MAX_NODES
    {
        return Err(Error::Input);
    }
    for index in 0..recovered.record.publication_count() {
        let expected = recovered.record.publication(index).unwrap();
        let mut found = false;
        for publication in publications {
            if publication.revision == expected.revision {
                if *publication != expected {
                    return Err(Error::Publication);
                }
                found = true;
            }
        }
        if !found {
            return Err(Error::Publication);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "assembly_runtime_tests.rs"]
mod tests;
