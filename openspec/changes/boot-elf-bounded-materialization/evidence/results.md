# Boot ELF bounded materialization evidence

## Implementation

The shared ELF page-template path now preflights each `PT_LOAD` before allocating image bytes. It checks flags, alignment and file/memory sizes; checked segment end and page normalization; first-page and overlap rules; host `usize` conversion; normalized mapping size; file-copy bounds; entry mapping; and the allowed LOAD count. It accumulates normalized file-backed source bytes with checked arithmetic. Only after successful preflight does it reserve the bounded image capacity once, zero ranges in that buffer, and copy file bytes; there is no per-segment page-sized `Vec`.

The producer budgets come from the current schemas: root permits 8 final mappings including startup and stack, reserves 2 mappings and 4 KiB of source for startup; kernel permits 12 final mappings including stack and page tables and reserves 2 mappings. Each LOAD mapping and final image source object is limited to the existing 64 MiB BootBundle object ceiling. Root stack, kernel stack, and kernel page-table mappings are also checked against the same per-mapping ceiling. The final shared-decoder readback remains in both producer paths.

## Verification

- Full packaging library suite, including a second run with the default parallel test runner: **129 passed, 0 failed, 7 ignored**. The allocator guard is thread-local so the large-allocation rejection test cannot affect unrelated concurrent tests. The ignored tests require separate formal service ELFs. One pre-existing dead-code warning in `scriptos-system-services::package_recovery::RecoveredJournal::records` remains.
- `elf_page_template::tests::preflight_rejects_large_segments_and_excess_loads_before_large_allocation` uses a tracking allocator with a 1 MiB request ceiling. It exercises a normalized segment above 64 MiB, a 64 MiB segment whose root startup page would exceed the image-source ceiling, and the complete template-builder path with too many LOADs. All cases returned the expected capacity error without a request above 1 MiB. The oversized samples are small ELF files; no OOM-sized allocation was attempted.
- Ran `entropy_root::tests::formal_real_elf_reaches_the_complete_entropy_producer` against the existing local `scriptos-entropy` ELF: **passed**. Input SHA-256: `323de61b61d0100b3e8da3546662f477aafb3f87be57be15c692dcea92dc1180` (workspace artifact timestamp 2026-10-02).
- Ran the current `build-kernel-artifact` producer against the existing local cross-built `sos-kernel-formal-c3` ELF. It accepted the ELF and wrote a 448-byte plan and 26,755,072-byte image. Input SHA-256: `2d39ee520bd8e6bef6bf89d33687c86aa5f5fa922050e10b9bec8883eeb3614f`. Plan SHA-256: `8e451530bf2f6e5221726a12104aae6a33cf3e88573eb33e84eead6406f8fb51`; image SHA-256: `332dfb7c43371dbc77463e496bcc331d0c24553c062bf1676d1fb9a216a2d8d7`. Both output hashes match the prior validation of this same ELF with the pre-refactor materializer.
- `openspec validate boot-elf-bounded-materialization --strict`, `rustfmt --check` on the three changed Rust files, and scoped `git diff --check` passed.

The real ELF checks use existing local cross-built artifacts; this change did not rebuild the full nightly kernel/service matrix, boot QEMU, create a signed bundle, or claim end-to-end boot/runtime acceptance. Full bundle envelope validation remains owned by the bundle builder.

## Cleanup

Cargo used only `/tmp/codex-boot-elf-bounded-20261004-target`. Its build products and temporary plan/image outputs were removed after verification. Shared `target` contents were only read as ELF inputs.
