# Detached Native build observations

Current fixture production: Native ABI 19, 2026-10-15. The original content corpus producer ran twice in fresh `target/native19-fixtures/content-a` and `content-b` directories; all fourteen retained self artifacts and complete source-content/source-revision/rust-source-inputs records matched byte for byte. The original closure producer and independent note-carrier generator also completed. ELF, manifests and Ed25519 provenance were regenerated from source, without header patching or checker changes. The existing, explicitly labeled Rust LLVM integrated assembler adapter is not clang; its identity and actual commands are retained. No Guest ran. Prior Native18 fixtures were archived with SHA256 identities at `target/evidence/m1-20261014/native18-fixtures-before-native19`. See `target/evidence/m1-20261014/native19-paired-content.json` for the actual paired result.

The earlier records below describe their historical generations.


Historical fixture production: ABI17, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](rebuild-20261012-abi17.md).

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
historical ABI17 pair, recorded in [`rebuild-20261012-abi17.md`](rebuild-20261012-abi17.md), uses LLVM 23.1.1, host Cargo nightly-2026-07-20 and consumer Rust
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
| builder.pub | 32 | `2506af8d0cd2200c35dc335cb957223c71c8d3064184941297d409220d8ef153` |
| builder.record | 136 | `e34703680f180fb04446bacd7ddcd7a66d07fa49e8258a14b73a6e3224aeca1f` |
| cargo.record | 915 | `28eaffbc1ec2660a51050deba00039aa0105d778a1078765e088f9eee09728c4` |
| codegen.record | 5282 | `eb8256e2b370109de86cb0d65310d398329e9b15d827b29aa16caa700a9d6f9b` |
| compiler.record | 2288 | `5984cddbd055c9e3c08e2788b649b1846e0a7739802a643ba3146cedb9401fb4` |
| consumer-no-sections.provenance | 512 | `261bfc0351ed5972d475757904f0f58385c21f5e777505b79a08bfe133e11e4b` |
| consumer.provenance | 512 | `99d81efabcf1087559a5bd7b71287a758df1860b42566479aa140f7aa86803e6` |
| environment.record | 240 | `d8ef72f7c5431c09fd67cdb97cc26ba62d7f7ce1d85d03e91a20ed47ad6cd18e` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `dc05b34cabc5ff00f7a227fcf677767a2499da901d2d1c5935869c30fa976e2c` |
| provider1.provenance | 512 | `3e3a26dcdf98fc6b70fc99eaf57c41226e5ef625d295d824a0c6ac7d4b5046f4` |
| provider2-no-sections.provenance | 512 | `8c7cb3ce950735d7936a408eff7146853eb0e7ca8ca25de72cf24c4ec5fdb441` |
| provider2.provenance | 512 | `fedbef869b2acaedc7bf20ffe25ac49838728c42fe343c5b9edd0d7e60ec05bf` |
| second-cargo.record | 915 | `e4aac20a3cfad439058a9992bfec9d15dfdddef0c073ff20481c31439906f413` |
| second-codegen.record | 5282 | `ebef875094aa1a3344171414b375e282ea1386ada88b3f1a93912324e5af222a` |
| second-consumer.provenance | 512 | `fc1f1b05411fbb29c1fc0c9ebcbd67d89ac94ad98e2cec555e0add45f6e676f3` |
| second-environment.record | 240 | `6392674d9c137e327ed28aebd925c70a31c2e8743bf53cac12da7d6ba4325065` |
| source-content.record | 53567 | `dce9f00518f33de447bb3bd3d0c39a9eef15c2cd03889d9e4303013907e3355e` |
| source-revision.record | 1722 | `64498de2b53161605ec28ab82d09f5aa230965bc48abe01f6056db60d18c8503` |
| target-spec.record | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |
