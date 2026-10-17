# M1 root 健康范围文档修正

`M1-ROOT-HEALTH-DOCS-01`，基底 `24a93f060908193ad37609296ddfaef2af639c5a`。
本片只修正文档与 D139 的矛盾；不改变实现或验收状态。

## 原问题与权威

[D139](../../../../docs/decisions/D139-m1-runtime-composition.md)与
[M1 组成 §2.1–2.2](../../../../docs/architecture/lifecycle/m1-runtime-composition.md#21-有限自举seed复用一次性物化)
已经把每 VM Foundation 固定为 PM/MM/Audit；SYSTEM block/rng/raw/Entropy/Package/assembler
及 normal assembler 是 WorkspaceSeed，Identity/Credential/Terminal 是普通上层服务。
旧启动退出正文和 PM 故障表仍把任意预物化 root/服务失败写成整代 Unhealthy，另保留了
M1 bootstrap/runtime 双 assembler 接管的表述，与这份分类不符。

原代码也已区分两类 root：`ManifestBootRootPolicy::new_m1` 固定前三项 Foundation；
`BootGenerationLedger::commit_unstarted_root_failure_with_wait` 只在 Foundation 失败时
升级健康状态，seed 失败的不可用范围由原 TerminationFact 与批准的依赖图计算；
两个原 root termination commit 同样区分 Foundation。本片没有修改这些代码。

## 修正范围

| 正文 | 修正 |
| --- | --- |
| [启动与退出](../../../../docs/architecture/execution/startup-and-exit.md) | completion 段的健康归因、StartFailed、单 root Close、Active 后死亡和 terminal Ready 失败均区分 Foundation/WorkspaceSeed。generation-aware router 的拒绝理由也区分 Foundation loss 与 seed 终态/依赖闭包；generic D90 仍统一拒绝 BootRoot。每 root 的 exact TerminationFact 幂等键与 generation 失败首因分别保留；已 Unhealthy 不回到 Active。 |
| [PM](../../../../docs/architecture/system-services/process-manager.md) | StrictGenerationUnhealthy 的统一 root 规则限定为旧 C3/C4 历史合同；M1 按批准的分类处理失败。故障表按 seed 或普通服务保留具体错误及依赖范围。M1 每 VM 一个 assembler，无第二实例热接管；BootRoleLease 一节明确属于后续合同。 |

没有把 seed 失败的范围限制扩成“其他原因不能 Unhealthy”。原 PM §2.15.5 完整段逐字保留：
full CompletionRecord 先入有界 DeathJournal，再 exact ACK；assembler 持久确认消费后才回收
journal；满日志不覆盖、不 ACK，形成背压并按原合同升级健康状态。PM 死亡与 Foundation
失败仍进入原受控整代收口；没有添加 seed 同代热替换或兼容部署。

## 验证与边界

证据目录：`target/evidence/m1-20261018/m1-root-health-docs-v1/`。

- `before.json`：120159B，SHA256 `7068c96765330d8f7aeb2934f4f001b606c6f5ee8e6a80496811de65d46bbe86`。
- `source-unchanged-v1.json`：118498B，SHA256 `46929e532cec53cc43180cf9d6bb021cf53852f1dd141fcf64a09557a386ebfe`。
- `architecture-final-v2.json`：829B，SHA256 `f63336a01174ec88a1cb2b660a47cf6bcb7b370ecfad417055bb86afc6b9fcdf`。
- 两正文 patch：27854B，SHA256 `e3cad87e11e707582ff669189f07cf6ed419390b0d484738ddb01ef7203da647`，反向 check 通过。

Root 核对原 713 项公开输入 pin 全部不变，其中 711 项 tracked blob 与基底一致，另两项是
保留的 ignored fixture pycache；未读取/hash opaque Source、raw disk 或私钥。首次库存核对
误把这两项 pycache 当作 tracked，原失败保存在 `base-blob-check-attempt-v1.json`，修正的是
库存分类，没有产品变动。独立 Luna 核对了 673 项文本 pin，其余 40 项非文本未读取，不声称
它独立全核 713 项；其文档复核未发现措辞偏差。D139/Composition 权威正文保持原 pin，
PM §2.15.5 与基底逐字相同。

首个文档候选的 router 理由仍有一处泛称普通 root 必须产生 Unhealthy；独立 review 反查
指出后已补上上述 Foundation/seed 分流。v1 冻结和复核记录保留，最终以 v2 为准。

本片仅四个 Root 文档，按最终 staged blob 核本地链接、两项 OpenSpec strict 与 diff check。
没有运行 Cargo、RV64、资源门或 Guest，不借用上一片绿色证明新运行结果。现有 topology
policy v3 和 profile 分类不因文档修正增加线级能力；Source/profile 的完整交接、Native22
实际 operation/SDK/caller、长期 custody、主动 progress、journal→ACK、Assembler 持久消费、
handoff 第7/8与 M1 继续按各自任务验收。
