extern crate std;
use std::vec::Vec;

use super::raw_store_mount::read_page;
use super::raw_store_write::{lookup_object, lookup_ref, Event};
use shared::raw_store::*;

/// A crash drops writes not covered by a Flush, or lets their submitted prefix reach media.
/// Enumerating every event cut covers every prefix before/after both Flush operations, including
/// a complete anchor reaching media before its second Flush reply. No in-memory owner is reused.
pub fn snapshot(base: &[u8], events: &[Event], cut: usize, persist_pending: bool) -> Vec<u8> {
    let mut image = base.to_vec();
    let mut pending = Vec::new();
    for event in &events[..cut] {
        match event {
            Event::Write(offset, page) => pending.push((*offset, page.as_ref())),
            Event::Flush => {
                for (offset, page) in pending.drain(..) {
                    image[offset as usize..offset as usize + RAW_STORE_PAGE_BYTES]
                        .copy_from_slice(page);
                }
            }
        }
    }
    if persist_pending {
        for (offset, page) in pending {
            image[offset as usize..offset as usize + RAW_STORE_PAGE_BYTES].copy_from_slice(page);
        }
    }
    image
}

pub fn complete(image: &[u8], events: &[Event]) -> Vec<u8> {
    assert_eq!(
        events.iter().filter(|e| matches!(e, Event::Flush)).count(),
        2
    );
    assert!(matches!(events.last(), Some(Event::Flush)));
    snapshot(image, events, events.len(), false)
}

pub fn claimed_bytes(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    domain: RawStoreDomainId,
    id: [u8; 32],
) -> Vec<u8> {
    let claim = lookup_ref(image, mounted, domain.claim_tree_domain_raw(), id).unwrap();
    assert_eq!(claim.object_id(), id);
    assert_eq!(claim.ref_sequence(), 1);
    let object = lookup_object(image, mounted, id).unwrap();
    let header_bytes = read_page(image, object.header_offset()).unwrap();
    let header =
        RawStoreObjectHeaderView::parse(&header_bytes, mounted.anchor().committed_capacity_bytes)
            .unwrap();
    assert_eq!(header.self_offset(), object.header_offset());
    assert_eq!(header.page_digest(), object.header_digest());
    assert_eq!(header.object_id(), id);
    assert_eq!(header.payload_bytes(), object.payload_bytes());
    assert_eq!(header.record_pages(), object.record_pages());
    let mut verifier = RawStoreObjectRecordVerifier::new(header);
    let mut bytes = Vec::new();
    while let Some(request) = verifier.next_request() {
        let page = read_page(image, request.offset()).unwrap();
        verifier.consume(request.offset(), &page).unwrap();
        bytes.extend_from_slice(&page);
    }
    verifier.finish().unwrap();
    bytes.truncate(object.payload_bytes() as usize);
    bytes
}
