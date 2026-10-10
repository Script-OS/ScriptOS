# NORMAL harness wait 终态逐项复审（2026-10-04）

确认一项限定 P2：**child 自然返回 `128+SIGUSR1` 后，迟到 USR1 会把已完成结果误记为 timeout，并再次请求终止旧 PID**。`normal_retry.sh` 的隔离 wrapper 观察和 `run.sh` 原 wait 接缝摘录都确认该分支。已立[wait 终态判别项目](../../legacy-harness-wait-terminal-disambiguation/proposal.md)，四项未实施任务；产品脚本、原项目勾选与架构正文未改。

原 [进程归属项目](../../legacy-normal-harness-process-ownership/proposal.md)仍为部分实施，4/5 项已勾，真实 QEMU task2.1 尚未完成。它已去掉按名终止的旧行为，本缺口是其终态后不能再 signal 的独立接缝，不将整个修复判作无效。原 NORMAL preflight 缺 boot ELF，kernel/HPA 重叠仍沿独立项目；本轮没有补产物、运行 QEMU 或验收登录/shell/app-deps。

## 输入与实验范围

冻结 HEAD `d5b970eb1c7aebaa58845a66e2b0ee0c91f1ac80`。13 项输入含三脚本和一项 Python test/helper，共四项源码输入，冻结字节均与 HEAD 一致。原 Python 版本、三脚本 `sh -n` 和原八测试执行前后守卫全部输入；六项观察也由同一 guard 核对，无 SHA 漂移。Luna 清单与 SRST/provider准入/导航收据仅在出版采集，不追记为原测试输入。

原八测试再次通过，实际分类为 **七项动态 wrapper +一项源码字符串断言**。它们通过 Python 模型替换 `run.sh`，不运行真实 runner；测试中的迟到信号控制让原 child 返回 0。

新增六项宿主观察：一项复用既有 `HarnessFixture` 的 wrapper，五项执行 `run.sh` 的三个精确摘录（一个 stop 函数、timeout setup 和 wait 语句组）。wrapper 副本沿原 helper 重定位日志、在 wait 返回后设观察 gate，再加入信号请求 recorder；mock child 仅将已有失败 7 改为可控输入。runner 副本在 wait 结果赋值后插 gate，以可控 child 代替 QEMU。归档保留原源码、摘录 SHA、变换脚本与完整观察输出；**不宣称执行了完整 run.sh**。

对已经回收的 child，recorder 记录原 kill 请求并抑制实际信号；对真正仍存活的受控 sleep，原 stop 路径发送 TERM/KILL 并等待回收。没有实际 PID 复用、未知进程被终止或 guest 故障证据。控制器只持有本轮 Popen/fixture child，完成后清理私有 FIFO/临时目录，未建 Rust/Cargo 编译缓存。

本轮记录五条 CLI 检查（版本、语法、八原测试、提案 strict、umbrella strict）RC0，另六项观察的 shell/Popen 均返回0；**不是新增六项原测试，也不是十一项 guest 验收**。独立 Popen 的随机临时目录不是原 QEMU argv；原 task2.1 要求的实际 argv/guest 仍缺失。错误现状观察通过只确认缺陷，不能充当修复 PASS。

## 按 task/spec 核对

表内 R=`crates/boot/run.sh`，W=`crates/boot/normal_retry.sh`；物理行号来自冻结字节。

| ID | 合同与接缝 | 当前实现、结果与边界 |
|---|---|---|
| HW01 | 原 tasks1.1/1.2，creator authority | 三层脚本已保存直接 child PID并去掉全局按名查找；本轮不重复立该旧缺陷，也不更改其原 task 勾选。 |
| HW02 | 原 design:15，完成后不再 signal | 明确要求 wait 正常完成后的迟到超时不得再终止旧 PID；新的同值终态观察直接核此条款。 |
| HW03 | 原 task1.3 与八 tests | 七项执行 wrapper、一项只匹配源码字符串；原 suite通过不能覆盖真实 run.sh 或全部合法 child 退出值。 |
| HW04 | wrapper 私有 FIFO/producer/watch | 八原 tests覆盖输入、失败后重试、TERM、真实超时通知及无关同名 child 存活；本轮重复结果不提升为 guest 验证。 |
| HW05 | 原迟到测试；test:347 | 使用自然成功0，未命中 status==USR1_WAIT_STATUS；这解释原测试PASS与新缺口并存。 |
| HW06 | W:33、52、223–230 | USR1 latch独立置1，wait结果另保存RC；两个值不能证明 child尚未终结。 |
| HW07 | **P2：wrapper同值终态**；W:227–229 | child自然返回158，已回收后释放gate，迟到USR1使原分支请求旧RUN_PID一次，并把第一轮158改报124；下一轮成功。记录器抑制该旧PID信号。 |
| HW08 | W重试及清理 | 原wrapper仍正常收口至下一轮/最终0；该观察不证明hang或未知进程死亡，只证明终态身份再次被请求signal及结果改写。 |
| HW09 | runner setup；R:1986–1988 | 本轮宿主 SIGUSR1=30，派生值158；原动态表达式逐字摘录，不把数值写成跨平台ABI。 |
| HW10 | **同根因runner接缝**；R:1997–2003 | 已回收child返回158后迟到USR1，原wait分支调用stop_owned_qemu并改为124；仅这一摘录路径执行，不重复立项。 |
| HW11 | 原stop；R:563–568 | 原函数请求TERM、KILL再wait；上述终态案例记录两个旧PID请求，实际信号被adapter抑制，未复现PID复用。 |
| HW12 | 自然成功迟到控制 | runner child返回0再收到USR1，最终0、零kill请求；限制缺口在数值同值分支，不将所有迟到信号描述为失败。 |
| HW13 | 同值终态无信号控制 | child返回158且无迟到USR1，保留158、零kill请求；单独非零退出没有被改写。 |
| HW14 | 普通失败迟到控制 | child返回7再收到USR1，保留7、零kill请求；新任务不能把所有非零/timeout归一而丢child结果。 |
| HW15 | 真正等待中断控制 | sleep child确认仍存活时USR1中断wait，原stop发送两次信号、回收child，最终124；修复不能为避旧PID请求而取消真实timeout清理。 |
| HW16 | stdin/interactive接缝；R:716–727 | 静态核显式fd3复制stdin、QEMU wait后清PID，再清tail/echo。该段未执行；不能由default wait摘录代签interactive UART。 |
| HW17 | 原QEMU task2.1 | 仍unchecked；既有receipt记缺boot ELF、preflight1且未构造QEMU argv。当前HPA冲突沿原项目，未新建另一个启动阻塞项目。 |
| HW18 | 既有SRST/provider准入收据 | d5b970eb的SRST四项已勾，收据记10 scheduler+7 host场景及RV64库、初次E0463/45.7MiB清理；b3dee3db的provider准入四项已勾，收据记17host/RV64及24.7MiB清理。只同步导航，本轮不重跑或完整复审这些修复。 |
| HW19 | 准确计数与输入时序 | 13冻结输入/4source，3精确statement/function摘录；八原tests=7dynamic+1string，六新observations=两缺陷+四控制，五CLI checks。两项修复/导航补采另记，不虚构完整runner/guest证据。 |
| HW20 | 审计出口与最小范围 | 一个P2提案、四unchecked任务；只提交报告/提案/证据/导航，无脚本/原tasks/规范修改。wholeOS审计保持active，正式登录/app-deps仍依原C5交付。 |

## 保全与复核

[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/normal-harness-wait-result-20261004/manifest.json)保全13输入、原测试日志、三个摘录、observer脚本/controller、六观察、Luna有界清单及导航前字节。临时child/FIFO已回收，无编译二进制/Cargo cache；不清理其他worker目录。

```sh
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/normal-harness-wait-result-20261004/verify.py
python3 openspec/changes/poc-to-target-cutover/reviews/evidence/normal-harness-wait-result-20261004/verify.py --current
```

verifier只读ZIP字节，不执行归档脚本；current只报告输入漂移，不产生新测试或启动事实。
