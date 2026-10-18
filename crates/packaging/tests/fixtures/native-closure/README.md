# Real Native code closure corpus

Current fixture production: Native ABI 22, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. Actual Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy rebuilt notes, manifests and detached provenance from source; no ELF or manifest header was patched. Original producers consumed an existing external test provenance key, distinct from boot signing; no agent read or hashed its private bytes.

The 83 current fixture artifacts match retained original outputs under `target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/fixture-production-v1`. All 96 prior public fixture files, including the original Native21 READMEs and generator, are retained in `fixture-before`. See the [Native22 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-discover-wire.md). No Guest ran; these fixtures do not certify thirteen-root machine resources or full M1.

Historical fixture production: Native ABI 21, 2026-10-18. The original content producer ran twice; fourteen self artifacts and all three complete source records matched byte for byte. The original closure producer and independent note generator also returned RC0. This rebuild used real Homebrew LLVM 23.1.3 clang, ld.lld and llvm-objcopy. Three obsolete Native20 integrated-assembler records were removed. ELF notes, manifests and detached provenance were regenerated from source; no ELF header was patched. The fresh external test provenance key was consumed only by the original producers and is absent from the public outputs.

The 83 Native21 fixture artifacts match their retained producer outputs under `target/evidence/m1-20261018/ordinary-pm-target-capability-v1/fixture-production-v3`. The prior 86 public artifacts are preserved under `fixture-before`. See the [Native21 implementation evidence](../../../../../openspec/changes/c5-native-application-launch/evidence/20261018-ordinary-pm-target-capability.md) for production, paired equality, installation, machine catalog, failures and validation boundaries. No Guest ran. These fixtures do not certify thirteen-root production artifacts or full machine resource budgets.

Historical fixture production: Native ABI 20, 2026-10-17. The original content corpus producer ran twice in fresh `target/native20-fixtures-v2/content-a` and `content-b` directories. All fourteen self artifacts and all three complete source records (`source-content.record`, `source-revision.record`, and `rust-source-inputs.record`) matched byte for byte. The original closure producer and independent note-carrier generator also returned RC0. ELF, manifests and detached Ed25519 provenance were rebuilt from source without header patching or checker changes. The explicitly labeled Rust LLVM integrated assembler adapter is not clang; actual tool identities and commands remain in the records. External test provenance keys were consumed only by the original producers and are not included in the fixtures.

The 86 existing fixture artifacts were installed and verified against the producer outputs. Both disposable content `rust-build` trees were recorded and removed with retained outputs unchanged. Prior Native19 files remain archived under `target/evidence/m1-20261017/native20-hardcut/fixture-before`. Production, paired-equality, and installation receipts are `fixture-result.json`, `fixture-paired-content.json`, and `fixture-install-receipt.json` under `target/evidence/m1-20261017/native20-hardcut/fixture-v2`; cleanup is recorded there in `fixture-cargo-cleanup.json`. The earlier Native20 v1 producer outputs are retained, while v2 includes the final independent Shared wire goldens and SDK Reply-close source. No Guest ran. The new machine catalog, thirteen-root Native resource gates, and Guest behavior require separate validation.

Historical fixture production: Native ABI 19, 2026-10-15. The original content corpus producer ran twice in fresh `target/native19-fixtures/content-a` and `content-b` directories; all fourteen retained self artifacts and complete source-content/source-revision/rust-source-inputs records matched byte for byte. The original closure producer and independent note-carrier generator also completed. ELF, manifests and Ed25519 provenance were regenerated from source, without header patching or checker changes. The existing, explicitly labeled Rust LLVM integrated assembler adapter is not clang; its identity and actual commands are retained. No Guest ran. Prior Native18 fixtures were archived with SHA256 identities at `target/evidence/m1-20261014/native18-fixtures-before-native19`. See `target/evidence/m1-20261014/native19-paired-content.json` for the actual paired result.

The earlier records below describe their historical generations.


Historical fixture production: ABI17, 2026-10-12. Original producer executions returned RC0; no guest was run. The paired equality covers the content corpus's 14 self artifacts and two source records. See [rebuild record](../native-provenance/rebuild-20261012-abi17.md).

Generated by `crates/packaging/examples/build-native-closure-corpus.rs` with local
LLVM tools and an explicitly supplied test Ed25519 PKCS#8 DER key. The historical 2026-10-07 ABI 13 / Requirement v4
rebuild used LLVM 23.1.1 clang/llvm-objcopy from `/opt/homebrew/opt/llvm/bin` and
`ld.lld` from `/opt/homebrew/bin/ld.lld`. That historical output binds kernel
ABI 13 and Startup ABI 2 with the canonical Requirement v4 digest. The host generator used Cargo 1.98.1. No private key
is included. Each full and section-stripped package has its own manifest and
detached provenance. These are host format/selection/relocation fixtures; the
entry stubs do not claim to implement the ordinary application startup protocol.

`e` has two actual `DT_NEEDED` imports: `answer@LEFT_1` and
`answer_alt@RIGHT_1`. The linker inputs `a` and `b` export one symbol each under
different SONAMEs. They are build inputs, not deployed packages. Both exact
Content requirements select package P's complete two-symbol contract. `p` has
two executable objects with different manifest paths but the same ELF bytes.
The checked graph can therefore choose one shared executable, two variants of
one node, or variants belonging to two distinct nodes with identical package
contents. SONAME does not decide the actual provider.

`ce` imports `alpha@SOS_CYCLE_1` from `ca`; `ca` imports `beta` from `cb`, and `cb`
imports `alpha` from `ca`. The builder first links a seed DSO, then builds both
versioned dependency edges, emits exact ScriptOS notes, and relinks both final
libraries. The code uses a bounded depth argument and needs no constructors.
Each cycle package contains alpha and beta contracts followed by its ELF object.
Entry packages `e` and `ce` append `z/entry.contract` Metadata and reference it explicitly
from manifest v2. Their descriptors require ProcessSelf slot 0, Namespace slot 1 and
NoEnvironment; these do not claim actual CAP staging or startup implementation.

Tests pass the complete self/profile/provenance gate, derive closure members and
map each Content slot to its real note/NEEDED ordinal before materializing every
member. They check individual relocation values, final permission flags,
sharing, cycles and all six package-node permutations. These checks do not
install MM mappings, seal a NativeLoadPlan or grant execution authority.

From the repository root, with LLVM and the stable Rust toolchain on PATH:

```sh
/opt/homebrew/bin/cargo run -p packaging --example build-native-closure-corpus -- \
  target/native-closure-rebuild /absolute/path/to/test-key.der
RUST_MIN_STACK=33554432 /opt/homebrew/bin/cargo test -p packaging --test native_code_closure_corpus
```

The output directory must not exist. Use a test key authorized for local fixtures;
its public key becomes this corpus's explicit test trust input. To replace the
corpus, copy only the ten checked ELF/manifest/provenance triples (`e`, `p`,
`ca`, `cb`, `ce`, with full and `-no-sections` variants), the three ABI contracts, `e.entry-contract`, `ce.entry-contract`,
`builder.pub` and the nine `.record` files. Preserve this README.

`source-content.record` contains a length-coded archive of the actual generator,
its support modules (including `entry_contract.rs`), assembly, version scripts,
ABI/EntryContract descriptors and native note inputs.
`source-revision.record` indexes their hashes. Other records separately capture
LLVM binaries/versions, target flags, commands, linker inputs, local environment
and the public test builder. Cargo does not compile these Native payloads; its
record explicitly identifies that fact and the host generator invocation. This
is a local observation, not a hermetic-host claim. The 2026-09-13 rebuild used
`SOS.RV64.ABI.v2`, kernel ABI 10 and Startup ABI 2 from the shared requirement
and entry descriptors. The 2026-10-06 ABI12 and 2026-10-07 ABI13 rebuilds are historical; the latter binds
kernel ABI13, Startup ABI2 and Requirement v4. Each full and sectionless variant passes the current
self/profile/provenance gate; attestations change with the recorded invocation,
environment or test signer. This closure rebuild was performed once; the adjacent
ordinary native-content corpus was rebuilt twice and compared byte for byte.

## Rebuilt fixture identities (2026-10-07)

## Current fixture identities

| file | bytes | SHA256 |
| --- | ---: | --- |
| alpha.contract | 503 | `cef2e3c2d02ecb601b0aeee1b275af19671c0c26b4039a7f232d2c4d01e24f17` |
| api.contract | 562 | `0313022cb18e55698bcd7a9c4a6aa1f3bbadaee13fdf477bc866d40febf2ae2d` |
| beta.contract | 502 | `8bf73ce57715e11d7da00512b92661a5516f7a7a67f3d4cd95f07b07d292aafb` |
| builder.pub | 32 | `64604158780027a8b39331a01492f0640481db8a32dad05fdea7da1495bcd14b` |
| builder.record | 123 | `b18b740b9dec0c5bb570170a48cf62cb8504186bc184b98c975185ea05d55b4a` |
| ca-no-sections.elf | 1860 | `bc84e986054740b959f7176679df7db1530af4c24cfcfb4332f79c90470cbde5` |
| ca-no-sections.manifest | 1664 | `bfaca3bf9f6782aee2b949cb0b5c6b5e4d79089871143e86ad3390095863632b` |
| ca-no-sections.provenance | 512 | `540975399f82e85e75d74323c61f938c2fc1bbfe4fe8ce31c60e66f3d5db82ae` |
| ca.elf | 3760 | `bba39006a7c192ab771ee0dc08600860a4af6212d4e5dce95e569f5797502a51` |
| ca.manifest | 1664 | `53f34246437b4358c6a398aa3cc9011d670c0bb2887c10775db48752575b5baf` |
| ca.provenance | 512 | `bd0d20e13e4b236edfe043c5cd00ab45bca4dcd3b03c123a1825d31355743d50` |
| cargo.record | 738 | `131dba712628be1dc9e6d6d5382bba0f43daa1fbd6720999ff6b143f6b9bdc79` |
| cb-no-sections.elf | 1860 | `e75c43c6d3aa7b893814e6dbd6e4c354801741ee55d139a315b00fc76d271f0e` |
| cb-no-sections.manifest | 1664 | `dabeff0becdda515ddaad72f1dbc7d2a2448ca8d2a2c82f88327ce29ec6aca25` |
| cb-no-sections.provenance | 512 | `9a186e2059570db9278cde00328d0646bfce6476bf3d7de57f894cc8d7aa63e3` |
| cb.elf | 3760 | `565a231b078318abd6c2947e8a89d9dc1d21be3e0b82a06baa91c84f06c77827` |
| cb.manifest | 1664 | `4d4e2144acb3498f8c12ac24943486b5079496e7965a69833794467b658d341c` |
| cb.provenance | 512 | `2c6e04bec84205c9b639da6166472a285ef7e0441125830198f4e1ae40f254b2` |
| ce-no-sections.elf | 1660 | `cec50ec4528d10de9de56f8dc7aaafa8834b5ba525cfef8c46f6e2d5d1a5bd18` |
| ce-no-sections.manifest | 1960 | `4a6a8946fd456753830d0f3823cc7f8f7a02eb37627508b6328027f30a2a2ae6` |
| ce-no-sections.provenance | 512 | `a96c1ebb30aeb4a94344f56ad8a043345ec63e09017cac283bcbd305e31ae203` |
| ce.elf | 3376 | `4f2ce4ac5faf4dd3580283f40ea4c7532fe9d6bab524dc2fd912eaa55ef9bbab` |
| ce.entry-contract | 192 | `e9c4eb271d410bf5527f0ca6717592b2ae335b9656b8f7bd10276e8aa4722353` |
| ce.manifest | 1960 | `85811997102400bdadd73a111f850efa7aeafaa02143d647e5502f5321ff1343` |
| ce.provenance | 512 | `4d165bd73ae70a1ef2f05d86778a933d6ce140b0bf86f00339cf4e921288ea9e` |
| commands.record | 5706 | `2d2b817c5686d8512cbe1b882a6717a3033e0fadf1f91bc58c5e57cac3f707a9` |
| compiler.record | 877 | `071c82edb5c25036066700bc79a56744f3b73d81791c112fd21da2faefe9fcb2` |
| e-no-sections.elf | 1964 | `8a8e19aebe8764005978f1aa5e6da5689209739c87b757391ee8a108862b89d9` |
| e-no-sections.manifest | 1888 | `5d656f30f7c32e1ac69669fecb721fa014ce27f8852a75806c6fc11d59a292ee` |
| e-no-sections.provenance | 512 | `61feb9a601c334f7be963d48e04c4d96eac75f65fec62a8fff24d8f9f712d2b4` |
| e.elf | 3712 | `0245a5706ac613e56611203a1513008fda26125f614aad04ed36b5bfedd206dd` |
| e.entry-contract | 192 | `e9c4eb271d410bf5527f0ca6717592b2ae335b9656b8f7bd10276e8aa4722353` |
| e.manifest | 1888 | `cfc4ce4d09bdc54c32a0d48c0236f3a4bd567bfde8671397a9d5eb252eb3dd78` |
| e.provenance | 512 | `40f321289cbcdf3718081fb0b9bcb164c10917bdfc1143e34c2eb84424ac8ff7` |
| environment.record | 317 | `aa704b159c72bd54fac106609bc36b7825cf9ff4873920c4d45b59822dbf368b` |
| linker-script.record | 423 | `00d585b1eeb191af524c8fe0831260239e937886e20d7cf3cbc48fa2f316bb9a` |
| p-no-sections.elf | 1444 | `839a373db8161fbb95cba379d0df2a177a285019ceeb629b2c6cf5b619102236` |
| p-no-sections.manifest | 1640 | `162292c6122a4126c0f1815fd14b180d0735441d379aada238a73165965bfa20` |
| p-no-sections.provenance | 512 | `9f6cec62b91c73467b792321114ebacba8b62538a5bccfd562080320298cb523` |
| p.elf | 2992 | `568eece6a35d52aa7409c0e6a024aa9952472bedb859823f3b7093dc68ffd560` |
| p.manifest | 1640 | `7acada0a0cfd60387b80abc66ead43da6f24296b3285c0d94d039769438a1876` |
| p.provenance | 512 | `3b90c0a31f9cfd684ea04b8313e0ba57776eadacc14d2b3987b3f619128d29bd` |
| source-content.record | 40287 | `68ce59fed5cea6cce5068f838e5a59f5cb9dbceab7187b0b114c87d534561fc6` |
| source-revision.record | 3075 | `b37651590be2e54ff7fef390a76ddae01a7a2d4fae3f219ca277b335bd366720` |
| target-spec.record | 415 | `c1ce80d57b0b16c04ea5e1bdc32c0066a80e1f12add9b8f5c20e32579cb6bee1` |
