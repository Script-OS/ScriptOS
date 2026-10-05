# B1 真实 ELF 与局部 kernel 批准对账（2026-10-05）

## 实施边界

`packaging::kernel_elf::build_approved_m1_kernel_elf_artifact` 以完整 ELF、stack/page-table 参数和一侧 `M1WorkspaceBootPolicyProfile` 为输入。它使用该侧固定 local image object index 调用原 `build_kernel_elf_artifact`，再核对生成 plan 中的 exact ELF revision，以及生成 plan/image 的 `BootObject` kind/length/bytes 摘要。返回的对象是这次重建的实际归一化 pair，不信任 plan 内自报 revision 代替机器批准。

这是 B1 2.2 的一个 host 对账机制；尚未有由同一 provisioning source 派生的两侧局部编译输入、完整 M1 machine manifest、双 bundle/source/raw 生产链。当前函数没有生产 CLI 调用，不能据此勾选 2.2 或声称 HiveBase/SoS 完成批准。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-b1-elf-approval-target cargo test -p packaging --lib m1_approval_rebuilds_exact_elf_pair_and_rejects_changes --offline`：1 通过；覆盖真实 ELF、改变 ELF text、stack 参数、revision/plan/image 各摘要错误。
- `CARGO_TARGET_DIR=/tmp/scriptos-b1-elf-approval-target cargo test -p packaging --lib --offline --quiet`：134 通过、7 忽略。
- `git diff --check`：通过。全仓 `cargo fmt --all -- --check` 仍报无关文件既有差异；本次修改文件单独 `rustfmt --edition 2021` 后格式化。

以上是 host fixture 证据；没有双 kernel 实际构建、签名 raw、guest/QEMU 或运行回执证据。
