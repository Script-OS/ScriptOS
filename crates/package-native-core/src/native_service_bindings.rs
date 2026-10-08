//! Selected Native service uses bound to declared client slots and complete IPC policies.
//! These are assembly inputs, not source grants, installed policies or staged handles.
use crate::dependency_bindings::{DependencyBindings, NativeCodeClosure};
use alloc::{vec, vec::Vec};
use shared::entry_contract::{EntryContract, Purpose, Slot};
use shared::interface_policy::{resolve_resources, OperationResourceLimits};
use shared::invocation_policy::InvocationPolicyRuleProfile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceUseBinding {
    /// BFS code-member ordinal from the selected NativeCodeClosure, not a package node.
    pub member: u16,
    pub interface_id: [u64; 2],
    pub target_slot: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ServiceSlotPolicy<'a> {
    pub target_slot: u32,
    /// Explicit ServiceProvider target slot in the selected provider entry's contract.
    pub provider_slot: u32,
    pub candidates: &'a [InvocationPolicyRuleProfile],
    pub limits: &'a [OperationResourceLimits],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeServiceProvider {
    /// Internal dependency-graph reference, not a persistent instance identity.
    pub node: u16,
    pub provided_interface: u16,
    pub executable: u16,
    /// Provider-local receiving slot, not a runtime handle or authority to invoke.
    pub target_slot: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedServiceSlot {
    pub declaration: Slot,
    pub provider: NativeServiceProvider,
    pub provider_revision: [u8; 32],
    /// Preserve both inputs as well as their result for the complete assembly identity.
    pub candidates: Vec<InvocationPolicyRuleProfile>,
    pub limits: Vec<OperationResourceLimits>,
    pub effective: Vec<InvocationPolicyRuleProfile>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Dependency(crate::dependency_bindings::Error),
    Coverage,
    Slot,
    Interface,
    Provider,
    ProviderSlot,
    Policy(shared::interface_policy::Error),
}

pub struct NativeServiceBindings<'a> {
    contract: EntryContract<'a>,
    code: NativeCodeClosure,
    uses: Vec<ServiceUseBinding>,
    slots: Vec<ResolvedServiceSlot>,
}

impl<'a> NativeServiceBindings<'a> {
    /// Cover every selected use and declared ServiceClient slot, then resolve the
    /// whole interface operation set against explicit resource ceilings. Core,
    /// ServiceProvider and EntrySpecific grants are separate required assembly inputs.
    /// A shared slot still needs one authorized source grant at activation; this
    /// check cannot authenticate grantors, rights, lifetime, delegation or charge.
    pub fn check(
        graph: &DependencyBindings<'a>,
        root: u16,
        entry: u16,
        executable: u16,
        uses: &[ServiceUseBinding],
        policies: &[ServiceSlotPolicy<'_>],
    ) -> Result<Self, Error> {
        let code = graph
            .native_code_closure(root, entry, executable)
            .map_err(Error::Dependency)?;
        let contract = graph
            .entry_contract(root, entry)
            .map_err(Error::Dependency)?;
        let declarations: Vec<_> = (0..contract.slot_count())
            .filter_map(|i| contract.slot(i))
            .filter(|slot| slot.purpose == Purpose::ServiceClient)
            .collect();
        if uses.len() != code.services().len() || policies.len() != declarations.len() {
            return Err(Error::Coverage);
        }
        for (policy, slot) in policies.iter().zip(&declarations) {
            if policy.target_slot != slot.target_slot {
                return Err(Error::Slot);
            }
        }
        let mut providers = vec![None; declarations.len()];
        for (binding, selected) in uses.iter().zip(code.services()) {
            if binding.member != selected.member
                || binding.interface_id != selected.binding.interface_id
            {
                return Err(Error::Coverage);
            }
            let index = declarations
                .binary_search_by_key(&binding.target_slot, |slot| slot.target_slot)
                .map_err(|_| Error::Slot)?;
            let provider = NativeServiceProvider {
                node: selected.binding.provider,
                provided_interface: selected.binding.provided_interface,
                executable: selected.binding.executable,
                target_slot: policies[index].provider_slot,
            };
            if providers[index].is_some_and(|prior| prior != provider) {
                return Err(Error::Provider);
            }
            providers[index] = Some(provider);
        }
        let mut slots = Vec::with_capacity(declarations.len());
        for ((declaration, policy), provider) in
            declarations.into_iter().zip(policies).zip(providers)
        {
            let provider = provider.ok_or(Error::Coverage)?;
            let interface = graph
                .provided_contract(provider.node, provider.provided_interface)
                .map_err(Error::Dependency)?;
            let required = declaration.interface.ok_or(Error::Interface)?;
            if interface.interface_id() != required.interface_id
                || interface.revision() != required.interface_revision
                || interface.digest() != required.contract_digest
            {
                return Err(Error::Interface);
            }
            let provider_contract = graph
                .provided_entry_contract(provider.node, provider.provided_interface)
                .map_err(Error::Dependency)?;
            let receiving = (0..provider_contract.slot_count())
                .filter_map(|i| provider_contract.slot(i))
                .find(|slot| slot.target_slot == provider.target_slot)
                .ok_or(Error::ProviderSlot)?;
            if receiving.purpose != Purpose::ServiceProvider
                || receiving.interface != Some(required)
            {
                return Err(Error::ProviderSlot);
            }
            // Bound allocations by the already checked interface's operation count.
            if policy.candidates.len() != interface.operation_count()
                || policy.limits.len() != interface.operation_count()
            {
                return Err(Error::Policy(shared::interface_policy::Error::Coverage));
            }
            let mut effective = policy.candidates.to_vec();
            resolve_resources(&interface, policy.candidates, policy.limits, &mut effective)
                .map_err(Error::Policy)?;
            slots.push(ResolvedServiceSlot {
                declaration,
                provider,
                provider_revision: graph
                    .package_revision(provider.node)
                    .map_err(Error::Dependency)?,
                candidates: policy.candidates.to_vec(),
                limits: policy.limits.to_vec(),
                effective,
            });
        }
        Ok(Self {
            contract,
            code,
            uses: uses.to_vec(),
            slots,
        })
    }

    pub fn contract(&self) -> &EntryContract<'a> {
        &self.contract
    }
    pub fn code(&self) -> &NativeCodeClosure {
        &self.code
    }
    pub fn uses(&self) -> &[ServiceUseBinding] {
        &self.uses
    }
    pub fn slots(&self) -> &[ResolvedServiceSlot] {
        &self.slots
    }
}
