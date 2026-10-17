# Detached Native build observations

Current fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: Native ABI 19, 2026-10-15. The original content corpus producer ran twice in fresh `target/native19-fixtures/content-a` and `content-b` directories; all fourteen retained self artifacts and complete source-content/source-revision/rust-source-inputs records matched byte for byte. The original closure producer and independent note-carrier generator also completed. ELF, manifests and Ed25519 provenance were regenerated from source, without header patching or checker changes. The existing, explicitly labeled Rust LLVM integrated assembler adapter is not clang; its identity and actual commands are retained. No Guest ran. Prior Native18 fixtures were archived with SHA256 identities at `target/evidence/m1-20261014/native18-fixtures-before-native19`. See `target/evidence/m1-20261014/native19-paired-content.json` for the actual paired result.

The earlier records below describe their historical generations.


Historical fixture production: ABI17, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261012-abi17.md).

The historical 2026-10-10 pair of real LLVM/Rust builds produced seven Ed25519
SOSPROV1 attestations with the package/source inputs frozen for ABI 14 / Requirement v4. Six attestations cover the
first output's consumer/provider manifests; `second-consumer.provenance` covers the
same consumer revision from the second output. The 14 self artifacts, archived
`source-content.record`, and indexed `source-revision.record` were all compared
byte for byte across both outputs before the fixtures were copied.

An earlier pair also matched the 14 self artifacts, but the complete packaging
tests later found differing `source_content_digest` values between its consumer
attestations. Workspace source changes overlapped those earlier builds, so that
pair could not support a same-source claim. Its provenance has been superseded by
the verified pair described in [`rebuild-20261005.md`](rebuild-20261005.md). The
historical ABI17 pair, recorded in [`rebuild-20261012-abi17.md`](rebuild-20261012-abi17.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
nightly-2026-07-20 (1.99.0-nightly, rustc 9f36de775). Exact commands, exits and
validation results are recorded in the rebuild log.

The test provenance key was generated separately from boot signing. Only its
32-byte public key is committed. The private PKCS#8 DER key is a disposable local rebuild input and is never committed. Tests explicitly select builder.pub as a
test roster; this file is not a production trust policy or a key selected by the
attestation. Rebuild through the adjacent native-content README with an external
test provenance key. A new key, path or toolchain legitimately changes provenance.

Input records are opaque immutable documents bound by SOSPROV1. compiler,
target-spec, cargo, codegen and linker-script use the standard labeled input
digest. source-revision, source-content, environment and builder use the BLAKE3
of the whole corresponding record as their external identity. The tests recompute
every digest, then verify against each checked ordinary manifest revision.

source-content.record is an archive of the actual LLVM source/note/contract
inputs and explicit EntryContract descriptors, the Rust consumer/shared entry source, actual custom target and a hash
inventory of local runtime-native/shared Rust and Cargo inputs, plus coordinator
sources for review. The inventory covers both package trees and workspace
Cargo.toml/Cargo.lock; it is not a complete archive of compiler/build-std sources. Layout: u32LE file count; each
entry is u32LE UTF-8 name length, name bytes, u64LE content length, content bytes.
Entries are in byte-name order. source-revision.record indexes their BLAKE3
identities; it names this source snapshot, not an invented Git commit. Host
coordinator dependencies are not claimed to be fully archived.

compiler.record includes observed tool versions and executable hashes.
codegen.record contains the actual successful build's command sequence and cwd;
no signing-key contents or signing-key argument are recorded there. The target
record contains the actual provider clang options followed by the raw consumer
Rust custom target JSON. The cargo record captures the actual nightly executable,
arguments, cwd, RUSTFLAGS and output directory; core/compiler_builtins are rebuilt
for this custom target. Compiler observations include cargo/rustc binary hashes
and versions. Toolchain-owned build-std sources and all possible ambient Cargo
configuration are not archived; these records do not claim a hermetic environment.
The host coordinator itself is also a Rust/Cargo program. Default lld layout, the
image-relative gp symbol and actual answer.map version script are explicit.
The environment record states its limited observation scope; these are not
hermetic-host or reproducible-build certification claims.

Valid signatures prove that the selected signer attested these exact records.
They do not prove arbitrary build claims true, establish profile support or current policy, select
a provider closure, promote a package or grant execution. The adjacent corpus has
a real Rust Startup implementation and a separate QEMU instruction test. Its QEMU
11.0.3 results are historical evidence from the prior kernel ABI 10 fixtures; the
2026-10-06 ABI12 and historical 2026-10-07 ABI13 fixture rebuilds did not rerun QEMU. Those runtime observations
are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

## Current fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `2506af8d0cd2200c35dc335cb957223c71c8d3064184941297d409220d8ef153` |
| builder.record | 136 | `e34703680f180fb04446bacd7ddcd7a66d07fa49e8258a14b73a6e3224aeca1f` |
| cargo.record | 1002 | `ae3d8f641877862c34bf767e618af26b4ffc530e79bdfdcddd2e48d6f5785341` |
| codegen.record | 5405 | `c1cd78b0ab144a02d0d19a07471f4bab0b858f65740e15bb6833d935e746f9eb` |
| compiler.record | 2288 | `5984cddbd055c9e3c08e2788b649b1846e0a7739802a643ba3146cedb9401fb4` |
| consumer-no-sections.provenance | 512 | `c22d18e85fb632283f85aeb39985928b69e5c91fec3de4bb5a42edf2791e7677` |
| consumer.provenance | 512 | `d309954d4355cdef12a3b10ecf5d2a8aed5d50405c86127a319d8532feb948d4` |
| environment.record | 243 | `bf396ae64dcf2a569b2d7a3b6a3bfd07ca941f46cb7dd1cf3f1d8a7f8c954e3a` |
| integrated-assembler.record | 7898 | `68d2068b8a0416d5727706ad8819acce944d5de3f7a8dcc856d085b668c7189a` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `cdae8eb6e1b4c91674827f6754bb70a26e4fb9778f70a09dd4c163b403fdcad1` |
| provider1.provenance | 512 | `f5cccd5a8a38f14f353bb78f9b352dd27978c97b36c6252aee436d7f758237cd` |
| provider2-no-sections.provenance | 512 | `369f5096a54031d012b03fc2952c6822bc263877ab361b7312d5c3be0c1218f5` |
| provider2.provenance | 512 | `dbeca8b7b1af831ed1131b9c785d5f7572d81b4a5c8875ccd4b2e86e9e968b5e` |
| rust-source-inputs.record | 12513 | `a8aaefbd2e152214b7c2a9b0d558820ab2a9b912b56d7558fa27404474afbf4c` |
| rust-tools.record | 550 | `b8dcbb0f4672d68359c241c472a645d04f39998400563a2e9f9aa762594da193` |
| second-cargo.record | 1002 | `8a3965bbf39bca2898c22ade46f063ac5e486f8e4f48e44571f8deebe4d233f7` |
| second-codegen.record | 5405 | `36e7e2a5ac55186609ed019bccdea21d831cb2ad87f702303f69841a2d0b9f34` |
| second-consumer.provenance | 512 | `476d6e19eff1485829c27e0b2ed4b28b9b416ef3fb3175bdc8952efee6b975d6` |
| second-environment.record | 243 | `e0296f4263392a3ffc82d36a662c08ec1a06e7a8c3d02d2d8330416cc0280780` |
| source-content.record | 53670 | `7031646e3c1f17d19b3ec84919a7ee28c957281444078113a7f0b4312ef206d4` |
| source-revision.record | 1722 | `f3f32c3517537fec642128a33dfd4450eaf0013e81f3fe3cbbe275ad6398f473` |
| target-spec.record | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |
