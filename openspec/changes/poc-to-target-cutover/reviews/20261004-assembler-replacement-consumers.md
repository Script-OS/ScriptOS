# 装配器替换后的消费者与 provider 归属逐项复审（2026-10-04）

当前源码确认两项限定 P2：**替换 provider 换键或失败后，下游保留失效绑定并继续提供**；**跨 entry 同键被准入，移除或失败回滚会注销另一个存活 provider 的键**。分别立[替换依赖者失效](../../legacy-assembler-replacement-dependent-invalidation/proposal.md)和[歧义键准入](../../legacy-assembler-provider-key-admission/proposal.md)，各四项任务未实施。原旧效应撤销与传递移除已完成的范围保持独立。

本轮只执行保留 VERIFY/F1 核心的宿主摘录；NORMAL 不运行该 reconciliation。D39/D42 的平面键已由 D71 取代，正式图使用 consumer-local exact bindings 并支持多版本。本结论不宣称普通启动、登录、shell 或运行期 `/app`、`/deps` 已验收，也不要求为旧表示新增 owner/ABI。C7 若直接删除旧路径，可用删除及正式替代 consumer 证据关闭债务。

## 当前源码与执行边界

冻结 HEAD `2ac652cf8379a906ed987198c7384685db7617c9`。23 项输入含六项 source/Cargo、三项既有 fixture helper，其余是合同与原修复文档；当前 D40 索引含并行文档工作字节，其余冻结输入是否等于 HEAD 逐项记在 [input-index](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-replacement-consumers-20261004/input-index.json)。全部执行命令前后守卫这 23 项，没有 SHA 漂移。后补 Luna 合同清单和导航收据只供出版/状态对账，不追记成首次编译输入。

执行既有 `make_fixture.py`，生成当前 assembler 六个原函数、IPC-REG 两个原 handler，加原表声明、完整 asm_protocol 和必要常量，共 **18 个精确摘录、八个原函数体**。既有 `host.rs` 字节原样作为前缀，审计观察只追加独立模块；原源码与既有测试文件未改。独立 Apple host rustc 编译一次，dep-info 仅含四个生成的 fixture Rust 文件，完整源码出处由源 SHA、摘录行号和字节比对证明。这不是完整模块或 sos-services crate 构建。

adapter 用独占 168-byte 宿主 backing 代替固定 VA/HPA，用受控 store 保存格式有效的 graph/package/content 字节；revision 是 synthetic key，不执行真实 BLAKE3。registry 的表与 register/deregister handler 来自当前源码，Message/reply/lookup transport 是 fixture，发送方共同 ASM_PID；没有真实 IPC、进程停止、store 或 guest 执行。

10 项既有宿主回归通过，六项新增 exact 观察各一项通过：四项断言错误现状，两项为成功控制。**缺陷观察通过不等于修复通过。**三条 OpenSpec strict 通过，总 13 条命令 RC0。没有 Cargo、RV64、QEMU、正式状态机、普通 launch 或登录/shell/app-deps 执行。生成器仍带旧的“No replacement-effect scenarios are included”文本，本轮明确以实际 host 前缀、追加模块、选择参数和原输出为范围依据，不沿用该过时限制声称未测替换。

## 按 task/spec 核对

表内 A=`crates/sos-services/src/bin/service_assembler.rs`，REG=相邻 `service_ipc_reg.rs`；行号来自冻结物理源。Atlas 的缓存行号只用于定位，实际 `provider_name_of` 在 A:1181，不能采用其旧 1072 行号作为代码位置。

| ID | 对应合同与接缝 | 当前实现、结果与范围 |
|---|---|---|
| AR01 | 原 F1/NORMAL 分层；A:207–214、295–302 | quiet 分支进入不返回的 NORMAL loop，F1 在其后调用；本轮只执行 reconciliation 摘录，未运行固定 F1 脚本、NORMAL launch 或 formal preparation。 |
| AR02 | D40；decisions index:51 | 仍需 effect 可撤销、consumer 先撤、受影响子图及同图冷启动收敛；当前两项都由这些已有不变量定位，不增加正式规范实体。 |
| AR03 | D71；workspace lifecycle:12–14、authority §2.11.2 | typed identity 分离与 consumer-specific exact bindings 是目标；legacy 全图唯一不适用于正式多版本图。本轮两个导航页不承载替代规范。 |
| AR04 | 原 replacement tasks 1.1–1.4 | 四项已勾；源码确实在 load_pkg 覆盖前注销旧键。本轮十项既有 host 回归再次通过，未重跑其原 RV64/guest 收据。 |
| AR05 | 原 transitive tasks 1.1–1.4；A:996 起 | 四项已勾；移除分支使用有限反向可达闭包。既有三层/共享/合成环/重复移除测试通过，不把该 PASS 扩大到替换分支。 |
| AR06 | graph/package 格式；lib asm_protocol、A:709–743 | MAX_ENTRIES/MAX_KEYS 均四，graph168B/pkg80B；观察最多三 entry，合法长度/magic/count 与 CODE_MAGIC。synthetic revision 不是真实内容认证。 |
| AR07 | 图快照及旧记录；A:723–739、770–795 | 新 name/rev 先快照；替换清自己的绑定/注册，随后覆盖 revision/re_attach；没有先固定其他 entry 对旧 provider 的绑定集合。 |
| AR08 | **P2：换键影响下游**；A:755–760、770–795 | A 从提供 A 键换成 D；B 依赖 A，C 依赖 B。增量键 `{B,C,D}`，B/C active且绑定used，旧 A 已 NotFound；同图冷装配仅 `{D}`，B/C失败且无活绑定。 |
| AR09 | 替换失败与 L-Raise；A:837–909、969 起 | 新 A 提供 D 但依赖 E 缺失，新/旧 A/D 键均撤掉；增量仍提供 `{B,C}`，冷装配 `{}`。这是 AR08 的失败分支，不重复立项。 |
| AR10 | 同键成功控制 | 同 entry 换 revision、仍提供 A，B/C 链的最终活跃键与绑定匹配冷装配，均 `{A,B,C}`。旧模型不追踪 provider generation，不能由此证明正式 immutable old-instance 语义。 |
| AR11 | 未动 revision 与不自动重试；A:755–760 | 该跳过规则使已经失效的 B/C 继续 active。既有 failed revision 不自动重试回归仍通过；修复应区分本次显式图变化与自主重试，不一律重装全表。 |
| AR12 | **P2：跨 entry 同键撤销归属**；REG:371–415/419–447 | register 只覆写相同 key 的唯一记录，两 entry 的本地 reg 均 true；移除 A 后，B active/reg=true，但其 D 键 NotFound。增量 `{}` 与余图冷装配 `{C,D}` 不同。 |
| AR13 | provider 名推导；A:1181–1192 | 同键 A/B 都提供 D，registry 不能区分共同 PID；C 在原表上先绑定 A，移除 A 会撤 C，即使 B 仍在图内。同键归属须在 effects 前消除歧义，不能新增表后假称旧绑定正确。 |
| AR14 | 失败回滚污染 live provider；A:969–992、REG:419–447 | A 已提供 D，新增 B 也提供 D但依赖 E 缺失。B L-Raise 注销 D，A仍 active/reg=true且lookup缺失；冷装配也有同样矛盾。冷/热一致本身不足以证明 effect isolation。 |
| AR15 | 唯一键失败控制 | 改为 B 提供 C且依赖缺失 E，其回滚只撤 C；A 的 D 保留，增量与冷装配同为 `{D}`。与 AR14 对照把根因限定为同键 effect 混叠。 |
| AR16 | 准入与测试假设 | graph/load_pkg只检查格式与容量，未拒绝跨 entry 同键；原 replacement evidence:13 明说 assumes graph-wide unique provider keys。所查合同没有已执行的唯一准入，也没有定义跨 entry 覆盖所有权；不能用测试假设关闭缺口。 |
| AR17 | 原项目与分拆 | 原报告末段已将消费者失效/重名 owner 留为待审债务；限定当前 changes 的机械短语清单未找到独立承接项，不作全仓语义不存在的断言。两个新项目共八 unchecked tasks。 |
| AR18 | 对照与选择精度 | 十项原 host tests（六观察 filtered）；六 exact 命令各 1 passed/15 filtered。四错误现状观察、两控制，逐条保存 JSON状态与stdout；只比较声明的活跃键/绑定，不把历史 failed/inactive 强求等同。 |
| AR19 | 收据同步与证据分类 | abc14faa 的 audit-record 文档同步四项已勾；README/plan按当前收据同步。旧 assembler 八项已完成范围与本次新增八项分开，引用收据不算本轮 RV64/QEMU/typed Audit 重跑。 |
| AR20 | 出口与清理 | 两项 PROPOSED；只有报告/提案/证据/导航提交，产品、原tasks/spec/架构正文未改。observer/dep-info先归档回读后清理，无Cargo cache。整体 OS 审计和用户执行闭环仍继续。 |

## 证据与复核

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-replacement-consumers-20261004/manifest.json)保存 23 项冻结输入、18 摘录、既有 host 前缀、六观察、完整命令/输出、binary/dep-info、Luna清单、补采合同及导航改动前字节。只删除本轮编译产物的重复副本；其他 agent 的源码、设计和索引内容保持。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-replacement-consumers-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-replacement-consumers-20261004/verify.py --current
```

verifier只读归档字节，不执行 ZIP 中的源码或二进制；current仅报告输入漂移，不产生新的启动或测试事实。

实施追踪（2026-10-04）：[歧义键准入项目](../../legacy-assembler-provider-key-admission/evidence.md)已在旧图任何效应撤销前完成包预检和重复键拒绝，17项宿主回归及RV64平铺服务构建通过。上文AR12–AR16是修复前冻结观察；替换后的下游消费者失效仍由独立项目处理，真实guest受启动链阻塞未复验。

后续实施追踪（2026-10-04）：[替换依赖者失效项目](../../legacy-assembler-replacement-dependent-invalidation/evidence.md)已在旧绑定覆盖前固定受影响闭包，15项宿主回归及RV64构建通过。上文AR08–AR11仍是修复前观察，不作为当前正确性断言；真实guest仍待独立启动阻塞解除。
