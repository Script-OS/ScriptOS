# BP3 loader 启动上下文：有限接线（2026-10-20）

## 原 owner 与不变量

SYSTEM assembler 在提交首次 Selection 前，已用原 `BootNativeSourceSelection` 的 workspace、owner policy 与本地 checked Assembly，对完整配置载荷执行 `check_initial_configuration_targets`。本片复用这一原 owner：`retain_initial_loader_configuration` 保存同一机器 workspace、generation 和 parent `ResourceLimits`；`begin_launch` 只在选定 loader 的原 ordinary StartupData 末尾追加 `lc2:` 参数，并把本次原 launch operation 写入该参数。它同时是既有 Namespace view 的 selector。配置 ObjectId/revision、payload 长度/摘要仍来自已提交的同一 Selection；非 loader 目标的 argv 不变。

`lc2:` 使用固定长度、小写十六进制和原 `ResourceLimits` 字段顺序；拒绝旧前缀、零 workspace/generation/operation、非 canonical 编码和不合法的预算。参数本身没有 RawStore 或 launch 权限。loader 仍通过 Kernel 绑定到该实例的 Namespace 读取完整 payload 并核对 digest，然后解析 canonical 图；它当前尚不能实际推进 `LoaderRun`。逐节点的独立来源核对已在上述 assembler Selection 前执行，后续真实启动仍须由 assembler 对当时的 grant、source、资源作原 owner 检查。

## 本地验证

- `cargo test -p shared --lib loader_binding_argument_is_canonical_and_round_trips --quiet`：1 passed，含旧前缀、零 period/workspace/operation 拒绝。
- `cargo test -p scriptos-system-services --lib --quiet`：373 passed；选定 loader 的测试核对了追加参数的 workspace/generation/operation 与机器 owner limits，以及退役后配置 view 仍只认原 selector。
- 用生产相同的 nightly 2026-07-20 自定义 RV64 target、Native notes 与 linker flags 构建 `scriptos-service-loader`：RC0；`llvm-readelf` 显示 RISC-V ET_DYN、入口 0 和零 relocation。
- `formal-native-sort-bounds.py` 对前次保留的 system-package call graph 输入重跑：17 条 `RECURSION_BOUND`，更新的完整源码 pin 通过。新增编码是固定 184-byte 值与定长循环，assembler 只复制原 policy；未改变排序元素/键、计数上限或递归边。该复跑不等于当前整机新 ELF 栈验收。
- `openspec validate c5-service-startup-blueprint --strict` 通过。

## 保持开放

机器 source/catalog/初始 Selection 尚未选择候选 loader；本片只完成原 assembler 到 loader 的本地上下文传递。PM endpoint 仅接受 assembler 的 Start/completion，Namespace endpoint 仅允许 Read，尚无 scoped launch/status/stop 或 typed Ready。loader 因此在解析图后继续失败关闭，不报告交接或 TargetsReady；未运行新的机器 producer/Guest。BP3、BP4 和 M1 仍开放。
