//! Checked explicit ordinary dependency choices. No solver or runtime authority.
//!
//! The rooted dependency projection is only one input to future instance/assembly
//! identity. Realm, state, namespace, grants and resources are deliberately not
//! replaced with dummy digests here. Equal package bytes do not intern nodes.
use alloc::{string::String, vec, vec::Vec};
use shared::build_provenance::TrustedProvenanceKey;
use shared::native_notes::ROLE_RUNTIME;
use shared::package_manifest::{Format, Object, PackageManifest, ROLE_ENTRY};
use shared::package_requirements::RecordKind;

/// Host checker bound, not a system-wide Package Store or workspace limit.
pub const MAX_PACKAGES: usize = shared::dependency_forest::MAX_NODES;
pub const MAX_BINDINGS_PER_KIND: usize = MAX_PACKAGES * 64;
pub const MAX_CODE_MEMBERS: usize = MAX_PACKAGES * shared::package_manifest::MAX_COUNTS[1];
pub const MAX_CODE_PROJECTION_BYTES: usize = 4 + MAX_CODE_MEMBERS * (72 + 64 * 8);

pub struct PackageInput<'a> {
    pub manifest: &'a [u8],
    pub objects: &'a [&'a [u8]],
    pub provenance: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentProvider {
    pub node: u16,
    pub export: u16,
    /// RuntimeCode selects one declared executable variant; Resource uses its
    /// complete export object set and must not select an executable.
    pub executable: Option<u16>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentBinding {
    pub consumer: u16,
    pub slot: u32,
    pub provider: Option<ContentProvider>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceBinding {
    pub consumer: u16,
    pub interface_id: [u64; 2],
    pub provider: u16,
    pub provided_interface: u16,
    pub executable: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeCodeMember {
    /// Package-input reference, not a runtime instance or a canonical ordinal.
    pub node: u16,
    pub executable: u16,
    pub package_revision: [u8; 32],
    pub object: u16,
    pub object_hash: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeCodeEdge {
    /// Indices into this code closure's BFS member array.
    pub consumer: u16,
    pub slot: u32,
    pub provider: u16,
    pub export: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeServiceUse {
    /// The host code member that declares this use; the service stays external.
    pub member: u16,
    pub binding: ServiceBinding,
}

pub struct NativeCodeClosure {
    root_entry: u16,
    members: Vec<NativeCodeMember>,
    edges: Vec<NativeCodeEdge>,
    services: Vec<NativeServiceUse>,
}

/// Canonical dependency bytes for ordered anchors, plus a local reference map.
/// Original node numbers never enter `bytes`. No Assembly identity or authority.
pub struct DependencyForest {
    nodes: Vec<u16>,
    bytes: Vec<u8>,
}

impl DependencyForest {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Translate a checked graph reference; unreachable and unknown nodes have
    /// no ordinal. This mapping is local, not a persisted package identifier.
    pub fn node_ordinal(&self, original: u16) -> Option<u16> {
        self.nodes
            .iter()
            .position(|&node| node == original)
            .map(|ordinal| ordinal as u16)
    }

    pub(crate) fn original_nodes(&self) -> &[u16] {
        &self.nodes
    }
}

impl NativeCodeClosure {
    pub fn root_entry(&self) -> u16 {
        self.root_entry
    }

    pub fn members(&self) -> &[NativeCodeMember] {
        &self.members
    }
    pub fn edges(&self) -> &[NativeCodeEdge] {
        &self.edges
    }
    pub fn services(&self) -> &[NativeServiceUse] {
        &self.services
    }

    /// Code-only projection. Service requirements remain available through
    /// `services()` for the later realm/initial-CAP assembly gate. This is not
    /// a complete instance, Assembly, NativeLoadPlan or binding-sensitive key.
    pub fn code_projection(&self) -> Vec<u8> {
        let mut node_ordinals = [u16::MAX; MAX_PACKAGES];
        let mut next = 0u16;
        for member in &self.members {
            let slot = &mut node_ordinals[member.node as usize];
            if *slot == u16::MAX {
                *slot = next;
                next += 1;
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(&self.root_entry.to_le_bytes());
        out.extend_from_slice(&(self.members.len() as u16).to_le_bytes());
        let mut edge_start = 0;
        for (index, member) in self.members.iter().enumerate() {
            out.extend_from_slice(&node_ordinals[member.node as usize].to_le_bytes());
            out.extend_from_slice(&member.executable.to_le_bytes());
            out.extend_from_slice(&member.package_revision);
            out.extend_from_slice(&member.object.to_le_bytes());
            out.extend_from_slice(&member.object_hash);
            // Edges were appended in BFS consumer order.
            let count = self.edges[edge_start..]
                .iter()
                .take_while(|edge| edge.consumer as usize == index)
                .count();
            out.extend_from_slice(&(count as u16).to_le_bytes());
            for edge in &self.edges[edge_start..edge_start + count] {
                out.extend_from_slice(&edge.slot.to_le_bytes());
                out.extend_from_slice(&edge.provider.to_le_bytes());
                out.extend_from_slice(&edge.export.to_le_bytes());
            }
            edge_start += count;
        }
        out
    }
}

/// Derived read-only content description, not a mounted namespace or capability.
/// Object paths remain relative to this mount; tuple indices refer to the exact
/// package manifest, never to host files, memory mappings or runtime handles.
#[derive(Debug, PartialEq, Eq)]
pub struct ContentMount<'a> {
    pub path: String,
    /// Exact graph node selected by this checked content edge. This is a local
    /// lookup key only; it is deliberately absent from namespace projection.
    pub node: u16,
    pub package_revision: [u8; 32],
    pub objects: Vec<(u16, Object<'a>)>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Manifest,
    Profile(super::native_profile::Error),
    Provenance(super::native_elf::ProvenanceError),
    Order,
    Coverage,
    Reference,
    Provider,
    Variant,
    Symbols,
    EntryContract,
    Revision,
    CodeProjection,
}

pub struct DependencyBindings<'a> {
    packages: Vec<PackageManifest<'a>>,
    objects: Vec<&'a [&'a [u8]]>,
    content: Vec<ContentBinding>,
    services: Vec<ServiceBinding>,
}

impl<'a> DependencyBindings<'a> {
    /// Import a canonical dependency component against exact package inputs in
    /// forest-node order. Parsing alone authenticates no package or provenance:
    /// this reuses the full self/profile/current-trust and binding checks.
    /// Empty forests are valid structural components, but have no package graph
    /// to admit through this nonempty-graph constructor.
    pub fn check_forest(
        forest: &shared::dependency_forest::DependencyForest<'_>,
        inputs: &[PackageInput<'a>],
        epoch: u64,
        keys: &[TrustedProvenanceKey],
    ) -> Result<Self, Error> {
        if inputs.len() != forest.node_count() {
            return Err(Error::Coverage);
        }
        let mut content = Vec::new();
        let mut services = Vec::new();
        for index in 0..forest.node_count() {
            let node = forest.node(index).expect("parsed forest node");
            for edge in 0..node.content_count() {
                let binding = node.content(edge).expect("parsed content binding");
                content.push(ContentBinding {
                    consumer: index as u16,
                    slot: binding.slot,
                    provider: binding.provider.map(|provider| ContentProvider {
                        node: provider.node,
                        export: provider.export,
                        executable: provider.executable,
                    }),
                });
            }
            for edge in 0..node.service_count() {
                let binding = node.service(edge).expect("parsed service binding");
                services.push(ServiceBinding {
                    consumer: index as u16,
                    interface_id: binding.interface_id,
                    provider: binding.provider,
                    provided_interface: binding.provided_interface,
                    executable: binding.executable,
                });
            }
        }
        let graph = Self::check(inputs, &content, &services, epoch, keys)?;
        for (index, package) in graph.packages.iter().enumerate() {
            if package.revision_digest() != forest.node(index).unwrap().revision() {
                return Err(Error::Revision);
            }
        }
        Ok(graph)
    }

    /// Check all self objects, current provenance policy and exact choices before
    /// retaining the immutable graph. Services may cycle; startup readiness is
    /// a separate contract. No lookup by SONAME, path or implicit provider occurs.
    pub fn check(
        inputs: &[PackageInput<'a>],
        content: &[ContentBinding],
        services: &[ServiceBinding],
        epoch: u64,
        keys: &[TrustedProvenanceKey],
    ) -> Result<Self, Error> {
        if inputs.is_empty()
            || inputs.len() > MAX_PACKAGES
            || content.len() > MAX_BINDINGS_PER_KIND
            || services.len() > MAX_BINDINGS_PER_KIND
        {
            return Err(Error::Capacity);
        }
        if content
            .windows(2)
            .any(|w| (w[0].consumer, w[0].slot) >= (w[1].consumer, w[1].slot))
            || services
                .windows(2)
                .any(|w| (w[0].consumer, w[0].interface_id) >= (w[1].consumer, w[1].interface_id))
        {
            return Err(Error::Order);
        }
        let mut packages = Vec::new();
        let mut objects = Vec::new();
        for input in inputs {
            let m = PackageManifest::parse(input.manifest).map_err(|_| Error::Manifest)?;
            super::native_profile::check_package(&m, input.objects).map_err(Error::Profile)?;
            super::native_elf::verify_package_provenance_set(
                &m,
                input.objects,
                input.provenance,
                epoch,
                keys,
            )
            .map_err(Error::Provenance)?;
            packages.push(m);
            objects.push(input.objects);
        }
        // All objects and references are already checked against the same immutable
        // slices. One EntryContract ID must describe one structure across this graph,
        // including entries not selected by the current action. This does not intern nodes.
        let mut contracts = alloc::collections::BTreeMap::new();
        for manifest in &packages {
            for index in 0..manifest.counts()[2] {
                let entry = manifest.entry(index).ok_or(Error::EntryContract)?;
                let object = manifest
                    .object(entry.contract_object as usize)
                    .ok_or(Error::EntryContract)?;
                let content = (object.byte_length, object.hash);
                if contracts
                    .insert(entry.contract, content)
                    .is_some_and(|prior| prior != content)
                {
                    return Err(Error::EntryContract);
                }
            }
        }
        let mut ci = 0;
        let mut si = 0;
        for (node, m) in packages.iter().enumerate() {
            for ri in 0..m.content().len() {
                let requirement = m.content().get(ri).unwrap();
                let binding = content.get(ci).ok_or(Error::Coverage)?;
                if binding.consumer as usize != node || binding.slot != requirement.slot {
                    return Err(Error::Coverage);
                }
                ci += 1;
                let Some(choice) = binding.provider else {
                    if requirement.kind != RecordKind::Resource || !requirement.optional {
                        return Err(Error::Provider);
                    }
                    continue;
                };
                let provider = packages.get(choice.node as usize).ok_or(Error::Reference)?;
                let export = provider
                    .export(choice.export as usize)
                    .ok_or(Error::Reference)?;
                if provider.package_id() != requirement.provider_package_id
                    || !requirement.version.contains(provider.version())
                    || (requirement.optional_revision_pin != [0; 32]
                        && requirement.optional_revision_pin != provider.revision_digest())
                    || export.kind != requirement.kind
                    || export.abi_contract != requirement.abi_contract
                {
                    return Err(Error::Provider);
                }
                match (requirement.kind, choice.executable) {
                    (RecordKind::Resource, None) => {}
                    (RecordKind::RuntimeCode, Some(executable)) => {
                        let target = provider
                            .executable(executable as usize)
                            .ok_or(Error::Variant)?;
                        if target.roles & ROLE_RUNTIME == 0
                            || export.objects[target.object as usize / 64]
                                & (1 << (target.object as usize % 64))
                                == 0
                        {
                            return Err(Error::Variant);
                        }
                        let raw = inputs[choice.node as usize].objects[target.object as usize];
                        let provider_symbols = super::native_dynamic::DynamicSymbols::parse(raw)
                            .map_err(|_| Error::Symbols)?;
                        for ei in 0..m.counts()[1] {
                            let exec = m.executable(ei).unwrap();
                            if exec.content_requirements & (1 << ri) == 0 {
                                continue;
                            }
                            let raw = inputs[node].objects[exec.object as usize];
                            let declarations = super::native_elf::NativeElfDeclarations::parse(raw)
                                .map_err(|_| Error::Symbols)?;
                            let ordinal = (0..declarations.imports().len())
                                .filter_map(|i| declarations.imports().get(i))
                                .find(|(_, r)| r.slot == requirement.slot)
                                .ok_or(Error::Symbols)?
                                .0;
                            declarations
                                .check_dynamic_symbols()
                                .map_err(|_| Error::Symbols)?
                                .check_provider_symbols(ordinal, &provider_symbols)
                                .map_err(|_| Error::Symbols)?;
                        }
                    }
                    _ => return Err(Error::Variant),
                }
            }
            for ri in 0..m.services().len() {
                let requirement = m.services().get(ri).unwrap();
                let binding = services.get(si).ok_or(Error::Coverage)?;
                if binding.consumer as usize != node
                    || binding.interface_id != requirement.interface_id
                {
                    return Err(Error::Coverage);
                }
                si += 1;
                let provider = packages
                    .get(binding.provider as usize)
                    .ok_or(Error::Reference)?;
                let interface = provider
                    .interface(binding.provided_interface as usize)
                    .ok_or(Error::Reference)?;
                if interface.interface_id != requirement.interface_id
                    || interface.revision != requirement.interface_revision
                    || interface.contract_digest != requirement.contract_digest
                {
                    return Err(Error::Provider);
                }
                let entry = provider
                    .entry(interface.entry as usize)
                    .ok_or(Error::Variant)?;
                let exec = provider
                    .executable(binding.executable as usize)
                    .ok_or(Error::Variant)?;
                if entry.variants & (1u64 << binding.executable) == 0
                    || exec.roles & ROLE_ENTRY == 0
                {
                    return Err(Error::Variant);
                }
            }
        }
        if ci != content.len() || si != services.len() {
            return Err(Error::Coverage);
        }
        Ok(Self {
            packages,
            objects,
            content: content.to_vec(),
            services: services.to_vec(),
        })
    }

    /// Read the explicitly referenced description from the self-checked original bytes.
    pub fn entry_contract(
        &self,
        node: u16,
        entry: u16,
    ) -> Result<shared::entry_contract::EntryContract<'a>, Error> {
        let manifest = self.packages.get(node as usize).ok_or(Error::Reference)?;
        let record = manifest.entry(entry as usize).ok_or(Error::Reference)?;
        let raw = self.objects[node as usize]
            .get(record.contract_object as usize)
            .copied()
            .ok_or(Error::EntryContract)?;
        shared::entry_contract::EntryContract::parse(raw).map_err(|_| Error::EntryContract)
    }

    pub(crate) fn provided_contract(
        &self,
        node: u16,
        interface: u16,
    ) -> Result<shared::interface_contract::InterfaceContract<'a>, Error> {
        let manifest = self.packages.get(node as usize).ok_or(Error::Reference)?;
        let provided = manifest
            .interface(interface as usize)
            .ok_or(Error::Reference)?;
        let raw = self.objects[node as usize]
            .get(provided.contract_object as usize)
            .copied()
            .ok_or(Error::Provider)?;
        shared::interface_contract::InterfaceContract::parse(raw).map_err(|_| Error::Provider)
    }

    pub(crate) fn provided_entry_contract(
        &self,
        node: u16,
        interface: u16,
    ) -> Result<shared::entry_contract::EntryContract<'a>, Error> {
        let entry =
            u16::try_from(self.provided_entry(node, interface)?).map_err(|_| Error::Reference)?;
        self.entry_contract(node, entry)
    }

    pub(crate) fn provided_entry(&self, node: u16, interface: u16) -> Result<u32, Error> {
        self.packages
            .get(node as usize)
            .and_then(|manifest| manifest.interface(interface as usize))
            .map(|provided| provided.entry)
            .ok_or(Error::Reference)
    }

    pub(crate) fn package_revision(&self, node: u16) -> Result<[u8; 32], Error> {
        self.packages
            .get(node as usize)
            .map(|manifest| manifest.revision_digest())
            .ok_or(Error::Reference)
    }

    /// Immutable executable bytes from this same admitted graph, never a
    /// caller-supplied replacement for a selected code member.
    pub(crate) fn executable_bytes(&self, node: u16, executable: u16) -> Result<&'a [u8], Error> {
        let manifest = self
            .packages
            .get(usize::from(node))
            .ok_or(Error::Reference)?;
        let executable = manifest
            .executable(usize::from(executable))
            .ok_or(Error::Variant)?;
        self.objects[usize::from(node)]
            .get(executable.object as usize)
            .copied()
            .ok_or(Error::Reference)
    }

    /// Build the selected Native executable closure for one entry. This only
    /// follows checked RuntimeCode choices; Resource and service providers do
    /// not become code members.
    pub fn native_code_closure(
        &self,
        root: u16,
        entry: u16,
        executable: u16,
    ) -> Result<NativeCodeClosure, Error> {
        let manifest = self.packages.get(root as usize).ok_or(Error::Reference)?;
        let entry_record = manifest.entry(entry as usize).ok_or(Error::Reference)?;
        if executable as usize >= shared::package_manifest::MAX_COUNTS[1]
            || entry_record.variants & (1u64 << executable) == 0
        {
            return Err(Error::Variant);
        }
        let root_exec = manifest
            .executable(executable as usize)
            .ok_or(Error::Variant)?;
        if root_exec.format != Format::NativeElf || root_exec.roles & ROLE_ENTRY == 0 {
            return Err(Error::Variant);
        }

        let mut members = Vec::new();
        let mut edges = Vec::new();
        let mut services = Vec::new();
        let mut seen = vec![u16::MAX; MAX_CODE_MEMBERS];
        add_code_member(self, root, executable, false, &mut members, &mut seen)?;
        let mut cursor = 0usize;
        while cursor < members.len() {
            let member = members[cursor];
            let current = self.packages[member.node as usize]
                .executable(member.executable as usize)
                .ok_or(Error::Variant)?;
            let manifest = &self.packages[member.node as usize];

            let content_start = self.content.partition_point(|b| b.consumer < member.node);
            let service_start = self.services.partition_point(|b| b.consumer < member.node);
            for requirement_index in 0..manifest.content().len() {
                if current.content_requirements & (1u64 << requirement_index) == 0 {
                    continue;
                }
                let requirement = manifest.content().get(requirement_index).unwrap();
                if requirement.kind != RecordKind::RuntimeCode {
                    continue;
                }
                let binding = self
                    .content
                    .get(content_start + requirement_index)
                    .ok_or(Error::Coverage)?;
                let choice = binding.provider.ok_or(Error::Provider)?;
                let provider_exec = choice.executable.ok_or(Error::Variant)?;
                let provider_index = add_code_member(
                    self,
                    choice.node,
                    provider_exec,
                    true,
                    &mut members,
                    &mut seen,
                )?;
                // The checked input has exactly one binding for each selected slot.
                edges.push(NativeCodeEdge {
                    consumer: cursor as u16,
                    slot: binding.slot,
                    provider: provider_index as u16,
                    export: choice.export,
                });
            }

            for requirement_index in 0..manifest.services().len() {
                if current.service_requirements & (1u64 << requirement_index) == 0 {
                    continue;
                }
                let binding = self
                    .services
                    .get(service_start + requirement_index)
                    .copied()
                    .ok_or(Error::Coverage)?;
                services.push(NativeServiceUse {
                    member: cursor as u16,
                    binding,
                });
            }
            cursor += 1;
        }
        Ok(NativeCodeClosure {
            root_entry: entry,
            members,
            edges,
            services,
        })
    }

    /// Rebuild the code closure from the checked package graph and compare an
    /// untrusted projection blob with that result. The outer dependency forest
    /// supplies `root`; the blob cannot authenticate members, objects, hashes or
    /// edges, and service uses remain sourced from the graph. This is neither a
    /// full Assembly decoder nor an authorization check.
    pub fn check_native_code_projection(
        &self,
        root: u16,
        bytes: &[u8],
    ) -> Result<NativeCodeClosure, Error> {
        if bytes.len() < 76 || bytes.len() > MAX_CODE_PROJECTION_BYTES {
            return Err(Error::CodeProjection);
        }
        let entry = u16::from_le_bytes(bytes[0..2].try_into().unwrap());
        let executable = u16::from_le_bytes(bytes[6..8].try_into().unwrap());
        let closure = self.native_code_closure(root, entry, executable)?;
        if closure.code_projection() != bytes {
            return Err(Error::CodeProjection);
        }
        Ok(closure)
    }

    /// Derive /app and /deps directly from checked self and ContentBindings.
    /// Every declared member of the selected export is readable as its original
    /// object kind, including unselected RuntimeCode variants. Read never grants
    /// execution; the chosen executable remains in the separate checked binding.
    /// No service, transitive dependency, absent optional export or followed
    /// symlink is added. Other native roots require their own explicit inputs.
    pub fn content_mounts(&self, root: u16) -> Result<Vec<ContentMount<'a>>, Error> {
        let consumer = self.packages.get(root as usize).ok_or(Error::Reference)?;
        let mut mounts = vec![content_mount(root, consumer, "/app".into(), None)];
        for (ordinal, binding) in self
            .content
            .iter()
            .filter(|b| b.consumer == root)
            .enumerate()
        {
            let Some(choice) = binding.provider else {
                continue;
            };
            let provider = &self.packages[choice.node as usize];
            let export = provider.export(choice.export as usize).unwrap();
            let alias = consumer.alias(ordinal).unwrap();
            // Native boot roots are relocation-free; formatter vtables require relocation.
            let mut path = String::from("/deps/");
            path.push_str(alias.name);
            mounts.push(content_mount(
                choice.node,
                provider,
                path,
                Some(export.objects),
            ));
        }
        // Requirements are ordered by slot; namespace entries by path bytes.
        mounts.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(mounts)
    }

    /// Rooted BFS, with Content slot order before Service InterfaceId numeric
    /// order. Original node ordinals never enter the projection. Back-references
    /// retain cycles and sharing topology without recursively hashing providers.
    /// The checked 64-node / 64-edges-per-kind-per-node bounds limit this output
    /// to 2 + 64 * (36 + 64 * 12 + 64 * 24) = 149,762 bytes.
    pub fn dependency_projection(&self, root: u16) -> Result<Vec<u8>, Error> {
        let (nodes, ordinals) = self.dependency_nodes(&[root])?;
        let mut out = Vec::new();
        self.encode_dependency_body(&nodes, &ordinals, &mut out);
        Ok(out)
    }

    /// Seed all roots in caller-supplied semantic order before visiting edges.
    /// Repeated roots remain repeated references; unreachable inputs are omitted.
    /// LE root count/references precede the existing dependency body (<=149,892
    /// bytes total). The caller must derive anchor order from its declarations.
    pub fn dependency_forest(&self, roots: &[u16]) -> Result<DependencyForest, Error> {
        if roots.len() > MAX_PACKAGES {
            return Err(Error::Capacity);
        }
        let (nodes, ordinals) = self.dependency_nodes(roots)?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(roots.len() as u16).to_le_bytes());
        for &root in roots {
            bytes.extend_from_slice(&ordinals[root as usize].to_le_bytes());
        }
        self.encode_dependency_body(&nodes, &ordinals, &mut bytes);
        Ok(DependencyForest { nodes, bytes })
    }

    fn dependency_nodes(&self, roots: &[u16]) -> Result<(Vec<u16>, [u16; MAX_PACKAGES]), Error> {
        let mut ordinals = [u16::MAX; MAX_PACKAGES];
        let mut nodes = Vec::new();
        for &root in roots {
            if root as usize >= self.packages.len() {
                return Err(Error::Reference);
            }
            if ordinals[root as usize] == u16::MAX {
                ordinals[root as usize] = nodes.len() as u16;
                nodes.push(root);
            }
        }
        let mut current = 0;
        while current < nodes.len() {
            let node = nodes[current];
            let neighbors = self
                .content
                .iter()
                .filter(|b| b.consumer == node)
                .filter_map(|b| b.provider.map(|p| p.node))
                .chain(
                    self.services
                        .iter()
                        .filter(|b| b.consumer == node)
                        .map(|b| b.provider),
                );
            for neighbor in neighbors {
                if ordinals[neighbor as usize] == u16::MAX {
                    ordinals[neighbor as usize] = nodes.len() as u16;
                    nodes.push(neighbor);
                }
            }
            current += 1;
        }
        Ok((nodes, ordinals))
    }

    fn encode_dependency_body(
        &self,
        nodes: &[u16],
        ordinals: &[u16; MAX_PACKAGES],
        out: &mut Vec<u8>,
    ) {
        out.extend_from_slice(&(nodes.len() as u16).to_le_bytes());
        for &node in nodes {
            let m = &self.packages[node as usize];
            out.extend_from_slice(&m.revision_digest());
            out.extend_from_slice(&(m.content().len() as u16).to_le_bytes());
            out.extend_from_slice(&(m.services().len() as u16).to_le_bytes());
            for b in self.content.iter().filter(|b| b.consumer == node) {
                out.extend_from_slice(&b.slot.to_le_bytes());
                match b.provider {
                    None => out.extend_from_slice(&[0; 8]),
                    Some(p) => {
                        out.extend_from_slice(&[1, 0]);
                        out.extend_from_slice(&ordinals[p.node as usize].to_le_bytes());
                        out.extend_from_slice(&p.export.to_le_bytes());
                        out.extend_from_slice(&p.executable.unwrap_or(u16::MAX).to_le_bytes());
                    }
                }
            }
            for b in self.services.iter().filter(|b| b.consumer == node) {
                for word in b.interface_id {
                    out.extend_from_slice(&word.to_le_bytes());
                }
                out.extend_from_slice(&ordinals[b.provider as usize].to_le_bytes());
                out.extend_from_slice(&b.provided_interface.to_le_bytes());
                out.extend_from_slice(&b.executable.to_le_bytes());
                out.extend_from_slice(&[0; 2]);
            }
        }
    }

    /// Dependency-only fingerprint, NOT PackageInstanceId, AssemblyRevision,
    /// Action identity, NativeLoadPlan or a binding-sensitive cache key.
    pub fn dependency_digest(&self, root: u16) -> Result<[u8; 32], Error> {
        let bytes = self.dependency_projection(root)?;
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Dependency Projection v1\0");
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
        Ok(*hash.finalize().as_bytes())
    }
}

fn add_code_member(
    bindings: &DependencyBindings<'_>,
    node: u16,
    executable: u16,
    require_runtime: bool,
    members: &mut Vec<NativeCodeMember>,
    seen: &mut [u16],
) -> Result<usize, Error> {
    let manifest = bindings
        .packages
        .get(node as usize)
        .ok_or(Error::Reference)?;
    let exec = manifest
        .executable(executable as usize)
        .ok_or(Error::Variant)?;
    if exec.format != Format::NativeElf || (require_runtime && exec.roles & ROLE_RUNTIME == 0) {
        return Err(Error::Variant);
    }
    let key = node as usize * shared::package_manifest::MAX_COUNTS[1] + executable as usize;
    if seen[key] != u16::MAX {
        return Ok(seen[key] as usize);
    }
    let object = manifest
        .object(exec.object as usize)
        .ok_or(Error::Reference)?;
    if object.kind != shared::package_manifest::ObjectKind::NativeElf {
        return Err(Error::Variant);
    }
    if members.len() >= MAX_CODE_MEMBERS {
        return Err(Error::Capacity);
    }
    let index = members.len();
    seen[key] = index as u16;
    members.push(NativeCodeMember {
        node,
        executable,
        package_revision: manifest.revision_digest(),
        object: exec.object as u16,
        object_hash: object.hash,
    });
    Ok(index)
}

fn content_mount<'a>(
    node: u16,
    manifest: &PackageManifest<'a>,
    path: String,
    mask: Option<[u64; 4]>,
) -> ContentMount<'a> {
    let objects = (0..manifest.counts()[0])
        .filter(|&i| mask.is_none_or(|m| m[i / 64] & (1u64 << (i % 64)) != 0))
        .map(|i| (i as u16, manifest.object(i).unwrap()))
        .collect();
    ContentMount {
        path,
        node,
        package_revision: manifest.revision_digest(),
        objects,
    }
}
