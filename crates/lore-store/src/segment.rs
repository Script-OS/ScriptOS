//! Sector-backed crash-safe dual-arena append log for one repository (`LOREseg1`).
//!
//! Layout:
//! - Sectors `0` and `1`: alternating BLAKE3-checksummed [`RootHeader`] slots (Root A / Root B).
//! - Sectors `2..total_sectors`:
//!   - Every v2 [`RootHeader`] stores explicit `[arena_start, arena_end)` bounds so the volume
//!     never assumes a fixed capacity and can grow dynamically on demand (both offline by resizing
//!     the backing image and online at runtime via [`SegmentBackend::sync_capacity`]).
//!   - When `(total_sectors - 2) / 2 >= MIN_ARENA_SECTORS` (34+ sectors), balanced ping-pong
//!     arenas are `[2, mid)` (Arena `0`) and `[mid, total_sectors)` (Arena `1`), where
//!     `mid = 2 + (total_sectors - 2) / 2`.
//!   - Tiny volumes (`3..34` sectors) operate in single-arena mode `[2, total_sectors)`.
//!
//! Compaction writes all live objects and latest metadata sequentially into a destination region
//! `[dst_start, dst_end)` strictly disjoint from the active live region `[arena_start, next_sector)`,
//! then atomically commits the alternate root sector with `generation + 1`. Any power loss before
//! the root sector lands recovers 100% of pre-compaction state; any reopen after the root sector
//! lands switches cleanly to the compacted arena. Fully backwards-compatible with legacy
//! `LOREseg1` v1 roots (`generation == 0`, `arena_start == 0`, `arena_end == 0`).

use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::cell::Cell;

use crate::backend::CompactSnapshot;
use crate::{
    BackendError, BackendStats, BranchTip, GcStats, Hash, Repo, StoreBackend, SyncClass,
    VolumeUsage,
};

/// Segment append-log record kind discriminant (wire-encoded as `u32` LE in sector header `[0..4]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordKind {
    Object = 1,
    Branch = 2,
    Packages = 3,
    BranchDelete = 4,
    SyncMarker = 5,
    Policy = 6,
    Blueprint = 7,
    DynPackages = 8,
}

/// Numeric discriminant for `RecordKind::Policy` in `LOREseg1` append-log records.
pub const RECORD_POLICY: u8 = RecordKind::Policy as u8;
/// Numeric discriminant for `RecordKind::Blueprint` in `LOREseg1` append-log records (`ADR-T8`).
pub const RECORD_BLUEPRINT: u8 = RecordKind::Blueprint as u8;
/// Numeric discriminant for `RecordKind::DynPackages` in `LOREseg1` append-log records.
pub const RECORD_DYN_PACKAGES: u8 = RecordKind::DynPackages as u8;

/// Minimum sectors per arena required to enable dual-arena ping-pong compaction.
pub const MIN_ARENA_SECTORS: u64 = 16;

const MAGIC: &[u8; 8] = b"LOREseg1";
const TAIL_DOMAIN: &[u8; 8] = b"LOREtail";
const FIRST: u64 = 2;
const OBJECT: u32 = RecordKind::Object as u32;
const BRANCH: u32 = RecordKind::Branch as u32;
const PACKAGES: u32 = RecordKind::Packages as u32;
const BRANCH_DELETE: u32 = RecordKind::BranchDelete as u32;
const SYNC_MARKER: u32 = RecordKind::SyncMarker as u32;
const POLICY: u32 = RecordKind::Policy as u32;
const BLUEPRINT: u32 = RecordKind::Blueprint as u32;
const DYN_PACKAGES: u32 = RecordKind::DynPackages as u32;
// kind + length + object/revision address + record digest; small records fit one sector.
const HEADER: usize = 72;
const INVALID: BackendError = BackendError::new("invalid Lore segment");
const FULL: BackendError = BackendError::NoSpace;

/// Decoded contents of a 512-byte BLAKE3-checksummed root sector (Sector 0 or Sector 1).
///
/// Backwards-compatible with legacy v1 roots (`generation == 0`, `arena_start == 0` -> `2`,
/// `arena_end == 0` -> resolved from volume capacity, `arena_id == 0`, `tail_digest == [0; 32]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootHeader {
    /// Monotonically increasing publication counter (`0` = legacy v1, `>= 1` = dual-arena v2).
    pub generation: u64,
    /// First data sector LBA of the active arena (inclusive).
    pub arena_start: u64,
    /// Exclusive end sector LBA of the active arena.
    pub arena_end: u64,
    /// Exclusive end sector LBA of published records (`arena_start <= next_sector <= arena_end`).
    pub next_sector: u64,
    /// Active ping-pong arena index (`0` or `1`).
    pub arena_id: u8,
    /// Running BLAKE3 chain digest over all record digests in `[arena_start, next_sector)`.
    pub tail_digest: [u8; 32],
}

/// An exclusive range of 512-byte sectors. A successful write is durable and
/// ordered before later writes. The last in-flight write may tear on interruption.
pub trait SectorIo {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError>;
    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError>;
    fn sectors(&self) -> u64;
}

pub struct SegmentBackend<I> {
    io: I,
    total_sectors: u64,
    dual_arena: bool,
    active_arena: u8,
    arena_start: u64,
    arena_end: u64,
    end: u64,
    generation: u64,
    tail_digest: [u8; 32],
    root_slot: Option<u64>,
    objects: Vec<(Hash, u64)>,
    packages: Option<Vec<Hash>>,
    policy: Option<Vec<u8>>,
    blueprint: Option<Vec<u8>>,
    dyn_packages: Option<Vec<u8>>,
    stats: BackendStats,
    gets: Cell<u64>,
}

const fn balanced_midpoint(total_sectors: u64) -> u64 {
    FIRST + (total_sectors - FIRST) / 2
}

fn chain_tail_digest(prev: &[u8; 32], record_digest: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(TAIL_DOMAIN);
    hasher.update(prev);
    hasher.update(record_digest);
    *hasher.finalize().as_bytes()
}

fn encode_root(header: &RootHeader) -> [u8; 512] {
    let mut buf = [0u8; 512];
    buf[..8].copy_from_slice(MAGIC);
    buf[8..16].copy_from_slice(&header.next_sector.to_le_bytes());
    buf[16..24].copy_from_slice(&header.generation.to_le_bytes());
    buf[24..32].copy_from_slice(&header.arena_start.to_le_bytes());
    buf[32] = header.arena_id;
    // [33..40] reserved zeros
    buf[40..72].copy_from_slice(&header.tail_digest);
    buf[72..80].copy_from_slice(&header.arena_end.to_le_bytes());
    // [80..480] reserved zeros
    let digest = blake3::hash(&buf[..480]);
    buf[480..].copy_from_slice(digest.as_bytes());
    buf
}

fn decode_root(buf: &[u8; 512]) -> Option<RootHeader> {
    if &buf[..8] != MAGIC || buf[480..] != *blake3::hash(&buf[..480]).as_bytes() {
        return None;
    }
    if buf[33..40].iter().any(|&b| b != 0) || buf[80..480].iter().any(|&b| b != 0) {
        return None;
    }
    let next_sector = u64::from_le_bytes(buf[8..16].try_into().unwrap());
    let generation = u64::from_le_bytes(buf[16..24].try_into().unwrap());
    let raw_start = u64::from_le_bytes(buf[24..32].try_into().unwrap());
    let arena_id = buf[32];
    if arena_id > 1 {
        return None;
    }
    let mut tail_digest = [0u8; 32];
    tail_digest.copy_from_slice(&buf[40..72]);
    let raw_end = u64::from_le_bytes(buf[72..80].try_into().unwrap());

    if generation == 0 {
        // Legacy v1 root format: only `magic`, `next_sector` (`end`), and `checksum` were populated.
        if raw_start != 0 || raw_end != 0 || arena_id != 0 || tail_digest != [0u8; 32] {
            return None;
        }
        return Some(RootHeader {
            generation: 0,
            arena_start: FIRST,
            arena_end: 0,
            next_sector,
            arena_id: 0,
            tail_digest,
        });
    }

    if raw_start < FIRST || next_sector < raw_start || raw_end < next_sector {
        return None;
    }
    Some(RootHeader {
        generation,
        arena_start: raw_start,
        arena_end: raw_end,
        next_sector,
        arena_id,
        tail_digest,
    })
}

/// Choose a compaction destination `(dst_arena_id, dst_start, dst_end)` against the
/// current `total_sectors` that is **strictly disjoint** from `[active_start, active_next)`.
///
/// Rebalances cleanly onto `[2, new_mid)` / `[new_mid, total_sectors)` after volume expansion;
/// if the active region straddles `new_mid`, selects whichever strictly disjoint free region
/// outside `[active_start, active_next)` is larger so the subsequent compaction rebalances.
fn select_compaction_target(
    total_sectors: u64,
    active_start: u64,
    active_next: u64,
) -> Option<(u8, u64, u64)> {
    let usable = total_sectors.checked_sub(FIRST)?;
    if usable / 2 < MIN_ARENA_SECTORS {
        return None;
    }
    let new_mid = balanced_midpoint(total_sectors);
    let candidate = if active_next <= new_mid {
        (1u8, new_mid, total_sectors)
    } else if active_start >= new_mid {
        (0u8, FIRST, new_mid)
    } else {
        // Active region straddles `new_mid` right after a dynamic resize:
        // pick the larger contiguous free region strictly outside `[active_start, active_next)`.
        let below_len = active_start.saturating_sub(FIRST);
        let above_len = total_sectors.saturating_sub(active_next);
        if below_len == 0 && above_len == 0 {
            return None;
        }
        if below_len >= above_len {
            (0u8, FIRST, active_start)
        } else {
            (1u8, active_next, total_sectors)
        }
    };

    let (_, dst_start, dst_end) = candidate;
    // Hard crash-safety invariant: destination MUST be strictly disjoint from active live data.
    if dst_start < FIRST
        || dst_end > total_sectors
        || dst_start >= dst_end
        || !(dst_end <= active_start || dst_start >= active_next)
    {
        return None;
    }
    Some(candidate)
}

fn record_len(sector: &[u8; 512]) -> usize {
    u32::from_le_bytes(sector[4..8].try_into().unwrap()) as usize
}

fn record_sectors(len: usize) -> u64 {
    (HEADER as u64 + len as u64).div_ceil(512)
}

fn address(bytes: &[u8]) -> Hash {
    Hash::from(<[u8; 32]>::try_from(bytes).unwrap())
}

/// Write one checksummed record sequentially starting at `start`, checking `next <= limit`.
/// Returns `(next_lba, record_digest)` without touching either root sector.
fn write_record_sectors<I: SectorIo>(
    io: &I,
    start: u64,
    limit: u64,
    kind: u32,
    key: Hash,
    data: &[u8],
) -> Result<(u64, [u8; 32]), BackendError> {
    let len = u32::try_from(data.len()).map_err(|_| FULL)?;
    let end = start
        .checked_add(record_sectors(data.len()))
        .filter(|&n| n <= limit)
        .ok_or(FULL)?;
    let mut sector = [0u8; 512];
    sector[..4].copy_from_slice(&kind.to_le_bytes());
    sector[4..8].copy_from_slice(&len.to_le_bytes());
    sector[8..40].copy_from_slice(key.as_bytes());
    let digest = *blake3::Hasher::new()
        .update(&sector[..40])
        .update(data)
        .finalize()
        .as_bytes();
    sector[40..HEADER].copy_from_slice(&digest);
    let head = data.len().min(512 - HEADER);
    sector[HEADER..HEADER + head].copy_from_slice(&data[..head]);
    io.write(start, &sector)?;
    for (i, chunk) in data[head..].chunks(512).enumerate() {
        sector[..chunk.len()].copy_from_slice(chunk);
        sector[chunk.len()..].fill(0);
        io.write(start + 1 + i as u64, &sector)?;
    }
    Ok((end, digest))
}

impl<I: SectorIo> Repo<SegmentBackend<I>> {
    /// Open the last published index, or initialize an empty sector range.
    pub fn open(io: I) -> Result<Self, BackendError> {
        let capacity = io.sectors();
        if capacity < FIRST + 1 {
            return Err(FULL);
        }
        let usable = capacity - FIRST;
        let dual_arena_possible = usable / 2 >= MIN_ARENA_SECTORS;
        let mid = balanced_midpoint(capacity);

        let mut sector = [0u8; 512];
        let mut root: Option<(RootHeader, u64)> = None;
        let mut blank = true;
        for slot in 0..FIRST {
            io.read(slot, &mut sector)?;
            blank &= sector.iter().all(|&b| b == 0);
            if let Some(mut hdr) = decode_root(&sector) {
                if hdr.generation == 0 {
                    // Legacy v1 root: validate `next_sector` and resolve `arena_end`.
                    if !(FIRST..=capacity).contains(&hdr.next_sector) {
                        return Err(INVALID);
                    }
                    hdr.arena_end = if dual_arena_possible && hdr.next_sector <= mid {
                        mid
                    } else {
                        capacity
                    };
                } else {
                    // Explicit v2 bounds: allows offline growth (`hdr.arena_end <= capacity`)
                    // while still strictly rejecting truncated or out-of-range media.
                    if hdr.arena_start < FIRST
                        || hdr.next_sector < hdr.arena_start
                        || hdr.arena_end < hdr.next_sector
                        || hdr.arena_end > capacity
                    {
                        return Err(INVALID);
                    }
                }

                let key = (hdr.generation, hdr.next_sector);
                if root.is_none_or(|(prev, _)| key > (prev.generation, prev.next_sector)) {
                    root = Some((hdr, slot));
                }
            }
        }

        let (hdr, root_slot) = match root {
            Some(found) => found,
            None if blank => {
                let initial_end = if dual_arena_possible { mid } else { capacity };
                let initial = RootHeader {
                    generation: 1,
                    arena_start: FIRST,
                    arena_end: initial_end,
                    next_sector: FIRST,
                    arena_id: 0,
                    tail_digest: [0u8; 32],
                };
                io.write(0, &encode_root(&initial))?;
                (initial, 0)
            }
            None => return Err(INVALID),
        };

        // Adopt offline volume expansion cleanly:
        // - Upper arena (`arena_id == 1`) immediately extends its tail bound to `capacity`.
        // - A tiny single-arena disk grown to dual-arena size extends Arena 0 up to `mid`
        //   (preserving `[mid, capacity)` for Arena 1).
        let mut effective_arena_end = hdr.arena_end;
        if capacity > hdr.arena_end {
            if !dual_arena_possible || hdr.arena_id == 1 {
                effective_arena_end = capacity;
            } else if hdr.arena_start == FIRST && hdr.arena_end < FIRST + 2 * MIN_ARENA_SECTORS {
                effective_arena_end = hdr.next_sector.max(mid);
            }
        }

        let mut repo = Repo::new(SegmentBackend {
            io,
            total_sectors: capacity,
            dual_arena: dual_arena_possible,
            active_arena: hdr.arena_id,
            arena_start: hdr.arena_start,
            arena_end: effective_arena_end,
            end: hdr.next_sector,
            generation: hdr.generation,
            tail_digest: [0u8; 32],
            root_slot: Some(root_slot),
            objects: Vec::new(),
            packages: None,
            policy: None,
            blueprint: None,
            dyn_packages: None,
            stats: BackendStats::default(),
            gets: Cell::new(0),
        });

        let mut lba = hdr.arena_start;
        let mut computed_tail = [0u8; 32];
        while lba < hdr.next_sector {
            repo.backend.io.read(lba, &mut sector)?;
            let kind = u32::from_le_bytes(sector[..4].try_into().unwrap());
            let key = address(&sector[8..40]);
            let len = record_len(&sector);
            let next = lba
                .checked_add(record_sectors(len))
                .filter(|&n| n <= hdr.next_sector)
                .ok_or(INVALID)?;
            let mut data = Vec::new();
            match kind {
                OBJECT => {
                    repo.backend.read_payload(lba, &sector, None)?;
                    let slot = repo.backend.object_slot(&key).err().ok_or(INVALID)?;
                    repo.backend.reserve_index_entry()?;
                    repo.backend.objects.insert(slot, (key, lba));
                    repo.backend.stats.objects += 1;
                    repo.backend.stats.bytes += len as u64;
                }
                BRANCH => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    let name = core::str::from_utf8(data.get(41..).ok_or(INVALID)?)
                        .map_err(|_| INVALID)?;
                    let tip = BranchTip {
                        revision: key,
                        seq: u64::from_le_bytes(data[1..9].try_into().unwrap()),
                        fs_root: address(&data[9..41]),
                    };
                    let exists = |h: Hash| h.is_zero() || repo.backend.object_slot(&h).is_ok();
                    if data[0] > 1
                        || (data[0] != 0
                            && (name.starts_with(crate::TRASH_PREFIX)
                                || name.starts_with(crate::SHADOW_PREFIX)))
                        || !exists(key)
                        || !exists(tip.fs_root)
                    {
                        return Err(INVALID);
                    }
                    repo.recover_branch(name, tip, data[0] != 0);
                }
                PACKAGES => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    if len % 32 != 0 {
                        return Err(INVALID);
                    }
                    repo.backend.packages = Some(data.chunks_exact(32).map(address).collect());
                }
                BRANCH_DELETE => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    let name = core::str::from_utf8(&data).map_err(|_| INVALID)?;
                    if name.is_empty() || !repo.recover_delete_branch(name) {
                        return Err(INVALID);
                    }
                }
                SYNC_MARKER => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    let (&class_byte, path_bytes) = data.split_first().ok_or(INVALID)?;
                    let class = SyncClass::from_u8(class_byte).ok_or(INVALID)?;
                    let path = core::str::from_utf8(path_bytes).map_err(|_| INVALID)?;
                    if !repo.recover_sync_marker(path, class) {
                        return Err(INVALID);
                    }
                }
                POLICY => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    if !repo.recover_policy(&data) {
                        return Err(INVALID);
                    }
                    repo.backend.policy = Some(data);
                }
                BLUEPRINT => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    if data.is_empty() {
                        repo.recover_clear_blueprint();
                        repo.backend.blueprint = None;
                    } else {
                        if !repo.recover_blueprint(&data) {
                            return Err(INVALID);
                        }
                        repo.backend.blueprint = Some(data);
                    }
                }
                DYN_PACKAGES => {
                    repo.backend.read_payload(lba, &sector, Some(&mut data))?;
                    if data.is_empty() {
                        repo.recover_clear_dyn_packages();
                        repo.backend.dyn_packages = None;
                    } else {
                        if !repo.recover_dyn_packages(&data) {
                            return Err(INVALID);
                        }
                        repo.backend.dyn_packages = Some(data);
                    }
                }
                _ => return Err(INVALID),
            }
            computed_tail = chain_tail_digest(&computed_tail, &sector[40..HEADER]);
            lba = next;
        }
        if hdr.generation > 0 && computed_tail != hdr.tail_digest {
            return Err(INVALID);
        }
        repo.backend.tail_digest = computed_tail;
        Ok(repo)
    }

    /// Store the selected catalog revisions independently of filesystem branches.
    /// Automatically compacts once on dual-arena volumes if the active arena is full.
    pub fn save_package_revisions(&mut self, revisions: &[Hash]) -> Result<(), BackendError> {
        let mut sorted = revisions.to_vec();
        sorted.sort_unstable();
        if self.backend.package_revisions() == Some(&sorted) {
            return Ok(());
        }
        let mut data = Vec::with_capacity(sorted.len() * 32);
        for hash in &sorted {
            data.extend_from_slice(hash.as_bytes());
        }
        match self.backend.append(PACKAGES, Hash::ZERO, &data) {
            Ok(_) => {}
            Err(BackendError::NoSpace) => {
                let compacted = self.auto_gc_and_compact(&[], &[]).map_err(|err| match err {
                    crate::Error::Backend(be) => be,
                    _ => BackendError::NoSpace,
                })?;
                if !compacted {
                    return Err(BackendError::NoSpace);
                }
                self.backend.append(PACKAGES, Hash::ZERO, &data)?;
            }
            Err(err) => return Err(err),
        }
        self.backend.packages = Some(sorted);
        Ok(())
    }
}

impl<I: SectorIo> SegmentBackend<I> {
    pub fn package_revisions(&self) -> Option<&[Hash]> {
        self.packages.as_deref()
    }

    /// Return the currently active root header metadata.
    pub fn root_header(&self) -> RootHeader {
        RootHeader {
            generation: self.generation,
            arena_start: self.arena_start,
            arena_end: self.arena_end,
            next_sector: self.end,
            arena_id: self.active_arena,
            tail_digest: self.tail_digest,
        }
    }

    /// Re-query `self.io.sectors()` and adopt any on-demand online volume expansion.
    ///
    /// - Updates `self.total_sectors` whenever the underlying device grew (`disk_sectors > total_sectors`).
    /// - If the currently active arena is the upper arena (`arena_id == 1`) or single-arena mode
    ///   without dual-arena capacity, immediately extends `self.arena_end = disk_sectors` so new
    ///   writes can use the expanded space right away.
    /// - If a tiny single-arena volume grows past the dual-arena threshold, enables dual-arena
    ///   compaction and caps Arena 0 at `max(end, new_mid)` so the upper half remains free.
    /// - Returns the updated total sector count.
    pub fn sync_capacity(&mut self) -> u64 {
        let disk_sectors = self.io.sectors();
        if disk_sectors > self.total_sectors {
            let old_total = self.total_sectors;
            let was_dual = self.dual_arena;
            self.total_sectors = disk_sectors;
            let usable = disk_sectors.saturating_sub(FIRST);
            if usable / 2 >= MIN_ARENA_SECTORS {
                self.dual_arena = true;
            }
            if !self.dual_arena {
                self.arena_end = disk_sectors;
            } else if self.active_arena == 1 {
                // Upper arena has no active data above it: extend immediately to new disk end.
                self.arena_end = disk_sectors;
            } else if !was_dual && self.arena_end >= old_total {
                // Graduated from tiny single-arena disk to dual-arena disk:
                // keep the new upper half `[new_mid, disk_sectors)` free for Arena 1.
                let new_mid = balanced_midpoint(disk_sectors);
                self.arena_end = self.end.max(new_mid);
            }
        }
        self.total_sectors
    }

    fn object_slot(&self, key: &Hash) -> Result<usize, usize> {
        self.objects.binary_search_by_key(key, |entry| entry.0)
    }

    fn reserve_index_entry(&mut self) -> Result<(), BackendError> {
        self.objects
            .try_reserve(1)
            .map_err(|_| BackendError::new("Lore object index full"))
    }

    fn read_object_internal(&self, key: &Hash) -> Result<Vec<u8>, BackendError> {
        let Ok(slot) = self.object_slot(key) else {
            return Err(INVALID);
        };
        let lba = self.objects[slot].1;
        let mut sector = [0u8; 512];
        self.io.read(lba, &mut sector)?;
        if sector[..4] != OBJECT.to_le_bytes() || sector[8..40] != *key.as_bytes() {
            return Err(INVALID);
        }
        let mut out = Vec::new();
        self.read_payload(lba, &sector, Some(&mut out))?;
        Ok(out)
    }

    fn read_payload(
        &self,
        mut lba: u64,
        first: &[u8; 512],
        mut out: Option<&mut Vec<u8>>,
    ) -> Result<(), BackendError> {
        let len = record_len(first);
        let sectors = record_sectors(len);
        if lba < self.arena_start || lba >= self.end || sectors > self.end - lba {
            return Err(INVALID);
        }
        if let Some(dst) = out.as_mut() {
            dst.try_reserve_exact(len)
                .map_err(|_| BackendError::new("Lore record too large"))?;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&first[..40]);
        let mut feed = |part: &[u8]| {
            hasher.update(part);
            if let Some(dst) = out.as_mut() {
                dst.extend_from_slice(part);
            }
        };
        let head = len.min(512 - HEADER);
        feed(&first[HEADER..HEADER + head]);
        let mut remaining = len - head;
        let mut sector = [0u8; 512];
        while remaining > 0 {
            lba += 1;
            self.io.read(lba, &mut sector)?;
            let n = remaining.min(512);
            feed(&sector[..n]);
            remaining -= n;
        }
        if first[40..HEADER] != *hasher.finalize().as_bytes() {
            return Err(INVALID);
        }
        Ok(())
    }

    fn commit_root(&mut self, slot: u64, header: RootHeader) -> Result<(), BackendError> {
        let encoded = encode_root(&header);
        if let Err(error) = self.io.write(slot, &encoded) {
            // An I/O error may arrive after the sector reached disk. Never reuse
            // a tail until we know which root was actually published.
            let mut verify = [0u8; 512];
            if self.io.read(slot, &mut verify).is_err() {
                self.root_slot = None;
                return Err(error);
            }
            if decode_root(&verify) != Some(header) {
                return Err(error);
            }
        }
        Ok(())
    }

    fn append(&mut self, kind: u32, key: Hash, data: &[u8]) -> Result<u64, BackendError> {
        self.sync_capacity();
        let current_slot = self
            .root_slot
            .ok_or(BackendError::new("Lore end pointer needs remount"))?;
        let slot = 1 - current_slot;
        let next_gen = self.generation.checked_add(1).ok_or(FULL)?;
        let start = self.end;
        let (end, rec_digest) =
            write_record_sectors(&self.io, start, self.arena_end, kind, key, data)?;
        let next_tail = chain_tail_digest(&self.tail_digest, &rec_digest);
        let new_root = RootHeader {
            generation: next_gen,
            arena_start: self.arena_start,
            arena_end: self.arena_end,
            next_sector: end,
            arena_id: self.active_arena,
            tail_digest: next_tail,
        };
        self.commit_root(slot, new_root)?;
        self.root_slot = Some(slot);
        self.end = end;
        self.generation = next_gen;
        self.tail_digest = next_tail;
        Ok(start)
    }

    /// Crash-safe dual-arena ping-pong compaction with dynamic volume-growth rebalancing.
    ///
    /// Selects a destination `[dst_start, dst_end)` strictly disjoint from the live active
    /// region `[self.arena_start, self.end)`, streams live CAS objects and latest metadata
    /// sequentially into `[dst_start, dst_end)`, and only atomically commits the alternate
    /// root sector with `generation + 1` once every record sector has landed safely.
    fn compact(&mut self, snapshot: &CompactSnapshot<'_>) -> Result<GcStats, BackendError> {
        self.sync_capacity();
        let current_slot = self
            .root_slot
            .ok_or(BackendError::new("Lore end pointer needs remount"))?;
        if !self.dual_arena {
            return Err(FULL);
        }
        let next_gen = self.generation.checked_add(1).ok_or(FULL)?;
        let (new_arena, new_start, new_end) =
            select_compaction_target(self.total_sectors, self.arena_start, self.end).ok_or(FULL)?;

        // Pre-validate snapshot integrity and reserve index memory before writing any sector.
        let mut seen = BTreeSet::new();
        for &(_, hash) in snapshot.live_objects {
            if !seen.insert(hash) || self.object_slot(&hash).is_err() {
                return Err(INVALID);
            }
        }
        let mut new_objects: Vec<(Hash, u64)> = Vec::new();
        new_objects
            .try_reserve(snapshot.live_objects.len())
            .map_err(|_| BackendError::new("Lore object index full"))?;

        let mut cursor = new_start;
        let mut new_tail = [0u8; 32];
        let mut live_bytes: u64 = 0;

        // 1. Stream live CAS objects in canonical `(kind, hash)` order into `[new_start, new_end)`.
        for &(_, hash) in snapshot.live_objects {
            let data = self.read_object_internal(&hash)?;
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, OBJECT, hash, &data)?;
            new_objects.push((hash, cursor));
            live_bytes += data.len() as u64;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 2. Write live branches (sorted by name, with `is_current` on the active branch).
        for &(name, tip, is_current) in snapshot.branches {
            let mut data = Vec::with_capacity(41 + name.len());
            data.push(u8::from(is_current));
            data.extend_from_slice(&tip.seq.to_le_bytes());
            data.extend_from_slice(tip.fs_root.as_bytes());
            data.extend_from_slice(name.as_bytes());
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, BRANCH, tip.revision, &data)?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 3. Write latest persisted package revisions (preserving `None` vs `Some(&[])`).
        if let Some(ref pkgs) = self.packages {
            let mut data = Vec::with_capacity(pkgs.len() * 32);
            for hash in pkgs {
                data.extend_from_slice(hash.as_bytes());
            }
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, PACKAGES, Hash::ZERO, &data)?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 4. Write current path sync classification markers (sorted by path).
        for &(path, class) in snapshot.sync_markers {
            if path.is_empty() {
                return Err(INVALID);
            }
            let mut data = Vec::with_capacity(1 + path.len());
            data.push(class as u8);
            data.extend_from_slice(path.as_bytes());
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, SYNC_MARKER, Hash::ZERO, &data)?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 5. Write latest persisted canonical policy bytes, if present.
        if let Some(policy_bytes) = snapshot.policy.or(self.policy.as_deref()) {
            if policy_bytes.is_empty() {
                return Err(INVALID);
            }
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, POLICY, Hash::ZERO, policy_bytes)?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 5b. Write latest staged Next-Boot Blueprint bytes (`ADR-T8`), if staged.
        if let Some(bp_bytes) = snapshot.blueprint.or(self.blueprint.as_deref()) {
            if bp_bytes.is_empty() {
                return Err(INVALID);
            }
            let (next_cursor, rec_digest) =
                write_record_sectors(&self.io, cursor, new_end, BLUEPRINT, Hash::ZERO, bp_bytes)?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 5c. Write latest online dynamic package table bytes, if any.
        if let Some(dp_bytes) = snapshot.dyn_packages.or(self.dyn_packages.as_deref()) {
            if dp_bytes.is_empty() {
                return Err(INVALID);
            }
            let (next_cursor, rec_digest) = write_record_sectors(
                &self.io,
                cursor,
                new_end,
                DYN_PACKAGES,
                Hash::ZERO,
                dp_bytes,
            )?;
            new_tail = chain_tail_digest(&new_tail, &rec_digest);
            cursor = next_cursor;
        }

        // 6. Atomically commit the alternate root sector with `generation + 1`.
        let new_root = RootHeader {
            generation: next_gen,
            arena_start: new_start,
            arena_end: new_end,
            next_sector: cursor,
            arena_id: new_arena,
            tail_digest: new_tail,
        };
        let new_root_slot = 1 - current_slot;
        self.commit_root(new_root_slot, new_root)?;

        // 7. Commit in-memory state only after durable root publication succeeded.
        new_objects.sort_unstable_by_key(|entry| entry.0);
        let before_objects = self.objects.len();
        let before_bytes = self.stats.bytes;
        let sectors_before = self.end.saturating_sub(self.arena_start);
        let sectors_after = cursor.saturating_sub(new_start);
        let live_objects = new_objects.len();

        self.root_slot = Some(new_root_slot);
        self.active_arena = new_arena;
        self.arena_start = new_start;
        self.arena_end = new_end;
        self.end = cursor;
        self.generation = next_gen;
        self.tail_digest = new_tail;
        self.objects = new_objects;
        self.stats.objects = live_objects as u64;
        self.stats.bytes = live_bytes;

        Ok(GcStats {
            live_objects,
            reclaimed_objects: before_objects.saturating_sub(live_objects),
            live_bytes,
            reclaimed_bytes: before_bytes.saturating_sub(live_bytes),
            sectors_before,
            sectors_after,
            compacted: true,
        })
    }
}

impl<I: SectorIo> StoreBackend for SegmentBackend<I> {
    fn get(&self, key: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        let Ok(slot) = self.object_slot(key) else {
            return Ok(None);
        };
        let lba = self.objects[slot].1;
        let mut sector = [0u8; 512];
        self.io.read(lba, &mut sector)?;
        if sector[..4] != OBJECT.to_le_bytes() || sector[8..40] != *key.as_bytes() {
            return Err(INVALID);
        }
        let mut out = Vec::new();
        self.read_payload(lba, &sector, Some(&mut out))?;
        Ok(Some(out))
    }
    fn has(&self, key: &Hash) -> Result<bool, BackendError> {
        Ok(self.object_slot(key).is_ok())
    }
    fn put(&mut self, key: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.stats.puts += 1;
        let Err(slot) = self.object_slot(key) else {
            self.stats.put_deduplicated += 1;
            return Ok(false);
        };
        self.reserve_index_entry()?;
        let lba = self.append(OBJECT, *key, data)?;
        self.objects.insert(slot, (*key, lba));
        self.stats.objects += 1;
        self.stats.bytes += data.len() as u64;
        Ok(true)
    }
    fn stats(&self) -> BackendStats {
        BackendStats {
            gets: self.gets.get(),
            ..self.stats
        }
    }
    fn publish_branch(
        &mut self,
        name: &str,
        tip: BranchTip,
        current: bool,
    ) -> Result<(), BackendError> {
        let mut data = Vec::with_capacity(41 + name.len());
        data.push(u8::from(current));
        data.extend_from_slice(&tip.seq.to_le_bytes());
        data.extend_from_slice(tip.fs_root.as_bytes());
        data.extend_from_slice(name.as_bytes());
        self.append(BRANCH, tip.revision, &data)?;
        Ok(())
    }
    fn delete_branch(&mut self, name: &str) -> Result<(), BackendError> {
        if name.is_empty() {
            return Err(INVALID);
        }
        self.append(BRANCH_DELETE, Hash::ZERO, name.as_bytes())?;
        Ok(())
    }
    fn put_sync_marker(&mut self, path: &str, class: SyncClass) -> Result<(), BackendError> {
        if path.is_empty() {
            return Err(INVALID);
        }
        let mut data = Vec::with_capacity(1 + path.len());
        data.push(class as u8);
        data.extend_from_slice(path.as_bytes());
        self.append(SYNC_MARKER, Hash::ZERO, &data)?;
        Ok(())
    }
    fn put_policy(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if encoded.is_empty() {
            return Err(INVALID);
        }
        if self.policy.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.append(POLICY, Hash::ZERO, encoded)?;
        self.policy = Some(encoded.to_vec());
        Ok(())
    }
    fn persisted_policy(&self) -> Option<&[u8]> {
        self.policy.as_deref()
    }
    fn put_blueprint(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if encoded.is_empty() {
            if self.blueprint.is_none() {
                return Ok(());
            }
            self.append(BLUEPRINT, Hash::ZERO, &[])?;
            self.blueprint = None;
            return Ok(());
        }
        if self.blueprint.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.append(BLUEPRINT, Hash::ZERO, encoded)?;
        self.blueprint = Some(encoded.to_vec());
        Ok(())
    }
    fn persisted_blueprint(&self) -> Option<&[u8]> {
        self.blueprint.as_deref()
    }
    fn put_dyn_packages(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if encoded.is_empty() {
            if self.dyn_packages.is_none() {
                return Ok(());
            }
            self.append(DYN_PACKAGES, Hash::ZERO, &[])?;
            self.dyn_packages = None;
            return Ok(());
        }
        if self.dyn_packages.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.append(DYN_PACKAGES, Hash::ZERO, encoded)?;
        self.dyn_packages = Some(encoded.to_vec());
        Ok(())
    }
    fn persisted_dyn_packages(&self) -> Option<&[u8]> {
        self.dyn_packages.as_deref()
    }
    fn persisted_package_revisions(&self) -> Option<&[Hash]> {
        self.packages.as_deref()
    }
    fn volume_usage(&self) -> VolumeUsage {
        let total_sectors = self.total_sectors.max(self.io.sectors());
        let count = self.objects.len();
        VolumeUsage {
            total_sectors,
            arena_sectors: self.arena_end.saturating_sub(self.arena_start),
            used_sectors: self.end.saturating_sub(self.arena_start),
            active_arena: self.active_arena,
            generation: self.generation,
            live_objects: count,
            total_objects: count,
        }
    }
    fn sync_capacity(&mut self) -> u64 {
        SegmentBackend::sync_capacity(self)
    }
    fn compact_snapshot(&mut self, snapshot: &CompactSnapshot<'_>) -> Result<GcStats, BackendError> {
        self.compact(snapshot)
    }
}
