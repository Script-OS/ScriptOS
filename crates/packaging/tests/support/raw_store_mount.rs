//! Byte-image adapter around the shared host mount used by provisioning and recovery tests.

extern crate std;

use std::io::Cursor;

use packaging::raw_store_mount::{self, Error};
use shared::raw_store::{RawStoreGeometry, RawStoreSegmentPageLedger, RAW_STORE_PAGE_BYTES};

const LOGICAL_BLOCK_BYTES: u32 = 512;

pub fn read_page(image: &[u8], offset: u64) -> Result<[u8; RAW_STORE_PAGE_BYTES], Error> {
    let mut reader = Cursor::new(image);
    raw_store_mount::read_page(&mut reader, offset)
}

pub fn mount<'ledger>(
    image: &[u8],
    ledger: &'ledger mut [RawStoreSegmentPageLedger],
) -> Result<shared::raw_store::RawStoreAdmittedGeneration<'ledger>, Error> {
    let capacity_blocks = u64::try_from(image.len() / LOGICAL_BLOCK_BYTES as usize)
        .map_err(|_| shared::raw_store::RawStoreFormatError::CapacityOverflow)?;
    let geometry = RawStoreGeometry::from_blocks(capacity_blocks, LOGICAL_BLOCK_BYTES)?;
    let mut reader = Cursor::new(image);
    raw_store_mount::mount(&mut reader, geometry, ledger)
}
