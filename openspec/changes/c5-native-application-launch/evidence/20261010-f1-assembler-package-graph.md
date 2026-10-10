# F1 2.1.2g：真实 Assembler 的原 graph/Action consumer

## 交付

真实 Assembler 沿原受权 Package range client 保留完整 manifest、content objects 和 provenance。独立 CatalogBinding、publication、current trust/完整 roster、每个 attestation slot 及原 window/custody 门保持；输入按 canonical forest node 顺序交给原 `DependencyBindings::check_forest`，逐 catalog Action 核 `entry_contract` 和 `native_code_closure`。

原唯一 NativeHeap GlobalAlloc 的 MM 分配沿同一个 query absolute end，owner window 借用区间不分配；完整检查仍受原最终 Clock/epoch/end 核对。临时输入和 graph 全部 drop 后才清 binding，之后按实际 empty committed pages Decommit、完成 Virtual Release，才发 Ready。SourceSome 独立批准64个Native32KiB页，SourceNone保持40个4KiB页。原C4 backing14MiB/3584 slots与SYSTEM preserve/resident policy3584同源；virtual4096、per-root1024、VM4096及原stack ceilings保持。

共用 cleanup 每次只回收1个Nativepage（8个MM4KiB页），保留原whole-range preflight/quarantine/exact结果及每请求64 normal polls、外层MAX_PAGES64和既有终态Close allowance。未知结果停止维护并保留原pending/quarantine；明确拒绝沿原abort保留committed计费。Query Drop继续只free本地allocation。Package和Assembler共同消费这个helper；原多页Preserve仍只有最后一页精确discard后才能Released。

## 同源验证

Host5、Source80、Native51及guest的637份产品输入逐字一致。原driver、observer、strict reducer及1800秒预算未修改，没有诊断hook。

| 实际门 | 结果 |
|---|---|
| Shared `test --all-features` | 615 passed / 0 failed |
| system-services `m1-audit-durable,package-verification` | 395 / 0 |
| packaging | 422 / 0 / 26 ignored |
| sos-kernel lib `formal-m1` | 1256 / 0 / 4 ignored |
| mem | 41 / 0 |
| runtime-native `c4-memory-import` | 55 / 0 |
| Host合计 | 2784 / 0 / 30；90 suites、85实际二进制、282604760B保留 |
| Native51 | 原20calls/17artifacts、mandatory Native13全部PASS，197.431秒 |
| SYSTEM/NORMAL kernel | 各51门、bootstrap64272/65536、restore-prefix0；同graph SIZE16负控制拒绝 |
| 原HS | 123552/131072；13 contract tests/56 negative mutations通过 |
| 原严格首次SYSTEM9 | RC0；21events、9 canonical SuccessReady、同frame/PC+4及postnine restore-finish |

Native峰值：SYSTEM Package128080/130800、Assembler108752/131072；NORMAL Assembler109008/131072。guest inner565.294秒，outer566.569秒；未超时、输入稳定。最终terminal核原完整events与strict reducer，绑定67个producer输入和88个捕获文件事实。

新分批回收测试解码五个连续的单Nativepage Decommit ranges并要求commitment归零、最后显式Release；原live/remote-pending、invalid limit无修改、unknown/reject/quarantine、query Drop保留backing与kernel partial-source测试均通过。它们不替代实际MM/HS调度验证。

完整命令、工具、环境、源快照、实际二进制、编译依赖、metadata、ELF、原observer与日志保存在下方归档。主要入口为`runners/f1-assembler-graph-host-v5.py`、`producer-v51.py`、两个`kernel-*-v5.py`、`hs-v6.py`、`guest-v51-first-v1.py`、`terminal-v2.py`及`archive-root-v2.py`，均保留实际执行记录。

## 失败历史

- Host graph v1/v2通过原四组，但v1 arena/整段reservation teardown错误由214-event、107 alloc/free的原Heap replay定位；两节点最小成功为21页，不外推64-node RV64容量。Hostv3唯一失败是旧Shared容量期望，修正后Host4全绿。typed profile emitter v1编译失败、v2两次实际生成保留。
- Native47因Assembler单个RELA被原NoRelocations gate拒绝；沿原Package的alloc/fat-LTO构建后Native48无RELA，但旧机器额度拒绝。原typed历史Source77 diagnostic V3117/P2750/R3099及旧额度负控制用于修正backing/policy，不冒称当前artifact需求；diagnostic v1/v2前置失败保留。
- Native49原20leaf成功，mandatory第21个Native proof在Audit whole-file pin拒绝；原PM/MM通过，Audit depth/其余10roots未执行。完整closure重审只更新system_boot cfg(test)容量期望对应hash，2048 sort bound及其余inputs保持。失败adoption reader计数与HS wrapper旧路径修正均保留，不覆写原件。
- Native50静态门通过，但原严格首次真实FAIL：18events、8成功Ready、outer632.882秒、非超时。另一次公开MM诊断的255events由原C4 codec解码：17次Commit成功、整段Decommit成功、同一Release的13次Pending、无Released，最终公开Heap11/ResourceExhausted及最后Invocation未Close。没有观察MM→kernel/HS内部ACK，不能把17-source退休风险签成旧严格门的内部根因。
- MM decoder首轮错误使用C3 feature artifact，原anonymous codec返回UnsupportedOperation；保留失败后，新版本以同源Host4 C4 library重建并解码51个canonical回复。它是reader feature修正，不是产品缺陷。

新Native51只比Source79改变五个bounded Decommit实现/测试文件，重新构建且以原严格首次通过；旧Native50、公开诊断、reader失败和所有停止盘事实独立保留。

## 保留与磁盘

本轮精确owned Host target移除1314972855B/1982files，Native51移除1640081082B/2748files，共2955053937B。实际测试binaries、编译/proof依赖、metadata、全部protected inputs已先保留并全字节核验。更早Host/trace/Native47/48/49/diagnostic清理也有各自记录。

[归档manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembler-package-graph-manifest.json)固定13个不超过40MiB的parts、完整payload与原9份归档的逐字引用。新增3974个members、14918个logical payloads；prior references10307。完整member集合、size/SHA/mode、gzip CRC/EOF与tar zero tail均验证。compressed524383032B，concatenated SHA `ee487bdc87fd7bbdfa0670619ef49be80b3d77da431494cdd1a637072296a6f1`。临时完整tar已删除。factory raw和实际停止盘仅归档facts，原盘留外部E；本次实际签名私钥未归档。

terminal actual20567B，SHA `554a8ad5616c09b5c501b3cb12cc72f42a4b92b034fbdf968e3ed4fe503734fe`；guest receipt19872B，SHA `9a5fe0bf4952dea485e10e74e3cce3400231cb3838ea9e9089e62f7ec37e964a`。独立review145–154是其各自source/Host/static范围，不被提升为guest因果证明。

独立当前Native51静态核对v155-v2与原strict51首次验收v156随后完成；原reader、seals及reader自身失败历史按完整bytes/SHA/mode另作[补充归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-assembler-package-graph-review-manifest.json)，基础归档保持不变。两份review只接受本有限接点，不代签旧失败内部ACK因果或完整F1/M1。

## 继续开放

仅完成task2.1.2g。当前工件同盘重启未执行；完整owner/Namespace、参与者覆盖、source Action→checked deployment、Assembly/exact target/LA、闭包强保留、MM Prepared、普通SYSTEM/User Start、NORMAL activation、login/shell及完整2.1.2/F1/M1继续按原change推进。PreparationHead仍是原bootstrap preparation。
