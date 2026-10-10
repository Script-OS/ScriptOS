# Ready 后普通 SYSTEM MM 请求审计（2026-10-03）

基线 `277731d4afc15872a4e798809cbfee8bfc568925`，下列源码位置均按该基线引用。承接 [MM core](20261003-mm-core.md) 与 [handoff](20261003-mm-handoff.md)，对照 [Memory Service / SystemMemory](../../../../docs/architecture/system-services/memory-service.md)、tasks 5.1/5.2/5.8 和 MM-2/DEV-1 核对18项。确认 **[P2] 同一 bulk profile 可用新 request 再次发布**，已立 [限定修正项](../../bulk-profile-single-publication/proposal.md)，PROPOSED、未实施。

## 逐项对账

| ID | task/spec 不变量 | 当前实现、证据与边界 |
|---|---|---|
| R01 | Ready 后才消费普通请求 | `memory-manager.rs:283` 的串行 loop 调用 active registry，生产 body 受 `target_os=scriptos` 条件保护。host tests 不执行这个 Native binary 或真实 Receive。Ready composite 由既有 handoff 报告持有。 |
| R02 | current root 的 operation subset | `mm_registry.rs:653–691` 在 payload decode/placement 前核 Active、trusted envelope、root roster长度与 supported operation；caller不能自报允许集合。三项原 gate tests 通过。C4 roster 编译分支与 C3 冻结输入不混用。 |
| R03 | direct origin 与完整身份 | `resolve_requester:1456–1539` 核 BootRoot/BootServiceSet、双 generation、root role、workspace/package及已绑定Process；origin=current_sender、expects-reply、无delegation。original identity tests通过。kernel-minted事实与私有local ledger不是payload身份认领。 |
| R04 | canonical wire 与失败零shape | 生产 loop `memory-manager.rs:306–368` 先授权再decode；decoder不符合协议返InvalidRequest，结构损坏/缺Reply使边界fail-stop。该文件`commit_system_memory_reply:1224`只为成功Buffer reply快照DelegateExact。该adapter由物理源码核对，未主机执行全loop。 |
| R05 | 同 key 同字段恢复，字段漂移拒绝 | MM device/bulk admission按requester/request复用Projecting或Reserved，先核purpose/spec/profile和exact target；旧释放事实及high-water约束新placement。原device/bulk replay/abort tests通过。这证明同request恢复，不能证明同profile只有一条request。 |
| R06 | local placement与账本失败原子性 | `:887–944,1043–1124` 先选空slot、核virtual charge，再用layout-core place；placement成功后才写high-water/usage/Projecting。原generation-wide槽预算和容量tests通过。未动态耗尽MAX operation/reservation generation。 |
| R07 | 双guard与owner计费 | device在caller AddressSpace用Device region，bulk在sealed provider AddressSpace用Shared region，均保留永久双guard。`mm_registry_anonymous.rs:338–352`将data+2页virtual计入原owner；provider MappingRecord沿用owner charge。不是第二份物理backing或新的provider policy。 |
| R08 | Observe 先于 Project | adapter `:765–824` 只把exact StalePermit观察解释为无projection；已存在同record则原地commit，Released再走release/ack；Observe失败保留Projecting，ambiguous结果不另取slot。kernel原device dispatcher host闭环通过，Native adapter未独立执行。 |
| R09 | Released→ACK→本地退款 | `:827–934`与registry`:1220–1332`先Observe/Cancel，Released才进ReleasePending；ACK成功才删除range、减virtual、推进generation并存tombstone。原MM release和kernel dispatcher fixtures通过；真实HS/device teardown不是该host结果。 |
| R10 | DMA身份与backing由原联合门决定 | `driver_dma_window_target:695`只导出trusted caller的Process/AS，payload只有request/profile；kernel `memory_control.rs:1449–1623`重验Active control、pre-Ready root、完整mapping、live resident与唯一Device。原combined production driver host fixture通过，无实际硬件pin证明。 |
| R11 | DMA重放不重签source | kernel `:1625–1717`存在对象时要求唯一source、rights/budget/depth且grant可用，fresh分支才预检容量/新deadline。combined host fixture包含同object/source恢复与request漂移拒绝。跨operation序号及所有grant漂移不由本轮穷尽验收。 |
| R12 | bulk target不由caller自选 | `bulk_buffer_window_target:715–790`按owner root/key定位owner object及sealed provider layout，核长度/identity；kernel op6再次核profile digest、Endpoint/publication/provider和resident。原MM target及kernel bulk fixture通过；MM投影不能反定义sealed policy。 |
| R13 | **[P2] 每profile只发布一个Buffer** | MM`:948–1124`只按requester/request恢复；kernel `memory_control.rs:1973–2098`和`buffer.rs:1101–1137`也只按generation/owner/request查对象。MM合法7页输入产生两条同profile布局；kernel第二request成功生成另一Buffer，相同owner mapping、另一provider reservation、deadline1150→1155。详见独立提案。 |
| R14 | quota与唯一性是不同拒绝条件 | 原C4 MM fixture owner virtual=4，初始1页+首个带双guard的3页后，第二placement因CapacityExceeded拒绝。另一canonical host import仅改owner virtual=7并重算transfer digest，原parse/stage通过后第二placement被接受。生产budget/机制与原fixture主体均未改。 |
| R15 | kernel publication与grant恢复 | 原kernel host bulk fixture核capacity/无view失败无发布、首次成功、满table等值恢复、字段漂移；新观察保留其联合门，在成功后关闭临时descriptor腾出空间，再提交另一合法reservation/GVA。不是修改private ledger/PTE来制造第二对象；也未执行后续custody数据访问。 |
| R16 | Reply gate仍独立 | `production_runtime.rs:2656`用原generation/owner/request解析Buffer，并重验sealed binding/source handle/grant与DelegateExact。每个request内的source唯一性不等于跨request的profile唯一性。本轮没有运行新的Reply/custody端到端证明，不扩大隔离结论。 |
| R17 | 实际selection与现状观察分开 | 前4命令15项唯一既有tests通过。05/06零选；07/08夹具宏路径编译失败；09选中但被4页额度拒绝；10 kernel与11 MM最终各执行一项现状观察。修正和原日志全保留，两项diagnostics不计为实现正确的17项测试。 |
| R18 | 本轮边界与剩余债务 | scoped Atlas的kernel search为partial closure，物理源码优先，不据空caller作全仓断言。单次profile消费及Close/terminal后的事实寿命由新项设计；请求序号域、普通D90 completion reuse、完整MM-2/DEV-1与C5登录/shell/`/app`/`/deps`继续独立审查。 |

## 证据与实现范围

[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/mm-system-runtime-20261003/README.md)保存11条实际命令、所有原stdout/stderr、三版test-only补丁、source/lock SHA、物理test声明、严格OpenSpec及范围检查。生成摘要中错误的exact-selection/`passed`字段保留初版和更正；root从原stdout独立核定，不以RC0替代测试执行。

MM观察首次publication的Buffer raw handle是本地合成值，证明MM admission而非真实Buffer grant；kernel观察使用现有三根production-shape host图及测试resident/device gateway，证明当前op6事务可发布第二对象。两者没有串成真实十一根C4、guest MM Receive/Reply、PTE/HS或硬件运行，更不宣称普通用户路径。原规范的每profile单次约束与等值恢复仍是目标，不为当前实现放宽。

本轮只增审计/立项/证据；本轮未改Rust、manifest/lock、权威正文或生产预算。并行M1/D132文档保留并排除于提交；两处共享索引只提交本轮新增。两个专属Cargo缓存由root按确切路径清理，共1820068KiB。隔离工作树因pinned task/workspace保护未能归档，原始补丁及最终观察源已保全，工作树继续保留。C4正常出口和C5设计/apply状态不由本轮改变。
