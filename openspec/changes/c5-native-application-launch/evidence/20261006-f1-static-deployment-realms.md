# F1 2.1：SYSTEM/User 静态部署域共同前置

## Scope

本片沿原 F1 2.1/BP1 2.1a 实施，不新增 change。产品基线为 `3f21d0939a3cb8eec5158e57cd4457b295237568`；最终父提交 `1240c466ae5a105e06ae247a8498deedd8dfc57e` 仅发布 B1 独立复核，没有改本片产品输入。

原 User-only Deployment 改为 `Deployment(workspace, realm, key)`，realm 为 SYSTEM 或带非零 UserId 的 User。两者共用 InitialCapabilityBindings、NativeCapabilityBindings、NativeDeploymentBindings、完整选择导入和 NativeLoadPlan；没有新增运行 owner、Assembly、批准标记或授权 producer。

SYSTEM 直接受 WorkspacePolicy 预算约束，User 继续受 UserLimits 再受 workspace 收窄。User 行恰覆盖实际 User，不生成 SYSTEM 的伪 UserId=0 行。原资源最小需求、周期、assembler 来源、跨 workspace route、provider 求交和全部 EntryContract 槽检查保留。部署键仍在 workspace 内唯一；Action 按 `(workspace, realm, name)` 排序，SYSTEM 在各 User 前，User 按 UserId 排序。

Namespace v1 保留原七根静态描述与 OptionUser：SYSTEM 必须匹配 None，User 必须匹配同一非零 UserId。None 不证明 SYSTEM 批准。原 DataGrant recipient 仍匹配真实 User；本片当前 SYSTEM 无这类非空 data/mount 选择，Workspace storage owner 不替代执行 subject，也没有扩展 DataGrant principal/wire。若后续 SYSTEM 服务需要数据 view，须由原 namespace/F1/E 授权 owner 明确合同，不能伪造 User 或放宽现有保护。

`NoEnvironment` 独立。测试中的 signed consumer 原 EntryContract 要求 ProcessSelf 和 Namespace；通过仅证明静态选择可检查，不证明最早 NoNamespace loader 或运行 VFS 已交付。真实 EntryContract 是否需要 Namespace grant 没有改变。

## Persistent formats

所有受 realm 影响的外层 producer/importer 与摘要 domain 同步硬切 v2，无 v1 兼容分支：

| 内容 | magic / domain |
| --- | --- |
| Window / Related / Workspace | `SOSNSEL2` / `SOSNREL2` / `SOSWSEL2` |
| Action / LoadPlan | `SOSNACT2` / `SOSNLDP2` |
| Assembly / Related / Action / LoadPlan 摘要 | 原四个 `ScriptOS Ordinary Native …` domain 的 `v2`，末尾一个 NUL |

realm 统一编码为 SYSTEM `1:u8` 或 User `2:u8 + UserId:u64le`，SYSTEM 没有零占位。LoadPlan 最大 realm 字段由8变为9字节，总 decoder 上限按原组件公式增加1字节；没有调整 runtime quota。namespace、forest、code、rule 分量保持原格式。未知 realm、UserId=0 和旧外层 magic 拒绝；结构 parse 不认证来源，namespace/realm 一致性及整个选择仍由重建 checker 核对。

## Verification

Cargo、rustc、最终 rustdoc 和 rustfmt 来自 `/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/`。Cargo/rustc/rustdoc 为 1.98.1；使用专属 `/tmp/scriptos-f1-realm-target-20261006`、`CARGO_INCREMENTAL=0`，顶层 Cargo 命令均 `--locked --offline`。子测试的 SDK/生成源码构建仍按原测试调用，不将顶层 flags 扩称为所有子命令 flags。

| 命令 | 实际结果 |
| --- | --- |
| `cargo check -p packaging --lib --locked --offline` | RC=0 |
| 迁移后的 library + 原五项 integration targets | 257 passed，11 ignored，RC=0 |
| 新 `native_deployment_realms` integration target | 两个组合用例，最终完整命令中 2 passed |
| `cargo test -p packaging --locked --offline`，固定匹配 rustdoc | RC=0；34 组结果共374次 passed、12 ignored，包含1项 compile-fail doctest |
| 13个改动 Rust 文件的 rustfmt check | RC=0 |
| F1、BP1 与 umbrella OpenSpec strict / diff check | RC=0 |

374 是最终这次完整调用的结果和，未把早期重复运行再加总。Ignored 包括原实际工件/显式观测门，没有因本片改为通过。

新两个组合测试复用原 signed Native consumer/provider ELF 与 provenance，经过实际 Package/profile/provenance checker。覆盖同 workspace/key/package/provider/limits 的两域对照、同 workspace 内 mixed SYSTEM/User、同名 Action 分域、workspace 内跨 realm 同键重复拒绝、两种资源父行与 process floor、伪 User0 父行拒绝、namespace 两域错配和 User DataGrant 的 data/mount 拒绝边界。mixed 同时反转 package/Native 宿主输入顺序，按 parsed forest 的 canonical ordinal 重建实际包图、state 与 namespace，再经完整导入回调；selection/source/related/Action 保持一致，SYSTEM related 不吸收无关 User 父行。

LoadPlan 从同一 checked selection 和实际 ELF 派生，host placement 物化 consumer。另一合法 provider 的 selection/plan、不同 realm 的计划及旧格式/未知 realm/User0/截断/尾随均有拒绝断言。合法 realm 改写但 namespace 未匹配的输入可以结构 parse，随后重建拒绝且不进入消费回调。没有 guest 代码执行、映射、seal 或 MM Prepared 收据。

## Failed iterations retained

归档保留全部早期命令、RC 与原日志：新测试的 E0609、缺 StateBindings 导入、closure 类型推导和临时 namespace projection 借用错误；原 User 负例 prefix 漏 realm tag；mixed 错把原 host node 当 parsed canonical ordinal 的 Mismatch。它们修正后通过，不把失败执行计为验收。

首次完整命令普通测试373项通过，最后因系统 rustdoc 与固定 rustc 的元数据不匹配产生 E0514，整体 RC=1；固定对应 rustdoc 后重跑完整命令 RC=0。没有修改产品来规避该工具链错误。

最终完整调用前后640个快照项的字节长度/SHA-256 全等。快照范围是 tracked crates、Cargo/config 文件加新增测试，不声称覆盖整个仓库或全部外部工具输入。完整调用后仅同步 NativeAction/check 的三行旧 User-only doc comment；精确差异与测试/最终 SHA 均归档，无判断体改动。13份最终改动 Rust 源码在 archive 中保全。

## Archive and cleanup

[完整证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261006-f1-static-deployment-realms.tar.gz)：1512751字节，SHA-256 `a4306503599fb0982871bb5457ee3fe38155edabf2035e69e0e3443df916d6d9`，110个 member、109个 manifest payload；已逐成员回读核对字节数和 SHA-256，并核13份最终源码与工作树全等。

专属 Cargo target 清理前1270个文件、逻辑553408018字节、实际分配576368 KiB，已删除。没有清理共享 target 或其它 agent 的目录；清理后磁盘可用约51 GiB。临时证据副本在提交与 archive 回读后清理，仓库保留唯一归档。

## Remaining work

F1 2.1、BP1 2.1a、F2 继续开放：获批准不可变 Assembly 与共同持久 exact target producer、machine scoped grant/User admission 来源、SourceFactory/Head 发布、BP1 node/BP2 记录、实际 launch 的同目标 consumer、普通 MM Prepared 与 guest 均未交付。静态 source/Action/LoadPlan 内容摘要不能铸造 AssemblyRevision、PackageInstanceId、ActionHandle 或 LaunchAuthority。
