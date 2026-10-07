# B1 M1 actual Manifest 入口选择修复

2026-10-08；parent `3d695ef99c8f98c3b093cd4c5695261a1d4018e6`。只关闭已登记的 `2.3-m1-native-manifest-entry-selection`。原固定阻断见同目录 `20261008-b1-m1-native-manifest-entry-selection-review/root-finding-v1.md`。

## 两处最小产品改动

`raw_boot::acquire_authenticated_source` 在原 deadline 后、protected device activation 前，根据独立 typed Manifest 的 `m1_boot_topology()` 选择原 strict `from_m1_manifest` 或 `from_manifest`。专用 `BootPrivateHandoffOwner::prepare_m1_and_install` 在原 installation preflight 后改用 strict M1 构造。净6行新增/2行删除，两个文件除此全等。

两种 strict 构造器及整个 `boot_store.rs` 未改。完整 Manifest validate、resource digest、trust/provenance、epoch、c4-memory-import 与拓扑/placement门保留；deadline/preflight、device activation/admission/I/O、local materialization、memory admission、owner install/enrollment及source/terminal次序保留。没有增加生产helper、owner、配置或quota；不由disk/root count/env选择profile。原C3 installer不改。

## 实际源码前缀回归

Native-only caller没有host直接入口。依独立审阅方案，从同一候选实际函数逐字提取raw body至device activation前，以及专用installer body至resource floor前；归档保留完整原函数、前缀、extractor、generated host和各source hash。host观察wrapper返回已构造policy，借用寿命适配本地fixture；只用deadline/preflight的结果和次序观察stub，不执行原hart/CSR检查。原7个纯policy方法、shape/helpers、M1 approval投影和owner error逐字提取，shared validator直接编译，未用stub定义准入结果。M1复用原synthetic fixture；C3复用原两root fixture相同值，在test-owned Box::leak中延长借用，不是机器物理准入。

| 最终实际执行 | 结果 |
|---|---|
| c4-memory-import，5项prefix tests | 5 passed / 0 failed，RC0 |
| default，无c4，同5项 | 5 passed / 0 failed，RC0 |
| 仅回退raw旧selector，两个format controls | generic M1 expected fail；专用M1 pass，RC101 |
| 仅回退专用installer旧selector，同两个controls | 专用M1 expected fail；generic M1 pass，RC101 |

五项分别覆盖generic M1/C3、专用M1/C3拒绝、结构可构造但canonical resource digest错误、原Ed25519 `from_bytes`拒绝的malformed key，以及原前置gate次序。缺c4时合法M1在原feature门拒绝，C3 control接受；两strict构造相互拒绝的原测试代码不变。两mutant各仅回退自己一个selector，其余624项候选输入及同一最终host fixture相等，不合并称完整Native运行。

private host最终30个非自身依赖tuple的version/source/checksum与root锁相等；5个dependency arrays因workspace/feature scope不同，不称完整record全等。实际host工具/argv/env/binary均在receipt；host使用已安装generic nightly，正式Native使用原固定nightly-2026-07-20，不声称同compiler。Luna独立核两个前缀、7个policy方法、625scope、两mutant与锁关系，未运行Cargo。

## 正式 Native 编译与回读

沿原formal HS none-elf配方，固定实际 `nightly-2026-07-20` Cargo/rustc/rustdoc、offline/locked、jobs2、incremental0、自有外部target。原 `panic=abort`、emit-stack-sizes、jump-tables=no、machine-outliner=never、build-std core/compiler_builtins及compiler-builtins-mem保留。

- `hivebase` formal-boot+c4库实际RC0；`libhivebase.rlib`4136282B，SHA `d60a49616519eca835de6141eb516b4b8c198879443fa9e648a9ee16e68838d3`。实际RV64库IR8709064B、SHA `cd9b8775c9dc7c535741f557bece6f015aff79ca8913f3f495c02c826b4249cd`，保留dynamic raw acquisition及inlined专用M1 installer/strict M1与C3 constructor分支。
- 原 `boot-formal-c3` actual HS bin实际RC0，950560B，SHA `05cb500f77b75562b4f75bb2648bb6be4a9f1d5d459b98aa1ee0eaddd61c81bc`；本次实际依赖 `libhivebase-f6524c2ab4b71573.rlib`4415542B，SHA `1d18304c6b241079409f6e6e70639ea97a571f3d496ead7c40cef52a6735c7c9`。HS artifacts中重复保留的LL来自前一次库emit，不能称HS再次emit IR。

两次actual dep-info含两修复caller，625项before-after输入全等。Root回读36checks/0，包括仅两精确source替换、原623输入、两mutant、实际四host outcomes/binaries、Native requests/artifacts/dep-info/IR及RV64 ELF。不是process read trace或fullcaller执行。

## 保留的未完成尝试

初版C3 fixture返回局部借用的错误由Luna在Cargo前指出，未编译草稿保留。whole HiveBase host因SBI RISC-V寄存器依赖在host不可编译；改独立pure-policy harness后首轮缺BootStoreError import。generate-lockfile选较新缓存版本的锁及失败tuple断言保留；最终从root原record闭包开始，offline metadata仅按host scope归一并验证30tuple。首次locked host因锁需更新在编译前拒绝。

旧host c4曾4pass/1fail：误将可解压但弱的Edwards identity key当成policy shape validator的拒绝合同；原合同在verify_strict签名阶段拒绝，故未改产品crypto门，最终改测malformed encoding。两次generic nightly Native target probe拒绝unknown jump-tables，在任何Native编译前失败；恢复原固定2026-07-20工具后的两actual RC0才计最终gate。所有日志、源码/锁版本、binary、excluded原因均保留，不把这些错误计为selector因果red。

## 开放边界与保留

本次host只运行副作用前缀；Native只证明实际生产caller编译，不证明device/I/O、两owner安装、完整嵌套栈/physical admission、publication或guest执行。当前HS bin仍编译原SingleKernel Manifest；同最终M1 Manifest→actual HiveBase consumer属于原2.2下一片。SYSTEM首次发布/NORMAL延后激活、MM退款/Assembler Ready后链、普通app与/app、/deps及B3/B4仍开放，完整2.2/2.3/2.5/M1不勾选。

## 独立审阅与最终保留

冻结候选原8420files/336248997逻辑字节及四个owned文件，由Luna单次完整扫描匹配；独立Root最终v2为210checks/0、5069读取输入前后稳定，本项PASS/bounded STOP。主报告7391B、SHA `cd1a7a5fed2f36d55fb8c8e6fd1154a4081394060aa72d012af2e995b04130d0`，归档在 `independent-selector-candidate-review-v1/`；报告/脚本的outside-freeze原9项8401439B增量保留。producer本地36checks不与独立Root210混算。

独立审阅进一步明确：六份请求的source625_before/source625_stable均核主工作区R，host mutant也如此；它们不是mutant cwd的过程输入扫描。mutant副本的625项一致性另由完整文件映射、actual compiler host源路径和binary回执核对；不称process file-read trace。首次独立Root verifier v1的5失败来自模板换行、R scope及LLVM triple文本假设，原脚本/结果保留；v2修正证据解释，没有产品修改或重跑Cargo。

最终 `20261008-b1-m1-native-manifest-entry-selection.tar.xz` 为8038660B，SHA `26d1440a2ae767719e05a3b669764705d0b894632492e71d357787a5047c5e12`。payload8432files/346548728逻辑字节，加1784939B manifest后实际8433members；manifest SHA `794ae016eacbaab94caf9ecc8e61e3de4344a3a052af3817c116c95f04c8fddb`。原8420候选、独立报告、原freeze及归档helper均保留。实际流式读取核每项bytes/mode/SHA、完整member集合和7556个仅指向先前regular member的hardlink，不以目录清单代替archive内容验收。

完成实际member验收及原输入稳定检查后，仅删除本项 `/tmp/scriptos-b1-m1-native-selector-target-20261008`：1047files/533398541逻辑字节，确认absent；证据payload与四owned候选在清理前后保持原freeze。当前MD只在此后追加交付事实；其他线程target未触碰。commit/push与固定checkpoint回读在本档之外核验，不再把固定review重新归档提交。
