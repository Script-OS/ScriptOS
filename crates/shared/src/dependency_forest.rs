//! Structural decoder for the dependency component embedded in Native selections.
//! Canonical ordinals retain roots, sharing and cycles; they confer no authority.
//! Actual package revisions, exports, variants and provenance require the outer
//! checked-package graph. The containing format chooses the schema version.

use crate::package_manifest::MAX_COUNTS;

pub const MAX_NODES: usize = 64;
pub const MAX_ROOTS: usize = 64;
pub const MAX_BINDINGS_PER_NODE: usize = 64;
pub const MAX_BYTES: usize = 149_892;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Capacity,
    Length,
    Reference,
    Order,
    InvalidSelection,
    Reserved,
}

#[derive(Clone, Copy)]
pub struct DependencyForest<'a> {
    bytes: &'a [u8],
    root_count: u16,
    roots: [u16; MAX_ROOTS],
    node_count: u16,
    offsets: [u32; MAX_NODES],
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    bytes: &'a [u8],
    offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentProvider {
    pub node: u16,
    pub export: u16,
    pub executable: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentBinding {
    pub slot: u32,
    pub provider: Option<ContentProvider>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceBinding {
    pub interface_id: [u64; 2],
    pub provider: u16,
    pub provided_interface: u16,
    pub executable: u16,
}

impl<'a> DependencyForest<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Capacity);
        }
        let mut at = 0;
        let root_count = read_u16(bytes, &mut at)?;
        if usize::from(root_count) > MAX_ROOTS {
            return Err(Error::Capacity);
        }
        let mut roots = [0; MAX_ROOTS];
        for root in roots.iter_mut().take(usize::from(root_count)) {
            *root = read_u16(bytes, &mut at)?;
        }
        let node_count = read_u16(bytes, &mut at)?;
        if usize::from(node_count) > MAX_NODES {
            return Err(Error::Capacity);
        }
        if root_count != 0 && node_count == 0 {
            return Err(Error::Reference);
        }
        for &root in roots.iter().take(usize::from(root_count)) {
            if root >= node_count {
                return Err(Error::Reference);
            }
        }
        let mut offsets = [0; MAX_NODES];
        let mut next = 0usize;
        for &root in roots.iter().take(usize::from(root_count)) {
            discover(root, &mut next, usize::from(node_count))?;
        }
        for ordinal in 0..usize::from(node_count) {
            // A hidden component cannot make itself reachable through its own
            // outgoing edges. Only roots and previously visited nodes discover it.
            if ordinal >= next {
                return Err(Error::Order);
            }
            offsets[ordinal] = u32::try_from(at).map_err(|_| Error::Length)?;
            need(bytes, at, 36)?;
            at += 32;
            let content_count = usize::from(read_u16(bytes, &mut at)?);
            let service_count = usize::from(read_u16(bytes, &mut at)?);
            if content_count > MAX_BINDINGS_PER_NODE || service_count > MAX_BINDINGS_PER_NODE {
                return Err(Error::Capacity);
            }
            let mut previous_slot = 0u32;
            for _ in 0..content_count {
                let slot = read_u32(bytes, &mut at)?;
                if slot == 0 {
                    return Err(Error::InvalidSelection);
                }
                if slot <= previous_slot {
                    return Err(Error::Order);
                }
                previous_slot = slot;
                let presence = read_u8(bytes, &mut at)?;
                let reserved = read_u8(bytes, &mut at)?;
                if reserved != 0 {
                    return Err(Error::Reserved);
                }
                let provider = read_u16(bytes, &mut at)?;
                let export = read_u16(bytes, &mut at)?;
                let executable = read_u16(bytes, &mut at)?;
                if presence == 0 {
                    if provider != 0 || export != 0 || executable != 0 {
                        return Err(Error::InvalidSelection);
                    }
                } else if presence == 1 {
                    if provider >= node_count
                        || usize::from(export) >= MAX_COUNTS[3]
                        || (executable != u16::MAX && usize::from(executable) >= MAX_COUNTS[1])
                    {
                        return Err(Error::Reference);
                    }
                    discover(provider, &mut next, usize::from(node_count))?;
                } else {
                    return Err(Error::InvalidSelection);
                }
            }
            let mut previous_interface = [0u64; 2];
            for _ in 0..service_count {
                let interface_id = [read_u64(bytes, &mut at)?, read_u64(bytes, &mut at)?];
                if interface_id == [0, 0] {
                    return Err(Error::InvalidSelection);
                }
                if interface_id <= previous_interface {
                    return Err(Error::Order);
                }
                previous_interface = interface_id;
                let provider = read_u16(bytes, &mut at)?;
                let provided_interface = read_u16(bytes, &mut at)?;
                let executable = read_u16(bytes, &mut at)?;
                let reserved = read_u16(bytes, &mut at)?;
                if reserved != 0 {
                    return Err(Error::Reserved);
                }
                if provider >= node_count
                    || usize::from(provided_interface) >= MAX_COUNTS[4]
                    || usize::from(executable) >= MAX_COUNTS[1]
                {
                    return Err(Error::Reference);
                }
                discover(provider, &mut next, usize::from(node_count))?;
            }
        }
        if next != usize::from(node_count) {
            return Err(Error::Order);
        }
        if at != bytes.len() {
            return Err(Error::Length);
        }
        Ok(Self {
            bytes,
            root_count,
            roots,
            node_count,
            offsets,
        })
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn root_count(&self) -> usize {
        usize::from(self.root_count)
    }
    pub fn root(&self, index: usize) -> Option<u16> {
        self.roots
            .get(index)
            .copied()
            .filter(|_| index < usize::from(self.root_count))
    }
    pub fn node_count(&self) -> usize {
        usize::from(self.node_count)
    }
    pub fn node(&self, index: usize) -> Option<Node<'a>> {
        if index >= usize::from(self.node_count) {
            return None;
        }
        Some(Node {
            bytes: self.bytes,
            offset: usize::try_from(self.offsets[index]).ok()?,
        })
    }
}

impl<'a> Node<'a> {
    pub fn revision(&self) -> [u8; 32] {
        self.bytes[self.offset..self.offset + 32]
            .try_into()
            .expect("validated node revision")
    }
    pub fn content_count(&self) -> usize {
        usize::from(u16::from_le_bytes(
            self.bytes[self.offset + 32..self.offset + 34]
                .try_into()
                .unwrap(),
        ))
    }
    pub fn service_count(&self) -> usize {
        usize::from(u16::from_le_bytes(
            self.bytes[self.offset + 34..self.offset + 36]
                .try_into()
                .unwrap(),
        ))
    }
    pub fn content(&self, index: usize) -> Option<ContentBinding> {
        if index >= self.content_count() {
            return None;
        }
        let at = self.offset + 36 + index * 12;
        let slot = u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap());
        let provider = if self.bytes[at + 4] == 0 {
            None
        } else {
            Some(ContentProvider {
                node: u16::from_le_bytes(self.bytes[at + 6..at + 8].try_into().unwrap()),
                export: u16::from_le_bytes(self.bytes[at + 8..at + 10].try_into().unwrap()),
                executable: Some(u16::from_le_bytes(
                    self.bytes[at + 10..at + 12].try_into().unwrap(),
                ))
                .filter(|&value| value != u16::MAX),
            })
        };
        Some(ContentBinding { slot, provider })
    }
    pub fn service(&self, index: usize) -> Option<ServiceBinding> {
        if index >= self.service_count() {
            return None;
        }
        let at = self.offset + 36 + self.content_count() * 12 + index * 24;
        Some(ServiceBinding {
            interface_id: [
                u64::from_le_bytes(self.bytes[at..at + 8].try_into().unwrap()),
                u64::from_le_bytes(self.bytes[at + 8..at + 16].try_into().unwrap()),
            ],
            provider: u16::from_le_bytes(self.bytes[at + 16..at + 18].try_into().unwrap()),
            provided_interface: u16::from_le_bytes(
                self.bytes[at + 18..at + 20].try_into().unwrap(),
            ),
            executable: u16::from_le_bytes(self.bytes[at + 20..at + 22].try_into().unwrap()),
        })
    }
}

fn discover(provider: u16, next: &mut usize, count: usize) -> Result<(), Error> {
    let provider = usize::from(provider);
    if provider >= count {
        return Err(Error::Reference);
    }
    // The visited set is the contiguous prefix 0..next in canonical BFS order.
    if provider > *next {
        return Err(Error::Order);
    }
    if provider == *next {
        *next += 1;
    }
    Ok(())
}

fn need(bytes: &[u8], at: usize, count: usize) -> Result<(), Error> {
    if bytes.len().saturating_sub(at) < count {
        Err(Error::Truncated)
    } else {
        Ok(())
    }
}
fn read_u8(bytes: &[u8], at: &mut usize) -> Result<u8, Error> {
    need(bytes, *at, 1)?;
    let value = bytes[*at];
    *at += 1;
    Ok(value)
}
fn read_u16(bytes: &[u8], at: &mut usize) -> Result<u16, Error> {
    need(bytes, *at, 2)?;
    let value = u16::from_le_bytes(bytes[*at..*at + 2].try_into().unwrap());
    *at += 2;
    Ok(value)
}
fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, Error> {
    need(bytes, *at, 4)?;
    let value = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap());
    *at += 4;
    Ok(value)
}
fn read_u64(bytes: &[u8], at: &mut usize) -> Result<u64, Error> {
    need(bytes, *at, 8)?;
    let value = u64::from_le_bytes(bytes[*at..*at + 8].try_into().unwrap());
    *at += 8;
    Ok(value)
}
