//! Complete initial-slot source choices for an ordinary Native assembly.
//! This joins static inputs; it authenticates no grant and stages no handles.
use crate::dependency_bindings::DependencyBindings;
use crate::namespace_bindings::NamespaceBindings;
use crate::native_service_bindings::{NativeServiceBindings, ServiceSlotPolicy, ServiceUseBinding};
use shared::entry_contract::{Presence, Purpose, Slot};
use shared::kernel_abi::{
    HandleType, InvokeMode, TransferMode, ENDPOINT_RIGHT_INVOKE, ENDPOINT_RIGHT_RECEIVE,
    ENDPOINT_RIGHT_SEND, ENDPOINT_RIGHT_WAIT_RECEIVE, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
};
use shared::package_service_requirements::ServiceRequirement;

/// Persistent subject choice, not evidence of machine authority or admission.
/// SYSTEM uses the workspace resource parent; User uses its selected User parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeploymentRealm {
    System,
    User(u64),
}

impl DeploymentRealm {
    /// Namespace/state domain only. Absence of User bindings proves no authority.
    pub fn user(self) -> Option<u64> {
        match self {
            Self::System => None,
            Self::User(user) => Some(user),
        }
    }

    pub(crate) fn is_well_formed(self) -> bool {
        !matches!(self, Self::User(0))
    }

    pub(crate) fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::System => out.push(1),
            Self::User(user) => {
                out.push(2);
                out.extend_from_slice(&user.to_le_bytes());
            }
        }
    }

    pub(crate) fn decode(input: &mut &[u8]) -> Option<Self> {
        let (realm, length) = match *input.first()? {
            1 => (Self::System, 1),
            2 => {
                let user = u64::from_le_bytes(input.get(1..9)?.try_into().ok()?);
                if user == 0 {
                    return None;
                }
                (Self::User(user), 9)
            }
            _ => return None,
        };
        *input = &input[length..];
        Some(realm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deployment<'a> {
    pub workspace: u64,
    pub realm: DeploymentRealm,
    /// Unique declaration key within a workspace, independent of realm.
    pub key: &'a str,
}

/// Stable source-owned name. Neither number is a live object/handle generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantRef<'a> {
    pub workspace: u64,
    pub deployment: &'a str,
    pub grant: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantObject {
    pub object: u64,
    pub kind: HandleType,
    pub interface: Option<ServiceRequirement>,
}

/// Requested ceilings, not a current grant or provider policy. Unknown rights
/// and object-specific operation units still require the typed producer's check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantLimits {
    pub rights: u64,
    pub operation_budget: u64,
    pub max_lease_ticks: u64,
    pub delegation_depth: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source<'a> {
    ProcessSelf,
    Namespace,
    /// The provider/receiving slot comes only from the checked service binding.
    ServiceClient {
        grant: GrantRef<'a>,
    },
    ServiceProvider {
        provided_interface: u16,
    },
    /// The launch caller explicitly supplies this target slot's source handle.
    Caller {
        mode: TransferMode,
    },
    NamedGrant {
        grant: GrantRef<'a>,
        object: GrantObject,
        mode: TransferMode,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantChoice<'a> {
    pub source: Source<'a>,
    pub limits: GrantLimits,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotChoice<'a> {
    pub target_slot: u32,
    /// An explicit disabled Optional slot. Required slots cannot be disabled.
    pub grant: Option<GrantChoice<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Domain,
    Coverage,
    Slot,
    Source,
    Interface,
    Transfer,
    Limits,
    Dependency(crate::dependency_bindings::Error),
    Namespace(crate::namespace_bindings::Error),
    Service(crate::native_service_bindings::Error),
}

pub struct InitialCapabilityBindings<'a> {
    deployment: Deployment<'a>,
    services: NativeServiceBindings<'a>,
    choices: Vec<SlotChoice<'a>>,
    namespace: Vec<u8>,
    related_namespace: Vec<u8>,
}
impl<'a> InitialCapabilityBindings<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn check(
        graph: &DependencyBindings<'a>,
        root: u16,
        entry: u16,
        executable: u16,
        deployment: Deployment<'a>,
        namespace: &NamespaceBindings<'_>,
        uses: &[ServiceUseBinding],
        policies: &[ServiceSlotPolicy<'_>],
        choices: &[SlotChoice<'a>],
    ) -> Result<Self, Error> {
        if deployment.workspace == 0
            || !deployment.realm.is_well_formed()
            || !crate::external_views::valid_key(deployment.key)
        {
            return Err(Error::Domain);
        }
        namespace
            .check_initial_source(
                graph,
                root,
                deployment.workspace,
                deployment.realm.user(),
                deployment.key,
            )
            .map_err(Error::Namespace)?;
        let services = NativeServiceBindings::check(graph, root, entry, executable, uses, policies)
            .map_err(Error::Service)?;
        let contract = services.contract();
        if choices.len() != contract.slot_count() {
            return Err(Error::Coverage);
        }
        for (index, choice) in choices.iter().enumerate() {
            let slot = contract.slot(index).ok_or(Error::Slot)?;
            if choice.target_slot != slot.target_slot {
                return Err(Error::Slot);
            }
            let Some(grant) = choice.grant else {
                if slot.presence == Presence::Required {
                    return Err(Error::Coverage);
                }
                continue;
            };
            if grant.limits.max_lease_ticks == 0 {
                return Err(Error::Limits);
            }
            match (slot.purpose, grant.source) {
                (Purpose::ProcessSelf, Source::ProcessSelf) => {
                    if grant.limits.rights != PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                        || grant.limits.operation_budget == 0
                        || grant.limits.delegation_depth != 0
                    {
                        return Err(Error::Limits);
                    }
                }
                (Purpose::Namespace, Source::Namespace) => {}
                (Purpose::ServiceClient, Source::ServiceClient { grant: source }) => {
                    check_grant_ref(source)?;
                    // NativeServiceBindings already covers every ServiceClient
                    // declaration and its exact provider/interface/receiving slot.
                    let bound = services
                        .slots()
                        .iter()
                        .find(|bound| bound.declaration.target_slot == slot.target_slot)
                        .ok_or(Error::Coverage)?;
                    let mut required = 0;
                    for rule in &bound.effective {
                        required |= match rule.mode {
                            InvokeMode::Start => ENDPOINT_RIGHT_INVOKE,
                            InvokeMode::Send => ENDPOINT_RIGHT_SEND,
                            _ => return Err(Error::Interface),
                        };
                        if rule.decision.operation_units > grant.limits.operation_budget {
                            return Err(Error::Limits);
                        }
                    }
                    if grant.limits.rights & required != required
                        || grant.limits.rights & !(ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND) != 0
                        || grant.limits.operation_budget == 0
                    {
                        return Err(Error::Limits);
                    }
                }
                (Purpose::ServiceProvider, Source::ServiceProvider { provided_interface }) => {
                    if grant.limits.rights & ENDPOINT_RIGHT_RECEIVE == 0
                        || grant.limits.rights
                            & !(ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE)
                            != 0
                        || grant.limits.operation_budget == 0
                    {
                        return Err(Error::Limits);
                    }
                    if graph
                        .provided_entry(root, provided_interface)
                        .map_err(Error::Dependency)?
                        != u32::from(entry)
                    {
                        return Err(Error::Source);
                    }
                    let interface = graph
                        .provided_contract(root, provided_interface)
                        .map_err(Error::Dependency)?;
                    if slot.interface
                        != Some(ServiceRequirement {
                            interface_id: interface.interface_id(),
                            interface_revision: interface.revision(),
                            contract_digest: interface.digest(),
                        })
                    {
                        return Err(Error::Interface);
                    }
                }
                (
                    Purpose::StandardInput
                    | Purpose::StandardOutput
                    | Purpose::StandardError
                    | Purpose::WorkingDirectory
                    | Purpose::EntrySpecific,
                    source,
                ) => {
                    match source {
                        Source::Caller { mode } => check_transfer(slot, mode)?,
                        Source::NamedGrant {
                            grant,
                            object,
                            mode,
                        } => {
                            check_grant_ref(grant)?;
                            if object.object == 0 || object.kind != slot.kind {
                                return Err(Error::Source);
                            }
                            if object.interface != slot.interface {
                                return Err(Error::Interface);
                            }
                            // A StartPermit is a one-shot runtime operation, not
                            // an object that a saved grant name can recreate.
                            if slot.kind == HandleType::StartPermit {
                                return Err(Error::Transfer);
                            }
                            check_transfer(slot, mode)?;
                        }
                        _ => return Err(Error::Source),
                    }
                }
                _ => return Err(Error::Source),
            }
        }
        Ok(Self {
            deployment,
            services,
            choices: choices.to_vec(),
            namespace: namespace.namespace_projection(),
            related_namespace: namespace.related_projection(),
        })
    }

    pub fn deployment(&self) -> Deployment<'a> {
        self.deployment
    }
    pub fn services(&self) -> &NativeServiceBindings<'a> {
        &self.services
    }
    pub fn choices(&self) -> &[SlotChoice<'a>] {
        &self.choices
    }
    pub fn namespace_projection(&self) -> &[u8] {
        &self.namespace
    }
    pub fn related_namespace_projection(&self) -> &[u8] {
        &self.related_namespace
    }
}

fn check_grant_ref(grant: GrantRef<'_>) -> Result<(), Error> {
    if grant.workspace == 0
        || grant.grant == 0
        || !crate::external_views::valid_key(grant.deployment)
    {
        return Err(Error::Source);
    }
    Ok(())
}
fn check_transfer(slot: Slot, mode: TransferMode) -> Result<(), Error> {
    if !matches!(mode, TransferMode::Move | TransferMode::Delegate)
        || matches!(
            slot.kind,
            HandleType::BootMemoryHandoff | HandleType::MemoryControl | HandleType::AuditStream
        )
        || (slot.kind == HandleType::StartPermit && mode != TransferMode::Move)
    {
        return Err(Error::Transfer);
    }
    Ok(())
}
