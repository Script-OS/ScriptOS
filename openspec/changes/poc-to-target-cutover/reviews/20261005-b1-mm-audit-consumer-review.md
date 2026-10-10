# B1 MM/Audit 的局部表与真实消费接点

固定输入：`524882e14d98284dcd2a626b041ba106675c64b5`。本轮沿 [B1 2.2/2.3](../../c5-normal-workspace-runtime/tasks.md) 核对根工件生成、MM import/Ready、请求授权和 kernel adapter；这些接点仍使用原七/十一根合同，不能仅替换为四/九根 bundle 就完成 M1。此处细化原迁移任务，没有确认新的旧 C4 runtime 缺陷，也没有修改产品或新增平行项目。

## task/spec 与实际接点

| 接点 | 固定源码事实 | 原任务交接 |
| --- | --- | --- |
| MM 根工件与 Ready | `c3_system_boot.rs:354` 的 C4 producer 沿既有 MM 构建，使用 `c4_mm_ready_contract_digest`；该 digest 在 `system_boot.rs:2480` 纳入十一根 role/operation 表、接口与 import revision。 | B1 2.2 生成真实本地 MM 工件时，Ready 必须与该 VM 的实际 root/操作批准同源，不能只把旧 digest 换成任意非零值。 |
| 实际 MM 启动门 | `memory-manager.rs:64–72` 按 feature 选七/十一根表；`:220–236` 在任何 Ready 前要求 import `root_count == operations.len()`，并逐 index 核对 `RootRoleId`。 | 四/九根 import 与现有完整表不等长，会落入 ABI 拒绝。需要原 B1 2.3 的实际 consumer；本轮是源码分支结论，未执行新 M1 import/guest。 |
| MM 请求授权 | `mm_registry.rs:692` 要求 Active、exact direct Receive、非 delegated、origin 等于 current sender、完整操作表长度相等。`:1653` 按 BootRoot/BootServiceSet 的真实 generation、workspace、role、package instance 与已导入对象解析 requester。 | 可复用原 registry 和身份校验；新表仍须来自受批准本地输入。不能用请求 payload、M1 role byte 或 argv 自报权限，也不能绕过启动门后只改操作表长度。 |
| kernel MM adapter | `production_runtime.rs` 的 `formal_ordinary_root_memory_endpoint_handle` 按旧 root index 选择 client slot，`formal_ordinary_root_allows_memory_operation` 按同一 C3/C4 操作表准入。 | producer、MM、kernel 的 index→主体→endpoint slot→operation 必须一起对账。normal assembler 的本地 index 3 在旧表是 block，SYSTEM assembler 的 index 8 在旧 C4 是 Identity；不能截取旧表前四/九项。当前旧表并未授予 M1 权限，这是迁移前置而非已发生的越权。 |
| 普通服务 MM consumer | 当前 `resolve_requester` 只接受 BootRoot/BootServiceSet，拒绝其他 subject/issuer。 | M1 普通 SYSTEM/User launch 和装载仍属于 [F1/F5](../../c5-native-application-launch/implementation-plan.md)，不能因 seed 已有 MM client 就声称普通应用内存事务已接线；不在本轮扩展授权。 |
| Audit Foundation | `audit.rs:34–82` 以 NoEnvironment/无 provisioning 入口发布 CollectingReady，再将 AuditStream Drain 到固定易失 spool；`system_boot.rs:121–134` 固定三个初始 handles、2048 条容量。 | 该入口没有依赖 root count 的七/十一分支，但不因此证明 M1 实际启动。持续 sink 仍由 [A2 2.2/A3 2.3](../../c5-durable-audit-delivery/tasks.md) 交付：自域 raw、持久 Head、exact ack 与维护预留。已有 A1 机制不能代替这个服务 consumer。 |

[D139 组成](../../../../docs/architecture/lifecycle/m1-runtime-composition.md)规定 PM/MM/Audit 为本地 Foundation，seed 的失败不扩大为 Foundation 死亡；MM 在接管后不重新物化 seed。此次 local table 迁移与[失败 consumer 2.5](20261005-b1-seed-failure-consumer-review.md)同属 B1 的实际消费前置。`M1BootEntryRole` 的摘要 byte 与 generation-local `RootRoleId` 是不同域，不能把 Assembler 的 enum 值 9 当作必须使用的 root role。

## PM 机器输入的批准边界

在本固定输入中，M1 已固定唯一 StartupData 参数、四/九根 roster、permit/clock 槽和 PM Entry/Ready，并有真实 ELF 的局部转换证据；尚未固定生产 M1 PM 的 grant revision、launch timeout、每条 handle deadline/facet 机器值。`encode_approved_m1_boot_source` 比对调用方传入的 `approved_root`，不生成这些批准；其 fixture 的 revision 1/timeout 100 不能当生产数值。

原唯一 machine provisioning source 的早期本地投影应批准这些值：实际 producer 将它们写入 InitialHandlePlan/MachineBootRootProfile，后期完整 manifest 从同一来源核回。原 [D125](../../../../docs/decisions/D125-machine-generation-manifest.md) 已将 timeout、grant revision 和逐 record publication/deadline 纳入 profile/digest；不新建第二份 policy owner，也不让 root builder 调用方任意扩大权限。当前机器源的旧 C4 revision 3 指十一根表，其 launch timeout 常量实际是 `12000 * BOOT_MONOTONIC_TICKS_PER_SECOND`；旧注释的 120 秒不能作为本轮 M1 数值批准证据。M1 的具体机器选择与真实 producer 属于实现方的原 B1 切片。

## 输入与验收范围

证据含固定 Git blob/mode/SHA 的限定源码和 task/spec、Luna 只读清单及 Root 对实际分支的复读，见[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-audit-consumer-20261005.tar.gz)和[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-audit-consumer-20261005-manifest.json)。Atlas 的限定查询返回空结构结果并提示已有 full index 跳过提取；它与实际定义不一致，本轮不以其空结果推断消费者不存在。

本轮未运行 Cargo/RV64/实际 import、签名或 QEMU，也没有新增测试函数。上述四/九根拒绝是固定源码前置推论，普通 launch 的未交付由实际 caller 身份门和原任务共同限定；不声明 guest 失败或成功。B1 2.2/2.3、F1/F5、A2/A3 保持原开放状态，不把确定性只读核对冒充运行验收。
