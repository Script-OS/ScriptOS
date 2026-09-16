extern crate std;

use super::*;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::bootstrap_preparation::{self as preparation, HEADER_BYTES, MAX_BYTES};
use std::cell::Cell;
use std::vec;
use std::vec::Vec;

const STORE: [u8; 32] = [0x55; 32];
const ANCHOR: u64 = 2000;
const HEAD_SEQUENCE: u64 = 1000;

fn golden_catalog() -> Vec<u8> {
    let mut bytes = Vec::from(*b"SOSBCAT1");
    bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
    bytes.extend_from_slice(&42u32.to_le_bytes());
    bytes.extend_from_slice(&146u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
    bytes.extend_from_slice(b"run");
    bytes.extend_from_slice(&[0; 61]);
    bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
    bytes.extend_from_slice(&[7; 32]);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

fn encoded_record(store: [u8; 32]) -> (CatalogBinding, Vec<u8>) {
    let catalog = golden_catalog();
    let parsed = Catalog::parse(&catalog).unwrap();
    let binding = CatalogBinding::for_catalog(store, &parsed).unwrap();
    let mut output = vec![0; HEADER_BYTES + catalog.len()];
    let n = preparation::encode(binding, &catalog, &mut output).unwrap();
    output.truncate(n);
    (binding, output)
}

fn recover_from<'a>(
    expected_store: [u8; 32],
    store_id: [u8; 32],
    head: Result<Option<([u8; 32], u64)>, &'static str>,
    destination: &'a mut [u8],
    objects: &[([u8; 32], Vec<u8>)],
    reads: &Cell<usize>,
) -> Result<Option<RecoveredPreparation<'a>>, Error<&'static str>> {
    recover(
        expected_store,
        store_id,
        ANCHOR,
        head,
        destination,
        |id, output| {
            reads.set(reads.get() + 1);
            let bytes = &objects
                .iter()
                .find(|object| object.0 == id)
                .ok_or("missing object")?
                .1;
            if output.len() < bytes.len() {
                return Ok((bytes.len() as u64, 0));
            }
            output[..bytes.len()].copy_from_slice(bytes);
            Ok((bytes.len() as u64, bytes.len()))
        },
    )
}

#[test]
fn empty_head_is_not_an_empty_library_and_does_not_read_objects() {
    let reads = Cell::new(0);
    let mut dest = [0xa5; 8];
    let recovered = recover_from(STORE, STORE, Ok(None), &mut dest, &[], &reads).unwrap();
    assert!(recovered.is_none());
    assert_eq!(reads.get(), 0);
    assert!(dest.iter().all(|&b| b == 0xa5));
}

#[test]
fn isolated_object_is_not_a_preparation_fact() {
    let (_, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let reads = Cell::new(0);
    let mut dest = vec![0xa5; record.len()];
    let recovered =
        recover_from(STORE, STORE, Ok(None), &mut dest, &[(id, record)], &reads).unwrap();
    assert!(recovered.is_none());
    assert_eq!(reads.get(), 0);
}

#[test]
fn present_head_recovers_the_named_record() {
    let (binding, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let reads = Cell::new(0);
    let mut dest = vec![0xa5; record.len() + 8];
    let recovered = recover_from(
        STORE,
        STORE,
        Ok(Some((id, HEAD_SEQUENCE))),
        &mut dest,
        &[(id, record.clone())],
        &reads,
    )
    .unwrap()
    .unwrap();
    assert_eq!(reads.get(), 1);
    assert_eq!(recovered.object_id, id);
    assert_eq!(recovered.ref_sequence, HEAD_SEQUENCE);
    assert_eq!(recovered.record.binding(), binding);
    assert_eq!(recovered.record.as_bytes(), record);
    assert!(dest[record.len()..].iter().all(|&b| b == 0xa5));
}

#[test]
fn expired_catalog_is_still_recovered_for_the_caller_to_replace() {
    let (old, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let current = CatalogBinding::new(STORE, [0x22; 32], old.byte_length(), [0x33; 32]).unwrap();
    assert_ne!(old, current);
    let reads = Cell::new(0);
    let mut dest = vec![0; record.len()];
    let recovered = recover_from(
        STORE,
        STORE,
        Ok(Some((id, HEAD_SEQUENCE))),
        &mut dest,
        &[(id, record)],
        &reads,
    )
    .unwrap()
    .unwrap();
    assert_eq!(recovered.record.binding(), old);
    assert_ne!(recovered.record.binding(), current);
}

#[test]
fn source_failure_is_not_absence() {
    let mut dest = vec![0xa5; HEADER_BYTES];
    let reads = Cell::new(0);
    let result = recover(STORE, STORE, ANCHOR, Err("head"), &mut dest, |_, _| {
        reads.set(reads.get() + 1);
        Err("object")
    });
    assert!(matches!(result, Err(Error::Source("head"))));
    assert_eq!(reads.get(), 0);
    assert!(dest.iter().all(|&b| b == 0xa5));

    let result = recover(
        STORE,
        STORE,
        ANCHOR,
        Ok(Some(([0x11; 32], HEAD_SEQUENCE))),
        &mut dest,
        |_, _| Err("object"),
    );
    assert!(matches!(result, Err(Error::Source("object"))));
}

#[test]
fn missing_object_is_not_an_empty_domain() {
    let reads = Cell::new(0);
    let mut dest = vec![0xa5; HEADER_BYTES];
    let result = recover_from(
        STORE,
        STORE,
        Ok(Some(([0x11; 32], HEAD_SEQUENCE))),
        &mut dest,
        &[],
        &reads,
    );
    assert!(matches!(result, Err(Error::Source("missing object"))));
    assert_eq!(reads.get(), 1);
}

#[test]
fn damaged_record_is_not_an_empty_domain() {
    let (_, mut record) = encoded_record(STORE);
    record[0] = b'X';
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hasher.update(&record);
    let id = *hasher.finalize().as_bytes();
    let reads = Cell::new(0);
    let mut dest = vec![0; record.len()];
    let result = recover_from(
        STORE,
        STORE,
        Ok(Some((id, HEAD_SEQUENCE))),
        &mut dest,
        &[(id, record)],
        &reads,
    );
    assert!(matches!(result, Err(Error::Record(_))));
}

#[test]
fn object_identity_and_store_must_match_the_authenticated_session() {
    let (_, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let reads = Cell::new(0);
    let mut dest = vec![0; record.len()];
    let result = recover_from(
        STORE,
        STORE,
        Ok(Some(([0x11; 32], HEAD_SEQUENCE))),
        &mut dest,
        &[(id, record.clone())],
        &reads,
    );
    assert!(matches!(result, Err(Error::Source("missing object"))));

    let reads = Cell::new(0);
    let result = recover_from(
        STORE,
        STORE,
        Ok(Some(([0x11; 32], HEAD_SEQUENCE))),
        &mut dest,
        &[([0x11; 32], record)],
        &reads,
    );
    assert!(matches!(result, Err(Error::Identity)));

    let other = [0x66; 32];
    let (_, foreign) = encoded_record(other);
    let foreign_id = PreparationRecord::parse(&foreign).unwrap().raw_object_id();
    let reads = Cell::new(0);
    let mut dest = vec![0; foreign.len()];
    let result = recover_from(
        STORE,
        STORE,
        Ok(Some((foreign_id, HEAD_SEQUENCE))),
        &mut dest,
        &[(foreign_id, foreign)],
        &reads,
    );
    assert!(matches!(result, Err(Error::Identity)));
}

#[test]
fn wrong_store_or_ref_stops_before_any_object_read() {
    let (_, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let reads = Cell::new(0);
    let mut dest = vec![0xa5; record.len()];
    assert!(matches!(
        recover_from(
            [0x66; 32],
            STORE,
            Ok(Some((id, HEAD_SEQUENCE))),
            &mut dest,
            &[(id, record.clone())],
            &reads,
        ),
        Err(Error::Input)
    ));
    assert_eq!(reads.get(), 0);
    assert!(matches!(
        recover_from(
            STORE,
            STORE,
            Ok(Some(([0; 32], HEAD_SEQUENCE))),
            &mut dest,
            &[(id, record.clone())],
            &reads,
        ),
        Err(Error::Input)
    ));
    assert!(matches!(
        recover_from(
            STORE,
            STORE,
            Ok(Some((id, 0))),
            &mut dest,
            &[(id, record.clone())],
            &reads,
        ),
        Err(Error::Input)
    ));
    assert!(matches!(
        recover_from(
            STORE,
            STORE,
            Ok(Some((id, u64::MAX))),
            &mut dest,
            &[(id, record.clone())],
            &reads,
        ),
        Err(Error::Input)
    ));
    assert!(matches!(
        recover_from(
            STORE,
            STORE,
            Ok(Some((id, ANCHOR + 1))),
            &mut dest,
            &[(id, record)],
            &reads,
        ),
        Err(Error::Input)
    ));
    assert_eq!(reads.get(), 0);
}

#[test]
fn incomplete_copy_is_object_length() {
    let (_, record) = encoded_record(STORE);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut dest = vec![0xa5; record.len()];
    let result = recover(
        STORE,
        STORE,
        ANCHOR,
        Ok(Some((id, HEAD_SEQUENCE))),
        &mut dest,
        |_, output| {
            output[..HEADER_BYTES].copy_from_slice(&record[..HEADER_BYTES]);
            Ok::<_, &'static str>((record.len() as u64, HEADER_BYTES))
        },
    );
    assert!(matches!(result, Err(Error::ObjectLength)));
}

const _: () = assert!(MAX_BYTES == 154_660);
