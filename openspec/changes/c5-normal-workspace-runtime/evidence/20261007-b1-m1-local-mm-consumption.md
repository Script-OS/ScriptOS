# B1 M1 local MM 消费接线

开始固定Git `1de092ebfb05d1a4d4e90c2e79dbda85b0323554`，exact push/remote及review已验收原2.3.2.1。实际实施 parent 为 `287bfb72dfa329a8364a60e516bf11cf46dba805`（MemoryControl 子片已独立完成），runtime 基线与 1de 相同。原2.3.2.2现已完成同源 MM 接线；2.3.2总项及2.2/2.3/2.5继续开放。

原shared合同是SYSTEM roles `[1,2,3,4,5,6,7,8,11]` 与NORMAL `[1,2,3,11]`。NORMAL Assembler为local index3/role11，index2是Audit/role3。原MM endpoint/operations仍按旧C3/C4 index：NORMAL3被解释为Block，允许op1/3、拒合法content op4..8；SYSTEM8按Identity只允许bulk4、拒原NativeHeap ReserveAnonymous5。endpoint slot4在Block/Identity/Assembler同值，不能据此推role已绑定。Device/DMA实际grant、profile、custody仍有后续门，这些旧shape admission条件反例不是授权bypass或guest结果；SYSTEM8旧bulk4允许，原bulk profile来自actualMM blueprint/owner/custody，不能报告profile必错。

本片用已验收的原ledger retained source/role投影选择同一MM row的role/endpoint/operations。MM provider为local index1/role2，在两合同同值；要核同源provider存在及实际role，不按request/count猜测，也不把role裸值当local index。SYSTEM Block/RNG的DMA key需以同一批准role关联原bundle local index，保持原active MM/profile/resident/budget来源。

传递范围包括原 `formal_ordinary_invoke_client_handle` 的MM分支、provider反查和Start；InvocationRequest/Received/received identity末尾endpoint eligibility；Wait/Take/Cancel/Close；PreparedFormalOrdinaryInvocationObservation provider snapshot；Start、provider Receive、Reply、普通/Entropy组合Wait的preflight/revalidation；MM bulk/pinned proof与Reply提交前复验。原observation已经保存caller_start.context.subject，重取原ledger/StartFact/receipt即可，不另存role/selector/roster owner。anonymous内存与backing仍由原ActiveMemoryControl、committed pages与HS journal负责，本片不修改其grammar或资源owner。

原C4 Raw/Package服务索引路由留原2.3.2后续子片，MM index1分支可独立闭合。不能把只增加Start表作为完成；所有MM相关源投影与复验必须同源。原完整StartFact/receipt、Active/终止、对端Ready、deadline、当前HandleTable、grant、budget、custody及2.5门保留，允许Unhealthy读取身份不等于允许ordinary operation。

旧host transport/shape controls中有任意role或User身份配合trusted root index的分层fixture，它们不代表native BootRoot已认证或完整published lifecycle。新增控制、原 transport/shape owner 测试、native 编译分别验收，不合称实际 M1 启动。

## 已交付实现与验收

沿原 ledger 投影新增一个短期 `M1MmClientContract` 值 getter，不保存第二份身份或 roster。Some 取同一 shared SYSTEM/NORMAL row，并核实际 blueprint role；Err 直接拒绝，只有已认证的 Ok(None) 使用原单 kernel C3/C4 合同。MM provider index1/role2 与 caller 共同使用同一个 ledger；DMA key 按同源实际 Block/RNG role 选择。Received identity 将 sealed role 与同一 ledger role 比较，旧 positive 任意 role2+Block index3 fixture 改成实际 role4，并保留角色漂移、新增双方相同但错误 role2 的拒绝。原 generic User transport fixture 仍只证明其分层 IPC 合同。

完整传参覆盖上述入口与复验：原 Prepared observation 使用原 ledger；Cancel/Take/Close 各补一个原 aggregate 的只读借用；Reply 原借用移出内部 tuple block供后续复验复用；bulk/pinned proof 的原借用提前到 selector 门前。六个 helper 的语义变化之外，其余函数只有参数与同源传递/读取位置变化。独立 reviewer 已保全完整 production prefix diff 与命名变换归一化核对；这是机械范围证据，不是 parser/语义等价证明。原 source 生命周期/完整 StartFact/receipt、Active/终止、provider Ready、当前 table、grant/deadline/budget、profile/resident/custody及 anonymous/HS owner 不变；原 C4/其他 Device 索引继续后片。

两个新 ordinary host tests 使用原 retained-source 合同 fixture：SYSTEM index8、NORMAL index3（旧 C4 ASSEMBLER_ROOT_INDEX 是10，不能混用），role11、slot4/op4..8。执行 typed bulk/Reserve/Commit/Decommit/Release 的 Start、InvocationRequest、Received、MM provider dispatch及 decode，执行同 ledger 的 Wait/Take/Cancel/Close，拒绝 device1/DMA3并核 DMA key为空；SYSTEM Block/RNG key匹配实际role。missing ledger 不回退 None；相反 VM 合同和合法 single source 不可代替该 Assembler row，Received sealed role 联合拒绝。这个 source/shape fixture没有完整 published M1 lifecycle、实际 MM/Buffer/custody mutation或 guest。已有完整 source getter控制继续覆盖 foreign/stale/missing/inventory/单 kernel，原 transport Wait control继续真实执行其原 IPC owner。

同一最终测试 module和其余最终 production/原调用链保持不变，仅将 MM endpoint/op 两个 selector body恢复为 fixed287 原 body，signature 增 unused ledger参数以供最终 caller。最终 value getter、source/role/DMA/provider/Received 门和全 native threading 保留；不是整个 fixed287 production prefix。因果 red 为 0 passed / 2 failed / 0 ignored / RC101；失败发生于 required operation 检查。由固定原表和顺序4..8循环核对，NORMAL在op4、SYSTEM在op5首先拒绝，不以此声称授权 bypass。

最终 M1 suite 1165 passed / 0 failed / 4 ignored，default 1060 / 0 / 4；13 次实际归档 binary 定向执行均 1 passed / RC0：M1 新2；两配置的旧 Received role、MM Start、真实 Wait provenance、bulk/pinned 静态 source assertions共10；原 C4 heap wire控制1。bulk/pinned静态断言不代表实际 result proof/custody执行。原 nightly-2026-07-20 `targets/scriptos-rv64.json` formal-m1 release kernel lib 构建 RC0，scoped rustfmt、diff-check与两个 OpenSpec strict RC0；仅为库，不代签两份 local kernel ELF/guest。

初始 C4 test caller漏一首参、native五处借用不在所用 scope、test-only四个常量缺 namespace，均保全为编译阶段修复记录、未执行测试，不计为红控制。两个 Luna scratch曾使用旧 C4 Assembler index10或不完整 callback 清点，Root按实际源码纠正，最终测试固定8/3与全 native compiler验证不依赖错误清点。

656 项 repo 输入冻结且 foreign code精确 fixed287；最终81份raw depfile/1036项target-state union、red65/1036，分别177 repo项且 missing0；包含初始 check的缓存 dependency产物，按最终target状态回读归一化，外部仅 hash，非进程文件读取 trace。最终 runtime 887462 B / SHA256 `2a9417cd9c25308432bfab0db0d8bf82f1d04ca97abb6e8ed5792ffc5537b13a`，C4 tests 27169 B / `2bcdb4156f9477c5f9b410f492070582b0c6e486867f5807cc24c8ace481128d`。实际 M1 exe 49698024 B / `8cc81bf5d6749d6adebe17b8425d15a786ecad775368a35f6d2d891c09513928`；default 41016344 B / `d97126bc55680bee04bc038c81662b4e655f1cf81dbe395fd47ad2ef57fda5bc`；RV64 lib23006436 B / `96e79f7b86debb52501b2e1e0b2c9370e56de6a14c61d74a6bfbf447caa1591c`。

[完整输入、实际 binary 与逐成员 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-local-mm-consumption.tar.xz)保全上述固定/最终源码、raw deps/inputs、日志、工具版本、因果 red 和回读。自己的 Cargo target已删除：775文件、754200055 logical B/774742016 allocated B（约739 MiB），删除前保全所有必要制品。已验收的旧两个 Root 展开E另经提交内归档逐字节核对后删除，归档留存；没有清理其他 agent目录。

仅关闭原2.3.2.2；原2.3.2的 SYSTEM Assembler→Package/Raw actual role路由、NORMAL缺provider、其他Device门继续单列；完整9/4 producer、运行预算、原2.5与guest仍开放。
