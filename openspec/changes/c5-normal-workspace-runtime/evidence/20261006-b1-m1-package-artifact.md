# B1 SYSTEM Package 局部制品

本项属于原 B1 2.2/2.3，已完成局部 producer/target 实现和下述验证，未完成完整启动验收。

## 范围与检查合同

复用原 Package artifact owner 与 checked `M1RawStoreRootBuildProfile`，由同一 pre-ELF 输入生成源码、实际 ELF 中的原 200 字节 readonly metadata、Package Ready 和 execution context。M1 Package 仅允许既有三项 RawStore 读操作，固定 SYSTEM local index 7 / image object 31，直接依赖 Audit bit 2 和 RawStore bit 5。Catalog/受信 provenance roster 的 StartupData、五个 handles、一页 Raw Bulk 与 MM 支持的 2 MiB heap 保留原生命周期。

Package Ready v6 绑定实际 Package/Assembler role、RawStore provider role 和 Package domain/mask；未消费的 RawStore caller 不进入此局部 Ready。完整 pre-ELF 输入另由原 artifact owner 保存并在 M1 profile 复验时全等核对：即使 Ready 不变，仅更改 Audit role 或其他 ordinary/normal caller domain/mask 也必须拒绝。ELF metadata 全等门与此复验共同要求同一 checked 输入，不能以局部 Ready 相同替代。

原 C4 v5 入口及新 M1 入口互拒不匹配 ELF/工件。原 Native ABI、RootElf、Catalog caller gate 和 MM authority 保持原约束。本项不提供完整 9/4 machine producer、唯一全机 provisioning、两 kernel/source/handoff、普通 SYSTEM 或 normal grants/transport、seed failure consumer 和 guest 验收；原 2.2、2.3、2.5 保持开放。

## 实际输入与资源

基线为 `09f5ac6e2ef657ae1309ef6ac38522eb6a8b1c6d`。`package_root::tests::m1_package_artifact_binds_checked_profile_and_complete_local_shape` 在明确设置 `SCRIPTOS_M1_PACKAGE_PROFILE_RS_OUTPUT` 时，调用原 `emit_m1_raw_store_root_source` 输出源码。实际 target 通过原 `SCRIPTOS_M1_RAW_STORE_PROFILE_RS` include 同一文件，不从最终 topology/ELF revision 反向构造编译输入。

公开局部 fixture 的实际 roles 为 RawStore77/Audit83/Package19/Assembler41；语义九 caller 的 domains 依次 `[90,10,70,20,80,30,50,40,60]`，Package mask7，其他八项 mask1。它证明非序数 role 与原 typed 输入到 ELF/工件的内部一致，不是完整 QEMU machine policy：完整 producer 仍须与 MM client、driver、Catalog grant、最终 9/4 topology 和唯一 provisioning 对账。尤其这些其他 caller 的 mask 不能充当其最终业务授权。

实际 artifact 使用原 synthetic NativeBuild/provenance fixture、签名 seed0x93、trust epoch7、workspace/generation/identity/charge 均1、stack128KiB，CatalogBinding 为原测试值（146B长度）。不宣称生产受信 roster 已批准编译环境、catalog 内容或这一整代。

| 项 | C4 | M1 |
| --- | --- | --- |
| ELF bytes | 363824 | 363952 |
| ELF SHA256 | `1adb33de28bed83c845dbc6f0c7e6dec0e8fdda27c3d3eaffd444923c999695d` | `8ac329dccd2807b4ceef344348297c7d3d2191181c2f3472fc461f4f7c4fcffa` |
| Ready | `28f5b62b88ab0b0647388c9400e1195177d8e461e707431c0f50c463bc3a4411` | `a9ae842e21e3eb9ea1960f33b007aa63ee8f8e376489ee6ab70f7e50d3f94f6b` |
| PackageRevision | `19f225163f572ce8e94d7ccc27ef588af3c9692410b6005fa707be5caf829483` | `437b51bbe59c8bebb8693d4c06fbef9909b88e04653a0c74ce342733ef39676c` |
| plan / image bytes | 512 / 589824 | 512 / 589824 |
| mappings / mapped bytes | 6 / 724992 | 6 / 724992 |
| role / dependency mask / image object | 8 / 32 / 35 | 19 / 36 / 31 |
| handles / Raw Bulk / Raw mapping | 5 / 1 / 3 | 5 / 1 / 3 |

两个 ELF 均 OSABI0，经过原 NoRelocations/Native RV64 与专用 Raw 零文件页门。四个 LOAD 的虚址/permissions 相同；text 分别253998/254266B、rodata4285/4485B，加载字节不全等；data 文件17904B/内存318208B 相同，Raw4096B零文件页相同。M1 原 metadata 位于唯一只读 LOAD 的 `.rodata`，symbol200B，SHA256 `17a136bf2feae0365695c8a8cfa81d4f8772ea885e9148763295995060967d1c`。

上述 mapped bytes 只计 plan 中的 wired mappings（含128KiB stack与StartupData），不含运行时另外向 MM reserve/commit 的2MiB/512页 heap。未完成整代资源预算与 inventory Frozen 批准，不以局部映射量代替总 resident 预算。

## 验证与修正历史

所有 Cargo 使用 pinned host stable1.98.1、target nightly-2026-07-20、locked/offline、jobs2、incremental0、独立本项 `/tmp` targets。最后的 cross recipe 直接采用原 `crates/boot/verify-formal-abi.sh:73-77`：

```text
-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no
-C lto=fat -C embed-bitcode=yes -C link-arg=-pie -C link-arg=--no-dynamic-linker
-C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none
-C link-arg=-Tcrates/runtime-native/package-linker.ld
cargo build --locked --offline -Z json-target-spec
-Z build-std=core,alloc,compiler_builtins -Z build-std-features=compiler-builtins-mem
-p scriptos-system-services --release --target targets/scriptos-rv64.json --bin scriptos-package
```

C4 features为 `c4-memory-import,package-verification`；M1额外 `m1-boot` 和明确的 checked profile source。archive每条命令 JSON 保留完整 argv/env/cwd/RC，日志保留原错误。

- shared default：240 passed/0 failed；boot-handoff,raw-store-format：355/0。原 C3/C4 Ready aggregate golden通过；新增 Ready检查消费的 roles/domain/mask，并证明无关caller不改变局部Ready。
- 原 Package业务过滤：88/0，另178 filtered；Catalog caller/恢复/Raw读取/MM窗口及分配失败保持原约束。
- 最终 packaging lib：163/0，14 ignored；并不宣称这些 ignored 均执行。
- 显式 `package_root::tests::formal_c4_and_m1_package_elfs_reach_the_complete_producer`：1/0/0。使用两种实际 ELF 生成并导出各自 plan/image/context/handles/provenance/facts；正反构建、readonly metadata、单byte篡改、完整profile漂移、原/新工件互拒通过。
- 最后两 cross 构建均RC0；缺feature/缺profile/多一个read位(mask15)三个负向编译均预期RC101。缺profile伴随未展开 PROFILE 的 E0425，不宣称该项只有一个诊断。
- 7个 scoped rustfmt、两个 OpenSpec strict、git diff检查均RC0。

首轮错误沿用 Entropy recipe，缺 alloc，cross-c4 RC101/E0463。补 alloc 后，未启用原 Package LTO 的两 ELF 编译RC0，但实际 C4 producer 以 `Root(UnsupportedProgramHeader)` 拒绝；其动态表存在原白名单不允许的 relocation tags/GOT，原门未放宽。初版两 ELF/layout保留在 `elfs/initial-no-lto`。恢复原 formal LTO/codegen 后才通过两个实际 producer；前后日志单独保留。初版测试中的 unused mut 已删除，并重新进行最终完整 host 和实际用例；运行时产品/ELF输入未因此更改。

review agent 在 WIP 阶段指出 Ready 等值不能替代完整输入核对；先记录本片检查合同，再由原 artifact 保存既有 profile，并补 Ready 不变的 Audit role/normal row 拒绝。没有新增 profile、注册层、grant 或 runtime authority。最终固定版独立复验由 review agent 后续交付。

## 证据保存

归档保留 baseline/final源代码、三份进度、183份原depfile、210份 repository input快照（6102046B）、958项 external hash-only、4份 depfile实际消费的 generated Rust input、生成源码与坏mask源码、全部18条 Cargo日志/控制参数、两轮实际 ELF、12份最终制品/事实和清理收据。`input-index.json` missing为空；nested临时crate被原test删除前由 watcher保存，relative token的解析依据保存在 `depfile-source-resolution.json`。不宣称 external hash-only内容已完整保存或外部环境可完全复现。

`member-index.json` 使用 `{payloads: {...}}`，逐member记录 bytes/SHA256，不把索引自身列入payload，也不包含本说明或tar本身。清理收据中的 `verified_before_delete_archive` 指加入收据之前验证过的中间归档，最终重新打包后的摘要另列下方。

最终归档 [20261006-b1-m1-package-artifact.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-package-artifact.tar.xz)：1905476B，SHA256 `a6f8fdf9780bc04129f24832161ee818ddc73cb21922b1acadfe3bb7942ce1a0`，509 ordinary file members / 508 indexed payloads，14789244 payload bytes。清理两个本项 Cargo targets 共1591个唯一file inode、810711961 logical bytes / 825204736 allocated bytes（约787MiB），清理后磁盘可用30GiB；未删除其他任务目录。

input-index 的210份 repository快照与8份最终源码对应最终成功验证输入；早期 unused-mut 测试文本的差异与原诊断已记录，不将此前日志冒称为最终源码的执行。最早 core-only 与 no-LTO ELF/recipe失败也分别保留，不以最后RC0覆盖。
