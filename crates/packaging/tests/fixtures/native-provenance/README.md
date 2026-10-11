# Detached Native build observations

Current fixture production: ABI15, 2026-10-11. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261011.md).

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
current ABI15 pair, recorded in [`rebuild-20261011.md`](rebuild-20261011.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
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
| builder.pub | 32 | `992f541558caa13ee9da6a24572b1d29ada4bed8ced3969cc58bcda76a49c736` |
| builder.record | 136 | `a7e43d0f6a0064dd9e31e47cf6fad4069dd5448740d43f2893cc2fadf4e22452` |
| cargo.record | 779 | `439b6f6a28fd239e73bcb53bd2362f7b03ad44e09e05a3706caea6fa50a6b254` |
| codegen.record | 4594 | `6553f0c1b2bf67cf77fcd661274a34be6a66a4f9296e36a15c31e1fae6786379` |
| compiler.record | 1331 | `c707e6efece6793bcf730839a11c9495e4fe3c7df1cf5f3a0afe8fee78feb6e1` |
| consumer-no-sections.provenance | 512 | `2031f1d88c94696b4a6f7c709cde98e6c32681f0ed6d3a5c9e5e09602a9cce5b` |
| consumer.provenance | 512 | `bacaceb03d5344b845bf69b9145d97845b12beefd5dd8d2434f6aa03fee478cd` |
| environment.record | 267 | `c424e87ee779844b21e1b44547622ddbb38fa1f16d3f95291cb5066ea67baeef` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `93481cc2fa5f9a3e294d5ed30fec1c940e88485763786d493151fb42032d6222` |
| provider1.provenance | 512 | `c64099ca562056020a5fe69b463a9aca0ba44cd90ee5fccd4e05dcb18fbac9cf` |
| provider2-no-sections.provenance | 512 | `9bf788fb5722e4f223ce832df60d4490b8e7d90bd1f64f813eebe05783f714a9` |
| provider2.provenance | 512 | `b00ba677f73da49cdaa3699ff63d3f0f987b5bf7e3f51f04de8fd63a385ec20a` |
| second-cargo.record | 779 | `3267c35eee526892b07bcc88231f46f6f2f8d875cb5196e06409c191bc1559c7` |
| second-codegen.record | 4594 | `3268d0150ef47921c51455ce8995fbf69167c201694cca17e2081c77685af6cd` |
| second-consumer.provenance | 512 | `d00ece9195e210ece02c29dbf6d02f3bde891c6e1e3206145ce1dc15b4947beb` |
| second-environment.record | 267 | `5ac4cf64545ef9fbf911380a634da6be8f8793f381b000ecb9ee9fab58ab598b` |
| source-content.record | 52730 | `4af7c676aff8e498f60dad97df14410572184d5afd4f364bb8ab043f3c05117e` |
| source-revision.record | 1722 | `52c7b3ba08eb44ec1c785ee3bc860f9c1801b77778c59d1d7aae9741ea116574` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
