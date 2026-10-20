# BP3 所选配置启动绑定与有界读取：局部收据（2026-10-20）

输入为 BP2 已提交 Selection 的完整 configuration record、原普通 StartupData2、原 Namespace Read 480-byte 范围合同。assembler writer 只从独立核验过的 record 提取 revision、payload 长度与 `object_hash(payload)`，同已提交 configuration ObjectId 一并保留。选定 loader 的 `begin_launch` 在原参数末尾追加固定 `lc1:` 绑定参数；其他目标仍用调用者的原参数。绑定不携带 RawStore 权限，Namespace 访问继续按 Kernel 返回的 selector/revision/instance 限定。

`service_loader::read_configuration_payload` 将调用者给出的受限 Namespace Read 结果逐段放入有界缓冲，拒绝零进度、越界、提前 EOF、尾部非 EOF、长度不足与摘要不符；只在完整 payload 验证后把借用字节交给原 DAG admission。未知 Read 效果仍由 `runtime-native::namespace::ReadClient` 的原游标冻结语义处理，本 helper 不创建第二个 Read 或重试权限。

Host 定向验证：`shared` 的 `loader_binding_argument_is_canonical_and_round_trips`，`system-services` 的 `committed_loader_config_is_bound_to_one_kernel_selector_after_launch_retirement`、`selected_payload_requires_complete_matching_namespace_view`，以及 `assembler_raw::assembly::tests`。`openspec validate c5-service-startup-blueprint --strict` 通过。全仓 `cargo fmt --check` 仍有大量既存格式差异，未将无关文件混入本片。

本片仅交付 producer 的启动绑定与 loader 可复用的纯读取校验入口。机器 producer 尚未提供真实普通 loader ELF、签名包和初始 Selection/config，也没有 guest 中调用 ReadClient 的 loader、scoped launch/Ready/Stop adapters 或 Guest 证据；BP2/BP3/M1 继续开放。
