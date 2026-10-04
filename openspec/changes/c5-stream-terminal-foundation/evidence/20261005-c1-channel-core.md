# C1 bounded channel core: host evidence (partial slice)

Input commit: `50944c5972788089af1e798e0a89df795105b1ce`.

This commit adds one fixed-capacity byte ring in the kernel mechanism crate. All reader and
writer references consume the same queue. Credit is derived from occupancy; writes within the
configured atomic limit are all-or-nothing, longer writes may be partial. The last writer
closing produces EOF only after buffered bytes drain. The last reader closing discards unread
bytes and makes later writes return `BrokenStream`. A failed read copyout consumes no bytes or
credit. The channel reports typed readiness levels, while the existing WaitCore remains the
sole sequence owner. Shared `ByteSource`/`ByteSink` tags and EntryContract stdio slot checks
already existed and were not reallocated.

Host verification:

```text
CARGO_TARGET_DIR=target/c1-cargo RUST_MIN_STACK=33554432 cargo test -p sos-kernel --lib byte_channel --offline --quiet
RC=0; 9 passed, 0 failed, 1021 filtered out
openspec validate c5-stream-terminal-foundation --strict: RC=0
cargo clean --target-dir target/c1-cargo: RC=0, 5291 files / 1.8 GiB removed
```

The nine tests cover ring wrap, partial transfer, atomic small writes across writer
references, repeated producer/consumer progress beyond one capacity, duplicate endpoint
close, EOF, broken peer, zero-length operations, failed copyout, and invalid capacity/atomic
limit. Host WaitCore cases observe data readiness and EOF through the existing source sequence.
The atomic-backpressure case holds `WRITABLE` at credit 2 of 8 with atomic limit 4: waiting on
`BROKEN` interest with the failed write's exact sequence does not spin, wakes on each credit
increase, and the four-byte write succeeds only after credit reaches 4. The later typed write
adapter must return the exact WaitCore sequence under the failed-write gate; a separate poll
would permit a lost wake.
This is mechanism evidence only. C1 remains open: no production handle creation,
ObjectAuthority/WaitCore publication, CapInvoke copyin/copyout, resource charging, D90
attachment closure, or ordinary guest package transfer has been wired or verified. The C1 T2
guest case requires the ordinary launch path; no guest result is inferred from these tests.
