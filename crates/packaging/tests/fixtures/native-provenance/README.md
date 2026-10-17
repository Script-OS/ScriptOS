# Detached Native build observations

Current fixture production: Native ABI 21, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. This rebuild used real Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy. Three obsolete Native20 integrated-assembler records were removed. ELF notes, manifests and detached provenance were regenerated from source; no ELF header was patched. The fresh external test provenance key was consumed only by the original producers and is absent from the public outputs.

The 83 current fixture artifacts match their retained producer outputs under `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/fixture-production-v3`. The prior 86 public artifacts are preserved under `fixture-before`. See the [Native21 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md) for production, paired equality, installation, machine catalog, failures and validation boundaries. No Guest ran. These fixtures do not certify thirteen-root production artifacts or full machine resource budgets.

Historical fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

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
| builder.pub | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| builder.record | 136 | `878c491cf23c7cd801179e6d4015f6a40f3e47e5377d249ac972750c1fad5089` |
| cargo.record | 812 | `b53d157162fe0aa113a25eb6c6027621f13d8e1959002d66174e4ff329bc6f39` |
| codegen.record | 5023 | `82773cef3727b2636d96528c9b3993de7d94d3eef58578d81b1eae75b9cddb40` |
| compiler.record | 1331 | `bb18fa42bf46c26535d8ac6da12cc1f8021126cbce285a2eb294f105dc04540c` |
| consumer-no-sections.provenance | 512 | `916428aa72dfa94b39339c71a5b89bcccfe917beee1d9e5b0f70035f84a75bae` |
| consumer.provenance | 512 | `fb4e8460172d7183d0acb51e24530289e1ad59b1cfd5e5203a6cb45880834212` |
| environment.record | 300 | `f0303006aa40b907a9f3240a9a544ba3df1066e646b2abe59e4d20d0f9fea8f4` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `df69b273f7f8a39c4f3e4936f223e6e5bc4d9392440205fd5206ed8272d4b2d7` |
| provider1.provenance | 512 | `c2b0c4f43f1ec6d8ae2317e8fa99aed6da7b956e4da82d0d63af1996e5389f54` |
| provider2-no-sections.provenance | 512 | `bc91aebcf31f425d3680ca007c798f93c9ff75a760aa09488f3ba56f49edb281` |
| provider2.provenance | 512 | `f39c83d63f1aa590da467d127113e0c489a61b9bc0dcabe85ccf60e7a2f3e55d` |
| rust-source-inputs.record | 12513 | `313ca3a4fc396378b60291f772fb74c04edc1a4bf95896dcc7d1bcc9b9225f1e` |
| rust-tools.record | 458 | `fd1780256bf24240889e1273e35db29abc591a8157094a7bd6650178bb8c9753` |
| second-cargo.record | 812 | `35e1b1f849c2ed17c2efdfe4904a7d52f0a8f9945bc7fddfc9660896aafda57b` |
| second-codegen.record | 5023 | `35287b6413783f4bf5180f7cdf2779be6dbaa231787bd1593f956b96ea6e7138` |
| second-consumer.provenance | 512 | `1fc079132ed37f705ee17cbdbe98d294303c4246c26c2132728ad7b2a7501f5d` |
| second-environment.record | 300 | `d02f3d172e70afbcf4a9383c9cab62575ca8959a0855a9e177f4c14510de20f1` |
| source-content.record | 53670 | `07e6312c35591a1f3696388b041ba880c655fd8d3118024adfaf37cd7d39fa11` |
| source-revision.record | 1722 | `f4e9cf6ab6dd27c4f960a48bd072b4a412a8cd7c86c18d36c5d710106e80051f` |
| target-spec.record | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |
