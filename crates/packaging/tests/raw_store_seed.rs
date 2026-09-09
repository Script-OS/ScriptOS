use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use packaging::raw_store_image::{
    build_seeded_raw_store_image, RawStoreImageBuildError, RawStoreImageBuildSpec, RawStoreSeedRef,
};
use packaging::raw_store_mount::{mount, read_page};
use shared::raw_store::*;

const STORE: [u8; 32] = [0x5a; 32];

fn domain() -> RawStoreDomainId {
    RawStoreDomainId::new(7).unwrap()
}

fn object_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

fn temp_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "scriptos-{label}-{}-{}.raw",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn geometry_spec(path: &Path, logical_block_bytes: u32) -> RawStoreImageBuildSpec<'_> {
    RawStoreImageBuildSpec {
        output_path: path,
        capacity_blocks: RAW_STORE_MINIMUM_CAPACITY_BYTES / u64::from(logical_block_bytes),
        logical_block_bytes,
        store_id: STORE,
    }
}

fn canonical_objects() -> Vec<Vec<u8>> {
    let mut objects = vec![Vec::new(), (0..9000).map(|i| (i % 251) as u8).collect()];
    objects.sort_by_key(|bytes| object_id(bytes));
    objects
}

fn refs(objects: &[Vec<u8>]) -> Vec<RawStoreSeedRef> {
    let mut refs = vec![
        RawStoreSeedRef {
            key: [0x11; 32],
            object_id: object_id(&objects[0]),
        },
        RawStoreSeedRef {
            key: [0x22; 32],
            object_id: object_id(&objects[1]),
        },
    ];
    refs.sort_by_key(|reference| reference.key);
    refs
}

fn assert_admitted(path: &Path, logical_block_bytes: u32, objects: &[Vec<u8>]) {
    let geometry = RawStoreGeometry::from_blocks(
        RAW_STORE_MINIMUM_CAPACITY_BYTES / u64::from(logical_block_bytes),
        logical_block_bytes,
    )
    .unwrap();
    let image = fs::read(path).unwrap();
    assert_eq!(image.len() as u64, geometry.live_capacity_bytes());
    let segment_count = ((geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
        / RAW_STORE_SEGMENT_BYTES) as usize;
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; segment_count];
    let mut reader = Cursor::new(image);
    let mounted = mount(&mut reader, geometry, &mut ledger).unwrap();
    assert_eq!(mounted.anchor().session_state, RawStoreSessionState::Open);
    assert_eq!(
        mounted.ref_relation_closure().object_claim_count(),
        objects.len() as u64
    );
    assert_eq!(
        mounted.ref_relation_closure().business_ref_count(),
        objects.len() as u64
    );

    let object_tree = mounted.current_object_tree_closure().unwrap();
    for bytes in objects {
        let id = object_id(bytes);
        let mut lookup = RawStoreObjectLookupVerifier::new(
            object_tree,
            id,
            mounted.anchor().committed_capacity_bytes,
        )
        .unwrap();
        let mut entry = None;
        while let Some(request) = lookup.next_request().unwrap() {
            let page = read_page(&mut reader, request.offset()).unwrap();
            if let Some(found) = lookup.consume(&page).unwrap() {
                entry = Some(found);
            }
        }
        let entry = entry.unwrap();
        let header_page = read_page(&mut reader, entry.header_offset()).unwrap();
        let header = RawStoreObjectHeaderView::parse(
            &header_page,
            mounted.anchor().committed_capacity_bytes,
        )
        .unwrap();
        let mut verifier = RawStoreObjectRecordVerifier::new(header);
        let mut actual = Vec::new();
        while let Some(request) = verifier.next_request() {
            let page = read_page(&mut reader, request.offset()).unwrap();
            let used = std::cmp::min(
                bytes.len().saturating_sub(actual.len()),
                RAW_STORE_PAGE_BYTES,
            );
            actual.extend_from_slice(&page[..used]);
            verifier.consume(request.offset(), &page).unwrap();
        }
        verifier.finish().unwrap();
        assert_eq!(actual, *bytes);
    }

    let ref_tree = mounted.current_ref_tree_closure().unwrap();
    for reference in refs(objects) {
        let mut lookup = RawStoreRefLookupVerifier::new(
            ref_tree,
            domain().raw(),
            reference.key,
            mounted.anchor().committed_capacity_bytes,
        )
        .unwrap();
        let mut found = None;
        while let Some(request) = lookup.next_request().unwrap() {
            let page = read_page(&mut reader, request.offset()).unwrap();
            if let Some(entry) = lookup.consume(&page).unwrap() {
                found = Some(entry);
            }
        }
        assert_eq!(found.unwrap().object_id(), reference.object_id);
    }

    drop(mounted);
    let mut reader = Cursor::new(fs::read(path).unwrap());
    let recovered = mount(&mut reader, geometry, &mut ledger).unwrap();
    assert_eq!(recovered.anchor().session_state, RawStoreSessionState::Open);
}

#[test]
fn seeded_images_remount_and_verify_objects_refs_and_open_session() {
    let objects = canonical_objects();
    let references = refs(&objects);
    for logical_block_bytes in [512, 4096] {
        let path = temp_path("raw-store-seed");
        build_seeded_raw_store_image(
            geometry_spec(&path, logical_block_bytes),
            domain(),
            &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
            &references,
        )
        .unwrap();
        assert_admitted(&path, logical_block_bytes, &objects);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn seed_validation_and_publication_are_atomic() {
    let objects = canonical_objects();
    let object_slices: Vec<_> = objects.iter().map(Vec::as_slice).collect();
    let references = refs(&objects);
    let path = temp_path("raw-store-seed-invalid");

    let mut duplicate_objects = object_slices.clone();
    duplicate_objects[1] = duplicate_objects[0];
    assert!(matches!(
        build_seeded_raw_store_image(
            geometry_spec(&path, 512),
            domain(),
            &duplicate_objects,
            &references
        ),
        Err(RawStoreImageBuildError::InvalidSeed)
    ));
    assert!(!path.exists());

    let mut duplicate_refs = references.clone();
    duplicate_refs[1].key = duplicate_refs[0].key;
    assert!(build_seeded_raw_store_image(
        geometry_spec(&path, 512),
        domain(),
        &object_slices,
        &duplicate_refs
    )
    .is_err());
    assert!(!path.exists());

    let mut reversed_refs = references.clone();
    reversed_refs.reverse();
    assert!(build_seeded_raw_store_image(
        geometry_spec(&path, 512),
        domain(),
        &object_slices,
        &reversed_refs
    )
    .is_err());
    assert!(!path.exists());

    let mut missing = references.clone();
    missing[0].object_id = [0x99; 32];
    assert!(build_seeded_raw_store_image(
        geometry_spec(&path, 512),
        domain(),
        &object_slices,
        &missing
    )
    .is_err());
    assert!(!path.exists());

    let mut oversized = vec![0u8; RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize + 1];
    oversized[0] = 1;
    assert!(
        build_seeded_raw_store_image(geometry_spec(&path, 512), domain(), &[&oversized], &[])
            .is_err()
    );
    assert!(!path.exists());

    let existing = temp_path("raw-store-seed-existing");
    fs::write(&existing, b"sentinel").unwrap();
    let before = fs::read(&existing).unwrap();
    assert!(matches!(
        build_seeded_raw_store_image(
            geometry_spec(&existing, 512),
            domain(),
            &object_slices,
            &references
        ),
        Err(RawStoreImageBuildError::OutputAlreadyExists)
    ));
    assert_eq!(fs::read(&existing).unwrap(), before);
    fs::remove_file(existing).unwrap();

    let mut many = Vec::new();
    for index in 0..60u8 {
        many.push(vec![index; RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize]);
    }
    many.sort_by_key(|bytes| object_id(bytes));
    let many_slices: Vec<_> = many.iter().map(Vec::as_slice).collect();
    let result =
        build_seeded_raw_store_image(geometry_spec(&path, 512), domain(), &many_slices, &[]);
    assert!(
        matches!(
            result,
            Err(RawStoreImageBuildError::InvalidFormat(
                RawStoreFormatError::InvalidAllocationCursor
            ))
        ),
        "{result:?}"
    );
    assert!(!path.exists());
}
