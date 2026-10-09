# Normative spec delta check

**No new delta proposed.** `openspec/specs/README.md` requires `skip_specs: true` by default unless a change adds a genuinely new spec-level requirement after architecture/decision updates.

The behavior already exists in the authoritative versioned Native ABI: `native-abi-v13.0.md` §1 says an exact retry of a Consumed permit returns the original epoch/sequence, and §2 says permit generation advances only when both target completion and observation close have occurred. `native-abi-v14.0.md` inherits v13.0, rejects v13 executables/descriptors at the ABI boundary, and adds OWN_GUARD rules without replacing the StartCommit rule. This implementation correction restores that inherited contract; it does not define a new wire shape or ABI revision.

Keep `.openspec.yaml` at `skip_specs: true`. If later source review finds the normative documents do not cover this exact post-finalization case, first update the appropriate architecture/decision authority; do not merge a duplicate or conflicting capability spec in this implementation slice.
