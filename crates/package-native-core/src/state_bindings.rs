//! Checked ordinary StateBinding inputs. This is neither branch authentication
//! nor lease acquisition; no running process or persistent store is modified.
use alloc::vec::Vec;
use shared::package_manifest::{PackageManifest, StateScope, ROLE_ENTRY};
use shared::state_schema::StateSchema;

pub const MAX_PACKAGES: usize = super::dependency_bindings::MAX_PACKAGES;

pub struct PackageInput<'a> {
    pub manifest: &'a [u8],
    pub objects: &'a [&'a [u8]],
    /// Stable deployment-domain names supplied by the enclosing assembly input.
    /// Nonzero values are not evidence of authentication or admission.
    pub workspace: u64,
    /// Required only when the package declares User-scoped state.
    pub user: Option<u64>,
}

/// Durable branch name in its complete owner domain, not a capability, raw-store
/// ObjectId, head revision or handle. The branch owner must authenticate it at
/// activation; branch numbers must never be reused within this owner domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchRef {
    pub workspace: u64,
    pub user: Option<u64>,
    pub package_id: [u8; 32],
    pub branch: u64,
}
impl BranchRef {
    fn scope(self) -> StateScope {
        if self.user.is_some() {
            StateScope::User
        } else {
            StateScope::Workspace
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Access {
    ReadOnly = 1,
    ReadWrite = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateBinding {
    pub node: u16,
    pub target: BranchRef,
    pub schema_digest: [u8; 32],
    pub access: Access,
    /// Selects a variant of this scope's manifest-declared migration entry.
    /// None means no migration entry is selected; Some(0) is distinct from None.
    /// Presence is a selected policy, not a command to migrate on every launch.
    pub migration_executable: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Domain,
    Manifest,
    Contents,
    Order,
    Coverage,
    Owner,
    Schema,
    Migration,
    DuplicateWriter,
    Reference,
    Projection,
}

pub struct StateBindings {
    bindings: Vec<StateBinding>,
    migration_entries: Vec<Option<u16>>,
    sources: Vec<BindingSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BindingSource {
    revision: [u8; 32],
    workspace: u64,
    user: Option<u64>,
}

impl StateBindings {
    /// Recheck checked state choices carried in the canonical per-node
    /// projection. The projection is only a compact selection witness; all
    /// manifest, object, owner, schema, migration, and writer checks remain
    /// delegated to `check`.
    pub fn check_projections(
        inputs: &[PackageInput<'_>],
        projections: &[&[u8]],
    ) -> Result<Self, Error> {
        if projections.len() != inputs.len() || inputs.is_empty() || inputs.len() > MAX_PACKAGES {
            return Err(Error::Projection);
        }
        let mut bindings = Vec::new();
        for (node, bytes) in projections.iter().enumerate() {
            let count = read_u16(bytes, 0).ok_or(Error::Projection)? as usize;
            if count > 2 || bytes.len() != 2 + count * 96 {
                return Err(Error::Projection);
            }
            for index in 0..count {
                let at = 2 + index * 96;
                let scope = match bytes[at] {
                    x if x == StateScope::Workspace as u8 => StateScope::Workspace,
                    x if x == StateScope::User as u8 => StateScope::User,
                    _ => return Err(Error::Projection),
                };
                let access = match bytes[at + 1] {
                    x if x == Access::ReadOnly as u8 => Access::ReadOnly,
                    x if x == Access::ReadWrite as u8 => Access::ReadWrite,
                    _ => return Err(Error::Projection),
                };
                let migration = match bytes[at + 2] {
                    0 => None,
                    1 => Some(read_u16(bytes, at + 94).ok_or(Error::Projection)?),
                    _ => return Err(Error::Projection),
                };
                if bytes[at + 3] != 0 {
                    return Err(Error::Projection);
                }
                let workspace = read_u64(bytes, at + 4).ok_or(Error::Projection)?;
                let user = read_u64(bytes, at + 12).ok_or(Error::Projection)?;
                if scope == StateScope::Workspace && user != 0 {
                    return Err(Error::Projection);
                }
                let mut package_id = [0; 32];
                package_id.copy_from_slice(&bytes[at + 20..at + 52]);
                let branch = read_u64(bytes, at + 52).ok_or(Error::Projection)?;
                let mut schema_digest = [0; 32];
                schema_digest.copy_from_slice(&bytes[at + 60..at + 92]);
                let selected_entry = read_u16(bytes, at + 92).ok_or(Error::Projection)?;
                if migration.is_none() && selected_entry != 0 {
                    return Err(Error::Projection);
                }
                bindings.push(StateBinding {
                    node: node as u16,
                    target: BranchRef {
                        workspace,
                        user: (scope == StateScope::User).then_some(user),
                        package_id,
                        branch,
                    },
                    schema_digest,
                    access,
                    migration_executable: migration,
                });
            }
        }
        let checked = Self::check(inputs, &bindings)?;
        for (node, projection) in projections.iter().enumerate() {
            if checked
                .projection(node as u16)
                .map_err(|_| Error::Projection)?
                .as_slice()
                != *projection
            {
                return Err(Error::Projection);
            }
        }
        Ok(checked)
    }

    /// Validate the entire declaration set before retaining a checked copy.
    /// Full Native/profile/provenance and source-grant checks belong to the
    /// enclosing admission path; this component checks self objects and states.
    pub fn check(inputs: &[PackageInput<'_>], bindings: &[StateBinding]) -> Result<Self, Error> {
        if inputs.is_empty() || inputs.len() > MAX_PACKAGES || bindings.len() > MAX_PACKAGES * 2 {
            return Err(Error::Capacity);
        }
        if bindings.windows(2).any(|w| key(w[0]) >= key(w[1])) {
            return Err(Error::Order);
        }
        let mut cursor = 0;
        let mut migration_entries = Vec::new();
        let mut sources = Vec::with_capacity(inputs.len());
        for (node, input) in inputs.iter().enumerate() {
            if input.workspace == 0 || input.user == Some(0) {
                return Err(Error::Domain);
            }
            let m = PackageManifest::parse(input.manifest).map_err(|_| Error::Manifest)?;
            sources.push(BindingSource {
                revision: m.revision_digest(),
                workspace: input.workspace,
                user: input.user,
            });
            if input.objects.len() != m.counts()[0] {
                return Err(Error::Contents);
            }
            m.check_objects(|i| input.objects.get(i as usize).copied())
                .map_err(|_| Error::Contents)?;
            for si in 0..m.counts()[5] {
                let state = m.state(si).unwrap();
                if state.scope == StateScope::User && input.user.is_none() {
                    return Err(Error::Domain);
                }
                let binding = *bindings.get(cursor).ok_or(Error::Coverage)?;
                if binding.node as usize != node || binding.target.scope() != state.scope {
                    return Err(Error::Coverage);
                }
                let target = binding.target;
                if target.workspace != input.workspace
                    || target.package_id != m.package_id()
                    || target.branch == 0
                    || (state.scope == StateScope::User && target.user != input.user)
                {
                    return Err(Error::Owner);
                }
                let schema = StateSchema::parse(input.objects[state.schema_object as usize])
                    .map_err(|_| Error::Schema)?;
                if schema.digest() != binding.schema_digest {
                    return Err(Error::Schema);
                }
                let selected_entry = if let Some(executable) = binding.migration_executable {
                    let entry_index = state.migration_entry.ok_or(Error::Migration)?;
                    let entry = m.entry(entry_index as usize).ok_or(Error::Migration)?;
                    let exec = m.executable(executable as usize).ok_or(Error::Migration)?;
                    if exec.roles & ROLE_ENTRY == 0 || entry.variants & (1u64 << executable) == 0 {
                        return Err(Error::Migration);
                    }
                    Some(entry_index as u16)
                } else {
                    None
                };
                if binding.access == Access::ReadWrite
                    && bindings[..cursor]
                        .iter()
                        .any(|b| b.access == Access::ReadWrite && b.target == target)
                {
                    return Err(Error::DuplicateWriter);
                }
                migration_entries.push(selected_entry);
                cursor += 1;
            }
        }
        if cursor != bindings.len() {
            return Err(Error::Coverage);
        }
        Ok(Self {
            bindings: bindings.to_vec(),
            migration_entries,
            sources,
        })
    }

    /// Check that a caller is still referring to the exact checked package and
    /// owner-domain input at this node. This is a source association check, not
    /// authentication or branch/lease authority.
    pub fn check_binding_source(
        &self,
        node: u16,
        revision: [u8; 32],
        workspace: u64,
        user: Option<u64>,
    ) -> Result<(), Error> {
        let source = self.sources.get(node as usize).ok_or(Error::Reference)?;
        if source.revision != revision || source.workspace != workspace || source.user != user {
            return Err(Error::Reference);
        }
        Ok(())
    }

    /// Return the checked bindings associated with one package node.
    pub fn bindings_for(
        &self,
        node: u16,
    ) -> Result<impl Iterator<Item = &StateBinding> + '_, Error> {
        if node as usize >= self.sources.len() {
            return Err(Error::Reference);
        }
        Ok(self
            .bindings
            .iter()
            .filter(move |binding| binding.node == node))
    }

    /// Canonical state component for one node: u16 count, then 96 bytes per
    /// binding in User/Workspace scope order. Input node ordinal, mutable head
    /// and live leases are excluded. This is not a complete instance identity
    /// or an independently importable persistent Assembly format.
    pub fn projection(&self, node: u16) -> Result<Vec<u8>, Error> {
        Ok(encode_selection(&self.selection_for(node)?))
    }

    /// Retain the checked choices and derived migration entries for one source.
    /// Node ordinals remain local references and are excluded from encoding.
    pub(crate) fn selection_for(
        &self,
        node: u16,
    ) -> Result<Vec<(StateBinding, Option<u16>)>, Error> {
        if node as usize >= self.sources.len() {
            return Err(Error::Reference);
        }
        Ok(self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.node == node)
            .map(|(i, binding)| (*binding, self.migration_entries[i]))
            .collect())
    }
}

pub(crate) fn encode_selection(selection: &[(StateBinding, Option<u16>)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(selection.len() as u16).to_le_bytes());
    for (b, migration_entry) in selection {
        bytes.extend_from_slice(&[
            b.target.scope() as u8,
            b.access as u8,
            u8::from(b.migration_executable.is_some()),
            0,
        ]);
        bytes.extend_from_slice(&b.target.workspace.to_le_bytes());
        bytes.extend_from_slice(&b.target.user.unwrap_or(0).to_le_bytes());
        bytes.extend_from_slice(&b.target.package_id);
        bytes.extend_from_slice(&b.target.branch.to_le_bytes());
        bytes.extend_from_slice(&b.schema_digest);
        bytes.extend_from_slice(&migration_entry.unwrap_or(0).to_le_bytes());
        bytes.extend_from_slice(&b.migration_executable.unwrap_or(0).to_le_bytes());
    }
    bytes
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..at + 2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    bytes
        .get(at..at + 8)
        .map(|v| u64::from_le_bytes(v.try_into().unwrap()))
}

fn key(binding: StateBinding) -> (u16, u8) {
    (binding.node, binding.target.scope() as u8)
}
