use crate::dependency_bindings::DependencyForest;
use crate::initial_capability_bindings::{GrantChoice, GrantLimits, GrantRef, Source};
use crate::native_capability_bindings::{NativeCapabilityBindings, SlotRef};
use crate::native_deployment_bindings::{
    Error, NativeDeploymentBindings, WorkspaceIsolation, WorkspacePolicy,
};
use alloc::{vec, vec::Vec};
use shared::environment_policy::EnvironmentPolicy;
use shared::interface_policy::OperationResourceLimits;
use shared::invocation_policy::{
    encode_invocation_policy_rule, InvocationBudgetProfile, InvocationPolicyRuleProfile,
};
use shared::package_service_requirements::ServiceRequirement;

pub(crate) fn encode(bindings: &NativeDeploymentBindings<'_, '_>) -> Vec<u8> {
    let declaration = bindings.capabilities().declaration_order();
    let forest = bindings.capabilities().dependency_forest();
    project(bindings, &declaration, forest, false)
}

pub(crate) fn related(
    bindings: &NativeDeploymentBindings<'_, '_>,
    root: u16,
) -> Result<Vec<u8>, crate::native_deployment_bindings::Error> {
    let capabilities = bindings.capabilities();
    let order = related_order(capabilities, root)?;
    let forest = capabilities.dependency_forest_for(&order);
    Ok(project(bindings, &order, &forest, true))
}

pub(crate) fn related_order(
    capabilities: &NativeCapabilityBindings<'_>,
    root: u16,
) -> Result<Vec<u16>, crate::native_deployment_bindings::Error> {
    if usize::from(root) >= capabilities.instances().len() {
        return Err(crate::native_deployment_bindings::Error::Reference);
    }
    let mut order = vec![root];
    extend_providers(capabilities, &mut order);
    Ok(order)
}

fn extend_providers(capabilities: &NativeCapabilityBindings<'_>, order: &mut Vec<u16>) {
    let mut cursor = 0;
    while cursor < order.len() {
        let instance = order[cursor];
        let bound = &capabilities.instances()[usize::from(instance)];
        for slot in bound.initial().services().slots() {
            let client = SlotRef {
                instance,
                target_slot: slot.declaration.target_slot,
            };
            let provider = provider_instance(capabilities, client);
            if !order.contains(&provider) {
                order.push(provider);
            }
        }
        cursor += 1;
    }
}

pub(crate) fn workspace(
    bindings: &NativeDeploymentBindings<'_, '_>,
    owner: WorkspacePolicy<'_>,
) -> Result<Vec<u8>, Error> {
    if owner.workspace == 0 {
        return Err(Error::Reference);
    }
    if !crate::external_views::valid_key(owner.assembler_deployment) {
        return Err(Error::Assembler);
    }
    if !owner.limits.is_well_formed() {
        return Err(Error::Limits);
    }
    if bindings
        .workspaces()
        .iter()
        .any(|row| row.workspace == owner.workspace && *row != owner)
    {
        return Err(Error::WorkspacePolicy);
    }
    let capabilities = bindings.capabilities();
    let mut declaration: Vec<_> = capabilities
        .declaration_order()
        .into_iter()
        .filter(|&index| {
            capabilities.instances()[usize::from(index)]
                .initial()
                .deployment()
                .workspace
                == owner.workspace
        })
        .collect();
    extend_providers(capabilities, &mut declaration);
    let forest = capabilities.dependency_forest_for(&declaration);
    Ok(project_mode(
        bindings,
        &declaration,
        &forest,
        Projection::Workspace(owner),
    ))
}

fn provider_instance(capabilities: &NativeCapabilityBindings<'_>, client: SlotRef) -> u16 {
    capabilities
        .providers()
        .iter()
        .find(|provider| provider.clients.contains(&client))
        .map(|provider| provider.slot.instance)
        .expect("checked client has a provider")
}

pub(crate) fn project(
    bindings: &NativeDeploymentBindings<'_, '_>,
    declaration: &[u16],
    forest: &DependencyForest,
    related: bool,
) -> Vec<u8> {
    project_mode(
        bindings,
        declaration,
        forest,
        if related {
            Projection::Related
        } else {
            Projection::Window
        },
    )
}

#[derive(Clone, Copy)]
enum Projection<'a> {
    Window,
    Related,
    Workspace(WorkspacePolicy<'a>),
}

fn project_mode(
    bindings: &NativeDeploymentBindings<'_, '_>,
    declaration: &[u16],
    forest: &DependencyForest,
    mode: Projection<'_>,
) -> Vec<u8> {
    let full_window = matches!(mode, Projection::Window);
    let related = matches!(mode, Projection::Related);
    let owner = match mode {
        Projection::Workspace(owner) => Some(owner),
        _ => None,
    };
    let mut out = Vec::new();
    out.extend_from_slice(match mode {
        Projection::Window => b"SOSNSEL2",
        Projection::Related => b"SOSNREL2",
        Projection::Workspace(_) => b"SOSWSEL2",
    });
    if let Some(owner) = owner {
        workspace_policy(&mut out, owner);
        count(
            &mut out,
            declaration
                .iter()
                .filter(|&&index| {
                    bindings.capabilities().instances()[usize::from(index)]
                        .initial()
                        .deployment()
                        .workspace
                        == owner.workspace
                })
                .count(),
        );
    }
    blob(&mut out, forest.as_bytes());

    let native = bindings.capabilities().instances();
    let domains = |workspace: u64, user: Option<u64>| {
        full_window
            || declaration.iter().any(|&original| {
                let deployment = native[usize::from(original)].initial().deployment();
                deployment.workspace == workspace
                    && user.map_or(true, |u| deployment.realm.user() == Some(u))
            })
    };
    let workspace_rows: Vec<_> = bindings
        .workspaces()
        .iter()
        .filter(|row| {
            domains(row.workspace, None)
                && owner.map_or(true, |owner| owner.workspace != row.workspace)
        })
        .collect();
    count(&mut out, workspace_rows.len());
    for row in workspace_rows {
        workspace_policy(&mut out, *row);
    }
    count(
        &mut out,
        bindings
            .users()
            .iter()
            .filter(|row| domains(row.workspace, Some(row.user)))
            .count(),
    );
    for row in bindings
        .users()
        .iter()
        .filter(|row| domains(row.workspace, Some(row.user)))
    {
        u64v(&mut out, row.workspace);
        u64v(&mut out, row.user);
        resource(&mut out, row.limits);
    }

    let capabilities = bindings.capabilities();
    let mut canonical = vec![u16::MAX; native.len()];
    for (index, &original) in declaration.iter().enumerate() {
        canonical[usize::from(original)] = index as u16;
    }
    count(&mut out, declaration.len());
    for &original in declaration {
        let instance = &native[usize::from(original)];
        let deployment = instance.initial().deployment();
        u64v(&mut out, deployment.workspace);
        let mut encoded_realm = [0; 9];
        let length = deployment
            .realm
            .encode_into(&mut encoded_realm)
            .expect("checked realm");
        out.extend_from_slice(&encoded_realm[..length]);
        if !related {
            blob(&mut out, deployment.key.as_bytes());
        }
        resource(&mut out, bindings.instances()[usize::from(original)]);
        let code = instance.initial().services().code();
        let root_ordinal = code
            .members()
            .first()
            .and_then(|member| forest.node_ordinal(member.node))
            .expect("checked Native root belongs to the dependency forest");
        out.extend_from_slice(&root_ordinal.to_le_bytes());
        blob(&mut out, &code.code_projection());
        count(&mut out, code.members().len());
        for member in code.members() {
            let ordinal = forest
                .node_ordinal(member.node)
                .expect("checked code member belongs to the dependency forest");
            out.extend_from_slice(&ordinal.to_le_bytes());
        }
        if !full_window && owner.map_or(true, |owner| deployment.workspace != owner.workspace) {
            blob(&mut out, instance.initial().related_namespace_projection());
        } else {
            blob(&mut out, instance.initial().namespace_projection());
        }
        encode_environment(&mut out, instance.environment());
        count(&mut out, instance.initial().choices().len());
        for choice in instance.initial().choices() {
            out.extend_from_slice(&choice.target_slot.to_le_bytes());
            match choice.grant {
                None => out.push(0),
                Some(grant) => {
                    out.push(1);
                    encode_grant(&mut out, grant);
                }
            }
        }
        let services = instance.initial().services();
        count(&mut out, services.uses().len());
        for use_binding in services.uses() {
            out.extend_from_slice(&use_binding.member.to_le_bytes());
            out.extend_from_slice(&use_binding.interface_id[0].to_le_bytes());
            out.extend_from_slice(&use_binding.interface_id[1].to_le_bytes());
            out.extend_from_slice(&use_binding.target_slot.to_le_bytes());
        }
        count(&mut out, services.slots().len());
        for slot in services.slots() {
            out.extend_from_slice(&slot.declaration.target_slot.to_le_bytes());
            if !full_window {
                let client = SlotRef {
                    instance: original,
                    target_slot: slot.declaration.target_slot,
                };
                let provider = provider_instance(capabilities, client);
                let related_ordinal = canonical[usize::from(provider)];
                assert_ne!(related_ordinal, u16::MAX);
                out.extend_from_slice(&related_ordinal.to_le_bytes());
            }
            let provider = forest
                .node_ordinal(slot.provider.node)
                .expect("checked provider belongs to the dependency forest");
            out.extend_from_slice(&provider.to_le_bytes());
            out.extend_from_slice(&slot.provider.provided_interface.to_le_bytes());
            out.extend_from_slice(&slot.provider.executable.to_le_bytes());
            out.extend_from_slice(&slot.provider.target_slot.to_le_bytes());
            encode_policy_group(&mut out, &slot.candidates, &slot.limits, &slot.effective);
            let client = SlotRef {
                instance: original,
                target_slot: slot.declaration.target_slot,
            };
            if let Some(boundary) = bindings
                .boundaries()
                .iter()
                .find(|boundary| boundary.client == client)
            {
                out.push(1);
                encode_grant_ref(&mut out, boundary.gateway);
                encode_policy_group(
                    &mut out,
                    &boundary.candidates,
                    &boundary.limits,
                    &boundary.effective,
                );
            } else {
                out.push(0);
            }
        }
    }
    let mut providers: Vec<_> = capabilities
        .providers()
        .iter()
        .filter(|provider| {
            full_window || canonical[usize::from(provider.slot.instance)] != u16::MAX
        })
        .collect();
    providers.sort_unstable_by_key(|provider| {
        (
            canonical[usize::from(provider.slot.instance)],
            provider.slot.target_slot,
        )
    });
    count(&mut out, providers.len());
    for provider in providers {
        out.extend_from_slice(&canonical[usize::from(provider.slot.instance)].to_le_bytes());
        out.extend_from_slice(&provider.slot.target_slot.to_le_bytes());
        out.extend_from_slice(&provider.provided_interface.to_le_bytes());
        encode_policy_group(
            &mut out,
            &provider.candidates,
            &provider.limits,
            &provider.effective,
        );
        if !full_window {
            continue;
        }
        let mut clients = provider.clients.clone();
        clients.sort_unstable_by_key(|client| {
            (canonical[usize::from(client.instance)], client.target_slot)
        });
        count(&mut out, clients.len());
        for client in clients {
            out.extend_from_slice(&canonical[usize::from(client.instance)].to_le_bytes());
            out.extend_from_slice(&client.target_slot.to_le_bytes());
        }
    }
    if !related {
        let actions: Vec<_> = bindings
            .actions()
            .iter()
            .filter(|action| {
                owner.map_or(true, |owner| {
                    native[usize::from(action.instance)]
                        .initial()
                        .deployment()
                        .workspace
                        == owner.workspace
                })
            })
            .collect();
        count(&mut out, actions.len());
        for action in actions {
            blob(&mut out, action.name.as_bytes());
            out.extend_from_slice(&canonical[usize::from(action.instance)].to_le_bytes());
        }
    }
    out
}

fn count(out: &mut Vec<u8>, value: usize) {
    out.extend_from_slice(&(value as u32).to_le_bytes());
}

fn workspace_policy(out: &mut Vec<u8>, row: WorkspacePolicy<'_>) {
    u64v(out, row.workspace);
    out.push(match row.isolation {
        WorkspaceIsolation::VirtualMachine => 1,
        WorkspaceIsolation::TrustedSandbox => 2,
    });
    blob(out, row.assembler_deployment.as_bytes());
    resource(out, row.limits);
}

fn u64v(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn blob(out: &mut Vec<u8>, value: &[u8]) {
    u64v(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn resource(out: &mut Vec<u8>, value: shared::resource_policy::ResourceLimits) {
    for part in [
        value.period_ns,
        value.cpu_time_ns,
        value.io_bytes,
        value.virtual_pages,
        value.preserve_pages,
        value.resident_pages,
        value.io_queue_entries,
        value.processes,
        value.threads,
        value.handle_entries,
        value.inbound_invocations,
    ] {
        u64v(out, part);
    }
}

fn encode_environment(out: &mut Vec<u8>, environment: EnvironmentPolicy<'_>) {
    match environment {
        EnvironmentPolicy::NoEnvironment => out.push(0),
        EnvironmentPolicy::CallerView {
            visible_keys,
            maximum_block_bytes,
        } => {
            out.push(1);
            out.extend_from_slice(&maximum_block_bytes.to_le_bytes());
            count(out, visible_keys.len());
            for key in visible_keys {
                blob(out, key.as_bytes());
            }
        }
    }
}

fn encode_grant(out: &mut Vec<u8>, grant: GrantChoice<'_>) {
    match grant.source {
        Source::ProcessSelf => out.push(1),
        Source::Namespace => out.push(2),
        Source::ServiceClient { grant } => {
            out.push(3);
            encode_grant_ref(out, grant);
        }
        Source::ServiceProvider { provided_interface } => {
            out.push(4);
            out.extend_from_slice(&provided_interface.to_le_bytes());
        }
        Source::Caller { mode } => {
            out.push(5);
            out.push(mode as u8);
        }
        Source::NamedGrant {
            grant: source,
            object,
            mode,
        } => {
            out.push(6);
            encode_grant_ref(out, source);
            u64v(out, object.object);
            out.extend_from_slice(&(object.kind as u16).to_le_bytes());
            match object.interface {
                None => out.push(0),
                Some(interface) => {
                    out.push(1);
                    encode_service_requirement(out, interface);
                }
            }
            out.push(mode as u8);
        }
    }
    encode_grant_limits(out, grant.limits);
}

fn encode_grant_ref(out: &mut Vec<u8>, grant: GrantRef<'_>) {
    u64v(out, grant.workspace);
    blob(out, grant.deployment.as_bytes());
    u64v(out, grant.grant);
}

fn encode_service_requirement(out: &mut Vec<u8>, requirement: ServiceRequirement) {
    u64v(out, requirement.interface_id[0]);
    u64v(out, requirement.interface_id[1]);
    out.extend_from_slice(&requirement.interface_revision.to_le_bytes());
    out.extend_from_slice(&requirement.contract_digest);
}

fn encode_grant_limits(out: &mut Vec<u8>, limits: GrantLimits) {
    u64v(out, limits.rights);
    u64v(out, limits.operation_budget);
    u64v(out, limits.max_lease_ticks);
    out.push(limits.delegation_depth);
}

fn encode_policy_group(
    out: &mut Vec<u8>,
    candidates: &[InvocationPolicyRuleProfile],
    limits: &[OperationResourceLimits],
    effective: &[InvocationPolicyRuleProfile],
) {
    count(out, candidates.len());
    for ((candidate, limit), effective) in candidates.iter().zip(limits).zip(effective) {
        let encoded = encode_invocation_policy_rule(*candidate).expect("checked policy");
        out.extend_from_slice(&encoded);
        encode_operation_limits(out, *limit);
        let encoded = encode_invocation_policy_rule(*effective).expect("checked policy");
        out.extend_from_slice(&encoded);
    }
}

fn encode_operation_limits(out: &mut Vec<u8>, limits: OperationResourceLimits) {
    out.extend_from_slice(&limits.operation.0.to_le_bytes());
    out.push(limits.mode as u8);
    out.push(limits.call_kind as u8);
    u64v(out, limits.maximum_call_ticks);
    encode_budget(out, limits.maximum_reservation);
    out.extend_from_slice(&limits.per_origin_outstanding_limit.to_le_bytes());
    encode_budget(out, limits.per_origin_budget_limit);
    out.push(limits.maximum_delegation_depth);
}

fn encode_budget(out: &mut Vec<u8>, budget: InvocationBudgetProfile) {
    u64v(out, budget.cpu_ticks);
    u64v(out, budget.resident_pages);
    u64v(out, budget.io_bytes);
    u64v(out, budget.io_queue_entries);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::initial_capability_bindings::GrantObject;
    use shared::kernel_abi::{HandleType, TransferMode};

    #[test]
    fn grant_codec_named_with_interface_uses_explicit_canonical_bytes() {
        let digest = [0xa5; 32];
        let grant = GrantChoice {
            source: Source::NamedGrant {
                grant: GrantRef {
                    workspace: 0x0102_0304_0506_0708,
                    deployment: "source",
                    grant: 0x1112_1314_1516_1718,
                },
                object: GrantObject {
                    object: 0x2122_2324_2526_2728,
                    kind: HandleType::Endpoint,
                    interface: Some(ServiceRequirement {
                        interface_id: [0x3132_3334_3536_3738, 0x4142_4344_4546_4748],
                        interface_revision: 0x5152_5354,
                        contract_digest: digest,
                    }),
                },
                mode: TransferMode::Delegate,
            },
            limits: GrantLimits {
                rights: 0x6162_6364_6566_6768,
                operation_budget: 0x7172_7374_7576_7778,
                max_lease_ticks: 0x8182_8384_8586_8788,
                delegation_depth: 9,
            },
        };

        let actual = {
            let mut bytes = Vec::new();
            encode_grant(&mut bytes, grant);
            bytes
        };
        let mut expected = vec![6];
        expected.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        expected.extend_from_slice(&6u64.to_le_bytes());
        expected.extend_from_slice(b"source");
        expected.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        expected.extend_from_slice(&0x2122_2324_2526_2728u64.to_le_bytes());
        expected.extend_from_slice(&(HandleType::Endpoint as u16).to_le_bytes());
        expected.push(1);
        expected.extend_from_slice(&0x3132_3334_3536_3738u64.to_le_bytes());
        expected.extend_from_slice(&0x4142_4344_4546_4748u64.to_le_bytes());
        expected.extend_from_slice(&0x5152_5354u32.to_le_bytes());
        expected.extend_from_slice(&digest);
        expected.push(TransferMode::Delegate as u8);
        expected.extend_from_slice(&0x6162_6364_6566_6768u64.to_le_bytes());
        expected.extend_from_slice(&0x7172_7374_7576_7778u64.to_le_bytes());
        expected.extend_from_slice(&0x8182_8384_8586_8788u64.to_le_bytes());
        expected.push(9);

        assert_eq!(actual, expected);
    }

    #[test]
    fn grant_codec_named_without_interface_and_caller_modes_are_explicit() {
        let limits = GrantLimits {
            rights: 0x0102_0304_0506_0708,
            operation_budget: 0x1112_1314_1516_1718,
            max_lease_ticks: 0x2122_2324_2526_2728,
            delegation_depth: 3,
        };
        let named = GrantChoice {
            source: Source::NamedGrant {
                grant: GrantRef {
                    workspace: 9,
                    deployment: "g",
                    grant: 10,
                },
                object: GrantObject {
                    object: 11,
                    kind: HandleType::File,
                    interface: None,
                },
                mode: TransferMode::Move,
            },
            limits,
        };
        let caller_move = GrantChoice {
            source: Source::Caller {
                mode: TransferMode::Move,
            },
            limits,
        };
        let caller_delegate = GrantChoice {
            source: Source::Caller {
                mode: TransferMode::Delegate,
            },
            limits,
        };

        let encode = |grant| {
            let mut bytes = Vec::new();
            encode_grant(&mut bytes, grant);
            bytes
        };
        let mut expected_named = vec![6];
        expected_named.extend_from_slice(&9u64.to_le_bytes());
        expected_named.extend_from_slice(&1u64.to_le_bytes());
        expected_named.push(b'g');
        expected_named.extend_from_slice(&10u64.to_le_bytes());
        expected_named.extend_from_slice(&11u64.to_le_bytes());
        expected_named.extend_from_slice(&(HandleType::File as u16).to_le_bytes());
        expected_named.push(0);
        expected_named.push(TransferMode::Move as u8);
        expected_named.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        expected_named.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        expected_named.extend_from_slice(&0x2122_2324_2526_2728u64.to_le_bytes());
        expected_named.push(3);

        let mut expected_caller = vec![5, TransferMode::Move as u8];
        expected_caller.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        expected_caller.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        expected_caller.extend_from_slice(&0x2122_2324_2526_2728u64.to_le_bytes());
        expected_caller.push(3);
        let mut expected_delegate = expected_caller.clone();
        expected_delegate[1] = TransferMode::Delegate as u8;

        assert_eq!(encode(named), expected_named);
        assert_eq!(encode(caller_move), expected_caller);
        assert_eq!(encode(caller_delegate), expected_delegate);
    }
}
