## 1. 拒绝分类修正（已实施；host 隔离验证）

- [x] 1.1 重验 RandomInterface §5、共享 decoder、生产拒绝分支与 exact caller/profile gate，确认最小改动范围。
- [x] 1.2 修正合法 quality 不匹配的 provider status；定向执行 malformed quality 与合法不匹配两类拒绝，验证 counter、output 和 Buffer effect 不变。
- [x] 1.3 执行相关 host、适用 production build/栈门及 OpenSpec strict，按实际层级记录结果并清理专属 Cargo 缓存；不以 source assertion 或旧 QEMU 代签新行为。

执行层级、命令与限制见 [evidence/results.md](evidence/results.md)。
