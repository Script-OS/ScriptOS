# B3 receiver-local peer copy through bounded Receive

2026-10-23. This receipt covers the concrete bounded-Receive mechanism and production provider checks. B3/M1 guest acceptance remains open for a newly produced machine.

## Observed failure

The unchanged gen133 artifact stopped after SYSTEM RawStore Ready (six SYSTEM roots, three NORMAL roots). Its Native `fail_after_ready` caller was `RawStoreServiceOwner::serve`, return offset `0x13c04`. The 1536-byte Native stack probe showed `KernelCallError::Kernel(UnsupportedOperation)` from its first Endpoint Receive: Error variant at serve SP+0x120 was zero and status at +0x124 was 5. Evidence: `/tmp/scriptos-m1-active-channel-gen133-raw-result-probe/events.jsonl`.

A host fixture using the original peer Invocation/FIFO, a real `ObjectAuthority::PeerReceiveBufferBinding`, and actual reserve/publish peer Borrow reproduced the same `UnsupportedOperation` from the unmodified `prepare_bounded_receive_into`. It preserved the FIFO and undelivered Borrow (`/tmp/scriptos-peer-receive-before.log`). This establishes the mechanism failure; the next guest must confirm that it was the failing invocation in the observed machine.

## Change

- The existing Buffer binding supplies a read-only ObjectAccess projection. It remains distinct from a local MM bulk Buffer and never enters physical bulk mapping/terminal preparation.
- Bounded Receive accepts a peer copy only through its original exact Invocation/provider binding and the sole published RW Borrow, budget 1, depth 0 and original local Invocation deadline. A no-copy peer request must have zero attachments, NoBulk disposition and no retained request Borrow.
- The existing production provider outer gates compare that same binding with the actual lifecycle provider AddressSpace and the exact encoded attachment handle, both at prepare and revalidation. The old peer attachment-count-zero restriction no longer rejects a genuine Input/Output copy.
- Original Receive commit publishes the Borrow. Original peer Reply consumes it and releases the receiver Buffer reference; no new queue, registry or retention owner is introduced.

## Focused result

`cargo test --offline --locked -p sos-kernel --features formal-m1 --lib peer_receive_buffer_uses_bounded_receive_without_local_bulk_loan`: 1 PASS (`/tmp/scriptos-peer-receive-after.log`). The same fixture performs prepare, revalidation, real delivery, peer Reply and final Buffer release; it rejects wrong Invocation, provider and rights before effects, and the same typed binding gate used by production rejects a wrong AddressSpace. It also rejects a zero-attachment declaration hiding the actual Borrow. Physical bulk remains absent throughout.

`git diff --check` passed for the modified kernel files. The final tree has not been accepted by a new complete producer/guest in this receipt.
