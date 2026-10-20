//! Host-side full mount replay over a byte-addressed raw store.
//! No private closure fields or fixture authority are minted.

use std::io::{self, Read, Seek, SeekFrom};

use shared::raw_store::{
    bind_selected_raw_store_transaction, select_newest_anchor, RawStoreAdmittedGeneration,
    RawStoreAllocationClosureVerifier, RawStoreDomainId, RawStoreFormatError, RawStoreGeometry,
    RawStoreObjectHeaderView, RawStoreObjectLookupVerifier, RawStoreObjectMergeVerifier,
    RawStoreObjectRecordVerifier, RawStorePhysicalWriteSetVerifier, RawStoreRefLookupVerifier,
    RawStoreReservedPrefixVerifier, RawStoreSegmentPageLedger, RawStoreSelectedTransaction,
    RawStoreTreeClosure, RawStoreTreeClosureVerifier, RawStoreTreeKind, RawStoreWalkedObjectEntry,
    RawStoreWalkedRefEntry, RAW_STORE_ANCHOR_A_OFFSET, RAW_STORE_ANCHOR_B_OFFSET,
    RAW_STORE_ARENA_OFFSET, RAW_STORE_PAGE_BYTES, RAW_STORE_RESERVED_PREFIX_OFFSET,
    RAW_STORE_SEGMENT_BYTES,
};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Format(RawStoreFormatError),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<RawStoreFormatError> for Error {
    fn from(error: RawStoreFormatError) -> Self {
        Self::Format(error)
    }
}

pub fn read_page<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
) -> Result<[u8; RAW_STORE_PAGE_BYTES], Error> {
    reader.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    reader.read_exact(&mut page).map_err(Error::Io)?;
    Ok(page)
}
pub fn mount<'ledger, R: Read + Seek>(
    reader: &mut R,
    geometry: RawStoreGeometry,
    ledger: &'ledger mut [RawStoreSegmentPageLedger],
) -> Result<RawStoreAdmittedGeneration<'ledger>, Error> {
    let actual_len = reader.seek(SeekFrom::End(0)).map_err(Error::Io)?;
    reader.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
    if actual_len != geometry.live_capacity_bytes() {
        return Err(Error::Format(RawStoreFormatError::InvalidCommittedCapacity));
    }

    let anchor_a = read_page(reader, RAW_STORE_ANCHOR_A_OFFSET)?;
    let anchor_b = read_page(reader, RAW_STORE_ANCHOR_B_OFFSET)?;
    let selection = select_newest_anchor(&anchor_a, &anchor_b, geometry)
        .map_err(|_| RawStoreFormatError::InvalidAnchorBinding)?;

    verify_reserved_prefix(reader)?;
    let segment_count = selection
        .anchor()
        .committed_capacity_bytes
        .checked_sub(RAW_STORE_ARENA_OFFSET)
        .and_then(|bytes| bytes.checked_div(RAW_STORE_SEGMENT_BYTES))
        .and_then(|count| usize::try_from(count).ok())
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    if ledger.len() != segment_count {
        return Err(Error::Format(
            RawStoreFormatError::AllocationScratchMismatch,
        ));
    }

    let physical = verify_allocation(reader, selection, ledger)?;
    if selection.anchor().last_transaction_offset == 0 {
        return Ok(physical.finish_formatter()?);
    }

    let selected_anchor_page = if selection.active_index() == 0 {
        &anchor_a[..]
    } else {
        &anchor_b[..]
    };
    let transaction_page = read_page(reader, selection.anchor().last_transaction_offset)?;
    let selected =
        bind_selected_raw_store_transaction(selection, selected_anchor_page, &transaction_page)?;
    let mut physical = physical;
    physical.observe_selected_transaction(selected)?;

    let base_allocation = selected
        .transaction()
        .base_root(RawStoreTreeKind::Allocation);
    let current_allocation = selected
        .transaction()
        .proposed_root(RawStoreTreeKind::Allocation);
    let mut walker = RawStoreTreeClosureVerifier::new();
    if !base_allocation.is_empty() && base_allocation != current_allocation {
        walk_tree(
            reader,
            &mut walker,
            RawStoreTreeKind::Allocation,
            base_allocation,
            selection.anchor().committed_capacity_bytes,
            &mut physical,
        )?;
    }

    let current_object_tree = verify_object_closure(reader, selected, &mut physical)?;
    verify_ref_relations(reader, selected, current_object_tree, &mut physical)?;
    verify_receipt_relation(reader, selected, &mut physical)?;

    let write_set = {
        let mut verifier = RawStorePhysicalWriteSetVerifier::new(&physical, selected)?;
        while let Some(request) = verifier.next_request()? {
            let page = read_page(reader, request.offset())?;
            verifier.consume(request, &page)?;
        }
        verifier.finish()?
    };
    Ok(physical.finish_generation(selected, write_set)?)
}

fn verify_reserved_prefix<R: Read + Seek>(reader: &mut R) -> Result<(), Error> {
    let mut verifier = RawStoreReservedPrefixVerifier::new();
    let mut offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
    while offset < RAW_STORE_ARENA_OFFSET {
        let page = read_page(reader, offset)?;
        verifier.observe(offset, &page)?;
        offset = offset
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::ReservedPrefixRange)?;
    }
    Ok(verifier.finish()?)
}

fn verify_allocation<'ledger, R: Read + Seek>(
    reader: &mut R,
    selection: shared::raw_store::RawStoreAnchorSelection,
    ledger: &'ledger mut [RawStoreSegmentPageLedger],
) -> Result<shared::raw_store::RawStorePhysicalPageLedger<'ledger>, Error> {
    let mut allocation = RawStoreAllocationClosureVerifier::new(selection, ledger)?;
    let mut walker = RawStoreTreeClosureVerifier::new();
    let anchor = selection.anchor();
    walker.begin(
        RawStoreTreeKind::Allocation,
        anchor.allocation_root_offset,
        anchor.allocation_root_digest,
        anchor.committed_capacity_bytes,
    )?;
    while let Some(request) = walker.next_request()? {
        let page = read_page(reader, request.offset())?;
        let walked = walker.consume(&page)?;
        allocation.observe_tree_page(walked)?;
        while let Some(header) = allocation.next_header_request() {
            let page = read_page(reader, header.offset())?;
            allocation.consume_header(&page)?;
        }
    }
    let tree = walker.finish()?;
    let (_, physical) = allocation.finish(tree)?;
    Ok(physical)
}

fn walk_tree<R: Read + Seek>(
    reader: &mut R,
    walker: &mut RawStoreTreeClosureVerifier,
    kind: RawStoreTreeKind,
    root: shared::raw_store::RawStoreRootPair,
    committed_capacity_bytes: u64,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
) -> Result<RawStoreTreeClosure, Error> {
    walker.begin(kind, root.offset(), root.digest(), committed_capacity_bytes)?;
    while let Some(request) = walker.next_request()? {
        let page = read_page(reader, request.offset())?;
        let walked = walker.consume(&page)?;
        physical.observe_tree_page(walked)?;
    }
    let tree = walker.finish()?;
    physical.close_tree(tree)?;
    Ok(tree)
}

enum ObjectTreeAdvance {
    Leaf(usize),
    Closed(RawStoreTreeClosure),
}

fn advance_object_tree<R: Read + Seek>(
    reader: &mut R,
    walker: &mut RawStoreTreeClosureVerifier,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
    merge: &mut RawStoreObjectMergeVerifier,
    current: bool,
) -> Result<ObjectTreeAdvance, Error> {
    while let Some(request) = walker.next_request()? {
        let page = read_page(reader, request.offset())?;
        let walked = walker.consume(&page)?;
        physical.observe_tree_page(walked)?;
        if walked.view().level() == 0 {
            let entries = walked.view().entry_count() as usize;
            if current {
                merge.observe_current_leaf(walked)?;
            } else {
                merge.observe_base_leaf(walked)?;
            }
            return Ok(ObjectTreeAdvance::Leaf(entries));
        }
    }
    let tree = walker.finish()?;
    physical.close_tree(tree)?;
    if current {
        merge.close_current(tree)?;
    } else {
        merge.close_base(tree)?;
    }
    Ok(ObjectTreeAdvance::Closed(tree))
}

fn consume_merged_object_record<R: Read + Seek>(
    reader: &mut R,
    committed_capacity_bytes: u64,
    merged: shared::raw_store::RawStoreMergedObjectEntry,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
) -> Result<(), Error> {
    let entry = merged.entry();
    let header_page = read_page(reader, entry.header_offset())?;
    let header = RawStoreObjectHeaderView::parse(&header_page, committed_capacity_bytes)?;
    let mut verifier = RawStoreObjectRecordVerifier::new(header);
    while let Some(request) = verifier.next_request() {
        let page = read_page(reader, request.offset())?;
        verifier.consume(request.offset(), &page)?;
    }
    verifier.finish()?;
    physical.observe_current_object_record(entry, header)?;
    Ok(physical.observe_object_merge_record(merged, header)?)
}

fn verify_object_closure<R: Read + Seek>(
    reader: &mut R,
    selected: RawStoreSelectedTransaction<'_>,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
) -> Result<Option<RawStoreTreeClosure>, Error> {
    let capacity = selected.anchor().committed_capacity_bytes;
    let current_root = selected
        .transaction()
        .proposed_root(RawStoreTreeKind::Object);
    let base_root = selected.transaction().base_root(RawStoreTreeKind::Object);
    let same_root = !current_root.is_empty() && current_root == base_root;
    let mut current_walker = RawStoreTreeClosureVerifier::new();
    let mut base_walker = RawStoreTreeClosureVerifier::new();
    if !current_root.is_empty() {
        current_walker.begin(
            RawStoreTreeKind::Object,
            current_root.offset(),
            current_root.digest(),
            capacity,
        )?;
    }
    if !base_root.is_empty() && !same_root {
        base_walker.begin(
            RawStoreTreeKind::Object,
            base_root.offset(),
            base_root.digest(),
            capacity,
        )?;
    }

    let mut merge = RawStoreObjectMergeVerifier::new(selected);
    let mut current_closed = current_root.is_empty();
    let mut base_closed = base_root.is_empty();
    let mut current_remaining = 0usize;
    let mut current_closure = None;
    while !current_closed {
        if current_remaining == 0 {
            match advance_object_tree(reader, &mut current_walker, physical, &mut merge, true)? {
                ObjectTreeAdvance::Leaf(entries) => current_remaining = entries,
                ObjectTreeAdvance::Closed(tree) => {
                    current_closure = Some(tree);
                    current_closed = true;
                    if same_root {
                        base_closed = true;
                    }
                    continue;
                }
            }
        }
        loop {
            while let Some(record) = merge.next_record()? {
                consume_merged_object_record(reader, capacity, record, physical)?;
                current_remaining = current_remaining
                    .checked_sub(1)
                    .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
            }
            if current_remaining == 0 {
                break;
            }
            if base_closed || same_root {
                return Err(Error::Format(
                    RawStoreFormatError::IncompletePhysicalPageClaims,
                ));
            }
            match advance_object_tree(reader, &mut base_walker, physical, &mut merge, false)? {
                ObjectTreeAdvance::Leaf(_) => {}
                ObjectTreeAdvance::Closed(_) => base_closed = true,
            }
        }
    }

    if !current_root.is_empty() {
        physical.close_current_object_records()?;
    }
    while !base_closed {
        match advance_object_tree(reader, &mut base_walker, physical, &mut merge, false)? {
            ObjectTreeAdvance::Leaf(_) => {}
            ObjectTreeAdvance::Closed(_) => base_closed = true,
        }
    }
    physical.close_object_merge(merge.finish()?)?;
    Ok(current_closure)
}

fn verify_ref_relations<R: Read + Seek>(
    reader: &mut R,
    selected: RawStoreSelectedTransaction<'_>,
    current_object_tree: Option<RawStoreTreeClosure>,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
) -> Result<(), Error> {
    let capacity = selected.anchor().committed_capacity_bytes;
    let current_root = selected.transaction().proposed_root(RawStoreTreeKind::Ref);
    let base_root = selected.transaction().base_root(RawStoreTreeKind::Ref);
    if !current_root.is_empty() {
        let object_tree =
            current_object_tree.ok_or(RawStoreFormatError::IncompletePhysicalPageClaims)?;
        let mut walker = RawStoreTreeClosureVerifier::new();
        let tree = walk_tree(
            reader,
            &mut walker,
            RawStoreTreeKind::Ref,
            current_root,
            capacity,
            physical,
        )?;
        walker.begin(
            RawStoreTreeKind::Ref,
            current_root.offset(),
            current_root.digest(),
            capacity,
        )?;
        while let Some(request) = walker.next_request()? {
            let page = read_page(reader, request.offset())?;
            let walked = walker.consume(&page)?;
            if walked.view().level() == 0 {
                for index in 0..walked.view().entry_count() as usize {
                    let reference = walked
                        .ref_entry(index)
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                    let object =
                        lookup_object(reader, capacity, object_tree, reference.object_id())?;
                    let supporting = RawStoreDomainId::new(reference.domain_id()).map(|domain| {
                        lookup_ref(
                            reader,
                            capacity,
                            tree,
                            domain.claim_tree_domain_raw(),
                            reference.object_id(),
                        )
                    });
                    physical.observe_current_ref_relation(
                        reference,
                        object,
                        supporting.transpose()?,
                    )?;
                }
            }
        }
        if walker.finish()? != tree {
            return Err(Error::Format(
                RawStoreFormatError::PhysicalPageClaimMismatch,
            ));
        }
        physical.close_current_ref_bindings()?;
    }
    if !base_root.is_empty() && base_root != current_root {
        let mut walker = RawStoreTreeClosureVerifier::new();
        walk_tree(
            reader,
            &mut walker,
            RawStoreTreeKind::Ref,
            base_root,
            capacity,
            physical,
        )?;
    }
    Ok(())
}

fn lookup_object<R: Read + Seek>(
    reader: &mut R,
    capacity: u64,
    tree: RawStoreTreeClosure,
    object_id: [u8; 32],
) -> Result<RawStoreWalkedObjectEntry, Error> {
    let mut lookup = RawStoreObjectLookupVerifier::new(tree, object_id, capacity)?;
    let mut found = None;
    while let Some(request) = lookup.next_request()? {
        let page = read_page(reader, request.offset())?;
        if let Some(object) = lookup.consume(&page)? {
            if found.replace(object).is_some() {
                return Err(Error::Format(
                    RawStoreFormatError::PhysicalPageClaimDuplicate,
                ));
            }
        }
    }
    found
        .ok_or(RawStoreFormatError::TreeLookupNotFound)
        .map_err(Error::Format)
}

pub(crate) fn lookup_ref<R: Read + Seek>(
    reader: &mut R,
    capacity: u64,
    tree: RawStoreTreeClosure,
    domain: u64,
    key: [u8; 32],
) -> Result<RawStoreWalkedRefEntry, Error> {
    let mut lookup = RawStoreRefLookupVerifier::new(tree, domain, key, capacity)?;
    let mut found = None;
    while let Some(request) = lookup.next_request()? {
        let page = read_page(reader, request.offset())?;
        if let Some(reference) = lookup.consume(&page)? {
            if found.replace(reference).is_some() {
                return Err(Error::Format(
                    RawStoreFormatError::PhysicalPageClaimDuplicate,
                ));
            }
        }
    }
    found
        .ok_or(RawStoreFormatError::TreeLookupNotFound)
        .map_err(Error::Format)
}

fn verify_receipt_relation<R: Read + Seek>(
    reader: &mut R,
    selected: RawStoreSelectedTransaction<'_>,
    physical: &mut shared::raw_store::RawStorePhysicalPageLedger<'_>,
) -> Result<(), Error> {
    let transaction = selected.transaction();
    let current_root = transaction.proposed_root(RawStoreTreeKind::Receipt);
    let base_root = transaction.base_root(RawStoreTreeKind::Receipt);
    if !base_root.is_empty() && base_root != current_root {
        let mut walker = RawStoreTreeClosureVerifier::new();
        walk_tree(
            reader,
            &mut walker,
            RawStoreTreeKind::Receipt,
            base_root,
            selected.anchor().committed_capacity_bytes,
            physical,
        )?;
    }
    let receipt = if current_root.is_empty() {
        None
    } else {
        let mut walker = RawStoreTreeClosureVerifier::new();
        walker.begin(
            RawStoreTreeKind::Receipt,
            current_root.offset(),
            current_root.digest(),
            selected.anchor().committed_capacity_bytes,
        )?;
        let mut matching = None;
        while let Some(request) = walker.next_request()? {
            let page = read_page(reader, request.offset())?;
            let walked = walker.consume(&page)?;
            physical.observe_tree_page(walked)?;
            if walked.view().level() == 0 {
                for index in 0..walked.view().entry_count() as usize {
                    let candidate = walked
                        .receipt_entry(index)
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                    if candidate.domain_id() == transaction.store_domain_id()
                        && candidate.operation_id() == transaction.operation_id()
                        && matching.replace(candidate).is_some()
                    {
                        return Err(Error::Format(
                            RawStoreFormatError::PhysicalPageClaimDuplicate,
                        ));
                    }
                }
            }
        }
        physical.close_tree(walker.finish()?)?;
        matching
    };
    if matches!(
        transaction.operation(),
        shared::raw_store::RawStoreTransactionOperation::ObjectPut
            | shared::raw_store::RawStoreTransactionOperation::RefCompareExchange
            | shared::raw_store::RawStoreTransactionOperation::ObjectRelease
    ) {
        physical.observe_transaction_receipt(
            selected,
            receipt.ok_or(RawStoreFormatError::IncompletePhysicalPageClaims)?,
        )?;
    }
    Ok(())
}
