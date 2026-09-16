# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations were signed after two actual local
LLVM/Rust builds. Six belong to the first build's exact consumer/provider manifests;
second-consumer.provenance belongs to the same consumer self revision from a
second output directory. Both builds reproduce all 14 `native-content` self
files exactly. The second build has different command/cwd and environment
records (including the Cargo output directory), so its attestation digest differs without changing PackageRevision.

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
a provider closure, promote a package or grant execution. The adjacent corpus now
has a real Rust Startup implementation and a separate QEMU instruction test;
those runtime observations are not inferred from a signature.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `52ee5225c1a3be7bd84636aec491363395ff720a3cdc0be32fa4bccd5be53360` |
| builder.record | 136 | `f0c0d897a4013f4c1f63763dbc3adece76742742c65dcbfd579b4b12943f64b9` |
| cargo.record | 803 | `72aff3cbfe9f9186497dcfdb7da331c25e72337944894a223a4a6f284b0610be` |
| codegen.record | 4906 | `8f9160e81be554ec74e924a2f900783a7636023905c438a55f6570b622432ae5` |
| compiler.record | 1327 | `733348186783416558ee069721211dc101b4bcc186ee6505a6590a7225ab1d64` |
| consumer-no-sections.provenance | 512 | `461267f8fe2c3ac558bcf3c68dccb9ee631aeef1ebac6b7bf5b86def84bb069c` |
| consumer.provenance | 512 | `7fd3ac54fd4d21b4153830b55236aaa48e4b2370289dfe3d538148febb101310` |
| environment.record | 291 | `f503904289b340a66092feb18e3489219ab9e1cc3faae1dde7ff3cc9ea8c4c17` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `89035047c01d277db5b4576bf40fd06e673954d1b1302aa50556b6f59bf3bb4b` |
| provider1.provenance | 512 | `babeebac81b349dc7e2ae7d65f004ffea7472d954036b391f34aedbb1a53321d` |
| provider2-no-sections.provenance | 512 | `4c225600de44ef7ed94d7d7d8ba377812dede47853d211aa016b823264ecfe9c` |
| provider2.provenance | 512 | `b6c17f58111d891dfe6fde35908b4c47be7a723e72cca79beebd34aca435f6c3` |
| second-cargo.record | 803 | `89d947754400f3ce038ddc7fffdafeb82ec756f9777721aa944f520e3bd33311` |
| second-codegen.record | 4906 | `23e0a9a485a27b86e97928c8948535eead132db35e8295be3f5990d50a84c8dd` |
| second-consumer.provenance | 512 | `4a4bf16742fb53419e59abbfea58d66cc397b464680a89650cd6842bfa446d7b` |
| second-environment.record | 291 | `9be619a419fcd31b19538b9da75fa19241dfedd77facbf812ac1a2c40f0cece5` |
| source-content.record | 49223 | `03ded500d2cc10b4a31b0d1f0d0808d780eac5e2ba585e804f76c75e9a3c3567` |
| source-revision.record | 1722 | `ed85984d9017f6cb109d7e98e866787fd555e44e9ab73f632fc4d5b4154da533` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
