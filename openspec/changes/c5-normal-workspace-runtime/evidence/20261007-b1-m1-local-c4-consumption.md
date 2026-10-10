# B1 M1 local C4 服务实际 role 消费

实施前固定 `c1545b326db85c08d20e5094bd39280d7f211874`，origin/main 已精确核对同 SHA。原 2.3.2.2 的 MM 接线单独完成；本片只完成原 2.3.2.3，原 2.3.2/2.2/2.3/2.5 仍开放。

SYSTEM canonical roles 为 `[1,2,3,4,5,6,7,8,11]`；Assembler local8/role11、Package local7/role8、Raw local5/role6。旧 C4 helpers 按十一根 local index 解释 local8 为 Identity：Assembler→Package 的 client 不存在，Assembler→Raw 的 slot3 虽同值，但只允许 Identity 三读，拒绝 capacity/write/commit/abort/CAS 等已批准 preparation 操作。旧 provider Receive/Reply 和后续 revalidation 同样仍按索引选合同。原 lifecycle/grant/custody 门仍在，这些条件 shape 反例不证明授权绕过或 guest。

从原 `BootGenerationLedger::runtime_root_role` 取 caller/provider 的实际 role，复用已认证 retained source、blueprint/inventory 和 shared canonical roster。wire helper 接收短期 `RootRoleId` 值，role 不转 local index，不存第二份身份。provider contract 与 bulk shape/rights 也从同一 ledger 取 role；Err 拒绝，合法单 kernel 的 Ok(None) 由原 getter提供其 C3/C4 role。NORMAL 只有 PM/MM/Audit/Assembler，缺 Raw/Package/Identity/Credential；旧 index3 Block 和相同 slot 不得选成存在的 provider。

范围包含 client/provider 反查、operation/shape、Start/InvocationRequest/Received/Reply、provider Receive、Wait/Take/Cancel/Close、原 observation provider snapshot，以及 native preflight/commit/revalidation 和 MM 既有 provider-route wrapper 的传参。原完整 StartFact/receipt、当前 HandleTable、provider Ready、deadline、grant、bulk custody、预算、terminal winner 与匿名/HS owner 保留。其他 Device API、完整九/四根 semantic source/producer、唯一资源 freeze、原 2.5 和两个 guest 保持独立待交付。

验收需保存同最终 controls 的旧 selector 因果 red，覆盖 SYSTEM actual8→5/7、NORMAL 缺 provider、旧 single-kernel route/operation/wire/rights 正反及完整 host/native library 编译。source/shape fixture 不代表完整 M1 publication/custody mutation 或 guest；只有实际执行和日志可计入验收。

## 已交付实现与控制

原 C4 八个 routing/validation helpers 改用 `RootRoleId`；五个常量仅从 shared canonical index 取实际 role，派发比较 `role.raw()`，没有 role→local index 转换。原 operation 集合、scalar/bulk shape、rights、codec 和无身份的 `reply_request` 保持；后者 function 字节精确同 parent。parent 的 client、provider contract、receive eligibility、bulk rights 四个短期 selector 同源取 role；六个 provider/shape/helper 签名与所有 callers 传原 ledger，C4 Start/Invocation/Received/Reply 取同源 caller/provider role。原 runtime 36 个 struct/enum block 字节精确同 parent，未增加持久身份/owner；这些文本 block 和调用清点只证明机械范围，不是 parser/语义等价证明。

provider Receive 补一个原 aggregate 只读借用；bulk Receive、Reply、Endpoint Wait 将旧借用移到较早 selector 前，后续门复用同一 ledger。Take/Cancel/Close 沿原 observation/provider snapshot、route 和 provenance 接线，没有虚构 direct C4 helper call。其他 Device API 仍按原2.3.2后片验收；本片 provider 的 Block/RNG/Entropy role 选择属于共同 endpoint contract，不能将 NORMAL3/Assembler 判成旧 Block。

三项新 host 控制复用原 route exercise，并让该 helper 的 provider contract、role、Start、InvocationRequest、Receive request、Received dispatch、Reply validation 全取传入同一 ledger：SYSTEM8→Raw5 执行九项 preparation operation，拒绝 ReleaseObject、Package caller 的 write；SYSTEM8→Package7 执行两项 Catalog operation，并拒绝将 Assembler8 解释成 Identity provider；NORMAL/missing source 对不存在的 provider、旧 index3 Block/slot 碰撞、bulk rights、Start/Received 拒绝。已有六项 C4 单 source wire/policy/selector 控制通过。该 fixture 的 wire envelope 身份是原分层测试值，不代表完整 published M1 BootRoot lifecycle、真实 Buffer/custody mutation 或 guest。

因果 red 只恢复 fixed c154 parent client selector 和 ordinary Start validator，并把原 C4 module 逐字节嵌入 `fixed_c154_c4` 供这两个门调用；两函数仅改 module path，没有 signature/role/index adapter。最终 typed C4 module、两个最终 test modules、provider/shape selectors 和其余 native/observation chain 保持；恢复的旧 client 内没有新增 caller/provider source-role gate。还原两函数并去嵌入模块后，runtime 精确等于最终源码。不是 whole parent production prefix，也不冒称两函数完全未适配。三个真实测试为旧 MM 对照1 passed、新 Raw/Package2 failed、RC101；Raw日志为 Start UnsupportedOperation，按固定 operation 数组顺序可确定首先失败于 DescribeCapacity，日志未打印 operation 变量。Package在 client None 失败。两项归档 red binary 又分别真实执行0 passed/1 failed/RC101。

最终 M1 suite 1168 passed/0 failed/4 ignored，默认1060/0/4；17次归档实际 binary 定向执行各1 passed/RC0：新3、旧 C4六项、两配置的原 Endpoint/HandleTable/IPC owner三项共6、既有 M1 MM source/shape两项。不同分层各自验收，不合称 published M1 或 native custody 运行。nightly-2026-07-20 的原 `targets/scriptos-rv64.json` formal-m1 release kernel lib、scoped rustfmt 和 diff-check 均 RC0；库不是两份 local kernel ELF 或 guest。首次 host check `--tests` 误选 no_std bin 的 duplicate panic_impl 未执行测试，不计因果 red；两个修改脚本断言修正都在写入前，亦不计控制。

656 repo 输入冻结且 foreign code 精确 parent；final114 raw depfiles/1046项 target-state union（187repo/859外部hash-only），red91/531（187repo/344外部hash-only），missing均0。它包含初始 recipe 的缓存 dependency 产物，按最终 target 状态回读，不是进程 file-read trace。最终 runtime 892174B/SHA256 `c6ba8b499bbd73ae37bb2d385784734cfab5fcfc0af7daefdd78ed67cbbbf9d0`、C4 wire10018B/`1d984e90d32adc3bb389a3a1db8e6dd6bd179c6ff5018b71bdeff42ab230a757`、C4 tests32946B/`edc84d7203d29a1923774925c1b54d73ba820ce7fa50abe85c95207d130d043a`。实际 M1 exe49724968B/`f4898216c46ea08535793d7c88fd4ded8a6159b22e8aa10bd813d86703b94a23`，default41033656B/`0aff087d10093854a9687cdcf9f9c30fd5a75c95d6c807650f2d730e58a532e4`，RV64lib23010848B/`4d34a8e26b14770cc4cf39c3f90c382069588bbded0da5c2c325c6809b158afd`。

[完整输入、实际 binary、日志及逐成员 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-m1-local-c4-consumption.tar.xz)保全固定/最终源、原 helper counterfactual、raw deps、工具版本、各实际控制、scope audit及 parent 独立验收。只关闭原2.3.2.3；完整 ordinary Device/source、九/四根 producer、唯一 provisioning/resource、原2.5和两个 guest 继续原子项。

两项 OpenSpec strict 校验通过。制品/hash/depfiles 回读后已删除自己的 Cargo target：976文件、784270938 logical B/805224448 allocated B（约768MiB）；未删除 reviewer 或其他 agent 的目录。

归档31437756B/SHA256 `e3cd9326e69da228f8f45fba8af3cdea1ee35e7034141e8d3790744e74c6f7ad`，658 regular members/657 payload files/202986213 payload B，逐成员字节与 manifest 已完整回读。Luna 调用清点经 Root 修正错误名单、generic fn 归属及把 definition 当 call 的问题后保留有效 v3 和明确失效的旧稿；有效清点是 C4 production-prefix16/test28（42 role/2 wire-only），六 helper production-prefix38/test26，不代表动态调用 trace。
