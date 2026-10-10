# Tasks: 普通SYSTEM与用户Native启动

> 本 change 包含设计交接、范围受限的 F1 common kernel/wire 和 boot source 输入实施切片。勾选只表示对应切片及证据已完成；source 的真实 guest 验收不代表 exact ordinary target producer、普通 MM Prepared、普通应用 guest 或完整 F1/F5/M1 已交付。后续步骤见[implementation-plan.md](implementation-plan.md)；领取前投影当前切片并检查 umbrella phase，不得因本文件的局部完成项归档本 change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐5个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. F1 prerequisites and bounded common slice

- [x] 2.1.1 沿原 typed machine/packaging、RawStore 自域与唯一 assembler 恢复链交付机器批准的 immutable source 实际读取和固定：exact Action/EntryContract/ResourceLimits 与 workspace/generation/domain/source bytes 同源；原 root image/final Manifest 全字段批准，真实 claim/Ref 保留，无 later Head/name fallback，原临时 heap/window 有界。范围与拒绝门见[实施设计](boot-source-input-design.md)；真实 20-call producer、首次/重启 SYSTEM9 各 21 events，以及只缺 business Ref 的合法 RawStore 上 8 Ready 后 Source stage 拒绝 19 events 见[实施证据](evidence/20261008-f1-boot-source-input.md)。负向只观察 ReadyFailed request，未观察 D90 completion。本项不产生 LaunchAuthority/MM Prepared，不把 BootstrapPreparationHead 冒称 AssemblyHead；完整 2.1/F1/F2/BP1/BP2/BP3 继续开放。
- [ ] 2.1.2 沿原 Package owner / exact machine CatalogBinding / publication Ref / current trust / storage mapping，向受权 SYSTEM assembler 交付不可变 winner record、content object 与 provenance 的有界范围读取；原 provider/client、machine invocation/bulk、kernel/local-peer gate 同源批准，真实 guest 使用原窗口与 allocator，嵌套读取不重置外层 deadline。见[实施设计](package-content-input-design.md)。此项不自证 workspace projection，不关闭独立完整 composition、Assembly/LA、闭包保留、MM Prepared、普通 Start 或 NORMAL。

  共用 wire/provider/client 与机器准入实现检查点见[实际证据](evidence/20261008-f1-package-content-input.md)：四组 host 2544 passed/29 ignored、20-call producer 和静态 HS 栈门通过；原严格首次启动仍未到 Assembler Ready，同盘重启未运行。实际 Native 请求/回复定位到原 AuditCapacity→Unhealthy→Package Heap 退出链；先由既有 A2/A3 闭合 durable sink/exact ack/压力恢复，再重跑本项。完整 2.1.2、独立 package-query-memory-lifecycle 与 M1 继续开放。

  2026-10-09当前首次门已更新：A2及A3有限前置后的producer14沿未修改原严格SYSTEM9脚本，九组canonical Ready Success与额外restore/finish通过，外层RC0/912.765秒，21事件；完整历史源码/实际ELF/include及原工具绑定、有限归档见[新启动证据](evidence/20261009-f1-package-system9.md)。此前八Ready timeout不证明死锁或d3修复因果；本工件同盘重启、完整query生命周期及其余2.1.2验收尚未交付。2.1.2、A3压力、普通Start/login及完整M1保持OPEN。
  - [x] 2.1.2r 为原严格 SYSTEM9 gate 交付显式同盘重启输入：以 mandatory 前次 receipt SHA 绑定同一 producer/source/ELF/firmware/tools、前次真实 PASS/原21事件及退出后的 run.raw，复制到新外部 output；原 producer 初始盘与父证据不变。记录新盘初始/结束事实并核父证据 before/after 稳定，拒绝 partial/FAIL/漂移/事件 residue/改盘/错代；原 observer、strict reducer 和超时/资源预算保持。历史 producer19/634源的严格首次与同盘重启均通过：每轮21事件、九个同frame/PC+4成功Ready、额外restore/finish，mandatory首轮receipt pin及停止父12文件稳定；原21项validator测试和独立两轮准入通过，见[证据](evidence/20261009-f1-system9-restart.md)。不代签query全部生命周期、A3压力或完整2.1.2/M1。

  - [x] 2.1.2r.1 核当前producer33/Source60沿原strict gate的同盘重启：使用已实际PASS首轮停止盘和mandatory receipt SHA，保持原driver/observer/reducer、1800秒预算与父12文件不变；解决当前producer23重启FAIL留下的代际验收缺口。只验九Ready及额外restore/finish，不代签普通Start、动态WouldBlock恢复或Native容量/Buffer验收。 当前首次436.933秒、同盘重启630.129秒均PASS；各21事件，635源、父12文件及原67绑定输入核对通过，见[当前有限证据](evidence/20261010-f1-current33-system9-restart.md)。

  2026-10-09当时producer23检查点：原严格首次PASS（21事件/9 Ready），同盘重启FAIL（16事件/7 Ready、RC1、非超时）；公开ReadyFailed wire的固定域decoder实际匹配仅证明摘要输入，未观察MM reply/Close或恢复。首次完整停止父12文件及当前634源已沿原门核验，有限记录见[当前证据](evidence/20261009-f1-current23-first-restart.md)。该代重启失败保持原记录；后续当前33窄门见2.1.2r.1，完整2.1.2与M1保持OPEN。
  - [x] 2.1.2l 在原共用 checker 中接通 SOSWSEL2 的 local-consistency 重建入口：独立 checked graph 与每项完整 namespace 按原声明顺序进入同一 code/forest、capability、provider aggregate/state writer 和 deployment 联合门；完整 owner policy 核对，remote 行拒绝，原 workspace projection 逐字比较后才 callback。原机器 sole-SYSTEM fixture producer 消费此入口；覆盖 SYSTEM/User、empty owner、错 owner/namespace、多个接收槽/client 及伪造 final。没有 remote 行不证明没有外部 reverse clients，不以此 API 认证参与者覆盖、publication、Assembly 或 grant；完整 2.1.2/2.1/F1 与实际 Native consumer 保持开放。完整 Host 432 passed/0 failed/26 ignored、原 producer45 20 calls/17 artifacts、Native13 与当前 HS 原门通过；旧 pin 拒绝与重审历史见[有限证据](evidence/20261010-f1-workspace-local-checker.md)。

  - [x] 2.1.2t 由最终 Manifest 批准的实际 RootImage/StartupData 向 Assembler 交付独立 current epoch 与完整 roster，复用 Package canonical trust input；真实 client 在原 outer end/call/window/scratch 边界核完整 provenance hash 和每个512-byte slot的原签名、exact revision、current policy及严格全slot次序。旧376-byte尾区拒绝，两侧实际StartupData与Manifest逐字一致。Host2684/0/30、producer46原20calls/17artifacts、Native13、两侧当前kernel及HS原门通过；原严格当前首次SYSTEM9为21events/9SuccessReady/postnine restore-finish，outer RC0/504.460秒。失败历史和清理见[有限证据](evidence/20261010-f1-assembler-current-trust.md)。本项不关闭完整graph/Namespace/coverage/Assembly/LA/MM Prepared/ordinary Start/NORMAL或M1；当前同盘重启未执行。

- [ ] 2.1 与 BP1 共用一个可持久重建的 exact ordinary target 引用合同：从已批准的不可变 Assembly 和 checked deployment 导出，不把 PackageManifest Entry、host 组合 instance 序号或名称当作独立启动权；覆盖普通 SYSTEM 与 User 两类目标并分别认证其机器 scoped grant / admission 来源。更新 BP1 node 与 BP2 选择记录后，由实际 launch consumer 核对同一目标。共同 SYSTEM/User 静态部署域、Action 选择和 load-plan 的 v2 前置沿原 checker/import 实现；它们尚不能提供获批准的持久 exact target 或 machine scoped grant。普通 SYSTEM 的 kernel/wire identity slice 已在 2.2 完成。见[BP1 开放项](../c5-service-startup-blueprint/tasks.md)。局部交付、完整测试、失败迭代与清理见[静态部署域证据](evidence/20261006-f1-static-deployment-realms.md)；本项保持开放。
- [x] 2.2 完成 bounded ordinary SYSTEM identity common kernel/wire slice：sealed `ExecutionSubject::System { assembly: AssemblyRevision, package_instance: PackageInstanceId }` 经与 User 共用的 Assembler StartPrepare/Stage/Commit 路径和 `ServicePager`；精确校验 scope/context/issuer/layout/charge owner 并执行 canonical 编解码；共同消费者覆盖 `SealedCaller`、Receive、Fault、Audit 与 ordinary exit，BootServiceSet 专用 gate 拒绝 System。该切片交付时 Native ABI revision 固定为 11（规范 v11.1）；4.1 的普通 ProcessSelf 切片交付时硬切至 12；当前 Native major 为 14（[规范 v14.0](../../../docs/interfaces/kernel-abi/native-abi-v14.0.md)），继承 v13.0 与普通 ProcessSelf staging 条款并要求 executable/descriptor exact 14，拒绝旧 major。Receive revision 3、Fault revision 2、AuditRecord revision 2（规范 v2.1）；UserRecord/Membership schema 1 继续拒绝 System。相关真实 fixtures 已重建并签名，current golden/catalog inputs 已同步，见[F1 SYSTEM identity evidence](evidence/20261005-f1-system-identity.md)。此项仅完成 kernel/wire slice，不包括 immutable Assembly/exact target producer、machine grant/mint producer、普通 MM Prepared 或 guest 交付；因此 2.1 与完整 F1 保持开放。
- [x] 2.3 修复 F1 引入的独立 `sos-kernel` binary 构建门：`proc::active_runtime_caller` 跨 Rust crate 调用 library 的 `ExecutionSubject::matches_issuer`，而固定 bc5c 实现为 `pub(crate)`，导致 none-elf 普通 kernel binary 的 E0624；此前 lib tests 与 `sos-kernel-formal-c3` build 未覆盖该入口。保留同一 exact subject/issuer/package predicate 和单一判定来源，仅提供有文档的必要跨 crate 可见性，不扩展 authority/mint 或复制判定。实际 binary cross build RC=0；原正式脚本复跑越过该门后在 checked profile 比较门 RC=1。发现见[独立复验](../poc-to-target-cutover/reviews/20261005-f1-system-identity-review.md)，完整命令、RC、实际 ELF 与失败/成功日志见[修复证据](evidence/20261005-f1-kernel-binary-visibility.md)。本勾选只关闭独立 binary 编译门，不代签整代 profile/guest。

原 2.1 的 [host 持久引用切片](evidence/20261006-f1-pinned-action-reference.md)已共用共享 112-byte `{RawObjectId, realm, declaration name}`、完整 SOSWSEL2 导出/核对与原 LoadPlan 重建；BP1 DAG 已硬切 v2。源 payload 超过原 256 KiB 则明确拒绝；无 later Head 回退或 host ordinal 持久化。机器批准的 SYSTEM source 实际读取与固定已由 2.1.1 交付；普通 exact target/Assembly 来源认证、User admission、完整闭包强保留、BP2 选择、machine scoped grant、整图准入及真实 ordinary launch 尚未接通，2.1 继续开放。

## 3. F5 implementation prerequisites

- [ ] 3.1 在原普通 launch/MM Prepared 事务中确定整组 Native placement 的核对归属与次数，消除逐 member 物化重复扫描同一完整闭包的成本；固定同一 checked closure 与不可变 bases，保留首个输出前的整组 alignment/overflow/overlap 核对，以及每成员失败不触及该输出的边界。按实际工件规模、资源上限和真实 consumer 测量验收，不通过缩小既有 quota、删除核对或另造全局 cache/owner 规避。修复前 host API 的立方比较次数与 4–64 member 观测见[独立审计](../poc-to-target-cutover/reviews/20261005-native-closure-geometry-review.md)；尚未发生 guest deadline 验收，实际 MM Prepared consumer 未接线。

host 部分已按[局部修复证据](evidence/20261005-f5-native-placement.md)硬切为一次 `place(&bases)` 核完整闭包，返回借用同一 checked plan 与不可变 bases 的视图，再逐 member 物化；完整 packaging 套件、失败输出边界、不可变借用 doctest 与 4–64 实际 checked fixture 的 debug/release 观测通过。原普通 MM Prepared、真实运行预算/上限与 guest consumer 未接线，3.1 保持开放；原审计的每成员 API 描述是修复前固定输入，不代表当前 API。

## 4. F1 ordinary ProcessSelf 原 owner 前置

- [x] 4.1 在原普通 StartPermit/staging/Commit/D90 事务交付 target-self 来源：由 exact Prepared Process 与生命周期撤销域产生窄 self capability，保持观察 ProcessHandle 零权。Native ABI 硬切 12，operation 3 的唯一五-word descriptor 见 [v12.0](../../../docs/interfaces/kernel-abi/native-abi-v12.0.md)。User/System 共用 coordinator、scope、槽位和有限 deadline/预算门；覆盖混合转交、失败零发布、Close/Abort/Commit 与 coordinator D90 的单次结算。该 bounded common mechanism 不完成 2.1 的获批准 Assembly/exact target、Namespace、MM Prepared 或正式 M1/guest 来源。

局部实施及原正式门结果见 [ProcessSelf 证据](evidence/20261006-f1-process-self.md)：完整 host contracts 940 passed/12 ignored，M1 services 273 passed；正式门 14 组结果为 3686 次通过执行/10 ignored，最终仍由既有 PID 808/800 与裸地址 624/610 债务拒绝。ABI 12 的实际签名 fixtures、ordinary catalog 与十一根 C4 checked profile 已同源重建；签名 raw、guest、普通 assembler consumer 和完整 F1 保持开放。

## 5. F1 审计文档修正

- [x] 5.1 将 shared operation 3 的注释从 calling process 的 self grant 修正为同一 Prepared target 的 self grant，与 Native v12.0、原 lifecycle producer 和 runtime wrapper 一致；只校正文档方向，不改变 operation、授权或实现。固定 `4662704f` 的独立复核见 [ABI12/ProcessSelf 审计](../poc-to-target-cutover/reviews/20261006-f1-process-self-fixed-review.md)。
  验收：ABI v12.0 §1 将 operation 3 定义为普通 Prepared Process 初始表中的 ProcessSelf observation；`runtime-native::TrapCall::start_stage_process_self` 以 StartPermit 为 target，原 lifecycle route/`StartCommitAuthority::start_stage_process_self` 从 permit 解析 Prepared target 并产生 observation，StartPrepare 返回的 ProcessHandle 仍为零权观察；descriptor operation 编号和 wire schema 未改。`rustfmt --check`、OpenSpec strict 与限定 `git diff --check` 通过；未构建或新增测试。2.1 与 3.1 继续开放。

- [x] 5.2（截至 2026-10-07 的文档修正）纠正 task 2.2 与 implementation-plan F1 的当时 Native ABI 描述：当时 exact major 为 13，保留 identity v11.1 与 ProcessSelf v12.0 的历史切片/回执；v13 的条款继承不允许旧 major executable/descriptor 运行。该项记录的是当日完成范围，不描述当前 ABI。只修正文档，完整 F1/F5/M1 验收状态不变。
  验收：当时源码常量与规范均为 exact13，两处当时现行说明已区分历史版本，历史 identity/ProcessSelf 回执逐字未变；全部本地链接、限定 diff 和 OpenSpec strict 通过，见[文档校正证据](evidence/20261007-f1-current-native-abi-docs.md)。未构建或新增测试。

- [x] 5.3 修复 current exact ABI13 与正向 Native corpus/provenance/Catalog consumer/golden 的代际漂移：先由原 `shared::native_profile` owner 将完整平台 requirement 正文和摘要域同步至 ABI13，再由原 content/closure/note producer 重建完整 ELF、manifest、EntryContract 和 detached provenance，以显式测试公钥验签并重导原 deterministic golden。保留旧 major 和错 requirement 的拒绝控制，不以手改 note/header/hash 或放宽 exact gate 更新签名输入。固定 95f87757 的四项 packaging lib 失败已独立确认为 ABI12 positive manifest 与旧 PackageRevision golden；记录及范围见[ABI13 corpus 修复证据](evidence/20261007-f1-abi13-corpus.md)。本项不交付正式机器 profile、9/4 启动、exact ordinary target 或 guest；2.1 与 3.1 继续开放。

- [x] 5.4（截至 2026-10-07 的文档修正）同步当时 current Native major 的独立文档漂移：native-notes、RootImage当前字段、memory-service现行说明及interfaces索引当时指向 exact13/v13.0，保留v11.1/v12历史规格与2026-08-30 checkpoint。固定95的独立review及四点只读census已确认；该项记录的是当日完成范围，不描述当前 ABI。本项另片完成，只校正当时现行文档；四处链接、历史正文、限定diff与OpenSpec strict通过，见[当前版本文档证据](evidence/20261007-f1-current-major-docs.md)。不改变wire/schema/运行期或扩大5.3产品范围。

- [x] 5.5 同步 task 2.2 与 implementation-plan F1 的当前 Native ABI 描述至 exact major 14 / v14.0：保留 identity v11.1、ProcessSelf v12.0 与截至 2026-10-07 的 ABI13 文档修正回执作为历史事实；当前条款继承 v13.0 与普通 ProcessSelf staging 规范并要求 executable/descriptor exact 14，拒绝旧 major。只改这两处当前说明及 5.2/5.4 的历史范围限定，不改 5.3 corpus、其它已同步至 ABI14 的文档、wire/schema/运行期或验收状态。
  验收：源码常量与规范均为14，两处current说明及其本地v14.0链接一致；5.3任务正文与635份产品源码不变。OpenSpec strict与限定diff通过，见[ABI14文档同步证据](evidence/20261010-f1-current-native-abi14-docs.md)。未构建或重跑Native/guest门，完整F1/M1保持开放。
