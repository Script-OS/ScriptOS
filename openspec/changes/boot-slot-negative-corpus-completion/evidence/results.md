# Boot slot negative corpus — validation evidence (2026-10-04)

## Scope and result

Only the existing `crates/shared/src/boot_slot.rs` test module changed. The eight owner tests
now cover two existing control/roster tests, one new header-boundary test, three existing
authentication tests, and two new crypto-specific tests. A known-good signed header and successful payload
verification remain the positive control.

New cases assert:

- truncated and oversized header blocks, unsupported version/algorithm, zero and over-ceiling
  bundle lengths, and an end beyond the physical slot are rejected at the parser boundary;
- an undecodable roster key returns `InvalidVerifyingKey`, a nonzero small-order identity key
  reaches strict verification and returns `SignatureMismatch`, and a noncanonical S scalar
  returns `SignatureMismatch`;
- cryptographic inputs keep all signed-header bytes canonical, use the signing key ID already
  present in the header, and use a roster containing that matching ID, so earlier unknown-key
  or header failures do not mask the targeted checks.

The parser caps bundle length at 64 MiB and fixes bundle offset at 4096 before checked addition;
therefore integer overflow cannot reach the checked-add arm. Tests cover the over-ceiling and
physical-slot end boundaries without trying to manufacture an unreachable overflow input. No
implementation behavior violation was found, so no implementation source changed.

One initial malformed-key candidate (`[0xff; 32]`) decoded under the pinned ZIP-215 rules and
was not a malformed-key vector. The test now deterministically selects a non-decodable compressed
point using the pinned `VerifyingKey::from_bytes` API, then proves the owner returns
`InvalidVerifyingKey`. This was a test-vector correction, not an implementation change.

## Commands and logs

- `cargo test --locked --offline -p shared --lib --features machine-generation` with the exact
  cleared-environment invocation in `20261004-validation/command.txt`: RC 0, 272 passed,
  0 failed/ignored. This includes slot, boot-control, boot-bundle, manifest, machine-generation
  and related shared host tests. Full stdout/stderr and RC are saved beside the command.
- `rustfmt --edition 2021 --check crates/shared/src/boot_slot.rs` — passed.
- `openspec validate boot-slot-negative-corpus-completion --strict` — passed.
- Local Markdown link-target check over this change — passed.
- `git diff --check` — passed.

SHA-256 inputs are listed in `20261004-validation/source-sha256.txt`. The environment allowlist,
compiler identity, and full test output are archived in the validation directory. The dedicated
Cargo target occupied 65,380 KiB before cleanup; `cargo clean --manifest-path Cargo.toml
--target-dir /tmp/scriptos-boot-slot-negative-target` removed it and the path was confirmed absent.

These host mechanism tests do not establish HiveBase transaction authority, hardware/DMA behavior,
QEMU, candidate acceptance, BOOT-1 completion, or C5 ordinary-user execution. Earlier magic and
post-repair signature-bit evidence retain their original dates and are not reinterpreted here.
