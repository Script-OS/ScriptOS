# Independent M1 manifest selector finding

Current HEAD is `3ae678dd3d34ded985904559ac8020eab34b45ec` and was unchanged across capture. All 7 source inputs were byte/mode/SHA stable before and after readback.

Finding confirmed: a complete M1 manifest has an M1 topology, but the production raw acquisition path calls `BootMachinePolicy::from_manifest` before protected-device activation. That selector returns `InvalidPolicy` whenever M1 topology is present, so activation and the later M1 branch are not reached for a valid M1 input. The dedicated `prepare_m1_and_install` path repeats the same C3-only selector before it checks M1 topology.

The M1 control/acquisition and materialization code is present: the helper recovers M1 control, authenticates slot headers, commits and verifies a selected payload, quiesces, seals and retains the M1 source. The installer contains the SYSTEM/NORMAL loop and calls the workspace materialization and kernel bootstrap functions. Those implementations are downstream of the rejecting selectors in the current integrated path.

The `c4-memory-import` test declaration `manifest_selects_hard_format_and_both_placements_before_device_admission` asserts that the C3 selector rejects its M1 manifest and the explicit M1 selector accepts it, then checks both placements. It is a value-level selector test; it does not exercise the raw acquisition ordering or production installer path, and no test was run for this inventory.

Atlas was opened and queried with scoped searches/call queries. Its Focus caller result is closure-bounded; an empty incoming result is not a repo-wide absence claim. Atlas declaration line positions were stale relative to the direct source snapshot, so references here use the captured current bytes. The JSON contains the exact mode/size/SHA before and after, relevant line excerpts, scoped Atlas limits, and local literal references.

No code was changed or executed. This finding belongs to the original 2.3 source-selection scope and is separate from E20 offline-producer work.
