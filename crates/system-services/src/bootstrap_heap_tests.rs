extern crate std;

use super::*;
use runtime_native::heap::{NativeHeap, Owner, Page, PAGE};
use runtime_native::memory::AnonymousMemory;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::{
    decode_request, pack_wait_observation, DecodedKernelRequest, HandleType,
    InvocationResultEnvelope, KernelStatus, RawHandle, INVOCATION_TERMINAL, MAX_HANDLE_ATTACHMENTS,
    META_OPERATION_CLOSE,
};
use shared::memory_service::{
    MmAnonymousPageRange, MmAnonymousReservationSpec, MmSystemMemoryProviderStatus as Status,
    MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request, MmSystemMemoryRequestId,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
};
use std::vec::Vec;

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}

#[repr(align(65536))]
struct Arena([u8; 3 * PAGE]);

struct FakeMm {
    base: u64,
    reservation: shared::kernel_abi::VirtualLayoutReservationId,
    process: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    invocation: RawHandle,
    snapshot: RawHandle,
    started: Option<Request>,
    last_range: Option<MmAnonymousPageRange>,
    starts: Vec<u64>,
    fail_decommit: bool,
    unknown: bool,
    calls: usize,
}

impl FakeMm {
    fn new(base: u64) -> Self {
        Self {
            base,
            reservation: shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap(),
            process: handle(1, HandleType::Process),
            clock: handle(2, HandleType::Clock),
            endpoint: handle(3, HandleType::Endpoint),
            invocation: handle(4, HandleType::Invocation),
            snapshot: handle(5, HandleType::Buffer),
            started: None,
            last_range: None,
            starts: Vec::new(),
            fail_decommit: false,
            unknown: false,
            calls: 0,
        }
    }

    fn execute(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        self.calls += 1;
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        match decoded {
            DecodedKernelRequest::WaitControl(_) => Ok(KernelCallSuccess {
                words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            }),
            DecodedKernelRequest::CapInvoke(cap) if cap.target == self.clock => {
                assert_eq!(
                    cap.control.operation().0,
                    shared::kernel_abi::CLOCK_OPERATION_NOW.0
                );
                Ok(KernelCallSuccess { words: [100, 1, 0] })
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == self.process => {
                assert_eq!(
                    cap.control.operation().0,
                    shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER.0
                );
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    )
                };
                self.last_range = Some(
                    MmAnonymousPageRange::new(
                        u64::from_le_bytes(bytes[32..40].try_into().unwrap()),
                        u64::from_le_bytes(bytes[40..48].try_into().unwrap()),
                    )
                    .unwrap(),
                );
                Ok(KernelCallSuccess {
                    words: [self.snapshot.raw(), cap.inline_words[1], 0],
                })
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == self.endpoint => {
                let request_id = MmSystemMemoryRequestId::new(cap.inline_words[0]).unwrap();
                let request = match cap.control.operation().0 {
                    x if x == MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS.0 => {
                        Request::ReserveAnonymous {
                            request: request_id,
                            spec: MmAnonymousReservationSpec::from_word(cap.inline_words[1])
                                .unwrap(),
                        }
                    }
                    x if x == MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS.0 => {
                        Request::CommitAnonymous {
                            request: request_id,
                            reservation: shared::kernel_abi::VirtualLayoutReservationId::from_raw(
                                cap.inline_words[1],
                            )
                            .unwrap(),
                            range: self.last_range.unwrap(),
                        }
                    }
                    x if x == MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS.0 => {
                        Request::DecommitAnonymous {
                            request: request_id,
                            reservation: shared::kernel_abi::VirtualLayoutReservationId::from_raw(
                                cap.inline_words[1],
                            )
                            .unwrap(),
                            range: self.last_range.unwrap(),
                        }
                    }
                    x if x == MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS.0 => {
                        Request::ReleaseAnonymous {
                            request: request_id,
                            reservation: shared::kernel_abi::VirtualLayoutReservationId::from_raw(
                                cap.inline_words[1],
                            )
                            .unwrap(),
                        }
                    }
                    _ => panic!("unexpected MM operation"),
                };
                self.starts.push(request.request_id().raw());
                self.started = Some(request);
                Ok(KernelCallSuccess {
                    words: [self.invocation.raw(), 0, 0],
                })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == self.invocation
                    && cap.control.operation().0 == META_OPERATION_CLOSE.0 =>
            {
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == self.snapshot
                    && cap.control.operation().0 == META_OPERATION_CLOSE.0 =>
            {
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == self.invocation => {
                let reply = if self.unknown {
                    self.unknown = false;
                    Reply::Failed(Status::Unavailable)
                } else if self.fail_decommit
                    && matches!(self.started, Some(Request::DecommitAnonymous { .. }))
                {
                    self.fail_decommit = false;
                    Reply::Failed(Status::CapacityExceeded)
                } else {
                    match self.started.unwrap() {
                        Request::ReserveAnonymous { .. } => Reply::Reserved {
                            reservation: self.reservation,
                            gva: self.base,
                        },
                        Request::CommitAnonymous { .. } => Reply::Committed {
                            reservation: self.reservation,
                        },
                        Request::DecommitAnonymous { .. } => Reply::Decommitted {
                            reservation: self.reservation,
                        },
                        Request::ReleaseAnonymous { .. } => Reply::Released {
                            reservation: self.reservation,
                        },
                        _ => panic!("unexpected non-anonymous request"),
                    }
                };
                let envelope = InvocationResultEnvelope {
                    transport_status: KernelStatus::Success,
                    provider_status: reply.provider_status() as u32,
                    delivery_status: KernelStatus::Success,
                    result_attachment_count: 0,
                    delivered_attachment_count: 0,
                    inline_words: reply.inline_words(),
                    attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                };
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                let bytes = envelope.encode(out).unwrap();
                Ok(KernelCallSuccess {
                    words: [bytes as u64, 0, 0],
                })
            }
            other => panic!("unexpected trap {other:?}"),
        }
    }
}

fn with_heap(run: impl FnOnce(&mut NativeHeap<'_>, &mut FakeMm, &mut Arena)) {
    let mut arena = Arena([0xa5; 3 * PAGE]);
    let memory = AnonymousMemory::new(
        handle(1, HandleType::Process),
        handle(2, HandleType::Clock),
        handle(3, HandleType::Endpoint),
        3,
        100,
        10,
    )
    .unwrap();
    let mut pages = [Page::EMPTY; 3];
    let mut heap = unsafe {
        NativeHeap::new(
            memory,
            &mut pages,
            Owner {
                thread: 7,
                epoch: 3,
            },
            0x9911,
        )
    }
    .unwrap();
    let mut mm = FakeMm::new(arena.0.as_mut_ptr() as u64);
    run(&mut heap, &mut mm, &mut arena);
}

#[test]
fn helper_drives_native_heap_to_release_with_request_high_water_3_through_7() {
    with_heap(|heap, mm, _arena| {
        let pointer = unsafe {
            allocate_zeroed_with(
                heap,
                shared::bootstrap_preparation::MAX_BYTES,
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 3).unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.release().unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert!(heap.is_released());
        assert_eq!(mm.starts, [4, 5, 6, 7]);
    });
}

#[test]
fn helper_does_not_continue_to_release_after_definitive_decommit_failure() {
    with_heap(|heap, mm, _arena| {
        let pointer =
            unsafe { allocate_zeroed_with(heap, 16, &mut |call| mm.execute(call)) }.unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        mm.fail_decommit = true;
        assert_eq!(
            unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) },
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        assert_eq!(mm.starts, [4, 5, 6]);
        assert!(!heap.is_released());
    });
}

#[test]
fn helper_keeps_unknown_pending_and_bounds_transient_polling() {
    with_heap(|heap, _mm, _arena| {
        let pending = heap.pending_request();
        let mut calls = 0;
        let result = unsafe {
            finish_pending_with(heap, &mut |_call| {
                calls += 1;
                Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable))
            })
        };
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        assert_eq!(calls, 64);
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn helper_maps_unknown_provider_and_preserves_the_exact_pending_request() {
    with_heap(|heap, mm, _arena| {
        let pointer =
            unsafe { allocate_zeroed_with(heap, 16, &mut |call| mm.execute(call)) }.unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        let pending = heap.pending_request();
        mm.unknown = true;
        assert_eq!(
            unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) },
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn helper_rejects_zero_length_without_starting_a_new_heap_request() {
    with_heap(|heap, mm, _arena| {
        let starts_before = mm.starts.len();
        assert_eq!(
            unsafe { allocate_zeroed_with(heap, 0, &mut |call| mm.execute(call)) },
            Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))
        );
        assert_eq!(mm.starts.len(), starts_before);
    });
}
