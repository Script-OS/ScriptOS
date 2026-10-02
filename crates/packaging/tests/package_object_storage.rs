use shared::package_manifest::{ObjectKind, PackageManifest};
use shared::package_object_storage::{
    encode_index_page, Error, IndexPage, ObjectVerifier, RootDescriptor, FRAGMENT_BYTES,
    IDS_PER_INDEX, INDEX_BYTES, MAX_READ_BYTES, ROOT_BYTES,
};

const RAW_DOMAIN: &[u8] = b"ScriptOS RawStore Object v1\0";
const PACKAGE_DOMAIN: &[u8] = b"ScriptOS Package Object v1\0";

const FULL: [(&[u8], &[u8]); 3] = [
    (
        include_bytes!("fixtures/native-content/consumer.elf"),
        include_bytes!("fixtures/native-content/consumer.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider1.elf"),
        include_bytes!("fixtures/native-content/provider1.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider2.elf"),
        include_bytes!("fixtures/native-content/provider2.manifest"),
    ),
];
const STRIPPED: [(&[u8], &[u8]); 3] = [
    (
        include_bytes!("fixtures/native-content/consumer-no-sections.elf"),
        include_bytes!("fixtures/native-content/consumer-no-sections.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider1-no-sections.elf"),
        include_bytes!("fixtures/native-content/provider1-no-sections.manifest"),
    ),
    (
        include_bytes!("fixtures/native-content/provider2-no-sections.elf"),
        include_bytes!("fixtures/native-content/provider2-no-sections.manifest"),
    ),
];

fn digest(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(bytes);
    *h.finalize().as_bytes()
}

fn package_hash(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(PACKAGE_DOMAIN);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    digest(RAW_DOMAIN, bytes)
}

fn declared_native<'a>(raw: &'a [u8], manifest: &'a [u8]) -> (&'a [u8], u64, [u8; 32]) {
    let parsed = PackageManifest::parse(manifest).unwrap();
    let index = (0..parsed.counts()[0])
        .find(|&i| parsed.object(i).unwrap().kind == ObjectKind::NativeElf)
        .unwrap();
    let object = parsed.object(index).unwrap();
    assert_eq!(object.byte_length, raw.len() as u64);
    assert_eq!(object.hash, package_hash(raw));
    (raw, object.byte_length, object.hash)
}

fn verify_with_pages(
    root: RootDescriptor,
    expected: (u64, [u8; 32]),
    pages: &[[u8; INDEX_BYTES]],
    fragments: &[(Vec<u8>, [u8; 32])],
) {
    let mut objects = std::collections::BTreeMap::<[u8; 32], Vec<u8>>::new();
    for page in pages {
        objects.insert(raw_id(page), page.to_vec());
    }
    for (bytes, id) in fragments {
        objects.insert(*id, bytes.clone());
    }
    let mut verifier = ObjectVerifier::new(&root, expected.0, expected.1).unwrap();
    let page_ids = pages
        .iter()
        .map(|page| raw_id(page))
        .collect::<std::collections::BTreeSet<_>>();
    let mut expected_payload_offset = 0;
    while let Some(request) = verifier.next_read().unwrap() {
        if page_ids.contains(&request.object_id) {
            assert_eq!(verifier.next_payload_offset().unwrap(), None);
        } else {
            assert_eq!(
                verifier.next_payload_offset().unwrap(),
                Some(expected_payload_offset)
            );
            expected_payload_offset += request.bytes as u64;
        }
        let bytes = objects.get(&request.object_id).unwrap();
        let start = usize::try_from(request.offset).unwrap();
        let count = request.bytes;
        assert!(start.checked_add(count).unwrap() <= bytes.len());
        assert_eq!(request.object_bytes as usize, bytes.len());
        verifier
            .accept_read(request.object_bytes, &bytes[start..start + count])
            .unwrap();
    }
    assert_eq!(expected_payload_offset, expected.0);
    assert_eq!(verifier.next_payload_offset().unwrap(), None);
    verifier.finish().unwrap();
}

#[test]
fn real_native_objects_roundtrip_full_and_stripped() {
    for (raw, manifest) in FULL.into_iter().chain(STRIPPED) {
        let (raw, declared_length, declared_hash) = declared_native(raw, manifest);
        let fragment_id = raw_id(raw);
        let mut index = [0u8; INDEX_BYTES];
        encode_index_page(0, [0; 32], &[fragment_id], &mut index).unwrap();
        let root = RootDescriptor::new(declared_length, declared_hash, raw_id(&index)).unwrap();
        let mut root_bytes = [0u8; ROOT_BYTES];
        root.encode(&mut root_bytes);
        let parsed = RootDescriptor::parse(&root_bytes).unwrap();
        assert_eq!(parsed, root);
        verify_with_pages(
            parsed,
            (declared_length, declared_hash),
            &[index],
            &[(raw.to_vec(), fragment_id)],
        );
        let forged = RootDescriptor::new(declared_length, [7; 32], raw_id(&index)).unwrap();
        assert!(ObjectVerifier::new(&forged, declared_length, declared_hash).is_err());
    }
}

#[test]
fn root_and_index_golden_reject_noncanonical_bytes() {
    let id = [0x11; 32];
    let root = RootDescriptor::new(7, [0x22; 32], id).unwrap();
    let mut bytes = [0u8; ROOT_BYTES];
    root.encode(&mut bytes);
    let mut expected = [0u8; ROOT_BYTES];
    expected[..8].copy_from_slice(b"SOSPOBJ1");
    expected[8..10].copy_from_slice(&1u16.to_le_bytes());
    expected[10..12].copy_from_slice(&(ROOT_BYTES as u16).to_le_bytes());
    expected[16..24].copy_from_slice(&7u64.to_le_bytes());
    expected[24..56].copy_from_slice(&[0x22; 32]);
    expected[56..88].copy_from_slice(&id);
    assert_eq!(bytes, expected);
    for length in 0..ROOT_BYTES {
        assert!(RootDescriptor::parse(&bytes[..length]).is_err());
    }
    let mut trailing = bytes.to_vec();
    trailing.push(0);
    assert!(RootDescriptor::parse(&trailing).is_err());
    for offset in [0usize, 8, 12, 88] {
        let mut bad = bytes;
        bad[offset] ^= 1;
        assert!(RootDescriptor::parse(&bad).is_err());
    }

    let mut page = [0u8; INDEX_BYTES];
    encode_index_page(0, [0; 32], &[id], &mut page).unwrap();
    let mut expected_page = [0u8; INDEX_BYTES];
    expected_page[..8].copy_from_slice(b"SOSPIDX1");
    expected_page[8..10].copy_from_slice(&1u16.to_le_bytes());
    expected_page[10..12].copy_from_slice(&64u16.to_le_bytes());
    expected_page[12..16].copy_from_slice(&1u32.to_le_bytes());
    expected_page[16..24].copy_from_slice(&0u64.to_le_bytes());
    expected_page[64..96].copy_from_slice(&id);
    assert_eq!(page, expected_page);
    assert_eq!(IndexPage::parse(&page).unwrap().fragment(0), Some(id));
    for length in 0..INDEX_BYTES {
        assert!(IndexPage::parse(&page[..length]).is_err());
    }
    let mut trailing = page.to_vec();
    trailing.push(0);
    assert!(IndexPage::parse(&trailing).is_err());
    for offset in [0usize, 8, 10, 56] {
        let mut bad = page;
        bad[offset] ^= 1;
        assert!(IndexPage::parse(&bad).is_err());
    }
}

#[test]
fn large_object_crosses_index_pages_without_large_full_buffer() {
    let full = vec![0x5a; FRAGMENT_BYTES as usize];
    let tail = vec![0xa5; 7];
    let first_id = raw_id(&full);
    let tail_id = raw_id(&tail);
    let mut first_page = [0u8; INDEX_BYTES];
    encode_index_page(
        0,
        raw_id(&[0u8; INDEX_BYTES]),
        &[first_id; IDS_PER_INDEX],
        &mut first_page,
    )
    .unwrap();
    let mut second_page = [0u8; INDEX_BYTES];
    encode_index_page(IDS_PER_INDEX as u64, [0; 32], &[tail_id], &mut second_page).unwrap();
    first_page[24..56].copy_from_slice(&raw_id(&second_page));
    let first_page_id = raw_id(&first_page);
    let byte_length = FRAGMENT_BYTES * IDS_PER_INDEX as u64 + 7;
    let mut hash = blake3::Hasher::new();
    hash.update(PACKAGE_DOMAIN);
    hash.update(&byte_length.to_le_bytes());
    for _ in 0..IDS_PER_INDEX {
        hash.update(&full);
    }
    hash.update(&tail);
    let root =
        RootDescriptor::new(byte_length, *hash.finalize().as_bytes(), first_page_id).unwrap();
    verify_with_pages(
        root,
        (byte_length, *hash.finalize().as_bytes()),
        &[first_page, second_page],
        &[(full, first_id), (tail, tail_id)],
    );
}

#[test]
fn verifier_rejects_short_wrong_and_incomplete_reads() {
    let payload = b"payload";
    let id = raw_id(payload);
    let mut page = [0u8; INDEX_BYTES];
    encode_index_page(0, [0; 32], &[id], &mut page).unwrap();
    let root =
        RootDescriptor::new(payload.len() as u64, package_hash(payload), raw_id(&page)).unwrap();

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    assert_eq!(verifier.next_payload_offset().unwrap(), None);
    let request = verifier.next_read().unwrap().unwrap();
    assert!(verifier
        .accept_read(
            request.object_bytes,
            &page[..request.object_bytes as usize - 1]
        )
        .is_err());
    assert!(verifier.finish().is_err());

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    let request = verifier.next_read().unwrap().unwrap();
    assert!(verifier
        .accept_read(request.object_bytes + 1, &page)
        .is_err());
    assert!(ObjectVerifier::new(&root, payload.len() as u64 + 1, package_hash(payload)).is_err());
    assert!(ObjectVerifier::new(&root, payload.len() as u64, [0; 32]).is_err());

    assert!(
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload))
            .unwrap()
            .finish()
            .is_err()
    );
    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    verifier.accept_read(INDEX_BYTES as u64, &page).unwrap();
    assert_eq!(verifier.next_payload_offset().unwrap(), Some(0));
    assert!(verifier.finish().is_err());

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    let mut corrupt_page = page;
    corrupt_page[64] ^= 1;
    assert!(IndexPage::parse(&corrupt_page).is_ok());
    assert!(verifier
        .accept_read(INDEX_BYTES as u64, &corrupt_page)
        .is_err());
    assert_eq!(verifier.next_payload_offset(), Err(Error::Failed));

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    verifier.accept_read(INDEX_BYTES as u64, &page).unwrap();
    assert!(verifier
        .accept_read(payload.len() as u64 + 1, payload)
        .is_err());

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    verifier.accept_read(INDEX_BYTES as u64, &page).unwrap();
    assert!(verifier
        .accept_read(payload.len() as u64, b"payloae")
        .is_err());
    assert!(verifier.accept_read(payload.len() as u64, payload).is_err());
    assert!(verifier.finish().is_err());

    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    verifier.accept_read(INDEX_BYTES as u64, &page).unwrap();
    verifier.accept_read(payload.len() as u64, payload).unwrap();
    assert!(verifier.next_read().unwrap().is_none());
    assert_eq!(verifier.next_payload_offset().unwrap(), None);
    assert!(verifier.accept_read(0, &[]).is_err());
    assert!(verifier.finish().is_err());
}

#[test]
fn empty_and_fragment_boundary_lengths_are_verified() {
    let empty_hash = package_hash(&[]);
    let empty = RootDescriptor::new(0, empty_hash, [0; 32]).unwrap();
    let empty_verifier = ObjectVerifier::new(&empty, 0, empty_hash).unwrap();
    assert!(empty_verifier.next_read().unwrap().is_none());
    assert_eq!(empty_verifier.next_payload_offset().unwrap(), None);
    empty_verifier.finish().unwrap();
    let forged = RootDescriptor::new(0, [1; 32], [0; 32]).unwrap();
    assert!(ObjectVerifier::new(&forged, 0, [1; 32])
        .unwrap()
        .finish()
        .is_err());

    for length in [
        FRAGMENT_BYTES as usize - 1,
        FRAGMENT_BYTES as usize,
        FRAGMENT_BYTES as usize + 1,
    ] {
        let bytes = vec![0x7b; length];
        let mut page = [0u8; INDEX_BYTES];
        let fragments = if length <= FRAGMENT_BYTES as usize {
            vec![raw_id(&bytes)]
        } else {
            vec![
                raw_id(&bytes[..FRAGMENT_BYTES as usize]),
                raw_id(&bytes[FRAGMENT_BYTES as usize..]),
            ]
        };
        encode_index_page(0, [0; 32], &fragments, &mut page).unwrap();
        let root = RootDescriptor::new(length as u64, package_hash(&bytes), raw_id(&page)).unwrap();
        let mut verifier = ObjectVerifier::new(&root, length as u64, package_hash(&bytes)).unwrap();
        let mut objects = std::collections::BTreeMap::new();
        objects.insert(raw_id(&page), page.to_vec());
        if length <= FRAGMENT_BYTES as usize {
            objects.insert(fragments[0], bytes.clone());
        } else {
            objects.insert(fragments[0], bytes[..FRAGMENT_BYTES as usize].to_vec());
            objects.insert(fragments[1], bytes[FRAGMENT_BYTES as usize..].to_vec());
        }
        while let Some(request) = verifier.next_read().unwrap() {
            let object = objects.get(&request.object_id).unwrap();
            let start = request.offset as usize;
            verifier
                .accept_read(request.object_bytes, &object[start..start + request.bytes])
                .unwrap();
        }
        verifier.finish().unwrap();
    }
}

#[test]
fn u64_max_length_has_bounded_first_read_and_corrupt_mapping_fails() {
    let id = [0x33; 32];
    let root = RootDescriptor::new(u64::MAX, [0x44; 32], id).unwrap();
    let verifier = ObjectVerifier::new(&root, u64::MAX, [0x44; 32]).unwrap();
    let request = verifier.next_read().unwrap().unwrap();
    assert!(request.bytes <= MAX_READ_BYTES);

    let payload = b"payload";
    let good_id = raw_id(payload);
    let mut page = [0u8; INDEX_BYTES];
    encode_index_page(0, [0; 32], &[good_id], &mut page).unwrap();
    let root =
        RootDescriptor::new(payload.len() as u64, package_hash(payload), raw_id(&page)).unwrap();
    let mut verifier =
        ObjectVerifier::new(&root, payload.len() as u64, package_hash(payload)).unwrap();
    let request = verifier.next_read().unwrap().unwrap();
    verifier.accept_read(request.object_bytes, &page).unwrap();
    let request = verifier.next_read().unwrap().unwrap();
    assert!(verifier
        .accept_read(request.object_bytes, b"payloae")
        .is_err());
}

#[test]
fn authentic_fragments_in_wrong_order_fail_the_original_object_hash() {
    let a = vec![0x11; FRAGMENT_BYTES as usize];
    let b = vec![0x22; FRAGMENT_BYTES as usize];
    let mut hasher = blake3::Hasher::new();
    hasher.update(PACKAGE_DOMAIN);
    hasher.update(&(2 * FRAGMENT_BYTES).to_le_bytes());
    hasher.update(&a);
    hasher.update(&b);
    let expected = *hasher.finalize().as_bytes();
    let mut page = [0; INDEX_BYTES];
    encode_index_page(0, [0; 32], &[raw_id(&b), raw_id(&a)], &mut page).unwrap();
    let root = RootDescriptor::new(2 * FRAGMENT_BYTES, expected, raw_id(&page)).unwrap();
    let mut verifier = ObjectVerifier::new(&root, 2 * FRAGMENT_BYTES, expected).unwrap();
    verifier.accept_read(INDEX_BYTES as u64, &page).unwrap();
    while let Some(request) = verifier.next_read().unwrap() {
        let object = if request.object_id == raw_id(&a) {
            &a
        } else {
            &b
        };
        let start = request.offset as usize;
        verifier
            .accept_read(object.len() as u64, &object[start..start + request.bytes])
            .unwrap();
    }
    // Every raw fragment and the index page passed their individual hashes.
    assert!(verifier.finish().is_err());
}
