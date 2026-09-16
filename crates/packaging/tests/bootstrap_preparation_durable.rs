//! Durable assembler domain-4 Head and ObjectPut recovery through the original raw COW plans.
use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};
use scriptos_system_services::assembler_preparation;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::bootstrap_preparation::{
    self as preparation, PreparationRecord, HEADER_BYTES, MAX_BYTES,
};
use shared::raw_store::*;

#[path = "support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "support/raw_store_observe.rs"]
mod raw_store_observe;
#[path = "support/raw_store_write.rs"]
mod raw_store_write;
use raw_store_mount::mount;
use raw_store_observe::{complete, snapshot};
use raw_store_write::{boot, cas, lookup_object, lookup_ref, put};

const STORE: [u8; 32] = [0x64; 32];
const CAPACITY: u64 = RAW_STORE_MINIMUM_CAPACITY_BYTES;
const SEGMENTS: usize = ((CAPACITY - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;

fn domain() -> RawStoreDomainId {
    shared::system_boot::ASSEMBLER_RAW_STORE_DOMAIN
}

fn formatter(case: &str) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!(
        "scriptos-bootstrap-preparation-{case}-{}-{}.raw",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    build_raw_store_image(RawStoreImageBuildSpec {
        output_path: &path,
        capacity_blocks: CAPACITY / 512,
        logical_block_bytes: 512,
        store_id: STORE,
    })
    .unwrap();
    let image = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    image
}

fn catalog(seed: u8) -> Vec<u8> {
    let mut bytes = Vec::from(*b"SOSBCAT1");
    bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
    bytes.extend_from_slice(&42u32.to_le_bytes());
    bytes.extend_from_slice(&146u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
    bytes.extend_from_slice(b"run");
    bytes.extend_from_slice(&[0; 61]);
    bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
    bytes.extend_from_slice(&[seed; 32]);
    bytes.extend_from_slice(&[0; 4]);
    assert_eq!(Catalog::parse(&bytes).unwrap().action_count(), 1);
    bytes
}

fn record(seed: u8) -> Vec<u8> {
    let bytes = catalog(seed);
    let parsed = Catalog::parse(&bytes).unwrap();
    let binding = CatalogBinding::for_catalog(STORE, &parsed).unwrap();
    let mut output = vec![0; HEADER_BYTES + bytes.len()];
    let length = preparation::encode(binding, &bytes, &mut output).unwrap();
    output.truncate(length);
    output
}

fn recovered(image: &[u8]) -> Result<Option<([u8; 32], u64)>, &'static str> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).map_err(|_| "mount")?;
    let head = lookup_ref(image, &mounted, domain().raw(), preparation::head_key())
        .map(|reference| (reference.object_id(), reference.ref_sequence()));
    let mut destination = vec![0; MAX_BYTES];
    let result = assembler_preparation::recover(
        STORE,
        mounted.anchor().store_id,
        mounted.anchor().anchor_generation,
        Ok::<_, &'static str>(head),
        &mut destination,
        |id, output| {
            let bytes = raw_store_observe::claimed_bytes(image, &mounted, domain(), id);
            if bytes.len() > output.len() {
                return Err("object length");
            }
            output[..bytes.len()].copy_from_slice(&bytes);
            Ok((bytes.len() as u64, bytes.len()))
        },
    )
    .map_err(|_| "recover")?;
    Ok(result.map(|value| (value.object_id, value.ref_sequence)))
}

fn ledger_head(image: &[u8]) -> Option<([u8; 32], u64)> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    lookup_ref(image, &mounted, domain().raw(), preparation::head_key())
        .map(|reference| (reference.object_id(), reference.ref_sequence()))
}

fn claimed(image: &[u8], id: [u8; 32]) -> Vec<u8> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    raw_store_observe::claimed_bytes(image, &mounted, domain(), id)
}

#[test]
fn empty_head_and_orphan_object_are_not_preparations() {
    let mut image = formatter("empty");
    image = complete(&image, &boot(&image));
    assert_eq!(recovered(&image).unwrap(), None);

    let orphan = record(1);
    let id = PreparationRecord::parse(&orphan).unwrap().raw_object_id();
    image = complete(&image, &put(&image, domain(), &orphan));
    assert!(lookup_object(
        &image,
        &mount(
            &image,
            &mut vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS]
        )
        .unwrap(),
        id
    )
    .is_some());
    assert_eq!(ledger_head(&image), None);
    assert_eq!(recovered(&image).unwrap(), None);
}

#[test]
fn old_or_new_complete_record_survives_every_put_and_cas_cut() {
    let mut base = formatter("cuts");
    base = complete(&base, &boot(&base));
    let old = record(1);
    let old_id = PreparationRecord::parse(&old).unwrap().raw_object_id();
    base = complete(&base, &put(&base, domain(), &old));
    base = complete(
        &base,
        &cas(&base, domain(), preparation::head_key(), None, old_id),
    );
    let old_head = ledger_head(&base).unwrap();

    let new = record(2);
    let new_id = PreparationRecord::parse(&new).unwrap().raw_object_id();
    let put_events = put(&base, domain(), &new);
    let after_put = complete(&base, &put_events);
    assert_eq!(recovered(&after_put).unwrap(), Some(old_head));
    let cas_events = cas(
        &after_put,
        domain(),
        preparation::head_key(),
        Some(old_head),
        new_id,
    );
    let final_image = complete(&after_put, &cas_events);
    let new_head = ledger_head(&final_image).unwrap();
    assert!(new_head.1 > old_head.1);
    let mut events = put_events;
    events.extend(cas_events);
    let mut observed_old = 0;
    let mut observed_new = 0;
    for cut in 0..=events.len() {
        for persist_pending in [false, true] {
            let image = snapshot(&base, &events, cut, persist_pending);
            // Complete the original RecoveredOpen transaction before the next service recovery.
            let reopened = complete(&image, &boot(&image));
            let head = recovered(&reopened).unwrap_or_else(|error| {
                panic!("recover failed: {error}, cut={cut}, pending={persist_pending}")
            });
            if head == Some(old_head) {
                observed_old += 1;
            } else {
                assert_eq!(head, Some(new_head), "cut={cut}, pending={persist_pending}");
                observed_new += 1;
            }
        }
    }
    assert!(observed_old > 0 && observed_new > 0);
    println!("domain 4: {} Write/Flush events, {} crash observations (old={observed_old}, new={observed_new})", events.len(), observed_old + observed_new);
    assert_eq!(recovered(&final_image).unwrap(), Some(new_head));
    assert_eq!(new_head.0, new_id);
    assert_eq!(claimed(&final_image, new_head.0), new);
}

#[test]
fn a_claimed_but_invalid_preparation_record_is_not_an_empty_domain() {
    let mut image = formatter("corrupt");
    image = complete(&image, &boot(&image));
    let mut bytes = record(1);
    bytes[88] ^= 1; // Catalog commitment no longer matches the complete payload.
    assert!(PreparationRecord::parse(&bytes).is_err());
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(&bytes);
    let id = *hash.finalize().as_bytes();
    image = complete(&image, &put(&image, domain(), &bytes));
    image = complete(
        &image,
        &cas(&image, domain(), preparation::head_key(), None, id),
    );
    assert_eq!(claimed(&image, id), bytes);
    assert_eq!(recovered(&image), Err("recover"));
}
