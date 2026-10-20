# BP3 最小交接的 assembler 原 owner 条件（2026-10-20）

`RuntimeAssemblyOwner` 只为已提交 Selection 的单个 loader 保存最小交接观察。记录入口需要三项原 Kernel Namespace binding 名称（selector、assembly revision、package instance）同时命中已保留的选定实例，并且该实例已有原 PM `Started` 回执。交接 epoch 只取这份已保留回执；请求者不能提供 epoch。过早、错 selector/revision/instance 与重复报告都拒绝，交接不会改变配置 view，也不表示节点 Ready、`TargetsReady` 或持久 last-usable。

定向 Host 验证：`CARGO_TARGET_DIR=/tmp/scriptos-bp3-handoff-owner-20261020 cargo test -p scriptos-system-services --features 'c4-memory-import m1-boot package-verification' committed_loader_config_is_bound_to_one_kernel_selector_after_launch_retirement --lib`：1 通过；测试覆盖上述失败路径和成功后保留的原 epoch。临时 Cargo target 已清理。

本片只建立原 owner 的接受条件。Namespace 仍只接收 Read；报告 operation、调用者 grant、Kernel/生产 runtime 核验、provider 接线与 loader 实际报告尚未交付。生产机器仍未选择真实 loader，BP3 和 M1 保持开放。
