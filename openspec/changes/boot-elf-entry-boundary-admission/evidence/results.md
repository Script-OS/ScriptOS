# Formal ELF entry-boundary admission evidence

## Change

`crates/packaging/src/elf_page_template.rs` now rejects formal image, RELA, GOT, and data bounds unless every start/end value is 8-byte aligned. The check runs inside `validate_formal_bounds` after the exact linker symbols are resolved and before metadata admission completes. Existing exact section equality, loadability/range checks, 24-byte RELA entry sizing, target checks, and empty-table semantics remain in place. The assembly and live Rust checks were not changed.

The authoritative offline rule is synchronized in `docs/interfaces/storage-formats/boot-bundle-v1.1.md` §2.5 and `docs/interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md` §1. No revision, proof, or wire field changed.

## Verification

- `cargo test -p packaging --lib elf_page_template::tests -- --nocapture`, using isolated target `/tmp/codex-boot-elf-entry-boundary-20261004-target`: **9 passed, 0 failed, 0 ignored**. This includes the four malformed linker-boundary classes, an aligned empty RELA boundary predicate, the aligned `+8` bounds predicate, the existing admitted formal fixture, and the malformed RELA corpus. A pre-existing unrelated dead-code warning in `scriptos-system-services::package_recovery::RecoveredJournal::records` was emitted.
- Ran the current `build-kernel-artifact` executable from that isolated build against the existing cross-built formal ELF at `target/scriptos-rv64/release/sos-kernel-formal-c3`. The producer accepted it and wrote a 448-byte plan and 26,755,072-byte image. Input ELF SHA-256: `2d39ee520bd8e6bef6bf89d33687c86aa5f5fa922050e10b9bec8883eeb3614f`; it was already present in the workspace with timestamp 2026-10-02. Its linker symbols are aligned: image `[0, 0x1984000)`, RELA `[0x19b110, 0x19b620)` (54 × 24 bytes), GOT `[0x1a1000, 0x1a1040)`, and data `[0x1a2000, 0x1a3f78)`.
- The preceding audit's unmodified producer run recorded the legal aligned `+8` RELA-shift sample as admitted and the four malformed producer outputs as admitted before this fix. That observation is retained in [the E14 audit](../../poc-to-target-cutover/reviews/20261003-boot-elf.md); this task's new unit test covers the aligned predicate and its original aligned formal fixture.
- Re-ran the archived `formal-rela-aligned-shift-control.elf` sample through the current `build-kernel-artifact` producer: accepted, producing a 448-byte plan and 32,768-byte image. Sample SHA-256: `e40f4ecac260f0a8fb0832fbfae451182922a82d5d108e892c0c75c535b1a08f`.
- No formal nightly rebuild, guest boot, or QEMU execution was run. The real ELF check is a current-producer admission of the existing local cross-built artifact, not a claim that the artifact was rebuilt from this task's source state.

## Cache cleanup

After verification, Cargo build products in the isolated target and the temporary plan/image outputs were removed. No shared `target` content was cleaned or modified.
