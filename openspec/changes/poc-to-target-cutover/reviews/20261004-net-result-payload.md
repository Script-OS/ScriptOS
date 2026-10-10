# 旧网络 H 结果载荷逐项复审（2026-10-04）

确认独立P2：[legacy-net-result-payload-integrity](../../legacy-net-result-payload-integrity/proposal.md)，4项未实施。`fc16f68b`增加样本指标后结果需40字节，原Message载荷只有32，app发送前bounds panic；PM读取同一越界范围也须一起收敛。本轮只新增审计/提案/导航，不修改产品、原RTT/HPA/DMA任务或正式架构。

## Task/spec 逐项核对

| ID | 要求/接点 | 当前实现和证据界限 |
|---|---|---|
| NR01 | 原40-byte Message合同 | shared struct/layout明确sender/recver各4字节、payload32，总长40；不是40字节业务载荷。 |
| NR02 | H结果必须容纳字段 | net_protocol声明末尾均值32..40，七字段40字节，与实际32冲突。 |
| NR03 | 原RTT修复来源 | `fc16f68b`为app加28..32样本数和32..40均值、PM加offset32读取；原5/5及23host/cross仅是历史证据，未宣称当时guest已运行。 |
| NR04 | app编码 | net_test:165–171七条赋值，第七条范围越界；无论成功或失败都走RESULT，ipc_send尚未执行。 |
| NR05 | 当前host观察 | 原Message/impl/layout与七条原赋值摘录，在正常、失败、空样本、大ticks四种输入均bounds panic；前六字段已写，PASS只表示确认错误现状。 |
| NR06 | PM结果消费 | h_app_round:4934–4940按offset32读u64；不是发送端改完就能正确消费的旧decoder。 |
| NR07 | PM读取机制 | payload_u64调用payload_u32(off/off+4)，后者add/read_volatile，无范围检查；静态需要32..40，超过payload末端。本轮不执行越界读，不声称guest已在PM观察到UB。 |
| NR08 | peer已有guest日志 | 冻结687728B日志，LF物理7305行8帧byte-exact/rx8192/sample8/avg9616503，7306行net_test:171 PANIC；来自实施任务既有QEMU，本轮新guest运行数为0。 |
| NR09 | guest来源限度 | 日志与source缺陷一致；隔离运行目录缺上述四份核心源，无法独立比较构建时源SHA。日志未含外层RC，不从EOF/SRST缺失推测退出码。 |
| NR10 | 固定帧长重复字段 | 当前rx_bytes由rx_frames×1024导出；去重即可在32内保留吞吐、帧数、样本数和完整ticks，无需扩大Message。 |
| NR11 | 紧凑模型控制 | 三组局部模型验证正常、空样本、u32/u64全宽值往返，共32字节；仅布局可行性，不是产品codec或已修复guest。 |
| NR12 | 样本可用性 | count0与avg None和count非零/合法零ticks应分开。审计控制覆盖空/非零/大值，完整同源codec与真实零回归留实施任务。 |
| NR13 | HPA修复分工 | peer的f571914b解决MM/IP镜像冲突，retained H已到本panic；本项不重开镜像地址，也不代签完整VERIFY/B收口。 |
| NR14 | DMA及B读盘分工 | DMA反向切换验收及B `/disk/bin/cmp` virtio InvalidArg各独立；本项只H结果，不据此裁定B错误根因。 |
| NR15 | 当前证据层级 | 4源+16契约/收据执行前冻结（12同采集HEAD、8当时foreign文档）；1 compiler身份/1observer编译/1运行/2strict，共5成功命令，7观察=4错误现状+3模型控制；0原tests重跑/Cargo/RV64/new guest。 |
| NR16 | 最小范围和出口 | 原net_protocol/app/PM codec与回归，4unchecked。验证前置漂移因peer更新HPA evidence而RC1，未开始编译；改为4核心源守卫，20输入保留原时间快照。专属observer归档回读后删除。正式登录/shell/app-deps不由本项签署。 |

## 判断与边界

发送端的Rust切片赋值在原第七字段开始之前拒绝范围，不是观测到越界写。PM原volatile读取缺少同一容量义务，是本合同的接收端缺口；本轮只读其摘录与范围，不执行该读取。host fixture使用本进程拥有的Message及中性Samples值，不触碰固定VA、IPC、驱动、帧关联算法或设备。

原RTT修复的帧身份关联目标仍成立，问题出在结果集成。新项目不改原五项勾选/证据，也不以旧23项host和RV64 check覆盖结果运行。Atlas的PM缓存签名仍为旧三项返回型，实际源为五项；本轮按冻结文件与SHA判定，没有使用旧坐标作证。

证据见[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/net-result-payload-20261004/manifest.json)：原20输入、peer日志、10份exact摘录（7编译/3 PM静态）、完整observer/源码/输出、5命令与前置失败记录、清理收据。验证器只读归档字节，不导入或运行其中代码。publication另外冻结导航和最新HPA收据，标作后采而非原观察依赖；保持并行M1文档及实施源码。
