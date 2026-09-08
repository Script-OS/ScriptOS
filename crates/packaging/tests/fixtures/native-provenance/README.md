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
| cargo.record | 746 | `5e39dc13f6cfa27bc77097f617c4aafdfe7829b4786208a11e32016fd57b0fba` |
| codegen.record | 4165 | `b4ffc4f5a711efe3851028086fb1b1671d76ebf5d7f1faad73a03af7cd652545` |
| compiler.record | 1327 | `733348186783416558ee069721211dc101b4bcc186ee6505a6590a7225ab1d64` |
| consumer-no-sections.provenance | 512 | `b3e816a9a247a9b4c022fc327018052ab491ab993a68621ff63d99273b2175f2` |
| consumer.provenance | 512 | `7be44e25ebfd5f1589a5ad02253e3a4d58a7eb96e9e1fd97eddee16588f0c3c2` |
| environment.record | 234 | `e3ed7418763ace728129c0145f9a65f6f75456b8707ce9b515492e67574007f5` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `a1e51a1f886be5f8966be96d3279f457a95b0bf5933760dee24e91d075371b86` |
| provider1.provenance | 512 | `2012713454fd64735ad699480bcaa89fcebd6c5b16940ecb598d06b39b87786a` |
| provider2-no-sections.provenance | 512 | `0ab948b7d93f5ea327f2241bc77213954b9f27623aedc4619234b94d9a8b7ccb` |
| provider2.provenance | 512 | `bb0f14b6c2ef1021912f3c7aa079faefa3b8be87a911f0acf170e5562ea9ca0b` |
| second-cargo.record | 746 | `9021dbbf0951117eccaac70daf5f772f1c5b5c3fb3a42a1ed445f506c1945164` |
| second-codegen.record | 4165 | `88e71edbca101200e6442e0d6ad75cc66bbb53c22f35fa0d5ba52d711f47b31f` |
| second-consumer.provenance | 512 | `3ceb24bc3e6af2052abefe3a2f5c1f252386ee33b04052f5d7654ee04a6eabbf` |
| second-environment.record | 234 | `13bdd1173d5390660e3580be34a17bc3afba5bfc7a4be1e65f45e1036490e391` |
| source-content.record | 41372 | `b5f2f53b216529281a2e9e5037c9f13fa2e7d6302cd45a2ef787e149082bcd7d` |
| source-revision.record | 1446 | `a5db872299631a105e06625abf6ab244b80872e8777c3b556c3a8515912e27f8` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
