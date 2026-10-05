# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations are from a fresh pair of real LLVM/Rust
builds performed with the package/source inputs frozen. Six attestations cover the
first output's consumer/provider manifests; `second-consumer.provenance` covers the
same consumer revision from the second output. The 14 self artifacts, archived
`source-content.record`, and indexed `source-revision.record` were all compared
byte for byte across both outputs before the fixtures were copied.

An earlier pair also matched the 14 self artifacts, but the complete packaging
tests later found differing `source_content_digest` values between its consumer
attestations. Workspace source changes overlapped those earlier builds, so that
pair could not support a same-source claim. Its provenance has been superseded by
the verified pair described in [`rebuild-20261005.md`](rebuild-20261005.md). The
current pair uses LLVM 23.1.1, host Cargo 1.98.1 and consumer Rust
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
2026-10-05 ABI 11 fixture rebuild did not rerun QEMU. Those runtime observations
are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `26d743a5f46591905e63e03fc05bd9be21c5ed2d91ea536d7d07ee2f298e0006` |
| builder.record | 136 | `2e891b789ce2ee3594ddb7b2528c3d95c68bc7fdab51b6d346db2062c6d5355d` |
| cargo.record | 772 | `bb73076b98f291f4fc9cfdcbc848656afafbe7172a9afc62d0ac6c0d798ec347` |
| codegen.record | 4503 | `ad0ce4db40dfc7eba91cc9086e5cb62bbb5c840fd4f5e9ea5ec716cc4f30f0eb` |
| compiler.record | 1331 | `98c55b27edc0133f98e387b64c2b5641a82d5cd337c7a6633925424e9109a4b2` |
| consumer-no-sections.provenance | 512 | `635cd76afb93bbbdbbdfd0e9dbb178e3367646d2e6319af343ff7cfb2c6ed2e7` |
| consumer.provenance | 512 | `b7d73d314751ecd24054618ac97401f392ed7c2589a707300fd4f01a2f3f6917` |
| environment.record | 260 | `4822895bbf1bbbf4728e2529f17086d9ed1f436daae9ce2a295a3176f3f08581` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `4d0545a2ed726eb0e4af96c69f7202bf0f4efa16125efb00b02c0a35e108f082` |
| provider1.provenance | 512 | `6bd4165211d4b019f9239e6ec95da6be5e884c035ee5f51c2d8d36e434d233dd` |
| provider2-no-sections.provenance | 512 | `52af85d10dde4ed514e096a25e6dd9a884f5063e06269dc01ab2a0f131e5772c` |
| provider2.provenance | 512 | `1476ac6bee699f0a740fe8bb3aa7cbcf3f16db2afcb52f03bfbc7ba225063b47` |
| rebuild-20261005.md | 9248 | `7640c507d6f871fb5313a95f634c3ceae483d30a8b6a59c79bd015b0eb2d4c1f` |
| second-cargo.record | 772 | `18be3d52a78d6a7defb83dc0b00a0d21ade02965200be2de587cc5e968d64576` |
| second-codegen.record | 4503 | `3ecfe5b9945559d9e4c63a3fd37400b59f73959f9db6b982c0e7629ebdc5bcaf` |
| second-consumer.provenance | 512 | `951518fb96f7eb686250ad5734576188d1eca826e5dc425797367e656755edf4` |
| second-environment.record | 260 | `70f8ebf0781bf99dcf070d82fed269186b7d17a66a3ba53d3cb4933009c3cff3` |
| source-content.record | 51072 | `419dbcb503a34be12ea64866d79be8ec6814faba022547a0e5a7c70d20ff5a5d` |
| source-revision.record | 1722 | `3b1627a96d1b42d36e88362b4cb7233502e2ce28fb8607fc9e5ca4ac0ed82edf` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
