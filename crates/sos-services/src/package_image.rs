//! 声明式包清单与不可变代码共用一张镜像，解码器只借用其字节。
//! 小端布局为 magic、镜像长度 u32、载荷数和候选数 u8、初始图 u32、绝对偏移表。
//! 表中先列载荷再列清单，每项用 u32 偏移指向其起始字节，最后一项延伸至镜像末尾。
//! 载荷为摘要 32B 与原文，清单为载荷序号 u8、修订 32B 与元数据。
//! 元数据依次为名称/版本字节数、载体、提供/依赖键数（各 u8）、能力 u32、键表 u32[]、名称和版本原文。

use crate::{
    asm_protocol::{MAX_ENTRIES, MAX_KEYS},
    cap_protocol::*,
};

pub const CACHE_VA: usize = 0x8960_0000;
pub const CAPACITY: usize = 2 * 1024 * 1024;
pub const MAX_CANDIDATES: usize = u32::BITS as usize;
const MAGIC: &[u8; 8] = b"SOSPKG\0\x02";
const INITIAL_OFF: usize = MAGIC.len() + 4 + 2;
const HEADER_LEN: usize = INITIAL_OFF + 4;
// 清单修订取决于清单及载荷，与容器版本、打包顺序及初始图无关。
const REVISION_DOMAIN: &[u8; 8] = b"SOSPKG\0\x01";
const ALL_CAPS: u32 = CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Carrier {
    Elf = 1,
    Wasm = 2,
}

#[derive(Clone, Copy)]
pub struct Package<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub carrier: Carrier,
    pub caps: u32,
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
    pub image: &'a [u8],
    pub digest: [u8; 32],
    pub revision: [u8; 32],
    metadata: &'a [u8],
}

pub struct Catalog<'a> {
    image: &'a [u8],
    offsets: &'a [u8],
    blob_count: usize,
    initial: u32,
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (field, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(field)
}

fn array<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    take(input, N)?.try_into().ok()
}

fn keys(input: &mut &[u8], n: usize) -> Option<[u32; MAX_KEYS]> {
    let mut keys = [0; MAX_KEYS];
    for key in keys.get_mut(..n)? {
        *key = u32::from_le_bytes(array(input)?);
    }
    Some(keys)
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\0'])
        // 最长的包路径前缀是 /safe/；须能容纳分隔符及至少一个字节的文件名。
        && name.len() <= shared::app_fs::PATH_MAX - b"/safe/".len() - b"/x".len()
}

// 与 lore_store::chunk_address 的 BLAKE3 块域一致；这里不链接需要 alloc 的 store。
fn content_digest(image: &[u8]) -> [u8; 32] {
    *blake3::Hasher::new()
        .update(&[0])
        .update(image)
        .finalize()
        .as_bytes()
}

fn revision(metadata: &[u8], digest: &[u8; 32]) -> [u8; 32] {
    *blake3::Hasher::new()
        .update(REVISION_DOMAIN)
        .update(metadata)
        .update(digest)
        .finalize()
        .as_bytes()
}

impl<'a> Package<'a> {
    fn decode(
        metadata: &'a [u8],
        image: &'a [u8],
        digest: [u8; 32],
        revision: [u8; 32],
    ) -> Option<Self> {
        let mut src = metadata;
        let [name_len, version_len, kind, pc, dc] = array(&mut src)?;
        let carrier = match kind {
            1 => Carrier::Elf,
            2 => Carrier::Wasm,
            _ => return None,
        };
        let caps = u32::from_le_bytes(array(&mut src)?);
        let p_count = usize::from(pc);
        let d_count = usize::from(dc);
        let p_keys = keys(&mut src, p_count)?;
        let d_keys = keys(&mut src, d_count)?;
        let name = core::str::from_utf8(take(&mut src, usize::from(name_len))?).ok()?;
        let version = core::str::from_utf8(take(&mut src, usize::from(version_len))?).ok()?;
        if !src.is_empty() || !valid_name(name) || version.is_empty() || caps & !ALL_CAPS != 0 {
            return None;
        }
        Some(Self {
            name,
            version,
            carrier,
            caps,
            p_keys,
            p_count,
            d_keys,
            d_count,
            image,
            digest,
            revision,
            metadata,
        })
    }
}

impl<'a> Catalog<'a> {
    /// 目录只借用原始镜像及偏移表。结构检查无堆分配，来宾只在装配时校验所有摘要。
    pub fn parse(image: &'a [u8]) -> Option<Self> {
        let mut src = image.strip_prefix(MAGIC)?;
        let total = u32::from_le_bytes(array(&mut src)?) as usize;
        let [nb, np] = array(&mut src)?;
        let initial = u32::from_le_bytes(array(&mut src)?);
        let (nb, np) = (usize::from(nb), usize::from(np));
        if total != image.len() || total > CAPACITY || nb > np || np > MAX_CANDIDATES {
            return None;
        }
        let offsets = take(&mut src, (nb + np) * 4)?;
        let catalog = Self {
            image,
            offsets,
            blob_count: nb,
            initial,
        };
        if catalog.offset(0)? != HEADER_LEN + offsets.len() {
            return None;
        }
        let mut used = 0u32;
        for i in 0..np {
            let (index, revision, metadata) = catalog.record(i)?;
            let (digest, bytes) = catalog.blob(index)?;
            Package::decode(metadata, bytes, digest, revision)?;
            used |= 1 << index;
        }
        if u64::from(used) != (1u64 << nb) - 1 {
            return None;
        }
        catalog.validate_mask(initial).ok()?;
        Some(catalog)
    }

    fn offset(&self, i: usize) -> Option<usize> {
        if i == self.offsets.len() / 4 {
            return Some(self.image.len());
        }
        let raw = self.offsets.get(i * 4..)?.first_chunk()?;
        Some(u32::from_le_bytes(*raw) as usize)
    }

    fn item(&self, i: usize) -> Option<&'a [u8]> {
        self.image.get(self.offset(i)?..self.offset(i + 1)?)
    }

    fn blob(&self, i: usize) -> Option<([u8; 32], &'a [u8])> {
        if i >= self.blob_count {
            return None;
        }
        let mut src = self.item(i)?;
        let digest = array(&mut src)?;
        Some((digest, src))
    }

    fn record(&self, i: usize) -> Option<(usize, [u8; 32], &'a [u8])> {
        if i >= self.len() {
            return None;
        }
        let mut src = self.item(self.blob_count + i)?;
        let [index] = array(&mut src)?;
        let rev = array(&mut src)?;
        Some((usize::from(index), rev, src))
    }

    pub fn len(&self) -> usize {
        self.offsets.len() / 4 - self.blob_count
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn initial_mask(&self) -> u32 {
        self.initial
    }

    pub fn get(&self, i: usize) -> Option<Package<'a>> {
        let (index, rev, meta) = self.record(i)?;
        let (digest, image) = self.blob(index)?;
        Package::decode(meta, image, digest, rev)
    }

    pub fn find_version(&self, name: &str, version: &str) -> Option<(usize, Package<'a>)> {
        (0..self.len()).find_map(|i| {
            self.get(i)
                .filter(|p| p.name == name && p.version == version)
                .map(|p| (i, p))
        })
    }

    pub fn find_active(&self, name: &str, mask: u32) -> Option<(usize, Package<'a>)> {
        (0..self.len())
            .filter(|&i| mask & (1 << i) != 0)
            .find_map(|i| self.get(i).filter(|p| p.name == name).map(|p| (i, p)))
    }

    /// 同一目录内同名的各版共享 Cordis 身份。运行实例仍固定到具体候选槽。
    pub fn stable_name_id(&self, name: &str) -> Option<u32> {
        self.find_active(name, u32::MAX).map(|(i, _)| i as u32 + 1)
    }

    pub fn mask_for_revisions<'r>(
        &self,
        revisions: impl Iterator<Item = &'r [u8; 32]>,
    ) -> Result<u32, shared::Error> {
        let mut mask = 0u32;
        for revision in revisions {
            let slot = (0..self.len())
                .find(|&i| self.get(i).is_some_and(|p| p.revision == *revision))
                .ok_or(shared::Error::NotFound)?;
            let bit = 1u32 << slot;
            if mask & bit != 0 {
                return Err(shared::Error::InvalidArg);
            }
            mask |= bit;
        }
        self.validate_mask(mask)?;
        Ok(mask)
    }

    pub fn validate_mask(&self, mask: u32) -> Result<(), shared::Error> {
        if u64::from(mask) >> self.len() != 0 {
            return Err(shared::Error::InvalidArg);
        }
        if mask.count_ones() as usize > MAX_ENTRIES {
            return Err(shared::Error::NoSpace);
        }
        let mut rest = mask;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            let package = self.get(i).ok_or(shared::Error::InvalidArg)?;
            if self.find_active(package.name, rest).is_some() {
                return Err(shared::Error::InvalidArg);
            }
        }
        Ok(())
    }

    /// 每个非空、非注释行精确指定一个名称和版本。
    pub fn graph_mask(&self, graph: &[u8]) -> Result<u32, shared::Error> {
        use shared::Error;
        let text = core::str::from_utf8(graph).map_err(|_| Error::InvalidArg)?;
        let mut mask = 0;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let mut words = line.split_whitespace();
            let (Some(name), Some(version), None) = (words.next(), words.next(), words.next())
            else {
                return Err(Error::InvalidArg);
            };
            let (i, _) = self.find_version(name, version).ok_or(Error::NotFound)?;
            let bit = 1 << i;
            if mask & bit != 0 {
                return Err(Error::InvalidArg);
            }
            mask |= bit;
        }
        self.validate_mask(mask)?;
        Ok(mask)
    }

    /// 装配时验证每份代码、候选唯一性及所有清单修订。普通路径查询只解码所需条目。
    pub fn verify(&self) -> bool {
        for i in 0..self.blob_count {
            let Some((digest, image)) = self.blob(i) else {
                return false;
            };
            if content_digest(image) != digest
                || (0..i).any(|j| self.blob(j).is_some_and(|(d, _)| d == digest))
            {
                return false;
            }
        }
        for i in 0..self.len() {
            let Some(p) = self.get(i) else { return false };
            let magic = match p.carrier {
                Carrier::Elf => &crate::elf::ELF_MAGIC,
                Carrier::Wasm => &crate::elf::WASM_MAGIC,
            };
            if !p.image.starts_with(magic)
                || revision(p.metadata, &p.digest) != p.revision
                || self.find_version(p.name, p.version).map(|(slot, _)| slot) != Some(i)
            {
                return false;
            }
        }
        true
    }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn boot_catalog() -> Option<Catalog<'static>> {
    // 两个 Workspace 的 G/VS 页表把同一物理槽只读映射到此处，运行期间映像不可变。
    let window = unsafe { core::slice::from_raw_parts(CACHE_VA as *const u8, CAPACITY) };
    let size = u32::from_le_bytes(window[8..12].try_into().ok()?) as usize;
    Catalog::parse(window.get(..size)?)
}

#[cfg(all(not(target_os = "none"), any(feature = "pkgimg", test)))]
pub mod build;
