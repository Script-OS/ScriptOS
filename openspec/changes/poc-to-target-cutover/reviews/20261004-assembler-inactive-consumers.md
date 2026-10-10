# 旧装配器 inactive 消费者逐项复审（2026-10-04）

本轮在 37c7571b 的替换失效修复之后，按原 task/design、D40 和当前实现继续核对移除/替换/新增的组合边界。基线为 9e0ddf67；原替换失效项目 4/4 已勾。本报告不重开其任务，而将保留消费者的恢复缺口拆为独立 P2 [legacy-assembler-inactive-consumer-reconciliation](../../legacy-assembler-inactive-consumer-reconciliation/proposal.md)，4 项待实施。

证据冻结 25 个输入：3 个生产 Rust 源文件、2 个 Cargo 元数据、7 个原测试文件、13 个契约/导航文件。24 个与基线 HEAD 相同；唯一差异为其他 worker 持有的 `docs/decisions/index.md`，冻结其工作区字节，D40 行与 HEAD 相同，未修改该文件。所有执行前后冻结输入 SHA 均未变。Atlas 返回 reconcile 的旧行号与部分未解析调用，本轮仅将其用于局部定位，判断依照冻结源码字节及物理行号。

## 逐项核对

| 编号 | task/spec 对应点 | 当前事实与结论 |
|---|---|---|
| IR01 | 替换失效 task 1.1，边界 | `rust_main` 的 quiet/NORMAL 分支进入服务循环；F1 才驱动 `reconcile`。本轮观察是保留旧核心，未证明 NORMAL ordinary launch 错误。 |
| IR02 | D40，状态原因 | Entry 分别记录 inactive 与 failed；`remove_entry` 设置 inactive，`l_raise` 设置 failed。两者不能合并解释。 |
| IR03 | 键准入约束 | 新图先复制 name/revision、完成 package/content 预检与重复键拒绝，再撤旧效应。原17项准入回归通过。 |
| IR04 | 替换失效 task 1.2 | 新增 `dependent_closure` 在固定表上由存活图内绑定求反向闭包；本轮19段原摘录含9个函数。 |
| IR05 | D40，撤出顺序 | 移除时先标记并解绑全部受影响消费者，再注销其键，最后回收 provider。原10项撤出回归通过。 |
| IR06 | 替换失效 task 1.2 | revision 替换根的闭包在整批重装配前固定，防止新图消费者顺序先于 provider 时遗漏旧边。原15项替换回归通过。 |
| IR07 | D40，组合更新 | 移除发生在替换闭包之前；移除已清掉消费者 bind。后续闭包没有这些旧边。确认恢复缺口。 |
| IR08 | 替换失效 task 1.2，skip | 同 revision 且不在 affected 的条目直接跳过，没有区分 inactive 与活跃未动条目。确认恢复缺口。 |
| IR09 | D40，冷启动收敛 | 单次将 A 的 provider 键交给新 entry D，B/C revision 不变：增量只有 A，冷图有 A/B/C。错误现状观察1。 |
| IR10 | D40，移除与替换组合 | 单次移除 A、将已有 E 换成提供 A 的新 revision：B/C inactive 且无绑定，增量只有 A，冷图有 A/B/C。错误现状观察2。 |
| IR11 | D40，显式后续更新 | 移除 A 后，再显式装配原 A/B/C 图：A 已重建，B/C 仍 inactive，冷图却全部活跃。错误现状观察3。 |
| IR12 | L-Raise，失败不重试 | 三个差异场景中 B/C 均 failed=false；不能以 failed revision 不自动重试作为差异理由。 |
| IR13 | revision 变化控制 | provider 交接时同时改变 B/C revision，当前重装配得到完整 A/B/C，与冷图一致。控制1。 |
| IR14 | 缺失依赖控制 | A 持续缺失时 B/C inactive、无活跃键，与冷图活跃键集合均为空。控制2。 |
| IR15 | 原替换修复控制 | 同 entry、同 provider 键而 package revision 改变，B/C 恢复绑定，冷/热键一致。控制3。 |
| IR16 | failed 不自动重试 | 原宿主用例继续证明 failed revision 在依赖出现后保持失败；新项目保留该规则，不借恢复 inactive 引入自动重试。 |
| IR17 | 原任务回归覆盖 | 实际运行15项替换、17项准入、10项撤出；三套共用原10项，不能宣称42个独立用例。追加观察程序也单独运行原10项，随后只运行6个新增观察。 |
| IR18 | 提案验收 | 新项目及 umbrella 两次 strict 通过；此次仅建立提案，不勾选实施任务。 |
| IR19 | 执行与产物边界 | 宿主 adapter 保留原函数体，以模型 store/registry/固定VA替换真实 IPC。未执行 Cargo/RV64 构建、QEMU 或 guest。自有观察二进制经归档回读后删除。 |
| IR20 | 长期目标边界 | 正式 typed graph、login/shell/普通 app-deps 仍需自身路径验收；不由保留 F1 的宿主结果签署 OS 完整启动。 |

## 已确认 P2

`reconcile` 的移除阶段（778–788）调用 `remove_entry` 后，B/C 的存活边已被清掉；替换阶段（793–804）只以 revision 改变的剩余条目为根。进入 same-revision 分支（846–849）时，仍被新图需要的 inactive 消费者不在 affected 中，于是被跳过。三种合法图更新均复现，无需伪造环、故障注入或重复 provider 键。

新图按 provider→B→C 排序，排除了消费者先于 provider 的列表边界。B/C 未发生 L-Raise；问题是移除导致的停用状态不能在显式图更新中恢复。原消费者失效修复已覆盖“活跃消费者因 revision 替换必须先撤”，本项处理“已停用消费者在新图中再次可满足”的不同状态转换。

## 实际证据与限制

8 条宿主命令完成版本读取、三套原回归、19段摘录、观察程序编译、原10项控制及6个新增观察；加上两次 strict，共10条成功命令。6个新增观察为3条错误现状和3条控制，分别报告实际键集合、inactive/failed 与 used 绑定。错误现状断言通过表示问题已被稳定观察，不能作为修复成功。

最初证据收集预检误用了不存在的 crate-local Cargo.lock，RC1发生在运行测试前；随后按文件清单改为仓库根 Cargo.lock 并完成上述执行。该工具准备错误单独记录，不计入产品失败或成功测试。原测试 helper 的描述字符串仍称无替换场景，实际摘录只有源码、场景来自调用它的 host/cases；本报告以实际运行日志为准。

25个输入、19段精确摘录、原 adapter、新观察源码/输出、命令记录、归档回读与清理记录见[证据 manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/assembler-inactive-consumers-20261004/manifest.json)。未调用测试签名私钥，未修改生产源码、原任务或架构正文。本轮没有真实 IPC/process stop、RV64 guest、完整 NORMAL runner、普通 `/app` `/deps` 或正式多版本绑定验收。
