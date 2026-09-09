//! Workspace isolation and resource policy joined to checked Native deployments.
//! Selections only: no workspace admission, address spaces or runtime authority.
use crate::native_capability_bindings::NativeCapabilityBindings;
use shared::resource_policy::ResourceLimits;
use std::collections::BTreeSet;

/// A workspace property, never a library realm or proof of trusted admission.
/// Activation must authenticate the selected isolation against HiveBase facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceIsolation {
    VirtualMachine,
    TrustedSandbox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspacePolicy {
    pub workspace: u64,
    pub isolation: WorkspaceIsolation,
    pub limits: ResourceLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserLimits {
    pub workspace: u64,
    pub user: u64,
    pub limits: ResourceLimits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Coverage,
    Limits,
    Minimum,
}

pub struct NativeDeploymentBindings<'a, 'bindings> {
    capabilities: &'bindings NativeCapabilityBindings<'a>,
    workspaces: Vec<WorkspacePolicy>,
    users: Vec<UserLimits>,
    instances: Vec<ResourceLimits>,
}

impl<'a, 'bindings> NativeDeploymentBindings<'a, 'bindings> {
    /// Cover exactly the checked deployments. Parent rows are canonical by
    /// workspace or (workspace, user); instance rows follow the Native inputs.
    /// Child maxima may overlap: runtime must enforce the shared parent ceiling.
    /// One isolation choice covers the whole workspace. All RuntimeCode members
    /// execute in their host Process's identity/CAP/state/fault domain; no member
    /// may acquire another deployment's policy by sharing package bytes.
    pub fn check(
        capabilities: &'bindings NativeCapabilityBindings<'a>,
        workspaces: &[WorkspacePolicy],
        users: &[UserLimits],
        instances: &[ResourceLimits],
    ) -> Result<Self, Error> {
        let native = capabilities.instances();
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
        })
    }

    pub fn capabilities(&self) -> &'bindings NativeCapabilityBindings<'a> {
        self.capabilities
    }
    pub fn workspaces(&self) -> &[WorkspacePolicy] {
        &self.workspaces
    }
    pub fn users(&self) -> &[UserLimits] {
        &self.users
    }
    pub fn instances(&self) -> &[ResourceLimits] {
        &self.instances
    }
}
