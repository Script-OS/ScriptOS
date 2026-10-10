# B3 3.1.4：M1 初始 peer import 静态合约

## 范围与原 owner

只关闭原 `3.1` 的静态输入子项：signed `InitialHandlePlan`、机器 exact plan/index 批准、pre-ELF 编译输入、双 bundle 对账和 SoS source-lifetime approval。原 materializer 对 peer kind 明确 `OperationDenied`；没有 runtime import mint、export permit、Wired payload queue、接收侧 Invocation/Handle、联合 native execution 或 guest。原 3.1、B1 完整 producer/资源 freeze、B3/B4 继续开放。

- InitialHandlePlan 硬切 `SOSIHPL5`/version5，header/record 仍为 64B，旧 v4 拒绝。kind11 `M1SystemEndpointClient` 的 key 是 SYSTEM provider symbolic key，不是 runtime export/ObjectRef；source root 必须 `NO_ROOT_INDEX`。kind4 保持 local bundle graph，不借 foreign provider 满足。
- machine publication 新增 `PeerEndpoint { operation_mask:u16 }`，原 digest 编码 tag4+LE mask；exact plan digest/index、有限 budget/deadline 等原字段保持。仅 NORMAL Audit→Raw、Assembler→Package/Raw，协议最大 Package3/Raw511 只是 static subset。
- 原 source encoder 在两个 local bundles 均匹配实际机器输入后，核 SYSTEM canonical provider slot/role/key/interface/revision/Receive-Wait rights/queue、机器 Endpoint profile/op-set，每个 mask operation 必须有实际 OwnCall/Start rule；Raw 另受原 topology 的 NormalAudit/NormalAssembler caller mask 限制。不同 key/slot 的同 interface provider 不能满足 import。
- 原 emitter 把 mask 留在 pre-ELF source；最终批准重新生成后 byte-exact 对账。签名 plan/编译 source 不包含最终自身/peer ELF revision、完整 topology digest 或 runtime incarnation。
- SoS 原 Manifest/semantic/source proof 核 M1 NORMAL receipt、workspace 等于原批准 context，保存 16×32 个 u16 mask（1024B），从同一 borrowed proof产生初始 grant approval。其 bundle/plan/root/handle/attempt/physical slot/source lease/deadline 绑定均保留。

静态 approval 不证明 live provider rule 决策、实际 Raw domain、remote caller 或 budget 已获准。后续原 producer须在 provider pre-Ready、NORMAL 自身 Live/Frozen 前允许受限 initial reference 准备，避免 Foundation Audit 等待 SYSTEM WorkspaceSeed；实际 export 激活/请求发布才共同检查当前 Live/Ready、保护通道与两端准入。没有 proxy Process 或第二 in-flight owner。

## 固定输入、失败与真实构建阶段

本片 parent 是 `ce496a961df03ae426c021b9728e121e20ed3fa6`。每阶段冻结 668 个声明输入，保留完整 SHA/bytes map，Cargo 运行前后输入未变；最终 9 项 owned Rust 与 source-v3 全等。packaging 最终实际 binary来自 source-v2，4 项 packaging Rust 与 source-v3 全等；不冒称整个 v2/v3 输入相同。v2→v3 差异及最终 protocol/task/format文档分别保留。

`kernel-dev-v2` 实际 RC101：cfg(test) 对直接返回 lease 的 `BootBundleSourceLeaseReceipt::from_m1_local` 错加 `.unwrap()`，未生成测试 executable。v3 修夹具并加 receipt workspace gate/foreign-workspace负例；失败 JSON/stdout/stderr 与 v1/v2/v3 原源码不覆盖。

## 实际验收

工具链 `nightly-2026-07-20-aarch64-apple-darwin`；own isolated target，offline、jobs2、incremental0、RUST_MIN_STACK=33554432。所有 argv/env/time/RC、实际 Cargo JSON 和 executable/rlib bytes保留，不以描述文件替代执行。

| 实际 gate | 输入 | 结果 |
|---|---|---|
| shared machine-generation,c4-memory-import lib | v3 | 349 pass / 0 fail |
| shared boot-handoff lib | v3 | 322 pass / 0 fail |
| shared 无 features lib | v3 | 274 pass / 0 fail |
| packaging lib | v2 | 176 pass / 0 fail / 16 ignored |
| sos-kernel formal-m1 lib | v3 | 1211 pass / 0 fail / 4 ignored |
| sos-kernel default lib | v3 | 1080 pass / 0 fail / 4 ignored |
| SoS formal-m1、HS formal-boot+c4 两 RV64 release lib | v3 | RC0，actual Cargo JSON/fresh=false |
| OpenSpec strict validate | final docs | RC0 |

新增 11 个 distinct host controls：shared4（v5/shape/role-subset/digest）、packaging5（canonical provider/source encoder/两同接口provider隔离/原provider policy与Raw subset/错行为/无最终revision的pre-ELF roundtrip）、kernel2（原semantic/source-lifetime approval/非M1或SYSTEM或foreign workspace/错role-mask-behavior）。原 local Endpoint graph 3 个 controls 保持。packaging采用真实公开 encoder/Ed25519 合成 provenance，kernel采用原 receipt/lease构造器和原 verifier；root images、内存和来源 identity 是 host fixture。它们不证明真实 NORMAL4 artifact producer、native HS provenance/Ready/Endpoint 联合执行或运行 RPC。

最终现有 binary：shared SHA `e51c6fad298b9e9b8c48f2ae4cf27fda335e5e63c8535e345878a34e187443d7`；packaging SHA `dd4a6699c4a8155aad8f9f659a4745ae1fdd9cb71998e95f0f698e56e81f2bf5`；M1 kernel SHA `73012c8a12de3ff7de178d83c129876633e363bbcc9e868c5d146598621b53ab`。实际 root verification map/receipt核这些 bytes与 build-finished success，独立 review 的原二进制 exact复验另见下面。

## Native 局部栈观察

从 actual retained RV64 rlibs 用同一 LLVM `--stack-sizes --demangle` 提取，两侧 RC0；保留 96 个实际 native Cargo/dependency artifact/`.d`，总180860719B。对照 parent checkpoint retained SoS rlib的同工具输出：

| compiled function | parent B | final B |
|---|---:|---:|
| FormalKernelBootInput::prepare | 2144 | 2144 |
| prepare_authenticated_formal_bootstrap | 2016 | 2016 |
| prepare_formal_bootstrap | 2016 | 2016 |
| MaterializationSource::initial_handle_approval | 432 | 448 |
| Ledger Materialization::initial_handle_approval | 304 | 320 |
| 原 adapter refresh_local_workspace_binding | 1392 | 1392 |

rlib 未独立发出 generic `verify_boot_root_plans_into` 的 stack-size 符号。以上只是实际优化库局部 frame；不能推导完整 ELF/bootstrap call-chain栈、Wired静态占用或资源预算 freeze。当前未构建本片双 kernel完整 ELF或跑 guest；后续实际 producer/资源子项仍须验证。

## 独立复验

独立 review 以保留的原 binary执行最终 14 项 distinct exact（11新+3原local graph），每项 RC0/1 pass/0 fail/0 ignored；原 inputs/Cargo JSON/binary SHA执行前后均复核。`independent-review/root-final-executions-v3/root-final-results-v3.json`（27620B）SHA `0b0dd4d46dcb5d26aec8bf32735d0cd3cff64baebe160df3a1038799a0b6c957`。

独立对 ce baseline与两最终 native rlib执行4次 Homebrew LLVM，6行与 root报告一致，另核 HS dispatch54976B无变；`root-native-results-v3.json`（8457B）SHA `7f192dc9cbde3c8b4caf20190c657596836e5062c5820097c100108b72bd5168`。最终 review叙述9521B SHA `0763cdacdf1247451e2e71ee79f2da0816210d15fd261252260658346cc856bc`，接受有限3.1.4，完整runtime/producer/resources/guest继续开放。Root逐条复核14actual stdout/stderr与native4日志hash，2845项review树文件stable hash/mode快照完整保存。首次复制撞到叙述正在写入，hash guard拒绝；失败差异另保留，相同bytes/mode文件只保留最终副本，不作首次成功证明。

## 归档与磁盘

仓库归档：[20261007-b3-initial-peer-import-contract.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b3-initial-peer-import-contract.tar.xz)，74686924B，SHA256 `689a2a7421504b99f7730d5f8fe705b6ab803bee216f8368f66539051c7ab91a`。payload 5036 files，内部去重 hardlinks 4098；manifest SHA `066dfc2c55278637af7e8df6dac46ea64f4d1c7272e478cd04c60e64335e8b2e`。全部实际member验证通过后，删除 own target 994281154B（约948.2MiB）；evidence inode无交叉、payload清理前后字节不变。清理后实际可用约43.8GiB；仅归因本轮 target的回收，不将其他外部磁盘变化记为root清理。

归档保存阶段源码、声明输入 maps、Cargo原日志/失败、实际 binaries/native dependencies、LLVM facts、独立 review 输入/输出、root验核和最终规范文档；不包含 Cargo target。冻结后逐 member核 bytes/hash/mode与内部hardlink引用；own target与evidence inode无交叉，再删除本轮 target并确认 payload未变。其他 agent target、工作树和 index保持原 ownership；Git只提交本片 owned路径，每片完成独立 commit/push，外部push/remote回执不写回已冻结archive。
