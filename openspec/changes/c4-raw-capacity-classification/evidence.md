# 容量分类修复证据

## 实现与边界

`crates/shared/src/raw_store.rs:9180–9195` 的 `raw_store_place_object_record` 现在先验证 `page_count` 属于 `2..=65`，再只把 `cursor == committed_capacity_bytes` 分类为 `InvalidAllocationCursor`。其它无法通过 `valid_data_page_offset` 的 cursor 保持 `InvalidObjectPayload`。

同一文件的 `object_put_new_commit_succeeds_with_one_record_fitting_committed_capacity` 正向用例验证合法 zero-byte intent 与 verified payload 的 record 能恰好占完末页，且 next cursor 等于 committed capacity。`object_put_new_commit_rejects_exhausted_committed_capacity` 负向用例沿真实 admission、Receipt COW、Object/claim match 和 verified payload 路径，仅因无 record 页而拒绝，现断言 `InvalidAllocationCursor`。`object_put_new_record_recover_before_device_effect` 中的 placement 边界断言另核 capacity sentinel、非法 page count、错位、低于 arena、segment header 和超过 capacity 的分类。

## Native caller 静态链

未修改 Native 分发表。静态源码核对 `crates/system-services/src/bin/raw-store.rs:2282–2291`：record layout 的 `InvalidAllocationCursor` 变为 `RawStorePreIoVerificationError::Provider(ResourceExhausted)`，其它错误为 `Integrity`；调用侧约 `:2185–2188` 把 Integrity 变为 `RawStoreCommitOutcome::Fatal`。另一计划构造失败分支约 `:2195–2214` 在恢复 mounted owner 后，仅对 `InvalidAllocationCursor` 返回 `RawStoreCommitOutcome::Provider(ResourceExhausted)`，其他错误为 Fatal。这证明新增 core 分类会命中已有普通容量错误路径；此处是源码静态链结论，不是 Native guest、磁盘或 QEMU runtime 观察。

## 定向验证

以下命令均使用隔离 `CARGO_TARGET_DIR=/tmp/scriptos-c4-raw-capacity-classification-target`；本轮结束后该目录已删除。

| 命令 | 结果 |
|---|---|
| `CARGO_TARGET_DIR=/tmp/scriptos-c4-raw-capacity-classification-target cargo test -p shared --features raw-store-format --lib --quiet raw_store::tests::object_put_new_commit_` | RC=0；2 passed：满容量可布局正例、无记录页负例 |
| `CARGO_TARGET_DIR=/tmp/scriptos-c4-raw-capacity-classification-target cargo test -p shared --features raw-store-format --lib --quiet raw_store::tests::object_put_new_record_recover_before_device_effect` | RC=0；1 passed：placement boundary 与无副作用恢复 |
| `rustfmt --edition 2021 crates/shared/src/raw_store.rs` | RC=0 |
| `rustfmt --edition 2021 --check crates/shared/src/raw_store.rs` | RC=0 |
| `git diff --check -- crates/shared/src/raw_store.rs` | RC=0 |

测试编译输出既有 `dead_code` warnings，无测试失败。没有运行 Native formal build、签名盘或 QEMU；本证据不宣称 runtime 容量行为已在 guest 验收。
