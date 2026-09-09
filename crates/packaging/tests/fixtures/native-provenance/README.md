# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations were signed after two actual local
LLVM/Rust builds. Six belong to the first build's exact consumer/provider manifests;
second-consumer.provenance belongs to the same consumer self revision from a
second output directory. Both builds reproduce all 14 `native-content` self
files exactly. The second build has different command/cwd and environment
records (including the Cargo output directory), so its attestation digest differs without changing PackageRevision.

The test provenance key was generated separately from boot signing. Only its
32-byte public key is committed. The private PKCS#8 DER key remains in an ignored
local target directory with mode 0600. Tests explicitly select builder.pub as a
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
a provider closure, promote a package or grant execution. The adjacent corpus now
has a real Rust Startup implementation and a separate QEMU instruction test;
those runtime observations are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `19834fca04c1cc59689234fd5c458d4a45c0a27acae278169ce627a272a36caa` |
| builder.record | 136 | `180aa5ce170878d45b50a803b3710965330304fbe10d95cb35838cde0874c066` |
| cargo.record | 761 | `1d79bf49c1c55db17e3e2558393b1cbc0408dcb145d55c68c9cd50ddb99f0372` |
| codegen.record | 4360 | `dd7ecf628efae051b93ebb8cb45e21a85503c623a87812d18aaaf39a3b11ea26` |
| compiler.record | 1327 | `733348186783416558ee069721211dc101b4bcc186ee6505a6590a7225ab1d64` |
| consumer-no-sections.provenance | 512 | `c6f57ba1486951ec88c1e16bc2906819cca4cd6a5203bbf87db6e37221809374` |
| consumer.provenance | 512 | `99f40e3dbefe903235e74a34915913890a12e4270c014b1a6b7b125f6c4e40ff` |
| environment.record | 249 | `658a107a901a78dae9556c3fe6250876345f32fcca737dc79b67270616fb0490` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `2c5a36799aea0eaa329346aa2cb9f34819421d64e4f5eb6b05dfbcbd976824d5` |
| provider1.provenance | 512 | `5d1f996275affbb1d9873c9303a4c6b9f16ddfbec96fb5e49ca758e3160551f8` |
| provider2-no-sections.provenance | 512 | `cbe48815f39f0b99eb6d745c76891597f467a3ddd650d06d26de4da6aacefe74` |
| provider2.provenance | 512 | `418622b58c26e386e2cf54b5a4f5af3fa2145c7f350e808272f23180bfff2b99` |
| second-cargo.record | 761 | `1f9afb0044071dc69e12518d3ad494e11e979e55f0893d9fb204d85e1e532e03` |
| second-codegen.record | 4360 | `dc6da9474b2706c40f3c2ee75534c526d87d633fd929211d34b918bf797e664f` |
| second-consumer.provenance | 512 | `2ec6aa07cedbafa970a56f06b6ec51050d9fd7c8c8b4442069468cc2ed9aebdb` |
| second-environment.record | 249 | `c51c27bdb246fddebadad94e8760e0cd32b06a50b7aa9dd5e5bd29e51988ea16` |
| source-content.record | 45294 | `04e9b140b9cc2d65447a0400c91ada62b253c1bd0bef7813194dce644d523d95` |
| source-revision.record | 1722 | `734c631df652dfa97a95475d8597b348483bfcd9f3e03e8d71b72601b6de9007` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
