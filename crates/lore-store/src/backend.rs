//! 对象存储后端 trait + 内存参考实现。
//!
//! `StoreBackend` 是 E2b（系统服务 RAM 后端）与未来持久化的边界：
//! 只暴露语义（get/put/has/stats），不含任何系统内实现细节。
//! 去重是后端的真实语义：`put` 对已存在地址返回 `Ok(false)` 且不重复存储，
//! stats 的去重计数来自后端自身的 put 逻辑。

use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use crate::hash::Hash;

/// 后端错误（描述性 `&'static str`；E2b 的服务后端映射到自己的错误分类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendError(&'static str);

impl BackendError {
    /// 构造后端错误（E2b 的外部后端实现入口；字段保持私有，构造经此唯一出口）。
    pub const fn new(reason: &'static str) -> Self {
        BackendError(reason)
    }
}

impl core::fmt::Display for BackendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0)
    }
}

impl core::error::Error for BackendError {}

/// 后端统计（去重证据来源：计数由后端的真实 put/get 逻辑维护）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackendStats {
    /// 当前存储的对象数。
    pub objects: u64,
    /// 当前存储的字节数。
    pub bytes: u64,
    /// `put` 尝试次数。
    pub puts: u64,
    /// 其中因地址已存在而**未**重复存储的次数（去重命中）。
    pub put_deduplicated: u64,
    /// `get` 调用次数。
    pub gets: u64,
}

/// 对象存储后端语义接口。
pub trait StoreBackend {
    /// 读取对象；不存在 → `Ok(None)`。
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError>;
    /// 存储对象：地址已存在 → `Ok(false)`（去重，不重复存储）；新写入 → `Ok(true)`。
    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError>;
    /// 地址是否存在。
    fn has(&self, address: &Hash) -> Result<bool, BackendError> {
        self.get(address).map(|object| object.is_some())
    }
    /// 存储统计。
    fn stats(&self) -> BackendStats;
}

/// 内存后端（host 测试参考实现；线性扫描，POC 规模足够）。
#[derive(Debug, Default)]
pub struct MemBackend {
    objects: Vec<(Hash, Vec<u8>)>,
    objects_count: u64,
    bytes: u64,
    puts: u64,
    put_deduplicated: u64,
    gets: Cell<u64>,
}

impl StoreBackend for MemBackend {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        for (addr, data) in &self.objects {
            if addr == address {
                return Ok(Some(data.clone()));
            }
        }
        Ok(None)
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.puts += 1;
        for (addr, _) in &self.objects {
            if addr == address {
                // 去重：同地址只存一份，不重复写入。
                self.put_deduplicated += 1;
                return Ok(false);
            }
        }
        self.objects.push((*address, data.to_vec()));
        self.objects_count += 1;
        self.bytes += data.len() as u64;
        Ok(true)
    }

    fn stats(&self) -> BackendStats {
        BackendStats {
            objects: self.objects_count,
            bytes: self.bytes,
            puts: self.puts,
            put_deduplicated: self.put_deduplicated,
            gets: self.gets.get(),
        }
    }
}

impl MemBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

// ---------------------------------------------------------------------------
// DiskBackend：权威副本在块设备。对象 log 按扇区追加，
// 工作集 = 堆上的地址索引。不是 FAT。当前仅 host-tested sector
// backend（MemSectors）；未来由正式 typed block data plane
// （DEV-1/STORE-1）接入。
// ---------------------------------------------------------------------------

/// lore.img LBA0 魔数（ASCII "LORE" 小端）。
pub const LORE_DISK_MAGIC: u32 = 0x4552_4F4C;
/// 盘格式版本。
pub const LORE_DISK_VERSION: u32 = 1;
/// 对象头：len u32 + 32B 地址。
const DISK_OBJ_HDR: usize = 4 + 32;
const SUPER_OFF_MAGIC: usize = 0;
const SUPER_OFF_VERSION: usize = 4;
const SUPER_OFF_CLAIM0: usize = 8;
const SUPER_OFF_CLAIM1: usize = 12;
const SUPER_OFF_USED0: usize = 16;
const SUPER_OFF_USED1: usize = 24;
const SUPER_OFF_OBJ0: usize = 32;
const SUPER_OFF_OBJ1: usize = 40;
const SUPER_OFF_BYTES0: usize = 48;
const SUPER_OFF_BYTES1: usize = 56;
const SUPER_OFF_PUTS0: usize = 64;
const SUPER_OFF_PUTS1: usize = 72;
const SUPER_OFF_DEDUP0: usize = 80;
const SUPER_OFF_DEDUP1: usize = 88;

/// 512B 扇区回调（当前仅 host-tested sector backend（[`MemSectors`]）；
/// 未来由正式 typed block data plane（DEV-1/STORE-1）接入）。
pub trait SectorIo {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError>;
    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError>;
    fn sectors(&self) -> u64;
}

#[derive(Clone, Copy)]
struct DiskEnt {
    addr: Hash,
    off: u64,
    len: u32,
}

/// 块设备对象后端：LBA0 超块 + 两半区（A/B 各一份 log，避免双 guest
/// 抢同一 used 游标）。半区按 claim 槽先到先得。
pub struct DiskBackend<I: SectorIo> {
    io: I,
    part: u8,
    start_lba: u64,
    part_bytes: u64,
    used: u64,
    index: Vec<DiskEnt>,
    objects: u64,
    bytes: u64,
    puts: u64,
    put_deduplicated: u64,
    gets: Cell<u64>,
}

impl<I: SectorIo> DiskBackend<I> {
    /// 读超块、验证空闲半区并扫描已有对象；完整准入成功后才写 claim。
    pub fn mount(io: I) -> Result<Self, BackendError> {
        let sectors = io.sectors();
        if sectors < 4 {
            return Err(BackendError::new("lore disk too small"));
        }
        let mut super_sec = [0u8; 512];
        io.read(0, &mut super_sec)?;
        let magic = u32::from_le_bytes(
            super_sec[SUPER_OFF_MAGIC..SUPER_OFF_MAGIC + 4]
                .try_into()
                .unwrap(),
        );
        let version = u32::from_le_bytes(
            super_sec[SUPER_OFF_VERSION..SUPER_OFF_VERSION + 4]
                .try_into()
                .unwrap(),
        );
        if magic != LORE_DISK_MAGIC {
            // 保留旧 mount 的显式 autoformat 行为；已识别格式的版本错误拒绝。
            super_sec = [0u8; 512];
            super_sec[SUPER_OFF_MAGIC..SUPER_OFF_MAGIC + 4]
                .copy_from_slice(&LORE_DISK_MAGIC.to_le_bytes());
            super_sec[SUPER_OFF_VERSION..SUPER_OFF_VERSION + 4]
                .copy_from_slice(&LORE_DISK_VERSION.to_le_bytes());
            io.write(0, &super_sec)?;
        } else if version != LORE_DISK_VERSION {
            return Err(BackendError::new("lore disk version mismatch"));
        }
        let claim0 = u32::from_le_bytes(
            super_sec[SUPER_OFF_CLAIM0..SUPER_OFF_CLAIM0 + 4]
                .try_into()
                .unwrap(),
        );
        let claim1 = u32::from_le_bytes(
            super_sec[SUPER_OFF_CLAIM1..SUPER_OFF_CLAIM1 + 4]
                .try_into()
                .unwrap(),
        );
        if claim0 > 1 || claim1 > 1 {
            return Err(BackendError::new("lore disk claim invalid"));
        }
        let part: u8 = if claim0 == 0 {
            0
        } else if claim1 == 0 {
            1
        } else {
            return Err(BackendError::new("lore disk both halves claimed"));
        };
        let (start_lba, part_bytes) = part_geometry(sectors, part)?;
        let used = u64::from_le_bytes(
            super_sec[used_off(part)..used_off(part) + 8]
                .try_into()
                .unwrap(),
        );
        if used > part_bytes {
            return Err(BackendError::new("lore disk used exceeds partition"));
        }
        let objects = u64::from_le_bytes(
            super_sec[obj_off(part)..obj_off(part) + 8]
                .try_into()
                .unwrap(),
        );
        let bytes = u64::from_le_bytes(
            super_sec[bytes_off(part)..bytes_off(part) + 8]
                .try_into()
                .unwrap(),
        );
        let puts = u64::from_le_bytes(
            super_sec[puts_off(part)..puts_off(part) + 8]
                .try_into()
                .unwrap(),
        );
        let put_deduplicated = u64::from_le_bytes(
            super_sec[dedup_off(part)..dedup_off(part) + 8]
                .try_into()
                .unwrap(),
        );

        let mut backend = DiskBackend {
            io,
            part,
            start_lba,
            part_bytes,
            used,
            index: Vec::new(),
            objects,
            bytes,
            puts,
            put_deduplicated,
            gets: Cell::new(0),
        };
        backend.rebuild_index()?;
        let claim_off = if part == 0 {
            SUPER_OFF_CLAIM0
        } else {
            SUPER_OFF_CLAIM1
        };
        super_sec[claim_off..claim_off + 4].copy_from_slice(&1u32.to_le_bytes());
        backend.io.write(0, &super_sec)?;
        Ok(backend)
    }

    /// 打开已 claim 的半区（重挂载；不改 claim）。
    pub fn attach(io: I, part: u8) -> Result<Self, BackendError> {
        if part > 1 {
            return Err(BackendError::new("lore disk part must be 0 or 1"));
        }
        let sectors = io.sectors();
        if sectors < 4 {
            return Err(BackendError::new("lore disk too small"));
        }
        let mut super_sec = [0u8; 512];
        io.read(0, &mut super_sec)?;
        let magic = u32::from_le_bytes(
            super_sec[SUPER_OFF_MAGIC..SUPER_OFF_MAGIC + 4]
                .try_into()
                .unwrap(),
        );
        if magic != LORE_DISK_MAGIC {
            return Err(BackendError::new("lore disk magic mismatch"));
        }
        let version = u32::from_le_bytes(
            super_sec[SUPER_OFF_VERSION..SUPER_OFF_VERSION + 4]
                .try_into()
                .unwrap(),
        );
        if version != LORE_DISK_VERSION {
            return Err(BackendError::new("lore disk version mismatch"));
        }
        let claim0 = u32::from_le_bytes(
            super_sec[SUPER_OFF_CLAIM0..SUPER_OFF_CLAIM0 + 4]
                .try_into()
                .unwrap(),
        );
        let claim1 = u32::from_le_bytes(
            super_sec[SUPER_OFF_CLAIM1..SUPER_OFF_CLAIM1 + 4]
                .try_into()
                .unwrap(),
        );
        if claim0 > 1 || claim1 > 1 || (part == 0 && claim0 != 1) || (part == 1 && claim1 != 1) {
            return Err(BackendError::new("lore disk claim invalid"));
        }
        let (start_lba, part_bytes) = part_geometry(sectors, part)?;
        let used = u64::from_le_bytes(
            super_sec[used_off(part)..used_off(part) + 8]
                .try_into()
                .unwrap(),
        );
        if used > part_bytes {
            return Err(BackendError::new("lore disk used exceeds partition"));
        }
        let mut backend = DiskBackend {
            io,
            part,
            start_lba,
            part_bytes,
            used,
            index: Vec::new(),
            objects: u64::from_le_bytes(
                super_sec[obj_off(part)..obj_off(part) + 8]
                    .try_into()
                    .unwrap(),
            ),
            bytes: u64::from_le_bytes(
                super_sec[bytes_off(part)..bytes_off(part) + 8]
                    .try_into()
                    .unwrap(),
            ),
            puts: u64::from_le_bytes(
                super_sec[puts_off(part)..puts_off(part) + 8]
                    .try_into()
                    .unwrap(),
            ),
            put_deduplicated: u64::from_le_bytes(
                super_sec[dedup_off(part)..dedup_off(part) + 8]
                    .try_into()
                    .unwrap(),
            ),
            gets: Cell::new(0),
        };
        backend.rebuild_index()?;
        Ok(backend)
    }

    pub fn part(&self) -> u8 {
        self.part
    }

    fn rebuild_index(&mut self) -> Result<(), BackendError> {
        self.index.clear();
        let mut pos = 0u64;
        while pos < self.used {
            if self.used - pos < DISK_OBJ_HDR as u64 {
                return Err(BackendError::new("lore disk object log truncated"));
            }
            let mut hdr = [0u8; DISK_OBJ_HDR];
            self.read_bytes(pos, &mut hdr)?;
            let len = u32::from_le_bytes(hdr[0..4].try_into().unwrap()) as u64;
            let remaining = self.used - pos - DISK_OBJ_HDR as u64;
            if len > remaining {
                return Err(BackendError::new("lore disk object log truncated"));
            }
            let mut addr = [0u8; 32];
            addr.copy_from_slice(&hdr[4..36]);
            self.index.push(DiskEnt {
                addr: Hash::from(addr),
                off: pos,
                len: len as u32,
            });
            pos += DISK_OBJ_HDR as u64 + len;
        }
        if pos != self.used {
            return Err(BackendError::new("lore disk object log truncated"));
        }
        Ok(())
    }

    fn find(&self, address: &Hash) -> Option<DiskEnt> {
        self.index.iter().copied().find(|e| &e.addr == address)
    }

    fn read_bytes(&self, off: u64, dst: &mut [u8]) -> Result<(), BackendError> {
        let mut done = 0usize;
        while done < dst.len() {
            let abs = off + done as u64;
            let lba = self.start_lba + abs / 512;
            let within = (abs % 512) as usize;
            let mut sec = [0u8; 512];
            self.io.read(lba, &mut sec)?;
            let n = core::cmp::min(512 - within, dst.len() - done);
            dst[done..done + n].copy_from_slice(&sec[within..within + n]);
            done += n;
        }
        Ok(())
    }

    fn write_bytes(&self, off: u64, src: &[u8]) -> Result<(), BackendError> {
        let mut done = 0usize;
        while done < src.len() {
            let abs = off + done as u64;
            let lba = self.start_lba + abs / 512;
            let within = (abs % 512) as usize;
            let n = core::cmp::min(512 - within, src.len() - done);
            let mut sec = [0u8; 512];
            if within != 0 || n < 512 {
                self.io.read(lba, &mut sec)?;
            }
            sec[within..within + n].copy_from_slice(&src[done..done + n]);
            self.io.write(lba, &sec)?;
            done += n;
        }
        Ok(())
    }

    fn write_super_stats(&self) -> Result<(), BackendError> {
        let mut super_sec = [0u8; 512];
        self.io.read(0, &mut super_sec)?;
        let p = self.part;
        super_sec[used_off(p)..used_off(p) + 8].copy_from_slice(&self.used.to_le_bytes());
        super_sec[obj_off(p)..obj_off(p) + 8].copy_from_slice(&self.objects.to_le_bytes());
        super_sec[bytes_off(p)..bytes_off(p) + 8].copy_from_slice(&self.bytes.to_le_bytes());
        super_sec[puts_off(p)..puts_off(p) + 8].copy_from_slice(&self.puts.to_le_bytes());
        super_sec[dedup_off(p)..dedup_off(p) + 8]
            .copy_from_slice(&self.put_deduplicated.to_le_bytes());
        self.io.write(0, &super_sec)
    }
}

fn part_geometry(sectors: u64, part: u8) -> Result<(u64, u64), BackendError> {
    let data_sectors = sectors
        .checked_sub(1)
        .ok_or(BackendError::new("lore disk too small"))?;
    let half = core::cmp::max(1, data_sectors / 2);
    let start_lba = 1u64
        .checked_add(
            u64::from(part)
                .checked_mul(half)
                .ok_or(BackendError::new("lore disk geometry overflow"))?,
        )
        .ok_or(BackendError::new("lore disk geometry overflow"))?;
    let part_bytes = half
        .checked_mul(512)
        .ok_or(BackendError::new("lore disk geometry overflow"))?;
    if start_lba
        .checked_add(half)
        .filter(|end| *end <= sectors)
        .is_none()
    {
        return Err(BackendError::new("lore disk geometry invalid"));
    }
    Ok((start_lba, part_bytes))
}

fn used_off(part: u8) -> usize {
    if part == 0 {
        SUPER_OFF_USED0
    } else {
        SUPER_OFF_USED1
    }
}
fn obj_off(part: u8) -> usize {
    if part == 0 {
        SUPER_OFF_OBJ0
    } else {
        SUPER_OFF_OBJ1
    }
}
fn bytes_off(part: u8) -> usize {
    if part == 0 {
        SUPER_OFF_BYTES0
    } else {
        SUPER_OFF_BYTES1
    }
}
fn puts_off(part: u8) -> usize {
    if part == 0 {
        SUPER_OFF_PUTS0
    } else {
        SUPER_OFF_PUTS1
    }
}
fn dedup_off(part: u8) -> usize {
    if part == 0 {
        SUPER_OFF_DEDUP0
    } else {
        SUPER_OFF_DEDUP1
    }
}

impl<I: SectorIo> StoreBackend for DiskBackend<I> {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        match self.find(address) {
            Some(ent) => {
                let mut out = alloc::vec![0u8; ent.len as usize];
                self.read_bytes(ent.off + DISK_OBJ_HDR as u64, &mut out)?;
                Ok(Some(out))
            }
            None => Ok(None),
        }
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.puts += 1;
        if self.find(address).is_some() {
            self.put_deduplicated += 1;
            self.write_super_stats()?;
            return Ok(false);
        }
        let needed = DISK_OBJ_HDR as u64 + data.len() as u64;
        if self.used + needed > self.part_bytes {
            return Err(BackendError::new("lore disk partition full"));
        }
        let pos = self.used;
        let mut hdr = [0u8; DISK_OBJ_HDR];
        hdr[0..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        hdr[4..36].copy_from_slice(address.as_bytes());
        self.write_bytes(pos, &hdr)?;
        self.write_bytes(pos + DISK_OBJ_HDR as u64, data)?;
        self.index.push(DiskEnt {
            addr: *address,
            off: pos,
            len: data.len() as u32,
        });
        self.used += needed;
        self.objects += 1;
        self.bytes += data.len() as u64;
        self.write_super_stats()?;
        Ok(true)
    }

    fn stats(&self) -> BackendStats {
        BackendStats {
            objects: self.objects,
            bytes: self.bytes,
            puts: self.puts,
            put_deduplicated: self.put_deduplicated,
            gets: self.gets.get(),
        }
    }
}

/// host / 单测用的内存扇区设备。
pub struct MemSectors {
    data: RefCell<Vec<u8>>,
}

impl MemSectors {
    pub fn new(bytes: usize) -> Self {
        let n = core::cmp::max(bytes, 512);
        MemSectors {
            data: RefCell::new(alloc::vec![0u8; n]),
        }
    }

    pub fn with_magic(bytes: usize) -> Self {
        let s = Self::new(bytes);
        {
            let mut d = s.data.borrow_mut();
            d[SUPER_OFF_MAGIC..SUPER_OFF_MAGIC + 4].copy_from_slice(&LORE_DISK_MAGIC.to_le_bytes());
            d[SUPER_OFF_VERSION..SUPER_OFF_VERSION + 4]
                .copy_from_slice(&LORE_DISK_VERSION.to_le_bytes());
        }
        s
    }
}

impl SectorIo for MemSectors {
    fn read(&self, lba: u64, buf: &mut [u8; 512]) -> Result<(), BackendError> {
        let data = self.data.borrow();
        let off = (lba as usize).saturating_mul(512);
        if off + 512 > data.len() {
            return Err(BackendError::new("MemSectors LBA out of range"));
        }
        buf.copy_from_slice(&data[off..off + 512]);
        Ok(())
    }

    fn write(&self, lba: u64, buf: &[u8; 512]) -> Result<(), BackendError> {
        let mut data = self.data.borrow_mut();
        let off = (lba as usize).saturating_mul(512);
        if off + 512 > data.len() {
            return Err(BackendError::new("MemSectors LBA out of range"));
        }
        data[off..off + 512].copy_from_slice(buf);
        Ok(())
    }

    fn sectors(&self) -> u64 {
        (self.data.borrow().len() / 512) as u64
    }
}
