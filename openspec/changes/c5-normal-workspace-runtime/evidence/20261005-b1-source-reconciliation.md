# B1 两份 local bundle 的 host 对账入口（2026-10-05）

## 实施边界

`encode_approved_m1_boot_source` 接收同一份 M1 topology、SYSTEM/normal 两份完整 BootBundle、两份原始 kernel ELF 及其构建参数。先按各侧固定本地 image object index 重建 ELF pair 并比对已批准的 revision/plan/image 摘要，再逐侧检查 bundle 的 root/object 数量与固定索引、root 顺序/PM/ABI、StartAfter 展开、所有 root 对象的 kind/真实字节摘要与批准摘要、kernel pair exact bytes。全部通过后才调用现有 v2 source 编码器，使用 topology digest 和两侧 profile 内的 workspace ID。

`BootBundleView::parse` 不重算对象摘要，因此对所有对象的 `boot_object_digest(kind, exact bytes)` 对照是必要的。此入口以调用方提供的 topology 与槽容量为输入，没有取得 machine manifest 签名授权；独立 root artifact 的语义/来源 gate、真实双 kernel 构建与签名 raw、HiveBase/SoS 私有 handoff 仍属于 B1 2.2/2.3，任务保持未完成。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-b1-source-reconcile-target cargo test -p packaging --lib --offline --quiet`：138 通过、7 忽略。公开入口的 9/4 双侧 fixture 覆盖 SYSTEM Block/Rng Device handle、固定 36/37 与 16/17 索引、交换 bundle、篡改 ELF、错误 revision/index 和槽容量不足。相同 topology 下分别生成 sequence 7/8，两份 source digest 不同而 topology policy digest 不变。
- `m1_boot_source::tests` 的 normal 局部正反测试覆盖 root metadata、依赖、对象 payload 和 TOC digest 伪造、kernel image pair 与 sequence 错误；`kernel_elf` 测试另覆盖 stack/page-table 参数及 ELF 加载段和非加载尾字节变化。
- `rustfmt --edition 2021 --check`（本次两份 Rust 文件）、`git diff --check`、`openspec validate c5-normal-workspace-runtime --strict`：通过。

专属 Cargo target 已在验证后清理。以上是 host fixture 证据；没有双 kernel 实际构建、签名 raw、guest/QEMU 或运行回执证据。
