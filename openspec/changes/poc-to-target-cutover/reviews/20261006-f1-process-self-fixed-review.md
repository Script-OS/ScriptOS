# F1 ProcessSelf／ABI 12 固定提交复核（2026-10-06）

输入固定为实施提交 `4662704fd44597c17ce9fff4466e2698b0350ae9`，原 F1 [task 4.1](../../c5-native-application-launch/tasks.md)、[初始能力来源设计](../initial-capability-source-design.md)与 [Native v12.0](../../../../docs/interfaces/kernel-abi/native-abi-v12.0.md)。后续 OwnCall、foreign Process observer 产品 WIP 均排除。

结论：task 4.1 的 ordinary target-self common kernel/wire mechanism 与本轮源码、13 项独立 host 回归一致；实际 ELF 的十一根 profile 投影可独立重放。完整正式门仍为 **RC1**，普通 consumer、签名 raw 与 guest 未验收，完整 F1/BP1/B1/C5/C7 保持开放。新增确认项只有 P3 注释方向，按原 change 的 5.1 记录，不新增实体或混入产品修复。

## 按 task/spec 核对

以下源码行号均指固定 466。测试名用于定位 host 证据，不代表实际 VU 执行。

| 原要求 | 固定实现与验证 |
| --- | --- |
| exact target 来源，禁止父 self／BootRoot 借权 | `lifecycle.rs:13939–14075` 从同一 Prepared permit 取 process/epoch/context/issuer，拒绝 BootServiceSet，核对原 scope。`capability.rs:1736–1767` 只在 target 初始表产生 SelfStaged，无 caller source。User/System 共用此路径。 |
| StartPrepare observer 不扩权 | `process_self_grant_is_invisible_until_user_and_system_commit` 核对观察句柄零权及提交后 target grant；新 producer 不 Restrict/Delegate 原 observer，不借 boot-only producer。 |
| 唯一 wire 与硬切 ABI | `kernel_abi.rs:307–314` 固定 operation 3；`route_start_stage_process_self:25595–25653` 读取 ABI 12 canonical Buffer descriptor，五个 words、无附件，检查 u32 slot/epoch。真实 route 回归拒绝旧 ABI11、错误 word count，合法控制成功。 |
| OwnCall 输入 | 同一路由在 `25634–25635` mutation 前拒绝 optional parent；真实 DELEGATED/absent Reply 输入拒绝，source snapshot、target pending、authority usage 不变。原两个启动 consumer 的独立缺口仍归 [OwnCall 项目](../../start-descriptor-own-call-integrity/tasks.md)。 |
| 窄 grant 与可信时钟 | `13953–14054` 检查 rights 仅 0/Snapshot、非零 budget、depth=0、有限 deadline、clock epoch、now 与 authority ceiling。bounds 负矩阵覆盖非法位、时钟、过期、无限/零 deadline、预算和深度，失败无 mutation。机制不代签 Assembly 的 choice/ceiling。 |
| exact coordinator、pin 与容量 | mutation 前校验 exact local permit observation、已有 coordinator、目标槽与总 staged resource budget；成功才安装 self、pin permit、累加原 staged 数。混合 Self/Move/Delegate 和 coordinator/slot/budget/authority 漂移由原回归覆盖。 |
| invisibility 与 commit 重验 | SelfStaged 进入 pending/snapshot，但不可 resolve、不能普通 Close 或 final-close 绕过；`lifecycle.rs:15778–15810` 重查 exact target revocation 与 grant，再沿原 publication。`capability.rs:2206–2269` 拒绝无 lifecycle 证明的 generic self publish preflight。 |
| rollback 与结算唯一性 | `capability.rs:1805–1879` SelfStaged 没有 source reservation/外部引用，原 Move 恢复、Delegate release 保留；bounds/authority/deadline/assembly 漂移、terminal abort、Close 和 coordinator D90 回归核对无发布、单次 staged 退款。draft/final resources仍归原 lifecycle。 |
| audit digest | `lifecycle.rs:20718–20776` 保留 v1 域和 slot 升序，self source byte=4，原 TransferMode byte 不变；BootStaged 仍为 Move。digest只记录本次结果，不成为持久 capability 来源。 |
| runtime 与实际操作 | `trap.rs:830–855` 只封装 operation/Buffer/request deadline，不另编码 payload；`committed_process_self_grant_drives_snapshot_control_buffer` 实际走同一 lifecycle dispatcher 与 Snapshot consumer。它仍是 host mechanism，未证明 ordinary ecall consumer。 |
| Live self 最终关闭 | `retained_permit_typed_completion_case` 在 `39317–39333` 调用真实 producer/Commit，在 `39400–39458` 实际完成六页 host scrub 和 published D90，closed count=1、外部 refs不变；独立筛选重跑包括该测试。foreign Process observer 的拒绝归 [独立 D90 项目](../../process-observation-final-close-integrity/tasks.md)。 |
| build、profile 与 ABI symbol | Root 固定 Git 645 个 build inputs，无 overlay，运行13项 host；用归档实际十一根 ELF 重跑固定 `build-c3-profile-source`。普通 `sos-kernel` 的 absolute `SOS_KERNEL_ABI_REVISION` 为 `0xc`，与正式脚本 `:16,:2912` 的实际检查对象/期望一致；脚本不要求 formal-C3 binary 导出相同 label。 |
| 同源工件和原门 | 实施归档326文件、97份最终源码/fixture与固定Git内容一致；558项round-2 build inputs首尾一致，三profile与checked一致。15个保存的实际ELF身份保全；原正式门14组3686次通过执行/10 ignored，整体RC1，不能称完整门通过。 |
| 后续来源与部署体验 | 原 task 2.1、umbrella 4.2、BP1/B1仍开放。approved immutable Assembly/exact target、machine scoped grant/User admission、Namespace、ordinary MM Prepared和正式普通 launch consumer未接线。登录、shell、`/app`、`/deps`不由本项代签。 |

## P3：shared operation 注释混淆 caller 与 target

固定 `crates/shared/src/kernel_abi.rs:313` 写 `calling process's exact ProcessSelf grant`。Native v12.0、lifecycle `13939` 及 runtime wrapper `830` 均明确是同一 Prepared target 的 self，caller只协调启动。代码方向正确，shared 注释可能使后续 assembler consumer 误把 parent self当来源。按原 F1 [task 5.1](../../c5-native-application-launch/tasks.md)只改注释，不改变 wire/权限，不重开已通过的 mechanism，也不将其混入两个独立产品修复。

## 独立执行与实施收据

Root 从固定 Git 导出 Cargo/lock、crates、machines、targets **645** 项，首尾校验 bytes/SHA-256/mode，无源码 overlay：

```text
cargo test -p sos-kernel --lib --locked --offline process_self_ -- --nocapture
RC=0; 13 passed; 0 failed; 0 ignored; 1033 filtered out
```

这些是当前源码内的真实 host 回归，包含五-word descriptor、Self+Move+Delegate、拒绝/abort/Close/coordinator、Snapshot，以及 Live self 的 D130/published D90 closure。NoopPublication/FakeObjects、fixture scope/layout、host-issued scrub receipts仍是边界；没有生产 VU、实际 HiveBase scrub 或 guest 证据。实施侧的 contracts940/12、M1services273和正式14组执行数按其完整原日志核对，未与Root13项去重相加。

Root用固定生产 profile producer、保存的十一根实际 ELF、官方公开0x53测试 seed及原编译合同重放一次，RC0，输出 **140799 bytes**、SHA-256 `cb6cd1f738a28bbdd26797b0e6562a9f414d70dc31afb721c6ff1199a01b4ed8`，与固定checked逐字节相同。没有独立重新cross-build这些ELF，没有改checked source或protected boot key；临时fixture DER执行后立即删除。该 producer 的 source/content/environment/builder digests采用原正式测试输入，不能作为真实认证源码provenance。投影保留历史C4十一根合同，不代签M1 normal/system根语义或signed raw。

与固定父d99的profile比较，变化限11根各一项ABI revision和四个派生digest，共55项；其它源码字节在掩蔽这五种字段后相同，原权限/窗口/角色/依赖/预算未调整。归档的97份final-source只证明内容字节；其中19个Git100755文件在tar内归一化为0644。Root独立frozen checkout保留Git原mode，不能直接把实施tar当成完全保持权限的checkout。

原完整formal round-2记录的HEAD是d99，但它构建的是当时ABI12工作树：558项round-2源指纹前后相同，Root逐项核对也全部匹配固定466；97项最终源码/fixture与固定466匹配，实际15ELF保全。整体 **RC1** 的终止因是原 `pid_message_ipc current=808 limit=800` 与 `raw_hpa_gpa current=624 limit=610`，没有放宽债务或预算门。无签名raw/QEMU receipts。本次host/projection构建首次成功；Root nm检查器曾把ordinary-only label误要求在formal-C3也存在，随后校正检查对象和脚本路径，保留检查器失败记录，不作为产品构建失败。

完整实施证据仍见[原报告](../../c5-native-application-launch/evidence/20261006-f1-process-self.md)和[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261006-f1-process-self.tar.xz)。独立Root输入、命令/日志、源校验、profile、nm、只读QA和清理收据见[本轮证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-process-self-fixed-20261006.tar.gz)与[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-process-self-fixed-20261006-manifest.json)。本轮只清理Root专属`/tmp/scriptos-root-abi12-process-self-audit-20261006-4662704fd445`，共享target/他人缓存不动；Root未改产品实现。

**后续摘要勘误（2026-10-06）**：上文终止因只列PID与raw，遗漏同一原 `formal-final-round2.log:946741` 的 `fixed_megapage current=237 limit=236 REGRESSION`；实际原日志共三项回归，非后续D90修复新增。固定来源、逐行delta与两个非用户映射测试反例见[独立对账](20261006-debt-regression-delta-review.md)。原日志/工件/本轮证据包不改，原整体RC1及未到signed raw/guest的边界保持；分类修正单独立项，实施验收待独立固定提交。
