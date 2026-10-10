# F1 当前 Native ABI14 文档同步

2026-10-10；task 5.5。`shared::kernel_abi::KERNEL_ABI_REVISION` 已为14，现行 [Native ABI v14.0](../../../../docs/interfaces/kernel-abi/native-abi-v14.0.md)要求 ELF、装配、StartPrepare/Commit 与 trap dispatch exact14；未改写条款继承v13，不允许ABI13 executable/descriptor运行。

本项只同步 tasks 2.2 与 implementation-plan F1 的两处当前说明，保留 identity v11.1、ProcessSelf v12.0 的交付历史；将tasks5.2/5.4的exact13修正限定为截至2026-10-07的事实。5.3任务正文逐字不变，其它已经同步到14的现行文档没有修改。

Root核两处current exact14及本地v14.0链接，重新完整读取635份产品源码核bytes/SHA不变，OpenSpec strict与限定diff通过。输入完整文件身份、Luna候选身份、验证结果与实际命令见[JSON](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261010-f1-current-native-abi14-docs.json)。Root应用与源码/文本核对actual RC0/chunk `0baf26`。

未构建或重跑Native/guest门。普通immutable Assembly/exact target、machine scoped grant、MM Prepared及完整F1/F2/M1仍按原任务开放。
