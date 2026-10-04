# StartPermit terminal observation 独立复审证据

复审修复提交 3320ef0a，测试源码基线 9b0cbb9c。原四项 task 按[20 项报告](../../20261005-startpermit-lifetime-recheck.md)限定接受。

`bundle.tar.gz` 保存 554 个 text inputs、一个目标 JSON、38 条盘点记录对应的 35 份独立 owner/合同快照及重复记录对账、10 份历史 formal recipe 输入、host 原命令/输出与统计修正、实际 C4 kernel ELF、stack/symbol/objdump、原 AWK 图与深度输入/输出、plan/image、strict 和辅助脚本。`manifest.json` 对每个成员及 archive 给出字节数和 SHA-256，`scope.json` 明确范围。

在仓库根执行 `python3 openspec/changes/poc-to-target-cutover/reviews/evidence/startpermit-recheck-20261005/verify.py --current` 复核 archive 与当前自有报告和导航片段。验证不依赖已清理的 Cargo/source 副本，不把后来 HEAD 当作已执行的基线。

Host 1,271 次执行 / 1,116 个唯一测试通过；两个编译及两个 libtest 产品命令均 RC0。原 audit runner 计数断言 RC1 和遗漏三个 should-panic 成功的 1,113 项旧名单保留，完整 1,116 项从同一原日志重解析；未重跑测试。实际 C4 kernel bootstrap 63,200/65,536、51 S1 roots 和打包门通过。cycles/unknown 两个 checker 的 RC1 是预期拒绝。

未执行全 formal、十一根 profile/签名/guest、普通 PM/真实 trap、硬件 scrub/RFENCE、DeathJournal 或登录/shell/app-deps。
