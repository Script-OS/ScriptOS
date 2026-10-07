# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations are from a fresh pair of real LLVM/Rust
builds performed with the package/source inputs frozen for ABI 13 / Requirement v4. Six attestations cover the
first output's consumer/provider manifests; `second-consumer.provenance` covers the
same consumer revision from the second output. The 14 self artifacts, archived
`source-content.record`, and indexed `source-revision.record` were all compared
byte for byte across both outputs before the fixtures were copied.

An earlier pair also matched the 14 self artifacts, but the complete packaging
tests later found differing `source_content_digest` values between its consumer
attestations. Workspace source changes overlapped those earlier builds, so that
pair could not support a same-source claim. Its provenance has been superseded by
the verified pair described in [`rebuild-20261005.md`](rebuild-20261005.md). The
current pair, recorded in [`rebuild-20261007.md`](rebuild-20261007.md), uses LLVM 23.1.1, host Cargo 1.98.1 and consumer Rust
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

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `ee4942ab2b39404e5648b4f4fa3aab71b4b313fa31d7495eef4b5a06b53f61e4` |
| builder.record | 136 | `3a9e9d739d244121a1ae12b4d27424b5bf37527c36af911f79465b11c25cef1e` |
| cargo.record | 752 | `8f962f515dd57ef1f2cc2536551d6a0d3894f387a9710a3bc06cf83204c3466e` |
| codegen.record | 4243 | `8844a48b39556588ad5c5bfbef583df0fd37a3c46263c2d714b231cdacf6f780` |
| compiler.record | 1331 | `98c55b27edc0133f98e387b64c2b5641a82d5cd337c7a6633925424e9109a4b2` |
| consumer-no-sections.provenance | 512 | `0461adf8b66403d0f60a7f9bfb9e27ffd26e4fe96bceb3ce38fb064ea33f84ad` |
| consumer.provenance | 512 | `92d83f1ee03707ce462a584cac1238f6c70fae0480a2f235a0b0872970df8598` |
| environment.record | 240 | `a2f2d7c0230d74609a3f500f136a39cb684481cb7d9fdb62dcefc16edd5fcfe4` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `0b79a006cb9776ea1d76aa98fab314798d984dbd8e0b324153eaf56e10952fa1` |
| provider1.provenance | 512 | `ec9d5cd6b98bc85f8f4da9125ab4d619b2b1c5f4b69f9324805f307d28e425fc` |
| provider2-no-sections.provenance | 512 | `139b3779bbab6a08c2210dcf86750c50faa2e14b95d39367d5b009a3f0ec5177` |
| provider2.provenance | 512 | `2614a05800c265cf40803dfafda07be3fd17ab903197636928c7b5b072d7004b` |
| rebuild-20261005.md | 9248 | `7640c507d6f871fb5313a95f634c3ceae483d30a8b6a59c79bd015b0eb2d4c1f` |
| rebuild-20261006.md | 3697 | `76eed22e23ad472a6181133bea3f74bb550144faaded45359cc3320d75b7034b` |
| rebuild-20261007.md | 3194 | `9c9a0514a94da5270bf8caa821ccd1a1eaa3c71ec45e163c08ad07b1bf03ff72` |
| second-cargo.record | 752 | `88889b2af0d10179d2dbd2039453ec719c9526de3c6007e343cf27c1675dd6cc` |
| second-codegen.record | 4243 | `278053031069162cd05c51b48ac8db9f5fac7a7b3ba8bdfb823de6b482f2704e` |
| second-consumer.provenance | 512 | `88728ab836428d15297a7670b6dd6bf9c2f523167106a0a42a548191659a7687` |
| second-environment.record | 240 | `fb8589cf106daa6a0eeab28d788da36b0dd2432895a3533b829ff7675d8584bd` |
| source-content.record | 51498 | `57d8dce6eff20d6ac5da0130e694317f59b1ca40a8ce104f24a776f201294158` |
| source-revision.record | 1722 | `1aa9efd697cae8fc1d34e185a4afbca0781b5aff0f603770052db1143dbdfc12` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
