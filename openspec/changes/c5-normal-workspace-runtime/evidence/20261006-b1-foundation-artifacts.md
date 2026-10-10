# B1 两侧 Foundation 六工件生产入口

## 范围与原 owner

本片属于 B1 2.2 的实际 root artifact 编排前置。在既有 `c3_system_boot` 内新增 `build_m1_foundation_root_artifacts`，接收三份实际 PM/MM/Audit ELF、两侧各三份原 `C3SystemRootBuildPolicy` 与 `SystemRootBuildProvenance`，返回原 `C3SystemRootArtifact` 的 SYSTEM/normal 两组，各为 PM/MM/Audit 顺序。

先核两侧所有 policy：image object 固定 3/7/11、原非零/stack 约束、组内 workspace ID/generation 一致、跨侧 workspace ID 不同；generation 是 workspace-local，允许两侧同为 7。逐 root identity/charge revisions 保留原合同，不加额外统一约束。全部预检后调用原 M1 PM、M1 MM 和 Audit builder；原 Entry、Ready、grants、spool、plan/context 与签名 provenance 路径不复制，原错误直接传播，无文件 I/O 或 runtime authority。

PM 同一 package/ELF 的签名 StartupData 分别为 system/normal；MM 两侧 Ready 不同，PackageRevision 因此不同；Audit 同一 collector/spool 合同使 plan/image/package 可跨 VM 相同，context 必须分别绑定本地 workspace。本 API 不接收最终 kernel 或 machine digest，保留无环构建顺序。六工件 prefix 在两侧均被完整九/四根 M1 admission 拒绝；完整 producer 后续必须添加 seed、构建 exact kernel pair，再按同一最终 Manifest 对全部对象和 detached proofs 对账，不能把 prefix 当已批准 root set。

## 固定代码与验证

基线及 source capture HEAD 为 reviewer docs-only `c7b47f2cc22ea18336851aa40599c0c6df3577bf` 加本片唯一 Rust WIP。最终编译/归档 `c3_system_boot.rs` SHA-256 为 `0e8bdc575808d7162cc56d4b2d52384b521b05451c7ee5a5bf28d393794fd726`。首次 host 编译 RC=101，closure 返回错误类型推导发生 E0282/E0283；failed 源码和原日志保全，显式返回原错误类型后修复。

| 命令与输入 | 实际结果 |
|---|---|
| stable 1.98.1，`cargo test --locked --offline -p packaging --lib` 最终执行 | 157 passed、0 failed、11 ignored |
| pinned nightly-2026-07-20、RV64 自定义 target，`m1-boot,c4-memory-import` PM/MM build | RC=0 |
| 同 toolchain/target/features，Audit 使用原独立 audit linker build | RC=0 |
| 三份新 ELF，`cargo test --locked --offline -p packaging --lib c3_system_boot::tests::m1_foundation_real_elfs_build_both_local_groups -- --ignored --exact` | 1 passed、0 failed、0 ignored、167 filtered |
| scoped rustfmt、两 change OpenSpec strict、`git diff --check` | RC=0 |

完整 argv/env/toolchain、depfiles、原日志与 RC 保存在归档；Cargo 使用 matching RUSTC/RUSTDOC、incremental=0、jobs=2，host RUST_MIN_STACK=67108864。既有 unused/deprecated warnings 保留。全套中的 11 ignored 不计为通过，新真实 ELF 用例的单独执行另计。

三个常规用例覆盖两侧全部六根 profile/object/package/context 绑定，PM/MM 反侧合同拒绝、Foundation prefix 非完整 M1、跨侧 package/image/context 关系；各 VM/root 的错误 image/workspace/generation 和相同 workspace 被拒绝；每个 ELF 位置和六个 provenance 位置的原错误传播通过。Luna 只读 QA 未发现实质问题。

### 新编译的实际 ELF

旧 c096 归档 PM/MM 的 actual ELF 使用 C4 配置且未启用 m1-boot，本片没有将它们计作 M1 输入。新三份 ELF 均以实际 `--features m1-boot,c4-memory-import` 重新编译，SHA-256 如下：

| ELF | bytes | SHA-256 |
|---|---:|---|
| PM | 43976 | `bd30b40ee9e5b995c8fd7337d1500fa770d11224344fae48faaf3d776b624bde` |
| MM | 679520 | `e5ac6e415cf353135adf812f310c1908e032206f5e2297542028164319942e76` |
| Audit | 46032 | `2024adfb075f413c9e36d975015ad36f7a8eae071278a2a3b6171893ddfcee85` |

actual test 的部署 workspace=9/10、generation=7、stack=64 KiB、identity/charge revisions=2/3，以及测试 signing seed 0x76、epoch=7 和 build-history records 仍为合成 fixture。三 ELF 及由其派生的实际字节是真的，test detached provenance 的 compiler/source/build records 不冒充这些 cross 编译记录或唯一生产 provisioning，也未通过最终 Manifest 批准。test 沿原 builder 执行真实 Ed25519 签署与自验；完整 source 的 Manifest roster/epoch 验签仍由原 4631 gate 承担。

## 保全与磁盘

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-foundation-artifacts.tar.xz) 的大小和 SHA：817204 bytes，SHA-256 `fb24bc9f1d6ec60cee0bea1454665046ecfd8cc2ffd5ce168834378bb555161c`，372 members/371 payloads。

保全三 ELF、六组共 30 个对象（1409600 bytes）、各对象/facts/hash、168 个实际 depfile 仓库输入及 build metadata（5425943 bytes）、131 份 depfile、测试 binary hash 和全部命令记录。884 个 external compiler/registry inputs 只保留 hash；已有 C3/C4 profile 子测试自行删除的三条临时源码引用在 manifest 单列为 expired，不声称已保全或哈希；本片实际六工件、新 ELF 和编译仓库源码均逐字节保全。没有 Cargo target、raw 或生产私钥。

全部 payload size/hash 归档读回通过后，清理两个独占 target：host 544 files/178259843 logical bytes，cross 547 files/278847762 logical bytes，总计 457107605 logical bytes。实际删除 receipt 保全，reviewer/shared target 未触碰。

## 仍开放

本片完成六工件 producer 入口和实际 ELF 转换测试，未交付完整九/四根整组、唯一 M1 provisioning、两 kernel/完整 Manifest 生产、九 raw caller grants、parent source lease/local handoff、Foundation/seed failure lifecycle、普通 launch、本机 exports、资源/formal/guest。B1 2.2/2.3/2.5、F1/F2/BP3 保持开放；本轮未重跑完整 formal 或 guest，原 c096 PID/裸地址拒绝证据不变。
