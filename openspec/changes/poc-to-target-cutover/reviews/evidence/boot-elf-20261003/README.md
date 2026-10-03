# Boot ELF audit evidence

Read-only verification:

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/boot-elf-20261003/verify.py --current
```

Frozen inputs are split into the94 test-time inputs,6 later revision/SoS contexts and2 CLI contexts. Raw execution archive contains all22 guarded host records with original outputs, the separate13-case observer run,31 ELF/plan/image files and exact harness construction. Tool-exploration errors outside that runner are disclosed separately and do not claim raw subprocess capture. The normalized summary derives from actual records, including the metadata bookkeeping failure.

The observer compiles unchanged producer sources and calls their actual APIs. Its additional allocator only records requests, not RSS; the boundary predicate is a numeric/source comparison, not guest assembly execution. Original12-case extraction and the13-case correction are retained. No QEMU, signed image, trust-key access, MMIO/PTE/CSR effect or ordinary app execution occurred.

Two new fixes remain PROPOSED with10 unchecked implementation tasks. The existing Native revision reconciliation proposal adds the current Boot Root ABI sentence; its checkmarks are unchanged. OS sources, authority interfaces and existing tests are untouched. Only this audit's Cargo cache was removed. Manifest covers frozen/raw/doc hashes; it does not constitute runtime authority.
