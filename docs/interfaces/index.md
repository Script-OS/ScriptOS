# 接口规范

> 状态：线级 ABI 的**单一权威来源**。架构语义由 `architecture/` 定义，本目录只承载定量编码；冲突时停止实现并同步修正。

| 子目录 | 内容 |
|---|---|
| `kernel-abi/` | VU→VS 陷入 ABI：`native-abi-v1.md`（D110 定量规格，寄存器/handle/wire/失败行为） |
| `service-protocols/` | 服务间 IPC 协议（vfs/blk 等）；目标以 versioned interface schema 表达，见 `architecture/kernel/ipc.md` §2.16.5 |
| `executable-formats/` | ScriptOS Native ELF / WASM 执行格式的定量编码（待建；语义见 `architecture/execution/`） |
| `storage-formats/` | 持久化格式（lore 树、raw store 布局等；待建） |
| `userspace-contracts/` | 用户态契约（StartupData/EnvBlock、InteractiveShellEntryContract 等；待建） |

wire 纪律：单一生成源（`crates/shared/src/kernel_abi.rs`）、固定 endian/size/alignment/reserved-bit、host/cross layout 测试 —— 见 [`development/implementation-guidelines.md`](../development/implementation-guidelines.md) §4。

