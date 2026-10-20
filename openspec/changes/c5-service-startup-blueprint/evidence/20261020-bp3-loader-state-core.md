# BP3 默认 loader 状态核心：局部收据（2026-10-20）

## 输入与范围

输入为当前 `codex/bp2-initial-selection-20261020` 上已提交的 BP1 DAG v3、BP2 Selection journal 和 F2 普通 SYSTEM launch 代码。本次新增 `crates/system-services/src/service_loader.rs`、`service_loader_tests.rs`，从正式 `system-services` 库导出。它是同一个常驻 loader 后续要使用的状态核心，不是独立服务或第二个 launch owner。

`LoaderRun::new` 对完整 DAG 做 parse 与独立 workspace/预算/节点 admission，失败不产生可推进实例。固定数组上限沿用 `MAX_NODES`。每次 launch/stop 在原 owner 调用之前保留非零 operation ID；结果未知时只保留原 ID，不生成替代请求。PM 确认 Started 后才使 `StartAfter` 成立；只有原 Ready 观察使 `Requires` 成立。实例 epoch 和单调序列与每个服务节点绑定，错实例、重复/旧观察拒绝。失败或退出阻止受影响后续启动，已开始的 `Requires` 后代等待原 PM 停止收据；全局 Stop 阻止新 Start，按依赖逆序推进。`targets_ready` 只查看声明的必需目标的 Ready 状态，Stop 后不能继续报告可用。

## 验证

`cargo test -p scriptos-system-services --features c4-memory-import,package-verification --lib service_loader::tests --quiet`：8 项通过。语料覆盖 `Requires` 与 `StartAfter`、Started≠Ready、错实例/旧序列、原 operation 未知结果、前置服务在子节点 Start 未决时退出、依赖失败传播、原 stop 收据、全局 Stop 逆依赖顺序及 admission 拒绝。

## 未完成的生产边界

当前机器仍选用 `native-content` 测试 fixture；没有 resident loader ELF、签名 Package/Action 与实际初始 Selection。现有 assembler Namespace 读路径持有 Kernel 返回的原 selector，但只按 Assembly revision/package instance 读取 Package 内容；它不能直接当作 BP2 的配置 view，因为视图必须绑定 exact loader instance 和配置 revision。后续需在原 assembler/PM 入口接线真实只读配置 view、typed Ready/失败/退出与 stop 观察，并由实际 child 上的 `BoundToLauncher` 证明死亡清理。Host 状态测试不代替 Guest launch/Ready/停止验收，BP3 与 M1 均保持开放。

配置承载的进一步库存：当前普通 StartupData 上限 64 KiB，ControlBuffer 上限 480 字节，ordinary MM bulk Buffer 上限 64 KiB，均小于配置记录的 256 KiB 上限。Native 静态合同可声明 `EntrySpecific Buffer` / `Source::Caller`，Kernel StageHandles 也可交付 Buffer，但现有 assembler→PM ordinary 请求只交 permit+Namespace，PM 只 stage 两个初始句柄，因此此选项尚无生产路径。现有 Namespace 支持按 offset 读最多 480 字节、Kernel 原绑定含 selector；Native `ReadClient` 原先仅做 offset 0/64-byte prefix，当前也不能读取完整配置。经核对 `GrantCeiling::permits`，`CoreInitialPlan` 中 Namespace operation budget 1 是**每次 Read 调用**的上限，不是累计调用次数；多次范围读取无需扩大该 grant。下一片必须选择并接通受限、exact-instance 的只读传输，并在 loader 侧约束配置总长度与读取次数；不得把原始 RawStore 全域读取权交给 loader 来代替配置 view。

同日补充：`runtime-native::namespace::ReadClient::new_range` 现可构造单次 offset/count（1–480 字节）读取，保留旧 prefix 入口。`cargo test -p runtime-native --lib namespace::tests --quiet` 通过，覆盖边界与实际 Start trap 的两个 inline word。它尚未获得 assembler 受限配置 view，也没有 loader 端的完整流读取与 Guest 验证。

同日后续：上述「未完成」描述的是本收据产生时的状态。后续已分别交付实例绑定的[配置 view](20261020-bp2-config-namespace-view.md)和[loader ELF/离线包候选](20261020-bp3-loader-elf-package.md)，机器仍未选择该包。对抗检查还发现 `LoaderRun::complete_stop` 把错误 operation ID 和错实例 epoch 都归为 `WrongState`，与 `complete_launch` 的错误边界不一致；现分别返回 `WrongOperation`、`WrongInstance`，并在拒绝后保留原 `StopPending`。`cargo test -p scriptos-system-services --lib service_loader::tests:: --quiet` 实际运行 9 项通过；`openspec validate c5-service-startup-blueprint --strict` 通过。此修复不产生 scoped launch/stop wire 或 Guest 证明。
