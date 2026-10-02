# Start stack observation runner declaration

这是运行者声明，用来补充证据层级；它不是原始机器日志，也不是当时 stdout/stderr 的补录。没有另存初始检查的 raw 文件或 runner 脚本，现有 `pre-run-state-and-patch.txt` 记录的是 HEAD/Git 状态，不包含初始 Cargo target 检查。

运行者回忆并核对本次已执行的初始 gate 为：

```sh
if test -e /Users/lordcasser/workspace/projects/ScriptOS/target/start-stack-observation-owned-cargo; then
  echo OWNED_TARGET_EXISTS
  exit 41
else
  echo OWNED_TARGET_ABSENT
fi
```

当时工具调用输出显示 `OWNED_TARGET_ABSENT`，随后测试命令创建并使用该专属 target，清理记录见 `start-stack-observation/cleanup-du.txt` 与 `start-stack-observation/cleanup-result.txt`。初始 gate 的独立机器输出未保全；此声明不改变该限制，也不补造时间戳或原始输出。
