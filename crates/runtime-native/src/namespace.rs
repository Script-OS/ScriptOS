//! One bounded Native client for the shared Namespace Read operation.
//!
//! The cursor owns no authority. It keeps the exact pending TrapCall and caller-provided stable
//! page address when a trap result is unknown, so a later `step` retries that same operation.

use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
};
use shared::namespace::{
    DescribeGrantReply, HandoffReply, HandoffRequest, LaunchNodeReply, LaunchNodeRequest,
    ObserveNodeReply, ObserveNodeRequest, NodeObservation,
    ReportNodeReadyReply, ReportNodeReadyRequest, StopNodeReply, StopNodeRequest,
    NamespaceStatus, ReadReply, ReadRequest, HANDOFF_DESCRIPTOR_BYTES, READ_DESCRIPTOR_BYTES,
    READ_MAX_BYTES,
};

use crate::trap::{
    ControlBufferSnapshot, InvocationStartResult, InvocationTakeResultDelivery, IpcWaitResult,
    KernelCallError, KernelCallSuccess, TrapCall,
};

const PAGE_BYTES: usize = 4096;
const CONTENT_OFFSET: usize = 512;
const PREFIX_BYTES: u64 = 64;

/// Caller storage required by `ReadClient`. Keeping this value in static storage gives the
/// synchronous kernel copyout a stable, page-aligned VA without consuming user stack pages.
#[repr(align(4096))]
pub struct ResponsePage([u8; PAGE_BYTES]);

impl ResponsePage {
    pub const fn new() -> Self {
        Self([0; PAGE_BYTES])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientError {
    InvalidClient,
    Kernel(KernelCallError),
    InvalidResponse,
}

impl From<KernelCallError> for ClientError {
    fn from(value: KernelCallError) -> Self {
        Self::Kernel(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadOutcome {
    pub status: NamespaceStatus,
    pub accepted_count: u64,
    pub eof: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Advanced,
    Complete(ReadOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    DescribeGrant,
    SnapshotPath,
    SnapshotDescriptor,
    Start,
    CloseDescriptor,
    Wait,
    TakeResult,
    ReadControl,
    CloseResponse,
    ClosePath,
    CloseInvocation,
    Done,
    Failed,
}

/// One bounded range read. The page is caller-owned, aligned, stable storage;
/// descriptor bytes, TakeResult bytes, and content copyout reuse disjoint parts of that page.
pub struct ReadClient {
    process_self: RawHandle,
    namespace: RawHandle,
    path: &'static str,
    offset: u64,
    count: u64,
    page: &'static mut ResponsePage,
    deadline: Option<AbsoluteDeadline>,
    phase: Phase,
    pending: Option<TrapCall>,
    uncertain: Option<KernelCallError>,
    path_buffer: RawHandle,
    descriptor_buffer: RawHandle,
    invocation: RawHandle,
    response_buffer: RawHandle,
    outcome: Option<ReadOutcome>,
}

impl ReadClient {
    pub fn new(
        process_self: RawHandle,
        namespace: RawHandle,
        path: &'static str,
        page: &'static mut ResponsePage,
    ) -> Result<Self, ClientError> {
        Self::new_range(process_self, namespace, path, 0, PREFIX_BYTES, page)
    }

    pub fn new_range(
        process_self: RawHandle,
        namespace: RawHandle,
        path: &'static str,
        offset: u64,
        count: u64,
        page: &'static mut ResponsePage,
    ) -> Result<Self, ClientError> {
        let path_bytes = path.as_bytes();
        if process_self.decode().is_none_or(|p| p.kind != shared::kernel_abi::HandleType::Process)
            || namespace
                .decode()
                .is_none_or(|p| p.kind != shared::kernel_abi::HandleType::Namespace)
            || path_bytes.is_empty()
            || path_bytes.len() > 480
            || path_bytes.contains(&0)
            || count == 0
            || count > READ_MAX_BYTES
            || offset.checked_add(count).is_none()
        {
            return Err(ClientError::InvalidClient);
        }
        Ok(Self {
            process_self,
            namespace,
            path,
            offset,
            count,
            page,
            deadline: None,
            phase: Phase::DescribeGrant,
            pending: None,
            uncertain: None,
            path_buffer: RawHandle::INVALID,
            descriptor_buffer: RawHandle::INVALID,
            invocation: RawHandle::INVALID,
            response_buffer: RawHandle::INVALID,
            outcome: None,
        })
    }

    /// Perform exactly one trap step. Unknown or noncanonical outcomes keep this same call and
    /// its input/output VA and freeze the cursor; they never issue a second Snapshot, Start, or
    /// TakeResult.
    #[cfg(target_os = "scriptos")]
    pub fn step(&mut self) -> Result<Progress, ClientError> {
        if let Some(error) = self.uncertain {
            return Err(ClientError::Kernel(error));
        }
        let call = match self.pending {
            Some(call) => call,
            None => self.make_call()?,
        };
        // SAFETY: this client keeps the page, descriptor bytes, and content range live at stable
        // addresses until each synchronous trap returns. Handles are decoded before use and the
        // cursor only advances after a canonical successful result.
        let result = unsafe { crate::trap::invoke(call) };
        match result {
            Ok(success) => {
                self.pending = None;
                if let Err(error) = self.advance(success) {
                    // The trap returned success, so even malformed copied bytes may follow an
                    // operation that consumed authority. Freeze this cursor instead of rebuilding
                    // the operation on a later `step`.
                    self.phase = Phase::Failed;
                    return Err(error);
                }
                if self.phase == Phase::Done {
                    Ok(Progress::Complete(self.outcome.expect("Done has a read outcome")))
                } else {
                    Ok(Progress::Advanced)
                }
            }
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                if self.phase == Phase::TakeResult =>
            {
                // WouldBlock proves TakeResult did not consume the terminal. Recheck the same
                // Invocation through Wait, then form one later TakeResult call.
                self.pending = None;
                self.phase = Phase::Wait;
                Ok(Progress::Advanced)
            }
            Err(error) => {
                // Keep even typed failures attached to this cursor. In particular, a stale or
                // already-completed status is not evidence that this client consumed a Move.
                // Freeze after the first uncertain result; the saved TrapCall and page VA remain
                // available in this cursor, but another `step` cannot repeat a linear operation.
                self.pending = Some(call);
                self.uncertain = Some(error);
                Err(ClientError::Kernel(error))
            }
        }
    }

    pub const fn outcome(&self) -> Option<ReadOutcome> {
        self.outcome
    }

    pub fn bytes(&self) -> &[u8] {
        let count = self.outcome.map_or(0, |outcome| outcome.accepted_count as usize);
        &self.page.0[CONTENT_OFFSET..CONTENT_OFFSET + count]
    }

    fn make_call(&mut self) -> Result<TrapCall, ClientError> {
        let deadline = self.deadline.unwrap_or(AbsoluteDeadline::new(0, 0));
        let call = match self.phase {
            Phase::DescribeGrant => TrapCall::namespace_describe_grant(self.namespace),
            Phase::SnapshotPath => TrapCall::snapshot_control_buffer(
                self.process_self,
                self.path.as_bytes().as_ptr() as usize as u64,
                self.path.len() as u64,
                deadline,
            ),
            Phase::SnapshotDescriptor => {
                let request = ReadRequest::encode_descriptor(
                    self.path_buffer,
                    self.namespace,
                    self.path.len() as u64,
                    deadline,
                )
                .ok_or(ClientError::InvalidResponse)?;
                self.page.0[..READ_DESCRIPTOR_BYTES].copy_from_slice(&request);
                TrapCall::snapshot_control_buffer(
                    self.process_self,
                    self.page.0.as_mut_ptr() as usize as u64,
                    READ_DESCRIPTOR_BYTES as u64,
                    deadline,
                )
            }
            Phase::Start => {
                let request = ReadRequest::new(
                    self.offset,
                    self.count,
                    self.path_buffer,
                    self.namespace,
                    self.path.len() as u64,
                    deadline,
                )
                .ok_or(ClientError::InvalidResponse)?;
                TrapCall::namespace_read_start(self.namespace, request, self.descriptor_buffer)
            }
            Phase::CloseDescriptor => TrapCall::close_control_buffer(self.descriptor_buffer),
            Phase::Wait => TrapCall::wait_invocation_terminal(
                self.invocation,
                0,
                deadline,
            ),
            Phase::TakeResult => TrapCall::invocation_take_result(
                self.invocation,
                self.page.0.as_mut_ptr() as usize as u64,
                INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
            ),
            Phase::ReadControl => TrapCall::read_buffer_control(
                self.response_buffer,
                self.page.0.as_mut_ptr().wrapping_add(CONTENT_OFFSET) as usize as u64,
                0,
                self.outcome
                    .expect("ReadControl has decoded outcome")
                    .accepted_count as usize,
                deadline,
            ),
            Phase::CloseResponse => TrapCall::close_control_buffer(self.response_buffer),
            Phase::ClosePath => TrapCall::close_control_buffer(self.path_buffer),
            Phase::CloseInvocation => TrapCall::close_invocation(self.invocation),
            Phase::Done | Phase::Failed => return Err(ClientError::InvalidClient),
        }
        .map_err(|status| ClientError::Kernel(KernelCallError::Kernel(status)))?;
        self.pending = Some(call);
        Ok(call)
    }

    fn advance(&mut self, success: KernelCallSuccess) -> Result<(), ClientError> {
        match self.phase {
            Phase::DescribeGrant => {
                let grant = DescribeGrantReply::from_result_words(success.words)
                    .map_err(|_| ClientError::InvalidResponse)?;
                self.deadline = Some(grant.call_deadline());
                self.phase = Phase::SnapshotPath;
            }
            Phase::SnapshotPath => {
                self.path_buffer = ControlBufferSnapshot::from_call_success(
                    success,
                    self.path.len() as u64,
                )?
                .handle();
                self.phase = Phase::SnapshotDescriptor;
            }
            Phase::SnapshotDescriptor => {
                self.descriptor_buffer = ControlBufferSnapshot::from_call_success(
                    success,
                    READ_DESCRIPTOR_BYTES as u64,
                )?
                .handle();
                self.phase = Phase::Start;
            }
            Phase::Start => {
                self.invocation = InvocationStartResult::from_call_success(success)?.invocation();
                self.phase = Phase::CloseDescriptor;
            }
            Phase::CloseDescriptor => {
                success.expect_empty()?;
                self.descriptor_buffer = RawHandle::INVALID;
                self.phase = Phase::Wait;
            }
            Phase::Wait => {
                IpcWaitResult::from_invocation_call_success(success)?;
                self.phase = Phase::TakeResult;
            }
            Phase::TakeResult => {
                let delivery = InvocationTakeResultDelivery::from_call_success(success)?;
                let bytes = delivery.envelope_bytes();
                let envelope = InvocationResultEnvelope::decode(&self.page.0[..bytes])
                    .map_err(|_| ClientError::InvalidResponse)?;
                let reply = ReadReply::decode(&envelope, self.count)
                    .map_err(|_| ClientError::InvalidResponse)?;
                self.outcome = Some(ReadOutcome {
                    status: reply.status(),
                    accepted_count: reply.accepted_count(),
                    eof: reply.eof(),
                });
                if let Some(buffer) = reply.response_buffer() {
                    self.response_buffer = buffer;
                    self.phase = Phase::ReadControl;
                } else {
                    self.phase = Phase::ClosePath;
                }
            }
            Phase::ReadControl => {
                success.expect_buffer_control_read(
                    self.outcome.expect("ReadControl has decoded outcome").accepted_count as usize,
                )?;
                self.phase = Phase::CloseResponse;
            }
            Phase::CloseResponse => {
                success.expect_empty()?;
                self.response_buffer = RawHandle::INVALID;
                self.phase = Phase::ClosePath;
            }
            Phase::ClosePath => {
                success.expect_empty()?;
                self.path_buffer = RawHandle::INVALID;
                self.phase = Phase::CloseInvocation;
            }
            Phase::CloseInvocation => {
                success.expect_empty()?;
                self.invocation = RawHandle::INVALID;
                self.phase = Phase::Done;
            }
            Phase::Done | Phase::Failed => return Err(ClientError::InvalidClient),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlRequest {
    Handoff,
    ReportNodeReady,
    ObserveNode(u32, u64),
    LaunchNode(u32),
    StopNode(u32, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlOutcome {
    Handoff { status: NamespaceStatus, started_epoch: Option<u64> },
    ReportNodeReady { status: NamespaceStatus, child_epoch: Option<u64>, sequence: Option<u64> },
    ObserveNode { status: NamespaceStatus, observation: Option<NodeObservation>, sequence: Option<u64> },
    LaunchNode {
        status: NamespaceStatus,
        operation: Option<u64>,
        started_epoch: Option<u64>,
    },
    StopNode { status: NamespaceStatus, d90_exit: Option<u64>, child_epoch: Option<u64> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlProgress {
    Advanced,
    Complete(ControlOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlPhase {
    DescribeGrant,
    SnapshotDescriptor,
    Start,
    CloseDescriptor,
    Wait,
    TakeResult,
    CloseInvocation,
    YieldBackpressure,
    Done,
    Failed,
}

/// One scoped Namespace control call. The same descriptor, Invocation and result page remain
/// owned by this cursor through every unknown result; a second Start is never constructed.
pub struct ControlClient {
    process_self: RawHandle,
    namespace: RawHandle,
    request: ControlRequest,
    page: &'static mut ResponsePage,
    deadline: Option<AbsoluteDeadline>,
    phase: ControlPhase,
    pending: Option<TrapCall>,
    uncertain: Option<KernelCallError>,
    descriptor: RawHandle,
    invocation: RawHandle,
    outcome: Option<ControlOutcome>,
}

impl ControlClient {
    pub fn new(
        process_self: RawHandle,
        namespace: RawHandle,
        request: ControlRequest,
        page: &'static mut ResponsePage,
    ) -> Result<Self, ClientError> {
        if process_self.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Process)
            || namespace.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Namespace)
            || matches!(request, ControlRequest::LaunchNode(0) | ControlRequest::StopNode(0, _)
                | ControlRequest::StopNode(_, 0) | ControlRequest::ObserveNode(0, _)
                | ControlRequest::ObserveNode(_, 0))
        {
            return Err(ClientError::InvalidClient);
        }
        Ok(Self {
            process_self,
            namespace,
            request,
            page,
            deadline: None,
            phase: ControlPhase::DescribeGrant,
            pending: None,
            uncertain: None,
            descriptor: RawHandle::INVALID,
            invocation: RawHandle::INVALID,
            outcome: None,
        })
    }

    pub const fn outcome(&self) -> Option<ControlOutcome> { self.outcome }

    #[cfg(target_os = "scriptos")]
    pub fn step(&mut self) -> Result<ControlProgress, ClientError> {
        if let Some(error) = self.uncertain {
            return Err(ClientError::Kernel(error));
        }
        let call = match self.pending {
            Some(call) => call,
            None => self.make_call()?,
        };
        // SAFETY: the caller keeps this cursor's fixed page and each produced handle alive until
        // the one synchronous trap returns. Unknown effects freeze the exact pending call.
        match unsafe { crate::trap::invoke(call) } {
            Ok(success) => {
                self.pending = None;
                if let Err(error) = self.advance(success) {
                    self.phase = ControlPhase::Failed;
                    return Err(error);
                }
                if self.phase == ControlPhase::Done {
                    Ok(ControlProgress::Complete(self.outcome.ok_or(ClientError::InvalidResponse)?))
                } else {
                    Ok(ControlProgress::Advanced)
                }
            }
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                if self.phase == ControlPhase::TakeResult =>
            {
                self.pending = None;
                self.phase = ControlPhase::Wait;
                Ok(ControlProgress::Advanced)
            }
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                if self.phase == ControlPhase::Start =>
            {
                // InvokeStart refused before publication. Keep the same descriptor and
                // operation while the provider drains its bounded endpoint queue.
                self.pending = None;
                self.phase = ControlPhase::YieldBackpressure;
                Ok(ControlProgress::Advanced)
            }
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                if self.phase == ControlPhase::YieldBackpressure =>
            {
                self.pending = None;
                Ok(ControlProgress::Advanced)
            }
            Err(error) => {
                self.pending = Some(call);
                self.uncertain = Some(error);
                Err(ClientError::Kernel(error))
            }
        }
    }

    fn make_call(&mut self) -> Result<TrapCall, ClientError> {
        let deadline = self.deadline.unwrap_or(AbsoluteDeadline::new(0, 0));
        let call = match self.phase {
            ControlPhase::DescribeGrant => TrapCall::namespace_describe_grant(self.namespace),
            ControlPhase::SnapshotDescriptor => {
                let bytes = match self.request {
                    ControlRequest::Handoff => HandoffRequest::new(self.namespace, deadline)
                        .ok_or(ClientError::InvalidResponse)?.encode_descriptor(),
                    ControlRequest::ReportNodeReady => ReportNodeReadyRequest::new(self.namespace, deadline)
                        .ok_or(ClientError::InvalidResponse)?.encode_descriptor(),
                    ControlRequest::LaunchNode(id) => LaunchNodeRequest::new(id, self.namespace, deadline)
                        .ok_or(ClientError::InvalidResponse)?.encode_descriptor(),
                    ControlRequest::StopNode(id, epoch) => StopNodeRequest::new(id, epoch, self.namespace, deadline)
                        .ok_or(ClientError::InvalidResponse)?.encode_descriptor(),
                    ControlRequest::ObserveNode(id, epoch) => ObserveNodeRequest::new(id, epoch, self.namespace, deadline)
                        .ok_or(ClientError::InvalidResponse)?.encode_descriptor(),
                };
                self.page.0[..HANDOFF_DESCRIPTOR_BYTES].copy_from_slice(&bytes);
                TrapCall::snapshot_control_buffer(
                    self.process_self,
                    self.page.0.as_mut_ptr() as usize as u64,
                    HANDOFF_DESCRIPTOR_BYTES as u64,
                    deadline,
                )
            }
            ControlPhase::Start => match self.request {
                ControlRequest::Handoff => TrapCall::namespace_report_handoff_start(
                    self.namespace,
                    HandoffRequest::new(self.namespace, deadline).ok_or(ClientError::InvalidResponse)?,
                    self.descriptor,
                ),
                ControlRequest::ReportNodeReady => TrapCall::namespace_report_node_ready_start(
                    self.namespace,
                    ReportNodeReadyRequest::new(self.namespace, deadline).ok_or(ClientError::InvalidResponse)?,
                    self.descriptor,
                ),
                ControlRequest::LaunchNode(id) => TrapCall::namespace_launch_node_start(
                    self.namespace,
                    LaunchNodeRequest::new(id, self.namespace, deadline).ok_or(ClientError::InvalidResponse)?,
                    self.descriptor,
                ),
                ControlRequest::StopNode(id, epoch) => TrapCall::namespace_stop_node_start(
                    self.namespace,
                    StopNodeRequest::new(id, epoch, self.namespace, deadline).ok_or(ClientError::InvalidResponse)?,
                    self.descriptor,
                ),
                ControlRequest::ObserveNode(id, epoch) => TrapCall::namespace_observe_node_start(
                    self.namespace,
                    ObserveNodeRequest::new(id, epoch, self.namespace, deadline).ok_or(ClientError::InvalidResponse)?,
                    self.descriptor,
                ),
            },
            ControlPhase::CloseDescriptor => TrapCall::close_control_buffer(self.descriptor),
            ControlPhase::Wait => TrapCall::wait_invocation_terminal(self.invocation, 0, deadline),
            ControlPhase::TakeResult => TrapCall::invocation_take_result(
                self.invocation,
                self.page.0.as_mut_ptr() as usize as u64,
                INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
            ),
            ControlPhase::CloseInvocation => TrapCall::close_invocation(self.invocation),
            ControlPhase::YieldBackpressure => Ok(TrapCall::yield_now()),
            ControlPhase::Done | ControlPhase::Failed => return Err(ClientError::InvalidClient),
        }
        .map_err(|status| ClientError::Kernel(KernelCallError::Kernel(status)))?;
        self.pending = Some(call);
        Ok(call)
    }

    fn advance(&mut self, success: KernelCallSuccess) -> Result<(), ClientError> {
        self.phase = match self.phase {
            ControlPhase::DescribeGrant => {
                self.deadline = Some(DescribeGrantReply::from_result_words(success.words)
                    .map_err(|_| ClientError::InvalidResponse)?.call_deadline());
                ControlPhase::SnapshotDescriptor
            }
            ControlPhase::SnapshotDescriptor => {
                self.descriptor = ControlBufferSnapshot::from_call_success(
                    success, HANDOFF_DESCRIPTOR_BYTES as u64,
                )?.handle();
                ControlPhase::Start
            }
            ControlPhase::Start => {
                self.invocation = InvocationStartResult::from_call_success(success)?.invocation();
                ControlPhase::CloseDescriptor
            }
            ControlPhase::CloseDescriptor => {
                success.expect_empty()?;
                self.descriptor = RawHandle::INVALID;
                ControlPhase::Wait
            }
            ControlPhase::Wait => {
                IpcWaitResult::from_invocation_call_success(success)?;
                ControlPhase::TakeResult
            }
            ControlPhase::TakeResult => {
                let delivery = InvocationTakeResultDelivery::from_call_success(success)?;
                let envelope = InvocationResultEnvelope::decode(&self.page.0[..delivery.envelope_bytes()])
                    .map_err(|_| ClientError::InvalidResponse)?;
                self.outcome = Some(match self.request {
                    ControlRequest::Handoff => {
                        let reply = HandoffReply::decode(&envelope).map_err(|_| ClientError::InvalidResponse)?;
                        ControlOutcome::Handoff { status: reply.status(), started_epoch: reply.started_epoch() }
                    }
                    ControlRequest::ReportNodeReady => {
                        let reply = ReportNodeReadyReply::decode(&envelope)
                            .map_err(|_| ClientError::InvalidResponse)?;
                        ControlOutcome::ReportNodeReady {
                            status: reply.status(), child_epoch: reply.child_epoch(),
                            sequence: reply.sequence(),
                        }
                    }
                    ControlRequest::LaunchNode(_) => {
                        let reply = LaunchNodeReply::decode(&envelope).map_err(|_| ClientError::InvalidResponse)?;
                        ControlOutcome::LaunchNode {
                            status: reply.status(),
                            operation: reply.assembler_launch_operation(),
                            started_epoch: reply.original_pm_started_epoch(),
                        }
                    }
                    ControlRequest::StopNode(_, epoch) => {
                        let reply = StopNodeReply::decode(&envelope).map_err(|_| ClientError::InvalidResponse)?;
                        if reply.child_epoch().is_some_and(|actual| actual != epoch) {
                            return Err(ClientError::InvalidResponse);
                        }
                        ControlOutcome::StopNode {
                            status: reply.status(), d90_exit: reply.d90_exit(), child_epoch: reply.child_epoch(),
                        }
                    }
                    ControlRequest::ObserveNode(_, _) => {
                        let reply = ObserveNodeReply::decode(&envelope)
                            .map_err(|_| ClientError::InvalidResponse)?;
                        ControlOutcome::ObserveNode {
                            status: reply.status(), observation: reply.observation(),
                            sequence: reply.sequence(),
                        }
                    }
                });
                ControlPhase::CloseInvocation
            }
            ControlPhase::CloseInvocation => {
                success.expect_empty()?;
                self.invocation = RawHandle::INVALID;
                ControlPhase::Done
            }
            ControlPhase::YieldBackpressure => {
                success.expect_empty()?;
                ControlPhase::Start
            }
            ControlPhase::Done | ControlPhase::Failed => return Err(ClientError::InvalidClient),
        };
        Ok(())
    }
}

/// Close the caller's initial Namespace grant after all Read cursors and their terminal objects
/// have closed. The initial ProcessSelf remains available for normal ProcessExitDeclare.
#[cfg(target_os = "scriptos")]
pub fn close(namespace: RawHandle) -> Result<(), ClientError> {
    // SAFETY: Close has no user range; the caller retains this exact namespace handle until the
    // synchronous typed close returns.
    let result = unsafe { crate::trap::invoke(TrapCall::close_namespace(namespace).map_err(|s| {
        ClientError::Kernel(KernelCallError::Kernel(s))
    })?) }?;
    result.expect_empty()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use shared::kernel_abi::HandleType;
    use std::boxed::Box;

    fn page() -> &'static mut ResponsePage {
        Box::leak(Box::new(ResponsePage::new()))
    }

    #[test]
    fn ranged_client_keeps_exact_bounds_before_any_trap() {
        let process = RawHandle::new(1, 1, HandleType::Process).unwrap();
        let namespace = RawHandle::new(2, 1, HandleType::Namespace).unwrap();
        let mut client = ReadClient::new_range(process, namespace, "/app/config", 480, 480, page())
            .unwrap();
        assert_eq!((client.offset, client.count), (480, 480));
        client.deadline = Some(AbsoluteDeadline::new(100, 1));
        client.path_buffer = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        client.descriptor_buffer = RawHandle::new(4, 1, HandleType::Buffer).unwrap();
        client.phase = Phase::Start;
        let call = client.make_call().unwrap();
        assert_eq!(&call.words().words[4..6], &[480, 480]);
        assert_eq!(
            ReadClient::new_range(process, namespace, "/app/config", 0, 0, page()).err(),
            Some(ClientError::InvalidClient)
        );
        assert_eq!(
            ReadClient::new_range(process, namespace, "/app/config", 0, 481, page()).err(),
            Some(ClientError::InvalidClient)
        );
        assert_eq!(
            ReadClient::new_range(process, namespace, "/app/config", u64::MAX, 2, page()).err(),
            Some(ClientError::InvalidClient)
        );
        let prefix = ReadClient::new(process, namespace, "/app/program/app", page()).unwrap();
        assert_eq!((prefix.offset, prefix.count), (0, PREFIX_BYTES));
    }

    #[test]
    fn read_and_control_cursors_keep_bounded_call_deadline_through_terminal_wait() {
        use shared::kernel_abi::{
            decode_request, pack_wait_observation, DecodedKernelRequest,
            INVOCATION_TERMINAL, MAX_HANDLE_ATTACHMENTS,
        };

        fn request_deadline(call: TrapCall) -> AbsoluteDeadline {
            match decode_request(call.call() as u64, call.words()).unwrap() {
                DecodedKernelRequest::CapInvoke(request) => request.deadline,
                DecodedKernelRequest::WaitControl(request) => request.deadline,
                other => panic!("unexpected Namespace cursor request: {other:?}"),
            }
        }

        let process = RawHandle::new(1, 1, HandleType::Process).unwrap();
        let namespace = RawHandle::new(2, 1, HandleType::Namespace).unwrap();
        let short_call_end = AbsoluteDeadline::new(900, 7);

        let mut read = ReadClient::new(process, namespace, "/app/config", page()).unwrap();
        let describe = read.make_call().unwrap();
        assert_eq!(request_deadline(describe), AbsoluteDeadline::new(0, 0));
        read.pending = None;
        read.advance(KernelCallSuccess { words: [1_000, 7, 900] }).unwrap();

        let snapshot_path = read.make_call().unwrap();
        assert_eq!(request_deadline(snapshot_path), short_call_end);
        read.pending = None;
        read.advance(KernelCallSuccess { words: [
            RawHandle::new(3, 1, HandleType::Buffer).unwrap().raw(),
            "/app/config".len() as u64,
            0,
        ] }).unwrap();

        let snapshot_descriptor = read.make_call().unwrap();
        assert_eq!(request_deadline(snapshot_descriptor), short_call_end);
        read.pending = None;
        read.advance(KernelCallSuccess { words: [
            RawHandle::new(4, 1, HandleType::Buffer).unwrap().raw(),
            READ_DESCRIPTOR_BYTES as u64,
            0,
        ] }).unwrap();

        let start = read.make_call().unwrap();
        assert_eq!(request_deadline(start), short_call_end);
        read.pending = None;
        read.advance(KernelCallSuccess { words: [
            RawHandle::new(5, 1, HandleType::Invocation).unwrap().raw(), 0, 0,
        ] }).unwrap();

        read.pending = None;
        read.advance(KernelCallSuccess { words: [0; 3] }).unwrap();
        let wait = read.make_call().unwrap();
        assert_eq!(request_deadline(wait), short_call_end);
        read.pending = None;
        read.advance(KernelCallSuccess { words: [
            0, 1, pack_wait_observation(0, INVOCATION_TERMINAL),
        ] }).unwrap();

        let envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [0, 1],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let envelope_bytes = envelope.encode(&mut read.page.0).unwrap();
        read.pending = None;
        read.advance(KernelCallSuccess { words: [envelope_bytes as u64, 0, 0] }).unwrap();
        read.pending = None;
        read.advance(KernelCallSuccess { words: [0; 3] }).unwrap();
        read.pending = None;
        read.advance(KernelCallSuccess { words: [0; 3] }).unwrap();
        assert_eq!(read.outcome(), Some(ReadOutcome {
            status: NamespaceStatus::Ok, accepted_count: 0, eof: true,
        }));

        let mut control = ControlClient::new(
            process, namespace, ControlRequest::Handoff, page(),
        ).unwrap();
        let describe = control.make_call().unwrap();
        assert_eq!(request_deadline(describe), AbsoluteDeadline::new(0, 0));
        control.pending = None;
        control.advance(KernelCallSuccess { words: [1_000, 7, 900] }).unwrap();

        let snapshot_descriptor = control.make_call().unwrap();
        assert_eq!(request_deadline(snapshot_descriptor), short_call_end);
        control.pending = None;
        control.advance(KernelCallSuccess { words: [
            RawHandle::new(6, 1, HandleType::Buffer).unwrap().raw(),
            HANDOFF_DESCRIPTOR_BYTES as u64,
            0,
        ] }).unwrap();

        let start = control.make_call().unwrap();
        assert_eq!(request_deadline(start), short_call_end);
        control.pending = None;
        control.advance(KernelCallSuccess { words: [
            RawHandle::new(7, 1, HandleType::Invocation).unwrap().raw(), 0, 0,
        ] }).unwrap();
        control.pending = None;
        control.advance(KernelCallSuccess { words: [0; 3] }).unwrap();
        let wait = control.make_call().unwrap();
        assert_eq!(request_deadline(wait), short_call_end);
        control.pending = None;
        control.advance(KernelCallSuccess { words: [
            0, 1, pack_wait_observation(0, INVOCATION_TERMINAL),
        ] }).unwrap();

        let envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: NamespaceStatus::Ok as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [9, 0],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let envelope_bytes = envelope.encode(&mut control.page.0).unwrap();
        control.pending = None;
        control.advance(KernelCallSuccess { words: [envelope_bytes as u64, 0, 0] }).unwrap();
        control.pending = None;
        control.advance(KernelCallSuccess { words: [0; 3] }).unwrap();
        assert_eq!(control.outcome(), Some(ControlOutcome::Handoff {
            status: NamespaceStatus::Ok, started_epoch: Some(9),
        }));
    }
}
