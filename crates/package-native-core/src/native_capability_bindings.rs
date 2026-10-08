//! Joint ordinary Native initial capabilities and shared provider policies.
//! Includes persistent environment constraints, never a launch's actual EnvView.
//! This checks static selections; it authenticates no source and installs no policy.
use crate::dependency_bindings::{DependencyBindings, DependencyForest, MAX_PACKAGES};
use crate::initial_capability_bindings::{
    Deployment, InitialCapabilityBindings, SlotChoice, Source,
};
use crate::namespace_bindings::NamespaceBindings;
use crate::native_service_bindings::{ServiceSlotPolicy, ServiceUseBinding};
use alloc::vec::Vec;
use shared::environment_policy::EnvironmentPolicy;
use shared::interface_policy::{
    intersect_provider_policy, resolve_resources, OperationResourceLimits,
};
use shared::invocation_policy::InvocationPolicyRuleProfile;

/// A host composition window, not the workspace's runtime instance capacity.
pub const MAX_INSTANCES: usize = MAX_PACKAGES;

#[derive(Clone, Copy)]
pub struct InstanceInput<'a, 'input> {
    pub root: u16,
    pub entry: u16,
    pub executable: u16,
    pub deployment: Deployment<'a>,
    pub namespace: &'input NamespaceBindings<'a>,
    pub uses: &'input [ServiceUseBinding],
    pub policies: &'input [ServiceSlotPolicy<'input>],
    pub choices: &'input [SlotChoice<'a>],
    pub environment: EnvironmentPolicy<'a>,
}

/// Choices checked against this instance's entry, with environment data policy
/// kept distinct from capability sources and their requested grant ceilings.
pub struct NativeInstanceBindings<'a> {
    initial: InitialCapabilityBindings<'a>,
    environment: EnvironmentPolicy<'a>,
    namespace_assembler: &'a str,
}

impl<'a> NativeInstanceBindings<'a> {
    pub fn initial(&self) -> &InitialCapabilityBindings<'a> {
        &self.initial
    }
    pub fn environment(&self) -> EnvironmentPolicy<'a> {
        self.environment
    }
    pub(crate) fn namespace_assembler(&self) -> &str {
        self.namespace_assembler
    }
}

/// Reference within this composition, never a persistent identity or live handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlotRef {
    pub instance: u16,
    pub target_slot: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ProviderPolicy<'a> {
    pub slot: SlotRef,
    pub candidates: &'a [InvocationPolicyRuleProfile],
    pub limits: &'a [OperationResourceLimits],
}

#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedProviderPolicy {
    pub slot: SlotRef,
    pub provided_interface: u16,
    pub candidates: Vec<InvocationPolicyRuleProfile>,
    pub limits: Vec<OperationResourceLimits>,
    /// The sole shared result, including every client's constraints.
    pub effective: Vec<InvocationPolicyRuleProfile>,
    pub clients: Vec<SlotRef>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    DuplicateInstance,
    DuplicateDeployment,
    Coverage,
    Provider,
    Initial(crate::initial_capability_bindings::Error),
    Dependency(crate::dependency_bindings::Error),
    Policy(shared::interface_policy::Error),
    Environment(shared::environment_policy::Error),
    State(crate::state_bindings::Error),
}

pub struct NativeCapabilityBindings<'a> {
    graph: &'a DependencyBindings<'a>,
    instances: Vec<NativeInstanceBindings<'a>>,
    providers: Vec<ResolvedProviderPolicy>,
    dependencies: DependencyForest,
}

impl<'a> NativeCapabilityBindings<'a> {
    /// Construct all initial inputs against one graph and compose each receiving
    /// slot once. An unreferenced provider still needs its own complete policy.
    /// Provider rows must be ordered by (instance input ordinal, target_slot).
    /// Per-origin quotas do not replace admission for all origins' total resources.
    /// State branches are checked across every instance, including namespaces
    /// constructed using independent StateBindings. This acquires no write lease.
    /// Explicit read-only sharing does not prove current schema compatibility
    /// or authorize migration; those remain activation transaction checks.
    pub fn check(
        graph: &'a DependencyBindings<'a>,
        inputs: &[InstanceInput<'a, '_>],
        policies: &[ProviderPolicy<'_>],
    ) -> Result<Self, Error> {
        if inputs.len() > MAX_INSTANCES {
            return Err(Error::Capacity);
        }
        let mut instances = Vec::with_capacity(inputs.len());
        for (i, input) in inputs.iter().enumerate() {
            for prior in &inputs[..i] {
                if (prior.root, prior.entry, prior.executable)
                    == (input.root, input.entry, input.executable)
                {
                    return Err(Error::DuplicateInstance);
                }
                if (prior.deployment.workspace, prior.deployment.key)
                    == (input.deployment.workspace, input.deployment.key)
                {
                    return Err(Error::DuplicateDeployment);
                }
            }
            let initial = InitialCapabilityBindings::check(
                graph,
                input.root,
                input.entry,
                input.executable,
                input.deployment,
                input.namespace,
                input.uses,
                input.policies,
                input.choices,
            )
            .map_err(Error::Initial)?;
            input
                .environment
                .check(initial.services().contract())
                .map_err(Error::Environment)?;
            instances.push(NativeInstanceBindings {
                initial,
                environment: input.environment,
                namespace_assembler: input.namespace.assembler_deployment(),
            });
        }
        for (i, input) in inputs.iter().enumerate() {
            if input.namespace.state_writers().any(|target| {
                inputs[..i]
                    .iter()
                    .any(|prior| prior.namespace.state_writers().any(|other| other == target))
            }) {
                return Err(Error::State(crate::state_bindings::Error::DuplicateWriter));
            }
        }
        let mut providers = Vec::new();
        // Initial choices already follow the contract's strictly increasing
        // target slots, so filtering them preserves the policy row order.
        for (instance, bound) in instances.iter().enumerate() {
            let initial = bound.initial();
            for choice in initial.choices() {
                let Some(Source::ServiceProvider { provided_interface }) =
                    choice.grant.map(|grant| grant.source)
                else {
                    continue;
                };
                let slot = SlotRef {
                    instance: instance as u16,
                    target_slot: choice.target_slot,
                };
                let policy = policies.get(providers.len()).ok_or(Error::Coverage)?;
                if policy.slot != slot {
                    return Err(Error::Coverage);
                }
                let contract = graph
                    .provided_contract(inputs[instance].root, provided_interface)
                    .map_err(Error::Dependency)?;
                if policy.candidates.len() != contract.operation_count()
                    || policy.limits.len() != contract.operation_count()
                {
                    return Err(Error::Policy(shared::interface_policy::Error::Coverage));
                }
                let mut effective = policy.candidates.to_vec();
                resolve_resources(&contract, policy.candidates, policy.limits, &mut effective)
                    .map_err(Error::Policy)?;
                providers.push(ResolvedProviderPolicy {
                    slot,
                    provided_interface,
                    candidates: policy.candidates.to_vec(),
                    limits: policy.limits.to_vec(),
                    effective,
                    clients: Vec::new(),
                });
            }
        }
        if providers.len() != policies.len() {
            return Err(Error::Coverage);
        }
        for (instance, bound) in instances.iter().enumerate() {
            let initial = bound.initial();
            // A slot may be shared by several code members. Its source and
            // policy are nevertheless connected only once, at this slot level.
            for client in initial.services().slots() {
                let selected = client.provider;
                let entry = graph
                    .provided_entry(selected.node, selected.provided_interface)
                    .map_err(Error::Dependency)?;
                let provider_instance = inputs
                    .iter()
                    .position(|input| {
                        input.root == selected.node
                            && u32::from(input.entry) == entry
                            && input.executable == selected.executable
                    })
                    .ok_or(Error::Provider)?;
                let slot = SlotRef {
                    instance: provider_instance as u16,
                    target_slot: selected.target_slot,
                };
                let index = providers
                    .binary_search_by_key(&slot, |provider| provider.slot)
                    .map_err(|_| Error::Provider)?;
                let provider = &mut providers[index];
                if provider.provided_interface != selected.provided_interface {
                    return Err(Error::Provider);
                }
                let contract = graph
                    .provided_contract(selected.node, selected.provided_interface)
                    .map_err(Error::Dependency)?;
                let mut effective = provider.effective.clone();
                intersect_provider_policy(
                    &contract,
                    &provider.effective,
                    &client.effective,
                    &mut effective,
                )
                .map_err(Error::Policy)?;
                provider.effective = effective;
                provider.clients.push(SlotRef {
                    instance: instance as u16,
                    target_slot: client.declaration.target_slot,
                });
            }
        }
        let roots: Vec<_> = declaration_order(&instances)
            .into_iter()
            .map(|i| inputs[usize::from(i)].root)
            .collect();
        let dependencies = graph.dependency_forest(&roots).map_err(Error::Dependency)?;
        Ok(Self {
            graph,
            instances,
            providers,
            dependencies,
        })
    }

    /// Retained inputs. Their per-client effective rules are preliminary demands;
    /// shared provider rules must be taken from `providers()`, not installed twice.
    pub fn instances(&self) -> &[NativeInstanceBindings<'a>] {
        &self.instances
    }
    pub fn providers(&self) -> &[ResolvedProviderPolicy] {
        &self.providers
    }

    /// Resolve a client already retained by this checked composition.
    pub(crate) fn boundary_provider(
        &self,
        client: SlotRef,
    ) -> (
        &ResolvedProviderPolicy,
        shared::interface_contract::InterfaceContract<'a>,
    ) {
        let provider = self
            .providers
            .iter()
            .find(|provider| provider.clients.contains(&client))
            .expect("checked client has a provider");
        let root = self.instances[usize::from(provider.slot.instance)]
            .initial()
            .services()
            .code()
            .members()[0]
            .node;
        let contract = self
            .graph
            .provided_contract(root, provider.provided_interface)
            .expect("checked provider has a complete interface contract");
        (provider, contract)
    }

    /// Declaration order for a complete table, distinct from rooted instance
    /// equivalence. Keys name selections; they do not mint identities or quotas.
    pub fn declaration_order(&self) -> Vec<u16> {
        declaration_order(&self.instances)
    }

    /// Same checked graph, anchored in declaration order. Keeps all selected
    /// package dependencies and cross-root sharing, including unused variants'
    /// choices. This is a dependency component, not the complete Assembly.
    pub fn dependency_forest(&self) -> &DependencyForest {
        &self.dependencies
    }

    pub(crate) fn graph(&self) -> &'a DependencyBindings<'a> {
        self.graph
    }

    /// Re-anchor the same checked package graph for a related Native subgraph.
    /// The caller supplies already checked Native instance references.
    pub(crate) fn dependency_forest_for(&self, instances: &[u16]) -> DependencyForest {
        let roots: Vec<_> = instances
            .iter()
            .map(|&i| {
                self.instances[usize::from(i)]
                    .initial()
                    .services()
                    .code()
                    .members()[0]
                    .node
            })
            .collect();
        self.graph
            .dependency_forest(&roots)
            .expect("checked Native roots")
    }
}

fn declaration_order(instances: &[NativeInstanceBindings<'_>]) -> Vec<u16> {
    let mut order: Vec<_> = (0..instances.len() as u16).collect();
    order.sort_unstable_by_key(|&i| {
        let deployment = instances[usize::from(i)].initial().deployment();
        (deployment.workspace, deployment.key)
    });
    order
}
