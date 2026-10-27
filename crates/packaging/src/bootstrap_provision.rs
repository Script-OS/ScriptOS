//! Offline C4 Package-domain provisioning into a newly created original raw image.
//! This creates no runtime capability, user or service operation journal.

use crate::atomic_file::AtomicNewFile;
use crate::dependency_bindings::PackageInput;
use crate::raw_store_image::{
    prepare_seeded_raw_store_image_domains, RawStoreImageBuildSpec, RawStoreSeedRef,
};
use shared::bootstrap_catalog::CatalogBinding;
use shared::machine_generation::ProvenanceTrustPolicy;
use shared::package_catalog_service::NodePublication;
use shared::package_manifest::{object_hash, PackageManifest};
use shared::package_object_storage::{self as mapping, RootDescriptor};
use shared::package_record::{self, PackageRecord};
use std::collections::BTreeMap;

/// Original immutable bytes in catalog forest-node order. Proofs use strict full-byte order.
pub struct Package<'a> {
    pub manifest: &'a [u8],
    pub objects: &'a [&'a [u8]],
    pub attestations: &'a [&'a [u8]],
}

/// Exact immutable BP2 objects prepared from a first pass over the original Package refs.
/// The assembler still verifies these claims and commits the initial Selection itself.
pub struct InitialBlueprintSeed<'a> {
    pub assembly: &'a [u8],
    pub configuration: &'a [u8],
    pub selection: &'a [u8],
}

#[derive(Debug)]
pub enum Error {
    Catalog(crate::bootstrap_catalog::Error),
    Record(crate::package_record::Error),
    Mapping(mapping::Error),
    Raw(crate::raw_store_image::RawStoreImageBuildError),
    Input,
    ConflictingRecord,
}

/// Verify the full catalog/packages/current policy, then publish a fresh Package-domain image.
/// The caller fixes store/id/length/commitment before provisioning through the machine source.
/// No existing image is updated, and no output is published on validation/write/mount failure.
pub fn build_image(
    spec: RawStoreImageBuildSpec<'_>,
    catalog: &[u8],
    expected: CatalogBinding,
    packages: &[Package<'_>],
    policy: ProvenanceTrustPolicy<'_>,
) -> Result<(), Error> {
    let output = prepare_image(spec, catalog, expected, packages, policy, &[], None, None)?;
    output
        .publish()
        .map_err(crate::raw_store_image::map_publish_error)
        .map_err(Error::Raw)
}

/// Run the original provisioner once to obtain actual Package Ref rows for an initial Assembly.
/// The prepared image is discarded; the final image must repeat and verify these same rows.
pub fn probe_publications(
    spec: RawStoreImageBuildSpec<'_>,
    catalog: &[u8],
    expected: CatalogBinding,
    packages: &[Package<'_>],
    policy: ProvenanceTrustPolicy<'_>,
    sources: &[&crate::boot_native_source::CheckedBootNativeSource],
) -> Result<Vec<NodePublication>, Error> {
    let mut rows = Vec::new();
    let probe = prepare_image(
        spec,
        catalog,
        expected,
        packages,
        policy,
        sources,
        None,
        Some(&mut rows),
    )?;
    drop(probe);
    Ok(rows)
}

pub(crate) fn prepare_image(
    spec: RawStoreImageBuildSpec<'_>,
    catalog: &[u8],
    expected: CatalogBinding,
    packages: &[Package<'_>],
    policy: ProvenanceTrustPolicy<'_>,
    sources: &[&crate::boot_native_source::CheckedBootNativeSource],
    initial_blueprint: Option<&InitialBlueprintSeed<'_>>,
    publication_rows: Option<&mut Vec<NodePublication>>,
) -> Result<AtomicNewFile, Error> {
    let source = sources.first().copied();
    if initial_blueprint.is_some() && source.is_none() {
        return Err(Error::Input);
    }
    for source in sources {
        source
            .selection()
            .check_source(source.bytes())
            .map_err(|_| Error::Input)?;
        if source.selection().domain() == shared::system_boot::PACKAGE_RAW_STORE_DOMAIN {
            return Err(Error::Input);
        }
    }
    expected
        .check_catalog(spec.store_id, catalog)
        .map_err(|e| Error::Catalog(crate::bootstrap_catalog::Error::Wire(e)))?;
    let inputs: Vec<_> = packages
        .iter()
        .map(|p| {
            Ok(PackageInput {
                manifest: p.manifest,
                objects: p.objects,
                provenance: p.attestations.first().copied().ok_or(Error::Input)?,
            })
        })
        .collect::<Result<_, Error>>()?;
    crate::bootstrap_catalog::import(
        catalog,
        expected.commitment(),
        &inputs,
        policy.epoch(),
        policy.keys(),
    )
    .map_err(Error::Catalog)?;
    let mut policy_bytes = [0; package_record::POLICY_MAX_BYTES];
    let policy_len = policy
        .write_preimage_component(&mut policy_bytes)
        .map_err(|_| Error::Input)?;
    let mut objects = BTreeMap::new();
    let mut refs = BTreeMap::new();
    let mut revisions = Vec::new();
    for package in packages {
        let manifest = PackageManifest::parse(package.manifest).map_err(|_| Error::Input)?;
        let revision = manifest.revision_digest();
        let mappings = package
            .objects
            .iter()
            .map(|b| map_object(b, &mut objects))
            .collect::<Result<Vec<_>, _>>()?;
        let proof_count = u32::try_from(package.attestations.len()).map_err(|_| Error::Input)?;
        // Record checking below validates exact proof sizes, strict order and every signature.
        let mut proofs = Vec::new();
        for proof in package.attestations {
            if proof.len() != shared::build_provenance::BUILD_PROVENANCE_BYTES {
                return Err(Error::Input);
            }
            proofs.extend_from_slice(proof);
        }
        let proof_mapping = map_object(&proofs, &mut objects)?;
        let mut record = vec![0; package_record::MAX_BYTES];
        let len = package_record::encode(
            &package_record::RecordInput {
                manifest: package.manifest,
                objects: &mappings,
                policy_component: &policy_bytes[..policy_len],
                attestation_count: proof_count,
                provenance: proof_mapping,
            },
            &mut record,
        )
        .map_err(|_| Error::Input)?;
        record.truncate(len);
        crate::package_record::check_native_candidate(
            &PackageRecord::parse(&record).map_err(|_| Error::Input)?,
            revision,
            package.objects,
            package.attestations,
            policy,
            &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
            |r, output| {
                let bytes = objects.get(&r.object_id)?;
                let start = usize::try_from(r.offset).ok()?;
                let end = start.checked_add(r.bytes)?;
                let source = bytes.get(start..end)?;
                output[..source.len()].copy_from_slice(source);
                Some((bytes.len() as u64, source.len()))
            },
        )
        .map_err(Error::Record)?;
        let id = insert(&mut objects, &record)?;
        revisions.push((revision, id));
        let key = shared::package_publication::revision_ref_key(revision);
        if refs.insert(key, id).is_some_and(|previous| previous != id) {
            return Err(Error::ConflictingRecord);
        }
    }
    let catalog_id = insert(&mut objects, catalog)?;
    if catalog_id != expected.object_id() {
        return Err(Error::Input);
    }
    let payloads: Vec<_> = objects.values().map(Vec::as_slice).collect();
    let references: Vec<_> = refs
        .into_iter()
        .map(|(key, object_id)| RawStoreSeedRef { key, object_id })
        .collect();
    // D125's C4 Package domain; this is an offline authoring selector, never a caller credential.
    let mut seeds = vec![(
        shared::system_boot::PACKAGE_RAW_STORE_DOMAIN,
        payloads.as_slice(),
        references.as_slice(),
    )];
    let source_objects;
    let source_refs;
    if let Some(source) = source {
        let mut source_payloads = BTreeMap::new();
        source_payloads.insert(source.selection().action().source_object_id, source.bytes());
        let mut references = vec![RawStoreSeedRef {
            key: source.selection().retention_ref_key(),
            object_id: source.selection().action().source_object_id,
        }];
        if let Some(blueprint) = initial_blueprint {
            check_initial_blueprint(blueprint, source, spec.store_id)?;
            // The assembler must retain Source before Record when it commits its first
            // Assembly. Preseeding Record would give it an older Ref sequence and make
            // the subsequent journal history fail its original custody check.
            for (kind, bytes) in [
                (
                    shared::native_assembly::RETENTION_CONFIGURATION,
                    blueprint.configuration,
                ),
                (
                    shared::native_assembly::RETENTION_SELECTION,
                    blueprint.selection,
                ),
            ] {
                let id = crate::raw_store_seed::object_id(bytes);
                if source_payloads.insert(id, bytes).is_some() {
                    return Err(Error::Input);
                }
                references.push(RawStoreSeedRef {
                    key: shared::native_assembly::retention_ref_key(kind, id),
                    object_id: id,
                });
            }
        }
        source_objects = source_payloads.into_values().collect::<Vec<_>>();
        references.sort_by_key(|reference| reference.key);
        source_refs = references;
        seeds.push((
            source.selection().domain(),
            source_objects.as_slice(),
            source_refs.as_slice(),
        ));
    }
    // Each workspace keeps the same immutable Source and retention Ref in its own original
    // assembler domain. These are offline seeds, never caller grants or cross-domain aliases.
    let support_objects: Vec<_> = sources.iter().skip(1).map(|source| vec![source.bytes()]).collect();
    let support_refs: Vec<_> = sources.iter().skip(1).map(|source| vec![RawStoreSeedRef {
        key: source.selection().retention_ref_key(), object_id: source.selection().action().source_object_id,
    }]).collect();
    for ((source, objects), references) in sources.iter().skip(1).zip(&support_objects).zip(&support_refs) {
        seeds.push((source.selection().domain(), objects.as_slice(), references.as_slice()));
    }
    let mut output = prepare_seeded_raw_store_image_domains(spec, &seeds).map_err(Error::Raw)?;
    if initial_blueprint.is_some() || publication_rows.is_some() {
        let verified = read_publications(output.file_mut(), spec, &revisions)?;
        if let (Some(blueprint), Some(source)) = (initial_blueprint, source) {
            check_blueprint_publications(blueprint.assembly, source.bytes(), &verified)?;
        }
        if let Some(rows) = publication_rows {
            *rows = verified;
        }
    }
    Ok(output)
}

fn check_initial_blueprint(
    seed: &InitialBlueprintSeed<'_>,
    source: &crate::boot_native_source::CheckedBootNativeSource,
    store_id: [u8; 32],
) -> Result<(), Error> {
    use shared::blueprint_selection::{ConfigurationRecord, SelectionRecord};
    use shared::native_assembly::NativeAssemblyRecord;
    let record = NativeAssemblyRecord::parse(seed.assembly).map_err(|_| Error::Input)?;
    let configuration = ConfigurationRecord::parse(seed.configuration).map_err(|_| Error::Input)?;
    let selection = SelectionRecord::parse(seed.selection).map_err(|_| Error::Input)?;
    let workspace = source.selection().workspace();
    if record.store_id() != store_id
        || record.workspace() != workspace
        || record.check_source(source.bytes()).is_err()
        || record
            .check_target_reference(configuration.loader())
            .is_err()
        || configuration.workspace_id() != workspace
        || selection.store_id != store_id
        || selection.workspace_id != workspace
        || selection.last_usable_object_id.is_some()
        || selection.next_configuration_object_id
            != crate::raw_store_seed::object_id(seed.configuration)
    {
        return Err(Error::Input);
    }
    Ok(())
}

fn check_blueprint_publications(
    assembly: &[u8],
    source: &[u8],
    actual: &[NodePublication],
) -> Result<(), Error> {
    let record =
        shared::native_assembly::NativeAssemblyRecord::parse(assembly).map_err(|_| Error::Input)?;
    let projection =
        package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(
            source,
        )
        .map_err(|_| Error::Input)?;
    let forest = projection.forest();
    if record.publication_count() != forest.node_count() {
        return Err(Error::Input);
    }
    for index in 0..record.publication_count() {
        let publication = record.publication(index).ok_or(Error::Input)?;
        if !actual.iter().any(|row| *row == publication)
            || !(0..forest.node_count()).any(|node| {
                forest
                    .node(node)
                    .is_some_and(|entry| entry.revision() == publication.revision)
            })
        {
            return Err(Error::Input);
        }
    }
    Ok(())
}

/// Read the exact committed Package Ref sequences from the staged, fully mounted store.
/// The producer uses these observations before deriving an Assembly ObjectId; no ordinal
/// or synthetic sequence can substitute for the original RawStore publication fact.
fn read_publications(
    image: &mut std::fs::File,
    spec: RawStoreImageBuildSpec<'_>,
    revisions: &[([u8; 32], [u8; 32])],
) -> Result<Vec<NodePublication>, Error> {
    use shared::raw_store::{
        RawStoreGeometry, RawStoreSegmentPageLedger, RAW_STORE_ARENA_OFFSET,
        RAW_STORE_SEGMENT_BYTES,
    };
    let geometry = RawStoreGeometry::from_blocks(spec.capacity_blocks, spec.logical_block_bytes)
        .map_err(crate::raw_store_image::RawStoreImageBuildError::InvalidFormat)
        .map_err(Error::Raw)?;
    let count = usize::try_from(
        (geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
            / RAW_STORE_SEGMENT_BYTES,
    )
    .map_err(|_| Error::Input)?;
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; count];
    let admitted = crate::raw_store_mount::mount(image, geometry, &mut ledger)
        .map_err(crate::raw_store_image::RawStoreImageBuildError::from)
        .map_err(Error::Raw)?;
    if admitted.anchor().store_id != spec.store_id {
        return Err(Error::Input);
    }
    let tree = admitted.current_ref_tree_closure().ok_or(Error::Input)?;
    let capacity = admitted.anchor().committed_capacity_bytes;
    let mut rows = Vec::with_capacity(revisions.len());
    for &(revision, winner_record_id) in revisions {
        let reference = crate::raw_store_mount::lookup_ref(
            image,
            capacity,
            tree,
            shared::system_boot::PACKAGE_RAW_STORE_DOMAIN.raw(),
            shared::package_publication::revision_ref_key(revision),
        )
        .map_err(crate::raw_store_image::RawStoreImageBuildError::from)
        .map_err(Error::Raw)?;
        if reference.object_id() != winner_record_id || reference.ref_sequence() == 0 {
            return Err(Error::Input);
        }
        rows.push(NodePublication {
            revision,
            winner_record_id,
            ref_sequence: reference.ref_sequence(),
        });
    }
    rows.sort_by_key(|row| row.revision);
    Ok(rows)
}

fn insert(objects: &mut BTreeMap<[u8; 32], Vec<u8>>, bytes: &[u8]) -> Result<[u8; 32], Error> {
    let id = crate::raw_store_seed::object_id(bytes);
    match objects.entry(id) {
        std::collections::btree_map::Entry::Vacant(entry) => {
            entry.insert(bytes.to_vec());
        }
        std::collections::btree_map::Entry::Occupied(entry) => {
            if entry.get().as_slice() != bytes {
                return Err(Error::ConflictingRecord);
            }
        }
    }
    Ok(id)
}

fn map_object(
    bytes: &[u8],
    objects: &mut BTreeMap<[u8; 32], Vec<u8>>,
) -> Result<RootDescriptor, Error> {
    let ids = bytes
        .chunks(mapping::FRAGMENT_BYTES as usize)
        .map(|b| insert(objects, b))
        .collect::<Result<Vec<_>, _>>()?;
    let mut next = [0; 32];
    for (i, chunk) in ids.chunks(mapping::IDS_PER_INDEX).enumerate().rev() {
        let first = (i as u64)
            .checked_mul(mapping::IDS_PER_INDEX as u64)
            .ok_or(Error::Input)?;
        let mut page = [0; mapping::INDEX_BYTES];
        mapping::encode_index_page(first, next, chunk, &mut page).map_err(Error::Mapping)?;
        next = insert(objects, &page)?;
    }
    RootDescriptor::new(bytes.len() as u64, object_hash(bytes), next).map_err(Error::Mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_mapping_spans_index_pages_and_preserves_empty_objects() {
        let mut objects = BTreeMap::new();
        let empty = map_object(&[], &mut objects).unwrap();
        assert!(objects.is_empty());
        let verifier = mapping::ObjectVerifier::new(&empty, 0, object_hash(&[])).unwrap();
        assert!(verifier.next_read().unwrap().is_none());
        verifier.finish().unwrap();
        let mut bytes = vec![0; mapping::FRAGMENT_BYTES as usize * mapping::IDS_PER_INDEX + 3];
        bytes[0] = 1;
        let last = bytes.len() - 1;
        bytes[last] = 2;
        let root = map_object(&bytes, &mut objects).unwrap();
        let mut verifier =
            mapping::ObjectVerifier::new(&root, bytes.len() as u64, object_hash(&bytes)).unwrap();
        while let Some(request) = verifier.next_read().unwrap() {
            let object = &objects[&request.object_id];
            let at = request.offset as usize;
            verifier
                .accept_read(object.len() as u64, &object[at..at + request.bytes])
                .unwrap();
        }
        verifier.finish().unwrap();
        assert_eq!(
            objects
                .values()
                .filter(|bytes| bytes.len() == mapping::INDEX_BYTES)
                .count(),
            2
        );
    }
}
