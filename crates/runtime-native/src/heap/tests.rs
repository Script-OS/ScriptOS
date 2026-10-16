extern crate std;
use super::*;
use crate::memory::tests::{client, FakeMm};
use shared::kernel_abi::{decode_request, AbsoluteDeadline, DecodedKernelRequest, KernelStatus};
use shared::memory_service::MmSystemMemoryProviderStatus as Status;
use std::alloc::Layout;
use std::vec::Vec;

fn with_heap(pages: usize, run: impl FnOnce(&mut NativeHeap<'_>, &mut FakeMm)) {
    // NativeHeap keeps its original 64KiB MM reservation alignment independently of PAGE.
    const ALIGNMENT: usize = 1 << 16;
    let mut bytes = std::vec![0u8; pages * PAGE + ALIGNMENT - 1];
    let offset = (ALIGNMENT - bytes.as_ptr() as usize % ALIGNMENT) % ALIGNMENT;
    let base = unsafe { bytes.as_mut_ptr().add(offset) };
    let mut control: Vec<_> = (0..pages).map(|_| Page::EMPTY).collect();
    let mut heap = unsafe {
        NativeHeap::new(
            client(),
            &mut control,
            Owner {
                thread: 7,
                epoch: 3,
            },
            0x9911,
        )
    }
    .unwrap();
    let mut mm = FakeMm::new(base as u64);
    run(&mut heap, &mut mm);
}

fn drive(heap: &mut NativeHeap<'_>, mm: &mut FakeMm) -> Progress {
    for _ in 0..100 {
        let result = unsafe { heap.poll_with(&mut |call| mm.execute(call)) };
        if let Ok(done @ Progress::Completed { .. }) = result {
            return done;
        }
        assert!(
            !matches!(result, Err(Error::Memory(MemoryError::Poisoned))),
            "{result:?}"
        );
    }
    panic!("did not complete");
}

#[test]
fn bulk_window_keeps_one_stream_for_late_success_and_closed_transport_replay() {
    for cancelled in [false, true] {
        with_heap(2, |heap, mm| {
            let profile = BulkBufferProfileKey::new(2).unwrap();
            assert_eq!(heap.acquire_bulk_window(profile), Err(Error::WrongPhase));
            drive(heap, mm); // original Reserve id 2
            assert_eq!(heap.alloc(16), Err(Error::Pending));
            assert_eq!(heap.acquire_bulk_window(profile), Err(Error::WrongPhase));
            drive(heap, mm); // original Commit id 3
            let pointer = heap.alloc(16).unwrap();
            unsafe { pointer.as_ptr().write_bytes(0x73, 16) };
            let stats = heap.stats();
            let committed = heap.committed_bytes();
            heap.acquire_bulk_window(profile).unwrap();
            let request = heap.pending_request().unwrap();
            assert_eq!(request.request_id().raw(), 4);
            assert_eq!(
                heap.acquire_bulk_window(profile),
                Err(Error::Memory(MemoryError::Busy))
            );
            mm.timeouts = 1;
            if cancelled {
                mm.responses.push_back(Err(KernelStatus::Cancelled));
            }
            let progress = drive(heap, mm);
            assert!(matches!(progress, Progress::Completed {
            request: Request::AcquireBulkBufferWindow { profile_key, .. },
            reply: Reply::BulkBufferWindow { length: 65536, .. },
        } if profile_key == profile));
            let bulk_starts: Vec<_> = mm
                .starts
                .iter()
                .filter(|r| r.operation() == request.operation())
                .collect();
            assert_eq!(bulk_starts.len(), if cancelled { 2 } else { 1 });
            assert!(bulk_starts.iter().all(|r| **r == request));
            assert!(mm.cancellations != 0);
            assert_eq!(heap.stats(), stats);
            assert_eq!(heap.committed_bytes(), committed);
            assert_eq!(unsafe { pointer.as_ptr().read() }, 0x73);
            unsafe { heap.dealloc(pointer) }.unwrap();
            heap.decommit(0, 1).unwrap();
            assert_eq!(heap.pending_request().unwrap().request_id().raw(), 5);
            drive(heap, mm);
        });
    }
}

#[test]
fn source_factory_uses_the_guarded_heap_stream_and_preserves_live_allocations() {
    use crate::memory::tests::handle;
    use shared::kernel_abi::HandleType;
    use shared::memory_service::{MmSourceFactoryRequest as Source, MmSourceFactoryState as State};

    with_heap(2, |heap, mm| {
        let begin = |request| Source::Begin {
            request,
            byte_length: 4097,
            binding: handle(HandleType::Buffer),
        };
        assert_eq!(heap.begin_source_factory(begin), Err(Error::WrongPhase));
        drive(heap, mm); // Reserve 2
        assert_eq!(heap.alloc(32), Err(Error::Pending));
        assert_eq!(heap.begin_source_factory(begin), Err(Error::WrongPhase));
        drive(heap, mm); // Commit 3
        let pointer = heap.alloc(32).unwrap();
        unsafe { pointer.as_ptr().write_bytes(0x64, 32) };
        let stats = heap.stats();
        let committed = heap.committed_bytes();
        // Rejected unguarded admission consumes neither the stream ID nor heap state.
        assert_eq!(
            heap.begin_source_factory(begin),
            Err(Error::Memory(MemoryError::InvalidRequest))
        );
        let guard = handle(HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        heap.begin_source_factory(begin).unwrap();
        assert_eq!(heap.pending_request().unwrap().request_id().raw(), 4);
        assert_eq!(
            heap.begin_source_factory(begin),
            Err(Error::Memory(MemoryError::Busy))
        );
        mm.timeouts = 1;
        let Progress::Completed {
            reply:
                Reply::SourceFactory {
                    operation,
                    state: State::Building,
                    source: None,
                },
            ..
        } = drive(heap, mm)
        else {
            panic!("Source Begin completion")
        };
        assert_eq!(operation, 17);
        assert_ne!(mm.cancellations, 0);
        heap.begin_source_factory(|request| Source::Write {
            request,
            operation,
            page_index: 1,
            buffer_offset: 4096,
            buffer: handle(HandleType::Buffer),
        })
        .unwrap();
        assert_eq!(heap.pending_request().unwrap().request_id().raw(), 5);
        assert!(matches!(
            drive(heap, mm),
            Progress::Completed {
                reply: Reply::SourceFactory {
                    operation: 17,
                    state: State::Building,
                    source: None
                },
                ..
            }
        ));
        heap.begin_source_factory(|request| Source::Seal { request, operation })
            .unwrap();
        assert_eq!(heap.pending_request().unwrap().request_id().raw(), 6);
        assert!(matches!(drive(heap, mm), Progress::Completed {
            reply: Reply::SourceFactory { operation: 17, state: State::Sealed, source: Some(source) }, ..
        } if source == handle(HandleType::Source)));
        assert_eq!(heap.stats(), stats);
        assert_eq!(heap.committed_bytes(), committed);
        assert_eq!(unsafe { pointer.as_ptr().read() }, 0x64);
        assert_eq!(
            mm.starts
                .iter()
                .map(|r| r.request_id().raw())
                .collect::<Vec<_>>(),
            [2, 3, 4, 5, 6]
        );
        assert_eq!(mm.source_closes, 0);
        heap.set_query_binding(None).unwrap();
        mm.query_guard = None;
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        assert_eq!(heap.pending_request().unwrap().request_id().raw(), 7);
        drive(heap, mm);
    });
}

#[test]
fn real_frontend_reserves_commits_on_demand_decommits_and_releases() {
    with_heap(3, |heap, mm| {
        assert_eq!(heap.alloc(16), Err(Error::WrongPhase));
        drive(heap, mm);
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        assert_eq!(heap.committed_bytes(), 0);
        drive(heap, mm);
        let pointer = heap.alloc(16).unwrap();
        unsafe { pointer.as_ptr().write_bytes(0x73, 16) };
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(heap.release(), Err(Error::Allocator(mem::Error::NotEmpty)));
        assert_eq!(
            heap.decommit(0, 1),
            Err(Error::Allocator(mem::Error::NotEmpty))
        );
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        assert_eq!(heap.committed_bytes(), PAGE);
        drive(heap, mm);
        assert_eq!(heap.committed_bytes(), 0);
        heap.release().unwrap();
        assert!(!heap.is_released());
        drive(heap, mm);
        assert!(heap.is_released());
        assert_eq!(heap.alloc(16), Err(Error::WrongPhase));
        assert_eq!(
            mm.starts
                .iter()
                .map(|r| r.request_id().raw())
                .collect::<Vec<_>>(),
            [2, 3, 4, 5]
        );
        assert!(
            matches!(mm.starts[0], Request::ReserveAnonymous { spec, .. }
            if spec.page_count() == (3 * PAGE / 4096) as u32 && spec.alignment_log2() == 16)
        );
        assert!(
            matches!(mm.starts[1], Request::CommitAnonymous { range, .. }
            if range.base_page() == 0 && range.page_count() == (PAGE / 4096) as u64)
        );
    });
}

#[test]
fn layout_allocation_commits_aligned_capacity_and_keeps_requested_stats() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        let layout = Layout::from_size_align(48, 32).unwrap();
        assert_eq!(heap.alloc_layout(layout), Err(Error::Pending));
        let before = heap.stats();
        assert_eq!(before.requested_bytes, 0);
        drive(heap, mm);

        let pointer = heap.alloc_layout(layout).expect("aligned allocation");
        assert_eq!((pointer.as_ptr() as usize) % 32, 0);
        assert_eq!(heap.stats().requested_bytes, 48);
        assert_eq!(heap.stats().allocated_bytes, 64);
        unsafe { heap.dealloc(pointer) }.unwrap();
    });
}

#[test]
fn unsupported_layout_is_rejected_before_commit_without_stats_or_pending_change() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        let before = heap.stats();
        let pending = heap.pending_request();
        let layout = Layout::from_size_align(16, PAGE * 2).unwrap();
        assert_eq!(
            heap.alloc_layout(layout),
            Err(Error::Allocator(mem::Error::InvalidSize))
        );
        assert_eq!(heap.stats(), before);
        assert_eq!(heap.pending_request(), pending);
    });
}

#[test]
fn unknown_decommit_keeps_charge_and_quarantine_until_exact_same_request_completes() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(32), Err(Error::Pending));
        drive(heap, mm);
        let pointer = heap.alloc(32).unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        let request = heap.pending_request().unwrap();
        mm.timeouts = 1;
        mm.responses.extend([
            Err(KernelStatus::Cancelled),
            Ok(Status::Unavailable),
            Ok(Status::Pending),
        ]);
        let previous_closes = mm.invocation_closes;
        while mm.invocation_closes < previous_closes + 3 {
            let _ = unsafe { heap.poll_with(&mut |call| mm.execute(call)) };
            assert_eq!(heap.committed_bytes(), PAGE);
            assert_eq!(heap.alloc(32), Err(Error::Pending));
            assert!(heap.release().is_err());
            assert_eq!(heap.pending_request(), Some(request));
        }
        drive(heap, mm);
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(&mm.starts[2..], &[request; 4]);
    });
}

#[test]
fn definitive_rejection_restores_empty_page_but_close_failure_does_not() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(32), Err(Error::Pending));
        drive(heap, mm);
        let pointer = heap.alloc(32).unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 1).unwrap();
        mm.responses.push_back(Ok(Status::CapacityExceeded));
        mm.invocation_close_failures = 2;
        while mm.invocation_close_failures != 0 {
            let _ = unsafe { heap.poll_with(&mut |call| mm.execute(call)) };
            assert_eq!(heap.alloc(32), Err(Error::Pending));
            assert_eq!(heap.committed_bytes(), PAGE);
        }
        assert!(matches!(
            drive(heap, mm),
            Progress::Completed {
                reply: Reply::Failed(Status::CapacityExceeded),
                ..
            }
        ));
        assert!(heap.alloc(32).is_ok());
    });
}

#[test]
fn commit_rejection_does_not_expose_pages_and_success_does_not_allocate_unrelated_pages() {
    with_heap(4, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(2 * PAGE), Err(Error::Pending));
        mm.responses.push_back(Ok(Status::CapacityExceeded));
        drive(heap, mm);
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.alloc(2 * PAGE), Err(Error::Pending));
        drive(heap, mm);
        assert_eq!(heap.committed_bytes(), 2 * PAGE);
        let pointer = heap.alloc(2 * PAGE).unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        heap.decommit(0, 2).unwrap();
        drive(heap, mm);
        heap.release().unwrap();
        drive(heap, mm);
    });
}

#[test]
fn rejected_commit_with_a_different_local_selector_keeps_backing_quarantined() {
    with_heap(2, |heap, mm| {
        drive(heap, mm);
        heap.set_outer_deadline(Some(AbsoluteDeadline::new(2000, 1)))
            .unwrap();
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let original = heap.pending_request().unwrap();
        let core = heap.active().unwrap();
        let old = core.pending_change().unwrap();
        // The fake has not started MM yet. Deliberately violate the runtime's local selector
        // invariant to verify that a decoded refusal cannot release a different quarantine.
        unsafe { core.abort_backing_change(old) }.unwrap();
        let different = core.prepare_commit(1, 1).unwrap();
        mm.responses.push_back(Ok(Status::CapacityExceeded));
        let mut rejected = false;
        for _ in 0..10 {
            if unsafe { heap.poll_with(&mut |call| mm.execute(call)) } == Err(Error::WrongPhase) {
                rejected = true;
                break;
            }
        }
        assert!(rejected);
        assert_eq!(mm.starts.last(), Some(&original));
        assert_eq!(heap.pending_request(), None);
        assert_eq!(heap.active().unwrap().pending_change(), Some(different));
        assert!(!heap.query_is_quiescent());
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.stats().live_blocks, 0);
    });
}

#[test]
fn frontend_reuses_one_bounded_pending_record_beyond_mm_journal_capacity() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        for _ in 0..130 {
            assert_eq!(heap.alloc(32), Err(Error::Pending));
            drive(heap, mm);
            let pointer = heap.alloc(32).unwrap();
            unsafe { heap.dealloc(pointer) }.unwrap();
            heap.decommit(0, 1).unwrap();
            drive(heap, mm);
        }
        heap.release().unwrap();
        drive(heap, mm);
        assert_eq!(mm.starts.len(), 262);
        assert_eq!(mm.invocation_closes, 262);
        assert_eq!(heap.stats().live_blocks, 0);
        assert!(heap.is_released());
    });
}

#[test]
fn frontend_control_storage_is_bounded_and_no_page_array_lives_inside_it() {
    std::println!(
        "Heap={} NativeHeap={} AnonymousMemory={} Page={}",
        core::mem::size_of::<Heap<'static>>(),
        core::mem::size_of::<NativeHeap<'static>>(),
        core::mem::size_of::<AnonymousMemory>(),
        core::mem::size_of::<Page>()
    );
    assert!(core::mem::size_of::<NativeHeap<'static>>() < 2048);
    assert!(core::mem::size_of::<AnonymousMemory>() < 512);
}

fn poll_heap_exactly(heap: &mut NativeHeap<'_>, mm: &mut FakeMm, count: usize) {
    for _ in 0..count {
        let before = mm.calls;
        let _ = unsafe { heap.poll_with(&mut |call| mm.execute(call)) };
        assert_eq!(
            mm.calls,
            before + 1,
            "each heap poll must execute one TrapCall"
        );
    }
}

#[test]
fn terminal_close_success_finishes_exact_commit_and_allows_only_committed_allocations() {
    with_heap(1, |heap, mm| {
        drive(heap, mm); // Complete the initial Reserve.
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        let calls_before = mm.calls;
        mm.take_would_block = 29;
        poll_heap_exactly(heap, mm, 64);
        assert_eq!(mm.calls, calls_before + 64);

        let completed = unsafe { heap.finish_terminal_with(&mut |call| mm.execute(call)) };
        assert!(matches!(
            completed,
            Some(Ok(Progress::Completed {
                request: got,
                reply: Reply::Committed { .. },
            })) if got == request
        ));
        assert_eq!(mm.calls, calls_before + 65);
        assert_eq!(heap.pending_request(), None);
        assert_eq!(heap.committed_bytes(), PAGE);

        let after_close = mm.calls;
        let second = heap
            .alloc_committed_layout(Layout::from_size_align(16, 1).unwrap())
            .expect("existing committed page lookup")
            .expect("existing committed page supplies this allocation");
        assert_eq!(
            mm.calls, after_close,
            "committed allocation starts no MM request"
        );
        assert_eq!(mm.starts.len(), 2); // Reserve plus this exact Commit.
        unsafe { heap.dealloc(second) }.unwrap();
    });
}

#[test]
fn terminal_close_failure_keeps_exact_commit_and_does_not_finish_or_replay() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        let calls_before = mm.calls;
        mm.take_would_block = 29;
        poll_heap_exactly(heap, mm, 64);
        mm.invocation_close_failures = 1;

        let result = unsafe { heap.finish_terminal_with(&mut |call| mm.execute(call)) };
        assert!(matches!(
            result,
            Some(Err(Error::Memory(crate::memory::Error::Kernel(
                KernelCallError::Kernel(KernelStatus::AuditUnavailable)
            ))))
        ));
        assert_eq!(mm.calls, calls_before + 65);
        assert_eq!(heap.pending_request(), Some(request));
        assert_eq!(heap.committed_bytes(), 0);
        assert!(heap.active().unwrap().pending_change().is_some());
        assert_eq!(mm.starts.len(), 2);
    });
}

#[test]
fn terminal_close_capacity_reply_aborts_the_real_pending_backing_change() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        mm.take_would_block = 29;
        mm.responses.push_back(Ok(Status::CapacityExceeded));
        poll_heap_exactly(heap, mm, 64);

        let completed = unsafe { heap.finish_terminal_with(&mut |call| mm.execute(call)) };
        assert!(matches!(
            completed,
            Some(Ok(Progress::Completed {
                request: got,
                reply: Reply::Failed(Status::CapacityExceeded),
            })) if got == request
        ));
        assert_eq!(heap.pending_request(), None);
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.stats().requested_bytes, 0);
        assert!(heap.active().unwrap().pending_change().is_none());
        assert_eq!(mm.starts.len(), 2);
    });
}

#[test]
fn pending_terminal_reply_gets_no_sixty_fifth_close() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        let calls_before = mm.calls;
        let closes_before = mm.invocation_closes;
        mm.take_would_block = 29;
        mm.responses.push_back(Ok(Status::Pending));
        poll_heap_exactly(heap, mm, 64);
        assert_eq!(heap.pending_request(), Some(request));
        let at_limit = mm.calls;
        assert_eq!(at_limit, calls_before + 64);
        assert_eq!(
            unsafe { heap.finish_terminal_with(&mut |call| mm.execute(call)) },
            None
        );
        assert_eq!(mm.calls, at_limit);
        assert_eq!(mm.invocation_closes, closes_before);
        assert_eq!(mm.starts.len(), 2);
        assert_eq!(heap.committed_bytes(), 0);
    });
}

#[test]
fn expired_outer_end_preserves_prepared_commit_and_does_not_start_mm() {
    with_heap(1, |heap, mm| {
        drive(heap, mm); // Initial Reserve is definitively complete.
        let end = AbsoluteDeadline::new(1000, 1);
        heap.set_outer_deadline(Some(end)).unwrap();
        let before = heap.stats();
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        assert!(heap.active().unwrap().pending_change().is_some());

        mm.clock_ticks = end.ticks;
        let calls_before = mm.calls;
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Err(Error::Memory(crate::memory::Error::Kernel(
                KernelCallError::Kernel(KernelStatus::DeadlineExceeded)
            )))
        );
        assert_eq!(mm.calls, calls_before + 1);
        assert_eq!(
            mm.starts.len(),
            1,
            "only the original Reserve reached Start"
        );
        assert_eq!(
            mm.snapshot_count, 0,
            "expired Commit never snapshots a descriptor"
        );
        assert_eq!(heap.pending_request(), Some(request));
        assert!(heap.active().unwrap().pending_change().is_some());
        assert_eq!(heap.committed_bytes(), 0);
        assert_eq!(heap.stats(), before);
        assert_eq!(
            heap.set_outer_deadline(None),
            Err(Error::Memory(crate::memory::Error::Busy))
        );
    });
}

#[test]
fn exact_guarded_commit_retirement_preserves_change_until_snapshot_close() {
    with_heap(1, |heap, mm| {
        drive(heap, mm); // Reserve request 2.
        let guard = crate::memory::tests::handle(shared::kernel_abi::HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        mm.query_cancelled = true;
        assert_eq!(heap.alloc(PAGE), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        assert!(matches!(request, Request::CommitAnonymous { request: id, .. } if id.raw() == 3));
        let stats = heap.stats();
        let wrong = match request {
            Request::CommitAnonymous {
                request,
                reservation,
                ..
            } => Request::CommitAnonymous {
                request,
                reservation,
                range: shared::memory_service::MmAnonymousPageRange::new(0, 1).unwrap(),
            },
            _ => unreachable!(),
        };
        let calls_before_mismatch = mm.calls;
        assert_eq!(
            unsafe { heap.retire_unstarted_query_with(wrong, &mut |call| mm.execute(call)) },
            Ok(false)
        );
        assert_eq!(mm.calls, calls_before_mismatch);
        assert_eq!(heap.pending_request(), Some(request));
        assert!(heap.active().unwrap().pending_change().is_some());

        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        ); // Clock.
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        ); // Snapshot.
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Err(Error::Memory(crate::memory::Error::Kernel(
                KernelCallError::Kernel(KernelStatus::AlreadyCompleted)
            )))
        );
        assert_eq!(mm.starts.last(), Some(&request));
        assert_eq!(heap.pending_request(), Some(request));
        assert!(heap.active().unwrap().pending_change().is_some());

        mm.descriptor_close_failures = 1;
        assert_eq!(
            unsafe { heap.retire_unstarted_query_with(request, &mut |call| mm.execute(call)) },
            Err(Error::Memory(crate::memory::Error::DescriptorClose(
                KernelCallError::Kernel(KernelStatus::AuditUnavailable)
            )))
        );
        assert_eq!(heap.pending_request(), Some(request));
        assert!(heap.active().unwrap().pending_change().is_some());
        assert_eq!(heap.stats(), stats);
        assert_eq!(heap.committed_bytes(), 0);

        assert_eq!(
            unsafe { heap.retire_unstarted_query_with(request, &mut |call| mm.execute(call)) },
            Ok(true)
        );
        assert_eq!(heap.pending_request(), None);
        assert!(heap.active().unwrap().pending_change().is_none());
        assert_eq!(heap.stats(), stats);
        assert_eq!(heap.committed_bytes(), 0);
    });
}

#[test]
fn successful_start_history_survives_pending_reply_and_later_refused_start() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        let guard = crate::memory::tests::handle(shared::kernel_abi::HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        assert_eq!(heap.alloc(PAGE), Err(Error::Pending));
        let request = heap.pending_request().unwrap();
        mm.responses.push_back(Ok(Status::Pending));

        let mut starts = 0usize;
        let mut refused = false;
        for _ in 0..64 {
            let result = unsafe {
                heap.poll_with(&mut |call| {
                    if matches!(decode_request(call.call() as u64, call.words()).unwrap(),
                        DecodedKernelRequest::CapInvoke(cap) if cap.target.decode().is_some_and(|parts|
                            parts.kind == shared::kernel_abi::HandleType::Endpoint))
                    {
                        starts += 1;
                        if starts == 2 { mm.start_failures = 1; }
                    }
                    mm.execute(call)
                })
            };
            if result
                == Err(Error::Memory(crate::memory::Error::Kernel(
                    KernelCallError::Kernel(KernelStatus::DeadlineExceeded),
                )))
            {
                refused = true;
                break;
            }
        }
        assert!(refused);
        assert_eq!(starts, 2);
        assert_eq!(mm.starts.get(1..), Some(&[request, request][..]));
        let calls = mm.calls;
        assert_eq!(
            unsafe { heap.retire_unstarted_query_with(request, &mut |call| mm.execute(call)) },
            Ok(false),
            "an earlier successful Start stays sticky after Pending and Close"
        );
        assert_eq!(mm.calls, calls);
        assert_eq!(heap.pending_request(), Some(request));
        assert!(heap.active().unwrap().pending_change().is_some());
        assert_eq!(heap.committed_bytes(), 0);

        assert!(
            matches!(drive(heap, mm), Progress::Completed { request: got, .. } if got == request)
        );
        assert_eq!(mm.starts.get(1..), Some(&[request, request, request][..]));
        assert_eq!(heap.committed_bytes(), PAGE);
    });
}

#[test]
fn local_range_action_or_reservation_mismatch_preserves_both_owners_before_close() {
    for mismatch in 0..3 {
        with_heap(4, |heap, mm| {
            drive(heap, mm);
            assert_eq!(heap.alloc(PAGE), Err(Error::Pending));
            drive(heap, mm); // One committed empty page, no live allocation.
            let guard = crate::memory::tests::handle(shared::kernel_abi::HandleType::Reply);
            heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
                .unwrap();
            mm.query_guard = Some(guard);
            assert_eq!(heap.alloc(2 * PAGE), Err(Error::Pending));
            let request = heap.pending_request().unwrap();
            if mismatch == 2 {
                heap.reservation = Some(VirtualLayoutReservationId::new(9, 9).unwrap());
            } else {
                let core = heap.active().unwrap();
                let original = core.pending_change().unwrap();
                // No Start has run; deliberately corrupt only the local selector invariant.
                unsafe { core.abort_backing_change(original) }.unwrap();
                if mismatch == 0 {
                    core.prepare_commit(3, 1).unwrap();
                } else {
                    core.prepare_decommit(0, 1).unwrap();
                }
            }
            let local = heap.active().unwrap().pending_change();
            let stats = heap.stats();
            let calls = mm.calls;
            assert_eq!(
                unsafe { heap.retire_unstarted_query_with(request, &mut |call| mm.execute(call)) },
                Err(Error::WrongPhase)
            );
            assert_eq!(heap.pending_request(), Some(request));
            assert_eq!(heap.active().unwrap().pending_change(), local);
            assert_eq!(heap.stats(), stats);
            assert_eq!(
                mm.calls, calls,
                "mismatch must not consume either owner or close a handle"
            );
        });
    }
}

#[test]
fn retired_query_decommit_keeps_committed_page_owned_and_reusable() {
    with_heap(1, |heap, mm| {
        drive(heap, mm);
        let layout = Layout::from_size_align(PAGE, 1).unwrap();
        assert_eq!(heap.alloc_layout(layout), Err(Error::Pending));
        drive(heap, mm);
        let pointer = heap.alloc_layout(layout).unwrap();
        unsafe { heap.dealloc(pointer) }.unwrap();
        let guard = crate::memory::tests::handle(shared::kernel_abi::HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        mm.query_cancelled = true;
        heap.decommit(0, 1).unwrap();
        let request = heap.pending_request().unwrap();
        assert!(matches!(request, Request::DecommitAnonymous { .. }));
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        );
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        );
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Err(Error::Memory(crate::memory::Error::Kernel(
                KernelCallError::Kernel(KernelStatus::AlreadyCompleted)
            )))
        );
        assert_eq!(
            unsafe { heap.retire_unstarted_query_with(request, &mut |call| mm.execute(call)) },
            Ok(true)
        );
        assert_eq!(heap.pending_request(), None);
        assert!(heap.active().unwrap().pending_change().is_none());
        assert_eq!(heap.committed_bytes(), PAGE, "no Decommit reached MM");
        let calls = mm.calls;
        let reused = heap.alloc_committed_layout(layout).unwrap().unwrap();
        assert_eq!(heap.committed_bytes(), PAGE);
        assert_eq!(mm.calls, calls);
        unsafe { heap.dealloc(reused) }.unwrap();
    });
}

#[test]
fn ordinary_cleanup_uses_owned_failure_and_never_restarts_move() {
    use crate::memory::tests::handle;
    use shared::{
        kernel_abi::HandleType,
        memory_service::{MmOrdinaryPhase, MmOrdinaryRequest},
    };
    with_heap(2, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        drive(heap, mm);
        let pointer = heap.alloc(16).unwrap();
        let stats = heap.stats();
        let guard = handle(HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        heap.begin_ordinary(|request| MmOrdinaryRequest::Begin {
            request,
            launch: 7,
            phase: MmOrdinaryPhase::SourceMove,
            offset: 0,
            length: 0,
            control: handle(HandleType::Buffer),
            input: None,
            source: Some(handle(HandleType::Source)),
        })
        .unwrap();
        let request = heap.pending_request().unwrap();
        let calls = mm.calls;
        assert_eq!(
            unsafe { heap.finish_ordinary_failure_with(&mut |call| mm.execute(call)) },
            None
        );
        assert_eq!(mm.calls, calls);
        mm.responses.push_back(Err(KernelStatus::Cancelled));
        let mut uncertain = false;
        for _ in 0..32 {
            if matches!(
                unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
                Err(Error::Memory(MemoryError::Protocol(_)))
            ) {
                uncertain = true;
                break;
            }
        }
        assert!(uncertain);
        assert!(!unsafe {
            heap.retire_unstarted_ordinary_with(request, &mut |call| mm.execute(call))
        }
        .unwrap());
        let started = mm.starts.len();
        let closes = mm.invocation_closes;
        assert_eq!(
            unsafe { heap.finish_ordinary_failure_with(&mut |call| mm.execute(call)) },
            Some(Err(Error::Memory(MemoryError::Poisoned)))
        );
        assert_eq!(mm.starts.len(), started);
        assert_eq!(mm.invocation_closes, closes + 1);
        assert_eq!(mm.source_closes, 0);
        assert_eq!(heap.pending_request(), Some(request));
        assert_eq!(heap.stats(), stats);
        unsafe { heap.dealloc(pointer) }.unwrap();
    });
}

#[test]
fn ordinary_never_started_retirement_requires_exact_request_and_snapshot_close() {
    use crate::memory::tests::handle;
    use shared::{
        kernel_abi::HandleType,
        memory_service::{MmOrdinaryPhase, MmOrdinaryRequest},
    };
    with_heap(2, |heap, mm| {
        drive(heap, mm);
        assert_eq!(heap.alloc(16), Err(Error::Pending));
        drive(heap, mm);
        let guard = handle(HandleType::Reply);
        heap.set_query_binding(Some((AbsoluteDeadline::new(2000, 1), guard)))
            .unwrap();
        mm.query_guard = Some(guard);
        heap.begin_ordinary(|request| MmOrdinaryRequest::Begin {
            request,
            launch: 7,
            phase: MmOrdinaryPhase::CatalogChunk,
            offset: 0,
            length: 8,
            control: handle(HandleType::Buffer),
            input: Some(RawHandle::new(27, 1, HandleType::Buffer).unwrap()),
            source: None,
        })
        .unwrap();
        let request = heap.pending_request().unwrap();
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        );
        assert_eq!(
            unsafe { heap.poll_with(&mut |call| mm.execute(call)) },
            Ok(Progress::Pending)
        ); // actual Snapshot, no Start
        let wrong = Request::Ordinary(MmOrdinaryRequest::Cancel {
            request: request.request_id(),
            launch: 7,
        });
        let calls = mm.calls;
        assert!(!unsafe {
            heap.retire_unstarted_ordinary_with(wrong, &mut |call| mm.execute(call))
        }
        .unwrap());
        assert_eq!(mm.calls, calls);
        let previous_closes = mm.descriptor_closes;
        mm.descriptor_close_failures = 1;
        assert!(unsafe {
            heap.retire_unstarted_ordinary_with(request, &mut |call| mm.execute(call))
        }
        .is_err());
        assert_eq!(heap.pending_request(), Some(request));
        assert!(unsafe {
            heap.retire_unstarted_ordinary_with(request, &mut |call| mm.execute(call))
        }
        .unwrap());
        assert_eq!(heap.pending_request(), None);
        assert_eq!(mm.descriptor_closes, previous_closes + 1);
        assert!(mm.starts.iter().all(|r| !matches!(r, Request::Ordinary(_))));
        heap.set_query_binding(None).unwrap();
        heap.begin_ordinary(|id| {
            assert_eq!(id.raw(), request.request_id().raw() + 1);
            MmOrdinaryRequest::Query {
                request: id,
                launch: 7,
            }
        })
        .unwrap();
    });
}
