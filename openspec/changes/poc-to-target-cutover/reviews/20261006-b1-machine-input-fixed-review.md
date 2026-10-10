# B1 完整机器输入固定提交复验

本轮按原 [B1 tasks](../../c5-normal-workspace-runtime/tasks.md) 与 [实施计划](../../c5-normal-workspace-runtime/implementation-plan.md)，复验 `1c9edf2ffbdd6305d13afa07cc2e22fd3b19f690`，父提交为上轮源码审计 `00fdb45802b3d1c36f0b8dace8527b9ac9bf009b`。**同一 manifest 的分型、完整摘要、source 投影及旧消费者拒绝门可以局部签收；完整 B1 2.2/2.3/2.5 保持开放。** 本轮不证明双 VM 启动、登录、shell 或普通应用、`/app`、`/deps` 已运行。

固定提交改动 27 个路径：18 个 crates Rust、2 个 machine Rust、2 个合同文档、3 个原 OpenSpec 投影及2个实现证据。Root 只发布审计文档与证据。实现方随后进行的 Assembler 迁移 WIP 不在本轮签收范围。

## 按原 task/spec 核对

| 原项 | 固定实现与复验 | 结论 |
|---|---|---|
| B1 2.1：Foundation/WorkspaceSeed 值层 | 此项在原任务中已局部完成；本轮沿用同一 topology v3，不把新 manifest 构造当成运行授权 | 保留原值层范围 |
| B1 2.2、[D125](../../../../docs/decisions/D125-machine-generation-manifest.md)：唯一 machine owner | 同一 `MachineGenerationManifest` 的 private `SingleKernel`/`M1` 分支绑定 topology 与 SYSTEM/normal placements；原 SYSTEM placement 字段复用，没有第二个 manifest、容量 owner 或注册表 | 局部签收；唯一真实 provisioning producer 仍缺 |
| B1 2.2：完整稳定摘要 | M1 为 `SOS.boot-machine-policy.v6\0`、`tag:u8=2`，按合同纳入共同字段、两侧各三个 windows、SYSTEM aperture、attempt ceiling、trust/provenance、唯一 topology v3 与 catalog；原单 kernel 分支保持 v5 字节算法和顺序。17 项 M1 source 测试包含完整 preimage、两侧 placement/topology 敏感性与分型负向语料；11 项原 manifest 测试通过 | 构造与摘要合同局部签收；generation sequence 不混入稳定 policy digest |
| B1 2.2、[source §1.1](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)：无环构建 | 真实 roots → reviewed local input → 两 exact kernel ELF → revision/actual pair → 完整 manifest → HB/source/raw。局部编译 API 不接受最终 kernel/topology/machine digest；本轮 5 项 local source 测试包括合成九/四根 generated Rust 编译、执行与回读 | host 合成投影闭环签收；实际两 ELF producer、批准与 handoff 未交付 |
| B1 2.2：槽容量和 source 策略归属 | 原 `M1BootSourcePolicy::from_manifest(manifest, sequence)` 先核非零序号、有效 manifest 与 M1 topology，投影两 workspace ID 和实际 slot bytes。M1 使用原 `MAX_M1_BOOT_SOURCE_BYTES = 2 * MAX_BOOT_BUNDLE_BYTES + 8191`、4096 offset 与 checked add；8192 最小值只是 header 几何，不能代替实际工件容量预检 | 局部签收；格式上限、当前 QEMU 32 MiB slot 和真实 source 可装入性须分别核算 |
| B1 2.2：actual pair 与双 bundle 对账 | `encode_approved_m1_boot_source` 从同一 manifest 取策略；继续以实际提供的两个 ELF 重建 artifact，核 local roots/object/index/revision/pair 与同一 generation sequence，之后才编码 | 合成正反语料通过；获批准九/四根 artifact/provenance、九 raw caller grants、生产签名源和 raw provisioning 仍开放 |
| B1 2.3：错误格式拒绝 | M1 两个旧 root/profile getter 返回 `None`，原 C3/C4 producer、boot admission、private handoff、formal entry 沿原错误路径拒绝；副作用顺序见下表。旧 raw writer 的实际 host 负向测试通过 | 拒绝门局部签收；其余源码顺序没有冒充运行测试 |
| B1 2.3：实际消费与资源 | 正式入口仍是旧 machine/source/control/private handoff；新分型没有生成 M1 kernel 运行批准 | source lease、每 VM 初始 grants、私有 handoff、local Ready/Frozen、实际页/栈/owner 表仍开放 |
| B1 2.4：v3 feature 边界 | 本提交没有重新实现该已修复项；本轮没有重跑先前两配置完整 shared target | 保留原证据范围 |
| B1 2.5：seed failure consumer | 本提交没有交付分类驱动的 kernel health/readiness、PM 已认证目标终态、合法 Wait/Close 或原 owner 的 D90 联合消费 | 保持开放；不能以 source codec/构造测试代签失败消费 |
| F1 2.1、BP1/F2：ordinary launch | 本提交没有交付 immutable Assembly/exact target、machine SYSTEM grant/User admission、MM Prepared、Namespace 或 launch consumer | 登录、shell、普通应用及实际 `/app`、`/deps` 验收继续按原任务推进 |

跨 VM 的 GPA windows 可以重合；SYSTEM aperture 只与 SYSTEM windows 进行几何冲突检查。局部 GPA 重合不允许共用 HPA/frame backing，实际 reservation、frame owner 与资源准入仍由原账本负责。

## 旧消费者的副作用边界

上轮 [源码审计](20261006-b1-machine-owner-precommit-review.md)的两个 WIP 顺序修正已落在固定提交；本轮回读固定字节。以下除 raw writer 一项 host 负向执行外，均为静态顺序事实。

| 入口 | 固定顺序与边界 |
|---|---|
| `raw_image::write_validated_bundle` | validate → M1 getter 拒绝 → geometry/bundle 检查 → `prepare_image` → key 读取 → `AtomicNewFile::create`。host 测试证明 M1 不创建旧 provisioning 输出；不代表新 raw writer 已实现 |
| `BootPrivateHandoffOwner::publish_and_install` | WrongHart → M1 getter 拒绝 → global slot/live backing → `kernel_handoff.finalize` → page/owner 发布 |
| `raw_boot::acquire_authenticated_source` | `BootMachinePolicy::from_manifest` 拒绝 → protected device activate → control/header I/O → durable InFlight |
| `formal_rust_entry` | snapshot/control page 读取与解析 → M1 root getter 拒绝 → source slice → writable arena → PTE commit；仍是旧 formal 入口 |
| `encode_approved_m1_boot_source` | manifest 投影 → 两 ELF artifact 重建 → 两 local bundle 对账 → source 编码 |

## 独立执行和实际工件证据

Root 从固定 Git 提取原 producer/formal 的 660 个输入，逐项核 Git blob、长度、SHA 与 mode；所有执行前后字节和 mode 相同，无 source overlay。host 工具版本、argv、环境、返回值和每项 test 名称保存在[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-machine-input-fixed-20261006.tar.gz)，索引为[证据清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-machine-input-fixed-20261006-manifest.json)。

| Root 执行 | 实际结果 | 范围 |
|---|---|---|
| shared `machine_generation::tests::` | 11 passed，RC=0 | 原 v5/resource/trust/provenance/catalog/placement 合同 |
| packaging `m1_boot_source::tests::` | 17 passed，RC=0 | 合成 M1 source/machine 正反语料 |
| exact old raw writer rejection | 1 passed，RC=0 | 副作用前错误格式拒绝 |
| `m1_local_kernel_source` | 5 passed，RC=0 | 合成 generated Rust 的编译、执行和回读 |
| 原 `build-c3-profile-source` | RC=0，140799 bytes，与 checked profile 逐字节相同 | 保存实际 C4 的11份 native ELF，原 canonical policy/build argv；不是实际 M1 producer |
| 原 `verify-formal-hs-stack.py` | RC=0，`_start` 123568/131072 bytes | 对保存实际 `boot-formal-c3` ELF 重新执行原 verifier；不是 Root 新 RV64 构建 |
| 原 `formal-call-depth.awk` | bootstrap 1 root=63632/65536；runtime 51 roots，max=424784/507904，均 RC=0 | 保存实际 SoS graph 的数值重放；不是 Root 从 ELF 重新生成 graph |

四项 host test 命令共执行34个测试，无失败或忽略；另有1个 host producer Cargo 命令。Root 保存并回读15份实际 ELF，11份初始 native ELF 与最终版本相同。生成器使用 formal 脚本公开的 `0x53` 测试 provenance fixture，该临时 fixture 已删除；没有读取受保护 boot 私钥，没有生产签名 raw 或 QEMU 执行。

profile 的旧 SHA 为 `507c287766eefdc8e89b444589de46f27230a2201d26ea9c5f5f641ea9fe85f9`，新 SHA 为 `890b2b09bd70faf0000bee34034c244d5d6548b89a5ab8ceea574c2c1a358b5d`，两侧均140799 bytes。完整文件仅16行变化：roles 6/9/10/11 的 plan/context/package 各3项，role 8 的 plan/context/package/image 4项；把这16行恢复即与父提交逐字节一致。Root 的原生成器重跑得到同一新文件。这里只签收实际工件派生值和完整字节差异，不推测 ELF drift 原因；实现证据声明的283字段总数没有被 Root 重新做全量字段普查。

## formal 总门和证据更正

实现方第一轮原 formal 因 profile byte equality 返回1；第二轮使用派生 profile 后，14组 Rust 结果累计3694次 passed、10次 ignored、0 failed。此数是执行次数，不是唯一测试数。实际 RV64/ELF/profile/原栈预算证据保留，11个 native proof 的最大值为115552/131072 bytes；完整 formal **仍返回1**，其最终架构债务门为 PID **808/800**、raw HPA/GPA **626/610**，fixed megapage **235/236**。前两项仍超限；本轮没有放宽 baseline、改 classifier 或重跑整个 formal。raw 从624到626的两处新增命中是跨 VM GPA 的源码说明，精确文本已保留，不能因此把门记为通过。

macOS 直接运行 hivebase host target 的 RC=101 和43项 RISC-V register 错误也保留；这是目标不适用的尝试，不计入通过结果。SoS/HS 的 Root 局部复验不把 peer 的整条执行变成 Root 新构建。

实现方[原归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-complete-machine-input.tar.xz)为9691248 bytes、SHA `02e5410a219e8251ac3b0e9719fab348ff4a710dabc9ef54ab10f1e4305cec54`；254文件成员中含清单及253 payload，逐成员长度/SHA全部通过。19份 baseline source 对父提交、25份 final patch 对固定提交、15份 ELF记录、两侧660输入与固定 Git均核对。初轮审计 oracle 的 scope/重复 blob 等误报与修正说明保留。

归档存在一个真实元数据错误：`build-inputs-final-before.json` 把 `machines/qemu-virt-m1-profile.rs` 标为 `equal_baseline=true`，但该项 SHA 是新值890b…358b5d，`baseline_sha256` 是旧值507c…85f9，应为 **false**。错误布尔值不能用于证明 profile 未变；两侧660输入相同、final-after匹配固定 Git以及上述完整字节证明独立成立。Root 保留原记录并单独推导正确结果；实现方以 `c1eeab98cc3a85d32e70d0b3f6db7f000bbe600b` 在原 B1 evidence 添加[correction](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-complete-machine-input-correction.json)，Root 对其 member SHA、原值、新值及两侧 SHA 回读，原归档历史不改写。此问题只修证据，不另立产品 change。

本轮结论限于固定提交的数据前置和旧消费者拒绝门。后续继续审计原 B1 actual producer/handoff、Assembler 的现有启动依赖迁移和 F1/F2 的真实消费者，按原任务逐项取得运行证据。
