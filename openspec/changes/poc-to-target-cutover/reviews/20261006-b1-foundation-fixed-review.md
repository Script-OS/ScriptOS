# B1 两侧 Foundation 六工件固定复验

固定实现 `3b4c2fe8edbd0ab7b8b9813f87a138c97aaa8fa3`，父提交 `c7b47f2cc22ea18336851aa40599c0c6df3577bf`。独立复验 **4 passed / 0 failed / 0 ignored**：三项常规测试与单独运行的一项实际 ELF 测试。Root 重新生成的六工件共 30 个对象、1409600 bytes 与实施方保存结果逐字节一致。未发现这个限定片需要再次修改的实质问题；这不完成 B1 2.2/2.3/2.5、完整 M1 或普通应用启动。

## 按原 task/spec 核对

| 原合同与周边 owner | 固定实现与复验 | 结论 |
|---|---|---|
| D139 每 VM Foundation 为 PM/MM/Audit；实际 root artifacts 先于局部 kernel 编译输入与最终完整 Manifest。 | `c3_system_boot::build_m1_foundation_root_artifacts` 聚合原三 builder，按 SYSTEM/normal、各 PM/MM/Audit 排序，返回原 `C3SystemRootArtifact` 数组。输入没有 kernel、完整 machine 或 topology digest。 | 最小 host 编排前置，无新 DTO、Audit builder、authority 或启动机制；无环顺序保留。 |
| 本地四 object/root 布局，workspace/generation 来自本地部署；不同 VM 不共享运行对象。 | 六 policy 在任一组构造前预检，image indices 固定 3/7/11，原非零/stack 约束与组内 workspace/generation 一致，跨组 workspace 不同。逐 root identity/charge revision 保留原约束。 | 与原 root-set 合同一致，不强加新的 revision 全组相等规则。数组和同值 bytes 不表示跨 VM 运行对象共享。 |
| 原 PM/MM 与 Audit 的 Entry、Ready、grants、plan/image/context/provenance 只保留一套生成 owner。 | PM 调 `build_m1_pm_root_artifact`，MM 调 `build_m1_mm_root_artifact`，Audit 调原 `build_audit_root_artifact`；实际对象再经原 profile converter、plan/provenance parser 检查。原 builder/profile/helper 未改。 | PM 同包不同 local StartupData image；MM 两侧 Ready 不同导致 PackageRevision 不同；Audit plan/image/package 可相同，各 context 分别固定本地 workspace。 |
| 错误输入不能发布部分结果或绕过原 parser/验签。 | 构造函数没有文件 I/O；完整 preflight 后依次构造，原 ELF/package/provenance 错误直接返回，不返回部分数组。两拒绝测试覆盖 19 个 policy case、3 个 ELF 位置和 6 个 provenance 位置。 | 28 个拒绝 case 是两个测试内断言，不是 28 项 Rust test；不新增第二套接受规则。 |
| M1 PM/ MM 必须执行本地九/四根合同，不能用旧 C4 ELF 代签。 | 固定 PM 的 `m1-boot` 从签名 StartupData 选 roster/permit/clock；固定 MM 从完整导入 roster 决定 local operations/Ready。MM 已明确编译拒绝 `m1-boot && !c4-memory-import`，原规范要求联合 features。 | 不能只看 ELF 解析成功。这里不是新的 feature bug，无需另立修复；本片使用实际 M1 配置重建的三份 ELF。 |
| 完整 M1 需要九/四根、runtime memory、真实 source/Manifest 批准和运行交接。 | 本测试 Foundation prefix 经原 `BootServiceSetPolicyProfile::new` 构造，没有完整 seed/memory 输入，被两侧 M1 checker 拒绝；当前新 producer 尚未成为完整 source 生产入口。 | 六工件只关闭这个前置。源码的 count/memory 门与实际完整消费者仍按原 B1 共同闭合，不把 prefix 或 test policy 当批准。 |

本片改动只有一个 Rust 文件中的新增聚合函数和语料，其他五路径为实施证据/进度投影。独立盘点保存原 c7 的 builder/runtime 文件和不同时间点 WIP；固定判断使用 3b4c 的 Git bytes。WIP 暂时变化后的 149625-byte 快照不等于编译输入；最终 Git 和归档均为 149586 bytes、SHA-256 `0e8bdc575808d7162cc56d4b2d52384b521b05451c7ee5a5bf28d393794fd726`。没有用旧 Atlas 索引的空搜索否定新函数或实际消费者。

## 固定输入与独立执行

从固定 Git 提取前次声明布局并纳入 peer 全部 168 项仓库输入，合计仍为 **644** 路径；逐项记录 Git blob/mode/bytes/SHA，两个已删除 helper 的 tombstone 保持不存在。peer 的 168 项实际 depfile 仓库输入/build metadata 与固定 Git 全等；其记录中的 baseline Git object 是捕获时参考，Root 另取最终 blob，不把 WIP 的 baseline blob 当最终内容。三份实际 ELF 从已提交[实施归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-foundation-artifacts.tar.xz)取得并核 hash：

| 工件 | bytes | SHA-256 |
|---|---:|---|
| PM | 43976 | `bd30b40ee9e5b995c8fd7337d1500fa770d11224344fae48faaf3d776b624bde` |
| MM | 679520 | `e5ac6e415cf353135adf812f310c1908e032206f5e2297542028164319942e76` |
| Audit | 46032 | `2024adfb075f413c9e36d975015ad36f7a8eae071278a2a3b6171893ddfcee85` |

peer 的三份新 ELF 用 pinned nightly-2026-07-20、自定义 RV64 target、`m1-boot,c4-memory-import` 编译，Audit 继续使用独立 linker；旧 c096 的 C4 PM/MM 未作为此片的 M1 输入。Root 不重复 cross build，在独占冻结目录用 stable aarch64-apple-darwin 1.98.1、匹配 RUSTC/RUSTDOC、`--locked --offline`、incremental=0、jobs=2、64 MiB test stack 执行两条命令：

```text
cargo test -p packaging --lib --locked --offline 'c3_system_boot::tests::m1_foundation_groups_' -- --nocapture
cargo test -p packaging --lib --locked --offline 'c3_system_boot::tests::m1_foundation_real_elfs_build_both_local_groups' -- --ignored --exact --nocapture
```

分别 **3 passed** 和 **1 passed**，两次 RC=0，均 0 failed/ignored；全部声明输入 bytes/mode 与实际 ELF hash 前后相同。实际命令将三 ELF 路径和输出目录指向 Root 独占临时目录；30 输出分别为两侧 PM/MM/Audit 的 plan、image、context、handles、provenance，逐文件与 peer 输出全等。Root fixture workspace=9/10、generation=7、stack=64 KiB、identity/charge=2/3 与既有公开 signing seed 0x76、epoch/build records 都来自原 test；这些记录不冒充三 ELF 的 cross 编译记录、可信生产 provisioning 或最终 Manifest 验签。

peer 的[完整收据](../../c5-normal-workspace-runtime/evidence/20261006-b1-foundation-artifacts.md)记录 packaging library 157 passed/11 ignored，单独实际 ELF test 1 passed；这是实施方范围，Root 没有重跑完整 library。首次 closure error type 推导 E0282/E0283、RC=101 的源码和日志保留，随后显式原错误返回类型修正；Root 固定复验未出现该失败。不能把 11 ignored 算作通过或把 host conversion 算作 M1 runtime 已执行。

## 证据与边界

peer 817204-byte 归档 SHA-256 为 `fb24bc9f1d6ec60cee0bea1454665046ecfd8cc2ffd5ce168834378bb555161c`；372 成员/371 payload 全部安全路径、bytes/hash 核对通过。三份实际 ELF 的保存名没有 `.elf` 后缀；另外两份 `.elf` 是固定 Git 测试输入。其 884 条外部输入仅保留 hash，三条已过期 child-test source 未保全，明确不作为本片实际输入闭包；Root 不宣称验证了这些外部 bytes 或完整 hermetic compiler/toolchain 闭包。清单没有 mode 字段，peer QA 不把归档 mode 分布当成声明 mode 比较。

Root 完整命令、原 stdout/stderr、toolchain、固定源码、三 ELF、30 输出、盘点/QA 和清理收据保存在[校验清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-foundation-fixed-20261006-manifest.json)及[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-foundation-fixed-20261006.tar.gz)。先逐文件保全、归档读回，再清理本轮独占 Cargo/temp；不触碰 peer 或共享缓存。没有访问受保护启动私钥、新 Root RV64 构建、raw 发布、formal 全门或 QEMU。

后续继续原 B1：SYSTEM 六 seed 与 normal assembler、完整唯一机器输入、两 kernel/Manifest/source 对账、九 raw caller、父 source lease、本地 handoff、Foundation/seed failure 与资源/guest。旧 C4 assembler 的 index10/image43 和本地 Package/raw grants 不能只重排为 M1 SYSTEM8/normal3；normal 的本机 exports 沿原 B3，普通 SYSTEM scoped grant 与 User admission 沿 F1。BP1/F1 exact Action 原开放项继续先认证/保留 immutable Assembly，再在固定来源内定位原声明，不采用尚未闭合消费合同的四摘要草案。登录、shell 与 `/app`、`/deps` 运行未交付，不新增平行项目或提前勾选整项。
