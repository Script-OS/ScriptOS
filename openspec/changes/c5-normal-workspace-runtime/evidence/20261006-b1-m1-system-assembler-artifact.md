# B1 SYSTEM Assembler preparation 局部制品

本片属于原 B1 2.2/2.3，只闭合 SYSTEM preparation seed 的 pre-ELF 输入、实际 ELF 和完整工件。原 2.2/2.3/2.5 与 F1/F2/BP3 保持开放。

## 实现合同

原 `AssemblerRootArtifact` owner 复用已检查的 `M1RawStoreRootBuildProfile`，增加 SYSTEM 构建/复验入口，保存完整原 profile 并要求 getter 全等。M1 固定 local index8/image object35，依赖 Audit bit2、RawStore bit5、Package bit7（mask164）；在 ELF 解析前要求精确九项既有 Raw operation mask511，排除 ReleaseObject。未新增 profile、注册表或 runtime authority。

Ready v8 使用独立 SYSTEM 域，复用原五 handles、两 Bulk、MM v3/Package/Raw 接口、操作、bootstrap preparation codec/window 等 payload，并绑定实际 Assembler/Package/Raw provider roles 及 Assembler domain/mask。未消费的 Audit role/其他 caller 影响完整输入核对，不扩大本服务的 Ready；即使 Ready 相同，ELF metadata 和 artifact getter 仍拒绝完整 profile 漂移。原 C4 v7 preimage 保持，原 aggregate golden 通过；两种入口互拒不匹配的 ELF/工件。

target `m1-boot` include 原 `SCRIPTOS_M1_RAW_STORE_PROFILE_RS`，从语义 SystemAssembler binding 校验 own role 和 mask，发同一 Ready；原 linker KEEP 将原 200B metadata 保存在唯一 readonly LOAD 的 `.rodata`。原 Native ABI/RootElf/NoRelocations 门未放宽。Raw domain 由 provider Receive grant 决定，未增加客户端请求中的 domain selector。

原 preparation consumer 继续读取 StartupData CatalogBinding，恢复 Head、核对 Package Catalog receipt/range、编码并持久化原 BootstrapPreparation，随后 dealloc/Decommit/Release heap 才 Ready。没有改写其数据 codec、失败/D90 语义或 Ready 后的 idle，也没有实现普通 LaunchAuthority/PM/Identity admission、F1 loader 和 NORMAL 跨 VM transport。

## 明确输入与资源

开始基线 `b421e28cd1912de644023d8a0ebaf1d6319e0132`；review 从该固定提交隔离 Package 输入后，本片才编辑工作树。构造器正例在明确设置 `SCRIPTOS_M1_SYSTEM_ASSEMBLER_PROFILE_RS_OUTPUT` 时调用原 `emit_m1_raw_store_root_source`，target include 同一文件；不从 final topology/kernel revision 反向生成编译输入。

公开局部 fixture 为 RawStore77/Audit83/Package19/Assembler41，九 semantic caller domains `[90,10,70,20,80,30,50,40,60]`，Package mask7/SystemAssembler511/其他七项mask1。它证明非序数 roles 与 typed 编译输入到 ELF/工件一致，不是完整机器 provisioning 或九 caller 最终授权。完整 producer 仍须与 MM client、driver、Package caller grant 和 final 9/4 topology 从唯一 provisioning 对账。

实际工件使用原 synthetic NativeBuild/provenance/Catalog fixture、signing seed0x96、trust epoch7、workspace/gen/identity/charge均1、stack256KiB。C4 image object41为原测试 placement；M1 固定35。未宣称生产信任 roster 已批准这些输入或全代资源。

| 项 | C4 | M1 SYSTEM |
| --- | --- | --- |
| ELF bytes | 127968 | 128360 |
| ELF SHA256 | `30630ecf53c47fae7cd28c896c0823c14240fea7f9bafb1c69aa491b18caad91` | `c07940699f2391d314f2387815f837f53260edbd8d73252c0fb5dff5f5864937` |
| Ready | `25da518345a0833234bd2a8024091bb402f25c9253bb695850a5dd653da5ebae` | `b3aced8694378b2c10a096e279b7eb17bb761822dc78b159c387f51acb065719` |
| PackageRevision | `4b956a568d5bcc9f55d32b4ff40aafedfe83d88edc40427bb8863fe74dc72242` | `3bdd3ceabf22f83dc7f390e710c4c358e6ada1a4bf235d261f59babe61321615` |
| plan / image bytes | 576 / 86016 | 576 / 86016 |
| mappings / mapped bytes | 7 / 393216 | 7 / 393216 |
| role / dependency mask / image object | 11 / 160 / 41 | 41 / 164 / 35 |
| handles / Bulk / catalog/raw mapping | 5 / 2 / 3,4 | 5 / 2 / 3,4 |

两 ELF 均 OSABI0。五 LOAD 的虚址/permissions 相同：text76564/76816B，rodata1272/1664B，零文件 data内存29048B、Catalog8192B、Raw4096B相同；加载字节与 whole ELF 不全等。M1 metadata200B，section flags50、unique LOAD flags4，SHA256 `63901d2ffac50f3fb9d4d7ef535a2019f46bcee9b376e658fb85c6afb04fddb4`。

mapped393216B计 plan 中 Wired 映射（含256KiB stack/StartupData），不含 guard/页表或动态临时 heap。原 BootstrapPreparation MAX_BYTES154660，按 NativeHeap allocator 的64KiB PAGE计算为3页，向 MM 另 reserve/commit48个4KiB页（196608B/192KiB），在 Ready 前释放。整代 resident/virtual、其他根和私有 handoff 的资源预算仍未 freeze；不得以局部 mapped 数量代替完整资源验收。

## 验证与修正历史

所有 Cargo 使用 pinned host stable1.98.1 / cross nightly-2026-07-20、locked/offline、jobs2/incremental0、独立本片 `/tmp` targets。cross 采用原 `verify-formal-abi.sh` Assembler recipe：

```text
-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y -C jump-tables=no
-C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=rodynamic
-C link-arg=--build-id=none -C link-arg=-Tcrates/runtime-native/assembler-linker.ld
cargo build --locked --offline -Z json-target-spec
-Z build-std=core,compiler_builtins -Z build-std-features=compiler-builtins-mem
-p scriptos-system-services --release --target targets/scriptos-rv64.json --bin scriptos-assembler
```

C4 features `c4-memory-import`；M1 加 `m1-boot` 和明确的 generated profile。

- shared default240/0；boot-handoff,raw-store-format356/0。原 Ready golden 与新增消费 roles/domain/mask、无关 caller 不改变局部 Ready 检查通过。
- 原 assembler 业务过滤49/0（217 filtered），涵盖 Head/持久化/CAS/失败、Catalog gate、MM 窗口。
- owner8/0、2 ignored；最终完整 packaging165/0、15 ignored，不宣称这些 ignored 全执行。
- 显式双 actual test1/0/0：生成各自 plan/image/context/handles/provenance/facts 共12文件，检查200B readonly、单byte篡改、Ready等值的完整profile漂移、原/新ELF与工件互拒。
- 两 formal cross RC0；缺feature/缺profile/mask255少CAS/mask1023额外Release 四条 specific negative RC101。缺profile同时有未展开 PROFILE 的 E0425，未把它称为唯一诊断。
- scoped rustfmt、两个 OpenSpec strict 与 diff 检查见归档控制日志。

首轮测试草稿变量引用先于声明，owner编译RC101/E0425；原文本和日志保留。仅修复测试作用域、去掉重复检查，并补齐完整输入 getter/roles/domain/Ready/MM/source拒绝；最终完整与 actual 测试重新编译最终测试文本。owner-final较最终文本早一版 exporter facts扩展；Luna只读QA另指出两组重复actual互拒断言，去重后再跑最终完整与actual两条命令。上述测试文本差异不改变产品/target输入，不将较早日志冒称为最终全部文本执行。原业务/target/compiler warnings未在本片扩大修复范围。没有运行完整 formal/QEMU，因此本片不关闭原裸地址/PID债务或 guest gate。

## 资源说明更正（固定07c70978之后）

独立review发现本片原说明与三progress将allocator页直接当作4KiB MM页，错误写成38页/155648B。正确计算来自固定`07c709786d7932f6fdf67cdbc815981e4c623acf`的`crates/mem/src/lib.rs`（PAGE65536）、`runtime-native/src/heap.rs`（reserve和BackingChange按PAGE/4096转换）及`bin/assembler.rs`（MAX_BYTES154660向上取整）：3个allocator页、48个MM页、196608B。Decommit(0,3)转换为同48页，Release仍在Ready前。源码与实际ELF没有此计算错误，本次只更正说明，不重建或修改产品。

下方原archive及其摘要保持固定历史，包含的progress快照仍保留错误数字；当前MD与三progress以本更正为准。不能据旧归档数字批准运行resident资源；完整预算仍须以actual reservation/commit和整代freeze验证。review后续固定复验会独立确认该数值。

## 证据与清理

归档保留 baseline/final五源码、三progress、原depfiles、210 repository input快照（6126458B）、884 external hash-only、4 generated depfile输入、生成good/bad profile、15条Cargo命令控制/日志（含原E0425）、双actual ELF、12parts与资源事实，以及清理收据。`input-index.json` missing为空；nested测试临时源码在原test删除前由watcher保存，relative token解析依据另存。不宣称 external hash-only已保全内容或环境完全hermetic。

`member-index.json`逐项记录 payload bytes/SHA256，排除索引自身、外部本说明和tar。清理严格限定本片两自有 Cargo target，先归档并全成员回读校验，再删除；收据加入后重新打包。review编译目录、protected key与foreign插件目录均未删除。

最终归档 [20261006-b1-m1-system-assembler-artifact.tar.xz](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-m1-system-assembler-artifact.tar.xz)：1310304B，SHA256 `063b290e923b514b859964a39ce7b39941ccc115dda23c6edd12619b6b690800`，438 ordinary file members / 437 indexed payloads，10300672 payload bytes。自有两个 Cargo target 共1093 unique file inodes，554782299 logical bytes / 566751232 allocated bytes（约540MiB）已清理，磁盘可用29GiB。清理收据中的中间archive指删除前版本；本处摘要为加入清理收据后的最终重包，两个摘要有意分别保留。
