# 接口规范

> 状态：精确 ABI、协议和持久化格式的**规范归属目录**。架构语义由 `architecture/` 定义；本目录中只有明确标记为 versioned normative specification 的文件才固定定量编码。索引槽位和“待建”说明不产生默认值，也不能被实现当作已经完成的规格。

所有正式版本名遵循 [`versioning.md`](versioning.md)：统一使用 `vMAJOR.MINOR`；major
表示破坏性、不向后兼容，minor 只允许新增且必须保持同 major 的既有语义。

| 子目录 | 内容 |
|---|---|
| `kernel-abi/` | VU→VS 陷入 ABI 当前规范候选：[Native v33.0](kernel-abi/native-abi-v33.0.md)（revision33，硬切；完整Guest/M1验证待完成）；历史规格见各旧版本；HiveBase→SoS 首次执行状态：`kernel-bootstrap-abi-v1.1.md`；formal resident私有wire：`boot-resident-gateway-v1.1.md`；运行期工作空间事务：[WorkspaceMemoryGateway v9.0](kernel-abi/workspace-memory-gateway-v9.0.md)。各revision domain分离 |
| `service-protocols/` | 服务间 IPC 协议；[Namespace Interface v1.1](service-protocols/namespace-v1.1.md)为当前主线规范候选、待实现/验证；RandomInterface v1.1已定稿，其他接口继续按各自状态推进；目标以versioned interface schema表达，见 `architecture/kernel/ipc.md` §2.16.5 |
| `executable-formats/` | ScriptOS Native ELF / WASM 执行格式的定量编码（待建；语义见 `architecture/execution/`） |
| `storage-formats/` | [ordinary内容依赖表v1.0](storage-formats/package-content-requirements-v1.0.md)、[服务依赖表v1.0](storage-formats/package-service-requirements-v1.0.md)、[接口契约v1.0](storage-formats/interface-contract-v1.0.md)、[完整manifest v2.0](storage-formats/package-manifest-v2.0.md)；持久化格式；BootService bundle v1.1 内层已固定，raw store/slot 外层继续按各自规格状态执行 |
| `userspace-contracts/` | 用户态契约（StartupData/EnvBlock、InteractiveShellEntryContract 等；待建） |

wire 纪律：每种格式只有一个 Rust wire source（Native kernel ABI =
`crates/shared/src/kernel_abi.rs`；BootService bundle envelope/root/kernel objects =
`crates/shared/src/boot_bundle.rs` + `crates/shared/src/boot_root.rs` +
`crates/shared/src/boot_kernel.rs`；protected boot slot =
`crates/shared/src/boot_slot.rs`；detached build provenance =
`crates/shared/src/build_provenance.rs`；ordinary内容依赖表 =
`crates/shared/src/package_requirements.rs`；ordinary服务依赖表 =
`crates/shared/src/package_service_requirements.rs`；package interface contract =
`crates/shared/src/interface_contract.rs`；ordinary manifest =
`crates/shared/src/package_manifest.rs`；formal resident wire =
`crates/shared/src/boot_resident_gateway.rs`；工作空间事务 =
`crates/shared/src/workspace_memory_gateway.rs`）、固定 endian/size/alignment/reserved-bit、host/cross
layout 测试 —— 见
[`openspec/dev/implementation-guidelines.md`](../../openspec/dev/implementation-guidelines.md) §4。
架构正文与接口规格冲突时必须停止实现，并在同一次文档更新中消除冲突。
