# B1 M1 MM 本地合同、artifact 与 Entry gate

状态：B1 2.2/2.3 的局部交付；完整 machine/kernel/guest 与 2.5 保持开放。

## 唯一合同与消费者

QEMU 的早期机器输入沿既有 `shared::system_boot` 语义角色源，以一条
`M1MmClientContract` 同时绑定 RootRoleId、操作子集和 local client Endpoint。
SYSTEM 为 `[1,2,3,4,5,6,7,8,11]`，normal 为 `[1,2,3,11]`；assembler 仍是
语义角色 11，但本地 index 分别为 8/3、MM client slot 为 5。由同一 typed 表
在 const 阶段派生 operations slice，不复制或截取历史 index 表。数值与 exact
Ready preimage 见 [source §3.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#31-qemu-本地-mm-合同)。

- Foundation 三根没有 MM client operation；block/rng 只取 device layout/DMA，
  raw/Entropy 只取 bulk；Package 与各 assembler 明确取 bulk 和 anonymous
  Reserve/Commit/Decommit/Release，均无 device/DMA 操作。
- content 子集依据实际 typed 消费者：`bin/package.rs` 的 retained catalog heap
  和 raw window；`bin/assembler.rs` 的 bulk windows、临时 heap allocation、
  Decommit/Release，以及 `bootstrap_heap` 的驱动闭包。它不完成 assembler 的
  pre-Ready Identity 迁移、普通 launch 或新 scope；这些仍归原 F1/F2。
- 新 MM Ready 独立域固定 VM kind、完整 local role/op 表和每条 exact Endpoint，
  显式采用现有 import schema 6/SystemMemory v3/MemoryControl v4。旧 C3/C4
  Ready hash 的既有 preimage 保留，其双配置 golden tests 通过。
- `MmBootRegistry::m1_local_system_contract` 从已 stage 的严格 kernel import
  核完整 root count、逐 index 与角色，拒绝 Vacancy、旧七/十一根、截短/错位表。
  M1 MM Entry 在 trap preflight/Ready 前调用该 gate；成功的初始表 preflight
  返回同源 operations/Ready。服务环沿原 Active/direct Receive/origin-sender/
  generation/workspace/package 身份门授权，不信请求 payload 或新增 argv。
- `build_m1_mm_root_artifact` 沿既有 artifact owner 生成两侧 MM 的完整
  plan/image/context/grants/provenance，再 exact projection。local MM index 1
  的 image object 固定 7，StartupData 零 argv/NoEnvironment/无 provisioning。
  两侧 Ready 不同，所以同一实际 ELF 的 package revision 分别批准。五个 MM
  grants 使用既有且不变的显式机器 revision 5、MemoryControl v4 和 provider
  SystemMemory v3 policy；不新增可由调用方扩大权限的参数。

## 验证与 exact 工件

固定基线为 `7764e08743d0fcb5392ae495579586d74b810b6a` 加本片 worktree。
[receipt](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261005-b1-mm-local-contract-receipt.json) 保留四产品文件 SHA、实际
ELF SHA、各日志 SHA/结果；[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261005-b1-mm-local-contract-logs.tar.gz)
只收小日志与 receipt，不收 target、私钥或整库副本。

| 命令 | 结果 |
|---|---|
| `cargo test -p shared --lib --features boot-handoff --locked --offline` | 267 passed |
| 同上 `--features boot-handoff,c4-memory-import` | 272 passed |
| `cargo test -p packaging --lib --locked --offline` | 148 passed / 10 ignored |
| `cargo test -p scriptos-system-services --lib --features c4-memory-import --locked --offline` | 273 passed |
| 下列 actual MM ELF artifact test | 1 passed / 157 filtered |
| 下列固定 RV64 cross | exit 0 |
| 同一 cross 命令仅带 `--features c4-memory-import`，以及省略 feature 的 MM Entry 分支编译 | 各 exit 0 |
| 本片四产品文件 `rustfmt --edition 2021 --check`、`git diff --check`、OpenSpec strict | exit 0 |

shared 语料独立核每角色的 numeric operation subset 和 client slot，验证 mode、
role、operations、Endpoint 单独变化都会改变 Ready。registry 语料实际编码并严格
parse 九/四根 stream，再 stage 原 owner，验证 Candidate 阶段无请求权、Active
的 assembler anonymous 允许/device-DMA 拒绝，以及 stale generation/workspace/
Foundation/normal 旧 block 身份拒绝；操作门不分配 layout。旧七/十一、四根旧
block、九根旧 Identity 及 Package/assembler 对调都是 canonical stream，先通过
shared parser，再被 M1 roster gate 拒绝。stream/Receive 身份为 host synthetic
fixtures，预算也是 fixtures；不具有 live kernel 权威或真实 M1 资源证明。

artifact 语料覆盖同一 ELF 的两侧完整 profile、不同 workspace/generation、
不同 Ready/package revision、相同五 grant plan，以及反侧/旧 C3/C4 profile、
修改 deadline 和错误 image object 拒绝。actual ELF 用例仍用 host fixture
signing/provenance，不代表生产签名来源。

```sh
CARGO_TARGET_DIR=/tmp/scriptos-b1-mm-artifact-target \
RUSTC=/Users/lordcasser/.rustup/toolchains/nightly-2026-07-20-aarch64-apple-darwin/bin/rustc \
RUSTFLAGS='-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none -C link-arg=-Tcrates/runtime-native/linker.ld' \
rustup run nightly-2026-07-20 cargo build -Z json-target-spec \
  -Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem \
  -p scriptos-system-services --release --target targets/scriptos-rv64.json \
  --features m1-boot,c4-memory-import --bin scriptos-mm --locked --offline

SCRIPTOS_M1_MM_ELF=/tmp/scriptos-b1-mm-artifact-target/scriptos-rv64/release/scriptos-mm \
cargo test -p packaging --lib \
  c3_system_boot::tests::m1_mm_real_elf_builds_both_complete_root_artifacts \
  --locked --offline -- --ignored --exact

openspec validate c5-normal-workspace-runtime --strict
```

最终 actual MM ELF SHA-256：
`f81565e4da093bcf0aacc02a8dd098eb140b13f3f3f8a5f74eb0d1cc1e0d8690`。
cross 带现有 unused/deprecated/dead_code warnings，host 带现有 warnings；并非
无 warning。本片未运行完整官方 budget/debt/call graph、签名 raw 或 QEMU。

旧 kernel adapter 尚无受批准的 M1 early local input；因此本片未按 root count
在旧 formal adapter 中增 runtime selector。实际 M1 kernel 必须在已批准本地
input 中消费同一 role/op/Endpoint 表，再与整代 approval/private handoff 对账。
完整 machine producer、所有 seed grants/Ready/失败、source lease、Foundation
健康/D90、普通 SYSTEM MM 请求身份、九 raw domains、整组页/槽/栈和 guest
验收仍在原 B1/F1 等任务中开放。MM Entry 可构建不等于已启动两 VM。

独立 cross target 在三种 MM 配置后约 163 MiB；保留小日志、receipt 与供复审的单个 ELF 后清理。
共享 target 不修改；本片无需安装依赖或读取私钥。
