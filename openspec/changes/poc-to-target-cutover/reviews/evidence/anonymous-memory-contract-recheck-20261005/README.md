# AnonymousMemory R1–R4 独立复验

固定修复 deefa672；完整源码、十个变更快照、原 owner ZIP、host 原输出、四个 compile-only fixture 和两个实际 RV64 ELF 见 evidence.tar.gz。Cargo caches 未收入。302 次 host 执行、287 个唯一身份；两条 E0133 是预期拒绝。此证据不代表整代 formal、签名、guest 或普通登录/app/deps 通过。

运行 `python3 verify.py` 可仅从本目录读回摘要、源码和结果，无须原 target 缓存。命令记录保留原绝对路径，不将读回声称为可移植重放。
