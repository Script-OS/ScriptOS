//! Crash-safe S2 system policy and custom CAP template persistence codec (`no_std + alloc`).
//!
//! Canonical wire format (all multi-byte integers little-endian):
//! - Header (17 bytes):
//!   - `[0]`     `version: u8` (`POLICY_FORMAT_VERSION = 1`)
//!   - `[1]`     `allow_experimental: u8` (`0` or `1`)
//!   - `[2..4]`  `reserved: u16` (must be `0`)
//!   - `[4..8]`  `max_safe_ttl_ms: u32`
//!   - `[8..12]` `user_caps: u32`
//!   - `[12..16]``ws_quota_blocks: u32`
//!   - `[16]`    `template_count: u8` (`<= MAX_PERSISTED_TEMPLATES`)
//! - Templates (`template_count` entries, sorted canonically by ASCII `name`):
//!   - `name_len: u8` (`1..=MAX_TEMPLATE_NAME_LEN`)
//!   - `name_bytes: [u8; name_len]` (ASCII `[a-zA-Z0-9_-]`)
//!   - `caps: u32`
//!   - `ttl_ms: u32`

use alloc::string::String;
use alloc::vec::Vec;

use crate::hash::Hash;
use crate::store::Error as StoreError;

/// Canonical policy wire format version.
pub const POLICY_FORMAT_VERSION: u8 = 1;
/// Fixed policy header size in bytes.
pub const POLICY_HEADER_LEN: usize = 17;
/// Maximum number of custom CAP templates persisted alongside system policy.
pub const MAX_PERSISTED_TEMPLATES: usize = 9;
/// Maximum ASCII length of a persisted CAP template name.
pub const MAX_TEMPLATE_NAME_LEN: usize = 24;

/// A persisted custom CAP template entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedTemplate {
    /// 1..=24 ASCII `[a-zA-Z0-9_-]`.
    pub name: String,
    pub caps: u32,
    pub ttl_ms: u32,
}

/// Persisted S2 system policy and custom CAP template table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistedPolicy {
    pub max_safe_ttl_ms: u32,
    pub user_caps: u32,
    pub ws_quota_blocks: u32,
    pub allow_experimental: bool,
    pub templates: Vec<PersistedTemplate>,
}

/// Validate a CAP template name: 1..=24 bytes of ASCII `[a-zA-Z0-9_-]`.
pub fn is_valid_template_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TEMPLATE_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Deterministically encode a [`PersistedPolicy`] into canonical binary form.
///
/// Templates are sorted by `name` so equivalent policies produce byte-identical
/// output (enabling sector-write deduplication in `SegmentBackend`).
pub fn encode_policy(policy: &PersistedPolicy) -> Result<Vec<u8>, StoreError> {
    if policy.templates.len() > MAX_PERSISTED_TEMPLATES {
        return Err(StoreError::InvalidArg("too many persisted policy templates"));
    }

    let mut sorted: Vec<&PersistedTemplate> = policy.templates.iter().collect();
    for tpl in &sorted {
        if !is_valid_template_name(&tpl.name) {
            return Err(StoreError::InvalidArg("invalid policy template name"));
        }
    }
    sorted.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    for pair in sorted.windows(2) {
        if pair[0].name == pair[1].name {
            return Err(StoreError::InvalidArg("duplicate policy template name"));
        }
    }

    let extra: usize = sorted.iter().map(|t| 1 + t.name.len() + 4 + 4).sum();
    let mut out = Vec::with_capacity(POLICY_HEADER_LEN + extra);
    out.push(POLICY_FORMAT_VERSION);
    out.push(u8::from(policy.allow_experimental));
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&policy.max_safe_ttl_ms.to_le_bytes());
    out.extend_from_slice(&policy.user_caps.to_le_bytes());
    out.extend_from_slice(&policy.ws_quota_blocks.to_le_bytes());
    out.push(sorted.len() as u8);

    for tpl in sorted {
        out.push(tpl.name.len() as u8);
        out.extend_from_slice(tpl.name.as_bytes());
        out.extend_from_slice(&tpl.caps.to_le_bytes());
        out.extend_from_slice(&tpl.ttl_ms.to_le_bytes());
    }

    Ok(out)
}

fn malformed() -> StoreError {
    StoreError::MalformedObject {
        address: Hash::ZERO,
    }
}

fn read_u32_le(bytes: &[u8], pos: &mut usize) -> Result<u32, StoreError> {
    let end = pos.checked_add(4).ok_or_else(malformed)?;
    let slice = bytes.get(*pos..end).ok_or_else(malformed)?;
    *pos = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Strictly decode a canonical binary [`PersistedPolicy`].
///
/// Rejects unknown versions, `allow_experimental > 1`, non-zero reserved bytes,
/// `template_count > MAX_PERSISTED_TEMPLATES`, invalid template name lengths or
/// characters, duplicate template names, truncated payloads, or trailing bytes.
pub fn decode_policy(bytes: &[u8]) -> Result<PersistedPolicy, StoreError> {
    if bytes.len() < POLICY_HEADER_LEN {
        return Err(malformed());
    }
    let version = bytes[0];
    if version != POLICY_FORMAT_VERSION {
        return Err(malformed());
    }
    let allow_raw = bytes[1];
    if allow_raw > 1 {
        return Err(malformed());
    }
    let reserved = u16::from_le_bytes([bytes[2], bytes[3]]);
    if reserved != 0 {
        return Err(malformed());
    }
    let max_safe_ttl_ms = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let user_caps = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let ws_quota_blocks = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let template_count = bytes[16] as usize;
    if template_count > MAX_PERSISTED_TEMPLATES {
        return Err(malformed());
    }

    let mut pos = POLICY_HEADER_LEN;
    let mut templates: Vec<PersistedTemplate> = Vec::with_capacity(template_count);

    for _ in 0..template_count {
        let &name_len_u8 = bytes.get(pos).ok_or_else(malformed)?;
        pos += 1;
        let name_len = name_len_u8 as usize;
        if name_len == 0 || name_len > MAX_TEMPLATE_NAME_LEN {
            return Err(malformed());
        }
        let name_end = pos.checked_add(name_len).ok_or_else(malformed)?;
        let name_slice = bytes.get(pos..name_end).ok_or_else(malformed)?;
        pos = name_end;
        let name_str = core::str::from_utf8(name_slice).map_err(|_| malformed())?;
        if !is_valid_template_name(name_str) {
            return Err(malformed());
        }
        if templates.iter().any(|existing| existing.name == name_str) {
            return Err(malformed());
        }
        let caps = read_u32_le(bytes, &mut pos)?;
        let ttl_ms = read_u32_le(bytes, &mut pos)?;
        templates.push(PersistedTemplate {
            name: String::from(name_str),
            caps,
            ttl_ms,
        });
    }

    if pos != bytes.len() {
        return Err(malformed());
    }

    templates.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));

    Ok(PersistedPolicy {
        max_safe_ttl_ms,
        user_caps,
        ws_quota_blocks,
        allow_experimental: allow_raw == 1,
        templates,
    })
}
