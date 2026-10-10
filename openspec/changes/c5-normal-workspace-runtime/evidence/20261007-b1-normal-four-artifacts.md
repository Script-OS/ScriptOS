# NORMAL4 原 owner 组合与 Assembler 必要启动下界

父提交 `c72f1f4739c270d4e574b57f0b775fec32410765`。本片交付 pre-kernel PM/MM/Audit/Assembler 四根组合，消费已记录 2.3.4 的必要资源下界；不将构造事实当成运行授权。原 2.2/2.3/2.5、2.3.4 的实际释放责任、M1 继续开放。

## 实作

`M1NormalRootArtifacts` 只组合三个原 Foundation artifact、原 Assembler artifact 和 checked Assembler profile。输入为四 ELF、四部署 policy、四 detached provenance、同一 CatalogBinding、独立 trust roster、显式 memory。PM/MM 用原 `system=false` builders，Audit 用原 owner；固定 image object3/7/11/15、roles1/2/3/11、直接依赖0/1/2/4。部署 workspace/generation 一致、版本非零、stack 对齐，四 epoch 同一且非零。

原 SYSTEM9 的 QEMU RawStore provider roles/masks 门抽为同文件 helper，在原位置调用且不改变接受范围。NORMAL4 同样要求 RawStore/Audit/Package/SYSTEM Assembler实际roles6/3/8/11、原 Package7/Assembler511；另要求 NORMAL side/role11。getter 每次沿原 owner 重验 profile/plan/image，独立外部 key roster按 PackageRevision 复验四份签名，无 cached approval、新 runtime owner 或 kernel fallback digest。

`minimum_startup_memory_usage` 的 Assembler 分支适用于两侧，Package 仍 SYSTEM-only。验证实际 StartupData 的 Entry、零 argv、NoEnvironment、有效 Assembler provisioning；完整旧 Head `MAX_BYTES=154660` 向 64KiB allocator页取整为196608B，即每一原4KiB计量维度48页，不随 Catalog 长度缩小。原 source 的 NORMAL synthetic fixture 改用 Assembler Entry/provisioning及独立48页预期，不以 generic Entry 绕过下界。

Native Entry 的 allocate/deallocate、Decommit、Release、`is_released`、Ready 顺序字节未改：源码 SHA-256 `15d515bce6d3e27fc04afc170f98928d2347fd599aadb4a0b8eca8b98c1101fa`。本片未执行真实 MM 释放、退款或 Ready/guest 生命周期，2.3.4 的这部分保持开放。

## 实际门与因果反例

| 门 | 实际结果 |
|---|---|
| host v1 | RC101 / 6.516718542s，E0603误引用私有角色常量；源码/log完整保留 |
| final source-v2 packaging lib | RC0 / 15.894772042s，181通过、18 ignored，fresh=false |
| PM / MM / Audit / NORMAL Assembler 原 RV64 builds | 均RC0/fresh=false；11.983166583 / 0.807952333 / 11.985785209 / 12.138024041s |
| 四实际 ELF exact ignored gate | RC0 / 1.159326375s，1通过、198 filtered，使用同final host binary/fresh=true |
| 独立 SYSTEM-only Assembler 分支 mutant | RC101 / 2.678763167s，1失败/198 filtered，fresh=false；同四 ELF，在static-only root3应Err3处错误返回Ok |

18 ignored包含新增四 ELF test，该项已单独执行；其余17项未在本片显式运行。final host binary10861752B，SHA-256 `9c9db9d39ca0c6503c9e28692a45f32ddafa7baa98cea38c51d4d7ec70c61a6f`。共享target的host路径已被后续mutant编译覆盖；按各门在覆盖前保留的副本核身份。mutant binary10862008B，SHA-256 `e1ec33dd84c3dfb08b87b132a960c49ded56263ca6d21f7c4d47fbd4e64afe08`。

| 实际 ELF | bytes | SHA-256 |
|---|---:|---|
| PM | 43416 | `f789fecf527e4616f98d0047d7b80722971d4f33237d67d81603451c707dc387` |
| MM | 679496 | `f1ac65fa481bfd3be5e06721e686e04a10544b5b528cf201352a8a2678408d95` |
| Audit | 45272 | `505edb3c4fe62231589341d7889c15939578c81bf88b50cc57b49966363e1864` |
| NORMAL Assembler | 128448 | `24e17b79346b11854a1ebdc0678c14315b393a72e4389577b34f647755e50a01` |

使用 pinned nightly-2026-07-20、自有JSON RV64 target、build-std core/compiler_builtins、release、原PIE/codegen flags；PM/MM原普通linker、Audit/Assembler各自原linker，features `c4-memory-import,m1-boot`。只有 Assembler include emitter输出 `normal4-assembler.rs`（3382B，SHA-256 `e943300be5c10bf3f96610be4f2a673593484b94bb39261321082689f0722584`）；其余三个driver的compile_input字段仅额外fingerprint该辅助文件，env无该include输入。argv/env/原JSON、runner-before SHA、artifact与输入before/after均保留。

## 下界与反例范围

| root | static V/P/R pages | 必要启动 V/P/R pages |
|---|---|---|
| PM | 26/16/24 | 26/16/24 |
| MM | 189/153/187 | 189/153/187 |
| Audit | 354/344/352 | 354/344/352 |
| Assembler | 98/75/96 | 146/123/144 |
| workspace | 667/588/659 | 715/636/707 |

精确下界正控、static-only Assembler拒绝、四根各三维少1页的12反例、workspace三维少1页的3反例通过；Catalog最小header/MAX长度均需同一48页增量。mixed object/workspace/generation/epoch、错误side/role/provider profile、错误Entry/缺provision/损坏binding/带argv/environment、错误epoch/空/重复/错误signer roster拒绝。

四组实际 plan/context/handles/image/provenance/facts 共24parts完整保留。公开fixture workspace2/gen1/identity1/charge1、Catalog146B、epoch7、signing seed0xA5、synthetic NativeBuild/provenance；memory仅投影原QEMU SYSTEM发布roles1/2/3/11的ceilings及原workspace/reserves，未增预算，也不是最终NORMAL provisioning批准或资源freeze。

source-baseline669、v1/v2/mutant各671；final只改5 owned inputs（3修改/2新增），其余666原输入全同。mutant相对final671仅一个文件的一条分支变更，测试/ELF/policy/roster完全一致。Cargo metadata归档为最新自有target union（818files/1812633B），不冒称逐进程依赖trace；externalregistry/sysroot及原host smoke临时生成文件不是完整hermetic快照。

## 保全与后续

归档包含早期失败、固定源码/输入/driver/实际输出/因果反例及有限只读review。Root独立160项/0失败；冻结leaf123entries/93regular/6895489B，freeze24404B SHA-256 `58d41407ccea01dc0a0c141fac822d536c4be53e035d29f7ccc5d2582ba6c1fe`，外部QA497B SHA-256 `e96e862c85e7d83e98a6750824c8b14029a3329fde2eb287e3083408be81704b`，5/0。原leaf before/after与归档副本123rows的kind/mode/bytes/SHA全等；这些是只读字节核对，不是新增产品测试，也未独立重算Ready/签名。

[证据归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261007-b1-normal-four-artifacts.tar.xz)8391868B，SHA-256 `8c9d752880e91afc325a1c612e38cbce236eb7c19faec4a7f7f90560d52e9a35`；3688payload files/2408按内容及mode去重hardlinks，manifest SHA-256 `0f7fb8ff2a6613aaba0d9297456c1df8862d7b988a0e1f3e12771d4070a24c22`。完整archive实际member mode/bytes/SHA与合法hardlinks已验证；随后仅清理本片自有Cargo target，1368files/629257686logicalB、无证据inode重叠，清理后payload仍全等。固定证据目录不再追加；实际archive/cleanup/commit/push/remote SHA及最终strict receipts保留外部，不形成归档自引用。

下一项为原2.3.3 complete-source bulk shape；3.1.13 receiver-local Buffer/Invocation/custody/Budget/Audit/deadline/terminal继续开放。最终唯一provisioning、SYSTEM9与NORMAL4同输入、两实际kernel/finalmanifest/source/privatehandoff、整代物理freeze、Head普通launch/Wired RPC/guest仍需原后续slice，本片不声称这些已交付。
