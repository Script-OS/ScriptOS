//! Fixed workload, host-only payload/latency baseline; no MM accounting claim.
mod support;
use mem::{Error, MAX_CLASS, PAGE, SIZE_CLASSES};
use std::{ptr::NonNull, time::Instant};
use support::with_heap;

fn capacity(size: usize) -> usize {
    SIZE_CLASSES
        .iter()
        .copied()
        .map(usize::from)
        .find(|&n| n >= size)
        .unwrap_or(size.div_ceil(PAGE) * PAGE)
}

#[test]
fn large_reuse_splits_whole_ranges_and_accounts_actual_capacity() {
    with_heap(4, |heap, _| {
        let large = heap.alloc(2 * PAGE + 1).unwrap();
        let peak = heap.stats();
        assert_eq!(peak.requested_bytes, 2 * PAGE + 1);
        assert_eq!(peak.allocated_bytes, 3 * PAGE);
        unsafe { heap.dealloc(large) }.unwrap();
        let first = heap.alloc(PAGE + 1).unwrap();
        let next = heap.alloc(PAGE).unwrap();
        assert_eq!(first, large);
        assert_eq!(next.as_ptr() as usize, first.as_ptr() as usize + 2 * PAGE);
        let small = heap.alloc(17).unwrap();
        assert_eq!(heap.stats().allocated_bytes, 3 * PAGE + 32);
        assert_eq!(heap.stats().requested_bytes, 2 * PAGE + 18);
        let before = heap.stats();
        assert_eq!(heap.alloc(PAGE), Err(Error::Exhausted));
        assert_eq!(heap.stats(), before);
        for p in [first, next, small] {
            unsafe { heap.dealloc(p) }.unwrap();
        }
        assert_eq!(heap.remaining(), 4 * PAGE);
        assert_eq!(heap.stats().allocated_bytes, 0);
        assert_eq!(heap.stats().peak_allocated_bytes, 3 * PAGE + 32);
    });
}

struct Block {
    ptr: NonNull<u8>,
    requested: usize,
    allocated: usize,
    byte: u8,
}

#[test]
fn fixed_workload_checks_shadow_and_reports_host_tail_latency() {
    eprintln!(
        "H2 control_bytes_per_page={} heap_control_bytes={}",
        core::mem::size_of::<mem::Page>(),
        core::mem::size_of::<mem::Heap<'_>>()
    );
    for pages in [4, 32] {
        with_heap(pages, |heap, _| {
            let mut live: Vec<Block> = Vec::new();
            let mut alloc_times = Vec::new();
            let mut free_times = Vec::new();
            let mut failed = 0;
            let mut successful = 0;
            let mut peak_requested = 0;
            let mut peak_allocated = 0;
            let mut peak_waste = 0;
            let mut peak_ratio = 0.0f64;
            let mut seed = 0x5eed_1234u64;
            let mut next = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                seed
            };
            for step in 0..2000 {
                // Draw every command field regardless of allocation outcome.
                let free = next() % 100 < 43;
                let choice = next();
                let size = if choice % 5 == 0 {
                    1025 + next() as usize % 8192
                } else {
                    1 + next() as usize % 1024
                };
                let victim = next() as usize;
                if free {
                    if !live.is_empty() {
                        let block = live.swap_remove(victim % live.len());
                        assert!(unsafe {
                            std::slice::from_raw_parts(block.ptr.as_ptr(), block.requested)
                        }
                        .iter()
                        .all(|&b| b == block.byte));
                        let start = Instant::now();
                        let result = unsafe { heap.dealloc(block.ptr) };
                        free_times.push(start.elapsed().as_nanos());
                        result.unwrap();
                    }
                } else {
                    let before = heap.stats();
                    let start = Instant::now();
                    let result = heap.alloc(size);
                    alloc_times.push(start.elapsed().as_nanos());
                    match result {
                        Ok(ptr) => {
                            successful += 1;
                            let byte = (step as u8).wrapping_mul(37).wrapping_add(0x31);
                            unsafe { ptr.as_ptr().write_bytes(byte, size) };
                            live.push(Block {
                                ptr,
                                requested: size,
                                allocated: capacity(size),
                                byte,
                            });
                        }
                        Err(Error::Exhausted) => {
                            failed += 1;
                            assert_eq!(heap.stats(), before);
                        }
                        Err(error) => panic!("unexpected allocation failure: {error:?}"),
                    }
                }
                let requested = live.iter().map(|b| b.requested).sum::<usize>();
                let allocated = live.iter().map(|b| b.allocated).sum::<usize>();
                peak_requested = peak_requested.max(requested);
                peak_allocated = peak_allocated.max(allocated);
                peak_waste = peak_waste.max(allocated - requested);
                if allocated != 0 {
                    peak_ratio = peak_ratio.max((allocated - requested) as f64 / allocated as f64);
                }
                assert_eq!(heap.stats().requested_bytes, requested);
                assert_eq!(heap.stats().allocated_bytes, allocated);
                assert_eq!(heap.stats().live_blocks, live.len());
                assert_eq!(heap.stats().peak_requested_bytes, peak_requested);
                assert_eq!(heap.stats().peak_allocated_bytes, peak_allocated);
                for (i, block) in live.iter().enumerate() {
                    let start = block.ptr.as_ptr() as usize;
                    assert!(unsafe {
                        std::slice::from_raw_parts(block.ptr.as_ptr(), block.requested)
                    }
                    .iter()
                    .all(|&b| b == block.byte));
                    for other in &live[i + 1..] {
                        let other_start = other.ptr.as_ptr() as usize;
                        assert!(
                            start + block.allocated <= other_start
                                || other_start + other.allocated <= start
                        );
                    }
                }
            }
            for block in live {
                unsafe { heap.dealloc(block.ptr) }.unwrap();
            }
            assert_eq!(heap.stats().live_blocks, 0);
            assert_eq!(heap.remaining(), pages * PAGE);
            for (operation, times) in [("alloc", &mut alloc_times), ("free", &mut free_times)] {
                times.sort_unstable();
                let percentile = |n: usize| times[(times.len() - 1) * n / 1000];
                eprintln!(
                    "H2 pages={pages} {operation} count={} p50={} p99={} p999={} ns",
                    times.len(),
                    percentile(500),
                    percentile(990),
                    percentile(999)
                );
            }
            eprintln!("H2 pages={pages} max_class={MAX_CLASS} success={successful} oom={failed} requested_peak={peak_requested} allocated_peak={peak_allocated} waste_peak={peak_waste} internal_ratio_peak={peak_ratio:.4}");
        });
    }
}

#[test]
fn separated_large_ranges_measure_external_fragmentation() {
    with_heap(8, |heap, _| {
        let blocks: Vec<_> = (0..8).map(|_| heap.alloc(PAGE).unwrap()).collect();
        for &p in blocks.iter().step_by(2) {
            unsafe { heap.dealloc(p) }.unwrap();
        }
        assert_eq!(heap.remaining(), 4 * PAGE);
        assert_eq!(heap.alloc(PAGE + 1), Err(Error::Exhausted));
        let probe = heap.alloc(PAGE).unwrap();
        eprintln!(
            "H2 external_fragmentation=0.75 free_payload={} largest_free_payload={PAGE}",
            4 * PAGE
        );
        unsafe { heap.dealloc(probe) }.unwrap();
        for &p in blocks.iter().skip(1).step_by(2) {
            unsafe { heap.dealloc(p) }.unwrap();
        }
        assert_eq!(heap.remaining(), 8 * PAGE);
    });
}
