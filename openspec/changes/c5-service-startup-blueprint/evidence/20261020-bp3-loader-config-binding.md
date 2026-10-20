# BP3 所选配置启动绑定与有界读取：局部收据（2026-10-20）

输入为 BP2 已提交 Selection 的完整 configuration record、原普通 StartupData2、原 Namespace Read 480-byte 范围合同。assembler writer 只从独立核验过的 record 提取 revision、payload 长度与 `object_hash(payload)`，同已提交 configuration ObjectId 一并保留。选定 loader 的 `begin_launch` 在原参数末尾追加固定 `lc2:` 绑定参数；其他目标仍用调用者的原参数。绑定不携带 RawStore 权限，Namespace 访问继续按 Kernel 返回的 selector/revision/instance 限定。

`service_loader::read_configuration_payload` 将调用者给出的受限 Namespace Read 结果逐段放入有界缓冲，拒绝零进度、越界、提前 EOF、尾部非 EOF、长度不足与摘要不符；只在完整 payload 验证后把借用字节交给原 DAG admission。未知 Read 效果仍由 `runtime-native::namespace::ReadClient` 的原游标冻结语义处理，本 helper 不创建第二个 Read 或重试权限。

Host 定向验证：`shared` 的 `loader_binding_argument_is_canonical_and_round_trips`，`system-services` 的 `committed_loader_config_is_bound_to_one_kernel_selector_after_launch_retirement`、`selected_payload_requires_complete_matching_namespace_view`，以及 `assembler_raw::assembly::tests`。`openspec validate c5-service-startup-blueprint --strict` 通过。全仓 `cargo fmt --check` 仍有大量既存格式差异，未将无关文件混入本片。

后续已把 `ReadClient` 接入普通 `service-loader` Entry；它在核验完整受限 view 后，用启动绑定的 SYSTEM workspace 类型与 parent limits 构造有界 `LoaderRun`，先执行 DAG 结构和预算准入，再进入后续控制路径。原 assembler 对同一图的 exact target 来源检查仍是权限边界，loader 本地准入不铸造节点启动权。`cargo test -p scriptos-system-services --lib service_loader::tests --features 'package-verification c4-memory-import m1-boot'` 9 项通过；固定 `nightly-2026-07-20` 与 `targets/scriptos-rv64.json` 的 `scriptos-service-loader --features m1-boot` 目标 `cargo check` 通过。这个编译检查不代表 ELF 链接或 Guest 运行。

机器 producer 尚未选择真实普通 loader 的签名包及初始 Selection/config。loader 在本地准入后仍主动失败，因为 scoped launch/Ready/Stop adapters 和 Guest 验收未交付；BP2/BP3/M1 继续开放。
