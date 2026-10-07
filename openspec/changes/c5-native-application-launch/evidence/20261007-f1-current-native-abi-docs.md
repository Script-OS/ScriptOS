# F1 当前 Native ABI 文档校正

2026-10-07，父提交 `179633792b7a0e3268118eb9127808ddd467247e`。原 task 5.2 的独立文档片。

review 在 task 2.2 发现“当前 major …12”，相邻 implementation-plan F1 的“内核现支持”段落又直接称 revision 11。源码 `KERNEL_ABI_REVISION=13` 和当前 Native v13.0 规范要求 exact 13；旧文本会误导后续制品生产者选择旧 major。这是文档不一致，没有复现新的 kernel/producer/guest 故障。

两处现行说明现在区分 identity 切片的历史 v11.1、ProcessSelf 切片的历史 v12.0 与当前 v13.0。v13 继承普通 ProcessSelf staging 条款，仍拒绝 ABI12 executable/descriptor；Receive v3、Fault v2、AuditRecord v2.1 的独立版本保持原值。历史证据与 task 4.1 的交付版本保留。

未修改 Rust、wire、decoder、grants 或制品；未执行 Cargo 或新增测试。原 F1 2.1、F5 3.1 和 M1 整体仍未验收。

## 固定审阅输入

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `openspec/changes/c5-native-application-launch/tasks.md` | 7786 | `08f3c6d810a1a82309ad4da8fd49ca0bedb07be97f40eaa815177d849b66503a` |
| `openspec/changes/c5-native-application-launch/implementation-plan.md` | 16603 | `02a0508a6ba75facee3fe6d79426a65f4e6e04772df6dad18f426a5b01d68ec6` |
| `crates/shared/src/kernel_abi.rs` | 203947 | `d8ab7f360fe6aa4ad5b21c7497cbbb076e5d5af2ed3a04c9f2f6d87187ac1801` |
| `docs/interfaces/kernel-abi/index.md` | 1326 | `7c99989208891278abe8f423640729b5a0bc35f1d459bfe19af388d7ad1ca676` |
| `docs/interfaces/kernel-abi/native-abi-v13.0.md` | 4260 | `f4a72c7d8803464d0bd00423da4c4a056b17a75555572b57288f10116d33eb65` |

## 验证

源码常量/当前规范/两处说明一致；两份历史 identity/ProcessSelf evidence 与父提交逐字相同。task-plan 全部本地 Markdown 链接目标存在，限定 `git diff --check` 与 `openspec validate c5-native-application-launch --strict` 通过。该验证只覆盖文档。
