# 原 B1：九／四 artifacts 与两个实际 Native kernel 的 source 组合

2026-10-07，parent `8c4351ed2f7c3619e8b85835bc61627dbaeb0163`。只完成原 artifacts→局部编译 source→actual kernel→canonical bundles→approved source 的构造组合 API。唯一受审阅机器 provisioning／正式容量／protected publisher／资源 freeze／handoff／guest 仍开放。

## 产品范围

- `m1_machine_source.rs` 两个无状态入口复用原 SYSTEM9／NORMAL4 owners、必要启动 memory 检查和 local emitter。两组使用同一完整 RawStore profile、同一 Catalog，workspace 必须不同。没有新 approval cache、root registry 或 runtime owner。
- 后置从最终 Manifest 逐字 regenerate **实际 compiler include 文件的字节**，核 epoch、side、全部 local roots/grants/memory、placement、stack/table 和固定 kernel object 索引；用原 actual ELF approval gate 重建两个 revision／plan／image，构建 canonical 38／18 objects，再调用原 complete approved source gate。原 detached provenance、Manifest Catalog／full trust roster、peer import 和 bulk shape 门保留。
- `c3_generation.rs` 只把原泛型 `build_bundle_spec` 改为 crate 可见，原函数体／encoder 未改；lib 仅增加 module。原 SoS/HiveBase/runtime/linker、机器 slot／root ceilings／quota 未改。

接口是 host bytes API。传入字符串并不证明它被 compiler include；真实构建关系由本次保留的实际 argv/env、include 前后身份、Cargo artifacts 与 `.d` 证明。接口也不认证调用者的机器 provisioning，不能把测试 Manifest 当正式机器批准。

## 真实构建输入

先生成一份九 caller 的 pre-ELF RawStore profile，SYSTEM RawStore／Package／Assembler 与 NORMAL Assembler 使用同一数据。测试 domain `[90,10,70,20,80,30,50,40,60]`；Package mask7，两侧 Assembler511，其余1。均明确属于 fixture，非正式机器 provisioning 值。

当前 source-v3 的 scoped674 inputs 重建十三个 RV64 roots。原 PM/MM/Audit Native ELF 可跨侧相同，deployment/context/handles 由各自原 owner 生成；NORMAL PM/MM/Audit 的 Cargo receipt 为 fresh=true，其他十根 fresh=false，不声称十三次独立 fresh compile。每个 ELF 使用实际 compiler/target/Cargo/codegen/linker 记录生成 detached provenance，source/environment/builder 外部记录及其 SHA-256身份保留。签名使用明确的测试 key／epoch7，与正式 QEMU epoch1/keys不同，不代签实际 builder授权。

九／四根从原 QEMU role limits 投影，同一原4096V／2048P／2048R workspace 和512×四 reserves；必要启动用量分别 **2468／1734／2018**、**715／636／707** 页。检查只证明必要下界，没有运行 MM退款／Ready 或 physical freeze。

原 placement，stack64 KiB、page tables256 KiB。SYSTEM／NORMAL image object37／17。两实际 formal-m1 构建实际包括原生成文件；SYSTEM先复制 ELF，再编译 NORMAL，防止同 bin target 覆盖。

| 实际产物 | bytes | SHA-256 |
| --- | ---: | --- |
| SYSTEM compiler include | 123277 | `1fd9a9fc3c5a80509ce7e2260ba37cd1c721bd395220264fc39510ce30641ed5` |
| NORMAL compiler include | 42597 | `530e2d4b8ccf23f112471e0709b91cd88e12e1b280598a390f73fbc3e4e5e075` |
| SYSTEM Native kernel ELF | 2521888 | `25c11b88815d3417599c0f7733b7f5bd74c813506e826234cdfe3d0d1495a6f7` |
| NORMAL Native kernel ELF | 2504808 | `99aa2efd7377732133a6947952cf97699d0ed7d8efef5c9f0f3e62f8357683ff` |

两 kernel Cargo fresh=false，RC0，22.004637625／2.055598208 s，Nightly2026-07-20，原 RV64 target／formal linker／sealed RELA 配方。实际 `.d` 包含各自 include 的原路径，include 前后 bytes/SHA身份留存；消费阶段读取同一文件。Native source-v3 与最终 source-v5 仅新测试文件不同；三个产品输入保持相同，不把 v4/v5 host 测试重编译写成 native rebuild。

## 正式容量与有限正控

正式32 MiB slot 下原 source 编码器拒绝：两 KernelImageBytes **26816512／26804224 B**，source **56828032 B**，含header最低 **56832128 B**。两个 ELF 原静态BSS共处非空RW segment，当前转换保留完整页映像；缺口和原后续范围见[独立容量记录](20261007-b1-joint-native-capacity-follow-up.md)。

正控使用明确的 **host test64 MiB slot**：`[2048,131072]`／`[133120,131072]` LBAs、512B blocks，stock memory／placement／尺寸不变。这只是构造 API 的独立 typed input，不是正式RawStore namespace/机器变更。两generation21／22均产生 verified source/header；每代9／4 roots、38／18 objects，56个原 object字节跨generation完全相同，source/header不同。无磁盘WRITE/FLUSH、publisher、实际guest或新的运行授权。

## 控制与因果回退

最终 `actual_joint_machine_source` RC0／44.314850958 s，1passed／210filtered；完整 packaging lib RC0／7.144989 s，**190passed／0failed／21ignored**。该 actual ignored test另行实际运行；其余历史 ignored gates未代签执行，更不称 whole-workspace tests。

最终23个精确错误控制：正式slot容量；zero sequence；交换两ELF／只附加一个ELF字节；交换或追加实际source字节；两侧固定object索引；epoch；两侧逐项memory／placement／stack／table；完整RawStore profile；Manifest Catalog；两组合法owner的Catalog不同；相同workspace；真实NORMAL Assembler必要memory不足。每个错误类型和控制输入／policy保留。

单因素 mutant 只删除原 `check_m1_local_kernel_source` 调用块，其他673 inputs和最终测试体全同，使用同两include文件、13实际roots和两实际kernels。两generation正控source/header与最终全同，先前stock／kernel拒绝仍保留；交换source被误接受，最终测试准确panic `swapped-sources unexpectedly accepted`，RC101／0passed／1failed／210filtered。回退为host因果控制，不是发现运行越权。

Root独立读取 source对象与原输出逐项相等、13 detached revisions/epoch及15实际Ed25519 signatures（13 root records＋两个不同slot headers），265checks／0fail。Python没有独立重算BLAKE3 source/object/revision/key-id；这些摘要/全语义仍归实际原Rust gates。373份实际Cargo `.d`、scoped674 metadata、全部drivers/raw logs/receipts/artifact copies保留；不是process read trace或外部registry/sysroot hermetic证明。

## 保留的失败

- host-v1 新测试内短命String经局部closure借用触发E0597，未运行测试；保留String到完整scope后host通过。产品未因此改变。
- Package构建脚本首次漏build-std alloc，object编译E0463；恢复原core,alloc,compiler_builtins。Block/RNG首次用了generic linker，原SYSTEM root3 artifact门拒绝；恢复原driver-linker。Package也恢复原fat LTO/embed-bitcode，保留初次非LTO ELF/回执/contract。均为本项runner/输入配方错误，不改产品。
- 首次actual post-ELF stock32MiB返回SourceCapacityExceeded；保留两个actual include copies及原失败，后续测试明确同时保留该拒绝与test64MiB正控。

实际kernel/13 roots在source-v3构建，产品最终与该输入全同；v4/v5只补测试几何、八项字段控制和精确错误／有界panic，所有中间输入保留。独立审查、归档回读与自有Cargo target清理在最终交付前执行。完整2.2／2.2-local-compile-producer／2.3／2.3.4／2.5／3.1.13、ordinary launch／guest／M1不勾选。


## 独立审查与交付保全

独立候选审查已 STOP，接受有限 `2.2-joint-source-assembly` 投影，无新增待修产品 finding。Root review 为573checks／0fail、102选定输入稳定；全 census5694payload／759299648 B mode/bytes/SHA相符。13 provenance＋两个不同槽头的15份Ed25519独立核验通过，另在内存逐份变异 signed prefix 均拒绝；112个跨两代对象读回，56个对象跨代同字节。未代签实际两kernel的完整nested call-depth、正式machine trust或physical freeze。

候选leaf原13files／6122233 B及outside3706 B manifest按原／复制mode/bytes/SHA独立保全。审查MD6345 B SHA `2da93a0d6ddbcbd30a04a459f639ff017f12228e5d3bd9fe36b1211731940e05`，Root读回114565 B SHA `7e21da960ca428c96c383712e59f98c23e58ebeefcd6541067dad954dd42f6c2`；outside SHA `d2c6d575cf17215ebe7c217a3aeca9ab98fa5d0caa99bf790e59ccb42c04d0a9`。保留原静态census的符号大小转录错误和独立1122 B更正 SHA `c65517a0a4aabe657e269b3299bdfeed412daaeccbf478d2ef2bc7bcc9a58486`，不覆盖冻结输入。

最终[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-joint-native-source.tar.xz) **25587128 B**，SHA `a8e3f1c91dbdc556d1c7c68b96c47548633ea52537adf5bb094392143a34aee0`。5713 payload＋1 manifest，4336 hardlinks只指向先前已核成员；流式核每个实际成员mode/bytes/SHA、集合和合法链接，全通过。manifest SHA `e6cb90fbc0d8daf328f5a6613f124fb47249c9d7079c2fca9384416c621d44ab`。回读后仅删除 `/tmp/scriptos-b1-joint-source-target-20261007` 的2895files／1559316453逻辑B；无evidence inode交叠，清理后冻结payload仍逐项相符，自有target不存在。外部候选公文副本保留为审查时原字节，本节交付事实不倒改冻结候选。
