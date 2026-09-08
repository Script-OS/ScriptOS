# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations were signed after two actual local
LLVM/Rust builds. Six belong to the first build's exact consumer/provider manifests;
second-consumer.provenance belongs to the same consumer self revision from a
second output directory. Both builds reproduce all 13 `native-content` self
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
inputs, the Rust consumer/shared entry source, actual custom target and a hash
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
They do not prove arbitrary build claims true, admit fixture profile IDs, select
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
| cargo.record | 746 | `2165ca9973a79025d87c57f90a6b36381011765b644221df0114a02ff655d689` |
| codegen.record | 4165 | `00980f0df55b6af836606c55c1c81942dabe33612b0efd54a3626ffc17080ad3` |
| compiler.record | 1327 | `733348186783416558ee069721211dc101b4bcc186ee6505a6590a7225ab1d64` |
| consumer-no-sections.provenance | 512 | `702338cec25583c2e6d5416a8f2903d62d07763d5513c865ac5762f5d9e6ee40` |
| consumer.provenance | 512 | `bd6367d7dca3b932734ebcfdaace05dc998127ffb0c0a201ac2961006fddb86e` |
| environment.record | 234 | `aa9b5ad307d4a37c1e6a8777db170c81d45ffaae19e62f36149fffbbba530ca1` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `9831d2a86044b8efe3e6ee3394afc2bb07eab64fda72d88f99c7f1e8a7fd57e7` |
| provider1.provenance | 512 | `2d96f55882a16c51f62c87515c1c8b262e2c8aee2f409c211a9678772ead9b48` |
| provider2-no-sections.provenance | 512 | `e90165a7a7c0525aee2beb7d83124b14ecc65a9ef65d5b72f43b0fc1fd47ed14` |
| provider2.provenance | 512 | `b056b76fe83c8f52193fa6fb5fad06846f53f2124752098f0783437062b54412` |
| second-cargo.record | 746 | `872a20cd7633904bee1912ac5612e984db6bb4e22245dcbfcf47bc3d603ddcab` |
| second-codegen.record | 4165 | `a63d51fc7a5472373ed0a0f4aa480e110a1e84580d4645cbb184b39fcafe9c0b` |
| second-consumer.provenance | 512 | `840836dc2728810d7f208e63519a52b4dba6ecc2caeda1632a1e0f36b1d25d00` |
| second-environment.record | 234 | `98e6c3f327bd4b8d3f442adc2769d58877c541e8d458c6f0377d7ac3f32d9454` |
| source-content.record | 41119 | `c688a59131055553ed902eecce3dc081796fe2f247a8891673c5d5bd8107fbff` |
| source-revision.record | 1446 | `15bd33577d029fc10df40ac64ae572f1fe67462b91f6514d71a069c3e83c9aba` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
