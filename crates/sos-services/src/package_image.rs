//! 声明式包清单与不可变代码共用一张镜像（v3），解码器只借用其字节。
//! 小端布局为 magic（`SOSPKG\0\x03`）、镜像长度 u32、载荷数和候选数 u8、
//! 初始多版本选择 `ActiveSelection` u64、绝对偏移表。
//! 表中先列载荷再列清单，每项用 u32 偏移指向其起始字节，最后一项延伸至镜像末尾。
//! 载荷为摘要 32B 与原文，清单为载荷序号 u8、修订 32B 与元数据。
//! 元数据依次为来源/名称/版本字节数、载体、提供/依赖键数（各 u8）、能力 u32、
//! 租户可见位图 `tenant_mask` u32、键表 u32[]、来源/名称/版本原文。

use crate::{
    asm_protocol::{MAX_ENTRIES, MAX_KEYS},
    cap_protocol::*,
};
use shared::Error;

/// 包目录物理槽 GPA（2MiB 大页，内核 U=0 只读，仅授权服务经 `KCAP_DEV_MAP` 只读映射）。
pub const CACHE_GPA: usize = 0x8960_0000;
/// 授权服务私密只读映射包目录的虚拟地址（2MiB 对齐，用户态非系统服务不映射）。
pub const CACHE_VA: usize = 0x4100_0000;
pub const CAPACITY: usize = 2 * 1024 * 1024;
pub const MAX_CANDIDATES: usize = u32::BITS as usize;
pub const OFFICIAL_SOURCE: &str = "official";
pub const REALM_DEFAULT: u32 = crate::asm_protocol::REALM_DEFAULT;
pub const MAX_REALM: u32 = crate::asm_protocol::MAX_REALM;

const MAGIC: &[u8; 8] = b"SOSPKG\0\x03";
const INITIAL_OFF: usize = MAGIC.len() + 4 + 2;
const HEADER_LEN: usize = INITIAL_OFF + 8;
// 清单修订取决于清单元数据（含 source 与 tenant_mask）及载荷，与打包顺序及初始图无关。
const REVISION_DOMAIN: &[u8; 8] = b"SOSPKG\0\x03";
const REALM_REV_DOMAIN: &[u8] = b"sos-realm-v1\0";
const ALL_CAPS: u32 = CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS;
const MAX_SOURCE_LEN: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Carrier {
    Elf = 1,
    Wasm = 2,
}

/// 打包的多版本 Realm 活动选择（最多 `MAX_ENTRIES = 4` 项，每 16 位槽编码 `(realm << 8) | (slot + 1)`）。
/// 规范形式：全部非零槽连续排列于低位并按 `(realm, slot)` 严格升序排列，保证逻辑等价集合位表示唯一。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveSelection(u64);

impl ActiveSelection {
    pub const EMPTY: Self = Self(0);

    #[inline]
    pub const fn to_u64(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }

    #[inline]
    const fn encode_lane(slot: usize, realm: u32) -> u16 {
        ((realm as u16) << 8) | ((slot as u16) + 1)
    }

    #[inline]
    const fn decode_lane(lane: u16) -> Option<(usize, u32)> {
        if lane == 0 {
            return None;
        }
        let realm = (lane >> 8) as u32;
        let slot_p1 = (lane & 0xFF) as usize;
        if realm < REALM_DEFAULT || realm > MAX_REALM || slot_p1 == 0 || slot_p1 > MAX_CANDIDATES {
            return None;
        }
        Some((slot_p1 - 1, realm))
    }

    #[inline]
    const fn lane(self, idx: usize) -> u16 {
        ((self.0 >> (idx * 16)) & 0xFFFF) as u16
    }

    /// 校验位图是否满足规范紧凑升序且每个非零槽具有合法 `(slot, realm)`。
    pub fn is_canonical(self) -> bool {
        let mut seen_zero = false;
        let mut prev = 0u16;
        for i in 0..MAX_ENTRIES {
            let lane = self.lane(i);
            if lane == 0 {
                seen_zero = true;
                continue;
            }
            if seen_zero || Self::decode_lane(lane).is_none() || lane <= prev {
                return false;
            }
            prev = lane;
        }
        true
    }

    pub fn try_insert(&mut self, slot: usize, realm: u32) -> Result<(), Error> {
        if slot >= MAX_CANDIDATES
            || !(REALM_DEFAULT..=MAX_REALM).contains(&realm)
            || !self.is_canonical()
        {
            return Err(Error::InvalidArg);
        }
        let new_lane = Self::encode_lane(slot, realm);
        let mut lanes = [0u16; MAX_ENTRIES];
        let mut count = 0usize;
        for i in 0..MAX_ENTRIES {
            let l = self.lane(i);
            if l == 0 {
                break;
            }
            if l == new_lane {
                return Err(Error::InvalidArg);
            }
            lanes[count] = l;
            count += 1;
        }
        if count >= MAX_ENTRIES {
            return Err(Error::NoSpace);
        }
        lanes[count] = new_lane;
        count += 1;
        // 插入排序：u16 升序等价于 (realm, slot) 字典升序。
        for i in 1..count {
            let mut j = i;
            while j > 0 && lanes[j - 1] > lanes[j] {
                lanes.swap(j - 1, j);
                j -= 1;
            }
        }
        let mut packed = 0u64;
        for (i, &l) in lanes.iter().enumerate().take(count) {
            packed |= u64::from(l) << (i * 16);
        }
        self.0 = packed;
        Ok(())
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (usize, u32)>) -> Result<Self, Error> {
        let mut sel = Self::EMPTY;
        for (slot, realm) in pairs {
            sel.try_insert(slot, realm)?;
        }
        Ok(sel)
    }

    pub fn iter(self) -> ActiveIter {
        ActiveIter { sel: self, idx: 0 }
    }

    pub fn len(self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    pub fn contains_slot(self, slot: usize) -> bool {
        self.iter().any(|(s, _)| s == slot)
    }

    pub fn contains(self, slot: usize, realm: u32) -> bool {
        self.iter().any(|(s, r)| s == slot && r == realm)
    }
}

pub struct ActiveIter {
    sel: ActiveSelection,
    idx: usize,
}

impl Iterator for ActiveIter {
    type Item = (usize, u32);

    fn next(&mut self) -> Option<Self::Item> {
        while self.idx < MAX_ENTRIES {
            let lane = self.sel.lane(self.idx);
            self.idx += 1;
            if let Some(pair) = ActiveSelection::decode_lane(lane) {
                return Some(pair);
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
pub struct Package<'a> {
    pub source: &'a str,
    pub name: &'a str,
    pub version: &'a str,
    pub carrier: Carrier,
    pub caps: u32,
    pub tenant_mask: u32,
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
    pub image: &'a [u8],
    pub digest: [u8; 32],
    pub revision: [u8; 32],
    metadata: &'a [u8],
}

impl<'a> Package<'a> {
    #[inline]
    pub fn is_official(&self) -> bool {
        self.source == OFFICIAL_SOURCE
    }

    #[inline]
    pub fn visible_to(&self, ws_id: u32) -> bool {
        ws_id < 32 && (self.tenant_mask & (1u32 << ws_id)) != 0
    }
}

pub struct Catalog<'a> {
    image: &'a [u8],
    offsets: &'a [u8],
    blob_count: usize,
    initial: u64,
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

pub fn valid_source(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= MAX_SOURCE_LEN
        && source
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.starts_with('@')
        && !name.contains(['/', '\0'])
        // 官方包最长的路径前缀是 /safe/；须能容纳分隔符及至少一个字节的文件名。
        && name.len() <= shared::app_fs::PATH_MAX - b"/safe/".len() - b"/x".len()
}

pub fn valid_identity(source: &str, name: &str) -> bool {
    if !valid_source(source) || !valid_name(name) {
        return false;
    }
    if source == OFFICIAL_SOURCE {
        true
    } else {
        // 第三方包须同时容纳 /pkg/@15/<source>/<name> 与 /safe/<source>/<name>/x（≤ PATH_MAX）。
        source.len() + 1 + name.len() <= shared::app_fs::PATH_MAX - b"/pkg/@15/".len()
    }
}

/// 解析 `@<realm>` 记号（允许 `1..=MAX_REALM`，禁止前导零）。
pub fn parse_realm_token(token: &str) -> Option<u32> {
    let digits = token.strip_prefix('@')?;
    if digits.is_empty() || digits.starts_with('0') {
        return None;
    }
    let mut val = 0u32;
    for b in digits.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    (REALM_DEFAULT..=MAX_REALM).contains(&val).then_some(val)
}

/// 解析 `/pkg/@<realm>` 挂载子目录名（仅非默认 Realm `2..=MAX_REALM` 拥有独立目录）。
pub fn parse_mount_realm(component: &str) -> Option<u32> {
    parse_realm_token(component).filter(|&r| r > REALM_DEFAULT)
}

/// 解析 `[source/]name` 包标识。未显式限定源时一律归属官方源（`OFFICIAL_SOURCE`）。
pub fn parse_package_spec(spec: &str) -> Option<(&str, &str)> {
    if let Some((source, name)) = spec.split_once('/') {
        if name.contains('/') || !valid_identity(source, name) {
            return None;
        }
        Some((source, name))
    } else if valid_name(spec) {
        Some((OFFICIAL_SOURCE, spec))
    } else {
        None
    }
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

fn write_str(out: &mut [u8], pos: &mut usize, s: &str) -> Result<(), Error> {
    let end = pos.checked_add(s.len()).ok_or(Error::NoSpace)?;
    out.get_mut(*pos..end)
        .ok_or(Error::NoSpace)?
        .copy_from_slice(s.as_bytes());
    *pos = end;
    Ok(())
}

fn write_u32_dec(out: &mut [u8], pos: &mut usize, mut v: u32) -> Result<(), Error> {
    let mut tmp = [0u8; 10];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let slice = &tmp[i..];
    let end = pos.checked_add(slice.len()).ok_or(Error::NoSpace)?;
    out.get_mut(*pos..end)
        .ok_or(Error::NoSpace)?
        .copy_from_slice(slice);
    *pos = end;
    Ok(())
}

impl<'a> Package<'a> {
    fn decode(
        metadata: &'a [u8],
        image: &'a [u8],
        digest: [u8; 32],
        revision: [u8; 32],
    ) -> Option<Self> {
        let mut src = metadata;
        let [source_len, name_len, version_len, kind, pc, dc] = array(&mut src)?;
        let carrier = match kind {
            1 => Carrier::Elf,
            2 => Carrier::Wasm,
            _ => return None,
        };
        let caps = u32::from_le_bytes(array(&mut src)?);
        let tenant_mask = u32::from_le_bytes(array(&mut src)?);
        let p_count = usize::from(pc);
        let d_count = usize::from(dc);
        let p_keys = keys(&mut src, p_count)?;
        let d_keys = keys(&mut src, d_count)?;
        let source = core::str::from_utf8(take(&mut src, usize::from(source_len))?).ok()?;
        let name = core::str::from_utf8(take(&mut src, usize::from(name_len))?).ok()?;
        let version = core::str::from_utf8(take(&mut src, usize::from(version_len))?).ok()?;
        if !src.is_empty()
            || !valid_identity(source, name)
            || version.is_empty()
            || caps & !ALL_CAPS != 0
            || tenant_mask == 0
        {
            return None;
        }
        Some(Self {
            source,
            name,
            version,
            carrier,
            caps,
            tenant_mask,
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
        let initial = u64::from_le_bytes(array(&mut src)?);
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
        catalog
            .validate_selection_structural(ActiveSelection::from_u64(initial))
            .ok()?;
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

    pub fn initial_selection(&self) -> ActiveSelection {
        ActiveSelection::from_u64(self.initial)
    }

    /// 按目标 Workspace 过滤初始启动图，确保私有租户候选绝不会漏入其他 Workspace。
    pub fn initial_selection_for_ws(&self, ws_id: u32) -> ActiveSelection {
        let mut sel = ActiveSelection::EMPTY;
        for (slot, realm) in self.initial_selection().iter() {
            if self.get(slot).is_some_and(|p| p.visible_to(ws_id)) {
                let _ = sel.try_insert(slot, realm);
            }
        }
        sel
    }

    pub fn get(&self, i: usize) -> Option<Package<'a>> {
        let (index, rev, meta) = self.record(i)?;
        let (digest, image) = self.blob(index)?;
        Package::decode(meta, image, digest, rev)
    }

    pub fn find_version(
        &self,
        source: &str,
        name: &str,
        version: &str,
    ) -> Option<(usize, Package<'a>)> {
        (0..self.len()).find_map(|i| {
            self.get(i)
                .filter(|p| p.source == source && p.name == name && p.version == version)
                .map(|p| (i, p))
        })
    }

    pub fn find_version_for_ws(
        &self,
        source: &str,
        name: &str,
        version: &str,
        ws_id: u32,
    ) -> Option<(usize, Package<'a>)> {
        (0..self.len()).find_map(|i| {
            self.get(i)
                .filter(|p| {
                    p.source == source
                        && p.name == name
                        && p.version == version
                        && p.visible_to(ws_id)
                })
                .map(|p| (i, p))
        })
    }

    /// 同一目录内相同 `(source, name)` 的各版本共享 Cordis 与私有空间身份；
    /// 官方源与第三方源同名包必须拥有不同 ID，彻底隔离 `/safe` 租约与 `/tmp` 内存树。
    pub fn stable_name_id(&self, source: &str, name: &str) -> Option<u32> {
        (0..self.len())
            .find(|&i| self.get(i).is_some_and(|p| p.source == source && p.name == name))
            .map(|i| i as u32 + 1)
    }

    /// 按 `[source/]name` 语义解析对 `ws_id` 可见的稳定包身份 ID。
    /// 未限定源时仅匹配官方源；租户不可见或不存在一律返回 `None`（防枚举）。
    pub fn find_visible_name_id(&self, spec: &str, ws_id: u32) -> Option<u32> {
        let (source, name) = parse_package_spec(spec)?;
        let visible = (0..self.len()).any(|i| {
            self.get(i)
                .is_some_and(|p| p.source == source && p.name == name && p.visible_to(ws_id))
        });
        if !visible {
            return None;
        }
        self.stable_name_id(source, name)
    }

    /// 解析 `/pkg/` 下的相对路径至对 `ws_id` 可见的活动 `(slot, realm, Package)`：
    /// - `<name>` -> 官方源 `@1`
    /// - `<source>/<name>`（`source != "official"` 且不以 `@` 开头）-> 第三方源 `@1`
    /// - `@<realm>/<name>`（`realm in 2..=15`）-> 官方源 `@<realm>`
    /// - `@<realm>/<source>/<name>`（`realm in 2..=15`, `source != "official"`）-> 第三方源 `@<realm>`
    pub fn find_active_path(
        &self,
        rel: &str,
        sel: ActiveSelection,
        ws_id: u32,
    ) -> Option<(usize, u32, Package<'a>)> {
        let (realm, rest) = if rel.starts_with('@') {
            let (r_tok, tail) = rel.split_once('/')?;
            (parse_mount_realm(r_tok)?, tail)
        } else {
            (REALM_DEFAULT, rel)
        };
        let (source, name) = if let Some((src, pkg_name)) = rest.split_once('/') {
            if pkg_name.contains('/')
                || src.starts_with('@')
                || src == OFFICIAL_SOURCE
                || !valid_identity(src, pkg_name)
            {
                return None;
            }
            (src, pkg_name)
        } else {
            if !valid_name(rest) {
                return None;
            }
            (OFFICIAL_SOURCE, rest)
        };
        for (slot, r) in sel.iter() {
            if r != realm {
                continue;
            }
            if let Some(pkg) = self.get(slot) {
                if pkg.visible_to(ws_id) && pkg.source == source && pkg.name == name {
                    return Some((slot, realm, pkg));
                }
            }
        }
        None
    }

    /// 校验 `ActiveSelection` 的结构合法性与同 Realm 名称/路径唯一性（与 Workspace 无关）。
    pub fn validate_selection_structural(&self, sel: ActiveSelection) -> Result<(), Error> {
        if !sel.is_canonical() {
            return Err(Error::InvalidArg);
        }
        let mut items: [(usize, u32); MAX_ENTRIES] = [(0, 0); MAX_ENTRIES];
        let mut count = 0usize;
        for (slot, realm) in sel.iter() {
            if slot >= self.len() || !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
                return Err(Error::InvalidArg);
            }
            let cur = self.get(slot).ok_or(Error::InvalidArg)?;
            for &(prev_slot, prev_realm) in &items[..count] {
                if prev_realm != realm {
                    continue;
                }
                let prev = self.get(prev_slot).ok_or(Error::InvalidArg)?;
                if prev.source == cur.source && prev.name == cur.name {
                    return Err(Error::InvalidArg);
                }
                // 防止同 Realm 下官方包名与第三方来源目录名在 /pkg 冲突。
                if (prev.is_official() && !cur.is_official() && prev.name == cur.source)
                    || (!prev.is_official() && cur.is_official() && prev.source == cur.name)
                {
                    return Err(Error::InvalidArg);
                }
            }
            items[count] = (slot, realm);
            count += 1;
        }
        Ok(())
    }

    /// 校验 `ActiveSelection` 对 `ws_id` 合法且所有候选均对该 Workspace 可见。
    /// 不可见租户候选返回 `Error::NotFound`（与不存在包保持一致，杜绝存在性侧信道）。
    pub fn validate_selection(&self, sel: ActiveSelection, ws_id: u32) -> Result<(), Error> {
        self.validate_selection_structural(sel)?;
        for (slot, _) in sel.iter() {
            let pkg = self.get(slot).ok_or(Error::InvalidArg)?;
            if !pkg.visible_to(ws_id) {
                return Err(Error::NotFound);
            }
        }
        Ok(())
    }

    /// 解析声明式多版本装配图：`[source/]name version [@realm]`。
    /// - 官方源优先：未限定 `source/` 时仅匹配 `source == "official"`；
    /// - 租户防枚举：对 `ws_id` 不可见的候选返回与不存在包完全相同的 `Error::NotFound`。
    pub fn parse_graph_for_ws(&self, graph: &[u8], ws_id: u32) -> Result<ActiveSelection, Error> {
        let text = core::str::from_utf8(graph).map_err(|_| Error::InvalidArg)?;
        let mut sel = ActiveSelection::EMPTY;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let mut words = line.split_whitespace();
            let (Some(spec), Some(version), opt_realm, None) =
                (words.next(), words.next(), words.next(), words.next())
            else {
                return Err(Error::InvalidArg);
            };
            let realm = match opt_realm {
                None => REALM_DEFAULT,
                Some(tok) => parse_realm_token(tok).ok_or(Error::InvalidArg)?,
            };
            let (source, name) = parse_package_spec(spec).ok_or(Error::InvalidArg)?;
            let (slot, _) = self
                .find_version_for_ws(source, name, version, ws_id)
                .ok_or(Error::NotFound)?;
            sel.try_insert(slot, realm)?;
        }
        self.validate_selection(sel, ws_id)?;
        Ok(sel)
    }

    /// 计算持久化用修订摘要：`@1` 沿用原始 `pkg.revision`，`@2..=@15` 绑定 Realm 域分离哈希。
    pub fn revision_for_realm(&self, slot: usize, realm: u32) -> Option<[u8; 32]> {
        if !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
            return None;
        }
        let pkg = self.get(slot)?;
        if realm == REALM_DEFAULT {
            Some(pkg.revision)
        } else {
            Some(
                *blake3::Hasher::new()
                    .update(REALM_REV_DOMAIN)
                    .update(&realm.to_le_bytes())
                    .update(&pkg.revision)
                    .finalize()
                    .as_bytes(),
            )
        }
    }

    /// 将持久化保存的修订摘要列表还原为对 `ws_id` 可见的多版本 `ActiveSelection`。
    pub fn selection_from_revisions<'r>(
        &self,
        revisions: impl Iterator<Item = &'r [u8; 32]>,
        ws_id: u32,
    ) -> Result<ActiveSelection, Error> {
        let mut sel = ActiveSelection::EMPTY;
        for rev in revisions {
            // 先匹配默认 Realm（零额外哈希），未命中再扫描非默认 Realm @2..=@15。
            let found = (0..self.len())
                .find_map(|slot| {
                    self.get(slot)
                        .filter(|p| p.visible_to(ws_id) && p.revision == *rev)
                        .map(|_| (slot, REALM_DEFAULT))
                })
                .or_else(|| {
                    (0..self.len()).find_map(|slot| {
                        let pkg = self.get(slot)?;
                        if !pkg.visible_to(ws_id) {
                            return None;
                        }
                        ((REALM_DEFAULT + 1)..=MAX_REALM).find_map(|realm| {
                            (self.revision_for_realm(slot, realm) == Some(*rev))
                                .then_some((slot, realm))
                        })
                    })
                });
            let (slot, realm) = found.ok_or(Error::NotFound)?;
            sel.try_insert(slot, realm)?;
        }
        self.validate_selection(sel, ws_id)?;
        Ok(sel)
    }

    /// 将当前多版本活动选择导出为规范、可确定性往返的声明式装配图文本。
    pub fn format_selection(
        &self,
        sel: ActiveSelection,
        ws_id: u32,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        self.validate_selection(sel, ws_id)?;
        let mut pos = 0usize;
        for (slot, realm) in sel.iter() {
            let pkg = self.get(slot).ok_or(Error::InvalidArg)?;
            if !pkg.is_official() {
                write_str(out, &mut pos, pkg.source)?;
                write_str(out, &mut pos, "/")?;
            }
            write_str(out, &mut pos, pkg.name)?;
            write_str(out, &mut pos, " ")?;
            write_str(out, &mut pos, pkg.version)?;
            if realm != REALM_DEFAULT {
                write_str(out, &mut pos, " @")?;
                write_u32_dec(out, &mut pos, realm)?;
            }
            write_str(out, &mut pos, "\n")?;
        }
        Ok(pos)
    }

    /// 装配时验证每份代码、候选 `(source, name, version)` 唯一性及所有清单修订。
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
                || self
                    .find_version(p.source, p.name, p.version)
                    .map(|(slot, _)| slot)
                    != Some(i)
            {
                return false;
            }
        }
        true
    }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
pub fn boot_catalog() -> Option<Catalog<'static>> {
    // 仅由 service-pm 经 KCAP_DEV_MAP 只读映射至本服务私有地址空间 CACHE_VA。
    let window = unsafe { core::slice::from_raw_parts(CACHE_VA as *const u8, CAPACITY) };
    let size = u32::from_le_bytes(window[8..12].try_into().ok()?) as usize;
    Catalog::parse(window.get(..size)?)
}

// ---------------------------------------------------------------------------
// 在线可写 `Lore CAS` 动态包表与静态/动态统一目录视图（`UnifiedCatalog`）
// ---------------------------------------------------------------------------

/// 静态只读包槽区间为 `0..16`，在线 `Lore CAS` 动态包槽区间为 `16..32`。
pub const DYN_PKG_SLOT_BASE: usize = 16;
pub const MAX_DYN_PACKAGES: usize = 16;
const _: () = assert!(DYN_PKG_SLOT_BASE + MAX_DYN_PACKAGES == MAX_CANDIDATES);

pub const MAX_DYN_SOURCE_LEN: usize = 24;
pub const MAX_DYN_NAME_LEN: usize = 32;
pub const MAX_DYN_VERSION_LEN: usize = 16;
pub const ALL_PKG_CAPS: u32 = ALL_CAPS;

/// 单条动态包元数据定长线编码长度（`240 = 10 × 24` 字节，纯 32B 内联 IPC 分 10 片零拷贝传输）。
pub const DYN_PKG_META_WIRE_LEN: usize = 240;
pub const DYN_PKG_META_PARTS: usize = DYN_PKG_META_WIRE_LEN / 24;

/// 在线安装请求头固定长度与魔数。
pub const DYN_PKG_INSTALL_HDR_LEN: usize = 128;
pub const DYN_PKG_INSTALL_MAGIC: [u8; 4] = *b"DPKI";

#[inline]
pub fn compute_content_digest(image: &[u8]) -> [u8; 32] {
    content_digest(image)
}

/// 动态包准入标志：处于隔离检疫期（`[dyn,quarantine]`），在通过原生检疫沙盒试跑前硬阻断激活。
pub const DYN_PKG_FLAG_QUARANTINED: u8 = 1 << 0;
/// 动态包准入标志：已通过隔离检疫沙盒试跑并原子晋升（`[dyn,verified]`）。
pub const DYN_PKG_FLAG_VERIFIED: u8 = 1 << 1;
/// 合法动态包准入标志位掩码（`QUARANTINED` 与 `VERIFIED` 严格互斥）。
pub const DYN_PKG_FLAGS_MASK: u8 = DYN_PKG_FLAG_QUARANTINED | DYN_PKG_FLAG_VERIFIED;

#[inline]
pub const fn valid_dyn_pkg_flags(flags: u8) -> bool {
    (flags & !DYN_PKG_FLAGS_MASK) == 0 && (flags & DYN_PKG_FLAGS_MASK) != DYN_PKG_FLAGS_MASK
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynPkgMeta {
    pub active: bool,
    pub slot_offset: u8,
    pub carrier: Carrier,
    pub p_count: u8,
    pub d_count: u8,
    pub source_len: u8,
    pub name_len: u8,
    pub version_len: u8,
    pub flags: u8,
    pub caps: u32,
    pub tenant_mask: u32,
    pub payload_len: u32,
    pub p_keys: [u32; MAX_KEYS],
    pub d_keys: [u32; MAX_KEYS],
    pub payload_rev: [u8; 32],
    pub digest: [u8; 32],
    pub revision: [u8; 32],
    pub source: [u8; MAX_DYN_SOURCE_LEN],
    pub name: [u8; MAX_DYN_NAME_LEN],
    pub version: [u8; MAX_DYN_VERSION_LEN],
}

impl DynPkgMeta {
    pub const EMPTY: Self = Self {
        active: false,
        slot_offset: 0,
        carrier: Carrier::Elf,
        p_count: 0,
        d_count: 0,
        source_len: 0,
        name_len: 0,
        version_len: 0,
        flags: 0,
        caps: 0,
        tenant_mask: 0,
        payload_len: 0,
        p_keys: [0; MAX_KEYS],
        d_keys: [0; MAX_KEYS],
        payload_rev: [0; 32],
        digest: [0; 32],
        revision: [0; 32],
        source: [0; MAX_DYN_SOURCE_LEN],
        name: [0; MAX_DYN_NAME_LEN],
        version: [0; MAX_DYN_VERSION_LEN],
    };

    #[inline]
    pub fn source_str(&self) -> &str {
        let n = (self.source_len as usize).min(MAX_DYN_SOURCE_LEN);
        core::str::from_utf8(&self.source[..n]).unwrap_or("")
    }

    #[inline]
    pub fn name_str(&self) -> &str {
        let n = (self.name_len as usize).min(MAX_DYN_NAME_LEN);
        core::str::from_utf8(&self.name[..n]).unwrap_or("")
    }

    #[inline]
    pub fn version_str(&self) -> &str {
        let n = (self.version_len as usize).min(MAX_DYN_VERSION_LEN);
        core::str::from_utf8(&self.version[..n]).unwrap_or("")
    }

    #[inline]
    pub fn is_official(&self) -> bool {
        self.source_str() == OFFICIAL_SOURCE
    }

    #[inline]
    pub fn visible_to(&self, ws_id: u32) -> bool {
        ws_id < 32 && (self.tenant_mask & (1u32 << ws_id)) != 0
    }

    pub fn encode_wire(&self) -> [u8; DYN_PKG_META_WIRE_LEN] {
        let mut out = [0u8; DYN_PKG_META_WIRE_LEN];
        out[0] = u8::from(self.active);
        out[1] = self.slot_offset;
        out[2] = self.carrier as u8;
        out[3] = self.p_count;
        out[4] = self.d_count;
        out[5] = self.source_len;
        out[6] = self.name_len;
        out[7] = self.version_len;
        out[8..12].copy_from_slice(&self.caps.to_le_bytes());
        out[12..16].copy_from_slice(&self.tenant_mask.to_le_bytes());
        out[16..20].copy_from_slice(&self.payload_len.to_le_bytes());
        for (i, &k) in self.p_keys.iter().enumerate() {
            let off = 20 + i * 4;
            out[off..off + 4].copy_from_slice(&k.to_le_bytes());
        }
        for (i, &k) in self.d_keys.iter().enumerate() {
            let off = 36 + i * 4;
            out[off..off + 4].copy_from_slice(&k.to_le_bytes());
        }
        out[52..84].copy_from_slice(&self.payload_rev);
        out[84..116].copy_from_slice(&self.digest);
        out[116..148].copy_from_slice(&self.revision);
        out[148..172].copy_from_slice(&self.source);
        out[172..204].copy_from_slice(&self.name);
        out[204..220].copy_from_slice(&self.version);
        out[220] = self.flags;
        out
    }

    pub fn decode_wire(raw: &[u8; DYN_PKG_META_WIRE_LEN]) -> Option<Self> {
        let active = raw[0] != 0;
        let slot_offset = raw[1];
        if usize::from(slot_offset) >= MAX_DYN_PACKAGES {
            return None;
        }
        let carrier = match raw[2] {
            1 => Carrier::Elf,
            2 => Carrier::Wasm,
            _ => return None,
        };
        let p_count = raw[3];
        let d_count = raw[4];
        let source_len = raw[5];
        let name_len = raw[6];
        let version_len = raw[7];
        if usize::from(p_count) > MAX_KEYS
            || usize::from(d_count) > MAX_KEYS
            || source_len == 0
            || usize::from(source_len) > MAX_DYN_SOURCE_LEN
            || name_len == 0
            || usize::from(name_len) > MAX_DYN_NAME_LEN
            || version_len == 0
            || usize::from(version_len) > MAX_DYN_VERSION_LEN
        {
            return None;
        }
        let caps = u32::from_le_bytes(raw[8..12].try_into().ok()?);
        let tenant_mask = u32::from_le_bytes(raw[12..16].try_into().ok()?);
        let payload_len = u32::from_le_bytes(raw[16..20].try_into().ok()?);
        if caps & !ALL_CAPS != 0 || tenant_mask == 0 || payload_len == 0 {
            return None;
        }
        let mut p_keys = [0u32; MAX_KEYS];
        for (i, slot) in p_keys.iter_mut().enumerate() {
            let off = 20 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().ok()?);
        }
        let mut d_keys = [0u32; MAX_KEYS];
        for (i, slot) in d_keys.iter_mut().enumerate() {
            let off = 36 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().ok()?);
        }
        let mut payload_rev = [0u8; 32];
        payload_rev.copy_from_slice(&raw[52..84]);
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&raw[84..116]);
        let mut rev = [0u8; 32];
        rev.copy_from_slice(&raw[116..148]);
        let mut source = [0u8; MAX_DYN_SOURCE_LEN];
        source.copy_from_slice(&raw[148..172]);
        let mut name = [0u8; MAX_DYN_NAME_LEN];
        name.copy_from_slice(&raw[172..204]);
        let mut version = [0u8; MAX_DYN_VERSION_LEN];
        version.copy_from_slice(&raw[204..220]);
        let flags = raw[220];
        if !valid_dyn_pkg_flags(flags) {
            return None;
        }
        let src_s = core::str::from_utf8(&source[..usize::from(source_len)]).ok()?;
        let name_s = core::str::from_utf8(&name[..usize::from(name_len)]).ok()?;
        let _ver_s = core::str::from_utf8(&version[..usize::from(version_len)]).ok()?;
        if !valid_identity(src_s, name_s) {
            return None;
        }
        Some(Self {
            active,
            slot_offset,
            carrier,
            p_count,
            d_count,
            source_len,
            name_len,
            version_len,
            flags,
            caps,
            tenant_mask,
            payload_len,
            p_keys,
            d_keys,
            payload_rev,
            digest,
            revision: rev,
            source,
            name,
            version,
        })
    }
}

/// 按 `SOSPKG\0\x03` 规范元数据布局计算动态包的修订摘要（与静态打包器同域一致）。
pub fn compute_dyn_pkg_revision(meta: &DynPkgMeta) -> [u8; 32] {
    let mut buf = [0u8; 128];
    let pc = (meta.p_count as usize).min(MAX_KEYS);
    let dc = (meta.d_count as usize).min(MAX_KEYS);
    let sl = (meta.source_len as usize).min(MAX_DYN_SOURCE_LEN);
    let nl = (meta.name_len as usize).min(MAX_DYN_NAME_LEN);
    let vl = (meta.version_len as usize).min(MAX_DYN_VERSION_LEN);
    buf[0] = sl as u8;
    buf[1] = nl as u8;
    buf[2] = vl as u8;
    buf[3] = meta.carrier as u8;
    buf[4] = pc as u8;
    buf[5] = dc as u8;
    buf[6..10].copy_from_slice(&meta.caps.to_le_bytes());
    buf[10..14].copy_from_slice(&meta.tenant_mask.to_le_bytes());
    let mut pos = 14usize;
    for &k in meta.p_keys[..pc].iter().chain(&meta.d_keys[..dc]) {
        buf[pos..pos + 4].copy_from_slice(&k.to_le_bytes());
        pos += 4;
    }
    buf[pos..pos + sl].copy_from_slice(&meta.source[..sl]);
    pos += sl;
    buf[pos..pos + nl].copy_from_slice(&meta.name[..nl]);
    pos += nl;
    buf[pos..pos + vl].copy_from_slice(&meta.version[..vl]);
    pos += vl;
    revision(&buf[..pos], &meta.digest)
}

/// 在线包安装请求头（128B）：
/// - `Shell -> ASM` (`CMD_PKG_INSTALL`)：头后紧随 `path_len` 字节的 VFS 可执行文件路径；
/// - `ASM -> Store` (`CMD_DYN_PKG_INSTALL`)：头后紧随 `payload_len` 字节的 ELF/WASM 二进制原文。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynPkgInstallHeader {
    pub source_len: u8,
    pub name_len: u8,
    pub version_len: u8,
    pub flags: u8,
    pub p_count: u8,
    pub d_count: u8,
    pub path_len: u16,
    pub caps: u32,
    pub tenant_mask: u32,
    pub payload_len: u32,
    pub p_keys: [u32; MAX_KEYS],
    pub d_keys: [u32; MAX_KEYS],
    pub source: [u8; MAX_DYN_SOURCE_LEN],
    pub name: [u8; MAX_DYN_NAME_LEN],
    pub version: [u8; MAX_DYN_VERSION_LEN],
}

impl DynPkgInstallHeader {
    pub const EMPTY: Self = Self {
        source_len: 0,
        name_len: 0,
        version_len: 0,
        flags: 0,
        p_count: 0,
        d_count: 0,
        path_len: 0,
        caps: 0,
        tenant_mask: u32::MAX,
        payload_len: 0,
        p_keys: [0; MAX_KEYS],
        d_keys: [0; MAX_KEYS],
        source: [0; MAX_DYN_SOURCE_LEN],
        name: [0; MAX_DYN_NAME_LEN],
        version: [0; MAX_DYN_VERSION_LEN],
    };

    pub fn from_spec(
        source: &str,
        name: &str,
        version: &str,
        p_keys: &[u32],
        d_keys: &[u32],
        caps: u32,
        tenant_mask: u32,
    ) -> Result<Self, Error> {
        if !valid_identity(source, name)
            || source.len() > MAX_DYN_SOURCE_LEN
            || name.len() > MAX_DYN_NAME_LEN
            || version.is_empty()
            || version.len() > MAX_DYN_VERSION_LEN
            || version
                .bytes()
                .any(|b| b == 0 || b.is_ascii_whitespace() || b.is_ascii_control())
            || p_keys.len() > MAX_KEYS
            || d_keys.len() > MAX_KEYS
            || (caps & !ALL_CAPS) != 0
            || tenant_mask == 0
        {
            return Err(Error::InvalidArg);
        }
        let mut hdr = Self::EMPTY;
        hdr.source_len = source.len() as u8;
        hdr.name_len = name.len() as u8;
        hdr.version_len = version.len() as u8;
        hdr.p_count = p_keys.len() as u8;
        hdr.d_count = d_keys.len() as u8;
        hdr.caps = caps;
        hdr.tenant_mask = tenant_mask;
        hdr.source[..source.len()].copy_from_slice(source.as_bytes());
        hdr.name[..name.len()].copy_from_slice(name.as_bytes());
        hdr.version[..version.len()].copy_from_slice(version.as_bytes());
        for (i, &k) in p_keys.iter().enumerate() {
            if p_keys[..i].contains(&k) {
                return Err(Error::InvalidArg);
            }
            hdr.p_keys[i] = k;
        }
        for (i, &k) in d_keys.iter().enumerate() {
            if d_keys[..i].contains(&k) {
                return Err(Error::InvalidArg);
            }
            hdr.d_keys[i] = k;
        }
        Ok(hdr)
    }

    pub fn source_str(&self) -> Option<&str> {
        let n = usize::from(self.source_len);
        if n == 0 || n > MAX_DYN_SOURCE_LEN {
            return None;
        }
        core::str::from_utf8(&self.source[..n]).ok()
    }

    pub fn name_str(&self) -> Option<&str> {
        let n = usize::from(self.name_len);
        if n == 0 || n > MAX_DYN_NAME_LEN {
            return None;
        }
        core::str::from_utf8(&self.name[..n]).ok()
    }

    pub fn version_str(&self) -> Option<&str> {
        let n = usize::from(self.version_len);
        if n == 0 || n > MAX_DYN_VERSION_LEN {
            return None;
        }
        core::str::from_utf8(&self.version[..n]).ok()
    }

    pub fn encode(&self, out: &mut [u8; DYN_PKG_INSTALL_HDR_LEN]) {
        *out = [0u8; DYN_PKG_INSTALL_HDR_LEN];
        out[0..4].copy_from_slice(&DYN_PKG_INSTALL_MAGIC);
        out[4] = self.source_len;
        out[5] = self.name_len;
        out[6] = self.version_len;
        out[7] = self.flags;
        out[8] = self.p_count;
        out[9] = self.d_count;
        out[10..12].copy_from_slice(&self.path_len.to_le_bytes());
        out[12..16].copy_from_slice(&self.caps.to_le_bytes());
        out[16..20].copy_from_slice(&self.tenant_mask.to_le_bytes());
        out[20..24].copy_from_slice(&self.payload_len.to_le_bytes());
        for (i, &k) in self.p_keys.iter().enumerate() {
            let off = 24 + i * 4;
            out[off..off + 4].copy_from_slice(&k.to_le_bytes());
        }
        for (i, &k) in self.d_keys.iter().enumerate() {
            let off = 40 + i * 4;
            out[off..off + 4].copy_from_slice(&k.to_le_bytes());
        }
        out[56..80].copy_from_slice(&self.source);
        out[80..112].copy_from_slice(&self.name);
        out[112..128].copy_from_slice(&self.version);
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        if raw.len() < DYN_PKG_INSTALL_HDR_LEN || raw[0..4] != DYN_PKG_INSTALL_MAGIC {
            return None;
        }
        let source_len = raw[4];
        let name_len = raw[5];
        let version_len = raw[6];
        let flags = raw[7];
        let p_count = raw[8];
        let d_count = raw[9];
        if !valid_dyn_pkg_flags(flags)
            || usize::from(source_len) > MAX_DYN_SOURCE_LEN
            || usize::from(name_len) > MAX_DYN_NAME_LEN
            || usize::from(version_len) > MAX_DYN_VERSION_LEN
            || usize::from(p_count) > MAX_KEYS
            || usize::from(d_count) > MAX_KEYS
        {
            return None;
        }
        let path_len = u16::from_le_bytes([raw[10], raw[11]]);
        let caps = u32::from_le_bytes(raw[12..16].try_into().ok()?);
        let tenant_mask = u32::from_le_bytes(raw[16..20].try_into().ok()?);
        let payload_len = u32::from_le_bytes(raw[20..24].try_into().ok()?);
        let mut p_keys = [0u32; MAX_KEYS];
        for (i, slot) in p_keys.iter_mut().enumerate() {
            let off = 24 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().ok()?);
        }
        let mut d_keys = [0u32; MAX_KEYS];
        for (i, slot) in d_keys.iter_mut().enumerate() {
            let off = 40 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().ok()?);
        }
        let mut source = [0u8; MAX_DYN_SOURCE_LEN];
        source.copy_from_slice(&raw[56..80]);
        let mut name = [0u8; MAX_DYN_NAME_LEN];
        name.copy_from_slice(&raw[80..112]);
        let mut version = [0u8; MAX_DYN_VERSION_LEN];
        version.copy_from_slice(&raw[112..128]);
        let hdr = Self {
            source_len,
            name_len,
            version_len,
            flags,
            p_count,
            d_count,
            path_len,
            caps,
            tenant_mask,
            payload_len,
            p_keys,
            d_keys,
            source,
            name,
            version,
        };
        let s = hdr.source_str()?;
        let n = hdr.name_str()?;
        let v = hdr.version_str()?;
        if !valid_identity(s, n)
            || v.bytes()
                .any(|b| b == 0 || b.is_ascii_whitespace() || b.is_ascii_control())
            || (caps & !ALL_CAPS) != 0
            || tenant_mask == 0
        {
            return None;
        }
        for i in 0..usize::from(p_count) {
            if p_keys[..i].contains(&p_keys[i]) {
                return None;
            }
        }
        for i in 0..usize::from(d_count) {
            if d_keys[..i].contains(&d_keys[i]) {
                return None;
            }
        }
        Some(hdr)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DynPkgTable {
    pub entries: [DynPkgMeta; MAX_DYN_PACKAGES],
    pub active_bitmap: u16,
}

impl DynPkgTable {
    pub const EMPTY: Self = Self {
        entries: [DynPkgMeta::EMPTY; MAX_DYN_PACKAGES],
        active_bitmap: 0,
    };

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.active_bitmap == 0
    }

    #[inline]
    pub fn get_offset(&self, slot_offset: usize) -> Option<&DynPkgMeta> {
        if slot_offset >= MAX_DYN_PACKAGES || (self.active_bitmap & (1u16 << slot_offset)) == 0 {
            return None;
        }
        let e = &self.entries[slot_offset];
        e.active.then_some(e)
    }

    pub fn insert(&mut self, mut meta: DynPkgMeta) {
        let idx = usize::from(meta.slot_offset);
        if idx < MAX_DYN_PACKAGES {
            meta.active = true;
            self.entries[idx] = meta;
            self.active_bitmap |= 1u16 << idx;
        }
    }

    /// 通过调用方提供的队列安全 32B 内联 RPC 闭包从 `service-store` 拉取活跃动态包表（零 2 MiB 块映射）。
    pub fn query_with(mut rpc: impl FnMut(&shared::Message) -> Option<shared::Message>) -> Self {
        let mut req = shared::Message::new();
        req.payload[0] = crate::store_protocol::CMD_DYN_PKG_QUERY;
        req.payload[1] = 0xFF;
        let Some(rep) = rpc(&req) else {
            return Self::EMPTY;
        };
        if rep.payload[0] != crate::store_protocol::CMD_DYN_PKG_QUERY
            || u32::from_le_bytes([rep.payload[4], rep.payload[5], rep.payload[6], rep.payload[7]])
                != crate::store_protocol::ERR_SUCCESS
        {
            return Self::EMPTY;
        }
        let bitmap = u64::from_le_bytes(rep.payload[8..16].try_into().unwrap_or([0; 8])) as u16;
        if bitmap == 0 {
            return Self::EMPTY;
        }
        let mut table = Self::EMPTY;
        for slot_off in 0..MAX_DYN_PACKAGES {
            if (bitmap & (1u16 << slot_off)) == 0 {
                continue;
            }
            let mut wire = [0u8; DYN_PKG_META_WIRE_LEN];
            let mut ok = true;
            for part in 0..DYN_PKG_META_PARTS {
                let mut preq = shared::Message::new();
                preq.payload[0] = crate::store_protocol::CMD_DYN_PKG_QUERY;
                preq.payload[1] = slot_off as u8;
                preq.payload[2] = part as u8;
                let Some(prep) = rpc(&preq) else {
                    ok = false;
                    break;
                };
                if prep.payload[0] != crate::store_protocol::CMD_DYN_PKG_QUERY
                    || u32::from_le_bytes([
                        prep.payload[4],
                        prep.payload[5],
                        prep.payload[6],
                        prep.payload[7],
                    ]) != crate::store_protocol::ERR_SUCCESS
                {
                    ok = false;
                    break;
                }
                wire[part * 24..(part + 1) * 24].copy_from_slice(&prep.payload[8..32]);
            }
            if ok {
                if let Some(meta) = DynPkgMeta::decode_wire(&wire) {
                    if usize::from(meta.slot_offset) == slot_off && meta.active {
                        table.insert(meta);
                    }
                }
            }
        }
        table
    }
}

/// 静态只读包（槽 `0..15`）或在线 `Lore CAS` 动态包（槽 `16..31`）的统一投影条目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry<'a> {
    pub slot: usize,
    pub source: &'a str,
    pub name: &'a str,
    pub version: &'a str,
    pub carrier: Carrier,
    pub caps: u32,
    pub tenant_mask: u32,
    pub p_keys: [u32; MAX_KEYS],
    pub p_count: usize,
    pub d_keys: [u32; MAX_KEYS],
    pub d_count: usize,
    pub digest: [u8; 32],
    pub revision: [u8; 32],
    pub static_image: Option<&'a [u8]>,
    pub dyn_payload_rev: Option<[u8; 32]>,
    pub payload_len: usize,
    pub dyn_flags: u8,
}

impl<'a> CatalogEntry<'a> {
    #[inline]
    pub fn is_dynamic(&self) -> bool {
        self.slot >= DYN_PKG_SLOT_BASE
    }

    #[inline]
    pub const fn is_quarantined(&self) -> bool {
        (self.dyn_flags & DYN_PKG_FLAG_QUARANTINED) != 0
    }

    #[inline]
    pub const fn is_verified_dyn(&self) -> bool {
        (self.dyn_flags & DYN_PKG_FLAG_VERIFIED) != 0
    }

    #[inline]
    pub fn is_official(&self) -> bool {
        self.source == OFFICIAL_SOURCE
    }

    #[inline]
    pub fn visible_to(&self, ws_id: u32) -> bool {
        ws_id < 32 && (self.tenant_mask & (1u32 << ws_id)) != 0
    }
}

/// 融合静态启动包目录（`0..15`）与本工作区在线 `Lore CAS` 动态包表（`16..31`）的统一目录。
pub struct UnifiedCatalog<'cat> {
    static_cat: Option<Catalog<'cat>>,
    dyn_table: DynPkgTable,
}

impl<'cat> UnifiedCatalog<'cat> {
    pub fn new(static_cat: Option<Catalog<'cat>>, dyn_table: DynPkgTable) -> Self {
        Self {
            static_cat,
            dyn_table,
        }
    }

    #[inline]
    pub fn static_catalog(&self) -> Option<&Catalog<'cat>> {
        self.static_cat.as_ref()
    }

    #[inline]
    pub fn dyn_table(&self) -> &DynPkgTable {
        &self.dyn_table
    }

    pub fn initial_selection_for_ws(&self, ws_id: u32) -> ActiveSelection {
        self.static_cat
            .as_ref()
            .map_or(ActiveSelection::EMPTY, |c| c.initial_selection_for_ws(ws_id))
    }

    pub fn get<'s>(&'s self, slot: usize) -> Option<CatalogEntry<'s>>
    where
        'cat: 's,
    {
        if slot < DYN_PKG_SLOT_BASE {
            let c = self.static_cat.as_ref()?;
            if slot >= c.len() {
                return None;
            }
            let p = c.get(slot)?;
            Some(CatalogEntry {
                slot,
                source: p.source,
                name: p.name,
                version: p.version,
                carrier: p.carrier,
                caps: p.caps,
                tenant_mask: p.tenant_mask,
                p_keys: p.p_keys,
                p_count: p.p_count,
                d_keys: p.d_keys,
                d_count: p.d_count,
                digest: p.digest,
                revision: p.revision,
                static_image: Some(p.image),
                dyn_payload_rev: None,
                payload_len: p.image.len(),
                dyn_flags: 0,
            })
        } else if slot < MAX_CANDIDATES {
            let d = self.dyn_table.get_offset(slot - DYN_PKG_SLOT_BASE)?;
            Some(CatalogEntry {
                slot,
                source: d.source_str(),
                name: d.name_str(),
                version: d.version_str(),
                carrier: d.carrier,
                caps: d.caps,
                tenant_mask: d.tenant_mask,
                p_keys: d.p_keys,
                p_count: d.p_count as usize,
                d_keys: d.d_keys,
                d_count: d.d_count as usize,
                digest: d.digest,
                revision: d.revision,
                static_image: None,
                dyn_payload_rev: Some(d.payload_rev),
                payload_len: d.payload_len as usize,
                dyn_flags: d.flags,
            })
        } else {
            None
        }
    }

    pub fn iter_slots<'s>(&'s self) -> impl Iterator<Item = (usize, CatalogEntry<'s>)> + 's
    where
        'cat: 's,
    {
        (0..MAX_CANDIDATES).filter_map(move |slot| self.get(slot).map(|e| (slot, e)))
    }

    pub fn find_version<'s>(
        &'s self,
        source: &str,
        name: &str,
        version: &str,
    ) -> Option<(usize, CatalogEntry<'s>)>
    where
        'cat: 's,
    {
        self.iter_slots()
            .find(|(_, p)| p.source == source && p.name == name && p.version == version)
    }

    pub fn find_version_for_ws<'s>(
        &'s self,
        source: &str,
        name: &str,
        version: &str,
        ws_id: u32,
    ) -> Option<(usize, CatalogEntry<'s>)>
    where
        'cat: 's,
    {
        self.iter_slots().find(|(_, p)| {
            p.source == source && p.name == name && p.version == version && p.visible_to(ws_id)
        })
    }

    /// 静态槽（`1..=16`）与动态槽（`17..=32`）统一稳定包身份 ID：
    /// 若静态目录已含相同 `(source, name)`，动态新版本自动复用该静态身份 ID（共享 `/safe` 租约与 `/tmp` 命名空间）；
    /// 否则分配最低匹配动态槽 `slot + 1`（`17..=32`）。
    pub fn stable_name_id(&self, source: &str, name: &str) -> Option<u32> {
        self.iter_slots()
            .find(|(_, p)| p.source == source && p.name == name)
            .map(|(slot, _)| slot as u32 + 1)
    }

    pub fn find_visible_name_id(&self, spec: &str, ws_id: u32) -> Option<u32> {
        let (source, name) = parse_package_spec(spec)?;
        let visible = self
            .iter_slots()
            .any(|(_, p)| p.source == source && p.name == name && p.visible_to(ws_id));
        if !visible {
            return None;
        }
        self.stable_name_id(source, name)
    }

    pub fn find_active_path<'s>(
        &'s self,
        rel: &str,
        sel: ActiveSelection,
        ws_id: u32,
    ) -> Option<(usize, u32, CatalogEntry<'s>)>
    where
        'cat: 's,
    {
        let (realm, rest) = if rel.starts_with('@') {
            let (r_tok, tail) = rel.split_once('/')?;
            (parse_mount_realm(r_tok)?, tail)
        } else {
            (REALM_DEFAULT, rel)
        };
        let (source, name) = if let Some((src, pkg_name)) = rest.split_once('/') {
            if pkg_name.contains('/')
                || src.starts_with('@')
                || src == OFFICIAL_SOURCE
                || !valid_identity(src, pkg_name)
            {
                return None;
            }
            (src, pkg_name)
        } else {
            if !valid_name(rest) {
                return None;
            }
            (OFFICIAL_SOURCE, rest)
        };
        for (slot, r) in sel.iter() {
            if r != realm {
                continue;
            }
            if let Some(pkg) = self.get(slot) {
                if pkg.visible_to(ws_id) && pkg.source == source && pkg.name == name {
                    return Some((slot, realm, pkg));
                }
            }
        }
        None
    }

    pub fn validate_selection_structural(&self, sel: ActiveSelection) -> Result<(), Error> {
        if !sel.is_canonical() {
            return Err(Error::InvalidArg);
        }
        let mut items: [(usize, u32); MAX_ENTRIES] = [(0, 0); MAX_ENTRIES];
        let mut count = 0usize;
        for (slot, realm) in sel.iter() {
            if slot >= MAX_CANDIDATES || !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
                return Err(Error::InvalidArg);
            }
            let cur = self.get(slot).ok_or(Error::InvalidArg)?;
            for &(prev_slot, prev_realm) in &items[..count] {
                if prev_realm != realm {
                    continue;
                }
                let prev = self.get(prev_slot).ok_or(Error::InvalidArg)?;
                if prev.source == cur.source && prev.name == cur.name {
                    return Err(Error::InvalidArg);
                }
                if (prev.is_official() && !cur.is_official() && prev.name == cur.source)
                    || (!prev.is_official() && cur.is_official() && prev.source == cur.name)
                {
                    return Err(Error::InvalidArg);
                }
            }
            items[count] = (slot, realm);
            count += 1;
        }
        Ok(())
    }

    pub fn validate_selection(&self, sel: ActiveSelection, ws_id: u32) -> Result<(), Error> {
        self.validate_selection_structural(sel)?;
        for (slot, _) in sel.iter() {
            let pkg = self.get(slot).ok_or(Error::InvalidArg)?;
            if !pkg.visible_to(ws_id) {
                return Err(Error::NotFound);
            }
            if pkg.is_quarantined() {
                return Err(Error::CapDenied);
            }
        }
        Ok(())
    }

    pub fn parse_graph_for_ws(&self, graph: &[u8], ws_id: u32) -> Result<ActiveSelection, Error> {
        let text = core::str::from_utf8(graph).map_err(|_| Error::InvalidArg)?;
        let mut sel = ActiveSelection::EMPTY;
        for line in text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
        {
            let mut words = line.split_whitespace();
            let (Some(spec), Some(version), opt_realm, None) =
                (words.next(), words.next(), words.next(), words.next())
            else {
                return Err(Error::InvalidArg);
            };
            let realm = match opt_realm {
                None => REALM_DEFAULT,
                Some(tok) => parse_realm_token(tok).ok_or(Error::InvalidArg)?,
            };
            let (source, name) = parse_package_spec(spec).ok_or(Error::InvalidArg)?;
            let (slot, _) = self
                .find_version_for_ws(source, name, version, ws_id)
                .ok_or(Error::NotFound)?;
            sel.try_insert(slot, realm)?;
        }
        self.validate_selection(sel, ws_id)?;
        Ok(sel)
    }

    pub fn revision_for_realm(&self, slot: usize, realm: u32) -> Option<[u8; 32]> {
        if !(REALM_DEFAULT..=MAX_REALM).contains(&realm) {
            return None;
        }
        let pkg = self.get(slot)?;
        if realm == REALM_DEFAULT {
            Some(pkg.revision)
        } else {
            Some(
                *blake3::Hasher::new()
                    .update(REALM_REV_DOMAIN)
                    .update(&realm.to_le_bytes())
                    .update(&pkg.revision)
                    .finalize()
                    .as_bytes(),
            )
        }
    }

    pub fn selection_from_revisions<'r>(
        &self,
        revisions: impl Iterator<Item = &'r [u8; 32]>,
        ws_id: u32,
    ) -> Result<ActiveSelection, Error> {
        let mut sel = ActiveSelection::EMPTY;
        for rev in revisions {
            let found = self
                .iter_slots()
                .find_map(|(slot, p)| {
                    (p.visible_to(ws_id) && p.revision == *rev).then_some((slot, REALM_DEFAULT))
                })
                .or_else(|| {
                    self.iter_slots().find_map(|(slot, p)| {
                        if !p.visible_to(ws_id) {
                            return None;
                        }
                        ((REALM_DEFAULT + 1)..=MAX_REALM).find_map(|realm| {
                            (self.revision_for_realm(slot, realm) == Some(*rev))
                                .then_some((slot, realm))
                        })
                    })
                });
            let (slot, realm) = found.ok_or(Error::NotFound)?;
            sel.try_insert(slot, realm)?;
        }
        self.validate_selection(sel, ws_id)?;
        Ok(sel)
    }

    pub fn format_selection(
        &self,
        sel: ActiveSelection,
        ws_id: u32,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        self.validate_selection(sel, ws_id)?;
        let mut pos = 0usize;
        for (slot, realm) in sel.iter() {
            let pkg = self.get(slot).ok_or(Error::InvalidArg)?;
            if !pkg.is_official() {
                write_str(out, &mut pos, pkg.source)?;
                write_str(out, &mut pos, "/")?;
            }
            write_str(out, &mut pos, pkg.name)?;
            write_str(out, &mut pos, " ")?;
            write_str(out, &mut pos, pkg.version)?;
            if realm != REALM_DEFAULT {
                write_str(out, &mut pos, " @")?;
                write_u32_dec(out, &mut pos, realm)?;
            }
            write_str(out, &mut pos, "\n")?;
        }
        Ok(pos)
    }
}

#[cfg(test)]
mod unified_dyn_tests {
    use super::*;

    fn sample_dyn_meta(slot_offset: u8, source: &str, name: &str, version: &str) -> DynPkgMeta {
        let mut m = DynPkgMeta::EMPTY;
        m.active = true;
        m.slot_offset = slot_offset;
        m.carrier = Carrier::Wasm;
        m.p_count = 1;
        m.p_keys[0] = u32::from_le_bytes(*b"dynp");
        m.d_count = 1;
        m.d_keys[0] = u32::from_le_bytes(*b"vfs ");
        m.caps = CAP_FS_READ | CAP_FS_WRITE;
        m.tenant_mask = u32::MAX;
        m.payload_len = 128;
        m.payload_rev = [0x42; 32];
        m.digest = compute_content_digest(b"\0asm\x01\0\0\0");
        m.source_len = source.len() as u8;
        m.name_len = name.len() as u8;
        m.version_len = version.len() as u8;
        m.source[..source.len()].copy_from_slice(source.as_bytes());
        m.name[..name.len()].copy_from_slice(name.as_bytes());
        m.version[..version.len()].copy_from_slice(version.as_bytes());
        m.revision = compute_dyn_pkg_revision(&m);
        m
    }

    #[test]
    fn dyn_pkg_wire_and_query_with_roundtrip_all_10_inline_parts() {
        let m0 = sample_dyn_meta(0, OFFICIAL_SOURCE, "dyn-tool", "1.0");
        let m5 = sample_dyn_meta(5, "local", "helper", "2.1");
        let w0 = m0.encode_wire();
        let w5 = m5.encode_wire();
        assert_eq!(DynPkgMeta::decode_wire(&w0), Some(m0));
        assert_eq!(DynPkgMeta::decode_wire(&w5), Some(m5));

        let table = DynPkgTable::query_with(|req| {
            let mut rep = shared::Message::new();
            rep.payload[0] = crate::store_protocol::CMD_DYN_PKG_QUERY;
            if req.payload[1] == 0xFF {
                let bmap: u64 = (1 << 0) | (1 << 5);
                rep.payload[8..16].copy_from_slice(&bmap.to_le_bytes());
                rep.payload[16..24].copy_from_slice(&2u64.to_le_bytes());
                return Some(rep);
            }
            let src_wire = match req.payload[1] {
                0 => &w0,
                5 => &w5,
                _ => return None,
            };
            let p = req.payload[2] as usize;
            rep.payload[8..32].copy_from_slice(&src_wire[p * 24..(p + 1) * 24]);
            Some(rep)
        });
        assert_eq!(table.active_bitmap, (1 << 0) | (1 << 5));
        assert_eq!(table.get_offset(0), Some(&m0));
        assert_eq!(table.get_offset(5), Some(&m5));
        assert!(table.get_offset(1).is_none());

        let unified = UnifiedCatalog::new(None, table);
        assert_eq!(unified.stable_name_id(OFFICIAL_SOURCE, "dyn-tool"), Some(17));
        assert_eq!(unified.stable_name_id("local", "helper"), Some(22));
        let sel = unified
            .parse_graph_for_ws(b"dyn-tool 1.0\nlocal/helper 2.1 @2\n", 0)
            .unwrap();
        assert_eq!(
            unified.find_active_path("dyn-tool", sel, 0).unwrap().0,
            16
        );
        assert_eq!(
            unified
                .find_active_path("@2/local/helper", sel, 0)
                .unwrap()
                .0,
            21
        );
        let rev0 = unified.revision_for_realm(16, 1).unwrap();
        let rev5 = unified.revision_for_realm(21, 2).unwrap();
        assert_eq!(
            unified.selection_from_revisions([&rev5, &rev0].into_iter(), 0),
            Ok(sel)
        );
    }

    #[test]
    fn dyn_pkg_install_header_validates_and_roundtrips() {
        let mut hdr = DynPkgInstallHeader::from_spec(
            "local",
            "demo",
            "1.2",
            &[u32::from_le_bytes(*b"demo")],
            &[u32::from_le_bytes(*b"vfs ")],
            CAP_FS_READ,
            1,
        )
        .unwrap();
        hdr.flags = DYN_PKG_FLAG_QUARANTINED;
        let mut raw = [0u8; DYN_PKG_INSTALL_HDR_LEN];
        hdr.encode(&mut raw);
        assert_eq!(DynPkgInstallHeader::decode(&raw), Some(hdr));
        raw[7] = DYN_PKG_FLAG_QUARANTINED | DYN_PKG_FLAG_VERIFIED;
        assert_eq!(DynPkgInstallHeader::decode(&raw), None);
    }

    #[test]
    fn unified_catalog_blocks_quarantined_dyn_pkg_activation_until_verified() {
        let mut q = sample_dyn_meta(0, "community", "suspect", "1.0");
        q.flags = DYN_PKG_FLAG_QUARANTINED;
        let wq = q.encode_wire();
        assert_eq!(DynPkgMeta::decode_wire(&wq), Some(q));

        let mut table = DynPkgTable::EMPTY;
        table.active_bitmap = 1 << 0;
        table.entries[0] = q;
        let unified = UnifiedCatalog::new(None, table);
        let entry = unified.get(DYN_PKG_SLOT_BASE).unwrap();
        assert!(entry.is_quarantined());
        assert!(!entry.is_verified_dyn());

        assert_eq!(
            unified.parse_graph_for_ws(b"community/suspect 1.0\n", 0),
            Err(Error::CapDenied)
        );
        let rev = unified.revision_for_realm(DYN_PKG_SLOT_BASE, 1).unwrap();
        assert_eq!(
            unified.selection_from_revisions([&rev].into_iter(), 0),
            Err(Error::CapDenied)
        );

        let mut verified_table = table;
        verified_table.entries[0].flags = DYN_PKG_FLAG_VERIFIED;
        let promoted = UnifiedCatalog::new(None, verified_table);
        let sel = promoted
            .parse_graph_for_ws(b"community/suspect 1.0\n", 0)
            .unwrap();
        assert_eq!(
            promoted.selection_from_revisions([&rev].into_iter(), 0),
            Ok(sel)
        );
    }
}

#[cfg(all(not(target_os = "none"), any(feature = "pkgimg", test)))]
pub mod build;
