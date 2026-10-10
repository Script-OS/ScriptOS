# F1 2.1 / BP1 2.1a：固定来源的普通 Action host 引用

## 范围与原链

父提交 `ab98468a6b94faa3bb11d988cf8e9cf43a75c171`。本片沿原 F1/BP1 开放项交付无权威 host 引用、默认 DAG codec 及原 checker/LoadPlan 接点；没有新增 Assembly/source owner、lookup Head 或授权表。

[共享引用 v1](../../../../docs/interfaces/storage-formats/native-action-reference-v1.0.md)为 112 bytes：原 RawStore ObjectId、原 DeploymentRealm 和原 Action 声明名。`DeploymentRealm` 从原 packaging 定义提升为单一 shared 定义，packaging 同名 re-export；原选择/load-plan 的 `[1]` SYSTEM / `[2]+UserId:u64le` bytes 保持。声明键检查也共用原非空、64-byte、UTF-8、控制字符/DEL/slash/backslash 与 `.`/`..` 拒绝规则。

`action_reference` 从原完整 checked owner 重编码整个 SOSWSEL2，按原 RawStore 256 KiB payload 上限拒绝过大来源，然后定位 `(workspace, realm, name)`。ObjectId 复用原 `raw_store_seed::object_id`：BLAKE3(`ScriptOS RawStore Object v1` + 一个 NUL + exact payload)，没有长度前缀或 RawStoreDomainId；不是 Assembly 内容摘要。来源固定完整 Native-only/headless 静态选择，包含该 owner 的 Actions 与 forward remote witnesses，保留原完整 composition 的 policy 效果；不是运行 AssemblyRevision 或 InteractiveProfile。

`resolve_action_reference` 接受实际取得的 source bytes、独立 owner、完整独立 checked composition 与引用：先核引用 canonical 形状、容量和 exact RawStore ObjectId，再调用原 `check_workspace_selection` 重编码比较，最后找同来源的 realm/name。`NativeLoadPlan::check_action_reference` 将解析出的原 Action instance 交回原 LoadPlan checker。没有 later Head 回退，没有将 host ordinal、PackageManifest Entry 或四份派生摘要当作持久目标。

[默认 DAG v2](../../../../docs/interfaces/storage-formats/service-blueprint-dag-v2.0.md)硬切 `SOSDAG02` / version 2：32-byte header、208-byte node、12-byte edge；node 含 required 标志、同一 112-byte 引用及原 88-byte ResourceLimits。64 nodes / 2016 edges 的最大长度为 37,536 bytes。旧 v1 拒绝；原 Requires/StartAfter、canonical 排序、无环、父 ceiling 与外部只读 admission callback 保持。不同节点可 pin 不同 source，配置字段仍不授任何启动权。

## 真实验收范围

使用固定 stable 1.98.1 的 cargo/rustc/rustdoc，独占 `/tmp/scriptos-f1-action-reference-target-20261006`、`CARGO_INCREMENTAL=0`、jobs=2、`RUST_MIN_STACK=67108864`；顶层 Cargo 均 `--locked --offline`。原子测试内部的生成 crate 命令保持原调用，不把顶层 flags 扩称为全部子命令。完整 argv、受控环境、工具版本、RC 和日志归档。

| 最终命令 / 门 | 结果 |
| --- | --- |
| `cargo test --locked --offline -p shared` | RC=0，27 组 result 共 338 passed / 0 failed / 0 ignored |
| `cargo test --locked --offline -p packaging` | RC=0，35 组 result 共 384 次 passed 执行 / 0 failed / 13 ignored，含原 compile-fail placement doctest |
| 先行 `packaging --lib --test native_deployment_realms` | RC=0，157+2 passed / 11 ignored；不重复加入完整命令结果 |
| 11 个实施 Rust 文件的 scoped rustfmt check | RC=0；`lib.rs` 单独整文件检查及固定父提交检查均 RC=1，原因同为已有 byte_stream / m1_boot 模块排序差异，本片只增加模块注册 |
| F1、BP1、umbrella OpenSpec strict / tracked diff check | RC=0 |

共享引用的 System/User 固定字节、原 realm 变长编码、错误长度/保留位/源 ID/realm/name/非法 UTF-8、User0 以及组合错误顺序均有正反断言。DAG 测试核真实 name offset 48、两 realm、旧代拒绝、source/name/padding/limits、边语义、环与外部 admission 拒绝。

两个原 typed-realm integration 用例复用实际签名 consumer/provider ELF、Package/provenance checker。固定引用序列化后再 parse；从 canonical forest 与独立签名包图、namespace/state 重建完整 composition，再经 resolver 和原 LoadPlan 得到相同 projection。mixed System/User 的同名声明共用完整 source、各自选择原部署；反转 package/instance 宿主顺序不改变持久引用。独立重算 RawStore ObjectId，并确认与 Assembly 内容摘要不同。错 realm/name/workspace、篡改 source、同包/Entry/Action spelling 但不同 provider 的新 source、正确新 ObjectId 搭配旧 checked composition 均拒绝；旧引用没有 Head 回退。

新增容量测试用原签名三包和有效 User DataGrant，通过 Dependency/State/ExternalViews/Namespace/NativeCapability/NativeDeployment 全部原 checker。256 个有序、不重叠的 909-byte data paths 的 namespace 仍在原 namespace 上限内；完整 SOSWSEL2 含最后一条 path 且大于 256 KiB，producer 返回 `ActionSourceCapacity`，没有裁剪或只 pin 局部选择。resolver 也拒绝超限载荷。

## 失败迭代

三次实际失败与原文件保留：共享 encoder `Self::parse` 固定借用 `'a` 导致 E0621 / RC101，改成独立推导输出借用的 `NativeActionReference::parse`；UTF-8 负例缩短 nameLength 后留非零 padding，实际先报 Reserved / RC101，清除 padding 后验证非法 UTF-8；容量 fixture 将 workspace 数字传给原 WorkspacePolicy 参数，E0308 / RC101，改为原 checked policy。

Reviewer 在执行前发现 DAG name oracle 偏移 56 错写为真实 offset 48 后的 padding；golden、slash 与紧随 name 的 padding 断言已修正。该旧 oracle 未执行，保留其文件与观测，不声称有失败执行。Luna 只读产品 QA 无实现阻塞；冻结提交的独立 reviewer 复验尚待执行。

## 保全与清理

[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.tar.xz)：1,178,840 bytes，SHA-256 `6fdd4b0caa988c06a41a42811abdc5aa48114c943907948db53e5c50e2e361db`，499 members / 498 manifest payload；逐成员回读验证长度与 hash。包含 21 个最终产品/合同/计划快照、diff、日志、失败文件、工具/命令 metadata、144 depfiles 与去重后的 304 个 repository compiler/fixture/Cargo inputs，共 6,586,728 bytes；428 个外部输入只保存 hash，不包含全部外部源码。

原子测试自清理了 4 个生成源；另外 5 条 relative dependency 的 child cwd 不可恢复，均明确列为 not-retained，未误归为 repository 输入，也未伪称全部编译输入闭包已保全。主测试 binary 只保留 hash。304 个 retained repository inputs 在清理前与当前源码逐项核对。

自有 Cargo target 的 1,333 文件、609,210,528 logical bytes / 613,171,200 allocated bytes 已删除；没有清理共享 target 或其它 agent 的目录。提交与 archive/Git 回读后再移除本片临时证据副本，仓库保留归档。

## 原项继续开放

F1 2.1、BP1 2.1a、BP2/BP3 与 F2 保持开放。实际来源须由 B1/BP2 独立批准的本地 context 提供 raw domain/workspace/read grant，按 exact ObjectId 获取固定 RO source，并独立认证 source/装配批准；本片 resolver 的重编码比较不是 standalone source decoder、证据取得或来源认证。

raw payload 不递归保留 source、package、proof、provider 或其它引用。BP2 config/next-start/last-usable 与实际 instance 的原 owner 须先强保留必要完整闭包，再提交选择或释放旧闭包；M1 不引入物理 GC。System machine scoped grant 和 User admission 分别由原批准来源核对。整图 workspace、真实 grants、独占资源、实际需求/预算与 reservation 必须在首个 launch 前联合准入，单节点 host resolver 不完成该门。

没有 BP2 持久选择或消费者、普通 MM Prepared、实际 assembler launch、RV64/QEMU/formal 执行，也不交付登录、interactive shell 或 M1 生产切换。source/reference/codec 本身不铸造 AssemblyRevision、PackageInstanceId、ActionHandle 或 LaunchAuthority。
