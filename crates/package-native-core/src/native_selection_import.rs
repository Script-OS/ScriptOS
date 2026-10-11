//! Decode Native selection windows and workspace choices using the same fields.
//! Parsing is not publication authentication or runtime authority.
use crate::dependency_bindings::{DependencyBindings, MAX_CODE_MEMBERS, MAX_CODE_PROJECTION_BYTES};
use crate::initial_capability_bindings::{
    Deployment, DeploymentRealm, GrantChoice, GrantLimits, GrantObject, GrantRef, SlotChoice,
    Source,
};
use crate::namespace_bindings::NamespaceBindings;
use crate::native_capability_bindings::{
    InstanceInput, NativeCapabilityBindings, ProviderPolicy, SlotRef, MAX_INSTANCES,
};
use crate::native_deployment_bindings::{
    BoundaryPolicy, NativeAction, NativeDeploymentBindings, UserLimits, WorkspacePolicy,
    MAX_ACTIONS,
};
use crate::native_service_bindings::{ServiceSlotPolicy, ServiceUseBinding};
use alloc::vec::Vec;
use shared::dependency_forest::DependencyForest;
use shared::environment_policy::EnvironmentPolicy;
use shared::interface_policy::OperationResourceLimits;
use shared::invocation_policy::{
    decode_invocation_policy_rule, InvocationBudgetProfile, InvocationCallKind,
    InvocationPolicyRuleProfile, INVOCATION_POLICY_RULE_CANONICAL_BYTES,
};
use shared::kernel_abi::{HandleType, InvokeMode, OperationId, TransferMode};
use shared::package_service_requirements::ServiceRequirement;
use shared::resource_policy::ResourceLimits;

const MAX_SLOTS: usize = shared::entry_contract::MAX_SLOTS;
const MAX_PROVIDERS: usize = MAX_INSTANCES * MAX_SLOTS;
const MAX_USES: usize = MAX_CODE_MEMBERS * 64;

#[derive(Debug, PartialEq, Eq)]
pub enum ImportError {
    Framing,
    Mismatch,
    Forest(shared::dependency_forest::Error),
    Dependency(crate::dependency_bindings::Error),
    Capabilities(crate::native_capability_bindings::Error),
    Deployment(crate::native_deployment_bindings::Error),
}

/// Untrusted declaration metadata needed to reconstruct a namespace from actual
/// packages, state selections and complete external view descriptions.
pub struct NativeSelectionInstance<'a> {
    pub root: u16,
    pub deployment: Deployment<'a>,
    /// Full for window/local rows; related-only for workspace remote witnesses.
    pub namespace: &'a [u8],
    code: &'a [u8],
    resources: ResourceLimits,
    environment: Option<(u32, Vec<&'a str>)>,
    choices: Vec<SlotChoice<'a>>,
    uses: Vec<ServiceUseBinding>,
    clients: Vec<Client<'a>>,
}

struct Policy {
    candidates: Vec<InvocationPolicyRuleProfile>,
    limits: Vec<OperationResourceLimits>,
}
struct Client<'a> {
    target_slot: u32,
    provider_slot: u32,
    policy: Policy,
    boundary: Option<(GrantRef<'a>, Policy)>,
}
struct Provider {
    slot: SlotRef,
    policy: Policy,
}

/// Parsed SOSNSEL2 input, borrowing strings and blobs. A successful parse does
/// not validate cross references, policy intersections or namespace contents.
pub struct NativeSelectionProjection<'a> {
    bytes: &'a [u8],
    forest: DependencyForest<'a>,
    workspaces: Vec<WorkspacePolicy<'a>>,
    users: Vec<UserLimits>,
    instances: Vec<NativeSelectionInstance<'a>>,
    providers: Vec<Provider>,
    actions: Vec<NativeAction<'a>>,
}

/// Parsed SOSWSEL2 choices. Remote rows contain related namespace witnesses,
/// not complete namespaces or enough inputs to recompute provider aggregates.
/// All exposed metadata remains untrusted until checked against complete input.
pub struct WorkspaceSelectionProjection<'a> {
    owner: WorkspacePolicy<'a>,
    local_count: usize,
    selection: NativeSelectionProjection<'a>,
}

impl<'a> WorkspaceSelectionProjection<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ImportError> {
        Self::parse_inner(bytes, true)
    }

    /// Check the complete workspace framing without allocating declaration tables.
    /// The returned owner and forest remain untrusted metadata, as for `parse`.
    pub fn validate_forest(
        bytes: &'a [u8],
    ) -> Result<(WorkspacePolicy<'a>, DependencyForest<'a>), ImportError> {
        let parsed = Self::parse_inner(bytes, false)?;
        Ok((parsed.owner, parsed.selection.forest))
    }

    fn parse_inner(bytes: &'a [u8], retain: bool) -> Result<Self, ImportError> {
        let mut r = Reader { remaining: bytes };
        if r.take(8)? != b"SOSWSEL2" {
            return Err(ImportError::Framing);
        }
        let owner = r.workspace()?;
        let local_count = r.count(MAX_INSTANCES)?;
        let selection = NativeSelectionProjection::parse_body(
            bytes,
            r,
            Some((owner.workspace, local_count)),
            retain,
        )?;
        Ok(Self {
            owner,
            local_count,
            selection,
        })
    }

    pub fn owner(&self) -> WorkspacePolicy<'a> {
        self.owner
    }
    pub fn forest(&self) -> &DependencyForest<'a> {
        &self.selection.forest
    }
    pub fn local_instances(&self) -> &[NativeSelectionInstance<'a>] {
        &self.selection.instances[..self.local_count]
    }
    pub fn remote_instances(&self) -> &[NativeSelectionInstance<'a>] {
        &self.selection.instances[self.local_count..]
    }

    /// Bind the parsed owner to the enclosing expected policy and compare every
    /// byte with a complete checked composition. This authenticates neither that
    /// evidence nor its participant coverage/publication/current availability.
    /// In particular, parsed remote finals are never fed into a policy checker.
    pub fn check(
        &self,
        expected_owner: WorkspacePolicy<'_>,
        evidence: &NativeDeploymentBindings<'_, '_>,
    ) -> Result<(), ImportError> {
        if self.owner != expected_owner {
            return Err(ImportError::Mismatch);
        }
        evidence
            .check_workspace_selection(expected_owner, self.selection.bytes)
            .map_err(ImportError::Deployment)
    }

    /// Reconstruct only this owner's local declarations through the original
    /// joint checkers, using an independently checked graph and full namespaces
    /// in parsed declaration order. Remote related witnesses are insufficient
    /// inputs and are rejected before the callback.
    ///
    /// An absent remote row does not prove the absence of incoming clients from
    /// other workspaces. The caller must independently establish participant
    /// coverage before using this local result as an activation input; equal
    /// aggregate policies cannot certify that coverage. Source publication,
    /// current trust/admission and grant authority remain caller obligations,
    /// as for `NativeSelectionProjection::with_checked`.
    pub fn with_checked_local<'b, R>(
        &'b self,
        expected_owner: WorkspacePolicy<'_>,
        graph: &'b DependencyBindings<'b>,
        namespaces: &[&NamespaceBindings<'b>],
        callback: impl FnOnce(&NativeDeploymentBindings<'b, '_>) -> R,
    ) -> Result<R, ImportError> {
        if self.owner != expected_owner
            || self.local_count != self.selection.instances.len()
            || !self.selection.workspaces.is_empty()
        {
            return Err(ImportError::Mismatch);
        }
        // Empty compositions retain an explicit owner in SOSWSEL2, but the
        // deployment checker correctly requires no occupied workspace rows.
        let workspaces = if self.local_count == 0 {
            &[][..]
        } else {
            core::slice::from_ref(&self.owner)
        };
        self.selection.with_checked_projection(
            graph,
            namespaces,
            workspaces,
            Some(self.owner),
            callback,
        )
    }
}

impl<'a> NativeSelectionProjection<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ImportError> {
        let mut r = Reader { remaining: bytes };
        if r.take(8)? != b"SOSNSEL2" {
            return Err(ImportError::Framing);
        }
        Self::parse_body(bytes, r, None, true)
    }

    // Only the workspace wrapper may retain a body lacking reverse clients.
    // It exposes local reconstruction separately, never the full-window entry point.
    fn parse_body(
        bytes: &'a [u8],
        mut r: Reader<'a>,
        owner: Option<(u64, usize)>,
        retain: bool,
    ) -> Result<Self, ImportError> {
        let workspace = owner.is_some();
        let mut invalid_workspace = false;
        let forest = DependencyForest::parse(r.blob(shared::dependency_forest::MAX_BYTES)?)
            .map_err(ImportError::Forest)?;
        let mut workspaces = Vec::new();
        let count = r.count(MAX_INSTANCES)?;
        for _ in 0..count {
            let row = r.workspace()?;
            invalid_workspace |= owner.is_some_and(|(workspace, _)| row.workspace == workspace);
            if retain {
                workspaces.push(row);
            }
        }
        let mut users = Vec::new();
        let count = r.count(MAX_INSTANCES)?;
        for _ in 0..count {
            let user = UserLimits {
                workspace: r.u64()?,
                user: r.u64()?,
                limits: r.resource()?,
            };
            if retain {
                users.push(user);
            }
        }
        let mut instances = Vec::new();
        let native_count = r.count(MAX_INSTANCES)?;
        if native_count != forest.root_count() {
            return Err(ImportError::Framing);
        }
        invalid_workspace |= owner.is_some_and(|(_, local_count)| {
            local_count > native_count || (local_count == 0 && native_count != 0)
        });
        for index in 0..native_count {
            let deployment = Deployment {
                workspace: r.u64()?,
                realm: DeploymentRealm::decode(&mut r.remaining).ok_or(ImportError::Framing)?,
                key: r.key()?,
            };
            let resources = r.resource()?;
            let root = r.u16()?;
            if forest.root(index) != Some(root) {
                return Err(ImportError::Framing);
            }
            let code = r.blob(MAX_CODE_PROJECTION_BYTES)?;
            let members = r.count(MAX_CODE_MEMBERS)?;
            if workspace {
                for _ in 0..members {
                    r.index(forest.node_count())?;
                }
            } else {
                r.take(members * 2)?;
            } // Derived member mapping still requires full re-encoding.
            let namespace = r.blob(crate::namespace_bindings::MAX_PROJECTION_BYTES)?;
            invalid_workspace |= owner.is_some_and(|(workspace, local_count)| {
                (deployment.workspace == workspace) != (index < local_count)
                    || namespace.get(..3) != Some(&[1, 0, u8::from(index < local_count)])
            });
            let environment = match r.u8()? {
                0 => None,
                1 => {
                    let maximum = r.u32()?;
                    let count = r.count(shared::entry_contract::MAX_ENVIRONMENT_KEYS)?;
                    let mut keys = Vec::new();
                    for _ in 0..count {
                        let key = r.key()?;
                        if retain {
                            keys.push(key);
                        }
                    }
                    Some((maximum, keys))
                }
                _ => return Err(ImportError::Framing),
            };
            let mut choices = Vec::new();
            let count = r.count(MAX_SLOTS)?;
            for _ in 0..count {
                let target_slot = r.u32()?;
                let grant = match r.u8()? {
                    0 => None,
                    1 => Some(r.grant()?),
                    _ => return Err(ImportError::Framing),
                };
                if retain {
                    choices.push(SlotChoice { target_slot, grant });
                }
            }
            let mut uses = Vec::new();
            let count = r.count(MAX_USES)?;
            for _ in 0..count {
                let binding = ServiceUseBinding {
                    member: if workspace {
                        r.index(members)?
                    } else {
                        r.u16()?
                    },
                    interface_id: [r.u64()?, r.u64()?],
                    target_slot: r.u32()?,
                };
                if retain {
                    uses.push(binding);
                }
            }
            let mut clients = Vec::new();
            let count = r.count(MAX_SLOTS)?;
            for _ in 0..count {
                let target_slot = r.u32()?;
                if workspace {
                    r.index(native_count)?;
                    r.index(forest.node_count())?;
                    r.take(4)?;
                } else {
                    r.take(6)?;
                }
                // Provider Native/package/interface/executable are checked by re-encoding.
                let provider_slot = r.u32()?;
                let policy = r.policy(retain)?;
                let boundary = match r.u8()? {
                    0 => None,
                    1 => Some((r.grant_ref()?, r.policy(retain)?)),
                    _ => return Err(ImportError::Framing),
                };
                if retain {
                    clients.push(Client {
                        target_slot,
                        provider_slot,
                        policy,
                        boundary,
                    });
                }
            }
            if retain {
                instances.push(NativeSelectionInstance {
                    root,
                    deployment,
                    namespace,
                    code,
                    resources,
                    environment,
                    choices,
                    uses,
                    clients,
                });
            }
        }
        let mut providers = Vec::new();
        let count = r.count(MAX_PROVIDERS)?;
        for _ in 0..count {
            let slot = SlotRef {
                instance: if workspace {
                    r.index(native_count)?
                } else {
                    r.u16()?
                },
                target_slot: r.u32()?,
            };
            r.take(2)?; // Provided interface is derived from the selected entry's slot.
            let policy = r.policy(retain)?;
            if !workspace {
                let clients = r.count(MAX_PROVIDERS)?;
                r.take(clients * 6)?; // The original joint checker reconstructs reverse clients.
            }
            if retain {
                providers.push(Provider { slot, policy });
            }
        }
        let mut actions = Vec::new();
        let count = r.count(MAX_ACTIONS)?;
        for _ in 0..count {
            let action = NativeAction {
                name: r.key()?,
                instance: r.u16()?,
            };
            invalid_workspace |=
                owner.is_some_and(|(_, local_count)| usize::from(action.instance) >= local_count);
            if retain {
                actions.push(action);
            }
        }
        if !r.remaining.is_empty() || invalid_workspace {
            return Err(ImportError::Framing);
        }
        Ok(Self {
            bytes,
            forest,
            workspaces,
            users,
            instances,
            providers,
            actions,
        })
    }

    pub fn forest(&self) -> &DependencyForest<'a> {
        &self.forest
    }
    pub fn instances(&self) -> &[NativeSelectionInstance<'a>] {
        &self.instances
    }

    /// Re-run the Native capability/deployment checks before exposing the result.
    /// The graph must be checked against actual package/profile/provenance inputs;
    /// its node references must use the parsed forest's canonical order (for
    /// example, reconstructed by DependencyBindings::check_forest), not old host
    /// input ordinals. No index correspondence is inferred from equal package bytes.
    /// namespace rows must follow this parsed declaration order. Their original
    /// checkers still verify the same graph and exact deployment/namespace bytes.
    /// The joint capability checker compares the checked namespaces' state
    /// writers, including namespaces constructed with independent StateBindings.
    /// Neither this method nor its callback result proves source authorization,
    /// publication, current availability or runtime admission.
    /// The callback keeps borrowed capability/deployment results within scope,
    /// without a self-referential owner or a partially checked public result.
    pub fn with_checked<'b, R>(
        &'b self,
        graph: &'b DependencyBindings<'b>,
        namespaces: &[&NamespaceBindings<'b>],
        callback: impl FnOnce(&NativeDeploymentBindings<'b, '_>) -> R,
    ) -> Result<R, ImportError> {
        self.with_checked_projection(graph, namespaces, &self.workspaces, None, callback)
    }

    fn with_checked_projection<'b, R>(
        &'b self,
        graph: &'b DependencyBindings<'b>,
        namespaces: &[&NamespaceBindings<'b>],
        workspaces: &[WorkspacePolicy<'b>],
        owner: Option<WorkspacePolicy<'b>>,
        callback: impl FnOnce(&NativeDeploymentBindings<'b, '_>) -> R,
    ) -> Result<R, ImportError> {
        if namespaces.len() != self.instances.len() {
            return Err(ImportError::Mismatch);
        }
        let roots: Vec<_> = self
            .instances
            .iter()
            .map(|instance| instance.root)
            .collect();
        let forest = graph
            .dependency_forest(&roots)
            .map_err(ImportError::Dependency)?;
        if forest.as_bytes() != self.forest.as_bytes() {
            return Err(ImportError::Mismatch);
        }
        let mut selections = Vec::new();
        for (instance, namespace) in self.instances.iter().zip(namespaces) {
            if namespace.namespace_projection() != instance.namespace {
                return Err(ImportError::Mismatch);
            }
            let code = graph
                .check_native_code_projection(instance.root, instance.code)
                .map_err(ImportError::Dependency)?;
            selections.push((code.root_entry(), code.members()[0].executable));
        }
        let client_policies: Vec<Vec<_>> = self
            .instances
            .iter()
            .map(|instance| {
                instance
                    .clients
                    .iter()
                    .map(|client| ServiceSlotPolicy {
                        target_slot: client.target_slot,
                        provider_slot: client.provider_slot,
                        candidates: &client.policy.candidates,
                        limits: &client.policy.limits,
                    })
                    .collect()
            })
            .collect();
        let inputs: Vec<_> = self
            .instances
            .iter()
            .enumerate()
            .map(|(index, instance)| InstanceInput {
                root: instance.root,
                entry: selections[index].0,
                executable: selections[index].1,
                deployment: instance.deployment,
                namespace: namespaces[index],
                choices: &instance.choices,
                uses: &instance.uses,
                policies: &client_policies[index],
                environment: match &instance.environment {
                    None => EnvironmentPolicy::NoEnvironment,
                    Some((maximum, keys)) => EnvironmentPolicy::CallerView {
                        maximum_block_bytes: *maximum,
                        visible_keys: keys,
                    },
                },
            })
            .collect();
        let providers: Vec<_> = self
            .providers
            .iter()
            .map(|provider| ProviderPolicy {
                slot: provider.slot,
                candidates: &provider.policy.candidates,
                limits: &provider.policy.limits,
            })
            .collect();
        let capabilities = NativeCapabilityBindings::check(graph, &inputs, &providers)
            .map_err(ImportError::Capabilities)?;
        let resources: Vec<_> = self
            .instances
            .iter()
            .map(|instance| instance.resources)
            .collect();
        let boundaries: Vec<_> = self
            .instances
            .iter()
            .enumerate()
            .flat_map(|(index, instance)| {
                instance.clients.iter().filter_map(move |client| {
                    client
                        .boundary
                        .as_ref()
                        .map(|(gateway, policy)| BoundaryPolicy {
                            client: SlotRef {
                                instance: index as u16,
                                target_slot: client.target_slot,
                            },
                            gateway: *gateway,
                            candidates: &policy.candidates,
                            limits: &policy.limits,
                        })
                })
            })
            .collect();
        let checked = NativeDeploymentBindings::check(
            &capabilities,
            workspaces,
            &self.users,
            &resources,
            &self.actions,
            &boundaries,
        )
        .map_err(ImportError::Deployment)?;
        if let Some(owner) = owner {
            checked
                .check_workspace_selection(owner, self.bytes)
                .map_err(ImportError::Deployment)?;
        } else if checked.selection_projection() != self.bytes {
            return Err(ImportError::Mismatch);
        }
        Ok(callback(&checked))
    }
}

struct Reader<'a> {
    remaining: &'a [u8],
}
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ImportError> {
        if count > self.remaining.len() {
            return Err(ImportError::Framing);
        }
        let (value, rest) = self.remaining.split_at(count);
        self.remaining = rest;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, ImportError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ImportError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn index(&mut self, count: usize) -> Result<u16, ImportError> {
        let value = self.u16()?;
        if usize::from(value) >= count {
            return Err(ImportError::Framing);
        }
        Ok(value)
    }
    fn u32(&mut self) -> Result<u32, ImportError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ImportError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, maximum: usize) -> Result<usize, ImportError> {
        let count = usize::try_from(self.u32()?).map_err(|_| ImportError::Framing)?;
        if count > maximum {
            return Err(ImportError::Framing);
        }
        Ok(count)
    }
    fn blob(&mut self, maximum: usize) -> Result<&'a [u8], ImportError> {
        let count = usize::try_from(self.u64()?).map_err(|_| ImportError::Framing)?;
        if count > maximum {
            return Err(ImportError::Framing);
        }
        self.take(count)
    }
    fn key(&mut self) -> Result<&'a str, ImportError> {
        core::str::from_utf8(self.blob(64)?).map_err(|_| ImportError::Framing)
    }
    fn resource(&mut self) -> Result<ResourceLimits, ImportError> {
        Ok(ResourceLimits {
            period_ns: self.u64()?,
            cpu_time_ns: self.u64()?,
            io_bytes: self.u64()?,
            virtual_pages: self.u64()?,
            preserve_pages: self.u64()?,
            resident_pages: self.u64()?,
            io_queue_entries: self.u64()?,
            processes: self.u64()?,
            threads: self.u64()?,
            handle_entries: self.u64()?,
            inbound_invocations: self.u64()?,
        })
    }
    fn workspace(&mut self) -> Result<WorkspacePolicy<'a>, ImportError> {
        let (policy, remaining) =
            WorkspacePolicy::parse_prefix(self.remaining).map_err(|_| ImportError::Framing)?;
        self.remaining = remaining;
        Ok(policy)
    }
    fn grant_ref(&mut self) -> Result<GrantRef<'a>, ImportError> {
        Ok(GrantRef {
            workspace: self.u64()?,
            deployment: self.key()?,
            grant: self.u64()?,
        })
    }
    fn grant(&mut self) -> Result<GrantChoice<'a>, ImportError> {
        let source = match self.u8()? {
            1 => Source::ProcessSelf,
            2 => Source::Namespace,
            3 => Source::ServiceClient {
                grant: self.grant_ref()?,
            },
            4 => Source::ServiceProvider {
                provided_interface: self.u16()?,
            },
            5 => Source::Caller {
                mode: TransferMode::from_raw(self.u8()?).ok_or(ImportError::Framing)?,
            },
            6 => {
                let grant = self.grant_ref()?;
                let object = self.u64()?;
                let kind = HandleType::from_tag(self.u16()?).ok_or(ImportError::Framing)?;
                let interface = match self.u8()? {
                    0 => None,
                    1 => Some(ServiceRequirement {
                        interface_id: [self.u64()?, self.u64()?],
                        interface_revision: self.u32()?,
                        contract_digest: self.take(32)?.try_into().unwrap(),
                    }),
                    _ => return Err(ImportError::Framing),
                };
                let mode = TransferMode::from_raw(self.u8()?).ok_or(ImportError::Framing)?;
                Source::NamedGrant {
                    grant,
                    object: GrantObject {
                        object,
                        kind,
                        interface,
                    },
                    mode,
                }
            }
            _ => return Err(ImportError::Framing),
        };
        Ok(GrantChoice {
            source,
            limits: GrantLimits {
                rights: self.u64()?,
                operation_budget: self.u64()?,
                max_lease_ticks: self.u64()?,
                delegation_depth: self.u8()?,
            },
        })
    }
    fn budget(&mut self) -> Result<InvocationBudgetProfile, ImportError> {
        Ok(InvocationBudgetProfile::new(
            self.u64()?,
            self.u64()?,
            self.u64()?,
            self.u64()?,
        ))
    }
    fn policy(&mut self, retain: bool) -> Result<Policy, ImportError> {
        let count = self.count(shared::interface_contract::MAX_OPERATIONS)?;
        let mut candidates = Vec::new();
        let mut limits = Vec::new();
        for _ in 0..count {
            let candidate =
                decode_invocation_policy_rule(self.take(INVOCATION_POLICY_RULE_CANONICAL_BYTES)?)
                    .ok_or(ImportError::Framing)?;
            let operation = OperationId(self.u32()?);
            let mode = InvokeMode::from_raw(self.u8()?).ok_or(ImportError::Framing)?;
            let call_kind = match self.u8()? {
                0 => InvocationCallKind::Own,
                1 => InvocationCallKind::Delegated,
                _ => return Err(ImportError::Framing),
            };
            let limit = OperationResourceLimits {
                operation,
                mode,
                call_kind,
                maximum_call_ticks: self.u64()?,
                maximum_reservation: self.budget()?,
                per_origin_outstanding_limit: self.u32()?,
                per_origin_budget_limit: self.budget()?,
                maximum_delegation_depth: self.u8()?,
            };
            // The final is derived again from all checked participants. Never
            // install or return the input's claimed final policy.
            self.take(INVOCATION_POLICY_RULE_CANONICAL_BYTES)?;
            if retain {
                candidates.push(candidate);
                limits.push(limit);
            }
        }
        Ok(Policy { candidates, limits })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn u16(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn u32(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn u64(bytes: &mut Vec<u8>, value: u64) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn key(bytes: &mut Vec<u8>, value: &[u8]) {
        u64(bytes, value.len() as u64);
        bytes.extend_from_slice(value);
    }
    fn limits(bytes: &mut Vec<u8>) {
        u64(bytes, 1);
        u64(bytes, 2);
        u64(bytes, 3);
        bytes.push(4);
    }
    fn caller(mode: u8) -> Vec<u8> {
        let mut bytes = vec![5, mode];
        limits(&mut bytes);
        bytes
    }
    fn named(kind: u16, interface: Option<([u64; 2], u32, [u8; 32])>, mode: u8) -> Vec<u8> {
        let mut bytes = vec![6];
        u64(&mut bytes, 7);
        key(&mut bytes, b"grant");
        u64(&mut bytes, 8);
        u64(&mut bytes, 9);
        u16(&mut bytes, kind);
        match interface {
            None => bytes.push(0),
            Some((id, revision, digest)) => {
                bytes.push(1);
                u64(&mut bytes, id[0]);
                u64(&mut bytes, id[1]);
                u32(&mut bytes, revision);
                bytes.extend_from_slice(&digest);
            }
        }
        bytes.push(mode);
        limits(&mut bytes);
        bytes
    }

    #[test]
    fn grant_reader_decodes_caller_modes_and_named_requirements() {
        for mode in [
            TransferMode::Borrow as u8,
            TransferMode::Move as u8,
            TransferMode::Delegate as u8,
            TransferMode::DelegateExact as u8,
        ] {
            let bytes = caller(mode);
            let mut reader = Reader { remaining: &bytes };
            assert!(matches!(
                reader.grant().unwrap().source,
                Source::Caller { .. }
            ));
            assert!(reader.remaining.is_empty());
        }
        let file = named(HandleType::File as u16, None, TransferMode::Move as u8);
        let mut reader = Reader { remaining: &file };
        let grant = reader.grant().unwrap();
        assert!(matches!(
            grant.source,
            Source::NamedGrant {
                object: GrantObject {
                    kind: HandleType::File,
                    interface: None,
                    ..
                },
                ..
            }
        ));
        assert!(reader.remaining.is_empty());

        let requirement = Some(([11, 22], 33, [44; 32]));
        let endpoint = named(
            HandleType::Endpoint as u16,
            requirement,
            TransferMode::DelegateExact as u8,
        );
        let mut reader = Reader {
            remaining: &endpoint,
        };
        let grant = reader.grant().unwrap();
        match grant.source {
            Source::NamedGrant { object, .. } => {
                assert_eq!(object.kind, HandleType::Endpoint);
                assert_eq!(
                    object.interface,
                    Some(ServiceRequirement {
                        interface_id: [11, 22],
                        interface_revision: 33,
                        contract_digest: [44; 32],
                    })
                );
            }
            _ => panic!("wrong grant source"),
        }
        assert!(reader.remaining.is_empty());
    }

    #[test]
    fn grant_reader_rejects_truncation_unknown_tags_and_invalid_fields() {
        let valid = named(HandleType::File as u16, None, TransferMode::Move as u8);
        for length in 0..valid.len() {
            let mut reader = Reader {
                remaining: &valid[..length],
            };
            assert_eq!(reader.grant().err(), Some(ImportError::Framing));
        }
        let mut trailing = valid.clone();
        trailing.push(0);
        let mut reader = Reader {
            remaining: &trailing,
        };
        reader.grant().unwrap();
        assert!(!reader.remaining.is_empty());

        for bad in [
            vec![0xff],
            caller(0xff),
            named(0xffff, None, TransferMode::Move as u8),
            named(HandleType::File as u16, None, 0xff),
        ] {
            let mut reader = Reader { remaining: &bad };
            assert_eq!(reader.grant().err(), Some(ImportError::Framing));
        }
        let mut bad_presence = named(HandleType::Endpoint as u16, None, TransferMode::Move as u8);
        bad_presence[40] = 2;
        let mut reader = Reader {
            remaining: &bad_presence,
        };
        assert_eq!(reader.grant().err(), Some(ImportError::Framing));
    }

    #[test]
    fn reader_bounds_counts_blobs_and_utf8_without_allocating() {
        let mut count = Reader {
            remaining: &u32::MAX.to_le_bytes(),
        };
        assert_eq!(count.count(8).err(), Some(ImportError::Framing));
        let mut blob = Reader {
            remaining: &u64::MAX.to_le_bytes(),
        };
        assert_eq!(blob.blob(64).err(), Some(ImportError::Framing));
        let mut invalid = Vec::new();
        u64(&mut invalid, 1);
        invalid.push(0xff);
        let mut key_reader = Reader {
            remaining: &invalid,
        };
        assert_eq!(key_reader.key().err(), Some(ImportError::Framing));
    }
}
