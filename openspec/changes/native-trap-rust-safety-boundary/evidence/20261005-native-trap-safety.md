# Native trap Rust safety boundary implementation, 2026-10-05

## Scope and ownership

`TrapCall` is still a pure, copyable register image. Its canonical decoder checks wire shape, not Rust object lifetime. The original target-only `trap::invoke` is now `unsafe`; its `# Safety` contract requires live initialized copyin storage, live exclusively writable copyout storage, no conflicting borrows through synchronous kernel access, and no references spanning mapping or Buffer custody changes. A failed or partial delivery does not initialize an envelope. No alternate public executor or ABI revision was introduced.

The live calls were reviewed by operation effect:

| Effect | Existing caller storage and boundary |
| --- | --- |
| Scalar observation and lifecycle | PM, boot roots, clocks, waits, yield, Ready/exit and typed handle close use no caller VA. These operations do not create a Rust reference to their scalar results. |
| Synchronous copyin | Control snapshots read an initialized stack descriptor or a private wired `CONTROL_BYTES`/`CONTROL_WORDS`/Ordinary page prefix. Entropy's fault reply key reads its live stack array before zeroization. The immutable Buffer snapshot, not the numeric VA, survives. |
| Synchronous copyout | Endpoint/Fault Receive and TakeResult write sole-thread `UnsafeCell` scratch or Entropy's private Ordinary page. AuditDrain writes a checked record offset in its linker-reserved spool. No Rust reference aliases the destination during the trap; successful delivery and bounded length precede decoding. |
| Mapping and custody | MM controls target-process mappings without holding Rust references into those ranges. Device MapMmio/BindDma uses a live immutable descriptor snapshot; access to a new aperture follows the checked result. Invocation Start/Reply/Close and Buffer close use the existing exact owner and terminal cleanup sequence. Native memory/heap poll preserves its serialized request and wired control ownership across Commit/Decommit/Release. |

Direct production callers use local unsafe expressions at the operation site. Existing `FnMut(TrapCall)` host seams receive a closure created inside their bounded owner/window entrypoint; there is no global safe function forwarding arbitrary calls. The kernel source-order test for MM bulk publication was updated to recognize the unsafe call before snapshot close.

## Validation

- `cargo test --locked --offline -p runtime-native --lib`: 15 passed.
- Same command with `--features c4-memory-import`: 34 passed.
- `cargo test --locked --offline -p scriptos-system-services --lib`: 207 passed; `--bin scriptos-pm`: 7 passed. Tests used `RUST_MIN_STACK=67108864`.
- An external temporary ScriptOS target fixture attempted `trap::invoke(TrapCall::yield_now())` from safe code. `cargo check` rejected this exact call with `E0133`; the direct constructor remained usable. No invalid address or aliasing execution was performed.
- Nightly target checks of the ten core-only SYSTEM roots and Package with `core,alloc` passed. The formal ABI script also passed its host suites (including kernel 1020 and C4 kernel 1117 tests) and built the Native probe plus all eleven production root ELFs. Its final generated profile comparison failed: `generated eleven-root C4 profile does not match machines/qemu-virt-m1-profile.rs`. This source-bound artifact is owned by `formal-profile-artifact-reconciliation`; the present change does not claim a green full formal gate or signed raw/QEMU guest execution.
- `openspec validate native-trap-rust-safety-boundary --strict --no-interactive`, scoped `rustfmt --check`, and `git diff --check` were run after the final edits.

The target output remained in the shared `target/` cache for the subsequent profile reconciliation. `cargo clean --profile dev` removed 26,178 files / 5.8 GiB after validation; available disk rose from 27 to 30 GiB. The formal log was kept only as ignored local scratch during this run.
