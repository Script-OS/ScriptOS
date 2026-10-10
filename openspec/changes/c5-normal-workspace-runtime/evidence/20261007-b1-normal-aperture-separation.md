# M1 NORMAL kernel 的 SYSTEM Device 分支消费

父提交 `4e22aeaf8669cac248ee5353462fa429940ceffc`。本片处理原 2.3.6：合法 NORMAL placement 可以使用 root branch 0，SYSTEM 的 Device aperture 仍保留原隔离合同。

## 沿原生命周期修复

原 checked local factory 继续从 authenticated source identity 选择 workspace、VMID、approval 和 placement，只为 SYSTEM 投影 Device profile。原 plan/页数、builder/verifier、prepared target、handoff/finalize 对同一个 optional Device pair 核验；NORMAL 不预留那两页，也不取得 Device target。两侧仍拥有完整 kernel mappings、private source/control/resident aperture、source loan、backing、receipt 和一次性搬移状态。

原 G-stage owner 从 type alias 改为同一个 owner 的两种状态：SYSTEM 耦合原 MMIO aperture authority 和 Device backend；NORMAL 保留原 GenerationGStageShootdownAuthority。两侧仍通过原 prepare/abort/commit first activation、VMID、root-generation、decision hart 和 trap provenance 门。原 private publisher 消费 optional target；Device gateway 在 provenance 后取 SYSTEM authority，NORMAL 得不到 DMA/MMIO dispatch authority。

receipt 保留原 v4 域和全部 source/kernel/placement/mapping/backing/inventory/private/entry 字段。有 Device 时仍绑定原 profile 与两表 HPA；无 Device 时该固定 32B 区域为零，不能与合法非零设备 profile/表 HPA 重合。原 aperture-first Drop 次序、未发布 scrub/release、已发布 backing quarantine 保持。

只有 `boot_kernel.rs`、`device_gstage.rs`、`boot_private_handoff.rs` 三个产品文件变化。673份 scoped 产品输入的其他670份全同；不增加 quota、registry 或 Manifest placement 限制。原 [拆分审计](20261007-b1-normal-aperture-follow-up.md) 的合法 NORMAL 三窗口和 SYSTEM aperture 保持。

## 实际执行

| 门 | 结果 |
|---|---|
| 原产品 NORMAL root0 准备 | RC101 /5.691422833s；0通过/1失败/211filtered，`PageTableConflict`，编译成功 |
| v1 同一签名输入准备 | RC0 /3.348178334s；1通过/211filtered，`Ok((42,1,3))`，fresh=false |
| 最终 v4 五项生命周期控制 | RC0 /3.549448416s；5通过/211filtered，fresh=false |
| 同 v4 binary 完整 host 库 | RC0 /0.755365458s；216通过/0失败/0ignored，fresh=true |
| 原 canonical c4 HS 启动构建 | RC0 /11.665520906s；RV64 release，fresh=false |
| 无 c4 的 RV64 HiveBase formal-boot 库 | RC0 /4.813876152s；release，fresh=false |
| 原 HS stack gate /验证器控制 | 两门 RC0；最大123552B/原131072B，11项验证器控制通过 |
| 最终单因素回退 | RC101 /3.458607917s；0通过/1失败/215filtered，同八份签名输入再次 `PageTableConflict` |

旧/v1 两次最初执行使用同一 test 正文和64MiB host fixture RAM。最终生命周期控制使用96MiB独立 host RAM，以装下两侧原 reservation；这个适配不改变产品预算。source bytes、slot header、两侧 plan/image、Manifest 和 policy digest 共八份输入，在旧/v1/最终/最终 mutant 均逐字节全同。最终 mutant 仅改 checked factory 的一行，令两侧都取 SYSTEM Device profile；其余672产品输入同，15份 helper 除这一原代码转录及绝对 source 路径外全同，五项测试正文保持。

| 实际保留产物 | bytes | SHA-256 |
|---|---:|---|
| 旧准备 host binary，晚读回 | 6970840 | `912e9092cfa3bc576f8bf881b161c64e1ac2a08597e9ebae43e6780c57bc8a31` |
| v1 准备 host binary，晚读回 | 6988472 | `83ff18de6ac2831dc162ec4aac3529d483b1d7ce45f5b306d9a596f50acf2718` |
| 最终 v4 host binary | 7286728 | `dc0c06eb0152e878d41ac9e88cdae9e52d7353d6955fa1139c3098efab25a745` |
| 最终 mutant host binary | 7272520 | `5e74c36bac304ae2aa34b284f812098bdaf5bcf25e6d4fba4e7575db4fa6e2e5` |
| canonical c4 HS ELF | 950344 | `8008c32001bab2e698006a713752dab9579d1da6b84da2cef626cc00b965aaf0` |
| c4 HiveBase RV64 rlib | 4413508 | `5add63e860d2c16937cd8218f890e97bfb901d8c868998c22e90e111020d6aad` |
| 无 c4 HiveBase RV64 rlib | 4230320 | `895dbd556c82e696d059926d633ae7030f7cea03d6a8ba36849c69ee88e957c2` |

## 生命周期控制的范围

五项新控制调用当前源签名/pair gate、source reservation/seal/loan、FrameLedger、kernel materializer、private handoff/finalizer 与 execution record；未构造假 execution record、receipt owner 或复制 move-only lease。两侧真实四类 kernel extent 和 G-stage root/HPA 分离；SYSTEM 有原 Device topology，NORMAL root0 保持原 kernel mapping，两侧 private branch 均发表。

跨侧 source/profile、approval、Device target/aperture/root 与零 inventory/floor/transition 被拒绝；SYSTEM 原 Device root 冲突及两侧 private branch 冲突仍拒绝。正常 finalize/owner 初始激活、abort 后重试、一次性 entry、peer workspace/root provenance 拒绝通过。SYSTEM owner 提供 Device authority，NORMAL owner 不提供。未发表 handoff Drop 和按值消费的 finalize 拒绝分别核两侧 kernel extent 全部擦零并回到 Free；已发表 record Drop 后原 kernel backing 均不再 Free。host 释放后未重新分配，再读取仍由 fixture 持有的 RAM；顺序同时按原 custom Drop 源码核验。

host helper 只有明确转录：移除 native entry/asm；暴露 platform/boot block 原测试数据函数；当前 device 原代码只加一个 host 类型推断注解；DTB RAM、queue closure、HS-Bare/current-hart 为硬件适配。最终额外以 test cfg 暴露原 Generation owner/activation 和原 `with_workspace_ledger`，保留原 host fence，MP 适配仅记录 VMID 回调。没有向产品源添加 fixture API 或新增 owner。

这不证明物理 CSR/HFENCE、remote ACK、RISC-V-only composite publish/entry/device gateway 的动态执行或 guest。源 commit 是原测试 state-only commit，queue reset closure 是 scripted adapter，不是实际 WRITE/FLUSH durability 或生产 typed source closure。kernel pairs 是原 checked synthetic model，未交付两侧实际 Native kernel ELF/完整 provisioning/整代 physical freeze。

## 失败与保全边界

v2/v3 是外部测试编译错误，均未执行测试：错误调用原 `mapping_backing` arity、缺少原 ledger 的 host cfg、错误复制 move-only lease、错误要求 LedgerStats Debug。修正只在 helper，保留全部旧正文/driver/maps/raw logs；最终只观察 authority-free Interval 和原 ledger，不造新 lease。

最初 runner 错把 Cargo library 的下划线 target name 与包名连字符比较，两个 artifact receipt 留空；原 raw Cargo 的两条独立 executable 路径未被覆盖，随后晚读回保留，分别做一次 exact retained-binary replay：旧 RC101、新 RC0，八份签名输入仍同，binary/helper/product 前后 SHA 稳定。不追称第一次执行前已经记录 binary SHA。root 最终 readback 的基线目录名和 Path 拼接错误亦保留，修正后13门读回通过。

所有各阶段 source/helper、driver-before、argv/env、raw Cargo JSON、artifact copies、case outputs 和失败记录保留。673 scoped repository 输入及 helper 清单不是进程读取 trace，也不覆盖 external registry/sysroot 的 hermetic closure。独立 review、实际 archive 和自有 Cargo 清理已完成，固定证据不再追加。

只关闭原 2.3.6 的 NORMAL/SYSTEM aperture 消费缺陷。2.3.4 实际 MM 释放/退款/Ready、3.1.13 peer bulk/custody/计账/terminal、唯一 provisioning、实际双 kernel/source/handoff、整代 physical freeze、ordinary Head launch 和 guest/login/shell/apps/M1 继续开放。


## 独立审查与实际归档

有限独立审查接受三文件候选，233项读回/0错误，2246文件前后稳定。baseline/final各673，其他670相同；最终mutant只有factory一行差别。另321项有限wire/signature盘点通过，151份实际case文件与回执相符；独立验证同一测试slot-header的五份签名副本，不称五份独立source或每kernel独立签名。没有独立BLAKE3重算，epoch7不是signed slot字段。

冻结review原叶和保留副本的14entries/10files/662845B、mode/bytes/SHA全等；external freeze1952B SHA-256 `c97bb21b66ca32d1b2a3cfce92027e6261494ed59596fbe943fb60ae4a42115b` 只含file bytes/SHA，Root保留盘点另核actual modes与directories。report8266B SHA-256 `1c75f59332a158f802b240352054103c835fdd71a6a82de74fc5f0f33c5a13bf`；byte readback537237B SHA-256 `040a2fb1021ecff8c202b14e55c2bfcff7e557df027c1db3e32aab1048596fd5`。本轮审查不运行额外Cargo/Rustc/产品/driver/guest。

[实际归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-normal-aperture-separation.tar.xz)12617016B，SHA-256 `b7bd7921da9ba33845463d6a92165d6c6a6963da4f66c8ea8fd2301523cd6fdc`。5181项payload、4338项content+mode去重的合法硬链接，manifest SHA-256 `bf4ac9566c736dcf0e44f355826833c7f26ec254d18ac6a4cff4e6ce73261484`。全部实际成员与link target回读核验后，才删除本项Cargo target843files/475505879 logical B；target与证据无inode重叠，清理后固定payload mode/bytes/SHA仍全等。其他agent目录和文档改动保留。
