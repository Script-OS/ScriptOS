# F1/BP1 固定来源 Action 引用独立复验

固定实现 `534c94f243fb0f9199a4420e0dea91d25d507600`，父提交 `ab98468a6b94faa3bb11d988cf8e9cf43a75c171`。Root 从固定 Git 冻结源码，三条命令共 **10 passed / 0 failed / 0 ignored**；655 份声明输入前后 bytes/mode 不变，实施方保留的 304 份仓库编译输入与固定 Git 全等。可接受原 F1 2.1 / BP1 2.1a 内这个无权威 host 引用、DAG v2 和原 checker/LoadPlan 切片；未确认需再次修改的产品缺陷。它不完成完整 F1/BP1、M1 启动或普通应用运行。

## 按原 task/spec 核对

| 原合同 | 固定实现与独立证据 | 结论与范围 |
|---|---|---|
| BP1 2.1a / F1 2.1 要固定 immutable Assembly 中的完整 checked deployment，原 Entry/host ordinal 不足以区分 provider。 | `NativeActionReference` 保存完整 `SOSWSEL2` 的 RawObjectId、原 realm、原 declaration name；`action_reference` 从同一 checked owner 导出完整 source。 | 无稳定 Action ID、额外部署表、四摘要或另一 source owner；workspace/deployment/entry/namespace/CAP/ENV/资源与依赖选择仍由原 source 承诺。 |
| 原 RawStore ObjectId 独立于 Assembly 内容摘要及 caller domain。 | 原 `raw_store_seed::object_id` 为 `BLAKE3("ScriptOS RawStore Object v1\0" || exact payload)`；两域 integration 独立重算并与 Assembly digest 区分。 | 不加入 length、RawStoreDomainId 或新的 source 摘要；读取 domain/workspace 的批准来自外层本地 owner。 |
| 完整独立 composition 先核 source，不能从后来的 Head 或自报目标补选择。 | resolver 先校验 reference canonical 形状、payload 容量和 exact ObjectId，再原 `check_workspace_selection(owner, source)` 逐字节重编码比较，最后查同 source 的 realm/name。 | source bytes 不能自身证明批准、完整参与者证据或当前可用性；该 API 不取得证据，也不是 standalone decoder。 |
| Action 只引用原已检查部署，LoadPlan 保留同一 owner。 | `find_action` 共用于原 Action projection 与新引用；`NativeLoadPlan::check_action_reference` 把解析到的原 instance 交回 `NativeLoadPlan::check`。 | ordinal 只在同一次 checked composition 内使用，不进入持久引用；多个声明可引用同一部署并共享其 plan。 |
| 普通 SYSTEM 与 User 共用静态表达，但授权来源分别核对。 | 原 `DeploymentRealm` 提升为一个 shared 定义，packaging re-export 同一类型；原 `[1]` / `[2]+UserId:u64le` 编码保持，User0 拒绝。 | 没有第二个 realm enum、伪 User 或新执行 subject；名称域仍为 `(workspace, realm, name)`，SYSTEM 并不由 `None` 自动获权。 |
| 原声明键规则与 canonical wire 必须一致。 | 112-byte record：source 0..32、tag 32、name length 33、零保留 34..40、User 40..48、UTF-8 name/padding 48..112；共用原单组件规则。 | 长度、零 source、realm/User 配对、UTF-8、控制字节/DEL/路径分隔符和 padding 由同一 parser 拒绝；encoder 回读该 parser。 |
| DAG 必须硬切而不接受旧 Entry 语义。 | `SOSDAG02` / version 2；208-byte node 为 id/required/3 零字节/112-byte 引用/88-byte limits。旧 magic/version 拒绝。 | 原 64 nodes、2016 edges、12-byte edge 不变；最大 `32+64×208+2016×12=37536` bytes，小于 Raw Object 256 KiB。 |
| Requires/StartAfter、排序、环和父 ceiling 仍保留原语义。 | 原 parser/admission/encoder 保持，嵌入新 reference；两种边共同无环，callback 接收独立批准的来源检查。 | canonical 和单节点 ceiling 比较不预留总和、不启动服务；整图真实需求、独占资源和 reservation 仍须原 owner 在首个 launch 前核。 |
| 持久 source 不能被裁剪到能发布的局部内容。 | 新容量 fixture 用原签名三包、有效 User DataGrant 和 256 条合法、排序且不重叠的 909-byte namespace paths，走全部原 checker，再产生完整 SOSWSEL2。Root 实际测试通过，producer 对超 256 KiB 返回 `ActionSourceCapacity`。 | 这是完整合法 checked source 的生产拒绝；resolver 的任意超限 bytes 拒绝另由两域用例覆盖，没有缩小原 namespace quota 或只 pin 部分 source。 |
| 同包/Entry/声明名的不同 provider 必须区分；旧引用保持原 source。 | 两域实际签名 ELF fixture 改 provider 后 source ID 改变；旧 ID/新 source、正确新 ID/旧 checked composition，以及旧 source/新 composition 都拒绝。 | 新引用不能悄悄选择不同 provider；没有 later Head fallback。这里只证明 host 检查行为，未签发或执行 live ActionHandle。 |
| 输入重排不能把 host 序号当持久身份。 | mixed SYSTEM/User 同名 Action 共用完整 source、各定位原部署；反转 package/instance 输入仍得到相同持久引用，独立重建后得到原 plan。 | 保留 source 内 canonical 图与共享关系；不以单根摘要相同替代原完整 composition 对应检查。 |
| BP2 配置/next-start/last-usable 与实例 owner 保留完整引用闭包。 | 新规范明确 raw payload 不递归保留 source、packages、proofs 或 providers；本片没有实际 strong-retention consumer。 | 原 BP2 2.2 与实例生命周期继续开放，不能用持有 ObjectId 代替强保留、提交收据或释放记账。 |
| B1/F1 的 source 批准、machine grant 与 User admission 必须实际消费。 | 新 API 和 DAG 字段均无权威；原 F1 2.1、BP1 2.1a 未勾选，新 BP1 2.1b 限 host 前置。 | 没有真实 approved raw read、source approval、machine-grant/mint、User admission 或 BP2 记录，不签收完整目标/启动权。 |
| F2/BP3 与后续登录/app-deps 要有实际 no_std 服务消费者。 | 固定 runtime 接点另保存 8 路径：当前 assembler 完成两窗口 preparation、释放 heap 后 Ready/idle；新 resolver 仍为 `packaging` host API。 | 原 portable `package-native-core` 当前只共用 ELF/profile/record/recipe；recipe 不是完整 NativeLoadPlan。实际消费者应沿原 F1/F2 下沉/复用同一检查链，补 allocator、输入保留、MM Prepared 和 launch，不能复制检查器或把 parse 当启动。 |

规范见 [Native Action Reference v1](../../../../docs/interfaces/storage-formats/native-action-reference-v1.0.md) 与 [DAG v2](../../../../docs/interfaces/storage-formats/service-blueprint-dag-v2.0.md)。旧 DAG 文本仅保留为 historical inactive 格式。23 路径固定提交含 12 个产品/测试 Rust 路径；未修改 kernel authority、原 MM/PM 运行机制或 boot/source owner。

## 固定输入与独立执行

声明布局继承前次固定输入，并加入全部 peer repository compiler/fixture/Cargo inputs 与当前原 task/spec，合计 **655 路径、21910212 bytes**。逐项记录固定 Git blob/mode/bytes/SHA，两个已删除旧 helper 的 tombstone 保持不存在。304 peer 输入合计 6586728 bytes，全部归档 bytes/SHA 与固定 Git 相同。绝对捕获路径只作来源记录；Root 使用 `repository_path` 和 `archive_path`，没有从这些路径读取外部源或私钥。

在独占冻结目录以 stable aarch64-apple-darwin **1.98.1**、匹配 RUSTC/RUSTDOC、`--locked --offline`、incremental=0、jobs=2、64 MiB test stack 执行：

```text
cargo test -p shared --locked --offline --test native_action --test service_blueprint -- --nocapture
cargo test -p packaging --locked --offline --test native_deployment_realms -- --nocapture
cargo test -p packaging --locked --offline --test native_action_source_capacity -- --nocapture
```

分别 3+4、2、1 passed，三次 RC=0，全部 0 failed/ignored。每次前后全部冻结输入 bytes/mode 全等。Root 去除继承的 `SCRIPTOS_*` 环境变量，不运行签名、cross、formal、raw 写入或 QEMU。实际 ELF 是固定 Git 的 consumer/provider fixture，由原 Package/provenance/ELF checker 消费；不把这些 host fixture 或 LoadPlan 重建算作 guest 中执行依赖代码。

实施方[收据与归档](../../c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.md)记录完整 shared 27 组结果、338 passed/0 ignored，以及完整 packaging 35 组结果、384 passed/13 ignored，均 RC=0。先行 157+2 和失败迭代不再加入最终通过总量；这些是实施方范围，Root 没有重跑全套或 placement doctest。

## 失败与证据边界

Root 初始 WIP 捕获及后来补充捕获分别保留，没有把不同时间的源码混作固定编译输入。执行前发现的 DAG name/slash 偏移 56 指向 padding，实际 name offset 为 48；修正后的 golden、实际 slash 和紧随 name 的 padding 测试通过。该旧 oracle 未执行，不能记为一次失败运行。

peer 另保留三次真实 RC101：encoder `Self::parse` 把输出借用约束为原 `'a` 导致 E0621；UTF-8 负例缩短 nameLength 后旧尾部非零，先返回 Reserved；容量 fixture 给原 policy 参数传 workspace 数字导致 E0308。对应原文件、完整 argv 和日志在 peer 归档；固定 Root 执行未出现这些失败。direct slash/zero-ID 组合断言证明先返回 SourceObjectId，不能单算为一次 slash Name 拒绝；有效 `../bad` 与 DAG 实际 name 的 slash 断言分别验证名称拒绝。

peer 归档 **1178840 bytes**，SHA-256 `6fdd4b0caa988c06a41a42811abdc5aa48114c943907948db53e5c50e2e361db`；499 成员、498 payload 的安全路径与 bytes/hash 核对。其 manifest 无 mode 字段，不能宣称完成声明 mode 比较。428 条外部输入仅保留 hash；4 个原子测试生成源已过期，5 条 child-cwd 不可恢复的 relative dependency 明确 not-retained，不作为 Root 的实际输入或完整 hermetic 闭包证明。

peer 的 11 个实施 Rust 文件 scoped formatter RC=0；`lib.rs` 整文件与固定父提交 formatter 同 RC=1，均为既有模块排序差异。本片仅新增模块注册，未改无关排序；该证据不等于全仓 formatting 通过。F1/BP1/umbrella strict 与 tracked diff 门按 peer 收据保存。

Root 命令、原 stdout/stderr、工具版本、固定输入、逐项盘点、runtime 接点、归档 QA 与清理收据见 [清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-pinned-action-reference-fixed-20261006-manifest.json) 和 [证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-pinned-action-reference-fixed-20261006.tar.gz)。先逐文件保全和归档回读，再清理本轮独占 Cargo/temp；不清理共享或 peer 缓存，受保护启动私钥访问为 0。

## 继续原项目

本片可以接受 BP1 2.1b 的限定交付，F1 2.1 / BP1 2.1a / BP2/BP3 / F2 仍开放。下一步仍按原 B1 的实际 seed、九 raw caller 批准来源、source 获取/lease/handoff/grants，以及 F1 的独立 source 批准与强保留闭合；普通 SYSTEM 与 User 分别核本地 machine grant/admission，整图在首个 launch 前完成联合准入。随后经同一普通 MM/PM/assembler 路径验收实际 loader、可信登录、shell、精确 `/app` /direct `/deps`、两个 provider 版本的运行结果与退出资源对账。当前不新增平行项目、不提高旧 formal 债务基线，也不把 host 切片当作完整 OS 可用。
