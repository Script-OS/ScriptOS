# C1：Native ByteSource/ByteSink 调用入口

`runtime-native::TrapCall` 现在对既有 Native ABI v11 的 ByteSource Read 与 ByteSink Write 提供 typed 构造器。它们复用 shared 已登记的 operation、`Blocking/2/0` 形状、零 deadline 与 caller-local VA/长度；错 handle type、空/非空组合和地址溢出在进入 trap 前拒绝。返回值继续使用 shared 的 `ByteIoResult` codec，未增加 handle type、operation 或第二套 wire。

验证：`cargo test -p runtime-native --lib --quiet` 为 28 passed；`python3 crates/boot/test-formal-native-sort-bounds.py` 为 12 passed。新测试用 shared decoder 回读两个真实 `TrapCall`，并检查错类型、非法范围和 typed 结果。

这是 C1 2.2 的调用方子片。Kernel 的生产 ByteChannel 对象、创建授权、CapInvoke 分发、WaitCore sequence/关闭、D90、资源计费与普通测试包仍未接线；2.2–2.4 和 M1 保持开放。
