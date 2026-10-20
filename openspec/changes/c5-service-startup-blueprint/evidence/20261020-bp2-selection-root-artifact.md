# BP2 initial Selection in the SYSTEM assembler root artifact (2026-10-20)

The M1 SYSTEM root builder now accepts an optional `InitialBlueprintSelectionObjectId` and
puts it in the existing signed assembler StartupData field. The same artifact rereads its
StartupData and compares the decoded locator with the builder input. A nonempty locator is
rejected for a NORMAL assembler or a SYSTEM assembler without an independently checked
Native source selection. The machine CLI still passes `None`.

Host verification from `main` at `8836579c`:

- `cargo test -p packaging --lib assembler_root --locked --offline`: 15 passed, 3 ignored. The
  new test reads the locator from the root image, rejects NORMAL and source-less profiles,
  and rejects mutated image bytes or a mismatched retained locator.
- `cargo test -p packaging --lib m1_system_boot --locked --offline`: 1 passed, 1 ignored.
- `cargo check -p packaging --bin build-m1-machine --locked --offline`: passed.
- `git diff --check`: passed. A dedicated temporary Cargo target was cleaned (552.4 MiB).

This is only the trusted root input. The production machine still selects the
`native-content` fixture Action and passes an absent locator. It has not seeded a real
loader package, its exact Assembly/configuration/Selection objects and retention references
into RawStore. No Guest loader start or BP2 completion is claimed.
