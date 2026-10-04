# Legacy guest backing initialization evidence

## Scope and order

`lifecycle::init_guest_slot` now clears all bytes in the actual `region_size` handed to its caller, copies the image, then fills the initial Ready context. `create` obtains that size from `region_alloc`; the same initializer serves the fixed A/B identity fixture. The loader-owned kernel/B fixtures and offset probe use separate initialization functions and are untouched. Direct `lifecycle::restart` remains the same guest's image reload, while workspace restart's destroy/create path receives the new-owner initialization.

## Validation

- [`tests/run.sh`](tests/run.sh) compiles the current complete `lifecycle.rs` in two host modes and runs serial tests: **3 memory tests + 4 allocator tests passed, 0 failed**. A valid owned arena shows destroy→create with a shorter image preserves the new image and zeros its old tail and outside marker; a fixed identity fixture zeros all bytes after its image; Running destroy retains resources. The allocator tests use the current complete `alloc.rs` with a test-only host arena relocation appended to its temporary copy. They confirm region/PT/guest-slot exhaustion rollback, plus a 29 MiB request that returns 30 MiB and zeros the whole returned span while leaving bytes outside it untouched. The selected context fixture is loaded from the prior audit's `checks.zip`; mock MMU/frame/console and this fixture are not real PTE/TLB or HS physical memory.
- `RUSTC="$(rustup which rustc --toolchain stable)" CARGO_INCREMENTAL=0 cargo build --locked --offline -p hivebase --lib --release --target riscv64gc-unknown-none-elf --target-dir /tmp/scriptos-guest-backing-target --quiet`: passed. `cargo clean --target-dir /tmp/scriptos-guest-backing-target` removed 44.9 MiB of dedicated build output.
- `rustfmt --edition 2021 --check crates/hivebase/src/lifecycle.rs`, scoped `git diff --check`, local Markdown links, and `openspec validate legacy-guest-create-backing-initialization --strict --no-interactive`: passed.

The original guest runner was not executed because the independent [kernel image/HPA overlap](../legacy-boot-image-hpa-overlap/proposal.md) blocks retained boot. The host arena checks actual bytes owned by the test process; it does not prove guest reads, hardware mapping, TLB effects, formal C4 scrub authority, or a normal M1 workspace lifecycle. Valid image symbol ranges and image length within the owned region remain the existing caller precondition.
