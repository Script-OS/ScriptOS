# BP3 节点 PM TargetFailed 的受限回复

所选 loader 请求的节点启动在原 Assembler LA/MM/PM 同次路径中完成。PM `TargetFailed` 是已有的可释放 Start authority 的精确终态：Assembler 关闭原本暂存的本地 Process observation，不绑定 Started 节点，保留同一 Namespace Reply 并以 `Unavailable`、零 payload 回复。loader 将该结果交给 `LoaderRun.complete_launch(None)`，使 `Requires` 后继阻塞；不把失败当作 Started，也不再发起第二个 Start。初始 loader 启动失败与其他无法证明已释放资源的 PM 状态仍走原 fail-stop。

Namespace FSM 的错阶段拒绝和零 payload 定向测试通过，`scriptos-system-services` host 库全组 513 项通过。使用既有冻结 Native profile 与独立临时 Cargo target 的 assembler 和 loader ELF 编译通过；完整离线 producer 的本次固定源码复核另行记录；真实 Guest 仍选 fixture。此片不处理其它 LA/MM/Package 失败后的继续服务能力，也不完成 BP3/M1。
