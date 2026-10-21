# A3：RawStore 单调物理余量观测入口（有限切片）

当前同盘压力反例中，63 MiB normal RawStore 的停止 anchor 在 `allocation_cursor=65,957,888`、`committed_capacity_bytes=66,060,288`，只余 102,400 B；近期同形 Audit ObjectPut 最少前进 106,496 B。原 `DescribeCapacity` 回复第二值是域逻辑 charge，不能用 `committed − charged` 推出是否还可分配 COW/transaction 页；`DescribeSession` 的固定 256 B 投影也有意不包含游标。见[先前原盘反例](20261022-a3-audit-readiness-probe.md)。

本片在既有 RawStore Endpoint 新增只读 operation 12 `DescribePhysicalHeadroom`，零 inline 请求、零 descriptor/attachment，成功回复 `[committed_capacity_bytes, remaining_allocatable_bytes]`。服务只从当前已准入 anchor 取值，不向调用方暴露游标、根 offset 或 Block 几何；回复的规范解码拒绝非页对齐、超出 committed 数据页上限或携带标量的失败状态。机器 Endpoint policy 配置同形规则，provider domain mask 只给 SYSTEM Audit 根增加此项，Package/Identity/Credential/Assembler 和预留的 NORMAL 域不扩大权限。原 1–11 操作顺序及 `DescribeCapacity` 语义保持。

计算对单调分配尾部扣掉每个未来 segment 的固定头页：`remaining = committed − cursor − future_segment_headers × 4096`，到尾端为 0。跨最后两个 segment 的单元测试覆盖首数据页、跨界前一页、非法 header 游标、下一段首数据页和精确尾端。该值是原 allocator 几何的剩余数据页字节数，不是 live/charged 的差，也不是已给某个业务或 Audit 的预约。未来水位接线仍需联合当前物理 ledger、调用分类、每个已准入链的终结成本与维护调用成本；单次只读快照本身不授予空间。查询也是一个需被计入维护尾部的 Invocation。

验证：

- `cargo test -p shared --features raw-store-format --quiet` 完整通过；新增请求/回复形状与段边界测试通过。`cargo check -p scriptos-system-services --features m1-boot --bins --quiet` 和 `cargo test -p scriptos-system-services --features m1-boot --bin scriptos-raw-store --quiet` 返回 0。`python3 -m unittest crates/boot/test-formal-native-sort-bounds.py -q` 12/12。OpenSpec 严格校验通过。
- 用户授权的既有 Ed25519 测试密钥用于正式 generation 60。原 `build-m1-machine.py` 28 调用、SYSTEM9/NORMAL4、双 kernel、签名 raw、HiveBase、13 根 Native Stack/SP 均通过，`source_inputs_unchanged=true`。`completed.json` SHA-256 `c3f87d2ae6b650acd91ad6566f335fab8352a7331cf419d86c5b8249f26f2d8c`；Stack/SP receipt SHA-256 `51f1cc4ca8d9de10222d0b3d15c8541dfb2690f6b661fb1f76d166d609679273`。原完整输出保留 `/private/tmp/scriptos-m1-a3-physical-headroom-generation60-20261022-output`。
- 同代正式严格 SYSTEM9 QEMU/GDB 观察 `PASS`，21 事件覆盖九根规范 Ready、restore/finish，542.044 秒、无超时且输入稳定。receipt SHA-256 `51fc0f0f479478c1cce8c9326887de22d9c5b2b267ef2dedb3aa34e48f3294ad`，停止盘与观察日志保留 `/private/tmp/scriptos-m1-a3-physical-headroom-generation60-20261022-system9`。

生产门保留拒绝证据：generation 56 因旧机器 source 批准指纹拒绝；generation 57 在构建中源码变化由原 `source changed` 门拒绝；generation 58 在新的 source 批准后因旧 catalog 承诺拒绝；generation 59 已完成根/双 kernel/签名盘，但 Audit sort 源闭包指纹拒绝最终 Stack/SP。新 source 由同次正式签名服务包校验，414 B catalog 经原四包 revision 与 forest 完整绑定后，更新独立机器批准二进制及 binding；候选 catalog SHA-256 `7b88ba909a150a119f31dce645dd8757398afa688a62532b371a1218894e1e36`。排序证明复核确认本次 `system_boot.rs` 仅改变 Raw 授权数组，2048 条 spool、select_prefix 输入与排序上界不变；generation 59 同源 Stack/SP 手动复验也为 PASS，最终以 generation 60 原生产器完整回执为准。

范围：严格 Guest 证明新操作集未破坏既有启动主链；该 Guest 未实际发出 operation 12。本片不关闭 A3 高低水位暂停/恢复、已准入终结与 Audit 维护预留、满盘持续同盘重启、NORMAL B3 或完整 M1。
