Current fixture production: Native ABI 26, 2026-10-23. The current files contain the first execution's six detached attestations and the second execution's consumer attestation. The fourteen self artifacts and three source records matched byte for byte across both executions. The second execution's actual Cargo, codegen, environment and consumer provenance outputs are retained under the `second-*` names. Each producer verified its generated attestations against their manifests and the selected test public key. `builder.pub` has SHA256 `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b`, matching one of the two existing machine-approved provenance keys.

## Native ABI 26 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `builder.pub` | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| `builder.record` | 136 | `878c491cf23c7cd801179e6d4015f6a40f3e47e5377d249ac972750c1fad5089` |
| `cargo.record` | 718 | `437aaa20ab93828e12f6bddb18a9ee960bcb56148683f8f148af8f8aff7c1e14` |
| `codegen.record` | 3801 | `a5be968df2aa7ac405b92d172c3342a5b2e4c3d8188681d72db5aff961fedd37` |
| `compiler.record` | 1331 | `bb18fa42bf46c26535d8ac6da12cc1f8021126cbce285a2eb294f105dc04540c` |
| `consumer-no-sections.provenance` | 512 | `e9d32fcfe6fcd940f871becdc62b7c09b3ad606a65d0ca3501e4b38434a68fa5` |
| `consumer.provenance` | 512 | `2327c9a30babb2c2a41a1018321f5f5a4b0b6f540edd7fd8dcd544acade5710b` |
| `environment.record` | 206 | `66cfe49a12ee54dbacc1599b60e7136a0895ad3a7f37391d615bc0cb949952e0` |
| `linker-script.record` | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| `provider1-no-sections.provenance` | 512 | `6154189301c3e29fd8639d4584f75642beb1888d3673fecfe04df9470b6c49f8` |
| `provider1.provenance` | 512 | `608e768d7414bcb8c7013dd4f4ae0e2d798c09567453006c6bc1050bbe45044c` |
| `provider2-no-sections.provenance` | 512 | `95ee1777103bfb7289569401542da46c15f5dfb69307e2f5f037915ade54ada0` |
| `provider2.provenance` | 512 | `577beeb6636df342691ce73432fc05748c544fbfa2bf7f44d6e0333a9bc196e5` |
| `rust-source-inputs.record` | 13033 | `10f931d00ca3ca12478fb6a39c71e07d3dc3b2a87244481c99324dfa5c23d660` |
| `rust-tools.record` | 458 | `fd1780256bf24240889e1273e35db29abc591a8157094a7bd6650178bb8c9753` |
| `second-cargo.record` | 718 | `9e59591b4ed3b2865229a6a6e6fb8ae8ce540f55b75e2cd3a18b38179f6453cc` |
| `second-codegen.record` | 3801 | `50cf65f190fc65669971b88b711d57d6fda56ddbc352bf028c0f5281581807be` |
| `second-consumer.provenance` | 512 | `23bd6d33ada33d76e14948e944dddbafd5131ffee422d9f040ed219abff376cd` |
| `second-environment.record` | 206 | `6af59acaac394e1de68154862fe003444cf487943ece4e31e20a21e6f6f186f0` |
| `source-content.record` | 55804 | `431ebacbde7774fa76d7fbfda7a5db8f061221d02d4a5bd7dfc7a69e6b967449` |
| `source-revision.record` | 1722 | `be6b639e0f58d8d54d56deb0736b9333a9c8d5e21b02d7c6af146f3958d0c795` |
| `target-spec.record` | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |

Historical fixture production: Native ABI 24, 2026-10-18. The original four producer commands were retained: two paired content builds, the closure build, and the independent notes build. The paired outputs cover fourteen self artifacts and three complete source records and must match byte for byte. Producer key use is confined to the original producers; this run records key metadata only.

The 83 public artifacts were installed from the original producer outputs with no header patch. Prior installed artifacts and all four prior READMEs are archived under `target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/fixture-production-v1/fixture-before`. See the [Native24 completion custody evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-completion-custody.md). This corpus production alone does not certify machine resource budgets or full M1.

## Historical Native24 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `builder.pub` | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| `builder.record` | 136 | `878c491cf23c7cd801179e6d4015f6a40f3e47e5377d249ac972750c1fad5089` |
| `cargo.record` | 818 | `f67d32e33e920669c7575083dea0098e4d6ca21c1421007ce7fffb24878211f5` |
| `codegen.record` | 5101 | `f66c1106f869d9798bb8edf5c22d1e545b1f219239f54d5bac507b9a0543e454` |
| `compiler.record` | 1331 | `bb18fa42bf46c26535d8ac6da12cc1f8021126cbce285a2eb294f105dc04540c` |
| `consumer-no-sections.provenance` | 512 | `90bfda4a626c5bcaef843fa76e10a475172c5cee9be16f350b076080999654e0` |
| `consumer.provenance` | 512 | `c993c24a1f28b37f6e177eecd151a729efc035f3bee76d425fd743e1f023f3e9` |
| `environment.record` | 306 | `afae3d20efebf93dcb77f11626bfd98d6ab98c5a74eabc14f6c5eeb0638bbb86` |
| `linker-script.record` | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| `provider1-no-sections.provenance` | 512 | `6552f69c3a0a1c87e895f3f87367b75a95881ab083b9f3b0a1c4014f05ca4899` |
| `provider1.provenance` | 512 | `2de48d14f98c6f22b40a1754adaa3dd05ea96afcc7d3b1b761c1103f597b95f5` |
| `provider2-no-sections.provenance` | 512 | `101e4a41e10fb2c91892cd7e5f351c91d00f0a69a6174f62c9ccad7ac99a8a70` |
| `provider2.provenance` | 512 | `cd5257eb4720f446d9c0f0f5c5b36190fcaf604d4fd1eae036eba747344120e3` |
| `rust-source-inputs.record` | 12618 | `40313a67ea22a924f670ad35c882c6011a21d36a3725d094e1d911e76db44a41` |
| `rust-tools.record` | 458 | `fd1780256bf24240889e1273e35db29abc591a8157094a7bd6650178bb8c9753` |
| `second-cargo.record` | 818 | `7848f0fdc0082a39fda9b744edae528a7cdd78f38d7df1b6a8a14faa964c8fb1` |
| `second-codegen.record` | 5101 | `de953d9ec816e35ee63120805ffe79792c8ec19fae36e6264bc3954c1048a822` |
| `second-consumer.provenance` | 512 | `f9450720a179dfb0608f38f1afcfc11c388bfa8939266ac0c16897c26c6cbe1a` |
| `second-environment.record` | 306 | `6549ac5faf60578315f802abb0a6c6c6820f32c32b5db3b217d8d8a5754a02aa` |
| `source-content.record` | 53775 | `121041f94abd92a8db71dfb3689a18e82c77f5912bab7654098ca5e21937b74b` |
| `source-revision.record` | 1722 | `585bdb7b0f7f6eacfd90618e3f2bc4e612f722aa3709f3a8d63c62fe34e250cc` |
| `target-spec.record` | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |


Historical fixture production: Native ABI 23, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Real Homebrew LLVM 23.1.3 tools rebuilt the public corpus from source. Original producers alone consumed the existing external test provenance key, distinct from boot signing; no agent read or hashed private key bytes.

The 83 installed public artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/fixture-production-v3`. The previous public fixture files are archived there in `fixture-before`, with exact identities in `fixture-before.json`. See the [Native23 wire evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-active-reclaim-wire.md). No ELF or manifest header was patched. No Guest ran; public corpus production does not certify machine resource budgets or full M1.

## Historical Native23 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| `builder.pub` | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| `builder.record` | 136 | `878c491cf23c7cd801179e6d4015f6a40f3e47e5377d249ac972750c1fad5089` |
| `cargo.record` | 815 | `b5b72540c5924380813fb6daa76aa49ccf8112adf5b3dc7d9ab347e0047198a5` |
| `codegen.record` | 5062 | `f88f882f0aa8a6b736f187c44b9c79b44dbdc06943d79f4f0fe50e8898e90edc` |
| `compiler.record` | 1331 | `bb18fa42bf46c26535d8ac6da12cc1f8021126cbce285a2eb294f105dc04540c` |
| `consumer-no-sections.provenance` | 512 | `19e9825db9e86c8ab7133daff02c9c0cd1cbebc3066ae08e00b6d58ce982b250` |
| `consumer.provenance` | 512 | `ce12fc9bc2e0f92c9b956d2b45e4f88deefe85b1885720db2730d35e9ab02d0f` |
| `environment.record` | 303 | `662072af0683d4fbbccf14960a73df94b8a5ab6309f436c14c9f1cbd800adbff` |
| `linker-script.record` | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| `provider1-no-sections.provenance` | 512 | `8e11a36ed36653e1c302aacc1c9ac3e7018513b3a519301d0547a6e3e804d5f1` |
| `provider1.provenance` | 512 | `33b77a3f9d6b25863740cde68494df4d50677dc3251e768f5a33b857e9947a93` |
| `provider2-no-sections.provenance` | 512 | `8fc7991cbec9230bbefbdd015f049d88947f9a5812cb6316c419dbaa894d924b` |
| `provider2.provenance` | 512 | `04c76c1e019995d3969c58a38b2e4afbba730f068ba62d5596e4980b5da99ae4` |
| `rust-source-inputs.record` | 12618 | `1dfd15bdeb75ba87effda9f217f16b8eb116a9110846c1b8a45b0659ca682183` |
| `rust-tools.record` | 458 | `fd1780256bf24240889e1273e35db29abc591a8157094a7bd6650178bb8c9753` |
| `second-cargo.record` | 815 | `04564c7087bcf33a81744ce4daa20c66416d3c030e901367e9a5da2bb21c75bc` |
| `second-codegen.record` | 5062 | `2d3e682166cf9b4085c2e8b8192efe7a17a9fa335bcc71500dfef4e1112fcb0f` |
| `second-consumer.provenance` | 512 | `17d3576cc1b206249df338e4c532396fffa40907cdb03e8cfad31a998d8deb15` |
| `second-environment.record` | 303 | `74aefae757556b34439ba6cf60e7a0a7ec1f113a1b40f852c1ce48a95d3ef568` |
| `source-content.record` | 53775 | `05a63230b4da128f2c932afff9379d79801f0e33262d80dd6bd08ec0a0f41677` |
| `source-revision.record` | 1722 | `42d767fda70c7e8873d2fd5a0c7893722af28e45cf3a57bd3f369b086a0afcf1` |
| `target-spec.record` | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |


Historical fixture production: Native ABI 22, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Actual Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy rebuilt notes, manifests and detached provenance from source; no ELF or manifest header was patched. Original producers consumed an existing external test provenance key, distinct from boot signing; no agent read or hashed its private bytes.

The 83 Native22 fixture artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/fixture-production-v1`. All 96 prior public fixture files, including the original Native21 READMEs and generator, are retained in `fixture-before`. See the [Native22 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-discover-wire.md). No Guest ran; these fixtures do not certify thirteen-root machine resources or full M1.

Historical fixture production: Native ABI 21, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. This rebuild used real Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy. Three obsolete Native20 integrated-assembler records were removed. ELF notes, manifests and detached provenance were regenerated from source; no ELF header was patched. The fresh external test provenance key was consumed only by the original producers and is absent from the public outputs.

The 83 Native21 fixture artifacts match their retained producer outputs under `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/fixture-production-v3`. The prior 86 public artifacts are preserved under `fixture-before`. See the [Native21 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md) for production, paired equality, installation, machine catalog, failures and validation boundaries. No Guest ran. These fixtures do not certify thirteen-root production artifacts or full machine resource budgets.

Historical fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: Native ABI 19, 2026-10-15. The original content corpus producer ran twice in fresh `target/native19-fixtures/content-a` and `content-b` directories; all fourteen retained self artifacts and complete source-content/source-revision/rust-source-inputs records matched byte for byte. The original closure producer and independent note-carrier generator also completed. ELF, manifests and Ed25519 provenance were regenerated from source, without header patching or checker changes. The existing, explicitly labeled Rust LLVM integrated assembler adapter is not clang; its identity and actual commands are retained. No Guest ran. Prior Native18 fixtures were archived with SHA256 identities at `target/evidence/m1-20261014/native18-fixtures-before-native19`. See `target/evidence/m1-20261014/native19-paired-content.json` for the actual paired result.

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

## Historical Native22 fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| builder.record | 136 | `878c491cf23c7cd801179e6d4015f6a40f3e47e5377d249ac972750c1fad5089` |
| cargo.record | 808 | `6e2b60e0657a1f9c7d0c94a55d58c47b516317506e7ad5bededf6c7645434b67` |
| codegen.record | 4971 | `497d83c29b30ccad4db8eec2a3ff42962a47b30e94861a1e936e59f83890a82e` |
| compiler.record | 1331 | `bb18fa42bf46c26535d8ac6da12cc1f8021126cbce285a2eb294f105dc04540c` |
| consumer-no-sections.provenance | 512 | `55cd83d1000970a76e356659470969c5be3fb71f43ae4957c3a47eaf8a521018` |
| consumer.provenance | 512 | `ed12b510c272114dcebb3300b33e98ca23775bc23df1da6f26cb053cd9f3d157` |
| environment.record | 296 | `0c7dddaa34b0636dc50c4febfeb45c4ff83ce2913f098706431180bfb44abbf0` |
| linker-script.record | 167 | `08fda1f5bd493b23df718400003f9ca6ba0f491eb938fc2eaa1a112399865893` |
| provider1-no-sections.provenance | 512 | `2291bf077221f664f274b1f625d3efb75e7f15b09c39d3f7dcaf47c33458d2a8` |
| provider1.provenance | 512 | `f23cafb62642fc7f01b2b6db18085452e68dbc16121f367734483f190648f585` |
| provider2-no-sections.provenance | 512 | `225ae9ff2080be64d50c010a2f5e508ac1f5ae9fe168192ddd1016c88f39f389` |
| provider2.provenance | 512 | `9a87b6164488029d4c262a1c3c1daea0bc19cf20fccfb3d223bef561a8a2d4bf` |
| rust-source-inputs.record | 12618 | `afacbb35cd7f13e7f91c0f1f4f1455902b81c4cdf7b49c0990c88d2bcb2be8be` |
| rust-tools.record | 458 | `fd1780256bf24240889e1273e35db29abc591a8157094a7bd6650178bb8c9753` |
| second-cargo.record | 808 | `935abdee150dfccfb3015e269e48fbd61a7dec37ec7573ebaa452e270ac8ce12` |
| second-codegen.record | 4971 | `93d84525066ae6b44e138d2df0ad15cf3159343fe15745fe666262b46b49cca5` |
| second-consumer.provenance | 512 | `e0b873d08a39750b50aa228bf7cd1b2167a4e034b2721a9ce761568a171b5273` |
| second-environment.record | 296 | `3680e9c412907605e3afa9046cb38df1c68ff885ef09c35c07e3b1203a3a0078` |
| source-content.record | 53775 | `0f3747ea919cbba4c4e5cbaba1bfe75b61c8531b943b975a7532b5f30b083837` |
| source-revision.record | 1722 | `a377c616338c672efa237a65b848f75957b776df6c44f5bcaf32386e9f6351f7` |
| target-spec.record | 1001 | `6f5d3118b12fc3b2e91e2346caa7dca9665f4097a35d541c6dd2d48ee7ac4753` |
