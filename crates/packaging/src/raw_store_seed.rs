//! Offline fresh-image authoring through original raw COW plans. No runtime Block authority.
//! Each successful write is remounted from the file; no in-memory closure is promoted.

use crate::raw_store_image::{RawStoreImageBuildError as Error, RawStoreSeedRef};
use crate::raw_store_mount::{mount, read_page};
use shared::raw_store::*;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

pub(crate) fn object_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

pub(crate) fn populate_domains(
    file: &mut File,
    geometry: RawStoreGeometry,
    store: [u8; 32],
    seeds: &[(RawStoreDomainId, &[&[u8]], &[RawStoreSeedRef])],
) -> Result<(), Error> {
    let count = usize::try_from(
        (geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
            / RAW_STORE_SEGMENT_BYTES,
    )
    .map_err(|_| Error::AddressOverflow)?;
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; count];
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; count];
    let admitted = mount(file, geometry, &mut ledger)?;
    if admitted.anchor().store_id != store || admitted.anchor().anchor_generation != 1 {
        return Err(Error::InvalidSeed);
    }
    let plan = admitted.plan_boot_session(&mut allocation)?;
    write_plan(file, &plan)?;
    drop(plan);
    for &(domain, objects, references) in seeds {
        for bytes in objects {
            put_new(file, geometry, &mut ledger, domain, bytes)?;
        }
        for reference in references {
            insert_ref(file, geometry, &mut ledger, domain, *reference)?;
        }
    }
    let admitted = mount(file, geometry, &mut ledger)?;
    if admitted.anchor().store_id != store {
        return Err(Error::InvalidStoreId);
    }
    // The on-disk session remains Open. Only a real Close transaction may declare it Closed.
    // Runtime will therefore execute the original RecoverOpen path on first attachment.
    Ok(())
}

fn write_plan(file: &mut File, plan: &impl RawStoreDurableGenerationPlan) -> Result<(), Error> {
    let mut page = [0; RAW_STORE_PAGE_BYTES];
    for i in 0..plan.write_set_page_count() {
        let authored = plan.render_write_set_page(i, &mut page)?;
        write_at(file, authored.offset(), &page)?;
    }
    plan.render_transaction_page(&mut page)?;
    write_at(file, plan.transaction_offset(), &page)?;
    file.sync_all()?;
    plan.render_inactive_anchor_page(&mut page)?;
    write_at(file, plan.inactive_anchor_offset(), &page)?;
    file.sync_all()?;
    Ok(())
}
fn write_at(file: &mut File, at: u64, bytes: &[u8]) -> Result<(), Error> {
    let end = at
        .checked_add(bytes.len() as u64)
        .ok_or(Error::AddressOverflow)?;
    if end > file.metadata()?.len() {
        return Err(Error::InvalidSeed);
    }
    file.seek(SeekFrom::Start(at))?;
    file.write_all(bytes)?;
    Ok(())
}

fn put_new(
    file: &mut File,
    geometry: RawStoreGeometry,
    ledger: &mut [RawStoreSegmentPageLedger],
    domain: RawStoreDomainId,
    bytes: &[u8],
) -> Result<(), Error> {
    let count = ledger.len();
    let mut payload =
        vec![[0; RAW_STORE_PAGE_BYTES]; bytes.len().div_ceil(RAW_STORE_PAGE_BYTES).max(1)];
    for (page, chunk) in payload.iter_mut().zip(bytes.chunks(RAW_STORE_PAGE_BYTES)) {
        page[..chunk.len()].copy_from_slice(chunk);
    }
    let admitted = mount(file, geometry, ledger)?;
    let operation = admitted
        .anchor()
        .anchor_generation
        .checked_add(1)
        .ok_or(Error::AddressOverflow)?;
    let intent = RawStoreObjectPutIntent::new(
        admitted.anchor().store_id,
        domain,
        operation,
        object_id(bytes),
        bytes.len() as u64,
    )
    .ok_or(Error::InvalidSeed)?;
    let mut receipt_path_pages = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut admission =
        admitted.begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_pages)?;
    while let Some(request) = admission.next_request()? {
        admission.consume(&read_page(file, request.offset())?)?;
    }
    let receipt_path = match admission.finish()? {
        RawStoreMutationAdmission::Fresh(path) => path,
        _ => return Err(Error::InvalidSeed),
    };
    let shape = receipt_path.plan_terminal(RawStoreMutationTerminal::ObjectPutNew)?;
    let mut receipt_pages =
        [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
    let receipt = admitted.layout_receipt_cow(shape, &mut receipt_pages)?;
    let mut object_path_pages = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut matcher = admitted.begin_object_put_object_match(intent, &mut object_path_pages)?;
    while let Some(request) = matcher.next_request()? {
        matcher.consume(&read_page(file, request.offset())?)?;
    }
    let object_path = match matcher.finish()? {
        RawStoreObjectPutObjectMatch::Insert(path) => path,
        _ => return Err(Error::InvalidSeed),
    };
    let mut claim_path_pages = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut matcher = admitted.begin_object_put_claim_match(intent, &mut claim_path_pages)?;
    while let Some(request) = matcher.next_request()? {
        matcher.consume(&read_page(file, request.offset())?)?;
    }
    let claim_path = match matcher.finish()? {
        RawStoreObjectPutClaimMatch::Insert(path) => path,
        _ => return Err(Error::InvalidSeed),
    };
    let authorized = intent
        .verify_staged_payload(&payload)?
        .authorize_new(object_path, claim_path)?;
    let mut object_pages =
        [RawStoreObjectAuthoringPage::EMPTY; RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES];
    let record = admitted
        .layout_object_put_new_record(&receipt, authorized)?
        .plan_object_cow_shape()?;
    let object = admitted.layout_object_put_new_object_cow(&receipt, record, &mut object_pages)?;
    let shape = object.plan_ref_cow_shape()?;
    let mut ref_pages = [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
    let refs = admitted.layout_object_put_new_ref_cow(&receipt, shape, &mut ref_pages)?;
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; count];
    let plan = admitted
        .plan_object_put_new(receipt, refs, &mut allocation)
        .map_err(|failure| Error::InvalidFormat(failure.error()))?;
    write_plan(file, &plan)
}

fn insert_ref(
    file: &mut File,
    geometry: RawStoreGeometry,
    ledger: &mut [RawStoreSegmentPageLedger],
    domain: RawStoreDomainId,
    reference: RawStoreSeedRef,
) -> Result<(), Error> {
    let count = ledger.len();
    let admitted = mount(file, geometry, ledger)?;
    let operation = admitted
        .anchor()
        .anchor_generation
        .checked_add(1)
        .ok_or(Error::AddressOverflow)?;
    let intent = RawStoreRefCasIntent::new(
        admitted.anchor().store_id,
        domain,
        operation,
        reference.key,
        [0; 32],
        0,
        reference.object_id,
    )
    .ok_or(Error::InvalidSeed)?;
    let mut receipt_path_pages = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut admission =
        admitted.begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_pages)?;
    while let Some(request) = admission.next_request()? {
        admission.consume(&read_page(file, request.offset())?)?;
    }
    let receipt_path = match admission.finish()? {
        RawStoreMutationAdmission::Fresh(path) => path,
        _ => return Err(Error::InvalidSeed),
    };
    let mut ref_path_pages = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut matcher = admitted.begin_ref_cas_match(intent, &mut ref_path_pages)?;
    while let Some(request) = matcher.next_request()? {
        matcher.consume(&read_page(file, request.offset())?)?;
    }
    let path = match matcher.finish()? {
        RawStoreRefCasMatch::Ready(path) => path,
        _ => return Err(Error::InvalidSeed),
    };
    let capacity = admitted.anchor().committed_capacity_bytes;
    let mut claim = RawStoreRefLookupVerifier::new(
        admitted
            .current_ref_tree_closure()
            .ok_or(Error::InvalidSeed)?,
        domain.claim_tree_domain_raw(),
        reference.object_id,
        capacity,
    )?;
    let mut desired_claim = None;
    while let Some(request) = claim.next_request()? {
        if let Some(found) = claim.consume(&read_page(file, request.offset())?)? {
            desired_claim = Some(found);
        }
    }
    let mut object = RawStoreObjectLookupVerifier::new(
        admitted
            .current_object_tree_closure()
            .ok_or(Error::InvalidSeed)?,
        reference.object_id,
        capacity,
    )?;
    let mut desired_object = None;
    while let Some(request) = object.next_request()? {
        if let Some(found) = object.consume(&read_page(file, request.offset())?)? {
            desired_object = Some(found);
        }
    }
    let refs = path
        .authorize_desired(desired_claim, desired_object)?
        .plan_shape()?;
    let shape = receipt_path.plan_terminal(RawStoreMutationTerminal::RefCompareExchange)?;
    let mut receipt_pages =
        [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
    let receipt = admitted.layout_receipt_cow(shape, &mut receipt_pages)?;
    let mut ref_pages = [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
    let refs = admitted.layout_ref_cow_after_receipt(&receipt, refs, None, &mut ref_pages)?;
    let mut allocation = vec![RawStoreAllocationAuthoringPage::EMPTY; count];
    let plan = admitted
        .plan_ref_mutation(receipt, refs, &mut allocation)
        .map_err(|failure| Error::InvalidFormat(failure.error()))?;
    write_plan(file, &plan)
}
