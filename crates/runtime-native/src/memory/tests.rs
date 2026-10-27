extern crate std;
use super::*;
use shared::kernel_abi::*;
use shared::memory_service::{
    MmAnonymousPageRange, MmAnonymousReservationSpec, MmDeviceLayoutSpec,
    MmSourceFactoryRequest, MmSourceFactoryState, MM_ORDINARY_DESCRIPTOR_MAX_BYTES,
};
use std::{collections::VecDeque, vec::Vec};

pub(crate) fn handle(kind: HandleType) -> RawHandle {
    RawHandle::new(kind as u32, 1, kind).unwrap()
}
pub(crate) fn client() -> AnonymousMemory {
    AnonymousMemory::new(
        handle(HandleType::Process),
        handle(HandleType::Clock),
        handle(HandleType::Endpoint),
        1,
        100,
        10,
    )
    .unwrap()
}
pub(crate) fn reservation() -> VirtualLayoutReservationId {
    VirtualLayoutReservationId::new(2, 3).unwrap()
}
fn reserve() -> Request {
    Request::ReserveAnonymous {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        spec: MmAnonymousReservationSpec::new(32, 16).unwrap(),
    }
}
fn commit() -> Request {
    Request::CommitAnonymous {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        reservation: reservation(),
        range: MmAnonymousPageRange::new(16, 16).unwrap(),
    }
}

/// Decodes real TrapCalls, synchronously copies descriptor/result buffers, and tracks handle
/// ownership. Failures can be injected at each irreversible boundary without an allocator.
pub(crate) struct FakeMm {
    pub gva: u64,
    pub starts: Vec<Request>,
    pub start_deadlines: Vec<AbsoluteDeadline>,
    pub snapshot_deadlines: Vec<AbsoluteDeadline>,
    pub clock_ticks: u64,
    pub clock_epoch: u32,
    pub clock_calls: usize,
    pub yields: usize,
    pub yield_failures: usize,
    pub yield_backpressure: usize,
    pub malformed_yield: bool,
    pub snapshot_count: usize,
    pub invocation_closes: usize,
    pub successful_starts: usize,
    pub take_calls: usize,
    pub source_closes: usize,
    pub source_close_failures: usize,
    pub address_space_closes: usize,
    pub delivered_buffer_closes: usize,
    pub delivered_close_failures: usize,
    pub delivered_close_targets: Vec<RawHandle>,
    pub source_reply_inline: Option<[u64; 2]>,
    pub descriptor_closes: usize,
    pub cancellations: usize,
    pub calls: usize,
    pub timeouts: usize,
    pub reap_timeouts: usize,
    pub take_would_block: usize,
    pub descriptor_close_failures: usize,
    pub invocation_close_failures: usize,
    pub start_failures: usize,
    pub start_backpressure: usize,
    pub query_guard: Option<RawHandle>,
    pub query_cancelled: bool,
    pub guard_start_rejections: usize,
    pub snapshot_lengths: Vec<usize>,
    pub wrong_reservation: bool,
    pub malformed_start: bool,
    pub malformed_reply: bool,
    pub malformed_wait: bool,
    pub malformed_take: bool,
    pub malformed_close: bool,
    pub force_prepared_reply: bool,
    pub forced_delivered_attachments: [RawHandle; 3],
    pub forced_delivered_attachment_count: u8,
    pub responses: VecDeque<Result<Status, KernelStatus>>,
    pub waits: Vec<(u64, AbsoluteDeadline)>,
    descriptor: Option<[u8; MM_ORDINARY_DESCRIPTOR_MAX_BYTES]>,
    live: Option<Request>,
    taken: bool,
    cancelled: bool,
}

impl FakeMm {
    pub fn new(gva: u64) -> Self {
        Self {
            gva,
            starts: Vec::new(),
            start_deadlines: Vec::new(),
            snapshot_deadlines: Vec::new(),
            clock_ticks: 1000,
            clock_epoch: 1,
            clock_calls: 0,
            yields: 0,
            yield_failures: 0,
            yield_backpressure: 0,
            malformed_yield: false,
            snapshot_count: 0,
            invocation_closes: 0,
            successful_starts: 0,
            take_calls: 0,
            source_closes: 0,
            source_close_failures: 0,
            address_space_closes: 0,
            delivered_buffer_closes: 0,
            delivered_close_failures: 0,
            delivered_close_targets: Vec::new(),
            source_reply_inline: None,
            descriptor_closes: 0,
            cancellations: 0,
            calls: 0,
            timeouts: 0,
            reap_timeouts: 0,
            take_would_block: 0,
            descriptor_close_failures: 0,
            invocation_close_failures: 0,
            start_failures: 0,
            start_backpressure: 0,
            query_guard: None,
            query_cancelled: false,
            guard_start_rejections: 0,
            snapshot_lengths: Vec::new(),
            wrong_reservation: false,
            malformed_start: false,
            malformed_reply: false,
            malformed_wait: false,
            malformed_take: false,
            malformed_close: false,
            force_prepared_reply: false,
            forced_delivered_attachments: [RawHandle::INVALID; 3],
            forced_delivered_attachment_count: 0,
            responses: VecDeque::new(),
            waits: Vec::new(),
            descriptor: None,
            live: None,
            taken: false,
            cancelled: false,
        }
    }
    pub fn force_delivered_attachments(&mut self, handles: &[RawHandle]) {
        assert!(handles.len() <= self.forced_delivered_attachments.len());
        self.forced_delivered_attachments = [RawHandle::INVALID; 3];
        self.forced_delivered_attachments[..handles.len()].copy_from_slice(handles);
        self.forced_delivered_attachment_count = handles.len() as u8;
    }
    pub fn execute(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        self.calls += 1;
        let ok = |words| Ok(KernelCallSuccess { words });
        let fail = |status| Err(KernelCallError::Kernel(status));
        match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                assert!(
                    self.live.is_none(),
                    "close the original Invocation before Yield"
                );
                assert!(self.descriptor.is_none());
                self.yields += 1;
                if self.yield_backpressure != 0 {
                    self.yield_backpressure -= 1;
                    return fail(KernelStatus::WouldBlock);
                }
                if self.yield_failures != 0 {
                    self.yield_failures -= 1;
                    return fail(KernelStatus::AuditUnavailable);
                }
                ok([u64::from(self.malformed_yield), 0, 0])
            }
            DecodedKernelRequest::WaitControl(wait) => {
                let WaitArguments::One {
                    target, expected, ..
                } = wait.arguments
                else {
                    panic!("one wait")
                };
                assert_eq!(target, handle(HandleType::Invocation));
                assert!(self.live.is_some());
                self.waits.push((expected, wait.deadline));
                if !self.cancelled && self.timeouts != 0 {
                    self.timeouts -= 1;
                    return fail(KernelStatus::DeadlineExceeded);
                }
                if self.cancelled && self.reap_timeouts != 0 {
                    self.reap_timeouts -= 1;
                    return fail(KernelStatus::ClockEpochMismatch);
                }
                // A sequence change with cleared readiness is legal and must be rechecked.
                ok([u64::from(self.malformed_wait), 17, 0])
            }
            DecodedKernelRequest::CapInvoke(call) => {
                let operation = call.control.operation();
                match call.target.decode().unwrap().kind {
                    HandleType::Clock => {
                        assert_eq!(operation, CLOCK_OPERATION_NOW);
                        self.clock_calls += 1;
                        ok([self.clock_ticks, u64::from(self.clock_epoch), 1])
                    }
                    HandleType::Process => {
                        assert_eq!(operation, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                        assert!(self.descriptor.is_none());
                        self.snapshot_deadlines.push(call.deadline);
                        let length = call.inline_words[1] as usize;
                        assert!(matches!(length, 32 | 48 | 72 | 88 | 96 | 136));
                        let bytes = unsafe {
                            core::slice::from_raw_parts(call.inline_words[0] as *const u8, length)
                        };
                        let mut storage = [0; MM_ORDINARY_DESCRIPTOR_MAX_BYTES];
                        storage[..length].copy_from_slice(bytes);
                        let header = InvocationDescriptorHeader::from_le_bytes(
                            storage[..32].try_into().unwrap(),
                        );
                        assert!(header.has_valid_fixed_fields());
                        assert_eq!(header.total_bytes as usize, length);
                        assert_eq!(header.own_guard(), self.query_guard);
                        self.descriptor = Some(storage);
                        self.snapshot_count += 1;
                        self.snapshot_lengths.push(length);
                        ok([handle(HandleType::Buffer).raw(), length as u64, 0])
                    }
                    HandleType::Endpoint => {
                        assert!(
                            self.live.is_none(),
                            "must reap and close old Invocation before retry"
                        );
                        let id = MmSystemMemoryRequestId::new(call.inline_words[0]).unwrap();
                        let reservation =
                            VirtualLayoutReservationId::from_raw(call.inline_words[1]);
                        let request = match operation.0 {
                            1 => Request::Reserve {
                                request: id,
                                spec: MmDeviceLayoutSpec::from_word(call.inline_words[1]).unwrap(),
                            },
                            4 => Request::AcquireBulkBufferWindow {
                                request: id,
                                profile_key: BulkBufferProfileKey::new(call.inline_words[1])
                                    .unwrap(),
                            },
                            5 => Request::ReserveAnonymous {
                                request: id,
                                spec: MmAnonymousReservationSpec::from_word(call.inline_words[1])
                                    .unwrap(),
                            },
                            6 | 7 => {
                                assert_eq!(call.descriptor, handle(HandleType::Buffer));
                                let bytes = self.descriptor.unwrap();
                                let range = MmAnonymousPageRange::new(
                                    u64::from_le_bytes(bytes[32..40].try_into().unwrap()),
                                    u64::from_le_bytes(bytes[40..48].try_into().unwrap()),
                                )
                                .unwrap();
                                if operation.0 == 6 {
                                    Request::CommitAnonymous {
                                        request: id,
                                        reservation: reservation.unwrap(),
                                        range,
                                    }
                                } else {
                                    Request::DecommitAnonymous {
                                        request: id,
                                        reservation: reservation.unwrap(),
                                        range,
                                    }
                                }
                            }
                            8 => Request::ReleaseAnonymous {
                                request: id,
                                reservation: reservation.unwrap(),
                            },
                            9..=13 => {
                                let bytes = self.descriptor.unwrap();
                                let header = InvocationDescriptorHeader::from_le_bytes(
                                    bytes[..32].try_into().unwrap(),
                                );
                                assert_eq!(header.own_guard(), self.query_guard);
                                let buffer = if operation.0 == 9 || operation.0 == 10 {
                                    let start = header.attachments_offset as usize;
                                    let attachment = HandleAttachment::from_le_bytes(
                                        bytes[start..start + 40].try_into().unwrap(),
                                    );
                                    assert_eq!(attachment.rights, BUFFER_RIGHT_READ);
                                    assert_eq!(
                                        attachment.transfer_mode,
                                        TransferMode::Borrow as u8
                                    );
                                    assert_eq!(attachment.deadline_ticks, call.deadline.ticks);
                                    assert_eq!(
                                        attachment.deadline_epoch,
                                        call.deadline.clock_epoch
                                    );
                                    assert_eq!(
                                        attachment.operation_budget_ceiling,
                                        u64::from(operation.0 == 10)
                                    );
                                    assert_eq!(
                                        (attachment.delegation_depth, attachment.reserved),
                                        (0, 0)
                                    );
                                    attachment.handle
                                } else {
                                    RawHandle::INVALID
                                };
                                Request::SourceFactory(match operation.0 {
                                    9 => MmSourceFactoryRequest::Begin {
                                        request: id,
                                        byte_length: call.inline_words[1],
                                        binding: buffer,
                                    },
                                    10 => MmSourceFactoryRequest::Write {
                                        request: id,
                                        operation: call.inline_words[1],
                                        page_index: u64::from_le_bytes(
                                            bytes[32..40].try_into().unwrap(),
                                        ),
                                        buffer_offset: u64::from_le_bytes(
                                            bytes[40..48].try_into().unwrap(),
                                        ),
                                        buffer,
                                    },
                                    11 => MmSourceFactoryRequest::Seal {
                                        request: id,
                                        operation: call.inline_words[1],
                                    },
                                    12 => MmSourceFactoryRequest::Query {
                                        request: id,
                                        operation: call.inline_words[1],
                                    },
                                    13 => MmSourceFactoryRequest::Cancel {
                                        request: id,
                                        operation: call.inline_words[1],
                                    },
                                    _ => unreachable!(),
                                })
                            }
                            14..=16 => {
                                use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest};
                                let bytes = self.descriptor.unwrap();
                                let header = InvocationDescriptorHeader::from_le_bytes(
                                    bytes[..32].try_into().unwrap(),
                                );
                                let word = |i: usize| {
                                    u64::from_le_bytes(
                                        bytes[32 + i * 8..40 + i * 8].try_into().unwrap(),
                                    )
                                };
                                Request::Ordinary(match operation.0 {
                                    14 => {
                                        let phase = MmOrdinaryPhase::from_raw(word(0)).unwrap();
                                        let attachment = |i: usize| {
                                            let start = header.attachments_offset as usize
                                                + i * HandleAttachment::BYTE_LEN;
                                            HandleAttachment::from_le_bytes(
                                                bytes[start..start + HandleAttachment::BYTE_LEN]
                                                    .try_into()
                                                    .unwrap(),
                                            )
                                            .handle
                                        };
                                        MmOrdinaryRequest::Begin {
                                            request: id,
                                            launch: call.inline_words[1],
                                            phase,
                                            offset: word(1),
                                            length: word(2),
                                            control: attachment(0),
                                            input: phase.is_chunk().then(|| attachment(1)),
                                            source: (phase == MmOrdinaryPhase::SourceMove)
                                                .then(|| attachment(1)),
                                        }
                                    }
                                    15 => MmOrdinaryRequest::Query {
                                        request: id,
                                        launch: call.inline_words[1],
                                    },
                                    16 => MmOrdinaryRequest::Cancel {
                                        request: id,
                                        launch: call.inline_words[1],
                                    },
                                    _ => unreachable!(),
                                })
                            }
                            _ => panic!("unexpected MM operation"),
                        };
                        assert_eq!(call.control.attachment_count(), request.attachment_count());
                        if let Request::SourceFactory(source) = request {
                            let (bytes, length) = source
                                .encode_descriptor(call.deadline, self.query_guard)
                                .unwrap();
                            assert_eq!(&self.descriptor.unwrap()[..length], &bytes[..length]);
                            assert_eq!(self.snapshot_lengths.last(), Some(&length));
                        } else if let Request::Ordinary(ordinary) = request {
                            let (bytes, length) = ordinary
                                .encode_descriptor(call.deadline, self.query_guard)
                                .unwrap();
                            assert_eq!(self.descriptor, Some(bytes));
                            assert_eq!(self.snapshot_lengths.last(), Some(&length));
                        } else if let Some(guard) = self.query_guard {
                            let (bytes, _) =
                                request.encode_guarded_buffer_descriptor(guard).unwrap();
                            assert_eq!(call.descriptor, handle(HandleType::Buffer));
                            assert_eq!(self.descriptor.unwrap()[..bytes.len()], bytes);
                        } else if let Some(bytes) = request.encode_buffer_descriptor() {
                            assert_eq!(self.descriptor.unwrap()[..bytes.len()], bytes);
                        } else {
                            assert_eq!(call.descriptor, RawHandle::INVALID)
                        }
                        self.starts.push(request);
                        self.start_deadlines.push(call.deadline);
                        if self.query_guard.is_some() && self.query_cancelled {
                            self.guard_start_rejections += 1;
                            return fail(KernelStatus::AlreadyCompleted);
                        }
                        if self.start_failures != 0 {
                            self.start_failures -= 1;
                            return fail(KernelStatus::DeadlineExceeded);
                        }
                        if self.start_backpressure != 0 {
                            self.start_backpressure -= 1;
                            return fail(KernelStatus::WouldBlock);
                        }
                        self.successful_starts += 1;
                        self.live = Some(request);
                        self.taken = false;
                        self.cancelled = false;
                        ok([
                            handle(HandleType::Invocation).raw(),
                            u64::from(self.malformed_start),
                            0,
                        ])
                    }
                    HandleType::Source => {
                        assert_eq!(operation, META_OPERATION_CLOSE);
                        assert_eq!(call.target, handle(HandleType::Source));
                        assert_eq!(call.deadline, AbsoluteDeadline::new(0, 0));
                        assert!(self.taken);
                        self.delivered_close_targets.push(call.target);
                        if self.delivered_close_failures != 0 {
                            self.delivered_close_failures -= 1;
                            return fail(KernelStatus::WouldBlock);
                        }
                        if self.source_close_failures != 0 {
                            self.source_close_failures -= 1;
                            return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                        }
                        self.source_closes += 1;
                        ok([0; 3])
                    }
                    HandleType::AddressSpace => {
                        assert_eq!(operation, META_OPERATION_CLOSE);
                        assert!(self.taken);
                        self.delivered_close_targets.push(call.target);
                        if self.delivered_close_failures != 0 {
                            self.delivered_close_failures -= 1;
                            return fail(KernelStatus::WouldBlock);
                        }
                        self.address_space_closes += 1;
                        ok([0; 3])
                    }
                    HandleType::Buffer => {
                        assert_eq!(operation, META_OPERATION_CLOSE);
                        if self.descriptor.is_some() && call.target == handle(HandleType::Buffer) {
                            if self.descriptor_close_failures != 0 {
                                self.descriptor_close_failures -= 1;
                                return fail(KernelStatus::AuditUnavailable);
                            }
                            self.descriptor = None;
                            self.descriptor_closes += 1;
                        } else {
                            assert!(self.taken);
                            self.delivered_close_targets.push(call.target);
                            if self.delivered_close_failures != 0 {
                                self.delivered_close_failures -= 1;
                                return fail(KernelStatus::WouldBlock);
                            }
                            self.delivered_buffer_closes += 1;
                        }
                        ok([0; 3])
                    }
                    HandleType::Invocation if operation == INVOCATION_OPERATION_CANCEL => {
                        assert!(self.live.is_some());
                        self.cancellations += 1;
                        self.cancelled = true;
                        ok([0; 3])
                    }
                    HandleType::Invocation if operation == META_OPERATION_CLOSE => {
                        if self.live.is_none() {
                            assert!(self.malformed_close);
                            return fail(KernelStatus::StaleHandle);
                        }
                        assert!(
                            self.taken || self.malformed_wait,
                            "only fatal ABI failure abandons an untaken observation"
                        );
                        if self.invocation_close_failures != 0 {
                            self.invocation_close_failures -= 1;
                            return fail(KernelStatus::AuditUnavailable);
                        }
                        self.live = None;
                        self.invocation_closes += 1;
                        ok([u64::from(self.malformed_close), 0, 0])
                    }
                    HandleType::Invocation => {
                        assert_eq!(operation, INVOCATION_OPERATION_TAKE_RESULT);
                        self.take_calls += 1;
                        let request = self.live.unwrap();
                        assert!(!self.taken, "TakeResult is one-shot");
                        if self.take_would_block != 0 {
                            self.take_would_block -= 1;
                            return fail(KernelStatus::WouldBlock);
                        }
                        self.taken = true;
                        let mut envelope = InvocationResultEnvelope {
                            transport_status: KernelStatus::Success,
                            provider_status: Status::Success as u32,
                            delivery_status: KernelStatus::Success,
                            result_attachment_count: 0,
                            delivered_attachment_count: 0,
                            inline_words: [0; 2],
                            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                        };
                        match self.responses.pop_front().unwrap_or(Ok(Status::Success)) {
                            Ok(Status::Success) => {
                                let got = if self.wrong_reservation {
                                    VirtualLayoutReservationId::new(3, 3).unwrap().raw()
                                } else {
                                    reservation().raw()
                                };
                                if matches!(request, Request::AcquireBulkBufferWindow { .. }) {
                                    envelope.inline_words = [self.gva, 65536];
                                    envelope.result_attachment_count = 1;
                                    envelope.delivered_attachment_count = 1;
                                    envelope.attachments[0] =
                                        RawHandle::new(27, 1, HandleType::Buffer).unwrap();
                                } else if let Request::SourceFactory(source) = request {
                                    let operation =
                                        if matches!(source, MmSourceFactoryRequest::Begin { .. }) {
                                            17
                                        } else {
                                            source.inline_words()[1]
                                        };
                                    let operation = operation + u64::from(self.wrong_reservation);
                                    let state =
                                        if matches!(source, MmSourceFactoryRequest::Seal { .. }) {
                                            MmSourceFactoryState::Sealed
                                        } else if matches!(
                                            source,
                                            MmSourceFactoryRequest::Cancel { .. }
                                        ) {
                                            MmSourceFactoryState::Closed
                                        } else {
                                            MmSourceFactoryState::Building
                                        };
                                    envelope.inline_words = self
                                        .source_reply_inline
                                        .unwrap_or([operation, state as u64]);
                                    if matches!(source, MmSourceFactoryRequest::Seal { .. }) {
                                        envelope.result_attachment_count = 1;
                                        envelope.delivered_attachment_count = 1;
                                        envelope.attachments[0] = handle(HandleType::Source);
                                    }
                                } else if matches!(request, Request::Ordinary(_)) {
                                    envelope.inline_words = [
                                        17,
                                        if self.force_prepared_reply {
                                            shared::memory_service::MmOrdinaryState::Prepared as u64
                                        } else {
                                            shared::memory_service::MmOrdinaryState::Building as u64
                                        },
                                    ];
                                } else if matches!(request, Request::Reserve { .. }) {
                                    envelope.inline_words = [reservation().raw(), self.gva];
                                } else {
                                    envelope.inline_words = [
                                        got,
                                        if matches!(request, Request::ReserveAnonymous { .. }) {
                                            self.gva
                                        } else {
                                            0
                                        },
                                    ];
                                }
                            }
                            Ok(status) => envelope.provider_status = status as u32,
                            Err(status) => envelope.transport_status = status,
                        }
                        if self.forced_delivered_attachment_count != 0 {
                            envelope.result_attachment_count =
                                self.forced_delivered_attachment_count;
                            envelope.delivered_attachment_count =
                                self.forced_delivered_attachment_count;
                            envelope.attachments =
                                [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                            let count = self.forced_delivered_attachment_count as usize;
                            envelope.attachments[..count]
                                .copy_from_slice(&self.forced_delivered_attachments[..count]);
                        }
                        let output = unsafe {
                            core::slice::from_raw_parts_mut(
                                call.inline_words[0] as *mut u8,
                                call.inline_words[1] as usize,
                            )
                        };
                        let bytes = envelope.encode(output).unwrap();
                        if self.malformed_reply {
                            output[0] ^= 0xff
                        }
                        ok([bytes as u64, u64::from(self.malformed_take), 0])
                    }
                    _ => panic!("unexpected syscall"),
                }
            }
            _ => panic!("unexpected syscall"),
        }
    }
}

fn drive(client: &mut AnonymousMemory, mm: &mut FakeMm) -> Progress {
    for _ in 0..100 {
        let before = mm.calls;
        let progress = client.poll_with(&mut |call| mm.execute(call));
        assert!(mm.calls <= before + 1);
        if let Ok(done @ Progress::Completed { .. }) = progress {
            return done;
        }
        assert!(!matches!(progress, Err(Error::Poisoned)), "{progress:?}");
    }
    panic!("no bounded completion")
}

#[test]
fn query_guard_is_bound_across_all_four_anonymous_operations_until_idle() {
    let guard = handle(HandleType::Reply);
    for request in [
        reserve(),
        commit(),
        Request::DecommitAnonymous {
            request: commit().request_id(),
            reservation: reservation(),
            range: MmAnonymousPageRange::new(16, 16).unwrap(),
        },
        Request::ReleaseAnonymous {
            request: commit().request_id(),
            reservation: reservation(),
        },
    ] {
        let mut c = client();
        c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        assert_eq!(
            c.set_query_binding(Some((AbsoluteDeadline::new(2100, 1), guard))),
            Err(Error::Busy)
        );
        c.begin(request).unwrap();
        assert_eq!(c.set_query_binding(None), Err(Error::Busy));
        let mut mm = FakeMm::new(0x10000);
        mm.query_guard = Some(guard);
        assert!(matches!(drive(&mut c, &mut mm), Progress::Completed { .. }));
        assert_eq!(mm.starts, [request]);
        assert_eq!(
            mm.snapshot_lengths,
            [32 + request.descriptor_word_count() * 8]
        );
        assert_eq!((mm.descriptor_closes, mm.invocation_closes), (1, 1));
        assert_eq!(c.outer_deadline, Some(AbsoluteDeadline::new(2000, 1)));
        assert_eq!(c.outer_guard, Some(guard));
        c.set_query_binding(None).unwrap();
        assert_eq!((c.outer_deadline, c.outer_guard), (None, None));
    }
    let mut c = client();
    assert_eq!(
        c.set_query_binding(Some((
            AbsoluteDeadline::new(2000, 1),
            handle(HandleType::Endpoint)
        ))),
        Err(Error::InvalidConfiguration)
    );
    assert_eq!((c.outer_deadline, c.outer_guard), (None, None));
}

#[test]
fn query_guard_start_rejection_keeps_original_pending_and_owned_descriptor() {
    let guard = handle(HandleType::Reply);
    let mut c = client();
    c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    c.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.query_cancelled = true;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::AlreadyCompleted
        )))
    );
    assert_eq!(mm.guard_start_rejections, 1);
    assert!(mm.live.is_none());
    assert_eq!(mm.invocation_closes, 0);
    assert_eq!(c.pending_request(), Some(commit()));
    assert_ne!(c.pending.as_ref().unwrap().descriptor, RawHandle::INVALID);
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert_eq!(c.set_query_binding(None), Err(Error::Busy));
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(mm.descriptor_closes, 1);
    assert_eq!(c.pending_request(), Some(commit()));
}

#[test]
fn cancelled_query_reaps_committed_invocation_but_rejects_closed_unknown_retry() {
    let guard = handle(HandleType::Reply);
    for unknown in [false, true] {
        let mut c = client();
        c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        c.begin(commit()).unwrap();
        let mut mm = FakeMm::new(0x10000);
        mm.query_guard = Some(guard);
        if unknown {
            mm.responses.push_back(Err(KernelStatus::Cancelled));
        }
        for _ in 0..3 {
            assert_eq!(
                c.poll_with(&mut |call| mm.execute(call)),
                Ok(Progress::Pending)
            );
        }
        mm.query_cancelled = true;
        if !unknown {
            assert!(matches!(
                drive(&mut c, &mut mm),
                Progress::Completed {
                    reply: Reply::Committed { .. },
                    ..
                }
            ));
            assert_eq!(mm.starts, [commit()]);
            assert_eq!(mm.guard_start_rejections, 0);
            c.set_query_binding(None).unwrap();
        } else {
            for _ in 0..20 {
                let result = c.poll_with(&mut |call| mm.execute(call));
                if mm.guard_start_rejections == 1 {
                    assert_eq!(
                        result,
                        Err(Error::Kernel(KernelCallError::Kernel(
                            KernelStatus::AlreadyCompleted
                        )))
                    );
                    break;
                }
            }
            assert_eq!(mm.invocation_closes, 1);
            assert_eq!(mm.guard_start_rejections, 1);
            assert_eq!(mm.starts, [commit(), commit()]);
            assert_eq!(c.pending.as_ref().unwrap().invocation, RawHandle::INVALID);
            assert_eq!(c.pending_request(), Some(commit()));
            assert_eq!(c.next_request_id(), Err(Error::Busy));
            assert_eq!(c.set_query_binding(None), Err(Error::Busy));
        }
    }
}

#[test]
fn timeout_reaps_exact_invocation_then_replays_same_id_and_descriptor() {
    let mut c = client();
    let request = commit();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.timeouts = 1;
    mm.reap_timeouts = 1;
    mm.take_would_block = 1;
    mm.responses.push_back(Err(KernelStatus::Cancelled));
    assert!(matches!(
        drive(&mut c, &mut mm),
        Progress::Completed {
            reply: Reply::Committed { .. },
            ..
        }
    ));
    assert_eq!(mm.starts, [request, request]);
    assert_eq!(mm.cancellations, 1);
    assert_eq!(mm.invocation_closes, 2);
    assert_eq!(mm.descriptor_closes, 2);
    assert_eq!(mm.waits[0].1.ticks, 1100);
    assert_eq!(mm.waits[1].1.ticks, 1010);
    assert!(mm.waits.iter().any(|(sequence, _)| *sequence == 17));
    assert_eq!(c.next_request_id().unwrap().raw(), 3);
}

#[test]
fn descriptor_and_invocation_close_failures_never_lose_owned_handles_or_reply() {
    let mut c = client();
    c.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.descriptor_close_failures = 3;
    mm.invocation_close_failures = 3;
    let _ = drive(&mut c, &mut mm);
    assert_eq!(mm.starts.len(), 1);
    assert_eq!(mm.snapshot_count, 1);
    assert_eq!(mm.descriptor_closes, 1);
    assert_eq!(mm.invocation_closes, 1);
}

#[test]
fn failed_start_closes_snapshot_before_creating_another_attempt() {
    let mut c = client();
    c.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.start_failures = 2;
    let _ = drive(&mut c, &mut mm);
    assert_eq!(mm.starts, [commit(); 3]);
    assert_eq!(mm.snapshot_count, 3);
    assert_eq!(mm.descriptor_closes, 3);
    assert_eq!(mm.invocation_closes, 1);
}

#[test]
fn device_reserve_start_wouldblock_replays_same_request_and_outer_deadline_without_snapshot() {
    let request = Request::Reserve {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        spec: MmDeviceLayoutSpec::new(1, 12, true).unwrap(),
    };
    let mut c = AnonymousMemory::new(
        handle(HandleType::Process),
        handle(HandleType::Clock),
        handle(HandleType::Endpoint),
        1,
        1_000,
        10,
    )
    .unwrap();
    let end = AbsoluteDeadline::new(900, 1);
    c.set_outer_deadline(Some(end)).unwrap();
    c.begin(request).unwrap();

    let mut mm = FakeMm::new(0x10000);
    mm.clock_ticks = 800;
    mm.start_backpressure = 1;
    let Progress::Completed { request: actual, reply } = drive(&mut c, &mut mm) else {
        panic!("Reserve must complete after Start refusal and peer progress")
    };

    assert_eq!(actual, request);
    assert!(matches!(reply, Reply::Reserved { gva: 0x10000, .. }));
    assert_eq!(mm.starts, [request, request]);
    assert_eq!(mm.start_deadlines, [end, end]);
    assert_eq!(mm.successful_starts, 1);
    assert_eq!(mm.yields, 1);
    assert_eq!(mm.snapshot_count, 0);
    assert_eq!(mm.descriptor_closes, 0);
    assert_eq!(mm.take_calls, 1);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(c.outer_deadline(), Some(end));
}

#[test]
fn start_backpressure_closes_snapshot_and_yields_without_advancing_request_or_move() {
    use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest};
    let chunk = Request::Ordinary(MmOrdinaryRequest::Begin {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
        phase: MmOrdinaryPhase::RecordChunk,
        offset: 0,
        length: 256,
        control: handle(HandleType::Buffer),
        input: Some(RawHandle::new(27, 1, HandleType::Buffer).unwrap()),
        source: None,
    });
    let moved = Request::Ordinary(MmOrdinaryRequest::Begin {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
        phase: MmOrdinaryPhase::SourceMove,
        offset: 0,
        length: 0,
        control: handle(HandleType::Buffer),
        input: None,
        source: Some(handle(HandleType::Source)),
    });
    let bulk = Request::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        profile_key: shared::system_boot::PACKAGE_SOURCE_PROFILE_KEY,
    };
    for (request, guarded) in [(chunk, true), (moved, true), (bulk, false)] {
        let mut c = client();
        let guard = handle(HandleType::Reply);
        let end = AbsoluteDeadline::new(1100, 1);
        if guarded { c.set_query_binding(Some((end, guard))).unwrap(); }
        else { c.set_outer_deadline(Some(end)).unwrap(); }
        c.begin(request).unwrap();
        let mut mm = FakeMm::new(0x10000);
        mm.query_guard = guarded.then_some(guard);
        mm.start_backpressure = 2;
        mm.yield_backpressure = 1;
        let snapshots = usize::from(guarded || request.descriptor_word_count() != 0
            || request.attachment_count() != 0);
        poll_exactly(&mut c, &mut mm, 2 + snapshots); // Clock, optional Snapshot, refused Start.
        assert_eq!(mm.starts, [request]);
        assert!(mm.live.is_none());
        assert_eq!(mm.invocation_closes, 0);
        assert!(!c.pending.as_ref().unwrap().start_may_have_effect);
        assert_eq!(c.pending_request(), Some(request));
        assert_eq!(c.next_request_id(), Err(Error::Busy));

        if snapshots != 0 {
            mm.descriptor_close_failures = 1;
            assert_eq!(
                c.poll_with(&mut |call| mm.execute(call)),
                Err(Error::DescriptorClose(KernelCallError::Kernel(
                    KernelStatus::AuditUnavailable
                )))
            );
            assert_eq!((mm.starts.len(), mm.yields), (1, 0));
            assert!(mm.descriptor.is_some());
        }
        let Progress::Completed { request: actual, .. } = drive(&mut c, &mut mm) else {
            panic!("same request must complete after peer progress")
        };
        assert_eq!(actual, request);
        assert_eq!(mm.starts, [request; 3]);
        assert_eq!((mm.snapshot_count, mm.descriptor_closes, mm.yields), (3 * snapshots, 3 * snapshots, 3));
        assert_eq!(mm.invocation_closes, 1);
        assert_eq!(mm.source_closes, 0);
        assert_eq!(c.outer_deadline(), Some(end));
        assert_eq!(c.next_request_id().unwrap().raw(), 3);
    }
}

#[test]
fn start_backpressure_does_not_extend_outer_end_or_resnapshot_after_expiry() {
    use shared::memory_service::MmOrdinaryRequest;
    let request = Request::Ordinary(MmOrdinaryRequest::Query {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
    });
    let mut c = client();
    let end = AbsoluteDeadline::new(1100, 1);
    let guard = handle(HandleType::Reply);
    c.set_query_binding(Some((end, guard))).unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.start_backpressure = 1;
    mm.yield_backpressure = 2;
    poll_exactly(&mut c, &mut mm, 7); // Clock, Snapshot, refusal, Close, two Yield refusals, Yield.
    mm.clock_ticks = end.ticks;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)))
    );
    assert_eq!(mm.starts, [request]);
    assert_eq!((mm.snapshot_count, mm.descriptor_closes, mm.yields), (1, 1, 3));
    assert_eq!(mm.invocation_closes, 0);
    assert_eq!(c.pending_request(), Some(request));
    assert_eq!(c.outer_deadline(), Some(end));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
}

#[test]
fn provider_pending_unavailable_and_transport_error_do_not_advance_request() {
    let mut c = client();
    c.begin(reserve()).unwrap();
    assert_eq!(c.begin(commit()), Err(Error::Busy));
    let mut mm = FakeMm::new(0x10000);
    mm.responses.extend([
        Ok(Status::Pending),
        Ok(Status::Unavailable),
        Err(KernelStatus::AuditUnavailable),
    ]);
    let _ = drive(&mut c, &mut mm);
    assert_eq!(mm.starts, [reserve(); 4]);
    assert_eq!(mm.invocation_closes, 4);
    assert_eq!(mm.yields, 1, "only explicit provider Pending yields");
}

#[test]
fn malformed_start_freezes_unknown_handle_identity_without_retry() {
    let mut c = client();
    c.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.malformed_start = true;
    for _ in 0..5 {
        let _ = c.poll_with(&mut |call| mm.execute(call));
    }
    assert_eq!(c.poll_with(&mut |_| panic!("frozen")), Err(Error::Poisoned));
    assert_eq!(c.pending_request(), Some(commit()));
    assert_eq!(mm.starts.len(), 1);
    assert!(c.pending.as_ref().unwrap().start_may_have_effect);
    let calls_before_retire = mm.calls;
    assert_eq!(
        c.retire_never_started_with(commit(), &mut |call| mm.execute(call)),
        Ok(false),
        "malformed success is ambiguous even after the client poisons its handle state"
    );
    assert_eq!(mm.calls, calls_before_retire);
    assert_eq!(c.next_request_id(), Err(Error::Busy));
}

#[test]
fn wrong_reservation_malformed_reply_and_stale_request_close_then_freeze() {
    for variant in 0..4 {
        let mut c = client();
        c.begin(commit()).unwrap();
        let mut mm = FakeMm::new(0x10000);
        match variant {
            0 => mm.wrong_reservation = true,
            1 => mm.malformed_reply = true,
            2 => mm.responses.push_back(Ok(Status::StaleRequest)),
            _ => mm.responses.push_back(Ok(Status::WrongPhase)),
        }
        for _ in 0..10 {
            let _ = c.poll_with(&mut |call| mm.execute(call));
        }
        assert_eq!(c.poll_with(&mut |_| panic!("frozen")), Err(Error::Poisoned));
        assert_eq!(mm.invocation_closes, 1);
        assert_eq!(mm.starts.len(), 1);
        assert_eq!(c.pending_request(), Some(commit()));
    }
}

#[test]
fn rejected_delivered_attachments_close_in_wire_order_and_unknown_close_replays_exact_handle() {
    let source = handle(HandleType::Source);
    let address_space = RawHandle::new(28, 1, HandleType::AddressSpace).unwrap();
    let buffer = RawHandle::new(27, 1, HandleType::Buffer).unwrap();
    let mut c = client();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    // A Reserve reply cannot carry these kinds. Keep them in a deliberately mixed order so
    // cleanup must dispatch by each exact handle's type rather than expected reply shape.
    mm.force_delivered_attachments(&[buffer, address_space, source]);
    mm.delivered_close_failures = 1;

    let mut saw_unknown_close = false;
    for _ in 0..40 {
        match c.poll_with(&mut |call| mm.execute(call)) {
            Err(Error::Kernel(KernelCallError::Kernel(KernelStatus::WouldBlock))) => {
                saw_unknown_close = true;
                break;
            }
            Err(Error::Protocol(ProtocolError::NonCanonicalReply)) | Ok(Progress::Pending) => {}
            other => panic!("unexpected cleanup progress: {other:?}"),
        }
    }
    assert!(saw_unknown_close);
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::RejectDelivered);
    assert_eq!(c.pending.as_ref().unwrap().cleanup_handles[0], buffer);
    assert_eq!(c.pending.as_ref().unwrap().cleanup_index, 0);
    assert_eq!(mm.delivered_close_targets.as_slice(), &[buffer]);

    for _ in 0..20 {
        if c.pending.as_ref().unwrap().phase == Phase::Poisoned {
            break;
        }
        let _ = c.poll_with(&mut |call| mm.execute(call));
    }
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Poisoned);
    assert_eq!(
        mm.delivered_close_targets.as_slice(),
        &[buffer, buffer, address_space, source],
        "WouldBlock replays the same close before advancing to later attachments"
    );
    assert_eq!(mm.delivered_buffer_closes, 1);
    assert_eq!(mm.address_space_closes, 1);
    assert_eq!(mm.source_closes, 1);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(c.pending_request(), Some(reserve()));
}

#[test]
fn malformed_envelope_salvages_and_closes_both_prepared_handle_types() {
    let address_space = RawHandle::new(28, 1, HandleType::AddressSpace).unwrap();
    let metadata = RawHandle::new(27, 1, HandleType::Buffer).unwrap();
    let mut c = client();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.force_delivered_attachments(&[address_space, metadata]);
    mm.malformed_reply = true;

    let mut saw_decode_error = false;
    for _ in 0..40 {
        match c.poll_with(&mut |call| mm.execute(call)) {
            Err(Error::Protocol(ProtocolError::NonCanonicalReply)) => {
                saw_decode_error = true;
                break;
            }
            Ok(Progress::Pending) => {}
            other => panic!("unexpected malformed-reply progress: {other:?}"),
        }
    }
    assert!(saw_decode_error);
    for _ in 0..20 {
        if c.pending.as_ref().unwrap().phase == Phase::Poisoned {
            break;
        }
        let _ = c.poll_with(&mut |call| mm.execute(call));
    }
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Poisoned);
    assert_eq!(
        mm.delivered_close_targets.as_slice(),
        &[address_space, metadata],
        "malformed envelope cleanup recovers the actual trailing handle words"
    );
    assert_eq!(mm.address_space_closes, 1);
    assert_eq!(mm.delivered_buffer_closes, 1);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(c.pending_request(), Some(reserve()));
}

#[test]
fn prepared_pair_returned_for_nonfinalize_ordinary_request_is_closed_as_as_then_buffer() {
    use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest};

    let request = Request::Ordinary(MmOrdinaryRequest::Begin {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
        phase: MmOrdinaryPhase::RecordChunk,
        offset: 0,
        length: 1,
        control: handle(HandleType::Buffer),
        input: Some(RawHandle::new(26, 1, HandleType::Buffer).unwrap()),
        source: None,
    });
    let address_space = RawHandle::new(28, 1, HandleType::AddressSpace).unwrap();
    let metadata = RawHandle::new(27, 1, HandleType::Buffer).unwrap();
    let mut c = client();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.force_prepared_reply = true;
    mm.force_delivered_attachments(&[address_space, metadata]);

    let mut rejected = false;
    for _ in 0..40 {
        match c.poll_with(&mut |call| mm.execute(call)) {
            Err(Error::Protocol(ProtocolError::NonCanonicalReply)) => {
                rejected = true;
                break;
            }
            Ok(Progress::Pending) => {}
            other => panic!("unexpected prepared reply progress: {other:?}"),
        }
    }
    assert!(rejected, "Prepared is only valid for the original Finalize request");
    for _ in 0..20 {
        if c.pending.as_ref().unwrap().phase == Phase::Poisoned {
            break;
        }
        let _ = c.poll_with(&mut |call| mm.execute(call));
    }
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Poisoned);
    assert_eq!(mm.delivered_close_targets.as_slice(), &[address_space, metadata]);
    assert_eq!(mm.address_space_closes, 1);
    assert_eq!(mm.delivered_buffer_closes, 1);
    assert_eq!(mm.invocation_closes, 1);
}

#[test]
fn reserved_reply_requires_requested_alignment_and_checked_extent() {
    let mut c = client();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x11000);
    for _ in 0..10 {
        let _ = c.poll_with(&mut |call| mm.execute(call));
    }
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(mm.starts.len(), 1);
}

#[test]
fn last_phase_names_the_entered_phase_of_step_3_and_resets_on_other_returns() {
    // Reserve carries no descriptor: poll 1 enters Clock (1), poll 2 Start (3) and poll 3
    // Wait (4); each success falls through to the shared end-of-phase landing (step 3).
    let mut c = client();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    let _ = c.poll_with(&mut |call| mm.execute(call));
    assert_eq!(c.last_step(), 3);
    assert_eq!(c.last_phase(), 1);
    let _ = c.poll_with(&mut |call| mm.execute(call));
    assert_eq!(c.last_step(), 3);
    assert_eq!(c.last_phase(), 3);
    let _ = c.poll_with(&mut |call| mm.execute(call));
    assert_eq!(c.last_step(), 3);
    assert_eq!(c.last_phase(), 4);
    // The AuditUnavailable transport reply is a terminal step-6 return: phase reads 0 again.
    mm.responses.push_back(Err(KernelStatus::AuditUnavailable));
    let _ = c.poll_with(&mut |call| mm.execute(call));
    assert_eq!(c.last_step(), 6);
    assert_eq!(c.last_phase(), 0);
}

#[test]
fn request_exhaustion_does_not_wrap_and_finite_budgets_are_required() {
    let mut c = client();
    c.high_water = u64::MAX;
    assert_eq!(c.next_request_id(), Err(Error::RequestExhausted));
    assert!(AnonymousMemory::new(
        handle(HandleType::Process),
        handle(HandleType::Clock),
        handle(HandleType::Endpoint),
        0,
        0,
        10
    )
    .is_err());
    let mut c = client();
    assert_eq!(
        c.begin(Request::ReserveAnonymous {
            request: MmSystemMemoryRequestId::new(1).unwrap(),
            spec: MmAnonymousReservationSpec::new(16, 16).unwrap()
        }),
        Err(Error::InvalidRequest)
    );
    assert_eq!(c.next_request_id().unwrap().raw(), 2);
}

#[test]
fn malformed_syscall_success_abandons_known_handles_without_accepting_mm_result() {
    for variant in 0..3 {
        let mut c = client();
        c.begin(commit()).unwrap();
        let mut mm = FakeMm::new(0x10000);
        match variant {
            0 => mm.malformed_wait = true,
            1 => mm.malformed_take = true,
            _ => mm.malformed_close = true,
        }
        for _ in 0..15 {
            assert!(!matches!(
                c.poll_with(&mut |call| mm.execute(call)),
                Ok(Progress::Completed { .. })
            ));
        }
        assert_eq!(
            c.poll_with(&mut |_| panic!("all known handles drained")),
            Err(Error::Poisoned)
        );
        assert_eq!(c.pending_request(), Some(commit()));
        assert_eq!(mm.invocation_closes, 1);
        assert_eq!(mm.descriptor_closes, 1);
        assert_eq!(mm.starts.len(), 1);
    }
}

#[test]
fn deadline_overflow_is_terminal_local_failure_not_an_unbounded_clock_loop() {
    let mut c = client();
    c.attempt_ticks = u64::MAX;
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ResourceExhausted
        )))
    );
    assert_eq!(
        c.poll_with(&mut |_| panic!("do not spin on overflowing deadline")),
        Err(Error::Poisoned)
    );
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert!(mm.starts.is_empty());
    assert_eq!(mm.calls, 1);
}

fn poll_exactly(client: &mut AnonymousMemory, mm: &mut FakeMm, count: usize) {
    for _ in 0..count {
        let before = mm.calls;
        let _ = client.poll_with(&mut |call| mm.execute(call));
        assert_eq!(
            mm.calls,
            before + 1,
            "each poll must execute at most one TrapCall"
        );
    }
}

#[test]
fn terminal_reply_gate_accepts_only_owned_close_with_cached_definitive_reply() {
    // Commit's first Take is call 6. 29 TakeResult-WouldBlock observations each add
    // one Wait/Take pair; therefore the definitive reply is decoded on call 64.
    let mut client = client();
    client.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.take_would_block = 29;
    poll_exactly(&mut client, &mut mm, 64);

    let pending = client
        .pending
        .as_ref()
        .expect("request remains owned before Close");
    assert_eq!(pending.phase, Phase::Close);
    assert_eq!(pending.descriptor, RawHandle::INVALID);
    assert_eq!(pending.invocation, handle(HandleType::Invocation));
    assert_eq!(
        pending.reply,
        Some(Reply::Committed {
            reservation: reservation()
        })
    );
    assert!(!pending.poison_after_close);
    assert!(client.terminal_reply_pending());
    assert_eq!(mm.calls, 64);
    assert_eq!(mm.starts, [commit()]);
}

#[test]
fn terminal_reply_gate_rejects_pending_or_poisoned_close_state_without_more_calls() {
    // A provider Pending at the exact last Take has no definitive cached reply. The tail
    // close seam must not execute call 65 or start a replay.
    let mut pending_client = client();
    pending_client.begin(commit()).unwrap();
    let mut pending_mm = FakeMm::new(0x10000);
    pending_mm.take_would_block = 29;
    pending_mm.responses.push_back(Ok(Status::Pending));
    poll_exactly(&mut pending_client, &mut pending_mm, 64);
    let pending = pending_client.pending.as_ref().unwrap();
    assert_eq!(pending.phase, Phase::ClosePending);
    assert_eq!(pending.reply, None);
    assert!(!pending_client.terminal_reply_pending());
    let calls = pending_mm.calls;
    assert!(!pending_client.terminal_reply_pending());
    assert_eq!(pending_mm.calls, calls);
    assert_eq!(pending_client.pending_request(), Some(commit()));

    // Malformed result bytes enter the owned Close phase with poison set. Do not authorize
    // a final close through the definitive-reply gate, even though descriptor and Invocation
    // ownership are otherwise in the expected shape.
    let mut poisoned_client = client();
    poisoned_client.begin(commit()).unwrap();
    let mut poisoned_mm = FakeMm::new(0x10000);
    poisoned_mm.take_would_block = 29;
    poll_exactly(&mut poisoned_client, &mut poisoned_mm, 63);
    poisoned_mm.malformed_reply = true;
    let _ = poisoned_client.poll_with(&mut |call| poisoned_mm.execute(call));
    let poisoned = poisoned_client.pending.as_ref().unwrap();
    assert_eq!(poisoned.phase, Phase::Close);
    assert_eq!(poisoned.descriptor, RawHandle::INVALID);
    assert_ne!(poisoned.invocation, RawHandle::INVALID);
    assert!(poisoned.poison_after_close);
    assert!(!poisoned_client.terminal_reply_pending());
    assert_eq!(poisoned_mm.calls, 64);
}

#[test]
fn bound_outer_deadline_is_reused_across_completed_mm_requests_until_idle_clear() {
    let end = AbsoluteDeadline::new(1080, 1);
    let mut c = client();
    c.set_outer_deadline(Some(end)).unwrap();
    let mut mm = FakeMm::new(0x10000);

    let first = reserve();
    c.begin(first).unwrap();
    assert_eq!(c.set_outer_deadline(None), Err(Error::Busy));
    assert_eq!(
        c.set_outer_deadline(Some(AbsoluteDeadline::new(1090, 1))),
        Err(Error::Busy)
    );
    assert!(
        matches!(drive(&mut c, &mut mm), Progress::Completed { request, .. } if request == first)
    );

    // A completed operation leaves the stream idle, but the existing binding cannot be replaced.
    assert_eq!(
        c.set_outer_deadline(Some(AbsoluteDeadline::new(1090, 1))),
        Err(Error::Busy)
    );
    let second = Request::CommitAnonymous {
        request: MmSystemMemoryRequestId::new(3).unwrap(),
        reservation: reservation(),
        range: MmAnonymousPageRange::new(16, 16).unwrap(),
    };
    c.begin(second).unwrap();
    assert!(
        matches!(drive(&mut c, &mut mm), Progress::Completed { request, .. } if request == second)
    );

    assert_eq!(mm.starts, [first, second]);
    assert_eq!(mm.start_deadlines, [end, end]);
    assert_eq!(mm.snapshot_deadlines, [end]);
    assert_eq!(
        mm.waits
            .iter()
            .map(|(_, deadline)| *deadline)
            .collect::<Vec<_>>(),
        [end, end]
    );
    assert!(mm
        .start_deadlines
        .iter()
        .all(|deadline| deadline.ticks <= end.ticks));
    assert!(mm
        .waits
        .iter()
        .all(|(_, deadline)| deadline.ticks <= end.ticks));
    assert_eq!(c.pending_request(), None);
    c.set_outer_deadline(None).unwrap();
}

#[test]
fn expired_or_wrong_epoch_outer_bound_stops_at_first_clock_without_losing_request() {
    for (ticks, epoch, expected) in [
        (1100, 1, KernelStatus::DeadlineExceeded),
        (1000, 2, KernelStatus::ClockEpochMismatch),
    ] {
        let request = commit();
        let mut c = client();
        c.set_outer_deadline(Some(AbsoluteDeadline::new(1100, 1)))
            .unwrap();
        c.begin(request).unwrap();
        let mut mm = FakeMm::new(0x10000);
        mm.clock_ticks = ticks;
        mm.clock_epoch = epoch;

        assert_eq!(
            c.poll_with(&mut |call| mm.execute(call)),
            Err(Error::Kernel(KernelCallError::Kernel(expected)))
        );
        assert_eq!(mm.clock_calls, 1);
        assert_eq!(mm.snapshot_count, 0);
        assert!(mm.starts.is_empty());
        assert!(mm.waits.is_empty());
        assert_eq!(c.pending_request(), Some(request));
        assert_eq!(c.next_request_id(), Err(Error::Busy));
        assert_eq!(c.set_outer_deadline(None), Err(Error::Busy));
        assert_eq!(
            c.set_outer_deadline(Some(AbsoluteDeadline::new(1200, 1))),
            Err(Error::Busy)
        );
    }
}

#[test]
fn fixed_outer_end_bounds_every_reap_clock_without_restarting_unknown_request() {
    let request = commit();
    let end = AbsoluteDeadline::new(1010, 1);
    let mut c = client();
    c.set_outer_deadline(Some(end)).unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.timeouts = 1;
    mm.reap_timeouts = 3;

    // Commit has a control snapshot: Clock, Snapshot, Start, owned descriptor Close, then Wait.
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // descriptor Close
    mm.clock_ticks = 1010;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // Cancel

    // The same Invocation gets a bounded grace end of outer end + reap_ticks = 1020.
    mm.clock_ticks = 1011;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // reap Clock
    mm.clock_ticks = 1015;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )))
    );
    mm.clock_ticks = 1016;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // reap Clock
    mm.clock_ticks = 1017;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )))
    );
    mm.clock_ticks = 1019;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // reap Clock
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )))
    );
    mm.clock_ticks = 1020;
    let clocks_before_limit = mm.clock_calls;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );

    assert_eq!(mm.clock_calls, clocks_before_limit + 1);
    assert_eq!(mm.starts, [request]);
    assert_eq!(mm.start_deadlines, [end]);
    assert_eq!(mm.snapshot_deadlines, [end]);
    assert_eq!(
        mm.waits
            .iter()
            .map(|(_, deadline)| *deadline)
            .collect::<Vec<_>>(),
        [
            end,
            AbsoluteDeadline::new(1020, 1),
            AbsoluteDeadline::new(1020, 1),
            AbsoluteDeadline::new(1020, 1)
        ]
    );
    assert_eq!(mm.cancellations, 1);
    assert_eq!(mm.invocation_closes, 0);
    assert_eq!(c.pending_request(), Some(request));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert_eq!(c.set_outer_deadline(None), Err(Error::Busy));
}

#[test]
fn closed_provider_pending_cannot_replay_after_fixed_outer_end() {
    let request = reserve();
    let end = AbsoluteDeadline::new(1010, 1);
    let mut c = client();
    c.set_outer_deadline(Some(end)).unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.responses.push_back(Ok(Status::Pending));

    // Clock, Start, Wait, Take(Pending), Close, Yield; replay keeps the original end.
    for _ in 0..6 {
        assert_eq!(
            c.poll_with(&mut |call| mm.execute(call)),
            Ok(Progress::Pending)
        );
    }
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(mm.starts, [request]);
    mm.clock_ticks = end.ticks;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(mm.starts, [request]);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(c.pending_request(), Some(request));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert_eq!(c.set_outer_deadline(None), Err(Error::Busy));
}

#[test]
fn provider_pending_closes_then_yields_before_replaying_exact_guarded_request() {
    let mut c = client();
    let request = commit();
    let end = AbsoluteDeadline::new(1100, 1);
    let guard = handle(HandleType::Reply);
    c.set_query_binding(Some((end, guard))).unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.responses.push_back(Ok(Status::Pending));
    poll_exactly(&mut c, &mut mm, 6);
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::ClosePending);
    assert!(!c.terminal_reply_pending());
    mm.invocation_close_failures = 1;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::AuditUnavailable
        )))
    );
    assert_eq!(
        c.pending.as_ref().unwrap().invocation,
        handle(HandleType::Invocation)
    );
    assert_eq!(mm.yields, 0);
    poll_exactly(&mut c, &mut mm, 1);
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Yield);
    assert_eq!(c.last_phase(), 7);
    assert!(!c.terminal_reply_pending());
    let clocks = mm.clock_calls;
    mm.yield_failures = 1;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::AuditUnavailable
        )))
    );
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Yield);
    assert_eq!(c.last_phase(), 0);
    assert_eq!(mm.clock_calls, clocks);
    assert_eq!(mm.starts, [request]);
    assert_eq!(c.pending_request(), Some(request));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
    assert_eq!(c.outer_deadline(), Some(end));
    assert_eq!(c.pending.as_ref().unwrap().deadline, end);
    poll_exactly(&mut c, &mut mm, 1);
    assert_eq!(c.last_phase(), 8);
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Clock);
    assert_eq!(mm.clock_calls, clocks);
    assert_eq!(mm.starts, [request]);
    let _ = drive(&mut c, &mut mm);
    assert_eq!(mm.starts, [request; 2]);
    assert_eq!(mm.start_deadlines, [end; 2]);
    assert_eq!(mm.snapshot_deadlines, [end; 2]);
    assert_eq!(mm.snapshot_lengths, [48; 2]);
    assert_eq!(mm.invocation_closes, 2);
    assert_eq!(c.next_request_id().unwrap().raw(), 3);
}

#[test]
fn malformed_yield_freezes_request_without_clock_or_replay() {
    let mut c = client();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.responses.push_back(Ok(Status::Pending));
    poll_exactly(&mut c, &mut mm, 5);
    let clocks = mm.clock_calls;
    mm.malformed_yield = true;
    assert!(matches!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(_))
    ));
    assert_eq!(c.pending.as_ref().unwrap().phase, Phase::Poisoned);
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Poisoned)
    );
    assert_eq!(mm.yields, 1);
    assert_eq!(mm.clock_calls, clocks);
    assert_eq!(mm.starts, [reserve()]);
    assert_eq!(c.pending_request(), Some(reserve()));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
}

#[test]
fn wrong_clock_epoch_after_pending_yield_keeps_request_and_outer_end() {
    let mut c = client();
    let end = AbsoluteDeadline::new(1100, 1);
    c.set_outer_deadline(Some(end)).unwrap();
    c.begin(reserve()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.responses.push_back(Ok(Status::Pending));
    poll_exactly(&mut c, &mut mm, 6);
    mm.clock_epoch = 2;
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )))
    );
    assert_eq!(mm.yields, 1);
    assert_eq!(mm.starts, [reserve()]);
    assert_eq!(c.outer_deadline(), Some(end));
    assert_eq!(c.pending_request(), Some(reserve()));
    assert_eq!(c.next_request_id(), Err(Error::Busy));
}

#[test]
fn refused_start_requires_exact_request_and_successful_snapshot_close_to_retire() {
    let guard = handle(HandleType::Reply);
    let mut c = client();
    c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    c.begin(commit()).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.start_failures = 1;

    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // Clock.
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Ok(Progress::Pending)
    ); // Snapshot.
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(mm.starts, [commit()]);
    assert_eq!(c.pending_request(), Some(commit()));

    let calls_before_mismatch = mm.calls;
    assert_eq!(
        c.retire_never_started_with(reserve(), &mut |call| mm.execute(call)),
        Ok(false),
        "another typed request cannot retire this Commit"
    );
    assert_eq!(mm.calls, calls_before_mismatch);
    assert_eq!(c.pending_request(), Some(commit()));

    mm.descriptor_close_failures = 1;
    assert_eq!(
        c.retire_never_started_with(commit(), &mut |call| mm.execute(call)),
        Err(Error::DescriptorClose(KernelCallError::Kernel(
            KernelStatus::AuditUnavailable
        )))
    );
    assert_eq!(c.pending_request(), Some(commit()));
    assert_eq!(mm.descriptor_closes, 0);
    assert_eq!(c.next_request_id(), Err(Error::Busy));

    assert_eq!(
        c.retire_never_started_with(commit(), &mut |call| mm.execute(call)),
        Ok(true)
    );
    assert_eq!(mm.descriptor_closes, 1);
    assert_eq!(c.pending_request(), None);
    assert_eq!(c.next_request_id().unwrap().raw(), 3);
    c.set_query_binding(None).unwrap();
}

#[test]
fn source_factory_client_retains_guard_borrow_and_seal_result() {
    let guard = handle(HandleType::Reply);
    let id = MmSystemMemoryRequestId::new(2).unwrap();
    let buffer = RawHandle::new(51, 1, HandleType::Buffer).unwrap();
    for source in [
        MmSourceFactoryRequest::Begin {
            request: id,
            byte_length: 4097,
            binding: buffer,
        },
        MmSourceFactoryRequest::Write {
            request: id,
            operation: 17,
            page_index: 1,
            buffer_offset: 4096,
            buffer,
        },
        MmSourceFactoryRequest::Seal {
            request: id,
            operation: 17,
        },
        MmSourceFactoryRequest::Query {
            request: id,
            operation: 17,
        },
        MmSourceFactoryRequest::Cancel {
            request: id,
            operation: 17,
        },
    ] {
        let mut c = client();
        let request = Request::SourceFactory(source);
        assert_eq!(c.begin(request), Err(Error::InvalidRequest));
        assert_eq!(c.next_request_id().unwrap(), id);
        c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        c.begin(request).unwrap();
        let mut mm = FakeMm::new(0x10000);
        mm.query_guard = Some(guard);
        let Progress::Completed {
            request: got,
            reply,
        } = drive(&mut c, &mut mm)
        else {
            panic!("completion")
        };
        assert_eq!(got, request);
        let Reply::SourceFactory {
            operation,
            state,
            source: result,
        } = reply
        else {
            panic!("source reply")
        };
        assert_eq!(operation, 17);
        if matches!(source, MmSourceFactoryRequest::Seal { .. }) {
            assert_eq!(state, MmSourceFactoryState::Sealed);
            assert_eq!(result, Some(handle(HandleType::Source)));
        } else {
            assert_eq!(result, None);
        }
        assert_eq!((mm.descriptor_closes, mm.invocation_closes), (1, 1));
        assert_eq!(mm.starts, [request]);
        assert_eq!(
            mm.snapshot_lengths,
            [
                32 + source.descriptor_word_count() * 8
                    + usize::from(source.buffer().is_some()) * 40
            ]
        );
        assert_eq!(c.pending_request(), None);
        c.set_query_binding(None).unwrap();
    }
}

#[test]
fn source_factory_client_rejects_wrong_operation_and_keeps_terminal_failure() {
    let request = Request::SourceFactory(MmSourceFactoryRequest::Seal {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        operation: 17,
    });
    let guard = handle(HandleType::Reply);
    let mut c = client();
    c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.wrong_reservation = true;
    let mut rejected = false;
    for _ in 0..30 {
        match c.poll_with(&mut |call| mm.execute(call)) {
            Err(Error::Protocol(ProtocolError::NonCanonicalReply)) => rejected = true,
            Err(Error::Poisoned) => break,
            Ok(Progress::Completed { .. }) => panic!("wrong operation must not complete"),
            _ => {}
        }
    }
    assert!(rejected);
    assert_eq!(mm.source_closes, 1);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(
        c.poll_with(&mut |call| mm.execute(call)),
        Err(Error::Poisoned)
    );
    let mut c = client();
    c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    c.begin(request).unwrap();
    let mut mm = FakeMm::new(0x10000);
    mm.query_guard = Some(guard);
    mm.responses.push_back(Ok(Status::InvalidRequest));
    assert_eq!(
        drive(&mut c, &mut mm),
        Progress::Completed {
            request,
            reply: Reply::Failed(Status::InvalidRequest)
        }
    );
}

#[test]
fn source_factory_semantic_reply_errors_retain_delivered_source_until_close_succeeds() {
    for inline in [
        [0, MmSourceFactoryState::Sealed as u64],
        [17, 99],
        [17, MmSourceFactoryState::Building as u64],
    ] {
        let request = Request::SourceFactory(MmSourceFactoryRequest::Seal {
            request: MmSystemMemoryRequestId::new(2).unwrap(),
            operation: 17,
        });
        let guard = handle(HandleType::Reply);
        let mut c = client();
        c.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        c.begin(request).unwrap();
        let mut mm = FakeMm::new(0x10000);
        mm.query_guard = Some(guard);
        mm.source_reply_inline = Some(inline);
        mm.source_close_failures = 2;
        let mut protocol_errors = 0;
        let mut close_errors = 0;
        for _ in 0..30 {
            match c.poll_with(&mut |call| mm.execute(call)) {
                Err(Error::Protocol(ProtocolError::NonCanonicalReply)) => protocol_errors += 1,
                Err(Error::Kernel(KernelCallError::Kernel(KernelStatus::WouldBlock))) => {
                    close_errors += 1;
                    assert_eq!((mm.source_closes, mm.invocation_closes), (0, 0));
                    assert_eq!(c.pending_request(), Some(request));
                    assert_eq!(c.begin(request), Err(Error::Busy));
                }
                Err(Error::Poisoned) => break,
                Ok(Progress::Pending) => {}
                result => panic!("invalid Source reply must not complete: {result:?}"),
            }
        }
        assert_eq!((protocol_errors, close_errors), (1, 2));
        assert_eq!((mm.source_closes, mm.invocation_closes), (1, 1));
        assert_eq!(mm.starts, [request]);
        assert_eq!(
            c.poll_with(&mut |call| mm.execute(call)),
            Err(Error::Poisoned)
        );
        assert_eq!((mm.source_closes, mm.invocation_closes), (1, 1));
    }
}

#[test]
fn ordinary_source_move_unknown_closes_once_and_never_starts_again() {
    use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest};
    let mut client = client();
    let mut mm = FakeMm::new(0x4000);
    let guard = handle(HandleType::Reply);
    client
        .set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    mm.query_guard = Some(guard);
    let request = Request::Ordinary(MmOrdinaryRequest::Begin {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
        phase: MmOrdinaryPhase::SourceMove,
        offset: 0,
        length: 0,
        control: handle(HandleType::Buffer),
        input: None,
        source: Some(handle(HandleType::Source)),
    });
    client.begin(request).unwrap();
    mm.responses.push_back(Err(KernelStatus::Cancelled));
    for _ in 0..32 {
        let _ = unsafe { client.poll_with(&mut |call| mm.execute(call)) };
        if client
            .pending
            .as_ref()
            .is_some_and(|p| p.phase == Phase::Poisoned)
        {
            break;
        }
    }
    assert!(client
        .pending
        .as_ref()
        .is_some_and(|p| p.phase == Phase::Poisoned));
    assert_eq!(mm.starts, [request]);
    assert_eq!(mm.invocation_closes, 1);
    assert_eq!(mm.descriptor_closes, 1);
    assert_eq!(mm.source_closes, 0); // custody after a possible Move is never inferred locally.
    for _ in 0..4 {
        assert_eq!(
            unsafe { client.poll_with(&mut |call| mm.execute(call)) },
            Err(Error::Poisoned)
        );
    }
    assert_eq!(mm.starts.len(), 1);
    assert_eq!(client.begin(request), Err(Error::Busy));
}

#[test]
fn ordinary_known_frame_refusal_closes_then_allows_business_query() {
    use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest};
    let mut client = client();
    let mut mm = FakeMm::new(0x4000);
    let guard = handle(HandleType::Reply);
    client
        .set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
        .unwrap();
    mm.query_guard = Some(guard);
    let request = Request::Ordinary(MmOrdinaryRequest::Begin {
        request: MmSystemMemoryRequestId::new(2).unwrap(),
        launch: 7,
        phase: MmOrdinaryPhase::CatalogChunk,
        offset: 0,
        length: 8,
        control: handle(HandleType::Buffer),
        input: Some(RawHandle::new(27, 1, HandleType::Buffer).unwrap()),
        source: None,
    });
    client.begin(request).unwrap();
    mm.responses.push_back(Ok(Status::NotAuthorized));
    let mut done = None;
    for _ in 0..32 {
        if let Ok(result @ Progress::Completed { .. }) =
            unsafe { client.poll_with(&mut |call| mm.execute(call)) }
        {
            done = Some(result);
            break;
        }
    }
    assert_eq!(
        done,
        Some(Progress::Completed {
            request,
            reply: Reply::Failed(Status::NotAuthorized)
        })
    );
    assert!(!client
        .pending
        .as_ref()
        .is_some_and(|p| p.phase == Phase::Poisoned));
    assert_eq!(mm.invocation_closes, 1);
    let query = Request::Ordinary(MmOrdinaryRequest::Query {
        request: MmSystemMemoryRequestId::new(3).unwrap(),
        launch: 7,
    });
    client.begin(query).unwrap();
    for _ in 0..32 {
        if let Ok(Progress::Completed {
            request,
            reply: Reply::Ordinary {
                creator_key: 17, ..
            },
        }) = unsafe { client.poll_with(&mut |call| mm.execute(call)) }
        {
            assert_eq!(request, query);
            break;
        }
    }
    assert_eq!(mm.starts, [request, query]);
    assert_eq!(mm.invocation_closes, 2);
    assert_eq!(mm.snapshot_lengths, [136, 32]);
}
