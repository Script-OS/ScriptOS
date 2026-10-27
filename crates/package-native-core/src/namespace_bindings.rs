//! Complete static native namespace choices. This checker publishes no runtime
//! handle and authenticates neither a grant nor a VFS provider's exported view.
use crate::dependency_bindings::{ContentMount, DependencyBindings};
use crate::external_views::{self, ExternalViews, MountTarget};
pub use crate::namespace_projection::{NamespaceProjection, MAX_PROJECTION_BYTES};
use crate::state_bindings::{self, Access, BranchRef, StateBinding, StateBindings};
use alloc::{string::String, vec::Vec};
use shared::assembly_data_grant::{Owner, PrincipalRef};

pub const ROOTS: [&str; 7] = ["/app", "/bin", "/data", "/deps", "/mnt", "/safe", "/tmp"];
pub const MAX_BINDINGS: usize = 256;
pub const MAX_ALIASES: usize = 64;
pub const MAX_ACTION_NAMES: usize = 64;

#[derive(Clone, Copy, Debug)]
pub enum ActionVisibility<'a> {
    AllAuthorized,
    /// Sorted declaration keys; an empty list exposes no actions.
    Named(&'a [&'a str]),
}
#[derive(Clone, Copy, Debug)]
pub struct ActionView<'a> {
    /// Stable assembler deployment in this namespace's workspace, not a head.
    pub assembler_deployment: &'a str,
    pub visibility: ActionVisibility<'a>,
}
#[derive(Clone, Copy, Debug)]
pub struct TmpPolicy {
    pub max_bytes: u64,
    pub max_entries: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct OwnerAlias<'a> {
    pub owner: Owner,
    pub alias: &'a str,
}
#[derive(Clone, Copy, Debug)]
pub struct DataBinding<'a> {
    pub owner: Owner,
    /// Relative to the typed owner's displayed root; empty mounts that root.
    pub path: &'a str,
    pub target: MountTarget<'a>,
}
#[derive(Clone, Copy, Debug)]
pub struct MountBinding<'a> {
    pub name: &'a str,
    pub target: MountTarget<'a>,
}
#[derive(Clone, Copy, Debug)]
pub struct NamespaceInput<'a> {
    pub node: u16,
    pub workspace: u64,
    pub user: Option<u64>,
    pub deployment: &'a str,
    pub actions: ActionView<'a>,
    pub tmp: TmpPolicy,
    /// Sorted by complete typed owner, not by the mutable display name.
    pub aliases: &'a [OwnerAlias<'a>],
    /// Sorted by (typed owner, relative path bytes).
    pub data: &'a [DataBinding<'a>],
    /// Sorted by binding name bytes.
    pub mounts: &'a [MountBinding<'a>],
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Projection,
    Capacity,
    Domain,
    Name,
    Order,
    Alias,
    Overlap,
    Tmp,
    Grant,
    UnsupportedProfile,
    Dependency(crate::dependency_bindings::Error),
    State(crate::state_bindings::Error),
    External(external_views::Error),
}

pub struct NamespaceBindings<'a> {
    input: NamespaceInput<'a>,
    content: Vec<ContentMount<'a>>,
    state: Vec<(StateBinding, Option<u16>)>,
    data_targets: Vec<Vec<u8>>,
    mount_targets: Vec<Vec<u8>>,
}
impl<'a> NamespaceBindings<'a> {
    pub fn check(
        dependencies: &DependencyBindings<'a>,
        states: &StateBindings,
        external: &ExternalViews<'_>,
        input: NamespaceInput<'a>,
    ) -> Result<Self, Error> {
        if input.workspace == 0 || input.user == Some(0) {
            return Err(Error::Domain);
        }
        if !external_views::valid_key(input.deployment)
            || !external_views::valid_key(input.actions.assembler_deployment)
        {
            return Err(Error::Name);
        }
        if input.data.len() + input.mounts.len() > MAX_BINDINGS || input.aliases.len() > MAX_ALIASES
        {
            return Err(Error::Capacity);
        }
        if (input.tmp.max_bytes == 0) != (input.tmp.max_entries == 0) {
            return Err(Error::Tmp);
        }
        if let ActionVisibility::Named(names) = input.actions.visibility {
            if names.len() > MAX_ACTION_NAMES {
                return Err(Error::Capacity);
            }
            if names.iter().any(|name| !external_views::valid_key(name)) {
                return Err(Error::Name);
            }
            if names.windows(2).any(|w| w[0] >= w[1]) {
                return Err(Error::Order);
            }
        }
        let content = dependencies
            .content_mounts(input.node)
            .map_err(Error::Dependency)?;
        // content_mounts always emits /app from this exact checked self first.
        states
            .check_binding_source(
                input.node,
                content[0].package_revision,
                input.workspace,
                input.user,
            )
            .map_err(Error::State)?;
        let state = states.selection_for(input.node).map_err(Error::State)?;
        for (i, alias) in input.aliases.iter().enumerate() {
            if !matches!(alias.owner, Owner::User { .. })
                || !external_views::valid_owner(alias.owner)
                || !external_views::valid_key(alias.alias)
                || alias.alias.starts_with('@')
                || !input.data.iter().any(|b| b.owner == alias.owner)
            {
                return Err(Error::Alias);
            }
            if i > 0 && owner_key(input.aliases[i - 1].owner) >= owner_key(alias.owner) {
                return Err(Error::Order);
            }
            if input.aliases[..i].iter().any(|a| a.alias == alias.alias) {
                return Err(Error::Alias);
            }
        }
        let mut data_targets = Vec::new();
        for (i, binding) in input.data.iter().enumerate() {
            if !relative_path(binding.path) {
                return Err(Error::Name);
            }
            if i > 0
                && (owner_key(input.data[i - 1].owner), input.data[i - 1].path)
                    >= (owner_key(binding.owner), binding.path)
            {
                return Err(Error::Order);
            }
            let alias = match binding.owner {
                Owner::Workspace { workspace } if workspace == input.workspace => "@workspace",
                Owner::User { .. } => {
                    input
                        .aliases
                        .iter()
                        .find(|a| a.owner == binding.owner)
                        .ok_or(Error::Alias)?
                        .alias
                }
                _ => return Err(Error::Alias),
            };
            // Keep the same displayed path without a formatter vtable in Native boot roots.
            let mut rendered = String::from("/data/");
            rendered.push_str(alias);
            if !binding.path.is_empty() {
                rendered.push('/');
            }
            rendered.push_str(binding.path);
            if rendered.len() > 1024 || rendered.split('/').skip(1).count() > 32 {
                return Err(Error::Name);
            }
            if grant(&binding.target).owner != binding.owner {
                return Err(Error::Grant);
            }
            if input.data[..i]
                .iter()
                .any(|a| a.owner == binding.owner && overlaps(a.path, binding.path))
            {
                return Err(Error::Overlap);
            }
            check_recipient(&input, &binding.target)?;
            data_targets.push(
                external
                    .target_projection(&binding.target)
                    .map_err(Error::External)?,
            );
        }
        let mut mount_targets = Vec::new();
        for (i, binding) in input.mounts.iter().enumerate() {
            if !external_views::valid_key(binding.name) {
                return Err(Error::Name);
            }
            if i > 0 && input.mounts[i - 1].name >= binding.name {
                return Err(Error::Order);
            }
            check_recipient(&input, &binding.target)?;
            mount_targets.push(
                external
                    .target_projection(&binding.target)
                    .map_err(Error::External)?,
            );
        }
        Ok(Self {
            input,
            content,
            state,
            data_targets,
            mount_targets,
        })
    }

    /// Complete static choice bytes. The enclosing Assembly owns persistence and
    /// versioned identity; these bytes alone grant no namespace or load authority.
    pub fn namespace_projection(&self) -> Vec<u8> {
        self.encode(true)
    }

    /// Already checked branch choices, for cross-instance writer exclusivity.
    pub(crate) fn state_writers(&self) -> impl Iterator<Item = BranchRef> + '_ {
        self.state
            .iter()
            .filter(|(binding, _)| binding.access == Access::ReadWrite)
            .map(|(binding, _)| binding.target)
    }

    /// Selected ActionView source key; the outer workspace binding must match.
    /// This name is not proof of the source's current authority.
    pub fn assembler_deployment(&self) -> &'a str {
        self.input.actions.assembler_deployment
    }

    /// Only explicitly marked owner display aliases are removed. All other names,
    /// owners, grants, roots, content/state choices and policy remain committed.
    pub fn related_projection(&self) -> Vec<u8> {
        self.encode(false)
    }

    /// Checked immutable content roots from this exact dependency graph.
    /// The node values are local locators and are not part of persistent identity.
    pub fn content_mounts(&self) -> &[ContentMount<'a>] {
        &self.content
    }

    /// Admit the currently implemented read-only content namespace profile.
    /// This check is intended to run before launch effects: any visible symlink
    /// or mutable/unsupported namespace source rejects the whole target.
    pub fn readonly_content_profile(&self) -> Result<&[ContentMount<'a>], Error> {
        if !self.state.is_empty()
            || !self.input.data.is_empty()
            || !self.input.mounts.is_empty()
            || self.input.tmp.max_bytes != 0
            || self.input.tmp.max_entries != 0
            || self.content.iter().any(|mount| {
                mount
                    .objects
                    .iter()
                    .any(|(_, object)| object.kind == shared::package_manifest::ObjectKind::Symlink)
            })
        {
            return Err(Error::UnsupportedProfile);
        }
        Ok(&self.content)
    }

    /// Join an ordinary launch to its explicit deployment and the same graph's
    /// complete content choices. Equal self bytes alone do not fix /deps.
    pub(crate) fn check_initial_source(
        &self,
        dependencies: &DependencyBindings<'_>,
        node: u16,
        workspace: u64,
        user: Option<u64>,
        deployment: &str,
    ) -> Result<(), Error> {
        if self.input.node != node
            || self.input.workspace != workspace
            || self.input.user != user
            || self.input.deployment != deployment
        {
            return Err(Error::Domain);
        }
        if self.content
            != dependencies
                .content_mounts(node)
                .map_err(Error::Dependency)?
        {
            return Err(Error::Domain);
        }
        Ok(())
    }

    fn encode(&self, display: bool) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&1u16.to_le_bytes());
        out.push(u8::from(display));
        out.extend_from_slice(&self.input.workspace.to_le_bytes());
        out.push(u8::from(self.input.user.is_some()));
        out.extend_from_slice(&self.input.user.unwrap_or(0).to_le_bytes());
        text(&mut out, self.input.actions.assembler_deployment);
        match self.input.actions.visibility {
            ActionVisibility::AllAuthorized => out.push(1),
            ActionVisibility::Named(names) => {
                out.push(2);
                out.extend_from_slice(&(names.len() as u16).to_le_bytes());
                for name in names {
                    text(&mut out, name);
                }
            }
        }
        out.extend_from_slice(&self.input.tmp.max_bytes.to_le_bytes());
        out.extend_from_slice(&self.input.tmp.max_entries.to_le_bytes());
        out.extend_from_slice(
            &(if display {
                self.input.aliases.len() as u16
            } else {
                0
            })
            .to_le_bytes(),
        );
        if display {
            for alias in self.input.aliases {
                external_views::encode_owner(alias.owner, &mut out);
                text(&mut out, alias.alias);
            }
        }
        out.extend_from_slice(&(self.content.len() as u16).to_le_bytes());
        for mount in &self.content {
            text(&mut out, &mount.path);
            out.extend_from_slice(&mount.package_revision);
            out.extend_from_slice(&(mount.objects.len() as u16).to_le_bytes());
            for (index, object) in &mount.objects {
                out.extend_from_slice(&index.to_le_bytes());
                out.push(object.kind as u8);
                text(&mut out, object.path);
                out.extend_from_slice(&object.byte_length.to_le_bytes());
                out.extend_from_slice(&object.hash);
            }
        }
        let state = state_bindings::encode_selection(&self.state);
        out.extend_from_slice(&(state.len() as u32).to_le_bytes());
        out.extend_from_slice(&state);
        out.extend_from_slice(&(self.input.data.len() as u16).to_le_bytes());
        for (binding, target) in self.input.data.iter().zip(&self.data_targets) {
            external_views::encode_owner(binding.owner, &mut out);
            text(&mut out, binding.path);
            out.extend_from_slice(target);
        }
        out.extend_from_slice(&(self.input.mounts.len() as u16).to_le_bytes());
        for (binding, target) in self.input.mounts.iter().zip(&self.mount_targets) {
            text(&mut out, binding.name);
            out.extend_from_slice(target);
        }
        out
    }
}
fn text(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
}
fn owner_key(owner: Owner) -> (u8, u64, u64) {
    match owner {
        Owner::User { workspace, user } => (1, workspace, user),
        Owner::Workspace { workspace } => (2, workspace, 0),
    }
}
fn relative_path(path: &str) -> bool {
    path.is_empty()
        || (path.len() <= 1024
            && path.split('/').count() <= 32
            && path.split('/').all(external_views::valid_key))
}
fn overlaps(a: &str, b: &str) -> bool {
    a.is_empty()
        || b.is_empty()
        || a == b
        || b.strip_prefix(a).is_some_and(|r| r.starts_with('/'))
        || a.strip_prefix(b).is_some_and(|r| r.starts_with('/'))
}
fn grant<'a, 'b>(
    target: &'b MountTarget<'a>,
) -> &'b shared::assembly_data_grant::DataGrantChoice<'a> {
    match target {
        MountTarget::Object { grant, .. } | MountTarget::View { grant, .. } => grant,
    }
}
fn check_recipient(input: &NamespaceInput<'_>, target: &MountTarget<'_>) -> Result<(), Error> {
    let grant = grant(target);
    if grant.target_workspace != input.workspace
        || grant.target_deployment != input.deployment
        || input.user.map(PrincipalRef::User) != Some(grant.subject)
    {
        return Err(Error::Grant);
    }
    Ok(())
}
