# B1 SYSTEM9 producer 的编译前启动下界门

2026-10-07，父提交 `0775efcc614083637e912d5aa4ff1e6a137c4841`。本片属于原开放 `2.3-resource-startup`，关闭九根 producer 的必要下界消费；旧 `2.3-resource-startup-minimum` 仍只表示 final approved-source encoder 的既有检查。完整资源 freeze、2.2/2.3/2.5 和 M1 保持开放。

## 产品闭包

原 `build_m1_system_root_artifacts` 现在必需接收调用方显式 memory policy。九个原 builder、组内部署/RawStore/Catalog、detached provenance、实际 plan/image 与本地 roster 核对后，原 artifact owner 的 `check_minimum_startup_memory` 逐根检查实际静态需求，加上原 Package/Assembler Entry 必需分配，并检查每根和 workspace 的三维容量。计算复用 `m1_boot_source::minimum_startup_memory_usage`；最终 source 门继续独立复验。没有第二 owner、缓存预算或相加 child ceilings。

不足的输入在返回组合工件、导出本地编译输入及构建 kernel 之前拒绝。返回的 usage 只是必要下界，不是 Ready、运行 admission 或完整预算证明。原 test exporter 删除独立的 1024/512/256 child、16384/8192/4096 workspace 和 reserves128 测试预算，改用同一次 producer 明确传入的原 QEMU policy 投影；既有 published child1024/1024/1024、workspace4096/2048/2048、四项 reserves512 均未修改。

## 当前 ABI13 实际工件

原 RawStore source emitter 生成 2999B profile，SHA256 `dcaa303fb616bc5aa4019888a18c0b5122dc7a310523483f3b8b7abdc63350f9`。原 canonical RV64 recipe 用 pinned nightly、custom target、build-std、locked/offline、jobs2/incremental0 串行构建七组，九个 executable 均为实际 `fresh=false`，全部 RC0。Package 使用 alloc 与 fat LTO，其他组使用 core/compiler_builtins 和各自原 linker。

| 根 | ELF bytes | 静态 Virtual/Preserve/Resident 页 |
| --- | ---: | --- |
| PM | 44104 | 26/16/24 |
| MM | 679576 | 189/153/187 |
| Audit | 45952 | 354/344/352 |
| Block | 85992 | 35/19/33 |
| RNG | 73016 | 33/19/31 |
| RawStore | 605112 | 952/850/950 |
| Entropy | 117328 | 42/19/40 |
| Package | 363952 | 179/111/177 |
| Assembler | 128368 | 98/75/96 |
| 合计 | — | **1908/1606/1890** |

上述值来自本次原实际 producer 对九份 ABI13 plan 的 `memory_page_usage()`，不是旧 ABI12 工件重标。各 ELF SHA、plan/context/handles/image/provenance 和 facts 保存在归档。修改前后两次 producer 的45个工件字节全部相同；本片只增加资源拒绝和事实记录。

本测试 Catalog binding 为146B。Package 三块同时 live 的外置分配需要至少80个4KiB Preserve/Resident页，虚拟 arena 为512页；Assembler 完整恢复 buffer 为48页。因此九根必要下界为 **2468/1734/2018**，Package为691/191/257，Assembler为146/123/144。published2048 resident只剩30页下界余量。最大 Catalog codec154532B多需两个64KiB已提交页，九根下界成为 **2468/1766/2050**；虚拟 arena 仍为固定512页，不能重复增加32个虚拟页。实际 producer 在原2048 resident上限下拒绝。没有提高上限，没有把146B/268B接受称为最大已批准输入或 ordinary headroom 接受。

## 实际控制

最终 frozen host 输入657项，仅三个 packaging 源码相对父提交改变。stable1.98.1 实际编译 RC0；原完整 packaging lib **168 passed/0 failed/16 ignored**，RC0。原 ignored exact SYSTEM9 producer 显式执行 **1 passed/0 failed**，RC0，输出45个工件、9个 facts 和本地编译输入源码。控制包括：

- 显式策略下的真实九根组合与精确最低边界成功；
- Package/Assembler 的 static-only child 拒绝，以及两根各三维少1页拒绝；
- workspace 各三维少1页拒绝；
- 最大 Catalog 下界超过原 workspace resident 容量的拒绝；
- 原旧 Raw/C4 Raw、Raw profile 行漂移、MM/driver/组内 stored profile 错配、Catalog错配、epoch/roster 扩张与错 signer 拒绝。

因果控制只去掉 producer 的 `group.check_minimum_startup_memory(memory)?`，其余最终657输入和测试保持相同。实际重新编译 RC0，原 exact 用例 RC101：static-only Package 观察到 `Ok(M1SystemRootArtifacts)`，预期 `InvalidArtifact { root_index: 7 }`。最终相同用例 RC0。源码单差异与所有二进制绑定见 `source-bindings.json`。

实际 host binary SHA256：baseline `c42b35a596c23d2456eef92ab2e3c210983d618dc740b7969e29eb502fa1d543`；final `3d64db1b5b6e1569558a6f6523a90497b8bcad7fe2defb868bbce8478b2d2a98`；causal `0bca8c7b2c9522485f8153667d619b4bf8a15913f48dad99a034749dd12a14c5`。各实际命令、stdout/stderr、657输入 manifest 和冻结源码均保全。

## 边界与后续

fixture 使用公开固定部署、nine Raw domains、synthetic Catalog binding、公开测试 seed A5、epoch7 和 synthetic NativeBuild provenance；它验证同输入的工件/资源拒绝闭包，不是唯一机器 provisioning 或正式 trust 批准。Native 构建使用父提交冻结源码；最终变化仅在 packaging host producer/helper/test，Native transitive service 输入逐字相同。没有把两个整个 checkout 说成同一个源码快照。

Package verifier 内部 Vec 仍会增加 backing，host verifier 和 NativeHeap 的现有控制没有共用 Native allocator 接线。本片没有测真实 verifier high-water，没有将 live/requested bytes 除以页大小冒称 Commit 页数。Scratch dealloc 不等于 MM Decommit；本片不退款。MM import107页的 close/fence/scrub/recycle、Assembler48页的 exact Decommit/Release、NORMAL4、actual kernels/full source、物理 arena/HiveBase image/ledger 和 ordinary 余量继续原完整资源任务。

1464份原 Cargo `.d`/fingerprint metadata 是本片 target 的联合快照，不是逐 process 读取追踪；toolchain/hash/version 保全，外部 registry/sysroot 不宣称 hermetic。冻结输入及工件只在本证据目录内去重，不与 live checkout 或 Cargo target 共用 inode。

## 交付

同目录 [归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-system9-startup-preflight.tar.xz) 为10120496B，SHA256 `d9f27d651dd3d3a261fd5782eedf0ee3309ca89d9d73fcf58d88db2c02800749`。3628个 payload 全部重读核验，1723个regular成员（含索引）、1906个内部hardlinks；payload index SHA256 `45c7fba9f269a78965e996e33fd8df6fe28fa2dcb7f80ccd53ab544e42d36504`。

先验证before-cleanup归档（10120792B，SHA256 `1e459e31d88acb48624218f2235b4400e583d8c54cd98d93b46430a5e109d405`），再删除唯一owned target：2230文件、1127776956逻辑bytes，无任何证据inode与target共用。九个Native executable、三个实际host test executable、54工件/facts、三份冻结源码、generated输入和1464原Cargo metadata继续保留；foreign target/worktree未清理。清理后可用磁盘约24GiB。

限定rustfmt、diff与原change OpenSpec strict均RC0。独立 review 沿既有NoCargo协议复验本有限接点；其结论另有独立收据，不将此交付描述为完整资源或M1验收。

独立 review 实际复跑 final/causal exact SYSTEM9，分别RC0/RC101，1334份输入执行前后不变，final54输出与123277B本地编译输入逐字相同；独立收据 SHA256 `2f9b8c093d1cb52c100b75b30664bbd45e243b215e58966f13125e005bf34271`。验收限于本必要拒绝门。review指出初版文档将最大Catalog的虚拟下界错写成2500，本行已按原固定arena公式更正为2468；原产品、归档和2050 resident反例不变。
