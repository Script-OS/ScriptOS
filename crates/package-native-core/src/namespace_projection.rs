//! Import the existing full namespace selection into the original checker.
//! Raw content/state facts are compared with reconstructed facts, not trusted.
use crate::dependency_bindings::DependencyBindings;
use crate::external_views::{ExternalViews, MountTarget};
use crate::initial_capability_bindings::Deployment;
use crate::namespace_bindings::{
    ActionView, ActionVisibility, DataBinding, Error, MountBinding, NamespaceBindings,
    NamespaceInput, OwnerAlias, TmpPolicy, MAX_ACTION_NAMES, MAX_ALIASES, MAX_BINDINGS,
};
use crate::state_bindings::StateBindings;
use alloc::vec::Vec;
use shared::assembly_data_grant::{self as dg, Owner};

const MAX_CONTENT_MOUNTS: usize = 65;
const MAX_OBJECTS: usize = shared::package_manifest::MAX_COUNTS[0];
const MAX_STATE_BYTES: usize = 2 + 2 * 96;
/// Existing field ceilings: header, ActionView, tmp, aliases, content, state,
/// and at most 256 data/mnt bindings. No additional namespace capacity is added.
pub const MAX_PROJECTION_BYTES: usize = 20
    + 66
    + (3 + MAX_ACTION_NAMES * 66)
    + 12
    + (2 + MAX_ALIASES * 83)
    + 2
    + MAX_CONTENT_MOUNTS * (106 + MAX_OBJECTS * 301)
    + 4
    + MAX_STATE_BYTES
    + 4
    + MAX_BINDINGS * (17 + 2 + 1024 + 1 + dg::BYTES + 17 + 32);

/// Parsed full (display=1) choices, borrowing strings from the input bytes.
/// Parsing is not namespace validation, source authentication or admission.
pub struct NamespaceProjection<'a> {
    bytes: &'a [u8],
    workspace: u64,
    user: Option<u64>,
    assembler: &'a str,
    all_actions: bool,
    action_names: Vec<&'a str>,
    tmp: TmpPolicy,
    aliases: Vec<OwnerAlias<'a>>,
    state: &'a [u8],
    data: Vec<DataBinding<'a>>,
    mounts: Vec<MountBinding<'a>>,
}

impl<'a> NamespaceProjection<'a> {
    pub fn parse(bytes: &'a [u8], external: &ExternalViews<'_>) -> Result<Self, Error> {
        if bytes.len() > MAX_PROJECTION_BYTES {
            return Err(Error::Projection);
        }
        let mut r = Reader { remaining: bytes };
        if r.u16()? != 1 || r.u8()? != 1 {
            return Err(Error::Projection);
        }
        let workspace = r.u64()?;
        let presence = r.u8()?;
        let value = r.u64()?;
        let user = match (presence, value) {
            (0, 0) => None,
            (1, value) if value != 0 => Some(value),
            _ => return Err(Error::Projection),
        };
        let assembler = r.text(dg::MAX_KEY_BYTES)?;
        let mut action_names = Vec::new();
        let all_actions = match r.u8()? {
            1 => true,
            2 => {
                let count = r.count(MAX_ACTION_NAMES)?;
                for _ in 0..count {
                    action_names.push(r.text(dg::MAX_KEY_BYTES)?);
                }
                false
            }
            _ => return Err(Error::Projection),
        };
        let tmp = TmpPolicy {
            max_bytes: r.u64()?,
            max_entries: r.u32()?,
        };
        let mut aliases = Vec::new();
        let count = r.count(MAX_ALIASES)?;
        for _ in 0..count {
            aliases.push(OwnerAlias {
                owner: r.owner()?,
                alias: r.text(dg::MAX_KEY_BYTES)?,
            });
        }

        // Only frame this derived section. The original checker must reproduce
        // every mount, object index/kind/path/length/hash from actual packages.
        let count = r.count(MAX_CONTENT_MOUNTS)?;
        for _ in 0..count {
            r.text(70)?; // /deps/ plus the existing 64-byte alias ceiling.
            r.take(32)?;
            let objects = r.count(MAX_OBJECTS)?;
            for _ in 0..objects {
                r.take(3)?; // Object index and kind.
                r.text(256)?;
                r.take(40)?; // Byte length and raw object hash.
            }
        }
        let state_length = usize::try_from(r.u32()?).map_err(|_| Error::Projection)?;
        if !(2..=MAX_STATE_BYTES).contains(&state_length) {
            return Err(Error::Projection);
        }
        let state = r.take(state_length)?;
        let count = r.count(MAX_BINDINGS)?;
        let mut data = Vec::new();
        for _ in 0..count {
            data.push(DataBinding {
                owner: r.owner()?,
                path: r.text(1024)?,
                target: r.target(external)?,
            });
        }
        let count = r.count(MAX_BINDINGS - data.len())?;
        let mut mounts = Vec::new();
        for _ in 0..count {
            mounts.push(MountBinding {
                name: r.text(dg::MAX_KEY_BYTES)?,
                target: r.target(external)?,
            });
        }
        if !r.remaining.is_empty() {
            return Err(Error::Projection);
        }
        Ok(Self {
            bytes,
            workspace,
            user,
            assembler,
            all_actions,
            action_names,
            tmp,
            aliases,
            state,
            data,
            mounts,
        })
    }

    /// The caller reconstructs checked state from these selected bytes and
    /// actual package inputs before joining it to this namespace.
    pub fn state_projection(&self) -> &'a [u8] {
        self.state
    }

    /// Includes direct object grants as well as references to described external views.
    pub fn has_external_bindings(&self) -> bool {
        !self.data.is_empty() || !self.mounts.is_empty()
    }

    /// Rebuild an ordinary Native namespace in the outer declaration's domain.
    /// `node` and `deployment` come from that declaration, not the namespace blob.
    /// The returned namespace borrows this parsed input. Current grant, view,
    /// branch and assembler authority must still be checked at admission.
    pub fn check<'b>(
        &'b self,
        dependencies: &DependencyBindings<'b>,
        states: &StateBindings,
        external: &ExternalViews<'_>,
        node: u16,
        deployment: Deployment<'b>,
    ) -> Result<NamespaceBindings<'b>, Error> {
        if self.workspace != deployment.workspace || self.user != deployment.realm.user() {
            return Err(Error::Domain);
        }
        let namespace = NamespaceBindings::check(
            dependencies,
            states,
            external,
            NamespaceInput {
                node,
                workspace: deployment.workspace,
                user: deployment.realm.user(),
                deployment: deployment.key,
                actions: ActionView {
                    assembler_deployment: self.assembler,
                    visibility: if self.all_actions {
                        ActionVisibility::AllAuthorized
                    } else {
                        ActionVisibility::Named(&self.action_names)
                    },
                },
                tmp: self.tmp,
                aliases: &self.aliases,
                data: &self.data,
                mounts: &self.mounts,
            },
        )?;
        if namespace.namespace_projection() != self.bytes {
            return Err(Error::Projection);
        }
        Ok(namespace)
    }
}

struct Reader<'a> {
    remaining: &'a [u8],
}
impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        if length > self.remaining.len() {
            return Err(Error::Projection);
        }
        let (value, rest) = self.remaining.split_at(length);
        self.remaining = rest;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, maximum: usize) -> Result<usize, Error> {
        let count = usize::from(self.u16()?);
        if count > maximum {
            return Err(Error::Projection);
        }
        Ok(count)
    }
    fn text(&mut self, maximum: usize) -> Result<&'a str, Error> {
        let count = self.count(maximum)?;
        core::str::from_utf8(self.take(count)?).map_err(|_| Error::Projection)
    }
    fn owner(&mut self) -> Result<Owner, Error> {
        let tag = self.u8()?;
        let workspace = self.u64()?;
        let user = self.u64()?;
        match (tag, workspace, user) {
            (1, workspace, user) if workspace != 0 && user != 0 => {
                Ok(Owner::User { workspace, user })
            }
            (2, workspace, 0) if workspace != 0 => Ok(Owner::Workspace { workspace }),
            _ => Err(Error::Projection),
        }
    }
    fn target(&mut self, external: &ExternalViews<'_>) -> Result<MountTarget<'a>, Error> {
        let tag = self.u8()?;
        if !matches!(tag, 1 | 2) {
            return Err(Error::Projection);
        }
        let grant = dg::DataGrantChoice::parse(self.take(dg::BYTES)?).map_err(|_| Error::Grant)?;
        let charge = self.owner()?;
        if tag == 1 {
            Ok(MountTarget::Object { grant, charge })
        } else {
            let revision = self.take(32)?.try_into().unwrap();
            external
                .resolve_view(grant, charge, revision)
                .map_err(Error::External)
        }
    }
}
