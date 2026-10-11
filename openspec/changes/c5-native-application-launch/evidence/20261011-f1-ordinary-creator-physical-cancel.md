# F1 ordinary creator 原物理取消机制

## 范围

本次完成原 2.1y.2 内部物理机制：同一 runtime mutation gate 核 held creator lease / AS generation，从 Building 或 sealed-unbound 进入原 AS detach/scrub/root/ASID 状态机。它仍无实际 Native/IPC operation 入口，真实 ordinary MM operation/source/backing borrow lease/资源账和 settlement 未接线；2.1y.2、2.1y.3、2.1y、完整 F1/F2/E2/M1 均开放。`OrdinaryCreatorClosureFact` 仅证明物理 closure，不是退款、Process/Exit closure 或完成普通启动的证明。

原 producer、runner、wrapper、reader 和 receipt 执行后冻结。失败版本原样保留；每次重试使用新版本。独立 reviewer 已核读并哈希 repository source 与 Native77 `assembled/source.bin`（8843456 bytes / `7a9f4be36884ec6d7225b750b48acd7dc26b654c53215c0517054f4676b9dac3`）。私钥正文未打开，raw machine image 未由 reviewer 核读；原签名 producer 使用既有键。

## 原 owner 与机械闭合

- `AddressSpaceReclaimOwner` 为 Lifecycle/OrdinaryCreator 封闭分型；原 published/BootRoot Process/Exit identity 和摘要字节编码保持。Building 的 binding 为独立布局指纹，不伪造 seal/unseal。
- `prepare_ordinary_creator_cancel` 借用原 move-only InitialViewToken/UnpublishedViewLease，Vacant 核完整原 fault slot 与 generation floor；取消预约前核全部 mapping/PTE/resident/backing claims、原 remaining Process/fault owner 和反向 PTE aliases。
- Building 要原 mapping reservation 全 Vacant，再用原 initial coverage/guard verifier。该计数不是 backing receipt，真正未完成的 leaf/install/backing token 仍归原 MM operation，不能靠清计数退款。
- 预约保护原 AS/fault/page 机制；seal、new mapping、实际 unmap/protect/boot-window leaf、StartPrepare Move 和 initial views commit 都拒绝交叉。abort/拒绝保留原线性 views；commit 的 Err 返回实际 custody。
- 成功取消首先在原 AS 写 creator DetachPrepared，再实际 VM/resident detach。remaining owner/fault 预约保持到 detach 完成才释放，随后消费原 views 并推进 floor 到已取消 AS generation，进入原 DetachedAwaitingScrub。外部 scrub 不持有临时预约。
- scrub 沿原持久 cursor 核 exact page generation/backing operation，错、重放、跳过不能推进。empty root、ASID 和 AS generation 沿原机械尾段关闭。
- 原 move-only lease 保存实际 physical terminal fact。lost reply/repeat/query 可返回同一结果；新一代占槽后旧 scrub/cancel mutation 仍拒绝，查询不改下一代。Detached 期间同 LA/LaunchOperation 再 begin 在分配前拒绝。完成后的实际 operation/source/resource账结算与重复准入归未接线的原业务 owner，不能由该物理 fact 代签。

## Host 原门

使用原 nightly-2026-07-20、offline/locked、jobs2、incremental0、32 MiB test stack，运行受影响 kernel 的全部 default/formal lib tests。不是完整 workspace Host。

| 版本 | 实际结果 | 原 receipt bytes / SHA-256 |
| --- | --- | --- |
| terminal-host-v1 | RC101，E0609 `record.perms`，输入稳定；修正为原 mapping_page_perms | 108604 / `580d5f7d1bd7229f518b16a80864c09263bd96f2bf42c3196b1abb934f950b67` |
| terminal-host-v2 | default1129/0/4、formal1294/0/4，RC0/input stable；修正前快照，不是最终验收 | 169246 / `95f60f9e5e2ca43f9c0edf1d5e0110f3629f622e586718a3e8d531cdf7ae9766` |
| terminal-host-v3 | RC101，owned formatting hunks误插重复 test module，输入稳定；移除重复 | 108603 / `5ff2397896cdf37ef50bf98492e3090b4e759608f4cf78b8d6fcecdb4bdb62d6` |
| terminal-host-v4 | default1133/0/4、formal1298/0/4，RC0/input stable | 169246 / `98758d615deabc5193cf3b0e81beaa2dee3e019864c0dbe85062d1a132ba94ce` |

最终654份 source map 的 sorted compact JSON SHA-256 为 `b12cf5ee98245f8594bdc9864c21643fcdf089d2f62d5471b967fd9538ce9115`。原 request/receipt 在 `target/evidence/ordinary-creator-terminal-host-v4/`；default log112000 / `ce60e99adafed91b5f19decca3fafa5803b61c280f4eb13ffb4b5ad444363b7a`，formal log130728 / `771eed9da6a5aea5081ab8a9860f271e89e94bb76fcb7e5bd3f977ac57a665ab`。

10个新增 Host tests 核保存旧 key 后实际 Move 的零取消效果、预约阻止 Move 与 abort/Err 保留原 views、MM Revoking/退出后的原 scrub、错/replay receipt、empty root pool/generation复用和原终态查询、Detached duplicate、Building 未完成 token及真实 mutation 互斥、原 Staged token/fault terminal floor、实际 shared readonly page/alias/remaining Prepared owner与 PTE 漂移、真实完成 Building records 双侧删除 PTE+attachment 后拒绝，以及 fault 原 slot10类漂移/隐藏 Bound thread/Vacant全部字段拒绝。Host 的 HiveBase receipt seam 是逻辑 fixture，不冒充真实 backing scrub/provider/Guest。

## Native、独立审查和保全

Native77 原 producer-v1 RC0/source stable，206.008094834秒；原20calls/17retained-producing binaries与39post-ELF bindings已独立核；额外proof receipt不计入 producer calls。A 在 `/tmp/scriptos-native77-artifacts-20261011`，T 在 `/tmp/scriptos-native77-cargo-20261011`；producer receipt2315 / `815886aba1dbfeced9f0b18a00acef24479e64a0120c025831b06d48f22c1205`，completed.json108453 / `3560d8c3d37b378a63b286d3fc352d2f1bf38f28e40e63791dfea8eee6b01677`。

Fresh static-v1 PASS/input stable：两侧原kernel53（51 trap+bootstrap+zero-frame restore）与original65,536-byte预算，bootstrap SYSTEM65,200/NORMAL65,344；每侧restore prefix注入16-byte frame的原反例RC1。HS原stack和13 tests通过，原CSR/frame拒绝控制为56（24+32），不是13测试的全部反例数。receipt12944 / `0d2cc21047ce1e1bd7821aa4259110c2d2395a3b294f0ba14a17d035b8c5a6fe`。

Fresh layout-v1 PASS/input stable，66个 selected完整actual compiler blocks（每个严格唯一，未强求所有monomorph closure拼写唯一）；receipt37712 / `ac9f9fea0840119946b1c068ba7ed3ce85f910326a8b0609a6ee63e77a2a9ed5`。实际formal compiler diagnostic位于producer-v1 `target-layout-calls/45801/type-sizes.txt`，2173112 / `5b4557b357d2bf10a9861ecd2c0e443347d1977b4fae86f3bd8cfeff6c2fbfa7`。AS槽5440、key80、resident arena5820448、FormalRuntimeStorage29200384均与Native76相同；ReclaimOwner144、ReclaimIdentity440、fault marker144。没有DWARF offset/tag或Guest oracle；当前Native只核实际已接线的原consumer/类型与预算，不证明未来普通Native取消入口的frame/运行闭环。

独立Host有限机制v244报告646351 / `a5a47e4e3455a20d5fa1ee5ee8236522b5f3558e335c47afbf6c140e4ee8825d`，原path `target/evidence/root-f1-boot-issuer-joint-review-v244/ordinary-creator-terminal-host-v4-physical-mechanism-review.json`；核654 actual full-file stable source、实际tools/config/test binary/.d和186 artifact occurrences。两条实际审查缺口（先detach再release/consume、Building completed record全coverage）均在HostV4修正并实际通过。全报告reference-only，不复制进外存metadata。

独立Native77有限门v244报告464131 / `05fe78471ed3e49cef080ef02263b8afec15d70dab04deb66084f7568b4cb3bf`，原path `target/evidence/root-f1-boot-issuer-joint-review-v244/ordinary-creator-terminal-native77-finite-mechanism-review.json`。核同HostV4 654源、20call/17producing binary+.d、39post-ELF bindings与Native13原188inputs/139outputs/15executions及functions/prefix stamp。trap236784≤507904、HS123552≤131072；两侧bootstrap较Native76增加256，NORMAL余192，原门保持。该接纳不证明adapter在RV64实际执行。

Host结束cache保全PASS：712 files/817449530 bytes输出与.d/nonresidual保留，1440 files/839835984 bytes编译残留移除，原request989946 / `0dcb4864beaabd5b20ed5a8e8989aa810bb93b2561917cf3fe3697a156af50ed`，receipt1007 / `46d90c5e2945745cc084dfb5bf16c5f6e66cba4a7d5d2e554339f5146eea4fc4`，在 `target/evidence/ordinary-creator-terminal-host-cache-cleanup-v1/`。原Host cache路径通过request→各Host目录 `retained-compiler-outputs` 查找；原receipt/log/source/tool/config/registry不变。

Native结束cache保全PASS：1019 current compiler outputs/.d 保留于producer-v1 `retained-cache`，只移除已结束T；deleted logical1651411322 bytes不是净释放量。原A/diagnostic/log/proof/source/tool/receipt前后稳定；request666609 / `88488edd789ba224a19aced0be0e2123a56b3be5bdf336711f0c8222b28d0856`，receipt515722 / `fcf5268b6d15f44e54c4d84cf01b025442e0a670c9135556095023dfb4449fb9`，在 `target/evidence/ordinary-creator-terminal-native77-cache-cleanup-v1/`。

Metadata-only archive-v1 首次执行PASS，receipt682 / `11c18e1d37e8183ec7d6f6c7e4ea929f4b1ac81363b9b678844174dc1b3fe5d3`；外存在 `/Users/lordcasser/workspace/scriptos-evidence/ordinary-creator-terminal-20261011-v1/initial-metadata`。50个metadata members，只复制source/tool/output hashes、commands、receipts、block offsets和retention mapping；11个reference-only包括四owned产品source的local frozen snapshot、实际diagnostic、helper/wrapper正文和两份full独立报告。全部raw code/diagnostic/log/ELF/rlib/其它binary/source payload不复制进外存；实际A与local retained outputs保留。后续报告仍local reference-only，不插入已冻结archive，不为引用循环改docs。

归档的manifest/tar具体facts见原archive receipt，原inputs前后稳定。本有限物理机制仍不完成实际普通provider/source/request、每类Prepare拒绝、source borrow lifetime/资源单次settlement/Guest联合门。
