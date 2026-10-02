//! Test-only rendering of original raw COW plans into block Write/Flush events.
//! Rendering does not perform I/O. The proposal owner is dropped; each snapshot is subsequently
//! mounted from its actual bytes, never promoted in memory before the simulated Flush completes.

extern crate std;
use std::boxed::Box;
use std::vec;
use std::vec::Vec;

use super::raw_store_mount::{mount, read_page};
use shared::raw_store::{
    RawStoreAdmittedGeneration, RawStoreAllocationAuthoringPage, RawStoreDomainId,
    RawStoreDurableGenerationPlan, RawStoreFormatError, RawStoreMutationAdmission,
    RawStoreMutationTerminal, RawStoreObjectAuthoringPage, RawStoreObjectLookupVerifier,
    RawStoreObjectPutClaimMatch, RawStoreObjectPutIntent, RawStoreObjectPutObjectMatch,
    RawStoreReceiptAuthoringPage, RawStoreRefAuthoringPage, RawStoreRefCasIntent,
    RawStoreRefCasMatch, RawStoreRefLookupVerifier, RawStoreWalkedObjectEntry,
    RawStoreWalkedRefEntry, RAW_STORE_ARENA_OFFSET, RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES,
    RAW_STORE_OBJECT_ID_DIGEST_DOMAIN, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES, RAW_STORE_PAGE_BYTES,
    RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES, RAW_STORE_REF_COW_MAX_AUTHORED_PAGES,
    RAW_STORE_SEGMENT_BYTES, RAW_STORE_TREE_PATH_MAX_PAGES,
};

#[derive(Clone)]
pub enum Event {
    Write(u64, Box<[u8; RAW_STORE_PAGE_BYTES]>),
    Flush,
}

fn ledger_len(image: &[u8]) -> usize {
    assert!(image.len() >= RAW_STORE_ARENA_OFFSET as usize);
    let capacity = image.len() as u64;
    assert_eq!(capacity % RAW_STORE_SEGMENT_BYTES, 0);
    ((capacity - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize
}

fn render_events<P: RawStoreDurableGenerationPlan>(plan: &P) -> Vec<Event> {
    let mut events = Vec::new();
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    for ordinal in 0..plan.write_set_page_count() {
        let authored = plan.render_write_set_page(ordinal, &mut page).unwrap();
        events.push(Event::Write(authored.offset(), Box::new(page)));
    }
    plan.render_transaction_page(&mut page).unwrap();
    events.push(Event::Write(plan.transaction_offset(), Box::new(page)));
    events.push(Event::Flush);
    plan.render_inactive_anchor_page(&mut page).unwrap();
    events.push(Event::Write(plan.inactive_anchor_offset(), Box::new(page)));
    events.push(Event::Flush);
    events
}

pub fn lookup_ref(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    tree_domain: u64,
    key: [u8; 32],
) -> Option<RawStoreWalkedRefEntry> {
    let tree = mounted.current_ref_tree_closure()?;
    let mut verifier = match RawStoreRefLookupVerifier::new(
        tree,
        tree_domain,
        key,
        mounted.anchor().committed_capacity_bytes,
    ) {
        Ok(verifier) => verifier,
        Err(shared::raw_store::RawStoreFormatError::TreeLookupNotFound) => return None,
        Err(error) => panic!("Ref lookup admission failed: {error:?}"),
    };
    loop {
        let request = verifier
            .next_request()
            .unwrap()
            .unwrap_or_else(|| panic!("Ref lookup ended without an entry"));
        let page = read_page(image, request.offset()).unwrap();
        match verifier.consume(&page) {
            Ok(Some(entry)) => return Some(entry),
            Ok(None) => {}
            Err(shared::raw_store::RawStoreFormatError::TreeLookupNotFound) => return None,
            Err(error) => panic!("lookup descent failed: {error:?}"),
        }
    }
}

pub fn lookup_object(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    id: [u8; 32],
) -> Option<RawStoreWalkedObjectEntry> {
    let tree = mounted.current_object_tree_closure()?;
    let mut verifier = match RawStoreObjectLookupVerifier::new(
        tree,
        id,
        mounted.anchor().committed_capacity_bytes,
    ) {
        Ok(verifier) => verifier,
        Err(shared::raw_store::RawStoreFormatError::TreeLookupNotFound) => return None,
        Err(error) => panic!("Object lookup admission failed: {error:?}"),
    };
    loop {
        let request = verifier
            .next_request()
            .unwrap()
            .unwrap_or_else(|| panic!("Object lookup ended without an entry"));
        let page = read_page(image, request.offset()).unwrap();
        match verifier.consume(&page) {
            Ok(Some(entry)) => return Some(entry),
            Ok(None) => {}
            Err(shared::raw_store::RawStoreFormatError::TreeLookupNotFound) => return None,
            Err(error) => panic!("lookup descent failed: {error:?}"),
        }
    }
}

pub fn boot(image: &[u8]) -> Vec<Event> {
    let mut ledger = vec![shared::raw_store::RawStoreSegmentPageLedger::EMPTY; ledger_len(image)];
    let ledger_count = ledger.len();
    let mounted = mount(image, &mut ledger).unwrap();
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; ledger_count];
    let plan = mounted.plan_boot_session(&mut allocation).unwrap();
    let events = render_events(&plan);
    drop(plan);
    events
}

pub fn put(image: &[u8], domain: RawStoreDomainId, bytes: &[u8]) -> Vec<Event> {
    try_put(image, domain, bytes).unwrap_or_else(|error| panic!("raw ObjectPut failed: {error:?}"))
}

/// Fallible counterpart used by capacity-boundary tests. The existing `put` keeps its historical
/// panic-on-invalid-fixture behavior, while allocator exhaustion can be observed directly.
pub fn try_put(
    image: &[u8],
    domain: RawStoreDomainId,
    bytes: &[u8],
) -> Result<Vec<Event>, RawStoreFormatError> {
    assert!((bytes.len() as u64) <= RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
    let page_count = if bytes.is_empty() {
        1
    } else {
        bytes.len().div_ceil(RAW_STORE_PAGE_BYTES)
    };
    assert!(page_count <= 64);
    let mut payload_pages = vec![[0u8; RAW_STORE_PAGE_BYTES]; page_count];
    for (page, chunk) in payload_pages
        .iter_mut()
        .zip(bytes.chunks(RAW_STORE_PAGE_BYTES))
    {
        page[..chunk.len()].copy_from_slice(chunk);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hasher.update(bytes);
    let object_id = *hasher.finalize().as_bytes();

    let mut ledger = vec![shared::raw_store::RawStoreSegmentPageLedger::EMPTY; ledger_len(image)];
    let ledger_count = ledger.len();
    let mounted = mount(image, &mut ledger).unwrap();
    let operation_id = mounted.anchor().anchor_generation.checked_add(1).unwrap();
    let intent = RawStoreObjectPutIntent::new(
        mounted.anchor().store_id,
        domain,
        operation_id,
        object_id,
        bytes.len() as u64,
    )
    .unwrap();

    let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut receipt_admission = mounted
        .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
        .unwrap();
    while let Some(request) = receipt_admission.next_request().unwrap() {
        let page = read_page(image, request.offset()).unwrap();
        receipt_admission.consume(&page).unwrap();
    }
    let receipt_path = match receipt_admission.finish().unwrap() {
        RawStoreMutationAdmission::Fresh(path) => path,
        other => panic!("expected fresh ObjectPut admission, got {other:?}"),
    };
    let receipt_shape = receipt_path
        .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
        .unwrap();
    let mut receipt_scratch =
        [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
    let receipt = mounted.layout_receipt_cow(receipt_shape, &mut receipt_scratch)?;

    let mut object_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut object_match = mounted
        .begin_object_put_object_match(intent, &mut object_path_scratch)
        .unwrap();
    while let Some(request) = object_match.next_request().unwrap() {
        let page = read_page(image, request.offset()).unwrap();
        object_match.consume(&page).unwrap();
    }
    let object_path = match object_match.finish().unwrap() {
        RawStoreObjectPutObjectMatch::Insert(path) => path,
        RawStoreObjectPutObjectMatch::Existing(_) => panic!("ObjectPut object already exists"),
    };
    let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut claim_match = mounted
        .begin_object_put_claim_match(intent, &mut claim_path_scratch)
        .unwrap();
    while let Some(request) = claim_match.next_request().unwrap() {
        let page = read_page(image, request.offset()).unwrap();
        claim_match.consume(&page).unwrap();
    }
    let claim_path = match claim_match.finish().unwrap() {
        RawStoreObjectPutClaimMatch::Insert(path) => path,
        RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => panic!("ObjectPut claim already exists"),
    };
    let authorized = intent
        .verify_staged_payload(&payload_pages)
        .unwrap()
        .authorize_new(object_path, claim_path)
        .unwrap();
    let mut object_scratch =
        [RawStoreObjectAuthoringPage::EMPTY; RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES];
    let record_layout = mounted
        .layout_object_put_new_record(&receipt, authorized)?
        .plan_object_cow_shape()?;
    let object_layout =
        mounted.layout_object_put_new_object_cow(&receipt, record_layout, &mut object_scratch)?;
    let shape = object_layout.plan_ref_cow_shape()?;
    let mut ref_scratch = [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
    let reference = mounted.layout_object_put_new_ref_cow(&receipt, shape, &mut ref_scratch)?;
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; ledger_count];
    let plan = match mounted.plan_object_put_new(receipt, reference, &mut allocation) {
        Ok(plan) => plan,
        Err(failure) => return Err(failure.error()),
    };
    let events = render_events(&plan);
    drop(plan);
    Ok(events)
}

pub fn cas(
    image: &[u8],
    domain: RawStoreDomainId,
    ref_key: [u8; 32],
    expected: Option<([u8; 32], u64)>,
    desired: [u8; 32],
) -> Vec<Event> {
    assert_ne!(desired, [0; 32]);
    let mut ledger = vec![shared::raw_store::RawStoreSegmentPageLedger::EMPTY; ledger_len(image)];
    let ledger_count = ledger.len();
    let mounted = mount(image, &mut ledger).unwrap();
    let operation_id = mounted.anchor().anchor_generation.checked_add(1).unwrap();
    let (expected_object_id, expected_sequence) = expected.unwrap_or(([0; 32], 0));
    let intent = RawStoreRefCasIntent::new(
        mounted.anchor().store_id,
        domain,
        operation_id,
        ref_key,
        expected_object_id,
        expected_sequence,
        desired,
    )
    .unwrap();

    let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut receipt_admission = mounted
        .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
        .unwrap();
    while let Some(request) = receipt_admission.next_request().unwrap() {
        let page = read_page(image, request.offset()).unwrap();
        receipt_admission.consume(&page).unwrap();
    }
    let receipt_path = match receipt_admission.finish().unwrap() {
        RawStoreMutationAdmission::Fresh(path) => path,
        other => panic!("expected fresh RefCAS admission, got {other:?}"),
    };
    let mut ref_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut verifier = mounted
        .begin_ref_cas_match(intent, &mut ref_path_scratch)
        .unwrap();
    let path = loop {
        let request = verifier.next_request().unwrap();
        let Some(request) = request else {
            break verifier.finish().unwrap();
        };
        let page = read_page(image, request.offset()).unwrap();
        verifier.consume(&page).unwrap();
    };
    let path = match path {
        RawStoreRefCasMatch::Conflict => {
            let receipt_shape = receipt_path
                .plan_terminal(RawStoreMutationTerminal::Conflict)
                .unwrap();
            let mut receipt_scratch =
                [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
            let receipt = mounted
                .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
                .unwrap();
            let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; ledger_count];
            let plan = mounted
                .plan_terminal_failure(receipt, &mut allocation)
                .unwrap();
            let events = render_events(&plan);
            drop(plan);
            return events;
        }
        RawStoreRefCasMatch::Ready(path) => path,
        RawStoreRefCasMatch::NotFound => panic!("RefCAS reference not found"),
    };
    let desired_claim = lookup_ref(image, &mounted, domain.claim_tree_domain_raw(), desired);
    let desired_object = lookup_object(image, &mounted, desired);
    let authorized = path
        .authorize_desired(desired_claim, desired_object)
        .unwrap();
    let ref_shape = authorized.plan_shape().unwrap();

    let receipt_shape = receipt_path
        .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
        .unwrap();
    let mut receipt_scratch =
        [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
    let receipt = mounted
        .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
        .unwrap();
    let mut ref_scratch = [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
    let reference = mounted
        .layout_ref_cow_after_receipt(&receipt, ref_shape, None, &mut ref_scratch)
        .unwrap();
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; ledger_count];
    let plan = mounted
        .plan_ref_mutation(receipt, reference, &mut allocation)
        .unwrap();
    let events = render_events(&plan);
    drop(plan);
    events
}
