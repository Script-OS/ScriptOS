//! Checked host production of the immutable source selected for an ordinary boot.
//!
//! This joins the original dependency, namespace, capability, deployment and load-plan checks.
//! The returned source selection is machine input data; it does not authorize launch or make an
//! MM address space Ready.

use crate::bootstrap_catalog::{self, ActionSeed};
use crate::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput, ServiceBinding,
};
use crate::external_views::ExternalViews;
use crate::initial_capability_bindings::{
    Deployment, DeploymentRealm, GrantChoice, GrantLimits, GrantObject, GrantRef, SlotChoice,
    Source,
};
use crate::namespace_bindings::{
    ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, NamespaceProjection, TmpPolicy,
};
use crate::native_capability_bindings::{
    InstanceInput, NativeCapabilityBindings, ProviderPolicy, SlotRef,
};
use crate::native_deployment_bindings::{
    NativeAction, NativeDeploymentBindings, WorkspaceIsolation, WorkspacePolicy,
    WorkspaceSelectionProjection,
};
use crate::native_load_plan::NativeLoadPlan;
use crate::native_service_bindings::{ServiceSlotPolicy, ServiceUseBinding};
use crate::state_bindings::{self, StateBindings};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::environment_policy::EnvironmentPolicy;
use shared::interface_policy::OperationResourceLimits;
use shared::raw_store::RawStoreDomainId;
use shared::resource_policy::ResourceLimits;
use shared::startup_abi::EntryContractId;

/// A source projection tied to the exact Action and deployment that passed the original checkers.
pub struct CheckedBootNativeSource {
    bytes: Vec<u8>,
    selection: shared::boot_native_source::BootNativeSourceSelection,
    /// System-realm deployment facts parsed exactly once from `bytes` at construction.
    system_instances: Vec<(String, u16)>,
}

impl CheckedBootNativeSource {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub const fn selection(&self) -> shared::boot_native_source::BootNativeSourceSelection {
        self.selection
    }
    pub fn with_ordinary_bulk_windows(
        mut self,
        profiles: &[shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile],
    ) -> Result<Self, Error> {
        let source = WorkspaceSelectionProjection::parse(&self.bytes).map_err(Error::Import)?;
        if profiles
            .iter()
            .any(|profile| usize::from(profile.instance) >= source.local_instances().len())
        {
            return Err(Error::Action);
        }
        self.selection = self
            .selection
            .with_ordinary_bulk_windows(profiles)
            .map_err(Error::Source)?;
        Ok(self)
    }
    pub fn with_ordinary_memory_profiles(
        mut self,
        profiles: &[shared::boot_policy::MachineOrdinaryMemoryPolicyProfile],
    ) -> Result<Self, Error> {
        let source = WorkspaceSelectionProjection::parse(&self.bytes).map_err(Error::Import)?;
        if profiles
            .iter()
            .any(|profile| usize::from(profile.instance) >= source.local_instances().len())
        {
            return Err(Error::Action);
        }
        self.selection = self
            .selection
            .with_ordinary_memory_profiles(profiles)
            .map_err(Error::Source)?;
        Ok(self)
    }
    /// Locate the instance among the System deployments recorded at construction, never in
    /// input declaration order. The immutable source bytes were parsed once at construction.
    pub fn deployment_instance(&self, key: &str) -> Result<u16, Error> {
        self.system_instances
            .iter()
            .find(|(name, _)| name == key)
            .cloned()
            .map(|(_, instance)| instance)
            .ok_or(Error::Action)
    }
}

#[derive(Debug)]
pub enum Error {
    Graph(crate::dependency_bindings::Error),
    State(crate::state_bindings::Error),
    Namespace(crate::namespace_bindings::Error),
    Capabilities(crate::native_capability_bindings::Error),
    Import(crate::native_deployment_bindings::ImportError),
    Deployment(crate::native_deployment_bindings::Error),
    LoadPlan(crate::native_load_plan::Error),
    Source(shared::boot_native_source::Error),
    Action,
    Environment,
    Fixture,
    Catalog(bootstrap_catalog::Error),
}

/// Export one System deployment's already checked source for the machine input.
///
/// The action reference authenticates the source bytes against the checked owner projection;
/// `NativeLoadPlan` then verifies that the reference selects this actual deployment member.
/// The caller remains responsible for comparing the returned action, entry and resource fields
/// with independently approved machine values. The complete supplied composition is local
/// SYSTEM, and `packages` covers the source's canonical forest in revision order, scoped to
/// the owner with no User, state or external declarations. Its complete SOSNSEL2 ObjectId
/// is separate from the owner's SOSWSEL2 Action reference.
pub fn checked_system_source<'a>(
    deployment: &NativeDeploymentBindings<'a, '_>,
    owner: WorkspacePolicy<'a>,
    workspace_generation: u32,
    action_name: &str,
    domain: RawStoreDomainId,
    packages: &[state_bindings::PackageInput<'_>],
) -> Result<CheckedBootNativeSource, Error> {
    let reference = deployment
        .action_reference(owner, DeploymentRealm::System, action_name)
        .map_err(Error::Deployment)?;
    let bytes = deployment
        .workspace_selection_projection(owner)
        .map_err(Error::Deployment)?;
    let source = WorkspaceSelectionProjection::parse(&bytes).map_err(|_| Error::Fixture)?;
    if packages.len() != source.forest().node_count()
        || packages.iter().enumerate().any(|(index, package)| {
            package.workspace != owner.workspace
                || package.user.is_some()
                || shared::package_manifest::PackageManifest::parse(package.manifest)
                    .map(|m| m.revision_digest())
                    .ok()
                    != source.forest().node(index).map(|n| n.revision())
        })
    {
        return Err(Error::Fixture);
    }
    StateBindings::check(packages, &[]).map_err(|_| Error::Fixture)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Fixture)?;
    for instance in deployment.capabilities().instances() {
        let initial = instance.initial();
        let target = initial.deployment();
        if target.workspace != owner.workspace || target.realm != DeploymentRealm::System {
            return Err(Error::Fixture);
        }
        let namespace = NamespaceProjection::parse(initial.namespace_projection(), &external)
            .map_err(|_| Error::Fixture)?;
        if namespace.state_projection() != [0, 0] || namespace.has_external_bindings() {
            return Err(Error::Fixture);
        }
    }
    let plan = NativeLoadPlan::check_action_reference(deployment, owner, &bytes, reference)
        .map_err(Error::LoadPlan)?;
    if plan.target().workspace != owner.workspace || plan.target().realm != DeploymentRealm::System
    {
        return Err(Error::Action);
    }

    let action = deployment
        .actions()
        .iter()
        .find(|action| {
            if action.name != action_name {
                return false;
            }
            deployment
                .capabilities()
                .instances()
                .get(usize::from(action.instance))
                .is_some_and(|instance| {
                    let target = instance.initial().deployment();
                    target.workspace == owner.workspace && target.realm == DeploymentRealm::System
                })
        })
        .ok_or(Error::Action)?;
    let instance = deployment
        .capabilities()
        .instances()
        .get(usize::from(action.instance))
        .ok_or(Error::Action)?;
    let initial = instance.initial();
    let target = initial.deployment();
    if target.workspace != owner.workspace
        || target.realm != DeploymentRealm::System
        || target.key.is_empty()
        || instance.environment() != EnvironmentPolicy::NoEnvironment
    {
        return Err(Error::Action);
    }
    let entry = initial.services().contract();
    if entry.environment() != shared::entry_contract::EnvironmentMode::NoEnvironment {
        return Err(Error::Environment);
    }
    instance
        .environment()
        .check(entry)
        .map_err(|_| Error::Environment)?;

    let limits = *deployment
        .instances()
        .get(usize::from(action.instance))
        .ok_or(Error::Action)?;
    let selection = shared::boot_native_source::BootNativeSourceSelection::new(
        owner,
        workspace_generation,
        domain,
        bytes.len() as u64,
        reference,
        entry.id(),
        limits,
        shared::raw_store::raw_store_object_id(&deployment.selection_projection()),
    )
    .map_err(Error::Source)?;
    selection.check_source(&bytes).map_err(Error::Source)?;
    // The same parsed projection feeds the fixture checks above; record its System
    // deployments once so later lookups never re-parse or re-check the immutable bytes.
    let system_instances = source
        .local_instances()
        .iter()
        .enumerate()
        .filter(|(_, instance)| {
            instance.deployment.workspace == source.owner().workspace
                && instance.deployment.realm == DeploymentRealm::System
        })
        .filter_map(|(index, instance)| {
            u16::try_from(index)
                .ok()
                .map(|index| (instance.deployment.key.to_owned(), index))
        })
        .collect();
    Ok(CheckedBootNativeSource {
        bytes,
        selection,
        system_instances,
    })
}

/// Check the ordinary SYSTEM loader, Ready reporter and content consumer closure as one source.
/// Inputs are loader, reporter, consumer, its provider, UART, Terminal, Identity and
/// Credential, in that order. Content and service providers are graph nodes; only the
/// seven checked local deployments become Native instances.
/// Machine approval of the returned bytes is a separate, pre-ELF policy decision.
pub fn qemu_system_service_source<'a>(
    packages: &[PackageInput<'a>; 8],
    named_grants: &[shared::boot_native_source::NamedGrantSource],
    epoch: u64,
    keys: &[TrustedProvenanceKey],
) -> Result<(CheckedBootNativeSource, Vec<u8>), Error> {
    let graph = DependencyBindings::check(
        packages,
        &[ContentBinding {
            consumer: 2,
            slot: 9,
            provider: Some(ContentProvider {
                node: 3,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[
            ServiceBinding {
                consumer: 5,
                interface_id: shared::credential_service::INTERFACE_ID,
                provider: 7,
                provided_interface: 0,
                executable: 0,
            },
            ServiceBinding {
                consumer: 5,
                interface_id: shared::identity_service::INTERFACE_ID,
                provider: 6,
                provided_interface: 0,
                executable: 0,
            },
            ServiceBinding {
                consumer: 7,
                interface_id: shared::identity_service::INTERFACE_ID,
                provider: 6,
                provided_interface: 0,
                executable: 0,
            },
        ],
        epoch,
        keys,
    )
    .map_err(Error::Graph)?;
    if graph
        .entry_contract(0, 0)
        .map_err(Error::Graph)?
        .id()
        .bytes()
        != [0x78; 16]
        || graph
            .entry_contract(1, 0)
            .map_err(Error::Graph)?
            .id()
            .bytes()
            != [0x79; 16]
        || graph
            .entry_contract(2, 0)
            .map_err(Error::Graph)?
            .id()
            .bytes()
            != [0x77; 16]
        || graph.entry_contract(4, 0).map_err(Error::Graph)?.id()
            != shared::uart_driver::UART_ENTRY_CONTRACT_ID
        || graph.entry_contract(5, 0).map_err(Error::Graph)?.id()
            != shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID
        || graph.entry_contract(6, 0).map_err(Error::Graph)?.id()
            != shared::service_bindings::IDENTITY_ORDINARY_ENTRY_CONTRACT_ID
        || graph.entry_contract(7, 0).map_err(Error::Graph)?.id()
            != shared::service_bindings::CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID
    {
        return Err(Error::Action);
    }
    let catalog = bootstrap_catalog::build(
        &graph,
        &[
            ActionSeed {
                name: "app",
                node: 2,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "credential",
                node: 7,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "identity",
                node: 6,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "loader",
                node: 0,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "ready-reporter",
                node: 1,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "terminal",
                node: 5,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "uart",
                node: 4,
                entry: 0,
                executable: 0,
            },
        ],
    )
    .map_err(Error::Catalog)?;
    let states = StateBindings::check(
        &[
            state_bindings::PackageInput {
                manifest: packages[0].manifest,
                objects: packages[0].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[1].manifest,
                objects: packages[1].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[2].manifest,
                objects: packages[2].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[3].manifest,
                objects: packages[3].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[4].manifest,
                objects: packages[4].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[5].manifest,
                objects: packages[5].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[6].manifest,
                objects: packages[6].objects,
                workspace: 1,
                user: None,
            },
            state_bindings::PackageInput {
                manifest: packages[7].manifest,
                objects: packages[7].objects,
                workspace: 1,
                user: None,
            },
        ],
        &[],
    )
    .map_err(Error::State)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Fixture)?;
    let namespaces = [
        "service-loader",
        "ready-reporter",
        "app",
        "uart",
        "terminal",
        "identity",
        "credential",
    ]
    .map(|name| NamespaceInput {
        node: match name {
            "service-loader" => 0,
            "ready-reporter" => 1,
            "app" => 2,
            "uart" => 4,
            "terminal" => 5,
            "identity" => 6,
            _ => 7,
        },
        workspace: 1,
        user: None,
        deployment: name,
        actions: ActionView {
            assembler_deployment: "assembler",
            visibility: ActionVisibility::AllAuthorized,
        },
        tmp: TmpPolicy {
            max_bytes: 0,
            max_entries: 0,
        },
        aliases: &[],
        data: &[],
        mounts: &[],
    });
    let namespaces = namespaces.map(|input| {
        NamespaceBindings::check(&graph, &states, &external, input).map_err(Error::Namespace)
    });
    let [loader_namespace, ready_namespace, app_namespace, uart_namespace, terminal_namespace, identity_namespace, credential_namespace] =
        namespaces;
    let loader_namespace = loader_namespace?;
    let ready_namespace = ready_namespace?;
    let app_namespace = app_namespace?;
    let uart_namespace = uart_namespace?;
    let terminal_namespace = terminal_namespace?;
    let identity_namespace = identity_namespace?;
    let credential_namespace = credential_namespace?;
    let namespaces = [
        &loader_namespace,
        &ready_namespace,
        &app_namespace,
        &uart_namespace,
        &terminal_namespace,
        &identity_namespace,
        &credential_namespace,
    ];
    let choices = [
        SlotChoice {
            target_slot: 0,
            grant: Some(GrantChoice {
                source: Source::ProcessSelf,
                limits: GrantLimits {
                    rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        },
        SlotChoice {
            target_slot: 1,
            grant: Some(GrantChoice {
                source: Source::Namespace,
                limits: GrantLimits {
                    rights: shared::namespace::RIGHT_READ,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        },
    ];
    let mut loader_choices = choices;
    loader_choices[1].grant.as_mut().unwrap().limits.rights = shared::namespace::RIGHT_READ
        | shared::namespace::RIGHT_REPORT_HANDOFF
        | shared::namespace::RIGHT_LAUNCH_NODE
        | shared::namespace::RIGHT_STOP_NODE
        | shared::namespace::RIGHT_OBSERVE_NODE;
    let mut reporter_choices = choices;
    reporter_choices[1].grant.as_mut().unwrap().limits.rights =
        shared::namespace::RIGHT_READ | shared::namespace::RIGHT_REPORT_NODE_READY;
    let uart_specs = shared::uart_driver::initial_handle_specs();
    let uart_choices: Vec<_> = reporter_choices
        .iter()
        .copied()
        .chain(uart_specs.iter().map(|spec| SlotChoice {
            target_slot: spec.slot,
            grant: Some(GrantChoice {
                source: if spec.kind == shared::kernel_abi::HandleType::Clock
                    || spec.kind == shared::kernel_abi::HandleType::Endpoint
                {
                    let clock = spec.kind == shared::kernel_abi::HandleType::Clock;
                    Source::NamedGrant {
                        grant: crate::initial_capability_bindings::GrantRef {
                            workspace: 1,
                            deployment: "assembler",
                            grant: if clock {
                                shared::uart_driver::UART_CLOCK_GRANT
                            } else {
                                shared::uart_driver::UART_MM_GRANT
                            },
                        },
                        object: crate::initial_capability_bindings::GrantObject {
                            object: if clock {
                                shared::uart_driver::UART_CLOCK_GRANT
                            } else {
                                shared::uart_driver::UART_MM_GRANT
                            },
                            kind: spec.kind,
                            interface: if clock {
                                None
                            } else {
                                Some(shared::uart_driver::mm_interface())
                            },
                        },
                        mode: shared::kernel_abi::TransferMode::Move,
                    }
                } else {
                    Source::Caller {
                        mode: shared::kernel_abi::TransferMode::Move,
                    }
                },
                limits: GrantLimits {
                    rights: spec.rights,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        }))
        .collect();
    let terminal_specs = shared::terminal_service::initial_handle_specs();
    let mut terminal_choices: Vec<_> = reporter_choices
        .iter()
        .copied()
        .chain(terminal_specs.iter().map(|spec| SlotChoice {
            target_slot: spec.slot,
            grant: Some(GrantChoice {
                source: if spec.slot == 8 {
                    Source::ServiceProvider {
                        provided_interface: 0,
                    }
                } else if spec.slot == 7 {
                    Source::ServiceClient {
                        grant: GrantRef {
                            workspace: 1,
                            deployment: "identity",
                            grant: 3,
                        },
                    }
                } else if spec.slot == 6 {
                    Source::ServiceClient {
                        grant: GrantRef {
                            workspace: 1,
                            deployment: "credential",
                            grant: 7,
                        },
                    }
                } else if spec.kind == shared::kernel_abi::HandleType::Clock || spec.slot == 5 {
                    let clock = spec.kind == shared::kernel_abi::HandleType::Clock;
                    let grant = if clock {
                        shared::terminal_service::TERMINAL_CLOCK_GRANT
                    } else {
                        shared::system_boot::ASSEMBLER_ORDINARY_MEMORY_GRANT
                    };
                    Source::NamedGrant {
                        grant: crate::initial_capability_bindings::GrantRef {
                            workspace: 1,
                            deployment: "assembler",
                            grant,
                        },
                        object: crate::initial_capability_bindings::GrantObject {
                            object: grant,
                            kind: spec.kind,
                            interface: if clock {
                                None
                            } else {
                                Some(shared::service_bindings::mm_bulk_interface())
                            },
                        },
                        mode: shared::kernel_abi::TransferMode::Move,
                    }
                } else {
                    Source::Caller {
                        mode: shared::kernel_abi::TransferMode::Move,
                    }
                },
                limits: GrantLimits {
                    rights: spec.rights,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        }))
        .collect();
    terminal_choices[0].grant.as_mut().unwrap().limits.rights |=
        shared::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE;
    let identity_slots = shared::service_bindings::identity_entry_slots();
    let identity_choices = ordinary_service_choices(&reporter_choices, &identity_slots, true);
    let credential_slots = shared::service_bindings::credential_entry_slots();
    let credential_choices = ordinary_service_choices(&reporter_choices, &credential_slots, false);
    let identity_rules = &shared::system_boot::IDENTITY_INVOCATION_RULES;
    let identity_limits: Vec<_> = identity_rules.iter().map(operation_limits).collect();
    let identity_uses = [ServiceUseBinding {
        member: 0,
        interface_id: shared::identity_service::INTERFACE_ID,
        target_slot: 5,
    }];
    let identity_service_policy = [ServiceSlotPolicy {
        target_slot: 5,
        provider_slot: 3,
        candidates: identity_rules,
        limits: &identity_limits,
    }];
    let credential_rules = &shared::credential_service::INVOCATION_RULES;
    let credential_operation_limits: Vec<_> =
        credential_rules.iter().map(operation_limits).collect();
    let terminal_uses = [
        ServiceUseBinding {
            member: 0,
            interface_id: shared::credential_service::INTERFACE_ID,
            target_slot: 6,
        },
        ServiceUseBinding {
            member: 0,
            interface_id: shared::identity_service::INTERFACE_ID,
            target_slot: 7,
        },
    ];
    let terminal_service_policy = [
        ServiceSlotPolicy {
            target_slot: 6,
            provider_slot: 7,
            candidates: credential_rules,
            limits: &credential_operation_limits,
        },
        ServiceSlotPolicy {
            target_slot: 7,
            provider_slot: 3,
            candidates: identity_rules,
            limits: &identity_limits,
        },
    ];
    let terminal_rules = &shared::terminal_service::INVOCATION_RULES;
    let terminal_limits: Vec<_> = terminal_rules.iter().map(operation_limits).collect();
    let provider_policies = [
        ProviderPolicy {
            slot: SlotRef {
                instance: 4,
                target_slot: 8,
            },
            candidates: terminal_rules,
            limits: &terminal_limits,
        },
        ProviderPolicy {
            slot: SlotRef {
                instance: 5,
                target_slot: 3,
            },
            candidates: identity_rules,
            limits: &identity_limits,
        },
        ProviderPolicy {
            slot: SlotRef {
                instance: 6,
                target_slot: 7,
            },
            candidates: credential_rules,
            limits: &credential_operation_limits,
        },
    ];
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[
            InstanceInput {
                root: 0,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "service-loader",
                },
                namespace: namespaces[0],
                uses: &[],
                policies: &[],
                choices: &loader_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 1,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "ready-reporter",
                },
                namespace: namespaces[1],
                uses: &[],
                policies: &[],
                choices: &reporter_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 2,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "app",
                },
                namespace: namespaces[2],
                uses: &[],
                policies: &[],
                choices: &choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 4,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "uart",
                },
                namespace: namespaces[3],
                uses: &[],
                policies: &[],
                choices: &uart_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 5,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "terminal",
                },
                namespace: namespaces[4],
                uses: &terminal_uses,
                policies: &terminal_service_policy,
                choices: &terminal_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 6,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "identity",
                },
                namespace: namespaces[5],
                uses: &[],
                policies: &[],
                choices: &identity_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
            InstanceInput {
                root: 7,
                entry: 0,
                executable: 0,
                deployment: Deployment {
                    workspace: 1,
                    realm: DeploymentRealm::System,
                    key: "credential",
                },
                namespace: namespaces[6],
                uses: &identity_uses,
                policies: &identity_service_policy,
                choices: &credential_choices,
                environment: EnvironmentPolicy::NoEnvironment,
            },
        ],
        &provider_policies,
    )
    .map_err(Error::Capabilities)?;
    let owner = WorkspacePolicy {
        workspace: 1,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: ResourceLimits {
            period_ns: 1_000_000_000,
            cpu_time_ns: 1_000_000_000,
            io_bytes: 0,
            virtual_pages: 2048 + 16384 + 2,
            preserve_pages: 2048 + 16384,
            resident_pages: 2048 + 16384,
            io_queue_entries: 0,
            processes: 7,
            threads: 7,
            handle_entries: 64,
            inbound_invocations: 3,
        },
    };
    let instance_limits = ResourceLimits {
        period_ns: owner.limits.period_ns,
        cpu_time_ns: owner.limits.cpu_time_ns,
        io_bytes: 0,
        virtual_pages: 512,
        preserve_pages: 512,
        resident_pages: 512,
        io_queue_entries: 0,
        processes: 1,
        threads: 1,
        handle_entries: 16,
        inbound_invocations: 0,
    };
    let mut child_limits = instance_limits;
    child_limits.virtual_pages = 256;
    child_limits.preserve_pages = 256;
    child_limits.resident_pages = 256;
    let mut identity_limits = child_limits;
    identity_limits.inbound_invocations = 1;
    let mut terminal_instance_limits = child_limits;
    terminal_instance_limits.inbound_invocations = 1;
    let mut credential_limits = child_limits;
    credential_limits.virtual_pages += 16384 + 2;
    credential_limits.preserve_pages += 16384;
    credential_limits.resident_pages += 16384;
    credential_limits.inbound_invocations = 1;
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[owner],
        &[],
        &[
            instance_limits,
            child_limits,
            child_limits,
            child_limits,
            terminal_instance_limits,
            identity_limits,
            credential_limits,
        ],
        &[
            NativeAction {
                name: "app",
                instance: 2,
            },
            NativeAction {
                name: "credential",
                instance: 6,
            },
            NativeAction {
                name: "identity",
                instance: 5,
            },
            NativeAction {
                name: "loader",
                instance: 0,
            },
            NativeAction {
                name: "ready-reporter",
                instance: 1,
            },
            NativeAction {
                name: "terminal",
                instance: 4,
            },
            NativeAction {
                name: "uart",
                instance: 3,
            },
        ],
        &[],
    )
    .map_err(Error::Deployment)?;
    let bytes = deployment
        .workspace_selection_projection(owner)
        .map_err(Error::Deployment)?;
    let parsed = WorkspaceSelectionProjection::parse(&bytes).map_err(Error::Import)?;
    let mut scoped = Vec::new();
    let mut ordered_packages = Vec::new();
    for index in 0..parsed.forest().node_count() {
        let revision = parsed
            .forest()
            .node(index)
            .ok_or(Error::Fixture)?
            .revision();
        let package = packages
            .iter()
            .find(|package| {
                shared::package_manifest::PackageManifest::parse(package.manifest)
                    .is_ok_and(|manifest| manifest.revision_digest() == revision)
            })
            .ok_or(Error::Fixture)?;
        scoped.push(state_bindings::PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            workspace: 1,
            user: None,
        });
        ordered_packages.push(PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            provenance: package.provenance,
        });
    }
    let checked_graph =
        DependencyBindings::check_forest(parsed.forest(), &ordered_packages, epoch, keys)
            .map_err(Error::Graph)?;
    let checked_states = StateBindings::check(&scoped, &[]).map_err(Error::State)?;
    let mut checked_namespaces = Vec::new();
    for instance in parsed.local_instances() {
        checked_namespaces.push(
            NamespaceBindings::check(
                &checked_graph,
                &checked_states,
                &external,
                NamespaceInput {
                    node: instance.root,
                    workspace: 1,
                    user: None,
                    deployment: instance.deployment.key,
                    actions: ActionView {
                        assembler_deployment: "assembler",
                        visibility: ActionVisibility::AllAuthorized,
                    },
                    tmp: TmpPolicy {
                        max_bytes: 0,
                        max_entries: 0,
                    },
                    aliases: &[],
                    data: &[],
                    mounts: &[],
                },
            )
            .map_err(Error::Namespace)?,
        );
    }
    let checked_namespace_refs: Vec<_> = checked_namespaces.iter().collect();
    let mut source = parsed
        .with_checked_local(owner, &checked_graph, &checked_namespace_refs, |imported| {
            checked_system_source(
                imported,
                owner,
                1,
                "loader",
                RawStoreDomainId::new(4).unwrap(),
                &scoped,
            )
        })
        .map_err(Error::Import)??;
    source
        .selection
        .check_complete_selection(&deployment.selection_projection())
        .map_err(Error::Source)?;
    source.selection = source
        .selection
        .with_named_grants(named_grants)
        .map_err(Error::Source)?;
    Ok((source, catalog))
}

/// The fixed, user-independent NORMAL support deployment. Its Source approval is a later
/// machine decision; this reuses the original graph, namespace, capability and load-plan checks.
pub fn qemu_normal_support_source<'a>(
    packages: &[PackageInput<'a>; 2],
    named_grants: &[shared::boot_native_source::NamedGrantSource],
    epoch: u64,
    keys: &[TrustedProvenanceKey],
) -> Result<CheckedBootNativeSource, Error> {
    let graph = DependencyBindings::check(packages, &[], &[], epoch, keys).map_err(Error::Graph)?;
    let contracts = [
        shared::environment_service::ENTRY_ID,
        shared::vfs_service::ENTRY_ID,
    ];
    let names = ["environment", "vfs"];
    for (index, id) in contracts.iter().enumerate() {
        if graph
            .entry_contract(index as u16, 0)
            .map_err(Error::Graph)?
            .id()
            != *id
        {
            return Err(Error::Action);
        }
    }
    let scoped = packages
        .each_ref()
        .map(|package| state_bindings::PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            workspace: 2,
            user: None,
        });
    let states = StateBindings::check(&scoped, &[]).map_err(Error::State)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Fixture)?;
    let namespaces = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            NamespaceBindings::check(
                &graph,
                &states,
                &external,
                NamespaceInput {
                    node: index as u16,
                    workspace: 2,
                    user: None,
                    deployment: name,
                    actions: ActionView {
                        assembler_deployment: "assembler",
                        visibility: ActionVisibility::AllAuthorized,
                    },
                    tmp: TmpPolicy {
                        max_bytes: 0,
                        max_entries: 0,
                    },
                    aliases: &[],
                    data: &[],
                    mounts: &[],
                },
            )
            .map_err(Error::Namespace)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let lease = shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS;
    let slots = [
        shared::environment_service::entry_slots(),
        shared::vfs_service::entry_slots(),
    ];
    let choices: Vec<Vec<_>> = slots
        .iter()
        .map(|slots| {
            let mut choices = vec![
                SlotChoice {
                    target_slot: 0,
                    grant: Some(GrantChoice {
                        source: Source::ProcessSelf,
                        limits: GrantLimits {
                            rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                                | shared::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE,
                            operation_budget: 1,
                            max_lease_ticks: lease,
                            delegation_depth: 0,
                        },
                    }),
                },
                SlotChoice {
                    target_slot: 1,
                    grant: Some(GrantChoice {
                        source: Source::Namespace,
                        limits: GrantLimits {
                            rights: shared::namespace::RIGHT_READ
                                | shared::namespace::RIGHT_REPORT_NODE_READY,
                            operation_budget: 1,
                            max_lease_ticks: lease,
                            delegation_depth: 0,
                        },
                    }),
                },
            ];
            for slot in slots.iter().skip(2) {
                let provider = slot.target_slot == 3;
                let grant = match slot.target_slot {
                    2 => 1,
                    4 => 3,
                    _ => 2,
                };
                choices.push(SlotChoice {
                    target_slot: slot.target_slot,
                    grant: Some(GrantChoice {
                        source: if provider {
                            Source::ServiceProvider {
                                provided_interface: 0,
                            }
                        } else {
                            Source::NamedGrant {
                                grant: GrantRef {
                                    workspace: 2,
                                    deployment: "assembler",
                                    grant,
                                },
                                object: GrantObject {
                                    object: grant,
                                    kind: slot.kind,
                                    interface: slot.interface,
                                },
                                mode: shared::kernel_abi::TransferMode::Move,
                            }
                        },
                        limits: GrantLimits {
                            rights: if provider {
                                shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                    | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE
                            } else if slot.target_slot == 2 {
                                shared::kernel_abi::CLOCK_RIGHT_READ_NOW
                            } else {
                                shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                            },
                            operation_budget: 1,
                            max_lease_ticks: lease,
                            delegation_depth: 0,
                        },
                    }),
                });
            }
            choices
        })
        .collect();
    let environment_limits: Vec<_> = shared::environment_service::RULES
        .iter()
        .map(operation_limits)
        .collect();
    let vfs_limits: Vec<_> = shared::vfs_service::RULES
        .iter()
        .map(operation_limits)
        .collect();
    let providers = [
        ProviderPolicy {
            slot: SlotRef {
                instance: 0,
                target_slot: 3,
            },
            candidates: &shared::environment_service::RULES,
            limits: &environment_limits,
        },
        ProviderPolicy {
            slot: SlotRef {
                instance: 1,
                target_slot: 3,
            },
            candidates: &shared::vfs_service::RULES,
            limits: &vfs_limits,
        },
    ];
    let instances: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, name)| InstanceInput {
            root: index as u16,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: 2,
                realm: DeploymentRealm::System,
                key: name,
            },
            namespace: &namespaces[index],
            uses: &[],
            policies: &[],
            choices: &choices[index],
            environment: EnvironmentPolicy::NoEnvironment,
        })
        .collect();
    let capabilities = NativeCapabilityBindings::check(&graph, &instances, &providers)
        .map_err(Error::Capabilities)?;
    let limits = shared::resource_policy::ResourceLimits {
        period_ns: 1_000_000_000,
        cpu_time_ns: 1_000_000_000,
        io_bytes: 16 * 1024 * 1024,
        virtual_pages: 256,
        preserve_pages: 256,
        resident_pages: 256,
        io_queue_entries: 2,
        processes: 1,
        threads: 1,
        handle_entries: 16,
        inbound_invocations: 2,
    };
    // gen212 VFS: 120 LOAD pages + 4 stack + 1 startup, 2 stack guards;
    // its original 2MiB NativeHeap reserves 512 payload pages and 2 guards.
    // The MM ordinary layout charges all initial Resident pages as Preserve.
    let vfs_memory = shared::resource_policy::ResourceLimits {
        virtual_pages: 641,
        preserve_pages: 637,
        resident_pages: 637,
        ..limits
    };
    let owner_limits = shared::resource_policy::ResourceLimits {
        io_bytes: 32 * 1024 * 1024,
        virtual_pages: 897,
        preserve_pages: 893,
        resident_pages: 893,
        io_queue_entries: 4,
        processes: 2,
        threads: 2,
        handle_entries: 32,
        inbound_invocations: 4,
        ..limits
    };
    let owner = WorkspacePolicy {
        workspace: 2,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: owner_limits,
    };
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[owner],
        &[],
        &[limits, vfs_memory],
        &[
            NativeAction {
                name: "environment",
                instance: 0,
            },
            NativeAction {
                name: "vfs",
                instance: 1,
            },
        ],
        &[],
    )
    .map_err(Error::Deployment)?;
    let mut source = checked_system_source(
        &deployment,
        owner,
        1,
        "environment",
        RawStoreDomainId::new(6).unwrap(),
        &scoped,
    )?;
    source.selection = source
        .selection
        .with_named_grants(named_grants)
        .map_err(Error::Source)?;
    Ok(source)
}

/// One package catalog for the same independently checked SYSTEM and NORMAL Sources.
/// Package identities are user-independent; each Source keeps its own workspace projection.
pub fn qemu_machine_service_catalog<'a>(
    packages: &[PackageInput<'a>; 14],
    epoch: u64,
    keys: &[TrustedProvenanceKey],
) -> Result<Vec<u8>, Error> {
    // A dependency belongs to an instance's graph node, not globally to its PackageRevision.
    // The last node reuses the consumer bytes with a different direct provider binding.
    let nodes: [PackageInput<'_>; 15] = core::array::from_fn(|index| {
        let package = &packages[if index < 14 { index } else { 2 }];
        PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            provenance: package.provenance,
        }
    });
    let graph = DependencyBindings::check(
        &nodes,
        &[
            ContentBinding {
                consumer: 2,
                slot: 9,
                provider: Some(ContentProvider {
                    node: 3,
                    export: 0,
                    executable: Some(0),
                }),
            },
            ContentBinding {
                consumer: 14,
                slot: 9,
                provider: Some(ContentProvider {
                    node: 13,
                    export: 0,
                    executable: Some(0),
                }),
            },
        ],
        &[
            ServiceBinding {
                consumer: 5,
                interface_id: shared::credential_service::INTERFACE_ID,
                provider: 7,
                provided_interface: 0,
                executable: 0,
            },
            ServiceBinding {
                consumer: 5,
                interface_id: shared::identity_service::INTERFACE_ID,
                provider: 6,
                provided_interface: 0,
                executable: 0,
            },
            ServiceBinding {
                consumer: 7,
                interface_id: shared::identity_service::INTERFACE_ID,
                provider: 6,
                provided_interface: 0,
                executable: 0,
            },
        ],
        epoch,
        keys,
    )
    .map_err(Error::Graph)?;
    bootstrap_catalog::build(
        &graph,
        &[
            ActionSeed {
                name: "app",
                node: 2,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "app-v2",
                node: 14,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "cat",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "cp",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "credential",
                node: 7,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "env",
                node: 12,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "environment",
                node: 8,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "identity",
                node: 6,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "ln",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "loader",
                node: 0,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "ls",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "mkdir",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "mv",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "ready-reporter",
                node: 1,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "rm",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "shell",
                node: 10,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "terminal",
                node: 5,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "touch",
                node: 11,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "uart",
                node: 4,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "vfs",
                node: 9,
                entry: 0,
                executable: 0,
            },
            ActionSeed {
                name: "write",
                node: 11,
                entry: 0,
                executable: 0,
            },
        ],
    )
    .map_err(Error::Catalog)
}

fn ordinary_service_choices<const N: usize>(
    base: &[SlotChoice<'static>],
    slots: &[shared::entry_contract::Slot; N],
    identity: bool,
) -> Vec<SlotChoice<'static>> {
    use shared::kernel_abi::{TransferMode, ENDPOINT_RIGHT_INVOKE};

    let mut choices = base.to_vec();
    choices[0].grant.as_mut().unwrap().limits.rights |=
        shared::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE;
    for slot in slots.iter().skip(2) {
        let provider = slot.purpose == shared::entry_contract::Purpose::ServiceProvider;
        let source = if provider {
            Source::ServiceProvider {
                provided_interface: 0,
            }
        } else if !identity && slot.target_slot == 5 {
            Source::ServiceClient {
                grant: GrantRef {
                    workspace: 1,
                    deployment: "identity",
                    grant: 3,
                },
            }
        } else {
            let grant = if slot.kind == shared::kernel_abi::HandleType::Clock {
                shared::system_boot::ASSEMBLER_ORDINARY_CLOCK_GRANT
            } else if slot.target_slot == if identity { 4 } else { 3 } {
                shared::system_boot::ASSEMBLER_ORDINARY_RAW_GRANT
            } else if slot.target_slot == if identity { 5 } else { 4 } {
                shared::system_boot::ASSEMBLER_ORDINARY_MEMORY_GRANT
            } else {
                shared::system_boot::ASSEMBLER_ORDINARY_ENTROPY_GRANT
            };
            Source::NamedGrant {
                grant: GrantRef {
                    workspace: 1,
                    deployment: "assembler",
                    grant,
                },
                object: GrantObject {
                    object: grant,
                    kind: slot.kind,
                    interface: slot.interface,
                },
                mode: TransferMode::Move,
            }
        };
        let rights = if provider {
            shared::system_boot::IDENTITY_PROVIDER_RIGHTS
        } else if slot.kind == shared::kernel_abi::HandleType::Clock {
            shared::system_boot::ASSEMBLER_CLOCK_RIGHTS
        } else {
            ENDPOINT_RIGHT_INVOKE
        };
        choices.push(SlotChoice {
            target_slot: slot.target_slot,
            grant: Some(GrantChoice {
                source,
                limits: GrantLimits {
                    rights,
                    operation_budget: if !identity && slot.target_slot == 6 {
                        shared::system_boot::ENTROPY_RANDOM_MAX_OPERATION_UNITS
                    } else {
                        1
                    },
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        });
    }
    choices
}

fn operation_limits(
    rule: &shared::invocation_policy::InvocationPolicyRuleProfile,
) -> OperationResourceLimits {
    let decision = rule.decision;
    OperationResourceLimits {
        operation: rule.operation,
        mode: rule.mode,
        call_kind: rule.call_kind,
        maximum_call_ticks: decision.maximum_call_ticks,
        maximum_reservation: decision.reservation,
        per_origin_outstanding_limit: decision.per_origin_outstanding_limit,
        per_origin_budget_limit: decision.per_origin_budget_limit,
        maximum_delegation_depth: decision.maximum_delegation_depth,
    }
}

macro_rules! content {
    ($name:literal) => {
        include_bytes!(concat!("../tests/fixtures/native-content/", $name)).as_slice()
    };
}
macro_rules! evidence {
    ($name:literal) => {
        include_bytes!(concat!("../tests/fixtures/native-provenance/", $name)).as_slice()
    };
}

const CONTRACT: &[u8] = content!("answer.contract");
const PACKAGES: [PackageInput<'static>; 3] = [
    PackageInput {
        manifest: content!("consumer.manifest"),
        objects: &[
            CONTRACT,
            content!("consumer.elf"),
            content!("consumer.entry-contract"),
        ],
        provenance: evidence!("consumer.provenance"),
    },
    PackageInput {
        manifest: content!("provider1.manifest"),
        objects: &[CONTRACT, content!("provider1.elf")],
        provenance: evidence!("provider1.provenance"),
    },
    PackageInput {
        manifest: content!("provider2.manifest"),
        objects: &[CONTRACT, content!("provider2.elf")],
        provenance: evidence!("provider2.provenance"),
    },
];

/// Compose and check the existing signed native-content/provenance fixture as a System source.
/// This is a deterministic offline fixture producer, not an approval table or runtime launcher.
pub fn qemu_system_source_fixture() -> Result<CheckedBootNativeSource, Error> {
    let trusted = trusted_key()?;
    let edge = ContentBinding {
        consumer: 0,
        slot: 9,
        provider: Some(ContentProvider {
            node: 1,
            export: 0,
            executable: Some(0),
        }),
    };
    let graph = DependencyBindings::check(&PACKAGES, &[edge], &[], 1, &[trusted])
        .map_err(|_| Error::Fixture)?;
    let state_inputs: Vec<_> = PACKAGES
        .iter()
        .map(|package| state_bindings::PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            workspace: 1,
            user: None,
        })
        .collect();
    let states = StateBindings::check(&state_inputs, &[]).map_err(|_| Error::Fixture)?;
    let external = ExternalViews::check(&[]).map_err(|_| Error::Fixture)?;
    let namespace_input = NamespaceInput {
        node: 0,
        workspace: 1,
        user: None,
        deployment: "app",
        actions: ActionView {
            assembler_deployment: "assembler",
            visibility: ActionVisibility::AllAuthorized,
        },
        tmp: TmpPolicy {
            max_bytes: 0,
            max_entries: 0,
        },
        aliases: &[],
        data: &[],
        mounts: &[],
    };
    let namespace = NamespaceBindings::check(&graph, &states, &external, namespace_input)
        .map_err(|_| Error::Fixture)?;
    let choices = [
        SlotChoice {
            target_slot: 0,
            grant: Some(GrantChoice {
                source: Source::ProcessSelf,
                limits: GrantLimits {
                    rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        },
        SlotChoice {
            target_slot: 1,
            grant: Some(GrantChoice {
                source: Source::Namespace,
                limits: GrantLimits {
                    rights: shared::namespace::RIGHT_READ,
                    operation_budget: 1,
                    max_lease_ticks: shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
                    delegation_depth: 0,
                },
            }),
        },
    ];
    let uses: [ServiceUseBinding; 0] = [];
    let policies: [ServiceSlotPolicy<'_>; 0] = [];
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[InstanceInput {
            root: 0,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: 1,
                realm: DeploymentRealm::System,
                key: "app",
            },
            namespace: &namespace,
            uses: &uses,
            policies: &policies,
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        }],
        &[],
    )
    .map_err(|_| Error::Fixture)?;
    let limits = fixture_limits();
    let workspace = WorkspacePolicy {
        workspace: 1,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits,
    };
    let actions = [NativeAction {
        name: "run",
        instance: 0,
    }];
    let deployment =
        NativeDeploymentBindings::check(&capabilities, &[workspace], &[], &[limits], &actions, &[])
            .map_err(|_| Error::Fixture)?;
    let domain = RawStoreDomainId::new(4).ok_or(Error::Fixture)?;
    // This producer's complete Native declaration set is independently local:
    // the original composition above contains the sole System instance and no
    // other workspace participants. Reconstruct the actual exported source
    // before using it in the machine input; absence of remote rows alone would
    // not establish that participant coverage.
    let bytes = deployment
        .workspace_selection_projection(workspace)
        .map_err(Error::Deployment)?;
    let parsed = WorkspaceSelectionProjection::parse(&bytes).map_err(|_| Error::Fixture)?;
    let mut scoped = Vec::new();
    for index in 0..parsed.forest().node_count() {
        let revision = parsed
            .forest()
            .node(index)
            .ok_or(Error::Fixture)?
            .revision();
        let package = PACKAGES
            .iter()
            .find(|p| {
                shared::package_manifest::PackageManifest::parse(p.manifest)
                    .is_ok_and(|m| m.revision_digest() == revision)
            })
            .ok_or(Error::Fixture)?;
        scoped.push(state_bindings::PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            workspace: workspace.workspace,
            user: None,
        });
    }
    let source = WorkspaceSelectionProjection::parse(&bytes)
        .map_err(|_| Error::Fixture)?
        .with_checked_local(workspace, &graph, &[&namespace], |imported| {
            checked_system_source(imported, workspace, 1, "run", domain, &scoped)
        })
        .map_err(|_| Error::Fixture)??;
    source
        .selection
        .check_complete_selection(&deployment.selection_projection())
        .map_err(Error::Source)?;
    if source.selection.workspace() != 1
        || source.selection.workspace_generation() != 1
        || source.selection.domain() != domain
        || source.selection.entry_contract() != fixture_entry_contract(&capabilities)?
        || source.selection.limits() != limits
    {
        return Err(Error::Fixture);
    }
    Ok(source)
}

fn fixture_entry_contract(
    capabilities: &NativeCapabilityBindings<'_>,
) -> Result<EntryContractId, Error> {
    capabilities
        .instances()
        .first()
        .map(|instance| instance.initial().services().contract().id())
        .ok_or(Error::Fixture)
}

fn trusted_key() -> Result<TrustedProvenanceKey, Error> {
    let public: [u8; 32] = evidence!("builder.pub")
        .try_into()
        .map_err(|_| Error::Fixture)?;
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).ok_or(Error::Fixture)
}

const fn fixture_limits() -> ResourceLimits {
    ResourceLimits {
        period_ns: 1_000,
        cpu_time_ns: 1_000,
        io_bytes: 0,
        virtual_pages: 8,
        preserve_pages: 8,
        resident_pages: 8,
        io_queue_entries: 0,
        processes: 1,
        threads: 1,
        handle_entries: 5,
        inbound_invocations: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qemu_system_fixture_is_checked_and_preserves_package_inputs() {
        let fixture = qemu_system_source_fixture().unwrap();
        assert_eq!(fixture.selection().entry_contract().bytes(), [0x77; 16]);
        let source = &fixture;
        assert_eq!(&source.bytes[..8], b"SOSWSEL2");
        assert_eq!(source.selection.workspace(), 1);
        assert_eq!(source.selection.workspace_generation(), 1);
        assert_eq!(source.selection.domain().raw(), 4);
        assert_eq!(source.selection.action().realm, DeploymentRealm::System);
        assert_eq!(source.selection.action().name, "run");
        assert_eq!(source.selection.source_bytes(), source.bytes.len() as u64);
        source.selection.check_source(&source.bytes).unwrap();

        assert_eq!(PACKAGES.len(), 3);
    }
}
