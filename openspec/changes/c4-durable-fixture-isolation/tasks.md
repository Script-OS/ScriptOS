## 1. Durable fixture path isolation

- [x] 1.1 在 `package_raw_durable_tests::new_image` 的 PID+纳秒路径上追加 host-test `AtomicU64` Relaxed 序号；保留 formatter create-new/no-overwrite 行为。
- [x] 1.2 使用默认并行线程池运行现有两个 durable 测试，确认原 midstream failure 测试与同 helper 的 durable publication 测试均通过；保存完整日志和退出码。
- [x] 1.3 清理本次私有 Cargo build cache，保留目标审计目录中的原始日志和 RC 文件；范围仅是宿主测试 fixture 路径隔离，不包含 QEMU/生产运行验收。
