# C5 普通 Native shell 与核心命令端到端 — 设计

## Status

PROPOSED；现有权威继续有效。建议在对应架构/规格门关闭前不能作为生产实现授权。

## Context
权威：[shell](../../../docs/architecture/execution/shell-and-command-execution.md)、[stream](../../../docs/architecture/system-services/terminal-and-io.md)、[D128](../../../docs/decisions/D128-interactive-activation.md)。依赖C/E/F和D真实登录。

## Decisions
- shell是package entrypoint，先校验StartupData及slots/type/revision和当前session/WorkspaceGeneration，再提交ControllerReady；attach只能由Terminal确认。没有固定PID或PM直启shell。
- parser只产生argv、redirection、pipeline结构。M1固定一个小语法：空白分词、单/双引号、反斜线、有界变量展开、顺序命令及pipe/redirection；命令替换、glob、脚本控制流和后台job若未实现明确拒绝，不部分解释后执行。精确语法与限额在本项规格门固定，不要求兼容bash。
- builtin仅处理本进程必须变化的cd/export/exit及显式env commit请求；外部命令经Action lookup启动。cwd是DirectoryHandle，PWD只是显示；PATH不搜索任意可执行文件。
- 本change的命令覆盖help/echo/cat/ls/pwd/mkdir、写文件、rename/unlink、symlink/readlink、env/容量、包安装/激活。snapshot/rollback/fork命令由H随其服务交付，显式shutdown由I交付；它们复用本change的普通Action入口，不反过来成为G出口前置。按操作矩阵固定集合，不为每个内部API造命令或在builtin绕过cap。
- 依[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)，快照只在停止用户应用后取得静止数据状态；fork默认与父本数据一致，成为独立可写、可持久恢复的数据分支，不创建新User或Workspace。rollback选择既有数据状态后执行干净启动并重新登录，不恢复旧进程/session。具体cut、manifest、持久格式与失败恢复仍由H工程设计，不在本change定wire。
- 依[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)，clean关机只证明数据关闭事实与选定业务审计已持久；最终维护审计尾部允许丢失。应用命令不得把clean扩展成所有shutdown事件均durable。
- 重定向先取得授权File stream；create/truncate已发生而launch失败时返回部分effect，不能假称跨VFS/Start原子。
- pipeline每stage拥有exact Action和自己的LaunchOperation；先预留bounded channels，连续StartCommit让stage实际并发，不读完p0再启动p1。shell及时关闭多余端点，等待每个exact ProcessHandle/CompletionRecord。
- M1默认pipeline status取最后stage，仍能查看其他stage结构化结果；不把transport error当应用exit code。中间stage启动失败：abort未提交项、停止已提交项、close endpoints，保证EOF/BrokenStream和有限收尾。
- Ctrl-C只对foreground exact handle集合RequestStop；无signal或kernel process group。foreground epoch变更使旧控制请求失效。
- exit/fault/ready或attach超时都回assembler激活收尾：禁输入、D90 shell/BoundToLauncher子项、close session/branch、scrub presentation→TrustedPresentation。不会触发machine shutdown或复用旧认证session。

## Validation
外部UARTharness走真实enroll/login→shell→命令；env更新只影响新进程、cwd/symlink、读写重命名重启、stdout/stderr重定向、三段pipeline吞吐超过channel容量以证明并发、slow-reader背压、partial-launch/child fault/Ctrl-C/shell fault/exit。harness以公开结果/typed evidence判定，不修改生产服务步骤或看打印成功词代签提交。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出G1, G2, G3的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
