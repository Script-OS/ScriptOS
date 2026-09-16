//! Canonical assembler domain-4 BootstrapPreparationRecord v1 codec.
//!
//! This module is an authority-free byte codec. It does not read or write a raw store, prove
//! durability, authenticate a caller, persist a Head, or grant Ready.

use crate::bootstrap_catalog::{Catalog, CatalogBinding, CATALOG_BINDING_BYTES};

pub const HEADER_BYTES: usize = 128;
pub const MAX_BYTES: usize = HEADER_BYTES + crate::bootstrap_catalog::MAX_BYTES;
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Bootstrap Preparation Head v1\0";
const MAGIC: &[u8; 8] = b"SOSBPR01";
const REVISION: u16 = 1;
const NORMAL_WORKSPACE_COUNT: u32 = 1;

const _: () = {
    assert!(MAX_BYTES == 154_660);
    assert!(MAX_BYTES as u64 <= crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
    assert!(HEADER_BYTES == 16 + CATALOG_BINDING_BYTES + 8);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Binding,
    Catalog(crate::bootstrap_catalog::Error),
    Output,
}

pub struct PreparationRecord<'a> {
    bytes: &'a [u8],
    binding: CatalogBinding,
    catalog: Catalog<'a>,
}

impl<'a> PreparationRecord<'a> {
    /// Header binding must match the catalog body. Store identity is not independently observed
    /// here; the assembler still compares `binding()` with its selector.
    #[cfg(feature = "package-format")]
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Format);
        }
        if &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != REVISION
            || u16_at(bytes, 10) != HEADER_BYTES as u16
            || u32_at(bytes, 12) as usize != bytes.len()
            || u32_at(bytes, 120) != NORMAL_WORKSPACE_COUNT
            || u32_at(bytes, 124) != 0
        {
            return Err(Error::Format);
        }
        let binding = CatalogBinding::from_bytes(&bytes[16..16 + CATALOG_BINDING_BYTES])
            .map_err(|_| Error::Binding)?;
        let catalog =
            map_catalog(binding.check_catalog(binding.store_id(), &bytes[HEADER_BYTES..]))?;
        Ok(Self {
            bytes,
            binding,
            catalog,
        })
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn binding(&self) -> CatalogBinding {
        self.binding
    }

    pub fn catalog(&self) -> &Catalog<'a> {
        &self.catalog
    }

    #[cfg(feature = "package-format")]
    pub fn raw_object_id(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(self.bytes);
        *hash.finalize().as_bytes()
    }
}

/// Encode only after the binding matches `catalog_bytes`. Failure leaves `output` unchanged.
#[cfg(feature = "package-format")]
pub fn encode(
    binding: CatalogBinding,
    catalog_bytes: &[u8],
    output: &mut [u8],
) -> Result<usize, Error> {
    map_catalog(binding.check_catalog(binding.store_id(), catalog_bytes))?;
    let total = HEADER_BYTES + catalog_bytes.len();
    let bytes = output.get_mut(..total).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[16..16 + CATALOG_BINDING_BYTES].copy_from_slice(&binding.to_bytes());
    bytes[120..124].copy_from_slice(&NORMAL_WORKSPACE_COUNT.to_le_bytes());
    bytes[HEADER_BYTES..].copy_from_slice(catalog_bytes);
    Ok(total)
}

/// Write the v1 header in front of a catalog already at `output[HEADER_BYTES..]`.
/// Failure leaves `output` unchanged.
#[cfg(feature = "package-format")]
pub fn encode_in_place(
    binding: CatalogBinding,
    output: &mut [u8],
    catalog_len: usize,
) -> Result<usize, Error> {
    let total = HEADER_BYTES.checked_add(catalog_len).ok_or(Error::Output)?;
    let bytes = output.get_mut(..total).ok_or(Error::Output)?;
    map_catalog(binding.check_catalog(binding.store_id(), &bytes[HEADER_BYTES..]))?;
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[16..16 + CATALOG_BINDING_BYTES].copy_from_slice(&binding.to_bytes());
    bytes[120..124].copy_from_slice(&NORMAL_WORKSPACE_COUNT.to_le_bytes());
    bytes[124..HEADER_BYTES].fill(0);
    Ok(total)
}

#[cfg(feature = "package-format")]
pub fn head_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

#[cfg(feature = "package-format")]
fn map_catalog<T>(result: Result<T, crate::bootstrap_catalog::Error>) -> Result<T, Error> {
    result.map_err(|error| match error {
        crate::bootstrap_catalog::Error::Binding => Error::Binding,
        other => Error::Catalog(other),
    })
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[cfg(all(test, feature = "package-format"))]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const STORE: [u8; 32] = [0x55; 32];

    fn golden_catalog() -> Vec<u8> {
        let mut bytes = Vec::from(*b"SOSBCAT1");
        bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
        bytes.extend_from_slice(&42u32.to_le_bytes());
        bytes.extend_from_slice(&146u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
        bytes.extend_from_slice(b"run");
        bytes.extend_from_slice(&[0; 61]);
        bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
        bytes.extend_from_slice(&[7; 32]);
        bytes.extend_from_slice(&[0; 4]);
        bytes
    }

    fn binding_and_catalog() -> (CatalogBinding, Vec<u8>) {
        let bytes = golden_catalog();
        let catalog = Catalog::parse(&bytes).unwrap();
        (CatalogBinding::for_catalog(STORE, &catalog).unwrap(), bytes)
    }

    fn encoded() -> (CatalogBinding, Vec<u8>, Vec<u8>) {
        let (binding, catalog) = binding_and_catalog();
        let mut output = vec![0xa5; MAX_BYTES];
        let n = encode(binding, &catalog, &mut output).unwrap();
        (binding, catalog, output[..n].to_vec())
    }

    #[test]
    fn encode_parse_round_trips_and_leaves_unused_output() {
        let (binding, catalog) = binding_and_catalog();
        let mut output = vec![0xa5; catalog.len() + HEADER_BYTES + 8];
        let n = encode(binding, &catalog, &mut output).unwrap();
        assert_eq!(n, HEADER_BYTES + catalog.len());
        assert!(output[n..].iter().all(|&b| b == 0xa5));
        let parsed = PreparationRecord::parse(&output[..n]).unwrap();
        assert_eq!(parsed.binding(), binding);
        assert_eq!(parsed.catalog().as_bytes(), catalog);
        assert_eq!(parsed.as_bytes(), &output[..n]);
        assert_eq!(parsed.catalog().action_count(), 1);
        assert_eq!(
            parsed.catalog().forest().node(0).unwrap().revision(),
            [7; 32]
        );
    }

    #[test]
    fn encode_in_place_writes_header_over_a_preplaced_catalog() {
        let (binding, catalog) = binding_and_catalog();
        let mut expected = vec![0; HEADER_BYTES + catalog.len()];
        let n = encode(binding, &catalog, &mut expected).unwrap();
        expected.truncate(n);
        let mut output = vec![0xa5; n + 8];
        output[HEADER_BYTES..n].copy_from_slice(&catalog);
        assert_eq!(
            encode_in_place(binding, &mut output, catalog.len()).unwrap(),
            n
        );
        assert_eq!(&output[..n], expected);
        assert!(output[n..].iter().all(|&b| b == 0xa5));
    }

    #[test]
    fn head_key_is_the_domain_digest_and_record_id_is_not_catalog_id() {
        let mut expected = blake3::Hasher::new();
        expected.update(HEAD_REF_DOMAIN);
        assert_eq!(head_key(), *expected.finalize().as_bytes());
        assert_eq!(head_key(), *blake3::hash(HEAD_REF_DOMAIN).as_bytes());

        let (binding, _catalog, record) = encoded();
        let parsed = PreparationRecord::parse(&record).unwrap();
        let mut raw = blake3::Hasher::new();
        raw.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        raw.update(&record);
        assert_eq!(parsed.raw_object_id(), *raw.finalize().as_bytes());
        assert_ne!(parsed.raw_object_id(), parsed.catalog().raw_object_id());
        assert_ne!(parsed.raw_object_id(), parsed.catalog().commitment());
        assert_eq!(parsed.catalog().raw_object_id(), binding.object_id());
        assert_eq!(parsed.catalog().commitment(), binding.commitment());
    }

    #[test]
    fn malformed_header_is_format() {
        let (_, _, record) = encoded();
        for (at, value) in [(0, 0u8), (8, 2), (10, 0), (120, 0), (120, 2), (124, 1)] {
            let mut wrong = record.clone();
            wrong[at] = value;
            assert!(
                matches!(PreparationRecord::parse(&wrong), Err(Error::Format)),
                "offset {at} value {value}"
            );
        }
        let mut wrong_total = record.clone();
        wrong_total[12..16].copy_from_slice(&(record.len() as u32 - 1).to_le_bytes());
        assert!(matches!(
            PreparationRecord::parse(&wrong_total),
            Err(Error::Format)
        ));
        assert!(matches!(
            PreparationRecord::parse(&record[..HEADER_BYTES - 1]),
            Err(Error::Format)
        ));
        let mut trailing = record.clone();
        trailing.push(0);
        let trailing_len = trailing.len() as u32;
        trailing[12..16].copy_from_slice(&trailing_len.to_le_bytes());
        assert!(matches!(
            PreparationRecord::parse(&trailing),
            Err(Error::Binding | Error::Catalog(_))
        ));
    }

    #[test]
    fn binding_mismatch_and_catalog_grammar_are_distinct() {
        let (_, catalog, record) = encoded();
        let mut wrong_object = record.clone();
        wrong_object[48] ^= 1;
        assert!(matches!(
            PreparationRecord::parse(&wrong_object),
            Err(Error::Binding)
        ));
        let mut wrong_commitment = record.clone();
        wrong_commitment[88] ^= 1;
        assert!(matches!(
            PreparationRecord::parse(&wrong_commitment),
            Err(Error::Binding)
        ));
        let mut zero_store = record.clone();
        zero_store[16..48].fill(0);
        assert!(matches!(
            PreparationRecord::parse(&zero_store),
            Err(Error::Binding)
        ));
        let mut wrong_length = record.clone();
        wrong_length[80..88].copy_from_slice(&(catalog.len() as u64 - 1).to_le_bytes());
        assert!(matches!(
            PreparationRecord::parse(&wrong_length),
            Err(Error::Binding)
        ));
        let mut wrong_magic = record;
        wrong_magic[128] = b'X';
        assert!(matches!(
            PreparationRecord::parse(&wrong_magic),
            Err(Error::Catalog(_))
        ));
    }

    #[test]
    fn encode_does_not_write_on_error() {
        let (binding, catalog) = binding_and_catalog();
        let mut short = vec![0xa5; HEADER_BYTES + catalog.len() - 1];
        assert_eq!(
            encode(binding, &catalog, &mut short).unwrap_err(),
            Error::Output
        );
        assert!(short.iter().all(|&b| b == 0xa5));

        let other =
            CatalogBinding::new([0x66; 32], [2; 32], catalog.len() as u64, [3; 32]).unwrap();
        let mut output = vec![0xa5; HEADER_BYTES + catalog.len()];
        assert_eq!(
            encode(other, &catalog, &mut output).unwrap_err(),
            Error::Binding
        );
        assert!(output.iter().all(|&b| b == 0xa5));

        let mut placed = vec![0xa5; HEADER_BYTES + catalog.len()];
        placed[HEADER_BYTES..].copy_from_slice(&catalog);
        assert_eq!(
            encode_in_place(other, &mut placed, catalog.len()).unwrap_err(),
            Error::Binding
        );
        assert!(placed[..HEADER_BYTES].iter().all(|&b| b == 0xa5));
        assert_eq!(&placed[HEADER_BYTES..], catalog);
    }
}
