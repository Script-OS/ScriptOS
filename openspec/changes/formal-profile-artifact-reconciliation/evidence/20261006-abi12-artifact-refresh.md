# ABI12 的当前制品投影同步（2026-10-06）

D90 验证使用原 `verify-formal-abi.sh`，十一根重新构建后在 checked profile 比较处 RC1。13 组 host 结果共 3689 次通过执行、10 ignored；尚未到 formal boot/kernel ELF、调用图、栈、债务、签名 raw 或 guest。此失败保留，不把它归为债务门通过。

沿该次 xtrace 的完整官方 `build-c3-profile-source` argv 两次重放，十一根 ELF、compiler/codegen/linker/cargo/provenance 参数不变，仅将已被原 cleanup 删除的公共测试 seed DER 定位到保全副本。两次 RC0，候选逐字节相同：140799 字节，SHA-256 `507c287766eefdc8e89b444589de46f27230a2201d26ea9c5f5f641ea9fe85f9`。checked source 从完整实际候选复制，未手填摘要。

全部差异限 role 6/9/10/11 的 `root_image_plan_digest`、`execution_context_digest`、`package_revision_digest`，共 12 个字段；其余源码字节逐字节相同。ABI12、十一根 RootImageBytes 摘要、角色、权限、policy、窗口与预算保持不变。与 F1 归档中的实际十一根 ELF 比较，只有 raw-store、Identity、Credential、assembler 四份完整 ELF 改变；不推断它们完整制品变化的原因。PackageRevision 仍绑定实际完整制品，继续保留原 exact profile gate。

从 packaging 与 SYSTEM roots 的 Cargo normal/build dependency 闭包归纳 10 个 workspace crates，保全 381 项 producer inputs，逐项 length/SHA 核对固定 `9363f2e14423c1257b0a5a9af11f2c1190943684` Git 字节。此闭包不依赖 sos-kernel；D90 的 lifecycle WIP 未纳入本提交。原 formal 645 项输入库存另外明确标记该未提交 overlay，不冒充固定 Git snapshot。

早期 watcher 只保全了原临时 profile 写入前的 0 字节快照，明确不作为候选；完整候选来自随后两次官方 producer 重放。实际十一根 ELF、两份完整候选、失败日志、argv/RC、381 源码、字段 diff 与读取核对在[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/formal-profile-artifact-reconciliation/evidence/20261006-abi12-artifact-refresh.tar.xz)。包内 413 个 manifest 成员逐项读回核对；证据包字节与 SHA 见下方收据。

证据包 1644732 字节，SHA-256 `be4be15776af80a2a7d63ea52b447b655ac5b5d34dc5a22b6d6f636ccdde1f46`。

本片只同步原 1.2 的当前同源投影。完整官方复跑由同源 D90 修复继续，1.3、2.1、2.2 保持开放；签名 raw/kernel root 回读、当前新盘/同盘重启、mount/Head/record 与 C5 激活未由两次 producer 代签。编译缓存为 D90 自有同一目录，继续复用，最终验证和 ELF 归档后清理，不动共享 target。
