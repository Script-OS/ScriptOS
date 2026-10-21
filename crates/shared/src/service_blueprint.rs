//! Bounded, authority-free codec for the default workspace service DAG.
//!
//! The selected assembler owns configuration and launch authority. Decoding a graph never
//! grants a handle, authorizes an action, reserves resources, or starts a service.

use crate::native_action::{NativeTargetReference, TARGET_BYTES};
use crate::resource_policy::ResourceLimits;
use crate::startup_abi::{
    STARTUP_ARG_MAX_BYTES, STARTUP_ARG_MAX_COUNT, STARTUP_ARG_RECORD_BYTES,
    STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAX_BYTES,
};

pub const MAGIC: [u8; 8] = *b"SOSDAG04";
pub const VERSION: u16 = 4;
pub const HEADER_BYTES: usize = 32;
pub const NODE_BYTES: usize = 248;
const TARGET_OFFSET: usize = 8;
const LIMITS_OFFSET: usize = TARGET_OFFSET + TARGET_BYTES;
const ARGUMENTS_OFFSET: usize = LIMITS_OFFSET + 88;
pub const EDGE_BYTES: usize = 12;
pub const MAX_NODES: usize = 64;
pub const MAX_EDGES: usize = MAX_NODES * (MAX_NODES - 1) / 2;
pub const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_NODES * NODE_BYTES + MAX_EDGES * EDGE_BYTES + MAX_ARGUMENT_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WorkspaceKind {
    System = 1,
    Normal = 2,
}

impl WorkspaceKind {
    pub const fn from_raw(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::System),
            2 => Some(Self::Normal),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DependencyKind {
    /// The prerequisite must become Ready and its failure stops the dependent.
    Requires = 1,
    /// Ordering only; neither Ready nor failure is inherited.
    StartAfter = 2,
}

impl DependencyKind {
    pub const fn from_raw(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Requires),
            2 => Some(Self::StartAfter),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node<'a> {
    pub id: u32,
    /// Exact Assembly record, source and realm-qualified declaration are part of the DAG preimage.
    pub target: NativeTargetReference<'a>,
    pub required_target: bool,
    /// Claimed ceilings; only the owning assembler can approve and reserve them.
    pub limits: ResourceLimits,
    /// Canonical explicit argv bytes retained in the signed graph; empty means argc zero.
    pub arguments: &'a [u8],
}

impl<'a> Node<'a> {
    pub fn decoded_arguments(self) -> Result<Arguments<'a>, Error> {
        Arguments::parse(self.arguments)
    }
}

#[derive(Clone, Copy)]
pub struct Arguments<'a> {
    bytes: &'a [u8],
    count: usize,
}

impl<'a> Arguments<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        validate_arguments(bytes)?;
        Ok(Self { bytes, count: if bytes.is_empty() { 0 } else { read_u16(bytes, 0) as usize } })
    }

    pub const fn len(self) -> usize { self.count }

    pub fn get(self, index: usize) -> Option<&'a str> {
        if index >= self.count { return None; }
        let mut cursor = 2;
        for position in 0..=index {
            let length = read_u16(self.bytes, cursor) as usize;
            cursor += 2;
            if position == index {
                return core::str::from_utf8(&self.bytes[cursor..cursor + length]).ok();
            }
            cursor += length;
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub dependent: u32,
    pub prerequisite: u32,
    pub kind: DependencyKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Magic,
    Version,
    Header,
    Length,
    Capacity,
    Reserved,
    Workspace,
    Node,
    Arguments,
    Dependency,
    Order,
    MissingNode,
    Cycle,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeRejection {
    Revision,
    Provider,
    Unauthorized,
    ExclusiveResource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmissionError {
    Workspace,
    Budget,
    Node { id: u32, reason: NodeRejection },
}

#[derive(Clone, Copy)]
pub struct ServiceBlueprint<'a> {
    bytes: &'a [u8],
    workspace: WorkspaceKind,
    node_count: usize,
    edge_count: usize,
}

impl<'a> ServiceBlueprint<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::Truncated);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::Capacity);
        }
        if bytes[..8] != MAGIC {
            return Err(Error::Magic);
        }
        if read_u16(bytes, 8) != VERSION {
            return Err(Error::Version);
        }
        if read_u16(bytes, 10) as usize != HEADER_BYTES {
            return Err(Error::Header);
        }
        let node_count = read_u16(bytes, 16) as usize;
        let edge_count = read_u16(bytes, 18) as usize;
        if node_count == 0 || node_count > MAX_NODES || edge_count > MAX_EDGES {
            return Err(Error::Capacity);
        }
        let fixed = HEADER_BYTES
            .checked_add(node_count * NODE_BYTES)
            .and_then(|length| length.checked_add(edge_count * EDGE_BYTES))
            .ok_or(Error::Length)?;
        if read_u32(bytes, 12) as usize != bytes.len() || bytes.len() < fixed
            || bytes.len() - fixed > MAX_ARGUMENT_BYTES {
            return Err(Error::Length);
        }
        let workspace = WorkspaceKind::from_raw(bytes[20]).ok_or(Error::Workspace)?;
        if bytes[21..HEADER_BYTES].iter().any(|byte| *byte != 0) {
            return Err(Error::Reserved);
        }
        let view = Self {
            bytes,
            workspace,
            node_count,
            edge_count,
        };
        let mut last_id = 0;
        let mut has_target = false;
        let mut argument_cursor = 0usize;
        for index in 0..node_count {
            let offset = HEADER_BYTES + index * NODE_BYTES;
            NativeTargetReference::parse(&bytes[offset + TARGET_OFFSET..offset + LIMITS_OFFSET])
                .map_err(|_| Error::Node)?;
            let argument_offset = read_u32(bytes, offset + ARGUMENTS_OFFSET) as usize;
            let argument_length = read_u32(bytes, offset + ARGUMENTS_OFFSET + 4) as usize;
            if argument_length == 0 {
                if argument_offset != 0 { return Err(Error::Arguments); }
            } else {
                let end = argument_cursor.checked_add(argument_length).ok_or(Error::Arguments)?;
                if argument_offset != argument_cursor || end > bytes.len() - fixed {
                    return Err(Error::Arguments);
                }
                validate_arguments(&bytes[fixed + argument_cursor..fixed + end])?;
                argument_cursor = end;
            }
            let node = view.node_at(index);
            if node.id <= last_id {
                return Err(Error::Order);
            }
            if !node.limits.is_well_formed() || !node.limits.memory_page_limits().is_well_formed() {
                return Err(Error::Node);
            }
            if bytes[offset + 4] > 1 || bytes[offset + 5..offset + 8].iter().any(|b| *b != 0) {
                return Err(Error::Reserved);
            }
            last_id = node.id;
            has_target |= node.required_target;
        }
        if fixed + argument_cursor != bytes.len() { return Err(Error::Length); }
        if !has_target {
            return Err(Error::Node);
        }
        let mut previous = (0, 0);
        for index in 0..edge_count {
            let edge = view.dependency(index)?;
            let key = (edge.dependent, edge.prerequisite);
            if key <= previous || edge.dependent == edge.prerequisite {
                return Err(Error::Order);
            }
            if view.index_of(edge.dependent).is_none() || view.index_of(edge.prerequisite).is_none()
            {
                return Err(Error::MissingNode);
            }
            previous = key;
        }
        view.check_acyclic()?;
        Ok(view)
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub const fn workspace(self) -> WorkspaceKind {
        self.workspace
    }

    pub const fn node_count(self) -> usize {
        self.node_count
    }

    pub const fn dependency_count(self) -> usize {
        self.edge_count
    }

    pub fn node(self, index: usize) -> Option<Node<'a>> {
        (index < self.node_count).then(|| self.node_at(index))
    }

    fn node_at(self, index: usize) -> Node<'a> {
        let offset = HEADER_BYTES + index * NODE_BYTES;
        let fixed = HEADER_BYTES + self.node_count * NODE_BYTES + self.edge_count * EDGE_BYTES;
        let argument_offset = read_u32(self.bytes, offset + ARGUMENTS_OFFSET) as usize;
        let argument_length = read_u32(self.bytes, offset + ARGUMENTS_OFFSET + 4) as usize;
        Node {
            id: read_u32(self.bytes, offset),
            target: NativeTargetReference::parse(
                &self.bytes[offset + TARGET_OFFSET..offset + LIMITS_OFFSET],
            )
            .expect("parsed ServiceBlueprint validates every NativeTargetReference"),
            required_target: self.bytes[offset + 4] == 1,
            limits: read_limits(self.bytes, offset + LIMITS_OFFSET),
            arguments: &self.bytes[fixed + argument_offset..fixed + argument_offset + argument_length],
        }
    }

    pub fn dependency(self, index: usize) -> Result<Dependency, Error> {
        if index >= self.edge_count {
            return Err(Error::MissingNode);
        }
        let offset = HEADER_BYTES + self.node_count * NODE_BYTES + index * EDGE_BYTES;
        if self.bytes[offset + 9..offset + EDGE_BYTES]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(Error::Reserved);
        }
        let kind = DependencyKind::from_raw(self.bytes[offset + 8]).ok_or(Error::Dependency)?;
        Ok(Dependency {
            dependent: read_u32(self.bytes, offset),
            prerequisite: read_u32(self.bytes, offset + 4),
            kind,
        })
    }

    /// Structural graph validation is separate from this read-only policy comparison.
    /// The callback must compare against an independent approved package/provider/grant source.
    pub fn check_admission(
        self,
        workspace: WorkspaceKind,
        budget: ResourceLimits,
        mut check_node: impl FnMut(Node<'a>) -> Result<(), NodeRejection>,
    ) -> Result<(), AdmissionError> {
        if self.workspace != workspace {
            return Err(AdmissionError::Workspace);
        }
        if !budget.is_well_formed() || !budget.memory_page_limits().is_well_formed() {
            return Err(AdmissionError::Budget);
        }
        for index in 0..self.node_count {
            let node = self.node_at(index);
            if !node.limits.fits_within(budget) {
                return Err(AdmissionError::Budget);
            }
        }
        for index in 0..self.node_count {
            let node = self.node_at(index);
            check_node(node).map_err(|reason| AdmissionError::Node {
                id: node.id,
                reason,
            })?;
        }
        Ok(())
    }

    fn index_of(self, id: u32) -> Option<usize> {
        (0..self.node_count).find(|index| self.node_at(*index).id == id)
    }

    fn check_acyclic(self) -> Result<(), Error> {
        let mut indegree = [0u16; MAX_NODES];
        for edge_index in 0..self.edge_count {
            let edge = self.dependency(edge_index)?;
            let index = self.index_of(edge.dependent).ok_or(Error::MissingNode)?;
            indegree[index] += 1;
        }
        let mut removed = [false; MAX_NODES];
        for _ in 0..self.node_count {
            let Some(next) =
                (0..self.node_count).find(|index| !removed[*index] && indegree[*index] == 0)
            else {
                return Err(Error::Cycle);
            };
            removed[next] = true;
            let id = self.node_at(next).id;
            for edge_index in 0..self.edge_count {
                let edge = self.dependency(edge_index)?;
                if edge.prerequisite == id {
                    let dependent = self.index_of(edge.dependent).ok_or(Error::MissingNode)?;
                    indegree[dependent] -= 1;
                }
            }
        }
        Ok(())
    }
}

/// Encode into caller-owned memory; parsing the result enforces the same canonical rules.
pub fn encode_into(
    workspace: WorkspaceKind,
    nodes: &[Node<'_>],
    edges: &[Dependency],
    output: &mut [u8],
) -> Result<usize, Error> {
    if nodes.is_empty() || nodes.len() > MAX_NODES || edges.len() > MAX_EDGES {
        return Err(Error::Capacity);
    }
    let fixed = HEADER_BYTES + nodes.len() * NODE_BYTES + edges.len() * EDGE_BYTES;
    let argument_bytes = nodes.iter().try_fold(0usize, |sum, node| {
        validate_arguments(node.arguments)?;
        sum.checked_add(node.arguments.len()).ok_or(Error::Capacity)
    })?;
    if argument_bytes > MAX_ARGUMENT_BYTES { return Err(Error::Capacity); }
    let length = fixed + argument_bytes;
    let bytes = output.get_mut(..length).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(&MAGIC);
    bytes[8..10].copy_from_slice(&VERSION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(length as u32).to_le_bytes());
    bytes[16..18].copy_from_slice(&(nodes.len() as u16).to_le_bytes());
    bytes[18..20].copy_from_slice(&(edges.len() as u16).to_le_bytes());
    bytes[20] = workspace as u8;
    let mut argument_cursor = 0;
    for (index, node) in nodes.iter().enumerate() {
        let offset = HEADER_BYTES + index * NODE_BYTES;
        bytes[offset..offset + 4].copy_from_slice(&node.id.to_le_bytes());
        bytes[offset + 4] = u8::from(node.required_target);
        node.target
            .encode_into(&mut bytes[offset + TARGET_OFFSET..offset + LIMITS_OFFSET])
            .map_err(|_| Error::Node)?;
        write_limits(bytes, offset + LIMITS_OFFSET, node.limits);
        if !node.arguments.is_empty() {
            bytes[offset + ARGUMENTS_OFFSET..offset + ARGUMENTS_OFFSET + 4]
                .copy_from_slice(&(argument_cursor as u32).to_le_bytes());
            bytes[offset + ARGUMENTS_OFFSET + 4..offset + NODE_BYTES]
                .copy_from_slice(&(node.arguments.len() as u32).to_le_bytes());
            bytes[fixed + argument_cursor..fixed + argument_cursor + node.arguments.len()]
                .copy_from_slice(node.arguments);
            argument_cursor += node.arguments.len();
        }
    }
    for (index, edge) in edges.iter().enumerate() {
        let offset = HEADER_BYTES + nodes.len() * NODE_BYTES + index * EDGE_BYTES;
        bytes[offset..offset + 4].copy_from_slice(&edge.dependent.to_le_bytes());
        bytes[offset + 4..offset + 8].copy_from_slice(&edge.prerequisite.to_le_bytes());
        bytes[offset + 8] = edge.kind as u8;
    }
    ServiceBlueprint::parse(bytes)?;
    Ok(length)
}

/// Encode the exact caller-provided argv sequence without deriving argv[0] from an Action.
pub fn encode_arguments(arguments: &[&str], output: &mut [u8]) -> Result<usize, Error> {
    if arguments.is_empty() { return Ok(0); }
    if arguments.len() > STARTUP_ARG_MAX_COUNT { return Err(Error::Capacity); }
    let mut startup_payload_bytes = 0usize;
    let length = arguments.iter().try_fold(2usize, |sum, argument| {
        if argument.len() > STARTUP_ARG_MAX_BYTES || argument.as_bytes().contains(&0) {
            return Err(Error::Arguments);
        }
        startup_payload_bytes += argument.len();
        sum.checked_add(2 + argument.len()).ok_or(Error::Capacity)
    })?;
    if length > MAX_ARGUMENT_BYTES
        || STARTUP_DATA_HEADER_BYTES + arguments.len() * STARTUP_ARG_RECORD_BYTES + startup_payload_bytes
            > STARTUP_DATA_MAX_BYTES
    {
        return Err(Error::Capacity);
    }
    let bytes = output.get_mut(..length).ok_or(Error::Output)?;
    bytes[..2].copy_from_slice(&(arguments.len() as u16).to_le_bytes());
    let mut cursor = 2;
    for argument in arguments {
        bytes[cursor..cursor + 2].copy_from_slice(&(argument.len() as u16).to_le_bytes());
        cursor += 2;
        bytes[cursor..cursor + argument.len()].copy_from_slice(argument.as_bytes());
        cursor += argument.len();
    }
    Ok(length)
}

fn validate_arguments(bytes: &[u8]) -> Result<(), Error> {
    if bytes.is_empty() { return Ok(()); }
    if bytes.len() < 4 { return Err(Error::Arguments); }
    let count = read_u16(bytes, 0) as usize;
    if count == 0 || count > STARTUP_ARG_MAX_COUNT { return Err(Error::Arguments); }
    let mut cursor = 2;
    let mut startup_payload_bytes = 0usize;
    for _ in 0..count {
        if cursor + 2 > bytes.len() { return Err(Error::Arguments); }
        let length = read_u16(bytes, cursor) as usize;
        cursor += 2;
        let end = cursor.checked_add(length).ok_or(Error::Arguments)?;
        let argument = bytes.get(cursor..end).ok_or(Error::Arguments)?;
        if length > STARTUP_ARG_MAX_BYTES || argument.contains(&0) || core::str::from_utf8(argument).is_err() {
            return Err(Error::Arguments);
        }
        startup_payload_bytes += length;
        cursor = end;
    }
    if cursor != bytes.len()
        || STARTUP_DATA_HEADER_BYTES + count * STARTUP_ARG_RECORD_BYTES + startup_payload_bytes
            > STARTUP_DATA_MAX_BYTES
    {
        return Err(Error::Arguments);
    }
    Ok(())
}

fn read_limits(bytes: &[u8], offset: usize) -> ResourceLimits {
    ResourceLimits {
        period_ns: read_u64(bytes, offset),
        cpu_time_ns: read_u64(bytes, offset + 8),
        io_bytes: read_u64(bytes, offset + 16),
        virtual_pages: read_u64(bytes, offset + 24),
        preserve_pages: read_u64(bytes, offset + 32),
        resident_pages: read_u64(bytes, offset + 40),
        io_queue_entries: read_u64(bytes, offset + 48),
        processes: read_u64(bytes, offset + 56),
        threads: read_u64(bytes, offset + 64),
        handle_entries: read_u64(bytes, offset + 72),
        inbound_invocations: read_u64(bytes, offset + 80),
    }
}

fn write_limits(bytes: &mut [u8], offset: usize, limits: ResourceLimits) {
    for (index, value) in [
        limits.period_ns,
        limits.cpu_time_ns,
        limits.io_bytes,
        limits.virtual_pages,
        limits.preserve_pages,
        limits.resident_pages,
        limits.io_queue_entries,
        limits.processes,
        limits.threads,
        limits.handle_entries,
        limits.inbound_invocations,
    ]
    .iter()
    .enumerate()
    {
        bytes[offset + index * 8..offset + index * 8 + 8].copy_from_slice(&value.to_le_bytes());
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
