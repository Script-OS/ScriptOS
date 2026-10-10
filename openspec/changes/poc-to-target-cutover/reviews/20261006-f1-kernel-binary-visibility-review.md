# F1 独立 kernel binary 可见性修复复验

接受固定产品提交 `bc06a948175f99f9753379d18254d226219f4dfc` 的 [F1 tasks 2.3](../../c5-native-application-launch/tasks.md) 局部修复。Root 从固定 Git 冻结 642 个源码/构建输入，独立交叉构建实际普通 `sos-kernel` binary，首次 RC0；实际 ELF 与实现方已归档 ELF 逐字相同。原 [bc5c 身份审计](20261005-f1-system-identity-review.md)的 33 passing executions 保留原输入和范围，不重复计入本轮。

本轮仅新增审计、[清单](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-kernel-binary-visibility-20261006-manifest.json)和[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-kernel-binary-visibility-20261006.tar.gz)。完整 formal gate、同代 C4 profile/签名 raw/guest，以及 M1 双 VM、ordinary MM Prepared、登录/shell/`/app`/`/deps` 仍各自验收。

## Task/spec 与消费者

| 要求 | 实际修改与独立核验 |
|---|---|
| 2.3 普通 binary 必须能调用唯一身份判断 | `proc.rs:656` 从 binary crate 调用 library method；`lifecycle.rs:243` 的 pub(crate) 改为有文档的 pub。固定 bc5c 的原 E0624/RC101 已保存，固定修复提交实际 none-elf binary RC0 |
| 保留 exact subject/issuer/package 关系，禁止扩大 authority | 全部 product/build inputs 相对 bc5c 的差异只有 `lifecycle.rs`；整个文件精确等于原 bytes 加两行文档与一个可见性替换，predicate body 与调用点不变。该方法只给 bool 结论，不认证 caller 或 mint capability |
| 不复制判定、不改 wire 或另一 launch 机制 | library 与 kernel binary 共用同一 method；ABI 11、Receive/Fault/Audit codecs、StartPrepare/Commit 和 sealed scope 均无新改动。无需为可见性修复重复整套 host 身份矩阵 |
| 区分编译完成与真实启动完成 | 本轮只构建 ordinary binary target；未执行完整正式脚本、重建 profile/raw、生产签名或 QEMU。它不等于普通 SYSTEM 用户态服务已经启动 |

## Root 实际构建

在独占 frozen 目录执行以下 argv；固定源码与 Git mode 在构建前后逐文件核验，未插入 overlay 或替换生产实现：

```sh
env CARGO_TARGET_DIR=<owned-target> CARGO_INCREMENTAL=0 \
  RUSTC=/Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc \
  RUSTFLAGS='-C link-arg=-Tcrates/sos-kernel/linker.ld -C panic=abort' \
  /Users/lordcasser/.rustup/toolchains/stable-aarch64-apple-darwin/bin/cargo \
  build -p sos-kernel --release --target riscv64gc-unknown-none-elf --locked --offline
```

实际 RC0，一条 cross build；工具版本、绝对 cwd/env、起止时间、完整 stdout/stderr 与哈希见归档 execution record。原 warnings 保留，没有扩展为警告清理。实际 ELF64 little-endian RISC-V：1426048 bytes，SHA-256 `cca6bb7bf84567b77b0318c3f83c7baf718ef7309b3db8d9dd63e0e2521f7f5a`。该 ELF 与实现方 archive member `sos-kernel.elf` 直接字节比较相同；Root 归档保存独立命令及输出，ELF 可从固定实现归档按该 member/hash 重建，避免重复存相同工件。

## 实现证据及剩余门

[实现说明](../../c5-native-application-launch/evidence/20261005-f1-kernel-binary-visibility.md)和[固定实现归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-native-application-launch/evidence/20261005-f1-kernel-binary-visibility.tar.gz)已核验：1167853 bytes，SHA-256 `69d30d8752b104e0653d7bb42fed8ea51e18dd065a8576060169c7d026c40d8b`，11 regular members，其中 receipt 列出的十项 bytes/SHA 全等。

原 `verify-formal-abi.sh` before 为 RC101/E0624；原参数 pinned ordinary binary after 为 RC0；误用 Homebrew cargo `+stable` 的工具调用 RC101 完整保留。实现方 `official-after-visibility.log` 为 RC1，已通过 ordinary binary/十一 root 构建后停在 profile 比较，不能算 full gate 成功。Root 没有重新执行这些实现方命令，也没有把其 host tests 算作修后独立测试。

准备 QA 把该 archive 标为 WIP；本轮再以固定 bc06a948 的 Git 文件核原 archive、修后源码、报告与 task 状态，并结合 Root 固定源码的实际 cross build，才接受本项。准备期 QA 的范围保留，不能把 WIP 完整性结论直接当固定提交验收。

重建源码复用前一轮固定 [F1 归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/f1-system-identity-20261005.tar.gz)及其 [MM 父归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/b1-mm-local-contract-20261005.tar.gz)中的 641 个不变输入，仅另存本次一个 lifecycle delta。清单固定两份父 archive SHA、逐文件来源、Git blob/mode 与 bytes/SHA；全部 642 输入对照本产品提交，不借当前 profile WIP 或后继提交作为构建输入。

本项不包含 `machines/qemu-virt-m1-profile.rs` 的后续同步。十一 root C4 回归由原 formal-profile-artifact-reconciliation 继续，M1 B1 的 SYSTEM/normal 9/4 roster、机器批准的双 VM producer/消费者和 F1 2.1 的 immutable Assembly/exact target 仍开放；C7 两项真实债务超限不混入本修复。独占 frozen/target 在归档读回、最终 QA 和发布验证后清理，共享及实现方 target 保留。
