//! Canonical, authority-free bootstrap package choices for C4 preparation.
//! No User, workspace activation, publication receipt or runtime capability is encoded.

use crate::dependency_forest::DependencyForest;

pub const HEADER_BYTES: usize = 32;
pub const ACTION_BYTES: usize = 72;
pub const MAX_ACTIONS: usize = crate::dependency_forest::MAX_ROOTS;
pub const MAX_NAME_BYTES: usize = crate::assembly_data_grant::MAX_KEY_BYTES;
pub const MAX_BYTES: usize =
    HEADER_BYTES + MAX_ACTIONS * ACTION_BYTES + crate::dependency_forest::MAX_BYTES;
pub const COMMITMENT_DOMAIN: &[u8] = b"ScriptOS Bootstrap Package Catalog v1\0";
const MAGIC: &[u8; 8] = b"SOSBCAT1";
const _: () = {
    assert!(MAX_NAME_BYTES + 8 == ACTION_BYTES);
    assert!(MAX_BYTES == 154_532);
    assert!(MAX_BYTES as u64 <= crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action<'a> {
    pub name: &'a str,
    pub entry: u16,
    pub executable: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Forest(crate::dependency_forest::Error),
    Action,
    Output,
}

pub struct Catalog<'a> {
    bytes: &'a [u8],
    forest: DependencyForest<'a>,
    action_count: usize,
}

impl<'a> Catalog<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Format);
        }
        let count = usize::from(u16_at(bytes, 12));
        if &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || usize::from(u16_at(bytes, 10)) != HEADER_BYTES
            || count == 0
            || count > MAX_ACTIONS
            || u16_at(bytes, 14) != 0
            || bytes[24..32].iter().any(|&b| b != 0)
            || u32_at(bytes, 20) as u64 != bytes.len() as u64
        {
            return Err(Error::Format);
        }
        let forest_at = HEADER_BYTES + count * ACTION_BYTES;
        if forest_at > bytes.len() || u32_at(bytes, 16) as u64 != (bytes.len() - forest_at) as u64 {
            return Err(Error::Format);
        }
        let forest = DependencyForest::parse(&bytes[forest_at..]).map_err(Error::Forest)?;
        if forest.root_count() != count {
            return Err(Error::Format);
        }
        let mut previous = None;
        for i in 0..count {
            let action = parse_action(&bytes[HEADER_BYTES + i * ACTION_BYTES..][..ACTION_BYTES])?;
            validate_action(action, previous)?;
            previous = Some(action.name);
        }
        Ok(Self {
            bytes,
            forest,
            action_count: count,
        })
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn forest(&self) -> &DependencyForest<'a> {
        &self.forest
    }

    pub fn action_count(&self) -> usize {
        self.action_count
    }

    pub fn action(&self, index: usize) -> Option<Action<'a>> {
        if index >= self.action_count {
            return None;
        }
        parse_action(&self.bytes[HEADER_BYTES + index * ACTION_BYTES..][..ACTION_BYTES]).ok()
    }

    #[cfg(feature = "package-format")]
    pub fn commitment(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(COMMITMENT_DOMAIN);
        hash.update(&(self.bytes.len() as u64).to_le_bytes());
        hash.update(self.bytes);
        *hash.finalize().as_bytes()
    }
}

/// Encode preselected roots in action-name order. Complete validation precedes output mutation.
/// Each action corresponds to the forest root at the same index; neither input proves authority.
pub fn encode(actions: &[Action<'_>], forest: &[u8], output: &mut [u8]) -> Result<usize, Error> {
    if actions.is_empty() || actions.len() > MAX_ACTIONS {
        return Err(Error::Format);
    }
    let parsed = DependencyForest::parse(forest).map_err(Error::Forest)?;
    if parsed.root_count() != actions.len() {
        return Err(Error::Format);
    }
    let mut previous = None;
    for &action in actions {
        validate_action(action, previous)?;
        previous = Some(action.name);
    }
    let total = HEADER_BYTES + actions.len() * ACTION_BYTES + forest.len();
    if output.len() < total {
        return Err(Error::Output);
    }
    let bytes = &mut output[..total];
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..14].copy_from_slice(&(actions.len() as u16).to_le_bytes());
    bytes[16..20].copy_from_slice(&(forest.len() as u32).to_le_bytes());
    bytes[20..24].copy_from_slice(&(total as u32).to_le_bytes());
    for (i, action) in actions.iter().enumerate() {
        let row = &mut bytes[HEADER_BYTES + i * ACTION_BYTES..][..ACTION_BYTES];
        row[..2].copy_from_slice(&action.entry.to_le_bytes());
        row[2..4].copy_from_slice(&action.executable.to_le_bytes());
        row[4..6].copy_from_slice(&(action.name.len() as u16).to_le_bytes());
        row[8..8 + action.name.len()].copy_from_slice(action.name.as_bytes());
    }
    bytes[HEADER_BYTES + actions.len() * ACTION_BYTES..].copy_from_slice(forest);
    Ok(total)
}

fn validate_action(action: Action<'_>, previous: Option<&str>) -> Result<(), Error> {
    let name = action.name;
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name == "."
        || name == ".."
        || name
            .bytes()
            .any(|b| b < 32 || b == 127 || b == b'/' || b == b'\\')
        || previous.is_some_and(|prev| prev >= name)
        || usize::from(action.entry) >= crate::package_manifest::MAX_COUNTS[2]
        || usize::from(action.executable) >= crate::package_manifest::MAX_COUNTS[1]
    {
        return Err(Error::Action);
    }
    Ok(())
}

fn parse_action(row: &[u8]) -> Result<Action<'_>, Error> {
    let len = usize::from(u16_at(row, 4));
    if len == 0
        || len > MAX_NAME_BYTES
        || u16_at(row, 6) != 0
        || row[8 + len..].iter().any(|&b| b != 0)
    {
        return Err(Error::Action);
    }
    Ok(Action {
        name: core::str::from_utf8(&row[8..8 + len]).map_err(|_| Error::Action)?,
        entry: u16_at(row, 0),
        executable: u16_at(row, 2),
    })
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    // Independently laid out one-action/one-node wire; revision is descriptive, not provenance.
    fn golden() -> Vec<u8> {
        let mut bytes = Vec::from(*b"SOSBCAT1");
        bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
        bytes.extend_from_slice(&42u32.to_le_bytes());
        bytes.extend_from_slice(&146u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
        bytes.extend_from_slice(b"run");
        bytes.extend_from_slice(&[0; 61]);
        bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]); // one root at node zero, one node
        bytes.extend_from_slice(&[7; 32]);
        bytes.extend_from_slice(&[0; 4]); // zero content/service bindings
        bytes
    }

    #[test]
    fn independent_wire_and_complete_truncation_rejection() {
        let bytes = golden();
        assert_eq!(bytes.len(), 146);
        let parsed = Catalog::parse(&bytes).unwrap();
        assert_eq!(parsed.action_count(), 1);
        assert_eq!(
            parsed.action(0),
            Some(Action {
                name: "run",
                entry: 0,
                executable: 0
            })
        );
        assert!(parsed.action(1).is_none());
        assert!(parsed.action(usize::MAX).is_none());
        assert_eq!(parsed.forest().node(0).unwrap().revision(), [7; 32]);
        let mut output = [0xa5; 147];
        assert_eq!(
            encode(
                &[parsed.action(0).unwrap()],
                parsed.forest().as_bytes(),
                &mut output
            ),
            Ok(146)
        );
        assert_eq!(&output[..146], bytes);
        assert_eq!(output[146], 0xa5);
        for n in 0..bytes.len() {
            assert!(Catalog::parse(&bytes[..n]).is_err(), "prefix {n}");
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(Catalog::parse(&trailing).is_err());
    }

    #[test]
    fn malformed_header_action_and_forest_are_rejected() {
        let bytes = golden();
        for (at, value) in [
            (0, 0),
            (8, 2),
            (10, 31),
            (12, 0),
            (12, 65),
            (14, 1),
            (16, 41),
            (20, 145),
            (24, 1),
            (31, 1),
            (32, 255),
            (34, 255),
            (36, 0),
            (36, 65),
            (38, 1),
            (40, 0xff),
            (43, 1),
            (104, 0),
            (106, 1),
            (108, 0),
        ] {
            let mut wrong = bytes.clone();
            wrong[at] = value;
            assert!(Catalog::parse(&wrong).is_err(), "offset {at} value {value}");
        }
        let mut wrong = bytes;
        wrong[40..43].copy_from_slice(b"a/b");
        assert!(Catalog::parse(&wrong).is_err());
    }

    #[test]
    fn bounded_names_order_aliases_and_encoding_preflight() {
        let bytes = golden();
        let forest = &bytes[104..];
        for name in ["", ".", "..", "a/b", "a\\b", "a\n", "a\u{7f}"] {
            let mut output = [0xa5; 200];
            assert_eq!(
                encode(
                    &[Action {
                        name,
                        entry: 0,
                        executable: 0
                    }],
                    forest,
                    &mut output
                ),
                Err(Error::Action)
            );
            assert_eq!(output, [0xa5; 200]);
        }
        let name = "x".repeat(65);
        assert_eq!(
            encode(
                &[Action {
                    name: &name,
                    entry: 0,
                    executable: 0
                }],
                forest,
                &mut [0; 200]
            ),
            Err(Error::Action)
        );
        let name = "x".repeat(64);
        let action = Action {
            name: &name,
            entry: 0,
            executable: 0,
        };
        let mut short = [0xa5; 145];
        assert_eq!(encode(&[action], forest, &mut short), Err(Error::Output));
        assert_eq!(short, [0xa5; 145]);
        let mut output = [0; 200];
        let n = encode(&[action], forest, &mut output).unwrap();
        assert_eq!(
            Catalog::parse(&output[..n])
                .unwrap()
                .action(0)
                .unwrap()
                .name,
            name
        );

        let mut twice = vec![2, 0, 0, 0, 0, 0]; // two roots referencing the same node
        twice.extend_from_slice(&forest[4..]);
        let a = Action {
            name: "a",
            entry: 0,
            executable: 0,
        };
        let b = Action { name: "b", ..a };
        let mut output = [0xa5; 300];
        assert_eq!(encode(&[b, a], &twice, &mut output), Err(Error::Action));
        assert_eq!(encode(&[a, a], &twice, &mut output), Err(Error::Action));
        assert_eq!(output, [0xa5; 300]);
        let n = encode(&[a, b], &twice, &mut output).unwrap();
        let parsed = Catalog::parse(&output[..n]).unwrap();
        assert_eq!(parsed.forest().root(0), parsed.forest().root(1));
        // Same total length cannot hide a root/action coverage mismatch.
        assert_eq!(encode(&[a], &twice, &mut [0; 300]), Err(Error::Format));
    }

    #[test]
    fn maximum_action_count_keeps_full_root_coverage() {
        let bytes = golden();
        let mut forest = Vec::from((MAX_ACTIONS as u16).to_le_bytes());
        forest.extend_from_slice(&[0; MAX_ACTIONS * 2]);
        forest.extend_from_slice(&bytes[108..]);
        let names: Vec<_> = (0..MAX_ACTIONS).map(|i| std::format!("a{i:02}")).collect();
        let mut actions: Vec<_> = names
            .iter()
            .map(|s| Action {
                name: s,
                entry: 0,
                executable: 0,
            })
            .collect();
        let mut output = vec![0; MAX_BYTES];
        let n = encode(&actions, &forest, &mut output).unwrap();
        let parsed = Catalog::parse(&output[..n]).unwrap();
        assert_eq!(parsed.action_count(), MAX_ACTIONS);
        assert_eq!(parsed.forest().root_count(), MAX_ACTIONS);
        assert_eq!(parsed.forest().node_count(), 1);
        actions.push(Action {
            name: "z",
            entry: 0,
            executable: 0,
        });
        assert_eq!(encode(&actions, &forest, &mut output), Err(Error::Format));
        assert!(Catalog::parse(&vec![0; MAX_BYTES + 1]).is_err());
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn commitment_uses_complete_canonical_bytes_and_separate_domain() {
        let bytes = golden();
        let catalog = Catalog::parse(&bytes).unwrap();
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Bootstrap Package Catalog v1\0");
        hash.update(&146u64.to_le_bytes());
        hash.update(&bytes);
        assert_eq!(catalog.commitment(), *hash.finalize().as_bytes());
        let mut raw = blake3::Hasher::new();
        raw.update(b"ScriptOS RawStore Object v1\0");
        raw.update(&bytes);
        assert_ne!(catalog.commitment(), *raw.finalize().as_bytes());
        let mut renamed = bytes.clone();
        renamed[40] = b's';
        assert_ne!(
            catalog.commitment(),
            Catalog::parse(&renamed).unwrap().commitment()
        );
        let mut revision = bytes.clone();
        revision[110] ^= 1;
        assert_ne!(
            catalog.commitment(),
            Catalog::parse(&revision).unwrap().commitment()
        );
    }
}
