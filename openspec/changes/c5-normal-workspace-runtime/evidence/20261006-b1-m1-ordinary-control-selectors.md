# B1 M1 ordinary control selectors 消费接线

本片为原2.3.2的独立子项2.3.2.1。开始固定Git `befa82aec44a5f912ff1ab52217ebb76d00b60bc`，产品边界是Clock/ProcessSelf selector及原ordinary/driver rebind身份投影；原2.3.2的MM/IPC全gate、2.2/2.3/2.5继续开放。

## 原条件反例

实际SYSTEM9 producer将Assembler放在local index8、role11；NORMAL合同放在index3、role11。原shared Assembler handles为ProcessSelf slot0/Clock slot1，原Entry首先调用Clock，再DescribeBootContext，随后才MM。旧kernel按index8解释Identity、index3解释Block，两者Clock均slot2；原native Clock target比较拒绝slot1。ProcessSelf slot0在旧角色下数值相同，不能由slot同值推断角色已接通。

独立review固定5个Git源码/15范围及两个既有host控制：28211B / SHA256 `0797fb15ed00f5def2eec9921a3c4c6e83ae488b916a2563c72305f789e98ed0`，原收据见`target/os-review-20261006/b1-seed-terminal-contract-review/fixed-befa82-clock-review/root-fixed-clock-consumer-review.json`，本片archive另保留副本。这两个旧控制各1passed只证明旧合同被消费。archive的`fixed-producer-context/`保存原SYSTEM9 producer的Assembler plan/handles/facts及生成kernel profile，仅为静态实际producer背景；本片未执行actual Assembler ELF，没有actual NORMAL artifact或guest执行结果。

## 原owner上的修复

`BootGenerationLedger`没有增加字段、身份owner或authority。新增只读`runtime_local_source_identity`与`runtime_root_role`：published Active/Unhealthy的generation/policy对账后，复用原inventory binding完整条件核source lease、inventory和blueprint；Some(local)按同一`m1_mm_client_contract(system)`核local root count、row role和blueprint root index，合法single-kernel None消费原批准role prefix。缺失整个lease、inventory、blueprint或代际漂移是错误，不能降格为None。没有从request/root count猜SYSTEM/NORMAL，没有M1→legacy index转换。

原`record_inventory_bound`的完整predicate逐字移到`validate_inventory_binding`，首次记录的phase/transition顺序与精确replay分支保留。原ordinary handle helper在同ledger内解析实际role，再消费原各角色ProcessSelf/Clock表。原ordinary rebind、Clock和DescribeBootContext三个native caller共同接线；原driver rebind先验证actual Block/RNG role，再消费旧driver selector，NORMAL3不能以旧Block index进入driver route。其他Device/MM/IPC selectors仍留原2.3.2后续。

原current trap、Active、完整StartFact/receipt/role/issuer/start sequence/termination与当前HandleTable能力门均保留。Snapshot继续通过ordinary rebind、exact uaccess permit和当前HandleTable。Clock继续经过原lifecycle grant/revocation/budget/facet校验与单次trusted now。accessor可读取Unhealthy只是provenance，原active_started_root_runtime_facts仍拒绝Unhealthy ordinary operation。

## 最终控制及因果边界

四个新host控制：SYSTEM与NORMAL assembler selector分别返回ProcessSelf0/Clock1、拒旧Clock2；source-role投影接受SYSTEM/NORMAL/合法single-kernel及Active/Unhealthy只读观察；拒missing、foreign完整local tuple、stale generation/policy/attempt/slot/digest/sequence/trust/source epoch/bytes、非法phase、role/local-index/roster漂移。source-role fixture明确只构造原receipt/blueprint/inventory数据，不是完整published lifecycle，也不mint授权；native真实生命周期门由保留源码核对和original RV64编译覆盖。

Causal red使用完全相同的两个最终Assembler测试定义与fixture，仅把最终selector替换为固定befa原match body，签名加入unused ledger参数以适配最终caller。原body逐字一致；其他最终ledger/accessor/周边生产/测试保持final。两个控制均在expectedClock1/actualClock2处失败：0passed/2failed/0ignored/RC101。此是selector counterfactual，**不是完整fixed-befa production prefix**；`red/`保留确切源码、命令、actual executable、raw.d及输入。

恢复最终源码后：

| 控制 | 实际结果 |
|---|---|
| kernel formal-m1 whole suite | 1163passed / 0failed / 2ignored / RC0 |
| kernel default whole suite | 1060passed / 0failed / 2ignored / RC0 |
| 原RV64 JSON、nightly2026-07-20、formal-m1 release kernel lib | RC0；仅库，不是两final kernel ELF |
| 精确归档M1/default executable显式控制 | 4distinct新控制 / 6executions + 既有handles2executions，全部每次1passed / RC0 |
| scoped rustfmt / diff-check / 两OpenSpec strict | 全部RC0 |

两个ignored是前片actual Raw/Entropy secret-bulk控制，需要其专用artifact环境，未当成本片运行结果。初次编译遗漏一个C4测试caller的新增ledger参数，RC101留在initial-controls，修复后重跑最终源码；初始通过的两个getter用例不替代最终全库与精确归档执行。

## 来源与磁盘

656个repository输入在最终构建前后冻结；非本片三个Rust文件均exact固定parent。72个raw.d的最终target-state依赖并集有177个repository inputs、missing0；red另存本时刻depfile/input union。外部依赖仅hash，均不是process文件读取trace。三个最终Rust源hash：

| 源码 | bytes | SHA256 |
|---|---:|---|
| production_runtime.rs | 863187 | efe58cb5314adf9917d38f57cafcbf6e7cd7b835e03b974f3a8ab5672e5d5203 |
| boot_generation_ledger.rs | 557037 | 7e6007db69f04afbded932157eafbca30cfe0370031120c79b04bc1281898d6d |
| production_runtime_c4_tests.rs | 26268 | c0779decdbb0098c221c3635d14426b738926d335a605f105ba9001f7190d6df |

实际M1/default测试binary从Cargo的Running unittests路径取出并精确重跑；原native rlib另存。证据保全后删除本片专用`/tmp/scriptos-b1-m1-ordinary-handles-target-20261006`，723files、748441072logicalB、768782336allocatedB，约733MiB；记录当时free55GiB。没有清理共享/其他agent target。

[完整证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-ordinary-control-selectors.tar.xz)含final/red源码、冻结输入、raw.d、actual executables/rlib、命令/输出、scope与cleanup收据及逐成员manifest；归档byte readback及commit/remote精确核对在交付时记录。本片不代表MM/IPC全链、完整9/4semantic source、两kernel、运行资源或guest已闭合。
