# B1 private handoff v2 与 SourcePresented authenticity 独立复验

本片固定产品 commit 为 `cb80a06c061544345b0579c458783cff247b2f71`，其 parent 是 `e6da80039cc41d3c12ccd38a3b811eb7967e321f`。联合审阅 `f90bae33b89150a7eabc34cfa77c3c92dc474f2d` 的 private handoff v2 和 cb80 的真实性回执修复。Root 只生成审计与隔离测试材料，产品代码由实施线程提交。

结论：原 `2.3-authenticity` finding 已修复并通过独立复验；v2 的局部身份编码、原 session/client/ledger 消费及 rollback 身份保留在本片范围内通过。B1 2.2、2.3、2.5 仍开放，当前证据不能交付完整双 VM 启动、登录、shell 或 `/app`、`/deps`。

## 按 task 与 spec 核对

以下源码引用均指 cb80 的固定 Git bytes。`tasks.md:74` 的 `[x] 2.3-authenticity` 只关闭这一回执工厂缺陷；task 2.2/2.3/2.5 的整体状态保持原语义。D123:334–367 是 wire 与身份传输合同；source v2 §1.1/§4 是实际批准、借用和终态合同。

| 原任务 / 合同 | 固定实现与消费位置 | 本片判断与剩余条件 |
|---|---|---|
| 2.3：九元组局部身份 | `shared/boot_bundle.rs:152`，`new:168`、120-byte 编码 `:212`；从 source view 派生后嵌入原 backing | 形状与传输数据成立。身份值可复制，运行许可继续由原 protected owner、backing 与 trap provenance 提供。 |
| 2.3：v2 canonical page | `shared/boot_private_handoff.rs:15,614,770`；SOSBHP02、version 2、body 480、扩展 `[488,608)`，尾部零 | 与 D123 一致。Some 完整核共同 attempt/slot/epoch、local bytes/digest、window id 与 exact rounded bytes；None 为全零扩展。v1 hard cut。 |
| 2.3：binding 身份与摘要 | `shared/boot_private_handoff.rs:184`、原 `BootInventoryBindingFacts::binding_digest`；`hivebase/platform.rs` 的 request/receipt | 原 binding 保留 Some，拒绝重绑定与降级，摘要包含完整 120-byte tuple。没有新增 inventory authority。 |
| 2.3：sealed parent 投影 | `hivebase/boot_store/m1.rs:798` 的 `local_presentations` | 来自原 committed seal 的两份只读 provenance 数据；当前没有生产 publisher 调用，不能解释为两份 Borrowed loan。 |
| 2.3：HB presentation 与 Bind | `hivebase/boot_private_handoff.rs:551,602,681` | 原 aperture 的身份与 source receipt 全等；原 session 保留 identity/correlation。host mapper/session 与 seal 投影各自成立，其 fixture 不能合并为 native producer 通路。 |
| 2.3-authenticity：原实际工厂 | `sos-kernel/boot_runtime.rs:729,3556,3623` | 已关闭：同一 SourcePresented 的真实性与 source receipt 均保留完整身份，trust epoch 和 generation sequence 保持原字段。 |
| 2.3：实际 source join | `sos-kernel/boot_generation.rs:2323,2367` | 生产 caller 先完成 `verify_boot_root_plans_into`，随后从 verified semantic 取 receipt 进入原比较器；另一个 `:2354` caller 是 `cfg(test)` helper。收窄数据参数没有改变比较 body 或跳过语义校验。 |
| 2.3：Bound/Frozen/Failed client | `sos-kernel/boot_private_handoff.rs:314,439,537,612` | request/response 的全字段与 correlation 对账保留身份；Some success receipt 保留 exact resident root-set，rollback 继续零 root-set。实际 M1 联合 terminal 尚待 owner 接线。 |
| 2.3：ledger 接受终态 | `sos-kernel/boot_generation_ledger.rs:2911,6047,6116`，`hivebase/platform.rs:1127,1239` | 原 retained source/bound/cleanup identity 全等；成功 root-set 与 resident receipt 对账，错配零状态效果，exact retry 查询原结果。fixture 测试不能取得尚未实现的双 VM 运行终态。 |
| 2.3：cleanup→rollback | `sos-kernel/boot_materializer.rs:1238,1412,8558,8943,9271,10030,10297,11200` | 原 materializer 保存原 source identity；各 cleanup 出口传入同一 receipt，v3 rollback seed 绑定完整 tuple，事务重核身份。没有第二清理 journal。 |
| 2.2/2.3：native 局部批准 | `sos-kernel/formal_bootstrap.rs:882`、`bin/formal-c3.rs:200` | 两处 native Some gate 保留。pre-ELF 本地输入、实际两 kernel pair、logical workspace→physical workspace/VMID、execution receipt 与 prepared map 尚须共同闭合。 |
| 2.3：唯一借用、双终态与父释放 | source v2 §4；上一份 [原终态消费者审计](20261006-b1-local-terminal-consumer-review.md) | Unused→Borrowed→带结果 Closed、未借用 normal 的 unused-abort、SYSTEM Frozen 后可交 PM、两项合法终态后父释放仍是原 B1 待实施项。整代 device floor/cutover 一次和每侧 local outcome 必须在原 composite 中共同处理。 |
| 2.3：真实资源 freeze | 原 resident/fault/budget consumer，详见下文 | boot、transport、动态 heap 和峰值 backing 的共同预算仍开放；不能把初始 plan 表视为完整 runtime 预检。 |
| 2.5：seed failure | 原 tasks 2.5 与 source v2 §4 | Foundation/seed 分类、依赖范围 Ready、PM 正常错误与目标失败分型、合法 Wait/Close/D90 尚须原 consumer 联合交付。本片没有改该状态。 |
| 后继完整运行验收 | B2/B4、F1/F2/F3–F5、Terminal、G1–G3、C6/C7 | 登录、shell、ordinary application 与 `/app`、`/deps` 保持待验收；本片没有 QEMU 或完整 formal gate 结果。 |

## 缺陷的因果与最小修复

f90 的 `begin_production_generation_into` 从同一 canonical、digest-verified SourcePresented 取得两种 receipt。`source_lease_from_presented` 对 Some 使用 `from_m1_local`；`authenticity_from_presented` 却无条件使用单 bundle 构造器，将身份变成 None。原 `validate_source_lease` 首先比较整个 Option，因此合法 M1 source 在 ledger 前返回 `SourceLeaseLocalIdentityMismatch`；当前 `verification_status` 将它投影为 `StalePermit`。

cb80 只给真实性工厂添加已有 `from_m1_local` 分支。原比较器只依赖 immutable receipt，将参数从 semantic wrapper 收窄为该 receipt，以便实际两种 helper 的结果进入同一个比较器。生产 caller 的认证字节、root 语义、blueprint、resident budget 和 ledger 前置顺序保持；没有新的授权 owner 或成功回退。

三项新增用例实际经过 page codec、canonical predicate、两个工厂及原 join。SYSTEM 与 normal 均验证身份保留；workspace、outer digest、VM kind 与合法 offset、normal offset 四组 pair 双向拒绝。VM kind 与 offset 需要联合变化才能构造合法对照，报告按这一事实描述。None/None 路径与 Some/None 两向拒绝另有回归。它们证明回执链的实际消费，不证明 protected physical provenance 或 native 启动。

Root 另在自有 cb80 frozen fixture 中，仅将 `authenticity_from_presented` 恢复为 exact f90 body，保留 cb80 的测试和比较器。三项用例得到 **1 pass / 2 fail、exit 101**，失败分别命中身份丢失与错误接受降级。该组合源码、替换 span、各自 hash、原日志和命令全部保留；它是明确的混合输入负对照，不是整份 f90 runtime 重放。随后恢复 exact cb80 bytes 并完成 RV64 控制。产品工作区没有这项负对照修改。

## 独立控制与证据边界

| Root 固定输入控制 | 结果 |
|---|---:|
| 原 HiveBase standalone host，C4 enabled | 144 pass |
| 同一 host，default | 130 pass |
| shared `machine-generation,c4-memory-import` 完整 lib | 319 pass |
| shared `--no-default-features` 完整 lib | 245 pass |
| SoS `formal-c3,c4-memory-import` 完整 lib | 1,154 pass |
| SoS default 原 production source tests | 5 pass |
| HiveBase RV64 formal+C4 release lib build / default release lib check | 2 项 exit 0 |
| SoS RV64 formal+C4 release lib build、formal bin release check、default release lib check | 3 项 exit 0 |
| 隔离副本恢复旧真实性工厂 | 3 项：1 pass、2 expected fail，exit 101 |

12 条 Root Cargo 命令中，11 条正向控制全部 exit 0；六套测试配置共 **1,997 libtest executions / 1,619 distinct crate-qualified names**。负对照三项单独计数。标准 libtest 的 `- should panic` 后缀纳入名字解析，结果 footer 不作为测试。测试数来自原 stdout 和 summary 全等核对。

工具为显式 stable 1.98.1 cargo/rustc/rustdoc，locked/offline、jobs 2、incremental 0、Rust stack 64 MiB，Root 独立 frozen source、target 和 TMPDIR。继承的 `SCRIPTOS_*`、wrapper、flags 与 Cargo profile override 从环境移除，只保存移除的名称。

原 host harness 的 Cargo/source 只替换绝对 repo prefix 到 Root 固定快照，Cargo.lock 原样保留。原 HiveBase reservation/FrameLedger、source/seal、mapper、session 与 platform 模块实际执行；设备完成/quiesce、hart/console、三个 native boot_kernel record shape、synthetic HPA 及 no-op fence 仍是 host adapter。RV64 控制证明交叉构建或检查，不证明 native 执行、硬件 TLB/DMA 或设备持久性。

SoS 的 `formal_signed_raw_image_passes_kernel_root_semantics` 在没有 `SCRIPTOS_FORMAL_C3_RAW_IMAGE` 时直接返回，本片明确未提供该变量。该函数的 libtest pass 不作为签名 raw image 验收。没有实际 raw/QEMU/guest 启动结果。

## Resident 容量的独立后续项

原 `ProductionResidentPageAuthority` 使用同一 slot 数组承载 boot semantic、transport 和 Active 后的匿名页；default 4 MiB/1,024 slots，C4 8 MiB/2,048 slots。动态 anonymous reservation 搜索 Vacant，释放后一般可复用，generation 溢出才 Retired。原 `validate_production_resident_budget` 在 ledger 前核 semantic+transport；它没有替未来任意动态申请预留全部容量。

已发布 SYSTEM9 plan 表为 1,908 virtual / 1,606 preserve / 1,890 resident pages，表外还有 Package 2 MiB 持续 heap 与 Assembler 192 KiB 临时 heap。这是 plan 映射统计；当前材料没有测得 live unique backing、实际 touched 页、alias 合并或运行时 peak，不能由该表认定启动失败。原 B1 resource freeze 应核 **boot live backing + 同时存活 transport + 已准入动态需求 ≤ 原 kernel resident authority 的 capacity**，同时对账实际 arena、extent、页表和两个 workspace。allocator 的 64 KiB 页与 MM/kernel 的 4 KiB 页须明确换算。

这项容量合同继续作为原 B1 资源门单独处理，未混入真实性修复。后续应从实际 9/4 artifacts、真实物化、Package/Assembler 同时存活期和原匿名 owner 取得证据，再决定同一 owner 内的预算与 backing 调整。

## 固定来源

当前固定选择 382 unique repo paths / 20,349,782 bytes，完整保留相关 HiveBase/shared/SoS/VirtIO 源码、实际 transitive compiler 输入、workspace Cargo/目标入口与权威 task/spec。没有 tracked `.cargo` 或 rust-toolchain 文件，缺席事实不以 live 文件补齐。cb80 evidence archive 的 209 repo inputs / 15,247,122 bytes 全部与 cb80 Git mode/blob/bytes/hash 对账；382 ordinary archive members、381 payload / 23,360,383 bytes 逐项核对。其早期未选中新测试的控制、有效 red、最终 fixture 修正和 green 原材料均保留，各阶段分开。

f90 的原 381-path manifest 保持 121,297 bytes、SHA-256 `e4f44b79335c7c63c7df7428f9afa58e76106a043a2df6e97438a8afb83edcad`。继承路径中 f90→cb80 恰为两份 Rust 源码与三份进度文档；新 authenticity.md 单独加入。Atlas 返回的 `authenticity_from_presented` 行号为旧 `2415`，固定 Git 为 `3556`；本审计引用固定 Git 与 compiler depfiles，不把旧索引行号作为当前源码事实。

Root 实际最终 compiler closure 保留 **151 raw depfiles / 222 cb80 repo source joins / 457 external hash-only / 0 generated / 0 unresolved**。逐控制 raw `.d` 是该控制结束时 target 内的集合，包含缓存配置，不等于该命令重新读取全部文件。负对照另列具体 source override。每个 test executable 在对应命令后立即记录 hash，之后同路径重新构建不覆盖先前 hash 的含义。registry/toolchain 只记录执行后 hash，不宣称 immutable/hermetic；native rlib 留 hash，编译 cache 不入归档。

metadata QA 的首次四项不一致来自 checker 的路径、should-panic 名字/顺序、footer 和 binary-count 假设，原结果与修正说明已保留。修正 checker 后最终 source/evidence readback 与 replay QA 均通过；没有为此重跑 Cargo 或改产品代码。

本片没有新增已确认产品缺陷。下一最小实施片是实际 formal entry 消费本地 pre-ELF 输入、生成两个实际 SoS ELF 并沿原 kernel artifact owner 回读；M1 native admission 继续等待原 protected route、unique loan、execution 和 prepared mapping 的联合闭合。完整 9/4 producer 与本机 resource freeze 的实际证据仍须随后完成。

## 审计归档与清理

归档：[b1-private-handoff-v2-authenticity-fixed-20261006.tar.gz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-private-handoff-v2-authenticity-fixed-20261006.tar.gz)，10823794 bytes，SHA-256 `f4934d9ea0314872909f1994e57a20889434f132227a7cd1d6aad782f68c4495`。2129 ordinary members / 2128 payload / 56248465 payload bytes；manifest、member 集合及逐项 bytes/hash 回读相等。

归档保留固定来源、peer raw evidence、Root 原日志/命令/env、should-panic 名字索引、每控制 depfiles 与即时 executable hash、混合输入负对照及恢复证明、source citations、两份 Luna QA、scripts 与清理收据。Root 自有 temp 的 1799 unique file inodes、944644096 allocated bytes（约 900.9 MiB）已清理，未删除其他 agent 的 target。publication 收据单独保存；当前固定报告不依赖后续 live WIP。
