# B1 SYSTEM Entropy：固定提交独立复审

固定实现为 `065d59348c4627c6ce23803adf752ba30cf16a6f`，父提交 `ad942891dcffaa35a6da00cda845175ea213efec`。本片属于原 `c5-normal-workspace-runtime` B1 2.2/2.3 的局部工件迁移，结论为：当前 QEMU SYSTEM Entropy adapter、拒绝门及实际 ELF→完整工件闭环通过独立复审，未确认需追加修复的问题。原 2.2/2.3/2.5 仍未完成，不能据此宣布完整 M1 或登录、shell、应用及 `/app`、`/deps` 可运行。

## Task/spec 到实现逐项核对

| 合同 | 实现与复核 | 结论边界 |
|---|---|---|
| D139 Foundation/WorkspaceSeed | `m1-runtime-composition.md` 的 PM/MM/Audit Foundation 与 SYSTEM Entropy seed 分类、`m1-boot-source-v2.0.md` 的 Audit Ready 后消费 seed 依赖，均保留；B1 2.2/2.3/2.5 未勾选 | 只审构建与局部事实，不代签健康分类、PM 终态消费或 D90 |
| 原 owner 与 machine adapter | `entropy_root.rs` 继续持有不可变 plan/image/context/handles/provenance、Ready 与 source profile；`c3_system_boot.rs:1601` 新入口复用原 producer，返回前执行 M1 revalidation | 无新增 seed profile、注册表、authority 或 Ready 域 |
| 实际角色与固定对象 | QEMU 固定 role 表的 Entropy=7、RNG=5；M1 SYSTEM local index6 的 RootImageBytes 为 `6*4+3=27`，错对象在 ELF 解析前拒绝；getter 再核 plan/image 同一 object | 固定机器局部输入，不授予任意 role 重排或最终 Manifest 批准 |
| 直接启动依赖 | M1 requires Audit bit2 + RNG bit4，mask20；C3/C4 getter 保持 RNG-only mask16，双方工件入口互拒 | 依赖值不是 Runtime Ready 事实；真实 permits/Ready/grants 仍由原 B1 闭合 |
| MM v3 与 Ready | `m1-boot` target 必须同时选择 `c4-memory-import`，传播至 shared/runtime-native；Entropy 仅用 AcquireBulkBufferWindow，复用 C4 MM revision3/op-set 与 `c4_entropy_ready_contract_digest()` | Entropy 的服务 Ready 同值不允许拿 C4 MM 完整 Ready 替代 M1 MM client roster |
| 五 handles 与 publication | 原 ProcessSelf/source/clock/Random provider/MM client 五项逐字段重验，Clock facet 和 Random Endpoint publication 保持原规则；MM revision 负例重算 handles digest | 不产生完整机器实际 grants；未把 syntactic handles 当运行能力 |
| source bulk 与内存 | 一个 WriteTransferred 来源页，exact key/mapping/budget/deadline；DRBG/source 各一页 SystemSecret，control 一页 Ordinary，64KiB SystemSecret stack；额外 writable/alias/权限/尺寸由原门拒绝 | 不扩大 resource/custody authority；全机 freeze、实际 scrub/race 与运行预算未验收 |
| Entry/ELF/provenance | M1 getter核零 argv、NoEnvironment、原 EntryContract、无 provisioning；原 Native ABI、Entropy linker、ELF/security whitelist、PackageRevision/provenance owner 未改 | 原公开 fixture source/build/SigningKey，不能代签唯一 machine approval 或生产 provenance |

固定 Git 逐字节确认 10 项周边合同源码与父提交相同：shared system_boot/memory_service、runtime-native trap/linker、root_elf、system_root_package、QEMU machine adapter、entropy-core，以及两份 Cargo feature manifest。实际 runtime 产品 diff 仅编译门及原等值 QEMU role 常量消费。三份产品文件及三份 OpenSpec 进度投影、两份实现证据构成实现提交的八条变更。

基线盘点最初把 `machines/qemu-virt-m1-profile.rs` 的 role7/mask16 与新 M1 test topology 的 mask20 并列。核对固定 `c3_profile.rs:1201–1206` 后确认前者是 **single-kernel C4** emitter 的历史输出，文件名称不能决定其 profile 归属。inventory 保留 `oracle_correction`，没有据此立产品修复项目。

## Root 实际执行

Root 从固定 Git 导出独占输入与 target，offline/locked、incremental0、jobs2；host 为 stable 1.98.1、stack64MiB，cross 为 nightly-2026-07-20、原 RV64 target 与 Entropy linker。清除继承 SCRIPTOS env、wrappers、encoded flags 与 target override，仅显式设置公开 fixture 输入。全部 argv/env、UTC、exit、stdout/stderr 与实际执行名在归档中。

13 条命令包含 9 条 host 命令、3 次成功 RV64 build、1 次预期拒绝 build。9 个不同 test function 全部 pass，0 fail/ignore：原 C3 完整合同、原 provenance/machine drift、新 M1 完整合同、新 M1 object/依赖/MM/publication 漂移、原 ELF secret/control window、原 Entropy Ready、C4 MM v3 codec、M1 topology，及显式 `--ignored --exact` 的三个真实 ELF complete producer 用例。变体循环不重复计数。预期 RC101 的 stderr 恰好只有目标 compile_error 与一条 `due to 1 previous error` Cargo 收尾，未以其它错误掩盖拒绝门。

实现方归档中的 packaging full 161 passed/13 ignored、原 runtime bin 7 passed 和实际用例1 passed 已读取其日志与输入；Root 没有声称再次执行这两个完整 suite，也未把重叠测试相加。通常 ignored 语料未全部执行。本轮不运行原完整 formal、签名启动或 QEMU。

| profile | Root fresh ELF bytes / SHA-256 | plan / image / mapped bytes |
|---|---|---|
| C3 | 117160 / `3e96b053edf868e4042bae62f61ee7a1ed9fa92b6006f84bf25fa5e31e845dab` | 576 / 86016 / 163840 |
| C4 | 117424 / `ac47034708942442f592bc48745029951169254c134ae093322d9f832fa48c62` | 576 / 86016 / 163840 |
| M1 | 117408 / `84177924d78f80b55e76dedd6451b2ee3b8c5a9c11732599413b490fed40ae43` | 576 / 86016 / 163840 |

三份 ELF OSABI0；独立解析 C4/M1 的五个 PT_LOAD，virtual/file/memory size、flags、alignment 和 file-backed bytes 全部相等：text76930、rodata1276、三个零文件4096-byte RW页。**完整 ELF 不相等**，三份 PackageRevision 不同；C4/M1 仅服务 Ready 相同（`50ca7465749af4b857837e09a0f75010aa0ba9db8f1d37deeff5df871b19fa37`）。实际 image/plan 有七 mappings，各类秘密页与 Ordinary control、source owner index 和 stack 均独立读回。没有由 payload 同值推断 whole ELF 可互换。

Root 3 ELF + 15 二进制工件部件 + 3 facts，共21个文件，与实现方对应成员逐字节相等。实际测试沿原 workspace1/generation1、identity/charge revision1、64KiB stack、object27、公开 SigningKey seed0x80 与合成 provenance/trust epoch7；unit fixture 另用公开 seed0x89。Root 没有访问、hash、重建或轮换本地可信启动私钥。

## 输入、工具纠错与清理

475 个固定选择输入共10,562,350 bytes；183 个 peer 仓库输入逐字节 join 至本次固定 Git。Root 实际保全100份 .d，157个仓库依赖 join、860个外部 hash-only 路径，unresolved0、target-generated0，六项编译器/test binary 只保 hash。选择输入不等于全部被 compiler 读取；外部 cache/toolchain 为构建后 hash 观察，未声明完整 hermetic 快照。Root 未执行 peer full-suite 嵌套生成 crate；该三项生成源只属于 peer 证据，未冒充 Root 编译输入。

Root 首次 archive preflight 沿用了前一 RawStore 的 direct-dict member index 假设，assertion在创建 temp/Cargo 前失败。本片实际 schema 是 `{payloads: dict}`；已保留初版 runner/receipt，再严格按该 schema 读回全部成员并成功运行。此为 Root 工具纠错，无产品失败或依赖放宽。

归档耐久写入且全部 payload 读回后，仅移除 Root 独占 `/tmp/scriptos-root-b1-m1-entropy-elf-review-20261006-065d59348c46`。1391文件/唯一inode，386,260,604 logical bytes、389,959,680 allocated bytes，约372MiB；其中Cargo375,433,984 logical bytes。foreign target删除0、产品修改0、私钥访问0。cleanup receipt记录写入收据前的中间归档；最终归档另含receipt，二者数量/哈希不同是阶段边界。

[Root 固定证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/evidence/b1-m1-entropy-elf-fixed-20261006.tar.gz)为3,241,763 bytes，SHA-256 `6f959e03c142b2be1a5bd898e8b842148de235b9abe8aeaf75707b9abaefeb57`，738普通成员/737 payload，共14,792,025 bytes。member manifest不列自身，外层本文与外层摘要不入tar；后续publication/最终QA读回收据位于审计scratch，不回写这份固定归档。实现方归档为1,237,516 bytes，SHA `f2cdbf8ab761defb2621956057a99119bbc6c2000a580957211059089d875f96`，382/381 payload、9,682,408 bytes，所有成员均核长度/hash及固定输入join。

完整9/4 roots producer、唯一 provisioning、实际两 kernel pair/source/handoff、ordinary/normal issuer与grants、trusted transport、seed failure/D90、全机资源预算、完整正式门和 guest 仍开放。后续沿原 B1 审计 Package 的 caller/domain/Ready 与已固定 pre-ELF Raw profile，然后继续原启动后登录、shell、普通应用及 `/app`/`/deps` 运行链，不新增旁路 owner。
