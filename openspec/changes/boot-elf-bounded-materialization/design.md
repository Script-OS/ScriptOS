# 设计边界

沿现有 `ElfLoadMapping` 与 relocation policy 完成两阶段构建：小且有界的 LOAD 描述先验证；完整输入通过后才一次构造 page template。由 root/kernel caller 显式提供其既有最终 mapping ceiling 和追加角色数量，不从 ELF 猜 stack、startup 或 page-table ownership。复用同一解析事实和几何算法，禁止另写第二套 ELF parser 或导出无来源的 checked token。

单 mapping 必须满足 shared 的64MiB ceiling；规范化 file-backed source 累加、root startup page 和 host usize 转换全部 checked。总量上限不是最终 signed bundle 的容量证明，bundle owner 仍检查 headers/objects/全部 roots。保留现有权限、页别名、入点、relocation 与角色窗口语义，所有失败在大块 image allocation 前返回已有 structured error。

验证使用小文件、大但已知越界 memsz 和有限数量超限 LOAD。以 1 MiB 申请上限的计数 allocator 证明准入错误路径无大块分配，不执行可能 OOM 的样本，也不把 allocator request 计数称为 RSS。原有合法 fixtures 与真实构建产物另核结果 bytes/digest 不变，完整结果见[evidence/results.md](evidence/results.md)。
