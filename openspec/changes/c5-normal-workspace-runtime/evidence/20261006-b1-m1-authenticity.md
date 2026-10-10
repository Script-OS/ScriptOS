# B1 2.3：SourcePresented authenticity consumer 修复

基线 parent：`e6da80039cc41d3c12ccd38a3b811eb7967e321f`；原 finding 固定于 `f90bae33b89150a7eabc34cfa77c3c92dc474f2d`。仅完成先登记的 `2.3-authenticity` 子项；B1 2.2/2.3/2.5 整体仍开放。

## 因果与修复

原 runtime 从同一 canonical、digest-verified SourcePresented 派生两种 receipt：authenticity helper 无条件走单 bundle 构造器而返回身份 None，source lease helper 保留 M1 Some；原完整身份 join 因此在 ledger 前拒绝合法 M1 source。该 finding 的五份固定 Git 输入及 hash/blob ID 已在实现前保存，并逐份与 f90 blob 对账。

原真实性 helper 对 Some 使用既有 `BootBundleAuthenticityReceipt::from_m1_local`，保留完整九元组以及 handoff 的 trust epoch、generation sequence。None 保持原构造器。原 `validate_source_lease` 只比较 immutable receipts，参数从 semantic wrapper 收窄为原真实性 receipt，比较逻辑不变；生产 caller 仍先语义校验再从 verified semantic 取 receipt，另一 caller 是原 test helper。没有新增授权 owner、绕过 bytes/semantic 验证或改动两处 native Some 准入门。

三项新测试实际执行原 page codec/canonical predicate、两种 helper 和原 join：SYSTEM/normal 身份保留；workspace、outer digest、VM kind+合法 offset、normal offset 四组独立合法 pair（同 epoch/local digest）双向拒绝；None/None 通过且 Some/None 双向拒绝。fixture 页只证明 receipt 链，不证明 protected physical provenance、真实 9/4-root producer、M1 native execution、唯一 loan、双 VM terminal、Unused abort 或 parent release。

## 红/绿与最终控制

- 首次控制使用六个不存在的 SoS `boot-handoff` feature gate，三项新测试未选中，仅两项旧测试 exit 0；原控制/源码保留，明确排除为红证据。
- 移除六个错误 gate 后，实际五项测试 **3 pass / 2 fail**，命中 `None != Some(identity)` 与错误接受 Some→None。红源码/patch/命令/env/exit 均留存。
- 红控制后按 review 修正四组 drift pair 的字段隔离；原两项失败测试保持，最终源码单独固定并保留。这两阶段源码不混称同一输入。
- 最终 formal+C4 与 default 定向配置各 5 pass；原 verified-semantic exact live source 回归 1 pass、native Some admission gate 回归 1 pass。共 **12 executions / 7 distinct crate-qualified names**。
- SoS RV64 formal+C4 release lib build、formal bin release check、default release lib check 均 exit 0；七项最终控制通过。stable 1.98.1，显式匹配 rustc/rustdoc，locked/offline、jobs 2、incremental 0、Rust stack 64 MiB，共用本片自有 target。
- 独立只读代码复核 0 confirmed findings，原 warnings 保留。最终格式化源码指纹与 test-name/count index 已核，不跑未改的 HiveBase 或无关全量。

## 固定证据

归档：[20261006-b1-m1-authenticity.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-authenticity.tar.xz)

- `2168084` bytes；SHA-256 `76f2a490b191f611977c880e98cdfe424c134cd9d39a14b4bf71502e88295682`。
- 382 regular members / 381 manifest payload files / 23360383 payload bytes；逐 member bytes/hash 回读相等，无 absolute/.. 或重复路径。
- 106 raw depfiles；209 仓库 compiler/config/authority 输入 / 15247122 bytes；207 份未改输入已与 e6 parent blob 对账，提交后全部输入再与固定新 commit blob 对账。外部工具/registry 344 项只留 hash，generated 0，missing 0。
- 保留 OpenSpec 实现前 pending 快照、五份 finding 输入、两阶段红源码、最终源码、原控制日志、test index、工具版本/hash、编译产物 hash-only、进度快照、diff、独立代码复核与 capture scripts；未归档 Cargo binaries/cache。
- common index lock → private index → expected-parent CAS，保留其他 agent 的 index rows/flags/WIP；push/readback 后清理本片 `/tmp/scriptos-b1-m1-authenticity-host-target-20261006`，不处理其他 agent target。
