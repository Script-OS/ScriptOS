# 文件系统实例状态的 Rust 所有权边界

## Why

fs 全局状态补查确认一项 P2：公开 safe 的 `ramfs::global()` 返回进程全局 `Rc<RefCell<_>>` 实例，而 registry 的 `init/register/look_up` 直接访问全局可变 TABLE。它们依赖单线程、单写者及初始化顺序注释，却没有在公开接口表达这些前提。调用方可以用完全 safe 的 std 线程代码分别取得同一状态；registry 还允许一个线程发布含 `Cell` 的非 Sync descriptor，另一个线程重新取得并调用它。

RamFS 每次 global 访问都重新构造 `&mut Option<RamFs>`，即使初始化已完成；之前返回的共享引用可以仍然存活。UnsafeCell 不消除这个独占借用义务。三份 `forbid(unsafe_code)` consumer 仅生成 metadata、均被编译接受，局部 `RamFs::new()` 跨线程移动的对照则以 E0277 拒绝。未运行这些函数，没有实际并发或 UB 观察。[逐项审计](../poc-to-target-cutover/reviews/20261004-filesystem-state.md)保存15项原串行测试和完整证据。

## What Changes

取消 fs 库公开 safe 的隐式全局可变状态路径。让实际 VFS 服务持有原 `RamFs::new()` 实例，并沿现有请求处理链借用它。已跟踪生产源码只注册、不查询 registry；优先删除未消费的可变注册路径和对应初始化调用，不为保留支架新建实例 registry。保留仍被消费的纯后端说明和不可变 mount 表。

源码修复已实施；验证层级见 [evidence](evidence.md)。不考虑旧 API 兼容，不新增 thread context、状态服务、authority 或第二张表，不把 `Rc` backend 扩展成跨线程共享文件系统。现有 inode 保留、宽 offset 和 FAT 目录 offset 的三个修复项目继续独立处理。

## Capabilities

`skip_specs: true`。这是已有 FS-VFS/FS-RAM 库与实际消费者的 Rust 所有权修正，不发布新的系统能力或 wire。原机制说明由 [fs README](../../../crates/fs/README.md)持有；语言依据为 [UnsafeCell 的别名与并发条件](https://doc.rust-lang.org/stable/core/cell/struct.UnsafeCell.html)和 [Send/Sync 约束](https://doc.rust-lang.org/stable/nomicon/send-and-sync.html)。

## Impact

修改 `crates/fs` 的全局入口、初始化及导出，以及 `crates/sos-services/src/bin/service_vfs.rs` 的实际实例消费链。GO 后的正常请求继续共享同一实例；shutdown 进入批准等待后，晚到 FS 请求结构化拒绝，不再从嵌套 IPC 等待中重入文件系统。复验合法实例使用、旧全局旁路的编译拒绝和实际 RV64 消费者；主线 guest 未运行。正式 VFS/Environment、普通登录、shell、`/app`/`/deps` 仍由原 C5 项目负责，本项不开放 C5 apply。
