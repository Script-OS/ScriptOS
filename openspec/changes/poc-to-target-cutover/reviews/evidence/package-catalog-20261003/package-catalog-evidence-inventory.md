# Package Store / catalog 只读证据库存

基线：HEAD `df308280d5d9e5c08e8d55580a9713a83f95dcde`。本文仅索引当前 checkout 中的文档、源码声明、调用接线和既有测试声明；未运行 Cargo、QEMU 或测试。函数/测试行号是源代码位置，不是执行证明。源码只描述实现事实，不反向充当架构 authority。Atlas 已先打开 ScriptOS project 并作限定查询；相关 scoped 结果有空结果及 stale-index 警告，以下定位均依当前物理文件核对，不由 Atlas 空 caller/search 结果推断全仓不存在调用者。

## Authority / 设计轨迹

- `docs/decisions/D066-ipc-and-original-design.md:99–122,171+` 记录 D92 PackageRevision/dependency/provenance 分界与定量取舍。D92 的硬裁决明确：PackageRevision 固定自身内容、运行语义、requirements；exact provider revision/export 属 PackageInstance/AssemblyRevision。D125 `docs/decisions/D125-machine-generation-manifest.md:284–310,623` 把 C4 四新 root、BootstrapPackageCatalog 和默认 normal workspace 装配输入放进 exact generation，并重申 D92；C4不等于普通用户 admission。
- PKG-1 与 task 4.1–4.5、5.3 位于 `openspec/changes/poc-to-target-cutover/plan.md:8062–8088`、`tasks.md:396–460,503–510`。4.1–4.5设计门已关闭；5.3完成记录 §440 描述实际Package root、catalog commitment/exact revision消费和raw持久往返。C4修复切片在 `openspec/changes/c4-package-history-closure/{proposal.md,design.md,tasks.md,evidence.md}`；外部验收矩阵 `openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md:27–32` 将5.3标为完成，并明确其证据层级。
- 权威契约输入包括 `docs/architecture/storage/immutable-package-store.md`、`docs/architecture/system-services/package-store.md`；`docs/interfaces/storage-formats/{package-record-v1.0.md,package-publication-journal-v1.0.md,package-object-storage-v1.0.md,bootstrap-package-catalog-v1.0.md,package-manifest-v2.0.md}`；`docs/interfaces/service-protocols/package-catalog-v1.0.md`。依赖与发布设计的canonical决策还见 `openspec/changes/poc-to-target-cutover/{package-manifest-design.md,package-publication-design.md}`。

## 主题 → 物理位置 / 既有测试索引

|主题|合同/authority定位|源码声明与生产接线（物理行）|既有测试声明（仅索引）|
|---|---|---|---|
|Record与manifest身份|record-v1 §全篇；manifest-v2；D92 `D066:99–122`|`shared/package_record.rs:33,43,159` record/input/encode；`package_root.rs:98` `build_package_root_artifact`|`packaging/tests/package_record.rs` integration tests；具体测试集合见SHA表文件。|
|Publication操作/first-winner|publication-journal-v1；`package-publication-design.md` §4.4；tasks:453–460|`shared/package_publication.rs:143,183,236` encode/successor/head reconciliation；`packaging/package_publication.rs:32,107` inspect/candidate binding；system `package_raw.rs:76` `recover_with`|`packaging/tests/package_publication.rs`；`package_publication_durable.rs:343` `publication_survives_every_raw_write_flush_cut_and_lost_terminal_reply`。|
|对象与revision持久事实|object-storage-v1；immutable-package-store §2.12|`shared/package_object_storage.rs:36,93,145,186,200` root/index/read/object verifier；`package_raw.rs:451` `verify_history_records_with`；`package_recovery.rs` bounded journal recovery|`package_object_storage.rs` integration tests；`package_raw_tests.rs:1761,1816,1876,1927,1975,2051,2119` history/name下述；`package_recovery_tests.rs:243` 容量边界。|
|历史恢复修复（C4 closure）|C4 change evidence §§实现路径/Host回归；task 5.3|`package_raw.rs:76` 恢复真实raw session/journal；`:451` 逐条历史闭包验证；`:559` catalog winner/current policy验证；`:987` catalog binding。`bin/package.rs:132` Entry；`:216,250,268` 顺序为bind catalog→verify history→verify winner（其间为分配与错误出口）|`package_raw_tests.rs:1761` `history_published_non_catalog_checks_its_own_complete_closure_and_invalidates_on_missing_child`；`:1816` `history_complete_record_ignores_current_trust_but_current_catalog_gate_rechecks_it`；`:1876` Existing candidate/winner；`:1927` current Prepare Existing；`:1975` missing roots/fragments；`:2051` Published Prepare/NotPublished；`:2119` wrong candidate/length/hash/source failure。Durable: `package_raw_durable_tests.rs:549` midstream timeout/custody/budget；`:711` `durable_non_catalog_published_existing_and_missing_claim_recovery`。|
|Catalog绑定、receipt、revision Ref|bootstrap-package-catalog-v1；service protocol package-catalog-v1；D125:290–296|`shared/bootstrap_catalog.rs:43,157,240` binding/catalog/encode；`package_catalog.rs:52` `verify_published_catalog`、`:89` observation encoder、`:142` caller authorization、`:169` request reply；`package_raw.rs:987` binding实际检查forest节点revision Ref|`package_catalog_tests.rs:34` machine binding/ref；`:73` empty journal不能否定offline catalog；`:227` only assembler；`:246,289`授权receipt与bound range。|
|Provenance policy与签名验证|D125:309+；machine-provenance design；package service requirements|`package_root.rs:345,364` roster/preimage；`package_runtime.rs:250`写policy preimage、`:307,329` verifier入口/实现；`package_raw.rs:559` winner records消费verified catalog及独立policy preimage|`package_runtime_tests.rs:578,619` package kind selector与sealed policy preimage；`package_raw_tests.rs:2198–2624` winner/profile/signature/key/epoch负例组（声明名见源码）。|
|Catalog Service Native endpoint|service-protocol package-catalog-v1|`package_runtime.rs:380` `receive_and_serve`；`package_catalog.rs:127` CallerPolicy、`:142` authorize、`:169` received request handler|`package_catalog_tests.rs:214–349` caller role/authorized range/stale context；`package_runtime_tests.rs:366–476` authorization-before-read/current window/rejection cancellation。|
|Assembler真实消费者|D125:296；bootstrap catalog contract|`packaging/bootstrap_catalog.rs:24` build、`:48` import；`system-services/assembler_catalog.rs:42` `describe_catalog`、`:65` helper；`assembler_catalog_tests.rs:290,447` consumer边界|`packaging/tests/bootstrap_catalog.rs:149` `two_legal_provider_choices_change_catalog_commitment_and_native_closure`；`:190` canonical reorder/aliases；`assembler_catalog_tests.rs:290` binding、`:447` range读取。|
|ObjectPut真实容量边界|object storage/journal contract；post-repair acceptance:28|`packaging/tests/package_publication_durable.rs:790` 是 durable raw COW allocator容量测试声明|`raw_object_put_reports_real_allocator_capacity_exhaustion_without_commit`。这是host持久模型证据，不是实际block设备/QEMU满盘。|

**测试证据边界：** 上表均为当前源树的测试函数声明位置，不表示本次执行。C4 change evidence记录 `scriptos-system-services` release lib suite 265 passed，及官方 `verify-formal-abi.sh` attempt4、十一根ELF/profile等门；外部验收 `post-repair-acceptance.md:29` 记录5.3组合证明及“真实正常Entry已通过最终generation”。这些是已有日志/验收文档陈述，不由本库存重新运行。host fixtures、durable raw COW remount模型、真实Native Entry/generation三种层级不可互相替代；文档也明确该容量fixture不是block满盘实验。

## 当前文档状态需区分

`plan.md:8064` 的PKG-1状态括注仍称“runtime尚未实现”，但同一计划 `tasks.md:507–510` 有5.3完成记录，C4 package-history closure evidence记录实际Native Entry接线，且最终验收 `post-repair-acceptance.md:29` 标记5.3完成、真实正常Entry通过最终generation。这是可定位的状态文字不一致，适合在后续维护时协调；本库存不改文档、不作实现缺陷裁决。plan的Goal/C4 boundary `8068–8076` 同时把用户 staging、用户 admission及普通用户装配/执行保留给C5；D125同样限定C4无用户准备。因此未上线的普通 `/app`、`/deps` staging/用户激活，不计为本次C4缺陷。D92的self revision vs exact assembled provider closure分离是明确已裁定的模型，不列作矛盾。

## 输入SHA-256

下列SHA对应本库存实际读取的当前物理输入（HEAD如上）；测试文件SHA用于固定测试声明快照。

|文件|SHA-256|
|---|---|
|`docs/decisions/D066-ipc-and-original-design.md`|`38884f1b6726ea6c435184c81a6b2a30235b2c8bf49a68515f44dc63a359722b`|
|`docs/decisions/D125-machine-generation-manifest.md`|`4f9d00fb38977276b31e5ef16b672fc8539f91dafec97f36dcd9d89c24f9ec5e`|
|`docs/architecture/storage/immutable-package-store.md`|`d6ed9927288e2d1a5258448b5999ab52942802a281fd05c3c57b8d7f7f5906df`|
|`docs/architecture/system-services/package-store.md`|`d76656699a8aa7c41209b47bff946899fb83a3fae98ca51ed2e43261a133be86`|
|`docs/interfaces/storage-formats/package-record-v1.0.md`|`d2aa8d386657ac5ee9f380a8f295b879b8feb160626cbda1bba39592d2f18e85`|
|`docs/interfaces/storage-formats/package-publication-journal-v1.0.md`|`b2d7590d94803c3c4ed5396fd44fe4d434743ca526296ec8d6f61b7dd89d8db0`|
|`docs/interfaces/storage-formats/package-object-storage-v1.0.md`|`f6991799a2a4e48e20c4428765f531876f1ed25c680e1cadac8721a581580400`|
|`docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md`|`4625844bdd84232f1f75a0bcde4e59323f447b8b4d6c8eaf7f141d4822a931f5`|
|`docs/interfaces/service-protocols/package-catalog-v1.0.md`|`f01bb3d6d37c4f4177d82161cadacec00687fd3ea92a397f75cf2803eea9c4dd`|
|`openspec/changes/poc-to-target-cutover/plan.md`|`197e067ee1ec8b1ca1d2c8aea136265d238cfefc59819e56bc05be52cb9ee15c`|
|`openspec/changes/poc-to-target-cutover/tasks.md`|`dfcac6da43b9304e567359896acc1bb3f4153ce96422708b35dada4d5777cb74`|
|`openspec/changes/poc-to-target-cutover/package-publication-design.md`|`87628162e60a8aed358426b5a290ae8c9dc4851d442e09f6b7fa73d4a62b3872`|
|`openspec/changes/poc-to-target-cutover/package-manifest-design.md`|`d6a600754ff6794a3dde829d450d622edc20365944e04dd4fdad91bbf2bf4c23`|
|`openspec/changes/c4-package-history-closure/proposal.md`|`c3893bb2033bf25295b010d9f1f4f832d5cd9d4dbbdd1196824e5e813f292270`|
|`openspec/changes/c4-package-history-closure/design.md`|`db07c788d18c114ac3ba7a427f752049b6e0bea1448c8db3e1c2974309675b15`|
|`openspec/changes/c4-package-history-closure/tasks.md`|`64c7dbd3ae30c28a662911c89f09b5675ee7966aba82c6900e6853321ab14b1c`|
|`openspec/changes/c4-package-history-closure/evidence.md`|`e58a5de1b5b4ba023106da4edf2b7066d0de1ba244827be53c5280bd7ce09a9e`|
|`openspec/changes/c4-runtime-acceptance-evidence/post-repair-acceptance.md`|`e0dd4ce2f4538de8239b745fb84d6f988eee08fb392054a4f320281fd2c6fbe6`|
|`crates/shared/src/package_record.rs`|`90833d492573cbbc516a30f65e9c5d52ca81a332c52cdd8276764d7e13bae41a`|
|`crates/shared/src/package_publication.rs`|`b33163a2e14e63b2e2185b8ad2a4641e5817c27242f504a78c1aeb8e5871f43d`|
|`crates/shared/src/package_object_storage.rs`|`3b62cca21bb74f98a462e44adb4bec61a9426df2360000addd5c7eaf49ec2886`|
|`crates/shared/src/bootstrap_catalog.rs`|`cafb614d726ae20391fee440da687563db69d37eb02acf7769a7d565b36903c7`|
|`crates/shared/src/package_catalog_service.rs`|`7fab374449947b65f05a561e70ac572210754f756fb6e01173a6432be61c6348`|
|`crates/packaging/src/package_root.rs`|`f5bf0b63cfe2fdf3500e407834ffad61e1a1fa8e1f31732e2024c5c009499d65`|
|`crates/packaging/src/package_publication.rs`|`b522aa17431ec5a67cb2562d1ddec0a6a4784d1c610b9b77052f62f20cf8ef68`|
|`crates/packaging/src/bootstrap_catalog.rs`|`9335fb5aef049b5dfbc5612efed97940e2d3660cb973da47347f029ce1d92fc4`|
|`crates/packaging/tests/package_record.rs`|`cc2dddd9dbb7fcd0b87bfa15ff0ce37326448c8db480518b5e71d714d82ce1e3`|
|`crates/packaging/tests/package_publication.rs`|`5d1b9782a48775799ae54103885b3ab53bf9378be4c7e6f2e222769b64a7ab89`|
|`crates/packaging/tests/package_publication_durable.rs`|`97637d93e05901d2ed318f8bebdff63ec23d4ef49b3a930336448369b05baa80`|
|`crates/packaging/tests/package_object_storage.rs`|`85a350e80398f866e2bca4300d1462733286aac251188005e0e34c1cce6d52b4`|
|`crates/packaging/tests/bootstrap_catalog.rs`|`1bd72817d477b2f5419dcee8feff362c820d3e5e00f7b9d7dc94bf5b29f2eb29`|
|`crates/system-services/src/package_raw.rs`|`a5006f2119f4673c05edf8359a394a990537bc6f2bb85300c92d268dbc3acef0`|
|`crates/system-services/src/package_raw_tests.rs`|`b83db1ab9eff7b36c5af8cc7cb4f3122d01ce5a63b911b8bacb67634a9e95433`|
|`crates/system-services/src/package_raw_durable_tests.rs`|`40bc4da0299e1b849815f348a880ad39f1294e9bdbc4e2579decb3c8dfdaa0b1`|
|`crates/system-services/src/package_recovery.rs`|`4585007d29058497dd8906b7173ae73d2390a6b7b3a520efaaed6dd4c6523963`|
|`crates/system-services/src/package_recovery_tests.rs`|`7af0d492f7e0a1a64e4c38c1f41586f6b1dcfc74c970823084d360f19de782bc`|
|`crates/system-services/src/package_catalog.rs`|`af03ef47f42f312a1cf39284b8ec3c651ebcb23bfb47e3cb010f1c0dc0bde090`|
|`crates/system-services/src/package_catalog_tests.rs`|`7e5d5d34a549f7a73b7045a76b469a848530eeb304f3dcc34fc268c7bd641f82`|
|`crates/system-services/src/package_runtime.rs`|`389b0c02bcba24de9121339b58d9d52c19fdfcdb1c37d28fe2569f4adf39ad90`|
|`crates/system-services/src/package_runtime_tests.rs`|`782f8515ce4f30d826fbbc6afe2adb2ef35bc11b5b2ff4d99ea35e5d581d5f76`|
|`crates/system-services/src/assembler_catalog.rs`|`82028eadb0ac63b860ede8a0948f47e6d73e8a083046e644d8b11bf3bd9e5270`|
|`crates/system-services/src/assembler_catalog_tests.rs`|`a7b1befadd880ea329c665b74e83fdc78bea41d4d5e5e7482c04e515db54faf8`|
|`crates/system-services/src/bin/package.rs`|`c53b92391f689d20180073dd197d916f664b6512854644ff4e780151c882c96b`|
