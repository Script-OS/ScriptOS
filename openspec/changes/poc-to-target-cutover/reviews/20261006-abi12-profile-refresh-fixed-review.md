# ABI12 当前根工件 profile 同步复核（2026-10-06）

固定 `9cb73b95f49065f02e05abf860ccdf1700f0f1d7`（父 `9363f2e1`），按原[制品对账任务](../../formal-profile-artifact-reconciliation/tasks.md)1.1/1.2复核。接受当前十一根actual ELF的唯一checked profile同步；完整formal/signed raw/guest任务1.3、2.1、2.2保持开放。该提交只有profile、tasks追加、实施MD和tar.xz四路径，D90产品WIP不在其中。

| 原验收接点 | 固定证据 |
|---|---|
| 1.1：原比较失败 | 原正式调用RC1停在profile比较，13组3689次passed执行/10 ignored；尚未到正式boot/kernel、栈/债务/signed raw/guest。早期watcher的0B候选不作为实际profile。 |
| 1.1：来源闭包 | normal/build producer闭包381项归10个workspace crates，逐项匹配父9363 Git bytes/length/SHA。sos-kernel/lifecycle WIP不进入该producer来源；不能以命令HEAD代替产品输入身份。 |
| 1.2：完整两次官方producer | 两份候选各140799B、SHA `507c287766eefdc8e89b444589de46f27230a2201d26ea9c5f5f641ea9fe85f9`，两次RC0、逐字相同且等于fixed Git checked source。除原cleanup删除的公开provenance fixture路径定位到保全副本，原完整十一根ELF/toolchain/codegen/linker/参数保持。 |
| 1.2：全部差异 | 仅roles6/9/10/11各三字段：RootImagePlan、ExecutionContext、PackageRevision digest，共12处。按字段精确还原父行后全部源码字节相等；ABI12、十一根RootImageBytes、roles/grants/依赖/窗口/预算保持。 |
| 1.2：实际工件 | 与F1保存的actual十一根完整ELF比较，只有raw-store/Identity/Credential/assembler四份变化；不从摘要猜测原因。PackageRevision继续绑定actual完整工件，原exact profile gate保留。 |
| 原后置验收 | 本片没有Root重新跑producer/Cargo。后续同源D90正式调用已越过profile，最终仍在三项原债务RC1；它不补signed raw或guest。1.3/2.1/2.2不因数据同步或host计数关闭。 |

Root/Luna对原归档逐项读回413 payload及manifest，共414文件；actual两候选/checked source、381固定源码、argv/RC与任务状态均核对。归档的DER是原脚本公开0x53 provenance test fixture，与raw boot signing key明确分开；曾误分类并跳过成员SHA的库存初版保留，核固定脚本/argv后纠正，最终413/413验证成立。未访问本地raw私钥路径。

原[实施记录](../../formal-profile-artifact-reconciliation/evidence/20261006-abi12-artifact-refresh.md)/[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/formal-profile-artifact-reconciliation/evidence/20261006-abi12-artifact-refresh.tar.xz)为1644732B、SHA `be4be15776af80a2a7d63ea52b447b655ac5b5d34dc5a22b6d6f636ccdde1f46`。独立固定库存和纠正历史见[本轮证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/abi12-profile-refresh-fixed-20261006.tar.gz)与[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/abi12-profile-refresh-fixed-20261006-manifest.json)。本轮未产生Cargo residue，不修改产品或复写旧工件。
