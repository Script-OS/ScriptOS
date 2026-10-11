//! Static correspondence of checked declarations and their shared subgraphs.
//! This produces local index pairs, never a runtime reuse or admission permit.
use crate::native_deployment_bindings::{NativeDeploymentBindings, NativeInstanceMatch};
use crate::native_selection::{project, related_order};
use alloc::{string::String, vec::Vec};

/// Owned, complete static correspondence facts from checked declarations. This lets the
/// original assembler retain its choices after checker borrows end. It is not a runtime
/// instance, admission or reuse permit, and has no unchecked-byte importer.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeCorrespondenceProjection {
    instances: Vec<InstanceProjection>,
}

#[derive(Debug, PartialEq, Eq)]
struct InstanceProjection {
    index: u16,
    workspace: u64,
    realm: crate::initial_capability_bindings::DeploymentRealm,
    key: String,
    related: Vec<u8>,
    order: Vec<u16>,
    nodes: Vec<u16>,
}

impl NativeCorrespondenceProjection {
    pub(crate) fn from_checked(bindings: &NativeDeploymentBindings<'_, '_>) -> Self {
        let capabilities = bindings.capabilities();
        let instances = capabilities
            .declaration_order()
            .into_iter()
            .map(|index| {
                let deployment = capabilities.instances()[usize::from(index)]
                    .initial()
                    .deployment();
                let order = related_order(capabilities, index)
                    .expect("checked Native root has a related order");
                let forest = capabilities.dependency_forest_for(&order);
                InstanceProjection {
                    index,
                    workspace: deployment.workspace,
                    realm: deployment.realm,
                    key: String::from(deployment.key),
                    related: project(bindings, &order, &forest, true),
                    nodes: forest.original_nodes().to_vec(),
                    order,
                }
            })
            .collect();
        Self { instances }
    }

    pub fn indices(&self) -> impl Iterator<Item = u16> + '_ {
        self.instances.iter().map(|instance| instance.index)
    }

    pub fn deployment(
        &self,
        index: u16,
    ) -> Option<crate::initial_capability_bindings::Deployment<'_>> {
        self.instances
            .iter()
            .find(|instance| instance.index == index)
            .map(|instance| crate::initial_capability_bindings::Deployment {
                workspace: instance.workspace,
                realm: instance.realm,
                key: &instance.key,
            })
    }

    /// Original complete related and sharing checks. This alone does not authorize reuse.
    pub fn correspondence(&self, previous: &Self) -> Vec<NativeInstanceMatch> {
        self.correspondence_with(previous, |_| true)
    }

    /// Apply the original owner's current authorization/object/lease check before the
    /// original graph-wide pruning. Losing a provider also loses dependent matches.
    pub fn correspondence_with(
        &self,
        previous: &Self,
        mut reusable: impl FnMut(NativeInstanceMatch) -> bool,
    ) -> Vec<NativeInstanceMatch> {
        let mut candidates = Vec::new();
        for current in &self.instances {
            let Some(previous) = previous.instances.iter().find(|instance| {
                (instance.workspace, instance.key.as_str())
                    == (current.workspace, current.key.as_str())
            }) else {
                continue;
            };
            if current.related != previous.related {
                continue;
            }
            candidates.push(Candidate {
                previous: previous.index,
                current: current.index,
                previous_order: previous.order.clone(),
                current_order: current.order.clone(),
                previous_nodes: previous.nodes.clone(),
                current_nodes: current.nodes.clone(),
                eligible: reusable(NativeInstanceMatch {
                    previous: previous.index,
                    current: current.index,
                }),
            });
        }
        settle(candidates)
    }
}

struct Candidate {
    previous: u16,
    current: u16,
    previous_order: Vec<u16>,
    current_order: Vec<u16>,
    previous_nodes: Vec<u16>,
    current_nodes: Vec<u16>,
    eligible: bool,
}

pub(crate) fn correspondence(
    previous: &NativeDeploymentBindings<'_, '_>,
    current: &NativeDeploymentBindings<'_, '_>,
) -> Vec<NativeInstanceMatch> {
    correspondence_for_indices(previous, current, None)
}

/// Correspondence restricted to the union of the current roots' forward
/// Native/provider closures. Unrelated declarations and their package sharing
/// witnesses are excluded from this evidence window.
pub(crate) fn correspondence_for_roots(
    previous: &NativeDeploymentBindings<'_, '_>,
    current: &NativeDeploymentBindings<'_, '_>,
    roots: &[u16],
) -> Result<Vec<NativeInstanceMatch>, crate::native_deployment_bindings::Error> {
    if roots.is_empty() {
        return Ok(Vec::new());
    }
    let capabilities = current.capabilities();
    let mut union = Vec::new();
    for &root in roots {
        for instance in related_order(capabilities, root)? {
            if !union.contains(&instance) {
                union.push(instance);
            }
        }
    }
    Ok(correspondence_for_indices(previous, current, Some(&union)))
}

fn correspondence_for_indices(
    previous: &NativeDeploymentBindings<'_, '_>,
    current: &NativeDeploymentBindings<'_, '_>,
    allowed_current: Option<&[u16]>,
) -> Vec<NativeInstanceMatch> {
    let previous_capabilities = previous.capabilities();
    let current_capabilities = current.capabilities();
    let previous_declaration = previous_capabilities.declaration_order();
    let current_declaration = current_capabilities.declaration_order();
    let mut candidates = Vec::new();

    for &current_index in &current_declaration {
        if allowed_current.is_some_and(|allowed| !allowed.contains(&current_index)) {
            continue;
        }
        let current_deployment = current_capabilities.instances()[usize::from(current_index)]
            .initial()
            .deployment();
        let Some(previous_index) = previous_declaration.iter().copied().find(|&index| {
            let deployment = previous_capabilities.instances()[usize::from(index)]
                .initial()
                .deployment();
            (deployment.workspace, deployment.key)
                == (current_deployment.workspace, current_deployment.key)
        }) else {
            continue;
        };
        let current_order = related_order(current_capabilities, current_index)
            .expect("checked current Native root has a related order");
        let previous_order = related_order(previous_capabilities, previous_index)
            .expect("checked previous Native root has a related order");
        let current_forest = current_capabilities.dependency_forest_for(&current_order);
        let previous_forest = previous_capabilities.dependency_forest_for(&previous_order);
        if project(current, &current_order, &current_forest, true)
            != project(previous, &previous_order, &previous_forest, true)
        {
            continue;
        }
        candidates.push(Candidate {
            previous: previous_index,
            current: current_index,
            previous_order,
            current_order,
            previous_nodes: previous_forest.original_nodes().to_vec(),
            current_nodes: current_forest.original_nodes().to_vec(),
            eligible: true,
        });
    }

    settle(candidates)
}

fn settle(mut candidates: Vec<Candidate>) -> Vec<NativeInstanceMatch> {
    // First exclude unmatched Native dependencies. Only that settled set may
    // participate in cross-root sharing conflicts; then propagate lost matches.
    prune_native(&mut candidates);
    prune_package_conflicts(&mut candidates);
    prune_native(&mut candidates);

    candidates
        .into_iter()
        .filter(|candidate| candidate.eligible)
        .map(|candidate| NativeInstanceMatch {
            previous: candidate.previous,
            current: candidate.current,
        })
        .collect()
}

fn prune_native(candidates: &mut [Candidate]) {
    loop {
        let snapshot: Vec<_> = candidates
            .iter()
            .map(|candidate| candidate.eligible)
            .collect();
        let invalid: Vec<_> = (0..candidates.len())
            .filter(|&index| snapshot[index] && !witness_roots_match(candidates, index, &snapshot))
            .collect();
        if invalid.is_empty() {
            break;
        }
        for index in invalid {
            candidates[index].eligible = false;
        }
    }
}

fn prune_package_conflicts(candidates: &mut [Candidate]) {
    // Every conflict is evaluated against the same set. Removing one root must
    // not hide its other conflicts and privilege a later declaration.
    let snapshot: Vec<_> = candidates
        .iter()
        .map(|candidate| candidate.eligible)
        .collect();
    for left in 0..candidates.len() {
        if !snapshot[left] {
            continue;
        }
        for right in (left + 1)..candidates.len() {
            if snapshot[right] && witnesses_conflict(&candidates[left], &candidates[right]) {
                candidates[left].eligible = false;
                candidates[right].eligible = false;
            }
        }
    }
}

fn witness_roots_match(candidates: &[Candidate], index: usize, eligible: &[bool]) -> bool {
    let candidate = &candidates[index];
    if candidate.current_order.len() != candidate.previous_order.len() {
        return false;
    }
    candidate
        .current_order
        .iter()
        .zip(&candidate.previous_order)
        .all(|(&current, &previous)| {
            candidates.iter().enumerate().any(|(other_index, other)| {
                eligible[other_index] && other.current == current && other.previous == previous
            })
        })
}

fn witnesses_conflict(left: &Candidate, right: &Candidate) -> bool {
    left.current_nodes
        .iter()
        .zip(&left.previous_nodes)
        .any(|(&left_current, &left_previous)| {
            right.current_nodes.iter().zip(&right.previous_nodes).any(
                |(&right_current, &right_previous)| {
                    (left_previous == right_previous && left_current != right_current)
                        || (left_current == right_current && left_previous != right_previous)
                },
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{prune_native, prune_package_conflicts, Candidate};
    use alloc::vec::Vec;

    fn candidate(
        previous: u16,
        current: u16,
        previous_order: &[u16],
        current_order: &[u16],
        previous_nodes: &[u16],
        current_nodes: &[u16],
    ) -> Candidate {
        Candidate {
            previous,
            current,
            previous_order: previous_order.to_vec(),
            current_order: current_order.to_vec(),
            previous_nodes: previous_nodes.to_vec(),
            current_nodes: current_nodes.to_vec(),
            eligible: true,
        }
    }

    #[test]
    fn package_conflicts_use_one_eligible_snapshot() {
        for order in [[0, 1, 2, 3], [2, 1, 0, 3], [1, 0, 3, 2], [3, 2, 1, 0]] {
            // A/B/C previously shared package 10. A now uses 11, B/C use 12.
            // Both A-B and A-C must be seen, even after A was disqualified.
            // Each Native root has no service edges; D's package 13 is unrelated.
            let mut candidates = order.map(|id| {
                let old_package = if id == 3 { 13 } else { 10 };
                let new_package = match id {
                    0 => 11,
                    3 => 13,
                    _ => 12,
                };
                candidate(id, id, &[id], &[id], &[id, old_package], &[id, new_package])
            });
            prune_native(&mut candidates);
            prune_package_conflicts(&mut candidates);
            prune_native(&mut candidates);
            let retained: Vec<_> = candidates
                .iter()
                .filter(|c| c.eligible)
                .map(|c| c.current)
                .collect();
            assert_eq!(retained, [3]);
        }
    }
}
