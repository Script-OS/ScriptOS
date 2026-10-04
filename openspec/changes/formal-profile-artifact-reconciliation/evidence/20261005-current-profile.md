# Current machine profile reconciliation (2026-10-05)

## Frozen producer input

The product-source baseline for this round is `4b970a93` (Native trap Rust safety boundary). Later review commits changed no producer source. The official `crates/boot/verify-formal-abi.sh` built all eleven RV64 root ELFs and invoked the existing `build-c3-profile-source` producer with its original machine, workspace, compiler-contract, and root-artifact arguments. The two independent generation runs used the same deterministic test signing key at an ignored path under `target/`; the official verifier was then run with the existing repository-external test signing key. Neither key nor private-key bytes are part of this change.

| Role ELF | Bytes | SHA-256 |
|---|---:|---|
| `scriptos-pm` | 42584 | `c80d6d52faa7fcaaf9852a3cf7f4f93051f8c2f09767bb6950b4e98f97fb87d8` |
| `scriptos-mm` | 678032 | `71e8327a062eec31d4875e373674e9a1289ef07ceab4490e070fd11a53b6c5a0` |
| `scriptos-audit` | 45104 | `f293e866eb2ae356e765e097dc6a9bf890ea398bc0d0ba50a8cd0763b08857d0` |
| `scriptos-block` | 85144 | `834f7b34aa56d47a6f4013ea7a76045c09b70a54e8e1acff52c87ca16992790a` |
| `scriptos-rng` | 72168 | `3dd27c737a224e91b1d89823d76ba61eb970ba3ed4d82db718e7de890faa9561` |
| `scriptos-raw-store` | 603424 | `05b530e41c16346b3e324057163ce8b3fbae04771e8b20dbcb1fb1f463f138b2` |
| `scriptos-entropy` | 116656 | `002f1844f2256574d5a4788348da46ce836e8e55ad4ec36785585b75604f6f0c` |
| `scriptos-package` | 359728 | `f2f74e24aa2edc90f383ed020da1a689c81f857f7a988b7206e97e36ffc625ea` |
| `scriptos-identity` | 168280 | `8fed163ccf3a47bf5daaab2f8fc1bc0f0d47b01b90208a18cd506a5c1094b2d1` |
| `scriptos-credential` | 108840 | `ec7776e5e1c25d735a29a82d8e8819d2a0d2dee02894dd788a544df80440e2c9` |
| `scriptos-assembler` | 149392 | `9740d51cf398ac6e9d3b516cd10be6ec379135f7530fa9e4ac8dc25b1c936d75` |

The checked source before this change was `c620fc87905694e505c2be577ddfc7bbc0285c19bceaf49ebc784f303a7b1dd0` (SHA-256). Both fresh outputs and the synchronized `machines/qemu-virt-m1-profile.rs` are byte-identical: 140799 bytes, SHA-256 `ec5bbfc4d99bbe17fc77fa48d96262a5939d9ff72094cab34ce440836e40de37`. The complete diff changes only four existing `ROOTS` fields for each of role IDs 1–11: `root_image_plan_digest`, `execution_context_digest`, `root_image_bytes_digest`, and `package_revision_digest` (44 removed and 44 added lines). Role inventory, dependency masks, Ready contracts, rights, addresses, timeouts, windows, and budgets are unchanged.

## Official gate progression

The first signed official run passed the exact generated-source comparison and artifact checks but stopped at `rustfmt --check`: four previously unformatted test assertions in `crates/sos-kernel/src/boot_generation.rs`. Applying `rustfmt --edition 2021` to that file changed only those four assertion layouts and no expression or behavior.

The second run used `SCRIPTOS_C3_BOOT_SIGNING_KEY` pointing at the existing repository-external test PKCS#8 file and `SCRIPTOS_C3_RAW_IMAGE_OUTPUT` pointing at an ignored `target/` path, then invoked `sh crates/boot/verify-formal-abi.sh`. The exact profile comparison, host/cross builds, ELF checks, call graph, and stack-budget checks passed. `crates/boot/check-architecture-debt.sh` returned 1 on the independently recorded residual counts `pid_message_ipc=808/800` and `raw_hpa_gpa=624/610`; all other category counts were within their baselines. The same two regressions were already present at `4f2a15ae`, before this profile work, and this change adds no matching production source lines. The official verifier therefore did not reach signed raw generation or the kernel root-semantics readback. No QEMU or mount evidence is claimed for this profile yet.

The residual debt is recorded by [`architecture-debt-observation-scope`](../../architecture-debt-observation-scope/evidence/20261005-observation-scope.md) and remains an independent cutover concern. Its baseline must not be raised to close this profile task.
