# Detached Native build observations

Current fixture production: ABI17, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261012-abi17.md).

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
current ABI17 pair, recorded in [`rebuild-20261012-abi17.md`](rebuild-20261012-abi17.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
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
| builder.pub | 32 | `aa9b552506dbc209b53e9d815044b3b4c92ad96004a6c9dd0b004247e743f77c` |
| builder.record | 136 | `e7629461d2023d919125f25aab24d82729ce7f98417780ffb3ef1f1f30dda92f` |
| cargo.record | 779 | `8ef8942f13c4c77a64a672225d18043b2a5688518f7ab70bed7e7d844dde41fb` |
| codegen.record | 4594 | `afa697474062851d4e3c8101210ac1f27931851ca2b50153d502485bef34725c` |
| compiler.record | 1331 | `c707e6efece6793bcf730839a11c9495e4fe3c7df1cf5f3a0afe8fee78feb6e1` |
| consumer-no-sections.provenance | 512 | `ce11e81fcde5f2e68ad0dd456b6c53aa39a848533a67fd699024d9b9f99d4680` |
| consumer.provenance | 512 | `942c632ee7404005dd24f2ad0ceaf14646e46551b1232b521a68e4814f834e57` |
| environment.record | 267 | `f070ea164c74e9f68b01e791e90ac650a358a582c8b670c184e9763d6e9e678f` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `ad20695291897aed18993b4bb5970038350699ff89a812b017546ef046442645` |
| provider1.provenance | 512 | `fc5c91952f93c5563a57044bda4a86c014ead203f6065fa5af97c8c376c3d4ab` |
| provider2-no-sections.provenance | 512 | `aabd25d047b98393d5320d9a7df54e04191ac23a61abdbdd9e03729121119c13` |
| provider2.provenance | 512 | `b1ac35d9006fdd0a53e35ef5295b16c23c740585d98d6f4a0c42e2da0fc0c3e4` |
| second-cargo.record | 779 | `281cf1835fca2cbfaf7e3cf9393fa1215d27e466ce803c40bc7be403543eb1ac` |
| second-codegen.record | 4594 | `080ba4cf6dcd03951fadb91d9984646ab390546de32327b44b4febbf94562242` |
| second-consumer.provenance | 512 | `cf09cb4b6e27c00649bf5fc9408c715321d01ac656775e9cc97d0dbe37d190e7` |
| second-environment.record | 267 | `69ab6bd4408a0a00f61eef2d260a93d53906a311e0d7c7d89830a7f3ba5391d9` |
| source-content.record | 53049 | `60d8b5da2743bab7a03d964c27ab127db26294688937a32494171c64b5431f33` |
| source-revision.record | 1722 | `205366164a196db7d07f38c6657f5ff1d53e48f3af25d4c39781f73d73b435b2` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
