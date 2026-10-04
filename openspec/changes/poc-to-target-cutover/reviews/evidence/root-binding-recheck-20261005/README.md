# VM root-binding 独立复审证据

复审提交 45b0d3fd，测试源码基线 70e4b739。原八项 task 与 R1–R4 按[20 项报告](../../20261005-vm-root-binding-recheck.md)限定接受。

`bundle.tar.gz` 保存 554 text inputs 加一个目标 JSON、owner/合同盘点、host 原命令与输出、正式构建日志、完整 ELF、stack/symbol/objdump、原 AWK 图与深度输入/输出、plan/image、strict 和辅助脚本。`manifest.json` 对每个成员及 archive 给出字节数和 SHA-256，`scope.json` 明确验证范围。

在仓库根执行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/root-binding-recheck-20261005/verify.py --current`，复核 archive 与当前主审自有报告、导航片段。验证器不要求实现方文档永久不变，也不把后续 HEAD 变化当成已重跑测试。

151 次 host 执行 / 86 个唯一测试通过；独立 C4 kernel ELF、bootstrap、51 S1 roots、打包资源门通过。未运行全 formal gate、签名、QEMU、硬件 RFENCE/SMP、十一根 guest 或普通登录/shell/app-deps。两个 checker 原负例的 RC1 为预期拒绝。
