//! Host-only canonical raw-store v1 normal-namespace provisioning.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use shared::raw_store::{
    bind_selected_raw_store_transaction, raw_store_page_digest, raw_store_tree_page_digest,
    select_newest_anchor, RawStoreAllocationAuthoringPage, RawStoreAllocationClosureVerifier,
    RawStoreAnchor, RawStoreAnchorSelectionError, RawStoreFormatError, RawStoreGeometry,
    RawStorePageKind, RawStoreReservedPrefixVerifier, RawStoreSegmentPageLedger,
    RawStoreSessionState, RawStoreTransactionPageView, RawStoreTreeClosureVerifier,
    RawStoreTreeKind, RawStoreWriteSetVerifier, RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES,
    RAW_STORE_ANCHOR_A_OFFSET, RAW_STORE_ANCHOR_B_OFFSET, RAW_STORE_ARENA_OFFSET,
    RAW_STORE_FORMAT_VERSION, RAW_STORE_PAGE_BYTES, RAW_STORE_PAGE_DIGEST_OFFSET,
    RAW_STORE_RESERVED_PREFIX_OFFSET, RAW_STORE_SEGMENT_BYTES, RAW_STORE_SEGMENT_HEADER_BYTES,
    RAW_STORE_TREE_HEADER_BYTES, RAW_STORE_TREE_INTERNAL_MAX_ENTRIES,
};

#[cfg(test)]
use shared::raw_store::RAW_STORE_MINIMUM_CAPACITY_BYTES;

use crate::atomic_file::{AtomicNewFile, AtomicPublishError};

const TREE_MAGIC: [u8; 8] = *b"SOSRPG01";
const SEGMENT_MAGIC: [u8; 8] = *b"SOSRSEG1";
const INTERNAL_ENTRY_BYTES: usize = 80;
const SEGMENT_DATA_PAGES: u64 = RAW_STORE_SEGMENT_BYTES / RAW_STORE_PAGE_BYTES as u64 - 1;

#[derive(Debug)]
pub enum RawStoreImageBuildError {
    Io(io::Error),
    InvalidFormat(RawStoreFormatError),
    InvalidAnchorSelection(RawStoreAnchorSelectionError),
    InvalidStoreId,
    InvalidSeed,
    TreeTooDeep,
    AddressOverflow,
    OutputAlreadyExists,
    PublishIndeterminate {
        publish_error: io::Error,
        rollback_error: io::Error,
    },
}

impl fmt::Display for RawStoreImageBuildError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O failed: {error}"),
            Self::InvalidFormat(error) => write!(formatter, "raw-store format rejected: {error:?}"),
            Self::InvalidAnchorSelection(error) => {
                write!(formatter, "raw-store anchor selection rejected: {error:?}")
            }
            Self::InvalidStoreId => formatter.write_str("store id must be a nonzero 32-byte value"),
            Self::InvalidSeed => formatter.write_str("seed objects/refs must be canonical, complete and new"),
            Self::TreeTooDeep => formatter.write_str("allocation tree exceeds raw-store v1 depth"),
            Self::AddressOverflow => {
                formatter.write_str("raw-store address calculation overflowed")
            }
            Self::OutputAlreadyExists => {
                formatter.write_str("output already exists; provisioner never overwrites artifacts")
            }
            Self::PublishIndeterminate {
                publish_error,
                rollback_error,
            } => write!(
                formatter,
                "raw-store publication state is indeterminate (publish: {publish_error}; rollback: {rollback_error})"
            ),
        }
    }
}

impl std::error::Error for RawStoreImageBuildError {}

impl From<RawStoreFormatError> for RawStoreImageBuildError {
    fn from(error: RawStoreFormatError) -> Self {
        Self::InvalidFormat(error)
    }
}

impl From<io::Error> for RawStoreImageBuildError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<crate::raw_store_mount::Error> for RawStoreImageBuildError {
    fn from(error: crate::raw_store_mount::Error) -> Self {
        match error {
            crate::raw_store_mount::Error::Io(error) => Self::Io(error),
            crate::raw_store_mount::Error::Format(error) => Self::InvalidFormat(error),
        }
    }
}

/// One initially absent reference in the seed's explicit domain. No service publication proof.
#[derive(Clone, Copy, Debug)]
pub struct RawStoreSeedRef {
    pub key: [u8; 32],
    pub object_id: [u8; 32],
}

#[derive(Clone, Copy)]
pub struct RawStoreImageBuildSpec<'a> {
    pub output_path: &'a Path,
    pub capacity_blocks: u64,
    pub logical_block_bytes: u32,
    pub store_id: [u8; 32],
}

/// Provision a standalone normal-namespace image and publish it only after a full formatter
/// mount-admission replay succeeds.
pub fn build_raw_store_image(
    spec: RawStoreImageBuildSpec<'_>,
) -> Result<(), RawStoreImageBuildError> {
    let geometry = RawStoreGeometry::from_blocks(spec.capacity_blocks, spec.logical_block_bytes)?;
    if spec.store_id == [0; 32] {
        return Err(RawStoreImageBuildError::InvalidStoreId);
    }
    let layout = FormatterLayout::build(geometry, spec.store_id)?;
    let mut output = AtomicNewFile::create(spec.output_path, geometry.live_capacity_bytes())
        .map_err(map_atomic_file_error)?;
    layout.write(output.file_mut())?;
    verify_formatter_file(output.file_mut(), geometry, spec.store_id)?;
    output.publish().map_err(map_publish_error)
}

/// Create a new, populated normal-namespace artifact. Existing images are never mutated.
/// Objects must be strictly ordered by original raw ObjectId; refs by key, targeting those objects.
/// All objects gain claims in the explicit domain. Other domains remain empty.
/// The real Open/ObjectPut/RefCAS sequence remains Open; first runtime attachment uses RecoverOpen.
pub fn build_seeded_raw_store_image(
    spec: RawStoreImageBuildSpec<'_>,
    domain: shared::raw_store::RawStoreDomainId,
    objects: &[&[u8]],
    references: &[RawStoreSeedRef],
) -> Result<(), RawStoreImageBuildError> {
    let output = prepare_seeded_raw_store_image(spec, domain, objects, references)?;
    output.publish().map_err(map_publish_error)
}

pub(crate) fn prepare_seeded_raw_store_image(
    spec: RawStoreImageBuildSpec<'_>,
    domain: shared::raw_store::RawStoreDomainId,
    objects: &[&[u8]],
    references: &[RawStoreSeedRef],
) -> Result<AtomicNewFile, RawStoreImageBuildError> {
    prepare_seeded_raw_store_image_domains(spec, &[(domain, objects, references)])
}

/// Prepare one fresh image by opening one session and applying ObjectPut/RefCAS mutations in each
/// explicit domain. Object identities are fresh globally, so one payload cannot gain claims in
/// multiple domains through this authoring path.
pub(crate) fn prepare_seeded_raw_store_image_domains(
    spec: RawStoreImageBuildSpec<'_>,
    seeds: &[(
        shared::raw_store::RawStoreDomainId,
        &[&[u8]],
        &[RawStoreSeedRef],
    )],
) -> Result<AtomicNewFile, RawStoreImageBuildError> {
    let geometry = RawStoreGeometry::from_blocks(spec.capacity_blocks, spec.logical_block_bytes)?;
    if spec.store_id == [0; 32] {
        return Err(RawStoreImageBuildError::InvalidStoreId);
    }
    validate_seed_domains(seeds)?;
    let layout = FormatterLayout::build(geometry, spec.store_id)?;
    let mut output = AtomicNewFile::create(spec.output_path, geometry.live_capacity_bytes())
        .map_err(map_atomic_file_error)?;
    layout.write(output.file_mut())?;
    verify_formatter_file(output.file_mut(), geometry, spec.store_id)?;
    crate::raw_store_seed::populate_domains(output.file_mut(), geometry, spec.store_id, seeds)?;
    Ok(output)
}

fn validate_seed_domains(
    seeds: &[(
        shared::raw_store::RawStoreDomainId,
        &[&[u8]],
        &[RawStoreSeedRef],
    )],
) -> Result<(), RawStoreImageBuildError> {
    if seeds.is_empty() {
        return Err(RawStoreImageBuildError::InvalidSeed);
    }
    let mut domains = Vec::with_capacity(seeds.len());
    let mut all_object_ids = Vec::new();
    for (domain, objects, references) in seeds {
        if domain.raw() == 0 || domains.contains(domain) || objects.is_empty() {
            return Err(RawStoreImageBuildError::InvalidSeed);
        }
        domains.push(*domain);
        if objects
            .iter()
            .any(|bytes| bytes.len() as u64 > shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES)
        {
            return Err(RawStoreImageBuildError::InvalidSeed);
        }
        let ids: Vec<_> = objects
            .iter()
            .map(|bytes| crate::raw_store_seed::object_id(bytes))
            .collect();
        if ids.windows(2).any(|pair| pair[0] >= pair[1])
            || references.windows(2).any(|pair| pair[0].key >= pair[1].key)
            || references
                .iter()
                .any(|reference| ids.binary_search(&reference.object_id).is_err())
        {
            return Err(RawStoreImageBuildError::InvalidSeed);
        }
        all_object_ids.extend(ids);
    }
    all_object_ids.sort_unstable();
    if all_object_ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(RawStoreImageBuildError::InvalidSeed);
    }
    Ok(())
}

fn map_atomic_file_error(error: io::Error) -> RawStoreImageBuildError {
    if error.kind() == io::ErrorKind::AlreadyExists {
        RawStoreImageBuildError::OutputAlreadyExists
    } else {
        RawStoreImageBuildError::Io(error)
    }
}

pub(crate) fn map_publish_error(error: AtomicPublishError) -> RawStoreImageBuildError {
    match error {
        AtomicPublishError::Io(error) => map_atomic_file_error(error),
        AtomicPublishError::OutputAlreadyExists => RawStoreImageBuildError::OutputAlreadyExists,
        AtomicPublishError::PublishIndeterminate {
            publish_error,
            rollback_error,
        } => RawStoreImageBuildError::PublishIndeterminate {
            publish_error,
            rollback_error,
        },
    }
}

struct FormatterPage {
    offset: u64,
    digest: [u8; 32],
    maximum_key: [u8; 40],
    bytes: [u8; RAW_STORE_PAGE_BYTES],
}

struct FormatterLayout {
    anchor: [u8; RAW_STORE_PAGE_BYTES],
    segment_headers: Vec<(u64, [u8; RAW_STORE_PAGE_BYTES])>,
    tree_pages: Vec<FormatterPage>,
}

impl FormatterLayout {
    fn build(
        geometry: RawStoreGeometry,
        store_id: [u8; 32],
    ) -> Result<Self, RawStoreImageBuildError> {
        let committed = geometry.maximum_committed_capacity_bytes();
        let segment_count = (committed - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES;
        let segment_count_usize =
            usize::try_from(segment_count).map_err(|_| RawStoreImageBuildError::AddressOverflow)?;
        let level_counts = allocation_level_counts(segment_count_usize)?;
        let tree_page_count = level_counts.iter().try_fold(0usize, |total, count| {
            total
                .checked_add(*count)
                .ok_or(RawStoreImageBuildError::AddressOverflow)
        })?;
        if tree_page_count as u64 > segment_count * SEGMENT_DATA_PAGES {
            return Err(RawStoreImageBuildError::AddressOverflow);
        }
        let page_offsets = (0..tree_page_count)
            .map(|ordinal| data_page_offset(ordinal as u64, committed))
            .collect::<Result<Vec<_>, _>>()?;
        let mut live_pages = vec![0u32; segment_count_usize];
        for offset in &page_offsets {
            let segment = ((*offset - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;
            live_pages[segment] += 1;
        }

        let mut segment_headers = Vec::with_capacity(segment_count_usize);
        let mut segment_digests = Vec::with_capacity(segment_count_usize);
        for index in 0..segment_count {
            let offset = RAW_STORE_ARENA_OFFSET
                .checked_add(
                    index
                        .checked_mul(RAW_STORE_SEGMENT_BYTES)
                        .ok_or(RawStoreImageBuildError::AddressOverflow)?,
                )
                .ok_or(RawStoreImageBuildError::AddressOverflow)?;
            let header = encode_segment_header(store_id, index, offset)?;
            segment_digests.push(read_digest(&header));
            segment_headers.push((offset, header));
        }

        let mut levels = Vec::<Vec<FormatterPage>>::with_capacity(level_counts.len());
        let mut page_base = 0usize;
        let leaf_count = level_counts[0];
        let mut leaves = Vec::with_capacity(leaf_count);
        for leaf_index in 0..leaf_count {
            let first = leaf_index * RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES;
            let end = core::cmp::min(
                first + RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES,
                segment_count_usize,
            );
            let mut entries = Vec::with_capacity((end - first) * 96);
            for index in first..end {
                let live = live_pages[index];
                entries.extend_from_slice(&encode_allocation_entry(
                    index as u64,
                    live,
                    segment_digests[index],
                ));
            }
            let offset = page_offsets[page_base + leaf_index];
            let bytes = encode_tree_page(0, offset, &entries)?;
            let page = FormatterPage {
                offset,
                digest: read_digest(&bytes),
                maximum_key: allocation_key((end - 1) as u64),
                bytes,
            };
            leaves.push(page);
        }
        levels.push(leaves);
        page_base += leaf_count;

        for level in 1..level_counts.len() {
            let children = &levels[level - 1];
            let node_count = level_counts[level];
            let mut nodes = Vec::with_capacity(node_count);
            for node_index in 0..node_count {
                let first = node_index * RAW_STORE_TREE_INTERNAL_MAX_ENTRIES;
                let end =
                    core::cmp::min(first + RAW_STORE_TREE_INTERNAL_MAX_ENTRIES, children.len());
                let mut entries = Vec::with_capacity((end - first) * INTERNAL_ENTRY_BYTES);
                for child in &children[first..end] {
                    entries.extend_from_slice(&encode_internal_entry(child));
                }
                let offset = page_offsets[page_base + node_index];
                let bytes = encode_tree_page(level as u8, offset, &entries)?;
                nodes.push(FormatterPage {
                    offset,
                    digest: read_digest(&bytes),
                    maximum_key: children[end - 1].maximum_key,
                    bytes,
                });
            }
            levels.push(nodes);
            page_base += node_count;
        }
        let root = &levels.last().expect("allocation tree has one level")[0];
        let charged_pages = segment_count
            .checked_add(tree_page_count as u64)
            .ok_or(RawStoreImageBuildError::AddressOverflow)?;
        let anchor = RawStoreAnchor {
            logical_block_bytes: geometry.logical_block_bytes(),
            session_state: RawStoreSessionState::Closed,
            store_id,
            anchor_generation: 1,
            session_sequence: 0,
            clean_session_sequence: 0,
            unclean_recovery_count: 0,
            committed_capacity_bytes: committed,
            allocation_cursor: data_page_offset(tree_page_count as u64, committed)?,
            last_transaction_offset: 0,
            last_transaction_digest: [0; 32],
            allocation_root_offset: root.offset,
            allocation_root_digest: root.digest,
            object_root_offset: 0,
            object_root_digest: [0; 32],
            ref_root_offset: 0,
            ref_root_digest: [0; 32],
            receipt_root_offset: 0,
            receipt_root_digest: [0; 32],
            charged_bytes: charged_pages
                .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                .ok_or(RawStoreImageBuildError::AddressOverflow)?,
        }
        .encode()?;
        let tree_pages = levels.into_iter().flatten().collect();
        Ok(Self {
            anchor,
            segment_headers,
            tree_pages,
        })
    }

    fn write(&self, file: &mut File) -> Result<(), RawStoreImageBuildError> {
        write_at(file, RAW_STORE_ANCHOR_A_OFFSET, &self.anchor)?;
        for (offset, header) in &self.segment_headers {
            write_at(file, *offset, header)?;
        }
        for page in &self.tree_pages {
            write_at(file, page.offset, &page.bytes)?;
        }
        Ok(())
    }
}

fn allocation_level_counts(segment_count: usize) -> Result<Vec<usize>, RawStoreImageBuildError> {
    let mut counts = vec![segment_count.div_ceil(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES)];
    while *counts.last().expect("one leaf level") > 1 {
        if counts.len() == 8 {
            return Err(RawStoreImageBuildError::TreeTooDeep);
        }
        counts.push(
            counts
                .last()
                .unwrap()
                .div_ceil(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES),
        );
    }
    Ok(counts)
}

fn data_page_offset(ordinal: u64, committed: u64) -> Result<u64, RawStoreImageBuildError> {
    let segment = ordinal / SEGMENT_DATA_PAGES;
    let page = ordinal % SEGMENT_DATA_PAGES + 1;
    let offset = RAW_STORE_ARENA_OFFSET
        .checked_add(
            segment
                .checked_mul(RAW_STORE_SEGMENT_BYTES)
                .ok_or(RawStoreImageBuildError::AddressOverflow)?,
        )
        .and_then(|base| base.checked_add(page * RAW_STORE_PAGE_BYTES as u64))
        .ok_or(RawStoreImageBuildError::AddressOverflow)?;
    if offset
        .checked_add(RAW_STORE_PAGE_BYTES as u64)
        .is_none_or(|end| end > committed)
    {
        Err(RawStoreImageBuildError::AddressOverflow)
    } else {
        Ok(offset)
    }
}

fn encode_segment_header(
    store_id: [u8; 32],
    segment_index: u64,
    offset: u64,
) -> Result<[u8; RAW_STORE_PAGE_BYTES], RawStoreImageBuildError> {
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    page[..8].copy_from_slice(&SEGMENT_MAGIC);
    put_u16(&mut page, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(&mut page, 10, RAW_STORE_SEGMENT_HEADER_BYTES as u16);
    put_u16(&mut page, 12, RawStorePageKind::SegmentHeader as u16);
    page[16..48].copy_from_slice(&store_id);
    put_u64(&mut page, 48, segment_index);
    put_u64(&mut page, 56, offset);
    put_u64(&mut page, 64, 1);
    put_u64(&mut page, 80, 1);
    let digest = raw_store_page_digest(RawStorePageKind::SegmentHeader, &page)?;
    page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(page)
}

fn encode_allocation_entry(
    segment_index: u64,
    live_pages: u32,
    header_digest: [u8; 32],
) -> [u8; 96] {
    let mut entry = [0u8; 96];
    put_u64(&mut entry, 0, segment_index);
    put_u64(&mut entry, 40, 1);
    entry[48] = if live_pages == 0 { 1 } else { 2 };
    put_u32(&mut entry, 56, live_pages);
    put_u32(&mut entry, 60, live_pages + 1);
    entry[64..96].copy_from_slice(&header_digest);
    entry
}

fn encode_internal_entry(child: &FormatterPage) -> [u8; INTERNAL_ENTRY_BYTES] {
    let mut entry = [0u8; INTERNAL_ENTRY_BYTES];
    entry[..40].copy_from_slice(&child.maximum_key);
    put_u64(&mut entry, 40, child.offset);
    entry[48..].copy_from_slice(&child.digest);
    entry
}

fn encode_tree_page(
    level: u8,
    offset: u64,
    entries: &[u8],
) -> Result<[u8; RAW_STORE_PAGE_BYTES], RawStoreImageBuildError> {
    let entry_bytes = if level == 0 { 96 } else { INTERNAL_ENTRY_BYTES };
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    page[..8].copy_from_slice(&TREE_MAGIC);
    put_u16(&mut page, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(&mut page, 10, RawStoreTreeKind::Allocation as u16);
    page[12] = level;
    put_u16(&mut page, 14, (entries.len() / entry_bytes) as u16);
    put_u16(&mut page, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
    put_u64(&mut page, 24, 1);
    put_u64(&mut page, 32, offset);
    put_u32(&mut page, 80, entries.len() as u32);
    page[RAW_STORE_TREE_HEADER_BYTES..RAW_STORE_TREE_HEADER_BYTES + entries.len()]
        .copy_from_slice(entries);
    let digest = raw_store_tree_page_digest(RawStoreTreeKind::Allocation, &page)?;
    page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(page)
}

fn allocation_key(segment_index: u64) -> [u8; 40] {
    let mut key = [0u8; 40];
    put_u64(&mut key, 0, segment_index);
    key
}

fn read_digest(page: &[u8; RAW_STORE_PAGE_BYTES]) -> [u8; 32] {
    page[RAW_STORE_PAGE_DIGEST_OFFSET..]
        .try_into()
        .expect("page digest trailer is exact")
}

fn verify_formatter_file(
    file: &mut File,
    geometry: RawStoreGeometry,
    expected_store_id: [u8; 32],
) -> Result<(), RawStoreImageBuildError> {
    if file.metadata()?.len() != geometry.live_capacity_bytes() {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::InvalidCommittedCapacity,
        ));
    }
    let anchor_a = read_page(file, RAW_STORE_ANCHOR_A_OFFSET)?;
    let anchor_b = read_page(file, RAW_STORE_ANCHOR_B_OFFSET)?;
    if anchor_b.iter().any(|byte| *byte != 0) {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::NonZeroReserved,
        ));
    }
    let selection = select_newest_anchor(&anchor_a, &anchor_b, geometry)
        .map_err(RawStoreImageBuildError::InvalidAnchorSelection)?;
    if selection.anchor().store_id != expected_store_id {
        return Err(RawStoreImageBuildError::InvalidStoreId);
    }
    if selection.anchor().committed_capacity_bytes != geometry.maximum_committed_capacity_bytes() {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::InvalidCommittedCapacity,
        ));
    }
    let mut reserved = RawStoreReservedPrefixVerifier::new();
    let mut offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
    let mut buffer = [0u8; 64 * 1024];
    while offset < RAW_STORE_ARENA_OFFSET {
        let length = core::cmp::min(buffer.len() as u64, RAW_STORE_ARENA_OFFSET - offset) as usize;
        read_exact_at(file, offset, &mut buffer[..length])?;
        reserved.observe(offset, &buffer[..length])?;
        offset += length as u64;
    }
    reserved.finish()?;

    let segment_count = ((selection.anchor().committed_capacity_bytes - RAW_STORE_ARENA_OFFSET)
        / RAW_STORE_SEGMENT_BYTES) as usize;
    let mut scratch = vec![RawStoreSegmentPageLedger::EMPTY; segment_count];
    let mut allocation = RawStoreAllocationClosureVerifier::new(selection, &mut scratch)?;
    let mut walker = RawStoreTreeClosureVerifier::new();
    walker.begin(
        RawStoreTreeKind::Allocation,
        selection.anchor().allocation_root_offset,
        selection.anchor().allocation_root_digest,
        selection.anchor().committed_capacity_bytes,
    )?;
    while let Some(request) = walker.next_request()? {
        let page = read_page(file, request.offset())?;
        let walked = walker.consume(&page)?;
        allocation.observe_tree_page(walked)?;
        while let Some(header) = allocation.next_header_request() {
            let page = read_page(file, header.offset())?;
            allocation.consume_header(&page)?;
        }
    }
    let tree = walker.finish()?;
    let (_, physical) = allocation.finish(tree)?;
    let admitted = physical.finish_formatter()?;
    let closure = admitted.physical_closure();
    if closure.store_id() != expected_store_id
        || closure.anchor_generation() != 1
        || closure.transaction_offset() != 0
        || closure.write_set_page_count() != 0
    {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::PhysicalPageClaimMismatch,
        ));
    }

    let mut authoring_scratch = vec![RawStoreAllocationAuthoringPage::EMPTY; segment_count];
    let plan = admitted.plan_boot_session(&mut authoring_scratch)?;
    if plan.operation() != shared::raw_store::RawStoreTransactionOperation::Open
        || plan.proposed_anchor().session_state != RawStoreSessionState::Open
    {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::InvalidSession,
        ));
    }
    let mut transaction_page = [0u8; RAW_STORE_PAGE_BYTES];
    plan.render_transaction_page(&mut transaction_page)?;
    let transaction = RawStoreTransactionPageView::parse(
        &transaction_page,
        plan.proposed_anchor().committed_capacity_bytes,
    )?;
    let mut write_set = RawStoreWriteSetVerifier::new(transaction);
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    let mut allocation_pages = Vec::new();
    for ordinal in 0..plan.write_set_page_count() {
        let authored = plan.render_write_set_page(ordinal, &mut page)?;
        write_set.observe(authored.offset(), authored.digest())?;
        if authored.kind() == RawStorePageKind::AllocationTree {
            allocation_pages.push((authored.offset(), page));
        }
    }
    write_set.finish()?;
    let proposed = plan.proposed_anchor();
    let mut authored_tree = RawStoreTreeClosureVerifier::new();
    authored_tree.begin(
        RawStoreTreeKind::Allocation,
        proposed.allocation_root_offset,
        proposed.allocation_root_digest,
        proposed.committed_capacity_bytes,
    )?;
    while let Some(request) = authored_tree.next_request()? {
        let (_, page) = allocation_pages
            .iter()
            .find(|(offset, _)| *offset == request.offset())
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        authored_tree.consume(page)?;
    }
    authored_tree.finish()?;
    let mut inactive_anchor_page = [0u8; RAW_STORE_PAGE_BYTES];
    plan.render_inactive_anchor_page(&mut inactive_anchor_page)?;
    let proposed_selection = select_newest_anchor(&anchor_a, &inactive_anchor_page, geometry)
        .map_err(RawStoreImageBuildError::InvalidAnchorSelection)?;
    let selected = bind_selected_raw_store_transaction(
        proposed_selection,
        &inactive_anchor_page,
        &transaction_page,
    )?;
    let selected_anchor = selected.anchor();
    let transaction = selected.transaction();
    let transaction_offset = transaction.self_offset();
    let transaction_digest = transaction.page_digest();
    let write_set_page_count = transaction.write_set_page_count();
    let write_set_digest = transaction.write_set_digest();
    // This host verifier does not claim device durability or Ready. It consumes the pure plan only
    // to exercise the same linear owner promotion over both single- and multi-leaf formatter
    // fixtures, then drops the authority-free result.
    let promoted = plan.promote_after_durable(&mut page)?;
    let promoted_closure = promoted.physical_closure();
    if promoted.anchor() != selected_anchor
        || promoted_closure.anchor_generation() != selected_anchor.anchor_generation
        || promoted_closure.transaction_offset() != transaction_offset
        || promoted_closure.transaction_digest() != transaction_digest
        || promoted_closure.write_set_page_count() != write_set_page_count
        || promoted_closure.write_set_digest() != write_set_digest
    {
        return Err(RawStoreImageBuildError::InvalidFormat(
            RawStoreFormatError::PhysicalPageClaimMismatch,
        ));
    }
    Ok(())
}

fn read_page(
    file: &mut File,
    offset: u64,
) -> Result<[u8; RAW_STORE_PAGE_BYTES], RawStoreImageBuildError> {
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    read_exact_at(file, offset, &mut page)?;
    Ok(page)
}

fn read_exact_at(
    file: &mut File,
    offset: u64,
    bytes: &mut [u8],
) -> Result<(), RawStoreImageBuildError> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(bytes)?;
    Ok(())
}

fn write_at(file: &mut File, offset: u64, bytes: &[u8]) -> Result<(), RawStoreImageBuildError> {
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(bytes)?;
    Ok(())
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    fn lookup_object(
        file: &mut File,
        tree: shared::raw_store::RawStoreTreeClosure,
        object_id: [u8; 32],
        capacity: u64,
    ) -> shared::raw_store::RawStoreWalkedObjectEntry {
        let mut lookup =
            shared::raw_store::RawStoreObjectLookupVerifier::new(tree, object_id, capacity)
                .unwrap();
        loop {
            let request = lookup.next_request().unwrap().unwrap();
            let page = crate::raw_store_mount::read_page(file, request.offset()).unwrap();
            if let Some(entry) = lookup.consume(&page).unwrap() {
                return entry;
            }
        }
    }

    fn lookup_ref(
        file: &mut File,
        tree: shared::raw_store::RawStoreTreeClosure,
        domain: u64,
        key: [u8; 32],
        capacity: u64,
    ) -> shared::raw_store::RawStoreWalkedRefEntry {
        let mut lookup =
            shared::raw_store::RawStoreRefLookupVerifier::new(tree, domain, key, capacity).unwrap();
        loop {
            let request = lookup.next_request().unwrap().unwrap();
            let page = crate::raw_store_mount::read_page(file, request.offset()).unwrap();
            if let Some(entry) = lookup.consume(&page).unwrap() {
                return entry;
            }
        }
    }

    #[test]
    fn allocation_tree_fanout_boundaries_are_exact() {
        assert_eq!(allocation_level_counts(41).unwrap(), vec![1]);
        assert_eq!(allocation_level_counts(42).unwrap(), vec![2, 1]);
        assert_eq!(allocation_level_counts(41 * 49).unwrap(), vec![49, 1]);
        assert_eq!(
            allocation_level_counts(41 * 49 + 1).unwrap(),
            vec![50, 2, 1]
        );

        let maximum_segments = RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES
            .checked_mul(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES.pow(7))
            .unwrap();
        let maximum = allocation_level_counts(maximum_segments).unwrap();
        assert_eq!(maximum.len(), 8);
        assert_eq!(maximum[7], 1);
        assert!(matches!(
            allocation_level_counts(maximum_segments + 1),
            Err(RawStoreImageBuildError::TreeTooDeep)
        ));
    }

    #[test]
    fn data_page_offsets_bind_the_complete_page_to_committed_capacity() {
        let one_segment_end = RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES;
        assert_eq!(
            data_page_offset(0, one_segment_end).unwrap(),
            RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64
        );
        let final_ordinal = SEGMENT_DATA_PAGES - 1;
        let final_offset = data_page_offset(final_ordinal, one_segment_end).unwrap();
        assert_eq!(final_offset + RAW_STORE_PAGE_BYTES as u64, one_segment_end);
        assert!(matches!(
            data_page_offset(final_ordinal, one_segment_end - 1),
            Err(RawStoreImageBuildError::AddressOverflow)
        ));
        assert!(matches!(
            data_page_offset(SEGMENT_DATA_PAGES, one_segment_end),
            Err(RawStoreImageBuildError::AddressOverflow)
        ));
        assert!(matches!(
            data_page_offset(u64::MAX, one_segment_end),
            Err(RawStoreImageBuildError::AddressOverflow)
        ));
    }

    #[test]
    fn formatter_image_round_trips_single_and_multi_leaf_trees() {
        for bytes in [RAW_STORE_MINIMUM_CAPACITY_BYTES, 64 * 1024 * 1024] {
            let directory = TestDirectory::new();
            let output = directory.path.join("store.raw");
            build_raw_store_image(RawStoreImageBuildSpec {
                output_path: &output,
                capacity_blocks: bytes / 512,
                logical_block_bytes: 512,
                store_id: [0x51; 32],
            })
            .unwrap();
            assert_eq!(fs::metadata(&output).unwrap().len(), bytes);
            assert!(matches!(
                build_raw_store_image(RawStoreImageBuildSpec {
                    output_path: &output,
                    capacity_blocks: bytes / 512,
                    logical_block_bytes: 512,
                    store_id: [0x51; 32],
                }),
                Err(RawStoreImageBuildError::OutputAlreadyExists)
            ));
        }
    }

    #[test]
    fn invalid_geometry_store_id_and_reserved_prefix_fail_before_publication() {
        let directory = TestDirectory::new();
        let output = directory.path.join("store.raw");
        assert!(matches!(
            build_raw_store_image(RawStoreImageBuildSpec {
                output_path: &output,
                capacity_blocks: 1,
                logical_block_bytes: 512,
                store_id: [0x51; 32],
            }),
            Err(RawStoreImageBuildError::InvalidFormat(
                RawStoreFormatError::LiveCapacityTooSmall
            ))
        ));
        assert!(matches!(
            build_raw_store_image(RawStoreImageBuildSpec {
                output_path: &output,
                capacity_blocks: RAW_STORE_MINIMUM_CAPACITY_BYTES / 512,
                logical_block_bytes: 512,
                store_id: [0; 32],
            }),
            Err(RawStoreImageBuildError::InvalidStoreId)
        ));

        let geometry =
            RawStoreGeometry::from_blocks(RAW_STORE_MINIMUM_CAPACITY_BYTES / 512, 512).unwrap();
        let layout = FormatterLayout::build(geometry, [0x51; 32]).unwrap();
        let corrupt = directory.path.join("corrupt.raw");
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&corrupt)
            .unwrap();
        file.set_len(geometry.live_capacity_bytes()).unwrap();
        layout.write(&mut file).unwrap();
        write_at(&mut file, RAW_STORE_RESERVED_PREFIX_OFFSET, &[1]).unwrap();
        assert!(matches!(
            verify_formatter_file(&mut file, geometry, [0x51; 32]),
            Err(RawStoreImageBuildError::InvalidFormat(
                RawStoreFormatError::NonZeroReservedPrefix
            ))
        ));
        write_at(&mut file, RAW_STORE_RESERVED_PREFIX_OFFSET, &[0]).unwrap();
        write_at(&mut file, RAW_STORE_ANCHOR_B_OFFSET, &[1]).unwrap();
        assert!(matches!(
            verify_formatter_file(&mut file, geometry, [0x51; 32]),
            Err(RawStoreImageBuildError::InvalidFormat(
                RawStoreFormatError::NonZeroReserved
            ))
        ));
    }

    #[test]
    fn multi_domain_seed_builds_distinct_claims_and_refs_in_one_open_image() {
        use shared::raw_store::{
            RawStoreDomainId, RawStoreSegmentPageLedger, RawStoreSessionState,
            RAW_STORE_ARENA_OFFSET, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES, RAW_STORE_SEGMENT_BYTES,
        };

        let directory = TestDirectory::new();
        let output_path = directory.path.join("store.raw");
        let capacity = RAW_STORE_MINIMUM_CAPACITY_BYTES;
        let geometry = RawStoreGeometry::from_blocks(capacity / 512, 512).unwrap();
        let domain_a = RawStoreDomainId::new(11).unwrap();
        let domain_b = RawStoreDomainId::new(22).unwrap();
        let payload_a: &[u8] = b"SYSTEM source seed";
        let payload_b: &[u8] = b"NORMAL source seed";
        assert!((payload_a.len() as u64) <= RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
        assert!((payload_b.len() as u64) <= RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
        let object_a = crate::raw_store_seed::object_id(payload_a);
        let object_b = crate::raw_store_seed::object_id(payload_b);
        let objects_a = [payload_a];
        let objects_b = [payload_b];
        let references_a = [RawStoreSeedRef {
            key: [0x31; 32],
            object_id: object_a,
        }];
        let references_b = [RawStoreSeedRef {
            key: [0x72; 32],
            object_id: object_b,
        }];
        let seeds = [
            (domain_a, &objects_a[..], &references_a[..]),
            (domain_b, &objects_b[..], &references_b[..]),
        ];
        let image = prepare_seeded_raw_store_image_domains(
            RawStoreImageBuildSpec {
                output_path: &output_path,
                capacity_blocks: capacity / 512,
                logical_block_bytes: 512,
                store_id: [0x62; 32],
            },
            &seeds,
        )
        .unwrap();
        image.publish().unwrap();

        let mut file = OpenOptions::new().read(true).open(&output_path).unwrap();
        let segment_count = usize::try_from(
            (geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
                / RAW_STORE_SEGMENT_BYTES,
        )
        .unwrap();
        let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; segment_count];
        let admitted = crate::raw_store_mount::mount(&mut file, geometry, &mut ledger).unwrap();
        assert_eq!(admitted.anchor().session_state, RawStoreSessionState::Open);
        let object_tree = admitted.current_object_tree_closure().unwrap();
        let ref_tree = admitted.current_ref_tree_closure().unwrap();
        let capacity = admitted.anchor().committed_capacity_bytes;

        for (domain, object_id, ref_key) in [
            (domain_a, object_a, references_a[0].key),
            (domain_b, object_b, references_b[0].key),
        ] {
            assert_eq!(
                lookup_object(&mut file, object_tree, object_id, capacity).object_id(),
                object_id
            );
            let business = lookup_ref(&mut file, ref_tree, domain.raw(), ref_key, capacity);
            assert_eq!(business.domain_id(), domain.raw());
            assert_eq!(business.ref_key(), ref_key);
            assert_eq!(business.object_id(), object_id);
            let claim = lookup_ref(
                &mut file,
                ref_tree,
                domain.claim_tree_domain_raw(),
                object_id,
                capacity,
            );
            assert_eq!(claim.domain_id(), domain.claim_tree_domain_raw());
            assert_eq!(claim.ref_key(), object_id);
            assert_eq!(claim.object_id(), object_id);
        }

        let mut wrong_domain_ref = shared::raw_store::RawStoreRefLookupVerifier::new(
            ref_tree,
            domain_b.raw(),
            references_a[0].key,
            capacity,
        )
        .unwrap();
        loop {
            let request = wrong_domain_ref.next_request().unwrap().unwrap();
            let page = crate::raw_store_mount::read_page(&mut file, request.offset()).unwrap();
            match wrong_domain_ref.consume(&page) {
                Err(shared::raw_store::RawStoreFormatError::TreeLookupNotFound) => break,
                Ok(None) => continue,
                _ => panic!("wrong-domain Ref lookup was not rejected"),
            }
        }
    }

    #[test]
    fn invalid_multi_domain_seed_is_rejected_before_output_creation() {
        use shared::raw_store::RawStoreDomainId;

        let directory = TestDirectory::new();
        let output_path = directory.path.join("store.raw");
        let domain_a = RawStoreDomainId::new(11).unwrap();
        let domain_b = RawStoreDomainId::new(22).unwrap();
        let duplicate_payload: &[u8] = b"same fresh object";
        let objects_a = [duplicate_payload];
        let objects_b = [duplicate_payload];
        let seeds = [
            (domain_a, &objects_a[..], &[][..]),
            (domain_b, &objects_b[..], &[][..]),
        ];
        assert!(matches!(
            prepare_seeded_raw_store_image_domains(
                RawStoreImageBuildSpec {
                    output_path: &output_path,
                    capacity_blocks: RAW_STORE_MINIMUM_CAPACITY_BYTES / 512,
                    logical_block_bytes: 512,
                    store_id: [0x62; 32],
                },
                &seeds,
            ),
            Err(RawStoreImageBuildError::InvalidSeed)
        ));
        assert!(!output_path.exists());

        let source_a: &[u8] = b"source a";
        let source_b: &[u8] = b"source b";
        let target_a = crate::raw_store_seed::object_id(source_a);
        let target_b = crate::raw_store_seed::object_id(source_b);
        let source_objects_a = [source_a];
        let source_objects_b = [source_b];
        let wrong_references = [RawStoreSeedRef {
            key: [0x41; 32],
            object_id: target_b,
        }];
        let wrong_domain_target = [
            (domain_a, &source_objects_a[..], &wrong_references[..]),
            (domain_b, &source_objects_b[..], &[][..]),
        ];
        assert!(matches!(
            prepare_seeded_raw_store_image_domains(
                RawStoreImageBuildSpec {
                    output_path: &output_path,
                    capacity_blocks: RAW_STORE_MINIMUM_CAPACITY_BYTES / 512,
                    logical_block_bytes: 512,
                    store_id: [0x62; 32],
                },
                &wrong_domain_target,
            ),
            Err(RawStoreImageBuildError::InvalidSeed)
        ));
        assert!(!output_path.exists());
        assert_ne!(target_a, target_b);
    }

    #[test]
    fn publish_indeterminate_is_not_reported_as_existing_output() {
        let error = map_publish_error(AtomicPublishError::PublishIndeterminate {
            publish_error: io::Error::from(io::ErrorKind::Other),
            rollback_error: io::Error::from(io::ErrorKind::PermissionDenied),
        });
        assert!(matches!(
            error,
            RawStoreImageBuildError::PublishIndeterminate { .. }
        ));
    }

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let sequence = TEST_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "scriptos-raw-store-image-test-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
