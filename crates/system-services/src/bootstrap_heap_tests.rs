extern crate std;

use super::*;
use runtime_native::heap::{NativeHeap, Owner, Page, MAX_PAGES, PAGE};
use runtime_native::memory::AnonymousMemory;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::{
    decode_request, pack_wait_observation, CurrentExecutionRequest, DecodedKernelRequest,
    HandleType, InvocationResultEnvelope, KernelStatus, RawHandle, INVOCATION_TERMINAL,
    MAX_HANDLE_ATTACHMENTS, META_OPERATION_CLOSE,
};
use shared::memory_service::{
    MmAnonymousPageRange, MmAnonymousReservationSpec, MmSystemMemoryProviderStatus as Status,
    MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request, MmSystemMemoryRequestId,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
};
use std::alloc::Layout;
use std::vec::Vec;

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}

const HEAP_PAGES: usize = shared::bootstrap_preparation::MAX_BYTES.div_ceil(PAGE);

#[repr(align(65536))]
struct Arena([u8; HEAP_PAGES * PAGE]);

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
    fail_reserve: bool,
    fail_commit: bool,
    unknown: bool,
    take_would_block: usize,
    pending_replies: usize,
    yields: usize,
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
            fail_reserve: false,
            fail_commit: false,
            unknown: false,
            take_would_block: 0,
            pending_replies: 0,
            yields: 0,
            calls: 0,
        }
    }

    fn execute(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        self.calls += 1;
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        match decoded {
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                self.yields += 1;
                Ok(KernelCallSuccess { words: [0; 3] })
            }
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
                if self.take_would_block != 0 {
                    self.take_would_block -= 1;
                    return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                }
                let reply = if self.pending_replies != 0 {
                    self.pending_replies -= 1;
                    Reply::Failed(Status::Pending)
                } else if self.fail_reserve {
                    self.fail_reserve = false;
                    Reply::Failed(Status::CapacityExceeded)
                } else if self.unknown {
                    self.unknown = false;
                    Reply::Failed(Status::Unavailable)
                } else if self.fail_decommit
                    && matches!(self.started, Some(Request::DecommitAnonymous { .. }))
                {
                    self.fail_decommit = false;
                    Reply::Failed(Status::CapacityExceeded)
                } else if self.fail_commit
                    && matches!(self.started, Some(Request::CommitAnonymous { .. }))
                {
                    self.fail_commit = false;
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
    let mut arena = Arena([0xa5; HEAP_PAGES * PAGE]);
    let memory = AnonymousMemory::new(
        handle(1, HandleType::Process),
        handle(2, HandleType::Clock),
        handle(3, HandleType::Endpoint),
        3,
        100,
        10,
    )
    .unwrap();
    let mut pages = [Page::EMPTY; HEAP_PAGES];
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
    with_heap(|heap, mm, arena| {
        let pointer = unsafe {
            allocate_zeroed_with(
                heap,
                shared::bootstrap_preparation::MAX_BYTES,
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        assert!(arena.0[..shared::bootstrap_preparation::MAX_BYTES]
            .iter()
            .all(|&byte| byte == 0));
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, HEAP_PAGES).unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.release().unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert!(heap.is_released());
        assert_eq!(mm.starts, [4, 5, 6, 7]);
    });
}

#[test]
fn layout_helper_preserves_payload_and_alignment_after_fake_commit() {
    with_heap(|heap, mm, arena| {
        let layout = Layout::from_size_align(48, 32).unwrap();
        let pointer =
            unsafe { allocate_layout_with(heap, layout, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!((pointer.as_ptr() as usize) % 32, 0);
        assert_eq!(heap.stats().requested_bytes, 48);
        assert_eq!(heap.stats().allocated_bytes, 64);
        // The allocator owns the first eight bytes of each free-list slot for its encoded link;
        // the rest of this requested block must remain untouched by the non-zeroing helper.
        assert!(arena.0[8..48].iter().all(|&byte| byte == 0xa5));
        unsafe { heap.dealloc(pointer) }.unwrap();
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
fn deallocation_maintenance_preserves_live_payload_and_recommits_returned_pages() {
    with_heap(|heap, mm, _arena| {
        let live = unsafe { allocate_zeroed_with(heap, 32, &mut |call| mm.execute(call)) }.unwrap();
        let scratch =
            unsafe { allocate_zeroed_with(heap, PAGE, &mut |call| mm.execute(call)) }.unwrap();
        unsafe { live.as_ptr().write(0x37) };
        unsafe { dealloc_and_decommit_reporting(heap, scratch, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(unsafe { live.as_ptr().read() }, 0x37);
        let scratch =
            unsafe { allocate_zeroed_with(heap, PAGE, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!(heap.committed_bytes(), 2 * PAGE);
        unsafe { dealloc_and_decommit_reporting(heap, scratch, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        unsafe { dealloc_and_decommit_reporting(heap, live, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(heap.committed_bytes(), 0);
        assert!(!heap.is_released());
        heap.release().unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert!(heap.is_released());
    });
}

#[test]
fn checked_owner_pages_survive_maintenance_and_bound_the_actual_history_allocations() {
    with_heap(|heap, mm, _arena| {
        let live = unsafe { allocate_zeroed_with(heap, 32, &mut |call| mm.execute(call)) }.unwrap();
        let temporary =
            unsafe { allocate_zeroed_with(heap, PAGE, &mut |call| mm.execute(call)) }.unwrap();
        unsafe {
            live.as_ptr().write(0x6d);
            heap.dealloc(temporary).unwrap();
        }
        unsafe { decommit_empty_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(heap.stats().live_blocks, 1);
        assert!(!heap.is_released());
        let count = crate::assembler_raw::assembly::history_limit_after_inputs(
            HEAP_PAGES,
            heap.committed_bytes() / PAGE,
        )
        .unwrap();
        let history = unsafe {
            allocate_zeroed_with(
                heap,
                count * shared::native_assembly_operation::BYTES,
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        let sequences = unsafe {
            allocate_zeroed_with(heap, count * core::mem::size_of::<u64>(), &mut |call| {
                mm.execute(call)
            })
        }
        .unwrap();
        assert_eq!(unsafe { live.as_ptr().read() }, 0x6d);
        assert!(heap.committed_bytes() <= HEAP_PAGES * PAGE);
        for pointer in [sequences, history, live] {
            unsafe { dealloc_and_decommit_reporting(heap, pointer, &mut |call| mm.execute(call)) }
                .unwrap();
        }
        assert_eq!(heap.committed_bytes(), 0);
        heap.release().unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert!(heap.is_released());
    });
}

#[test]
fn deallocation_maintenance_returns_a_multi_page_commit_one_native_page_at_a_time() {
    with_heap(|heap, mm, _arena| {
        let pointer = unsafe {
            allocate_zeroed_with(
                heap,
                shared::bootstrap_preparation::MAX_BYTES,
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        let mut returned = 0;
        unsafe {
            dealloc_and_decommit_reporting(heap, pointer, &mut |call| {
                if let DecodedKernelRequest::CapInvoke(cap) =
                    decode_request(call.call() as u64, call.words()).unwrap()
                {
                    if cap.target == mm.endpoint
                        && cap.control.operation().0
                            == MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS.0
                    {
                        assert_eq!(
                            mm.last_range,
                            Some(MmAnonymousPageRange::new(returned * 8, 8).unwrap())
                        );
                        returned += 1;
                    }
                }
                mm.execute(call)
            })
        }
        .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(returned as usize, HEAP_PAGES);
        assert_eq!(heap.committed_bytes(), 0);
        assert!(!heap.is_released());
        heap.release().unwrap();
        unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
        assert!(heap.is_released());
    });
}

#[test]
fn deallocation_maintenance_keeps_a_page_with_another_live_slot() {
    with_heap(|heap, mm, _arena| {
        let first =
            unsafe { allocate_zeroed_with(heap, 32, &mut |call| mm.execute(call)) }.unwrap();
        let second =
            unsafe { allocate_zeroed_with(heap, 32, &mut |call| mm.execute(call)) }.unwrap();
        unsafe { second.as_ptr().write(0x37) };
        let starts = mm.starts.len();
        unsafe { dealloc_and_decommit_reporting(heap, first, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(mm.starts.len(), starts);
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(unsafe { second.as_ptr().read() }, 0x37);
        unsafe { dealloc_and_decommit_reporting(heap, second, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(heap.committed_bytes(), 0);
    });
}

#[test]
fn deallocation_maintenance_keeps_unknown_or_rejected_backing_charged() {
    for unknown in [false, true] {
        with_heap(|heap, mm, _arena| {
            let pointer =
                unsafe { allocate_zeroed_with(heap, 32, &mut |call| mm.execute(call)) }.unwrap();
            mm.unknown = unknown;
            mm.fail_decommit = !unknown;
            let error = unsafe {
                dealloc_and_decommit_reporting(heap, pointer, &mut |call| mm.execute(call))
            }
            .unwrap_err();
            assert_eq!(
                error.error(),
                KernelCallError::Kernel(KernelStatus::ResourceExhausted)
            );
            assert_eq!(heap.stats().live_blocks, 0);
            assert_eq!(heap.committed_bytes(), PAGE);
            assert_eq!(heap.pending_request().is_some(), unknown);
            assert_eq!(mm.starts, [4, 5, 6]);
            assert!(!heap.is_released());
            if unknown {
                let request = heap.pending_request();
                assert!(heap.decommit_empty(MAX_PAGES).is_err());
                assert_eq!(heap.pending_request(), request);
                unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
            } else {
                assert!(heap.decommit_empty(MAX_PAGES).unwrap());
                unsafe { finish_pending_with(heap, &mut |call| mm.execute(call)) }.unwrap();
            }
            assert_eq!(heap.committed_bytes(), 0);
        });
    }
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

#[test]
fn layout_helper_rejects_invalid_layout_without_invoking_mm() {
    with_heap(|heap, mm, _arena| {
        let calls_before = mm.calls;
        let pending_before = heap.pending_request();
        assert_eq!(
            unsafe {
                allocate_layout_with(heap, Layout::from_size_align(0, 1).unwrap(), &mut |call| {
                    mm.execute(call)
                })
            },
            Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))
        );
        assert_eq!(
            unsafe {
                allocate_layout_with(
                    heap,
                    Layout::from_size_align(16, PAGE * 2).unwrap(),
                    &mut |call| mm.execute(call),
                )
            },
            Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))
        );
        assert_eq!(mm.calls, calls_before);
        assert_eq!(heap.pending_request(), pending_before);
    });
}

#[test]
fn reporting_helper_classifies_provider_capacity_failure_as_exhaustion_3() {
    with_heap(|heap, mm, _arena| {
        mm.fail_reserve = true;
        let driven = unsafe { allocate_zeroed_reporting(heap, 16, &mut |call| mm.execute(call)) }
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 3);
        assert_eq!(mm.starts.len(), 1);
    });
}

#[test]
fn reporting_helper_classifies_progress_limit_exhaustion_as_exhaustion_5() {
    with_heap(|heap, _mm, _arena| {
        let pending = heap.pending_request();
        let mut calls = 0;
        let driven = unsafe {
            finish_pending_reporting(heap, &mut |_call| {
                calls += 1;
                Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable))
            })
        }
        .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 5);
        assert_eq!(driven.step(), 6);
        assert_eq!(driven.phase(), 0);
        assert_eq!(calls, 64);
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn reporting_helper_reports_take_would_block_limit_as_exhaustion_5_step_2() {
    with_heap(|heap, mm, _arena| {
        // Every TakeResult stays WouldBlock, so all 64 polls end in the pending WouldBlock
        // step; the fake counter never reaches zero within one progress limit.
        mm.take_would_block = HEAP_PROGRESS_LIMIT;
        let pending = heap.pending_request();
        let driven = unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
            .map(|_| ())
            .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 5);
        assert_eq!(driven.step(), 2);
        assert_eq!(driven.phase(), 0);
        assert_eq!(mm.starts, [4]);
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn reporting_helper_names_entered_phase_when_progress_limit_lands_on_step_3() {
    with_heap(|heap, _mm, _arena| {
        // The first kernel call succeeds, so poll 1 takes the shortest path that can return
        // step 3: the Clock arm adds the attempt ticks and falls through to the shared
        // end-of-phase landing (step 3, entered phase Clock = 1). Calls then succeed every
        // third poll and fail with the swallowed DeadlineExceeded in between, so every
        // success is again a Clock landing: a successful Clock advances the phase to Start,
        // the next Start failure rewinds it to Clock (step 4), and the following Clock
        // failure stays on Clock (step 4). Since 64 % 3 == 1, the final (64th) poll is again
        // a Clock landing and the exhausted loop reports step 3 with phase 1.
        //
        // Clock is the only phase this fake can land on stably: a step-3 sequence through
        // Start/Wait/Take/Close that never completes would need the provider to keep
        // answering Failed(Pending) so the Close -> Clock cycle repeats, but the fake's
        // Failed replies are one-shot. So phase 1 is asserted, not a deeper phase.
        let pending = heap.pending_request();
        let mut calls = 0;
        let driven = unsafe {
            finish_pending_reporting(heap, &mut |_call| {
                calls += 1;
                if calls % 3 == 1 {
                    // Same success shape as the Clock branch of the bootstrap fake.
                    Ok(KernelCallSuccess { words: [100, 1, 0] })
                } else {
                    Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
                }
            })
        }
        .map(|_| ())
        .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 5);
        assert_eq!(driven.step(), 3);
        assert_eq!(driven.phase(), 1);
        assert_eq!(calls, 64);
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn allocate_reporting_closes_exact_terminal_reserve_but_does_not_begin_commit() {
    with_heap(|heap, mm, _arena| {
        // Reserve has no descriptor: 30 TakeResult-WouldBlock retries place its definitive
        // Take at poll 64. The only allowed extra syscall is its owned Invocation Close.
        mm.take_would_block = 30;
        let layout = Layout::from_size_align(16, 1).unwrap();
        let driven =
            unsafe { allocate_layout_reporting(heap, layout, &mut |call| mm.execute(call)) }
                .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 5);
        assert_eq!(mm.calls, 65);
        assert_eq!(mm.starts, [4]); // The new allocation may not start a Commit.
        assert_eq!(heap.pending_request(), None); // Exact Reserve completed.
        assert_eq!(heap.committed_bytes(), 0);
        let after_terminal_close = mm.calls;
        assert_eq!(heap.alloc_committed_layout(layout), Ok(None));
        assert_eq!(
            mm.calls, after_terminal_close,
            "Ok(None) may not begin Commit"
        );
        assert_eq!(mm.starts, [4]);
    });
}

#[test]
fn allocate_reporting_uses_terminal_commit_close_then_returns_the_committed_pointer() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error())); // Initial Reserve.
        let calls_before = mm.calls;
        mm.take_would_block = 29; // Commit TakeResult succeeds on poll 64.
        let layout = Layout::from_size_align(16, 1).unwrap();
        let pointer =
            unsafe { allocate_layout_reporting(heap, layout, &mut |call| mm.execute(call)) }
                .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(mm.calls, calls_before + 65);
        assert_eq!(mm.starts, [4, 5]); // Reserve and the exact allocation Commit only.
        assert_eq!(heap.committed_bytes(), PAGE);

        let after_commit = mm.calls;
        let another = heap
            .alloc_committed_layout(Layout::from_size_align(16, 1).unwrap())
            .expect("already committed backing lookup")
            .expect("already committed backing supplies this allocation");
        assert_eq!(mm.calls, after_commit);
        unsafe { heap.dealloc(pointer) }.unwrap();
        unsafe { heap.dealloc(another) }.unwrap();
    });
}

#[test]
fn pending_at_poll_64_cannot_consume_the_terminal_close_extension() {
    with_heap(|heap, mm, _arena| {
        // Reserve Takes occur at calls 4, 10, ..., 64. Each provider Pending is closed,
        // then yields before replay. Both steps consume the original ordinary poll budget.
        // The final cached reply is still nondefinitive.
        mm.pending_replies = 11;
        let driven = unsafe {
            allocate_layout_reporting(heap, Layout::from_size_align(16, 1).unwrap(), &mut |call| {
                mm.execute(call)
            })
        }
        .unwrap_err();
        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::ResourceExhausted)
        );
        assert_eq!(driven.exhaustion(), 5);
        assert_eq!(mm.calls, 64);
        assert_eq!(mm.starts.len(), 11);
        assert_eq!(mm.yields, 10);
        assert!(matches!(
            heap.pending_request(),
            Some(Request::ReserveAnonymous { .. })
        ));
        assert_eq!(heap.committed_bytes(), 0);
    });
}

#[test]
fn finish_pending_reporting_finishes_only_its_exact_terminal_request() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error())); // Complete Reserve.
        assert_eq!(heap.alloc(16), Err(NativeHeapError::Pending));
        let expected = heap.pending_request().unwrap();
        let calls_before = mm.calls;
        mm.take_would_block = 29;
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error()));
        assert_eq!(mm.calls, calls_before + 65);
        assert_eq!(mm.starts, [4, 5]);
        assert_eq!(heap.pending_request(), None);
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(mm.started, Some(expected));
        assert!(matches!(expected, Request::CommitAnonymous { .. }));

        let after = mm.calls;
        assert_eq!(
            unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
                .unwrap_err()
                .error(),
            KernelCallError::NonCanonicalSuccess
        );
        assert_eq!(mm.calls, after, "idle finish must not create a request");
    });
}

#[test]
fn allocate_reporting_terminal_close_failure_keeps_exact_commit_pending() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|driven| panic!("{:?}", driven.error())); // Complete initial Reserve.
        assert_eq!(heap.alloc(16), Err(NativeHeapError::Pending));
        let expected = heap.pending_request().unwrap();
        let stats_before = heap.stats();
        let committed_before = heap.committed_bytes();
        let calls_before = mm.calls;
        mm.take_would_block = 29; // Definitive Commit Take lands on poll 64.
        let mut injected_close_calls = 0;

        let driven = unsafe {
            allocate_layout_reporting(heap, Layout::from_size_align(16, 1).unwrap(), &mut |call| {
                let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                let is_original_invocation_close = matches!(
                    decoded,
                    DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == mm.invocation
                            && cap.control.operation().0 == META_OPERATION_CLOSE.0
                );
                if is_original_invocation_close {
                    mm.calls += 1;
                    injected_close_calls += 1;
                    Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable))
                } else {
                    mm.execute(call)
                }
            })
        }
        .unwrap_err();

        assert_eq!(
            driven.error(),
            KernelCallError::Kernel(KernelStatus::AuditUnavailable)
        );
        assert_eq!(driven.exhaustion(), 0);
        assert_eq!(injected_close_calls, 1);
        assert_eq!(mm.calls, calls_before + 65);
        assert_eq!(mm.starts, [4, 5]); // No 66th business Start.
        assert_eq!(heap.pending_request(), Some(expected));
        assert_eq!(heap.committed_bytes(), committed_before);
        assert_eq!(heap.stats(), stats_before);
    });
}

#[test]
fn query_capacity_commit_closes_aborts_then_accepts_a_later_allocation() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.set_outer_deadline(Some(shared::kernel_abi::AbsoluteDeadline::new(1000, 1)))
            .unwrap();
        mm.fail_commit = true;
        let before = heap.stats();
        let mut invocation_closes = 0;
        let failure = unsafe {
            allocate_layout_reporting(heap, Layout::from_size_align(16, 1).unwrap(), &mut |call| {
                if matches!(decode_request(call.call() as u64, call.words()).unwrap(),
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == mm.invocation
                        && cap.control.operation().0 == META_OPERATION_CLOSE.0)
                {
                    invocation_closes += 1;
                }
                mm.execute(call)
            })
        }
        .unwrap_err();
        assert!(matches!(failure, DrivenHeapError::Provider {
            request: Request::CommitAnonymous { request, range, .. },
            status: Status::CapacityExceeded,
        } if request.raw() == 5 && range == MmAnonymousPageRange::new(0, (PAGE / 4096) as u64).unwrap()));
        assert_eq!(invocation_closes, 1);
        assert_eq!(heap.pending_request(), None);
        assert_eq!(heap.stats(), before);
        assert_eq!(heap.committed_bytes(), 0);
        assert!(failure.recoverable_query_allocation(heap));
        let pointer =
            unsafe { allocate_zeroed_reporting(heap, 16, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!(mm.starts, [4, 5, 6]);
        assert_eq!(unsafe { pointer.as_ptr().read() }, 0);
        let calls_before_drop = mm.calls;
        unsafe { dealloc_and_decommit_reporting(heap, pointer, &mut |call| mm.execute(call)) }
            .unwrap();
        assert_eq!(heap.stats().live_blocks, 0);
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(mm.calls, calls_before_drop);
        heap.set_outer_deadline(None).unwrap();
        assert!(!failure.recoverable_query_allocation(heap));
    });
}

#[test]
fn query_local_arena_refusal_is_idle_and_keeps_live_payload() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.set_outer_deadline(Some(shared::kernel_abi::AbsoluteDeadline::new(1000, 1)))
            .unwrap();
        let calls = mm.calls;
        let oversized = unsafe {
            allocate_layout_reporting(
                heap,
                Layout::from_size_align(HEAP_PAGES * PAGE + 1, 1).unwrap(),
                &mut |call| mm.execute(call),
            )
        }
        .unwrap_err();
        assert_eq!(
            oversized,
            DrivenHeapError::Allocation(NativeHeapError::Allocator(AllocatorError::Exhausted))
        );
        assert!(oversized.recoverable_query_allocation(heap));
        assert_eq!(mm.calls, calls);
        let invalid = unsafe {
            allocate_layout_reporting(
                heap,
                Layout::from_size_align(16, PAGE * 2).unwrap(),
                &mut |call| mm.execute(call),
            )
        }
        .unwrap_err();
        assert!(!invalid.recoverable_query_allocation(heap));
        assert_eq!(mm.calls, calls);
        let live = unsafe {
            allocate_layout_reporting(
                heap,
                Layout::from_size_align(HEAP_PAGES * PAGE, 1).unwrap(),
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        unsafe { live.as_ptr().write(0x37) };
        let stats = heap.stats();
        let calls = mm.calls;
        let full = unsafe {
            allocate_layout_reporting(heap, Layout::from_size_align(16, 1).unwrap(), &mut |call| {
                mm.execute(call)
            })
        }
        .unwrap_err();
        assert_eq!(
            full,
            DrivenHeapError::Allocation(NativeHeapError::Allocator(
                AllocatorError::BackingUnavailable
            ))
        );
        assert!(full.recoverable_query_allocation(heap));
        assert_eq!(mm.calls, calls);
        assert_eq!(heap.stats(), stats);
        assert_eq!(unsafe { live.as_ptr().read() }, 0x37);
        unsafe { dealloc_and_decommit_reporting(heap, live, &mut |call| mm.execute(call)) }
            .unwrap();
        assert_eq!(heap.committed_bytes(), HEAP_PAGES * PAGE);
        assert_eq!(mm.calls, calls);
        heap.set_outer_deadline(None).unwrap();
    });
}

#[test]
fn query_capacity_reserve_and_decommit_are_not_allocation_refusals() {
    with_heap(|heap, mm, _arena| {
        mm.fail_reserve = true;
        let reserve =
            unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap_err();
        assert!(matches!(
            reserve,
            DrivenHeapError::Provider {
                request: Request::ReserveAnonymous { .. },
                status: Status::CapacityExceeded
            }
        ));
        heap.set_outer_deadline(Some(shared::kernel_abi::AbsoluteDeadline::new(1000, 1)))
            .unwrap();
        assert!(!reserve.recoverable_query_allocation(heap));
        heap.reserve().unwrap();
        let live =
            unsafe { allocate_zeroed_reporting(heap, 16, &mut |call| mm.execute(call)) }.unwrap();
        mm.fail_decommit = true;
        // Query Drop retains backing. An explicit Decommit still cannot be classified as
        // an allocation refusal, even after its exact provider rejection and local abort.
        unsafe { heap.dealloc(live) }.unwrap();
        assert!(heap.decommit_empty(MAX_PAGES).unwrap());
        let decommit =
            unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap_err();
        assert!(matches!(
            decommit,
            DrivenHeapError::Provider {
                request: Request::DecommitAnonymous { .. },
                status: Status::CapacityExceeded
            }
        ));
        assert!(heap.query_is_quiescent());
        assert!(!decommit.recoverable_query_allocation(heap));
        assert_eq!(heap.committed_bytes(), PAGE);
    });
}

#[test]
fn query_unknown_commit_retains_request_and_cannot_recover_or_clear_binding() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.set_outer_deadline(Some(shared::kernel_abi::AbsoluteDeadline::new(1000, 1)))
            .unwrap();
        mm.unknown = true;
        let failure = unsafe { allocate_zeroed_reporting(heap, 16, &mut |call| mm.execute(call)) }
            .unwrap_err();
        assert!(!failure.recoverable_query_allocation(heap));
        let pending = heap.pending_request().unwrap();
        assert!(matches!(pending, Request::CommitAnonymous { .. }));
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.stats().live_blocks, 0);
        assert!(heap.set_outer_deadline(None).is_err());
        assert_eq!(heap.alloc(16), Err(NativeHeapError::Pending));
        assert_eq!(heap.pending_request(), Some(pending));
        assert_eq!(mm.starts, [4, 5]);
    });
}

#[test]
fn query_capacity_before_failed_close_retains_commit_custody() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        heap.set_outer_deadline(Some(shared::kernel_abi::AbsoluteDeadline::new(1000, 1)))
            .unwrap();
        mm.fail_commit = true;
        let failure = unsafe {
            allocate_zeroed_reporting(heap, 16, &mut |call| {
                if matches!(decode_request(call.call() as u64, call.words()).unwrap(),
                DecodedKernelRequest::CapInvoke(cap) if cap.target == mm.invocation
                    && cap.control.operation().0 == META_OPERATION_CLOSE.0)
                {
                    Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                } else {
                    mm.execute(call)
                }
            })
        }
        .unwrap_err();
        assert_eq!(
            failure.error(),
            KernelCallError::Kernel(KernelStatus::OperationDenied)
        );
        assert!(!failure.recoverable_query_allocation(heap));
        assert!(matches!(
            heap.pending_request(),
            Some(Request::CommitAnonymous { .. })
        ));
        assert_eq!(heap.committed_bytes(), 0);
        assert!(heap.set_outer_deadline(None).is_err());
        assert_eq!(mm.starts, [4, 5]);
    });
}

#[test]
fn query_admission_cause_is_recoverable_only_after_exact_retirement() {
    for status in [
        KernelStatus::AlreadyCompleted,
        KernelStatus::DeadlineExceeded,
    ] {
        with_heap(|heap, mm, _arena| {
            unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
            let guard = handle(6, HandleType::Reply);
            heap.set_query_binding(Some((
                shared::kernel_abi::AbsoluteDeadline::new(2000, 1),
                guard,
            )))
            .unwrap();
            let layout = Layout::from_size_align(16, 1).unwrap();
            let mut calls = 0;
            let failure = unsafe {
                allocate_layout_reporting(heap, layout, &mut |call| {
                    calls += 1;
                    if let DecodedKernelRequest::CapInvoke(cap) =
                        decode_request(call.call() as u64, call.words()).unwrap()
                    {
                        if cap.target == mm.endpoint
                            && cap.control.operation()
                                == MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
                        {
                            return Err(KernelCallError::Kernel(status));
                        }
                    }
                    mm.execute(call)
                })
            }
            .unwrap_err();
            assert_eq!(
                calls, 4,
                "Clock, snapshot, refused Start, exact snapshot Close"
            );
            assert_eq!(
                failure,
                DrivenHeapError::QueryAdmission(KernelCallError::Kernel(status))
            );
            assert_eq!(failure.error(), KernelCallError::Kernel(status));
            assert_eq!(failure.exhaustion(), 0);
            assert_eq!(mm.starts, [4], "refused Commit never reached provider");
            assert_eq!(heap.pending_request(), None);
            assert!(heap.query_is_quiescent());
            assert_eq!(heap.committed_bytes(), 0);
            assert!(failure.recoverable_query_allocation(heap));
            assert!(!DrivenHeapError::Kernel(KernelCallError::Kernel(status))
                .recoverable_query_allocation(heap));
            heap.set_query_binding(None).unwrap();
            heap.set_query_binding(Some((
                shared::kernel_abi::AbsoluteDeadline::new(2000, 1),
                guard,
            )))
            .unwrap();
            let reused =
                unsafe { allocate_layout_reporting(heap, layout, &mut |call| mm.execute(call)) }
                    .unwrap();
            assert_eq!(mm.starts, [4, 6], "retired ID5 is skipped, never reused");
            assert_eq!(heap.committed_bytes(), PAGE);
            unsafe { heap.dealloc(reused) }.unwrap();
        });
    }
}

#[test]
fn pre_start_query_expiry_retires_without_close_but_epoch_mismatch_stays_pending() {
    for epoch in [1, 2] {
        with_heap(|heap, mm, _arena| {
            unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
            let guard = handle(6, HandleType::Reply);
            heap.set_query_binding(Some((
                shared::kernel_abi::AbsoluteDeadline::new(100, epoch),
                guard,
            )))
            .unwrap();
            let failure = unsafe {
                allocate_layout_reporting(
                    heap,
                    Layout::from_size_align(16, 1).unwrap(),
                    &mut |call| mm.execute(call),
                )
            }
            .unwrap_err();
            assert_eq!(mm.starts, [4]);
            assert_eq!(heap.committed_bytes(), 0);
            if epoch == 1 {
                assert_eq!(
                    failure,
                    DrivenHeapError::QueryAdmission(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded
                    ))
                );
                assert!(failure.recoverable_query_allocation(heap));
                assert!(heap.query_is_quiescent());
                heap.set_query_binding(None).unwrap();
            } else {
                assert!(matches!(
                    failure,
                    DrivenHeapError::ProgressLimit { step: 5, phase: 0 }
                ));
                assert!(!failure.recoverable_query_allocation(heap));
                assert!(
                    matches!(heap.pending_request(), Some(Request::CommitAnonymous { request, .. }) if request.raw() == 5)
                );
                assert!(heap.set_query_binding(None).is_err());
            }
        });
    }
}

#[test]
fn query_drop_frees_allocation_but_retains_committed_backing_for_reuse() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        let layout = Layout::from_size_align(PAGE, 1).unwrap();
        let pointer =
            unsafe { allocate_layout_reporting(heap, layout, &mut |call| mm.execute(call)) }
                .unwrap_or_else(|error| panic!("{:?}", error.error()));
        assert_eq!(heap.committed_bytes(), PAGE);
        let guard = handle(6, HandleType::Reply);
        heap.set_query_binding(Some((
            shared::kernel_abi::AbsoluteDeadline::new(1000, 1),
            guard,
        )))
        .unwrap();
        let calls = mm.calls;
        let starts = mm.starts.clone();
        unsafe { dealloc_and_decommit_reporting(heap, pointer, &mut |call| mm.execute(call)) }
            .unwrap_or_else(|error| panic!("{:?}", error.error()));
        assert_eq!(heap.stats().live_blocks, 0);
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(
            mm.calls, calls,
            "quiescent query Drop sends no MM operation"
        );
        assert_eq!(mm.starts, starts);
        let reused = heap.alloc_committed_layout(layout).unwrap().unwrap();
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(mm.calls, calls);
        assert_eq!(mm.starts, starts);
        unsafe { heap.dealloc(reused) }.unwrap();
    });
}

#[test]
fn query_snapshot_close_failure_never_becomes_admission_or_retries() {
    for cleanup_close in [false, true] {
        for cause in [
            KernelCallError::Kernel(KernelStatus::DeadlineExceeded),
            KernelCallError::Kernel(KernelStatus::StaleHandle),
            KernelCallError::Kernel(KernelStatus::AuditUnavailable),
            KernelCallError::NonCanonicalSuccess,
        ] {
            with_heap(|heap, mm, _arena| {
                unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
                let guard = handle(6, HandleType::Reply);
                heap.set_query_binding(Some((
                    shared::kernel_abi::AbsoluteDeadline::new(2000, 1),
                    guard,
                )))
                .unwrap();
                let before = heap.stats();
                let mut calls = 0;
                let mut closes = 0;
                let failure = unsafe {
                    allocate_layout_reporting(
                        heap,
                        Layout::from_size_align(16, 1).unwrap(),
                        &mut |call| {
                            calls += 1;
                            if let DecodedKernelRequest::CapInvoke(cap) =
                                decode_request(call.call() as u64, call.words()).unwrap()
                            {
                                if cap.target == mm.endpoint {
                                    return Err(KernelCallError::Kernel(if cleanup_close {
                                        KernelStatus::DeadlineExceeded
                                    } else {
                                        KernelStatus::AuditUnavailable
                                    }));
                                }
                                if cap.target == mm.snapshot
                                    && cap.control.operation() == META_OPERATION_CLOSE
                                {
                                    closes += 1;
                                    return Err(cause);
                                }
                            }
                            mm.execute(call)
                        },
                    )
                }
                .unwrap_err();
                assert_eq!(
                    failure,
                    DrivenHeapError::Heap(NativeHeapError::Memory(
                        NativeMemoryError::DescriptorClose(cause)
                    ))
                );
                assert_eq!(failure.error(), cause);
                assert!(!failure.recoverable_query_allocation(heap));
                assert_eq!(calls, 4);
                assert_eq!(
                    closes, 1,
                    "neither ordinary nor retirement Close may be retried by the driver"
                );
                assert_eq!(mm.starts, [4]);
                assert!(
                    matches!(heap.pending_request(), Some(Request::CommitAnonymous { request, .. }) if request.raw() == 5)
                );
                assert_eq!(heap.stats(), before);
                assert_eq!(heap.committed_bytes(), 0);
                assert!(heap.set_query_binding(None).is_err());
            });
        }
    }
}

#[test]
fn query_refusal_at_poll64_gets_only_its_snapshot_close_as_call65() {
    with_heap(|heap, mm, _arena| {
        unsafe { finish_pending_reporting(heap, &mut |call| mm.execute(call)) }.unwrap();
        let guard = handle(6, HandleType::Reply);
        heap.set_query_binding(Some((
            shared::kernel_abi::AbsoluteDeadline::new(2000, 1),
            guard,
        )))
        .unwrap();
        let mut calls = 0;
        let mut start_attempts = 0;
        let mut closes = 0;
        let failure = unsafe {
            allocate_layout_reporting(heap, Layout::from_size_align(16, 1).unwrap(), &mut |call| {
                calls += 1;
                if let DecodedKernelRequest::CapInvoke(cap) =
                    decode_request(call.call() as u64, call.words()).unwrap()
                {
                    if calls == 1 && cap.target == mm.clock {
                        return Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable));
                    }
                    if cap.target == mm.endpoint {
                        start_attempts += 1;
                        return Err(KernelCallError::Kernel(if calls == 64 {
                            KernelStatus::DeadlineExceeded
                        } else {
                            KernelStatus::AuditUnavailable
                        }));
                    }
                    if cap.target == mm.snapshot && cap.control.operation() == META_OPERATION_CLOSE
                    {
                        closes += 1;
                    }
                }
                mm.execute(call)
            })
        }
        .unwrap_err();
        assert_eq!(
            failure,
            DrivenHeapError::QueryAdmission(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded
            ))
        );
        assert_eq!(calls, 65);
        assert_eq!(start_attempts, 16);
        assert_eq!(closes, 16);
        assert_eq!(mm.starts, [4], "canonical refusals publish no MM request");
        assert!(heap.query_is_quiescent());
        assert_eq!(heap.committed_bytes(), 0);
    });
}
