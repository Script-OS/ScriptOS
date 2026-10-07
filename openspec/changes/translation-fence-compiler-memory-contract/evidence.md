# 七处 translation fence 编译器内存合同

固定parent `44d233e530e85550276f21a2522ecd85f1ffbdee`。沿四个原文件、七个原asm删除`nomem`并补说明，共14 insertions/7 deletions；指令文本、作用范围、owner、phase、权限/预算保持。原固定两组各668构建输入，仅这四个Rust不同，其余664全等。

## 实际编译

| 原配置 | baseline | 最终候选 |
|---|---|---|
| formal HS+c4 release库优化IR | RC0/fresh=false，6个inline HFENCE，无memory clobber | RC0/fresh=false，6个均有`~{memory}` |
| legacy HS release库优化IR | RC0/fresh=false，7个inline HFENCE，无memory clobber | v2 RC0/fresh=false，7个均有`~{memory}` |
| legacy SoS release实际ELF/优化IR | RC0/fresh=false，5个inline SFENCE，无memory clobber | RC0/fresh=false，5个均有`~{memory}` |

这些18个编译后调用点来自七个源码block，并非18项测试；三配置共享部分原源码。原完整LLVM IR/assembly与实际Cargo JSON、argv/env、before/after输入map保留。所有六次有效门均核668输入不变。实际assembly核原root store→HFENCE、Drop/runtime撤leaf→HFENCE→memset/回收，以及SoS PTE写/satp切换→SFENCE→后续teardown；legacy shrink的原free-before-fence源码排序仍是独立记录，不据此称已修其生命周期。SoS assembly另有原`entry.S::resume_proc`的SFENCE，属于global asm，没有混入五个inline IR调用数。

这是编译器合同和当前目标代码的证据，没有声称baseline硬件错误复现，也没有运行hart/TLB或guest。host内容测试不会执行这些RV64 asm，逻辑和tests未改，本轮不增加镜像实现的unit tests。

## 必需HS栈门

第一个canonical none-elf构建RC0，实际1006688B ELF，SHA-256 `7308ba9f22abe383638d788eaa4b0490f92298bbc5ab53816b3c7e3fe2837b29`；原栈门RC1，原因是可达的prebuilt core `panic_bounds_check`缺少stack metadata，不是已证明超过128KiB。原verifier要求Rust/core/compiler_builtins都有元数据，本轮保持其源码/合同不变。

原`verify-formal-abi.sh:478–482`已要求canonical HS重建core；首次手工命令遗漏了这项，因此仅是prebuilt-core诊断构建，不能称完整canonical profile。在同none-elf target/RFLAGS下补齐原要求的`-Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem`重新构建实际core：RC0，951224B ELF，SHA-256 `946802cf23671ed8cf0d9d7a76bc46b3fc456f6cb973ca7cafe966b66d6d5e18`。原assembly/metadata/callgraph门RC0，`_start`最大123984B/131072B，bootstrap trap0；原11个gate合同控制RC0。两次实际ELF与各原日志保留，不填造panic尺寸，不用单个prebuilt ELF声称未来优化保证。

## 缓存与记录更正

初次`final-legacy-hs-ir`返回RC0/fresh=true，实际重用baseline IR；该记录保持并排除最终候选门。仅清本项独有target的hivebase package后，v2实际fresh=false/全7个memory clobber；SoS候选也先清本项该package再重编。此缓存观察不是产品逻辑red。

初期SoS产物保全尝试假定Cargo顶层executable与deps产物同inode，实际Cargo复制因此assert失败；随后用实际bytes/SHA全等唯一绑定deps stem，保留retention erratum，没有重跑已有效编译。前四次Rustc命令未采集执行前runner文件SHA，完整argv/env/产品输入map与原输出存在；后续runner在执行前复制。记录不把post-Cargo产物核对或后补runner当作此前观察。

## 独立复核、归档与剩余范围

独立review逐字节逆变换核四文件仅原七个asm options与七行说明改变；实际IR/assembly/输入/ELF/栈回执9项读回全部通过，review未运行Cargo/Rustc或产品测试。这9项是证据绑定检查，不是新增测试。最终review树19文件/746816 logical B，原两轮freeze与本项复制前后/副本的path、mode、bytes、SHA全等；报告4250B SHA-256 `4b0d3270679b1d203819d802685779efb78006ab2263d568a2641c38f876581b`，freeze9605B SHA-256 `e2144ab69a1aeec8490b9e6071f4d29d23177685cb096d7b0526e7c956efa60b`。原metadata更正记录保留。归档`evidence.tar.xz`实际14961572B，SHA-256 `b5c3464b51c70c12471c0ca065482e3aead11eb0c4c8874da3ec56cad3e11256`；1476个payload文件、701个内容/权限相同的hardlinks，全实际成员与manifest逐项核mode/bytes/SHA（manifest SHA-256 `4a83739d7215461a66676457a6f608c8c09f0a3ff1c244fab1c0dc6996f371d1`）。归档验证后仅删除本项独有Cargo target的743文件/497150931 logical B；其与保全证据无inode重合，清理前后证据payload保持全等。清理回执位于仓库外`/tmp/scriptos-translation-fence-cleanup-20261007.json`，不再写入已冻结payload。本项不替代原exact-hart/VMID/ACK closure，不增加barrier框架，不开放B3 queue/终态或Native M1 producer/guest。完成后commit/push并继续原M1。
