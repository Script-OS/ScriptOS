# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations are from a fresh pair of real LLVM/Rust
builds performed with the package/source inputs frozen for ABI 12. Six attestations cover the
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
2026-10-06 ABI 12 fixture rebuild did not rerun QEMU. Those runtime observations
are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `2fbdc9536ffd57e032ea72d33d3cc107454bd668d9238caae0962c500acd7e3d` |
| builder.record | 136 | `2007ba3bfa34a3b2a7aa7ba95a115d88d5dfaea1a385bc72a44294a4ef0f607d` |
| cargo.record | 736 | `2161f438e270b7985e3d1448dc9ced8c5dc8304a931562f6a4ac11976cb90ec2` |
| codegen.record | 4035 | `4c427eb8178df5cd636fa45006a41392ff91a322084e31e41321b48ace818cec` |
| compiler.record | 1331 | `98c55b27edc0133f98e387b64c2b5641a82d5cd337c7a6633925424e9109a4b2` |
| consumer-no-sections.provenance | 512 | `c36ba0d5d5ad9693a955a36d3be5f30c5b83f5326ce738247de2c473e1b6ebb2` |
| consumer.provenance | 512 | `87ab6f82b0cd47cb819a2685b4b8aad8f7a472dea8d1edbddda9361281aa6145` |
| environment.record | 224 | `70d339dbfa11d5de75b16f9614f05b6c8d383ed8d24f92bfdd3f3a7ca006c7d9` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `b060d02e9d3166762edc32b65a4203cc6f19688edf952da8adf8665d944ecb50` |
| provider1.provenance | 512 | `c5360f148db58a815146bc9d3c0b6cb06555302c77f2ec2b41cc1a36a112eb14` |
| provider2-no-sections.provenance | 512 | `d9b40a0032946d8136c242d9ef9e2b80539dfe424f3353ca7556434a2486c570` |
| provider2.provenance | 512 | `dd58b5278092e717736d69d064060e4ae74198f71f5623007171acb497e7033b` |
| rebuild-20261005.md | 9248 | `7640c507d6f871fb5313a95f634c3ceae483d30a8b6a59c79bd015b0eb2d4c1f` |
| rebuild-20261006.md | 3697 | `76eed22e23ad472a6181133bea3f74bb550144faaded45359cc3320d75b7034b` |
| second-cargo.record | 736 | `f2732e22f9585940b85196dac9d0cd8a98b8162c65c0f809f0892d60659a441b` |
| second-codegen.record | 4035 | `c9eb5b65b5cebe64601bfe0693846a65e6678699ae98a3e02401de7e8d8722c1` |
| second-consumer.provenance | 512 | `6ee20819ca61a7a4bca7f6273108616e4724025fcb464434240b31cf2cd192c9` |
| second-environment.record | 224 | `d845fb2049b5a7915d1e7e765ca14bb26413ce307663ca80b261029d3ea93dfd` |
| source-content.record | 51072 | `260699e8583fc9a0043144847fb3be8e020aaf123cf8f2887d62e4f8901fbcd3` |
| source-revision.record | 1722 | `d40646cf5702b949370791bcb4c153b2880f14509b28cded26133a2a3590cf09` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
