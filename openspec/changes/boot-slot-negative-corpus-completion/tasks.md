## 1. 既有 slot 合同的验证补全

- [x] 1.1 对照 boot-slot §3/§7 和现有 owner-side 语料，冻结缺失类别、每个输入应到达的校验阶段及合法正对照；保留初审 magic 与 post-repair signature-bit 证据的时间边界。
- [x] 1.2 在原测试模块加入 malformed/weak key、noncanonical signature 向量；核验其它字段有效且 key 已命中 roster，不能由 unknown-key/header 错误提前遮蔽目标分支。
- [x] 1.3 在原模块补齐 header 长度/version/algorithm 与 signed bundle range 的有限边界语料；只增加测试，意外通过另立实现修正。
- [x] 1.4 运行定向及相邻 host 门，保留实际数量/日志/SHA，清理自有 Cargo target；核 OpenSpec strict 和限定 diff，不把结果投影为 HS/DMA/QEMU 或 C5 普通用户验收。结果见[evidence/results.md](evidence/results.md)。
