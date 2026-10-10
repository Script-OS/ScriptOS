# B1 SYSTEM 九根组合制品

本片交付原 B1 2.2 的 SYSTEM 九根 offline producer。输入从同一 pre-kernel provisioning 到九份实际 ELF、九组完整 artifact 和本地 typed source；完整双 VM producer 尚待 NORMAL 四根、两 kernel、最终 source/handoff 与资源闭合。原 2.2/2.3/2.5、F1/F2/BP3 保持开放。

## 组合边界

`m1_system_boot` 组合原 PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler owners，只新增一个保存既有 artifact 的 owned value；没有新 policy、registry、runtime owner 或批准缓存。九个原 getter 每次重验完整对象；组合固定 actual roles `[1,2,3,4,5,6,7,8,11]`，local objects `[3,7,11,15,19,23,27,31,35]`，依赖 masks `[0,1,2,4,4,12,20,36,164]`。

ELF 解析前检查九个 image object、非零且同组 workspace/generation、非零 identity/charge revision、相同且非零 provenance epoch。MM runtime client 与两 driver 的既有 QEMU 合同要求 RawStore6/Audit3/Package8/Assembler11；Package 精确三读 mask7、Assembler精确九项 preparation mask511。这里拒绝合法但属于 standalone fixture 的其他实际 roles，避免将其误接到固定 MM/driver 表。

RawStore/Package/Assembler 都消费同一原 `M1RawStoreRootBuildProfile`；各自原 metadata 检查与 getter 全等门复验完整输入。Package 与 Assembler 的 StartupData CatalogBinding 必须相等。调用者独立给出 trusted-key roster；组合将 Package 内嵌 roster/epoch 与它逐字节比较（严格 key_id 排序），再对九份 canonical detached provenance 按重新取得的 PackageRevision 验签。最终 Manifest 仍须再次消费同一 roster/epoch，并完成 boot/provenance key role collision 等批准。构造器的 signer 不选择机器信任批准。

`root_profiles()` 输出原九项事实，`root_objects()` 输出原 plan/context/handles/image 顺序，另保留九份 detached attestations。调用者必须显式加入 memory policy 并经原 `M1WorkspaceBootPolicyProfile::check_local_roots`，才能调用原 pre-kernel source emitter。组合不推断 memory budget、kernel revision 或完整机器授权。

## Block/RNG

两 root 的 actual role4/5、local index3/4、object15/19、Audit依赖4、五 handles、MM v3、单个两页 DriverPrivateBounce DMA 和 Ready 在 M1 与 C4 相同，因此直接复用原 C4 owner/getter。新增 target 编译门拒绝 `m1-boot` 缺 `c4-memory-import`。没有新增 Ready 域或 M1 driver wrapper。

Block 的 DMA mapping 和 stack 为 SystemSecret，direction Bidirectional；RNG 的 mapping 为 Ordinary，direction DeviceWrites。DriverPrivateBounce 是 DMA 用途，不是 memory security class。两者没有 Bulk profile；RawStore/Entropy/Package/Assembler 的 Bulk 仍沿各自原 owner 合同。

## 实际输入与资源

开始基线 `cb12baf4125134af13432f8a9c450acb0f967a58`。review 固定上一片后允许本片编辑；独立 Assembler 审计随后发布为 `4ae4646c7ae9f2424fe1e7bd3c8a9d33f8da46cc`，本片基于该提交发布。

公开 fixture：九 semantic caller domains `[90,10,70,20,80,30,50,40,60]`；Package7、Assembler511、其他七行mask1；RawStore/Audit/Package/Assembler实际roles6/3/8/11。各 root workspace/gen/identity/charge均1，Catalog146B，trust epoch7、公开 signing seed0xA5、synthetic NativeBuild/provenance。它们证明同一明确输入到实际工件的内部一致，尚未由唯一机器 provisioning/生产 trust policy 批准。

原 emitter 生成 `system-raw-profile.rs`，三个 target include 同一文件；九份 ELF 均 OSABI0，通过原 RootElf/Native ABI/NoRelocations 门。RawStore/Package/Assembler 的200B metadata均位于唯一 readonly LOAD，SHA256 相同：`64740f2452dcc689fe6bac4eeb83abc4a44f57f51eedc19996ec8edf742f2877`。每份 ELF 的完整 SHA256、LOAD、linker symbol 和 metadata rows 见归档 `elf-layout-facts.json`。

| root | role / object | plan / image B | stack B | mapped B | SystemSecret B |
| --- | --- | --- | --- | --- | --- |
| PM | 1 / 3 | 384 / 32768 | 65536 | 98304 | 0 |
| MM | 2 / 7 | 448 / 634880 | 131072 | 765952 | 0 |
| Audit | 3 / 11 | 448 / 32768 | 65536 | 1441792 | 0 |
| Block | 4 / 15 | 512 / 57344 | 65536 | 135168 | 73728 |
| RNG | 5 / 19 | 512 / 49152 | 65536 | 126976 | 0 |
| RawStore | 6 / 23 | 640 / 823296 | 524288 | 3891200 | 3067904 |
| Entropy | 7 / 27 | 576 / 86016 | 65536 | 163840 | 73728 |
| Package | 8 / 31 | 512 / 589824 | 131072 | 724992 | 0 |
| Assembler | 11 / 35 | 576 / 86016 | 262144 | 393216 | 0 |

静态 mapped 共7741440B（1890个4KiB页），其中 SystemSecret3215360B（785页），包含原 Wired mapping、stack与StartupData。RawStore原staging为576个4KiB页，两driver DMA各2页；它们已包含在 mapped 中，不能再加一次。

mapped 不含 guards、页表、kernel、HiveBase、私有 handoff 或动态 heap。Package 持续 verifier heap 为32个64KiB allocator页，向MM申请512个4KiB页（2097152B/2MiB）；Assembler临时heap为3个64KiB allocator页、48个4KiB MM页（196608B/192KiB），Ready前释放。本片无新 heap 生命周期。九根额外资源及两 VM 的最终 resident/virtual freeze、实际 reservation/commit、DMA resident capacity仍待完整 producer验收。

本地 source 正例显式使用合成 memory fixture：每根virtual/preserve/resident为1024/512/256页，workspace16384/8192/4096页，四种 reserves各128页；kernel object37、stack65536B、page table262144B与原SYSTEM placement。它只证明结构投影，不是物理预算批准或实际 kernel ELF。

RawStore 的实际 Wired mapped 已有950个4KiB页，超过此形状 fixture 的256页 resident ceiling；因此这份 source 不能用于运行预算或通过完整资源预检。typed emitter 的结构接受不等于 resident admission，最终预算必须按原 B1 2.3 从实际 mappings、运行 reservation/commit 与整代资源重新核定。

## 验证与修正

所有 Cargo 使用 pinned stable1.98.1 / nightly-2026-07-20，offline、jobs2、incremental0及本片独立 `/tmp` target。仓库构建使用 `--locked`；新的独立 typed-roundtrip manifest先offline生成自身lock，再locked运行。未改仓库Cargo.lock。

九 RV64 ELF 采用原 `crates/boot/verify-formal-abi.sh` 各自 linker/codegen recipe：PM/MM普通linker，Audit专用audit-linker，Block/RNG driver-linker，RawStore/Entropy/Package/Assembler各自原linker。features为`m1-boot,c4-memory-import`；Package额外`package-verification`、build-std alloc及原fat LTO/embed-bitcode。未放宽原ABI/relocation门。

- packaging完整：166 passed、0 failed、16 ignored；不宣称所有ignored执行。
- 新前置unit显式1 passed：九项object/deployment/epoch及Raw实际roles/精确mask漂移在空ELF前拒绝。
- actual九根显式1 passed、0 ignored：所有9ELF到45 binary parts（9×plan/context/handles/image/provenance）与9facts；同profile三metadata、driver Ready/DMA/class、完整profile漂移、C3/C4 Raw ELF、C4 MM artifact、错driver、两侧Catalog不一致、未知index8 signer及排序后外扩trusted roster拒绝。
- 原typed source编译并运行：核对九roles/deps、36个原object digest、九PackageRevision/Ready、显式memory及pre-kernel参数，全部一致。
- 七条成功cross命令构建九ELF；Block/RNG缺MMfeature各specific RC101。scoped rustfmt、两个OpenSpec strict及diff检查RC0。

18条Cargo控制保留全部结果：首次库check的E0308/missing import、首次unit E0284数组长度推断错误，以及首次Audit误用普通linker的spool undefined symbol，均为RC101。分别修库错误、显式9行类型和恢复原Audit linker，最终重编译/实际测试通过。最早库失败时的源码文本未单独截取；归档保留日志与后续源码，不能把后续快照冒称首错输入。初版roster测试曾错误地把一致two-key构造当负例，执行前已改为原single-key artifact在排序two-key外部roster下复验；最终完整与actual均编译同一最终文本。未扩大修复原 warnings。

没有运行完整formal/QEMU或普通调用者/seed失败场景。NORMAL fourth root、F1 loader/LaunchAuthority/PM/Identity consumer、跨VM transport、九ordinary/normal caller grants、两kernel/source/handoff与guest仍待共同交付。

## 证据与清理

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-nine-artifacts.tar.xz)1858248B，SHA256 `80e0d04b9dcbb0706b42d7c94854751069892bd7f0ba0fc2738c4a60fcf4a7b5`，711 ordinary file members / 710 indexed payloads，17320495 payload bytes。`member-index.json`逐项记录bytes/SHA256，排除自身、外部本说明及tar。

保留5源码、3progress、201 repository input快照（6138742B）、337 depfiles、958 external hash-only、41 generated输入、good profile、本地source/typed-roundtrip、18Cargo控制/日志、9ELF、45 binary parts及9facts、资源事实和只读代码QA。missing为空；nested test临时源码在删除前由watcher保存并按原depfile/token/时间解引用。external内容仅摘要，不宣称环境hermetic。

先归档全成员回读，再仅删除本片两自有Cargo target：2568 unique file inodes，1240753329 logical /1260191744 allocated bytes（约1.17GiB），磁盘可用29GiB。清理收据加入后重新打包，receipt的删除前archive与本处最终archive摘要分别保存。未删除review目录、protected key或foreign插件目录。
