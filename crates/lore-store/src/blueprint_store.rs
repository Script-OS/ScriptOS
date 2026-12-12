//! Crash-safe declarative Next-Boot Blueprint persistence codec (`ADR-T8`, `no_std + alloc`).
//!
//! A staged [`NextBootBlueprint`] is validated and persisted into `RecordKind::Blueprint = 7`
//! **without** mutating the currently running control-plane state (`SystemPolicy` or active
//! Cordis package graph). On the next cold boot or `ws restart`, `service-pm` atomically promotes
//! the staged blueprint before userland starts and clears the staged record.
//!
//! Canonical wire format (little-endian):
//! - `[0..4]`   `magic_ver = *b"SBP\x01"`
//! - `[4]`      `flags: u8` (`BP_FLAG_*` mask; must be non-zero and contain no unknown bits)
//! - `[5]`      `allow_experimental: u8` (`0` or `1`; must be `0` when `BP_FLAG_HAS_EXP` unset)
//! - `[6]`      `pkg_count: u8` (`0..=MAX_BLUEPRINT_PACKAGES`; `0` when `BP_FLAG_HAS_PACKAGES` unset)
//! - `[7]`      `reserved: u8` (`0`)
//! - `[8..12]`  `revision: u32` (`>= 1`)
//! - `[12..16]` `max_safe_ttl_ms: u32` (`0` when `BP_FLAG_HAS_MAX_TTL` unset)
//! - `[16..20]` `user_caps: u32` (`0` when `BP_FLAG_HAS_USER_CAPS` unset)
//! - `[20..]`   `pkg_revisions: [Hash; pkg_count]` (sorted canonically)

use alloc::vec::Vec;

use crate::hash::Hash;
use crate::store::Error as StoreError;

pub const BLUEPRINT_MAGIC: [u8; 4] = *b"SBP\x01";
pub const BLUEPRINT_HEADER_LEN: usize = 20;
pub const MAX_BLUEPRINT_PACKAGES: usize = 4;

pub const BP_FLAG_HAS_PACKAGES: u8 = 1 << 0;
pub const BP_FLAG_HAS_EXP: u8 = 1 << 1;
pub const BP_FLAG_HAS_MAX_TTL: u8 = 1 << 2;
pub const BP_FLAG_HAS_USER_CAPS: u8 = 1 << 3;
pub const BP_ALL_FLAGS: u8 =
    BP_FLAG_HAS_PACKAGES | BP_FLAG_HAS_EXP | BP_FLAG_HAS_MAX_TTL | BP_FLAG_HAS_USER_CAPS;

/// Declarative configuration staged for activation strictly on the next boot (`ADR-T8`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextBootBlueprint {
    pub revision: u32,
    pub packages: Option<Vec<Hash>>,
    pub allow_experimental: Option<bool>,
    pub max_safe_ttl_ms: Option<u32>,
    pub user_caps: Option<u32>,
}

impl NextBootBlueprint {
    pub fn flags(&self) -> u8 {
        let mut f = 0u8;
        if self.packages.is_some() {
            f |= BP_FLAG_HAS_PACKAGES;
        }
        if self.allow_experimental.is_some() {
            f |= BP_FLAG_HAS_EXP;
        }
        if self.max_safe_ttl_ms.is_some() {
            f |= BP_FLAG_HAS_MAX_TTL;
        }
        if self.user_caps.is_some() {
            f |= BP_FLAG_HAS_USER_CAPS;
        }
        f
    }
}

fn malformed() -> StoreError {
    StoreError::MalformedObject {
        address: Hash::ZERO,
    }
}

/// Deterministically encode a [`NextBootBlueprint`] into canonical binary form.
pub fn encode_blueprint(bp: &NextBootBlueprint) -> Result<Vec<u8>, StoreError> {
    if bp.revision == 0 {
        return Err(StoreError::InvalidArg("blueprint revision must be >= 1"));
    }
    let flags = bp.flags();
    if flags == 0 {
        return Err(StoreError::InvalidArg("blueprint must stage at least one field"));
    }
    let mut sorted_pkgs: Vec<Hash> = Vec::new();
    if let Some(pkgs) = &bp.packages {
        if pkgs.len() > MAX_BLUEPRINT_PACKAGES {
            return Err(StoreError::InvalidArg("too many blueprint package revisions"));
        }
        sorted_pkgs = pkgs.clone();
        sorted_pkgs.sort_unstable();
        for pair in sorted_pkgs.windows(2) {
            if pair[0] == pair[1] {
                return Err(StoreError::InvalidArg("duplicate blueprint package revision"));
            }
        }
    }

    let mut out = Vec::with_capacity(BLUEPRINT_HEADER_LEN + sorted_pkgs.len() * 32);
    out.extend_from_slice(&BLUEPRINT_MAGIC);
    out.push(flags);
    out.push(u8::from(bp.allow_experimental.unwrap_or(false)));
    out.push(sorted_pkgs.len() as u8);
    out.push(0);
    out.extend_from_slice(&bp.revision.to_le_bytes());
    out.extend_from_slice(&bp.max_safe_ttl_ms.unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&bp.user_caps.unwrap_or(0).to_le_bytes());
    for h in &sorted_pkgs {
        out.extend_from_slice(h.as_bytes());
    }
    Ok(out)
}

/// Strictly decode a canonical binary [`NextBootBlueprint`].
pub fn decode_blueprint(bytes: &[u8]) -> Result<NextBootBlueprint, StoreError> {
    if bytes.len() < BLUEPRINT_HEADER_LEN || bytes[..4] != BLUEPRINT_MAGIC {
        return Err(malformed());
    }
    let flags = bytes[4];
    if flags == 0 || (flags & !BP_ALL_FLAGS) != 0 {
        return Err(malformed());
    }
    let exp_raw = bytes[5];
    if exp_raw > 1 || ((flags & BP_FLAG_HAS_EXP) == 0 && exp_raw != 0) {
        return Err(malformed());
    }
    let pkg_count = bytes[6] as usize;
    if pkg_count > MAX_BLUEPRINT_PACKAGES
        || ((flags & BP_FLAG_HAS_PACKAGES) == 0 && pkg_count != 0)
    {
        return Err(malformed());
    }
    if bytes[7] != 0 {
        return Err(malformed());
    }
    let revision = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if revision == 0 {
        return Err(malformed());
    }
    let ttl_raw = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    if (flags & BP_FLAG_HAS_MAX_TTL) == 0 && ttl_raw != 0 {
        return Err(malformed());
    }
    let caps_raw = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if (flags & BP_FLAG_HAS_USER_CAPS) == 0 && caps_raw != 0 {
        return Err(malformed());
    }
    let expected_len = BLUEPRINT_HEADER_LEN + pkg_count * 32;
    if bytes.len() != expected_len {
        return Err(malformed());
    }

    let packages = if (flags & BP_FLAG_HAS_PACKAGES) != 0 {
        let mut pkgs = Vec::with_capacity(pkg_count);
        for chunk in bytes[BLUEPRINT_HEADER_LEN..].chunks_exact(32) {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(chunk);
            pkgs.push(Hash::from(arr));
        }
        for pair in pkgs.windows(2) {
            if pair[0] >= pair[1] {
                return Err(malformed());
            }
        }
        Some(pkgs)
    } else {
        None
    };

    Ok(NextBootBlueprint {
        revision,
        packages,
        allow_experimental: ((flags & BP_FLAG_HAS_EXP) != 0).then_some(exp_raw == 1),
        max_safe_ttl_ms: ((flags & BP_FLAG_HAS_MAX_TTL) != 0).then_some(ttl_raw),
        user_caps: ((flags & BP_FLAG_HAS_USER_CAPS) != 0).then_some(caps_raw),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blueprint_codec_roundtrips_canonical_packages_and_rejects_malformed_wires() {
        let h1 = Hash::from([0x22; 32]);
        let h2 = Hash::from([0x11; 32]);
        let bp = NextBootBlueprint {
            revision: 3,
            packages: Some(alloc::vec![h1, h2]),
            allow_experimental: Some(true),
            max_safe_ttl_ms: Some(45_000),
            user_caps: Some(0x07),
        };
        let wire = encode_blueprint(&bp).unwrap();
        let dec = decode_blueprint(&wire).unwrap();
        assert_eq!(dec.revision, 3);
        assert_eq!(dec.packages, Some(alloc::vec![h2, h1]));
        assert_eq!(dec.allow_experimental, Some(true));
        assert_eq!(dec.max_safe_ttl_ms, Some(45_000));
        assert_eq!(dec.user_caps, Some(0x07));

        // Empty package graph (`Some(vec![])`) stays distinct from `None`.
        let empty_pkg_bp = NextBootBlueprint {
            revision: 1,
            packages: Some(Vec::new()),
            allow_experimental: None,
            max_safe_ttl_ms: None,
            user_caps: None,
        };
        let wire2 = encode_blueprint(&empty_pkg_bp).unwrap();
        assert_eq!(decode_blueprint(&wire2).unwrap(), empty_pkg_bp);

        // Reject zero revision, empty flags, and trailing garbage.
        assert!(encode_blueprint(&NextBootBlueprint {
            revision: 0,
            ..empty_pkg_bp.clone()
        })
        .is_err());
        assert!(encode_blueprint(&NextBootBlueprint {
            revision: 1,
            packages: None,
            allow_experimental: None,
            max_safe_ttl_ms: None,
            user_caps: None,
        })
        .is_err());
        let mut bad = wire.clone();
        bad.push(0);
        assert!(decode_blueprint(&bad).is_err());
    }
}
