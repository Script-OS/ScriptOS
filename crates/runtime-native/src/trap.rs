//! Typed client-side encoding for the ScriptOS Native kernel ABI.
//!
//! This module owns no kernel object, capability or execution authority. It converts the shared
//! canonical request types into the exact `a0..a7` register contract and decodes only the four
//! result registers. There is deliberately no public arbitrary-call escape hatch: new ABI
//! operations must first acquire a shared decoder schema and a typed wrapper here.

use shared::block_service::{
    BlockEndpointRequest, BlockNamespaceReply, BlockServiceProviderStatus,
};
use shared::byte_stream::{BYTE_SINK_OPERATION_WRITE, BYTE_SOURCE_OPERATION_READ};
use shared::entropy_source::{EntropySourceProviderStatus, EntropySourceRequest};
use shared::kernel_abi::{
    decode_request, is_memory_control_operation, unpack_wait_observation, AbsoluteDeadline,
    CapInvokeControl, CapInvokeRequest, CurrentExecutionRequest, DecodedKernelRequest,
    DeviceBlockNamespaceObservation, DeviceDmaBindDescriptor, DeviceMmioMapDescriptor,
    InvocationResultEnvelope, InvokeMode, KernelCall, KernelStatus, MmInitializationFailureStage,
    OperationId, ProcessBootContextObservation, ProcessNormalWorkspaceObservation, ProcessReclaimBlocker, ProcessReclaimObservation,
    ProcessReclaimPhase, RawHandle, TrapRequestWords, WaitArguments,
    WaitControlRequest, WaitControlWord, WaitOperation, AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX,
    AUDIT_STREAM_OPERATION_DRAIN, AUDIT_STREAM_OPERATION_READ_PROGRESS,
    AUDIT_STREAM_OPERATION_SEAL_PREFIX, AUDIT_STREAM_READABLE, AUDIT_STREAM_RECORD_BYTES,
    BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE, BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW,
    CLOCK_OPERATION_NOW, DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT, DEVICE_OPERATION_BIND_DMA,
    DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE, DEVICE_OPERATION_MAP_MMIO,
    DEVICE_OPERATION_UNMAP_MMIO, DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_MASK,
    DEVICE_READY_TERMINAL, ENDPOINT_FAULT_AVAILABLE, ENDPOINT_OPERATION_FAULT_RECEIVE,
    ENDPOINT_OPERATION_FAULT_REPLY, ENDPOINT_OPERATION_RECEIVE, ENDPOINT_REQUEST_AVAILABLE,
    INVOCATION_OPERATION_CANCEL, INVOCATION_OPERATION_TAKE_RESULT,
    INVOCATION_RESULT_ENVELOPE_HEADER_BYTES, INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
    INVOCATION_TERMINAL, MAX_WAIT_SPECS,
    MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
    MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT, MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
    MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
    MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
    MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
    MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS, META_OPERATION_CLOSE,
    PROCESS_CONTROL_BUFFER_MAX_BYTES, PROCESS_OPERATION_ACK_COMPLETION,
    PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT, PROCESS_OPERATION_OBSERVE_RECLAIM,
    PROCESS_OPERATION_PROGRESS_RECLAIM, PROCESS_OPERATION_READ_COMPLETION,
    PROCESS_OPERATION_STOP,
    PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES,
    RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES, REPLY_OPERATION_COMMIT, START_PERMIT_OPERATION_COMMIT,
    START_PERMIT_OPERATION_STAGE_PROCESS_SELF, START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
    START_PERMIT_READY_COMMIT_ELIGIBLE,
    START_PERMIT_READY_MASK, START_PERMIT_READY_TERMINAL,
};
use shared::memory_service::MmSystemMemoryRequest;
use shared::random_service::{RandomEndpointRequest, RandomServiceReply};
use shared::raw_store_service::{RawStoreEndpointRequest, RawStoreServiceReply};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapCall {
    call: KernelCall,
    words: TrapRequestWords,
}

impl TrapCall {
    fn cap_invoke(request: CapInvokeRequest) -> Result<Self, KernelStatus> {
        let words = TrapRequestWords {
            words: [
                request.target.raw(),
                request.control.raw(),
                request.deadline.ticks,
                u64::from(request.deadline.clock_epoch),
                request.inline_words[0],
                request.inline_words[1],
                request.descriptor.raw(),
            ],
        };
        validate_round_trip(
            KernelCall::CapInvoke,
            words,
            DecodedKernelRequest::CapInvoke(request),
        )
    }

    /// Duplicate an existing Endpoint under the exact restriction held by a control Buffer.
    pub fn duplicate_endpoint(endpoint: RawHandle, restriction: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        require_handle_type(restriction, shared::kernel_abi::HandleType::Buffer)?;
        Self::cap_invoke(CapInvokeRequest {
            target: endpoint,
            control: CapInvokeControl::new(shared::kernel_abi::META_OPERATION_DUPLICATE,
                InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(0, 0), inline_words: [0; 2], descriptor: restriction,
        })
    }

    fn wait_control(request: WaitControlRequest) -> Result<Self, KernelStatus> {
        let mut words = [0u64; 7];
        words[0] = request.control.raw();
        words[1] = request.deadline.ticks;
        words[2] = u64::from(request.deadline.clock_epoch);
        match request.arguments {
            WaitArguments::Many {
                spec_count: _,
                spec_buffer,
            } => {
                words[6] = spec_buffer.raw();
            }
            WaitArguments::One {
                target,
                interests,
                expected,
            } => {
                words[3] = target.raw();
                words[4] = u64::from(interests);
                words[5] = expected;
            }
            WaitArguments::AtomicWait {
                local_va,
                expected,
                width,
            } => {
                words[3] = local_va;
                words[4] = expected;
                words[5] = width as u64;
            }
            WaitArguments::AtomicWake {
                local_va,
                maximum_count,
                width,
            } => {
                words[3] = local_va;
                words[4] = maximum_count;
                words[5] = width as u64;
            }
        }
        validate_round_trip(
            KernelCall::WaitControl,
            TrapRequestWords { words },
            DecodedKernelRequest::WaitControl(request),
        )
    }

    /// Copy and consume the oldest terminal capsule from the generation-scoped AuditStream.
    pub fn audit_stream_drain(target: RawHandle, local_va: u64) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::AuditStream)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(AUDIT_STREAM_OPERATION_DRAIN, InvokeMode::Receive, 2, 0)
                .expect("AuditStream::Drain fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [local_va, AUDIT_STREAM_RECORD_BYTES],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Observe the closed creation-order prefix and any unique in-flight seal.
    pub fn audit_stream_read_progress(
        target: RawHandle,
        generation: u64,
    ) -> Result<Self, KernelStatus> {
        Self::audit_stream_checkpoint(target, AUDIT_STREAM_OPERATION_READ_PROGRESS, generation, 0)
    }

    /// Fix one prefix before its durable batch is published.
    pub fn audit_stream_seal_prefix(
        target: RawHandle,
        generation: u64,
        cut: u64,
    ) -> Result<Self, KernelStatus> {
        Self::audit_stream_checkpoint(target, AUDIT_STREAM_OPERATION_SEAL_PREFIX, generation, cut)
    }

    /// Return cumulative capacity only after the exact sealed cut is durable.
    pub fn audit_stream_acknowledge_prefix(
        target: RawHandle,
        generation: u64,
        cut: u64,
    ) -> Result<Self, KernelStatus> {
        Self::audit_stream_checkpoint(
            target,
            AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX,
            generation,
            cut,
        )
    }

    fn audit_stream_checkpoint(
        target: RawHandle,
        operation: OperationId,
        generation: u64,
        cut: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::AuditStream)?;
        if generation == 0 || (operation != AUDIT_STREAM_OPERATION_READ_PROGRESS && cut == 0) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let count = if operation == AUDIT_STREAM_OPERATION_READ_PROGRESS {
            1
        } else {
            2
        };
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, count, 0)
                .expect("AuditStream checkpoint control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [generation, cut],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Construct the canonical BootMonotonic Clock v1 `Now` invocation. Its zero deadline is part
    /// of the operation schema and breaks the recursion that would otherwise require `now` before
    /// a caller can construct its first finite deadline.
    pub fn clock_now(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Clock)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(CLOCK_OPERATION_NOW, InvokeMode::Blocking, 0, 0)
                .expect("Clock::Now fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Snapshot one bounded local range into a fresh immutable control Buffer. The kernel resolves
    /// `local_va` only against this ProcessSelf's current AddressSpace and never persists it.
    pub fn snapshot_control_buffer(
        process_self: RawHandle,
        local_va: u64,
        bytes: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        if local_va == 0
            || bytes == 0
            || bytes > PROCESS_CONTROL_BUFFER_MAX_BYTES
            || local_va.checked_add(bytes).is_none()
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: process_self,
            control: CapInvokeControl::new(
                PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
                InvokeMode::Blocking,
                2,
                0,
            )
            .expect("ProcessSelf::SnapshotControlBuffer fixed control is canonical"),
            deadline,
            inline_words: [local_va, bytes],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Observe the kernel-sealed BootGeneration, RootRole and SYSTEM Workspace of this exact live
    /// BootRoot. The operation returns only authority-free scalar identity and is unavailable to
    /// User subjects or a foreign/stale Process handle.
    pub fn process_describe_boot_context(
        process_self: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: process_self,
            control: CapInvokeControl::new(
                PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("ProcessSelf::DescribeBootContext fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Observe the actual protected NORMAL workspace instance. No pair is WouldBlock;
    /// the returned identity is an observation and grants no workspace admission.
    pub fn process_observe_normal_workspace(
        process_self: RawHandle, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: process_self,
            control: CapInvokeControl::new(
                shared::kernel_abi::PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE,
                InvokeMode::Blocking, 0, 0,
            ).expect("ProcessSelf::ObserveNormalWorkspace fixed control is canonical"),
            deadline, inline_words: [0, 0], descriptor: RawHandle::INVALID,
        })
    }

    /// Original exact BootRoot Assembler publishes current service readiness. The first true
    /// call fixes the cut; later observations never advance it into maintenance suffixes.
    pub fn process_boot_checkpoint(process_self: RawHandle, ready: bool, deadline: AbsoluteDeadline)
        -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        Self::cap_invoke(CapInvokeRequest { target: process_self,
            control: CapInvokeControl::new(shared::kernel_abi::PROCESS_OPERATION_BOOT_CHECKPOINT,
                InvokeMode::Blocking, 1, 0).expect("fixed checkpoint control"), deadline, inline_words: [u64::from(ready), 0],
            descriptor: RawHandle::INVALID })
    }

    /// Current exact SYSTEM/NORMAL startup checkpoint gate; absence or pending is WouldBlock.
    pub fn process_observe_interactive_gate(process_self: RawHandle, deadline: AbsoluteDeadline)
        -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        Self::cap_invoke(CapInvokeRequest { target: process_self,
            control: CapInvokeControl::new(shared::kernel_abi::PROCESS_OPERATION_OBSERVE_INTERACTIVE_GATE,
                InvokeMode::Blocking, 0, 0).expect("fixed gate control"), deadline, inline_words: [0, 0], descriptor: RawHandle::INVALID })
    }

    pub fn audit_stream_read_boot_checkpoint(target: RawHandle, generation: u64)
        -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::AuditStream)?;
        Self::cap_invoke(CapInvokeRequest { target,
            control: CapInvokeControl::new(shared::kernel_abi::AUDIT_STREAM_OPERATION_READ_BOOT_CHECKPOINT,
                InvokeMode::Blocking, 1, 0).expect("fixed checkpoint control"), deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [generation, 0], descriptor: RawHandle::INVALID })
    }

    /// Create one kernel-budgeted anonymous ByteSource/ByteSink pair using this ProcessSelf's
    /// explicitly granted CreateByteChannel right. Capacity is fixed by the kernel profile.
    pub fn process_create_byte_channel(process_self: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(process_self, shared::kernel_abi::HandleType::Process)?;
        Self::cap_invoke(CapInvokeRequest {
            target: process_self,
            control: CapInvokeControl::new(
                shared::kernel_abi::PROCESS_OPERATION_CREATE_BYTE_CHANNEL,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("ProcessSelf::CreateByteChannel fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Observe one exact ordinary Process reclaim target without advancing it.
    pub fn observe_process_reclaim(
        target: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(PROCESS_OPERATION_OBSERVE_RECLAIM, InvokeMode::Blocking, 0, 0)
                .expect("Process::ObserveReclaim fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Attempt one bounded reclaim step for the exact exit and expected sequence.
    pub fn progress_process_reclaim(
        target: RawHandle,
        exit: u64,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if exit == 0 || deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(PROCESS_OPERATION_PROGRESS_RECLAIM, InvokeMode::Blocking, 2, 0)
                .expect("Process::ProgressReclaim fixed control is canonical"),
            deadline,
            inline_words: [exit, expected_sequence],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Read the exact full CompletionRecord for an ordinary Process into caller-owned memory.
    pub fn read_process_completion(
        target: RawHandle, exit: u64, output_va: u64, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if exit == 0 || output_va == 0 || deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(PROCESS_OPERATION_READ_COMPLETION, InvokeMode::Blocking, 2, 0)
                .expect("Process::ReadCompletion fixed control is canonical"),
            deadline,
            inline_words: [exit, output_va],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Acknowledge only the exact completion exit previously accepted into the trusted owner journal.
    pub fn acknowledge_process_completion(
        target: RawHandle, exit: u64, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if exit == 0 || deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(PROCESS_OPERATION_ACK_COMPLETION, InvokeMode::Blocking, 1, 0)
                .expect("Process::AcknowledgeCompletion fixed control is canonical"),
            deadline,
            inline_words: [exit, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Ask the canonical local PM coordinator to freeze one exact live ordinary target.
    pub fn stop_process(
        target: RawHandle, lifecycle_epoch: u64, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if lifecycle_epoch == 0 || deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(PROCESS_OPERATION_STOP, InvokeMode::Blocking, 1, 0)
                .expect("Process::Stop fixed control is canonical"),
            deadline,
            inline_words: [lifecycle_epoch, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Attempt one nonblocking read into the caller's current AddressSpace.
    pub fn byte_source_read(
        source: RawHandle, output_va: u64, requested: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(source, shared::kernel_abi::HandleType::ByteSource)?;
        if (output_va == 0) != (requested == 0)
            || output_va.checked_add(requested).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: source,
            control: CapInvokeControl::new(BYTE_SOURCE_OPERATION_READ, InvokeMode::Blocking, 2, 0)
                .expect("ByteSource::Read fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [output_va, requested],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Attempt one nonblocking write from the caller's current AddressSpace.
    pub fn byte_sink_write(
        sink: RawHandle, input_va: u64, requested: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(sink, shared::kernel_abi::HandleType::ByteSink)?;
        if (input_va == 0) != (requested == 0)
            || input_va.checked_add(requested).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: sink,
            control: CapInvokeControl::new(BYTE_SINK_OPERATION_WRITE, InvokeMode::Blocking, 2, 0)
                .expect("ByteSink::Write fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [input_va, requested],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Observe the exact provider-local mapping of one already-published invocation-scoped bulk
    /// Buffer. The returned address is data, not authority, and becomes invalid when terminal
    /// cleanup starts; control and DMA-window Buffers are not accepted by this operation.
    pub fn buffer_describe_local_window(
        buffer: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(buffer, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: buffer,
            control: CapInvokeControl::new(
                BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("Buffer::DescribeLocalWindow fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Bind one receiver-owned peer Buffer to the provider's current private writable pages.
    /// The kernel validates every page before returning the ordinary local-window observation.
    pub fn buffer_describe_peer_local_window(
        buffer: RawHandle,
        local_va: u64,
        length: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(buffer, shared::kernel_abi::HandleType::Buffer)?;
        if local_va == 0 || length == 0 || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        { return Err(KernelStatus::InvalidDescriptor); }
        Self::cap_invoke(CapInvokeRequest {
            target: buffer,
            control: CapInvokeControl::new(
                BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW, InvokeMode::Blocking, 2, 0,
            ).expect("peer Buffer Describe control is canonical"),
            deadline,
            inline_words: [local_va, length],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Mint one object reference under the actual provider Endpoint Receive authority.
    pub fn endpoint_mint_service_reference(endpoint: RawHandle, descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::cap_invoke(CapInvokeRequest { target: endpoint,
            control: CapInvokeControl::new(shared::kernel_abi::ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE,
                InvokeMode::Blocking, 0, 0).unwrap(), deadline, inline_words: [0; 2], descriptor })
    }

    /// Mint after revalidating an already resolved local reference in the same kernel mutation
    /// gate. No dependency is retained: this is the child issuer's admission commit point.
    pub fn endpoint_mint_service_reference_if_live(endpoint:RawHandle,descriptor:RawHandle,
        source:RawHandle,required_rights:u64,deadline:AbsoluteDeadline,
    )->Result<Self,KernelStatus> {
        require_handle_type(endpoint,shared::kernel_abi::HandleType::Endpoint)?;
        require_handle_type(descriptor,shared::kernel_abi::HandleType::Buffer)?;
        require_handle_type(source,shared::kernel_abi::HandleType::ServiceReference)?;
        if required_rights==0 {return Err(KernelStatus::InvalidDescriptor);}
        Self::cap_invoke(CapInvokeRequest {target:endpoint,
            control:CapInvokeControl::new(shared::kernel_abi::ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE,
                InvokeMode::Blocking,2,0).unwrap(),deadline,
            inline_words:[source.raw(),required_rights],descriptor})
    }

    pub fn service_reference_resolve_environment(reference:RawHandle,destination:u64,deadline:AbsoluteDeadline)->Result<Self,KernelStatus>{
        require_handle_type(reference,shared::kernel_abi::HandleType::ServiceReference)?;
        if destination==0||destination.checked_add(shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES as u64).is_none(){return Err(KernelStatus::InvalidDescriptor);}
        Self::cap_invoke(CapInvokeRequest{target:reference,control:CapInvokeControl::new(
            shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW,InvokeMode::Blocking,2,0).unwrap(),
            deadline,inline_words:[shared::environment_service::VIEW_READ,destination],descriptor:RawHandle::INVALID})
    }
    pub fn close_service_reference(reference: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(reference, shared::kernel_abi::HandleType::ServiceReference)?;
        Self::cap_invoke(CapInvokeRequest { target: reference,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(0, 0), inline_words: [0; 2], descriptor: RawHandle::INVALID })
    }

    /// Identity retains the real provider reference; the kernel reads its immutable claims.
    pub fn handoff_user_admission(target: RawHandle, deadline: AbsoluteDeadline) -> Result<Self,KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::ServiceReference)?;
        Self::cap_invoke(CapInvokeRequest { target,
            control:CapInvokeControl::new(shared::kernel_abi::SERVICE_REFERENCE_OPERATION_HANDOFF_USER_ADMISSION,
                InvokeMode::Blocking,0,0).unwrap(),deadline,inline_words:[0;2],descriptor:RawHandle::INVALID })
    }
    /// Only the original NORMAL Assembler ProcessSelf can import the protected one-shot.
    /// Optional ordinary output receives the actual handoff key, never authority. The caller
    /// reads it only after success [real local LA, UserId observation, finite expires_ticks].
    pub fn import_user_admission(target: RawHandle, admission_key_out: Option<u64>,
        deadline: AbsoluteDeadline) -> Result<Self,KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Process)?;
        if admission_key_out.is_some_and(|address| address == 0) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest { target,
            control:CapInvokeControl::new(shared::kernel_abi::PROCESS_OPERATION_IMPORT_USER_ADMISSION,
                InvokeMode::Blocking,u8::from(admission_key_out.is_some()),0).unwrap(),deadline,
            inline_words:[admission_key_out.unwrap_or(0),0],descriptor:RawHandle::INVALID })
    }

    /// Invalidate every derived grant. Only the actual issuer may revoke.
    pub fn revoke_service_reference(reference: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(reference, shared::kernel_abi::HandleType::ServiceReference)?;
        Self::cap_invoke(CapInvokeRequest { target: reference,
            control: CapInvokeControl::new(shared::kernel_abi::SERVICE_REFERENCE_OPERATION_REVOKE,
                InvokeMode::Blocking, 0, 0).unwrap(), deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2], descriptor: RawHandle::INVALID })
    }

    /// Resolve against the expected checked deployment issuer and object interface in a control
    /// descriptor. The consumer obtains this comparison condition from immutable deployment data.
    pub fn service_reference_resolve(reference: RawHandle, required_rights: u64,
        descriptor: RawHandle, facts_va: u64, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(reference, shared::kernel_abi::HandleType::ServiceReference)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if facts_va == 0 || facts_va.checked_add(shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES as u64).is_none() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest { target: reference,
            control: CapInvokeControl::new(shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE,
                InvokeMode::Blocking, 2, 0).unwrap(), deadline,
            inline_words: [required_rights, facts_va], descriptor })
    }

    /// Receive one request into a bounded, immediately consumed local output range. The kernel
    /// validates and temporarily fixes the current provider mapping before it removes the queue
    /// head; the address is never persisted or accepted as caller identity.
    pub fn endpoint_receive(
        endpoint: RawHandle,
        local_va: u64,
        capacity: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        if local_va == 0
            || capacity < RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64
            || capacity > RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64
            || local_va.checked_add(capacity).is_none()
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: endpoint,
            control: CapInvokeControl::new(ENDPOINT_OPERATION_RECEIVE, InvokeMode::Receive, 2, 0)
                .expect("Endpoint::Receive fixed control is canonical"),
            deadline,
            inline_words: [local_va, capacity],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Receive one fixed 192-byte kernel fault envelope. The zero deadline and exact copyout
    /// shape are intrinsic to this operation; the envelope carries the opaque one-shot reply.
    pub fn endpoint_fault_receive(
        endpoint: RawHandle,
        local_va: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        let bytes = shared::fault_ipc::RECEIVED_FAULT_ENVELOPE_BYTES as u64;
        if local_va == 0 || local_va.checked_add(bytes).is_none() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: endpoint,
            control: CapInvokeControl::new(
                ENDPOINT_OPERATION_FAULT_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
            )
            .expect("Endpoint::FaultReceive fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [local_va, bytes],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Submit one fixed six-word fault reply through an immutable control Buffer snapshot.
    pub fn endpoint_fault_reply(
        endpoint: RawHandle,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::cap_invoke(CapInvokeRequest {
            target: endpoint,
            control: CapInvokeControl::new(
                ENDPOINT_OPERATION_FAULT_REPLY,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("Endpoint::FaultReply fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor,
        })
    }

    fn endpoint_invoke(
        endpoint: RawHandle,
        operation: OperationId,
        mode: InvokeMode,
        inline_count: u8,
        inline_words: [u64; 2],
        descriptor: RawHandle,
        attachment_count: u8,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(endpoint, shared::kernel_abi::HandleType::Endpoint)?;
        if operation == ENDPOINT_OPERATION_RECEIVE
            || operation.0 >= META_OPERATION_CLOSE.0
            || !matches!(mode, InvokeMode::Start | InvokeMode::Send)
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if descriptor == RawHandle::INVALID {
            if attachment_count != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
        } else {
            require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        }
        Self::cap_invoke(CapInvokeRequest {
            target: endpoint,
            control: CapInvokeControl::new(operation, mode, inline_count, attachment_count)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline,
            inline_words,
            descriptor,
        })
    }

    /// Start one reply-bearing provider invocation. Success returns a caller-local
    /// `InvocationHandle`; waiting and result consumption remain separate typed operations.
    pub fn endpoint_invoke_start(
        endpoint: RawHandle,
        operation: OperationId,
        inline_count: u8,
        inline_words: [u64; 2],
        descriptor: RawHandle,
        attachment_count: u8,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::endpoint_invoke(
            endpoint,
            operation,
            InvokeMode::Start,
            inline_count,
            inline_words,
            descriptor,
            attachment_count,
            deadline,
        )
    }

    /// Start one canonical SYSTEM MM SystemMemory request. The returned Invocation remains the
    /// caller's exact completion object; this helper neither waits for it nor treats the request
    /// id or returned reservation as authority.
    /// Commit/Decommit require the immutable control Buffer containing the request's canonical
    /// descriptor bytes; every descriptor-free method forbids a Buffer here.
    pub fn mm_system_memory_invoke_start(
        endpoint: RawHandle,
        request: MmSystemMemoryRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::mm_system_memory_invoke_start_with_guard(
            endpoint, request, descriptor, deadline, None,
        )
    }

    pub fn mm_system_memory_invoke_start_with_guard(
        endpoint: RawHandle,
        request: MmSystemMemoryRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        guard: Option<RawHandle>,
    ) -> Result<Self, KernelStatus> {
        if guard.is_some_and(|reply| {
            reply
                .decode()
                .is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Reply)
        }) || (request.descriptor_word_count() != 0
            || request.attachment_count() != 0
            || guard.is_some())
            != (descriptor != RawHandle::INVALID)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            2,
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    /// Start one canonical block resource request. Read/Write require the immutable control
    /// Buffer produced from `BlockEndpointRequest::encode_buffer_descriptor`; Flush and the
    /// namespace observation forbid one.
    /// The kernel, not this wrapper, resolves the descriptor's Invocation-scoped Buffer borrow.
    pub fn block_service_invoke_start(
        endpoint: RawHandle,
        request: BlockEndpointRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        let expected_descriptor = request.attachment_count() != 0;
        if expected_descriptor != (descriptor != RawHandle::INVALID) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            request.inline_count(),
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    /// Start a Block child guarded by the RawStore provider's exact received Reply.
    pub fn block_service_invoke_start_guarded(
        endpoint: RawHandle,
        request: BlockEndpointRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        guard: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(guard, shared::kernel_abi::HandleType::Reply)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            request.inline_count(),
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    /// Start one canonical entropy-source batch request. The immutable control Buffer carries the
    /// exact writable Borrow descriptor; physical source and DMA facts remain kernel/driver-owned.
    pub fn entropy_source_invoke_start(
        endpoint: RawHandle,
        request: EntropySourceRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        if descriptor == RawHandle::INVALID {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            0,
            [0, 0],
            descriptor,
            1,
            deadline,
        )
    }

    /// Start one typed Random service request. `RandomFill` requires an immutable control Buffer
    /// containing `RandomEndpointRequest::encode_buffer_descriptor`; DescribeState forbids one.
    pub fn random_service_invoke_start(
        endpoint: RawHandle,
        request: RandomEndpointRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        if !request.is_canonical() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let expected = request.descriptor_word_count() != 0 || request.attachment_count() != 0;
        if expected != (descriptor != RawHandle::INVALID) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if expected {
            require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        }
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            request.inline_count(),
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    /// Start one typed RawStore service request. Operations with descriptor words or attachments
    /// require an immutable control Buffer containing the exact descriptor produced by
    /// `RawStoreEndpointRequest::encode_buffer_descriptor`; operations with neither forbid one.
    pub fn raw_store_service_invoke_start(
        endpoint: RawHandle,
        request: RawStoreEndpointRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        if !request.is_canonical() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let expected = request.descriptor_word_count() != 0 || request.attachment_count() != 0;
        if expected != (descriptor != RawHandle::INVALID) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if expected {
            require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        }
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            request.inline_count(),
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    /// Start a descriptor-bearing RawStore request carrying an exact Reply OwnGuard.
    pub fn raw_store_service_invoke_start_guarded(
        endpoint: RawHandle,
        request: RawStoreEndpointRequest,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        guard: RawHandle,
    ) -> Result<Self, KernelStatus> {
        if !request.is_canonical()
            || (request.descriptor_word_count() == 0 && request.attachment_count() == 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        require_handle_type(guard, shared::kernel_abi::HandleType::Reply)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::endpoint_invoke_start(
            endpoint,
            request.operation(),
            request.inline_count(),
            request.inline_words(),
            descriptor,
            request.attachment_count(),
            deadline,
        )
    }

    pub fn pm_fetch_completion_start(
        endpoint: RawHandle, request: shared::process_service::FetchCompletionRequest,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::endpoint_invoke_start(endpoint, shared::process_service::FETCH_COMPLETION,
            2, [request.sequence(), request.offset()], RawHandle::INVALID, 0, deadline)
    }

    pub fn pm_confirm_completion_start(
        endpoint: RawHandle, request: shared::process_service::ConfirmCompletionRequest,
        descriptor: RawHandle, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::endpoint_invoke_start(endpoint, shared::process_service::CONFIRM_COMPLETION,
            2, [request.sequence(), request.outcome_word()], descriptor, 0, deadline)
    }

    /// Enqueue a one-way provider invocation. Success only proves publication; provider completion
    /// remains the Receive linearization point and no caller InvocationHandle is returned.
    pub fn endpoint_send(
        endpoint: RawHandle,
        operation: OperationId,
        inline_count: u8,
        inline_words: [u64; 2],
        descriptor: RawHandle,
        attachment_count: u8,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::endpoint_invoke(
            endpoint,
            operation,
            InvokeMode::Send,
            inline_count,
            inline_words,
            descriptor,
            attachment_count,
            deadline,
        )
    }

    /// Attempt to terminalize one pending Invocation as Cancelled. This immediate operation has
    /// no independent deadline and does not consume the later TakeResult right.
    pub fn invocation_cancel(invocation: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(invocation, shared::kernel_abi::HandleType::Invocation)?;
        Self::cap_invoke(CapInvokeRequest {
            target: invocation,
            control: CapInvokeControl::new(INVOCATION_OPERATION_CANCEL, InvokeMode::Blocking, 0, 0)
                .expect("Invocation::Cancel fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Consume one already-terminal Invocation result into the current caller AddressSpace.
    /// Pending invocations return `WouldBlock`; callers wait through the Invocation wait facet.
    pub fn invocation_take_result(
        invocation: RawHandle,
        local_va: u64,
        capacity: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(invocation, shared::kernel_abi::HandleType::Invocation)?;
        if local_va == 0
            || capacity < INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64
            || capacity > INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64
            || local_va.checked_add(capacity).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: invocation,
            control: CapInvokeControl::new(
                INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
            )
            .expect("Invocation::TakeResult fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [local_va, capacity],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Close one caller-local Invocation observation after result delivery or explicit abandon.
    /// Close never cancels an in-flight invocation; callers that require cancellation must first
    /// use `invocation_cancel`. The kernel retains the object-level one-shot result semantics and
    /// performs the canonical final-observer cleanup.
    pub fn close_invocation(invocation: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(invocation, shared::kernel_abi::HandleType::Invocation)?;
        Self::cap_invoke(CapInvokeRequest {
            target: invocation,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(Invocation) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Release one provider-local Reply observation without committing a provider result.
    /// This is the existing mechanical META Close, including after the Reply use grant
    /// expires; it does not cancel the caller's Invocation or manufacture its terminal.
    pub fn close_reply(reply: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(reply, shared::kernel_abi::HandleType::Reply)?;
        Self::cap_invoke(CapInvokeRequest {
            target: reply,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(Reply) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Read the live Reply's checked current-sender deployment without consuming the Reply.
    /// The destination is caller-local and is used synchronously by this trap only.
    pub fn reply_describe_caller_source(
        reply: RawHandle, destination: u64, deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        let request = CapInvokeRequest {
            target: reply,
            control: CapInvokeControl::new(
                shared::kernel_abi::REPLY_OPERATION_DESCRIBE_CALLER_SOURCE,
                InvokeMode::Blocking, 2, 0,
            ).ok_or(KernelStatus::InvalidDescriptor)?,
            deadline,
            inline_words: [destination, shared::caller_source::OBSERVATION_BYTES as u64],
            descriptor: RawHandle::INVALID,
        };
        shared::caller_source::validate_request(request)?;
        Self::cap_invoke(request)
    }

    /// Observe the actual origin's User context or its original local User LA. INVALID selects
    /// direct User context; a nonzero selector is resolved only in the real Reply caller table.
    pub fn reply_describe_user_scope(reply:RawHandle,caller_local_la:RawHandle,destination:u64,
        deadline:AbsoluteDeadline)->Result<Self,KernelStatus>{
        let r=CapInvokeRequest{target:reply,control:CapInvokeControl::new(
            shared::kernel_abi::REPLY_OPERATION_DESCRIBE_USER_SCOPE,InvokeMode::Blocking,2,0)
            .ok_or(KernelStatus::InvalidDescriptor)?,deadline,
            inline_words:[caller_local_la.raw(),destination],descriptor:RawHandle::INVALID};
        shared::caller_user_scope::validate_request(r)?;Self::cap_invoke(r)
    }
    /// Mint under this provider, conditional on the same Reply/origin User scope still live.
    /// The immutable public facts start with UserId, WorkspaceId, generation|ClockEpoch.
    pub fn endpoint_mint_service_reference_for_caller(endpoint:RawHandle,descriptor:RawHandle,
        reply:RawHandle,caller_local_la:RawHandle,deadline:AbsoluteDeadline)->Result<Self,KernelStatus>{
        require_handle_type(endpoint,shared::kernel_abi::HandleType::Endpoint)?;
        require_handle_type(reply,shared::kernel_abi::HandleType::Reply)?;
        require_handle_type(descriptor,shared::kernel_abi::HandleType::Buffer)?;
        if caller_local_la!=RawHandle::INVALID{require_handle_type(caller_local_la,shared::kernel_abi::HandleType::LaunchAuthority)?;}
        Self::cap_invoke(CapInvokeRequest{target:endpoint,control:CapInvokeControl::new(
            shared::kernel_abi::ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE,InvokeMode::Blocking,2,0)
            .ok_or(KernelStatus::InvalidDescriptor)?,deadline,inline_words:[reply.raw(),caller_local_la.raw()],descriptor})
    }

    /// Commit the exact provider reply. The Invocation already owns the only terminal deadline,
    /// so `a2.low32` carries provider status and `a3` stays zero; `a4/a5` remain full-width inline
    /// result words. A descriptor is present exactly when result attachments are present.
    pub fn reply_commit(
        reply: RawHandle,
        provider_status: u32,
        inline_words: [u64; 2],
        descriptor: RawHandle,
        attachment_count: u8,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(reply, shared::kernel_abi::HandleType::Reply)?;
        if descriptor == RawHandle::INVALID {
            if attachment_count != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
        } else {
            require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
            if attachment_count == 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        Self::cap_invoke(CapInvokeRequest {
            target: reply,
            control: CapInvokeControl::new(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                attachment_count,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: AbsoluteDeadline::new(provider_status as u64, 0),
            inline_words,
            descriptor,
        })
    }

    /// Commit the exact scalar-free block resource result. Buffer custody returns through the
    /// original Invocation journal and is never represented as a result attachment.
    pub fn block_service_reply_commit(
        reply: RawHandle,
        status: BlockServiceProviderStatus,
    ) -> Result<Self, KernelStatus> {
        Self::reply_commit(reply, status as u32, [0, 0], RawHandle::INVALID, 0)
    }

    /// Commit the typed namespace result. `BlockNamespaceReply` guarantees that only Success can
    /// carry geometry and that all provider failures remain scalar-free.
    pub fn block_namespace_reply_commit(
        reply: RawHandle,
        result: BlockNamespaceReply,
    ) -> Result<Self, KernelStatus> {
        Self::reply_commit(
            reply,
            result.status() as u32,
            result.inline_words(),
            RawHandle::INVALID,
            0,
        )
    }

    /// Commit one canonical raw-store service result. The shared reply type has already removed
    /// all result attachments and makes every provider failure scalar-free.
    pub fn raw_store_reply_commit(
        reply: RawHandle,
        request: RawStoreEndpointRequest,
        result: RawStoreServiceReply,
    ) -> Result<Self, KernelStatus> {
        if !result.is_valid_for(request) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::reply_commit(
            reply,
            result.status() as u32,
            result.inline_words(),
            RawHandle::INVALID,
            0,
        )
    }

    /// Commit the narrow rejection reply for a received raw-store envelope. This path is only
    /// for identity or request-shape rejection before a canonical request exists; it therefore
    /// accepts exactly the two scalar-free rejection statuses and binds the result to the
    /// operation copied from the Receive envelope.
    pub fn raw_store_rejection_reply_commit(
        reply: RawHandle,
        operation: OperationId,
        result: RawStoreServiceReply,
    ) -> Result<Self, KernelStatus> {
        if !shared::raw_store_service::RAW_STORE_SERVICE_OPERATIONS.contains(&operation)
            || result.operation() != operation
            || !matches!(
                result.status(),
                shared::raw_store_service::RawStoreProviderStatus::InvalidRequest
                    | shared::raw_store_service::RawStoreProviderStatus::NotAuthorized
            )
            || result.inline_words() != [0, 0]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::reply_commit(reply, result.status() as u32, [0, 0], RawHandle::INVALID, 0)
    }

    /// Commit one entropy-source result. Only success may publish a nonzero source epoch and
    /// batch sequence; the shared reply decoder enforces the same canonical rule for clients.
    pub fn entropy_source_reply_commit(
        reply: RawHandle,
        status: EntropySourceProviderStatus,
        source_epoch: u64,
        batch_sequence: u64,
    ) -> Result<Self, KernelStatus> {
        if matches!(status, EntropySourceProviderStatus::Success)
            != (source_epoch != 0 && batch_sequence != 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::reply_commit(
            reply,
            status as u32,
            [source_epoch, batch_sequence],
            RawHandle::INVALID,
            0,
        )
    }

    /// Commit a Random reply only after validating it against the exact received request.
    pub fn random_service_reply_commit(
        reply: RawHandle,
        request: RandomEndpointRequest,
        result: RandomServiceReply,
    ) -> Result<Self, KernelStatus> {
        if !result.is_valid_for(request) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::reply_commit(
            reply,
            result.status() as u32,
            result.inline_words(),
            RawHandle::INVALID,
            0,
        )
    }

    /// Commit the narrow rejection reply for a received Random service envelope before a
    /// canonical request exists. Only known operations and scalar-free request/authentication
    /// rejections are accepted.
    pub fn random_service_rejection_reply_commit(
        reply: RawHandle,
        operation: OperationId,
        result: RandomServiceReply,
    ) -> Result<Self, KernelStatus> {
        if !matches!(
            operation,
            shared::random_service::RANDOM_SERVICE_OPERATION_DESCRIBE_STATE
                | shared::random_service::RANDOM_SERVICE_OPERATION_FILL
        ) || result.operation() != operation
            || !matches!(
                result.status(),
                shared::random_service::RandomProviderStatus::InvalidRequest
                    | shared::random_service::RandomProviderStatus::NotAuthorized
            )
            || result.inline_words() != [0, 0]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::reply_commit(reply, result.status() as u32, [0, 0], RawHandle::INVALID, 0)
    }

    /// Construct the only canonical StartPermit `StartCommit` invocation used by assembler/PM.
    /// A request deadline is mandatory and is independent from the permit's authority ceiling.
    pub fn start_commit(
        target: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        if deadline.clock_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                START_PERMIT_OPERATION_COMMIT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("StartCommit fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Acquire the ordinary permit's target in the trusted PM's own table before Commit.
    /// An uncertain reply must be retried with this same permit/call; no second grant is minted.
    pub fn acquire_start_target_process(
        permit: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(permit, shared::kernel_abi::HandleType::StartPermit)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target: permit,
            control: CapInvokeControl::new(
                START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("AcquireTargetProcess fixed control is canonical"),
            deadline,
            inline_words: [0; 2],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Release the PM-local target observation without changing or acknowledging its target.
    pub fn close_process_coordinator(process: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(process, shared::kernel_abi::HandleType::Process)?;
        Self::cap_invoke(CapInvokeRequest {
            target: process,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Process coordinator Close fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Consume an exact AddressSpace Move with the canonical 11-word LA StartPrepare
    /// descriptor Buffer. The caller constructs the descriptor from a validated kernel
    /// metadata receipt; this wrapper fixes the invocation mode and attachment count.
    pub fn start_prepare(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::LaunchAuthority)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::LAUNCH_AUTHORITY_OPERATION_START_PREPARE,
                InvokeMode::Blocking,
                0,
                1,
            )
            .expect("StartPrepare fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Stage the prepared target process's intrinsic self grant through the exact descriptor Buffer.
    /// The kernel consumes the five descriptor words; this wrapper carries no parallel encoding.
    pub fn start_stage_process_self(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("StartStageProcessSelf fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Stage Namespace and planned extra Moves. The declared attachment count must
    /// match the canonical StageHandles Buffer.
    pub fn start_stage_handles(
        target: RawHandle,
        descriptor: RawHandle,
        attachment_count: u8,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::START_PERMIT_OPERATION_STAGE_HANDLES,
                InvokeMode::Blocking,
                0,
                attachment_count,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Birth one per-view Namespace through the original Prepared StartPermit transaction.
    /// `descriptor` must be a stable Control Buffer from `FactoryRequest::encode_descriptor`.
    pub fn start_permit_create_namespace(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::START_PERMIT_OPERATION_CREATE_NAMESPACE,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("StartPermit::CreateNamespace fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Create one ordinary Endpoint through the original Prepared StartPermit transaction.
    /// `descriptor` is the stable Control Buffer encoded by the shared CreateEndpoint codec.
    pub fn start_permit_create_endpoint(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if !shared::ordinary_endpoint::create_endpoint_deadline_is_valid(deadline) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::START_PERMIT_OPERATION_CREATE_ENDPOINT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("StartPermit::CreateEndpoint fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Start one canonical Namespace Read with the shared request codec's offset, count and E.
    /// Its 120-byte descriptor carries the exact path and Namespace Borrow pair.
    pub fn namespace_read_start(
        target: RawHandle,
        request: shared::namespace::ReadRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target
            || request.offset().checked_add(request.count()).is_none()
            || request.count() == 0
            || request.count() > shared::namespace::READ_MAX_BYTES
            || request.deadline().clock_epoch == 0
            || !request.deadline().is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::READ,
                InvokeMode::Start,
                2,
                2,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: [request.offset(), request.count()],
            descriptor,
        })
    }

    /// Start the selected loader's scalar-free minimal handoff report. The descriptor contains
    /// one exact Namespace Borrow; the provider derives identity from Kernel DescribeBinding.
    pub fn namespace_report_handoff_start(
        target: RawHandle,
        request: shared::namespace::HandoffRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target || !request.deadline().is_well_formed()
            || request.deadline().ticks == 0 || request.deadline().clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::REPORT_HANDOFF,
                InvokeMode::Start,
                0,
                1,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: [0; 2],
            descriptor,
        })
    }

    /// Report readiness from an ordinary node through its own exact Namespace view.
    pub fn namespace_report_node_ready_start(
        target: RawHandle,
        request: shared::namespace::ReportNodeReadyRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target || !request.deadline().is_well_formed()
            || request.deadline().ticks == 0 || request.deadline().clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::REPORT_NODE_READY,
                InvokeMode::Start,
                0,
                1,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: [0; 2],
            descriptor,
        })
    }

    /// Start one loader node through an exact Namespace view using its inline node ID.
    pub fn namespace_launch_node_start(
        target: RawHandle,
        request: shared::namespace::LaunchNodeRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target
            || request.node_id() == 0
            || request.deadline().ticks == 0
            || request.deadline().clock_epoch == 0
            || !request.deadline().is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::LAUNCH_NODE,
                InvokeMode::Start,
                1,
                1,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: request.inline_words(),
            descriptor,
        })
    }

    /// Stop one node previously started under this exact selected loader Namespace view.
    pub fn namespace_stop_node_start(
        target: RawHandle,
        request: shared::namespace::StopNodeRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target || request.node_id() == 0
            || request.child_epoch() == 0
            || request.deadline().ticks == 0 || request.deadline().clock_epoch == 0
            || !request.deadline().is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(shared::namespace::STOP_NODE, InvokeMode::Start, 2, 1)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: request.inline_words(),
            descriptor,
        })
    }

    /// Observe one node through the selected loader's exact Namespace view.
    pub fn namespace_observe_node_start(
        target: RawHandle,
        request: shared::namespace::ObserveNodeRequest,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target || request.node_id() == 0
            || request.child_epoch() == 0 || request.deadline().ticks == 0
            || request.deadline().clock_epoch == 0 || !request.deadline().is_well_formed()
        { return Err(KernelStatus::InvalidDescriptor); }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(shared::namespace::OBSERVE_NODE, InvokeMode::Start, 2, 1)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(),
            inline_words: request.inline_words(),
            descriptor,
        })
    }

    /// Ordinary User Action requests retain the actual Namespace binding as attachment zero.
    pub fn namespace_user_action_start(target: RawHandle,
        request: shared::namespace::user_actions::Request, descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if request.namespace() != target { return Err(KernelStatus::InvalidDescriptor); }
        Self::cap_invoke(CapInvokeRequest { target,
            control: CapInvokeControl::new(request.operation(), InvokeMode::Start, 2, request.attachment_count())
                .ok_or(KernelStatus::InvalidDescriptor)?,
            deadline: request.deadline(), inline_words: request.inline_words(), descriptor })
    }

    /// Read the holder's actual Namespace grant end; `(0, 0)` is only this op's marker.
    pub fn namespace_describe_grant(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::DESCRIBE_GRANT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("Namespace::DescribeGrant fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Describe one exact received Namespace call scope. The selector is derived from its
    /// Invocation Handle's slot and generation and never serves as authority by itself.
    pub fn namespace_describe_binding(
        target: RawHandle,
        received_call: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        let call = received_call
            .decode()
            .filter(|parts| parts.kind == shared::kernel_abi::HandleType::Invocation)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::namespace::DESCRIBE_BINDING,
                InvokeMode::Blocking,
                2,
                0,
            )
            .expect("Namespace::DescribeBinding fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [u64::from(call.slot), u64::from(call.generation)],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Release a local ordinary initial view after a failed launch restored its Move.
    pub fn close_initial_handle(target: RawHandle) -> Result<Self, KernelStatus> {
        if target.decode().is_none_or(|parts| !matches!(parts.kind,
            shared::kernel_abi::HandleType::Namespace | shared::kernel_abi::HandleType::Clock
                | shared::kernel_abi::HandleType::Endpoint | shared::kernel_abi::HandleType::ByteSource
                | shared::kernel_abi::HandleType::ByteSink | shared::kernel_abi::HandleType::ServiceReference)) {
            return Err(KernelStatus::WrongHandleType);
        }
        Self::cap_invoke(CapInvokeRequest { target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close initial view has fixed canonical control"),
            deadline: AbsoluteDeadline::new(0, 0), inline_words: [0, 0], descriptor: RawHandle::INVALID })
    }

    /// Close one caller-local per-view Namespace observation after its final Read has closed.
    pub fn close_namespace(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Namespace)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(Namespace) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Close the exact local StartPermit observation. Before commit this is the typed lifecycle
    /// abort operation; after commit it only releases the observation. It is never generic Close.
    pub fn close_start_permit(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(StartPermit) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Close one caller-local immutable control Buffer after its exact consumer has copied it.
    /// This only releases the current HandleTable entry; it does not revoke another holder or
    /// turn Buffer identity into a reusable descriptor cache.
    pub fn close_control_buffer(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Buffer)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(Buffer) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Copy the original 200-byte sealed observation into the current caller's writable range.
    /// The storage must remain exclusive and live until invoke returns. On any failure discard
    /// the entire output, including a prefix written before a user-access fault.
    pub fn read_source_observation(
        target: RawHandle,
        local_va: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Source)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION,
                InvokeMode::Blocking,
                2,
                0,
            )
            .expect("Source observation fixed control"),
            deadline,
            inline_words: [local_va, shared::sealed_object::OBSERVATION_BYTES as u64],
            descriptor: RawHandle::INVALID,
        })
    }

    /// The exclusive output range must stay live until invoke returns. Discard all bytes on
    /// error, including any prefix copied before a user fault or deadline failure.
    pub fn read_source_content(
        target: RawHandle,
        local_va: u64,
        offset: u64,
        bytes: usize,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Source)?;
        if offset > u32::MAX as u64 || bytes > u32::MAX as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::sealed_object::SOURCE_OPERATION_READ_CONTENT,
                InvokeMode::Blocking,
                2,
                0,
            )
            .expect("Source content fixed control"),
            deadline,
            inline_words: [local_va, offset << 32 | bytes as u64],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Output must remain exclusive until the call returns; discard all bytes on failure.
    pub fn read_buffer_control(
        target: RawHandle,
        local_va: u64,
        offset: u64,
        bytes: usize,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Buffer)?;
        if offset > u32::MAX as u64
            || bytes == 0
            || bytes > shared::kernel_abi::BUFFER_CONTROL_READ_MAX_BYTES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::BUFFER_OPERATION_READ_CONTROL,
                InvokeMode::Blocking,
                2,
                0,
            )
            .expect("Buffer control read"),
            deadline,
            inline_words: [local_va, offset << 32 | bytes as u64],
            descriptor: RawHandle::INVALID,
        })
    }

    pub fn close_source(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Source)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(Source) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Drop the unique ordinary AS reference. Physical reclamation remains owned
    /// by the kernel's original D130 path and may finish after this local Close.
    pub fn close_address_space(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::AddressSpace)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(AddressSpace) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    pub fn narrow_system_launch_authority(
        issuer: RawHandle,
        descriptor: RawHandle,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(issuer, shared::kernel_abi::HandleType::LaunchAuthority)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        Self::cap_invoke(CapInvokeRequest {
            target: issuer,
            control: CapInvokeControl::new(
                shared::kernel_abi::LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("SYSTEM narrow fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor,
        })
    }

    pub fn close_system_launch_authority(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::LaunchAuthority)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                .expect("Close(LA) fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Describe the single sealed `RO+NX` import window already installed in the current exact MM
    /// AddressSpace. No caller address, Buffer or cursor participates in this operation.
    pub fn boot_memory_import_window_describe(target: RawHandle) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::BootMemoryHandoff)?;
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("BootMemoryHandoff::ImportWindowDescribe fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    fn memory_control_invoke(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::MemoryControl)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0)
                .expect("MemoryControl v3 fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Construct the C4 anonymous MemoryControl transaction.  The shared operation roster is
    /// checked before building a call so a C3 client reports UnsupportedOperation without
    /// manufacturing an op7 trap frame.
    pub fn memory_control_transact_anonymous(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        if !is_memory_control_operation(MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS) {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS,
            descriptor,
            deadline,
        )
    }

    pub fn memory_control_source_factory(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        let operation = shared::kernel_abi::MEMORY_CONTROL_OPERATION_SOURCE_FACTORY;
        if !is_memory_control_operation(operation) {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Self::memory_control_invoke(target, operation, descriptor, deadline)
    }

    pub fn memory_control_ordinary_creator(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        let operation = shared::kernel_abi::MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR;
        if !is_memory_control_operation(operation) {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Self::memory_control_invoke(target, operation, descriptor, deadline)
    }

    /// Project one MM-selected device virtual range. `descriptor` must contain the exact
    /// five-word `MemoryControlDeviceLayoutRequest::Project` encoding.
    pub fn memory_control_project_device_layout(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
            descriptor,
            deadline,
        )
    }

    /// Cancel an exact reservation that is still DeviceReserved.
    pub fn memory_control_cancel_device_layout(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
            descriptor,
            deadline,
        )
    }

    /// Observe one exact projection for lost-result recovery; this does not authorize mutation.
    pub fn memory_control_observe_device_layout(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
            descriptor,
            deadline,
        )
    }

    /// Acknowledge the exact Released terminal fact and permit projection generation advance.
    pub fn memory_control_acknowledge_device_layout_release(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
            descriptor,
            deadline,
        )
    }

    /// Publish one machine-approved, boot-resident pinned DMA window. The descriptor contains
    /// only the exact target AS/Process, request id and profile key selectors.
    pub fn memory_control_publish_pinned_dma_window(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
            descriptor,
            deadline,
        )
    }

    /// Publish one machine-approved ordinary bulk Buffer. SYSTEM MM has already selected and
    /// sealed the provider reservation/GVA encoded by the descriptor; the kernel derives the
    /// provider identity and exact mapping shape from the profile.
    pub fn memory_control_publish_bulk_buffer_window(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::memory_control_invoke(
            target,
            MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
            descriptor,
            deadline,
        )
    }

    /// Map one SYSTEM-MM-reserved virtual range through a DeviceHandle. `descriptor` is the
    /// immutable Buffer snapshot of an exact [`DeviceMmioMapDescriptor`]; the typed result must be
    /// checked against that local descriptor with [`KernelCallSuccess::expect_device_mmio_map`].
    pub fn device_map_mmio(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(DEVICE_OPERATION_MAP_MMIO, InvokeMode::Blocking, 0, 0)
                .expect("Device::MapMmio fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Tear down one exact Device MMIO mapping key. Cleanup deliberately has the canonical zero
    /// deadline so expiration of the original MapMmio grant cannot strand a live aperture.
    pub fn device_unmap_mmio(target: RawHandle, mapping_key: u64) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        if mapping_key == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(DEVICE_OPERATION_UNMAP_MMIO, InvokeMode::Blocking, 1, 0)
                .expect("Device::UnmapMmio fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [mapping_key, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Bind one SYSTEM-MM-pinned Buffer window to a Device domain. `descriptor` is the immutable
    /// control snapshot of an exact [`DeviceDmaBindDescriptor`], not the DMA Buffer itself.
    pub fn device_bind_dma(
        target: RawHandle,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        require_handle_type(descriptor, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(DEVICE_OPERATION_BIND_DMA, InvokeMode::Blocking, 0, 0)
                .expect("Device::BindDma fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor,
        })
    }

    /// Read the machine-policy projection of the one normal block suffix. The operation returns
    /// no physical device identity or lease and is available only on the exact live Block Device
    /// granted to this driver.
    pub fn device_describe_block_namespace(
        target: RawHandle,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                InvokeMode::Blocking,
                0,
                0,
            )
            .expect("Device::DescribeBlockNamespace fixed control is canonical"),
            deadline,
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    /// Complete the exact interrupt claim observed from the Device WaitSource. Cleanup uses the
    /// canonical zero deadline so a claimed physical source cannot be stranded by grant expiry.
    pub fn device_acknowledge_interrupt(
        target: RawHandle,
        readiness_sequence: u64,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        if readiness_sequence == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::cap_invoke(CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                InvokeMode::Blocking,
                1,
                0,
            )
            .expect("Device::AcknowledgeInterrupt fixed control is canonical"),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [readiness_sequence, 0],
            descriptor: RawHandle::INVALID,
        })
    }

    fn current_execution(request: CurrentExecutionRequest) -> Result<Self, KernelStatus> {
        let mut words = [0u64; 7];
        words[0] = request.operation() as u64;
        match request {
            CurrentExecutionRequest::Yield => {}
            CurrentExecutionRequest::ThreadExit { status } => {
                words[1] = u64::from(status);
            }
            CurrentExecutionRequest::ProcessExitDeclare {
                status,
                requested_reason,
            } => {
                words[1] = u64::from(status);
                words[2] = u64::from(requested_reason);
            }
            CurrentExecutionRequest::BootRootReady {
                ready_contract_digest,
            } => {
                for (index, chunk) in ready_contract_digest.chunks_exact(8).enumerate() {
                    words[index + 1] = u64::from_le_bytes(
                        chunk
                            .try_into()
                            .expect("chunks_exact produces eight-byte words"),
                    );
                }
            }
            CurrentExecutionRequest::BootRootReadyFailed {
                status,
                mm_stage,
                failure_digest,
            } => {
                words[1] = u64::from(status) | (mm_stage.map_or(0, |stage| stage as u64) << 32);
                for (index, chunk) in failure_digest.chunks_exact(8).enumerate() {
                    words[index + 2] = u64::from_le_bytes(
                        chunk
                            .try_into()
                            .expect("chunks_exact produces eight-byte words"),
                    );
                }
            }
            CurrentExecutionRequest::BootInstallFaultReplyKey { source } => {
                words[1] = source;
            }
            CurrentExecutionRequest::PmDiscoverReclaimTarget { cursor, deadline } => {
                words[1] = u64::from(cursor);
                words[2] = deadline.ticks;
                words[3] = u64::from(deadline.clock_epoch);
            }
        }
        let words = TrapRequestWords { words };
        validate_round_trip(
            KernelCall::CurrentExecution,
            words,
            DecodedKernelRequest::CurrentExecution(request),
        )
    }

    pub fn yield_now() -> Self {
        Self::current_execution(CurrentExecutionRequest::Yield)
            .expect("the fixed Yield request is canonical")
    }

    /// Inspect one physical slot under the actual sealed current PM's authority. Unknown
    /// results must retain this exact call/cursor; this wrapper creates no lifecycle proof.
    pub fn pm_discover_reclaim_target(
        cursor: u32,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::PmDiscoverReclaimTarget {
            cursor,
            deadline,
        })
    }

    /// Wait on a caller-owned immutable array of canonical `WaitSpec` values.
    pub fn wait_many(
        spec_buffer: RawHandle,
        spec_count: u8,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(spec_buffer, shared::kernel_abi::HandleType::Buffer)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if spec_count == 0 || spec_count > MAX_WAIT_SPECS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_control(WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitMany, spec_count)
                .expect("validated WaitMany spec count is canonical"),
            deadline,
            arguments: WaitArguments::Many {
                spec_count,
                spec_buffer,
            },
        })
    }

    /// Sleep until the finite absolute deadline without creating a separate timer object.
    pub fn sleep_until(deadline: AbsoluteDeadline) -> Result<Self, KernelStatus> {
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_control(WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitMany, 0)
                .expect("zero-spec WaitMany sleep is canonical"),
            deadline,
            arguments: WaitArguments::Many {
                spec_count: 0,
                spec_buffer: RawHandle::INVALID,
            },
        })
    }

    /// Construct the canonical inline fast path for one typed wait source.
    fn wait_one(
        target: RawHandle,
        interests: u32,
        expected: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        Self::wait_control(WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0)
                .expect("WaitOne has the canonical zero spec count"),
            deadline,
            arguments: WaitArguments::One {
                target,
                interests,
                expected,
            },
        })
    }

    /// Wait for one exact child StartPermit without creating a boot-only wait object or buffer.
    /// Success is only an observed level/sequence; StartCommit remains the authority recheck.
    pub fn wait_start_permit(
        target: RawHandle,
        interests: u32,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::StartPermit)?;
        if interests == 0 || interests & !START_PERMIT_READY_MASK != 0 || deadline.clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_one(target, interests, expected_sequence, deadline)
    }

    /// Wait for the only Invocation v1 readiness predicate without introducing a separate
    /// completion object. This wait never cancels the still-pending Invocation.
    pub fn wait_invocation_terminal(
        target: RawHandle,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Invocation)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_one(target, INVOCATION_TERMINAL, expected_sequence, deadline)
    }

    pub fn wait_audit_stream_readable(
        target: RawHandle,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::AuditStream)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_one(target, AUDIT_STREAM_READABLE, expected_sequence, deadline)
    }

    /// Wait for one provider-side Endpoint request. Receive remains a separate atomic delivery
    /// operation so no user output address survives while this Thread is parked.
    pub fn wait_endpoint_request(
        target: RawHandle,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Endpoint)?;
        if deadline.clock_epoch == 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_endpoint_request_with_interests(
            target,
            ENDPOINT_REQUEST_AVAILABLE,
            expected_sequence,
            deadline,
        )
    }

    /// Wait on the MM endpoint's ordinary and fault readiness bitmap. Other endpoints may only
    /// request the ordinary bit; the shared decoder still rejects every unrelated bit.
    pub fn wait_endpoint_request_with_interests(
        target: RawHandle,
        interests: u32,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Endpoint)?;
        if interests == 0
            || interests & !(ENDPOINT_REQUEST_AVAILABLE | ENDPOINT_FAULT_AVAILABLE) != 0
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_one(target, interests, expected_sequence, deadline)
    }

    /// Wait on the Device's single interrupt/terminal source. The returned sequence and level are
    /// observations only; interrupt completion still requires the exact Device handle and the
    /// observed sequence through [`Self::device_acknowledge_interrupt`].
    pub fn wait_device(
        target: RawHandle,
        interests: u32,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
    ) -> Result<Self, KernelStatus> {
        require_handle_type(target, shared::kernel_abi::HandleType::Device)?;
        if interests == 0 || interests & !DEVICE_READY_MASK != 0 || !deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::wait_one(target, interests, expected_sequence, deadline)
    }

    pub fn thread_exit(status: u32) -> Self {
        Self::current_execution(CurrentExecutionRequest::ThreadExit { status })
            .expect("the fixed ThreadExit request is canonical")
    }

    pub fn process_exit_declare(status: u32, requested_reason: u32) -> Self {
        Self::current_execution(CurrentExecutionRequest::ProcessExitDeclare {
            status,
            requested_reason,
        })
        .expect("the fixed ProcessExitDeclare request is canonical")
    }

    /// Declare an initialized ordinary BootRoot interface contract. The digest is the only
    /// caller-provided fact; the kernel derives generation/root/process/start identity from the
    /// current Live StartFact and rejects SYSTEM MM at its private handoff boundary.
    pub fn boot_root_ready(ready_contract_digest: [u8; 32]) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::BootRootReady {
            ready_contract_digest,
        })
    }

    /// Declare an ordinary BootRoot initialization failure. The kernel binds this report to the
    /// current Live StartFact and closes it through the generation-aware D90 transaction; PM and
    /// SYSTEM MM are deliberately rejected by their wider typed gates.
    pub fn boot_root_ready_failed(
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::BootRootReadyFailed {
            status,
            mm_stage: None,
            failure_digest,
        })
    }

    /// Report one recoverable pre-Ready SYSTEM MM initialization attempt. This is the only helper
    /// that may set `a1.high32`; the production router binds it to the exact sealed MM root and
    /// updates pending diagnostics without terminating the process or generation.
    pub fn boot_mm_initialization_failed(
        stage: MmInitializationFailureStage,
        status: KernelStatus,
        failure_digest: [u8; 32],
    ) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::BootRootReadyFailed {
            status: status as u32,
            mm_stage: Some(stage),
            failure_digest,
        })
    }

    /// Request the kernel to synchronously read exactly 32 bytes from the current Ready Entropy
    /// BootRoot's SystemSecret mapping and install the one-shot fault-reply key. `source` is a
    /// current-process address, never a transferable object or key-bearing wire value.
    pub fn boot_install_fault_reply_key(source: u64) -> Result<Self, KernelStatus> {
        Self::current_execution(CurrentExecutionRequest::BootInstallFaultReplyKey { source })
    }

    pub const fn call(self) -> KernelCall {
        self.call
    }

    pub const fn words(self) -> TrapRequestWords {
        self.words
    }
}

fn require_handle_type(
    target: RawHandle,
    expected: shared::kernel_abi::HandleType,
) -> Result<(), KernelStatus> {
    match target.decode() {
        Some(parts) if parts.kind == expected => Ok(()),
        Some(_) => Err(KernelStatus::WrongHandleType),
        None => Err(KernelStatus::InvalidHandle),
    }
}

fn validate_round_trip(
    call: KernelCall,
    words: TrapRequestWords,
    expected: DecodedKernelRequest,
) -> Result<TrapCall, KernelStatus> {
    let decoded = decode_request(call as u64, words)?;
    if decoded != expected {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(TrapCall { call, words })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelCallError {
    Kernel(KernelStatus),
    UnknownKernelStatus(u64),
    NonCanonicalFailure(KernelStatus),
    NonCanonicalSuccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelCallSuccess {
    pub words: [u64; 3],
}

/// Exact handles returned by ProcessSelf::CreateByteChannel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteChannelCreateSuccess {
    source: RawHandle,
    sink: RawHandle,
}

impl ByteChannelCreateSuccess {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let [source_raw, sink_raw, reserved] = result.words;
        let source = RawHandle::from_raw_unchecked(source_raw);
        let sink = RawHandle::from_raw_unchecked(sink_raw);
        if reserved != 0
            || source == sink
            || source.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::ByteSource)
            || sink.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::ByteSink)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { source, sink })
    }

    pub const fn source(self) -> RawHandle { self.source }
    pub const fn sink(self) -> RawHandle { self.sink }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditStreamDrainSuccess {
    copied_bytes: u64,
}

impl AuditStreamDrainSuccess {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words != [AUDIT_STREAM_RECORD_BYTES, 0, 0] {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            copied_bytes: result.words[0],
        })
    }

    pub const fn copied_bytes(self) -> u64 {
        self.copied_bytes
    }
}

/// Canonical result of a local AuditStream progress, seal, or acknowledgement operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditStreamPrefixSuccess {
    pub cut: u64,
    pub delivered: u32,
    pub withdrawn: u32,
    pub in_flight_cut: u64,
}

impl AuditStreamPrefixSuccess {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let [cut, counts, in_flight_cut] = result.words;
        let delivered = counts as u32;
        let withdrawn = (counts >> 32) as u32;
        let closed = u64::from(delivered) + u64::from(withdrawn);
        if closed > shared::system_boot::AUDIT_SPOOL_RECORD_CAPACITY
            || closed > cut
            || in_flight_cut > cut
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            cut,
            delivered,
            withdrawn,
            in_flight_cut,
        })
    }
}

/// Canonical result of one Process reclaim observation or attempted progress call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessReclaimResult {
    observation: ProcessReclaimObservation,
}

/// Exact acknowledgement that the PM's Stop request has published D90 for this generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessStopResult {
    exit: u64,
    lifecycle_epoch: u64,
}

impl ProcessStopResult {
    pub fn from_call_success(
        expected_epoch: u64,
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        if expected_epoch == 0 || result.words[0] == 0
            || result.words[1] != expected_epoch || result.words[2] != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { exit: result.words[0], lifecycle_epoch: expected_epoch })
    }

    pub const fn exit(self) -> u64 { self.exit }
    pub const fn lifecycle_epoch(self) -> u64 { self.lifecycle_epoch }
}

impl ProcessReclaimResult {
    pub fn from_observe_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let observation = ProcessReclaimObservation::from_result_words(result.words)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        if observation.blocker() != ProcessReclaimBlocker::None {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { observation })
    }

    pub fn from_progress_success(
        exit: u64,
        expected_sequence: u64,
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        let observation = ProcessReclaimObservation::from_result_words(result.words)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        if exit == 0
            || observation.exit() != exit
            || observation.sequence() < expected_sequence
            || !matches!(observation.phase(), ProcessReclaimPhase::ExitPending | ProcessReclaimPhase::Reclaiming | ProcessReclaimPhase::Completed)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { observation })
    }

    pub const fn observation(self) -> ProcessReclaimObservation { self.observation }
}

/// Decode caller-copied completion bytes and bind them to the echoed Process slot/generation,
/// expected exit, and the epoch already observed by the PM.
pub fn decode_process_completion_record(
    result: KernelCallSuccess, expected_exit: u64, expected_epoch: u64, bytes: &[u8],
) -> Result<shared::completion_record::CompletionRecordObservation, KernelCallError> {
    use shared::completion_record::{CompletionRecordObservation, COMPLETION_RECORD_BYTES};
    use shared::kernel_abi::{HandleType, RawHandle};
    let (slot, generation) = (result.words[1], result.words[2]);
    if expected_exit == 0 || expected_epoch == 0
        || result.words[0] != COMPLETION_RECORD_BYTES as u64
        || slot > u32::MAX as u64 || generation == 0 || generation > RawHandle::GENERATION_MASK
    {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    let record = CompletionRecordObservation::decode(bytes)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let identity = record.identity;
    if identity.process.kind != HandleType::Process
        || identity.process.slot as u64 != slot
        || identity.process.generation as u64 != generation
        || identity.exit != expected_exit
        || record.termination.lifecycle_epoch != expected_epoch
    {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok(record)
}

/// Decode the exact acknowledgement outcome relative to a cached target generation.
pub fn decode_process_completion_ack(
    result: KernelCallSuccess, expected_generation: u32,
) -> Result<shared::kernel_abi::ProcessCompletionAckOutcome, KernelCallError> {
    shared::kernel_abi::ProcessCompletionAckOutcome::from_result_words(result.words, expected_generation)
        .ok_or(KernelCallError::NonCanonicalSuccess)
}

pub fn process_boot_context_from_call_success(
    result: KernelCallSuccess,
) -> Result<ProcessBootContextObservation, KernelCallError> {
    ProcessBootContextObservation::from_result_words(result.words)
        .ok_or(KernelCallError::NonCanonicalSuccess)
}

/// Decode a freshly minted caller-local ServiceReference. The scalar object key is never a handle.
pub fn service_reference_from_call_success(result: KernelCallSuccess) -> Result<RawHandle, KernelCallError> {
    let reference = RawHandle::from_raw_unchecked(result.words[0]);
    if result.words[1..] != [0; 2] || reference.decode().is_none_or(|p|
        p.kind != shared::kernel_abi::HandleType::ServiceReference) {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok(reference)
}

/// Public UserId/expiry are observations; only the returned local LA is launch authority.
pub fn user_launch_authority_from_call_success(result: KernelCallSuccess)
    -> Result<(RawHandle,u64,u64),KernelCallError> {
    let authority=RawHandle::from_raw_unchecked(result.words[0]);
    if authority.decode().is_none_or(|parts|parts.kind!=shared::kernel_abi::HandleType::LaunchAuthority)
        || result.words[1]==0 || result.words[2]==0 { return Err(KernelCallError::NonCanonicalSuccess); }
    Ok((authority,result.words[1],result.words[2]))
}

/// The successful kernel Resolve already compared the exact live issuer and object interface.
/// Actual EnvView key and finite protected grant expiry, not the RPC execution deadline.
pub fn environment_view_from_call_success(r:KernelCallSuccess)->Result<(u64,u64),KernelCallError>{
    if r.words[0]==0||r.words[1]!=shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES as u64||r.words[2]==0{return Err(KernelCallError::NonCanonicalSuccess);}Ok((r.words[0],r.words[2]))
}
pub fn service_reference_local_key_from_call_success(result: KernelCallSuccess)
    -> Result<u64, KernelCallError> {
    if result.words[0] == 0 || result.words[1..] != [shared::kernel_abi::SERVICE_REFERENCE_FACT_BYTES as u64, 0] {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok(result.words[0])
}

pub fn process_normal_workspace_from_call_success(
    result: KernelCallSuccess,
) -> Result<ProcessNormalWorkspaceObservation, KernelCallError> {
    ProcessNormalWorkspaceObservation::from_result_words(result.words)
        .ok_or(KernelCallError::NonCanonicalSuccess)
}

/// Caller-local immutable Buffer created by `ProcessSelf::SnapshotControlBuffer`.
///
/// This is only a typed decoding result. The handle remains an owned entry in the caller's table
/// and must be closed after the exact descriptor consumer returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlBufferSnapshot {
    handle: RawHandle,
    byte_count: u64,
}

impl ControlBufferSnapshot {
    pub fn from_call_success(
        result: KernelCallSuccess,
        expected_byte_count: u64,
    ) -> Result<Self, KernelCallError> {
        if expected_byte_count == 0
            || expected_byte_count > PROCESS_CONTROL_BUFFER_MAX_BYTES
            || result.words[1] != expected_byte_count
            || result.words[2] != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let handle = RawHandle::from_raw_unchecked(result.words[0]);
        require_handle_type(handle, shared::kernel_abi::HandleType::Buffer)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        Ok(Self {
            handle,
            byte_count: expected_byte_count,
        })
    }

    pub const fn handle(self) -> RawHandle {
        self.handle
    }

    pub const fn byte_count(self) -> u64 {
        self.byte_count
    }
}

/// Caller-local Invocation handle returned by Endpoint Start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationStartResult {
    invocation: RawHandle,
}

/// Exact caller-local SYSTEM child observation returned by LA op2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemLaunchNarrowResult {
    authority: RawHandle,
    deadline: shared::kernel_abi::AbsoluteDeadline,
}

impl SystemLaunchNarrowResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let authority = RawHandle::from_raw_unchecked(result.words[0]);
        require_handle_type(authority, shared::kernel_abi::HandleType::LaunchAuthority)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        let deadline = shared::kernel_abi::AbsoluteDeadline::new(
            result.words[1],
            u32::try_from(result.words[2]).map_err(|_| KernelCallError::NonCanonicalSuccess)?,
        );
        if deadline.ticks == 0
            || deadline.ticks == u64::MAX
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { authority, deadline })
    }

    pub const fn authority(self) -> RawHandle {
        self.authority
    }

    pub const fn deadline(self) -> shared::kernel_abi::AbsoluteDeadline {
        self.deadline
    }
}

impl InvocationStartResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words[1..] != [0, 0] {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let invocation = RawHandle::from_raw_unchecked(result.words[0]);
        require_handle_type(invocation, shared::kernel_abi::HandleType::Invocation)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        Ok(Self { invocation })
    }

    pub const fn invocation(self) -> RawHandle {
        self.invocation
    }
}

/// Exact bytes copied into the caller's result-envelope range by one successful TakeResult.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationTakeResultDelivery {
    envelope_bytes: usize,
}

impl InvocationTakeResultDelivery {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words[0] < INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64
            || result.words[0] > INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64
            || result.words[1] != 0
            || result.words[2] != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            envelope_bytes: result.words[0] as usize,
        })
    }

    pub const fn envelope_bytes(self) -> usize {
        self.envelope_bytes
    }
}

/// Typed caller-local RawStore invocation. This only binds the canonical request to the started
/// Invocation handle so later TakeResult decoding and final close stay operation-bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreInvocation {
    request: RawStoreEndpointRequest,
    invocation: RawHandle,
}

impl RawStoreInvocation {
    pub fn from_call_success(
        request: RawStoreEndpointRequest,
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        if !request.is_canonical() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let invocation = InvocationStartResult::from_call_success(result)?.invocation();
        Ok(Self {
            request,
            invocation,
        })
    }

    pub const fn request(self) -> RawStoreEndpointRequest {
        self.request
    }

    pub const fn invocation(self) -> RawHandle {
        self.invocation
    }

    pub fn take_result(self, local_va: u64, capacity: u64) -> Result<TrapCall, KernelStatus> {
        TrapCall::invocation_take_result(self.invocation, local_va, capacity)
    }

    pub fn decode_result(
        self,
        envelope: InvocationResultEnvelope,
    ) -> Result<RawStoreServiceReply, shared::raw_store_service::RawStoreServiceProtocolError> {
        RawStoreServiceReply::decode(self.request, envelope)
    }

    pub fn close(self) -> Result<TrapCall, KernelStatus> {
        TrapCall::close_invocation(self.invocation)
    }
}

/// Provider-local handles and request-envelope length returned by Endpoint Receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointReceiveDelivery {
    reply: Option<RawHandle>,
    envelope_bytes: usize,
}

impl EndpointReceiveDelivery {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words[1] < RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64
            || result.words[1] > RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64
            || result.words[2] != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let reply = if result.words[0] == 0 {
            None
        } else {
            let handle = RawHandle::from_raw_unchecked(result.words[0]);
            require_handle_type(handle, shared::kernel_abi::HandleType::Reply)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            Some(handle)
        };
        Ok(Self {
            reply,
            envelope_bytes: result.words[1] as usize,
        })
    }

    pub const fn reply(self) -> Option<RawHandle> {
        self.reply
    }

    pub const fn envelope_bytes(self) -> usize {
        self.envelope_bytes
    }
}

/// Fixed result of Endpoint::FaultReceive. The envelope itself contains the reply capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultReceiveDelivery;

impl FaultReceiveDelivery {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words
            == [
                shared::fault_ipc::RECEIVED_FAULT_ENVELOPE_BYTES as u64,
                0,
                0,
            ]
        {
            Ok(Self)
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    }
}

/// Exact result of Endpoint::FaultReply: outcome 1..4, failure detail only for outcome 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultReplySuccess {
    outcome: u32,
    detail: u32,
}

impl FaultReplySuccess {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let outcome = result.words[0];
        let detail = result.words[1];
        if outcome == 0
            || outcome > 4
            || result.words[2] != 0
            || (outcome != 3 && detail != 0)
            || (outcome == 3 && detail != 1 && detail != 2)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            outcome: outcome as u32,
            detail: detail as u32,
        })
    }

    pub const fn outcome(self) -> u32 {
        self.outcome
    }

    pub const fn detail(self) -> u32 {
        self.detail
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMonotonicInstant {
    ticks: u64,
    clock_epoch: u32,
    frequency: u64,
}

/// Typed observation returned by a successful StartCommit. It is not a transferable receipt or
/// an authorization object; the kernel-owned StartFact remains the lifecycle truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartCommitResult {
    Started {
        lifecycle_epoch: u64,
        start_commit_sequence: u64,
    },
    TargetFailed {
        lifecycle_epoch: u64,
        status: KernelStatus,
    },
}

/// Authority-free description of the immutable bootstrap window. The GVA is meaningful only in
/// the current exact MM AddressSpace while the handoff remains Armed; this value is not authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportWindowDescription {
    window_gva: u64,
    exact_byte_count: u64,
    schema_revision: u32,
}

/// Authority-free observation returned by MemoryControl::ObserveDeviceLayoutReservation.
/// The exact MemoryControl operation remains the authority recheck for every subsequent action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlDeviceLayoutObservation(
    shared::kernel_abi::MemoryControlDeviceLayoutObservation,
);

impl MemoryControlDeviceLayoutObservation {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        shared::kernel_abi::MemoryControlDeviceLayoutObservation::from_result_words(result.words)
            .map(Self)
            .ok_or(KernelCallError::NonCanonicalSuccess)
    }

    pub const fn get(self) -> shared::kernel_abi::MemoryControlDeviceLayoutObservation {
        self.0
    }
}

/// Authority-free provider-local mapping observation returned by
/// `Buffer::DescribeLocalWindow`. Keeping it as a typed decoder prevents arbitrary success words
/// from being used as an address/length pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferLocalWindowObservation(shared::kernel_abi::BufferLocalWindowObservation);

impl BufferLocalWindowObservation {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        shared::kernel_abi::BufferLocalWindowObservation::from_result_words(result.words)
            .map(Self)
            .ok_or(KernelCallError::NonCanonicalSuccess)
    }

    pub const fn get(self) -> shared::kernel_abi::BufferLocalWindowObservation {
        self.0
    }
}

/// Authority-free typed success returned by a MemoryControl v3 Buffer-window publication. The
/// Buffer handle remains meaningful only in the current SYSTEM MM handle table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryControlBufferWindowPublication {
    buffer: RawHandle,
    gva: u64,
    length: u64,
}

impl MemoryControlBufferWindowPublication {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let buffer = RawHandle::from_raw_unchecked(result.words[0]);
        if !matches!(buffer.decode(), Some(parts) if parts.kind == shared::kernel_abi::HandleType::Buffer)
            || result.words[1] == 0
            || result.words[1] % shared::boot_root::ROOT_PAGE_BYTES != 0
            || result.words[2] == 0
            || result.words[2] % shared::boot_root::ROOT_PAGE_BYTES != 0
            || result.words[1].checked_add(result.words[2]).is_none()
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            buffer,
            gva: result.words[1],
            length: result.words[2],
        })
    }

    pub const fn buffer(self) -> RawHandle {
        self.buffer
    }

    pub const fn gva(self) -> u64 {
        self.gva
    }

    pub const fn length(self) -> u64 {
        self.length
    }
}

impl BootMemoryImportWindowDescription {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let schema_revision = result.words[2] as u32;
        if result.words[0] == 0
            || result.words[0] % shared::boot_root::ROOT_PAGE_BYTES != 0
            || result.words[1] == 0
            || result.words[1] % core::mem::size_of::<u64>() as u64 != 0
            || result.words[0].checked_add(result.words[1]).is_none()
            || schema_revision == 0
            || result.words[2] >> 32 != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            window_gva: result.words[0],
            exact_byte_count: result.words[1],
            schema_revision,
        })
    }

    pub const fn window_gva(self) -> u64 {
        self.window_gva
    }

    pub const fn exact_byte_count(self) -> u64 {
        self.exact_byte_count
    }

    pub const fn schema_revision(self) -> u32 {
        self.schema_revision
    }
}

/// Exact StartPermit level returned by WaitOne. The level may change immediately after the
/// snapshot; callers use it to choose the next typed attempt, never as launch authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartPermitWaitResult {
    readiness_sequence: u64,
    readiness: u32,
}

/// The exact Process/StartPermit pair returned by a successful LaunchAuthority
/// StartPrepare. Both local references must be retained by the caller for the PM handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartPrepareResult {
    process: RawHandle,
    permit: RawHandle,
}

/// A PM-local capability plus the permit's original epoch. This decoded observation cannot
/// construct a kernel lifecycle proof or substitute for reading the later CompletionRecord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartTargetProcessResult {
    process: RawHandle,
    lifecycle_epoch: u64,
}

/// One exact discovery request's checked next and inner outcome. Outer syscall errors never
/// produce this value; only the inner known-noeffect HandleTableFull carries a next cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmReclaimDiscoveryResult {
    next_cursor: Option<u32>,
    target: Result<Option<StartTargetProcessResult>, KernelStatus>,
}

impl PmReclaimDiscoveryResult {
    pub fn from_call_success(
        cursor: u32,
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        use shared::kernel_abi::PmReclaimDiscoveryOutcome as Outcome;
        let (next_cursor, outcome) =
            shared::kernel_abi::unpack_pm_reclaim_discovery_cursor(result.words[0])
                .ok_or(KernelCallError::NonCanonicalSuccess)?;
        if next_cursor.is_some_and(|next| cursor.checked_add(1) != Some(next)) {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let target = match outcome {
            Outcome::Target => Ok(Some(StartTargetProcessResult::from_call_success(
                KernelCallSuccess {
                    words: [result.words[1], result.words[2], 0],
                },
            )?)),
            Outcome::Empty | Outcome::HandleTableFull => {
                if result.words[1..] != [0; 2] {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
                if outcome == Outcome::Empty {
                    Ok(None)
                } else {
                    Err(KernelStatus::HandleTableFull)
                }
            }
        };
        Ok(Self {
            next_cursor,
            target,
        })
    }

    pub const fn next_cursor(self) -> Option<u32> {
        self.next_cursor
    }
    pub const fn target(self) -> Result<Option<StartTargetProcessResult>, KernelStatus> {
        self.target
    }
}

impl StartTargetProcessResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let process = RawHandle::from_raw_unchecked(result.words[0]);
        if process.decode().is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Process)
            || result.words[1] == 0 || result.words[2] != 0
        { return Err(KernelCallError::NonCanonicalSuccess); }
        Ok(Self { process, lifecycle_epoch: result.words[1] })
    }
    pub const fn process(self) -> RawHandle { self.process }
    pub const fn lifecycle_epoch(self) -> u64 { self.lifecycle_epoch }
}

impl StartPrepareResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let process = RawHandle::from_raw_unchecked(result.words[0]);
        let permit = RawHandle::from_raw_unchecked(result.words[1]);
        if result.words[2] != 0
            || process
                .decode()
                .is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::Process)
            || permit
                .decode()
                .is_none_or(|parts| parts.kind != shared::kernel_abi::HandleType::StartPermit)
            || process == permit
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self { process, permit })
    }

    pub const fn process(self) -> RawHandle {
        self.process
    }
    pub const fn permit(self) -> RawHandle {
        self.permit
    }
}

/// Authority-free observation selected from one caller-provided WaitMany spec array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitManyResult {
    user_key: u64,
    readiness_sequence: u64,
    spec_index: u32,
    readiness: u32,
}

impl WaitManyResult {
    pub fn from_call_success(
        result: KernelCallSuccess,
        expected_spec_count: u8,
    ) -> Result<Self, KernelCallError> {
        let (spec_index, readiness) = unpack_wait_observation(result.words[2]);
        if expected_spec_count == 0
            || expected_spec_count > MAX_WAIT_SPECS
            || spec_index >= u32::from(expected_spec_count)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            user_key: result.words[0],
            readiness_sequence: result.words[1],
            spec_index,
            readiness,
        })
    }

    pub const fn user_key(self) -> u64 {
        self.user_key
    }

    pub const fn readiness_sequence(self) -> u64 {
        self.readiness_sequence
    }

    pub const fn spec_index(self) -> u32 {
        self.spec_index
    }

    pub const fn readiness(self) -> u32 {
        self.readiness
    }
}

/// Exact Device WaitSource observation. It cannot acknowledge an interrupt or authorize cleanup;
/// callers must re-present the same Device handle and sequence to the corresponding typed call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceWaitResult {
    readiness_sequence: u64,
    readiness: u32,
}

impl DeviceWaitResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let (spec_index, readiness) = unpack_wait_observation(result.words[2]);
        if result.words[0] != 0 || spec_index != 0 || readiness & !DEVICE_READY_MASK != 0 {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            readiness_sequence: result.words[1],
            readiness,
        })
    }

    pub const fn readiness_sequence(self) -> u64 {
        self.readiness_sequence
    }

    pub const fn readiness(self) -> u32 {
        self.readiness
    }

    pub const fn interrupt_pending(self) -> bool {
        self.readiness & DEVICE_READY_INTERRUPT_PENDING != 0
    }

    pub const fn terminal(self) -> bool {
        self.readiness & DEVICE_READY_TERMINAL != 0
    }
}

/// Exact observation returned by the single-bit Endpoint/Invocation wait facets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcWaitResult {
    readiness_sequence: u64,
}

impl IpcWaitResult {
    fn from_call_success_with_mask(
        result: KernelCallSuccess,
        expected_readiness: u32,
    ) -> Result<Self, KernelCallError> {
        let (spec_index, readiness) = unpack_wait_observation(result.words[2]);
        // A sequence change may race with consumption and report a cleared predicate. The
        // caller retains the new sequence and still rechecks through the typed operation.
        if result.words[0] != 0 || spec_index != 0 || readiness & !expected_readiness != 0 {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            readiness_sequence: result.words[1],
        })
    }

    pub fn from_invocation_call_success(
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        Self::from_call_success_with_mask(result, INVOCATION_TERMINAL)
    }

    pub fn from_endpoint_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        Self::from_endpoint_call_success_with_interests(result, ENDPOINT_REQUEST_AVAILABLE)
    }

    pub fn from_endpoint_call_success_with_interests(
        result: KernelCallSuccess,
        interests: u32,
    ) -> Result<Self, KernelCallError> {
        if interests == 0
            || interests & !(ENDPOINT_REQUEST_AVAILABLE | ENDPOINT_FAULT_AVAILABLE) != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Self::from_call_success_with_mask(result, interests)
    }

    pub fn from_audit_stream_call_success(
        result: KernelCallSuccess,
    ) -> Result<Self, KernelCallError> {
        Self::from_call_success_with_mask(result, AUDIT_STREAM_READABLE)
    }

    pub const fn readiness_sequence(self) -> u64 {
        self.readiness_sequence
    }
}

impl StartPermitWaitResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let (spec_index, readiness) = unpack_wait_observation(result.words[2]);
        if result.words[0] != 0 || spec_index != 0 || readiness & !START_PERMIT_READY_MASK != 0 {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            readiness_sequence: result.words[1],
            readiness,
        })
    }

    pub const fn readiness_sequence(self) -> u64 {
        self.readiness_sequence
    }

    pub const fn readiness(self) -> u32 {
        self.readiness
    }

    pub const fn commit_eligible(self) -> bool {
        self.readiness & START_PERMIT_READY_COMMIT_ELIGIBLE != 0
    }

    pub const fn terminal(self) -> bool {
        self.readiness & START_PERMIT_READY_TERMINAL != 0
    }
}

impl StartCommitResult {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        let [outcome, lifecycle_epoch, detail] = result.words;
        if lifecycle_epoch == 0 {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        match outcome {
            shared::kernel_abi::START_COMMIT_OUTCOME_STARTED if detail != 0 => Ok(Self::Started {
                lifecycle_epoch,
                start_commit_sequence: detail,
            }),
            shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED => {
                let status = KernelStatus::from_raw(detail)
                    .filter(|status| *status != KernelStatus::Success)
                    .ok_or(KernelCallError::NonCanonicalSuccess)?;
                Ok(Self::TargetFailed {
                    lifecycle_epoch,
                    status,
                })
            }
            _ => Err(KernelCallError::NonCanonicalSuccess),
        }
    }

    pub const fn lifecycle_epoch(self) -> u64 {
        match self {
            Self::Started {
                lifecycle_epoch, ..
            }
            | Self::TargetFailed {
                lifecycle_epoch, ..
            } => lifecycle_epoch,
        }
    }
}

impl BootMonotonicInstant {
    pub fn from_call_success(result: KernelCallSuccess) -> Result<Self, KernelCallError> {
        if result.words[1] == 0 || result.words[1] > u32::MAX as u64 || result.words[2] == 0 {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        Ok(Self {
            ticks: result.words[0],
            clock_epoch: result.words[1] as u32,
            frequency: result.words[2],
        })
    }

    /// Counter ticks per second from the protected D121 platform binding.
    pub const fn frequency(self) -> u64 { self.frequency }

    pub const fn seconds_to_ticks(self, seconds: u64) -> Option<u64> {
        seconds.checked_mul(self.frequency)
    }

    pub fn checked_add_ticks(self, relative_ticks: u64) -> Option<AbsoluteDeadline> {
        self.ticks
            .checked_add(relative_ticks)
            .map(|ticks| AbsoluteDeadline::new(ticks, self.clock_epoch))
    }

    pub const fn ticks(self) -> u64 {
        self.ticks
    }

    pub const fn clock_epoch(self) -> u32 {
        self.clock_epoch
    }
}

impl KernelCallSuccess {
    pub fn from_result_words(words: [u64; 4]) -> Result<Self, KernelCallError> {
        let status = KernelStatus::from_raw(words[0])
            .ok_or(KernelCallError::UnknownKernelStatus(words[0]))?;
        if status == KernelStatus::Success {
            Ok(Self {
                words: [words[1], words[2], words[3]],
            })
        } else if words[1..] != [0, 0, 0] {
            Err(KernelCallError::NonCanonicalFailure(status))
        } else {
            Err(KernelCallError::Kernel(status))
        }
    }

    /// Decode operations whose exact success schema has no result words, including typed Close.
    pub fn expect_empty(self) -> Result<(), KernelCallError> {
        if self.words == [0, 0, 0] {
            Ok(())
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    }

    /// A successful copy is complete only with the fixed byte count and zero reserved words.
    pub fn expect_source_observation(self) -> Result<(), KernelCallError> {
        if self.words == [shared::sealed_object::OBSERVATION_BYTES as u64, 0, 0] {
            Ok(())
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    }

    pub fn expect_source_content(self, bytes: usize) -> Result<(), KernelCallError> {
        if bytes > 0
            && bytes <= shared::sealed_object::SOURCE_CONTENT_READ_MAX_BYTES
            && self.words == [bytes as u64, 0, 0]
        {
            Ok(())
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    }

    pub fn expect_buffer_control_read(self, bytes: usize) -> Result<(), KernelCallError> {
        if bytes > 0
            && bytes <= shared::kernel_abi::BUFFER_CONTROL_READ_MAX_BYTES
            && self.words == [bytes as u64, 0, 0]
        {
            Ok(())
        } else {
            Err(KernelCallError::NonCanonicalSuccess)
        }
    }

    /// Verify that Device::MapMmio echoed the exact idempotency key and MM-selected virtual span.
    /// No physical address, aperture identity or lease fact is accepted from the result.
    pub fn expect_device_mmio_map(
        self,
        expected: DeviceMmioMapDescriptor,
    ) -> Result<(), KernelCallError> {
        if !expected.is_well_formed()
            || self.words != [expected.mapping_key(), expected.gva(), expected.length()]
        {
            Err(KernelCallError::NonCanonicalSuccess)
        } else {
            Ok(())
        }
    }

    /// Verify the canonical Device::UnmapMmio terminal echo for one exact mapping key.
    pub fn expect_device_mmio_unmap(
        self,
        expected_mapping_key: u64,
    ) -> Result<(), KernelCallError> {
        if expected_mapping_key == 0 || self.words != [expected_mapping_key, 0, 0] {
            Err(KernelCallError::NonCanonicalSuccess)
        } else {
            Ok(())
        }
    }

    /// Verify Device::BindDma returned the same idempotency key/window and one aligned
    /// device-visible address. The address is data scoped to the live binding, not a capability.
    pub fn expect_device_dma_bind(
        self,
        expected: DeviceDmaBindDescriptor,
    ) -> Result<u64, KernelCallError> {
        if !expected.is_well_formed()
            || self.words[0] != expected.binding_key()
            || self.words[1] % shared::device_gateway::DEVICE_PAGE_BYTES != 0
            || self.words[2] != expected.length()
        {
            Err(KernelCallError::NonCanonicalSuccess)
        } else {
            Ok(self.words[1])
        }
    }

    /// Decode the exact machine-policy block namespace projection. Capacity remains a live
    /// VirtIO config fact and is deliberately not invented by this result.
    pub fn expect_device_block_namespace(
        self,
    ) -> Result<DeviceBlockNamespaceObservation, KernelCallError> {
        DeviceBlockNamespaceObservation::from_result_words(self.words)
            .ok_or(KernelCallError::NonCanonicalSuccess)
    }

    /// Verify the exact terminal echo for Device::AcknowledgeInterrupt.
    pub fn expect_device_interrupt_ack(
        self,
        expected_sequence: u64,
    ) -> Result<(), KernelCallError> {
        if expected_sequence == 0 || self.words != [expected_sequence, 0, 0] {
            Err(KernelCallError::NonCanonicalSuccess)
        } else {
            Ok(())
        }
    }
}

/// Execute one already-canonical Native ABI request.
///
/// Only ScriptOS target builds expose the hardware entry. Host code can construct and inspect
/// [`TrapCall`] for deterministic tests, but cannot accidentally execute an architecture-specific
/// trap. Kernel failures remain distinct from an unknown result status, which indicates ABI drift
/// or a corrupted boundary rather than a provider error.
///
/// # Safety
///
/// For every user range read by this operation, the caller must keep the backing Rust storage
/// alive and initialized through the trap. For every range written by the kernel, the storage
/// must remain alive and writable without a conflicting Rust borrow through the last copyout.
/// A numeric address or canonical descriptor does not establish these facts. If the operation
/// transfers buffer custody, changes mappings, or releases storage, the caller must end any
/// affected Rust references before the trap and establish new references only after the
/// completion boundary permits access. Interpret returned bytes only after the operation's
/// success, length, and envelope checks; a failed or partial copy does not initialize a result.
/// Calls without user ranges or mapping effects satisfy these obligations vacuously.
#[cfg(target_os = "scriptos")]
pub unsafe fn invoke(call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
    let request = call.words.words;
    let mut a0 = request[0];
    let mut a1 = request[1];
    let mut a2 = request[2];
    let mut a3 = request[3];
    // SAFETY: the caller supplies the Rust storage, aliasing, and custody guarantees above.
    // TrapCall supplies the canonical register image; the kernel validates authority and ranges.
    // This assembly performs the documented synchronous VU ecall and captures its result.
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") a0,
            inlateout("a1") a1,
            inlateout("a2") a2,
            inlateout("a3") a3,
            in("a4") request[4],
            in("a5") request[5],
            in("a6") request[6],
            in("a7") call.call as u64,
            options(nostack)
        );
    }
    KernelCallSuccess::from_result_words([a0, a1, a2, a3])
}

#[cfg(test)]
mod tests {
    #[test]
    fn start_stage_handles_declares_uart_plan_attachment_count() {
        use super::*;
        use shared::{
            kernel_abi::{HandleType, InvocationDescriptorHeader},
            namespace::CoreInitialPlan,
            uart_driver,
        };

        let deadline = AbsoluteDeadline::new(10_000, 1);
        let plan = CoreInitialPlan::new(uart_driver::UART_ENTRY_CONTRACT_ID, 0, 1, deadline)
            .unwrap()
            .with_initial_handles(&uart_driver::initial_handle_specs())
            .unwrap()
            .with_node_ready_report();
        assert!(uart_driver::matches_initial_plan(plan));
        let handles = uart_driver::initial_handles();
        let namespace = handles[1];
        let extras = &handles[3..];
        let (descriptor_bytes, descriptor_len) =
            shared::namespace::encode_stage_initial_move_descriptor(namespace, extras, plan)
                .unwrap();
        let header = InvocationDescriptorHeader::from_le_bytes(
            descriptor_bytes[..InvocationDescriptorHeader::BYTE_LEN]
                .try_into()
                .unwrap(),
        );
        assert_eq!(plan.moved_extra_count(), 3);
        assert_eq!(descriptor_len, header.total_bytes as usize);
        assert_eq!(header.attachment_count, 4);

        let permit = RawHandle::new(12, 4, HandleType::StartPermit).unwrap();
        let descriptor = RawHandle::new(13, 4, HandleType::Buffer).unwrap();
        let call = TrapCall::start_stage_handles(
            permit,
            descriptor,
            header.attachment_count as u8,
            deadline,
        )
        .unwrap();
        let DecodedKernelRequest::CapInvoke(request) =
            decode_request(call.call() as u64, call.words()).unwrap()
        else {
            panic!("expected CapInvoke");
        };
        assert_eq!(request.target, permit);
        assert_eq!(request.descriptor, descriptor);
        assert_eq!(request.control.attachment_count(), header.attachment_count as u8);
    }

    #[test]
    fn process_self_create_byte_channel_uses_exact_wire_and_result() {
        use super::*;
        use shared::kernel_abi::{
            HandleType, PROCESS_OPERATION_CREATE_BYTE_CHANNEL,
        };

        let process = RawHandle::new(4, 2, HandleType::Process).unwrap();
        let call = TrapCall::process_create_byte_channel(process).unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: process,
                control: CapInvokeControl::new(
                    PROCESS_OPERATION_CREATE_BYTE_CHANNEL,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::process_create_byte_channel(
                RawHandle::new(5, 2, HandleType::Buffer).unwrap()
            ),
            Err(KernelStatus::WrongHandleType)
        );

        let source = RawHandle::new(7, 1, HandleType::ByteSource).unwrap();
        let sink = RawHandle::new(8, 1, HandleType::ByteSink).unwrap();
        let created = ByteChannelCreateSuccess::from_call_success(KernelCallSuccess {
            words: [source.raw(), sink.raw(), 0],
        })
        .unwrap();
        assert_eq!((created.source(), created.sink()), (source, sink));
        for words in [
            [source.raw(), sink.raw(), 1],
            [sink.raw(), source.raw(), 0],
            [source.raw(), source.raw(), 0],
        ] {
            assert_eq!(
                ByteChannelCreateSuccess::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    #[test]
    fn byte_stream_calls_use_the_shared_wire() {
        use super::*;
        use shared::byte_stream::{ByteIoResult, BYTE_SINK_OPERATION_WRITE, BYTE_SOURCE_OPERATION_READ};
        use shared::kernel_abi::HandleType;

        let source = RawHandle::new(7, 1, HandleType::ByteSource).unwrap();
        let sink = RawHandle::new(8, 1, HandleType::ByteSink).unwrap();
        for (call, target, operation) in [
            (TrapCall::byte_source_read(source, 0x1000, 4).unwrap(), source, BYTE_SOURCE_OPERATION_READ),
            (TrapCall::byte_sink_write(sink, 0x2000, 4).unwrap(), sink, BYTE_SINK_OPERATION_WRITE),
        ] {
            assert_eq!(decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                    target,
                    control: CapInvokeControl::new(operation, InvokeMode::Blocking, 2, 0).unwrap(),
                    deadline: AbsoluteDeadline::new(0, 0),
                    inline_words: [if target == source { 0x1000 } else { 0x2000 }, 4],
                    descriptor: RawHandle::INVALID,
                })));
        }
        assert!(TrapCall::byte_source_read(source, 0, 0).is_ok());
        assert!(TrapCall::byte_sink_write(sink, 0, 0).is_ok());
        assert_eq!(TrapCall::byte_source_read(sink, 0x1000, 4), Err(KernelStatus::WrongHandleType));
        assert_eq!(TrapCall::byte_sink_write(source, 0x1000, 4), Err(KernelStatus::WrongHandleType));
        assert_eq!(TrapCall::byte_source_read(source, 0, 4), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::byte_sink_write(sink, u64::MAX, 2), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(ByteIoResult::from_read_words([1, 4, 9], 4), Some(ByteIoResult::bytes(4, 9)));
        assert_eq!(ByteIoResult::from_write_words([2, 0, 9], 4), Some(ByteIoResult::would_block(9)));
    }

    #[test]
    fn namespace_handoff_start_uses_the_exact_view_and_scalar_free_wire() {
        use super::*;
        use shared::kernel_abi::HandleType;

        let namespace = RawHandle::new(7, 1, HandleType::Namespace).unwrap();
        let other = RawHandle::new(8, 1, HandleType::Namespace).unwrap();
        let descriptor = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(100, 3);
        let request = shared::namespace::HandoffRequest::new(namespace, deadline).unwrap();
        let call = TrapCall::namespace_report_handoff_start(namespace, request, descriptor).unwrap();
        assert_eq!(decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: namespace,
                control: CapInvokeControl::new(shared::namespace::REPORT_HANDOFF,
                    InvokeMode::Start, 0, 1).unwrap(),
                deadline,
                inline_words: [0, 0],
                descriptor,
            })));
        assert_eq!(TrapCall::namespace_report_handoff_start(other, request, descriptor),
            Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn namespace_launch_node_start_uses_exact_view_and_inline_node_id() {
        use super::*;
        use shared::kernel_abi::HandleType;

        let namespace = RawHandle::new(7, 1, HandleType::Namespace).unwrap();
        let other = RawHandle::new(8, 1, HandleType::Namespace).unwrap();
        let descriptor = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(100, 3);
        let request = shared::namespace::LaunchNodeRequest::new(42, namespace, deadline).unwrap();
        let call = TrapCall::namespace_launch_node_start(namespace, request, descriptor).unwrap();
        assert_eq!(decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: namespace,
                control: CapInvokeControl::new(shared::namespace::LAUNCH_NODE,
                    InvokeMode::Start, 1, 1).unwrap(),
                deadline,
                inline_words: [42, 0],
                descriptor,
            })));
        assert_eq!(TrapCall::namespace_launch_node_start(other, request, descriptor),
            Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::namespace_launch_node_start(namespace, request, namespace),
            Err(KernelStatus::WrongHandleType));
    }

    #[test]
    fn start_prepare_uses_the_shared_canonical_blocking_mode() {
        use super::*;
        use shared::kernel_abi::{HandleType, LAUNCH_AUTHORITY_OPERATION_START_PREPARE};

        let target = RawHandle::new(7, 1, HandleType::LaunchAuthority).unwrap();
        let descriptor = RawHandle::new(8, 1, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(100, 3);
        let call = TrapCall::start_prepare(target, descriptor, deadline)
            .expect("typed StartPrepare must round-trip through the Shared ABI");
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target,
                control: CapInvokeControl::new(
                    LAUNCH_AUTHORITY_OPERATION_START_PREPARE,
                    InvokeMode::Blocking,
                    0,
                    1,
                )
                .unwrap(),
                deadline,
                inline_words: [0, 0],
                descriptor,
            }))
        );
    }

    #[test]
    fn namespace_describe_grant_uses_exact_slot_generation_wire() {
        use super::*;
        use shared::kernel_abi::HandleType;

        let namespace = RawHandle::new(1, 1, HandleType::Namespace).unwrap();
        let call = TrapCall::namespace_describe_grant(namespace).unwrap();
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: namespace,
                control: CapInvokeControl::new(
                    shared::namespace::DESCRIBE_GRANT,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
    }

    #[test]
    fn pm_discovery_preserves_inner_full_and_rejects_noncanonical_next_and_payloads() {
        use super::*;
        use shared::kernel_abi::HandleType;
        let deadline = AbsoluteDeadline::new(1_500, 9);
        let call = TrapCall::pm_discover_reclaim_target(7, deadline).unwrap();
        assert_eq!(call.call(), KernelCall::CurrentExecution);
        assert_eq!(call.words().words, [6, 7, 1_500, 9, 0, 0, 0]);
        assert_eq!(
            TrapCall::pm_discover_reclaim_target(7, AbsoluteDeadline::new(1_500, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::pm_discover_reclaim_target(
                7,
                AbsoluteDeadline {
                    reserved: 1,
                    ..deadline
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let process = RawHandle::new(11, 2, HandleType::Process).unwrap();
        let parse = |cursor, words| {
            KernelCallSuccess::from_result_words(words)
                .and_then(|success| PmReclaimDiscoveryResult::from_call_success(cursor, success))
        };
        let target = parse(7, [KernelStatus::Success as u64, 37, process.raw(), 17]).unwrap();
        assert_eq!(target.next_cursor(), Some(8));
        let saved = target.target().unwrap().unwrap();
        assert_eq!(saved.process(), process);
        assert_eq!(saved.lifecycle_epoch(), 17);
        let full = parse(7, [KernelStatus::Success as u64, 38, 0, 0]).unwrap();
        assert_eq!(full.next_cursor(), Some(8));
        assert_eq!(full.target(), Err(KernelStatus::HandleTableFull));
        let end = parse(u32::MAX, [KernelStatus::Success as u64, 0, 0, 0]).unwrap();
        assert_eq!((end.next_cursor(), end.target()), (None, Ok(None)));
        assert_eq!(
            parse(7, [KernelStatus::HandleTableFull as u64, 0, 0, 0]),
            Err(KernelCallError::Kernel(KernelStatus::HandleTableFull))
        );
        assert_eq!(
            parse(7, [KernelStatus::HandleTableFull as u64, 38, 0, 0]),
            Err(KernelCallError::NonCanonicalFailure(
                KernelStatus::HandleTableFull
            ))
        );
        let wrong = RawHandle::new(11, 2, HandleType::Buffer).unwrap();
        for words in [
            [37, 0, 17],
            [37, wrong.raw(), 17],
            [37, process.raw(), 0],
            [36, process.raw(), 17],
            [36, 0, 17],
            [38, process.raw(), 0],
            [39, 0, 0],
            [0x4_0000_0004, 0, 0],
            [29, process.raw(), 17],
            [33, process.raw(), 17],
            [41, process.raw(), 17],
        ] {
            assert_eq!(
                PmReclaimDiscoveryResult::from_call_success(7, KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        assert!(parse(
            u32::MAX,
            [
                KernelStatus::Success as u64,
                0x4_0000_0001,
                process.raw(),
                17
            ]
        )
        .is_err());
    }

    #[test]
    fn ordinary_target_capability_calls_and_results_have_exact_shapes() {
        use super::*;
        use shared::kernel_abi::HandleType;
        let permit = RawHandle::new(12, 3, HandleType::StartPermit).unwrap();
        let process = RawHandle::new(7, 4, HandleType::Process).unwrap();
        let deadline = AbsoluteDeadline::new(100, 7);
        let call = TrapCall::acquire_start_target_process(permit, deadline).unwrap();
        assert_eq!(
            call.words().words,
            [
                permit.raw(),
                CapInvokeControl::new(
                    START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS,
                    InvokeMode::Blocking,
                    0,
                    0
                )
                .unwrap()
                .raw(),
                100,
                7,
                0,
                0,
                0
            ]
        );
        assert_eq!(
            TrapCall::acquire_start_target_process(process, deadline),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::acquire_start_target_process(permit, AbsoluteDeadline::new(0, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let close = TrapCall::close_process_coordinator(process).unwrap();
        assert_eq!(
            close.words().words,
            [
                process.raw(),
                CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0,
                0,
                0
            ]
        );
        assert_eq!(
            TrapCall::close_process_coordinator(permit),
            Err(KernelStatus::WrongHandleType)
        );
        let result = StartTargetProcessResult::from_call_success(KernelCallSuccess {
            words: [process.raw(), 23, 0],
        })
        .unwrap();
        assert_eq!((result.process(), result.lifecycle_epoch()), (process, 23));
        for words in [
            [0, 23, 0],
            [permit.raw(), 23, 0],
            [process.raw(), 0, 0],
            [process.raw(), 23, 1],
        ] {
            assert_eq!(
                StartTargetProcessResult::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    #[test]
    fn source_content_call_packs_two_words_and_accepts_only_exact_bounded_success() {
        use super::*;
        use shared::kernel_abi::*;
        let source = RawHandle::new(11, 2, HandleType::Source).unwrap();
        let end = AbsoluteDeadline::new(300, 5);
        let call = TrapCall::read_source_content(source, 0x8000, 4096, 480, end).unwrap();
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            call.words().words,
            [
                source.raw(),
                CapInvokeControl::new(
                    shared::sealed_object::SOURCE_OPERATION_READ_CONTENT,
                    InvokeMode::Blocking,
                    2,
                    0
                )
                .unwrap()
                .raw(),
                300,
                5,
                0x8000,
                4096u64 << 32 | 480,
                0
            ]
        );
        for (ptr, offset, bytes, deadline) in [
            (0, 0, 480, end),
            (u64::MAX - 479, 0, 480, end),
            (0x8000, 0, 0, end),
            (0x8000, 0, 481, end),
            (0x8000, 4095, 2, end),
            (0x8000, u32::MAX as u64 + 1, 1, end),
            (0x8000, 0, u32::MAX as usize + 1, end),
            (0x8000, 0, 480, AbsoluteDeadline::new(300, 0)),
        ] {
            assert_eq!(
                TrapCall::read_source_content(source, ptr, offset, bytes, deadline),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            TrapCall::read_source_content(
                RawHandle::new(11, 2, HandleType::File).unwrap(),
                0x8000,
                0,
                480,
                end
            ),
            Err(KernelStatus::WrongHandleType)
        );
        for bytes in [1, 480] {
            assert_eq!(
                KernelCallSuccess {
                    words: [bytes as u64, 0, 0]
                }
                .expect_source_content(bytes),
                Ok(())
            );
        }
        for words in [
            [0, 0, 0],
            [479, 0, 0],
            [481, 0, 0],
            [480, 1, 0],
            [480, 0, 1],
        ] {
            assert_eq!(
                KernelCallSuccess { words }.expect_source_content(480),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        for bytes in [0, 481] {
            assert_eq!(
                KernelCallSuccess {
                    words: [bytes as u64, 0, 0]
                }
                .expect_source_content(bytes),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    #[test]
    fn source_observation_call_and_success_have_one_shape() {
        use super::*;
        use shared::kernel_abi::*;
        let source = RawHandle::new(11, 2, HandleType::Source).unwrap();
        let end = AbsoluteDeadline::new(300, 5);
        let call = TrapCall::read_source_observation(source, 0x8000, end).unwrap();
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            call.words().words,
            [
                source.raw(),
                CapInvokeControl::new(
                    shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION,
                    InvokeMode::Blocking,
                    2,
                    0
                )
                .unwrap()
                .raw(),
                300,
                5,
                0x8000,
                200,
                0
            ]
        );
        for (ptr, deadline) in [
            (0, end),
            (u64::MAX - 199, end),
            (0x8000, AbsoluteDeadline::new(300, 0)),
        ] {
            assert_eq!(
                TrapCall::read_source_observation(source, ptr, deadline),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        assert_eq!(
            TrapCall::read_source_observation(
                RawHandle::new(11, 2, HandleType::File).unwrap(),
                0x8000,
                end
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            KernelCallSuccess { words: [200, 0, 0] }.expect_source_observation(),
            Ok(())
        );
        for words in [
            [0, 0, 0],
            [199, 0, 0],
            [201, 0, 0],
            [200, 1, 0],
            [200, 0, 1],
        ] {
            assert_eq!(
                KernelCallSuccess { words }.expect_source_observation(),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    extern crate std;

    use super::*;

    #[test]
    fn system_narrow_client_requires_typed_handles_and_canonical_reply() {
        use shared::kernel_abi::{HandleType, LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM};
        let issuer = RawHandle::new(5, 1, HandleType::LaunchAuthority).unwrap();
        let descriptor = RawHandle::new(6, 1, HandleType::Buffer).unwrap();
        let call = TrapCall::narrow_system_launch_authority(issuer, descriptor).unwrap();
        assert_eq!(
            call.words().words,
            [
                issuer.raw(),
                CapInvokeControl::new(
                    LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM,
                    InvokeMode::Blocking,
                    0,
                    0
                )
                .unwrap()
                .raw(),
                0,
                0,
                0,
                0,
                descriptor.raw()
            ]
        );
        assert!(TrapCall::narrow_system_launch_authority(descriptor, descriptor).is_err());
        assert!(TrapCall::narrow_system_launch_authority(issuer, issuer).is_err());
        assert_eq!(
            SystemLaunchNarrowResult::from_call_success(KernelCallSuccess {
                words: [issuer.raw(), 1234, 7]
            })
            .unwrap()
            .deadline(),
            shared::kernel_abi::AbsoluteDeadline::new(1234, 7)
        );
        assert_eq!(
            SystemLaunchNarrowResult::from_call_success(KernelCallSuccess {
                words: [issuer.raw(), 1234, 7]
            })
            .unwrap()
            .authority(),
            issuer
        );
        for words in [
            [0, 1234, 7],
            [descriptor.raw(), 1234, 7],
            [issuer.raw(), 0, 0],
            [issuer.raw(), 0, 7],
            [issuer.raw(), 1, 0],
            [issuer.raw(), u64::MAX, 7],
            [issuer.raw(), 1, u64::MAX],
        ] {
            assert_eq!(
                SystemLaunchNarrowResult::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        assert_eq!(
            TrapCall::close_system_launch_authority(issuer)
                .unwrap()
                .words()
                .words,
            [
                issuer.raw(),
                CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0,
                0,
                0
            ]
        );
    }

    #[test]
    fn audit_stream_calls_and_success_are_exact() {
        let stream = RawHandle::new(7, 3, HandleType::AuditStream).unwrap();
        let drain = TrapCall::audit_stream_drain(stream, 0x20_000).unwrap();
        assert_eq!(drain.call(), KernelCall::CapInvoke);
        assert_eq!(
            drain.words().words,
            [
                stream.raw(),
                CapInvokeControl::new(AUDIT_STREAM_OPERATION_DRAIN, InvokeMode::Receive, 2, 0)
                    .unwrap()
                    .raw(),
                0,
                0,
                0x20_000,
                AUDIT_STREAM_RECORD_BYTES,
                0,
            ]
        );
        assert_eq!(
            TrapCall::audit_stream_drain(stream, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::audit_stream_drain(
                RawHandle::new(7, 3, HandleType::Invocation).unwrap(),
                0x20_000,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            AuditStreamDrainSuccess::from_call_success(KernelCallSuccess {
                words: [AUDIT_STREAM_RECORD_BYTES, 0, 0]
            })
            .unwrap()
            .copied_bytes(),
            AUDIT_STREAM_RECORD_BYTES
        );
        for words in [[655, 0, 0], [656, 1, 0], [656, 0, 1]] {
            assert_eq!(
                AuditStreamDrainSuccess::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }

        let deadline = AbsoluteDeadline::new(100, 6);
        assert!(TrapCall::wait_audit_stream_readable(stream, 9, deadline).is_ok());
        assert!(
            IpcWaitResult::from_audit_stream_call_success(KernelCallSuccess {
                words: [0, 10, u64::from(AUDIT_STREAM_READABLE) << 32]
            })
            .is_ok()
        );
    }

    #[test]
    fn audit_stream_checkpoint_calls_and_results_are_typed() {
        let stream = RawHandle::new(7, 3, HandleType::AuditStream).unwrap();
        for (call, operation, count, cut) in [
            (
                TrapCall::audit_stream_read_progress(stream, 9).unwrap(),
                AUDIT_STREAM_OPERATION_READ_PROGRESS,
                1,
                0,
            ),
            (
                TrapCall::audit_stream_seal_prefix(stream, 9, 12).unwrap(),
                AUDIT_STREAM_OPERATION_SEAL_PREFIX,
                2,
                12,
            ),
            (
                TrapCall::audit_stream_acknowledge_prefix(stream, 9, 12).unwrap(),
                AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX,
                2,
                12,
            ),
        ] {
            assert_eq!(call.call(), KernelCall::CapInvoke);
            assert_eq!(
                call.words().words,
                [
                    stream.raw(),
                    CapInvokeControl::new(operation, InvokeMode::Blocking, count, 0)
                        .unwrap()
                        .raw(),
                    0,
                    0,
                    9,
                    cut,
                    0,
                ]
            );
        }
        assert_eq!(
            TrapCall::audit_stream_read_progress(stream, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::audit_stream_seal_prefix(stream, 9, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            AuditStreamPrefixSuccess::from_call_success(KernelCallSuccess {
                words: [12, 3 | (2 << 32), 12],
            })
            .unwrap(),
            AuditStreamPrefixSuccess {
                cut: 12,
                delivered: 3,
                withdrawn: 2,
                in_flight_cut: 12,
            }
        );
        assert_eq!(
            AuditStreamPrefixSuccess::from_call_success(KernelCallSuccess {
                words: [12, 2049, 0],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            AuditStreamPrefixSuccess::from_call_success(KernelCallSuccess { words: [0, 1, 0] }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
    }

    #[test]
    fn memory_control_anonymous_uses_selected_operation_roster_and_typed_boundaries() {
        let target = RawHandle::new(11, 2, shared::kernel_abi::HandleType::MemoryControl).unwrap();
        let descriptor = RawHandle::new(12, 3, shared::kernel_abi::HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(100, 1);
        let result = TrapCall::memory_control_transact_anonymous(target, descriptor, deadline);
        if is_memory_control_operation(MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS) {
            let call = result.unwrap();
            assert_eq!(call.call(), KernelCall::CapInvoke);
            assert_eq!(
                decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                    target,
                    control: CapInvokeControl::new(
                        MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    deadline,
                    inline_words: [0, 0],
                    descriptor,
                }))
            );
            // Independent a0..a6 image: exact handle tags/generations, op7 Blocking,
            // finite deadline, no inline data and no attachments.
            assert_eq!(
                call.words().words,
                [
                    0x0014_0000_0200_000b,
                    7,
                    100,
                    1,
                    0,
                    0,
                    0x0006_0000_0300_000c
                ]
            );
        } else {
            assert_eq!(result, Err(KernelStatus::UnsupportedOperation));
        }
        if is_memory_control_operation(MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS) {
            assert_eq!(
                TrapCall::memory_control_transact_anonymous(
                    RawHandle::new(11, 2, shared::kernel_abi::HandleType::Endpoint).unwrap(),
                    descriptor,
                    deadline,
                ),
                Err(KernelStatus::WrongHandleType)
            );
            assert_eq!(
                TrapCall::memory_control_transact_anonymous(target, target, deadline),
                Err(KernelStatus::WrongHandleType)
            );
            assert_eq!(
                TrapCall::memory_control_transact_anonymous(target, RawHandle::INVALID, deadline),
                Err(KernelStatus::InvalidHandle)
            );
            assert_eq!(
                TrapCall::memory_control_transact_anonymous(
                    target,
                    descriptor,
                    AbsoluteDeadline::new(100, 0),
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }
    #[test]
    fn wait_decoders_preserve_sequence_changes_with_cleared_readiness() {
        // Two endpoint dequeues can advance the source to sequence 4 with an empty queue.
        let snapshot = KernelCallSuccess { words: [0, 4, 0] };
        assert_eq!(
            IpcWaitResult::from_endpoint_call_success(snapshot)
                .unwrap()
                .readiness_sequence(),
            4,
        );
        assert_eq!(
            IpcWaitResult::from_invocation_call_success(snapshot)
                .unwrap()
                .readiness_sequence(),
            4,
        );
        let device = DeviceWaitResult::from_call_success(snapshot).unwrap();
        assert_eq!(device.readiness_sequence(), 4);
        assert!(!device.interrupt_pending());
        assert!(!device.terminal());
        for words in [[1, 4, 0], [0, 4, 1], [0, 4, 1u64 << 63]] {
            let snapshot = KernelCallSuccess { words };
            assert_eq!(
                IpcWaitResult::from_endpoint_call_success(snapshot),
                Err(KernelCallError::NonCanonicalSuccess),
            );
            assert_eq!(
                IpcWaitResult::from_invocation_call_success(snapshot),
                Err(KernelCallError::NonCanonicalSuccess),
            );
            assert_eq!(
                DeviceWaitResult::from_call_success(snapshot),
                Err(KernelCallError::NonCanonicalSuccess),
            );
        }
    }

    #[test]
    fn fault_endpoint_calls_and_results_have_exact_shapes() {
        let endpoint = RawHandle::new(12, 2, HandleType::Endpoint).unwrap();
        let descriptor = RawHandle::new(13, 4, HandleType::Buffer).unwrap();
        let receive = TrapCall::endpoint_fault_receive(endpoint, 0x9000).unwrap();
        assert_eq!(
            decode_request(receive.call() as u64, receive.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    ENDPOINT_OPERATION_FAULT_RECEIVE,
                    InvokeMode::Receive,
                    2,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0x9000, 192],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::endpoint_fault_receive(endpoint, u64::MAX - 191),
            Err(KernelStatus::InvalidDescriptor)
        );
        let reply = TrapCall::endpoint_fault_reply(endpoint, descriptor).unwrap();
        assert_eq!(
            decode_request(reply.call() as u64, reply.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    ENDPOINT_OPERATION_FAULT_REPLY,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor,
            }))
        );
        assert_eq!(
            TrapCall::endpoint_fault_reply(endpoint, RawHandle::INVALID),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            FaultReceiveDelivery::from_call_success(KernelCallSuccess { words: [192, 0, 0] }),
            Ok(FaultReceiveDelivery)
        );
        for words in [[191, 0, 0], [192, 1, 0], [192, 0, 1]] {
            assert_eq!(
                FaultReceiveDelivery::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        for (outcome, detail) in [(1, 0), (2, 0), (3, 1), (3, 2), (4, 0)] {
            assert_eq!(
                FaultReplySuccess::from_call_success(KernelCallSuccess {
                    words: [outcome, detail, 0],
                })
                .unwrap()
                .outcome(),
                outcome as u32
            );
        }
        for words in [
            [0, 0, 0],
            [5, 0, 0],
            [1, 1, 0],
            [3, 0, 0],
            [4, 1, 0],
            [1, 0, 1],
        ] {
            assert_eq!(
                FaultReplySuccess::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    #[test]
    fn endpoint_wait_accepts_the_full_mm_fault_bitmap() {
        let endpoint = RawHandle::new(12, 2, HandleType::Endpoint).unwrap();
        let interests = ENDPOINT_REQUEST_AVAILABLE | ENDPOINT_FAULT_AVAILABLE;
        let call = TrapCall::wait_endpoint_request_with_interests(
            endpoint,
            interests,
            7,
            AbsoluteDeadline::new(400, 5),
        )
        .unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(400, 5),
                arguments: WaitArguments::One {
                    target: endpoint,
                    interests,
                    expected: 7,
                },
            }))
        );
        assert_eq!(
            IpcWaitResult::from_endpoint_call_success_with_interests(
                KernelCallSuccess {
                    words: [0, 8, u64::from(interests) << 32],
                },
                interests,
            )
            .unwrap()
            .readiness_sequence(),
            8
        );
        assert_eq!(
            IpcWaitResult::from_endpoint_call_success_with_interests(
                KernelCallSuccess {
                    words: [0, 8, 1u64 << 40],
                },
                interests,
            ),
            Err(KernelCallError::NonCanonicalSuccess)
        );
    }

    use shared::{
        block_service::BlockEndpointRequest,
        device_gateway::DmaDirection,
        kernel_abi::{AtomicWidth, HandleType, OperationId, VirtualLayoutReservationId},
        memory_service::{MmDeviceLayoutSpec, MmSystemMemoryRequestId},
    };

    #[test]
    fn typed_calls_round_trip_through_the_shared_decoder() {
        let target = RawHandle::new(7, 3, HandleType::Endpoint).unwrap();
        let request = CapInvokeRequest {
            target,
            control: CapInvokeControl::new(OperationId(9), InvokeMode::Start, 2, 0).unwrap(),
            deadline: AbsoluteDeadline::new(100, 4),
            inline_words: [11, 12],
            descriptor: RawHandle::INVALID,
        };
        let call = TrapCall::cap_invoke(request).unwrap();
        assert_eq!(call.call(), KernelCall::CapInvoke);
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(request))
        );

        let wait = WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::AtomicWait, 0).unwrap(),
            deadline: AbsoluteDeadline::new(200, 5),
            arguments: WaitArguments::AtomicWait {
                local_va: 0x4000,
                expected: 17,
                width: AtomicWidth::U64,
            },
        };
        assert!(matches!(
            decode_request(
                TrapCall::wait_control(wait).unwrap().call() as u64,
                TrapCall::wait_control(wait).unwrap().words()
            ),
            Ok(DecodedKernelRequest::WaitControl(found)) if found == wait
        ));
        let wait_one_target = RawHandle::new(9, 2, HandleType::StartPermit).unwrap();
        let wait_one =
            TrapCall::wait_one(wait_one_target, 3, 7, AbsoluteDeadline::new(250, 5)).unwrap();
        assert_eq!(
            decode_request(wait_one.call() as u64, wait_one.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(250, 5),
                arguments: WaitArguments::One {
                    target: wait_one_target,
                    interests: 3,
                    expected: 7,
                },
            }))
        );
        let permit_wait = TrapCall::wait_start_permit(
            wait_one_target,
            START_PERMIT_READY_MASK,
            7,
            AbsoluteDeadline::new(250, 5),
        )
        .unwrap();
        assert_eq!(permit_wait, wait_one);
        assert_eq!(
            TrapCall::wait_start_permit(
                wait_one_target,
                START_PERMIT_READY_MASK << 1,
                7,
                AbsoluteDeadline::new(250, 5),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::wait_start_permit(
                RawHandle::new(10, 2, HandleType::File).unwrap(),
                START_PERMIT_READY_TERMINAL,
                7,
                AbsoluteDeadline::new(250, 5),
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let device_wait_target = RawHandle::new(12, 3, HandleType::Device).unwrap();
        let device_wait = TrapCall::wait_device(
            device_wait_target,
            DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
            11,
            AbsoluteDeadline::new(260, 5),
        )
        .unwrap();
        assert_eq!(
            decode_request(device_wait.call() as u64, device_wait.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(260, 5),
                arguments: WaitArguments::One {
                    target: device_wait_target,
                    interests: DEVICE_READY_MASK,
                    expected: 11,
                },
            }))
        );
        assert_eq!(
            TrapCall::wait_device(
                device_wait_target,
                DEVICE_READY_MASK << 1,
                11,
                AbsoluteDeadline::new(260, 5),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::wait_device(
                RawHandle::new(12, 3, HandleType::File).unwrap(),
                DEVICE_READY_INTERRUPT_PENDING,
                11,
                AbsoluteDeadline::new(260, 5),
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let invocation_wait_target = RawHandle::new(10, 3, HandleType::Invocation).unwrap();
        let endpoint_wait_target = RawHandle::new(11, 3, HandleType::Endpoint).unwrap();
        let ipc_wait_deadline = AbsoluteDeadline::new(275, 5);
        for (call, target, interests) in [
            (
                TrapCall::wait_invocation_terminal(invocation_wait_target, 9, ipc_wait_deadline)
                    .unwrap(),
                invocation_wait_target,
                INVOCATION_TERMINAL,
            ),
            (
                TrapCall::wait_endpoint_request(endpoint_wait_target, 9, ipc_wait_deadline)
                    .unwrap(),
                endpoint_wait_target,
                ENDPOINT_REQUEST_AVAILABLE,
            ),
        ] {
            assert_eq!(
                decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                    control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                    deadline: ipc_wait_deadline,
                    arguments: WaitArguments::One {
                        target,
                        interests,
                        expected: 9,
                    },
                }))
            );
        }
        let clock = RawHandle::new(10, 2, HandleType::Clock).unwrap();
        let clock_now = TrapCall::clock_now(clock).unwrap();
        assert_eq!(
            decode_request(clock_now.call() as u64, clock_now.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: clock,
                control: CapInvokeControl::new(CLOCK_OPERATION_NOW, InvokeMode::Blocking, 0, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::clock_now(RawHandle::new(11, 2, HandleType::File).unwrap()),
            Err(KernelStatus::WrongHandleType)
        );
        let process = RawHandle::new(11, 2, HandleType::Process).unwrap();
        let snapshot_deadline = AbsoluteDeadline::new(300, 5);
        let snapshot =
            TrapCall::snapshot_control_buffer(process, 0x8000, 48, snapshot_deadline).unwrap();
        assert_eq!(
            decode_request(snapshot.call() as u64, snapshot.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: process,
                control: CapInvokeControl::new(
                    PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
                    InvokeMode::Blocking,
                    2,
                    0,
                )
                .unwrap(),
                deadline: snapshot_deadline,
                inline_words: [0x8000, 48],
                descriptor: RawHandle::INVALID,
            }))
        );
        let boot_context =
            TrapCall::process_describe_boot_context(process, snapshot_deadline).unwrap();
        assert_eq!(
            decode_request(boot_context.call() as u64, boot_context.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: process,
                control: CapInvokeControl::new(
                    PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: snapshot_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        for result in [
            TrapCall::snapshot_control_buffer(process, 0, 48, snapshot_deadline),
            TrapCall::snapshot_control_buffer(process, 0x8000, 0, snapshot_deadline),
            TrapCall::snapshot_control_buffer(
                process,
                0x8000,
                PROCESS_CONTROL_BUFFER_MAX_BYTES + 1,
                snapshot_deadline,
            ),
        ] {
            assert_eq!(result, Err(KernelStatus::InvalidDescriptor));
        }
        assert_eq!(
            TrapCall::snapshot_control_buffer(
                RawHandle::new(11, 2, HandleType::File).unwrap(),
                0x8000,
                48,
                snapshot_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let mut dirty_deadline = snapshot_deadline;
        dirty_deadline.reserved = 1;
        assert_eq!(
            TrapCall::snapshot_control_buffer(process, 0x8000, 48, dirty_deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        let buffer = RawHandle::new(12, 3, HandleType::Buffer).unwrap();
        let describe_deadline = AbsoluteDeadline::new(325, 5);
        let describe = TrapCall::buffer_describe_local_window(buffer, describe_deadline).unwrap();
        assert_eq!(
            decode_request(describe.call() as u64, describe.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: buffer,
                control: CapInvokeControl::new(
                    BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: describe_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::buffer_describe_local_window(buffer, AbsoluteDeadline::new(325, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::buffer_describe_local_window(process, describe_deadline),
            Err(KernelStatus::WrongHandleType)
        );
        let close_buffer = TrapCall::close_control_buffer(buffer).unwrap();
        assert_eq!(
            decode_request(close_buffer.call() as u64, close_buffer.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: buffer,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::close_control_buffer(process),
            Err(KernelStatus::WrongHandleType)
        );
        let endpoint = RawHandle::new(12, 2, HandleType::Endpoint).unwrap();
        let receive_deadline = AbsoluteDeadline::new(400, 5);
        let receive = TrapCall::endpoint_receive(
            endpoint,
            0x9000,
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            receive_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(receive.call() as u64, receive.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    ENDPOINT_OPERATION_RECEIVE,
                    InvokeMode::Receive,
                    2,
                    0,
                )
                .unwrap(),
                deadline: receive_deadline,
                inline_words: [0x9000, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::endpoint_receive(
                endpoint,
                0x9000,
                (RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES - 1) as u64,
                receive_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invocation_descriptor = RawHandle::new(13, 2, HandleType::Buffer).unwrap();
        let invoke_deadline = AbsoluteDeadline::new(425, 5);
        for (call, mode) in [
            (
                TrapCall::endpoint_invoke_start(
                    endpoint,
                    OperationId(7),
                    2,
                    [11, 12],
                    invocation_descriptor,
                    1,
                    invoke_deadline,
                )
                .unwrap(),
                InvokeMode::Start,
            ),
            (
                TrapCall::endpoint_send(
                    endpoint,
                    OperationId(7),
                    2,
                    [11, 12],
                    invocation_descriptor,
                    1,
                    invoke_deadline,
                )
                .unwrap(),
                InvokeMode::Send,
            ),
        ] {
            assert_eq!(
                decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                    target: endpoint,
                    control: CapInvokeControl::new(OperationId(7), mode, 2, 1).unwrap(),
                    deadline: invoke_deadline,
                    inline_words: [11, 12],
                    descriptor: invocation_descriptor,
                }))
            );
        }
        let layout_request = MmSystemMemoryRequest::Reserve {
            request: MmSystemMemoryRequestId::new(21).unwrap(),
            spec: MmDeviceLayoutSpec::new(1, 12, true).unwrap(),
        };
        let layout_call = TrapCall::mm_system_memory_invoke_start(
            endpoint,
            layout_request,
            RawHandle::INVALID,
            invoke_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(layout_call.call() as u64, layout_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control:
                    CapInvokeControl::new(layout_request.operation(), InvokeMode::Start, 2, 0,)
                        .unwrap(),
                deadline: invoke_deadline,
                inline_words: layout_request.inline_words(),
                descriptor: RawHandle::INVALID,
            }))
        );
        let client_buffer = RawHandle::new(18, 2, HandleType::Buffer).unwrap();
        assert_eq!(
            TrapCall::mm_system_memory_invoke_start(
                endpoint,
                layout_request,
                client_buffer,
                invoke_deadline
            ),
            Err(KernelStatus::InvalidDescriptor),
        );
        let block_descriptor = RawHandle::new(19, 2, HandleType::Buffer).unwrap();
        let block_request = BlockEndpointRequest::read(9, 2, 4096, client_buffer).unwrap();
        let block_call = TrapCall::block_service_invoke_start(
            endpoint,
            block_request,
            block_descriptor,
            invoke_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(block_call.call() as u64, block_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(block_request.operation(), InvokeMode::Start, 2, 1,)
                    .unwrap(),
                deadline: invoke_deadline,
                inline_words: block_request.inline_words(),
                descriptor: block_descriptor,
            }))
        );
        let flush = BlockEndpointRequest::Flush;
        let flush_call = TrapCall::block_service_invoke_start(
            endpoint,
            flush,
            RawHandle::INVALID,
            invoke_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(flush_call.call() as u64, flush_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(flush.operation(), InvokeMode::Start, 0, 0,)
                    .unwrap(),
                deadline: invoke_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let describe = BlockEndpointRequest::DescribeNamespace;
        let describe_call = TrapCall::block_service_invoke_start(
            endpoint,
            describe,
            RawHandle::INVALID,
            invoke_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(describe_call.call() as u64, describe_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(describe.operation(), InvokeMode::Start, 0, 0,)
                    .unwrap(),
                deadline: invoke_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::block_service_invoke_start(
                endpoint,
                block_request,
                RawHandle::INVALID,
                invoke_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::block_service_invoke_start(
                endpoint,
                flush,
                block_descriptor,
                invoke_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let entropy_request = EntropySourceRequest::fill_batch(0, client_buffer).unwrap();
        let entropy_call = TrapCall::entropy_source_invoke_start(
            endpoint,
            entropy_request,
            block_descriptor,
            invoke_deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(entropy_call.call() as u64, entropy_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    entropy_request.operation(),
                    InvokeMode::Start,
                    0,
                    1,
                )
                .unwrap(),
                deadline: invoke_deadline,
                inline_words: [0, 0],
                descriptor: block_descriptor,
            }))
        );
        assert_eq!(
            TrapCall::entropy_source_invoke_start(
                endpoint,
                entropy_request,
                RawHandle::INVALID,
                invoke_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::endpoint_send(
                endpoint,
                ENDPOINT_OPERATION_RECEIVE,
                0,
                [0, 0],
                RawHandle::INVALID,
                0,
                invoke_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invocation = RawHandle::new(14, 2, HandleType::Invocation).unwrap();
        let cancel = TrapCall::invocation_cancel(invocation).unwrap();
        assert_eq!(
            decode_request(cancel.call() as u64, cancel.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: invocation,
                control: CapInvokeControl::new(
                    INVOCATION_OPERATION_CANCEL,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let take = TrapCall::invocation_take_result(
            invocation,
            0xa000,
            INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
        )
        .unwrap();
        assert_eq!(
            decode_request(take.call() as u64, take.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: invocation,
                control: CapInvokeControl::new(
                    INVOCATION_OPERATION_TAKE_RESULT,
                    InvokeMode::Receive,
                    2,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0xa000, INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64],
                descriptor: RawHandle::INVALID,
            }))
        );
        let close_invocation = TrapCall::close_invocation(invocation).unwrap();
        assert_eq!(
            decode_request(close_invocation.call() as u64, close_invocation.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: invocation,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::close_invocation(endpoint),
            Err(KernelStatus::WrongHandleType)
        );
        let reply = RawHandle::new(15, 2, HandleType::Reply).unwrap();
        let reply_commit =
            TrapCall::reply_commit(reply, 0xffff_fffe, [19, 23], invocation_descriptor, 1).unwrap();
        assert_eq!(
            decode_request(reply_commit.call() as u64, reply_commit.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 1,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0xffff_fffe, 0),
                inline_words: [19, 23],
                descriptor: invocation_descriptor,
            }))
        );
        let block_reply = TrapCall::block_service_reply_commit(
            reply,
            BlockServiceProviderStatus::CompletionUnknown,
        )
        .unwrap();
        assert_eq!(
            decode_request(block_reply.call() as u64, block_reply.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(
                    BlockServiceProviderStatus::CompletionUnknown as u64,
                    0,
                ),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let namespace = BlockNamespaceReply::success(65_536, 4096).unwrap();
        let namespace_reply = TrapCall::block_namespace_reply_commit(reply, namespace).unwrap();
        assert_eq!(
            decode_request(namespace_reply.call() as u64, namespace_reply.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(BlockServiceProviderStatus::Success as u64, 0),
                inline_words: [65_536, 4096],
                descriptor: RawHandle::INVALID,
            }))
        );
        let raw_store_result = RawStoreServiceReply::read_object_range(4096, 1024).unwrap();
        let raw_store_request = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1; 4],
            object_offset: 3072,
            requested_bytes: 1024,
            buffer_offset: 0,
            buffer: RawHandle::new(16, 2, HandleType::Buffer).unwrap(),
        };
        let raw_store_reply =
            TrapCall::raw_store_reply_commit(reply, raw_store_request, raw_store_result).unwrap();
        assert_eq!(
            decode_request(raw_store_reply.call() as u64, raw_store_reply.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(
                    shared::raw_store_service::RawStoreProviderStatus::Success as u64,
                    0,
                ),
                inline_words: [4096, 1024],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::raw_store_reply_commit(
                reply,
                RawStoreEndpointRequest::DescribeCapacity,
                raw_store_result,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::raw_store_reply_commit(
                reply,
                raw_store_request,
                RawStoreServiceReply::read_object_range(4096, 0).unwrap(),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let rejected_operation = shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY;
        let rejected = RawStoreServiceReply::failure(
            rejected_operation,
            shared::raw_store_service::RawStoreProviderStatus::InvalidRequest,
        )
        .unwrap();
        let rejection =
            TrapCall::raw_store_rejection_reply_commit(reply, rejected_operation, rejected)
                .unwrap();
        assert_eq!(
            decode_request(rejection.call() as u64, rejection.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(
                    shared::raw_store_service::RawStoreProviderStatus::InvalidRequest as u64,
                    0,
                ),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::raw_store_rejection_reply_commit(
                reply,
                rejected_operation,
                RawStoreServiceReply::read_object_range(4096, 1024).unwrap(),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::raw_store_rejection_reply_commit(reply, OperationId(99), rejected),
            Err(KernelStatus::InvalidDescriptor)
        );
        let not_found = RawStoreServiceReply::failure(
            rejected_operation,
            shared::raw_store_service::RawStoreProviderStatus::NotFound,
        )
        .unwrap();
        assert_eq!(
            TrapCall::raw_store_rejection_reply_commit(reply, rejected_operation, not_found),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mismatch = RawStoreServiceReply::failure(
            shared::raw_store_service::RAW_STORE_OPERATION_READ_REF,
            shared::raw_store_service::RawStoreProviderStatus::NotAuthorized,
        )
        .unwrap();
        assert_eq!(
            TrapCall::raw_store_rejection_reply_commit(reply, rejected_operation, mismatch),
            Err(KernelStatus::InvalidDescriptor)
        );
        let entropy_reply = TrapCall::entropy_source_reply_commit(
            reply,
            EntropySourceProviderStatus::Success,
            3,
            9,
        )
        .unwrap();
        assert_eq!(
            decode_request(entropy_reply.call() as u64, entropy_reply.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(EntropySourceProviderStatus::Success as u64, 0),
                inline_words: [3, 9],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::entropy_source_reply_commit(
                reply,
                EntropySourceProviderStatus::Success,
                0,
                9,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::entropy_source_reply_commit(
                reply,
                EntropySourceProviderStatus::Unavailable,
                3,
                9,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let handoff = RawHandle::new(11, 2, HandleType::BootMemoryHandoff).unwrap();
        let describe = TrapCall::boot_memory_import_window_describe(handoff).unwrap();
        assert_eq!(
            decode_request(describe.call() as u64, describe.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: handoff,
                control: CapInvokeControl::new(
                    BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::boot_memory_import_window_describe(
                RawHandle::new(11, 2, HandleType::File).unwrap()
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let memory_control = RawHandle::new(14, 2, HandleType::MemoryControl).unwrap();
        let memory_descriptor = RawHandle::new(15, 2, HandleType::Buffer).unwrap();
        let memory_deadline = AbsoluteDeadline::new(450, 7);
        for (call, operation) in [
            (
                TrapCall::memory_control_project_device_layout(
                    memory_control,
                    memory_descriptor,
                    memory_deadline,
                )
                .unwrap(),
                MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
            ),
            (
                TrapCall::memory_control_cancel_device_layout(
                    memory_control,
                    memory_descriptor,
                    memory_deadline,
                )
                .unwrap(),
                MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
            ),
            (
                TrapCall::memory_control_observe_device_layout(
                    memory_control,
                    memory_descriptor,
                    memory_deadline,
                )
                .unwrap(),
                MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
            ),
            (
                TrapCall::memory_control_acknowledge_device_layout_release(
                    memory_control,
                    memory_descriptor,
                    memory_deadline,
                )
                .unwrap(),
                MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
            ),
        ] {
            assert_eq!(
                decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                    target: memory_control,
                    control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
                    deadline: memory_deadline,
                    inline_words: [0, 0],
                    descriptor: memory_descriptor,
                }))
            );
        }
        let boot_context = ProcessBootContextObservation::new(11, 5, 17).unwrap();
        assert_eq!(
            process_boot_context_from_call_success(KernelCallSuccess {
                words: boot_context.to_result_words(),
            }),
            Ok(boot_context)
        );
        assert_eq!(
            process_boot_context_from_call_success(KernelCallSuccess { words: [11, 0, 17] }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            TrapCall::memory_control_project_device_layout(
                RawHandle::new(14, 2, HandleType::File).unwrap(),
                memory_descriptor,
                memory_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let device = RawHandle::new(16, 2, HandleType::Device).unwrap();
        let device_descriptor = RawHandle::new(17, 2, HandleType::Buffer).unwrap();
        let device_deadline = AbsoluteDeadline::new(475, 7);
        let map = TrapCall::device_map_mmio(device, device_descriptor, device_deadline).unwrap();
        assert_eq!(
            decode_request(map.call() as u64, map.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_MAP_MMIO,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: device_deadline,
                inline_words: [0, 0],
                descriptor: device_descriptor,
            }))
        );
        let unmap = TrapCall::device_unmap_mmio(device, 31).unwrap();
        assert_eq!(
            decode_request(unmap.call() as u64, unmap.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_UNMAP_MMIO,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [31, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::device_map_mmio(
                RawHandle::new(16, 2, HandleType::File).unwrap(),
                device_descriptor,
                device_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::device_map_mmio(
                device,
                RawHandle::new(17, 2, HandleType::File).unwrap(),
                device_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::device_unmap_mmio(device, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        let bind = TrapCall::device_bind_dma(device, device_descriptor, device_deadline).unwrap();
        assert_eq!(
            decode_request(bind.call() as u64, bind.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_BIND_DMA,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: device_deadline,
                inline_words: [0, 0],
                descriptor: device_descriptor,
            }))
        );
        let namespace = TrapCall::device_describe_block_namespace(device, device_deadline).unwrap();
        assert_eq!(
            decode_request(namespace.call() as u64, namespace.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: device_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let ack = TrapCall::device_acknowledge_interrupt(device, 41).unwrap();
        assert_eq!(
            decode_request(ack.call() as u64, ack.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [41, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::device_bind_dma(
                device,
                RawHandle::new(17, 2, HandleType::File).unwrap(),
                device_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::device_acknowledge_interrupt(device, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::memory_control_project_device_layout(
                memory_control,
                RawHandle::new(15, 2, HandleType::File).unwrap(),
                memory_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let permit = RawHandle::new(12, 4, HandleType::StartPermit).unwrap();
        let commit_deadline = AbsoluteDeadline::new(500, 7);
        let commit = TrapCall::start_commit(permit, commit_deadline).unwrap();
        assert_eq!(
            decode_request(commit.call() as u64, commit.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: permit,
                control: CapInvokeControl::new(
                    START_PERMIT_OPERATION_COMMIT,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: commit_deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let process_self_descriptor = RawHandle::new(18, 2, HandleType::Buffer).unwrap();
        let stage_process_self =
            TrapCall::start_stage_process_self(permit, process_self_descriptor, commit_deadline)
                .unwrap();
        assert_eq!(
            decode_request(stage_process_self.call() as u64, stage_process_self.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: permit,
                control: CapInvokeControl::new(
                    START_PERMIT_OPERATION_STAGE_PROCESS_SELF,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: commit_deadline,
                inline_words: [0, 0],
                descriptor: process_self_descriptor,
            }))
        );
        assert_eq!(
            TrapCall::start_stage_process_self(
                permit,
                process_self_descriptor,
                AbsoluteDeadline::new(500, 0),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::start_stage_process_self(
                permit,
                RawHandle::new(18, 2, HandleType::File).unwrap(),
                commit_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::start_stage_process_self(
                RawHandle::new(13, 4, HandleType::File).unwrap(),
                process_self_descriptor,
                commit_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        let close = TrapCall::close_start_permit(permit).unwrap();
        assert_eq!(
            decode_request(close.call() as u64, close.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: permit,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0,)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(
            TrapCall::start_commit(permit, AbsoluteDeadline::new(500, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::start_commit(
                RawHandle::new(13, 4, HandleType::File).unwrap(),
                commit_deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            decode_request(
                TrapCall::yield_now().call() as u64,
                TrapCall::yield_now().words()
            ),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::Yield
            ))
        );

        let ready = TrapCall::boot_root_ready([0x5a; 32]).unwrap();
        assert_eq!(
            decode_request(ready.call() as u64, ready.words()),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReady {
                    ready_contract_digest: [0x5a; 32],
                }
            ))
        );
        let ready_failed = TrapCall::boot_root_ready_failed(0x33, [0xa5; 32]).unwrap();
        assert_eq!(
            decode_request(ready_failed.call() as u64, ready_failed.words()),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReadyFailed {
                    status: 0x33,
                    mm_stage: None,
                    failure_digest: [0xa5; 32],
                }
            ))
        );
        let mm_failed = TrapCall::boot_mm_initialization_failed(
            MmInitializationFailureStage::ImportWindowVerify,
            KernelStatus::AbiRevisionMismatch,
            [0x6c; 32],
        )
        .unwrap();
        assert_eq!(
            decode_request(mm_failed.call() as u64, mm_failed.words()),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootRootReadyFailed {
                    status: KernelStatus::AbiRevisionMismatch as u32,
                    mm_stage: Some(MmInitializationFailureStage::ImportWindowVerify),
                    failure_digest: [0x6c; 32],
                }
            ))
        );
    }

    #[test]
    fn wait_many_round_trips_and_zero_count_stays_reserved_for_sleep_until() {
        let spec_buffer = RawHandle::new(21, 4, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(300, 8);
        let call = TrapCall::wait_many(spec_buffer, 2, deadline).unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitMany, 2).unwrap(),
                deadline,
                arguments: WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                },
            }))
        );
        assert_eq!(
            TrapCall::wait_many(spec_buffer, 0, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::wait_many(spec_buffer, MAX_WAIT_SPECS + 1, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::wait_many(
                RawHandle::new(22, 4, HandleType::File).unwrap(),
                2,
                deadline,
            ),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::wait_many(spec_buffer, 2, AbsoluteDeadline::new(300, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::wait_many(
                spec_buffer,
                2,
                AbsoluteDeadline {
                    ticks: 300,
                    clock_epoch: 8,
                    reserved: 1,
                },
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn sleep_until_round_trips_and_rejects_noncanonical_deadlines() {
        let deadline = AbsoluteDeadline::new(300, 8);
        let call = TrapCall::sleep_until(deadline).unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::WaitControl(WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitMany, 0).unwrap(),
                deadline,
                arguments: WaitArguments::Many {
                    spec_count: 0,
                    spec_buffer: RawHandle::INVALID,
                },
            }))
        );
        assert_eq!(
            TrapCall::sleep_until(AbsoluteDeadline::new(300, 0)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::sleep_until(AbsoluteDeadline {
                ticks: 300,
                clock_epoch: 8,
                reserved: 1,
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn wait_many_result_is_count_bound_and_authority_free() {
        let result = WaitManyResult::from_call_success(
            KernelCallSuccess::from_result_words([
                KernelStatus::Success as u64,
                0x55,
                19,
                shared::kernel_abi::pack_wait_observation(1, 0x12),
            ])
            .unwrap(),
            2,
        )
        .unwrap();
        assert_eq!(result.user_key(), 0x55);
        assert_eq!(result.readiness_sequence(), 19);
        assert_eq!(result.spec_index(), 1);
        assert_eq!(result.readiness(), 0x12);

        let spurious = WaitManyResult::from_call_success(
            KernelCallSuccess {
                words: [0x77, 23, shared::kernel_abi::pack_wait_observation(1, 0)],
            },
            2,
        )
        .unwrap();
        assert_eq!(spurious.user_key(), 0x77);
        assert_eq!(spurious.readiness_sequence(), 23);
        assert_eq!(spurious.spec_index(), 1);
        assert_eq!(spurious.readiness(), 0);

        for (words, expected_spec_count) in [
            (
                [0x55, 19, shared::kernel_abi::pack_wait_observation(0, 0x12)],
                0,
            ),
            (
                [0x55, 19, shared::kernel_abi::pack_wait_observation(0, 0x12)],
                MAX_WAIT_SPECS + 1,
            ),
            (
                [0x55, 19, shared::kernel_abi::pack_wait_observation(2, 0x12)],
                2,
            ),
        ] {
            assert_eq!(
                WaitManyResult::from_call_success(KernelCallSuccess { words }, expected_spec_count,),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
    }

    #[test]
    fn process_reclaim_calls_and_results_are_exact_and_canonical() {
        use shared::kernel_abi::{HandleType, ProcessReclaimBlocker as B, ProcessReclaimPhase as P};
        let target = RawHandle::new(31, 4, HandleType::Process).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let observe = TrapCall::observe_process_reclaim(target, deadline).unwrap();
        assert_eq!(observe.words().words[1] as u32, PROCESS_OPERATION_OBSERVE_RECLAIM.0);
        assert_eq!(observe.words().words, [target.raw(), CapInvokeControl::new(PROCESS_OPERATION_OBSERVE_RECLAIM, InvokeMode::Blocking, 0, 0).unwrap().raw(), 500, 9, 0, 0, 0]);
        let progress = TrapCall::progress_process_reclaim(target, 77, u64::MAX, deadline).unwrap();
        assert_eq!(progress.words().words[4..6], [77, u64::MAX]);
        assert_eq!(
            decode_request(progress.call() as u64, progress.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target,
                control: CapInvokeControl::new(PROCESS_OPERATION_PROGRESS_RECLAIM, InvokeMode::Blocking, 2, 0).unwrap(),
                deadline,
                inline_words: [77, u64::MAX],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(TrapCall::progress_process_reclaim(target, 0, 0, deadline), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::observe_process_reclaim(target, AbsoluteDeadline::new(500, 0)), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::observe_process_reclaim(RawHandle::new(31, 4, HandleType::File).unwrap(), deadline), Err(KernelStatus::WrongHandleType));

        let read = TrapCall::read_process_completion(target, 77, 0x8000, deadline).unwrap();
        assert_eq!(read.words().words, [target.raw(), CapInvokeControl::new(PROCESS_OPERATION_READ_COMPLETION, InvokeMode::Blocking, 2, 0).unwrap().raw(), 500, 9, 77, 0x8000, 0]);
        let ack = TrapCall::acknowledge_process_completion(target, 77, deadline).unwrap();
        assert_eq!(ack.words().words, [target.raw(), CapInvokeControl::new(PROCESS_OPERATION_ACK_COMPLETION, InvokeMode::Blocking, 1, 0).unwrap().raw(), 500, 9, 77, 0, 0]);
        let stop = TrapCall::stop_process(target, 23, deadline).unwrap();
        assert_eq!(stop.words().words, [target.raw(), CapInvokeControl::new(PROCESS_OPERATION_STOP, InvokeMode::Blocking, 1, 0).unwrap().raw(), 500, 9, 23, 0, 0]);
        assert_eq!(
            decode_request(stop.call() as u64, stop.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target,
                control: CapInvokeControl::new(PROCESS_OPERATION_STOP, InvokeMode::Blocking, 1, 0).unwrap(),
                deadline,
                inline_words: [23, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        assert_eq!(TrapCall::read_process_completion(target, 0, 0x8000, deadline), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::read_process_completion(target, 77, 0, deadline), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::acknowledge_process_completion(target, 0, deadline), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::read_process_completion(target, 77, 0x8000, AbsoluteDeadline::new(500, 0)), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::stop_process(target, 0, deadline), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::stop_process(target, 23, AbsoluteDeadline::new(500, 0)), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(TrapCall::stop_process(RawHandle::new(31, 4, HandleType::File).unwrap(), 23, deadline), Err(KernelStatus::WrongHandleType));
        assert_eq!(ProcessStopResult::from_call_success(23, KernelCallSuccess { words: [1, 23, 0] })
            .unwrap().exit(), 1);
        for (epoch, words) in [(0, [1, 23, 0]), (23, [0, 23, 0]),
            (23, [1, 24, 0]), (23, [1, 23, 1])] {
            assert_eq!(ProcessStopResult::from_call_success(epoch, KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess));
        }

        let pending = ProcessReclaimObservation::new(P::Reclaiming, ProcessReclaimObservation::PENDING_ADDRESS_SPACE, B::Pending, 77, 0).unwrap();
        assert_eq!(ProcessReclaimResult::from_progress_success(77, 0, KernelCallSuccess { words: pending.to_result_words() }).unwrap().observation(), pending);
        let complete = ProcessReclaimObservation::new(P::Completed, 0, B::None, 77, 9).unwrap();
        assert_eq!(ProcessReclaimResult::from_progress_success(77, 9, KernelCallSuccess { words: complete.to_result_words() }).unwrap().observation(), complete);
        assert!(ProcessReclaimResult::from_progress_success(78, 0, KernelCallSuccess { words: pending.to_result_words() }).is_err());
        assert!(ProcessReclaimResult::from_progress_success(77, 1, KernelCallSuccess { words: pending.to_result_words() }).is_err());
        assert!(ProcessReclaimResult::from_observe_success(KernelCallSuccess { words: pending.to_result_words() }).is_err());
        let blocked = ProcessReclaimObservation::new(P::ExitPending, 12, B::Unsupported, 77, 0).unwrap();
        assert!(ProcessReclaimResult::from_observe_success(KernelCallSuccess { words: blocked.to_result_words() }).is_err());
    }

    fn completion_record_bytes_for_test() -> [u8; shared::completion_record::COMPLETION_RECORD_BYTES] {
        use shared::completion_record::*;
        use shared::kernel_abi::HandleType;
        let process = CompletionObjectIdentity { kind: HandleType::Process, slot: 4, generation: 9 };
        let identity = CompletionExitIdentity { process, exit: 77 };
        let record = CompletionRecordObservation {
            identity,
            termination: CompletionTermination {
                identity, cause: CompletionCause::ExitDeclared, actor: CompletionActor::Kernel,
                status: 0, lifecycle_epoch: 3, address_space: Some((2, 3)), context: None,
                attachment_count: 0, attachments: [None; COMPLETION_ATTACHMENT_SLOTS],
            },
            finalized: CompletionFinalized { identity, threads_released: 1, handles_closed: 0 },
            handle_table_closure: CompletionHandleClosure {
                identity, pre_close_snapshot: [0; 32], post_close_snapshot: [0; 32], closed_handle_count: 0,
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity, lifecycle_epoch: 3, address_space: (2, 3), previous_generation: 1,
                outcome: CompletionAddressSpaceOutcome::Retired, asid: 0, root_index: 0,
                root_generation: 1, root_gpa: 0, target_harts: 0, closure_digest: [0; 32],
                initial_layout_seal_digest: [0; 32], page_set_digest: [0; 32],
                disposition_digest: [0; 32], vm_leaf_digest: [0; 32], resident_detach_digest: [0; 32],
                scrubbed_digest: [0; 32], leaf_count: 0, unique_page_count: 0, scrub_page_count: 0,
                retained_page_count: 0, remaining_attachment_count: 0, remaining_owner_count: 0,
                details: CompletionAddressSpaceDetails::Published {
                    historic_owner: (1, 1), pending_count: 0, thread_set_digest: [0; 32],
                    current_view_count: 0, current_view_digest: [0; 32], release_digest: [0; 32],
                },
            },
            ipc_closure: None, device_closure: None,
        };
        let mut bytes = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn completion_decoders_reject_wrong_echo_epoch_and_ack_reserved_words() {
        use shared::completion_record::COMPLETION_RECORD_BYTES;
        let bytes = completion_record_bytes_for_test();
        let success = KernelCallSuccess { words: [COMPLETION_RECORD_BYTES as u64, 4, 9] };
        assert!(decode_process_completion_record(success, 77, 3, &bytes).is_ok());
        assert_eq!(decode_process_completion_record(success, 77, 4, &bytes), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_record(KernelCallSuccess { words: [COMPLETION_RECORD_BYTES as u64, 5, 9] }, 77, 3, &bytes), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_record(success, 78, 3, &bytes), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_record(KernelCallSuccess { words: [COMPLETION_RECORD_BYTES as u64 - 1, 4, 9] }, 77, 3, &bytes), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_record(success, 77, 3, &bytes[..COMPLETION_RECORD_BYTES - 1]), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_ack(KernelCallSuccess { words: [0, 0, 1] }, 9), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_ack(KernelCallSuccess { words: [1, 9, 0] }, 9), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(decode_process_completion_ack(KernelCallSuccess { words: [1, 10, 0] }, RawHandle::GENERATION_MASK as u32), Err(KernelCallError::NonCanonicalSuccess));
    }

    #[test]
    fn client_rejects_noncanonical_typed_structs_and_unknown_results() {
        assert_eq!(
            TrapCall::boot_root_ready([0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::boot_root_ready_failed(1, [0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::boot_mm_initialization_failed(
                MmInitializationFailureStage::EntryContract,
                KernelStatus::Success,
                [1; 32],
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([u64::MAX, 1, 2, 3]),
            Err(KernelCallError::UnknownKernelStatus(u64::MAX))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::ProviderDead as u64, 1, 2, 3]),
            Err(KernelCallError::NonCanonicalFailure(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::ProviderDead as u64, 0, 0, 0]),
            Err(KernelCallError::Kernel(KernelStatus::ProviderDead))
        );
        assert_eq!(
            KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 1, 2, 3]),
            Ok(KernelCallSuccess { words: [1, 2, 3] })
        );
        let namespace = DeviceBlockNamespaceObservation::new(67_584, 512).unwrap();
        assert_eq!(
            KernelCallSuccess {
                words: namespace.to_result_words(),
            }
            .expect_device_block_namespace(),
            Ok(namespace)
        );
        assert_eq!(
            KernelCallSuccess {
                words: [67_584, 512, 1],
            }
            .expect_device_block_namespace(),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let snapshot_handle = RawHandle::new(6, 2, HandleType::Buffer).unwrap();
        assert_eq!(
            ControlBufferSnapshot::from_call_success(
                KernelCallSuccess {
                    words: [snapshot_handle.raw(), 40, 0],
                },
                40,
            ),
            Ok(ControlBufferSnapshot {
                handle: snapshot_handle,
                byte_count: 40,
            })
        );
        for result in [
            KernelCallSuccess {
                words: [snapshot_handle.raw(), 39, 0],
            },
            KernelCallSuccess {
                words: [snapshot_handle.raw(), 40, 1],
            },
            KernelCallSuccess {
                words: [
                    RawHandle::new(7, 2, HandleType::Process).unwrap().raw(),
                    40,
                    0,
                ],
            },
        ] {
            assert_eq!(
                ControlBufferSnapshot::from_call_success(result, 40),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        assert_eq!(
            ControlBufferSnapshot::from_call_success(
                KernelCallSuccess {
                    words: [snapshot_handle.raw(), 0, 0],
                },
                0,
            ),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            BootMonotonicInstant::from_call_success(KernelCallSuccess { words: [100, 7, 1_000_003] }),
            Ok(BootMonotonicInstant {
                ticks: 100,
                clock_epoch: 7,
                frequency: 1_000_003,
            })
        );
        assert_eq!(
            BootMonotonicInstant::from_call_success(KernelCallSuccess {
                words: [100, u64::from(u32::MAX) + 1, 0],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            BootMonotonicInstant::from_call_success(KernelCallSuccess { words: [100, 0, 0] }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            BootMonotonicInstant::from_call_success(KernelCallSuccess { words: [100, 7, 0] }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            StartCommitResult::from_call_success(KernelCallSuccess {
                words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 11]
            }),
            Ok(StartCommitResult::Started {
                lifecycle_epoch: 9,
                start_commit_sequence: 11,
            })
        );
        assert_eq!(
            StartCommitResult::from_call_success(KernelCallSuccess {
                words: [
                    shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                    9,
                    KernelStatus::ProviderDead as u64
                ],
            }),
            Ok(StartCommitResult::TargetFailed {
                lifecycle_epoch: 9,
                status: KernelStatus::ProviderDead,
            })
        );
        for words in [
            [0, 9, 11],
            [1, 0, 11],
            [1, 9, 0],
            [2, 0, 7],
            [2, 9, 0],
            [2, 9, u64::MAX],
            [3, 9, 11],
            [9, 11, 0],
        ] {
            assert_eq!(
                StartCommitResult::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        let description = BootMemoryImportWindowDescription::from_call_success(KernelCallSuccess {
            words: [0x4000, 56, 1],
        })
        .unwrap();
        assert_eq!(description.window_gva(), 0x4000);
        assert_eq!(description.exact_byte_count(), 56);
        assert_eq!(description.schema_revision(), 1);
        for words in [
            [0, 56, 1],
            [1, 56, 1],
            [0x4000, 0, 1],
            [0x4000, 55, 1],
            [u64::MAX - 0xfff, 0x2000, 1],
            [0x4000, 56, 0],
            [0x4000, 56, 1u64 << 32 | 1],
        ] {
            assert_eq!(
                BootMemoryImportWindowDescription::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        let memory_observation = shared::kernel_abi::MemoryControlDeviceLayoutObservation::new(
            shared::kernel_abi::MemoryControlDeviceLayoutPhase::DeviceLive,
            Some(3),
            Some(7),
            Some(11),
        )
        .unwrap();
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_call_success(KernelCallSuccess {
                words: memory_observation.to_result_words(),
            })
            .map(MemoryControlDeviceLayoutObservation::get),
            Ok(memory_observation)
        );
        let bulk_observation = shared::kernel_abi::BufferLocalWindowObservation::new(
            0x5000_0000,
            0x2000,
            shared::kernel_abi::BUFFER_RIGHT_READ | shared::kernel_abi::BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        assert_eq!(
            BufferLocalWindowObservation::from_call_success(KernelCallSuccess {
                words: bulk_observation.to_result_words(),
            })
            .map(BufferLocalWindowObservation::get),
            Ok(bulk_observation)
        );
        for words in [
            [0, 0x2000, shared::kernel_abi::BUFFER_RIGHT_READ],
            [0x5000_0001, 0x2000, shared::kernel_abi::BUFFER_RIGHT_READ],
            [0x5000_0000, 0, shared::kernel_abi::BUFFER_RIGHT_READ],
            [
                0x5000_0000,
                0x2000,
                shared::kernel_abi::BUFFER_RIGHT_BIND_DMA,
            ],
        ] {
            assert_eq!(
                BufferLocalWindowObservation::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_call_success(KernelCallSuccess {
                words: [
                    shared::kernel_abi::MemoryControlDeviceLayoutPhase::DeviceReserved as u64,
                    1,
                    0,
                ],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let dma_buffer = RawHandle::new(12, 3, HandleType::Buffer).unwrap();
        let publication =
            MemoryControlBufferWindowPublication::from_call_success(KernelCallSuccess {
                words: [dma_buffer.raw(), 0x8000, 0x2000],
            })
            .unwrap();
        assert_eq!(publication.buffer(), dma_buffer);
        assert_eq!(publication.gva(), 0x8000);
        assert_eq!(publication.length(), 0x2000);
        for words in [
            [0, 0x8000, 0x2000],
            [
                RawHandle::new(12, 3, HandleType::Process).unwrap().raw(),
                0x8000,
                0x2000,
            ],
            [dma_buffer.raw(), 0x8001, 0x2000],
            [dma_buffer.raw(), 0x8000, 0],
        ] {
            assert_eq!(
                MemoryControlBufferWindowPublication::from_call_success(KernelCallSuccess {
                    words,
                }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        let wait_result = StartPermitWaitResult::from_call_success(KernelCallSuccess {
            words: [0, 13, u64::from(START_PERMIT_READY_COMMIT_ELIGIBLE) << 32],
        })
        .unwrap();
        assert_eq!(wait_result.readiness_sequence(), 13);
        assert!(wait_result.commit_eligible());
        assert!(!wait_result.terminal());
        assert_eq!(wait_result.readiness(), START_PERMIT_READY_COMMIT_ELIGIBLE);
        let invocation_wait = IpcWaitResult::from_invocation_call_success(KernelCallSuccess {
            words: [0, 17, u64::from(INVOCATION_TERMINAL) << 32],
        })
        .unwrap();
        assert_eq!(invocation_wait.readiness_sequence(), 17);
        let endpoint_wait = IpcWaitResult::from_endpoint_call_success(KernelCallSuccess {
            words: [0, 19, u64::from(ENDPOINT_REQUEST_AVAILABLE) << 32],
        })
        .unwrap();
        assert_eq!(endpoint_wait.readiness_sequence(), 19);
        let device_wait = DeviceWaitResult::from_call_success(KernelCallSuccess {
            words: [
                0,
                23,
                u64::from(DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL) << 32,
            ],
        })
        .unwrap();
        assert_eq!(device_wait.readiness_sequence(), 23);
        assert_eq!(device_wait.readiness(), DEVICE_READY_MASK);
        assert!(device_wait.interrupt_pending());
        assert!(device_wait.terminal());
        for words in [
            [1, 23, u64::from(DEVICE_READY_INTERRUPT_PENDING) << 32],
            [0, 23, u64::from(DEVICE_READY_MASK << 1) << 32],
            [0, 23, (u64::from(DEVICE_READY_INTERRUPT_PENDING) << 32) | 1],
        ] {
            assert_eq!(
                DeviceWaitResult::from_call_success(KernelCallSuccess { words }),
                Err(KernelCallError::NonCanonicalSuccess)
            );
        }
        assert_eq!(
            IpcWaitResult::from_invocation_call_success(KernelCallSuccess {
                words: [0, 17, u64::from(INVOCATION_TERMINAL << 1) << 32],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            StartPermitWaitResult::from_call_success(KernelCallSuccess { words: [0, 13, 1] }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            StartPermitWaitResult::from_call_success(KernelCallSuccess {
                words: [0, 13, u64::from(START_PERMIT_READY_MASK << 1) << 32],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            KernelCallSuccess { words: [0, 0, 0] }.expect_empty(),
            Ok(())
        );
        assert_eq!(
            KernelCallSuccess { words: [1, 0, 0] }.expect_empty(),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let device_descriptor = DeviceMmioMapDescriptor::new(
            0,
            31,
            VirtualLayoutReservationId::new(2, 3).unwrap(),
            0,
            0x4000,
            0x1000,
            true,
        )
        .unwrap();
        assert_eq!(
            KernelCallSuccess {
                words: [31, 0x4000, 0x1000],
            }
            .expect_device_mmio_map(device_descriptor),
            Ok(())
        );
        assert_eq!(
            KernelCallSuccess {
                words: [31, 0x5000, 0x1000],
            }
            .expect_device_mmio_map(device_descriptor),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            KernelCallSuccess { words: [31, 0, 0] }.expect_device_mmio_unmap(31),
            Ok(())
        );
        assert_eq!(
            KernelCallSuccess { words: [31, 0, 1] }.expect_device_mmio_unmap(31),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let dma_descriptor = DeviceDmaBindDescriptor::new(
            37,
            RawHandle::new(9, 2, HandleType::Buffer).unwrap(),
            0,
            0x2000,
            DmaDirection::Bidirectional,
        )
        .unwrap();
        assert_eq!(
            KernelCallSuccess {
                words: [37, 0x9000_0000, 0x2000],
            }
            .expect_device_dma_bind(dma_descriptor),
            Ok(0x9000_0000)
        );
        assert_eq!(
            KernelCallSuccess {
                words: [37, 0x9000_0001, 0x2000],
            }
            .expect_device_dma_bind(dma_descriptor),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            KernelCallSuccess { words: [41, 0, 0] }.expect_device_interrupt_ack(41),
            Ok(())
        );
        assert_eq!(
            KernelCallSuccess { words: [41, 1, 0] }.expect_device_interrupt_ack(41),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let invocation = RawHandle::new(4, 9, HandleType::Invocation).unwrap();
        assert_eq!(
            InvocationStartResult::from_call_success(KernelCallSuccess {
                words: [invocation.raw(), 0, 0],
            })
            .unwrap()
            .invocation(),
            invocation
        );
        assert_eq!(
            InvocationStartResult::from_call_success(KernelCallSuccess {
                words: [invocation.raw(), 1, 0],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            InvocationTakeResultDelivery::from_call_success(KernelCallSuccess {
                words: [INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64, 0, 0],
            })
            .unwrap()
            .envelope_bytes(),
            INVOCATION_RESULT_ENVELOPE_HEADER_BYTES
        );
        assert_eq!(
            InvocationTakeResultDelivery::from_call_success(KernelCallSuccess {
                words: [(INVOCATION_RESULT_ENVELOPE_HEADER_BYTES - 1) as u64, 0, 0],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let reply = RawHandle::new(5, 9, HandleType::Reply).unwrap();
        let received = EndpointReceiveDelivery::from_call_success(KernelCallSuccess {
            words: [
                reply.raw(),
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
                0,
            ],
        })
        .unwrap();
        assert_eq!(received.reply(), Some(reply));
        assert_eq!(
            received.envelope_bytes(),
            RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES
        );
        assert_eq!(
            EndpointReceiveDelivery::from_call_success(KernelCallSuccess {
                words: [
                    invocation.raw(),
                    RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
                    0,
                ],
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        let instant = BootMonotonicInstant {
            ticks: 100,
            clock_epoch: 7,
            frequency: 1_000_003,
        };
        assert_eq!(
            instant.checked_add_ticks(25),
            Some(AbsoluteDeadline::new(125, 7))
        );
        assert_eq!(
            BootMonotonicInstant {
                ticks: u64::MAX,
                clock_epoch: 7,
                frequency: 1_000_003,
            }
            .checked_add_ticks(1),
            None
        );
    }

    #[test]
    fn random_service_wrappers_are_typed_and_shape_bound() {
        let endpoint = RawHandle::new(2, 1, HandleType::Endpoint).unwrap();
        let buffer = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        // The payload Buffer is distinct from the immutable control Buffer containing the
        // encoded descriptor produced by RandomEndpointRequest::encode_buffer_descriptor.
        let control = RawHandle::new(5, 1, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(100, 1);
        let describe = shared::random_service::RandomEndpointRequest::describe_state();
        let call =
            TrapCall::random_service_invoke_start(endpoint, describe, RawHandle::INVALID, deadline)
                .unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    shared::random_service::RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
                    InvokeMode::Start,
                    0,
                    0,
                )
                .unwrap(),
                deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );
        let fill = shared::random_service::RandomEndpointRequest::random_fill(
            32,
            shared::random_service::RandomQuality::Cryptographic,
            buffer,
        )
        .unwrap();
        let fill_call =
            TrapCall::random_service_invoke_start(endpoint, fill, control, deadline).unwrap();
        assert_eq!(
            decode_request(fill_call.call() as u64, fill_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    shared::random_service::RANDOM_SERVICE_OPERATION_FILL,
                    InvokeMode::Start,
                    2,
                    1,
                )
                .unwrap(),
                deadline,
                inline_words: [
                    32,
                    shared::random_service::RandomQuality::Cryptographic as u64
                ],
                descriptor: control,
            }))
        );
        assert_eq!(
            TrapCall::random_service_invoke_start(endpoint, fill, RawHandle::INVALID, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        let non_buffer = RawHandle::new(6, 1, HandleType::File).unwrap();
        assert_eq!(
            TrapCall::random_service_invoke_start(endpoint, fill, non_buffer, deadline),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::random_service_invoke_start(endpoint, describe, buffer, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invalid = shared::random_service::RandomEndpointRequest::RandomFill {
            requested_length: 0,
            quality: shared::random_service::RandomQuality::Cryptographic,
            buffer,
        };
        assert_eq!(
            TrapCall::random_service_invoke_start(endpoint, invalid, control, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        let reply = RawHandle::new(4, 1, HandleType::Reply).unwrap();
        let fill_reply = shared::random_service::RandomServiceReply::random_fill(1, 1).unwrap();
        assert_eq!(
            TrapCall::random_service_reply_commit(reply, describe, fill_reply),
            Err(KernelStatus::InvalidDescriptor)
        );
        let committed = TrapCall::random_service_reply_commit(reply, fill, fill_reply).unwrap();
        assert_eq!(
            decode_request(committed.call() as u64, committed.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: reply,
                control: CapInvokeControl::new(REPLY_OPERATION_COMMIT, InvokeMode::Blocking, 2, 0)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [1, 1],
                descriptor: RawHandle::INVALID,
            }))
        );
    }

    #[test]
    fn random_service_rejection_reply_is_operation_bound_and_scalar_free() {
        use shared::random_service::{
            RandomProviderStatus, RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
            RANDOM_SERVICE_OPERATION_FILL,
        };

        let reply = RawHandle::new(7, 2, HandleType::Reply).unwrap();
        for (operation, status) in [
            (
                RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
                RandomProviderStatus::InvalidRequest,
            ),
            (
                RANDOM_SERVICE_OPERATION_FILL,
                RandomProviderStatus::NotAuthorized,
            ),
        ] {
            let result = RandomServiceReply::failure(operation, status).unwrap();
            let call =
                TrapCall::random_service_rejection_reply_commit(reply, operation, result).unwrap();
            assert_eq!(
                decode_request(call.call() as u64, call.words()),
                Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                    target: reply,
                    control: CapInvokeControl::new(
                        REPLY_OPERATION_COMMIT,
                        InvokeMode::Blocking,
                        2,
                        0,
                    )
                    .unwrap(),
                    deadline: AbsoluteDeadline::new(status as u64, 0),
                    inline_words: [0, 0],
                    descriptor: RawHandle::INVALID,
                }))
            );
        }

        let rejected = RandomServiceReply::failure(
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
            RandomProviderStatus::InvalidRequest,
        )
        .unwrap();
        assert_eq!(
            TrapCall::random_service_rejection_reply_commit(reply, OperationId(99), rejected),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::random_service_rejection_reply_commit(
                reply,
                RANDOM_SERVICE_OPERATION_FILL,
                rejected,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        for status in [
            RandomProviderStatus::EntropyUnavailable,
            RandomProviderStatus::ReseedRequired,
            RandomProviderStatus::ResourceExhausted,
        ] {
            let result =
                RandomServiceReply::failure(RANDOM_SERVICE_OPERATION_FILL, status).unwrap();
            assert_eq!(
                TrapCall::random_service_rejection_reply_commit(
                    reply,
                    RANDOM_SERVICE_OPERATION_FILL,
                    result,
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }

        let success_with_inline = RandomServiceReply::random_fill(1, 1).unwrap();
        assert_ne!(success_with_inline.inline_words(), [0, 0]);
        assert_eq!(
            TrapCall::random_service_rejection_reply_commit(
                reply,
                RANDOM_SERVICE_OPERATION_FILL,
                success_with_inline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn raw_store_wrappers_are_typed_and_shape_bound() {
        let endpoint = RawHandle::new(7, 1, HandleType::Endpoint).unwrap();
        let buffer = RawHandle::new(8, 1, HandleType::Buffer).unwrap();
        let control = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let invocation_handle = RawHandle::new(10, 1, HandleType::Invocation).unwrap();
        let deadline = AbsoluteDeadline::new(200, 3);

        let describe = RawStoreEndpointRequest::DescribeCapacity;
        let describe_call = TrapCall::raw_store_service_invoke_start(
            endpoint,
            describe,
            RawHandle::INVALID,
            deadline,
        )
        .unwrap();
        assert_eq!(
            decode_request(describe_call.call() as u64, describe_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
                    InvokeMode::Start,
                    0,
                    0,
                )
                .unwrap(),
                deadline,
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );

        let read = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1, 2, 3, 4],
            object_offset: 4096,
            requested_bytes: 1024,
            buffer_offset: 128,
            buffer,
        };
        let read_call =
            TrapCall::raw_store_service_invoke_start(endpoint, read, control, deadline).unwrap();
        assert_eq!(
            decode_request(read_call.call() as u64, read_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    shared::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
                    InvokeMode::Start,
                    0,
                    1,
                )
                .unwrap(),
                deadline,
                inline_words: [0, 0],
                descriptor: control,
            }))
        );
        let begin = RawStoreEndpointRequest::BeginObjectPut {
            operation_id: 12,
            expected_object_id: [5, 6, 7, 8],
            total_bytes: 2048,
        };
        let begin_call =
            TrapCall::raw_store_service_invoke_start(endpoint, begin, control, deadline).unwrap();
        assert_eq!(
            decode_request(begin_call.call() as u64, begin_call.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: endpoint,
                control: CapInvokeControl::new(
                    shared::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
                    InvokeMode::Start,
                    2,
                    0,
                )
                .unwrap(),
                deadline,
                inline_words: [12, 2048],
                descriptor: control,
            }))
        );
        assert_eq!(
            TrapCall::raw_store_service_invoke_start(endpoint, read, RawHandle::INVALID, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::raw_store_service_invoke_start(endpoint, begin, RawHandle::INVALID, deadline,),
            Err(KernelStatus::InvalidDescriptor)
        );
        let non_buffer = RawHandle::new(11, 1, HandleType::File).unwrap();
        assert_eq!(
            TrapCall::raw_store_service_invoke_start(endpoint, read, non_buffer, deadline),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            TrapCall::raw_store_service_invoke_start(endpoint, describe, control, deadline),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invalid = RawStoreEndpointRequest::CommitObjectPut { operation_id: 0 };
        assert_eq!(
            TrapCall::raw_store_service_invoke_start(
                endpoint,
                invalid,
                RawHandle::INVALID,
                deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let started = RawStoreInvocation::from_call_success(
            read,
            KernelCallSuccess {
                words: [invocation_handle.raw(), 0, 0],
            },
        )
        .unwrap();
        assert_eq!(started.request(), read);
        assert_eq!(started.invocation(), invocation_handle);
        let take = started
            .take_result(0x4000, INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64)
            .unwrap();
        assert_eq!(
            decode_request(take.call() as u64, take.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: invocation_handle,
                control: CapInvokeControl::new(
                    INVOCATION_OPERATION_TAKE_RESULT,
                    InvokeMode::Receive,
                    2,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0x4000, INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64],
                descriptor: RawHandle::INVALID,
            }))
        );
        let close = started.close().unwrap();
        assert_eq!(
            decode_request(close.call() as u64, close.words()),
            Ok(DecodedKernelRequest::CapInvoke(CapInvokeRequest {
                target: invocation_handle,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            }))
        );

        let reply = RawStoreServiceReply::read_object_range(8192, 1024).unwrap();
        let envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: shared::raw_store_service::RawStoreProviderStatus::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: reply.inline_words(),
            attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(started.decode_result(envelope), Ok(reply));
        assert_eq!(
            RawStoreInvocation::from_call_success(
                invalid,
                KernelCallSuccess {
                    words: [invocation_handle.raw(), 0, 0],
                },
            ),
            Err(KernelCallError::NonCanonicalSuccess)
        );
    }
    #[test]
    fn boot_fault_reply_key_trap_roundtrips_and_rejects_bad_source() {
        let source = 0x8000u64;
        let call = TrapCall::boot_install_fault_reply_key(source).unwrap();
        assert_eq!(
            decode_request(call.call() as u64, call.words()),
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::BootInstallFaultReplyKey { source }
            ))
        );
        assert_eq!(
            TrapCall::boot_install_fault_reply_key(0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            TrapCall::boot_install_fault_reply_key(u64::MAX - 15),
            Err(KernelStatus::InvalidDescriptor)
        );
    }
}
