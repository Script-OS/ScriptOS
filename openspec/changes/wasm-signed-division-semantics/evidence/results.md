# Validation evidence — 2026-10-04

## Implementation

`crates/sos-services/src/wasm.rs` now uses signed `checked_div` for i32 and i64. Division by
zero remains an explicit `Error::Trap`; an unrepresentable `MIN / -1` quotient maps to the
same structured error. Signed remainder is unchanged, including `MIN % -1 == 0`.

The three new unit tests build small valid MVP modules and run them through `parse` and
`run`. Normal division results are observed through an imported capture callback; trap
cases assert `Err(Error::Trap)` and that the callback was not reached. A Rust panic fails
the test instead of being mistaken for a WebAssembly trap. The original fixture test still
asserts 74 instructions and six `WASM42` prints.

The pre-fix discrepancy was reproduced in the independent 2026-10-03 audit: the two
signed-overflow modules returned `Ok(5)` in the old interpreter while Node's WebAssembly
engine trapped. The six control modules agreed on trap/return classification. See
[the audit report](../../poc-to-target-cutover/reviews/20261003-wasm-runtime.md).

## Commands

- `CARGO_TARGET_DIR=/tmp/scriptos-wasm-signed-division-target CARGO_INCREMENTAL=0 cargo test --locked --offline -p sos-services --lib wasm::tests` — passed, 7 tests (the 4 existing MVP tests and 3 new arithmetic tests).
- `CARGO_TARGET_DIR=/tmp/scriptos-wasm-signed-division-target CARGO_INCREMENTAL=0 cargo test --locked --offline -p shared --lib package_manifest::tests::resource_only_and_wasm_use_the_same_outer_schema_without_native_fallback` — passed, 1 metadata test. This only checks package schema; it is not runtime support evidence.
- `openspec validate wasm-signed-division-semantics --strict` — passed.
- Local Markdown link-target check over this change's proposal/design/tasks/evidence — passed.
- `git diff --check` — passed.

The two Cargo invocations used a dedicated target directory; it was removed after validation.
It occupied 59,780 KiB and `cargo clean --manifest-path Cargo.toml --target-dir
/tmp/scriptos-wasm-signed-division-target` removed it. Warnings came from unchanged `shared`
code. No guest/QEMU, Component/WIT, WASM-1 validator, production apply, or C5 path was exercised.

Adjacent issue found during test construction: `rd_i32`/`rd_i64` signed-LEB negative constant
decoding appears to sign-extend from the wrong shift. This change leaves that parser behavior
untouched; test modules generate negative operands with subtraction and signed minima with
shifts, keeping the division operation itself under test. Track immediate decoding separately.
