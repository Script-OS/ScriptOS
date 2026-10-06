# SYSTEM Assembler preparation：固定实现审计

本轮独立复验接受 `07c709786d7932f6fdf67cdbc815981e4c623acf` 的局部输入→ELF→完整工件闭包。发现一项资源说明错误，已在 `cb12baf4125134af13432f8a9c450acb0f967a58` 单独更正：原准备 heap 实际为 3 个 64 KiB allocator 页，折合 48 个 4 KiB MM 页、196608B；原交付说明写成 38 页、155648B。正确的 runtime 没有改动。本轮没有确认需要修改的局部产品缺陷，也没有把局部通过解释为整个 OS 可以登录和运行应用。

审计沿原 OpenSpec B1 2.2/2.3 展开。实现前基线是 `16ce6483cadebdac02f412b80dc8e0b3602f3d5e`，实现提交为 `07c70978`；后续 errata 只改四份文档，五份产品源码与审计输入完全相等。Root 不直接修改产品实现，原 B1 2.2/2.3/2.5、F1/F2/BP3 保持开放。

| 原 task/spec | 已核对的实现与证据 | 当前判断 |
| --- | --- | --- |
| B1 2.2，pre-ELF 输入先于最终 machine/kernel digest | 复用 `M1RawStoreRootBuildProfile`、原源码 emitter 和原 artifact owner。构造器在解析 ELF 前要求 SYSTEM local index8/object35、九项 Raw operation mask511。target include 同一生成源码。 | 局部输入闭合；完整九/四根、唯一 provisioning、两个 kernel 与最终 manifest 尚未交付。 |
| B1 2.2/2.3，实际角色、依赖与受限 grants | 语义 `SystemAssembler` 取 own role41/domain20；Package19、Raw77 进入 Ready。Audit bit2、Raw bit5、Package bit7 得 mask164。原五 handles、两个 Ordinary Bulk、MM v3 路由和 Package source7/Raw source5/MM source1 保留。 | 该 seed 的局部事实正确；不能代签全机实际 grants 或普通 caller 授权。 |
| B1 2.2/2.3，Ready 与 exact ELF/对象对账 | M1 Ready v8 绑定实际消费的 roles 和 Assembler domain/mask；200B 完整 profile 留在只读 ELF metadata。owner 保存完整 profile，getter 全等；Audit role/无关 normal row 即使不改变 Ready，仍被 ELF 和 getter 拒绝。 | 准备输入、target、Ready 和完整工件使用同一 profile；原 C4 v7 golden 与新旧入口互拒通过。 |
| B1 2.3，准备与资源释放 | 原 consumer 恢复 Head、核 Package receipt/range、编码并持久化 BootstrapPreparation，然后 dealloc→Decommit→Release→`is_released`→Ready。临时引用在 `prepare_inputs` 返回时结束。 | 正常局部路径符合原合同；heap 数量须按两种页单位区分。 |
| B1 2.5，seed failure consumer | 本服务前置错误仍走 ReadyFailed/D90，post-Ready 错误走已有退出路径。没有改 PM/kernel 的整代健康解释或未知结果处理。 | 保持未完成；本轮业务测试不代替真实 seed 失败、合法 Wait/Close 和整代回收。 |
| F1/F2/BP3，启动后进入普通 launch/loader | 固定 target Ready 后仍是 sleep/idle。架构要求同一本地 assembler 持有 launch 权，通过普通 StartPrepare/StartCommit 启动 loader/服务；User 还必须有 Identity admission。 | consumer 尚未接通；不能据此宣称登录、shell、`/app`、`/deps` 已运行。 |

输入顺序没有形成新的构建环。公开 fixture 使用 RawStore77/Audit83/Package19/Assembler41，以及九 semantic domains `[90,10,70,20,80,30,50,40,60]`，Package mask7、SystemAssembler mask511、其余七项 mask1。target 从语义 caller 取自己的 role/domain/mask，不把 domain 编号或表序号当 ABI。现有业务模块中仍有 domain-4 历史注释，但实际请求通过 sealed Raw endpoint 和 provider Receive grant 选择域，没有新增客户端 domain selector。非序数 fixture 只证明内部对账，不证明完整机器的九 caller 已获最终授权。

源码依据为 [assembler_root.rs](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/assembler_root.rs:105)、[target Entry](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/assembler.rs:32)、[Ready v8](/Users/lordcasser/workspace/projects/ScriptOS/crates/shared/src/system_boot.rs:1591) 和 [完整 profile 复验](/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/assembler_root.rs:291)。行号来自固定输入；归档中的 `fixed-inputs` 和 `fixed-source-review-ranges.json` 保留实际文本，后续工作树变化不改变这些证据。

准备路径没有把失败当成空 Head。`assembler_preparation::recover` 先核 authenticated store、anchor 与 Head ref，再读取完整 immutable record 并核 raw object identity 和 CatalogBinding；只有已验证的空 Head 返回 `Ok(None)`。旧 record 可以大于当前 Catalog，因此 Entry 按完整 `MAX_BYTES=154660` 分配，不只按当前146B测试 selector 分配。当前 Catalog 重新 Describe/Read，核 action/node 数和每个 revision，再编码、ObjectPut 和 exact Head CAS。session/Head/receipt facts 复制到 caller-owned 值后才开始下一调用，不保留 owner window 引用跨 invocation；未知 put/transport 效果保留给原 D90/recovery。相关固定源码为 [prepare](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/assembler_prepare.rs:64)、[recover](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/assembler_preparation.rs:36)、[raw persist](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/assembler_raw.rs:157)。这是源码与 host 故障语料判断，没有执行 guest 来证明真实 MM/custody 效果。

资源错误已确认并在原 B1 进度中更正。`PAGE` 从 `runtime_native::heap` reexport `mem::PAGE=65536`，`MAX_BYTES.div_ceil(PAGE)=3`；`NativeHeap::new` 将它转换为 `3*(65536/4096)=48` MM 页。`decommit(0,3)` 使用 allocator 页范围，内部转换成同样的48 MM页。原155648B少计40960B。源码 [mem 页几何](/Users/lordcasser/workspace/projects/ScriptOS/crates/mem/src/lib.rs:12)、[reservation 转换](/Users/lordcasser/workspace/projects/ScriptOS/crates/runtime-native/src/heap.rs:62)、[range 转换](/Users/lordcasser/workspace/projects/ScriptOS/crates/runtime-native/src/heap.rs:296)、[Ready 前释放](/Users/lordcasser/workspace/projects/ScriptOS/crates/system-services/src/bin/assembler.rs:187) 一致，故没有为说明错误另加 allocator 或修改正确实现。`assembler-resource-errata-readback.json` 核了 errata parent、四个文档的前后指纹、五个产品文件全等及算术；原 `07` 归档不被重写。

Root 独立运行21条 Cargo 命令：15条 host，63个不同测试全部通过、0失败、0忽略；两次新 RV64 构建 RC0；缺 MM feature、缺 profile、mask255少 CAS、mask1023多 ReleaseObject 四种输入分别返回预期 RC101和对应诊断。13个 focused 用例包括6项原 owner、2项 M1 owner、3项 RootElf 和2项 shared Ready；默认 feature 的 `assembler_` 过滤49项包括3项 Package consumer 测试；最后显式运行原 ignored 双 actual 用例1项。没有将 peer 的完整 packaging165或 shared240/356算成 Root 执行量。

Root 复验脚本最初在 business49全部成功后用了 `startswith("assembler_")` 作为额外 oracle，误拒3个 `package_catalog::tests::...assembler_...` 名称。保存了 initial script、执行日志和失败说明；随后按 Cargo substring filter 修正，并逐项校验14条成功 host receipt/log，继续 cross/actual，没有重跑已通过的62项。基线 Luna QA 的12个旧 oracle 错误也保留：operation 常量有类型标注，helper 不能当 `#[test]`。这些是审计工具历史，不是产品测试失败。

cross 逐字核对固定 `verify-formal-abi.sh` 的原 Assembler recipe：`core,compiler_builtins`、原 linker、PIE/readonly dynamic、无 runtime relocation；未套用 Package 的 alloc/LTO recipe。host stable 与 pinned nightly-2026-07-20 使用独立 target、locked/offline、jobs2/incremental0，移除了继承的 `SCRIPTOS_*` 和跨目标 flags；actual host 测试没有继承 RV64 RUSTFLAGS。

| 实际工件 | C4 | M1 SYSTEM |
| --- | --- | --- |
| ELF bytes | 127968 | 128360 |
| ELF SHA256 | `30630ecf53c47fae7cd28c896c0823c14240fea7f9bafb1c69aa491b18caad91` | `c07940699f2391d314f2387815f837f53260edbd8d73252c0fb5dff5f5864937` |
| Ready | `25da518345a0833234bd2a8024091bb402f25c9253bb695850a5dd653da5ebae` | `b3aced8694378b2c10a096e279b7eb17bb761822dc78b159c387f51acb065719` |
| PackageRevision | `4b956a568d5bcc9f55d32b4ff40aafedfe83d88edc40427bb8863fe74dc72242` | `3bdd3ceabf22f83dc7f390e710c4c358e6ada1a4bf235d261f59babe61321615` |
| role / deps / image object | 11 / 160 / 41 | 41 / 164 / 35 |
| plan / image / mapped bytes | 576 / 86016 / 393216 | 576 / 86016 / 393216 |
| maps / stack / handles / Bulk | 7 / 256KiB / 5 / 2 | 7 / 256KiB / 5 / 2 |
| Catalog / Raw mapping | 3 / 4 | 3 / 4 |

两 ELF 均 OSABI0，五个 LOAD permissions 为 `[5,4,6,6,6]`。text 为76564/76816B，rodata1272/1664B；data零文件内存29048B、Catalog8192B、Raw4096B相同。M1 原 metadata 为200B，`.rodata` section flags50的低三位为ALLOC，唯一包含该符号的 LOAD flags4；完整 wire bytes 与同一 profile 相等，SHA256 `63901d2ffac50f3fb9d4d7ef535a2019f46bcee9b376e658fb85c6afb04fddb4`。该检查不声称两配置加载字节或 whole ELF 全等。新生成 profile、两个 ELF、12个 plan/image/context/handles/provenance/facts 文件共15项，与 peer 固定归档逐字节相等。

393216B是该 plan 的初始 Wired 映射总数，包含256KiB stack/StartupData；额外192KiB临时 Anonymous heap 在 Ready 前释放。guard、页表、其他根与私有 handoff 没有包含在该数值中，完整 generation resident/virtual预算仍须由原 B1/C6/C7验收。actual fixture 的 workspace/gen/identity/charge均1、trust epoch7、公开 SigningKey seed0x96、synthetic NativeBuild/Catalog，仅用于局部 producer；Root protected key访问为0。

输入保全包含476份 Git快照、10775633B，逐字核对210个 peer repository inputs。99份实际 raw `.d` 保留178个 repository依赖 join、860个 external hash-only、2个 Root generated依赖、0个 target-generated输入、0个 unresolved；三份明确 good/bad profile另由 runner完整保留。最后失败编译并不保证每个坏 profile都留下最终 `.d`，不将依赖集合说成完整执行追踪。6个 test/compiler binary仅记录hash；外部缓存/toolchain未保全内容，也没有宣称环境完全hermetic。

固定证据归档 [b1-m1-system-assembler-elf-fixed-20261006.tar.gz](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-system-assembler-elf-fixed-20261006.tar.gz)：3939885B，SHA256 `91bb5b863e1e43aa4b3cfa53b3f9bfc3b112fab321963b26504c5f8cab3647a9`，844 ordinary members/843 indexed payloads/17764380 payload bytes；全部成员逐项回读相等。`payload-manifest.json`不自索引，也不包含外部 report/manifest。删除前先保全并回读中间版本：3939518B、SHA256 `e3de040ef6e8fb40ef7dd3c3c2e9a89ff4b3d0b7a42a852dd21f02e1b136e42a`、843/842/17763497；严格核对1396个自有inode后删除唯一 `/tmp/scriptos-root-b1-m1-system-assembler-elf-review-20261006-07c709786d79`。释放432976769 logical/436674560 allocated bytes，约416MiB，其中 Cargo logical422024952B。加入清理收据后重包得到本处最终摘要；最终版本不被称为删除前版本。

[外部审计清单](/Users/lordcasser/workspace/projects/ScriptOS/openspec/changes/poc-to-target-cutover/evidence/b1-m1-system-assembler-elf-fixed-20261006-manifest.json)联结 fixed输入、原peer归档、Root执行、实际ELF/工件、errata和清理。最终独立QA、publication及goal-progress收据在scratch单独保留，生成于固定归档之后，不声称它们位于本tar内。Root产品修改、protected key访问、foreign target删除均为0；实现方正在编辑的Block/RNG及foreign插件目录未被修改或清理。

未执行完整 formal/QEMU，前序已记录的 PID/裸地址债务仍待单独修复，阈值未提高。当前接受的范围是 SYSTEM preparation seed 的同输入工件闭包。接下来按原 B1审查 SYSTEM九根/normal四根整组 producer、唯一 provisioning、两个 kernel、source lease/grants/Ready与预算，再核 seed failure消费者；之后继续 F1/F2/BP3的普通 launch、登录、shell和应用 namespace/direct deps。整个 OS 审计目标保持 active。
