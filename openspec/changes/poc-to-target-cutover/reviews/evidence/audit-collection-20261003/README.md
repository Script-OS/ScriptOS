# Audit collection 审计证据

基线 `9b1eb136b3f1d4d9649c22f7fe44d3c75535e64f`。本目录是审计证据，不是实现或新的启动验收。

- `inventory.json`：48项声明、物理fn行号、Cargo target/cfg、source SHA；声明本身不是通过结果。
- `host/runner.json`：32条实际命令、42项实际名称与计数；逐命令原stdout/stderr完整保留于`host/raw-logs.tar.gz`，64成员的SHA/长度见`raw-log-members.json`，零失败/忽略。6项Wait/uaccess overlap不运行。
- `host/pre-run.json` / `post-run.json`：25个测试输入与HEAD前后SHA；stable绝对Cargo/RUSTC、locked/offline、64MiB host线程栈。
- `host/cleanup.json`：本项cache初始不存在，post-run存在，再测量934548KiB并删除RC0、确认不存在；不能把post的存在状态误读为清理失败。
- `context/`：运行前baseline/supplemental输入记录及Git blob/工作副本摘要；并行M1设计不是本轮implementation authority。
- `slices/index.json`：22份有界物理源码切片及原C4文档的SHA/范围；tab编号和原空白行不做格式重写。C4文档是引用旧证据，本轮没有重新验证冻结工件或运行guest。
- `validation/`：本项与umbrella的OpenSpec strict及链接检查；只读校验不表示apply。
- `verify.py` / `manifest.json`：只读核对文件、日志计数、输入与cache清理；不触发Cargo、signer或guest。

纯codec/helper14项，arena/ledger host机制27项，capability机制1项。Audit bin host main为空，没有专属测试；ProductionRuntime/FormalRuntime未发现直接执行AuditDrain copyout的专属host测试。以实际类别说明证据，不以host绿灯代签RV64 copyout/硬件fault或C5持久sink。
