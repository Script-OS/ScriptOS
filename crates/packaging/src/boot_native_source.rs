//! Checked host production of the immutable source selected for an ordinary boot.
//!
//! This joins the original dependency, namespace, capability, deployment and load-plan checks.
//! The returned source selection is machine input data; it does not authorize launch or make an
//! MM address space Ready.

use crate::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use crate::external_views::ExternalViews;
use crate::initial_capability_bindings::{
    Deployment, DeploymentRealm, GrantChoice, GrantLimits, SlotChoice, Source,
};
use crate::namespace_bindings::{
    ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, NamespaceProjection, TmpPolicy,
};
use crate::native_capability_bindings::{InstanceInput, NativeCapabilityBindings};
use crate::native_deployment_bindings::{
    NativeAction, NativeDeploymentBindings, WorkspaceIsolation, WorkspacePolicy,
    WorkspaceSelectionProjection,
};
use crate::native_load_plan::NativeLoadPlan;
use crate::native_service_bindings::{ServiceSlotPolicy, ServiceUseBinding};
use crate::state_bindings::{self, StateBindings};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::environment_policy::EnvironmentPolicy;
use shared::raw_store::RawStoreDomainId;
use shared::resource_policy::ResourceLimits;
use shared::startup_abi::EntryContractId;

/// A source projection tied to the exact Action and deployment that passed the original checkers.
pub struct CheckedBootNativeSource {
    bytes: Vec<u8>,
    selection: shared::boot_native_source::BootNativeSourceSelection,
}

impl CheckedBootNativeSource {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub const fn selection(&self) -> shared::boot_native_source::BootNativeSourceSelection {
        self.selection
    }
}

#[derive(Debug)]
pub enum Error {
    Deployment(crate::native_deployment_bindings::Error),
    LoadPlan(crate::native_load_plan::Error),
    Source(shared::boot_native_source::Error),
    Action,
    Environment,
    Fixture,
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
    Ok(CheckedBootNativeSource { bytes, selection })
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
                    max_lease_ticks: shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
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
                    max_lease_ticks: shared::system_boot::ASSEMBLER_CALL_DEADLINE_TICKS,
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
        assert_eq!(
            fixture.selection(),
            crate::qemu_virt_m1_c3::m1_system_native_source_selection()
        );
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
