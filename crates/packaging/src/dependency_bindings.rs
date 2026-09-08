//! Checked explicit ordinary dependency choices. No solver or runtime authority.
//!
//! The rooted dependency projection is only one input to future instance/assembly
//! identity. Realm, state, namespace, grants and resources are deliberately not
//! replaced with dummy digests here. Equal package bytes do not intern nodes.
use shared::build_provenance::TrustedProvenanceKey;
use shared::native_notes::ROLE_RUNTIME;
use shared::package_manifest::{Object, PackageManifest, ROLE_ENTRY};
use shared::package_requirements::RecordKind;

/// Host checker bound, not a system-wide Package Store or workspace limit.
pub const MAX_PACKAGES: usize = 64;
pub const MAX_BINDINGS_PER_KIND: usize = MAX_PACKAGES * 64;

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

/// Derived read-only content description, not a mounted namespace or capability.
/// Object paths remain relative to this mount; tuple indices refer to the exact
/// package manifest, never to host files, memory mappings or runtime handles.
#[derive(Debug, PartialEq, Eq)]
pub struct ContentMount<'a> {
    pub path: String,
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
}

pub struct DependencyBindings<'a> {
    packages: Vec<PackageManifest<'a>>,
    content: Vec<ContentBinding>,
    services: Vec<ServiceBinding>,
}

impl<'a> DependencyBindings<'a> {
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
        for input in inputs {
            let m = PackageManifest::parse(input.manifest).map_err(|_| Error::Manifest)?;
            super::native_profile::check_package(&m, input.objects).map_err(Error::Profile)?;
            super::native_elf::verify_package_provenance(
                &m,
                input.objects,
                input.provenance,
                epoch,
                keys,
            )
            .map_err(Error::Provenance)?;
            packages.push(m);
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
            content: content.to_vec(),
            services: services.to_vec(),
        })
    }

    /// Derive /app and /deps directly from checked self and ContentBindings.
    /// Every declared member of the selected export is readable as its original
    /// object kind, including unselected RuntimeCode variants. Read never grants
    /// execution; the chosen executable remains in the separate checked binding.
    /// No service, transitive dependency, absent optional export or followed
    /// symlink is added. Other native roots require their own explicit inputs.
    pub fn content_mounts(&self, root: u16) -> Result<Vec<ContentMount<'a>>, Error> {
        let consumer = self.packages.get(root as usize).ok_or(Error::Reference)?;
        let mut mounts = vec![content_mount(consumer, "/app".into(), None)];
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
            mounts.push(content_mount(
                provider,
                format!("/deps/{}", alias.name),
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
        if root as usize >= self.packages.len() {
            return Err(Error::Reference);
        }
        let mut ordinals = [u16::MAX; MAX_PACKAGES];
        let mut nodes = vec![root];
        ordinals[root as usize] = 0;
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
        let mut out = Vec::new();
        out.extend_from_slice(&(nodes.len() as u16).to_le_bytes());
        for node in nodes {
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
        Ok(out)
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

fn content_mount<'a>(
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
        package_revision: manifest.revision_digest(),
        objects,
    }
}
