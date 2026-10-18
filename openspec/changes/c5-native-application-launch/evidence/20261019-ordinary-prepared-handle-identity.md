# Ordinary Prepared 的 local AS 标识域：剩余执行验收

`ORDINARY-PREPARED-HANDLE-IDENTITY-01`，基底 `8560e9278e8ab26cfd95651a9542376ecf0dc45a`。只补当前已修产品的执行证据；产品实现、ABI、fixture、consumer、容量及预算未变。

原审计反例把 caller-local RawHandle 的24/24/16编码当成内核 arena 的32/32标识。此前已删除错误转换，原 metadata helper 单测没有执行完整 consume/read/Close/StartPrepare；本片补该缺口。

## 两层实际执行

Services 新方法 `ordinary_prepared_consumer_uses_local_as_and_preserves_identity_and_cleanup_boundaries` 使用原 checked candidate、RuntimeAssemblyOwner 和 `consume_prepared_with`，循环十个有名场景。原 MM 已交付 custody 和 Kernel trap/result 是 Host 输入，并非真实 MM/Assembler 联跑。

合法 metadata 的 schema arena(901,17) 与 caller-local AS(3,8) 明确不同；实际执行136B metadata Read/Close、160B canonical descriptor Snapshot、原 SDK StartPrepare、exact Process/StartPermit retain、descriptor Close。descriptor 使用原 caller-local AS 的 Move，保完整11字、ABI、数量及零权限/ceiling/保留字段。901/17是合法 schema 值，不称为这个 Host 方法中的实际 Kernel object。

creator key、operation、assembly revision、package instance 分别单字段漂移，以及保留字变更，都在 Snapshot/StartPrepare 前拒绝，原 metadata/AS typed Close 各一次，原 owner/key/header保留。canonical Read、Snapshot、StartPrepare拒绝分别核清理；成功 StartPrepare 后 descriptor Close 拒绝仍已 retain exact pair，不关闭已 Move 的 AS。此矩阵不调用 StartCommit、PM Endpoint 或 LA Close。

Kernel 扩展原 `ordinary_creator_prepare_refusal_retains_custody_and_real_table_move_ends_it`。同一真实 World/MC/ordinary creator lease、sealed ServicePager AS和原 publication table中，caller-local slot确实不同于实际AS arena slot，原 resolve 的 object 精等 lease对象。原 wrong ABI与新增 package/launch/assembly漂移、stale local AS、stale local LA都拒绝；table snapshot、creator custody、child LA usage、SystemIssuer usage和free VM pool pages不变。两个 stale raw实际返回 `StaleHandle`，不把它们当成合法 wrong-AS object关系的完整负矩阵。

原 external-table同对象观察不能绕过 creator custody的拒绝保留。后继合法 `start_prepare_ordinary_creator` 实际 resolve caller-local AS并消费原 Move，返回真实 Prepared Process/StartPermit，原AS observation失效、custody和draft计账后置断言均执行。此 World使用既有 NoopPublication与Host物理fixture，不代签生产完整 descriptor dispatch、Native PM或HS/Guest。

## 最终门与失败

最终静止候选为 ignored `candidate-v2`，714份公开源码仅上述两个 `cfg(test)` 外部文件变化，另712份逐字等上片v4。完整四组 request714均等本片v2，执行期间稳定。

| 完整 profile | 通过 | 原忽略 |
| --- | ---: | ---: |
| Services M1+C4+package lib及原两个bin | 466（两个bin各0） | 1 |
| Services C4+package lib | 466 | 1 |
| Kernel default lib | 1196 | 4 |
| Kernel formal-m1 lib | 1585 | 5 |

全部0失败、0过滤；旧名称/status/ignore reason/多重性完整保留。Services恰增一个方法，Kernel没有新增或移除方法；旧should-panic属性未改。每组保存实际 binary、相邻`.d`、stdout/stderr、request/receipt与roster。

首次Services exact编译E0433，原因是新测试在no_std crate中漏局部 `extern crate std`；未产生或执行新增consumer的libtest，零测试行；原回执保存两份fresh=false的bin test产物，亦未执行任何测试行。原request/receipt/日志保留。该次命令另有未使用到的错误fully-qualified路径，修为实际`assembly_runtime::target_owner::tests`后v2真正1P；未将0test成功当验收。Kernel exact原方法亦实际1P。v1完整四组已通过，独立预审指出ABI拒绝前usage/page baseline与stale child usage两处断言缺口，补齐成v2后四组重新完整执行；不把旧回执改写成最终版本。

本片不新跑Native13、linked资源门、SYSTEM9或Guest。旧B2 producer与v14来自上片0d基底加v4产品源码，不能称为本片fresh执行；本次只修改两个Host测试文件，未改production emitted source。另核原B2的18份实际`.d`，两处测试文件均不在其中，四个相关旧ELF与dep-info pins匹配原回执；只限本片两处测试变更的来源边界，未测新运行期成本，不以未构建宣称成本为零。

既有同次v14实际观察LA StartPrepare成功，PM StartCommit为Started，随后Assembler对同LA原MetaClose成功，仅作已有正向执行佐证。ReadReply只观察成功与48B长度，没有读取其业务payload；原诊断仍FAIL，不拼成完整M1验收。来源和范围见[argv实施记录](20261019-ordinary-launch-argv-input.md)。

## 有限结论

只关闭第173 `ORDINARY-PREPARED-HANDLE-IDENTITY-01` 的剩余验收。第174 LA Close时机/unknown完整矩阵独立接续；未知 StartPrepare的原custody责任、required ProcessSelf/Namespace、typed business Ready、生产provider/sticky、owner-client/bulk/Device、持久consume/typedClose、满journal/Unhealthy、父7/8/F2/DYNAMIC/M1均未关闭。没有修改EntryContract或consumer绕开required能力，也未新建标识映射或authority。

所有本片编译使用独占cargo-home/host。opaque Source/raw/key/private handoff未读取或hash；此轮没有Guest读取。保存的Host证据与已结束编译缓存分别管理，清理只涉及自身无open fd的结束缓存。

## 原件索引

根目录 `target/evidence/m1-20261019/ordinary-prepared-handle-identity-v1/`：

| 原件 | bytes | SHA256 |
| --- | ---: | --- |
| `contract-draft-v1.md` | 4957 | `68046edc3df3fd6c740b2bc0db006194b7cc78ff249fa92544109981ad2a6da2` |
| `candidate-v2/freeze.json` | 118771 | `febcc9236d0149ff59af5f9770622be58e9a31e4964c3b46397abced2a32e3b7` |
| `candidate-v2/patch.diff` | 13834 | `79c5f0f703070f322d5b2ffbf06102837022404390492d08c444ffde3900d11b` |
| `final-host-audit-v2.json` | 5702 | `9af96cd7f1069106797a1db265233d286e971adf4a1b58b28a58cb662cc6093c` |
| `services-m1-full-v2/receipt.json` | 2570 | `3d2f63ea71d9a73eb027e0b57d730090b624216b9aa6a8bb0b7280b6dfb3ce28` |
| `services-c4-full-v2/receipt.json` | 1272 | `d903e002893efc7db8978b0407042631c2d047e7c0418b9e8bb7d529e81642a9` |
| `kernel-default-full-v2/receipt.json` | 1252 | `19e8247331acc15d90b5bfe0d8e799a278749b8629bd00f256d28bc9d8a365d3` |
| `kernel-formal-full-v2/receipt.json` | 1252 | `0c9f2d81118bf021369afb149eeca136e4b59a53000b7bfc08bff3e1c8b979ae` |
