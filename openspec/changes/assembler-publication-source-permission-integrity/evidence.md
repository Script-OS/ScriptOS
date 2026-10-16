# 2026-10-13 有限 Host 红绿控制

## Inputs

独立副本以 `a01c8102cc292c41fb25ccb87862ab192694785e` 为底，覆盖七份当时 live 输入；完整 SHA-256/长度见本地 `target/evidence/os-review-publication-source-20261013/inputs.json`。旧 selector 文件 SHA-256 为 `8ee77e37bc16bbf11d75c668331979f5ce73a4fb89944ec6b8257bde109a3570`。绿控制只替换该副本中的 `complete_publication_sources` 为 coding 修正，helper SHA-256 为 `70438fd285de175c4225c8a1e96d204ebac5826dbb25d1b78418103ba7977310`；同输入测试和其他源码保持。

## Reproduction

从原 provider1 完整 ELF/manifest/AbiContract fixture 调整 canonical object 顺序及 executable/export 索引，使 NativeElf 为首个合格对象；重新签名 provenance，并通过真实完整 self/profile 与 provenance-set 校验。使用实际 `source_content_binding` 和 `acquire_source_with`，未复制 producer 权限公式。测试私有构造器仅在冻结副本中注入。

运行命令为 `cargo test --locked -p scriptos-system-services --lib --features c4-memory-import,package-verification review_native_first_publication_source_accepts_actual_provider_binding -- --nocapture`。使用 stable 1.99.0，Host `RUST_MIN_STACK=67108864`；缓存隔离在本轮 evidence 中，不使用 coding 的 Cargo cache。

| 控制 | 观察 | 结果 |
|---|---|---|
| 旧 helper | expected=1，实际 producer=5，`Err(Body)` | RC101，1 failed |
| 修正 helper | expected=5，实际 producer=5，取得 Source handle | RC0，1 passed |
| 修正副本完整 services lib | 原 416 项与注入的定向测试 | RC0，417 passed，0 ignored |

原始日志 `repro-v1.log`、`repro-v2.log`、`services-green-full.log` 与各命令/退出状态 JSON 分别保全；失败未计入通过数。

## Limitations

publication、Source handle 与 IPC 为 fixture；虽然包内容与签名检查及两端消费函数真实执行，本控制未执行实际 Package winner/Ref、kernel Source transfer、HS retirement/ACK、Native ELF 预算或 Guest。完整 [2.1y.3a](../c5-native-application-launch/tasks.md)及 ordinary Start 保持开放。正式回归和当前共享源码的额外结果后续分别回填，不用本轮冻结快照代签更新后的输入。


## Current Source Review

另一次原样源码快照（无注入 review 测试）保存为 `current-inputs.json`，与红绿控制分开。执行 `cargo test --locked --lib`：services 使用 `c4-memory-import,package-verification`，shared 使用 `c4-memory-import`，sos-kernel 使用 `formal-m1`；stable 1.99.0 / x86_64 / Host 64 MiB test-thread stack。

| 套件 | 结果 |
|---|---|
| system-services | RC0，416 passed |
| shared（含新 VFS codec） | RC0，378 passed |
| sos-kernel | RC0，1352 passed，5 ignored |

共 2146 次通过、5 ignored；不与注入版417项加称唯一测试数。各 `current-*.log/json` 独立保全。其后 coding 新增正式 Native-first 回归，属于下一份输入，不能借用此表代签。

静态扩散核对：原 `CollectedLaunch.sources` 追加 coverage 后仍独立保存 `plan.projection()`；原 Entry 对每项 Acquire→完整 Observation Eq→全部 READ/hash→retain，没有从权限位推导 code member、地址或普通 AS/PTE。kernel CacheResident 的 execute bit 表达 backing 上限，Source grant 本身仍为 READ。此结论限于现有消费者；普通 MM transfer/Prepared 路径尚未交付，不关闭原3a。现有 AbiContract fixture 的 READ 断言保持正确，缺失项是 Native-first 分支。

## Native Attempt

固定 `current-inputs.json` 的实际生产源码，复制 coding 本轮生成的 SYSTEM assembler profile（SHA及原路径见 `native/build-request.json`），独立执行 nightly-2026-07-20、custom ScriptOS RV64、M1/C4/package-verification、原 assembler linker、fat LTO 和原 stack-sizes/codegen 合同，实际 ELF build RC0。不是 none-elf 或库 check。

从原 `verify-formal-abi.sh` 原样提取 VU ELF shape/call-depth 函数及 BLAKE3 前置，执行同一 ELF 的原门：VU shape通过；131072-byte static call-depth 链 RC1，原因是 `formal-native-sort-bounds.py` 拒绝变化后的 `crates/shared/src/lib.rs` 全文件 pin。该文件本批新增 `pub mod vfs_revision`；需要审计模块/type/call closure后重审 pin并复跑，不能直接替换hash放行。失败说明证明输入已漂移，尚未得出实际栈超预算的结论。

脚本准备首次因 nightly 不带 llvm-readelf alias 停止，未执行门；第二次仅在本轮目录建立指向实际 llvm-readobj 的别名。门请求、ELF摘要、函数摘要及退出状态见 `native/gate-scope.json`、`gate-receipt.json`、`gate.log`。该门只尝试原128KiB静态上限，没有通过完整 approved machine/SP投影，也未执行 Guest；1.4继续开放，已通知coding。

## 2026-10-13 Independent Follow-up

本次重新冻结当前源码，1936份文件的SHA-256/长度保存在
`target/evidence/os-review-followup-20261013/inputs.json`，Git基点仍为
`a01c8102cc292c41fb25ccb87862ab192694785e`。本表不沿用旧成功结果：
旧正式回归尝试 `formal-regression-full.json` 为RC101，原因是测试调用
`package_raw::tests` 时模块仍私有（E0603）；当前正式测试模块可见性已修正。

| 门 | 当前冻结输入结果 |
| --- | --- |
| `cargo +stable test --locked --offline -p scriptos-system-services --lib --features c4-memory-import,package-verification` | RC0，417 passed / 0 failed / 0 ignored，含正式Native-first匹配及权限漂移拒绝回归。 |
| `cargo +stable test --locked --offline -p shared --doc vfs_revision` | RC0，2 passed；只读视图正向编译与字段修改compile-fail。 |
| `python3 -B crates/boot/test-formal-native-sort-bounds.py` | RC0，10 passed。 |
| 同源SYSTEM assembler实际Native ELF | 原nightly-2026-07-20/custom target/fat LTO/linker/stack-sizes参数，build RC0；原VU形状门及131072-byte静态调用深度门RC0，`OK _start 119776`。 |

Host环境为stable 1.99.0、x86_64、64MiB test-thread stack；不改变目标OS栈。
逐个核对更新后checker保护的仓内源码指纹，全部匹配；相对于Git基点只有
`shared/lib.rs`的模块注册与新`vfs_revision.rs`改变。新codec无排序或递归，
原sort分类/计数/下降公式/unknown拒绝不变。Native使用原SYSTEM assembler profile
（SHA-256 `1ec107e37e7b00cc8c663afca946bacab8042ade780c094ec88edc2155afd9b6`），
原shape/call-depth函数原样提取；完整命令、返回码与输出见本run的
`services.json/log`、`vfs-doc.json/log`、`sort-bounds.json/log`、`pin-review.json`
及`native/build.json`、`native/gate.json/log`。

正式回归实际调用Package binding与Assembler acquisition并核expected/provider全等，
失败回复清理同一调用页；publication与IPC handle仍为fixture。代码成员仍来自
checked LoadPlan，coverage追加只增加Source列表，不增加projection/mapping。
普通MM完整transfer/独立checker尚未交付，不据此证明其未来消费者行为。
本次通过的是SYSTEM assembler原128KiB静态门；完整approved machine/SP预算、
所有root联合门和Guest/ordinary Start由coding继续执行，task 1.4及完整3a保持开放。

本轮收口：两项OpenSpec strict、`git diff --check`与本轮相对链接检查通过；
测试后Cargo/crates/machines/targets输入与冻结manifest无漂移。已删除本轮专属
Host/Native编译缓存，保留源码快照、输入SHA、命令、失败/成功日志和实际ELF
（`target/evidence/os-review-followup-20261013/native/scriptos-assembler.elf`）；
清理收据在同run的`cleanup.json`，未清理coding或其他run的资源。

## Complete Native Stack/SP Follow-up

随后独立核对coding的`/tmp/scriptos-m1-20261013-native-candidate-v2`完整producer：
20次构建/生成调用均RC0；671份编译输入与冻结checkout一致，731项保留输入、
include、dep-info、ELF、source/raw及proof事实逐项匹配。该独立test generation
使用自建密钥对应的公开test trust roster；主工作树roster未改变。

在新输出`/tmp/scriptos-os-review-native-proof-20261013`实际重跑原
`verify-formal-m1-native-stacks.py`，RC0、inputs_stable、SYSTEM9/NORMAL4共13根
全部通过原Native形状/调用深度及canonical最低SP投影，未提高预算。SYSTEM
assembler为119776/131072B，NORMAL assembler为119376/131072B；最小余量是
Package的127712/130800B（3088B）。完整13根数字见
`target/evidence/os-review-machine-20261013/review-receipt-v2.json`；原命令、独立日志
与731项逐件比对同目录保存，支持关闭本项有限修正的1.4。

首版review checker误将可被后续NORMAL构建覆盖的Cargo target临时同名产物
当作保留工件，报告3项不匹配；该失败收据保留。按原producer立即保留的各侧
ELF与其compiler receipt全等比对后通过，不归因为产品缺陷、不覆盖原记录。

本结论只属于本份Native17/C5冻结输入。后续ordinary MM源码已开始变化，
不借用本次结果代签新ABI/MM heap/creator接线；kernel/HS其他预算、运行时压力、
固件平台门、Guest和普通Start仍独立开放。producer的`runtime_admission`为false。
