//! Workspace policy and Action declarations joined to checked Native deployments.
//! Selections only: no workspace admission, address spaces or runtime authority.
use crate::initial_capability_bindings::{DeploymentRealm, GrantRef};
use crate::native_capability_bindings::{NativeCapabilityBindings, SlotRef};
pub use crate::native_selection_import::{
    ImportError, NativeSelectionInstance, NativeSelectionProjection, WorkspaceSelectionProjection,
};
use alloc::{collections::BTreeSet, vec, vec::Vec};
use shared::interface_policy::{
    intersect_provider_policy, resolve_resources, OperationResourceLimits,
};
use shared::invocation_policy::InvocationPolicyRuleProfile;
use shared::native_action::NativeActionReference;
use shared::resource_policy::ResourceLimits;

/// Bounded host composition window, not the workspace's runtime action capacity.
pub const MAX_ACTIONS: usize = 256;

/// A declaration name in the target deployment's (workspace, realm) domain.
/// The target already fixes entry/executable and all checked deployment choices.
/// This is neither an ActionHandle nor authority to launch as the target subject.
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

/// Explicit gateway access and service-rule ceilings for one cross-workspace edge.
/// The provider and complete interface come only from the checked client binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryPolicy<'a, 'policy> {
    pub client: SlotRef,
    /// Separate from the provider call grant; not proof of a trusted gateway.
    pub gateway: GrantRef<'a>,
    pub candidates: &'policy [InvocationPolicyRuleProfile],
    pub limits: &'policy [OperationResourceLimits],
}

/// A route-specific intersection; never replaces the shared provider policy.
#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedBoundaryPolicy<'a> {
    pub client: SlotRef,
    pub gateway: GrantRef<'a>,
    pub candidates: Vec<InvocationPolicyRuleProfile>,
    pub limits: Vec<OperationResourceLimits>,
    pub effective: Vec<InvocationPolicyRuleProfile>,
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
    BoundaryCoverage,
    BoundarySource,
    ExternalTarget,
    WorkspacePolicy,
    WorkspaceSelection,
    ActionReference(shared::native_action::Error),
    ActionSource,
    ActionSourceCapacity,
    Policy(shared::interface_policy::Error),
}

pub struct NativeDeploymentBindings<'a, 'bindings> {
    capabilities: &'bindings NativeCapabilityBindings<'a>,
    workspaces: Vec<WorkspacePolicy<'a>>,
    users: Vec<UserLimits>,
    instances: Vec<ResourceLimits>,
    actions: Vec<NativeAction<'a>>,
    boundaries: Vec<ResolvedBoundaryPolicy<'a>>,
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
    /// Actions are ordered by (target workspace, target realm, name bytes).
    /// Empty actions and several aliases for one target are both valid.
    /// Boundaries cover exactly the cross-workspace client slots, ordered by
    /// original SlotRef. Local edges cannot select a boundary. Gateway grants
    /// still require current authority and transport checks at activation.
    pub fn check(
        capabilities: &'bindings NativeCapabilityBindings<'a>,
        workspaces: &[WorkspacePolicy<'a>],
        users: &[UserLimits],
        instances: &[ResourceLimits],
        actions: &[NativeAction<'a>],
        boundaries: &[BoundaryPolicy<'a, '_>],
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
            let key = (deployment.workspace, deployment.realm, action.name);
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
            .filter_map(|instance| {
                let deployment = instance.initial().deployment();
                deployment
                    .realm
                    .user()
                    .map(|user| (deployment.workspace, user))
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
            let parent = match deployment.realm {
                DeploymentRealm::System => workspaces[workspace].limits,
                DeploymentRealm::User(user) => {
                    let index = users
                        .binary_search_by_key(&(deployment.workspace, user), |row| {
                            (row.workspace, row.user)
                        })
                        .map_err(|_| Error::Coverage)?;
                    users[index].limits
                }
            };
            if !limits.fits_within(parent) {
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
        let mut expected_boundaries = Vec::new();
        for (instance, bound) in native.iter().enumerate() {
            let deployment = bound.initial().deployment();
            for slot in bound.initial().services().slots() {
                let client = SlotRef {
                    instance: instance as u16,
                    target_slot: slot.declaration.target_slot,
                };
                let (provider, _) = capabilities.boundary_provider(client);
                let provider_deployment = native[usize::from(provider.slot.instance)]
                    .initial()
                    .deployment();
                if deployment.workspace != provider_deployment.workspace {
                    expected_boundaries.push(client);
                }
            }
        }
        if boundaries.len() != expected_boundaries.len() {
            return Err(Error::BoundaryCoverage);
        }
        let mut resolved_boundaries = Vec::with_capacity(boundaries.len());
        for (boundary, expected) in boundaries.iter().zip(expected_boundaries) {
            if boundary.client != expected {
                return Err(Error::BoundaryCoverage);
            }
            if boundary.gateway.workspace == 0
                || boundary.gateway.grant == 0
                || !crate::external_views::valid_key(boundary.gateway.deployment)
            {
                return Err(Error::BoundarySource);
            }
            let (provider, contract) = capabilities.boundary_provider(boundary.client);
            let mut resolved = provider.effective.clone();
            resolve_resources(
                &contract,
                boundary.candidates,
                boundary.limits,
                &mut resolved,
            )
            .map_err(Error::Policy)?;
            let mut effective = resolved.clone();
            intersect_provider_policy(&contract, &provider.effective, &resolved, &mut effective)
                .map_err(Error::Policy)?;
            resolved_boundaries.push(ResolvedBoundaryPolicy {
                client: boundary.client,
                gateway: boundary.gateway,
                candidates: boundary.candidates.to_vec(),
                limits: boundary.limits.to_vec(),
                effective,
            });
        }
        Ok(Self {
            capabilities,
            workspaces: workspaces.to_vec(),
            users: users.to_vec(),
            instances: instances.to_vec(),
            actions: actions.to_vec(),
            boundaries: resolved_boundaries,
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
    pub fn boundaries(&self) -> &[ResolvedBoundaryPolicy<'a>] {
        &self.boundaries
    }

    /// Canonical static selection for these checked Native declarations, with
    /// graph and instance references renumbered independently of input order.
    /// This is not a complete Assembly identity or proof of launch authority.
    pub fn selection_projection(&self) -> Vec<u8> {
        crate::native_selection::encode(self)
    }

    /// This owner's complete Native declarations and forward remote witnesses.
    /// Owner policy is explicit even with no local Native; otherwise it must
    /// equal the checked workspace row. Remote display aliases/actions and
    /// reverse-client evidence are excluded, but their aggregate policy effects
    /// still come from this fully checked composition. These bytes establish
    /// neither publication authority nor current target availability.
    pub fn workspace_selection_projection(
        &self,
        owner: WorkspacePolicy<'_>,
    ) -> Result<Vec<u8>, Error> {
        crate::native_selection::workspace(self, owner)
    }

    /// Pin the complete immutable Native-only owner source and its declaration.
    /// The caller must publish/retain these exact source bytes through its approved
    /// local RawStore context. This does not authenticate publication or mint a grant.
    pub fn action_reference(
        &self,
        owner: WorkspacePolicy<'_>,
        realm: DeploymentRealm,
        name: &str,
    ) -> Result<NativeActionReference<'a>, Error> {
        let source = self.workspace_selection_projection(owner)?;
        check_action_source_capacity(&source)?;
        let action = self.find_action(owner.workspace, realm, name)?;
        Ok(NativeActionReference {
            source_object_id: shared::raw_store::raw_store_object_id(&source),
            realm,
            name: action.name,
        })
    }

    /// Resolve bytes fetched by exact ObjectId in an independently approved local
    /// read domain. First check their identity, then compare the complete owner
    /// source with independently checked composition evidence, then select its
    /// original declaration. No later Head or caller-supplied deployment is used.
    /// Re-encoding is not standalone evidence retrieval or source authentication.
    pub fn resolve_action_reference(
        &self,
        owner: WorkspacePolicy<'_>,
        source: &[u8],
        reference: NativeActionReference<'_>,
    ) -> Result<NativeAction<'a>, Error> {
        reference
            .encode_into(&mut [0; shared::native_action::BYTES])
            .map_err(Error::ActionReference)?;
        check_action_source_capacity(source)?;
        if shared::raw_store::raw_store_object_id(source) != reference.source_object_id {
            return Err(Error::ActionSource);
        }
        self.check_workspace_selection(owner, source)?;
        self.find_action(owner.workspace, reference.realm, reference.name)
    }

    fn find_action(
        &self,
        workspace: u64,
        realm: DeploymentRealm,
        name: &str,
    ) -> Result<NativeAction<'a>, Error> {
        self.actions
            .iter()
            .copied()
            .find(|action| {
                let target = self.capabilities.instances()[usize::from(action.instance)]
                    .initial()
                    .deployment();
                (target.workspace, target.realm, action.name) == (workspace, realm, name)
            })
            .ok_or(Error::ActionTarget)
    }

    /// Content digest of the complete Native-only, headless v2 owner selection.
    /// SOSWSEL2 fixes InteractiveProfile to absent; adding another execution or
    /// interactive profile requires a new format/version. This is not a kernel
    /// AssemblyRevision ID, an authenticated publication or launch authority.
    pub fn assembly_content_digest(&self, owner: WorkspacePolicy<'_>) -> Result<[u8; 32], Error> {
        Ok(content_digest(
            b"ScriptOS Ordinary Native Assembly Content v2\0",
            &self.workspace_selection_projection(owner)?,
        ))
    }

    /// Digest of one rooted related selection, not a PackageInstanceId or reuse
    /// permit. Equal digests still need declaration-key matching and graph-wide
    /// correspondence: cross-root sharing can change without changing either
    /// root's individual projection.
    pub fn related_selection_digest(&self, instance: u16) -> Result<[u8; 32], Error> {
        Ok(content_digest(
            b"ScriptOS Ordinary Native Related Selection v2\0",
            &self.related_projection(instance)?,
        ))
    }

    /// Bind an actual checked Action to its source content and exact target.
    /// The source includes all owner Actions, so another local Action's change
    /// changes this binding too. No alias lookup against a later Head, live
    /// ActionHandle or caller-supplied target is encoded here. Publication,
    /// source authority and launch admission remain separate checks.
    pub fn action_binding_projection(
        &self,
        owner: WorkspacePolicy<'_>,
        realm: DeploymentRealm,
        name: &str,
    ) -> Result<Vec<u8>, Error> {
        let source = self.assembly_content_digest(owner)?;
        let action = self.find_action(owner.workspace, realm, name)?;
        let initial = self.capabilities.instances()[usize::from(action.instance)].initial();
        let mut bytes = b"SOSNACT2".to_vec();
        bytes.extend_from_slice(&source);
        bytes.extend_from_slice(&owner.workspace.to_le_bytes());
        let mut encoded_realm = [0; 9];
        let length = realm
            .encode_into(&mut encoded_realm)
            .expect("checked realm");
        bytes.extend_from_slice(&encoded_realm[..length]);
        for field in [action.name.as_bytes(), initial.deployment().key.as_bytes()] {
            bytes.extend_from_slice(&(field.len() as u64).to_le_bytes());
            bytes.extend_from_slice(field);
        }
        bytes.extend_from_slice(&self.related_selection_digest(action.instance)?);
        let namespace = initial.namespace_projection();
        bytes.extend_from_slice(&(namespace.len() as u64).to_le_bytes());
        bytes.extend_from_slice(namespace);
        Ok(bytes)
    }

    /// Static binding content digest; never an ActionHandle or launch permit.
    pub fn action_binding_digest(
        &self,
        owner: WorkspacePolicy<'_>,
        realm: DeploymentRealm,
        name: &str,
    ) -> Result<[u8; 32], Error> {
        Ok(content_digest(
            b"ScriptOS Ordinary Native Action Binding v2\0",
            &self.action_binding_projection(owner, realm, name)?,
        ))
    }

    /// Compare persisted choices against complete, independently checked inputs.
    /// This is exact re-encoding, not standalone decoding or evidence retrieval.
    /// Callers must authenticate publication and ensure the evidence covers all
    /// participating clients before treating the result as an activation input.
    pub fn check_workspace_selection(
        &self,
        owner: WorkspacePolicy<'_>,
        bytes: &[u8],
    ) -> Result<(), Error> {
        if self.workspace_selection_projection(owner)? != bytes {
            return Err(Error::WorkspaceSelection);
        }
        Ok(())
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

    /// Match this workspace's selected external providers against a second
    /// complete checked composition. Compare their forward closures so separate
    /// equal projections cannot hide changed package or Native sharing.
    ///
    /// `evidence` must have undergone the original whole-composition checks,
    /// including all contributing clients' provider-policy intersections. A bare
    /// related blob cannot substitute for it. The caller must separately prove
    /// the evidence's authorized publication and current availability; this
    /// method neither authenticates a Head nor changes the selected provider.
    /// Returned pairs map evidence (`previous`) to this selection (`current`),
    /// one per distinct external target in this declaration's canonical order.
    pub fn check_external_targets(
        &self,
        workspace: u64,
        evidence: &NativeDeploymentBindings<'_, '_>,
    ) -> Result<Vec<NativeInstanceMatch>, Error> {
        if self
            .workspaces
            .binary_search_by_key(&workspace, |row| row.workspace)
            .is_err()
        {
            return Err(Error::Reference);
        }
        let mut selected = vec![false; self.capabilities.instances().len()];
        for boundary in &self.boundaries {
            if self.capabilities.instances()[usize::from(boundary.client.instance)]
                .initial()
                .deployment()
                .workspace
                != workspace
            {
                continue;
            }
            let provider = self.capabilities.boundary_provider(boundary.client).0;
            selected[usize::from(provider.slot.instance)] = true;
        }
        let targets: Vec<_> = self
            .capabilities
            .declaration_order()
            .into_iter()
            .filter(|&instance| selected[usize::from(instance)])
            .collect();
        let matches =
            crate::native_correspondence::correspondence_for_roots(evidence, self, &targets)?;
        targets
            .into_iter()
            .map(|target| {
                matches
                    .iter()
                    .find(|pair| pair.current == target)
                    .copied()
                    .ok_or(Error::ExternalTarget)
            })
            .collect()
    }
}

fn check_action_source_capacity(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() as u64 > shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES {
        return Err(Error::ActionSourceCapacity);
    }
    Ok(())
}

fn content_digest(domain: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}
