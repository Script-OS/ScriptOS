//! Authentic Linux EROFS v1 metadata header builder, `SOSOCI\0\x01` manifest codec, and
//! $O(\log N)$ binary-searching `ErofsReader` with sparse `Lore CAS` virtual-block checkout.
//!
//! Layout follows Linux `fs/erofs/erofs_fs.h`:
//! - Block 0 (`0..4096`): `[0..1024]` zero boot sector padding, `[1024..1152]` 128-byte
//!   `erofs_super_block` (`magic = 0xE0F5_E1E2`, `blkszbits = 12`, `meta_blkaddr = 1`, `root_nid`);
//! - Blocks `1..meta_blocks`:
//!   - 32-byte NID-aligned `erofs_inode_compact` slots (`nid = (byte_off - 4096) / 32`) +
//!     inline symlink targets (`EROFS_INODE_FLAT_INLINE`);
//!   - 4 KiB directory blocks containing 12-byte `erofs_dirent` headers sorted strictly in
//!     unsigned byte order of entry names (`.` / `..` / children) for $O(\log N)$ binary search;
//! - Virtual blocks `meta_blocks..virtual_blocks`: mapped without copying via `VirtualBlkExtent`s
//!   pointing directly to `Lore CAS` `KIND_CHUNK` BLAKE3 addresses!

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use lore_store::{
    compute_oci_manifest_mac, Hash, OCI_EXTENT_WIRE_LEN, OCI_MANIFEST_HEADER_LEN,
    OCI_MANIFEST_MAGIC, OCI_MANIFEST_TAIL_MAC_LEN,
};

use crate::lz4::decompress_block;
use crate::stitch::{
    CasClusterStore, ErofsBlkConsts, OciStitcher, StitchedKind, EROFS_BLKSIZ, MAX_SYMLINK_HOPS,
};
use crate::tar::normalize_tar_path;
use crate::OciError;

/// Linux EROFS v1 superblock magic (`0xE0F5_E1E2`) located at byte offset `1024` of Block 0.
pub const EROFS_SUPER_MAGIC_V1: u32 = 0xE0F5_E1E2;
pub const EROFS_SUPER_OFFSET: usize = 1024;
pub const EROFS_INODE_SLOT_SIZE: usize = 32;
pub const EROFS_DIRENT_SIZE: usize = 12;

pub const EROFS_INODE_FLAT_PLAIN: u16 = 0;
pub const EROFS_INODE_FLAT_INLINE: u16 = 2;
pub const EROFS_FEATURE_INCOMPAT_BIG_PCLUSTER: u32 = 0x0000_0002;

const S_IFMT: u16 = 0o170000;
const S_IFREG: u16 = 0o100000;
const S_IFDIR: u16 = 0o040000;
const S_IFLNK: u16 = 0o120000;

pub const EXTENT_FLAG_LZ4: u16 = 1 << 0;
pub const MANIFEST_FLAG_LZ4: u32 = 1 << 0;
pub const MANIFEST_FLAG_FALLBACK: u32 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ErofsFileType {
    Unknown = 0,
    RegularFile = 1,
    Directory = 2,
    Symlink = 7,
}

impl ErofsFileType {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::RegularFile,
            2 => Self::Directory,
            7 => Self::Symlink,
            _ => Self::Unknown,
        }
    }
}

/// One virtual-block-to-CAS-object extent in an [`OciErofsManifest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualBlkExtent {
    pub vblk_start: u32,
    pub vblk_count: u16,
    pub flags: u16,
    pub raw_len: u32,
    pub stored_len: u32,
    pub cas_hash: Hash,
}

impl VirtualBlkExtent {
    #[inline]
    pub const fn is_lz4(&self) -> bool {
        (self.flags & EXTENT_FLAG_LZ4) != 0
    }
}

/// Summary metrics reported after building an [`OciErofsManifest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OciIngestSummary {
    pub flags: u32,
    pub inode_count: u32,
    pub meta_blocks: u32,
    pub virtual_blocks: u32,
    pub unique_clusters: u32,
    pub dedup_clusters: u32,
    pub raw_data_bytes: u64,
    pub stored_data_bytes: u64,
    pub extent_count: u32,
}

/// Self-verifying `SOSOCI\0\x01` manifest encapsulating the prepended EROFS v1 metadata header
/// and the `VirtualBlk -> Lore CAS Hash` extent map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OciErofsManifest {
    pub summary: OciIngestSummary,
    pub extents: Vec<VirtualBlkExtent>,
    pub erofs_header: Vec<u8>,
}

struct DirBuildPlan {
    children: Vec<(Vec<u8>, ErofsFileType, String)>, // sorted by unsigned name bytes
    blocks_needed: usize,
    start_blk: u32,
}

fn pack_dir_blocks(entries: &[(Vec<u8>, u64, ErofsFileType)]) -> Vec<Vec<u8>> {
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    let mut idx = 0usize;
    while idx < entries.len() {
        let mut count = 0usize;
        let mut names_len = 0usize;
        while idx + count < entries.len() {
            let next_name_len = entries[idx + count].0.len();
            let needed = (count + 1) * EROFS_DIRENT_SIZE + names_len + next_name_len;
            if needed > EROFS_BLKSIZ && count > 0 {
                break;
            }
            names_len += next_name_len;
            count += 1;
        }
        let mut blk = vec![0u8; EROFS_BLKSIZ];
        let mut name_cursor = count * EROFS_DIRENT_SIZE;
        for (local_i, (name, nid, ftype)) in entries[idx..idx + count].iter().enumerate() {
            let d_off = local_i * EROFS_DIRENT_SIZE;
            blk[d_off..d_off + 8].copy_from_slice(&nid.to_le_bytes());
            blk[d_off + 8..d_off + 10].copy_from_slice(&(name_cursor as u16).to_le_bytes());
            blk[d_off + 10] = *ftype as u8;
            blk[d_off + 11] = 0;
            blk[name_cursor..name_cursor + name.len()].copy_from_slice(name);
            name_cursor += name.len();
        }
        blocks.push(blk);
        idx += count;
    }
    blocks
}

fn encode_compact_inode(
    dst: &mut [u8; 32],
    layout: u16,
    mode: u16,
    nlink: u16,
    size: u32,
    u_rawblk: u32,
    ino: u32,
) {
    dst.fill(0);
    // `i_format`: bits 0..1 = version (0 = compact), bits 1..4 = datalayout (`layout << 1`).
    let i_format = (layout & 0x7) << 1;
    dst[0..2].copy_from_slice(&i_format.to_le_bytes());
    dst[2..4].copy_from_slice(&0u16.to_le_bytes());
    dst[4..6].copy_from_slice(&mode.to_le_bytes());
    dst[6..8].copy_from_slice(&nlink.to_le_bytes());
    dst[8..12].copy_from_slice(&size.to_le_bytes());
    dst[12..16].copy_from_slice(&0u32.to_le_bytes());
    dst[16..20].copy_from_slice(&u_rawblk.to_le_bytes());
    dst[20..24].copy_from_slice(&ino.to_le_bytes());
}

impl OciStitcher {
    /// Synthesize the prepended EROFS v1 metadata header (`Block 0..meta_blocks`) and
    /// `VirtualBlkExtent` table into an immutable [`OciErofsManifest`].
    pub fn build_manifest(&self) -> Result<OciErofsManifest, OciError> {
        let _ = ErofsBlkConsts::CHECK;
        // 1. Assign 32-byte-aligned NIDs inside the metadata area starting at Block 1 (`meta_blkaddr = 1`).
        //    Symlinks pack their target bytes immediately after the 32-byte compact inode (`FLAT_INLINE`),
        //    padded up to the next 32-byte NID slot boundary.
        let mut nids: BTreeMap<String, u64> = BTreeMap::new();
        let mut inode_slot_cursor = 0u64;
        for (path, entry) in &self.entries {
            nids.insert(path.clone(), inode_slot_cursor);
            let extra_slots = match &entry.kind {
                StitchedKind::Symlink { target } => target.len().div_ceil(EROFS_INODE_SLOT_SIZE) as u64,
                _ => 0,
            };
            inode_slot_cursor += 1 + extra_slots;
        }
        let inode_area_bytes = (inode_slot_cursor as usize) * EROFS_INODE_SLOT_SIZE;
        let inode_blocks = inode_area_bytes.div_ceil(EROFS_BLKSIZ).max(1);
        let dir_blk_base = (1 + inode_blocks) as u32;

        // 2. Group direct children per directory and pre-plan 4 KiB directory blocks sorted by
        //    unsigned byte order of entry names (including `.` and `..`).
        let mut children_map: BTreeMap<String, Vec<(Vec<u8>, ErofsFileType, String)>> =
            BTreeMap::new();
        for path in self.entries.keys() {
            if path.is_empty() {
                children_map.entry(String::new()).or_default();
                continue;
            }
            let (parent, leaf) = match path.rsplit_once('/') {
                Some((p, l)) => (p, l),
                None => ("", path.as_str()),
            };
            let ftype = match self.entries[path].kind {
                StitchedKind::Dir => ErofsFileType::Directory,
                StitchedKind::Symlink { .. } => ErofsFileType::Symlink,
                StitchedKind::File { .. } => ErofsFileType::RegularFile,
            };
            children_map.entry(String::from(parent)).or_default().push((
                leaf.as_bytes().to_vec(),
                ftype,
                path.clone(),
            ));
            if ftype == ErofsFileType::Directory {
                children_map.entry(path.clone()).or_default();
            }
        }

        let mut dir_plans: BTreeMap<String, DirBuildPlan> = BTreeMap::new();
        let mut dir_blk_cursor = dir_blk_base;
        for (dir_path, mut kids) in children_map {
            let self_nid = nids[&dir_path];
            let parent_nid = if dir_path.is_empty() {
                self_nid
            } else {
                let p = dir_path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                nids[p]
            };
            let mut full_list: Vec<(Vec<u8>, u64, ErofsFileType)> = Vec::with_capacity(kids.len() + 2);
            full_list.push((b".".to_vec(), self_nid, ErofsFileType::Directory));
            full_list.push((b"..".to_vec(), parent_nid, ErofsFileType::Directory));
            for (name_b, ft, child_path) in &kids {
                full_list.push((name_b.clone(), nids[child_path], *ft));
            }
            full_list.sort_by(|a, b| a.0.as_slice().cmp(b.0.as_slice()));
            kids.sort_by(|a, b| a.0.as_slice().cmp(b.0.as_slice()));

            let packed = pack_dir_blocks(&full_list);
            let blocks_needed = packed.len().max(1);
            let start_blk = dir_blk_cursor;
            dir_blk_cursor = dir_blk_cursor
                .checked_add(blocks_needed as u32)
                .ok_or(OciError::QuotaExceeded("directory blocks"))?;
            dir_plans.insert(
                dir_path,
                DirBuildPlan {
                    children: kids,
                    blocks_needed,
                    start_blk,
                },
            );
        }

        let meta_blocks = dir_blk_cursor;

        // 3. Lay out virtual data blocks `[meta_blocks .. virtual_blocks)` and `VirtualBlkExtent`s.
        let mut vblk_cursor = meta_blocks;
        let mut file_first_vblk: BTreeMap<String, u32> = BTreeMap::new();
        let mut extents: Vec<VirtualBlkExtent> = Vec::new();
        let mut has_lz4_extent = false;

        for (path, entry) in &self.entries {
            if let StitchedKind::File { size, clusters } = &entry.kind {
                if *size == 0 || clusters.is_empty() {
                    file_first_vblk.insert(path.clone(), u32::MAX);
                    continue;
                }
                file_first_vblk.insert(path.clone(), vblk_cursor);
                for c in clusters {
                    if c.compressed {
                        has_lz4_extent = true;
                    }
                    extents.push(VirtualBlkExtent {
                        vblk_start: vblk_cursor,
                        vblk_count: c.vblk_count,
                        flags: if c.compressed { EXTENT_FLAG_LZ4 } else { 0 },
                        raw_len: c.raw_len,
                        stored_len: c.stored_len,
                        cas_hash: c.cas_hash,
                    });
                    vblk_cursor = vblk_cursor
                        .checked_add(u32::from(c.vblk_count))
                        .ok_or(OciError::QuotaExceeded("virtual blocks"))?;
                }
            }
        }

        // 4. Materialize `erofs_header` (`meta_blocks * 4096` bytes).
        let header_len = (meta_blocks as usize)
            .checked_mul(EROFS_BLKSIZ)
            .ok_or(OciError::QuotaExceeded("erofs header bytes"))?;
        let mut header = vec![0u8; header_len];

        // Write inodes into Blocks `1 .. 1 + inode_blocks`.
        let mut ino_num = 1u32;
        for (path, entry) in &self.entries {
            let nid = nids[path];
            let byte_off = EROFS_BLKSIZ + (nid as usize) * EROFS_INODE_SLOT_SIZE;
            let mut slot = [0u8; 32];
            match &entry.kind {
                StitchedKind::Dir => {
                    let plan = &dir_plans[path];
                    let dir_size = (plan.blocks_needed * EROFS_BLKSIZ) as u32;
                    let subdirs = plan
                        .children
                        .iter()
                        .filter(|(_, ft, _)| *ft == ErofsFileType::Directory)
                        .count();
                    let nlink = (2 + subdirs).min(u16::MAX as usize) as u16;
                    encode_compact_inode(
                        &mut slot,
                        EROFS_INODE_FLAT_PLAIN,
                        S_IFDIR | (entry.mode & 0o7777),
                        nlink,
                        dir_size,
                        plan.start_blk,
                        ino_num,
                    );
                    header[byte_off..byte_off + 32].copy_from_slice(&slot);
                }
                StitchedKind::Symlink { target } => {
                    let tb = target.as_bytes();
                    encode_compact_inode(
                        &mut slot,
                        EROFS_INODE_FLAT_INLINE,
                        S_IFLNK | 0o777,
                        1,
                        tb.len() as u32,
                        0,
                        ino_num,
                    );
                    header[byte_off..byte_off + 32].copy_from_slice(&slot);
                    header[byte_off + 32..byte_off + 32 + tb.len()].copy_from_slice(tb);
                }
                StitchedKind::File { size, .. } => {
                    let sz32 = u32::try_from(*size)
                        .map_err(|_| OciError::QuotaExceeded("compact inode 4GiB limit"))?;
                    encode_compact_inode(
                        &mut slot,
                        EROFS_INODE_FLAT_PLAIN,
                        S_IFREG | (entry.mode & 0o7777),
                        1,
                        sz32,
                        file_first_vblk[path],
                        ino_num,
                    );
                    header[byte_off..byte_off + 32].copy_from_slice(&slot);
                }
            }
            ino_num = ino_num.saturating_add(1);
        }

        // Write 4 KiB directory blocks into Blocks `dir_blk_base .. meta_blocks`.
        for (dir_path, plan) in &dir_plans {
            let self_nid = nids[dir_path];
            let parent_nid = if dir_path.is_empty() {
                self_nid
            } else {
                let p = dir_path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                nids[p]
            };
            let mut full_list: Vec<(Vec<u8>, u64, ErofsFileType)> =
                Vec::with_capacity(plan.children.len() + 2);
            full_list.push((b".".to_vec(), self_nid, ErofsFileType::Directory));
            full_list.push((b"..".to_vec(), parent_nid, ErofsFileType::Directory));
            for (name_b, ft, child_path) in &plan.children {
                full_list.push((name_b.clone(), nids[child_path], *ft));
            }
            full_list.sort_by(|a, b| a.0.as_slice().cmp(b.0.as_slice()));
            let packed = pack_dir_blocks(&full_list);
            for (i, blk) in packed.iter().enumerate() {
                let blk_off = (plan.start_blk as usize + i) * EROFS_BLKSIZ;
                header[blk_off..blk_off + EROFS_BLKSIZ].copy_from_slice(blk);
            }
        }

        // Write `erofs_super_block` at Block 0 + 1024.
        let root_nid = u16::try_from(nids[""])
            .map_err(|_| OciError::QuotaExceeded("root_nid exceeds u16"))?;
        let incompat = if has_lz4_extent {
            EROFS_FEATURE_INCOMPAT_BIG_PCLUSTER
        } else {
            0
        };
        let uuid_hash = *blake3::hash(&header[EROFS_BLKSIZ..]).as_bytes();
        {
            let sb = &mut header[EROFS_SUPER_OFFSET..EROFS_SUPER_OFFSET + 128];
            sb[0..4].copy_from_slice(&EROFS_SUPER_MAGIC_V1.to_le_bytes());
            sb[4..8].copy_from_slice(&0u32.to_le_bytes()); // checksum (optional unless COMPAT_SB_CHKSUM)
            sb[8..12].copy_from_slice(&0u32.to_le_bytes()); // feature_compat
            sb[12] = 12; // blkszbits = 12 (4096 B)
            sb[13] = 0; // sb_extslots
            sb[14..16].copy_from_slice(&root_nid.to_le_bytes());
            sb[16..24].copy_from_slice(&(self.entries.len() as u64).to_le_bytes()); // inos
            sb[24..32].copy_from_slice(&0u64.to_le_bytes()); // build_time
            sb[32..36].copy_from_slice(&0u32.to_le_bytes()); // build_time_nsec
            sb[36..40].copy_from_slice(&vblk_cursor.to_le_bytes()); // blocks
            sb[40..44].copy_from_slice(&1u32.to_le_bytes()); // meta_blkaddr = 1
            sb[44..48].copy_from_slice(&0u32.to_le_bytes()); // xattr_blkaddr
            sb[48..64].copy_from_slice(&uuid_hash[..16]); // uuid
            sb[64..74].copy_from_slice(b"sos-erofs\0"); // volume_name
            sb[80..84].copy_from_slice(&incompat.to_le_bytes()); // feature_incompat
        }

        let mut mflags = 0u32;
        if self.options.enable_lz4 {
            mflags |= MANIFEST_FLAG_LZ4;
        }
        if self.fallback_applied {
            mflags |= MANIFEST_FLAG_FALLBACK;
        }

        let summary = OciIngestSummary {
            flags: mflags,
            inode_count: self.entries.len() as u32,
            meta_blocks,
            virtual_blocks: vblk_cursor,
            unique_clusters: self.unique_clusters,
            dedup_clusters: self.dedup_clusters,
            raw_data_bytes: self.raw_data_bytes,
            stored_data_bytes: self.stored_data_bytes,
            extent_count: extents.len() as u32,
        };

        Ok(OciErofsManifest {
            summary,
            extents,
            erofs_header: header,
        })
    }
}

impl OciErofsManifest {
    /// Serialize into canonical self-authenticating `SOSOCI\0\x01` bytes (recognized by `lore-store` GC & sync).
    pub fn encode(&self) -> Vec<u8> {
        let total_len = OCI_MANIFEST_HEADER_LEN
            + self.extents.len() * OCI_EXTENT_WIRE_LEN
            + self.erofs_header.len()
            + OCI_MANIFEST_TAIL_MAC_LEN;
        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(&OCI_MANIFEST_MAGIC);
        out.extend_from_slice(&self.summary.flags.to_le_bytes());
        out.extend_from_slice(&self.summary.inode_count.to_le_bytes());
        out.extend_from_slice(&self.summary.virtual_blocks.to_le_bytes());
        out.extend_from_slice(&self.summary.meta_blocks.to_le_bytes());
        out.extend_from_slice(&self.summary.unique_clusters.to_le_bytes());
        out.extend_from_slice(&self.summary.dedup_clusters.to_le_bytes());
        out.extend_from_slice(&self.summary.raw_data_bytes.to_le_bytes());
        out.extend_from_slice(&self.summary.stored_data_bytes.to_le_bytes());
        out.extend_from_slice(&(self.extents.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.erofs_header.len() as u32).to_le_bytes());

        for ext in &self.extents {
            out.extend_from_slice(&ext.vblk_start.to_le_bytes());
            out.extend_from_slice(&ext.vblk_count.to_le_bytes());
            out.extend_from_slice(&ext.flags.to_le_bytes());
            out.extend_from_slice(&ext.raw_len.to_le_bytes());
            out.extend_from_slice(&ext.stored_len.to_le_bytes());
            out.extend_from_slice(ext.cas_hash.as_bytes());
        }
        out.extend_from_slice(&self.erofs_header);
        let mac = compute_oci_manifest_mac(&out);
        out.extend_from_slice(&mac);
        out
    }

    /// Decode and integrity-verify a `SOSOCI\0\x01` manifest.
    pub fn decode(raw: &[u8]) -> Result<Self, OciError> {
        let min_len = OCI_MANIFEST_HEADER_LEN + OCI_MANIFEST_TAIL_MAC_LEN;
        if raw.len() < min_len || raw[..8] != OCI_MANIFEST_MAGIC {
            return Err(OciError::CorruptManifest);
        }
        let body_len = raw.len() - OCI_MANIFEST_TAIL_MAC_LEN;
        if compute_oci_manifest_mac(&raw[..body_len]) != raw[body_len..] {
            return Err(OciError::CorruptManifest);
        }
        let flags = u32::from_le_bytes(raw[8..12].try_into().unwrap());
        let inode_count = u32::from_le_bytes(raw[12..16].try_into().unwrap());
        let virtual_blocks = u32::from_le_bytes(raw[16..20].try_into().unwrap());
        let meta_blocks = u32::from_le_bytes(raw[20..24].try_into().unwrap());
        let unique_clusters = u32::from_le_bytes(raw[24..28].try_into().unwrap());
        let dedup_clusters = u32::from_le_bytes(raw[28..32].try_into().unwrap());
        let raw_data_bytes = u64::from_le_bytes(raw[32..40].try_into().unwrap());
        let stored_data_bytes = u64::from_le_bytes(raw[40..48].try_into().unwrap());
        let extent_count = u32::from_le_bytes(raw[48..52].try_into().unwrap()) as usize;
        let erofs_header_len = u32::from_le_bytes(raw[52..56].try_into().unwrap()) as usize;

        let extents_bytes = extent_count
            .checked_mul(OCI_EXTENT_WIRE_LEN)
            .ok_or(OciError::CorruptManifest)?;
        let hdr_start = OCI_MANIFEST_HEADER_LEN
            .checked_add(extents_bytes)
            .ok_or(OciError::CorruptManifest)?;
        if hdr_start.checked_add(erofs_header_len) != Some(body_len)
            || erofs_header_len != (meta_blocks as usize).saturating_mul(EROFS_BLKSIZ)
            || erofs_header_len < EROFS_BLKSIZ
        {
            return Err(OciError::CorruptManifest);
        }

        let mut extents = Vec::with_capacity(extent_count);
        for i in 0..extent_count {
            let off = OCI_MANIFEST_HEADER_LEN + i * OCI_EXTENT_WIRE_LEN;
            let mut h = [0u8; 32];
            h.copy_from_slice(&raw[off + 16..off + 48]);
            extents.push(VirtualBlkExtent {
                vblk_start: u32::from_le_bytes(raw[off..off + 4].try_into().unwrap()),
                vblk_count: u16::from_le_bytes(raw[off + 4..off + 6].try_into().unwrap()),
                flags: u16::from_le_bytes(raw[off + 6..off + 8].try_into().unwrap()),
                raw_len: u32::from_le_bytes(raw[off + 8..off + 12].try_into().unwrap()),
                stored_len: u32::from_le_bytes(raw[off + 12..off + 16].try_into().unwrap()),
                cas_hash: Hash::from(h),
            });
        }

        let erofs_header = raw[hdr_start..body_len].to_vec();
        // Verify embedded EROFS v1 superblock magic & blkszbits.
        let sb_magic = u32::from_le_bytes(
            erofs_header[EROFS_SUPER_OFFSET..EROFS_SUPER_OFFSET + 4]
                .try_into()
                .unwrap(),
        );
        if sb_magic != EROFS_SUPER_MAGIC_V1 || erofs_header[EROFS_SUPER_OFFSET + 12] != 12 {
            return Err(OciError::CorruptManifest);
        }

        Ok(Self {
            summary: OciIngestSummary {
                flags,
                inode_count,
                meta_blocks,
                virtual_blocks,
                unique_clusters,
                dedup_clusters,
                raw_data_bytes,
                stored_data_bytes,
                extent_count: extent_count as u32,
            },
            extents,
            erofs_header,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DecodedCompactInode {
    pub datalayout: u16,
    pub mode: u16,
    pub nlink: u16,
    pub size: u32,
    pub u_rawblk: u32,
    pub ino: u32,
}

impl DecodedCompactInode {
    pub fn file_type(&self) -> ErofsFileType {
        match self.mode & S_IFMT {
            S_IFREG => ErofsFileType::RegularFile,
            S_IFDIR => ErofsFileType::Directory,
            S_IFLNK => ErofsFileType::Symlink,
            _ => ErofsFileType::Unknown,
        }
    }
}

/// Zero-copy EROFS v1 metadata reader & sparse virtual-block checkout engine.
pub struct ErofsReader<'a> {
    manifest: &'a OciErofsManifest,
    meta_blkaddr: u32,
    root_nid: u64,
}

impl<'a> ErofsReader<'a> {
    pub fn new(manifest: &'a OciErofsManifest) -> Result<Self, OciError> {
        let hdr = &manifest.erofs_header;
        if hdr.len() < EROFS_BLKSIZ {
            return Err(OciError::CorruptManifest);
        }
        let sb = &hdr[EROFS_SUPER_OFFSET..EROFS_SUPER_OFFSET + 128];
        let magic = u32::from_le_bytes(sb[0..4].try_into().unwrap());
        if magic != EROFS_SUPER_MAGIC_V1 || sb[12] != 12 {
            return Err(OciError::CorruptManifest);
        }
        let root_nid = u64::from(u16::from_le_bytes(sb[14..16].try_into().unwrap()));
        let meta_blkaddr = u32::from_le_bytes(sb[40..44].try_into().unwrap());
        Ok(Self {
            manifest,
            meta_blkaddr,
            root_nid,
        })
    }

    #[inline]
    pub fn root_nid(&self) -> u64 {
        self.root_nid
    }

    fn inode_offset(&self, nid: u64) -> Result<usize, OciError> {
        let base = (self.meta_blkaddr as usize)
            .checked_mul(EROFS_BLKSIZ)
            .ok_or(OciError::CorruptManifest)?;
        let off = (nid as usize)
            .checked_mul(EROFS_INODE_SLOT_SIZE)
            .and_then(|o| base.checked_add(o))
            .ok_or(OciError::CorruptManifest)?;
        if off + EROFS_INODE_SLOT_SIZE > self.manifest.erofs_header.len() {
            return Err(OciError::CorruptManifest);
        }
        Ok(off)
    }

    pub fn read_inode(&self, nid: u64) -> Result<DecodedCompactInode, OciError> {
        let off = self.inode_offset(nid)?;
        let raw = &self.manifest.erofs_header[off..off + 32];
        let i_format = u16::from_le_bytes(raw[0..2].try_into().unwrap());
        if (i_format & 1) != 0 {
            return Err(OciError::CorruptManifest);
        }
        Ok(DecodedCompactInode {
            datalayout: (i_format >> 1) & 0x7,
            mode: u16::from_le_bytes(raw[4..6].try_into().unwrap()),
            nlink: u16::from_le_bytes(raw[6..8].try_into().unwrap()),
            size: u32::from_le_bytes(raw[8..12].try_into().unwrap()),
            u_rawblk: u32::from_le_bytes(raw[16..20].try_into().unwrap()),
            ino: u32::from_le_bytes(raw[20..24].try_into().unwrap()),
        })
    }

    pub fn read_symlink_target(&self, nid: u64) -> Result<String, OciError> {
        let ino = self.read_inode(nid)?;
        if ino.file_type() != ErofsFileType::Symlink || ino.datalayout != EROFS_INODE_FLAT_INLINE {
            return Err(OciError::NotFound);
        }
        let off = self.inode_offset(nid)? + 32;
        let end = off
            .checked_add(ino.size as usize)
            .ok_or(OciError::CorruptManifest)?;
        let bytes = self
            .manifest
            .erofs_header
            .get(off..end)
            .ok_or(OciError::CorruptManifest)?;
        core::str::from_utf8(bytes)
            .map(String::from)
            .map_err(|_| OciError::CorruptManifest)
    }

    fn dirent_at(blk: &[u8], count: usize, idx: usize, data_end: usize) -> Result<(&[u8], u64, ErofsFileType), OciError> {
        let d_off = idx * EROFS_DIRENT_SIZE;
        let nid = u64::from_le_bytes(blk[d_off..d_off + 8].try_into().unwrap());
        let name_start = u16::from_le_bytes(blk[d_off + 8..d_off + 10].try_into().unwrap()) as usize;
        let ft = ErofsFileType::from_u8(blk[d_off + 10]);
        let name_end = if idx + 1 < count {
            let next_off = (idx + 1) * EROFS_DIRENT_SIZE;
            u16::from_le_bytes(blk[next_off + 8..next_off + 10].try_into().unwrap()) as usize
        } else {
            // Trim trailing zero padding in the 4 KiB directory block.
            let mut end = data_end;
            while end > name_start && blk[end - 1] == 0 {
                end -= 1;
            }
            end
        };
        if name_start > name_end || name_end > blk.len() {
            return Err(OciError::CorruptManifest);
        }
        Ok((&blk[name_start..name_end], nid, ft))
    }

    /// $O(\log N)$ binary search inside raw 4 KiB EROFS v1 directory blocks (`erofs_namei`).
    fn lookup_in_dir(&self, dir_nid: u64, target_name: &[u8]) -> Result<Option<(u64, ErofsFileType)>, OciError> {
        let ino = self.read_inode(dir_nid)?;
        if ino.file_type() != ErofsFileType::Directory || ino.size == 0 {
            return Err(OciError::NotADirectory);
        }
        let nblks = (ino.size as usize).div_ceil(EROFS_BLKSIZ);
        for bi in 0..nblks {
            let blk_off = ((ino.u_rawblk as usize) + bi)
                .checked_mul(EROFS_BLKSIZ)
                .ok_or(OciError::CorruptManifest)?;
            let blk = self
                .manifest
                .erofs_header
                .get(blk_off..blk_off + EROFS_BLKSIZ)
                .ok_or(OciError::CorruptManifest)?;
            let first_nameoff = u16::from_le_bytes(blk[8..10].try_into().unwrap()) as usize;
            if first_nameoff < EROFS_DIRENT_SIZE
                || first_nameoff > EROFS_BLKSIZ
                || first_nameoff % EROFS_DIRENT_SIZE != 0
            {
                return Err(OciError::CorruptManifest);
            }
            let count = first_nameoff / EROFS_DIRENT_SIZE;
            let mut lo = 0usize;
            let mut hi = count;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let (name, nid, ft) = Self::dirent_at(blk, count, mid, EROFS_BLKSIZ)?;
                match name.cmp(target_name) {
                    Ordering::Equal => return Ok(Some((nid, ft))),
                    Ordering::Less => lo = mid + 1,
                    Ordering::Greater => hi = mid,
                }
            }
        }
        Ok(None)
    }

    /// Walk `guest_path` from `root_nid`, following symlinks up to `MAX_SYMLINK_HOPS`.
    pub fn lookup_path(&self, guest_path: &str) -> Result<(u64, DecodedCompactInode), OciError> {
        let norm = normalize_tar_path(guest_path, 255)?;
        let mut cur_path = norm;
        let mut hops = 0usize;

        'restart: loop {
            if cur_path.is_empty() {
                return Ok((self.root_nid, self.read_inode(self.root_nid)?));
            }
            let comps: Vec<&str> = cur_path.split('/').collect();
            let mut dir_nid = self.root_nid;
            let mut traversed = String::new();

            for (idx, &comp) in comps.iter().enumerate() {
                let Some((child_nid, ft)) = self.lookup_in_dir(dir_nid, comp.as_bytes())? else {
                    return Err(OciError::NotFound);
                };
                if ft == ErofsFileType::Symlink {
                    hops += 1;
                    if hops > MAX_SYMLINK_HOPS {
                        return Err(OciError::SymlinkLoop);
                    }
                    let link_target = self.read_symlink_target(child_nid)?;
                    let resolved_prefix =
                        OciStitcher::resolve_rel_against(&traversed, &link_target, 255)?;
                    if idx + 1 < comps.len() {
                        let tail = comps[idx + 1..].join("/");
                        cur_path = if resolved_prefix.is_empty() {
                            tail
                        } else {
                            alloc::format!("{resolved_prefix}/{tail}")
                        };
                    } else {
                        cur_path = resolved_prefix;
                    }
                    continue 'restart;
                }
                if idx + 1 == comps.len() {
                    return Ok((child_nid, self.read_inode(child_nid)?));
                }
                if ft != ErofsFileType::Directory {
                    return Err(OciError::NotADirectory);
                }
                if !traversed.is_empty() {
                    traversed.push('/');
                }
                traversed.push_str(comp);
                dir_nid = child_nid;
            }
            return Err(OciError::NotFound);
        }
    }

    /// List directory entries `(name, file_type, nid)` excluding `.` and `..`.
    pub fn read_dir(&self, guest_path: &str) -> Result<Vec<(String, ErofsFileType, u64)>, OciError> {
        let (_, ino) = self.lookup_path(guest_path)?;
        if ino.file_type() != ErofsFileType::Directory {
            return Err(OciError::NotADirectory);
        }
        let nblks = (ino.size as usize).div_ceil(EROFS_BLKSIZ);
        let mut out = Vec::new();
        for bi in 0..nblks {
            let blk_off = ((ino.u_rawblk as usize) + bi) * EROFS_BLKSIZ;
            let blk = &self.manifest.erofs_header[blk_off..blk_off + EROFS_BLKSIZ];
            let first_nameoff = u16::from_le_bytes(blk[8..10].try_into().unwrap()) as usize;
            let count = first_nameoff / EROFS_DIRENT_SIZE;
            for idx in 0..count {
                let (name, nid, ft) = Self::dirent_at(blk, count, idx, EROFS_BLKSIZ)?;
                if name == b"." || name == b".." {
                    continue;
                }
                let s = core::str::from_utf8(name).map_err(|_| OciError::CorruptManifest)?;
                out.push((String::from(s), ft, nid));
            }
        }
        Ok(out)
    }

    /// Sparsely read `[offset .. offset + out.len())` of a regular file from `store`,
    /// fetching ONLY the CAS extents overlapping the requested byte range!
    /// Returns `(bytes_copied, total_file_size)`.
    pub fn read_file_at<S: CasClusterStore>(
        &self,
        guest_path: &str,
        offset: u64,
        out: &mut [u8],
        store: &S,
    ) -> Result<(usize, u64), OciError> {
        let (_, ino) = self.lookup_path(guest_path)?;
        if ino.file_type() != ErofsFileType::RegularFile {
            return Err(OciError::IsADirectory);
        }
        let total = u64::from(ino.size);
        if total == 0 || offset >= total || out.is_empty() {
            return Ok((0, total));
        }
        let size = ino.size as usize;
        let start_byte = offset as usize;
        let end_byte = start_byte.saturating_add(out.len()).min(size);
        let need_vblks = size.div_ceil(EROFS_BLKSIZ) as u32;
        let file_vblk_start = ino.u_rawblk;
        let _ = file_vblk_start
            .checked_add(need_vblks)
            .ok_or(OciError::CorruptManifest)?;

        let first_rel_blk = (start_byte / EROFS_BLKSIZ) as u32;
        let last_rel_blk = ((end_byte - 1) / EROFS_BLKSIZ) as u32;
        let mut cursor = file_vblk_start + first_rel_blk;
        let stop_vblk = file_vblk_start + last_rel_blk;
        let mut copied = 0usize;

        while cursor <= stop_vblk && start_byte + copied < end_byte {
            let idx = self
                .manifest
                .extents
                .binary_search_by(|ext| {
                    let ext_end = ext.vblk_start + u32::from(ext.vblk_count);
                    if ext_end <= cursor {
                        Ordering::Less
                    } else if ext.vblk_start > cursor {
                        Ordering::Greater
                    } else {
                        Ordering::Equal
                    }
                })
                .map_err(|_| OciError::CorruptManifest)?;
            let ext = &self.manifest.extents[idx];
            if ext.vblk_start < file_vblk_start {
                return Err(OciError::CorruptManifest);
            }
            let stored = store.get_cluster(&ext.cas_hash)?;
            if stored.len() != ext.stored_len as usize {
                return Err(OciError::CorruptManifest);
            }
            let raw = if ext.is_lz4() {
                decompress_block(&stored, ext.raw_len as usize)?
            } else {
                if stored.len() != ext.raw_len as usize {
                    return Err(OciError::CorruptManifest);
                }
                stored
            };
            let ext_file_off = ((ext.vblk_start - file_vblk_start) as usize) * EROFS_BLKSIZ;
            let cur_file_off = start_byte + copied;
            if cur_file_off < ext_file_off || cur_file_off >= ext_file_off + raw.len() {
                return Err(OciError::CorruptManifest);
            }
            let slice_off = cur_file_off - ext_file_off;
            let avail = raw.len() - slice_off;
            let take = avail.min(end_byte - cur_file_off);
            out[copied..copied + take].copy_from_slice(&raw[slice_off..slice_off + take]);
            copied += take;
            cursor = ext.vblk_start + u32::from(ext.vblk_count);
        }
        Ok((copied, total))
    }

    /// Sparsely materialize a single regular file from `store`, fetching ONLY the CAS extents
    /// covering that file's virtual blocks (`[u_rawblk .. u_rawblk + ceil(size/4096))`)!
    pub fn read_file_sparse<S: CasClusterStore>(
        &self,
        guest_path: &str,
        store: &S,
    ) -> Result<Vec<u8>, OciError> {
        let (_, ino) = self.lookup_path(guest_path)?;
        if ino.file_type() != ErofsFileType::RegularFile {
            return Err(OciError::IsADirectory);
        }
        let mut out = vec![0u8; ino.size as usize];
        let (got, _) = self.read_file_at(guest_path, 0, &mut out, store)?;
        if got != out.len() {
            return Err(OciError::CorruptManifest);
        }
        Ok(out)
    }
}
