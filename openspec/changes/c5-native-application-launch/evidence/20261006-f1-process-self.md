# F1 普通 ProcessSelf common 来源（2026-10-06）

## 交付边界

原 F1 4.1 沿唯一 lifecycle/capability owner 关闭普通目标自身的能力来源：StartPermit 新 operation 3 `StartStageProcessSelf` 只为同一 ordinary Prepared Process 生成不可见初始 grant，不借父 self、BootRoot producer 或 StartPrepare 的零权利 observer 扩权。User/System 使用同一 scope、coordinator、permit pin、staged budget 和 Commit/Abort/Close/D90。无新的持久 self 对象、source table 伪造或引用账本。

[Native v12.0](../../../../docs/interfaces/kernel-abi/native-abi-v12.0.md)固定五-word OwnCall descriptor，窄 rights、depth=0、有限 deadline 和非零 budget；DELEGATED context 在 mutation 前拒绝。新增 operation 按原规范硬切 ABI 12，旧 ABI 11 descriptor/ELF 不回退。InitialGrantDigest 保留 v1 域与字段顺序，新增来源 byte 4，原 Move/Delegate 编码不变。target-self grant 不调用外部 retain/release；Process lifetime 和最终资源仍归原 D90 owner。

普通 assembler 从获批准 Assembly/EntryContract 调用本机制、machine scoped grant/User admission、Namespace、普通 MM Prepared 与正式普通 launch consumer 尚未接线。common dispatcher 的宿主证据不代表 formal-C3 的 ordinary guest 可转交 StartPermit；其选择门仍未开放这条路径。F1 2.1、4.2/BP1、B1 及完整 M1 保持开放。

## 验证与失败迭代

| 实际调用 | 结果与范围 |
|---|---|
| shared/runtime-native/packaging，all-features 并显式同步 c4 consumer feature，locked/offline | RC0；63 结果组，940 passed/12 ignored：shared 531、runtime-native 35、packaging 374/12 |
| M1 system-services，all-features，lib，locked/offline | RC0；273 passed |
| 原正式 `verify-formal-abi.sh` 最后完整调用 | RC1；14 结果组共 3686 次通过执行/10 ignored，profile/cross/ELF/调用图/栈/rustfmt 均通过；原 debt 门以 PID 808/800、裸 HPA/GPA 624/610 拒绝 |
| 三个 OpenSpec strict、11 个自有 Rust 文件格式和 diff-check | RC0 |

上表执行数按各调用记录，跨调用未去重。宿主新增覆盖实际五-word route、ABI11/DELEGATED 拒绝、User/System 提交可见性、零权利 observer、完整 grant bounds 负矩阵、mixed Self+Move+Delegate、coordinator/槽/预算/authority 漂移、terminal abort 精确回滚与单次退款、Close 幂等、coordinator D90、实际 Snapshot consumer，以及 Live self 经原 D130 scrub/final release 关闭且外部引用计数不变。

失败输入与日志全部保留：先修 ABI11 时已有的 UserRecord integration helper 非穷尽 System 分支（schema 1 仍拒绝 System）；再同步 ABI 绑定的独立 golden。初次组合 features 缺 consumer C4 feature、旧 machine trust/catalog、PackageRevision golden 均在完整测试暴露。新生命周期测试曾误用对象 slot/generation 代替真实 local raw、误判 Move escrow 和 revocation/截止边界，已按原事务语义修正，未放宽产品检查。正式首轮停旧 catalog，下一轮停新 coordinator fixture 的错误 raw，随后停旧 profile 精确比较；profile 同步后第一次完整门停旧 ELF ABI symbol 0xb，已按 ABI12 同步为 0xc，最终仍拒绝既有债务。全部原命令、RC 和中间日志见归档。

## 同源工件

LLVM notes、真实 closure builder 和两轮 Rust content builder 重建签名 fixtures。14 个 content 自文件及 source-content/source-revision 两轮逐字节相等；83 条 README 哈希已读回核对。builder public key 为 `2a0f54674739954699cd94aebbcbf608526a7e431cbbd8bf71cd24edd9928894`，canonical key ID 为 `7e81b3db959207c54f9ae0c8cac28b6593286c319a250002ed45b3279b2ed044`，独立于 protected boot key。

ordinary catalog 由原 DependencyBindings/check 与 bootstrap_catalog/build 实际生成，真实 consumer+provider1 import 成功，provider2 不进入所选两成员闭包。268 字节 machine catalog 的 SHA-256 为 `b8241e2c00a049b763cec6ad73b1524a14b71b8eb22213b7e3a637af610ebec1`；原 store、action 与 binding 语义未另造权威。

十一根 C4 profile 从实际 ELF 生成，官方候选与两次独立 producer 重放均为 140799 字节、SHA-256 `cb6cd1f738a28bbdd26797b0e6562a9f414d70dc31afb721c6ff1199a01b4ed8`，和 checked source 字节相同。55 个派生字段变化限每根的 ABI revision 及四个 digest；其余源码字节、角色、依赖、InitialHandles、Ready、权限、窗口和预算不变。最后正式运行前后 558 项构建输入一致，十一根 ELF 身份也一致；另保全 ordinary kernel、formal boot/kernel 和 Native probe，合计 15 个实际 ELF。该投影仍是历史 C4 十一根合同，不能代签 M1 system/normal 九/四根、签名 raw、kernel root semantics 回读或 guest。

## 清理

证据和实际 ELF 保全后，只删除本任务自有 debug target 1,059,029,727 逻辑字节、formal target 2,011,968,141 字节。fixture agent 删除 663,658,132 字节 producer outputs 和 164,751,719 字节 target，catalog 两轮专属 target 共 294,696,052 字节。收据记录路径消失；共享 target 未动。一次性 fixture DER 与 replay DER 已删除，归档不含私钥。

## 归档

[完整证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261006-f1-process-self.tar.xz) 3363608 字节，SHA-256 `2cc9eb2008d65f4853e16f4d2fc2148949274861cd3e9f284ef116d657f18b32`，326 个文件成员。manifest 的每个成员已读回核对长度与 SHA-256；97 份最终源码/工件副本与工作树字节相同。包内包括完整原始命令与失败/成功日志、实际签名 fixture、catalog generator/import proof、三份相等 profile、55 字段审阅、558 项冻结输入、15 份实际 ELF 与清理收据。
