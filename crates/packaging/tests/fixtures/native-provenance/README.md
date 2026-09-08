# Detached Native build observations

These seven Ed25519 SOSPROV1 attestations were signed after two actual local
LLVM builds. Six belong to the first build's exact consumer/provider manifests;
second-consumer.provenance belongs to the same consumer self revision from a
second output directory. Both builds reproduce all 13 `native-content` self
files exactly. The second build has different command/cwd and environment
records, so its attestation digest differs without changing PackageRevision.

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
inputs plus the coordinator sources for review. Layout: u32LE file count; each
entry is u32LE UTF-8 name length, name bytes, u64LE content length, content bytes.
Entries are in byte-name order. source-revision.record indexes their BLAKE3
identities; it names this source snapshot, not an invented Git commit. Host
coordinator dependencies are not claimed to be fully archived.

compiler.record includes observed tool versions and executable hashes.
codegen.record contains the actual successful build's command sequence and cwd;
no signing-key contents or signing-key argument are recorded there. The target
record identifies the clang target options, not a Rust custom target JSON. The
cargo record explicitly states that Cargo/build-std did not compile the packaged
Native code. The host coordinator itself is a Rust/Cargo program. Default lld
layout and the actual answer.map version script are distinguished explicitly.
The environment record states its limited observation scope; these are not
hermetic-host or reproducible-build certification claims.

Valid signatures prove that the selected signer attested these exact records.
They do not prove arbitrary build claims true, admit fixture profile IDs, implement
Startup ABI, select a provider closure, promote a package or grant execution.
The fixture still belongs to host consistency/provenance tests, not a C4/C5
runtime success claim. Negative signatures made with literal test seeds in the
Rust test are synthetic boundary probes, separate from these actual-build records.

| file | bytes | SHA256 |
| --- | ---: | --- |
| builder.pub | 32 | `19834fca04c1cc59689234fd5c458d4a45c0a27acae278169ce627a272a36caa` |
| builder.record | 136 | `180aa5ce170878d45b50a803b3710965330304fbe10d95cb35838cde0874c066` |
| cargo.record | 38 | `387146eb7d1734493df11afd1ed79c71c1c6570d9fb97f9764019a2fc71b3193` |
| codegen.record | 3311 | `82d79f924c3d0710217965fdfa2b40a651563985d9d3b26754f99af62bb66336` |
| compiler.record | 869 | `19d26048aa69048af8a9341bc3ee7594efa29a42f643ba9b7ee6ef97eacd26cd` |
| consumer-no-sections.provenance | 512 | `9a09deb8fb12a8dd386f9f2e62394a0a20d1ee13e930c161803d8d40b713e0d3` |
| consumer.provenance | 512 | `7045120e1aa4444cd96b92ab9e4ab4887ec03fc08ea5642cdb85fb7f4c9d5240` |
| environment.record | 245 | `ed864ba02c5f946b7188cc90e808bb2f3ac64a7a1fbe8c8777aaea784752bddc` |
| linker-script.record | 120 | `a480313aeab11444deb599057f81aa5c012898ab01df8dcbb66e62f2a9d8ba43` |
| provider1-no-sections.provenance | 512 | `4c7eda8b25c570d93c8f66e2074da2ba469c9035b9c1950ec6e1e2be7f16c87e` |
| provider1.provenance | 512 | `afc5b6a2d49eb3b673464535c0f89cba64e679729d8b6f7d5d1ecf613caf02a5` |
| provider2-no-sections.provenance | 512 | `cf1419aed4ac1804195b6757cae94f5529ded554dd4a5ab27f6842846ede2290` |
| provider2.provenance | 512 | `dba7a5b8d0f1b352863f6bd4cb0a509d63b33feb8a347db48740454cee390d78` |
| second-codegen.record | 3311 | `5a8de62bec3e5df492dc7eba6d1ebed5026270619f06aa1df4c2b0ca235f784b` |
| second-consumer.provenance | 512 | `6fcc36ba252b283152d704acaf06d90cef34cadf2c9258c90ec6bf3d2234c952` |
| second-environment.record | 245 | `89ad69fad917e5bd8cbf5b8eb583d2f2ddf8c0872fa0e7b763f7984c2d351140` |
| source-content.record | 20987 | `842e55ddc0dfd6bfa570a0051af4b91891653ddb94d9dbe656089b7df21b4b6d` |
| source-revision.record | 1090 | `83a782ef1424c826a1c27f9a4deb9a28a173b82434ea9fae4a4eed448ccbb2fa` |
| target-spec.record | 83 | `0a47fae56a13da4c06fec3258b00e1b7a5840c1dba6309fe7226816cae5da066` |
