# M1 PM 静态调用图根覆盖

`M1-PM-STATIC-ROOT-COVERAGE-01`，基底`c0e6ae2019b79fdcd95553a75373ca4cec58dd3f`。
Native22 Wire审计发现，原51个runtime ROOT没有覆盖旧`formal_handle_pm_capability`
（包含Acquire/typed Close）和直接`dispatch_formal_ordinary_pm_discovery`。
原53门通过不能证明这些分支的完整closure；此前未发现运行失败或栈越界。Wire已对新
Discover做一次性完整图补证，本片独立把两条实际route纳入原长期enforced roots。

## 最小实现

唯一修改的checker为`crates/boot/verify-formal-abi.sh`：原root list加入两alias；完整图
生成后、原depth执行前，内联检查runtime ROOT总数53与两个alias各exact1，避免漏掉
ROOT后没有执行对应depth却得到绿色。原51项保留，加上独立bootstrap与restore-prefix，
由原53项变成55项。没有新增模块或重复alias fixture，沿用原long-v0解析等完整fixtures。

原AWK算法、全部SIZE/FUNC/CALL/UNKNOWN/ICALL、5个BOUNDARY、递归上界、missing-size/
unknown失败门、496KiB runtime预算与16KiB retained dispatcher/assembly prefix reserve
保持。没有把新route设为boundary，也不通过搬移或扩大预算避开callee。53是本片原51
加2的验收名单数量，不是Process/HandleTable或业务容量。

## 原工件与当前checker绑定

713项产品输入逐份保持Native22 Wire最终map；checker不在该713或原producer711集合。
没有Rust、ABI、profile、golden、容量或owner变化。复用Wire最终v13的actual-linked
SYSTEM/NORMAL Kernel与Boot，原compiler receipts和公开dep-info副本仍在output/logs。
原Cargo缓存已在Wire提交后清理，不声称其原路径仍存在或本片重新编译。

SYSTEM Kernel3189824B/`e9dfbae316391e46a4d3dd9f5f4d38cab823a44c293a7fc58108ba79d10a8be4`，
NORMAL3174248B/`0ff6eb17d61e5ebdf1b1b7403f044235ce471a9b90b78a532d924a7b11cd89c4`；
Boot991248B/`14c2135bca97aa2de62bfaceed42dfd90465131788e04d2bfc0f66ffc0a677be`。
本轮从新checker提取完整原Kernel块、原fixtures和实际LLVM工具，对两个ELF重新执行；
不是借用旧53门结果，也没有fresh producer/SourceCaller/Host/Guest的新运行结论。
opaque Source、raw、private key/handoff均不读/hash。

## 完整静态门与对抗负控

`sh -n`通过；两侧完整新Kernel块RC0、checker/工具/ELF/713源前后稳定。实际55项结果
Counter逐name/value/multiplicity等于旧53项加两项：

| 新runtime ROOT | SYSTEM | NORMAL |
| --- | ---: | ---: |
| formal_handle_pm_capability | 98240B | 98240B |
| dispatch_formal_ordinary_pm_discovery | 19552B | 19552B |

两actual新完整graph仅多两ROOT行；移除这两行后，全部原图行连顺序逐字相等。原bootstrap
65456/65296B、runtime max248400B、restore0与BSS各30904320B保持。这些是各route独立
closure，不将两个互斥分支深度相加。新完整53 runtime根另外用原AWK输出全部hottest paths。

生产内联membership片段逐字提取，在完整实际图执行以下负控，每侧均保原非ROOT行：

- 对每个新alias，漏掉它时重复一个旧root、重复它时删除一个旧root，总数仍53；四项
  分别因该alias不满足exact1而拒绝，另一个新alias仍exact1。
- 删除或重复一个旧root，两个新alias仍各exact1，总数52/54分别拒绝，独立验证count门。
- 对每个新route实际发射的Runtime深层callee，删除SIZE或追加未映射UNKNOWN；保完整
  53 ROOT/预算/边界/递归，原AWK明确在相应新root报missing-size/unresolved-indirect。

两侧合计24次执行：4个完整正向（membership、全图带path depth各侧一次），20个预期
失败负控，实际return code及失败原因全部匹配。新负控使用完整图；原AWK fixtures全部
保持并已在完整Kernel块重执行。没有过滤callee、缩roster或把预期失败当作产品失败。

共同trap prefix沿同一actual ELF/asm及Wire v8证明绑定：current kernel stack reload之后
retained assembly0，dispatcher1008B，在原16KiB reserve内。两新增分支完整保留路径分别
99248B/20560B，各自的runtime部分落在原507904B域，不搬预算。只有checker变化，原实际
汇编和产品源逐字保持，故本片复核其公开ELF/证明pins，不虚构再次测量或runtime peak。

## 精确收据与范围

本地证据目录`target/evidence/m1-20261018/m1-pm-static-root-coverage-v1/`：

| 收据 | bytes | SHA256 |
| --- | ---: | --- |
| before.json | 123826 | a6fdc915f01ae92257990691ac0998bd0e95c59e1c009e25e356dc8b9c19342b |
| checker-candidate-v1.json | 118087 | c392f79dfa6fe38896dbf41d24ed850a62907be457b124028f6b01758d4c1e59 |
| checker-candidate-v1.patch | 1513 | 80870e1929dc44c3a8b6f25f4d3c6427e4c47f7c8adc7e21fbc4988c0b95d51b |
| resources-v1/receipt.json | 8781 | f8aa39e8518134d8b22ff641d9f721e5d5cb3dbdbe1c47e5c3cfcb8daa431ea4 |
| coverage-controls-v1/receipt.json | 25423 | 3e71272f62f330fbc9ef295823ab382b0378f53893acf67ce4b6af2a2ac77b9a |

独立复核仅关闭这项自动静态覆盖债；Root冻结checker/full patch、两份实施文档与四审查
账本，核本地链接、两个OpenSpec strict和diff后单独commit/push。本片不产生Cargo残留；
只保公开graph/收据/日志，未扩大默认包或安装工具。

健康PM的真实ExitOperationId/阶段观察与单目标bounded ProgressReclaim、完整有界
DeathJournal先接收→exact ACK、Assembler持久consume、typed target Close/槽回收、原
Unhealthy+ordinary Pending有界整代尾、生产Device/Boot transport、完整第7/8/F1/F2/
Guest/M1继续开放。原始缺口和Wire一次性证明见[Wire证据](20261018-ordinary-pm-discover-wire.md)，
后继顺序见[handoff](../handoff-20261017.md)。
