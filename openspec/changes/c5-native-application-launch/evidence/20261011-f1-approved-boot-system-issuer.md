# F1 机器批准的 Boot SYSTEM issuer 联合交付

状态：有限 2.1w 联合实现、完整 Host、实际 Native、静态预算门及首次/同盘重启真实 grant 观察全部通过，独立审查接纳本片。完整 2.1/F1/F2/M1 保持开放。

## 同源实施

机器在 exact 原 InitialHandlePlan digest/index 上独立批准完整 workspace/generation、
assembler owner role、Native ABI/class、期限窗口和 child/draft/staged ceilings。
签名 source 请求不能替代该批准。SYSTEM assembler 初始表为六项，factory 位于 local
slot 5；NORMAL 保留五项。record index 与 local slot 分别核验，不要求 factory record
在数组末尾。整代 root + issuer + 同时 child 需求在原 11 槽 LA 表容量门中核验，
child ceiling 不预付父 outstanding draft。

复用 2.1u/2.1v 的原 token、root receipt、typed producer 和初始表事务。
producer 在 Prepared BootRoot 下消费 exact BootIssuerReserved；通常的 trusted mint
仍要求 Live owner。原 rollback/typed return 必须保留并退还 exact issuer；provider
缺席保留原事务供重试，不析构未闭合的 source/ledger borrow。

同源硬切 Native major 15、source kind 12、publication kind 5，更新真实 RootImage/
Manifest/StartupData/EntryContract、签名 fixtures、catalog 与 SDK source identities。
SYSTEM Ready 使用 v11 domain 和真实六项初始表。旧 major executable/descriptor 拒绝。
LA op2 的六个 u64 值使用 canonical 80-byte Buffer descriptor，成功回复恰为
`[Success, caller-local child handle, 0, 0]`。实际 formal leaf 从 current publication、
原 local table/grant 和 bound boot Clock 获取身份与时刻；workspace、ABI/class 和
额度来自 sealed issuer。MetaClose/MetaDuplicate 使用原 typed authority 路径。

owner freeze 清原 root custody link，但已发生的 child/permit 父 debit 留在原 LA 槽。
Consumed/Aborted target 的迟到 D90 只向原 parent generation 退款一次；closing、
owner 已 finalize 或其它槽已复用不能改变该归属。关闭后仍有 debit 的父槽不能退代。
Native Move 仍按原类型门拒绝 LA；内部初始交付不能作为 Native Move 正向验收。

本片没有生产 assembler 的 immutable Assembly/runtime 名字关联、普通 MM Prepared/
VU/current/pager/Exit/Fault 或普通应用运行结果。上述接点继续沿完整 F1/F2 联合门实施。

## 当前完成的验证

Host-v9、Native73、静态门及 private metadata observer 使用同一 652 项 source map，
canonical SHA-256 为 `2f78562a6cef93dea62aaaabea480898991982c9a49d48f64d36fd18b8105248`。
固定 nightly-2026-07-20、offline/locked、jobs=2、incremental=0；原资源预算保持。

| 门 | 实际结果 | 原件 |
| --- | --- | --- |
| 完整 Host-v9 | 98 actual binaries，4302 passed / 0 failed / 34 ignored；173.840650958 秒，inputs_stable=true | `target/evidence/f1-boot-issuer-joint-host-v9/receipt.json`，877487 bytes / `f224dcef85ed8c8e8f7aa330c3930f9cfa27d3e44c8db3a5ed312a2b01be3f30` |
| Root Host reader-v4 | 实际 compiler binding、binary、无过滤 test stdout 和 retained 全部读回 | `target/evidence/f1-boot-issuer-joint-host-reader-v4/receipt.json`，427969 / `6e56d8c1c3c7091353635e11dd80546400626987f645b2f3ec8e814b181c99e4` |
| Native73 原 producer | RC0，178.836207500 秒，source_stable=true；原 20 calls、17 binary bindings、39 post-ELF inputs、Native13 proof | `target/evidence/native73-producer-v1/receipt.json`，2075 / `bad2fe4527284ea7d73910c87886934be4a59f52a9053ef3b1890d8e95b4ac12` |
| 原 kernel/HS 静态门 | 两侧各 53 positive roots、各 frame16 restore-prefix 原 RC1 负控、HS 13 tests；SYSTEM bootstrap 64880、NORMAL 65024，均不超过 65536 | `target/evidence/native73-static-gates-v1/receipt.json`，12404 / `d7dafbad96edf711ae3f4702bff70c1fa01dc53af322ee27b5edf3f7ea397f46` |
| 当前布局与实际 normal code | 50 个完整 normal/debug type blocks、所有 repeated CU named fields/variants 一致；11 类 private discriminant 在当前交付 ELF 指令中独立位解码 | `target/evidence/root-f1-boot-issuer-joint-review-v225/native73-normal-tag-code-readback.json`，261542 / `4837e74085ef94e9f3525c0f057beb1a4fa40c4e548114e8a49eca7c4319c247` |

当前 SYSTEM 原 ELF 为 2566888 bytes /
`0f54511d87f0b0a8f17382fec074d62b3ecdd3eb5a6af3102df8e4659bc99b3b`。
debug ELF 仅用作非启动 type oracle，不把其 PC/内联布局映射为 normal 指令证据。
观察器使用 actual normal symbol + dynamic base；metadata 单次只读 1/2/4/8/32 bytes，
不读 SOURCE、private key 或 entropy payload。初始 grant digest 属于批准的 metadata。

## 已保留的失败与修复

Native69 原 20 次调用完成后被原 sort source fingerprint 拒绝。
对 package_manifest 的 ABI golden 和 system_boot 的 factory/v11 domain 改动逐项重审，
只更新原两个 source fingerprint；sort/type/递归和资源上限不变。
Native70/71/72 原启动栈门分别为 90496 / 87392 / 87472，均实际失败。
actual normal72 中的 4089-byte 临时页拷贝，以及各自 debug helper 的约 21 KiB 页面
scratch 说明了终局交互的内联成本；debug PC 不代签 normal PC。原阶段入口和 Frozen/
rollback 终局入口保留独立调用边界后，actual73 main frame 为 1760，原最长门通过。
没有提高 64 KiB bootstrap 或其它预算。

首次 current-grant runner-v1 在 VM 启动前被原 argparse 的 external output 约束拒绝，
0.234826 秒、strict_result=null、factory_rows=0。原 receipt 为 7973 bytes /
`6fb2a408658c961124ee6e5092ce5079ce63d44613518da131c50f0c55ba40a8`。
新 candidate/runner-v2 把原工具产物放在独立 `/tmp` 目录；产品、原 observer literal、
函数/class/main AST、严格 12-file 集合和 1800s allowance 保持同源。旧 helper/runner/
日志/receipt 保持原样，未改写重跑。

## 首次、同盘重启与独立验收

首次 v2 已实际 PASS：563.906459834 秒，原 strict 12 files、21 events、9 canonical
SuccessReady、post-nine restore/finish；三份 factory 观察保持同一身份与 grant。
owner Process/Thread 都是 slot 8/generation 1，root index 8/role 11；local slot 5/gen 1，
LA kind 17/slot 9/gen 1；ABI15/class1/child1/draft2/staged16，Clock epoch 与 Bound attempt
都为 1。原 first strict receipt 为 18176 bytes /
`4be873c063450a358c47ca6047ca5ea34bafa3adbf74b48bfd1973daf9ffd00c`；外层 receipt 为
13383 / `79df191156076890c7024b34b11cb272f611767394284a4102f07ce7d0a583b4`。
原件在 `/tmp/scriptos-native73-system-current-grant-first-v2-20261011` 和
`target/evidence/native73-current-grant-run-first-v2`，sidecar 在独立本地目录。

同盘 restart-v2 实际 PASS：outer RC0/735.123291875 秒、inputs_stable=true、非超时，
同样取得原 12 files、21 events、九个 canonical SuccessReady 和 post-nine restore/finish。
mandatory parent receipt SHA 为上述 first strict receipt；restart raw before 恰为停止的
first raw after，100663296 bytes / `d3e48ca3f1addf3ed8dfc07e87ed0c16e9bb24d3a8c1501d631ad28a9450b1b6`。
父 12 文件整集保持不变。原 restart strict receipt 为 18312 bytes /
`7b2b64ee6254ac87539441c86576db612f2658e2a099a3e9a8feb2979d64d203`；outer receipt 为
13985 / `90056489f0556be86e718e4f861421f87602fb1c526edbf260097e8e89ccbbd1`。
原件在 `/tmp/scriptos-native73-system-current-grant-restart-v2-20261011` 和
`target/evidence/native73-current-grant-run-restart-v2`。

每次运行的 Ready 前、Success 后和最终 restore 后三份 stable grant 观察均关联同一
current assembler Process/Thread/StartFact、local slot 5、原 SystemIssuer/reservation、
完整 scope/grant/revocation、active ledger 与 exact root receipt。restart 的 owner、
workspace、boot generation、local/object slot 与 scope 仍为上述值；本次 Clock epoch
和 Bound attempt 为 2。每个 incarnation 内身份及 grant 稳定，不把跨 VM 数值变化作为
启动权来源。独立 v226 对 first 双读 758 个物理输入，对 restart 双读 771 个，接受两轮
同源原门及三份观察。first readback 为 298034 bytes /
`b10af99ca6b809ecf15ec917230437e90c6a52e16eaeba2f2c2a9edaa46fd497`；restart readback 为
303556 / `3b85a90cdb07c3f5e07daf456d8e6474288fbf9020796b2080fb444650ac474f`，原件均在
`target/evidence/root-f1-boot-issuer-joint-review-v226`。

v226 的联合有限汇总 `native73-2.1w-joint-acceptance.json` 为 29542 bytes /
`915ce5cfb33b74f620b45a2e575f0255e4ff00c92069498c2a30a60080f1c6bd`，
逐条绑定六组 2.1w 合同和八份独立验收收据；`implementation_accepted` 与
`full_2_1w_complete` 为 true，完整 2.1/F1/F2/M1 为 false。各阶段原报告的当时状态保留。

Clock 观察核 scope/grant 的同 epoch 非零绝对期限以及 Bound.boot_attempt 来源；相对
deadline window 沿已核 machine profile/构造路径证明，不额外读取 Clock bank 或注入 op2。
同一 signed source 的新 VM incarnation 可以重复 numeric generation/epoch；不得写成 +1。
本片关闭 2.1w，不关闭或归档完整 change/M1。

## 保全与磁盘

当前完整 metadata 归档在
`/Users/lordcasser/workspace/scriptos-evidence/f1-approved-boot-system-issuer-20261011-v1/initial-metadata`：
`metadata.tar.gz` 为 3766682 bytes / `3eb8c5865e952102f6bb11ddfd293e33bf7dab9cbb8932fde7f6e98a56a5e0f6`；
`manifest.json` 为 406654 / `c4bf26b3f88aeec2d08c7133d1d9cc4f22c01952b8642b3b39962095db1a0e5b`。
777 个 JSON metadata 成员合计 25748264 bytes，逐成员整文件哈希、JSON、gzip CRC/EOF、
tar 零尾与原件 before/after 全部核验。原归档 receipt 为 977 bytes /
`4defe5b60bef039b3be9bbe2610269ca45392a535da065a3a05802086dfc112a`，位于
`target/evidence/f1-approved-boot-issuer-metadata-archive-v1/receipt.json`。

独立 v226 对 initial archive 全部成员和 14 份 reference-only 原件读回通过；776 个
原 metadata 成员逐字节一致，原件再核稳定。独立保全 receipt 为 328188 bytes /
`f1c8f8f9968edbe1ec39eba168027fc449d18e526782e64fb411bfe6be5cc590`，位于
`target/evidence/root-f1-boot-issuer-joint-review-v226/native73-initial-metadata-retention-readback.json`。

初始归档封存后新增的联合验收与 owned final source/key 收口在独立 `final-metadata`：
四个 JSON 成员合计 139563 bytes；`metadata.tar.gz` 为 41142 bytes /
`b915d1ebe4e1d733fb9b86c31438d3c85000df6b2a2b3b04fe11fc4f30036057`，
`manifest.json` 为 2896 / `78d29296aae1eb8b0c3a9e9515408b3c5d136d0d9db1eff928a5d17c5faca95c`。
同一逐成员/CRC/EOF/零尾门通过，原件与 sealed initial archive 均不变；receipt 为
964 / `b78b2b4c97ac68b9c31add5672850b2a0eebca67b49557b0955400d14a07c0cf`，位于
`target/evidence/f1-approved-boot-issuer-final-metadata-v1/receipt.json`。

完整 compiler layout literal、源码/工具、compiler diagnostic/log、ELF/rlib/raw bodies
不进入外部归档；原完整 type/code 报告仅记录原路径、大小和 SHA，派生 observer type/
normal instruction operand metadata 可以保全。原实际 Native artifacts、debug oracle、
停止 Guest 两盘、receipts 与日志继续留在各自原目录。

owned cleanup-v1 至 v8 在 original/retained 整文件保全后，共删除 22231008949 logical
bytes 的编译缓存，保留 9146 项编译输出与依赖事实。该数不代表物理磁盘回收量；Native69–72
重复使用的 T 缓存只保留各次清理时实际值，原每-call A artifacts 未被替代。当前 Host9、
Native73 与 debug73 缓存均已清理，共享 registry/home、其它任务和用户文档保持原状。
最终 652 源逐文件仍等于 Host9/Native73；owned 临时 ABI15 fixture 签名 key 已删除，
未打开或哈希其 payload。final receipt 为 860 bytes /
`df0bc7c0092fb0d2a3e015670958dc69307ffc3f5ac338418cf18b45bc0e5209`，位于
`target/evidence/f1-approved-boot-issuer-final-record-v1/receipt.json`。
