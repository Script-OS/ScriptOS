# Native 闭包物化的重复 placement 核对

固定产品输入：`46f5ec8e13a00227cc0bafe58fbb3993a69157cf`。确认一项 F5 架构债务：当前逐 member 的 host 物化 API 重复核对整份闭包，比较次数随 member 数立方增长。已登记原 [F5 tasks 3.1](../../c5-native-application-launch/tasks.md)，本次不改产品实现、不引入新 owner/cache 或削减 quota；最终 API 和实际运行预算须由原 launch/MM Prepared consumer 闭合。

## 实现事实与影响

`crates/packaging/src/native_load_plan.rs:256` 的每次 `materialize(member, bases, output)` 先检查所有成员的 end overflow/alignment，再用嵌套循环比较每对成员区间。一次调用检查 `N(N-1)/2` 对；现有 corpus 按成员循环调用该 API，因此整个闭包检查 `N²(N-1)/2` 对。单次 API 允许调用方更换 bases，现有重复验证在其当前接口下有正确性目的；不可直接删除。

`MAX_PACKAGES=64`，`MAX_CODE_MEMBERS=64×64=4096` 来自现有图/manifest 上限。这是结构上限，不是本次证明实际可部署 4096 成员；实验只构造并检查最多 64 成员的 host 闭包，也未证明它们满足 guest 的实际资源预算或 launch deadline。库中没有取得 runtime MM placement/StartCommit 权威，本次没有实际 ordinary loader 执行。

## 独立复验

从上一轮已校验的[固定源码归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-elf-bundle-reconciliation-20261005.tar.gz)取得完整 638 Cargo/crates/machines 输入，只在 `native_code_closure_corpus.rs` 追加一个临时 integration test。产品库字节保持不变，`--locked --offline` 精确运行该 test：1 passed、7 filtered。它使用既有签名 CE/CA/CB ELF fixture，通过真实 package admission、DependencyBindings、Namespace/Capability/Deployment 与 NativeLoadPlan checker，构成 4/8/16/32/64 个 member；逐个对照既有 relocation oracle、直接 recipe 输出与完整 plan 输出，包括尾部 sentinel，结果全部一致。

时间为 host debug 构建，每规模运行三次、每次完整物化 100 轮；表内取中位数并除以 100。recipe 对照预先构造 provider 列表，未包含整组 placement 核对，不能作为生产替换。差额也包含 provider Vec 构造等开销，不能全部归因于 overlap 扫描。时间只记录观测，不设性能断言。

| members | 按源码推导的每整组 overlap 比较 | plan 每整组 μs | recipe 对照每整组 μs |
| ---: | ---: | ---: | ---: |
| 4 | 24 | 6.154 | 4.177 |
| 8 | 224 | 16.260 | 8.419 |
| 16 | 1920 | 47.354 | 16.031 |
| 32 | 15872 | 207.015 | 34.253 |
| 64 | 129024 | 1081.274 | 65.993 |

第一次编译因 Root 临时测试取多余引用发生 E0515，0 tests 执行；仅修正临时 overlay 后上述测试通过。原错误、overlay 两版本与两次日志均保留，不列为 OS 回归。证据与计算见[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-closure-geometry-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/native-closure-geometry-20261005-manifest.json)；完整固定依赖源码沿上一轮归档保全，本归档另存直接审查源码和本次执行记录，避免再次复制全部依赖。

没有 full suite、release 性能、guest/QEMU、实际应用执行或运行资源/截止时间故障证据。原 F5 gate 要求实际 consumer 从同一 immutable closure/布局核对整组，再完成各成员物化；同时保留 overflow/alignment/overlap、relocation 和错误输出边界，并用真实工件规模及预算验收。不能由本次 host 成本观测勾选 F5，也不要求在 B1 切片改造 host API。
