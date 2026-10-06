# B1 RawStore provider-domain 固定提交复审

本片通过。产品提交 `bb6cdaa61ad96b30ad805f8f6135f7aa95efa94b` 已解除原 stream constructor 对 BootRoot role/domain/mask 表的依赖，实际 C3/C4 owner 消费独立的业务域投影，原 boot 授权门保留。Root 未确认本片另有需要修改的产品问题。原 B1 2.2/2.3/2.5 仍开放；当前结论不能用于宣称真实 M1 RawStore、完整 OS 启动、登录、shell 或 `/app`、`/deps` 已交付。

这是原 B1 审计所列 stream/boot policy 耦合的修复复审，没有另建平行 change，也没有把全机 provisioning、ordinary grants 或 transport 混入本片。产品基线为 `110e996afde31eeb5aef4fdb4823fdbba296f8ec`；本报告只接受固定 Git 输入，不消费下一片 M1 WIP。Root 仅写审计与证据。

## 按原 task/spec 逐项核对

| 原合同 | 固定实现与独立核对 | 结论 |
|---|---|---|
| B1 2.2，同一 checked 九 caller policy | `M1RawStorePolicyProfile::domains()` 从原 private bindings 投影实际 domain 数值并排序。非单调 fixture 保留全部 caller/mask；九槽用例直接调用同一 policy 的投影，未独立手写另一 roster | 业务值投影与 host 接点通过；真实 M1 consumer 仍开放 |
| B1 无环编译输入 | 域投影只取 checked policy，没有 final kernel/topology 批准字段、镜像选择或新增授权 owner | pre-ELF 值层通过 |
| raw store canonical/exact staging roster | constructor 只接 `RawStoreDomainId`，严格升序互异、nonzero store、长度恰等于 SLOTS、上限16；缺项、额外项、重复、逆序、zero store、17项均拒绝，zero domain 由类型构造拒绝 | 通过；16不允许预留未发布槽 |
| 原联合 owner | 继续使用可清除的 `Option` domain metadata、原 arena 与 stream owner；未在跨调用状态新增 caller GVA、RawHandle 或 Buffer attachment | 本片通过 |
| 每业务域独占64页 | checked policy→九域→原9×64页 host arena，分别写入两 chunk；未绑定域与同域冲突拒绝；abort清除自身64页且其他八域 payload 保留；table退役后拒绝新 chunk | host 隔离通过；576页/2.25MiB 是测试 arena，不是批准的 M1 runtime 预算 |
| 原 ticket/replay/receipt/stale/commit/abort/scrub | 原十个 stream 状态方法逐字节不变；原五项关键状态测试仍实际执行。table scrub 关闭绑定，payload 清理由原 arena/联合 owner承担 | 通过；未扩大清理或持久化语义 |
| 原 boot Receive 授权 | shared authorizer 与 owner `authorize_request` 字节不变，继续消费 boot bindings，并检查 origin/current_sender、BootRoot subject、BootServiceSet issuer、generation、SYSTEM workspace、实际 role 与 operation mask | 原 boot 门通过；九域 roster 本身不授予 ObjectPut，也不批准 ordinary/normal caller |
| C3 原 exact profile | provider域、slot、page均0；原授权、Ready与工件拒绝边界保留 | 实际 C3 构建/工件通过 |
| C4 原 exact profile | 四 provider domains 只从原四 boot bindings 的 domain 字段派生，再按实际数值排序；4slots、256pages、原 grant/mask 同值。两个 Ready wrapper 与共同 preimage helper 的固定 Git 字节不变 | 实际 C4 构建/工件通过；没有新增 Ready revision |
| 实际 Native consumer | 原 `RawStoreServiceOwner::new` 改消费 `RUNTIME_PROVIDER_DOMAINS`；`authorize_request` 仍消费 `RUNTIME_DOMAIN_BINDINGS`，serve/Ready副作用与生命周期保留 | 原 C3/C4 consumer 通过；未接真实 M1 route |
| 原完整 root artifact/ELF 合同 | 原 ignored 用例消费 Root 重建的两个 ELF，经原 builder/profile/parser 验 exact staging 0/256、8 mappings、存储 Secret classes、5 handles/2 bulk windows、原 Ready/grant policy，并拒绝 C3/C4 profile与ELF交叉配对 | 两 profile 的公开 fixture 工件通过；不等于真实 machine approval |
| 原 B1 验收 | 固定 tasks 中2.2/2.3/2.5仍unchecked；真实九域ELF/Ready/资源、唯一全机provisioning、ordinary/normal grants/transport、seed失败与guest仍未闭合 | 保持开放 |

关键源码：[checked policy 与投影](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/boot_policy.rs:82)、[canonical provider domains](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/raw_store_service.rs:186)、[九域 host 接点](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/raw_store_service.rs:2791)、[实际 owner](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/raw-store.rs:220)、[独立 boot 门](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/raw-store.rs:275)、[原 ELF 工件用例](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/c3_system_boot.rs:2294)。[原 task 状态](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/c5-normal-workspace-runtime/tasks.md:14)与[raw store 合同](/Users/lordcasser/workspace/projects/ScriptOS/docs/architecture/storage/persistent-raw-store.md:641)共同约束范围；行号对应本固定产品提交。

## 独立执行结果

Root 从 Git 导出477个原源码/构建/合同输入，10748344 bytes，逐项固定 mode/blob/bytes/SHA，运行前后均核对。它们是声明保全的选定输入，不声称每个文件均被 compiler 读取。10个相关 crate 保留原清单和源码；workspace成员清单/默认及显式target路径保留，不使用 stub。实现方归档的187个仓库 compiler/Cargo/target/linker 输入，均与固定 Git 和归档逐字节相等。另有884个external hash-only输入和两份实际nested profile生成源码；Root核对并保全这两份源码，但未执行peer的nested crates。

| Root 命令 | 实际结果 |
|---|---|
| default shared：M1 domain 投影 exact test | 1 passed / 0 failed / 0 ignored |
| shared `raw-store-format`：原 raw_store_service tests | 19 / 0 / 0，包括新增2项及原5项状态用例、boot身份拒绝门 |
| shared `boot-handoff`：C4域/profile exact test | 1 / 0 / 0 |
| 同feature：原 Ready role/domain/operation exact test | 1 / 0 / 0 |
| 原 packaging `formal_raw_store_elf_is_classified_and_revalidated`，显式 `--ignored` | 1 / 0 / 0；一个用例核对两 profile |
| pinned nightly C3/C4 RV64 fresh builds | 两命令均RC=0，不计为测试用例 |

共7个命令、5个测试命令，23个不同测试全部通过。host工具链为stable1.98.1，cross为nightly-2026-07-20；locked/offline、incremental=0、jobs=2、自有target，匹配RUSTC/RUSTDOC。cross消费原target JSON、raw-store linker及formal Native recipe，含immediate-abort、stack sizes、无jump tables、PIE、rodynamic和无build-id。完整argv、环境、工具版本、96份raw depfiles与原stdout/stderr保留；其他compiler/test binaries只留hash。外部工具链/registry内容未完整快照，本记录不是完整hermetic证明。Root未运行formal gate或QEMU。

| 新构建工件 | ELF bytes | plan bytes | image bytes | mapped bytes | staging pages |
|---|---:|---:|---:|---:|---:|
| C3 | 519120 | 640 | 753664 | 1458176 | 0 |
| C4 | 604344 | 640 | 823296 | 2576384 | 256 |

两个ELF以及两套plan/image/context/handles/provenance，共12项均与实现方固定结果bytes/SHA全等，Root保留完整内容。mapped总量包含测试stack等完整映射，C4与C3差273页，不能解释为仅staging差256页，也不能转用为M1九域预算。

原用例的SigningKey为公开测试seed `0x7d`；workspace9/generation7、identity revision2/charge revision3、stack512KiB、root image object23，provenance使用原合成source/build/identity值及字面测试build记录。这验证工件内部自洽，不证明真实批准源、编译证明或实际机器授权。九域host policy的mask=1与`for_test` Fresh admission同样不代表实际ObjectPut capability grant。Root受保护私钥访问0、产品改动0。

## 历史证据与保全

实现方初版runtime测试为350 passed/1 failed：未知域negative fixture使用op99/gen20，违反原Fresh admission前提，未到domain拒绝门。仅修为合法unknown op20/同域conflict op15后完整重跑351通过，原production predicate未放宽；初版源码与日志仍在peer归档。最终peer shared两配置分别238/351通过，packaging lib157通过/11ignored，原actual工件用例另1通过，不能将重叠配置相加为唯一测试数。

Root预检的数组类型注解建议没有实际编译旧WIP，不记录为E0284失败。Luna第一次固定snapshot比对误用`blob`字段代替`git_blob`，8条oracle假失败原稿保留；最终8/8 snapshot匹配和13/13指定方法匹配，failure_count=0。这些历史核查记录不混入Root的23项实际Rust测试计数。

Root归档为3936301 bytes，SHA-256 `164d4748c3e8768ad8df2b787efe22238b66d86ead198353da954a443ce32276`，696个普通文件成员，695个indexed payloads合计17429668 bytes；全部逐项size/hash读回全等。内层payload index不列自身，外层报告/manifest不进入归档，避免自引用。实现方归档为1526256 bytes，SHA-256 `2a95347aa88e9ff0593f8da092b6b915603f50d8c86d339221335ac4e801f5a6`，383 members/382 payloads合计12733295 bytes，Root已全部读回。

保全并完成durable archive读回后，只清理Root自有 `/tmp/scriptos-root-b1-provider-domain-review-20261006-bb6cdaa61ad9`：1360 files/unique inodes，384937757 logical bytes、388550656 allocated bytes，其中Cargo372609125 bytes。清理后路径不存在；外部target、其他agent文件与受保护私钥未触碰。清理前后收据与固定输入在归档。

[Root固定证据归档](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-provider-domain-fixed-20261006.tar.gz)、[外层manifest](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-provider-domain-fixed-20261006-manifest.json)、[原B1实现证据](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-raw-provider-domains.md)。下一片应继续在原B1内闭合实际M1 pre-ELF/Ready/artifact和同一provisioning后置对账；全OS审计目标保持进行中。
