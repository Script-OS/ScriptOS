# Detached Native build observations

Current fixture production: ABI16, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261012.md).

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
current ABI16 pair, recorded in [`rebuild-20261012.md`](rebuild-20261012.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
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
| cargo.record | 779 | `6211c8ba14c44bc1b49e0a7b13e7b22f7a3a1edbdb8ff8f77c4f99806a107ce0` |
| codegen.record | 4594 | `de4e9ae5dbe5398602b07c5f2bc2e627c6e49cb2c3f58230922b32bed72cfbb7` |
| compiler.record | 1331 | `c707e6efece6793bcf730839a11c9495e4fe3c7df1cf5f3a0afe8fee78feb6e1` |
| consumer-no-sections.provenance | 512 | `5fe09e051b2e0edd2113f8bc498ef5dee760ad457d53e9e0fec29f51bbb00554` |
| consumer.provenance | 512 | `26c37e66934d4743cec17c628ed7841154ececd92db0437190b1326942805819` |
| environment.record | 267 | `c9d094f0df075c6484eed07c6c0e35770283a207d3016ce53b40df7fdeef2991` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `e518133a5fe6d795bc1bb39712bf86aab5db7647bbf77fe63fa3b6761c5e5ab5` |
| provider1.provenance | 512 | `b79fbc30fba424d7e5436a7815270d582a1ca5413ec851931389c9c7d50367ee` |
| provider2-no-sections.provenance | 512 | `8cea3356afd14fa586da8207217d93fedcba9c04dac29b6d49190164785433ec` |
| provider2.provenance | 512 | `10e1e23868e295acabe3c186d93773909e41c078e9f2969b450b91ae2ec1e02d` |
| second-cargo.record | 779 | `3e29b0a0282a93de88808a541c1ca791da40fb593769f085660fb37175f14e67` |
| second-codegen.record | 4594 | `6ecb004085643beb9f926b21feda4f06a41ee8aa2cc439b47a40c55f44d91123` |
| second-consumer.provenance | 512 | `2d258055ac41da40f172081fb736339a3884f5e248f3d959ee52333cfca3b702` |
| second-environment.record | 267 | `5b9452c60e855f9b0bf2ce0acc8c33dfd87f3068640546c439608bb4ee0247f7` |
| source-content.record | 53049 | `0572677ba490ef105c6983ccab41c2d7131a5301e29dc13cc827d150860ece80` |
| source-revision.record | 1722 | `2c8d44a15dcdf1f71bd831c175244c4ff88576fdf0cb866eea699695cc0fa96c` |
| target-spec.record | 912 | `566dd3a2610bad81f67883fc3d8700ec634ccdff8a42e0d1260319c36fef14a3` |
