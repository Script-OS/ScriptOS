# Implementation Plan: 普通shell与公开命令

> 状态：G1 Native Shell、G2 File/Env Actions、Namespace User Action及G3 pipeline已接线；联合Guest尚未验收。本文件是umbrella plan的逐片展开，不是第二份进度账本。从这里领取一个前置已满足的切片，投影到当前tasks并在plan回填证据。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/apps/src/bin/shell.rs`（既有语义/模块入口；不代表目标已实现）
- `docs/architecture/execution/shell-and-command-execution.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/apps/src/shell_parser.rs`
- `docs/interfaces/userspace-contracts/m1-shell-v1.0.md`

## Ordered slices

### G1 — 普通ShellAction与最小语法

| 项目 | 合同 |
|---|---|
| 前置 | C4/F1/F2/E2/E3机制接口及D3 admission出口具备后，G1最小原shell consumer与D4/F3同批实现；语法可先host开发 |
| 交付与提交点 | 按InteractiveShellEntryContract校验StartupData/slots、发ControllerReady。parser固定word/单双引号/转义/$NAME/pipe/三种重定向，记录quote对展开的影响（单引号literal，双引号允许env）。builtin仅help/cd/export/exit；空变量展开仍有界，不做glob/substitution/jobs。 |
| 拒绝/失败/恢复 | 坏引用/空pipeline/不支持操作明确报错；parse不产生capability；exec前必须Action lookup；秘密不入history。 |
| 必须验收 | 与D4/F3使用同一真实shell联合验收：T1语法/UTF-8或raw bytes既有字符串边界与限额；T3真实认证后键盘命令、未Ready无输入、exit/relogin返回可信登录。三者分别满足各自全部门后才关闭各自切片。 |
| 交接给 | G2/G3 |

上述领取顺序修正关闭原[G1交接环审计项](tasks.md#2-g1交接顺序)，不改变普通Start、admission、ControllerReady、namespace/env/stdio或失败清理合同，见[有限文档证据](evidence/20261010-g1-handoff-cycle.md)。没有第二shell、probe或新owner；G1/D4/F3的真实实现与联验仍未交付。

### G2 — 文件、环境与包命令consumer

| 项目 | 合同 |
|---|---|
| 前置 | G1、E2/E3、F4 |
| 交付与提交点 | 以普通Actions交付最小ls/cat/mkdir/touch/write/cp/mv/rm、env查看/持久commit和package install/list/activate；pwd/cwd由Directory句柄、非字符串权限。固定每命令argv/帮助/退出码与实际服务操作；管理snapshot/power命令由H/I各自交付。 |
| 拒绝/失败/恢复 | 命令不能借shell身份扩权；目录symlink逃逸/readonly app/bin写入拒绝；部分write/cp返回实际提交及错误，不能报全成功。 |
| 必须验收 | T3由真实用户命令完成D111文件/空间/环境/包链；T4权限与越界；记录公开consumer操作，不把内部测试helper当命令。 |
| 交接给 | H3/I3管理入口、J1 |

### G3 — 重定向、并发pipeline与中止

| 项目 | 合同 |
|---|---|
| 前置 | G1/G2、C1/C4、F5 |
| 交付与提交点 | 先建有界channels/文件stdio，再连续启动各stage形成并发，关闭shell多余端点。默认返回末stage code，其他Completion可查；Ctrl-C通过ForegroundEpoch停止exact成员。已发生文件truncate不被后续Start失败掩盖。 |
| 拒绝/失败/恢复 | 第n阶段失败停止前n-1个、全部close；consumer早退触发broken pipe；输入只有一个消费者；无/tmp文件pipe、无进程组、无固定PID。 |
| 必须验收 | T3超channel容量的producer→多stage→file，比较输出与partial counts；T4早退/中间crash/部分Start/旧Ctrl-C/EOF，全部Process/handle/credit对账。 |
| 交接给 | H/I用户入口、J1 |

## 当前实现投影

- Shell `SOS.SHELL.v1!!!!`已有真实9slot Entry、固定buffer parser及四个builtin（`crates/system-services/src/shell_runtime.rs`）；`export`写原Session后读取实际EnvView，`exit`关闭session/references/windows。File Actions `SOS.FILE.v1!!!!!`沿实际cwd/VFS/stdio实现ls/cat/mkdir/touch/write/cp/mv/rm（`crates/system-services/src/file_actions_runtime.rs`），稀疏9slot/Core7extras；不把其他绝对根伪映射到data。
- G2 `env`/`env commit`普通Action已合入（`crates/system-services/src/environment_actions_runtime.rs`、`environment_runtime.rs`、`workspace_client.rs`）：分享Shell原typed Session ServiceReference的READ|COMMIT；base写入复用domain9原Head CAS，同op先查History重放，成功推进同Session base/overlay。
- Namespace查找/启动、真实第4 Move context及pipeline已接入`crates/system-services/src/shell_action.rs`：相邻ByteChannel端直接Move给children，Shell异步泵外部stdin、末stdout及各stderr并处理partial counts；ForegroundEpoch中止和partial-start收尾复用原owner。每stage启动前才取得cwd/EnvSession context，原SDK三stage定向Host在32slot内完成（ABI35基线14、峰32、回14），未增加额度。
- 当前定向Host与实际RV证据不代表认证后Guest交互、完整pipeline压力/失败验收或G1/G2/G3完成。完整七根仍缺checked Namespace→后端能力出口，见[namespace布局](../../../docs/architecture/storage/namespace-layout.md)；父切片保持开放。

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。
