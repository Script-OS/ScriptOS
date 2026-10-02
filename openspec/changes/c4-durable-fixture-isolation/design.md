## Context

`package_raw_durable_tests::new_image` 先调用 `packaging::raw_store_image::build_raw_store_image` 创建完整镜像，再读回内存并删除临时文件。Formatter 经 `AtomicNewFile::create` 使用 create-new；若目标路径已存在，返回 `OutputAlreadyExists`，不会改写未知文件。当前路径由 `process::id()` 与 `SystemTime::now().as_nanos()` 组成，同一宿主进程中并发调用仍可能获得同一时间值。

## Goals / Non-Goals

**Goals:** 同一测试进程的每次 `new_image` 调用获得不同的路径，同时保留跨进程区分分量和 formatter 的 no-overwrite 保证。

**Non-Goals:** 不改变 formatter 或 RawStore 实现；不引入重试、sleep、全局临时目录协调器、新依赖、测试序列化或生产行为。

## Decisions

1. 在 `package_raw_durable_tests` 模块增加 `AtomicU64` 序号；每次 `new_image` 用 `fetch_add(1, Ordering::Relaxed)` 取一个序号，并把它追加到现有 PID 与 Unix 纳秒时间分量后的文件名中。序号只区分本进程并发调用，不用于同步或安全判断。
2. 保留 `build_raw_store_image` 的 create-new 作为最后防线：路径意外预存时继续失败，绝不删除或覆盖未知文件。
3. 在正常并行测试线程池中同时运行两个调用该 helper 的现有 durable 测试；不使用串行标志。检查测试产物成功创建/清理并验证原先失败测试不再因路径碰撞失败。

## Validation

- 运行 `cargo test -p scriptos-system-services --lib durable_ -- --nocapture`，使用默认测试线程池运行两个 durable 测试。
- 记录命令、退出码和完整原始日志；本项只验证宿主 fixture 路径隔离，不声称 QEMU、正式 ABI 门或生产存储行为验收。
