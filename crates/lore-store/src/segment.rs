//! Sector-backed append log for one repository. Sectors 0 and 1 alternate as
//! checksummed end pointers. Only records below the last published end are visible.

use alloc::vec::Vec;
use core::cell::Cell;

use crate::{BackendError, BackendStats, BranchTip, Hash, Repo, StoreBackend, SyncClass};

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
}

/// Numeric discriminant for `RecordKind::Policy` in `LOREseg1` append-log records.
pub const RECORD_POLICY: u8 = RecordKind::Policy as u8;

const MAGIC: &[u8; 8] = b"LOREseg1";
const FIRST: u64 = 2;
const OBJECT: u32 = RecordKind::Object as u32;
const BRANCH: u32 = RecordKind::Branch as u32;
const PACKAGES: u32 = RecordKind::Packages as u32;
const BRANCH_DELETE: u32 = RecordKind::BranchDelete as u32;
const SYNC_MARKER: u32 = RecordKind::SyncMarker as u32;
const POLICY: u32 = RecordKind::Policy as u32;
// kind + length + object/revision address + record digest; small records fit one sector.
const HEADER: usize = 72;
const INVALID: BackendError = BackendError::new("invalid Lore segment");
const FULL: BackendError = BackendError::NoSpace;

/// An exclusive range of 512-byte sectors. A successful write is durable and
/// ordered before later writes. The last in-flight write may tear on interruption.
pub trait SectorIo {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError>;
    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError>;
    fn sectors(&self) -> u64;
}

pub struct SegmentBackend<I> {
    io: I,
    end: u64,
    root_slot: Option<u64>,
    objects: Vec<(Hash, u64)>,
    packages: Option<Vec<Hash>>,
    policy: Option<Vec<u8>>,
    stats: BackendStats,
    gets: Cell<u64>,
}

fn encode_root(end: u64) -> [u8; 512] {
    let mut buf = [0; 512];
    buf[..8].copy_from_slice(MAGIC);
    buf[8..16].copy_from_slice(&end.to_le_bytes());
    let digest = blake3::hash(&buf[..480]);
    buf[480..].copy_from_slice(digest.as_bytes());
    buf
}

fn root_end(buf: &[u8; 512]) -> Option<u64> {
    if &buf[..8] != MAGIC || buf[480..] != *blake3::hash(&buf[..480]).as_bytes() {
        return None;
    }
    Some(u64::from_le_bytes(buf[8..16].try_into().unwrap()))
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

impl<I: SectorIo> Repo<SegmentBackend<I>> {
    /// Open the last published index, or initialize an empty sector range.
    pub fn open(io: I) -> Result<Self, BackendError> {
        let capacity = io.sectors();
        if capacity < FIRST + 1 {
            return Err(FULL);
        }
        let mut sector = [0; 512];
        let mut root = None;
        let mut blank = true;
        for slot in 0..FIRST {
            io.read(slot, &mut sector)?;
            blank &= sector.iter().all(|&b| b == 0);
            if let Some(end) = root_end(&sector) {
                if !(FIRST..=capacity).contains(&end) {
                    return Err(INVALID);
                }
                if root.is_none_or(|(previous, _)| end > previous) {
                    root = Some((end, slot));
                }
            }
        }
        let (end, root_slot) = match root {
            Some(root) => root,
            None if blank => {
                io.write(0, &encode_root(FIRST))?;
                (FIRST, 0)
            }
            None => return Err(INVALID),
        };
        let mut repo = Repo::new(SegmentBackend {
            io,
            end,
            root_slot: Some(root_slot),
            objects: Vec::new(),
            packages: None,
            policy: None,
            stats: BackendStats::default(),
            gets: Cell::new(0),
        });
        let mut lba = FIRST;
        while lba < end {
            repo.backend.io.read(lba, &mut sector)?;
            let kind = u32::from_le_bytes(sector[..4].try_into().unwrap());
            let key = address(&sector[8..40]);
            let len = record_len(&sector);
            let next = lba
                .checked_add(record_sectors(len))
                .filter(|&n| n <= end)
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
                _ => return Err(INVALID),
            }
            lba = next;
        }
        Ok(repo)
    }

    /// Store the selected catalog revisions independently of filesystem branches.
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
        self.backend.append(PACKAGES, Hash::ZERO, &data)?;
        self.backend.packages = Some(sorted);
        Ok(())
    }
}

impl<I: SectorIo> SegmentBackend<I> {
    pub fn package_revisions(&self) -> Option<&[Hash]> {
        self.packages.as_deref()
    }

    fn object_slot(&self, key: &Hash) -> Result<usize, usize> {
        self.objects.binary_search_by_key(key, |entry| entry.0)
    }

    fn reserve_index_entry(&mut self) -> Result<(), BackendError> {
        self.objects
            .try_reserve(1)
            .map_err(|_| BackendError::new("Lore object index full"))
    }

    fn read_payload(
        &self,
        mut lba: u64,
        first: &[u8; 512],
        mut out: Option<&mut Vec<u8>>,
    ) -> Result<(), BackendError> {
        let len = record_len(first);
        let sectors = record_sectors(len);
        if sectors > self.end - lba {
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
        let mut sector = [0; 512];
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

    fn append(&mut self, kind: u32, key: Hash, data: &[u8]) -> Result<u64, BackendError> {
        let slot = 1 - self
            .root_slot
            .ok_or(BackendError::new("Lore end pointer needs remount"))?;
        let len = u32::try_from(data.len()).map_err(|_| FULL)?;
        let start = self.end;
        let end = start
            .checked_add(record_sectors(data.len()))
            .filter(|&n| n <= self.io.sectors())
            .ok_or(FULL)?;
        let mut sector = [0; 512];
        sector[..4].copy_from_slice(&kind.to_le_bytes());
        sector[4..8].copy_from_slice(&len.to_le_bytes());
        sector[8..40].copy_from_slice(key.as_bytes());
        let digest = blake3::Hasher::new()
            .update(&sector[..40])
            .update(data)
            .finalize();
        sector[40..HEADER].copy_from_slice(digest.as_bytes());
        let head = data.len().min(512 - HEADER);
        sector[HEADER..HEADER + head].copy_from_slice(&data[..head]);
        self.io.write(start, &sector)?;
        for (i, chunk) in data[head..].chunks(512).enumerate() {
            sector[..chunk.len()].copy_from_slice(chunk);
            sector[chunk.len()..].fill(0);
            self.io.write(start + 1 + i as u64, &sector)?;
        }
        if let Err(error) = self.io.write(slot, &encode_root(end)) {
            // An I/O error may arrive after the sector reached disk. Never reuse
            // a tail until we know which end was published.
            if self.io.read(slot, &mut sector).is_err() {
                self.root_slot = None;
                return Err(error);
            }
            if root_end(&sector) != Some(end) {
                return Err(error);
            }
        }
        self.root_slot = Some(slot);
        self.end = end;
        Ok(start)
    }
}

impl<I: SectorIo> StoreBackend for SegmentBackend<I> {
    fn get(&self, key: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        let Ok(slot) = self.object_slot(key) else {
            return Ok(None);
        };
        let lba = self.objects[slot].1;
        let mut sector = [0; 512];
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
}
