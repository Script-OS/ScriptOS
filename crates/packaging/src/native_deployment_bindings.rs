//! Workspace policy and Action declarations joined to checked Native deployments.
//! Selections only: no workspace admission, address spaces or runtime authority.
use crate::native_capability_bindings::NativeCapabilityBindings;
use shared::resource_policy::ResourceLimits;
use std::collections::BTreeSet;

/// Bounded host composition window, not the workspace's runtime action capacity.
pub const MAX_ACTIONS: usize = 256;

/// A declaration name in the target deployment's (workspace, User) domain.
/// The target already fixes entry/executable and all checked deployment choices.
/// This is neither an ActionHandle nor authority to launch as the target User.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeAction<'a> {
    pub name: &'a str,
    /// Reference within this composition; not a persistent PackageInstanceId.
    pub instance: u16,
}

/// A workspace property, never a library realm or proof of trusted admission.
/// Activation must authenticate the selected isolation against HiveBase facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceIsolation {
    VirtualMachine,
    TrustedSandbox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspacePolicy<'a> {
    pub workspace: u64,
    pub isolation: WorkspaceIsolation,
    /// Stable assembler source key within this workspace, not source authority.
    /// The source need not be a Native deployment in this host check window.
    pub assembler_deployment: &'a str,
    pub limits: ResourceLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserLimits {
    pub workspace: u64,
    pub user: u64,
    pub limits: ResourceLimits,
}

/// Original input indices in two checked compositions, not persistent IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeInstanceMatch {
    pub previous: u16,
    pub current: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Reference,
    Coverage,
    Limits,
    Minimum,
    ActionName,
    ActionTarget,
    ActionOrder,
    Assembler,
}

pub struct NativeDeploymentBindings<'a, 'bindings> {
    capabilities: &'bindings NativeCapabilityBindings<'a>,
    workspaces: Vec<WorkspacePolicy<'a>>,
    users: Vec<UserLimits>,
    instances: Vec<ResourceLimits>,
    actions: Vec<NativeAction<'a>>,
}

impl<'a, 'bindings> NativeDeploymentBindings<'a, 'bindings> {
    /// Cover exactly the checked deployments. Parent rows are canonical by
    /// workspace or (workspace, user); instance rows follow the Native inputs.
    /// Child maxima may overlap: runtime must enforce the shared parent ceiling.
    /// One isolation choice covers the whole workspace. All RuntimeCode members
    /// execute in their host Process's identity/CAP/state/fault domain; no member
    /// may acquire another deployment's policy by sharing package bytes.
    /// Every namespace ActionView must select its workspace's assembler source.
    /// Matching source keys does not authenticate the current Head or publisher.
    /// Actions are ordered by (target workspace, target User, name bytes).
    /// Empty actions and several aliases for one target are both valid.
    pub fn check(
        capabilities: &'bindings NativeCapabilityBindings<'a>,
        workspaces: &[WorkspacePolicy<'a>],
        users: &[UserLimits],
        instances: &[ResourceLimits],
        actions: &[NativeAction<'a>],
    ) -> Result<Self, Error> {
        let native = capabilities.instances();
        if actions.len() > MAX_ACTIONS {
            return Err(Error::Capacity);
        }
        let mut previous_action = None;
        for action in actions {
            let target = native
                .get(usize::from(action.instance))
                .ok_or(Error::ActionTarget)?;
            if !crate::external_views::valid_key(action.name) {
                return Err(Error::ActionName);
            }
            let deployment = target.initial().deployment();
            let key = (deployment.workspace, deployment.user, action.name);
            if previous_action.is_some_and(|previous| previous >= key) {
                return Err(Error::ActionOrder);
            }
            previous_action = Some(key);
        }
        let expected_workspaces: BTreeSet<_> = native
            .iter()
            .map(|instance| instance.initial().deployment().workspace)
            .collect();
        let expected_users: BTreeSet<_> = native
            .iter()
            .map(|instance| {
                let deployment = instance.initial().deployment();
                (deployment.workspace, deployment.user)
            })
            .collect();
        if workspaces.len() != expected_workspaces.len()
            || users.len() != expected_users.len()
            || instances.len() != native.len()
        {
            return Err(Error::Coverage);
        }
        for (row, key) in workspaces.iter().zip(expected_workspaces) {
            if row.workspace != key {
                return Err(Error::Coverage);
            }
            if !crate::external_views::valid_key(row.assembler_deployment) {
                return Err(Error::Assembler);
            }
            if !row.limits.is_well_formed() {
                return Err(Error::Limits);
            }
        }
        for (row, key) in users.iter().zip(expected_users) {
            if (row.workspace, row.user) != key {
                return Err(Error::Coverage);
            }
            let parent = workspaces
                .binary_search_by_key(&row.workspace, |row| row.workspace)
                .map_err(|_| Error::Coverage)?;
            if !row.limits.fits_within(workspaces[parent].limits) {
                return Err(Error::Limits);
            }
        }
        for (instance, &limits) in native.iter().zip(instances) {
            let initial = instance.initial();
            let deployment = initial.deployment();
            let workspace = workspaces
                .binary_search_by_key(&deployment.workspace, |row| row.workspace)
                .map_err(|_| Error::Coverage)?;
            if instance.namespace_assembler() != workspaces[workspace].assembler_deployment {
                return Err(Error::Assembler);
            }
            let parent = users
                .binary_search_by_key(&(deployment.workspace, deployment.user), |row| {
                    (row.workspace, row.user)
                })
                .map_err(|_| Error::Coverage)?;
            if !limits.fits_within(users[parent].limits) {
                return Err(Error::Limits);
            }
            let initial_handles = initial
                .choices()
                .iter()
                .filter(|slot| slot.grant.is_some())
                .count();
            let provider = initial.choices().iter().any(|slot| {
                matches!(
                    slot.grant.map(|grant| grant.source),
                    Some(crate::initial_capability_bindings::Source::ServiceProvider { .. })
                )
            });
            if limits.processes == 0
                || limits.threads == 0
                || limits.virtual_pages == 0
                || limits.preserve_pages == 0
                || limits.resident_pages == 0
                || limits.handle_entries < initial_handles as u64
                || (provider && limits.inbound_invocations == 0)
            {
                return Err(Error::Minimum);
            }
        }
        Ok(Self {
            capabilities,
            workspaces: workspaces.to_vec(),
            users: users.to_vec(),
            instances: instances.to_vec(),
            actions: actions.to_vec(),
        })
    }

    pub fn capabilities(&self) -> &'bindings NativeCapabilityBindings<'a> {
        self.capabilities
    }
    pub fn workspaces(&self) -> &[WorkspacePolicy<'a>] {
        &self.workspaces
    }
    pub fn users(&self) -> &[UserLimits] {
        &self.users
    }
    pub fn instances(&self) -> &[ResourceLimits] {
        &self.instances
    }
    pub fn actions(&self) -> &[NativeAction<'a>] {
        &self.actions
    }

    /// Canonical static selection for these checked Native declarations, with
    /// graph and instance references renumbered independently of input order.
    /// This is not a complete Assembly identity or proof of launch authority.
    pub fn selection_projection(&self) -> Vec<u8> {
        crate::native_selection::encode(self)
    }

    /// Rooted static choices, following checked client-to-provider edges and
    /// retaining their shared effective policies. Excludes actions, display-only
    /// aliases and unrelated declarations. Equality still requires graph-wide
    /// correspondence before reusing an existing group of runtime instances.
    pub fn related_projection(&self, instance: u16) -> Result<Vec<u8>, Error> {
        crate::native_selection::related(self, instance)
    }

    /// Static same-declaration matches with equal related choices and consistent
    /// Native/package sharing. Ordered by this composition's declaration keys.
    /// Missing matches need reconciliation; returned matches still require
    /// current authorization, live object correspondence and lease/reclaim checks.
    /// Renaming a key does not implicitly authorize a rename or runtime reuse.
    pub fn correspondence(
        &self,
        previous: &NativeDeploymentBindings<'_, '_>,
    ) -> Vec<NativeInstanceMatch> {
        crate::native_correspondence::correspondence(previous, self)
    }
}
