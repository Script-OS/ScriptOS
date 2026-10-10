# B1 M1 RawStore 编译与工件闭包：固定输入独立审计

本轮独立签收原 B1 2.2/2.3 中的 M1 RawStore 局部编译与完整工件片。固定产品提交为 `e7b7589a299043d72197dc4cd2adac8f31e20bc1`，前驱为 `a91ac252734e0a4387bc19a36915267ad7304705`。Root 从固定 Git 输入重新生成源码、重建 C3/C4/M1 三种实际 RV64 ELF，并显式运行原两项真实 ELF 工件测试；31 个不同 test function 通过，3 个 ELF 和 15 个工件部件全部与实现方归档逐字节相等。本片没有剩余确认待改的问题。

B1 2.2/2.3/2.5 仍开放。本结论不覆盖完整机器 provisioning、九/四根启动、实际 MM/grants/transport、seed failure 或 guest；也不证明 OS 已能登录、进入 shell、运行 `/app` 和 `/deps`。这些仍须按原 task 和 spec 接线及验收，不另起重复项目。

## 逐项核对原任务和规格

依据 [原 B1 tasks](../../c5-normal-workspace-runtime/tasks.md)、[implementation-plan](../../c5-normal-workspace-runtime/implementation-plan.md)、D139、M1 runtime composition、M1 source v2.0，以及 persistent RawStore 规格。本轮只核对同一原任务中的 producer/consumer 接点，不改产品实现或调高 formal 基线。

| 原任务 / 合同 | 固定实现和本轮核对 | 当前结论 |
|---|---|---|
| B1 2.2，无环 pre-ELF 输入 | `M1RawStoreRootBuildProfile` 保存原 checked 九 caller policy 与实际 RawStore/Audit/Package/Assembler 四 role；构造器拒绝零和重复 role。provider 域按真实 domain 排序，boot 三行按真实 role 排序，语义 caller 与 domain/mask 配对。 | 局部输入成立；没有 final kernel 摘要依赖或第二张 domain 注册表。 |
| B1 2.2，实际 target 编译 | 原 `m1-boot` 分支必需 include 生成 PROFILE，并要求 `c4-memory-import`；同一 PROFILE 派生两处 self-role guard、boot3/provider9、9 槽/576 页 staging、Ready 与 ELF metadata。Root 实际编译该配置。 | target 接点和本片实际 ELF 成立；不是普通调用者授权。 |
| B1 2.2，Ready / 原完整工件 owner | M1 Ready v6 复用原 common preimage 的新域结果，再绑定自身 role 和九行 caller/domain/mask；原 package/artifact owner 验证同输入并产生 plan/image/context/handles/provenance。SYSTEM-local RawStore index5/object23、Audit+Block 依赖、五 handles、两一页 Bulk 明确。 | Ready、精确容量和完整工件局部闭包成立；index5 不是 role ID，fixture self-role 为 77。 |
| B1 2.2，实际 ELF 与批准输入一致 | 唯一 symbol 大小 200，位于 ALLOC 且无 WRITE/EXEC 的 `.rodata`，唯一覆盖的 file-backed PT_LOAD flags 为 4，全部 200 字节精确匹配 typed profile。 | 编译值的可检查数据关系成立；metadata 不独立批准代码。Native source/provenance 仍是原批准边界。 |
| B1 2.2，后置 topology 对账 | 原 `c3_profile` 从同一 profile 发出 typed source；后置 checker 从 checked 完整 9/4 topology 重发并逐字节比较。生成源码测试实际编译执行，Root 随后用同份输出编译 M1。 | 数据对账成立；完整 topology fixture 不等于真实 13 根工件或全机签名。 |
| B1 2.3，owner/state/Receive | stream 仍由唯一 RawStore owner 持有；provider9 用于业务状态，boot3 用于原 Receive 授权。13 个既选状态/授权/Ready 发布函数体与前驱逐字节相等，`raw_store_service.rs` 整文件未变。 | 此片保持原状态和 boot 授权主体；其余 ordinary/normal caller 的 issuer/grants/transport 未交付。 |
| B1 2.2/2.3，完整机器闭包 | 固定调用点盘点中，source emitter/checker 和 M1 artifact builder 的新入口尚用于本片测试与后置重发；未接完整生产 orchestration。 | 唯一 provisioning、实际 role/MM clients/grants、资源 freeze、两 kernel/source/handoff 与 guest 保持开放。 |
| B1 2.5，seed failure consumer | 本片未修改 kernel 健康分类、PM 终态观察、合法 Wait/Close 或 D90 回收。 | 保持开放，不用 RawStore 工件通过替代 failure consumer。 |

非序数 roles `77/83/19/41` 与九个非单调 domains `90/10/70/30/50/20/80/40/60` 用于证明编译值/工件配对，mask18 来自原 ReadObjectRange/BeginObjectPut 集合。它们不证明任意 role 已被完整 MM client/grant/kernel consumer 接受。固定源码调用点盘点是有范围的直接引用核查，不是全仓完整调用图。

## Root 独立执行与输入闭包

Root 的 runner 冻结 477 个选定 Git 文件，共 10,803,436 bytes，记录 mode/blob/长度/SHA 并在每个命令前后核对。包括原 shared/packaging/Native owner、实际路径依赖、workspace metadata、target/linker 和原合同。实现方归档的 187 个仓库输入分别与本提交 Git blob 对账；全部相等。Atlas 既有索引对新符号返回零，不能用作实现缺失证据；本轮以固定 Git 源码与工件为准。

13 个 host test 命令与 3 个实际 cross build，共 16 个命令均 RC0。host 使用 stable 1.98.1、locked/offline、自有 target、incremental0、jobs2 和 64MiB test stack；cross 使用 pinned nightly-2026-07-20、原 `scriptos-rv64.json`、原 RawStore linker 与原 codegen flags。继承的 SCRIPTOS 变量、encoded rustflags、target override 与 Rust wrappers 清除；只有本片测试/编译需要的显式 fixture 输入被重新设置。Root 没有读取受保护启动私钥。

| Root 实际执行 | 不同 test function 数 / 结果 |
|---|---|
| 原 topology/boot 投影、canonical 九 caller、provider 域投影 | 3 / 全部通过 |
| 新 checked root profile、200B metadata、M1 Ready | 3 / 全部通过 |
| 原 raw-store-service 筛选 suite，含九槽、constructor、身份门及 stream/replay/abort/scrub | 19 / 全部通过 |
| 原 C4 provider policy 与原 boot Ready policy | 2 / 全部通过 |
| emitted source 编译执行回读及后置 reconciliation | 2 / 全部通过 |
| 原 C3/C4 与新 M1 actual ELF artifact tests，显式 `--ignored --exact` | 2 / 全部通过 |
| C3/C4/M1 原 target/linker 实际 ELF 重建 | 3 个 build / 全部 RC0，不算 test function |

合计 **31 个不同 test function，0 failed，0 ignored**。这是选定范围的执行数；两项通常 ignored 的本片 ELF test 被显式执行，其他 ignored test 没有因此全部执行。200 个 metadata 字节变体、四 role 和九 domain/九 mask 的循环断言，仍分别属于原单项测试，不膨胀用例数。实现方的完整 shared 默认240/runtime354、packaging159/12 ignored 是其归档日志读回，不伪称 Root 重跑完整 suites，也不把重叠配置相加。

源码 roundtrip 的 nested Cargo crate 会在测试内删除。Root 用独占 TMPDIR 和只捕获自有生成根下文件的 rustc wrapper，在原 cleanup 前保全实际 `main.rs`、Cargo.toml、Cargo.lock；三个不同逻辑文件；wrapper 记录47次 compiler invocation，含该命令的外层构建、nested调用与版本探测，不是47次生成源码编译或测试。nested main 的前缀逐字节等于 emitter 输出；输出 **3009 bytes，SHA `ebbce3b105a84805fbaac947982ffeeef327a2fed20bdcd0bd0a1f3cc8e5221a`**，随后作为 M1 cross build 的显式 include，编译前后哈希不变，且等于实现方的 include。nested host 可执行文件与 RV64 ELF 是不同产物，本片用同一输出 source 将两条验收路径连接起来。

Root 另保全 101 份 raw depfile：157 个固定仓库依赖路径与快照相等，nested main 和 emitted include 两个生成依赖有保全，860 个 external 路径仅作构建后哈希观察，unresolved=0；7 个测试/编译器二进制只留长度与哈希。外部 toolchain/cache 没有全部快照，不声称完全 hermetic；477 个选定输入也不全都声称被编译器读取。

## 实际 ELF、工件与资源

三种 ELF 是本轮固定源码重新构建的结果；下列全部 ELF 和各五份完整工件的字节都与实现归档一致，共 **18 个部件**。Root 另直接读取 ELF header、section/symbol/segment 和 metadata，确认 SysV OSABI0、M1 唯一 200B symbol、readonly/NX load、实际四 roles/九 rows 与 0/256/576 staging bounds；原 host test 核对 mapping、Secret scratch、Ready 与拒绝路径。

| profile | ELF bytes / SHA-256 | plan / image / whole mapped bytes | staging |
|---|---|---|---|
| C3 | 519120 / `7228ea23688c19f67838e64121c8d5249c25beee16ac9cc243859551033a98da` | 640 / 753664 / 1458176 | 0 页 |
| C4 | 604344 / `88ab45bbf22841ec720d0dfc223d511a7391c12265df4b69b295d8fcc61d64f4` | 640 / 823296 / 2576384 | 256 页 |
| M1 | 605192 / `1a222eef3f5d55fc851a3d54e86c2d23ea08733cc8f1a55d831c2c7ce126a0c3` | 640 / 823296 / 3891200 | 576 页 |

M1 eight mappings，Secret scratch **2,535,424 bytes**，stack **524,288 bytes**；staging 是该 zero-file-byte Secret scratch 的精确 tail。whole mapped 比 C4 增加 **1,314,816 bytes / 321 页**，staging 只增加 320 页，因此正式资源审核必须用完整 mappings，不只乘 staging 页数。M1 Ready 为 `0427dae349a6e441a983bb6f17e3e340aa0655a6343cecdc10b30184ce3cc589`。

部署仍是原 workspace9/generation7、测试 revision 值及公开 SigningKey seed0x7d，provenance 使用原合成 source/build/identity 记录。这证明本 fixture 同输入到工件的一致性，不能充当唯一机器批准、九域正式资源 freeze 或 guest 签收。C3/C4 当前 ELF whole SHA 与上轮 bb6 构建不同；原 3 个 Ready wrapper/helper 函数体与前驱完全相等，0/256 页、grants 与原工件合同复验通过，不宣称跨产品提交的二进制等价。

## 失败分类与修正读回

实现归档明确保留初次失败；Root 没有用最终成功掩盖它们：

- 首轮新测试的 EntryContractId import 与 mapping 字段名错误造成 E0432/E0609；保全初始测试源码及日志。修正测试引用，不更改生产 ABI。
- 首次 actual M1 的 `.rodata` flags 带 ALLOC/MERGE/STRINGS/GNU_RETAIN，原新检查要求恰等于2而误拒绝。`logs/actual-raw-elfs` RC101，1 passed/1 failed，错误是 `InvalidRawStoreBuildProfile`。最终检查 ALLOC 且无 WRITE/EXEC，保留唯一 symbol/200B、唯一 PT_LOAD flags4 和逐字节核对，权限负例通过。
- 随后 `#[used]` 产生 GNU_RETAIN，使该 LLD 输出 OSABI3；原 Native ABI gate 拒绝 `UnsupportedElfFlags`，同样1/1失败。最终用 `#[no_mangle] pub static` 与原 linker KEEP 保留 metadata，输出 OSABI0；原 ABI whitelist/parser 未放宽，OSABI3 负例仍拒绝。归档保留共同的 `#[used]` target 源码、失败 ELF、初版过严 checker 与两段失败日志；最终两用例2/0也保留。

Root 也记录自己的工具预检错误：最初沿用旧归档的 `archive-manifest.json` 文件名，实际本归档使用 `member-index.json`；初次函数提取器漏识别带泛型的 `prepare_commit`，产生一条假失败。两者分别保全、按实际 schema/signature 纠正后复核为零失败，不算产品失败或 Cargo 失败。Root 16 个正式固定输入执行没有失败。

## 证据与清理

实现方 [固定归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-raw-store-profile.tar.xz) **1,454,772 bytes**，SHA `a1ca6458a181faf3d391e2732c29c714ad6ad80a5dea4ef16a3df33e8cc83781`；401 个普通成员 / 400 个 indexed payload，共14,572,401 bytes。Root 逐项检查成员、长度/哈希、无重复/路径穿越，并与固定 Git 输入对账。实现方已清理自有993文件、425,091,126 logical bytes / 437,825,536 allocated bytes 的编译残留。

Root [审计归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-m1-raw-elf-fixed-20261006.tar.gz) **5,071,737 bytes**，SHA `a8756352e0887ec0f0090d42c04e828ac0fa1ea55020ec70d99de363c87f3eca`；817 个成员 / 816 个 payload，共21,030,132 bytes。payload 清单不列入自身；外层报告和 manifest 不入归档，避免自引用。含固定源码、执行 argv/env/原日志、生成输入/实际 compiler argv、三 ELF、15 工件、depfile、固定合同读回、初次工具错误和清理收据，全部 payload 读回相等。

保全后仅删除 Root 独占 `/tmp/scriptos-root-b1-m1-raw-elf-review-20261006-e7b7589a2990`：1413 文件 / 1413 唯一 inode，414,572,831 logical bytes / 418,316,288 allocated bytes，其中 Cargo logical bytes401,361,138。清理前后身份与长度核对，受保护 key 访问0、foreign target 删除0。Root 产品编辑0、formal/QEMU命令0。全 OS 审计保持推进；后续仍按原 B1 与 F1/F2/BP3/Terminal/G1–G3/F3–F5 的未完成消费者链处理，不将本片签收扩张为登录、shell 或应用运行的结论。
