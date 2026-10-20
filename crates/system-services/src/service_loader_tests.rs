extern crate std;

use super::*;
use shared::{
    native_action::{DeploymentRealm, NativeActionReference, NativeTargetReference},
    service_blueprint::{self, Dependency},
};
use std::vec;

fn graph(edges: &[Dependency]) -> (std::vec::Vec<u8>, ResourceLimits) {
    let limits = packaging::boot_native_source::qemu_system_source_fixture()
        .unwrap()
        .selection()
        .limits();
    let target = NativeTargetReference {
        assembly_object_id: [1; 32],
        action: NativeActionReference {
            source_object_id: [2; 32],
            realm: DeploymentRealm::System,
            name: "run",
        },
    };
    let nodes = [
        Node {
            id: 1,
            target,
            required_target: true,
            limits,
        },
        Node {
            id: 2,
            target,
            required_target: true,
            limits,
        },
        Node {
            id: 3,
            target,
            required_target: false,
            limits,
        },
    ];
    let mut bytes = vec![0; service_blueprint::MAX_BYTES];
    let length =
        service_blueprint::encode_into(WorkspaceKind::System, &nodes, edges, &mut bytes).unwrap();
    bytes.truncate(length);
    (bytes, limits)
}

fn edge(dependent: u32, prerequisite: u32, kind: DependencyKind) -> Dependency {
    Dependency {
        dependent,
        prerequisite,
        kind,
    }
}

#[test]
fn ready_is_distinct_from_started_and_start_after_only_orders() {
    let (bytes, limits) = graph(&[
        edge(2, 1, DependencyKind::Requires),
        edge(3, 1, DependencyKind::StartAfter),
    ]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    assert_eq!(run.next_launch().unwrap().id, 1);
    run.begin_launch(1, 11).unwrap();
    assert_eq!(run.next_launch(), None);
    run.complete_launch(1, 11, Some(101)).unwrap();
    assert_eq!(run.next_launch().unwrap().id, 3);
    assert!(!run.targets_ready());
    run.begin_launch(3, 12).unwrap();
    run.complete_launch(3, 12, Some(103)).unwrap();
    run.observe(1, 101, 1, Observation::Ready).unwrap();
    assert_eq!(run.next_launch().unwrap().id, 2);
    run.begin_launch(2, 13).unwrap();
    run.complete_launch(2, 13, Some(102)).unwrap();
    assert!(!run.targets_ready());
    run.observe(2, 102, 1, Observation::Ready).unwrap();
    assert!(run.targets_ready());
}

#[test]
fn wrong_epoch_duplicate_sequence_and_unknown_operation_do_not_advance() {
    let (bytes, limits) = graph(&[]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 11).unwrap();
    assert_eq!(
        run.complete_launch(1, 12, Some(101)),
        Err(Error::WrongOperation)
    );
    assert_eq!(run.next_launch().unwrap().id, 2);
    assert_eq!(
        run.observe(1, 101, 1, Observation::Ready),
        Err(Error::WrongState)
    );
    run.complete_launch(1, 11, Some(101)).unwrap();
    assert_eq!(
        run.observe(1, 102, 1, Observation::Ready),
        Err(Error::WrongInstance)
    );
    run.observe(1, 101, 2, Observation::Ready).unwrap();
    assert_eq!(
        run.observe(1, 101, 2, Observation::Ready),
        Err(Error::StaleObservation)
    );
    assert_eq!(run.begin_launch(2, 11), Err(Error::WrongOperation));
    assert_eq!(run.node_state(2), Some(NodeState::Waiting));
}

#[test]
fn failure_blocks_requires_and_stops_only_affected_started_dependents() {
    let (bytes, limits) = graph(&[
        edge(2, 1, DependencyKind::Requires),
        edge(3, 1, DependencyKind::StartAfter),
    ]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 11).unwrap();
    run.complete_launch(1, 11, Some(101)).unwrap();
    run.observe(1, 101, 1, Observation::Failed).unwrap();
    assert_eq!(run.node_state(2), Some(NodeState::Blocked));
    assert_eq!(run.next_launch().unwrap().id, 3);
    assert_eq!(run.next_stop(), Some((1, 101)));
    assert!(!run.targets_ready());

    let (bytes, limits) = graph(&[
        edge(2, 1, DependencyKind::Requires),
        edge(3, 2, DependencyKind::Requires),
    ]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 21).unwrap();
    run.complete_launch(1, 21, Some(201)).unwrap();
    run.observe(1, 201, 1, Observation::Ready).unwrap();
    run.begin_launch(2, 22).unwrap();
    run.complete_launch(2, 22, Some(202)).unwrap();
    run.observe(2, 202, 1, Observation::Ready).unwrap();
    run.begin_launch(3, 23).unwrap();
    run.complete_launch(3, 23, Some(203)).unwrap();
    run.observe(1, 201, 2, Observation::Exited).unwrap();
    assert_eq!(run.next_stop(), Some((3, 203)));
    assert_eq!(
        run.node_state(3),
        Some(NodeState::StopRequired {
            epoch: 203,
            sequence: 0
        })
    );
    assert_eq!(run.begin_stop(2, 202, 26), Err(Error::WrongState));
    run.begin_stop(3, 203, 24).unwrap();
    assert_eq!(run.begin_stop(2, 202, 24), Err(Error::WrongState));
    assert_eq!(run.complete_stop(3, 203, 25), Err(Error::WrongState));
    run.complete_stop(3, 203, 24).unwrap();
    assert_eq!(run.next_stop(), Some((2, 202)));
}

#[test]
fn pending_launch_failure_keeps_original_operation_until_resolved() {
    let (bytes, limits) = graph(&[edge(2, 1, DependencyKind::Requires)]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 31).unwrap();
    assert_eq!(run.begin_launch(1, 32), Err(Error::WrongState));
    assert_eq!(
        run.node_state(1),
        Some(NodeState::LaunchPending {
            operation: 31,
            stop_after_start: false
        })
    );
    run.complete_launch(1, 31, None).unwrap();
    assert_eq!(run.node_state(2), Some(NodeState::Blocked));
    assert_eq!(run.next_launch().unwrap().id, 3);
}

#[test]
fn dependency_failure_during_pending_start_blocks_its_descendants() {
    let (bytes, limits) = graph(&[
        edge(2, 1, DependencyKind::Requires),
        edge(3, 2, DependencyKind::Requires),
    ]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 51).unwrap();
    run.complete_launch(1, 51, Some(501)).unwrap();
    run.observe(1, 501, 1, Observation::Ready).unwrap();
    run.begin_launch(2, 52).unwrap();
    run.observe(1, 501, 2, Observation::Exited).unwrap();
    assert_eq!(
        run.node_state(2),
        Some(NodeState::LaunchPending {
            operation: 52,
            stop_after_start: true,
        })
    );
    assert_eq!(run.node_state(3), Some(NodeState::Blocked));
    assert_eq!(run.begin_launch(2, 53), Err(Error::WrongState));
    run.complete_launch(2, 52, Some(502)).unwrap();
    assert_eq!(run.next_stop(), Some((2, 502)));
}

#[test]
fn admission_rejection_has_no_run_or_launch_effect() {
    let (bytes, limits) = graph(&[]);
    assert!(matches!(
        LoaderRun::new(&bytes, WorkspaceKind::Normal, limits, |_| Ok(())),
        Err(Error::Admission(AdmissionError::Workspace))
    ));
    assert!(matches!(
        LoaderRun::new(&bytes, WorkspaceKind::System, limits, |node| {
            if node.id == 2 {
                Err(NodeRejection::Unauthorized)
            } else {
                Ok(())
            }
        }),
        Err(Error::Admission(AdmissionError::Node { id: 2, .. }))
    ));
}

#[test]
fn stop_waits_for_pending_launch_and_original_stop_receipt() {
    let (bytes, limits) = graph(&[]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    run.begin_launch(1, 41).unwrap();
    run.stop();
    assert_eq!(run.next_launch(), None);
    assert_eq!(run.begin_launch(2, 42), Err(Error::WrongState));
    assert!(!run.stopped());
    assert_eq!(
        run.node_state(1),
        Some(NodeState::LaunchPending {
            operation: 41,
            stop_after_start: true
        })
    );
    run.complete_launch(1, 41, Some(401)).unwrap();
    assert_eq!(run.next_stop(), Some((1, 401)));
    run.begin_stop(1, 401, 42).unwrap();
    assert!(!run.stopped());
    run.complete_stop(1, 401, 42).unwrap();
    assert!(run.stopped());
}

#[test]
fn global_stop_closes_dependents_before_prerequisites() {
    let (bytes, limits) = graph(&[
        edge(2, 1, DependencyKind::StartAfter),
        edge(3, 2, DependencyKind::Requires),
    ]);
    let mut run = LoaderRun::new(&bytes, WorkspaceKind::System, limits, |_| Ok(())).unwrap();
    for (id, operation, epoch) in [(1, 61, 601), (2, 62, 602), (3, 63, 603)] {
        run.begin_launch(id, operation).unwrap();
        run.complete_launch(id, operation, Some(epoch)).unwrap();
        run.observe(id, epoch, 1, Observation::Ready).unwrap();
    }
    run.stop();
    for (id, operation, epoch) in [(3, 64, 603), (2, 65, 602), (1, 66, 601)] {
        assert_eq!(run.next_stop(), Some((id, epoch)));
        run.begin_stop(id, epoch, operation).unwrap();
        run.complete_stop(id, epoch, operation).unwrap();
    }
    assert!(run.stopped());
}
