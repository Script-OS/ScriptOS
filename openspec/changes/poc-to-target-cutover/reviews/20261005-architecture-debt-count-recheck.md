# 架构债务计数修复独立复审（2026-10-05）

接受 `cd05cdae` 的限定计数修复。Root对已发布脚本独立执行36组外部正反对照，全部符合预期；修前/修后真实default/details四次均仍RC1，808/800与624/610没有因工具修复消失。原[P2计数结果完整性](../../architecture-debt-count-result-integrity/proposal.md)4/4仅在此门闭合。

| ID | Task/spec接点 | 证据与结论 |
|---|---|---|
| RR01 | 1.1 原缺陷/输入 | 原8次复现固定3fd95724，保留wc错误被管道吞掉的四次RC0；本轮不修改或重新标注原日志。 |
| RR02 | 2.1 计数执行 | wc直接读取与原printf相同的完整匹配行，加末尾换行；移除中间管道后if保留wc失败状态，stage=wc/category/status诊断并RC2。here-doc变量展开不把源码行重新作为shell程序。 |
| RR03 | 2.1 结果解析 | 去前导空格后只接受完整decimal，空/非数字立即stage=parse RC2；前导零归一不改数值，正常一/二行计数保持。 |
| RR04 | 2.1 可比较范围 | POSIX test的非负检查显式拒绝超范围，stage=range RC2；最终没有9位人工上限，合法1000000000正常进入原比较并拒绝超限。仅digits检查不足的边界已闭合。 |
| RR05 | 2.1 状态/范围 | count成功才进入原limit/REGRESSION/CLEARED/DEBT逻辑；扫描/分类/pattern/scope/baseline与12类调用保持。无新增service、capability、parser或runtime入口。 |
| RR06 | 2.2 真阳性/正常空 | 真实wc的一行、二行和无匹配各跑default/zero/details：一/二行均current1/2、limit0 RC1；空输入三次正常RC0。二行details含两条原匹配。 |
| RR07 | 2.2 执行失败 | wc空/0输出且RC2两类，各三模式，共6次都RC2并stage=wc，不签收失败process_context状态或打印整体成功。 |
| RR08 | 2.2 无效成功输出 | wc成功却输出空、非数字、超范围decimal，三类各三模式，共9次分别stage=parse/range RC2；没有条件比较诊断后继续假成功。 |
| RR09 | 2.2 格式/合法范围 | 前导空格+0001及1000000000两类，各三模式，共6次正常归一/比较，仍RC1，不把合法大数当工具错误。 |
| RR10 | 2.2 原错误门 | rg执行失败与PID分类awk失败各三模式，共6次仍RC2并原category诊断，整体通过结语不出现。早前已完成的两个独立项目保持。 |
| RR11 | 2.2 真实门 | Root修前98e34101、修后c572c3f4各default/details实际RC1；pid_message_ipc808/800、raw_hpa_gpa624/610。修后455 eligible源码SHA前后相同，无抬高baseline或隐藏真命中。 |
| RR12 | 2.3 发布/收据 | 实现checkerSHA45f76a84…与Git逐字相同。实施提交7路径含其P2代码/收据/状态及意外纳入的Root B1 plan段；后一引用已由c572c3f4独立B1报告/证据闭合。Root36组与owner15组分别计数，不将后者算独立执行。 |
| RR13 | formal verifier | checker调用边与set-e保持，可正确拒绝计数不完整；真实超限仍阻止正式门。没有重跑完整host/cross/ELF、签名raw或QEMU，不能声称full formal/新盘重启完成。 |
| RR14 | OS/M1待交付 | formal profile原3项、legacy block原4项与B1签名producer/双VM consumer仍open。后续继续实际task/spec审计和实现交接；本项不代签C5登录、shell、普通应用及app/deps闭环。 |

36实际调用=12个条件×3模式；另4次真实门。一个首次静态预检的字面命令断言错误在执行任何checker前终止，修正后实际结果逐案保全，不能把它说成OS测试失败。完整原输入、argv/RC/stdout/stderr、同源哈希、真实details与发布patch见[便携收据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/debt-count-result-recheck-20261005/README.md)。本轮Root未改产品实现、baseline/profile、签名输入或任何其他任务checkbox，未执行Cargo/QEMU，整体OS审计继续。
