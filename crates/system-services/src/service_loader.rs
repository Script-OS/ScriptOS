//! Bounded default-loader graph progression. The caller supplies only facts returned by the
//! original assembler, PM and Ready provider; this state never mints a launch or stop grant.

use shared::{
    resource_policy::ResourceLimits,
    service_blueprint::{
        AdmissionError, DependencyKind, Node, NodeRejection, ServiceBlueprint, WorkspaceKind,
        MAX_NODES,
    },
    startup_abi::LoaderStartBinding,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigurationReadError<E> {
    Capacity,
    Read(E),
    Response,
    Digest,
}

/// Read the selected Namespace payload before any graph admission or node launch. `read` must
/// use the loader's scoped Namespace and copy at most the requested range into `destination`.
/// The terminal zero-byte read proves that a view with an exact-length final reply has no tail.
pub fn read_configuration_payload<'a, E>(
    binding: LoaderStartBinding,
    output: &'a mut [u8],
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(usize, bool), E>,
) -> Result<&'a [u8], ConfigurationReadError<E>> {
    let length = binding.payload_bytes as usize;
    if length > shared::blueprint_selection::MAX_CONFIGURATION_BYTES || output.len() < length {
        return Err(ConfigurationReadError::Capacity);
    }
    let mut offset = 0;
    let mut eof = false;
    while offset < length {
        let count = (length - offset).min(shared::namespace::READ_MAX_BYTES as usize);
        let (copied, last) = read(offset as u64, &mut output[offset..offset + count])
            .map_err(ConfigurationReadError::Read)?;
        if copied == 0 || copied > count || (last && offset + copied != length) {
            return Err(ConfigurationReadError::Response);
        }
        offset += copied;
        eof = last;
    }
    if !eof {
        let mut probe = [0];
        if read(length as u64, &mut probe).map_err(ConfigurationReadError::Read)? != (0, true) {
            return Err(ConfigurationReadError::Response);
        }
    }
    let payload = &output[..length];
    if shared::package_manifest::object_hash(payload) != binding.payload_digest {
        return Err(ConfigurationReadError::Digest);
    }
    Ok(payload)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Blueprint(shared::service_blueprint::Error),
    Admission(AdmissionError),
    WrongState,
    WrongOperation,
    WrongInstance,
    StaleObservation,
    Exhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Ready,
    Failed,
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeState {
    Waiting,
    LaunchPending {
        operation: u64,
        stop_after_start: bool,
    },
    Started {
        epoch: u64,
        sequence: u64,
    },
    Ready {
        epoch: u64,
        sequence: u64,
    },
    StopRequired {
        epoch: u64,
        sequence: u64,
    },
    StopPending {
        epoch: u64,
        operation: u64,
        sequence: u64,
        retry: bool,
    },
    Failed,
    Blocked,
    Stopped,
}

/// One immutable, admitted graph for one exact loader instance. The graph bytes must outlive
/// this value. Every effectful operation is reserved here before the original owner is called;
/// an unknown result leaves its local request token pending and cannot cause a new-ID retry.
pub struct LoaderRun<'a> {
    graph: ServiceBlueprint<'a>,
    nodes: [NodeState; MAX_NODES],
    operations: [u64; MAX_NODES * 2],
    operation_count: usize,
    stopping: bool,
}

impl<'a> LoaderRun<'a> {
    pub fn new(
        bytes: &'a [u8],
        workspace: WorkspaceKind,
        budget: ResourceLimits,
        check_node: impl FnMut(Node<'a>) -> Result<(), NodeRejection>,
    ) -> Result<Self, Error> {
        let graph = ServiceBlueprint::parse(bytes).map_err(Error::Blueprint)?;
        graph
            .check_admission(workspace, budget, check_node)
            .map_err(Error::Admission)?;
        Ok(Self {
            graph,
            nodes: [NodeState::Waiting; MAX_NODES],
            operations: [0; MAX_NODES * 2],
            operation_count: 0,
            stopping: false,
        })
    }

    pub fn node_state(&self, id: u32) -> Option<NodeState> {
        self.index(id).map(|index| self.nodes[index])
    }

    pub fn node_at(&self, index: usize) -> Option<(Node<'a>, NodeState)> {
        self.graph.node(index).map(|node| (node, self.nodes[index]))
    }

    pub fn node_count(&self) -> usize { self.graph.node_count() }

    pub fn next_launch(&self) -> Option<Node<'a>> {
        if self.stopping {
            return None;
        }
        (0..self.graph.node_count())
            .find(|&index| self.nodes[index] == NodeState::Waiting && self.prerequisites_met(index))
            .and_then(|index| self.graph.node(index))
    }

    /// Reserve the loader's local request token before starting the exact Assembler call.
    /// The Assembler returns its own operation name only after PM Started.
    pub fn begin_launch(&mut self, id: u32, operation: u64) -> Result<(), Error> {
        if self.stopping {
            return Err(Error::WrongState);
        }
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        if self.nodes[index] != NodeState::Waiting || !self.prerequisites_met(index) {
            return Err(Error::WrongState);
        }
        self.reserve_operation(operation)?;
        self.nodes[index] = NodeState::LaunchPending {
            operation,
            stop_after_start: false,
        };
        Ok(())
    }

    /// `started` is the original PM terminal result, not Process Live or loader self-report.
    pub fn complete_launch(
        &mut self,
        id: u32,
        operation: u64,
        started_epoch: Option<u64>,
    ) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let NodeState::LaunchPending {
            operation: expected,
            stop_after_start,
        } = self.nodes[index]
        else {
            return Err(Error::WrongState);
        };
        if operation != expected {
            return Err(Error::WrongOperation);
        }
        if matches!(started_epoch, Some(0)) {
            return Err(Error::WrongInstance);
        }
        self.nodes[index] = match started_epoch {
            Some(epoch) if stop_after_start => NodeState::StopRequired { epoch, sequence: 0 },
            Some(epoch) => NodeState::Started { epoch, sequence: 0 },
            None => NodeState::Failed,
        };
        if started_epoch.is_none() || stop_after_start {
            self.propagate_failure(id);
        }
        Ok(())
    }

    /// The adapter must authenticate the provider's exact instance epoch and sequence. This
    /// method rejects stale, duplicate and cross-instance facts even from a trusted adapter.
    pub fn observe(
        &mut self,
        id: u32,
        epoch: u64,
        sequence: u64,
        fact: Observation,
    ) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let (expected_epoch, previous, stopping) = match self.nodes[index] {
            NodeState::Started { epoch, sequence } | NodeState::Ready { epoch, sequence } => {
                (epoch, sequence, false)
            }
            NodeState::StopRequired { epoch, sequence } => (epoch, sequence, true),
            _ => return Err(Error::WrongState),
        };
        if epoch == 0 || epoch != expected_epoch {
            return Err(Error::WrongInstance);
        }
        if sequence == 0 || sequence <= previous {
            return Err(Error::StaleObservation);
        }
        self.nodes[index] = match fact {
            Observation::Ready if stopping => NodeState::StopRequired { epoch, sequence },
            Observation::Ready => NodeState::Ready { epoch, sequence },
            // An exit or failed Ready provider is a terminal business observation, not the
            // original PM's D90 cleanup receipt. Keep the exact child until Stop completes.
            Observation::Failed | Observation::Exited => {
                NodeState::StopRequired { epoch, sequence }
            }
        };
        if fact != Observation::Ready {
            self.propagate_failure(id);
        }
        Ok(())
    }

    pub fn next_stop(&self) -> Option<(u32, u64)> {
        (0..self.graph.node_count()).find_map(|index| match self.nodes[index] {
            NodeState::StopRequired { epoch, .. } if self.dependents_stopped(index) => {
                Some((self.graph.node(index).unwrap().id, epoch))
            }
            NodeState::StopPending { epoch, retry: true, .. }
                if self.dependents_stopped(index) =>
            {
                Some((self.graph.node(index).unwrap().id, epoch))
            }
            _ => None,
        })
    }

    /// Reserve one local request token; the held Namespace Invocation carries the remote effect.
    pub fn begin_stop(&mut self, id: u32, epoch: u64, operation: u64) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let NodeState::StopRequired { epoch: expected, sequence } = self.nodes[index] else {
            return Err(Error::WrongState);
        };
        if expected != epoch || !self.dependents_stopped(index) { return Err(Error::WrongState); }
        self.reserve_operation(operation)?;
        self.nodes[index] = NodeState::StopPending { epoch, operation, sequence, retry: false };
        Ok(())
    }

    /// The original Namespace request returned a known non-success reply. Keep its local
    /// token and retry the exact child with a fresh request deadline.
    pub fn reject_stop(&mut self, id: u32, epoch: u64) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let NodeState::StopPending { epoch: expected, operation, sequence, retry: false } =
            self.nodes[index] else { return Err(Error::WrongState); };
        if expected != epoch { return Err(Error::WrongInstance); }
        self.nodes[index] = NodeState::StopPending { epoch, operation, sequence, retry: true };
        Ok(())
    }

    pub fn begin_stop_retry(&mut self, id: u32, epoch: u64) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let NodeState::StopPending { epoch: expected, operation, sequence, retry: true } =
            self.nodes[index] else { return Err(Error::WrongState); };
        if expected != epoch { return Err(Error::WrongInstance); }
        if !self.dependents_stopped(index) { return Err(Error::WrongState); }
        self.nodes[index] = NodeState::StopPending { epoch, operation, sequence, retry: false };
        Ok(())
    }

    /// Only the original PM completion owner may supply a terminal fact after durable
    /// history commit and Confirm. This exact observation is the cleanup receipt.
    pub fn complete_from_pm(
        &mut self, id: u32, epoch: u64, sequence: u64, fact: Observation,
    ) -> Result<(), Error> {
        let index = self.index(id).ok_or(Error::WrongInstance)?;
        let (expected_epoch, previous) = match self.nodes[index] {
            NodeState::Started { epoch, sequence }
            | NodeState::Ready { epoch, sequence }
            | NodeState::StopRequired { epoch, sequence }
            | NodeState::StopPending { epoch, sequence, .. } => (epoch, sequence),
            _ => return Err(Error::WrongState),
        };
        if expected_epoch != epoch || epoch == 0 { return Err(Error::WrongInstance); }
        if sequence == 0 || sequence <= previous { return Err(Error::StaleObservation); }
        if !matches!(fact, Observation::Failed | Observation::Exited) { return Err(Error::WrongState); }
        self.nodes[index] = NodeState::Stopped;
        self.propagate_failure(id);
        Ok(())
    }

    pub fn targets_ready(&self) -> bool {
        !self.stopping
            && (0..self.graph.node_count()).all(|index| {
                let node = self.graph.node(index).unwrap();
                !node.required_target || matches!(self.nodes[index], NodeState::Ready { .. })
            })
    }

    /// Global Stop prevents every new launch. A pending original launch keeps its operation
    /// until its owner resolves it, then requires a separate exact stop receipt if it started.
    pub fn stop(&mut self) {
        self.stopping = true;
        for state in &mut self.nodes[..self.graph.node_count()] {
            *state = match *state {
                NodeState::Waiting => NodeState::Blocked,
                NodeState::LaunchPending { operation, .. } => NodeState::LaunchPending {
                    operation,
                    stop_after_start: true,
                },
                NodeState::Started { epoch, sequence } | NodeState::Ready { epoch, sequence } => {
                    NodeState::StopRequired { epoch, sequence }
                }
                other => other,
            };
        }
    }

    pub fn stopped(&self) -> bool {
        self.stopping
            && self.nodes[..self.graph.node_count()].iter().all(|state| {
                matches!(
                    state,
                    NodeState::Blocked | NodeState::Failed | NodeState::Stopped
                )
            })
    }

    fn index(&self, id: u32) -> Option<usize> {
        (0..self.graph.node_count()).find(|&index| self.graph.node(index).unwrap().id == id)
    }

    fn reserve_operation(&mut self, operation: u64) -> Result<(), Error> {
        if operation == 0
            || operation == u64::MAX
            || self.operations[..self.operation_count].contains(&operation)
        {
            return Err(Error::WrongOperation);
        }
        let slot = self
            .operations
            .get_mut(self.operation_count)
            .ok_or(Error::Exhausted)?;
        *slot = operation;
        self.operation_count += 1;
        Ok(())
    }

    fn prerequisites_met(&self, index: usize) -> bool {
        let id = self.graph.node(index).unwrap().id;
        (0..self.graph.dependency_count()).all(|edge_index| {
            let edge = self.graph.dependency(edge_index).unwrap();
            if edge.dependent != id {
                return true;
            }
            let prerequisite = self.nodes[self.index(edge.prerequisite).unwrap()];
            match edge.kind {
                DependencyKind::Requires => matches!(prerequisite, NodeState::Ready { .. }),
                DependencyKind::StartAfter => matches!(
                    prerequisite,
                    NodeState::Started { .. }
                        | NodeState::Ready { .. }
                        | NodeState::StopRequired { .. }
                        | NodeState::StopPending { .. }
                        | NodeState::Failed
                        | NodeState::Stopped
                ),
            }
        })
    }

    fn dependents_stopped(&self, index: usize) -> bool {
        let id = self.graph.node(index).unwrap().id;
        (0..self.graph.dependency_count()).all(|edge_index| {
            let edge = self.graph.dependency(edge_index).unwrap();
            if edge.prerequisite != id || (!self.stopping && edge.kind != DependencyKind::Requires)
            {
                return true;
            }
            let dependent = self.nodes[self.index(edge.dependent).unwrap()];
            !matches!(
                dependent,
                NodeState::LaunchPending { .. }
                    | NodeState::Started { .. }
                    | NodeState::Ready { .. }
                    | NodeState::StopRequired { .. }
                    | NodeState::StopPending { .. }
            )
        })
    }

    fn propagate_failure(&mut self, failed_id: u32) {
        // Acyclic admission bounds this fixed-point walk to at most MAX_NODES changes.
        let mut changed = true;
        while changed {
            changed = false;
            for edge_index in 0..self.graph.dependency_count() {
                let edge = self.graph.dependency(edge_index).unwrap();
                if edge.kind != DependencyKind::Requires {
                    continue;
                }
                let prerequisite = self.index(edge.prerequisite).unwrap();
                let source_failed = edge.prerequisite == failed_id
                    || matches!(
                        self.nodes[prerequisite],
                        NodeState::Failed
                            | NodeState::Blocked
                            | NodeState::Stopped
                            | NodeState::StopRequired { .. }
                            | NodeState::StopPending { .. }
                    )
                    || matches!(
                        self.nodes[prerequisite],
                        NodeState::LaunchPending {
                            stop_after_start: true,
                            ..
                        }
                    );
                if !source_failed {
                    continue;
                }
                let dependent = self.index(edge.dependent).unwrap();
                let next = match self.nodes[dependent] {
                    NodeState::Waiting => NodeState::Blocked,
                    NodeState::LaunchPending { operation, .. } => NodeState::LaunchPending {
                        operation,
                        stop_after_start: true,
                    },
                    NodeState::Started { epoch, sequence }
                    | NodeState::Ready { epoch, sequence } => {
                        NodeState::StopRequired { epoch, sequence }
                    }
                    other => other,
                };
                if next != self.nodes[dependent] {
                    self.nodes[dependent] = next;
                    changed = true;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "service_loader_tests.rs"]
mod tests;
