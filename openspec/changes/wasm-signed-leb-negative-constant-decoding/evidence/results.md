# Validation evidence — 2026-10-04

## Implementation

`rd_i32` and `rd_i64` now sign-extend after the final byte's seven payload bits. The reader is shared by the immediate-length scanner and `run` for `i32.const`/`i64.const`; `rd_i32` also serves data-segment offset expressions. Error types, division/remainder behavior, parser acceptance policy, and the previous signed-division change were not changed.

The new test constructs valid MVP modules containing direct negative `i32.const` and `i64.const` immediates, calls an imported capture function, and checks the observed stack value. Cases include one-byte -7, two-byte-boundary -65, -129, -8192 and i32::MIN for i32; the same smaller values plus -(1<<55) and i64::MIN for i64. This directly exercises the signed immediate decoder through `parse` and `run`.

## Before-fix reproduction

With the new regression in place and both decoder functions temporarily restored to their old logic, the focused test failed on a valid i32 module:

```text
width=32, value=-129
actual:   18446744073709551615 (sext32(-1))
expected: 18446744073709551487 (sext32(-129))
```

The module parsed and executed; the imported capture observed the wrong constant. The first compile attempt exposed a missing `vec!` macro import in the new test harness. That import was added before reproducing the decoder failure; it is test-only support, not part of the parser fix.

## After-fix verification

- `CARGO_TARGET_DIR=/tmp/scriptos-signed-leb-negative-constants-target CARGO_INCREMENTAL=0 cargo test --locked --offline -p sos-services --lib wasm::tests` — passed, 8 passed, 0 failed, including the existing signed-division/remainder cases and valid-module fixture.
- The dedicated target measured 45,312 KiB before cleanup. `cargo clean --manifest-path Cargo.toml --target-dir /tmp/scriptos-signed-leb-negative-constants-target` removed 190 files / 43.5 MiB; the directory was confirmed absent afterward. The workspace `target/` directory was not touched.
- `openspec validate wasm-signed-leb-negative-constant-decoding --strict` — passed.
- Relative Markdown link check and `git diff --check` — passed.

The [WebAssembly Core binary-values rule](https://webassembly.github.io/spec/core/binary/values.html#integers) defines signed LEB128 as two's-complement and bounds it by the width's byte count. This change does not add a general validator or alter overlong-encoding policy. No QEMU, Component/WIT, WASM-1 validation, production consumer, or C5 path was exercised.
