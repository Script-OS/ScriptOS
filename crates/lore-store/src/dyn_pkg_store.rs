//! Crash-safe persistence codec for online Lore CAS dynamic packages (`RecordKind::DynPackages = 8`).
//!
//! Each workspace can install up to [`MAX_DYN_PACKAGES`] (`16`, mapped to unified package slots
//! `16..32`) runtime packages whose ELF/WASM payloads live as FastCDC + BLAKE3 deduplicated
//! revisions inside the workspace's own Lore CAS volume.

use alloc::string::String;
use alloc::vec::Vec;

use crate::hash::Hash;
use crate::store::Error;

/// Magic header for canonical persisted dynamic package tables.
pub const DYN_PKG_MAGIC: [u8; 8] = *b"SOSDPK\0\x01";
const DYN_PKG_MAC_DOMAIN: &[u8] = b"SOSDPK-MAC\0";
/// Maximum online Lore CAS packages per workspace (`slot = 16 + slot_offset`).
pub const MAX_DYN_PACKAGES: usize = 16;
/// Maximum source / name / version byte lengths for online dynamic packages.
pub const MAX_DYN_SOURCE_LEN: usize = 24;
pub const MAX_DYN_NAME_LEN: usize = 32;
pub const MAX_DYN_VERSION_LEN: usize = 16;

/// Dynamic package admission flag: installed in quarantine (`[dyn,quarantine]`), blocked from
/// activation (`pkg apply` / `ws blueprint stage` / boot recovery) until sandbox verification.
pub const DYN_PKG_FLAG_QUARANTINED: u8 = 1 << 0;
/// Dynamic package admission flag: passed isolated quarantine sandbox trial (`[dyn,verified]`).
pub const DYN_PKG_FLAG_VERIFIED: u8 = 1 << 1;
/// Valid admission flag mask (`QUARANTINED` and `VERIFIED` are mutually exclusive).
pub const DYN_PKG_FLAGS_MASK: u8 = DYN_PKG_FLAG_QUARANTINED | DYN_PKG_FLAG_VERIFIED;

#[inline]
pub const fn valid_dyn_pkg_flags(flags: u8) -> bool {
    (flags & !DYN_PKG_FLAGS_MASK) == 0 && (flags & DYN_PKG_FLAGS_MASK) != DYN_PKG_FLAGS_MASK
}

/// Persisted metadata record for one online-installed Lore CAS package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedDynPackage {
    /// Dynamic slot offset `0..16` (unified catalog slot = `16 + slot_offset`).
    pub slot_offset: u8,
    /// Executable carrier (`1 = Elf`, `2 = Wasm`).
    pub carrier: u8,
    /// Number of provided service/capability keys (`0..=4`).
    pub p_count: u8,
    /// Number of required direct dependency keys (`0..=4`).
    pub d_count: u8,
    /// Admission lifecycle flags (`0`, `DYN_PKG_FLAG_QUARANTINED`, or `DYN_PKG_FLAG_VERIFIED`).
    pub flags: u8,
    /// Package capability ceiling mask (`CAP_*`).
    pub caps: u32,
    /// Workspace visibility bitmap (`1 << ws_id`, or `u32::MAX` for workspace-local public).
    pub tenant_mask: u32,
    /// Exact byte length of the executable ELF/WASM payload (`1..=256 KiB`).
    pub payload_len: u32,
    /// Provided 4-byte LE keys.
    pub p_keys: [u32; 4],
    /// Direct dependency 4-byte LE keys.
    pub d_keys: [u32; 4],
    /// Lore CAS detached commit revision storing the executable payload.
    pub payload_rev: Hash,
    /// Domain-0 BLAKE3 content digest of the executable payload.
    pub digest: [u8; 32],
    /// Canonical `SOSPKG\0\x03` package revision hash.
    pub pkg_rev: [u8; 32],
    /// Package source namespace (e.g. `"official"`, `"local"`, `"community"`).
    pub source: String,
    /// Package short name.
    pub name: String,
    /// Package version string.
    pub version: String,
}

impl PersistedDynPackage {
    pub fn validate(&self) -> Result<(), Error> {
        if usize::from(self.slot_offset) >= MAX_DYN_PACKAGES {
            return Err(Error::InvalidArg("dynamic package slot_offset out of range"));
        }
        if !matches!(self.carrier, 1 | 2) {
            return Err(Error::InvalidArg("invalid dynamic package carrier"));
        }
        if self.p_count > 4 || self.d_count > 4 {
            return Err(Error::InvalidArg("dynamic package key count exceeds 4"));
        }
        if !valid_dyn_pkg_flags(self.flags) {
            return Err(Error::InvalidArg("invalid dynamic package admission flags"));
        }
        if self.payload_len == 0 || self.payload_len > 256 * 1024 || self.payload_rev.is_zero() {
            return Err(Error::InvalidArg("invalid dynamic package payload"));
        }
        if self.source.is_empty()
            || self.source.len() > MAX_DYN_SOURCE_LEN
            || !self
                .source
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::InvalidArg("invalid dynamic package source"));
        }
        if self.name.is_empty()
            || self.name.len() > MAX_DYN_NAME_LEN
            || matches!(self.name.as_str(), "." | "..")
            || self.name.starts_with('@')
            || self
                .name
                .bytes()
                .any(|b| b == b'/' || b == 0 || b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err(Error::InvalidArg("invalid dynamic package name"));
        }
        if self.version.is_empty()
            || self.version.len() > MAX_DYN_VERSION_LEN
            || self
                .version
                .bytes()
                .any(|b| b == 0 || b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err(Error::InvalidArg("invalid dynamic package version"));
        }
        Ok(())
    }
}

fn compute_mac(body: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(DYN_PKG_MAC_DOMAIN);
    h.update(body);
    *h.finalize().as_bytes()
}

/// Canonical encoding of active dynamic packages sorted strictly by `slot_offset`.
/// Returns an empty `Vec` when `pkgs` is empty (tombstone clearing all dynamic packages).
pub fn encode_dyn_packages(pkgs: &[PersistedDynPackage]) -> Result<Vec<u8>, Error> {
    if pkgs.len() > MAX_DYN_PACKAGES {
        return Err(Error::InvalidArg("too many dynamic packages"));
    }
    if pkgs.is_empty() {
        return Ok(Vec::new());
    }
    let mut sorted = pkgs.to_vec();
    sorted.sort_by_key(|p| p.slot_offset);
    for (idx, p) in sorted.iter().enumerate() {
        p.validate()?;
        if idx > 0 && sorted[idx - 1].slot_offset == p.slot_offset {
            return Err(Error::InvalidArg("duplicate dynamic package slot_offset"));
        }
        for prev in &sorted[..idx] {
            if prev.source == p.source && prev.name == p.name && prev.version == p.version {
                return Err(Error::InvalidArg("duplicate dynamic package identity+version"));
            }
        }
    }

    let mut out = Vec::with_capacity(12 + sorted.len() * 176 + 32);
    out.extend_from_slice(&DYN_PKG_MAGIC);
    out.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
    for p in &sorted {
        out.push(p.slot_offset);
        out.push(p.carrier);
        out.push(p.p_count);
        out.push(p.d_count);
        out.push(p.source.len() as u8);
        out.push(p.name.len() as u8);
        out.push(p.version.len() as u8);
        out.push(p.flags);
        out.extend_from_slice(&p.caps.to_le_bytes());
        out.extend_from_slice(&p.tenant_mask.to_le_bytes());
        out.extend_from_slice(&p.payload_len.to_le_bytes());
        for &k in &p.p_keys {
            out.extend_from_slice(&k.to_le_bytes());
        }
        for &k in &p.d_keys {
            out.extend_from_slice(&k.to_le_bytes());
        }
        out.extend_from_slice(p.payload_rev.as_bytes());
        out.extend_from_slice(&p.digest);
        out.extend_from_slice(&p.pkg_rev);
        out.extend_from_slice(p.source.as_bytes());
        out.extend_from_slice(p.name.as_bytes());
        out.extend_from_slice(p.version.as_bytes());
    }
    let mac = compute_mac(&out);
    out.extend_from_slice(&mac);
    Ok(out)
}

/// Decode a persisted dynamic package table (empty slice decodes to `Ok(Vec::new())`).
pub fn decode_dyn_packages(raw: &[u8]) -> Result<Vec<PersistedDynPackage>, Error> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if raw.len() < 12 + 32 || raw[..8] != DYN_PKG_MAGIC {
        return Err(Error::InvalidArg("malformed dynamic package table header"));
    }
    let body_len = raw.len() - 32;
    if compute_mac(&raw[..body_len]) != raw[body_len..] {
        return Err(Error::InvalidArg("dynamic package table MAC mismatch"));
    }
    let count = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
    if count == 0 || count > MAX_DYN_PACKAGES {
        return Err(Error::InvalidArg("invalid dynamic package count"));
    }
    let mut pos = 12usize;
    let mut out = Vec::with_capacity(count);
    let mut prev_slot: Option<u8> = None;
    for _ in 0..count {
        if pos + 148 > body_len {
            return Err(Error::InvalidArg("truncated dynamic package entry"));
        }
        let slot_offset = raw[pos];
        let carrier = raw[pos + 1];
        let p_count = raw[pos + 2];
        let d_count = raw[pos + 3];
        let s_len = raw[pos + 4] as usize;
        let n_len = raw[pos + 5] as usize;
        let v_len = raw[pos + 6] as usize;
        let flags = raw[pos + 7];
        if !valid_dyn_pkg_flags(flags) {
            return Err(Error::InvalidArg("invalid dynamic package admission flags"));
        }
        let caps = u32::from_le_bytes(raw[pos + 8..pos + 12].try_into().unwrap());
        let tenant_mask = u32::from_le_bytes(raw[pos + 12..pos + 16].try_into().unwrap());
        let payload_len = u32::from_le_bytes(raw[pos + 16..pos + 20].try_into().unwrap());
        let mut p_keys = [0u32; 4];
        for (i, slot) in p_keys.iter_mut().enumerate() {
            let off = pos + 20 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().unwrap());
        }
        let mut d_keys = [0u32; 4];
        for (i, slot) in d_keys.iter_mut().enumerate() {
            let off = pos + 36 + i * 4;
            *slot = u32::from_le_bytes(raw[off..off + 4].try_into().unwrap());
        }
        let mut rev_raw = [0u8; 32];
        rev_raw.copy_from_slice(&raw[pos + 52..pos + 84]);
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&raw[pos + 84..pos + 116]);
        let mut pkg_rev = [0u8; 32];
        pkg_rev.copy_from_slice(&raw[pos + 116..pos + 148]);
        pos += 148;
        let str_total = s_len.saturating_add(n_len).saturating_add(v_len);
        if pos + str_total > body_len {
            return Err(Error::InvalidArg("truncated dynamic package strings"));
        }
        let source = core::str::from_utf8(&raw[pos..pos + s_len])
            .map_err(|_| Error::InvalidArg("non-utf8 dynamic package source"))?;
        pos += s_len;
        let name = core::str::from_utf8(&raw[pos..pos + n_len])
            .map_err(|_| Error::InvalidArg("non-utf8 dynamic package name"))?;
        pos += n_len;
        let version = core::str::from_utf8(&raw[pos..pos + v_len])
            .map_err(|_| Error::InvalidArg("non-utf8 dynamic package version"))?;
        pos += v_len;

        if let Some(prev) = prev_slot {
            if slot_offset <= prev {
                return Err(Error::InvalidArg("unsorted dynamic package slots"));
            }
        }
        prev_slot = Some(slot_offset);
        let item = PersistedDynPackage {
            slot_offset,
            carrier,
            p_count,
            d_count,
            flags,
            caps,
            tenant_mask,
            payload_len,
            p_keys,
            d_keys,
            payload_rev: Hash::from(rev_raw),
            digest,
            pkg_rev,
            source: String::from(source),
            name: String::from(name),
            version: String::from(version),
        };
        item.validate()?;
        out.push(item);
    }
    if pos != body_len {
        return Err(Error::InvalidArg("trailing bytes in dynamic package table"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pkg(slot_offset: u8, name: &str, flags: u8) -> PersistedDynPackage {
        PersistedDynPackage {
            slot_offset,
            carrier: 1,
            p_count: 1,
            d_count: 0,
            flags,
            caps: 1,
            tenant_mask: u32::MAX,
            payload_len: 1024,
            p_keys: [0x6f6d_6564, 0, 0, 0],
            d_keys: [0; 4],
            payload_rev: Hash::from([0x11; 32]),
            digest: [0x22; 32],
            pkg_rev: [0x33; 32],
            source: String::from("community"),
            name: String::from(name),
            version: String::from("1.0"),
        }
    }

    #[test]
    fn dyn_pkg_store_roundtrips_quarantine_and_verified_flags_and_rejects_conflicting_bits() {
        let q = sample_pkg(0, "untrusted-tool", DYN_PKG_FLAG_QUARANTINED);
        let v = sample_pkg(2, "audited-tool", DYN_PKG_FLAG_VERIFIED);
        let raw = encode_dyn_packages(&[v.clone(), q.clone()]).unwrap();
        let decoded = decode_dyn_packages(&raw).unwrap();
        assert_eq!(decoded, alloc::vec![q, v]);

        let bad = sample_pkg(
            1,
            "bad-flags",
            DYN_PKG_FLAG_QUARANTINED | DYN_PKG_FLAG_VERIFIED,
        );
        assert!(encode_dyn_packages(&[bad]).is_err());
    }
}
