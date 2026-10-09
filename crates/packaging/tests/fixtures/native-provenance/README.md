# Detached Native build observations

Current fixture production: ABI14, 2026-10-10. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261010.md).

These seven Ed25519 SOSPROV1 attestations are from a fresh pair of real LLVM/Rust
builds performed with the package/source inputs frozen for ABI 14 / Requirement v4. Six attestations cover the
first output's consumer/provider manifests; `second-consumer.provenance` covers the
same consumer revision from the second output. The 14 self artifacts, archived
`source-content.record`, and indexed `source-revision.record` were all compared
byte for byte across both outputs before the fixtures were copied.

An earlier pair also matched the 14 self artifacts, but the complete packaging
tests later found differing `source_content_digest` values between its consumer
attestations. Workspace source changes overlapped those earlier builds, so that
pair could not support a same-source claim. Its provenance has been superseded by
the verified pair described in [`rebuild-20261005.md`](rebuild-20261005.md). The
current pair, recorded in [`rebuild-20261010.md`](rebuild-20261010.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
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
2026-10-06 ABI12 and current 2026-10-07 ABI13 fixture rebuilds did not rerun QEMU. Those runtime observations
are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

## Current fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `7092de5153782a007414a3f3a0e760e0da7a9cec8d981e9dbc1a90d56782830a` |
| builder.record | 136 | `ccc2f945e520ae98b0041a0d87645e27bf9f3c9ccc0d7041a3d069ad33a6cb45` |
| cargo.record | 807 | `f0881968006081cbe3479a4b9048458fdb9edc8b5b9f89b16d61cdd0629277f1` |
| codegen.record | 4958 | `2098b52e3826d49fd876020744f95bd0ecf3b4ace10005548451b1404b43d592` |
| compiler.record | 1331 | `c707e6efece6793bcf730839a11c9495e4fe3c7df1cf5f3a0afe8fee78feb6e1` |
| consumer-no-sections.provenance | 512 | `b7886de0ca936cbad7f68e57f49b32e3dd58d775775db700227dcbf0999cfe8d` |
| consumer.provenance | 512 | `c53630de7349240bd113f50de41e480e169aabe0634a46c1f747667b442bb049` |
| environment.record | 295 | `d9d5494f37d53982f6739706e6e81ca55c5198128a186de536c1495fc85e14bd` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `061516cbb78eb835928b619a4846e672e9a2d9b9a6b2f695c8ace6cf8c225685` |
| provider1.provenance | 512 | `f0d7110d7bf34e999e6ecd278c949a5793707c5dacaa896b9c712353e537b510` |
| provider2-no-sections.provenance | 512 | `8505563bedba1ec7c88ab63e3f7859b5bce1440764e3d432e71754ea77d15fcd` |
| provider2.provenance | 512 | `b00ec6a1243c4f865c07e27222d8ea1a475b1d09337e4718c7c9fe19b40bbed1` |
| second-cargo.record | 807 | `14e1a9b277e0a476129c1b910d047f694833e4e6ea5a3af5d11270741313fe2b` |
| second-codegen.record | 4958 | `078a35a86a8e82d697c842deea982eb56da5bd8d2ef667330c1d4f4ce9bbfe25` |
| second-consumer.provenance | 512 | `9512bfbe4c721d06707859342d39f712f3f3ba8cdc146da670b2e24b38e8c7d4` |
| second-environment.record | 295 | `c775b24fd9d6c9263f5cc18b20c2648ca3e0dd0885497382d7e2fae54ce9032c` |
| source-content.record | 52410 | `cbeb1874bebf8c79c3ceab1f3b182e38678751cee466ad5aea8e5112649c5d7b` |
| source-revision.record | 1722 | `325d9799949923f1cb2a06ba39fe561c9c13ee8547cbca416cf4d439ec996690` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
