# B1 slot/control v2 与 host 签名准备逐项复审（2026-10-05）

按固定提交 `2e3bea17d1304abf08a42a79f93d8a7a6a2e49ce` 审查 `6dad682f` 的 shared slot/control v2 和 `2e3bea17` 的 host 签名准备器。本轮未确认新的 codec 实现缺陷，限定接受这些字节机制；它们没有迁移生产机器策略、durable boot attempt 或双 VM source lease。B1 2.2/2.3 继续开放。

| ID | Task/spec 接点 | 核对与结论 |
|---|---|---|
| SC01 | B1 2.2/2.3；source v2 §1–2 | `SOSSLOT2`/`SOSBCTL2` 与 version 2 成组硬切，旧 magic/version 在副作用前由 parser 拒绝。每个 control identity 指向包含 SYSTEM、normal 的完整 source；两份局部 BootBundle 仍使用其原 strict 格式，不构成 v1 slot fallback。此层没有为两 VM 分别选 A/B 槽。 |
| SC02 | slot header canonical | exact 4096-byte block，核固定 256-byte header、算法 1、零 flags、offset 56 的零字段及 `[192,4096)` 全零；key ID/digest、physical generation、generation sequence 非零。签名区间为原布局的 `[0,128)`，包含 v2 magic/version 与全部来源字段；复用区间不意味着接受旧版本。 |
| SC03 | source v2 §2–3；资源边界 | source offset 固定 4096，长度至少 4096、最多 shared 的 `2 × MAX_BOOT_BUNDLE_BYTES + 8191`；checked end 不越调用方 exact 物理槽，header 的 slot bytes 必须相等。control/source/slot 共用格式上界，实际容量另收窄。QEMU 每槽 32 MiB 与两份真实 ELF、plan、栈、页数的预检仍属 B1，不以格式上界代签。 |
| SC04 | 签名与 roster 来源 | `authenticate_m1_boot_slot_header` 只从调用方 `TrustedBootRoster` 查 key ID，使用 Ed25519 `verify_strict`；磁盘不能增加 key。原 roster 查询只改为 crate 内可见，没有新增 trust owner。roster epoch/current machine policy 的批准仍由实际 HiveBase consumer 绑定，header 返回值本身不包含该权威。 |
| SC05 | payload/header/policy 对照 | payload exact 长度与 header 一致，重复核 offset/end、序号及 slot capacity；随后用 header outer digest 和调用方 policy 进入 shared source parser。两份 local digest、canonical 目录与序号，以及 topology、两个 workspace ID 都要匹配。篡改、错误 topology/workspace/sequence/容量的局部拒绝路径已核；尚不验证真实 9/4 roster、初始 grants 或 kernel 执行批准。 |
| SC06 | 数据事实与启动许可 | `M1BootSlotHeader` 的字段公开，`M1SourceIdentity::new` 只约束值；普通调用方可以构造同值对象。模块明确是 authority-free，现有生产路径没有消费它们，因此这不是已确认的授权绕过。生产迁移须由 HiveBase 私有类型绑定 admitted policy、真实物理槽、attempt、resource 与完整 header/control identity，再在 durable 提交后派生来源事实；不能把 shared 值直接当 receipt。 |
| SC07 | control canonical 字节 | exact 4096-byte 页，固定 header/record 长度、known flags、所有 reserved 区和 absent identity 全零；核 CRC32C 与 commit marker，present identity 的保留字节、slot index、generation、长度和 digest 另验。沿用 marker/CRC 布局不会使旧 magic/version 合法；CRC 提供完整性，不能证明签名或当前策略。 |
| SC08 | control 状态关系 | LastGood/Candidate 若同时存在必须属不同物理槽，各 source 与 header 一起装进调用方容量。无 Candidate 时 attempts 必为零；InFlight attempt 非零且等于 last attempt，identity 全值匹配指定 LastGood/Candidate，Candidate InFlight 要有已开始计数。record generation、physical generation 和 boot attempt 各有语义，不能互相替代。 |
| SC09 | 两页恢复；当前机器策略 | 纯 `select_newest` 忽略 wire-invalid 页，选择唯一最高 record generation，等代即拒绝。既有 HiveBase `BootControlAuthority::recover` 则先逐页过滤 current policy epoch/digest 和 Candidate ceiling，再选最新。迁移必须保留这个顺序：较新旧策略页不能遮蔽另一份当前策略页。纯 selector 不承诺机器策略，不能直接替换 authority recover；这是 B1 2.3 接线约束，不是 codec 缺陷。 |
| SC10 | host 签名 producer | `prepare_m1_signed_slot` 先拒非法物理槽、零 physical generation/key ID，完整 source 经 policy/parser 核验后才写零初始化 header，签 `[0,128)`，再由所给 roster 验签并回验 payload。输出 header 与 exact whole-source identity。未知 key ID、可信 ID 配错私钥、错误 topology、超槽及 local tamper 在预备阶段返回错误。 |
| SC11 | host producer 的实际边界 | helper 接受现成两份 bundle/source、调用方 policy/key/roster；不生产 normal kernel/root/seed ELF，不选择 manifest 或设备，不写物理槽，不提交 control，也不切换运行时。physical slot index 由调用方选择并进 control identity，槽位置须由机器批准的范围及 I/O owner 在生产链核实。host roundtrip 不能代替 A/B WRITE/FLUSH 或同盘恢复。 |
| SC12 | 既有 attempt/durable consumer | 固定源码的 HiveBase 仍使用旧 `BootControlState`、`BootSlotHeader`、单 bundle verifier 和 `BootBundleAuthenticityReceipt`。其私有 authenticated slot 绑定 next attempt/current policy/resource，control 逐字段 reconcile 后才能选择；保留 payload alias 拒绝与 `u32::MAX` ClockEpoch 上界。只有同 queue WRITE、FLUSH 及 exact commit digest 收据闭合才产生 CommittedBootAttempt，再验所选 payload。M1 必须在原 owner 上完成迁移，shared parse/sign 不代签这些步骤。 |
| SC13 | machine manifest 前置 | 固定 `MachineGenerationManifest` 仍只有单 kernel placement/device aperture 和旧 BootServiceSet policy，没有把 M1 topology、两份 kernel 批准、9/4 本地画像和真实资源绑定到新 machine preimage。稳定 kernel revision 应来自已批准 profile 语义，不能用裸 ELF digest 取代原对象/plan/bytes/placement 关系，也不能在旧 manifest digest 下直接启用新 codec。此缺口已在 B1 2.2/2.3 登记，未另增平行项目。 |
| SC14 | source v2 §4；两 VM owner/验收 | 沿用[上一轮已修订合同](20261005-b1-source-and-raw-policy-review.md)：成功 local aperture/loan closure 与该 VM Frozen 联合提交，失败 rollback/Failed 不推进启动，Unused normal 由 HiveBase abort；父 backing 等两项合法终态及 reader/DMA 关闭才释放。Candidate 必须同源双侧成功、required Foundation/seed Ready、store recovery 和 durable acceptance。本轮没有实现或运行这些状态机，旧全源 lease 不能冒充 M1 local loan。 |
| SC15 | 独立测试与语料范围 | 固定 636 份 Git 输入、原锁不变，`--locked --offline` 的 shared boot-handoff `m1_boot` 实际 10/10（255 filtered），boot-auth 实际 11/11（262 filtered），packaging `m1_boot_source` 实际 4/4（136 filtered）。前两组各多匹配一个既有 topology 测试，不能写静态预估的 9/10；list、assert 数及不同 feature 的重复函数不算新的唯一测试。fixture 只证明 canonical 载体和拒绝机制，完整 T1、真实 ELF/资源及 guest 尚待原任务。 |
| SC16 | 真实债务与 task 逐项结论 | 固定 459 份 eligible Git 输入的 architecture default/details 实际均 RC1，PID/Message 808/800、raw HPA/GPA 624/610；执行前后源码、checker、baseline 未变。2.1 仅接受 authority-free 画像；2.2 新增 slot/control codec 和 host header 准备，machine 授权与真实双 VM producer 仍未交付；2.3 缺 durable consumer、双 local lease、kernel grants/Ready/失败/资源闭包。实施代理的完整 crate pass 单独标为转引，本轮 Root 未执行完整 formal/cross/签名 raw/QEMU/重启或登录、shell、`/app`、`/deps`。 |

独立源码、两份 Git patch、固定 spec/task 与实现代理证据快照、命令/RC/输出和 feature tree 见[便携收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-slot-control-20261005/README.md)。三条 feature tree 初始摘要的字符数/字节数标签已按原输出更正，保留原摘要与更正记录，命令/RC/测试结果未变。本轮按已发布 `2e3bea17` 冻结，排除之后的设计记录、control/header identity 对照切片及其他工作树改动，不混入测试结果。

没有新增已确认缺陷，故未创建重复修复项目，也未修改产品实现。整体 OS 审计继续，接下来核对原 B1 的 machine 策略和 production consumer，再按依赖推进启动、登录、shell、普通应用与 `/app`、`/deps` 的真实闭包。

## 后续 ec11/c703 独立补审

本节另固定 `c7033f8560fdfcb5551cf22c72c7ccb678f586b8`，覆盖 `ec11d66a` 的 identity/header 对照和 `c7033f85` 的 policy-first selector。上文 SC01–SC16、原 `2e3` 测试及证据身份保持不变；本节没有把两个 checkpoint 合成一次验收。

| ID | 补审接点 | 结论 |
|---|---|---|
| SC17 | control/header 完整来源身份 | `matches_slot_header` 对照 physical slot、physical generation、generation sequence、whole-source 长度及 digest 五项。slot capacity、固定 offset、key/签名由前置 header 认证和机器范围核验承担；该 bool 不证明这些前置，也不铸造 receipt。packaging 正例读回 control identity 后，分别改变五项核拒绝；四份修改后的 header 是纯比较负例，未重新验签，不能称为签名 tamper 语料。 |
| SC18 | SC09 的后置落实 | 原 wire-only `select_newest` 被 `select_for_policy` 替换，没有保留兼容 selector。每页先 strict parse/capacity，再按调用方 current epoch/digest/ceiling 过滤，最后在可接受页中选唯一最高 record generation。同策略同代双页拒绝；单合法页可选、双页不可接受拒绝。参数来源仍须由 admitted machine policy 保证。静态核对与原 HiveBase 恢复顺序一致。 |
| SC19 | 拒绝语料到达点 | 较新旧 epoch 页、较新错误 digest 页和较新 over-ceiling 页均先经合法 state encode，故不是只因 CRC/布局损坏被丢弃；它们不能遮蔽较旧当前页。负例沿原测试函数扩展，不把每个 assert 加算成独立测试。 |
| SC20 | 固定同源与实际执行 | 复用上一包的 636 项冻结源码，仅叠加两份实际变化的 Git 文件；其余 634 项、原锁及所有运行前后输入逐项一致。shared boot-handoff `m1_boot_control` 实际 6/6、259 filtered；packaging `m1_boot_source` 实际 4/4、136 filtered，均 `--locked --offline`。这些是本节的重跑结果，不加算为原 10/11/4 的新唯一覆盖；未跑完整 suite 或 fresh architecture gate。 |
| SC21 | 实际接线与范围 | 全 `.rs` 搜索核对新函数只在 shared 定义/测试和 packaging 测试出现；固定 HiveBase/kernel 源仍用旧 v1 authority。Atlas incoming 结果只限 focus closure，其空值未用作全仓无调用证明。新 helper 没有完成 B1 machine preimage、durable attempt、双 VM lease 或普通 SYSTEM 身份；B1 2.2/2.3 继续开放。本节未确认新的实现缺陷，未修改产品代码或 C1 工作。 |

小型[补审证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-slot-control-20261005/policy-identity/README.md)引用原已提交 source 包，保存两文件 delta、完整输入对账和实际命令输出，不重复归档整个 workspace。原包与补包分别有独立 SHA/QA；没有新签名 raw、QEMU、重启或用户/app-deps 验收。
