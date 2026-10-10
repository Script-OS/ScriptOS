# B1 machine owner、source 与旧消费者审计

本轮继续按原 [B1 task](../../c5-normal-workspace-runtime/tasks.md) 与 [实施计划](../../c5-normal-workspace-runtime/implementation-plan.md) 核对完整 machine manifest 的归属。固定基线为 `2863fad1d57cfa395db0a3456d3161ce34be7597`；另保存 2026-10-06 的 21 个未提交文件快照供架构和源码顺序复核。**本报告不签收未提交实现，不关闭 B1 2.2/2.3/2.5，也不代表双 VM 启动、登录、shell 或 `/app`、`/deps` 已运行。**

本轮发现的两个拒绝顺序接点已由实现方在 WIP 中修正：旧 raw writer 在创建 `.normal`、读取签名 key 和创建输出之前拒绝 M1；旧 private handoff 在 kernel `finalize` 之前拒绝 M1。它们属于原 B1 2.2/2.3 的格式迁移边界，保持原任务归属，没有新建重复 change 或修改产品实现。

## Task/spec 逐项对照

| 原合同 | 固定基线与 WIP 核对 | 当前结论 |
|---|---|---|
| B1 2.2、[D125](../../../../docs/decisions/D125-machine-generation-manifest.md)：同一 provisioning owner | 基线 `MachineGenerationManifest` 只有单 kernel/root set；WIP 在同一类型内用 private `SingleKernel`/`M1` 分支绑定 topology 与两组 placement，没有第二份 manifest 或注册表 | 架构方向符合原任务；真实 machine producer 未交付，2.2 开放 |
| [source §1.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)：无环构建 | 完整 topology 包含两份最终 ELF revision 与 plan/image 批准，必须后于两 ELF；局部编译输入保持不含最终 kernel/topology/machine digest。WIP 的新构造器未接到正式 SoS 编译入口 | 既有局部 source helper 保持其范围；同一来源的真实 artifacts、两个 ELF、后置 manifest 对账仍待交付 |
| B1 2.2：完整稳定摘要 | WIP 新分支使用 `SOS.boot-machine-policy.v6\0` 与 `tag:u8=2`，纳入共同字段、SYSTEM/normal 三组 windows、SYS aperture、信任与 provenance、topology v3、catalog；旧分支保持 v5 字节顺序，generation sequence 未纳入稳定摘要 | 源码与新增规格字段顺序一致；golden、实际 ELF 和原资源预算待固定提交复验 |
| B1 2.2：槽容量归属 | WIP M1 分支用原 `MAX_M1_BOOT_SOURCE_BYTES` 与 slot offset 检查容量；旧分支仍用单 bundle 上界。同一 `M1BootSourcePolicy::from_manifest` 投影 topology、两 workspace ID 和实际 slot 总容量 | 不增 DTO 或独立容量 owner；格式上限不能代替当前机器槽容量，实际双 bundle/source 仍需验收 |
| B1 2.2：实际 artifact 批准 | WIP `encode_approved_m1_boot_source` 从同一 Manifest 取得策略，继续按原真实 ELF 重建两份 artifact，并核 local bundle 的 root、object、index、revision/pair 与同一序号，然后编码 source | 保留实际核对门；host 合成 fixture 和字节 helper 不能代替获批准九/四根 artifact/provenance、生产签名源与实际 raw |
| B1 2.3：旧统一根解释拒绝 | M1 的两个旧 getter 返回 `None`，调用方通过原错误路径拒绝。raw writer/private handoff/boot admission/formal entry 的五处源码顺序见下表 | WIP 明确拒绝错误格式；不能默取 SYSTEM 或尝试 v1 健康语义。待固定构建与负向执行复验 |
| B1 2.3、B2/B4：实际启动消费者 | 当前正式入口仍使用旧 machine 配置、旧 source/control 状态机和单 VM 私有 handoff；WIP 仅完成新值层及旧入口拒绝，没有把新 topology 当作运行授权 | 双 VM actual source lease、初始 grants、受保护回执、local Frozen/Ready、normal 延后启动及资源闭包仍开放 |
| B1 2.5：seed 失败与原 owner | 本轮没有修改 kernel readiness/health、PM 已认证目标终态及合法 Wait/Close/D90 联合消费 | 保持原任务开放，不以 codec 或 source helper 测试代签失败消费 |
| F1 2.1、BP1 与普通应用 | 本轮没有交付 immutable Assembly/exact target、machine SYSTEM grant/User admission、普通 MM Prepared 或 Namespace/launch consumer | 登录、shell、普通应用和实际 `/app`、`/deps` 机制继续按原任务验收 |

两 VM 的 GPA windows 可以重合；SYSTEM device aperture 只与 SYSTEM 的 kernel windows 冲突。不同 VM 的局部 GPA 重合不能推导物理 backing 可共用，原 HPA reservation、frame owner 与资源准入仍须执行。WIP 两条 GPA 几何说明会匹配现有 raw 地址关键词；本轮保存确切文本，没有运行整个债务语料、修改 classifier/baseline 或删说明来通过门。实现方后续固定 formal 结果必须保留其真实返回值。

## 生产入口与副作用顺序

以下五项是对捕获字节的静态顺序检查，**不是运行测试、完整调用图或实际双 VM consumer 验收**。

| 接点 | 捕获 WIP 的顺序 | 含义 |
|---|---|---|
| `raw_image::write_validated_bundle` | M1 getter 拒绝 → geometry/bundle 检查 → `prepare_image` → key 文件读取 → `AtomicNewFile::create` | 错误格式在 `.normal`、key 和输出接点之前拒绝 |
| `BootPrivateHandoffOwner::publish_and_install` | WrongHart → root getter 拒绝 → global slot/live backing → `kernel_handoff.finalize` → page/owner 发布 | 未在原较晚 getter 位置才拒绝，避免新增错误格式进入 finalize |
| `raw_boot::acquire_authenticated_source` | `BootMachinePolicy::from_manifest` → protected device activate → control/header I/O → durable InFlight | `boot_store` 的旧 profile 拒绝沿真实调用顺序先于设备/持久副作用；旧 v1 状态机本身未迁移 |
| `formal_rust_entry` | snapshot/control page 读取与解析 → root getter 拒绝 → source slice → writable arena → PTE commit | 新格式不会沿旧 formal root consumer 进入 source/PTE 物化；这不是新 M1 kernel 入口 |
| `encode_approved_m1_boot_source` | manifest 投影 → 两实际 ELF artifact 重建 → 两 local bundle 对账 → source 编码 | 策略归属集中，没有用 DTO 的构造成功取代实际 artifact 门 |

## 输入与证据边界

[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-machine-owner-precommit-20261006-manifest.json)与[逐成员读回归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-machine-owner-precommit-20261006.tar.gz)保存 32 份固定 Git 文件、21 份 WIP、patch、原调用库存、修正 overlay 和源码顺序记录。固定基线中，在 crates/machines 的 420 个 tracked Rust 路径里，22 个文件进入词法库存；最终关联候选为 19 个生产、44 个测试。19 比早期的 15 多四个多行 `boot_service_set_policy` getter：boot_store 91、c3_generation 247、c4_profile 205/212。它们不是新增运行调用或完整 compiler 图的计数。

22 个源文件长度/SHA、193 个 excerpt raw、394 个库存 raw 和 63 个候选 test scope 已对固定 Git 回读。原 `nearby_source` 的 8 个上下文有 40 个行号标签偏移，重复到库存为另 105 个标签；原始记录保留，更正 overlay 的 145 行由 Root 再逐项核对。先前宽松检查产生的无效零失败 QA 也以 `superseded_invalid` 保留。源码事实没有因此改变，报告使用固定 Git 和重新生成的正确上下文。Atlas 的旧 structural 行号仅用于定位，没有被当作当前字节或完整调用事实。

Root 本轮没有运行 Cargo、classifier、artifact producer、签名、QEMU 或 guest，没有读取受保护测试私钥，也没有产品修改。实现方正在执行原 formal/RV64/ELF/栈预算检查；其尚未固定的执行不记为本轮 Root 测试。待固定提交及完整证据后，再按本表复验和决定局部验收范围。
