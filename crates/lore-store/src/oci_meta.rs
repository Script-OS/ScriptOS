//! Canonical `SOSOCI\0\x01` OCI-EROFS manifest wire constants and CAS chunk-hash extractor.
//!
//! Shared between `crates/oci-erofs` (producer/reader) and `lore-store`'s mark-and-sweep GC &
//! incremental sync/archive collectors so any `.ocim` manifest stored in a Lore branch
//! automatically pins and syncs all referenced 4 KiB / LZ4 `KIND_CHUNK` clusters.

use alloc::vec::Vec;

use crate::hash::Hash;

/// Magic header for `OciErofsManifest` (`"SOSOCI\0\x01"`).
pub const OCI_MANIFEST_MAGIC: [u8; 8] = *b"SOSOCI\0\x01";
/// Domain separator for the trailing 32-byte BLAKE3 manifest integrity digest.
pub const OCI_MANIFEST_MAC_DOMAIN: &[u8] = b"SOSOCI-MAC\0";
/// Fixed header byte size preceding the `VirtualBlkExtent` table.
pub const OCI_MANIFEST_HEADER_LEN: usize = 56;
/// Fixed wire size of a single `VirtualBlkExtent` record.
pub const OCI_EXTENT_WIRE_LEN: usize = 48;
/// Trailing BLAKE3 integrity tag size.
pub const OCI_MANIFEST_TAIL_MAC_LEN: usize = 32;

/// Compute the domain-separated BLAKE3 integrity tag over `body` (`[0 .. total - 32)`).
pub fn compute_oci_manifest_mac(body: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OCI_MANIFEST_MAC_DOMAIN);
    hasher.update(body);
    *hasher.finalize().as_bytes()
}

/// Fast O(1) prefix check for whether the first chunk of a file starts with `OCI_MANIFEST_MAGIC`.
#[inline]
pub fn has_oci_manifest_magic(prefix: &[u8]) -> bool {
    prefix.len() >= OCI_MANIFEST_MAGIC.len() && prefix[..8] == OCI_MANIFEST_MAGIC
}

/// Validate a complete `SOSOCI\0\x01` manifest and extract all referenced `KIND_CHUNK` `Hash`es.
pub fn parse_oci_manifest_chunk_hashes(raw: &[u8]) -> Option<Vec<Hash>> {
    let min_len = OCI_MANIFEST_HEADER_LEN + OCI_MANIFEST_TAIL_MAC_LEN;
    if raw.len() < min_len || raw[..8] != OCI_MANIFEST_MAGIC {
        return None;
    }
    let body_len = raw.len() - OCI_MANIFEST_TAIL_MAC_LEN;
    let expected_mac = compute_oci_manifest_mac(&raw[..body_len]);
    if raw[body_len..] != expected_mac {
        return None;
    }
    let extent_count = u32::from_le_bytes(raw[48..52].try_into().ok()?) as usize;
    let erofs_header_len = u32::from_le_bytes(raw[52..56].try_into().ok()?) as usize;
    let extents_bytes = extent_count.checked_mul(OCI_EXTENT_WIRE_LEN)?;
    let expected_body = OCI_MANIFEST_HEADER_LEN
        .checked_add(extents_bytes)?
        .checked_add(erofs_header_len)?;
    if expected_body != body_len {
        return None;
    }
    let mut hashes = Vec::with_capacity(extent_count);
    for idx in 0..extent_count {
        let base = OCI_MANIFEST_HEADER_LEN + idx * OCI_EXTENT_WIRE_LEN;
        let mut h = [0u8; 32];
        h.copy_from_slice(&raw[base + 16..base + 48]);
        let hash = Hash::from(h);
        if !hash.is_zero() {
            hashes.push(hash);
        }
    }
    Some(hashes)
}
