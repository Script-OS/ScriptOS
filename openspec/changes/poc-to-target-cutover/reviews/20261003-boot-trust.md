# BOOT-1 / Boot slot 与 source trust 逐项审计（2026-10-03）

基线 `2706a0d70cdd232656a2a61047bf7146b5dcbdc8`。按 BOOT-1、D123/D125/D131、boot-slot/bundle 合同核对外层认证、control selection、source lease、HS kernel pair 与 SoS 实际消费/本地 generation begin。本轮未确认新的认证绕过或实现修正；确认 slot owner 的专项负例覆盖需要补齐，另立[语料补全](../../boot-slot-negative-corpus-completion/proposal.md)，状态 PROPOSED。

authority 原文切片、Git 基线来源与 host 日志保存在[证据目录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-trust-20261003/README.md)。[源码库存](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-trust-20261003/inventory.md)及[限定语料对账](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-trust-20261003/corpus/current.txt)是声明/静态检查；执行证明以 13 份实际 stdout 为准。Atlas 旧 full index 的空结果不证明符号不存在，行号按当前物理源码核验。这里没有宣称完成整份 BOOT-1、Kernel ELF relocation、resident capacity/DMA/全部回收或普通用户启动的重新审计。

## Task / spec 对账

| ID | Task / spec 条款 | 实现、证据与结论 |
|---|---|---|
| B01 | BOOT-1 ACTIVE 与当前 task 边界 | plan 的 dated C3 未实现记录保留历史含义；tasks 2.2、4.3、5.6–5.8 与 post-repair 验收分别投影签名启动、信任注入及 C4 出口。ACTIVE 不等于子阶段未启动，也不等于完整目标 VERIFIED。C5 仍只有设计门。 |
| B02 | D125 唯一 provisioning 来源 | manifest 同时供 host assembly/raw writer、HS policy 与 formal SoS；BootMachinePolicy 生产构造先 manifest.validate。磁盘/环境/枚举顺序不提供 trust roster/ranges。runtime DTB/device 仍需独立 admit；本轮是源码接线与 host manifest tests。 |
| B03 | resource/geometry/完整 protected prefix | manifest 校验四段不重叠、等长 slots、control 页大小和 kernel/device 窗口；admit_device 核 resource、logical block size、capacity。normal namespace 从最高 protected end 起，包含低 prefix 的 gaps；不是向普通 driver 暴露裸保护区。live I/O/driver 行为本轮未重验。 |
| B04 | boot 与 provenance 信任域分开 | manifest 拒绝 duplicate key ID/public key；provenance roster 独立 epoch、有界排序，并拒绝与 boot roster 的 ID/public key 碰撞。canonical v5 digest 绑定 roster、policy、catalog 和各窗口，不能由 attestation 自选 key。11 项 manifest、2 项 provenance 通过。 |
| B05 | slot header exact canonical bytes | BootSlotHeaderView 只收 4096B，固定 magic/version/algorithm/header bytes，拒绝 flags/reserved，核 physical capacity、非零 generation/key/digest、bundle offset/ceiling/checked end。现有 slot 测试覆盖若干字段，未据源码分支推断完整语料覆盖，见 B23。 |
| B06 | strict Ed25519 与无 disk key | authenticate_boot_slot_header 只在外部 trusted roster 命中 key 后 verify_strict signed prefix；没有从 slot 取公钥。锁定 dalek 3.0.0 源码显式拒绝 small-order key/R；这是一份静态依赖事实，不是本轮 weak-key 动态证明。slot 一般签名篡改/unknown key 通过。 |
| B07 | header 认证先于 payload allocation | HS 私有 AuthenticatedBootSlot 绑定 exact attempt/policy/resource；PreparedBootAttempt 才给 move-only source allocation permit。raw_boot 读取两槽固定 header 后选择，reserve 在 durable InFlight 前只提供容量，不读取 payload。不是共享 header struct 自行授 source authority。 |
| B08 | canonical control 与双页恢复 | shared control 核 CRC/marker/padding/flags、可选 identity 零区、Candidate/LastGood 不同槽和 exact InFlight。HS recover 过滤 epoch/digest/attempt ceiling，唯一高 record generation 才接受，等号拒绝。5 项共享 tests 通过；HS recovery 声明本轮未执行。 |
| B09 | Candidate budget / LastGood 选择 | prepare 逐对账两份 authenticated slots 的私有来源，检测 payload alias，合法且未耗尽 Candidate 优先，否则 exact LastGood。raw sequence 不选择 boot source；candidate attempt 只在 Prepared state 增加一次。HS exhaustion/alias/flush fixture 有声明，不计本轮 passed。 |
| B10 | durable InFlight 唯一提交点 | WRITE retire 后才生成同 queue FLUSH authorization；durability receipt 绑定 page digest、request/queue、base/target。poll 联合重查当前 authority 和 I/O 事实，成功才更新 state/返回 CommittedBootAttempt。重复 completed poll 仍 exact；不把 write completion 当 durable commit。 |
| B11 | attempt / source epoch 不回绕 | next_boot_attempt checked-add 并受 Native ClockEpoch u32 上界限制；header auth 无法绕过此门。HS 每个 committed attempt 只 mint 一份 lease，epoch=attempt。SoS ledger begin 拒绝 epoch≤high-water，本地 BootGenerationId 递增；rollback 不清高水位。不是 bundle digest 截断或磁盘 ID。 |
| B12 | 所选 payload length/digest/sequence | raw_boot 只在 committed attempt 后分块读 exact source，尾块只复制 signed bytes；verify_committed_payload 重核 state/InFlight/source 长度并核 bundle digest/sequence，成功才产生 authenticity receipt。5 项 slot tests 通过；实际 block/payload DMA 未执行。 |
| B13 | seal 绑定 reservation 与 quiesce | VerifiedBootSlot 绑定实际 reservation epoch，seal 核 move 进来的 source 就是它，且消费 quiesced reader；lease 再核 resource/attempt/slot/trust/sequence/bytes/digest。source lease 的不可写/DMA closure 依赖 HS authority，auth receipt 本身不替代它。 |
| B14 | HS 从同源 kernel pair 进入 | prepare_kernel_bootstrap 重核 source/policy/digest/sequence、唯一 kernel pair 的各对象摘要和 image reference，再做 placement/materialization。kernel_handoff 只从该记录/真实 backing 派生，owner install exact 对账 manifest/aperture。没有 QEMU-loader kernel bytes 的正式 fallback。 |
| B15 | 私有 handoff 的信任来源 | publish/install 在 decision hart 一次性安装 owner；session SourcePresented 绑定 source/policy/resource/inventory。Bind 必须 exact sequence/correlation/common fields，terminal 与 source closure 分型。普通同值 Rust receipt 不是该 channel 的来源证明，不能暴露普通 IPC/Native 参数铸造。 |
| B16 | SoS entry 在首 PTE 前复核 | prepare_formal_bootstrap 核 VS-Bare、interrupt/trap state、private page operation/owner/status、独立 expected machine-policy digest、source window/length，再核 authenticated bundle/kernel pair 和 placement。只读入口代码核验不代替 target trap/PTE 执行。 |
| B17 | bundle canonical header/tables/payload | shared parser 用 checked LE range，exact offsets/zero padding、连续对象及无隐藏尾部、唯一 global kernel pair、typed root refs、唯一 PM、dependency 覆盖/重复/环均拒绝。7 项共享与4项 packaging codec tests 通过，不授 generation/permit。 |
| B18 | SoS receipt 与所有对象摘要独立重算 | verify_authenticated_boot_bundle 重算 bundle digest，核 receipt 长度/sequence，再重算每个 object 摘要、最后 exact root ABI。5 个定向 kernel tests 覆盖合法、receipt length/sequence/digest、object tamper、ABI 拒绝，全部通过。 |
| B19 | machine root profile 与 signed object 联合 | ManifestBootRootPolicy 核 root 顺序/role/PM/ABI/直接依赖及四类 object digest；root verifier 再核 plan/image/context/package/entry/Ready/layout、handle schema。machine digest 和对象摘要联合约束；签名通过不表示任何 root 自声明 profile 被批准。未跑全部 root semantic corpus。 |
| B20 | grant proof / graph 无静默降权 | semantic verifier 为每条完整 intent 建带 epoch/role/index/plan digest 的 request，冻结 deadline/publication policy；source-scoped approval 重带 exact intent/attempt/slot/source epoch，实际 object authority 另 mint current grant。Root permits 全量、MM handoff/control 唯一同根、provider graph 完整才成功；不在 staging 重求可变 policy。此处静态跟踪不代签完整 AUTH/LIFE。 |
| B21 | production begin 先语义/容量，后 bind | boot_to_pm_active 从 canonical SourcePresented snapshot 定长借 source；begin_into 验 bundle、lease、profile、预算/layout，最后 ledger.begin_in_place 才发布本地 generation。失败清 unpublished storage，bind 是后续 exact provider effect。production-shaped source digest 拒绝及 exact source lease 两项通过。 |
| B22 | resident/source release/Frozen/PM-first 顺序 | production composite 在 bind 后 commit residents，失败走原 typed rollback；成功消除 source borrow 后 SourceRelease/冻结 inventory，再授设备代和 PM StartCommit。HS source closure 有可失败 preflight与不可失败 commit，成功/rollback互斥。本轮仅核调序，未重跑全 capacity/rollback/PM 实验。 |
| B23 | §3/§7 owner-side 专项负例 | **[P2] 验证覆盖缺口**：限定 slot 测试未定位 malformed/weak key、noncanonical signature，以及若干 header/checked range 边界输入；普通 bit flip、control-page 或依赖库机制不替代对应 slot case。另立 PROPOSED 小型测试项；没有确认弱 key 被接受或认证绕过，不混入实现改动。 |
| B24 | 更新、acceptance、C5 与证据边界 | Candidate install/健康 durable acceptance 是 BOOT-1 后续 authority 目标，不以 source Frozen 或原初始化 slot A LastGood 代签。M1 无硬件 monotonic，不承诺离线整盘 replay 防护。C4 guest 出口仍有效；登录/enrollment/admission、shell、普通 `/app`/`/deps` 与 durable Audit 沿原 C5 门，未开 apply。 |

## Verification and limits

[测试摘要](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/boot-trust-20261003/test-summary.json)：13 条命令、41 个唯一 `(package,name)` 既有 host tests，通过41、失败0、ignored0；shared30、packaging4、kernel7。54 份原始文件逐字节保全，含 runner、argv、允许列表环境、UTC/RC、stdout/stderr、实际 test/declaration 与 cleanup。没有新增测试补丁。shared crypto fixtures在内存用既有测试seed生成签名；本轮没有外部PKCS#8密钥读取或新签名raw构建。原runner元数据笼统的“no signing operation”保留并在evidence-boundaries.json澄清。

HiveBase boot-store/kernel/private-handoff 的26项声明没有本轮执行。arm64 host 上无条件 RV64 `global_asm` 是源码层面的不适用判断；没有尝试 Cargo，也没有实测 assembler failure。slot/control 共享 tests 不代签 HS queue/DMA/flush 硬件闭包。

语料库存初版误把早期 task-spec-audit 的 magic 变异推成当前 guest 状态，已按[post-repair 验收](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)更正；初版与更正版均保留。实际 signature-bit 负例是既有 C4 证据，本轮没读其 raw/ELF、解包归档或重跑，不属于这41项测试，也不替代 weak/noncanonical case。

专属 Cargo target 初始不存在，清理前1087044 KiB、删除RC0且确认不存在；原 C4 fixture 和其它缓存未动。没有 Rust/authority 正文/信任根/签名链/ELF/QEMU/cross/worktree 修改。只新增审计、证据和测试提案，并在索引记录；不勾选提案 tasks、不推进 C5 apply。整个 OS 审计继续。
