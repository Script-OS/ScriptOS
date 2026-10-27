# BP3：loader 终结后的迟到 Ready

原 `RuntimeAssemblyOwner` 已在已确认的 loader Completion 后阻止新节点启动和 last-usable 发布，但 `record_loader_node_ready` 仍可接受此前启动子节点的迟到 Ready。本片沿原 owner 的 `cleanup_exit` 事实拒绝该 Ready，不增加状态或权限来源；节点原有观察值保持不变。无已选配置的既有 Host 节点 fixture 仍由其原入口测试。

验证：

- `cargo test -p scriptos-system-services --features c4-memory-import,package-verification --lib assembly_runtime:: --quiet`：22 passed。
- `cargo test -p scriptos-system-services --features m1-audit-durable,package-verification --lib assembly_runtime:: --quiet`：22 passed。
- `python3 crates/boot/test-formal-native-sort-bounds.py`：12 passed。原完整源码指纹已更新；本片仅增加一次固定字段检查，无 sort、递归或输入规模变化。

测试在精确 loader Completion 后清空一个已启动节点的观察值，确认迟到 Ready 被拒绝且不写入。此为原 owner 的 Host 失败路径；尚未运行新的 Native producer 或 loader 死亡 Guest 注入，不关闭 BP3 或 M1。
